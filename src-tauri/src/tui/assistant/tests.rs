use super::*;
use crate::assistant::{AssistantError, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::collections::VecDeque;

/// Answers with the next canned reply (the last one repeats) and remembers every prompt.
struct Seq { replies: Mutex<VecDeque<String>>, prompts: Arc<Mutex<Vec<String>>> }
impl Provider for Seq {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "seq".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        Ok(ProviderReply { response: r, model: "seq".into() })
    }
}

struct Fixture {
    dir: std::path::PathBuf,
    prompts: Arc<Mutex<Vec<String>>>,
    key_reads: Arc<AtomicUsize>,
}
impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!("agent-radar-tui-assistant-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Fixture { dir, prompts: Arc::default(), key_reads: Arc::default() }
}

impl Fixture {
    fn db(&self) -> std::path::PathBuf { self.dir.join(crate::persistence::DB_FILE) }
    fn create_db(&self) { drop(Memory::open(&self.db()).unwrap()); }
    fn providers(&self, replies: &[&str]) -> Providers {
        let reads = self.key_reads.clone();
        Providers {
            primary: Arc::new(Seq { replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()), prompts: self.prompts.clone() }),
            fallback: None, limits: assistant::Limits::default(),
            key_reader: Arc::new(move || { reads.fetch_add(1, Ordering::SeqCst); None }),
        }
    }
}

fn parts() -> Parts {
    let store = Arc::new(EventStore::new(8));
    let mut e = AgentEvent::new(Agent::Claude, "s1", crate::collector::now_ms(), Kind::Prompt);
    e.project = Some("C:/w/Alpha".into());
    store.push(e);
    Parts { store, usage: Arc::new(Vec::new), claude: Arc::new(ClaudeUsageStatus::default) }
}

#[test]
fn an_existing_database_builds_a_chat_bound_to_its_own_conversation() {
    let f = fixture("builds");
    f.create_db();
    let desktop = Memory::open(&f.db()).unwrap();
    desktop.aether_add_turn("user", "del escritorio", 1).unwrap();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola desde la TUI."}"#])).ok().expect("builds over an existing database");

    assert_eq!(f.key_reads.load(Ordering::SeqCst), 0, "assembling never reads the DeepSeek key");
    assert_eq!(chat.backend.aether.say("hola").unwrap().reply, "Hola desde la TUI.");
    assert!(f.key_reads.load(Ordering::SeqCst) > 0, "a turn reads it through the injected reader, on the request");
    let memory = chat.backend.assistant.memory().unwrap();
    let rows: Vec<(String, String)> = memory.conversation_turns(CONVERSATION, 10).into_iter().map(|t| (t.role, t.text)).collect();
    assert_eq!(rows, [("user", "hola"), ("aether", "Hola desde la TUI.")].map(|(a, b)| (a.to_owned(), b.to_owned())));
    assert_eq!(desktop.aether_turns(10).len(), 1, "the desktop conversation, read by another connection, is untouched");

    let events: Vec<AetherEvent> = chat.events.try_iter().collect();
    assert!(events.iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: true } if text == "Hola desde la TUI.")), "{events:?}");
    chat.backend.aether.forget();
    assert!(memory.conversation_turns(CONVERSATION, 10).is_empty());
    assert_eq!(desktop.aether_turns(10).len(), 1, "forget from the TUI clears only its conversation");
    assert!(chat.events.try_iter().any(|e| e == AetherEvent::Cleared));
}

#[test]
fn without_a_database_the_chat_is_unavailable_and_nothing_is_created() {
    let f = fixture("absent");
    let mut built = false;
    let out = assemble(&f.db(), parts(), || { built = true; f.providers(&[]) });
    assert_eq!(out.err(), Some(UNAVAILABLE));
    assert!(!built, "no provider is even constructed");
    assert!(!f.db().exists(), "the database file was not created");
    assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "nothing else was created next to it");

    // A missing folder stays missing too.
    let absent_dir = f.dir.join("never-made");
    let root = DataRoot::new(absent_dir.clone()).unwrap();
    assert_eq!(open(&root, parts()).err(), Some(UNAVAILABLE));
    assert!(!absent_dir.exists());
    assert!(UNAVAILABLE.starts_with("Chat no disponible"));
}

#[test]
fn an_action_the_model_asks_for_is_refused_while_no_terminal_is_wired() {
    let f = fixture("refusal");
    f.create_db();
    let on = crate::persistence::AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    Memory::open(&f.db()).unwrap().set_settings(&on, 1).unwrap();
    let call = r#"{"say":"","calls":[{"tool":"message_agent","args":{"target":"t-gs1","text":"ls"}}]}"#;
    let chat = assemble(&f.db(), parts(), || f.providers(&[call, r#"{"say":"No pude."}"#])).ok().unwrap();
    chat.backend.aether.say("escribe ls en la terminal").unwrap();
    let refused: Vec<String> = chat.events.try_iter().filter_map(|e| match e {
        AetherEvent::Tool { ok: false, summary, .. } => Some(summary),
        _ => None,
    }).collect();
    assert!(refused.iter().any(|s| s.to_lowercase().contains("no hay conexión con las terminales de radar")), "{refused:?}");
    assert_eq!(chat.backend.assistant.terminals().is_none(), true, "no terminal is wired by the assembly");
}

#[test]
fn the_quota_section_says_sin_datos_for_what_the_client_does_not_have() {
    let f = fixture("quota");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola."}"#])).ok().unwrap();
    chat.backend.aether.say("hola").unwrap();
    let prompt = f.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("## Quota"), "{prompt}");
    assert!(prompt.contains("Claude Code: sin datos"), "{prompt}");
    assert!(prompt.contains("OpenCode: sin cuota del proveedor"), "{prompt}");
    assert!(!prompt.contains("este proceso no recibe informes de cuota"), "the TUI wires the quota source");
}

#[test]
fn the_prompt_for_the_tui_is_the_one_the_engine_builds_for_any_conversation() {
    // S12: the instructions are the engine's own; the TUI adds only its own data to the world.
    let f = fixture("prompt");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola."}"#])).ok().unwrap();
    chat.backend.aether.say("hola").unwrap();
    let prompt = f.prompts.lock().unwrap()[0].clone();
    assert!(prompt.starts_with(assistant::INFERENCE_MARKER), "{prompt}");
    assert!(prompt.contains("You are AETHER, the user's staff engineer"), "{prompt}");
    assert!(prompt.contains("<history>\n</history>"), "a fresh conversation has no history: {prompt}");
}

// Designed by the independent verifier.
#[test]
fn an_unusable_database_path_is_reported_without_building_providers_or_touching_the_file() {
    let d = fixture("dir");
    std::fs::create_dir_all(d.db()).unwrap();
    assert_eq!(assemble(&d.db(), parts(), || d.providers(&[])).err(), Some(UNAVAILABLE));
    let g = fixture("garbage");
    std::fs::write(g.db(), b"not a database, just words that are long enough to be a header? no.").unwrap();
    let before = std::fs::read(g.db()).unwrap();
    let mut built = false;
    assert_eq!(assemble(&g.db(), parts(), || { built = true; g.providers(&[]) }).err(), Some(UNREADABLE));
    assert!(!built);
    assert_eq!(std::fs::read(g.db()).unwrap(), before);
}
