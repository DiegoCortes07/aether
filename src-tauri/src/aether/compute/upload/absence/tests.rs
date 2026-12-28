use super::super::*;
use super::super::tests::{Local, ack, no_ssh as no_request};
use super::super::super::machines::Machine;
use std::{cell::{Cell, RefCell}, path::Path, sync::atomic::AtomicU8};

fn proposed() -> (super::super::super::remote::tests::Temp, Store, Local, String, Record) {
    let (temp, mut db, project) = remote::tests::fixture(Role::Build);
    let runner = Local(AtomicU8::new(41));
    let repo = Checkout::new(&runner, &temp.0);
    super::super::command(&mut db, &repo, &project, "lab", || 10, &no_request).unwrap();
    let record = db.history(Some(&project), super::super::super::store::History::Transfer).unwrap().remove(0);
    (temp, db, runner, project, record)
}

#[test]
fn proposed_transfer_is_scoped_explicit_and_report_is_read_only() {
    let (_temp, db, _runner, project, record) = proposed();
    let before = db.lookup(&project, record.id()).unwrap();
    let report = super::report(&db, Some(&project), 11).unwrap();
    let after = db.lookup(&project, record.id()).unwrap();

    assert!(report.contains("propuesta sin enviar"), "{report}");
    assert!(report.contains(&format!("/equipos enviar ver {:.12}", record.id())), "{report}");
    assert!(report.contains("reanudar requiere una confirmación explícita"), "{report}");
    assert!(report.contains("apagar el PC detiene el envío local") && report.contains("copia parcial"), "{report}");
    assert!(!report.contains("builder") && !report.contains("linux.example"));
    assert_eq!(before.revision, after.revision);
    assert_eq!(before.phase, after.phase);

    let empty_scope = super::report(&db, Some(&"b".repeat(64)), 11).unwrap();
    assert!(empty_scope.contains("No hay transferencias locales pendientes"), "{empty_scope}");
    assert!(!empty_scope.contains(&record.id()[..12]));
}

#[test]
fn global_report_labels_project_prefix_and_expired_unissued_proposal() {
    let (_temp, db, _runner, project, record) = proposed();
    let expiry = record.plan.expires_ms;
    let report = super::report(&db, None, expiry + 1).unwrap();
    assert!(report.contains("vista global"), "{report}");
    assert!(report.contains(&format!("proyecto {}", &project[..12])), "{report}");
    assert!(report.contains("Pendientes conocidos: 0") && report.contains("propuesta vencida · sin bytes enviados"), "{report}");
    assert!(!report.contains("transferencia recibida"));
}

#[test]
fn offered_upload_without_an_ack_is_unknown_not_zero_or_received() {
    let (_temp, mut db, _runner, project, record) = proposed();
    let route = super::super::route(&record).unwrap();
    let account = sha256(remote::encode(&route.target).unwrap().as_bytes());
    db.claim(&record, record.challenge(), &account, 12).unwrap();

    let report = super::report(&db, Some(&project), 13).unwrap();
    assert!(report.contains("oferta local en curso o sin acuse"), "{report}");
    assert!(report.contains("avance desconocido de 524289 bytes"), "{report}");
    assert!(!report.contains("transferencia recibida"));
}

#[test]
fn partial_receipt_reports_only_last_acknowledged_bytes_and_unknown_tail() {
    let (temp, mut db, runner, project, record) = proposed();
    let repo = Checkout::new(&runner, &temp.0);
    let confirmation = format!("confirmar {} {} builder historial", record.id(), record.challenge());
    let calls = Cell::new(0);
    let interrupted = |_: &Path, _: &Machine, request: &Value| {
        let n = calls.get();
        calls.set(n + 1);
        match n {
            0 => Ok(ack(request, 0)),
            1 => Ok(ack(request, CHUNK)),
            _ => Err("lost response".into()),
        }
    };
    super::super::command(&mut db, &repo, &project, &confirmation, || 20, &interrupted).unwrap();

    let report = super::report(&db, Some(&project), 21).unwrap();
    assert!(report.contains("último acuse local validado 524288 de 524289 bytes"), "{report}");
    assert!(report.contains("estado remoto no confirmado"), "{report}");
    assert!(!report.contains("transferencia recibida"));

    let expired = super::report(&db, Some(&project), record.plan.run.permit.deadline_ms + 1).unwrap();
    assert!(expired.contains("plazo vencido") && expired.contains(&record.id()[..12]), "{expired}");
}

#[test]
fn fully_received_pack_is_not_reported_as_a_running_job_or_pending_upload() {
    let (temp, mut db, runner, project, record) = proposed();
    let repo = Checkout::new(&runner, &temp.0);
    let confirmation = format!("confirmar {} {} builder historial", record.id(), record.challenge());
    let calls = RefCell::new(0usize);
    let receive_all = |_: &Path, _: &Machine, request: &Value| {
        let mut calls = calls.borrow_mut();
        *calls += 1;
        let offset = match *calls {
            1 => 0,
            2 => CHUNK,
            3 => CHUNK + 1,
            _ => panic!("unexpected transfer call"),
        };
        Ok(ack(request, offset))
    };
    let received = super::super::command(&mut db, &repo, &project, &confirmation, || 20, &receive_all).unwrap();
    assert!(received.contains("Paquete recibido y validado"));
    assert!(received.contains("No se ha iniciado ningún trabajo"));

    let report = super::report(&db, Some(&project), 21).unwrap();
    assert!(report.contains("No hay transferencias locales pendientes"), "{report}");
    assert!(!report.contains(&record.id()[..12]));
}
