//! `ask_user`: the turn ends on a form, and the answers go on with the request in the same session (`questionnaire.rs`).
use super::*;
use crate::aether::questionnaire::{Form, Reply, BETWEEN, MAX_QUESTIONS};

type ChatScript = Box<dyn Fn(usize, &mut Mcp) -> Result<NativeAnswer, AssistantError> + Send + Sync>;

/// A chat engine that keeps its session: each turn runs the script with its number.
pub(super) struct Chat { script: ChatScript, turns: Mutex<Vec<(Option<String>, String)>> }
impl Chat {
    pub(super) fn new(script: impl Fn(usize, &mut Mcp) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { script: Box::new(script), turns: Mutex::default() })
    }
    pub(super) fn turns(&self) -> Vec<(Option<String>, String)> { self.turns.lock().unwrap().clone() }
}
impl NativeRunner for Chat {
    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let mut mcp = Mcp::open(&req.mcp_config);
        self.turns.lock().unwrap().push((None, req.prompt.to_owned()));
        let turn = self.turns().len();
        (self.script)(turn, &mut mcp)
    }
    fn run_chat(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &super::super::NativeSession) -> Result<NativeAnswer, AssistantError> {
        let mut mcp = Mcp::open(&req.mcp_config);
        self.turns.lock().unwrap().push((session.resume.clone(), req.prompt.to_owned()));
        session.observe(&session.resume.clone().unwrap_or_else(|| uuid::Uuid::from_u128(9).to_string()));
        let turn = self.turns().len();
        (self.script)(turn, &mut mcp)
    }
}

pub(super) fn chat(script: impl Fn(usize, &mut Mcp) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> (Rig, Arc<Chat>) {
    let runner = Chat::new(script);
    (chat_retry_rig(runner.clone()), runner)
}

fn question(text: &str, topic: &str) -> Value {
    json!({"question": text, "header": topic, "options": [
        {"label": "Solo este chat", "description": "Rápido"}, {"label": "Todos", "description": "Tarda más"},
    ]})
}

pub(super) fn scope() -> Value { json!({"questions": [question("¿Qué chats exporto?", "Alcance")]}) }

fn forms(r: &Rig) -> Vec<Form> {
    r.events().into_iter().filter_map(|e| if let AetherEvent::Questions { form } = e { Some(form) } else { None }).collect()
}

/// Asks in the first turn and goes on in the ones after.
fn asking() -> (Rig, Arc<Chat>) {
    chat(|turn, mcp| {
        if turn > 1 { return answer("Exportado."); }
        let (text, failed) = mcp.call("ask_user", scope());
        assert!(!failed && text.contains("Termina ahora tu turno"), "{text}");
        answer("Hay doce chats guardados.")
    })
}

#[test]
fn the_form_comes_after_the_answer_and_the_conversation_keeps_its_questions() {
    let (r, _) = asking();
    let audit_before = r.memory.audit_list(50).iter().filter(|e| e.action_kind != "mcp_bridge_session").count();
    assert_eq!(r.aether.say("exporta el historial").unwrap().reply, "Hay doce chats guardados.");
    let events = r.events();
    let say = events.iter().position(|e| matches!(e, AetherEvent::Say { is_final: true, .. })).unwrap();
    let form = events.iter().position(|e| matches!(e, AetherEvent::Questions { .. })).unwrap();
    assert!(say < form, "{events:?}");
    assert_eq!(r.aether.waiting_form(), forms(&r).pop());
    assert_eq!(r.final_says(), ["Hay doce chats guardados."], "the form shows the questions: the answer does not repeat them");
    let kept = r.aether.history().pop().unwrap().text;
    assert!(kept.starts_with("Hay doce chats guardados.") && kept.contains("¿Qué chats exporto? Solo este chat / Todos"), "{kept}");
    assert_eq!(
        r.memory.audit_list(50).iter().filter(|e| e.action_kind != "mcp_bridge_session").count(),
        audit_before,
        "asking acts on nothing"
    );
}

#[test]
fn the_answers_are_a_message_of_the_users_and_the_same_session_goes_on_with_the_request() {
    let (r, chat) = asking();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    let reply = r.aether.answer_form(form.id, &[Reply::Picked(vec![1])], None, None).unwrap().reply;
    assert_eq!(reply, "Exportado.");
    assert!(r.aether.waiting_form().is_none());
    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    assert!(turns[1].0.is_some(), "the session that asked is the one that goes on");
    let prompt = &turns[1].1;
    assert!(prompt.contains("exporta el historial") && prompt.contains(&format!("- Qué chats exporto{BETWEEN}Todos")) && prompt.contains("Responder no autoriza ninguna acción"), "{prompt}");
    let said: Vec<_> = r.aether.history().into_iter().filter(|t| t.role == "user").map(|t| t.text).collect();
    assert_eq!(said, ["exporta el historial", "Todos"], "the user reads their own words, not the prompt");
    let again = r.aether.answer_form(form.id, &[Reply::Leave], None, None).unwrap_err();
    assert_eq!(again.code, "stale", "a form is answered once");
    assert_eq!(chat.turns().len(), 2);
}

#[test]
fn the_answers_of_a_form_start_like_any_other_typed_message() {
    let (r, _) = asking();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    let _console = r.aether.console_events();
    assert!(!r.memory.settings().enabled, "nothing saved opens it");
    r.aether.answer_form(form.id, &[Reply::Picked(vec![1])], None, None).unwrap();
    assert!(r.aether.turn_edits_frozen());
}

#[test]
fn after_the_question_nothing_else_runs_and_its_calls_add_up_to_one_form() {
    let (r, _) = chat(|_, mcp| {
        mcp.call("ask_user", scope());
        let (text, failed) = mcp.call("read_file", json!({"folder": "x", "path": "notes.md"}));
        assert!(!failed && text.contains("esta llamada no se ejecutó"), "{text}");
        let (text, _) = mcp.call("offer_options", json!({"options": ["A", "B"]}));
        assert!(text.contains("esta llamada no se ejecutó"), "{text}");
        // The same question again is not a second one; another is.
        let (_, failed) = mcp.call("ask_user", json!({"questions": [question("¿Qué chats exporto?", "Alcance"), question("¿Dónde lo dejo?", "Destino")]}));
        assert!(!failed);
        let many: Vec<_> = (0..MAX_QUESTIONS).map(|i| question(&format!("¿Y la {i}?"), "Otra")).collect();
        let (text, failed) = mcp.call("ask_user", json!({"questions": many}));
        assert!(failed && text.contains("ya hay 2 preguntas"), "{text}");
        answer("Falta decidir dos cosas.")
    });
    r.aether.say("exporta el historial").unwrap();
    let forms = forms(&r);
    assert_eq!(forms.len(), 1);
    assert_eq!(forms[0].questions.iter().map(|q| q.topic.as_str()).collect::<Vec<_>>(), ["Alcance", "Destino"]);
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Options { .. } | AetherEvent::Suggestions { .. })), "one thing to answer at a time");
}

#[test]
fn a_wrong_call_says_why_and_leaves_no_form() {
    let (r, _) = chat(|_, mcp| {
        for bad in [json!({}), json!({"questions": [{"question": "¿Cuál?", "options": ["Una"]}]})] {
            let (text, failed) = mcp.call("ask_user", bad.clone());
            assert!(failed && text.starts_with("ask_user:"), "{bad}: {text}");
        }
        answer("Lo dejo en Markdown.")
    });
    r.aether.say("exporta el historial").unwrap();
    assert!(forms(&r).is_empty() && r.aether.waiting_form().is_none());
}

#[test]
fn a_turn_that_asks_and_then_fails_or_says_nothing_still_shows_its_form() {
    for fails in [true, false] {
        let (r, _) = chat(move |_, mcp| {
            mcp.call("ask_user", scope());
            if fails { Err(AssistantError::new("provider", "se cortó")) } else { answer("") }
        });
        let reply = r.aether.say("exporta el historial").unwrap().reply;
        assert_eq!(reply, "Antes de seguir necesito que decidas esto.", "fails: {fails}");
        assert_eq!(forms(&r).len(), 1);
        assert_eq!(r.final_says().len(), 1, "one answer, not the notice of a failure too");
    }
}

#[test]
fn writing_instead_closes_the_form_and_the_model_reads_that_it_did() {
    let (r, chat) = asking();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    r.aether.say("mejor revisa las notas").unwrap();
    assert!(r.aether.waiting_form().is_none());
    let prompt = &chat.turns()[1].1;
    assert!(prompt.contains("escribió en vez de contestar tu cuestionario") && prompt.contains("¿Qué chats exporto?"), "{prompt}");
    assert_eq!(r.aether.answer_form(form.id, &[Reply::Leave], None, None).unwrap_err().code, "stale");
}

#[test]
fn a_form_is_dropped_by_a_cancel_and_by_clearing_and_belongs_to_its_conversation() {
    let (r, _) = asking();
    r.aether.say("exporta el historial").unwrap();
    let first = r.aether.waiting_form();
    assert!(first.is_some());
    r.aether.new_conversation().unwrap();
    assert!(r.aether.waiting_form().is_none(), "another conversation has none");
    r.aether.resume_conversation("tui").unwrap();
    assert_eq!(r.aether.waiting_form(), first);
    assert_eq!(r.aether.cancel_turn(), "pending");
    assert!(r.aether.waiting_form().is_none());

    let (r, _) = asking();
    r.aether.say("exporta el historial").unwrap();
    r.aether.forget();
    assert!(r.aether.waiting_form().is_none());
}

#[test]
fn an_answer_that_is_short_or_wrong_keeps_the_form_waiting() {
    let (r, chat) = asking();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    for wrong in [vec![], vec![Reply::Picked(vec![0, 1])], vec![Reply::Leave, Reply::Leave]] {
        assert_eq!(r.aether.answer_form(form.id, &wrong, None, None).unwrap_err().code, "incomplete", "{wrong:?}");
    }
    assert_eq!(r.aether.waiting_form(), Some(form));
    assert_eq!(chat.turns().len(), 1);
}

#[test]
fn a_turn_refused_before_it_starts_gives_the_form_back() {
    let (r, chat) = asking();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    assert!(r.aether.set_chat_model_override("claude", Some("unavailable-model")));
    assert_eq!(r.aether.answer_form(form.id, &[Reply::Leave], None, None).unwrap_err().code, "unknown_model");
    assert_eq!(r.aether.waiting_form(), Some(form));
    assert_eq!(chat.turns().len(), 1);
}

/// A chat of the product that asks in the first turn.
fn product() -> (Rig, Arc<Chat>) {
    let provider = Envelope::new(&[]);
    let mut r = rig_with(false, provider.clone());
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
    // Not `attach`: its look-out takes the turn of a bound chat now and then.
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    r.aether.bind_conversation("tui");
    r.aether.assistant.set_claude(provider);
    r.aether.assistant.set_engine("claude", false, 1).unwrap();
    let chat = Chat::new(|turn, mcp| {
        if turn == 1 { mcp.call("ask_user", scope()); return answer("Falta el alcance."); }
        answer("Exportado.")
    });
    let runner: Arc<dyn NativeRunner> = chat.clone();
    r.aether.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));
    (r, chat)
}

/// They complete the order that asked, and so do the news of what it starts from then on.
#[test]
fn the_answers_complete_the_order_that_asked() {
    let (r, chat) = product();
    r.aether.say("exporta el historial").unwrap();
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[Reply::Picked(vec![1])], None, None).unwrap();
    let job = r.aether.origin().project_job();
    crate::aether::Aether::follow(&Arc::downgrade(&r.aether), &job, "La exportación terminó.", "12 chats");
    r.aether.wake().unwrap();
    let turns = chat.turns();
    assert!(turns.len() == 3 && turns[2].1.contains(&format!("- Lo que había pedido{BETWEEN}exporta el historial Todos\n")), "{turns:?}");
}

/// A «no» is about what the form asked, there or written instead of it.
#[test]
fn a_form_ends_the_order_that_asked_only_with_an_answer_that_cancels_it() {
    for (reply, closes) in [(Some("Cancelar la exportación"), true), (Some("No"), false), (None, false)] {
        let (r, chat) = product();
        r.aether.say("exporta el historial").unwrap();
        let job = r.aether.origin().project_job();
        let form = r.aether.waiting_form().unwrap();
        match reply {
            Some(own) => r.aether.answer_form(form.id, &[Reply::Own(own.into())], None, None).unwrap(),
            None => r.aether.say("no").unwrap(),
        };
        crate::aether::Aether::follow(&Arc::downgrade(&r.aether), &job, "La exportación terminó.", "12 chats");
        r.aether.wake().unwrap();
        let turns = chat.turns();
        assert!(turns.len() == 3 && turns[2].1.contains("Esa petición ya se cerró") == closes, "{reply:?}: {turns:?}");
    }
}

/// What the request had already got done before the question is not asked of the model again after it.
#[test]
fn the_steps_done_before_the_question_do_not_come_back_with_the_answers() {
    let (r, chat) = chat(|turn, mcp| {
        if turn == 1 {
            mcp.call("hide_agent", json!({"session": "radar-1"}));
            mcp.call("ask_user", scope());
            return answer("Ya está oculto. Falta el alcance.");
        }
        mcp.call("list_workspaces", json!({}));
        answer("Te conviene Markdown.")
    });
    r.aether.say("oculta el agente y luego dime qué formato usar").unwrap();
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[Reply::Picked(vec![0])], None, None).unwrap();
    assert_eq!(chat.turns().len(), 2, "one run per turn: nothing was left to go on with");
}

/// The answers turn reads «¿busco en internet?» as the model's question, not as the user's order to search.
#[test]
fn a_question_about_the_internet_answered_no_does_not_order_a_search() {
    let (r, chat) = chat(|turn, mcp| {
        if turn == 1 {
            mcp.call("ask_user", json!({"questions": [{"question": "¿Busco también en internet?", "options": ["No, con lo que ya leí", "Sí"]}]}));
        }
        answer("Listo.")
    });
    r.aether.say("compara los motores de voz").unwrap();
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[Reply::Picked(vec![0])], None, None).unwrap();
    let turns = chat.turns();
    assert_eq!(turns.len(), 2, "no run was added to make it search");
    assert!(!turns[1].1.contains(super::super::super::WEB_CALL_NOTE.trim()), "{}", turns[1].1);
}

/// Answering says how something is wanted; it is never the «sí» of a card.
#[test]
fn a_yes_in_the_users_own_words_authorizes_nothing() {
    let (r, _) = chat(|turn, mcp| {
        if turn == 1 { mcp.call("ask_user", scope()); return answer("Falta el alcance."); }
        mcp.call("delete_agent", json!({"session": "radar-1"}));
        answer("Lo dejé listo para confirmar.")
    });
    r.aether.say("borra el agente").unwrap();
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[Reply::Own("sí".into())], None, None).unwrap();
    assert!(cards(&r) == 1 && r.aether.question_expires().is_some(), "the action still waits on its own card");
    assert!(!r.memory.is_agent_hidden("radar-1"), "nothing was deleted before its yes");
    let said = r.aether.history().into_iter().filter(|t| t.role == "user").map(|t| t.text).nth(1).unwrap();
    assert_eq!(said, format!("Alcance{BETWEEN}sí"));
}
