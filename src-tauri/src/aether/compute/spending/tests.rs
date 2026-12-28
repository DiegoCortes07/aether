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
    assert!(simulated.contains("Solo Fake") && simulated.contains("Cobertura manual reservada: USD 0.000000"), "{simulated}");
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
    assert!(simulated.contains("Cobertura manual reservada: USD 2.437361"), "{simulated}");
    let dashboard = run(&mut s, "status", 10).unwrap();
    assert!(dashboard.contains("Saldo fake/grant-confirmed: registrado USD 9.000000, reservado USD 2.437361, disponible USD 6.562639"), "{dashboard}");
    let gross: i64 = s.conn.query_row("SELECT max_micro FROM compute_spend_rentals WHERE token='req-credit'", [], |r| r.get(0)).unwrap();
    assert_eq!(gross, 2_437_361, "credits do not lower the gross reservation");
}

#[test]
fn dated_credit_readings_remain_usable_after_time_advances_and_bills_settle_once() {
    let mut s = store();
    setup_cap(&mut s);
    run(&mut s, "credit fake dated-grant USD 10000000 999999999999 *", 100).unwrap();
    run(&mut s, "confirm-credit dated-grant 100", 100).unwrap();
    run(&mut s, "simulate dated-run l4 1 3000000 0 USD 3600100 full", 200).unwrap();
    let before_settlement = run(&mut s, "status", 200).unwrap();
    assert!(before_settlement.contains("disponible USD 7.000000"), "{before_settlement}");
    run(&mut s, "settle dated-run dated-grant bill-1 2000000 150", 300).unwrap();
    run(&mut s, "settle dated-run dated-grant bill-1 2000000 150", 301).unwrap();
    assert!(run(&mut s, "settle dated-run dated-grant bill-1 3000000 150", 302).is_err(), "a bill id cannot be reinterpreted with a different amount");
    let once = run(&mut s, "status", 301).unwrap();
    assert!(once.contains("disponible USD 8.000000"), "duplicate bill id is not charged twice: {once}");
    run(&mut s, "settle dated-run dated-grant bill-2 2000000 151", 302).unwrap();
    let twice = run(&mut s, "status", 302).unwrap();
    assert!(twice.contains("disponible USD 6.000000"), "distinct delayed bills are accounted once each: {twice}");
    run(&mut s, "credit-reading dated-grant 6000000 200", 303).unwrap();
    let refreshed = run(&mut s, "status", 303).unwrap();
    assert!(refreshed.contains("disponible USD 6.000000"), "a newer balance reading already includes prior bills");
    let stale = run(&mut s, "status", 86_400_201).unwrap();
    assert!(stale.contains("lectura vencida") && stale.contains("disponible USD 0.000000"), "stale manual balances are never spendable: {stale}");
}

#[test]
fn full_credit_coverage_serializes_competing_three_and_eight_against_ten() {
    let mut s = store();
    setup_cap(&mut s);
    run(&mut s, "credit fake ten-usd USD 10000000 999999999999 *", 10).unwrap();
    run(&mut s, "confirm-credit ten-usd 10", 10).unwrap();
    run(&mut s, "simulate small l4 1 3000000 0 USD 3600010 full", 20).unwrap();
    let too_large = run(&mut s, "simulate large l4 1 8000000 0 USD 3600020 full", 21).unwrap_err();
    assert!(too_large.contains("cobertura completa"), "{too_large}");
    let rows: i64 = s.conn.query_row("SELECT COUNT(*) FROM compute_fake_resources", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1, "the rejected full-coverage plan does not dispatch a fake create");
    let dashboard = run(&mut s, "status", 21).unwrap();
    assert!(dashboard.contains("disponible USD 7.000000"), "{dashboard}");
}

#[test]
fn concurrent_full_coverage_reservations_cannot_double_spend_manual_balance() {
    let uri = format!("file:compute-credit-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
    let open = || {
        let conn = Connection::open_with_flags(&uri, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_URI).unwrap();
        Store { conn, dir: PathBuf::new(), read_only: false }
    };
    let mut first = open();
    setup_cap(&mut first);
    run(&mut first, "credit fake shared-ten USD 10000000 999999999999 *", 10).unwrap();
    run(&mut first, "confirm-credit shared-ten 10", 10).unwrap();
    let second = open();
    let barrier = Arc::new(Barrier::new(3));
    let spawn = |mut store: Store, id: &'static str, barrier: Arc<Barrier>| thread::spawn(move || {
        barrier.wait();
        run(&mut store, &format!("simulate {id} l4 1 6000000 0 USD 3600010 full"), 20)
    });
    let a = spawn(first, "credit-left-a", barrier.clone());
    let b = spawn(second, "credit-left-b", barrier.clone());
    barrier.wait();
    let results = [a.join().unwrap(), b.join().unwrap()];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1, "one six-unit full reservation fits; the other must observe it");
}

#[test]
fn google_plan_and_readback_are_inert_and_stop_all_targets_only_fake() {
    let mut s = store();
    let plan = run(&mut s, "google-plan 24 1000000 ? 20000 10000 ? 86400010", 10).unwrap();
    assert!(plan.contains("precio desconocido") && plan.contains("no se activa") && plan.contains("/equipos"), "{plan}");
    let rentals: i64 = s.conn.query_row("SELECT COUNT(*) FROM compute_spend_rentals", [], |r| r.get(0)).unwrap();
    assert_eq!(rentals, 0, "an offline Google plan does not create even a Fake run");
    run(&mut s, "limit global USD 100000000", 10).unwrap();
    run(&mut s, "simulate fake-a l4 1 1000000 0 USD 3600010", 10).unwrap();
    run(&mut s, "simulate fake-b l4 1 1000000 0 USD 3600010", 10).unwrap();
    let readback = run(&mut s, "google-readback manual-vm-1", 20).unwrap();
    assert!(readback.contains("no consulté Google") && readback.contains("discos"), "{readback}");
    let stopped = run(&mut s, "stop-all", 21).unwrap();
    assert!(stopped.contains("2 simulaciones Fake") && stopped.contains("recurso real fue consultado"), "{stopped}");
    let real_count: i64 = s.conn.query_row("SELECT COUNT(*) FROM compute_fake_resources WHERE state='active'", [], |r| r.get(0)).unwrap();
    assert_eq!(real_count, 0);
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

#[test]
fn delayed_bills_follow_the_reserved_grant_and_survive_stopping_the_fake() {
    let mut s = store();
    setup_cap(&mut s);
    for grant in ["a","b"] {
        run(&mut s,&format!("credit fake {grant} USD 9000000 999999999999 *"),5).unwrap();
        run(&mut s,&format!("confirm-credit {grant} 5"),5).unwrap();
    }
    run(&mut s,"simulate job l4 1 3000000 0 USD 3600005 full",6).unwrap();
    assert!(run(&mut s,"settle job b bill 2000000 6",7).is_err());
    run(&mut s,"settle job a bill 2000000 6",7).unwrap();
    run(&mut s,"stop-all",8).unwrap();
    run(&mut s,"settle job a bill 2000000 6",9).unwrap();
    let status = run(&mut s,"status",10).unwrap();
    assert!(status.contains("usado/reservado USD 2.000000"),"{status}");
    assert!(run(&mut s,"google-plan -1 5 0 0 0 0 111",10).is_err());
    assert!(run(&mut s,"google-plan -1 ? ? ? ? ? 111",10).is_err());
}
