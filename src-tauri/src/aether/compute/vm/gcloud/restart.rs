//! A Google power cycle is separate from installation and from permission to submit a job.
use super::*;
use crate::aether::compute::{
    remote::{self, DeadlineShortage},
    store::{self, History, Phase},
};
use crate::collector::now_ms;

#[derive(Clone, Debug, PartialEq, Eq)]
struct AliasPin {
    id: String,
    user: String,
    revision: u64,
    fingerprint: String,
    boot_id: Option<String>,
}

#[derive(Clone)]
pub(in crate::aether::compute) struct RestartPlan {
    vm: GceVm,
    account: String,
    pub machine: String,
    aliases: Vec<AliasPin>,
    shortage: Option<DeadlineShortage>,
}

impl RestartPlan {
    pub fn lock(&self) -> String { format!("vm:{}:{}", self.vm.project, self.vm.name) }

    pub fn summary(&self) -> String {
        format!("detener e iniciar la VM compartida «{}» ({}/{})", self.vm.name, self.vm.project, self.vm.zone)
    }

    fn accounts(&self) -> String {
        self.aliases.iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(", ")
    }

    pub fn details(&self, task: Option<&str>) -> String {
        let mut text = format!(
            "VM compartida: proyecto {}, zona {}, instancia {}. Cuenta gcloud: {}. Alias afectados: {}.",
            self.vm.project, self.vm.zone, self.vm.name, self.account, self.accounts(),
        );
        if let Some(short) = &self.shortage {
            text.push_str(&format!(" Quedan {} minutos útiles y hacen falta {}.", short.left_mins, short.needed_mins));
        }
        text.push_str(" Si aceptas, se detendrá y volverá a iniciar la VM. Cualquier trabajo activo se interrumpiría y la IP efímera podría cambiar.");
        if let Some(task) = task {
            text.push_str(&format!(" Trabajo que se retomará con otra confirmación, tras comprobar el arranque: {task}."));
        }
        text
    }
}

pub(in crate::aether::compute) fn prepare_restart(db: &Store, shortage: DeadlineShortage,
    runner: &dyn GcloudRunner) -> Result<RestartPlan, String> {
    let alias = shortage.machine.clone();
    prepare(db, &alias, Some(shortage), runner)
}

pub(in crate::aether::compute) fn requested_restart(db: &Store, alias: &str,
    runner: &dyn GcloudRunner) -> Result<RestartPlan, String> {
    prepare(db, alias, None, runner)
}

fn prepare(db: &Store, alias: &str, shortage: Option<DeadlineShortage>,
    runner: &dyn GcloudRunner) -> Result<RestartPlan, String> {
    db.writable()?;
    let selected = machines::get(&db.conn, alias)?.ok_or("desapareció el alias seleccionado")?;
    if selected.trust != MachineTrust::Google || selected.state != "active" {
        return Err("solo puedo reiniciar una cuenta activa ya vinculada a Google Cloud".into());
    }
    let Discovery::Found { account, project, vms } = discover(runner) else {
        return Err("No pude verificar la cuenta, el proyecto y la VM de Google Cloud; no se ofrecerá reiniciarla".into());
    };
    if !account.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b)) {
        return Err("no pude validar la cuenta de Google Cloud".into());
    }
    let mut matched = vms.into_iter().filter(|vm| vm.project == project && vm.nat_ip.as_ref() == Some(&selected.host));
    let (Some(vm), None) = (matched.next(), matched.next()) else {
        return Err("no pude identificar una única VM de Google Cloud para el alias seleccionado".into());
    };
    if !safe_gcp_token(&vm.project) || !safe_gcp_token(&vm.zone) || !safe_gcp_token(&vm.name) || !vm.is_running() {
        return Err("la identidad o el estado de la VM cambió; vuelve a comprobarla antes de pedir un reinicio".into());
    }
    let mut aliases = Vec::new();
    for m in matching_registered(db, &vm, None)? {
        if m.trust != MachineTrust::Google || m.state != "active"
            || !machines::endpoint_ok(&m.host, &m.user, m.port)
            || m.identity_file.as_deref().is_none_or(|path| !machines::identity_ok(path))
            || !machines::valid_fingerprint(&m.fingerprint)
            || m.pinned_host_key.is_empty()
        {
            return Err(format!("la cuenta registrada «{}» no tiene una identidad SSH fijada y activa; no se detendrá la VM", m.id));
        }
        aliases.push(AliasPin { id: m.id, user: m.user, revision: m.revision, fingerprint: m.fingerprint, boot_id: m.boot_id });
    }
    aliases.sort_by(|a, b| a.id.cmp(&b.id));
    if !aliases.iter().any(|a| a.id == alias) {
        return Err("el alias que pidió el trabajo no coincide con las cuentas vinculadas a la VM".into());
    }
    if let Some(short) = &shortage {
        let fresh = remote::shortage(&db.conn, alias, now_ms(), short.needed_mins)?;
        if fresh.is_none_or(|fresh| fresh.stops_ms != short.stops_ms) {
            return Err("cambió el plazo útil desde la comprobación; vuelve a pedir el trabajo".into());
        }
    }
    ensure_idle(db, &aliases)?;
    Ok(RestartPlan { vm, account, machine: alias.into(), aliases, shortage })
}

fn ensure_idle(db: &Store, aliases: &[AliasPin]) -> Result<(), String> {
    for record in db.history(None, History::All)? {
        if record.phase == Phase::Ended || (record.phase == Phase::Proposed && record.plan.expires_ms <= now_ms()) { continue; }
        let id = &record.plan.run.destination;
        if aliases.iter().any(|a| a.id == *id) {
            return Err(format!("la VM comparte el alias «{id}» con un trabajo sin cerrar; no se detendrá"));
        }
    }
    Ok(())
}

// A job launched from elsewhere need not appear in the local registry. Only ask for
// process names on the confirmed accounts, never arguments, and never send them to the model.
fn check_users(plan: &RestartPlan, runner: &dyn GcloudRunner) -> Result<(), String> {
    // Each username passed machines::endpoint_ok before it entered the card.
    let users = plan.aliases.iter().map(|a| a.user.as_str()).collect::<Vec<_>>().join(",");
    let args = gcloud_ssh_args(&plan.vm, &format!("ps -u {users} -o comm=AETHER_JOBS"))?;
    let (code, output, _) = runner.run(&args, None, DISCOVER_TIMEOUT)?;
    if code != 0 && !(code == 1 && output.trim() == "AETHER_JOBS") {
        return Err("no pude verificar la actividad de las cuentas de la VM; no se detendrá".into());
    }
    if output.lines().next().map(str::trim) != Some("AETHER_JOBS") || output.lines().map(str::trim).any(|line| !matches!(line,
        "" | "AETHER_JOBS" | "systemd" | "(sd-pam)" | "dbus-daemon")) {
        return Err("hay procesos activos en las cuentas de la VM; no se detendrá".into());
    }
    Ok(())
}

/// Pin the account as well as project and zone, even if another window switches gcloud profiles.
struct Scoped<'a> { account: &'a str, runner: &'a dyn GcloudRunner }

impl GcloudRunner for Scoped<'_> {
    fn run(&self, args: &[String], input: Option<&[u8]>, timeout: Duration) -> Result<(i32, String, String), String> {
        if args.first().is_none_or(|arg| arg != "compute") { return self.runner.run(args, input, timeout); }
        let mut args = args.to_vec();
        args.push(format!("--account={}", self.account));
        self.runner.run(&args, input, timeout)
    }
}

pub(in crate::aether::compute) fn execute_restart(
    db: &mut Store, plan: &RestartPlan, io: &Io<'_>, runner: &dyn GcloudRunner,
) -> Result<String, String> {
    let _leases = plan.aliases.iter().map(|a| store::power_lease(&db.dir, &a.id)).collect::<Result<Vec<_>,_>>()?;
    let fresh = prepare(db, &plan.machine, plan.shortage.clone(), runner)?;
    if fresh.account != plan.account || fresh.vm != plan.vm || fresh.aliases != plan.aliases {
        return Err("cambió la identidad, el plazo o una cuenta vinculada desde la confirmación; no se detuvo la VM".into());
    }
    let vm = &plan.vm;
    let runner = &Scoped { account: &plan.account, runner };
    (io.say)("comprobando la actividad de las cuentas vinculadas");
    // A stale public IP alone is never evidence that this is still the same VM.
    // Check every pinned SSH endpoint without registering another observation.
    for alias in &plan.aliases {
        let m = machines::get(&db.conn, &alias.id)?.ok_or("desapareció la cuenta vinculada")?;
        if m.revision != alias.revision { return Err("la cuenta cambió durante la comprobación".into()); }
        let hello = (io.request)(&db.dir, &m, &serde_json::json!({"op":"hello","v":1,"rid":1}))?;
        let state = equipos::check_hello(&hello, 1, &m.id)?;
        if m.state_id.as_ref() != Some(&state.state_id) || alias.boot_id.as_ref() != Some(&state.boot_id) {
            return Err(format!("cambió la sesión de «{}»; comprueba el estado antes de reiniciar", alias.id));
        }
    }
    check_users(plan, runner)?;
    ensure_idle(db, &plan.aliases)?;
    (io.say)("deteniendo la VM");
    let stop_args = vec!["compute".into(), "instances".into(), "stop".into(), vm.name.clone(),
        format!("--zone={}", vm.zone), format!("--project={}", vm.project), "--quiet".into()];
    let (code, out, err) = runner.run(&stop_args, None, STOP_TIMEOUT)?;
    if code != 0 { return Err(format!("gcloud no pudo detener «{}»: {}", vm.name, brief_err(&err, &out))); }
    let describe = vec!["compute".into(), "instances".into(), "describe".into(), vm.name.clone(),
        format!("--zone={}", vm.zone), format!("--project={}", vm.project), "--format=json".into(), "--quiet".into()];
    let mut attempt = 0;
    let stopped = loop {
        let (code, out, err) = runner.run(&describe, None, DISCOVER_TIMEOUT)?;
        if code == 0 {
            if let Some(current) = serde_json::from_str::<Value>(&out).ok().and_then(|v| parse_instance_value(&v, &vm.project)) {
                if current.name != vm.name || current.zone != vm.zone {
                    return Err("cambió la instancia durante la detención; no se intentó volver a iniciarla".into());
                }
                if current.status.eq_ignore_ascii_case("TERMINATED") { break current; }
            }
        }
        if attempt == 29 { return Err(format!("no se confirmó que «{}» quedara TERMINATED: {}", vm.name, brief_err(&err, &out))); }
        if !(io.wait)(Duration::from_secs(3)) { return Err("espera de detención cancelada; no se intentó volver a iniciar la VM".into()); }
        attempt += 1;
    };

    let started = start_and_wait_vm(&stopped, io, runner)?;
    if started.name != vm.name || started.zone != vm.zone {
        return Err("no se pudo confirmar la identidad de la VM tras el arranque".into());
    }
    let new_ip = started.nat_ip.as_deref().ok_or("la VM inició sin una IP accesible")?;
    if vm.nat_ip.as_deref() != Some(new_ip) {
        // A normal installer may replace old holders of the new address. A power
        // approval cannot, so only move the exact aliases, atomically, with the original pin.
        let args = gcloud_ssh_args(&started, "cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub")?;
        let (code, output, _) = runner.run(&args, None, DISCOVER_TIMEOUT)?;
        let pin = output.lines().map(str::trim).find(|l| l.starts_with("ssh-ed25519 "));
        let (_, fingerprint) = pin.and_then(|key| machines::parse_pin(key).ok())
            .filter(|(_, fp)| code == 0 && plan.aliases.iter().all(|a| a.fingerprint == *fp))
            .ok_or("cambió la IP y no se pudo verificar la clave original de la VM")?;
        let aliases = plan.aliases.iter().map(|a| (a.id.as_str(), a.revision)).collect::<Vec<_>>();
        machines::relocate(&db.conn, &aliases, &fingerprint, vm.nat_ip.as_deref().unwrap_or_default(), new_ip)?;
    }
    for alias in &plan.aliases {
        let checked = check_after_boot(db, alias, new_ip, io)?;
        if checked.machine.fingerprint != alias.fingerprint || checked.machine.boot_id.is_none()
            || checked.machine.boot_id == alias.boot_id || machines::stops_ms(&db.conn, &alias.id)?.is_none() {
            return Err(format!("no se pudo verificar el nuevo arranque y su autoapagado en «{}»", alias.id));
        }
        let needed = plan.shortage.as_ref().map_or(1, |short| short.needed_mins);
        let now = (io.now)();
        remote::deadline(&db.conn, &alias.id, now, now.saturating_add(4 * 60 * 60 * 1000), needed)
            .map_err(|e| format!("la VM inició, pero el plazo útil todavía es insuficiente para «{}»: {e}", alias.id))?;
    }
    let next = if plan.shortage.is_some() { " No se lanzó el trabajo. La propuesta de lanzamiento requiere otra confirmación." } else { "" };
    Ok(format!("La VM {} quedó iniciada; comprobé SSH, las identidades fijadas y el autoapagado de {}.{next}", started.name, plan.accounts()))
}

/// The admin account may be reachable before aether-node serves all linked users.
/// Retry only a lost *read*, with a new clock sample. Never repeat a power action,
/// a job, a denied request, a key mismatch, or a malformed node response.
fn check_after_boot(db: &Store, alias: &AliasPin, ip: &str, io: &Io<'_>) -> Result<equipos::Checked, String> {
    use crate::aether::compute::ssh::{TRANSPORT_FAILED, TRANSPORT_TIMEOUT};
    let mut retries = 0;
    loop {
        let current = machines::get(&db.conn, &alias.id)?.ok_or_else(|| format!("desapareció la cuenta «{}»", alias.id))?;
        if current.host != ip || current.fingerprint != alias.fingerprint || current.user != alias.user
            || current.trust != MachineTrust::Google || current.state != "active" {
            return Err(format!("cambió el pin o la identidad de «{}» al arrancar; no se lanzó el trabajo", alias.id));
        }
        let lost_read = std::cell::Cell::new(false);
        let result = equipos::check(db, &current, (io.now)(), &|dir, machine, body| {
            let reply = (io.request)(dir, machine, body);
            if matches!(body["op"].as_str(), Some("hello" | "probe"))
                && matches!(reply.as_ref().err().map(String::as_str), Some(TRANSPORT_FAILED | TRANSPORT_TIMEOUT)) {
                lost_read.set(true);
            }
            reply
        });
        match result {
            Ok(checked) => return Ok(checked),
            Err(why) if !lost_read.get() || retries >= 4 => return Err(format!(
                "la VM ya arrancó, pero no pude comprobar «{}»: {why}. Comprueba su estado sin reiniciarla de nuevo", alias.id)),
            Err(_) => {
                (io.say)(&format!("esperando a que la cuenta «{}» responda tras el arranque", alias.id));
                if !(io.wait)(Duration::from_secs(4)) { return Err("la VM arrancó; se canceló la comprobación de sus cuentas".into()); }
                retries += 1;
            }
        }
    }
}
