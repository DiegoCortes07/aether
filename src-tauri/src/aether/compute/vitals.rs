//! Whether each machine of the person is on, what it has and how much of it is in use.
//!
//! It only reads. Google says whether a VM is on and what was rented; the machine measures its own use. What nobody can
//! say now is shown as unknown, or with its age, and never as a zero.
use super::{
    equipos,
    fleet::{Gear, Power, Unmeasured},
    machines::{self, Machine, MachineTrust},
    remote::Transport,
    store::Store,
    vm::gcloud::{self, inventory::{self, Known, Rented, Seen}},
};
use crate::assistant::clean;
use aether_run::usage::{Usage, CAPABILITY};
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::{net::IpAddr, thread::{self, JoinHandle}};

#[cfg(test)]
mod tests;

const MINUTE: u64 = 60_000;
/// VMs of the same project that Aether does not use, and are only named.
const OTHERS: usize = 5;

/// What is shown of one machine, before the accounts that Aether uses in it.
pub(super) struct Sheet<'a> {
    pub accounts: Vec<&'a Machine>,
    pub lines: Vec<String>,
    /// It already says when the machine stops by itself.
    pub stops: bool,
}

pub(super) struct Told<'a> {
    pub sheets: Vec<Sheet<'a>>,
    /// What does not belong to any machine of Aether.
    pub notes: Vec<String>,
}

/// The question to Google, on its way while the machines answer theirs.
pub(super) struct Asking(Option<JoinHandle<Result<Seen, String>>>);

impl Asking {
    /// Waits for it. `None` when nobody was asked.
    pub fn answer(self) -> Option<Result<Seen, String>> {
        self.0.map(|asked| asked.join().unwrap_or_else(|_| Err("la consulta a gcloud se cortó".into())))
    }
}

/// What was kept of a machine the last time that somebody could say it.
#[derive(Debug, Default, PartialEq)]
struct Kept { rented: Option<Rented>, usage: Option<(Usage, u64)>, contact_ms: Option<u64> }

/// Only who has a machine in Google asks Google.
pub(super) fn ask(db: &Store, known: &[Machine]) -> Asking {
    let known: Vec<Known> = together(known).iter().filter(|accounts| in_google(accounts))
        .map(|accounts| Known { host: accounts[0].host.clone(), last: kept(db, accounts).rented }).collect();
    if known.is_empty() { return Asking(None); }
    let runner = gcloud::runner_for(&db.dir);
    Asking(Some(thread::spawn(move || inventory::look(runner.as_ref(), &known))))
}

/// Whether each account answers and, if so, whether the machine is still in the start that was checked. The accounts of
/// one address answer the same: only the first one is asked.
pub(super) fn answers(db: &Store, known: &[Machine], request: &Transport<'_>) -> Vec<(String, Option<bool>)> {
    let mut asked: Vec<(&Machine, Option<bool>)> = Vec::new();
    for machine in known.iter().filter(|m| m.state == "active") {
        let same = asked.iter().find(|(first, _)| first.host == machine.host && first.port == machine.port).map(|(_, on)| *on);
        asked.push((machine, same.unwrap_or_else(|| equipos::answers(&db.dir, machine, request).ok())));
    }
    asked.into_iter().map(|(machine, on)| (machine.id.clone(), on)).collect()
}

/// What is known of each machine, before anybody writes or draws it.
struct Found<'a> {
    machines: Vec<(Vec<&'a Machine>, Vitals)>,
    others: Vec<Rented>,
    /// Why Google did not say it.
    refused: Option<String>,
}

/// `answers` says whether an account answered now, or `None` if it was not asked.
pub(super) fn now<'a>(
    db: &Store, known: &'a [Machine], asking: Asking, answers: &dyn Fn(&str) -> Option<bool>, request: &Transport<'_>, now: u64,
) -> Told<'a> {
    let Found { machines, others, refused } = found(db, known, asking.answer(), answers, request, now);
    let mut notes: Vec<String> = refused.map(|why| format!("Google no dijo si están encendidas: {why}.")).into_iter().collect();
    if !others.is_empty() { notes.push(unlinked(&others)); }
    Told { sheets: machines.into_iter().map(|(accounts, vitals)| vitals.sheet(db, accounts)).collect(), notes }
}

/// The same for the board, with the VMs of the person that Aether does not use, and whether Google did not say it.
pub(super) fn gears(
    db: &Store, known: &[Machine], google: Option<Result<Seen, String>>, answers: &dyn Fn(&str) -> Option<bool>, request: &Transport<'_>, now: u64,
) -> (Vec<Gear>, bool) {
    let Found { machines, others, refused } = found(db, known, google, answers, request, now);
    let linked = machines.iter().map(|(accounts, vitals)| vitals.gear(accounts));
    (linked.chain(others.iter().map(|vm| Gear { linked: false, ..rented(vm) })).collect(), refused.is_some())
}

/// The same from this PC alone: it asks nobody.
pub(super) fn last_gears(db: &Store, known: &[Machine], now: u64) -> Vec<Gear> {
    together(known).iter().map(|accounts| Vitals::before(db, accounts, now).gear(accounts)).collect()
}

fn found<'a>(
    db: &Store, known: &'a [Machine], google: Option<Result<Seen, String>>, answers: &dyn Fn(&str) -> Option<bool>, request: &Transport<'_>, now: u64,
) -> Found<'a> {
    let (mut linked, others, refused, asked) = match google {
        None => (Vec::new(), Vec::new(), None, false),
        Some(Err(why)) => (Vec::new(), Vec::new(), Some(why), false),
        Some(Ok(Seen { linked, others })) => (linked, others, None, true),
    };
    linked.reverse();
    let machines = together(known).into_iter().map(|accounts| {
        let rented = if in_google(&accounts) { linked.pop().flatten() } else { None };
        let heard: Vec<bool> = accounts.iter().filter_map(|m| answers(&m.id)).collect();
        let answered = (!heard.is_empty()).then(|| heard.contains(&true));
        let (usage, unmeasured) = match answered {
            Some(true) => measure(db, &accounts, answers, request),
            _ => (None, None),
        };
        let before = kept(db, &accounts);
        // A copy that could not be kept does not spoil the answer.
        let _ = keep(db, &accounts, rented.as_ref(), usage.as_ref(), (answered == Some(true)).then_some(now), now);
        let vitals = Vitals { missing: asked && in_google(&accounts) && rented.is_none(), rented, answered, usage, unmeasured, before, now };
        (accounts, vitals)
    }).collect();
    Found { machines, others, refused }
}

/// The same from this PC alone: it asks nobody.
pub(super) fn last<'a>(db: &Store, known: &'a [Machine], now: u64) -> Vec<Sheet<'a>> {
    together(known).into_iter().map(|accounts| Vitals::before(db, &accounts, now).sheet(db, accounts)).collect()
}

/// Each machine by the name that the person reads, which is the one of Google when it is known, with its accounts.
pub(super) fn named<'a>(db: &Store, known: &'a [Machine]) -> Vec<(String, Vec<&'a Machine>)> {
    together(known).into_iter().map(|accounts| (kept(db, &accounts).rented.map_or_else(|| accounts[0].id.clone(), |vm| vm.name), accounts)).collect()
}

/// What Google says now of one machine: `Some(Ok(None))` when it does not have it. `None` if it is not of Google.
pub(super) fn google_now(db: &Store, accounts: &[&Machine]) -> Option<Result<Option<Rented>, String>> {
    if !in_google(accounts) { return None; }
    let known = [Known { host: accounts[0].host.clone(), last: kept(db, accounts).rented }];
    Some(inventory::look(gcloud::runner_for(&db.dir).as_ref(), &known).map(|mut seen| seen.linked.pop().flatten()))
}

/// The accounts of one machine are the ones that are reached at the same address.
fn together(known: &[Machine]) -> Vec<Vec<&Machine>> {
    let mut all: Vec<Vec<&Machine>> = Vec::new();
    for machine in known {
        match all.iter_mut().find(|one| one[0].host == machine.host && one[0].port == machine.port) {
            Some(one) => one.push(machine),
            None => all.push(vec![machine]),
        }
    }
    all
}

fn in_google(accounts: &[&Machine]) -> bool { accounts.iter().any(|m| m.trust == MachineTrust::Google) }

/// The machine measures itself through the first account that knows how. Otherwise, why it was not measured.
fn measure(
    db: &Store, accounts: &[&Machine], answers: &dyn Fn(&str) -> Option<bool>, request: &Transport<'_>,
) -> (Option<Usage>, Option<Unmeasured>) {
    let able = accounts.iter().copied().find(|m| answers(&m.id) == Some(true) && machines::has_cap(&db.conn, &m.id, CAPABILITY).unwrap_or(false));
    let Some(machine) = able else {
        return (None, Some(if in_google(accounts) { Unmeasured::OldInCloud } else { Unmeasured::Old }));
    };
    let usage = request(&db.dir, machine, &json!({"op":CAPABILITY, "v":1, "rid":3})).ok()
        .filter(|answer| answer["ok"] == true && answer["result"]["machine"].as_str() == Some(machine.id.as_str()))
        .and_then(|answer| serde_json::from_value::<Usage>(answer["result"].clone()).ok())
        .map(|usage| Usage { os: usage.os.as_deref().map(|os| clean(os, 60)).filter(|os| !os.is_empty()), ..usage.checked() });
    let why = usage.is_none().then_some(Unmeasured::Failed);
    (usage, why)
}

fn unlinked(others: &[Rented]) -> String {
    let named: Vec<String> = others.iter().take(OTHERS)
        .map(|vm| format!("«{}» ({}, {}, {})", vm.name, vm.says(), vm.machine_type, vm.zone)).collect();
    let more = if others.len() > OTHERS { format!(" y {} más", others.len() - OTHERS) } else { String::new() };
    format!("En tu Google, sin vincular a Aether: {}{more}", named.join(", "))
}

fn kept(db: &Store, accounts: &[&Machine]) -> Kept {
    let mut all = Kept::default();
    for machine in accounts {
        // An older registry does not have the table, and what cannot be read is as if nobody had said it.
        let row = db.conn.query_row(
            "SELECT rented_json,usage_json,usage_ms,contact_ms FROM compute_machine_vitals WHERE machine_id=?1", [&machine.id],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?)),
        ).optional().ok().flatten();
        let (rented, usage, at, contact) = row.unwrap_or_default();
        let time = |at: Option<i64>| at.and_then(|at| u64::try_from(at).ok());
        all.rented = all.rented.or_else(|| serde_json::from_str(&rented?).ok());
        if let (Some(usage), Some(at)) = (usage.and_then(|text| serde_json::from_str::<Usage>(&text).ok()), time(at)) {
            if all.usage.as_ref().is_none_or(|(_, before)| *before < at) { all.usage = Some((usage, at)); }
        }
        // To check a machine is also to hear from it.
        all.contact_ms = all.contact_ms.max(time(contact)).max(machine.seen_ms);
    }
    all
}

fn keep(
    db: &Store, accounts: &[&Machine], rented: Option<&Rented>, usage: Option<&Usage>, contact: Option<u64>, now: u64,
) -> Result<(), String> {
    db.writable()?;
    let time = |at: u64| i64::try_from(at).ok();
    for machine in accounts {
        db.conn.execute(
            "INSERT INTO compute_machine_vitals(machine_id,rented_json,usage_json,usage_ms,contact_ms) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(machine_id) DO UPDATE SET rented_json=COALESCE(excluded.rented_json,rented_json),
               usage_json=COALESCE(excluded.usage_json,usage_json), usage_ms=COALESCE(excluded.usage_ms,usage_ms),
               contact_ms=COALESCE(excluded.contact_ms,contact_ms)",
            params![machine.id, rented.and_then(|vm| serde_json::to_string(vm).ok()), usage.and_then(|usage| serde_json::to_string(usage).ok()),
                usage.and_then(|_| time(now)), contact.and_then(time)],
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Everything that is known of one machine at this moment.
struct Vitals {
    /// What Google says now.
    rented: Option<Rented>,
    /// Google answered, and does not have it.
    missing: bool,
    /// Whether the machine answered now. `None` when it was not asked.
    answered: Option<bool>,
    usage: Option<Usage>,
    unmeasured: Option<Unmeasured>,
    before: Kept,
    now: u64,
}

impl Vitals {
    /// What this PC keeps, when nobody was asked.
    fn before(db: &Store, accounts: &[&Machine], now: u64) -> Self {
        Self { rented: None, missing: false, answered: None, usage: None, unmeasured: None, before: kept(db, accounts), now }
    }

    fn described(&self) -> Option<&Rented> { self.rented.as_ref().or(self.before.rented.as_ref()) }

    /// Google's own name or, without one, the ones of its accounts.
    fn name(&self, accounts: &[&Machine]) -> String {
        self.described().map_or_else(|| accounts.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", "), |vm| vm.name.clone())
    }

    /// Google gave it another address than the one that Aether has.
    fn moved(vm: &Rented, accounts: &[&Machine]) -> bool {
        vm.ip.as_deref().is_some_and(|ip| accounts.iter().all(|m| m.host != ip && m.host.parse::<IpAddr>().is_ok()))
    }

    /// The same facts as the sheet, for who draws them.
    fn gear(&self, accounts: &[&Machine]) -> Gear {
        let known = self.described().map(rented).unwrap_or_default();
        let (power, since_ms) = match (&self.rented, self.answered) {
            (_, Some(true)) => {
                let started = self.usage.as_ref().and_then(|usage| usage.up_ms).map(|up| self.now.saturating_sub(up));
                (Power::On, started.or_else(|| self.rented.as_ref().and_then(|vm| vm.started_ms)))
            }
            (Some(vm), Some(false)) if vm.is_on() => (if Self::moved(vm, accounts) { Power::Moved } else { Power::Deaf }, vm.started_ms),
            (Some(_), _) => (known.power, known.since_ms),
            (None, _) => (Power::Unknown, self.before.contact_ms),
        };
        let usage = self.usage.clone().map(|usage| (usage, self.now)).or_else(|| self.before.usage.clone());
        let own = usage.as_ref().map(|(usage, _)| usage);
        Gear {
            name: self.name(accounts), linked: true, power, since_ms,
            cpus: known.cpus.or(own.and_then(|own| own.cpus)),
            memory_mib: known.memory_mib.or(own.and_then(|own| own.memory_mib))
                .or_else(|| accounts.iter().find_map(|m| m.memory_mib.filter(|mib| *mib > 0))),
            disk_mib: known.disk_mib.or(own.and_then(|own| own.disk_mib)),
            unmeasured: self.unmeasured, usage, ..known
        }
    }

    fn sheet<'a>(self, db: &Store, accounts: Vec<&'a Machine>) -> Sheet<'a> {
        let described = self.described();
        let mut state = format!("«{}» · {}", self.name(&accounts), self.power(&accounts));
        let stops = self.usage.as_ref().and_then(|usage| usage.stops_ms).filter(|at| *at > self.now);
        if let Some(at) = stops { state.push_str(&format!(" · se apaga sola a las {}", db.clock(at))); }
        let mut lines = vec![state];
        if self.missing { lines.push("Google no la muestra: puede estar en otro proyecto, tener otra dirección o haberse borrado".into()); }
        lines.push(self.has(described, &accounts));
        if self.rented.as_ref().is_some_and(Rented::is_off) {
            lines.push("Apagada no usa CPU ni memoria, pero su disco puede seguir costando".into());
        }
        lines.extend(self.unmeasured.map(|why| match why {
            Unmeasured::Failed => "Uso: la máquina contestó, pero no pudo medirlo ahora".to_owned(),
            old => {
                let how = if old == Unmeasured::OldInCloud { "pide «actualiza la VM»" } else { "ejecuta otra vez el instalador en ella" };
                format!("Uso: el programa de Aether en la máquina es anterior a esta medida; {how} y aparecerá aquí")
            }
        }));
        match (&self.usage, &self.before.usage) {
            (Some(usage), _) => lines.push(format!("Uso ahora: {}", used(usage))),
            (None, Some((usage, at))) => lines.push(format!("Último uso medido, hace {}: {}", ago(self.now.saturating_sub(*at)), used(usage))),
            (None, None) if self.unmeasured.is_none() => lines.push("Uso: no se sabe; todavía no se ha medido".into()),
            (None, None) => {}
        }
        Sheet { accounts, lines, stops: stops.is_some() }
    }

    fn power(&self, accounts: &[&Machine]) -> String {
        let since = |at: Option<u64>| at.map(|at| self.now.saturating_sub(at));
        let lasting = |state: &str, time: Option<u64>| time.map_or_else(|| state.to_owned(), |time| format!("{state} desde hace {}", ago(time)));
        let started = self.rented.as_ref().and_then(|vm| vm.started_ms);
        match (&self.rented, self.answered) {
            // Who answers is on, whatever anybody else says.
            (_, Some(true)) => lasting("encendida", self.usage.as_ref().and_then(|usage| usage.up_ms).or_else(|| since(started))),
            (Some(vm), answered) if vm.is_on() => {
                let mut text = lasting("encendida", since(started));
                if answered == Some(false) {
                    text.push_str(if Self::moved(vm, accounts) { ", pero con otra dirección: pide «prepara la máquina de la nube» para volver a vincularla" }
                        else { ", pero no contesta a Aether" });
                }
                text
            }
            (Some(vm), _) => lasting(vm.says(), since(vm.stopped_ms).filter(|_| vm.is_off())),
            (None, answered) => {
                let contact = self.before.contact_ms.map_or_else(|| "nunca contestó".to_owned(),
                    |at| format!("contestó por última vez hace {}", ago(self.now.saturating_sub(at))));
                if answered.is_some() { format!("no contesta, y no se sabe si está encendida; {contact}") } else { format!("sin preguntarle ahora; {contact}") }
            }
        }
    }

    /// What was rented comes first; what the machine says of itself completes it.
    fn has(&self, vm: Option<&Rented>, accounts: &[&Machine]) -> String {
        let usage = self.usage.as_ref().or(self.before.usage.as_ref().map(|(usage, _)| usage));
        let cpus = vm.and_then(|vm| vm.cpus).or(usage.and_then(|usage| usage.cpus));
        let memory = vm.and_then(|vm| vm.memory_mib).or(usage.and_then(|usage| usage.memory_mib))
            .or_else(|| accounts.iter().find_map(|m| m.memory_mib.filter(|mib| *mib > 0)));
        let disk = vm.and_then(|vm| vm.disk_gb).map(|gb| gb.to_string()).or_else(|| Some(gb(usage?.disk_mib?)));
        let parts: Vec<String> = [
            vm.map(|vm| vm.machine_type.clone()).filter(|kind| kind != "unknown"),
            cpus.map(|n| format!("{n} vCPU")),
            memory.map(|mib| format!("{} GB de memoria", gb(mib))),
            disk.map(|size| format!("disco de {size} GB")),
            usage.and_then(|usage| usage.os.clone()),
            vm.map(|vm| vm.zone.clone()),
        ].into_iter().flatten().filter(|part| !part.is_empty()).collect();
        if parts.is_empty() { "Equipo: no se sabe todavía qué tiene".into() } else { format!("Equipo: {}", parts.join(" · ")) }
    }
}

/// What Google says of a VM, for who draws it.
fn rented(vm: &Rented) -> Gear {
    let (power, since_ms) = if vm.is_on() { (Power::On, vm.started_ms) }
        else if vm.is_off() { (Power::Off(vm.says()), vm.stopped_ms) }
        else { (Power::Changing(vm.says()), None) };
    Gear {
        name: vm.name.clone(), linked: true, power, since_ms,
        kind: Some(vm.machine_type.clone()).filter(|kind| kind != "unknown" && !kind.is_empty()),
        cpus: vm.cpus, memory_mib: vm.memory_mib, disk_mib: vm.disk_gb.map(|gb| gb.saturating_mul(1024)),
        usage: None, unmeasured: None,
    }
}

fn used(usage: &Usage) -> String {
    let of = |free: Option<u64>, whole: Option<u64>| free.zip(whole).and_then(|(free, whole)| Some((whole.checked_sub(free)?, whole)));
    let parts: Vec<String> = [
        usage.cpu_percent.map(|percent| format!("CPU {percent} %")),
        of(usage.memory_free_mib, usage.memory_mib)
            .map(|(used, whole)| format!("memoria {} de {} GB ({} %)", gb(used), gb(whole), used.saturating_mul(100) / whole.max(1))),
        of(usage.disk_free_mib, usage.disk_mib)
            .map(|(used, whole)| format!("disco {} de {} GB ({} GB libres)", gb(used), gb(whole), gb(whole - used))),
    ].into_iter().flatten().collect();
    if parts.is_empty() { "no se sabe".into() } else { parts.join(" · ") }
}

/// «31,3», «32», «0,5».
fn gb(mib: u64) -> String {
    let tenths = (mib.saturating_mul(10).saturating_add(512)) / 1024;
    if tenths % 10 == 0 || tenths >= 1000 { (tenths / 10).to_string() } else { format!("{},{}", tenths / 10, tenths % 10) }
}

fn ago(ms: u64) -> String {
    let (minutes, hours) = (ms / MINUTE, ms / (60 * MINUTE));
    match hours {
        0 if minutes == 0 => "menos de un minuto".into(),
        0 => format!("{minutes} min"),
        1..48 => format!("{hours} h {} min", minutes % 60),
        _ => format!("{} días", hours / 24),
    }
}
