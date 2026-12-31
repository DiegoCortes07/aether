use super::*;
use crate::aether::compute::{
    machines::Role,
    remote::tests::{fixture_with_trust, Temp},
    vm::gcloud::{inventory::tests::{vm as instance, Google}, TestGcloudScope},
};
use serde_json::Value;
use std::{cell::RefCell, sync::Arc};

const HOUR: u64 = 60 * MINUTE;
const NOW: u64 = 1_000 * HOUR;

/// One machine of Google, already checked, whose address Google knows.
fn rig(trust: MachineTrust) -> (Temp, Store, Vec<Machine>) {
    let (temp, store, _) = fixture_with_trust(Role::Build, "project", trust);
    store.conn.execute("UPDATE compute_machines SET host='35.1.2.3'", []).unwrap();
    let known = machines::list(&store.conn).unwrap();
    (temp, store, known)
}

fn able(store: &Store) { machines::record_caps(&store.conn, "lab", &[CAPABILITY.to_owned()]).unwrap(); }

fn measured() -> Usage {
    Usage { os: Some("Debian GNU/Linux 13".into()), cpus: Some(8), cpu_percent: Some(0), memory_mib: Some(32_099), memory_free_mib: Some(25_856),
        disk_mib: Some(100_352), disk_free_mib: Some(54_272), up_ms: Some(5 * HOUR), stops_ms: None }
}

fn says(result: Value) -> Result<Value, String> {
    let mut result = result;
    result["machine"] = json!("lab");
    Ok(json!({"rid":3, "ok":true, "result":result}))
}

/// What is shown when Google says that, the account answers or not and the machine measures that.
fn shown(store: &Store, known: &[Machine], google: Option<Google>, answered: Option<bool>, usage: Result<Value, String>, at: u64) -> (Vec<String>, Vec<String>) {
    let _scope = google.map(|google| TestGcloudScope::install(store.dir.parent().unwrap(), Arc::new(google)));
    let told = now(store, known, ask(store, known), &|_| answered, &|_, _, body| {
        assert_eq!((body["op"].as_str(), body["v"].as_u64()), (Some(CAPABILITY), Some(1)));
        usage.clone()
    }, at);
    assert_eq!(told.sheets.len(), 1);
    (told.sheets.into_iter().next().unwrap().lines, told.notes)
}

fn running() -> Google { Google::of(json!([instance("aether-lab", "RUNNING", Some("35.1.2.3"))])) }

#[test]
fn a_machine_that_measures_itself_is_shown_whole_and_a_real_zero_is_a_zero() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    able(&store);
    let (lines, notes) = shown(&store, &known, Some(running()), Some(true), says(json!(measured())), NOW);
    assert_eq!(lines, [
        "«aether-lab» · encendida desde hace 5 h 0 min",
        "Equipo: e2-standard-8 · 8 vCPU · 32 GB de memoria · disco de 120 GB · Debian GNU/Linux 13 · us-central1-f",
        "Uso ahora: CPU 0 % · memoria 6,1 de 31,3 GB (19 %) · disco 45 de 98 GB (53 GB libres)",
    ]);
    assert!(notes.is_empty());
}

#[test]
fn what_nobody_measured_is_unknown_and_says_what_to_do() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    // Its program does not know how: it is not even asked, because an older one would refuse the whole message.
    let (lines, _) = shown(&store, &known, Some(running()), Some(true), Err("asked".into()), NOW);
    assert!(lines[2].contains("pide «actualiza la VM»") && lines.len() == 3, "{lines:?}");
    able(&store);
    for bad in [Err("cut".into()), Ok(json!({"rid":3, "ok":false, "error":{"code":"denied", "reason":"state_changed"}})),
        Ok(json!({"rid":3, "ok":true, "result":{"machine":"other", "cpus":8}})), says(json!({"cpus":"eight"}))] {
        let (lines, _) = shown(&store, &known, Some(running()), Some(true), bad, NOW);
        assert_eq!(lines[2..], ["Uso: la máquina contestó, pero no pudo medirlo ahora"]);
    }
    // Part of it is said, and nothing is invented for the rest.
    let (lines, _) = shown(&store, &known, Some(running()), Some(true), says(json!({"memory_mib":32_099})), NOW);
    assert_eq!(lines[2..], ["Uso ahora: no se sabe"]);
    let (_temp, store, known) = rig(MachineTrust::Own);
    let (lines, notes) = shown(&store, &known, None, Some(true), Err("asked".into()), NOW);
    assert!(lines[0].starts_with("«lab» · encendida") && lines[1] == "Equipo: 15,5 GB de memoria", "{lines:?}");
    assert!(lines[2].contains("ejecuta otra vez el instalador") && notes.is_empty(), "nobody asks Google for a machine of its own: {lines:?} {notes:?}");
}

#[test]
fn off_or_out_of_reach_it_keeps_the_last_measurement_with_its_age() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    able(&store);
    shown(&store, &known, Some(running()), Some(true), says(json!(measured())), NOW);
    let later = NOW + 3 * HOUR + 12 * MINUTE;
    let off = || Google::of(json!([instance("aether-lab", "TERMINATED", None)]));
    let (lines, _) = shown(&store, &known, Some(off()), Some(false), Err("off".into()), later);
    assert!(lines[0].starts_with("«aether-lab» · apagada"), "{lines:?}");
    assert_eq!(lines[1], "Equipo: e2-standard-8 · 8 vCPU · 32 GB de memoria · disco de 120 GB · Debian GNU/Linux 13 · us-central1-f");
    assert_eq!(lines[2], "Apagada no usa CPU ni memoria, pero su disco puede seguir costando");
    assert!(lines[3].starts_with("Último uso medido, hace 3 h 12 min: CPU 0 %") && lines.len() == 4, "{lines:?}");

    // On for Google and silent for Aether is not off, and another address has its own explanation.
    let (lines, _) = shown(&store, &known, Some(running()), Some(false), Err("off".into()), later);
    assert!(lines[0].contains("encendida") && lines[0].ends_with("pero no contesta a Aether"), "{lines:?}");
    let moved = Google::of(json!([instance("aether-lab", "RUNNING", Some("35.9.9.9"))]));
    let (lines, _) = shown(&store, &known, Some(moved), Some(false), Err("off".into()), later);
    assert!(lines[0].contains("pero con otra dirección") && !lines.concat().contains("35.9"), "{lines:?}");

    // Without Google either, nobody can say whether it is on.
    let silent = Google::new(vec![("compute", Err("gcloud_not_found: nada".into()))]);
    let (lines, notes) = shown(&store, &known, Some(silent), Some(false), Err("off".into()), later);
    assert_eq!(lines[0], "«aether-lab» · no contesta, y no se sabe si está encendida; contestó por última vez hace 3 h 12 min");
    assert_eq!(notes, ["Google no dijo si están encendidas: en este PC no está instalado gcloud, el programa de Google."]);

    // And without asking anybody, only what this PC keeps.
    let sheets = last(&store, &known, NOW + 72 * HOUR);
    assert_eq!(sheets[0].lines[0], "«aether-lab» · sin preguntarle ahora; contestó por última vez hace 3 días");
    assert!(sheets[0].lines[2].starts_with("Último uso medido, hace 3 días: "), "{:?}", sheets[0].lines);
}

#[test]
fn a_vm_that_google_does_not_have_is_said_and_the_others_are_only_named() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    let others: Vec<Value> = (0..7).map(|n| instance(&format!("vm-{n}"), "TERMINATED", None)).collect();
    let (lines, notes) = shown(&store, &known, Some(Google::of(json!(others))), Some(false), Err("off".into()), NOW);
    assert!(lines[1].starts_with("Google no la muestra"), "{lines:?}");
    assert!(notes[0].contains("«vm-0» (apagada, e2-standard-8, us-central1-f)") && notes[0].ends_with(" y 2 más"), "{notes:?}");
}

#[test]
fn the_accounts_of_one_address_are_one_machine_and_are_measured_once() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    able(&store);
    let mut two = known.clone();
    two.push(Machine { id: "lab-agent".into(), user: "agent".into(), ..known[0].clone() });
    let asked = RefCell::new(Vec::new());
    let told = now(&store, &two, Asking(None), &|_| Some(true), &|_, machine, _| {
        asked.borrow_mut().push(machine.id.clone());
        says(json!({"stops_ms":NOW + HOUR, "cpu_percent":5}))
    }, NOW);
    assert_eq!((told.sheets.len(), told.sheets[0].accounts.len(), told.sheets[0].stops), (1, 2, true));
    assert_eq!(*asked.borrow(), ["lab"]);
    assert!(told.sheets[0].lines[0].contains("se apaga sola a las "), "{:?}", told.sheets[0].lines);
    drop(told);
    two[1].port = 2222;
    assert_eq!(last(&store, &two, NOW).len(), 2, "another door may be another machine");
}

#[test]
fn a_registry_without_the_table_knows_nothing_and_does_not_spoil_the_answer() {
    let (_temp, store, known) = rig(MachineTrust::Google);
    able(&store);
    shown(&store, &known, Some(running()), Some(true), says(json!(measured())), NOW);
    let accounts: Vec<&Machine> = known.iter().collect();
    assert!(kept(&store, &accounts).usage.is_some());
    store.conn.execute("DROP TABLE compute_machine_vitals", []).unwrap();
    assert_eq!(kept(&store, &accounts), Kept { contact_ms: known[0].seen_ms, ..Kept::default() });
    assert!(keep(&store, &accounts, None, None, Some(NOW), NOW).is_err());
    let (lines, _) = shown(&store, &known, Some(running()), Some(true), says(json!(measured())), NOW);
    assert!(lines[2].starts_with("Uso ahora: CPU 0 %"), "a copy that is not kept does not spoil the answer: {lines:?}");
}

#[test]
fn sizes_and_ages_are_read_as_people_say_them() {
    assert_eq!([gb(0), gb(512), gb(8_192), gb(32_099), gb(512_300)], ["0", "0,5", "8", "31,3", "500"]);
    assert_eq!([ago(0), ago(59_999), ago(MINUTE), ago(61 * MINUTE), ago(47 * HOUR), ago(48 * HOUR)],
        ["menos de un minuto", "menos de un minuto", "1 min", "1 h 1 min", "47 h 0 min", "2 días"]);
}
