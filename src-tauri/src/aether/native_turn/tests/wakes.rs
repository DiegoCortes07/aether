//! A turn nobody wrote (`waits.rs`): what the chat left running ends, and the model goes on with the request by itself, in
//! the session that started it.
use super::ask_user::{chat, scope};
use super::*;
use crate::aether::questionnaire::Reply;
use crate::aether::waits::{Origin, WAKE};

const ASK: &str = "exporta el historial";
const DONE: &str = "p1 · npm run build: terminó correctamente.";

/// Something of the chat ends: its line in the conversation, and what it last wrote for the model alone.
fn ends(r: &Rig, origin: &Origin, text: &str, output: Option<&str>) {
    Aether::arrive(&Arc::downgrade(&r.aether), &r.aether.sink, &r.memory, origin, text.to_owned(), output);
}

/// No turn opens, asked for or not.
fn rests(r: &Rig, why: &str) {
    assert!(!r.aether.wake_due() && r.aether.wake().unwrap().reply.is_empty(), "{why}");
}

fn rows(r: &Rig) -> Vec<(String, String)> { r.aether.history().into_iter().map(|t| (t.role, t.text)).collect() }

#[test]
fn the_model_goes_on_by_itself_in_the_same_session_when_a_job_ends() {
    let (r, chat) = chat(|turn, _| answer(["Hay doce chats guardados.", "Falló uno: le falta la fecha.", "Ya está."][turn - 1]));
    r.aether.say(ASK).unwrap();
    rests(&r, "nothing arrived");
    let origin = r.aether.origin();
    ends(&r, &origin, "p1 · npm run build: terminó con código 1.", Some("chat 12\nerror: sin fecha"));
    assert!(r.aether.wake_due());
    assert_eq!(r.aether.wake().unwrap().reply, "Falló uno: le falta la fecha.");
    rests(&r, "it was taken once");

    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    assert!(turns[1].0.is_some(), "the session that asked is the one that goes on");
    for part in [ASK, "- p1 · npm run build: terminó con código 1.", "  | chat 12\n  | error: sin fecha", WAKE] {
        assert!(turns[1].1.contains(part), "{part}: {}", turns[1].1);
    }
    let kept = rows(&r);
    assert_eq!(kept.iter().map(|(role, _)| role.as_str()).collect::<Vec<_>>(), ["user", "aether", "aether", "aether"], "no message is invented: {kept:?}");
    assert!(!kept.iter().any(|(_, text)| text.contains("error: sin fecha") || text.contains("[AETHER")), "the output and the prompt stay out of it: {kept:?}");
    assert_eq!(r.final_says(), ["Hay doce chats guardados.", "p1 · npm run build: terminó con código 1.", "Falló uno: le falta la fecha."]);

    // The user goes on where that turn left it.
    r.aether.say("corrígelo").unwrap();
    let turns = chat.turns();
    assert_eq!((turns.len(), &turns[2].0), (3, &turns[1].0));
}

#[test]
fn several_news_make_one_turn_and_one_the_user_stopped_makes_none() {
    let (r, chat) = chat(|_, _| answer("Hay doce chats guardados."));
    r.aether.say(ASK).unwrap();
    let origin = r.aether.origin();
    ends(&r, &origin, "p1: cancelado por el usuario.", None);
    rests(&r, "the user stopped it");
    ends(&r, &origin, "p2: terminó correctamente.", Some(""));
    ends(&r, &origin, "p3: terminó con código 2.", Some(""));
    r.aether.wake().unwrap();
    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    assert!(turns[1].1.contains("- p2: terminó correctamente.\n- p3: terminó con código 2.\n"), "{}", turns[1].1);
    rests(&r, "both were in it");
}

#[test]
fn a_form_a_card_and_a_running_turn_hold_it_and_nothing_is_lost() {
    let (r, chat) = chat(|turn, mcp| {
        match turn {
            1 => { mcp.call("ask_user", scope()); }
            2 => { mcp.call("delete_agent", json!({"session": "radar-1"})); }
            _ => {}
        }
        answer("Hay doce chats guardados.")
    });
    r.aether.say(ASK).unwrap();
    let origin = r.aether.origin();
    ends(&r, &origin, DONE, Some(""));
    rests(&r, "a form waits");
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[Reply::Leave], None, None).unwrap();
    assert!(r.aether.question_expires().is_some());
    rests(&r, "a card waits");
    r.aether.say("no").unwrap();
    {
        let _busy = r.aether.turn.lock().unwrap();
        rests(&r, "a turn runs");
    }
    let before = chat.turns().len();
    assert!(r.aether.wake_due());
    r.aether.wake().unwrap();
    assert_eq!(chat.turns().len(), before + 1);
    assert!(chat.turns()[before].1.contains(DONE));
}

#[test]
fn what_it_proposes_waits_for_a_card_and_a_yes_goes_on_with_the_request() {
    let (r, chat) = chat(|turn, mcp| {
        if turn == 2 { mcp.call("delete_agent", json!({"session": "radar-1"})); }
        answer("Hay doce chats guardados.")
    });
    r.aether.say(ASK).unwrap();
    ends(&r, &r.aether.origin(), DONE, Some(""));
    r.aether.wake().unwrap();
    assert!(cards(&r) == 1 && r.aether.question_expires().is_some(), "news authorize nothing");
    assert!(!r.memory.is_agent_hidden("radar-1"));
    r.aether.say("sí").unwrap();
    // What that yes starts still belongs to what the user had asked for.
    ends(&r, &r.aether.origin(), "p2: terminó correctamente.", Some(""));
    let before = chat.turns().len();
    r.aether.wake().unwrap();
    assert!(chat.turns()[before].1.contains(&format!("Lo que había pedido{}{ASK}", crate::aether::questionnaire::BETWEEN)), "{}", chat.turns()[before].1);
}

/// The real MCP host and shell, with only the provider scripted. Completion is evidence for the next
/// turn, never permission for the correction it proposes.
#[test]
fn native_operation_retries_on_its_own_turn_but_waits_for_a_new_exact_approval() {
    let place = Arc::new(OnceLock::<String>::new());
    let root = place.clone();
    let (r, chat) = chat(move |turn, mcp| {
        let command = match turn {
            1 if cfg!(windows) => "[Console]::Error.WriteLine('fixture-missing'); exit 9",
            1 => "echo fixture-missing >&2; exit 9",
            2 if cfg!(windows) => "Set-Content result.txt 'fixture-ready'; Get-Content result.txt",
            2 => "echo fixture-ready > result.txt && cat result.txt",
            _ => return answer("Resultado comprobado."),
        };
        let (text, _) = mcp.call("run_operation", json!({"folder":root.get().unwrap(), "command":command}));
        answer(&text)
    });
    let folder = crate::aether::dispatch::worktree_tests::temp_repo();
    let path = folder.repo.join("result.txt");
    place.set(folder.repo.to_string_lossy().into_owned()).unwrap();
    r.memory.aether_add_root(&folder.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    r.memory.set_settings(&crate::persistence::AutonomySettings { enabled:true, edits:true, ..Default::default() }, 3).unwrap();
    r.aether.assistant.set_terminals(Arc::new(NoTerminals));
    let _console = r.aether.console_events();
    let goal = "Prepara el resultado local y comprueba el valor";
    r.aether.say(goal).unwrap();
    for (i, marker) in ["fixture-missing", "fixture-ready"].iter().enumerate() {
        assert_eq!(pending_op(&r), Some("aether_operation"), "step {i}");
        assert!(!path.exists());
        let reply = r.aether.say(crate::aether::MAX_PHRASE).unwrap().reply;
        assert!(reply.contains("/processes"), "{reply}");
        let timeout = std::time::Instant::now() + Duration::from_secs(20);
        while !r.aether.wake_due() {
            assert!(std::time::Instant::now() < timeout, "no operation receipt: {i}");
            std::thread::sleep(Duration::from_millis(20));
        }
        r.aether.wake().unwrap();
        let turns = chat.turns();
        assert_eq!(turns.len(), i + 2);
        let (_, input) = &turns[i + 1];
        assert!(input.contains(goal) && input.contains(*marker) && input.contains(WAKE));
    }
    assert_eq!(std::fs::read_to_string(path).unwrap().trim(), "fixture-ready");
    assert_eq!(pending_op(&r), None);
    rests(&r, "a receipt cannot be replayed");
}

/// Autonomy covers what the user asks for in a turn of their own, never what one that opened alone thinks of.
#[test]
fn it_asks_even_for_what_autonomy_lets_pass() {
    let place = Arc::new(OnceLock::new());
    let root = place.clone();
    let (r, _) = chat(move |turn, mcp| {
        let root: &String = root.get().unwrap();
        mcp.call("create_project", json!({"name": format!("p{turn}"), "description": "prueba", "root": root, "git": false}));
        answer("Hay doce chats guardados.")
    });
    place.set(r.folder()).unwrap();
    add_root(&r);
    r.memory.set_settings(&crate::persistence::AutonomySettings { enabled: true, auto_create: true, ..Default::default() }, 3).unwrap();
    r.aether.say("crea el proyecto p1").unwrap();
    assert!(project(&r, "p1").is_dir() && cards(&r) == 0, "the user asked for it");
    ends(&r, &r.aether.origin(), DONE, Some(""));
    r.aether.wake().unwrap();
    assert!(!project(&r, "p2").exists() && pending_op(&r) == Some("aether_create_project"), "nobody asked for this one");
}

#[test]
fn the_options_of_the_last_answer_still_wait_for_the_user() {
    let (r, chat) = chat(|turn, mcp| {
        if turn == 1 { mcp.call("offer_options", json!({"options": ["Solo este chat", "Todos"]})); }
        answer("Hay doce chats guardados.")
    });
    r.aether.say(ASK).unwrap();
    ends(&r, &r.aether.origin(), DONE, Some(""));
    r.aether.wake().unwrap();
    assert!(!chat.turns()[1].1.contains("[eligió opción"), "it chooses for nobody");
    r.aether.say("2").unwrap();
    assert!(chat.turns()[2].1.contains("[eligió opción 2: Todos]"), "{}", chat.turns()[2].1);
}

#[test]
fn a_form_it_opens_takes_the_place_of_those_options_and_its_answers_go_on_with_the_request() {
    for written in [false, true] {
        let (r, chat) = chat(|turn, mcp| {
            match turn {
                1 => { mcp.call("offer_options", json!({"options": ["En este PC", "En la nube"]})); }
                2 => { mcp.call("ask_user", scope()); }
                _ => {}
            }
            answer("Hay doce chats guardados.")
        });
        r.aether.say(ASK).unwrap();
        ends(&r, &r.aether.origin(), DONE, Some(""));
        r.aether.wake().unwrap();
        let form = r.aether.waiting_form().unwrap();
        if written { r.aether.say("2").unwrap(); } else { r.aether.answer_form(form.id, &[Reply::Picked(vec![1])], None, None).unwrap(); }
        let prompt = &chat.turns()[2].1;
        assert!(!prompt.contains("[eligió opción"), "{prompt}");
        assert!(written || prompt.contains(ASK) && prompt.contains("- Qué chats exporto") && !prompt.contains(WAKE), "{prompt}");
    }
}

#[test]
fn news_wait_for_their_conversation_to_be_open_again() {
    let (r, chat) = chat(|_, _| answer("Hay doce chats guardados."));
    r.aether.say(ASK).unwrap();
    let origin = r.aether.origin();
    r.aether.new_conversation().unwrap();
    ends(&r, &origin, DONE, Some(""));
    rests(&r, "they are of another conversation");
    assert!(rows(&r).is_empty() && !r.final_says().contains(&DONE.to_owned()), "nor do they show here");
    r.aether.resume_conversation("tui").unwrap();
    assert!(r.aether.wake_due());
    r.aether.wake().unwrap();
    assert!(chat.turns()[1].1.contains(ASK) && chat.turns()[1].1.contains(DONE));
}

#[test]
fn what_the_user_forgets_or_stops_does_not_come_back() {
    for stop in [false, true] {
        let (r, chat) = chat(|_, _| answer("Hay doce chats guardados."));
        r.aether.say(ASK).unwrap();
        let origin = r.aether.origin();
        ends(&r, &origin, DONE, Some(""));
        if stop { r.aether.stop_all() } else { r.aether.forget() }
        rests(&r, "what had arrived is gone");
        ends(&r, &origin, DONE, Some(""));
        rests(&r, "and so is what arrives later");
        assert_eq!(chat.turns().len(), 1, "stop: {stop}");
    }
}

#[test]
fn an_undone_request_is_not_quoted_in_the_turn_it_left() {
    let (r, chat) = chat(|_, _| answer("Hay doce chats guardados."));
    r.aether.say(ASK).unwrap();
    let origin = r.aether.origin();
    r.aether.undo_exchange().unwrap();
    ends(&r, &origin, DONE, Some(""));
    r.aether.wake().unwrap();
    let prompt = &chat.turns()[1].1;
    assert!(prompt.contains(DONE) && !prompt.contains(ASK), "{prompt}");
}
