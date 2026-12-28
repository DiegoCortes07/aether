use crate::aether::compute::store::Store;
use rusqlite::Connection;
use std::path::PathBuf;

fn store() -> Store {
    Store { conn: Connection::open_in_memory().unwrap(), dir: PathBuf::new(), read_only: false }
}

fn run(db: &mut Store, command: &str, now: u64) -> Result<String, String> {
    super::super::command(db, command, now)
}

fn simulation(db: &mut Store) {
    run(db, "limit global USD 100000000", 1).unwrap();
    run(db, "simulate stranded l4 2 1000000 0 USD 7200001", 2).unwrap();
}

#[test]
fn recovery_inspection_is_read_only_and_shows_gross_time_and_blocker() {
    let mut db = store();
    simulation(&mut db);
    let before: i64 = db.conn.query_row("SELECT changed_ms FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    let report = run(&mut db, "recovery", 7_200_002).unwrap();
    let after: i64 = db.conn.query_row("SELECT changed_ms FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(before, after, "inspection does not reconcile, stop, or update rows");
    assert!(report.contains("stranded") && report.contains("USD 2.000000"), "{report}");
    assert!(report.contains("límite vencido") && report.contains("Fake") && report.contains("/gasto reconcile"), "{report}");
}

#[test]
fn lost_create_ack_can_be_reconciled_repeatedly_without_a_second_resource() {
    let mut db = store();
    simulation(&mut db);
    let first = run(&mut db, "recovery reconcile stranded", 3).unwrap();
    let second = run(&mut db, "recovery reconcile stranded", 4).unwrap();
    assert!(first.contains("activo") && second.contains("activo"), "{first}\n{second}");
    let resources: i64 = db.conn.query_row("SELECT count(*) FROM compute_fake_resources WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(resources, 1, "reconciliation only looks up the idempotency token");
}

#[test]
fn missing_fake_keeps_credit_reserved_and_never_fabricates_a_stop() {
    let mut db = store();
    run(&mut db, "limit global USD 100000000", 1).unwrap();
    run(&mut db, "credit fake held USD 5000000 999999999999 *", 1).unwrap();
    run(&mut db, "confirm-credit held 1", 1).unwrap();
    run(&mut db, "simulate stranded l4 2 1000000 0 USD 7200001 full", 2).unwrap();
    db.conn.execute("DELETE FROM compute_fake_resources WHERE token='stranded'", []).unwrap();
    assert!(run(&mut db, "recovery stop stranded", 3).is_err());
    let reserved: i64 = db.conn.query_row("SELECT amount_micro FROM compute_spend_credit_reservations WHERE token='stranded' AND released_ms IS NULL", [], |row| row.get(0)).unwrap();
    assert_eq!(reserved, 2_000_000, "missing provider identity cannot release held coverage");
    let state: String = db.conn.query_row("SELECT state FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(state, "uncertain", "missing identity stays unresolved");
    let all = run(&mut db, "stop-all", 4).unwrap();
    assert!(all.contains("quedan 1") && all.contains("reservas conservadas"), "{all}");
    let still_reserved: i64 = db.conn.query_row("SELECT amount_micro FROM compute_spend_credit_reservations WHERE token='stranded' AND released_ms IS NULL", [], |row| row.get(0)).unwrap();
    assert_eq!(still_reserved, 2_000_000, "stop-all cannot release a reservation without Fake stop proof");
    let status = run(&mut db, "status", 5).unwrap();
    assert!(status.contains("reserva bruta USD 2.000000"));
}

#[test]
fn explicit_stop_finds_an_active_fake_even_if_its_rental_row_is_stale() {
    let mut db = store();
    simulation(&mut db);
    db.conn.execute("UPDATE compute_spend_rentals SET state='stopped' WHERE token='stranded'", []).unwrap();
    let report = run(&mut db, "recovery", 3).unwrap();
    assert!(report.contains("sin correspondencia activa") && report.contains("/gasto stop stranded"), "{report}");
    let result = run(&mut db, "recovery stop stranded", 4).unwrap();
    assert!(result.contains("Fake") && result.contains("detenida"), "{result}");
    let state: String = db.conn.query_row("SELECT state FROM compute_fake_resources WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(state, "stopped");
}

#[test]
fn a_lost_stop_ack_is_reconciled_from_the_local_fake_stop_receipt() {
    let mut db = store();
    run(&mut db, "limit global USD 100000000", 1).unwrap();
    run(&mut db, "credit fake held USD 5000000 999999999999 *", 1).unwrap();
    run(&mut db, "confirm-credit held 1", 1).unwrap();
    run(&mut db, "simulate stranded l4 2 1000000 0 USD 7200001 full", 2).unwrap();
    // The Fake side committed, but the ledger still has its old active receipt.
    db.conn.execute("UPDATE compute_fake_resources SET state='stopped' WHERE token='stranded'", []).unwrap();
    let reconciled = run(&mut db, "recovery reconcile stranded", 4).unwrap();
    assert!(reconciled.contains("Fake confirma") && reconciled.contains("solo entonces"), "{reconciled}");
    run(&mut db, "recovery reconcile stranded", 5).unwrap();
    let state: String = db.conn.query_row("SELECT state FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(state, "stopped");
    let changed: i64 = db.conn.query_row("SELECT changed_ms FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(changed, 4, "repeated reconciliation is a no-op after the exact stop is recorded");
    let released: i64 = db.conn.query_row("SELECT count(*) FROM compute_spend_credit_reservations WHERE token='stranded' AND released_ms IS NOT NULL", [], |row| row.get(0)).unwrap();
    assert_eq!(released, 1, "one observed stop releases one reservation exactly once");
}

#[test]
fn an_unowned_fake_resource_is_visible_and_can_only_be_stopped_explicitly() {
    let mut db = store();
    simulation(&mut db);
    // Model an orphaned legacy receipt; production keeps foreign keys enabled.
    db.conn.pragma_update(None, "foreign_keys", false).unwrap();
    db.conn.execute("DELETE FROM compute_spend_rentals WHERE token='stranded'", []).unwrap();
    db.conn.pragma_update(None, "foreign_keys", true).unwrap();
    let report = run(&mut db, "recovery", 3).unwrap();
    assert!(report.contains("sin fila de alquiler/reserva") && report.contains("/gasto stop stranded"), "{report}");
    let before: String = db.conn.query_row("SELECT state FROM compute_fake_resources WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(before, "active", "inspection never stops the resource");
    assert!(run(&mut db, "simulate stranded l4 2 1000000 0 USD 7200001", 4).is_err());
    run(&mut db, "recovery stop stranded", 4).unwrap();
    let after: String = db.conn.query_row("SELECT state FROM compute_fake_resources WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(after, "stopped", "explicit local stop cleans only the Fake resource");
}

#[test]
fn repeated_stop_all_is_a_noop_after_fake_has_confirmed_stopped() {
    let mut db = store();
    simulation(&mut db);
    run(&mut db, "stop-all", 3).unwrap();
    let changed: i64 = db.conn.query_row("SELECT changed_ms FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    let again = run(&mut db, "stop-all", 4).unwrap();
    let after: i64 = db.conn.query_row("SELECT changed_ms FROM compute_spend_rentals WHERE token='stranded'", [], |row| row.get(0)).unwrap();
    assert_eq!(after, changed, "idempotent stop-all does not rewrite prior stop evidence");
    assert!(again.contains("reconcilió 0 simulaciones"), "{again}");
}

#[test]
fn delayed_bill_after_stop_is_counted_once_against_the_gross_amount() {
    let mut db = store();
    run(&mut db, "limit global USD 100000000", 1).unwrap();
    run(&mut db, "credit fake grant USD 5000000 999999999999 *", 1).unwrap();
    run(&mut db, "confirm-credit grant 1", 1).unwrap();
    run(&mut db, "simulate billable l4 2 1000000 0 USD 7200001 full", 2).unwrap();
    run(&mut db, "stop billable", 3).unwrap();
    run(&mut db, "settle billable grant invoice 1500000 2", 4).unwrap();
    run(&mut db, "settle billable grant invoice 1500000 2", 5).unwrap();
    let billed: i64 = db.conn.query_row("SELECT billed_micro FROM compute_spend_rentals WHERE token='billable'", [], |row| row.get(0)).unwrap();
    assert_eq!(billed, 1_500_000);
    let status = run(&mut db, "status", 5).unwrap();
    assert!(status.contains("USD 1.500000"), "{status}");
}

#[test]
fn a_reused_token_is_not_proof_for_a_different_resource() {
    let mut db = store();
    simulation(&mut db);
    db.conn.execute("UPDATE compute_fake_resources SET resource_id='fake-other' WHERE token='stranded'", []).unwrap();
    assert!(run(&mut db, "recovery", 3).unwrap().contains("identidad no coincide"));
    assert!(run(&mut db, "reconcile stranded", 4).is_err());
    assert!(run(&mut db, "stop stranded", 5).is_err());
    assert!(run(&mut db, "stop-all", 6).unwrap().contains("quedan 1"));
    let state: String = db.conn.query_row("SELECT state FROM compute_spend_rentals WHERE token='stranded'", [], |r| r.get(0)).unwrap();
    assert_eq!(state, "uncertain");
}
