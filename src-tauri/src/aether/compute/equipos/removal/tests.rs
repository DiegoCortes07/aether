use super::super::command_with_transport;
use crate::aether::compute::{
    machines::{self, Machine, MachineTrust, Probe, Role},
    store::Store,
};
use aether_run::agent::{AgentSpec, PROFILE_CODEX};
use serde_json::json;
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("compute-equipment-removal-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn key(fill: u8) -> String {
    let mut blob = Vec::new();
    blob.extend_from_slice(&(b"ssh-ed25519".len() as u32).to_be_bytes());
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&32u32.to_be_bytes());
    blob.extend(std::iter::repeat(fill).take(32));
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

fn fixture() -> (Temp, Store, Machine, String) {
    let temp = Temp::new();
    let mut store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    let project = store.project("test-repo").unwrap();
    let identity = temp.0.join("private-identity-ref").to_string_lossy().into_owned();
    let machine = machines::begin_pairing(&store.conn, "lab-1", "linux.example", "builder", 22,
        MachineTrust::Own, &key(7), Some(&identity), 10).unwrap();
    let active = machines::record_probe(&store.conn, &machine.id, &Probe {
        host_key: key(7), role: Some(Role::Build), projects: vec![project.clone()], linux: true,
        x64: true, systemd_persistent: true, memory_mib: 8192, tools: vec!["cargo".into()],
        state_id: "a".repeat(64), boot_id: "b".repeat(64), stops_ms: None,
    }, 11).unwrap();
    (temp, store, active, project)
}

fn add_proposal(store: &mut Store, project: &str, machine: &str, id: &str, now: u64) {
    let spec = AgentSpec::new(id, project, &"b".repeat(40), machine, PROFILE_CODEX, "offline fixture", now + 300_000).unwrap();
    store.propose(spec.run, json!({"machine":machine}), now, now + 60_000).unwrap();
}

fn command(store: &mut Store, args: &str, now: u64) -> Result<String, String> {
    let transport = |_: &std::path::Path, _: &Machine, _: &serde_json::Value| -> Result<serde_json::Value, String> {
        panic!("baja must not call the transport")
    };
    command_with_transport(store, None, args, now, &transport)
}

#[test]
fn public_equipos_baja_preview_is_local_truthful_and_copyable() {
    let (_temp, mut store, machine, _project) = fixture();
    let output = command(&mut store, &format!("baja {}", machine.id), 20).unwrap();
    assert!(output.contains("No se consultaron la VM, la cuenta ni la facturación"));
    assert!(output.contains("rol Build"));
    assert!(output.contains("referencia local de clave"));
    assert!(output.contains("Permisos locales"));
    assert!(output.contains("espejos, carpetas de trabajo y artefactos"));
    assert!(output.contains(&format!("/equipos baja {} confirmar {} {}", machine.id, machine.revision, machine.fingerprint)));
    assert!(!output.contains("private-identity-ref"));
    assert_eq!(machines::get(&store.conn, &machine.id).unwrap().unwrap().state, "active");
}

#[test]
fn public_confirmation_resumes_durable_removing_state_without_second_begin() {
    let (_temp, mut store, machine, _project) = fixture();
    let removing = machines::begin_removal(&store.conn, &machine.id, machine.revision, 21).unwrap();
    let output = command(&mut store, &format!("baja {} confirmar {} {}", machine.id, removing.revision, machine.fingerprint), 22).unwrap();
    let removed = machines::get(&store.conn, &machine.id).unwrap().unwrap();
    assert_eq!(removed.state, "removed");
    assert_eq!(removed.revision, removing.revision + 1);
    assert!(output.contains("Registro local retirado"));
    assert!(output.contains("No se tocó la VM, la cuenta, la clave ni los archivos remotos"));
}

#[test]
fn unissued_proposals_do_not_trap_a_machine_in_removing_state() {
    let (_temp, mut store, machine, project) = fixture();
    add_proposal(&mut store, &project, &machine.id, "ffffffffffffffffffffffffffffffff", 101);
    let output = command(&mut store, &format!("baja {} confirmar {} {}", machine.id, machine.revision, machine.fingerprint), 102).unwrap();
    assert!(output.contains("Registro local retirado"));
    assert_eq!(machines::get(&store.conn, &machine.id).unwrap().unwrap().state, "removed");
}

#[test]
fn unresolved_machine_job_beyond_terminal_history_window_blocks_confirmation() {
    let (_temp, mut store, machine, project) = fixture();
    let first = "00000000000000000000000000000001";
    add_proposal(&mut store, &project, &machine.id, first, 100);
    let live = store.lookup(&project, first).unwrap();
    store.claim(&live, live.challenge(), "test", 101).unwrap();
    for serial in 2..=61 {
        let id = format!("{serial:032x}");
        add_proposal(&mut store, &project, "other-machine", &id, 100 + serial);
        let old = store.lookup(&project, &id).unwrap();
        store.request_stop(&old, 101 + serial).unwrap();
    }
    let preview = command(&mut store, &format!("baja {}", machine.id), 200).unwrap();
    assert!(preview.contains(first) && !preview.contains(" confirmar "));
    let result = command(&mut store, &format!("baja {} confirmar {} {}", machine.id, machine.revision, machine.fingerprint), 200);
    assert!(result.unwrap_err().contains("trabajos sin cerrar"));
    assert_eq!(machines::get(&store.conn, &machine.id).unwrap().unwrap().state, "active");
}

#[test]
fn final_transition_checks_unresolved_work_in_the_removal_transaction() {
    let (_temp, mut store, machine, project) = fixture();
    let removing = machines::begin_removal(&store.conn, &machine.id, machine.revision, 100).unwrap();
    add_proposal(&mut store, &project, &machine.id, "ffffffffffffffffffffffffffffffff", 101);
    // Simulate an already-offered row visible during recovery without launching anything.
    let draft = store.lookup(&project, "ffffffffffffffffffffffffffffffff").unwrap();
    store.claim(&draft, draft.challenge(), "test", 102).unwrap();
    let blocked = machines::finish_removal(&store.conn, &machine.id, removing.revision, 102);
    assert!(blocked.unwrap_err().contains("trabajo pendiente"));
    assert_eq!(machines::get(&store.conn, &machine.id).unwrap().unwrap().state, "removing");
}
