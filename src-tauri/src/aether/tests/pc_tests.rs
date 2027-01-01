//! `pc_status` and closing a program, through the chat and over a PC that exists only in the test (`pc::tests::fake`).
use super::*;
use pc::tests::{fake, Fake};

const SAID: &str = r#"{"say":"Hecho."}"#;

fn close(pid: u32, name: &str) -> String { serde_json::json!({"calls": [{"tool": "stop_process", "args": {"pid": pid, "name": name}}]}).to_string() }

/// The real chat, without a project and with edits off.
fn chat(replies: &[&str]) -> Rig {
    let mut r = rig(replies, none());
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    r.aether.bind_conversation("interactive");
    r
}

/// What the model read back, which numbers were closed, and whether a card was shown.
fn told(pc: Fake, replies: &[&str], texts: &[&str]) -> (Rig, String, Vec<u32>) {
    let (r, pc) = (chat(replies), Arc::new(pc));
    pc::on(pc.clone(), || for text in texts { r.aether.say(text).unwrap(); });
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })) && r.aether.question_expires().is_none());
    let closed = pc.closed.lock().unwrap().clone();
    let read = r.prompts().join("\n");
    (r, read, closed)
}

fn audited(r: &Rig) -> Vec<(bool, String)> {
    r.memory.audit_list(20).into_iter().filter(|e| e.action_kind == "aether_stop_process").map(|e| (e.approved_by_user, e.execution_status)).collect()
}

#[test]
fn the_state_of_the_pc_is_read_in_any_turn_without_a_project() {
    let (_, read, closed) = told(fake(), &[r#"{"calls":[{"tool":"pc_status","args":{}}]}"#, SAID], &["¿Por qué va lento mi PC?"]);
    assert!(read.contains("Este PC, medido durante un segundo. Procesador: 61 % en uso") && read.contains("juego.exe ×2"), "{read}");
    assert!(closed.is_empty());
}

#[test]
fn a_program_the_user_asked_to_close_is_closed_without_a_card_and_only_that_one() {
    let (r, read, closed) = told(fake(), &[&close(40, "juego.exe"), SAID], &["Cierra el juego"]);
    assert_eq!(closed, [40]);
    assert!(read.contains("Cerré juego.exe (PID 40). Era solo ese proceso."), "{read}");
    assert_eq!(audited(&r), [(false, "auto_ok".to_owned())]);
}

#[test]
fn nothing_is_closed_while_the_user_has_not_asked_for_it_and_their_yes_is_enough() {
    let call = close(30, "Notas.exe");
    let (r, read, closed) = told(fake(), &[&call, SAID], &["¿Qué está gastando memoria?"]);
    assert!(closed.is_empty() && audited(&r).is_empty());
    assert!(read.contains("refused: [permission] ") && read.contains("¿Cierro Notas.exe (PID 30)?"), "{read}");

    let question = r#"{"say":"Notas gasta mucho. ¿Cierro Notas.exe (PID 30)?"}"#;
    let (_, _, closed) = told(fake(), &[question, &call, SAID], &["¿Qué está gastando memoria?", "sí"]);
    assert_eq!(closed, [30]);
}

#[test]
fn what_must_stay_open_is_refused_with_its_kind_even_when_asked() {
    // The jobs of the chat are not in this PC: its build counts as a child of Aether.
    for (pid, name, foreign, kind) in [(100, "aether-tui.exe", false, "[safety]"), (150, "agent-radar-host-1a2b.exe", false, "[safety]"), (161, "node.exe", false, "[safety]"),
        (10, "explorer.exe", false, "[safety]"), (110, "cargo.exe", false, "[safety]"), (30, "Notas.exe", true, "[access]"), (30, "juego.exe", false, "[state]"), (31, "Notas.exe", false, "[state]")] {
        let pc = Fake { foreign: if foreign { vec![pid] } else { vec![] }, ..fake() };
        let (r, read, closed) = told(pc, &[&close(pid, name), SAID], &["Cierra ese proceso"]);
        assert!(closed.is_empty() && audited(&r).is_empty(), "{pid}");
        assert!(read.contains(&format!("refused: {kind} ")), "{pid} {name}: {read}");
    }
}

#[test]
fn a_program_that_does_not_close_is_a_failure_and_not_a_refusal() {
    let (r, read, closed) = told(Fake { fails: true, ..fake() }, &[&close(30, "Notas.exe"), SAID], &["Mata el proceso 30"]);
    assert!(closed.is_empty() && read.contains("failed: el sistema no me deja cerrarlo"), "{read}");
    assert_eq!(audited(&r), [(false, "failed".to_owned())]);
}

#[test]
fn the_supervised_chat_keeps_its_card_and_looks_again_before_closing() {
    for replaced in [false, true] {
        let pc = Arc::new(fake());
        let r = rig(&[&close(30, "Notas.exe"), SAID], none());
        r.aether.bind_conversation("owner");
        pc::on(pc.clone(), || {
            let asked = r.aether.say("Cierra Notas").unwrap();
            assert!(r.aether.question_expires().is_some() && asked.reply.contains("cerrar Notas.exe (PID 30)"), "{}", asked.reply);
            assert!(pc.closed.lock().unwrap().is_empty());
            // Another process took its number while the card waited.
            if replaced { pc.rows.lock().unwrap().iter_mut().find(|row| row.pid == 30).unwrap().born += 1; }
            r.aether.say("sí").unwrap();
        });
        assert_eq!(*pc.closed.lock().unwrap(), if replaced { vec![] } else { vec![30] });
    }
}


/// «Libéralo», said of a port, orders to close what holds it, and so does «apaga lo que usa…»: one more question asks for what was
/// just ordered.
#[test]
fn to_free_a_port_is_an_order_to_close_what_holds_it() {
    for order in ["el puerto 3000 esta tomado, liberalo", "libera el puerto 3000", "apaga lo que usa el puerto 3000"] {
        let (_, read, closed) = told(fake(), &[&close(40, "juego.exe"), SAID], &[order]);
        assert_eq!(closed, [40], "{order}: {read}");
    }
    for order in ["que esta usando el puerto 3000?", "no liberes el puerto 3000", "¿libera el puerto 3000?", "libera memoria", "puerto 3000, no lo apagues"] {
        let (_, _, closed) = told(fake(), &[&close(40, "juego.exe"), SAID], &[order]);
        assert!(closed.is_empty(), "{order}");
    }
}
