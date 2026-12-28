use super::*;
use crate::aether::compute::store::Store;
use rusqlite::{Connection, OpenFlags};
use std::{path::PathBuf, sync::{Arc, Barrier}, thread};

fn store() -> Store {
    Store { conn: Connection::open_in_memory().unwrap(), dir: PathBuf::new(), read_only: false }
}

fn run(s: &mut Store, command: &str, now: u64) -> Result<String, String> {
    super::command(s, command, now)
}

fn setup_cap(s: &mut Store) {
    run(s, "limit global USD 100000000", 1).unwrap();
}

#[test]
fn quote_uses_integer_micro_units_and_pending_credit_is_not_coverage() {
    let mut s = store();
    setup_cap(&mut s);
    let quote = run(&mut s, "quote fake l4 2 725531 986299 USD", 10).unwrap();
    assert!(quote.contains("USD 2.437361"), "{quote}");
    run(&mut s, "credit fake grant-a USD 9000000 999999999999 *", 10).unwrap();
    let simulated = run(&mut s, "simulate req-a l4 2 725531 986299 USD 7200010", 10).unwrap();
    assert!(simulated.contains("Proveedor falso") && simulated.contains("Cobertura confirmada reservada: USD 0.000000"), "{simulated}");
    let dashboard = run(&mut s, "", 10).unwrap();
    assert!(dashboard.contains("pendiente") && dashboard.contains("no se descuenta"), "{dashboard}");
}

#[test]
fn confirmed_credit_is_reserved_separately_and_never_reduces_gross_cap() {
    let mut s = store();
    setup_cap(&mut s);
    run(&mut s, "credit fake grant-confirmed USD 9000000 999999999999 *", 10).unwrap();
    run(&mut s, "confirm-credit grant-confirmed 10", 10).unwrap();
    let simulated = run(&mut s, "simulate req-credit l4 2 725531 986299 USD 7200010", 10).unwrap();
    assert!(simulated.contains("reserva bruta USD 2.437361"), "{simulated}");
    assert!(simulated.contains("Cobertura confirmada reservada: USD 2.437361"), "{simulated}");
    let dashboard = run(&mut s, "status", 10).unwrap();
    assert!(dashboard.contains("Saldo fake/grant-confirmed: registrado USD 9.000000, reservado USD 2.437361, disponible USD 6.562639"), "{dashboard}");
    let gross: i64 = s.conn.query_row("SELECT max_micro FROM compute_spend_rentals WHERE token='req-credit'", [], |r| r.get(0)).unwrap();
    assert_eq!(gross, 2_437_361, "credits do not lower the gross reservation");
}

#[test]
fn duplicate_fake_create_is_idempotent_and_uncertain_response_reconciles_once() {
    let mut s = store();
    setup_cap(&mut s);
    let first = run(&mut s, "simulate req-b l4 2 1000000 0 USD 7200001", 1).unwrap();
    assert!(first.contains("respuesta incierta"), "{first}");
    let second = run(&mut s, "simulate req-b l4 2 1000000 0 USD 7200001", 2).unwrap();
    assert!(second.contains("ya existía") || second.contains("sin repetir"), "{second}");
    let reconciled = run(&mut s, "reconcile req-b", 3).unwrap();
    assert!(reconciled.contains("fake") && reconciled.contains("activo"), "{reconciled}");
    let count: i64 = s.conn.query_row("SELECT COUNT(*) FROM compute_fake_resources", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1, "reconciliation never creates a replacement");
}

#[test]
fn deadline_does_not_replace_a_fake_resource_and_stop_only_stops_the_fake() {
    let mut s = store();
    setup_cap(&mut s);
    run(&mut s, "simulate req-c l4 1 1000000 0 USD 3600001", 1).unwrap();
    let late = run(&mut s, "reconcile req-c", 3_600_002).unwrap();
    assert!(late.contains("límite vencido") && late.contains("sin reemplazo"), "{late}");
    let stopped = run(&mut s, "stop req-c", 3_600_003).unwrap();
    assert!(stopped.contains("solo la simulación falsa") && stopped.contains("no confirma recursos reales"), "{stopped}");
    let count: i64 = s.conn.query_row("SELECT COUNT(*) FROM compute_fake_resources", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1, "stop changes the existing fake; it does not create another resource");
}

#[test]
fn concurrent_reservations_share_one_gross_cap() {
    let uri = format!("file:compute-spending-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
    let open = || {
        let conn = Connection::open_with_flags(&uri, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_URI).unwrap();
        Store { conn, dir: PathBuf::new(), read_only: false }
    };
    let mut first = open();
    setup_cap(&mut first);
    let mut second = open();
    initialize(&second.conn).unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let spawn = |mut s: Store, id: &'static str, barrier: Arc<Barrier>| thread::spawn(move || {
        barrier.wait();
        run(&mut s, &format!("simulate {id} l4 1 80000000 0 USD 3600001"), 1)
    });
    let a = spawn(first, "req-x", barrier.clone());
    let b = spawn(second, "req-y", barrier.clone());
    barrier.wait();
    let results = [a.join().unwrap(), b.join().unwrap()];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "one 80 USD reservation fits a 100 USD cap");
}

#[test]
fn incompatible_read_only_store_is_never_initialized_or_changed() {
    let mut s = Store { conn: Connection::open_in_memory().unwrap(), dir: PathBuf::new(), read_only: true };
    assert!(run(&mut s, "limit global USD 10", 1).is_err());
    let tables: i64 = s.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 0, "no ledger schema is created in a read-only incompatible store");
}
