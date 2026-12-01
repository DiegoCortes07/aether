//! S2 over the typed API: a real mission's Git state and the exact bytes sent to its synthetic terminal.
use super::*;
use crate::aether::dispatch::worktree_tests::git;
use crate::aether::edit::handoff::FINISH_LINE;
use serde_json::json;

const WAIT: Duration = Duration::from_millis(250);
const TASK: &str = "agrega  dos tests para ñ y Ω";
const TRUST: &[&str] = &["Do you trust the files in this folder?", "1. Yes, proceed"];
const GAVE_UP: &str = "El agente de la misión «prueba» parece estar preguntándote algo (por ejemplo si confías en la carpeta). Respóndele en su terminal y usa /deliver prueba para pasarle la tarea aprobada.";

fn screen(r: &Rig, lines: &[&str]) {
    *r.host.tail.lock().unwrap() = lines.iter().map(|s| (*s).into()).collect();
}

fn dispatched(lines: &[&str]) -> (Rig, Vec<String>) {
    let r = rig_with_wait(Arc::new(workspace::SystemRunner), WAIT);
    screen(&r, lines);
    let started = r.direct("dispatch_mission", json!({"repo": r.repo(), "program": "claude", "task": TASK, "slug": "prueba"}));
    assert!(matches!(&started, Direct::Answer(s) if s.contains("La tarea queda pendiente hasta que esté listo")), "{started:?}");
    assert!(wait_for(|| r.host.tail_reads.load(Ordering::SeqCst) > 0), "delivery read the screen");
    let git = snapshot(&r);
    (r, git)
}

fn snapshot(r: &Rig) -> Vec<String> {
    let repo = &r.t.repo;
    [vec!["rev-parse", "HEAD"], vec!["status", "--porcelain"], vec!["show-ref"], vec!["worktree", "list", "--porcelain"]]
        .into_iter().map(|args| git(repo, &args)).collect()
}

fn said(r: &Rig, predicate: impl Fn(&str) -> bool) -> bool {
    r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: true } if predicate(text)))
}

fn input(r: &Rig) -> Vec<String> { r.writes().into_iter().filter(|w| w.starts_with("n5:")).collect() }

fn delivered(r: &Rig, before: Vec<String>) {
    assert!(wait_for(|| said(r, |s| s == "Ya le pasé la tarea al agente nuevo (claude). Texto enviado a la terminal; aún no hay prueba de ejecución o trabajo completado.")), "automatic delivery did not resume");
    assert_eq!(input(r), [format!("n5:{TASK} {FINISH_LINE}"), "n5:\r".into()]);
    assert_eq!(r.audit("aether_task"), [(true, "ok".into())]);
    assert_eq!(snapshot(r), before);
    assert_eq!(r.model_calls(), 0);
}

fn deliver(r: &Rig, mission: &str) -> Result<Direct, String> {
    r.aether.run_direct(&Call { tool: "deliver_mission".into(), args: json!({"mission": mission}) })
}

#[test]
fn question_pauses_the_readiness_budget_but_not_the_total_cap() {
    let (r, git) = dispatched(TRUST);
    std::thread::sleep(WAIT * 2);
    assert!(!said(&r, |s| s.contains("parece estar preguntándote algo")), "the readiness deadline expired on a question");
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert!(wait_for(|| said(&r, |s| s == GAVE_UP)), "the total cap must stop the wait");
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn after_trust_clears_the_exact_approved_task_is_delivered_automatically() {
    let (r, git) = dispatched(TRUST);
    std::thread::sleep(WAIT * 2);
    assert!(input(&r).is_empty(), "no text or Enter while the question is on screen");
    // The host returns a transcript, so the welcome screen can appear below the old question.
    screen(&r, &[TRUST[0], TRUST[1], "Claude Code", "❯", "? for shortcuts"]);
    delivered(&r, git);
}

#[test]
fn typed_delivery_after_give_up_uses_a_card_yes_and_the_original_bytes() {
    let (r, git) = dispatched(TRUST);
    assert!(wait_for(|| said(&r, |s| s.contains("parece estar preguntándote algo"))));
    assert_eq!(deliver(&r, "inexistente"), Ok(Direct::Refused("no hay ninguna misión «inexistente» en esta sesión; /missions las lista".into())));
    let cards = r.confirms();
    assert_eq!(cards, 0);
    let session = r.host.sessions.lock().unwrap().pop().unwrap();
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Refused("la terminal de la misión «prueba» ya no está activa en el host".into())));
    assert_eq!(r.confirms(), cards);
    assert!(r.aether.question_expires().is_none());
    assert!(r.audit("aether_deliver_mission").is_empty());
    assert_eq!(snapshot(&r), git);
    r.host.sessions.lock().unwrap().push(session);
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Asked("Para esto necesito tu OK: voy a pasarle la tarea aprobada de la misión «prueba» a t-n5 cuando su terminal esté lista. ¿Lo hago? (responde sí o no)".into())));
    assert_eq!(r.confirms(), cards + 1);
    let event_log = r.events.lock().unwrap();
    assert!(event_log.iter().any(|e| matches!(e, AetherEvent::Confirm { title, parts, .. }
        if title == "aether_deliver_mission" && parts.iter().any(|p| p.label == "Tarea aprobada" && p.text == format!("{TASK} {FINISH_LINE}")))));
    drop(event_log);
    assert!(r.audit("aether_deliver_mission").is_empty());
    assert_eq!(r.aether.say_with("sí", true).unwrap().reply, "Por seguridad, reenviar la tarea de una misión solo lo autorizo si lo escribes con el teclado. Por voz solo puedes decir «no».");
    assert!(input(&r).is_empty());
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. La tarea aprobada de la misión «prueba» queda pendiente hasta que su terminal esté lista.");
    assert!(input(&r).is_empty(), "the yes confirms AETHER's card, not the terminal's trust prompt");
    screen(&r, &["ready"]);
    delivered(&r, git);
    assert_eq!(r.audit("aether_deliver_mission"), [(true, "ok".into())]);
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Refused("la tarea de la misión «prueba» ya se envió a su terminal".into())));
    assert_eq!(r.confirms(), cards + 1);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn stop_all_during_the_question_wait_cancels_without_writing() {
    let (r, git) = dispatched(TRUST);
    r.aether.stop_all();
    screen(&r, &["ready"]);
    std::thread::sleep(WAIT * 2);
    assert!(!said(&r, |s| s == GAVE_UP || s.starts_with("Ya le pasé")));
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_ready_agent_still_gets_its_task_without_a_second_card() {
    let (r, git) = dispatched(&["ready"]);
    delivered(&r, git);
    assert_eq!(r.confirms(), 0);
}
