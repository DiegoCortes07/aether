use super::*;
use crate::aether::compute::{machines, spending};
use crate::aether::compute::store::Store;
use std::path::PathBuf;

fn pin() -> String {
    format!("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI{}", "A".repeat(43))
}

fn setup() -> (Store, Machine) {
    let conn = Connection::open_in_memory().unwrap();
    machines::initialize(&conn).unwrap();
    spending::initialize(&conn).unwrap();
    let identity = if cfg!(windows) { "C:/operator/.ssh/aether" } else { "/home/operator/.ssh/aether" };
    let paired = machines::begin_pairing(
        &conn, "lab", "vm.example", "builder", 2222, MachineTrust::Google,
        &pin(), Some(identity), 10,
    ).unwrap();
    conn.execute(
        "UPDATE compute_machines SET state='active',observed_fingerprint=fingerprint,
         linux=1,x64=1,systemd_persistent=1,memory_mib=4096,revision=2,seen_ms=11
         WHERE machine_id='lab'", [],
    ).unwrap();
    conn.execute(
        "INSERT INTO compute_spend_manual_google
         (alias,revision,cutoff_ms,vm_state,disks_state,ip_state,billing_state,reviewed_ms,closed,changed_ms)
         VALUES('vm-ledger',1,9000,'running','active','reserved','open',12,0,12)", [],
    ).unwrap();
    let machine = machines::get(&conn, &paired.id).unwrap().unwrap();
    (Store { conn, dir: PathBuf::new(), read_only: false }, machine)
}

#[test]
fn existing_manual_create_preview_and_confirmation_stay_available() {
    let (mut store, _) = setup();
    let words = ["manual", "crear", "second-vm", "+2h"];
    let preview = super::super::command(&mut store, &words, 100).unwrap();
    assert!(preview.contains("Registro manual de second-vm"));
    let confirmation = preview.lines().last().unwrap();
    assert!(confirmation.starts_with("/gasto manual confirmar crear second-vm 0 "));
}

fn confirm_link(store: &mut Store, machine: &Machine) -> String {
    let preview = preview(&store.conn, &["manual", "vincular", "vm-ledger", "1", &machine.id], 20).unwrap();
    let command = preview.lines().last().unwrap();
    assert!(command.starts_with("/gasto manual confirmar vincular "));
    let args = command.strip_prefix("/gasto ").unwrap();
    let words: Vec<_> = args.split_whitespace().collect();
    super::super::command(store, &words, 20).unwrap()
}

#[test]
fn explicit_link_is_digest_bound_and_returns_only_the_matching_reviewed_window() {
    let (mut store, machine) = setup();
    let result = confirm_link(&mut store, &machine);
    assert!(result.contains("revisión 1"));
    let window = google_window(&store.conn, &machine, 8_000).unwrap();
    assert_eq!(window, GoogleWindow { alias: "vm-ledger".into(), revision: 1, cutoff_ms: 9_000 });
    let report = spending::command(&mut store, "manual lista", 21).unwrap();
    assert!(report.contains("vínculo lab") && !report.contains("vm.example") && !report.contains("builder"));
    assert!(report.contains("/gasto manual vinculos"));
    assert!(google_window(&store.conn, &machine, 9_001).is_err());
}

#[test]
fn public_preview_rejects_a_link_cutoff_at_or_before_current_time() {
    let (mut store, _) = setup();
    assert!(spending::command(&mut store, "manual vincular vm-ledger 1 lab", 8_999).is_ok());
    assert!(spending::command(&mut store, "manual vincular vm-ledger 1 lab", 9_000).is_err());
}

#[test]
fn binding_history_is_bounded_redacted_and_labels_old_revisions() {
    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    spending::command(&mut store, "manual confirmar revisar vm-ledger 1 12000 running active reserved open", 30).unwrap();

    let report = spending::command(&mut store, "manual vinculos vm-ledger", 31).unwrap();
    assert!(report.contains("revisión actual 2"));
    assert!(report.contains("revisión anterior 1"));
    assert!(report.contains("equipo lab · revisión de equipo 2"));
    assert!(report.contains("huella pública validada"));
    assert!(!report.contains("vm.example") && !report.contains("builder"));

    store.conn.execute("UPDATE compute_machines SET revision=revision+1 WHERE machine_id='lab'", []).unwrap();
    let report = spending::command(&mut store, "manual vinculos vm-ledger", 32).unwrap();
    assert!(report.contains("revisión de equipo anterior"));
    assert!(report.contains("/equipos muestra"));
    assert!(!report.contains("huella pública validada"));

    store.conn.execute("DELETE FROM compute_machines WHERE machine_id='lab'", []).unwrap();
    let report = spending::command(&mut store, "manual vinculos vm-ledger", 33).unwrap();
    assert!(report.contains("alias ya no registrado"));
    assert!(!report.contains("huella pública validada"));
}

#[test]
fn binding_history_explains_missing_optional_link_table_without_recreating_it() {
    let (mut store, _) = setup();
    store.conn.execute("DROP TABLE compute_spend_manual_google_links", []).unwrap();
    let report = spending::command(&mut store, "manual vinculos vm-ledger", 31).unwrap();
    assert!(report.contains("no tiene historial de vínculos"));
    assert!(report.contains("/equipos muestra"));
    let exists: bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_spend_manual_google_links')",
        [], |row| row.get(0),
    ).unwrap();
    assert!(!exists);
}

#[test]
fn history_shows_only_the_latest_sixteen_registered_links() {
    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    for rev in 3..=18 {
        store.conn.execute("UPDATE compute_machines SET revision=?1 WHERE machine_id='lab'", [rev]).unwrap();
        let next = machines::get(&store.conn, "lab").unwrap().unwrap();
        confirm_link(&mut store, &next);
    }
    let report = spending::command(&mut store, "manual vinculos vm-ledger", 40).unwrap();
    assert_eq!(report.matches("· equipo lab ·").count(), 16);
    assert!(report.contains("16 vínculos") && report.contains("revisión de equipo 18 ·"));
    assert!(!report.contains("revisión de equipo 2 ·"));
}

#[test]
fn changed_machine_or_manual_revision_invalidates_the_link() {
    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    store.conn.execute("UPDATE compute_machines SET revision=revision+1 WHERE machine_id='lab'", []).unwrap();
    let current = machines::get(&store.conn, "lab").unwrap().unwrap();
    assert!(google_window(&store.conn, &machine, 8_000).is_err());
    assert!(google_window(&store.conn, &current, 8_000).is_err());

    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    store.conn.execute("UPDATE compute_spend_manual_google SET revision=2 WHERE alias='vm-ledger'", []).unwrap();
    assert!(google_window(&store.conn, &machine, 8_000).is_err());
}

#[test]
fn closed_or_unreviewed_obligation_cannot_be_linked_or_used() {
    let (mut store, machine) = setup();
    store.conn.execute("UPDATE compute_spend_manual_google SET reviewed_ms=NULL WHERE alias='vm-ledger'", []).unwrap();
    assert!(preview(&store.conn, &["manual", "vincular", "vm-ledger", "1", "lab"], 20).is_err());
    store.conn.execute("UPDATE compute_spend_manual_google SET reviewed_ms=12,closed=1 WHERE alias='vm-ledger'", []).unwrap();
    assert!(preview(&store.conn, &["manual", "vincular", "vm-ledger", "1", "lab"], 20).is_err());
    assert!(google_window(&store.conn, &machine, 8_000).is_err());
}

#[test]
fn one_declaration_cannot_cover_a_different_host_but_can_cover_a_second_account_on_same_pin() {
    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    let _paired = machines::begin_pairing(
        &store.conn, "lab-agent", "vm.example", "agent", 2222, MachineTrust::Google,
        &pin(), None, 30,
    ).unwrap();
    store.conn.execute(
        "UPDATE compute_machines SET state='active',observed_fingerprint=fingerprint,revision=2 WHERE machine_id='lab-agent'", [],
    ).unwrap();
    let same_host = machines::get(&store.conn, "lab-agent").unwrap().unwrap();
    confirm_link(&mut store, &same_host);
    assert_eq!(google_window(&store.conn, &same_host, 8_000).unwrap().alias, "vm-ledger");
    let other_host = machines::begin_pairing(
        &store.conn, "lab-other", "other.example", "builder", 2222, MachineTrust::Google,
        &pin(), None, 30,
    ).unwrap();
    store.conn.execute(
        "UPDATE compute_machines SET state='active',observed_fingerprint=fingerprint,revision=2 WHERE machine_id='lab-other'", [],
    ).unwrap();
    assert!(preview(&store.conn, &["manual", "vincular", "vm-ledger", "1", &other_host.id], 20).is_err());

    spending::command(&mut store, "manual confirmar crear second 0 12000 running active reserved open", 20).unwrap();
    spending::command(&mut store, "manual confirmar revisar second 1 12000 running active reserved open", 21).unwrap();
    let blocked = spending::command(&mut store, "manual vincular second 2 lab", 22).unwrap_err();
    assert!(blocked.contains("no se reasignó") && blocked.contains("no se cerró ningún registro"));
}

#[test]
fn edited_confirmation_digest_and_stale_endpoint_pin_never_create_a_link() {
    let (mut store, _machine) = setup();
    let words = ["manual", "confirmar", "vincular", "vm-ledger", "1", "lab", "2", &"0".repeat(64)];
    assert!(super::super::command(&mut store, &words, 20).is_err());
    let count: i64 = store.conn.query_row("SELECT count(*) FROM compute_spend_manual_google_links", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 0);

    let (mut store, machine) = setup();
    confirm_link(&mut store, &machine);
    store.conn.execute("UPDATE compute_machines SET fingerprint='SHA256:changed',observed_fingerprint='SHA256:changed',revision=revision+1 WHERE machine_id='lab'", []).unwrap();
    let changed = machines::get(&store.conn, "lab").unwrap().unwrap();
    assert!(google_window(&store.conn, &changed, 8_000).is_err());
}

#[test]
fn expired_confirmation_damaged_receipt_or_a_second_open_declaration_cannot_authorize_work() {
    let (mut store, m) = setup();
    let draft = preview(&store.conn, &["manual", "vincular", "vm-ledger", "1", "lab"], 20).unwrap();
    let command = draft.lines().last().unwrap().strip_prefix("/gasto ").unwrap();
    assert!(spending::command(&mut store, command, 9_000).is_err());
    confirm_link(&mut store, &m);
    store.conn.execute("UPDATE compute_spend_manual_google_links SET confirmation_sha=?1", ["0".repeat(64)]).unwrap();
    assert!(google_window(&store.conn, &m, 8_000).is_err());

    spending::command(&mut store, "manual confirmar crear otra 0 9000 running active reserved open", 21).unwrap();
    spending::command(&mut store, "manual confirmar revisar otra 1 9000 running active reserved open", 22).unwrap();
    store.conn.execute("UPDATE compute_machines SET revision=revision+1 WHERE machine_id='lab'", []).unwrap();
    assert!(spending::command(&mut store, "manual vincular otra 2 lab", 23).is_err());
}
