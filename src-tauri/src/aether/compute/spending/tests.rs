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
    assert!(plan.contains("retención no indicada") && plan.contains("misma duración de la VM: 24 h"), "{plan}");
    assert!(plan.contains("Subtotal VM + GPU + disco activo") && plan.contains("disco retenido x 24 h"), "{plan}");
    let tables: i64 = s.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='compute_spend_rentals'", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 0, "an offline Google plan does not initialize or write the ledger");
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
fn google_plan_separates_active_retained_and_one_time_costs_without_persisting() {
    let mut s = store();
    let plan = run(&mut s, "google-plan 3 100 200 10 20 30 10800010 retencion 2", 10).unwrap();
    assert!(plan.contains("Subtotal VM + GPU + disco activo x 3 h: USD 0.000930"), "{plan}");
    assert!(plan.contains("Subtotal disco retenido x 2 h: USD 0.000040"), "{plan}");
    assert!(plan.contains("Salida una vez: USD 0.000030"), "{plan}");
    assert!(plan.contains("total bruto: USD 0.001000"), "{plan}");
    let tables: i64 = s.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='compute_spend_rentals'", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 0, "a plan is an offline preview only");
}

#[test]
fn google_plan_zero_retention_is_explicit_and_unknown_retention_blocks_total() {
    let mut s = store();
    let zero = run(&mut s, "google-plan 3 100 200 10 20 30 10800010 retencion 0", 10).unwrap();
    assert!(zero.contains("Subtotal disco retenido x 0 h: USD 0.000000"), "{zero}");
    assert!(zero.contains("total bruto: USD 0.000960"), "{zero}");

    let retained_longer = run(&mut s, "google-plan 3 100 200 10 20 30 10800010 retencion 72", 10).unwrap();
    assert!(retained_longer.contains("Horizonte activo 3 h"), "{retained_longer}");
    assert!(retained_longer.contains("Subtotal disco retenido x 72 h: USD 0.001440"), "{retained_longer}");

    let unknown = run(&mut s, "google-plan 3 100 200 10 20 30 10800010 retencion ?", 10).unwrap();
    assert!(unknown.contains("retención desconocida") && unknown.contains("Subtotal disco retenido x ? h: no estimable"), "{unknown}");
    assert!(unknown.contains("total bruto no estimable"), "{unknown}");
}

#[test]
fn google_plan_rejects_bad_retention_and_checked_arithmetic_overflow() {
    let mut s = store();
    for command in [
        "google-plan 3 100 200 10 20 30 10800010 retencion",
        "google-plan 3 100 200 10 20 30 10800010 retencion many",
        "google-plan 3 100 200 10 20 30 10800010 retencion -1",
        "google-plan 3 100 200 10 20 30 10800010 retencion 73",
        "google-plan 3 100 200 10 20 30 10800010 retencion 2 extra",
    ] {
        assert!(run(&mut s, command, 10).is_err(), "accepted {command}");
    }
    assert!(run(&mut s, "google-plan 72 9223372036854775807 0 0 0 0 259200010", 10).is_err(), "active subtotal overflow refuses an estimate");
    assert!(run(&mut s, "google-plan 1 9223372036854775807 0 0 0 1 3600010 retencion 0", 10).is_err(), "gross total overflow refuses an estimate");
    assert!(run(&mut s, "google-plan 1 0 0 0 9223372036854775807 0 3600010 retencion 2", 10).is_err(), "retained disk multiplication overflow refuses an estimate");
}

#[test]
fn manual_google_inventory_is_explicit_persistent_and_separate_from_fake_stop_all() {
    let root = std::env::temp_dir().join(format!("compute-manual-google-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut s = Store::open(&root).unwrap();

    // Inspection and previews do not create or mutate the manual ledger.
    let help = run(&mut s, "manual ayuda", 10).unwrap();
    assert!(help.contains("manual crear") && help.contains("sin conexión"), "{help}");
    let empty = run(&mut s, "manual lista", 10).unwrap();
    assert!(empty.contains("Sin obligaciones manuales"), "{empty}");
    let tables: i64 = s.conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='compute_spend_manual_google'", [], |r| r.get(0)
    ).unwrap();
    assert_eq!(tables, 0, "read-only help/list do not initialize manual state");

    let preview = run(&mut s, "manual crear nube-a 5000 running retained reserved open", 20).unwrap();
    assert!(preview.contains("manual confirmar crear nube-a 0 5000 running retained reserved open"), "{preview}");
    let count: i64 = s.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='compute_spend_manual_google'", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 0, "create preview is read-only");
    run(&mut s, "manual confirmar crear nube-a 0 5000 running retained reserved open", 20).unwrap();

    // The user-reported record survives closing and reopening the database.
    drop(s);
    let mut s = Store::open(&root).unwrap();
    let listed = run(&mut s, "manual lista", 30).unwrap();
    assert!(listed.contains("nube-a") && listed.contains("sin revisar") && listed.contains("running"), "{listed}");

    // Explicit fake cleanup cannot change the separately tracked user VM.
    run(&mut s, "limit global USD 100000000", 31).unwrap();
    run(&mut s, "simulate fake-a l4 1 1000000 0 USD 3600031", 31).unwrap();
    run(&mut s, "stop-all", 32).unwrap();
    let manual_state: (i64, String) = s.conn.query_row(
        "SELECT revision,vm_state FROM compute_spend_manual_google WHERE alias='nube-a'", [], |r| Ok((r.get(0)?,r.get(1)?))
    ).unwrap();
    assert_eq!(manual_state, (1, "running".into()));
    drop(s);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn manual_google_confirmations_are_revision_bound_and_close_requires_a_checked_shutdown() {
    let mut s = store();
    run(&mut s, "manual confirmar crear nube-b 0 100 running retained reserved open", 1).unwrap();
    run(&mut s, "manual confirmar crear nube-c 0 100 stopped none released checked", 1).unwrap();
    assert!(run(&mut s, "manual cerrar nube-c 1", 1).is_err(), "safe-looking create input is not itself a reviewed closure");
    let preview = run(&mut s, "manual revisar nube-b 1 100 stopped none released checked", 2).unwrap();
    assert!(preview.contains("manual confirmar revisar nube-b 1 100 stopped none released checked"), "{preview}");
    run(&mut s, "manual confirmar revisar nube-b 1 100 stopped none released checked", 2).unwrap();
    assert!(run(&mut s, "manual confirmar revisar nube-b 1 100 running retained reserved open", 3).is_err(), "stale revision cannot overwrite a newer review");
    assert!(run(&mut s, "manual confirmar cerrar nube-b 1", 3).is_err(), "close confirmation is revision-bound");
    let close = run(&mut s, "manual cerrar nube-b 2", 4).unwrap();
    assert!(close.contains("manual confirmar cerrar nube-b 2"), "{close}");
    run(&mut s, "manual confirmar cerrar nube-b 2", 4).unwrap();
    assert!(run(&mut s, "manual confirmar revisar nube-b 2 100 running retained reserved open", 5).is_err(), "a closed manual record cannot be reopened by stale confirmation");
}

#[test]
fn manual_google_rejects_unsafe_fields_and_never_auto_closes_after_cutoff() {
    let mut s = store();
    assert!(run(&mut s, "manual crear ../vm 0 running none released checked", 1).is_err());
    assert!(run(&mut s, "manual crear vm-a -1 running none released checked", 1).is_err());
    run(&mut s, "manual confirmar crear vm-a 0 1 unknown unknown unknown unknown", 1).unwrap();
    let overdue = run(&mut s, "manual lista", 100).unwrap();
    assert!(overdue.contains("vencida") && overdue.contains("abierta"), "cutoff only marks review as overdue: {overdue}");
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

#[test]
fn manual_cutoff_freezes_the_preview_time_and_printed_confirmation_is_copyable() {
    let mut s = store();
    assert!(run(&mut s, "manual", 10).unwrap().contains("Sin obligaciones"));
    let preview = run(&mut s, "manual crear taller +2h", 10).unwrap();
    let action = preview.lines().last().unwrap().strip_prefix("/gasto ").unwrap();
    assert_eq!(action, "manual confirmar crear taller 0 7200010 unknown unknown unknown unknown");
    assert!(run(&mut s, "manual confirmar crear taller 0 +2h unknown unknown unknown unknown", 99).is_err());
    assert!(run(&mut s, "manual crear taller +9223372036854775807h", 99).is_err());
    run(&mut s, action, 200).unwrap();
    assert!(run(&mut s, "manual lista", 7200010).unwrap().contains("revisión vencida"));
    assert!(run(&mut s, "status", 7200010).unwrap().contains("1 con corte vencido"));
}

fn reviewed_running_vm(s: &mut Store, alias: &str, cutoff: i64, now: u64) {
    run(s, &format!("manual confirmar crear {alias} 0 {cutoff} running retained reserved open"), now).unwrap();
    run(s, &format!("manual confirmar revisar {alias} 1 {cutoff} running retained reserved open"), now).unwrap();
}

#[test]
fn manual_margin_rehearsal_uses_earliest_stop_and_never_writes_or_claims_proof() {
    let mut s = store();
    reviewed_running_vm(&mut s, "google-vm", 1_000_000, 1_000);
    let before: (i64, i64, String, Option<i64>) = s.conn.query_row(
        "SELECT revision,cutoff_ms,vm_state,reviewed_ms FROM compute_spend_manual_google WHERE alias='google-vm'",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).unwrap();

    let answer = run(&mut s, "manual margen google-vm 2 500000 600000 2", 1_000).unwrap();

    assert!(answer.contains("Tope conservador de trabajo: 380000 ms UTC"), "{answer}");
    assert!(answer.contains("Tiempo disponible: 6 min"), "{answer}");
    assert!(answer.contains("Segunda parada declarada: 600000 ms UTC (respaldo externo)"), "{answer}");
    let reversed = run(&mut s, "manual margen google-vm 2 600000 500000 2", 1_000).unwrap();
    assert!(reversed.contains("Segunda parada declarada: 600000 ms UTC (proveedor)"));
    assert!(reversed.contains("Tiempo disponible: 6 min"));
    assert!(answer.contains("No es prueba"), "{answer}");
    assert!(!answer.contains("comando para ejecutar") && !answer.contains("/gasto manual confirmar"));
    let after: (i64, i64, String, Option<i64>) = s.conn.query_row(
        "SELECT revision,cutoff_ms,vm_state,reviewed_ms FROM compute_spend_manual_google WHERE alias='google-vm'",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).unwrap();
    assert_eq!(after, before, "a rehearsal is read-only");
}

#[test]
fn manual_margin_fails_closed_for_unknown_expired_invalid_and_insufficient_windows() {
    let mut s = store();
    reviewed_running_vm(&mut s, "google-vm", 1_000_000, 1_000);
    let unknown = run(&mut s, "manual margen google-vm 2 ? 600000 2", 1_000).unwrap();
    assert!(unknown.contains("No listo") && unknown.contains("proveedor") && !unknown.contains("está listo"), "{unknown}");
    let no_backup = run(&mut s, "manual margen google-vm 2 500000 ? 2", 1_000).unwrap();
    assert!(no_backup.contains("respaldo externo independiente") && no_backup.contains("No listo"), "{no_backup}");
    let same_time = run(&mut s, "manual margen google-vm 2 500000 500000 2", 1_000).unwrap();
    assert!(same_time.contains("no acreditan un segundo mecanismo") && same_time.contains("No listo"), "{same_time}");
    assert!(run(&mut s, "manual margen google-vm 2 1000 600000 2", 1_000).is_err(), "a stop at now is not in the future");
    assert!(run(&mut s, "manual margen google-vm 2 500000 1000001 2", 1_000).is_err(), "a stop outside the declared cutoff is rejected");
    assert!(run(&mut s, "manual margen google-vm 2 500000 600000 0", 1_000).is_err(), "pickup margin must be positive");
    assert!(run(&mut s, "manual margen google-vm 2 500000 600000 9223372036854775807", 1_000).is_err(), "pickup conversion overflow is rejected");
    assert!(run(&mut s, "manual margen google-vm 2 500000 600000 2", 999).is_err(),
        "a clock earlier than the review cannot increase available minutes");
    let excessive = run(&mut s, "manual margen google-vm 2 500000 600000 20", 1_000).unwrap();
    assert!(excessive.contains("No listo") && !excessive.contains("Tiempo disponible:"), "{excessive}");
    let short = run(&mut s, "manual margen google-vm 2 120000 240000 1", 100_000).unwrap();
    assert!(short.contains("No listo") && short.contains("recogida"), "{short}");
    assert!(run(&mut s, "manual margen google-vm 1 500000 600000 2", 1_000).is_err(), "stale revisions cannot authorize a rehearsal");
    assert!(run(&mut s, "manual margen google-vm 2 500000 600000 2", 1_000_001).is_err(), "an expired declaration cannot be used");
}

#[test]
fn manual_margin_requires_reviewed_running_declaration_and_never_bootstraps_schema() {
    let mut s = store();
    assert!(run(&mut s, "manual margen absent 1 100 200 1", 1).is_err());
    let absent: i64 = s.conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='compute_spend_manual_google'", [], |r| r.get(0),
    ).unwrap();
    assert_eq!(absent, 0, "read-only rehearsal must not initialize manual storage");

    run(&mut s, "manual confirmar crear unreviewed 0 100000 running retained reserved open", 1).unwrap();
    assert!(run(&mut s, "manual margen unreviewed 1 20000 30000 1", 1).is_err());
    run(&mut s, "manual confirmar crear stopped-vm 0 100000 stopped none released checked", 1).unwrap();
    run(&mut s, "manual confirmar revisar stopped-vm 1 100000 stopped none released checked", 1).unwrap();
    assert!(run(&mut s, "manual margen stopped-vm 2 20000 30000 1", 1).is_err());
}

#[test]
fn manual_inventory_prioritizes_overdue_items_and_exposes_a_bounded_next_page() {
    let mut s = store();
    for serial in 0..50 {
        run(&mut s, &format!("manual confirmar crear taller-{serial:02} 0 200 unknown unknown unknown unknown"), 30).unwrap();
    }
    run(&mut s, "manual confirmar crear zona 0 35 running active reserved open", 30).unwrap();
    let first = run(&mut s, "manual lista", 40).unwrap();
    assert!(first.starts_with("zona:") && first.contains("/gasto manual lista 2"));
    let second = run(&mut s, "manual lista 2", 40).unwrap();
    assert!(second.starts_with("taller-49:") && !second.contains("/gasto manual lista 3"));
    assert!(run(&mut s, "manual lista 0", 40).is_err());
    assert!(run(&mut s, "manual lista 9223372036854775807", 40).is_err());
}
