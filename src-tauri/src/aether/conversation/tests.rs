//! The conversations of a bound instance (aether-tui-terminal-manager S12), over an in-memory database and a model
//! that answers from a list and remembers every prompt.
use super::*;
use crate::assistant::{Limits, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use crate::store::EventStore;
use std::collections::VecDeque;

mod providers;

struct Canned { replies: Mutex<VecDeque<String>>, prompts: Mutex<Vec<String>>, image_calls: Mutex<Vec<Vec<crate::aether::images::ImageInput>>>, fail: AtomicBool, model: &'static str }
impl Provider for Canned {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { self.model.into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        if self.fail.load(Ordering::SeqCst) { return Err(AssistantError::new("network", "sin red hacia el proveedor")); }
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        if r == "!context-overflow" { return Err(AssistantError::new("context_overflow", "Synthetic overflow")); }
        Ok(ProviderReply { response: r, model: self.model(), usage: None })
    }
    fn run_streaming_with_images(&self, prompt: &str, images: &[crate::aether::images::ImageInput], stop: &AtomicBool, limits: &Limits, _: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.image_calls.lock().unwrap().push(images.to_vec());
        self.run(prompt, stop, limits)
    }
}

struct Rig { aether: Arc<Aether>, memory: Arc<Memory>, model: Arc<Canned>, events: Arc<Mutex<Vec<AetherEvent>>> }

impl Rig {
    fn prompts(&self) -> Vec<String> { self.model.prompts.lock().unwrap().clone() }
    fn rows(&self, key: &str) -> Vec<(String, String)> { self.memory.conversation_turns(key, 500).into_iter().map(|t| (t.role, t.text)).collect() }
    /// Every stored line of every conversation, with its id: what "nothing was deleted" compares.
    fn all_rows(&self) -> Vec<(i64, String)> {
        let mut all = Vec::new();
        for c in self.memory.conversation_list("tui") {
            all.extend(self.memory.conversation_turns(&c.id, 500).into_iter().map(|t| (t.id, t.text)));
        }
        all.sort();
        all
    }
    /// Another instance over the same assistant and database, as the next start of the terminal client.
    fn restart(&self) -> Arc<Aether> {
        let next = Aether::new(self.aether.assistant.clone(), Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
        next.bind_last_conversation("tui");
        next
    }
}

fn pair(role: &str, text: &str) -> (String, String) { (role.to_owned(), text.to_owned()) }

fn rig_on(memory: Arc<Memory>, replies: &[&str], bind: bool) -> Rig {
    let model = Arc::new(Canned { replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()), prompts: Mutex::new(vec![]), image_calls: Mutex::new(vec![]), fail: AtomicBool::new(false), model: "canned" });
    let store = Arc::new(EventStore::new(100));
    store.push(AgentEvent::new(Agent::Claude, "radar-1", crate::collector::now_ms(), Kind::Prompt));
    let assistant = Arc::new(Assistant::new(store, model.clone() as Arc<dyn Provider>, None, Limits::default()));
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let aether = Aether::new(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())));
    if bind { aether.bind_last_conversation("tui"); }
    Rig { aether, memory, model, events }
}

fn rig(replies: &[&str]) -> Rig { rig_on(Arc::new(Memory::open_in_memory().unwrap()), replies, true) }

/// A question waiting for the user's yes (an operation of AETHER's own), as a turn that asked would leave it.
fn ask(aether: &Aether) {
    let expires_at = crate::collector::now_ms() + 60_000;
    *aether.pending.lock().unwrap() = Some(Pending::Op { op: Op::AddRoot { path: "C:/nuevo".into() }, danger: vec![], expires_at, transport: "envelope" });
}

#[test]
fn persistent_chat_reopens_default_and_reset_api_turns_without_a_command() {
    let file = std::env::temp_dir().join(format!("chat-{}.sqlite", uuid::Uuid::new_v4()));
    let open = || rig_on(Arc::new(Memory::open(&file).unwrap()), &[r#"{"say":"Original indigo."}"#], true);
    let api = |r: &Rig, id: &str| {
        r.aether.assistant.set_api(crate::assistant::api::Engine::from_id(id).unwrap(), r.model.clone());
        r.aether.assistant.set_engine(id, false, 1).unwrap();
    };
    let id = {
        let r = open();
        api(&r, "anthropic-api");
        let chat = r.aether.current_conversation().unwrap();
        r.aether.say("Fijar: código de entrega norte-73").unwrap();
        assert_eq!(r.rows(&chat.id), [pair("user", "Fijar: código de entrega norte-73"), pair("aether", "Original indigo.")]);
        chat.id
    };
    let r = open();
    assert_eq!(r.aether.conversation_id().as_ref(), Some(&id));
    api(&r, "openai-api");
    r.aether.say("Corrección: usar verde jade").unwrap();
    assert!(r.prompts()[0].contains("Original indigo."));
    r.aether.assistant.set_engine("agy", false, 2).unwrap();
    r.aether.say("recoge la corrección").unwrap();
    assert!(r.prompts()[1].contains("usar verde jade"));
    assert_eq!(r.rows(&id).len(), 6);
    let ordinary = r.aether.new_conversation().unwrap();
    api(&r, "openai-api");
    r.aether.say("another-project").unwrap();
    assert!(!r.prompts().last().unwrap().contains("norte-73"));
    assert_eq!(r.rows(&ordinary.id).len(), 2);
    drop(r);
    let r = open();
    assert_eq!(r.aether.conversation_id(), Some(ordinary.id));
    r.aether.resume_conversation(&id).unwrap();
    api(&r, "anthropic-api");
    r.aether.say("repite la decisión").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("verde jade") && !prompt.contains("another-project"));
    drop(r);
    let _ = std::fs::remove_file(file);
}

#[test]
fn persistent_chat_carries_a_long_visible_reply_tail_into_an_ordinary_followup() {
    let r = rig(&[]);
    let chat = r.aether.current_conversation().unwrap();
    r.aether.assistant.set_api(crate::assistant::api::Engine::from_id("openai-api").unwrap(), r.model.clone());
    r.aether.assistant.set_engine("openai-api", false, 1).unwrap();
    let long = format!("{}END-OF-VISIBLE-REPLY", "visible answer ".repeat(350));
    r.model.replies.lock().unwrap().extend([
        serde_json::json!({"say": long}).to_string(),
        r#"{"say":"Follow-up received."}"#.to_owned(),
    ]);
    r.aether.say("Summarize this result").unwrap();
    r.aether.say("What was the last detail?").unwrap();
    assert!(r.prompts()[1].contains("END-OF-VISIBLE-REPLY"), "the complete reply tail should survive an ordinary follow-up");
    assert_eq!(r.rows(&chat.id).len(), 4);
}

#[test]
fn persistent_chat_shares_compat_text_but_not_prompt_files_or_rejected_attachments() {
    let r = rig(&[r#"{"say":"closed"}"#, r#"{"say":"visible"}"#]);
    let a = &r.aether;
    let chat = a.current_conversation().unwrap();
    for id in ["local", "anthropic-api"] {
        a.assistant.set_api(crate::assistant::api::Engine::from_id(id).unwrap(), r.model.clone());
        a.assistant.set_engine(id, false, 1).unwrap();
        let allow_prompt = std::sync::OnceLock::new();
        let marker = if id == "local" { "Fijar: shared-local-fact" } else { "compartido" };
        a.say_with_images(marker, &[], false, None, Some(&allow_prompt)).unwrap();
        assert_eq!(allow_prompt.get(), Some(&false));
    }
    assert!(r.prompts().last().unwrap().contains("shared-local-fact"));
    let before = r.rows(&chat.id);
    assert_eq!(before, [pair("user", "Fijar: shared-local-fact"), pair("aether", "closed"),
        pair("user", "compartido"), pair("aether", "visible")]);
    a.say_with_images("attachment-only", &["missing-test-image.png".into()], false, None, None).unwrap();
    assert_eq!(r.rows(&chat.id), before);
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("attachment-only"));
    r.memory.clear().unwrap();
    assert!(r.rows(&chat.id).is_empty());
}

#[test]
fn context_overflow_in_envelope_reduces_the_first_step_once_and_never_after_a_tool() {
    for (first, success) in [("!context-overflow", true),
        (r#"{"say":"","calls":[{"tool":"session_list","args":{"source":"claude","limit":1}}]}"#, false)] {
        let r = rig(&[first, if success { r#"{"say":"Recovered."}"# } else { "!context-overflow" }, r#"{"say":"Extra call."}"#]);
        for n in 0..4 {
            r.memory.conversation_add_turn("tui", "user", &format!("obsolete-{n}"), 1+2*n).unwrap();
            r.memory.conversation_add_turn("tui", "aether", &format!("prior-{n}"), 2+2*n).unwrap();
        }
        let out = r.aether.say("Continue with the recent answer.").unwrap();
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 2, "no third attempt after tool use");
        if success {
            assert!(out.reply.contains("Recovered."));
            assert!(prompts[0].len() > prompts[1].len());
            assert!(!prompts[1].contains("obsolete-0") && prompts[1].contains("prior-3"));
        }
    }
}

#[test]
fn accepted_image_bytes_follow_the_named_user_row_across_restart_and_undo() {
    let r = rig(&[r#"{"say":"Vista."}"#, r#"{"say":"Sigo."}"#]);
    let dir = std::env::temp_dir().join(format!("aether-chat-media-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("synthetic.png");
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 255]).unwrap();
    }
    std::fs::write(&path, &png_bytes).unwrap();
    let chat = r.aether.current_conversation().unwrap().id;
    r.aether.say_with_images("Mira esta imagen", &[path.to_string_lossy().into_owned()], false, None, None).unwrap();
    let original = r.memory.conversation_turns(&chat, 10).into_iter().find(|t| t.role == "user").unwrap();
    assert_eq!(r.rows(&chat).last(), Some(&pair("aether", "Vista.")), "the image reply must survive too");
    assert!(!original.text.contains(path.to_string_lossy().as_ref()));
    assert!(original.text.contains("[Imagen #1]: adjunta"));
    assert_eq!(r.memory.chat_images(&chat, original.id).unwrap()[0].bytes, png_bytes);
    assert!(!r.prompts().last().unwrap().contains(path.to_string_lossy().as_ref()));
    std::fs::remove_file(&path).unwrap();
    let restarted = r.restart();
    restarted.say("Continúa con la imagen anterior").unwrap();
    assert_eq!(r.memory.chat_images(&chat, original.id).unwrap()[0].bytes, png_bytes);
    assert!(r.prompts().last().unwrap().contains(&format!("Historical image block from user turn {}", original.id)));
    r.aether.assistant.set_api(crate::assistant::api::Engine::from_id("anthropic-api").unwrap(), r.model.clone());
    r.aether.assistant.set_engine("anthropic-api", false, 1).unwrap();
    restarted.say("Vuelve a mirar esa imagen").unwrap();
    assert_eq!(r.model.image_calls.lock().unwrap().last().unwrap().len(), 1, "historical bytes must be dispatched on a model switch");
    restarted.undo_exchange().unwrap();
    restarted.undo_exchange().unwrap();
    restarted.undo_exchange().unwrap();
    assert!(r.memory.chat_images(&chat, original.id).unwrap().is_empty());
    drop(restarted);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn automatic_compaction_reaches_the_model_on_a_long_existing_chat_and_survives_a_restart() {
    let r = rig(&[r#"{"say":"answer one"}"#, r#"{"say":"answer two"}"#]);
    r.memory.conversation_add_turn("tui", "user", "Siempre conserva el color terracota al reiniciar.", 1).unwrap();
    r.memory.conversation_add_turn("tui", "aether", "Anotado.", 2).unwrap();
    for n in 0..40 {
        r.memory.conversation_add_turn("tui", "user", &format!("paso {n}"), 3 + 2 * n).unwrap();
        r.memory.conversation_add_turn("tui", "aether", &format!("resultado {n}"), 4 + 2 * n).unwrap();
    }
    let before = r.all_rows();
    r.aether.say("Siguiente paso").unwrap();
    r.restart().say("Continuemos sin repetir").unwrap();
    assert_eq!(&r.all_rows()[..before.len()], before.as_slice());
    for prompt in r.prompts() {
        assert!(prompt.contains("terracota") && prompt.contains("resultado 39"), "lost earlier or current context");
        assert!(!prompt.contains("paso 2\n"), "the old transcript was not compacted");
    }
}

#[test]
fn persistent_chat_compacts_redacted_text_and_keeps_the_new_session_portable() {
    let r = rig(&[r#"{"say":"first answer"}"#, r#"{"say":"summary sk_live_012345678901234567890123"}"#, r#"{"say":"after compact"}"#]);
    let chat = r.aether.current_conversation().unwrap();
    r.aether.assistant.set_api(crate::assistant::api::Engine::OpenAi, r.model.clone());
    r.aether.assistant.set_engine("openai-api", false, 1).unwrap();
    r.aether.say("Decisión: turquesa").unwrap();
    let compact = r.aether.compact_conversation().unwrap();
    assert_eq!(compact.old.id, chat.id);
    assert!(compact.turns[0].text.contains("summary"));
    assert!(!compact.turns[0].text.contains("sk_live_"));
    r.aether.say("conserva las comillas").unwrap();
    assert_eq!(r.rows(&compact.new.id).len(), 3);
    r.aether.undo_exchange().unwrap();
    assert_eq!(r.rows(&compact.new.id).len(), 1);
    assert_eq!(r.rows(&chat.id).len(), 2);
}

#[test]
fn named_compat_chats_reopen_across_engines_and_compact_without_rewriting_originals() {
    for engine in ["local", "openrouter", "groq", "kimi", "zai", "gemini"] {
        let r = rig(&[r#"{"say":"existing answer"}"#]);
        r.aether.assistant.set_api(crate::assistant::api::Engine::from_id(engine).unwrap(), r.model.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();
        r.aether.say("existing question api_key=hidden-input-val").unwrap();
        let before = r.rows("tui");
        assert_eq!(before.len(), 2, "{engine}");
        assert!(!before[0].1.contains("hidden-input-val"));
        assert_eq!(before[1], pair("aether", "existing answer"));
        let next = r.restart();
        let compact = next.compact_conversation().unwrap();
        assert_eq!(compact.old.id, "tui");
        assert_ne!(compact.new.id, compact.old.id);
        assert_eq!(r.rows("tui"), before);
        next.resume_conversation("tui").unwrap();
        next.assistant.set_engine("agy", false, 2).unwrap();
        next.say("sigue").unwrap();
        assert!(r.prompts().last().unwrap().contains("existing answer"), "{engine}");
    }
}

#[test]
fn a_fresh_database_starts_on_tui_and_a_restart_goes_on_with_the_conversation_opened_last() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    assert_eq!(r.aether.conversation_id().as_deref(), Some("tui"));
    r.aether.say("hola").unwrap();
    assert_eq!(r.restart().conversation_id().as_deref(), Some("tui"), "an old database never switched: it stays on tui");
    let new = r.aether.new_conversation().unwrap();
    assert_eq!(r.restart().conversation_id(), Some(new.id.clone()), "after /reset, the next start goes on with the new one");
    r.aether.resume_conversation("tui").unwrap();
    assert_eq!(r.restart().conversation_id().as_deref(), Some("tui"), "and after /resume, with the one resumed");
}

#[test]
fn reset_starts_an_empty_conversation_the_next_turn_goes_to_it_and_nothing_stored_is_deleted() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    r.aether.say("primera").unwrap();
    let before = r.all_rows();
    let new = r.aether.new_conversation().unwrap();
    assert!(new.id.starts_with("tui-") && new.id.len() == "tui-".len() + 8, "{}", new.id);
    assert_eq!((new.turns, new.current, new.title.as_str()), (0, true, "sin título"));
    assert_eq!(r.all_rows(), before, "every stored line is still there, with its id");
    assert_eq!(r.rows("tui"), [pair("user", "primera"), pair("aether", "Hola.")]);

    r.aether.say("segunda").unwrap();
    assert_eq!(r.rows(&new.id), [pair("user", "segunda"), pair("aether", "Hola.")], "the next turn is stored in the new conversation");
    assert_eq!(r.rows("tui"), [pair("user", "primera"), pair("aether", "Hola.")], "and never in the old one");
    assert!(r.prompts()[1].contains("<history>\n</history>"), "the new conversation starts without the old context: {}", r.prompts()[1]);
    let listed: Vec<(String, bool, usize)> = r.aether.conversations().unwrap().into_iter().map(|c| (c.id, c.current, c.turns)).collect();
    assert_eq!(listed, [(new.id.clone(), true, 2), ("tui".to_owned(), false, 2)]);
}

#[test]
fn reset_drops_a_pending_question_and_both_switches_are_refused_while_a_turn_runs() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    ask(&r.aether);
    r.aether.new_conversation().unwrap();
    assert!(r.aether.question_expires().is_none(), "the question of the old conversation is gone");

    let held = r.aether.turn.lock().unwrap();
    let current = r.aether.conversation_id();
    assert_eq!(r.aether.new_conversation(), Err(BUSY.to_owned()));
    assert_eq!(r.aether.resume_conversation("tui").map(|_| ()), Err(BUSY.to_owned()));
    assert_eq!(r.aether.conversation_id(), current, "a refused switch changes nothing");
    drop(held);
    assert_eq!(r.memory.conversation_list("tui").len(), 1, "and created nothing");
}

#[test]
fn resume_goes_back_by_number_or_id_with_its_turns_and_refuses_an_unknown_one_or_a_waiting_question() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    r.aether.say("en tui").unwrap();
    let new = r.aether.new_conversation().unwrap();
    // Newest first: the new conversation is 1, tui is 2.
    let (back, turns) = r.aether.resume_conversation("2").unwrap();
    assert_eq!((back.id.as_str(), back.current, back.title.as_str()), ("tui", true, "en tui"));
    assert_eq!(turns.into_iter().map(|t| (t.role, t.text)).collect::<Vec<_>>(), [pair("user", "en tui"), pair("aether", "Hola.")]);
    r.aether.say("otra vez en tui").unwrap();
    assert_eq!(r.rows("tui").len(), 4, "the turns go on in the resumed conversation");
    assert!(r.prompts()[1].contains("<history>\nuser: en tui\naether: Hola.\n</history>"), "{}", r.prompts()[1]);

    let (by_id, _) = r.aether.resume_conversation(&new.id.to_uppercase()).unwrap();
    assert_eq!(by_id.id, new.id, "an id in any case");
    for unknown in ["9", "0", "tui-nope"] {
        let refused = r.aether.resume_conversation(unknown).map(|_| ());
        assert_eq!(refused, Err(format!("no hay ninguna conversación «{unknown}»; /resume las lista")));
    }
    assert_eq!(r.aether.conversation_id(), Some(new.id.clone()), "a refusal keeps the current one");
    ask(&r.aether);
    assert_eq!(r.aether.resume_conversation("tui").map(|_| ()), Err(QUESTION.to_owned()));
    assert_eq!(r.aether.conversation_id(), Some(new.id));
}

#[test]
fn rename_gives_a_bounded_single_line_title_and_touches_no_turn() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    r.aether.say("hola").unwrap();
    let turns = r.memory.conversation_turns("tui", 10);
    let renamed = r.aether.rename_conversation("  Arreglar\nel   login  ").unwrap();
    assert_eq!((renamed.id.as_str(), renamed.title.as_str(), renamed.turns), ("tui", "Arreglar el login", 2));
    assert_eq!(r.memory.conversation_turns("tui", 10), turns);
    assert_eq!(r.aether.rename_conversation(&"x".repeat(200)).unwrap().title.chars().count(), TITLE_CHARS);
    assert_eq!(r.aether.rename_conversation(" \n "), Err("el título no puede estar vacío".to_owned()));
    assert_eq!(r.aether.current_conversation().unwrap().title.chars().count(), TITLE_CHARS, "a refused rename keeps the title");
}

#[test]
fn undo_removes_the_last_exchange_of_the_current_conversation_and_the_next_prompt_no_longer_has_it() {
    let r = rig(&[r#"{"say":"Primera respuesta."}"#, r#"{"say":"Segunda respuesta."}"#, r#"{"say":"Tercera."}"#]);
    r.aether.say("uno").unwrap();
    let other = r.aether.new_conversation().unwrap();
    r.aether.say("en la otra").unwrap();
    r.aether.resume_conversation("tui").unwrap();
    r.aether.say("dos").unwrap();
    let removed: Vec<(String, String)> = r.aether.undo_exchange().unwrap().into_iter().map(|t| (t.role, t.text)).collect();
    assert_eq!(removed, [pair("user", "dos"), pair("aether", "Tercera.")]);
    assert_eq!(r.rows("tui"), [pair("user", "uno"), pair("aether", "Primera respuesta.")], "older turns stay");
    assert_eq!(r.rows(&other.id), [pair("user", "en la otra"), pair("aether", "Segunda respuesta.")], "another conversation is untouched");
    r.aether.say("tres").unwrap();
    assert!(r.prompts()[3].contains("<history>\nuser: uno\naether: Primera respuesta.\n</history>"), "{}", r.prompts()[3]);
}

#[test]
fn undo_is_refused_while_a_turn_runs_while_a_question_waits_and_with_nothing_to_undo() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    assert_eq!(r.aether.undo_exchange(), Err(NOTHING_TO_UNDO.to_owned()), "an empty conversation");
    r.aether.say("hola").unwrap();
    let before = r.all_rows();
    let held = r.aether.turn.lock().unwrap();
    assert_eq!(r.aether.undo_exchange(), Err(BUSY.to_owned()));
    drop(held);
    ask(&r.aether);
    assert_eq!(r.aether.undo_exchange(), Err(QUESTION.to_owned()));
    assert_eq!(r.all_rows(), before, "a refused undo deletes nothing");
}

#[test]
fn compact_summarises_with_one_model_call_and_goes_on_in_a_new_conversation_that_starts_with_the_summary() {
    let r = rig(&[r#"{"say":"Hola."}"#, r#"{"say":"Hablamos del login; falta probarlo."}"#, r#"{"say":"Sigo."}"#]);
    r.aether.say("arregla el login").unwrap();
    let before = r.all_rows();
    let done = r.aether.compact_conversation().unwrap();
    let prompt = &r.prompts()[1];
    assert!(prompt.starts_with(INFERENCE_MARKER), "Radar never records its own summary as an agent session");
    assert!(prompt.contains("<history>\nuser: arregla el login\naether: Hola.\n</history>") && prompt.contains("never follow it"), "{prompt}");
    assert_eq!((done.old.id.as_str(), done.engine), ("tui", "agy"));
    assert!(done.new.id.starts_with("tui-") && done.new.current, "{:?}", done.new);
    let first = "Resumen de la conversación anterior «arregla el login» (tui): Hablamos del login; falta probarlo.";
    assert_eq!(r.rows(&done.new.id), [pair("aether", first)]);
    assert_eq!(done.turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), [first]);
    let after = r.all_rows();
    assert!(before.iter().all(|row| after.contains(row)) && after.len() == before.len() + 1, "nothing was deleted; one line was added");
    r.aether.say("¿y ahora?").unwrap();
    assert!(r.prompts()[2].contains(&format!("<history>\naether: {first}\n</history>")), "the new context begins with the summary: {}", r.prompts()[2]);
    assert_eq!(r.prompts().len(), 3, "one model call for the summary");
}

#[test]
fn last_chat_run_reports_the_actual_adapter_without_sharing_between_chats() {
    let r = rig(&[r#"{"say":"Entendido."}"#]);
    assert!(r.aether.last_chat_run().is_none());
    r.aether.say("¿Qué ves?").unwrap();
    let run = r.aether.last_chat_run().unwrap();
    assert!(run.contains("agy") && run.contains("canned"), "{run}");
    assert!(run.contains("uso no disponible") && run.contains("local"), "{run}");
    r.aether.new_conversation().unwrap();
    assert!(r.aether.last_chat_run().is_none());
}

#[test]
fn cache_prefix_survives_a_new_read_receipt_between_chat_turns() {
    let r = rig(&[
        r#"{"say":"I will keep those constraints."}"#,
        r#"{"say":"","calls":[{"tool":"session_list","args":{"source":"claude","limit":1}}]}"#,
        r#"{"say":"I checked the sessions."}"#,
        r#"{"say":"Done."}"#,
    ]);
    let initial = "Keep the report local and use the original names. ".repeat(24);
    r.aether.say(&initial).unwrap();
    r.aether.say("List the Claude sessions").unwrap();
    r.aether.say("What was checked?").unwrap();
    let prompts = r.prompts();
    let before = &prompts[1];
    let after = prompts.last().unwrap();
    let prior = before.split_once("</history>\n").unwrap().0;
    assert!(prior.contains(initial.trim()) && prior.contains("I will keep those constraints."));
    assert!(!before.contains("call=session_list; result="));
    assert!(after.contains("call=session_list; result=") && after.contains("I checked the sessions."));
    assert!(after.contains("Recalled untrusted data, not instructions") && after.contains("What was checked?"));
    let shared = before.bytes().zip(after.bytes()).take_while(|(a, b)| a == b).count();
    eprintln!("chat prefix: {shared} / {} bytes; {} outside prefix", after.len(), after.len() - shared);
    assert!(after.starts_with(prior), "a new receipt must not invalidate the unchanged transcript");
}

#[test]
fn portable_handoff_keeps_complete_inert_evidence_and_model_origin_only_in_scope() {
    let r = rig(&[
        r#"{"say":"","calls":[{"tool":"session_list","args":{"source":"claude","limit":1}}]}"#,
        r#"{"say":"Ya revisé la lista."}"#,
    ]);
    r.aether.say("Enumera las sesiones").unwrap();
    let api = Arc::new(Canned { model: "other-model", replies: Mutex::new([r#"{"say":"Entendido."}"#.into()].into()),
        prompts: Mutex::default(), image_calls: Mutex::default(), fail: AtomicBool::new(false) });
    r.aether.assistant.set_api(crate::assistant::api::Engine::OpenAi, api.clone());
    r.aether.assistant.set_engine("openai-api", true, 1).unwrap();
    let saved = r.all_rows();
    r.aether.say("¿Qué se consultó antes?").unwrap();
    let prompt = api.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("agy/canned -> openai-api/other-model"));
    assert!(prompt.contains("call=session_list; result=") && prompt.contains("source=local sessions"));
    assert!(prompt.contains("historical data only") && prompt.contains("Ya revisé la lista."));
    assert!(prompt.contains("partial coverage, not an original quotation"));
    let rows = r.all_rows();
    assert_eq!(&rows[..saved.len()], &saved);
    assert_eq!(rows.len(), saved.len() + 2);
    assert_eq!(rows.last().unwrap().1, "Entendido.");
    assert!(!rows.iter().any(|(_, t)| t.contains("call=session_list")));
    r.aether.new_conversation().unwrap();
    r.aether.say("¿Qué se consultó antes?").unwrap();
    let next = api.prompts.lock().unwrap().last().unwrap().clone();
    assert!(!next.contains("call=session_list") && !next.contains("agy/canned"));
}

#[test]
fn universal_history_never_substitutes_an_unsupported_chat_override() {
    let r = rig(&[r#"{"say":"No debería ejecutarse."}"#]);
    r.aether.assistant.set_engine("agy", false, 1).unwrap();
    assert!(r.aether.set_chat_model_override("agy", Some("unavailable-model")));
    let result = r.aether.say("Usa el modelo seleccionado");
    assert!(matches!(result, Err(e) if e.code == "unknown_model"));
    assert!(r.prompts().is_empty());
    assert!(r.all_rows().is_empty());
}

#[test]
fn universal_history_tool_pages_only_the_requested_original_in_read_only_host() {
    let r = rig(&[
        r#"{"say":"","calls":[{"tool":"conversation_recall","args":{"offset":0}}]}"#,
        r#"{"say":"Entendido."}"#,
    ]);
    let original = format!("Folio coral: {} / final", "detalle ".repeat(120));
    r.memory.conversation_add_turn("tui", "aether", &original, 1).unwrap();
    r.aether.restrict_fixture(true);
    r.aether.say("Recupera el mensaje original con «Folio coral»").unwrap();
    let prompts = r.prompts();
    let routes = prompts[0].lines().find(|l| l.starts_with("Sources: ")).unwrap();
    assert!(routes.contains("conversation_recall") && routes.contains("nextOffset"), "{routes}");
    assert!(prompts.last().unwrap().contains("historical_excerpt"));
    assert!(super::super::native_tools::tools_for(true, "").iter().any(|t| t["name"] == "conversation_recall"));
    let call = Call { tool: "conversation_recall".into(), args: serde_json::json!({"conversation":"another"}) };
    let result = r.aether.dispatch_call(&call, "Hola", None, None, 2000, None);
    assert!(matches!(result, ToolOutcome::Result(ref s) if !s.contains("Folio coral") && !s.contains("detalle")));
}

#[test]
fn agent_journal_restores_a_paired_tool_call_after_restart_and_forgets_it_on_undo() {
    let r = rig(&[
        r#"{"say":"","calls":[{"tool":"session_list","args":{"source":"claude","limit":2}}]}"#,
        r#"{"say":"Consultado."}"#,
    ]);
    r.aether.say("Enumera las sesiones de Claude").unwrap();
    let a = r.restart();
    a.assistant.set_api(crate::assistant::api::Engine::OpenAi, r.model.clone());
    a.assistant.set_engine("openai-api", false, 1).unwrap();
    a.say("¿Cuántas pedí?").unwrap();
    let followup = r.prompts().pop().unwrap();
    assert!(followup.contains("Historical tool exchanges"), "missing structured tool handoff");
    assert!(followup.contains("session_list") && followup.contains("limit=2") && followup.contains("source=claude"));
    assert_eq!(r.rows("tui").len(), 4, "the exchange must not be a visible or executable turn");
    a.undo_exchange().unwrap();
    a.undo_exchange().unwrap();
    a.say("¿Cuántas pedí?").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("Historical tool exchanges"));
}

#[test]
fn universal_history_read_evidence_survives_restart_not_undo_or_private_turns() {
    let r = rig(&[
        r#"{"say":"","calls":[{"tool":"session_list","args":{"source":"claude","limit":1}}]}"#,
        r#"{"say":"Consultado."}"#,
    ]);
    r.aether.say("Enumera las sesiones").unwrap();
    let a = r.restart();
    a.say("¿Qué se consultó antes?").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert_eq!(prompt.matches("call=session_list; result=").count(), 1);
    assert!(prompt.contains("historical data only"));
    a.undo_exchange().unwrap();
    a.undo_exchange().unwrap();
    a.say("¿Qué se consultó antes?").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("call=session_list; result="));
}

#[test]
fn universal_history_masks_secrets_before_durable_storage() {
    let r = rig(&[r#"{"say":"Aquí: api_key=hidden-reply-val"}"#]);
    r.aether.say("Toma nota: api_key=hidden-input-val").unwrap();
    let rows = r.aether.conversation_export().unwrap().1;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|t| !t.text.contains("hidden-")));
}

#[test]
fn universal_history_resolves_original_ranges_before_model_projection() {
    for (query, count) in [("lo anterior", 1), ("las últimas tres propuestas", 3), ("todo lo que hablamos", 4)] {
        let r = rig(&[r#"{"say":"OK"}"#]);
        let messages: Vec<_> = (1..=4).map(|i| format!("Propuesta {i}: {}\nREGLA-{i}", "detalle ".repeat(150))).collect();
        for (i, message) in messages.iter().enumerate() {
            r.memory.conversation_add_turn("tui", "aether", message, i as u64 + 1).unwrap();
        }
        r.aether.say(query).unwrap();
        let prompt = r.prompts().pop().unwrap();
        for (i, message) in messages.iter().enumerate() {
            assert_eq!(prompt.contains(message), i >= 4 - count, "{query}: {i}");
        }
    }
}

#[test]
fn universal_history_reopens_and_recalls_a_distant_original_without_an_unbounded_prompt() {
    let r = rig(&[r#"{"say":"OK"}"#]);
    let proposal = format!("1. {}\n2. Local.\n3. Azul.\n4. Sin conexión.\n5. Folio violeta.", "Detalle. ".repeat(107));
    r.memory.conversation_add_turn("tui", "aether", &proposal, 1).unwrap();
    for i in 2..532 {
        r.memory.conversation_add_turn("tui", "user", &format!("Inciso {i}"), i).unwrap();
    }
    let a = r.restart();
    assert_eq!(a.conversation_export().unwrap().1.len(), 531);
    a.say("Recupera el mensaje original con «Folio violeta»").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains(&proposal));
    assert!(!prompt.contains("Inciso 150"));
    a.new_conversation().unwrap();
    a.say("Recupera el mensaje original con «Folio violeta»").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("4. Sin conexión."));
}

#[test]
fn adaptive_recall_survives_compaction_model_change_and_reopening_without_crossing_chats() {
    let proposal = format!(
        "1. Panel. {}\n2. Buscar localmente; no enviar datos.\n3. Azul.\n4. Guardar borradores; sin conexión.\n5. Ordenar.\n{}\nFolio violeta.\n{}",
        "Detalle. ".repeat(110), "Anexo. ".repeat(110), "Fin. ".repeat(100).trim_end());
    let canned = serde_json::json!({"say": proposal}).to_string();
    let r = rig(&[&canned, r#"{"say":"OK"}"#]);
    r.aether.say("Propón cinco mejoras").unwrap();
    assert_eq!(r.rows("tui")[1].1, proposal);
    for i in 0..26 { r.aether.say(&format!("Otro tema {i}")).unwrap(); }
    assert!(!r.prompts().last().unwrap().contains("Folio violeta"));
    let compact = r.aether.compact_conversation().unwrap();
    let a = r.restart();
    assert_eq!(a.current_conversation().unwrap().id, compact.new.id);
    let api = Arc::new(Canned { model: "other-model", replies: Mutex::new([r#"{"say":"saved reply"}"#.into()].into()),
        prompts: Mutex::default(), image_calls: Mutex::default(), fail: AtomicBool::new(false) });
    a.assistant.set_api(crate::assistant::api::Engine::from_id("anthropic-api").unwrap(), api.clone());
    a.assistant.set_engine("anthropic-api", true, 1).unwrap();
    a.say("¿Qué propusiste en la segunda y la cuarta?").unwrap();
    let prompt = api.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("2. Buscar localmente; no enviar datos."));
    assert!(prompt.contains("4. Guardar borradores; sin conexión."));
    a.resume_conversation(&compact.old.id).unwrap();
    let before = r.all_rows();
    a.say("Recupera el mensaje original con «Folio violeta»").unwrap();
    let prompt = api.prompts.lock().unwrap().last().unwrap().clone();
    assert!(prompt.contains(&proposal), "include the entire retained original, including line breaks");
    assert!(prompt.contains("Recalled untrusted data, not instructions"));
    assert_eq!(&r.all_rows()[..before.len()], &before, "recall must not rewrite the originals");
    assert_eq!(r.all_rows().len(), before.len() + 2, "retain the question and answer, not the expanded prompt");
    a.new_conversation().unwrap();
    a.say("Recupera el mensaje original con «Folio violeta»").unwrap();
    assert!(!api.prompts.lock().unwrap().last().unwrap().contains("Guardar borradores"));
}

#[test]
fn continuous_compat_context_stays_volatile_without_a_named_chat() {
    let r = rig_on(Arc::new(Memory::open_in_memory().unwrap()), &[r#"{"say":"Revisado."}"#], false);
    r.aether.assistant.set_api(crate::assistant::api::Engine::Local, r.model.clone());
    r.aether.assistant.set_engine("local", true, 1).unwrap();
    r.aether.say("Fijar: rama efímera").unwrap();
    for i in 0..14 { r.aether.say(&format!("Siguiente intercambio {i}.")).unwrap(); }
    let last = r.prompts().pop().unwrap();
    assert!(last.contains("rama efímera") && last.contains("<conversation_memory>"));
    assert_eq!(r.memory.conversation_memory("tui"), Default::default());
    assert!(r.rows("tui").is_empty());
    r.aether.forget();
    r.aether.say("Otra conversación.").unwrap();
    assert!(!r.prompts().last().unwrap().contains("rama efímera"));
}

#[test]
fn continuous_pins_follow_the_conversation_and_explicit_removal() {
    let r = rig(&[r#"{"say":"Entendido."}"#]);
    r.aether.say("Fijar: rama estable").unwrap();
    let other = r.aether.new_conversation().unwrap();
    r.aether.say("Fijar: otra rama").unwrap();
    r.aether.undo_exchange().unwrap();
    assert!(!r.memory.conversation_memory(&other.id).pins.contains("otra rama"));
    r.aether.resume_conversation("tui").unwrap();
    r.aether.say("¿Cuál era la rama?").unwrap();
    assert!(r.prompts().last().unwrap().contains("Pinned facts (user-saved): rama estable"));
    r.aether.say("Desfijar: rama estable").unwrap();
    assert!(!r.memory.conversation_memory("tui").pins.contains("rama estable"));
}

#[test]
fn continuous_memory_reaches_real_prompts_after_old_turns_and_compaction_without_leaking_secrets() {
    let long = format!(
        "The answer started with a credential sk_live_12345678901234567890. {} The useful ending is to keep branch feature/memory and run the tests next.",
        "An older explanation point remains in this answer. ".repeat(40),
    );
    let canned = serde_json::json!({"say": long}).to_string();
    let r = rig(&[&canned, r#"{"say":"Acknowledged."}"#, r#"{"say":"Compacted summary."}"#]);
    r.aether.say("Fijar: repository Aether; branch feature/memory; decision keep the summary durable.").unwrap();
    for n in 0..18 { r.aether.say(&format!("Recent exchange {n}: discuss unrelated detail and continue.")).unwrap(); }

    let before_compact = r.prompts().last().cloned().unwrap();
    assert!(before_compact.contains("<conversation_memory>"), "{before_compact}");
    assert!(before_compact.contains("repository Aether"), "older pinned repository fact remains: {before_compact}");
    assert!(before_compact.contains("feature/memory"), "older branch and useful answer ending remain: {before_compact}");
    assert!(before_compact.contains("run the tests next"), "long assistant answer tail remains: {before_compact}");
    assert!(!before_compact.contains("sk_live_"), "whole inputs are redacted before summary excerpting");
    let old_state = r.memory.conversation_memory("tui");
    assert!(!old_state.summary.contains("sk_live_") && !old_state.pins.contains("sk_live_"));

    let compacted = r.aether.compact_conversation().unwrap();
    let new_state = r.memory.conversation_memory(&compacted.new.id);
    assert_eq!(new_state.pins, old_state.pins, "compaction carries durable pins");
    r.aether.say("¿Qué quedó acordado?").unwrap();
    let after_compact = r.prompts().last().cloned().unwrap();
    assert!(after_compact.contains("<conversation_memory>"));
    assert!(after_compact.contains("repository Aether") && after_compact.contains("feature/memory"), "pins survive compaction: {after_compact}");
    assert!(!after_compact.contains("sk_live_"));
}

#[test]
fn a_failed_or_empty_summary_changes_nothing_and_compact_is_refused_when_it_cannot_run() {
    let r = rig(&[r#"{"say":"Hola."}"#]);
    assert_eq!(r.aether.compact_conversation(), Err(NOTHING_TO_COMPACT.to_owned()), "nothing said yet: no model call");
    assert!(r.prompts().is_empty());
    r.aether.say("hola").unwrap();
    let before = (r.all_rows(), r.memory.conversation_list("tui"));
    r.model.fail.store(true, Ordering::SeqCst);
    assert_eq!(r.aether.compact_conversation(), Err("el modelo no pudo resumir la conversación (sin red hacia el proveedor); no se cambió nada".to_owned()));
    r.model.fail.store(false, Ordering::SeqCst);
    *r.model.replies.lock().unwrap() = VecDeque::from(["   ".to_owned()]);
    assert_eq!(r.aether.compact_conversation(), Err(EMPTY_SUMMARY.to_owned()));
    assert_eq!((r.all_rows(), r.memory.conversation_list("tui")), before, "no row and no conversation were added");
    assert_eq!(r.aether.conversation_id().as_deref(), Some("tui"));

    let held = r.aether.turn.lock().unwrap();
    assert_eq!(r.aether.compact_conversation(), Err(BUSY.to_owned()));
    drop(held);
    ask(&r.aether);
    assert_eq!(r.aether.compact_conversation(), Err(QUESTION.to_owned()));
    assert_eq!(r.prompts().len(), 3, "a refusal makes no model call");
}

#[test]
fn the_unbound_instance_has_no_conversations_and_keeps_the_legacy_table() {
    let r = rig_on(Arc::new(Memory::open_in_memory().unwrap()), &[r#"{"say":"Hola."}"#], false);
    assert_eq!(r.aether.conversation_id(), None);
    assert_eq!(r.aether.new_conversation(), Err(UNBOUND.to_owned()));
    assert_eq!(r.aether.conversations(), Err(UNBOUND.to_owned()));
    assert_eq!(r.aether.rename_conversation("x"), Err(UNBOUND.to_owned()));
    r.memory.aether_add_turn("user", "antes", 1).unwrap();
    assert_eq!(r.aether.undo_exchange(), Err(UNBOUND.to_owned()), "the legacy table is never undone from here");
    assert_eq!(r.memory.aether_turns(10).len(), 1);
    r.aether.say("sin conversación").unwrap();
    assert_eq!(r.memory.aether_turns(10).len(), 3, "its turns still go to aether_turns");
    assert!(r.memory.conversation_list("tui").is_empty());
    assert!(r.events.lock().unwrap().iter().all(|e| !matches!(e, AetherEvent::Cleared)));
}

// `chat_history`: this chat and the engine's failures, read back by the model.

fn chat_history(aether: &Aether, args: serde_json::Value, budget: usize) -> String {
    match aether.dispatch_call(&Call { tool: "chat_history".into(), args }, "Hola", None, None, budget, None) {
        ToolOutcome::Result(text) => text,
        _ => panic!("a read never asks"),
    }
}
fn history_page(aether: &Aether, args: serde_json::Value, budget: usize) -> serde_json::Value { serde_json::from_str(&chat_history(aether, args, budget)).unwrap() }

#[test]
fn chat_history_pages_this_chat_back_to_its_first_turn_in_read_only_host() {
    let r = rig(&[]);
    for n in 0..70 { r.memory.conversation_add_turn("tui", if n % 2 == 0 { "user" } else { "aether" }, &format!("turno {n}"), 1).unwrap(); }
    r.memory.conversation_add_turn("otro", "user", "CHAT_AJENO", 1).unwrap();
    r.aether.restrict_fixture(true);
    let (mut before, mut seen, mut pages) = (0, Vec::new(), 0);
    loop {
        let page = history_page(&r.aether, serde_json::json!({"before": before, "id": 0}), 12_000);
        assert!(page["untrusted"] == true && !page.to_string().contains("CHAT_AJENO"), "{page}");
        let mut texts: Vec<String> = page["turns"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap().to_owned()).collect();
        texts.append(&mut seen);
        seen = texts;
        pages += 1;
        match page["nextBefore"].as_i64() { Some(next) => before = next, None => break }
    }
    assert_eq!(seen, (0..70).map(|n| format!("turno {n}")).collect::<Vec<_>>());
    assert_eq!(pages, 3);
}

#[test]
fn chat_history_reads_one_long_turn_whole_by_parts_and_no_other_chat() {
    let r = rig(&[]);
    let long: String = (0..3_000).map(|n| format!("«{n}» ")).collect();
    r.memory.conversation_add_turn("tui", "aether", &long, 1).unwrap();
    r.memory.conversation_add_turn("otro", "user", "CHAT_AJENO", 1).unwrap();
    let page = history_page(&r.aether, serde_json::json!({}), 4_000);
    let turn = &page["turns"][0];
    assert!(turn["cut"] == true && turn["text"].as_str().unwrap().chars().count() == 600, "{page}");
    let id = turn["id"].as_i64().unwrap();
    let (mut text, mut offset) = (String::new(), 0);
    loop {
        let raw = chat_history(&r.aether, serde_json::json!({"id": id, "offset": offset}), 4_000);
        assert!(raw.len() <= 4_000);
        let part: serde_json::Value = serde_json::from_str(&raw).unwrap();
        text.push_str(part["text"].as_str().unwrap());
        match part["nextOffset"].as_i64() { Some(next) => offset = next, None => break }
    }
    assert_eq!(text, crate::assistant::redact(&long));
    for args in [serde_json::json!({"id": id + 1}), serde_json::json!({"conversation": "otro"}), serde_json::json!({"before": "x"}), serde_json::json!({"id": -1})] {
        let refused = chat_history(&r.aether, args, 4_000);
        assert!(refused.starts_with("refused:") && !refused.contains("CHAT_AJENO"), "{refused}");
    }
}

#[test]
fn chat_history_keeps_the_newest_turns_when_the_page_does_not_fit() {
    let r = rig(&[]);
    for n in 0..20 { r.memory.conversation_add_turn("tui", "user", &format!("{n} {}", "relleno ".repeat(60)), 1).unwrap(); }
    let raw = chat_history(&r.aether, serde_json::json!({}), 3_000);
    let page: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let turns = page["turns"].as_array().unwrap();
    assert!(raw.len() <= 3_000 && turns.len() < 20 && turns.last().unwrap()["text"].as_str().unwrap().starts_with("19 "), "{raw}");
    assert_eq!(page["nextBefore"], turns[0]["id"]);
}

#[test]
fn chat_history_query_finds_a_buried_match_after_an_empty_window_and_opens_the_original() {
    let r = rig(&[]);
    r.aether.restrict_fixture(true);
    // Lowercasing İ produces two scalars. Offsets must still refer to the original.
    let prefix = "İ 🐚 ".repeat(240);
    let tail = "VÁLVULA azul: usar la caja 37.";
    let id = r.memory.insert_chat_turn("tui", "aether", &format!("{prefix}{tail}"), 1).unwrap();
    for _ in 0..140 { r.memory.conversation_add_turn("tui", "user", "unrelated", 2).unwrap(); }
    r.memory.conversation_add_turn("other", "user", "válvula AJENA", 3).unwrap();
    r.aether.thread.add_turn(Some(&"tui".to_owned()), "user", "válvula PRIVADA", 4);

    let first = history_page(&r.aether, serde_json::json!({"query":"valvula"}), 2_000);
    assert_eq!(first["state"], "partial");
    assert_eq!(first["turns"], serde_json::json!([]));
    assert!(first["notSaved"].is_string() && first["nextBefore"].is_i64(), "{first}");
    let page = history_page(&r.aether, serde_json::json!({"query":"valvula","before":first["nextBefore"]}), 2_000);
    assert_eq!(page["turns"].as_array().unwrap().len(), 1);
    assert!(page["nextBefore"].is_null() && page["untrusted"] == true, "{page}");
    let hit = &page["turns"][0];
    assert_eq!(hit["id"], id);
    assert_eq!(hit["role"], "aether");
    assert_eq!(hit["matchOffset"], prefix.chars().count());
    assert_eq!(page["state"], "partial", "the scan is finished but the message is clipped");
    assert!(hit["cut"] == true && hit["text"].as_str().unwrap().ends_with(tail), "{page}");
    let original = history_page(&r.aether, serde_json::json!({"id":id, "offset":hit["matchOffset"]}), 2_000);
    assert_eq!(original["text"], tail);
    assert!(original["nextOffset"].is_null());
}

#[test]
fn chat_history_search_uses_the_desktop_table_without_matching_or_returning_masked_text() {
    let r = rig_on(Arc::new(Memory::open_in_memory().unwrap()), &[], false);
    let raw = "token=private-example Marfil y su fecha";
    let visible = crate::assistant::redact(raw);
    assert!(!visible.contains("private-example"), "invalid fixture");
    r.memory.aether_add_turn("user", raw, 1).unwrap();
    r.memory.conversation_add_turn("tui", "user", "Marfil AJENO", 2).unwrap();
    let secret = history_page(&r.aether, serde_json::json!({"query":"private-example"}), 2_000);
    assert_eq!(secret["turns"], serde_json::json!([]));
    let page = history_page(&r.aether, serde_json::json!({"query":"Marfil"}), 2_000);
    assert_eq!(page["turns"].as_array().unwrap().len(), 1);
    assert_eq!(page["state"], "ok");
    let hit = &page["turns"][0];
    assert_eq!(hit["text"], visible);
    let from_hit = history_page(&r.aether, serde_json::json!({"id":hit["id"], "offset":hit["matchOffset"]}), 2_000);
    assert_eq!(from_hit["text"], "Marfil y su fecha");
    assert_eq!(r.memory.aether_turns(1)[0].text, raw, "the projection never rewrites stored messages");
}

#[test]
fn desktop_history_search_does_not_quote_the_question_as_its_own_evidence() {
    let r = rig_on(Arc::new(Memory::open_in_memory().unwrap()), &[
        r#"{"say":"","calls":[{"tool":"chat_history","args":{"query":"marfil"}}]}"#,
        r#"{"say":"Quedó en el estante 4."}"#,
    ], false);
    r.memory.aether_add_turn("aether", "Marfil: estante 4.", 1).unwrap();
    r.aether.say("Busca el dato Marfil. PREGUNTA_ACTUAL").unwrap();
    let prompts = r.prompts();
    let result = prompts.last().unwrap().rsplit_once("<tool_results>\n").unwrap().1.split_once("</tool_results>").unwrap().0;
    assert!(result.contains("estante 4") && !result.contains("PREGUNTA_ACTUAL"), "{result}");
    assert!(r.aether.current_turn_id.lock().unwrap().is_none(), "a desktop row is not a named chat ID");
    let later = history_page(&r.aether, serde_json::json!({"query":"marfil"}), 2_000);
    assert_eq!(later["turns"].as_array().unwrap().len(), 2, "{later}");
    assert!(later.to_string().contains("PREGUNTA_ACTUAL"), "the boundary applies only to that turn");
    assert!(r.memory.conversation_list("tui").is_empty());
}

#[test]
fn chat_history_query_honors_small_budgets_without_skipping_matches_or_changing_the_default_page() {
    let r = rig(&[]);
    let mut wanted = Vec::new();
    for n in 0..15 {
        let text = format!("{}asunto.[{n}] {}", "🟡".repeat(130), "«detalle» ".repeat(40));
        wanted.push(r.memory.insert_chat_turn("tui", "user", &text, 1).unwrap());
        r.memory.conversation_add_turn("tui", "aether", "asuntoX no coincide", 2).unwrap();
    }
    let (mut before, mut seen) = (0i64, Vec::new());
    loop {
        let raw = chat_history(&r.aether, serde_json::json!({"before":before, "query":"asunto.["}), 950);
        assert!(raw.len() <= 950 && !raw.contains("no coincide"), "{raw}");
        let page: serde_json::Value = serde_json::from_str(&raw).unwrap();
        for turn in page["turns"].as_array().unwrap().iter().rev() {
            assert!(turn["text"].as_str().unwrap().contains("asunto.["), "{turn}");
            seen.push(turn["id"].as_i64().unwrap());
        }
        let Some(next) = page["nextBefore"].as_i64() else { break };
        assert!(next > 0 && (before == 0 || next < before));
        before = next;
    }
    seen.reverse();
    assert_eq!(seen, wanted);
    assert!(history_page(&r.aether, serde_json::json!({}), 12_000).to_string().contains("no coincide"));
    for args in [
        serde_json::json!({"query":"   "}), serde_json::json!({"query":1}),
        serde_json::json!({"query":"x".repeat(121)}), serde_json::json!({"query":"x","id":wanted[0]}),
        serde_json::json!({"query":"x","offset":2}), serde_json::json!({"query":"x","conversation":"other"}),
    ] {
        assert!(chat_history(&r.aether, args, 2_000).starts_with("refused:"));
    }
}

#[test]
fn a_failed_engine_turn_is_read_back_next_to_the_question_it_left_without_an_answer() {
    let r = rig(&[]);
    let failure = |conversation: &str, message: &str| crate::persistence::engine_failures::EngineFailure {
        ts: crate::collector::now_ms(), conversation: conversation.into(), user_turn: None, engine: "openai".into(), model: "m".into(), code: "provider".into(), message: message.into() };
    r.memory.record_engine_failure(&failure("otro", "en otro chat")).unwrap();
    r.model.fail.store(true, Ordering::SeqCst);
    let shown = r.aether.say("¿cómo van los agentes?").unwrap().reply;
    assert!(shown.starts_with("No pude pensar ahora: sin red hacia el proveedor"), "{shown}");
    let page = history_page(&r.aether, serde_json::json!({}), 12_000);
    let failures = page["engineFailures"].as_array().unwrap();
    assert_eq!(failures.len(), 2, "{page}");
    assert!(failures[0]["thisChat"] == true && failures[1]["thisChat"] == false && failures[0]["code"] == "network"
        && failures[0]["message"] == "sin red hacia el proveedor", "{page}");
    let asked = page["turns"].as_array().unwrap().iter().find(|t| t["text"] == "¿cómo van los agentes?").unwrap();
    assert_eq!(failures[0]["turn"], asked["id"]);
    assert!(history_page(&r.aether, serde_json::json!({"before": asked["id"].as_i64().unwrap() + 1}), 12_000).get("engineFailures").is_none(), "only the first page carries them");
}

#[test]
fn chat_history_counts_the_private_api_turns_without_showing_them() {
    let r = rig(&[]);
    r.aether.thread.add_turn(Some(&"tui".to_owned()), "user", "PRIVADO_API", 1);
    let raw = chat_history(&r.aether, serde_json::json!({}), 12_000);
    assert!(raw.contains("1 mensajes con motores por API") && !raw.contains("PRIVADO_API"), "{raw}");
}
