//! The conversation commands through the chat panel (aether-tui-terminal-manager S12): typed, run on the turn thread,
//! answered on screen. The real engine over a temporary database, a host with no terminals and a model that answers
//! from a list and remembers every prompt.
use super::super::*;
use crate::assistant::actions::Terminals;
use crate::assistant::{AssistantError, Provider, ProviderReply};
use crate::persistence::Memory;
use crate::store::EventStore;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use crate::tui::chat::Entry;
use crate::tui::commands::direct::usage_note;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Answers with the next reply (the last one repeats); with `hold`, stays in the call until it is released.
pub(super) struct Script { replies: Mutex<VecDeque<String>>, prompts: Mutex<Vec<String>>, pub(super) hold: AtomicBool }
impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        while self.hold.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); }
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        Ok(ProviderReply { response: r, model: "script".into() })
    }
}

struct NoHost;
impl Terminals for NoHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![]) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Ok(()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Ok("n".into()) }
}

pub(super) struct Rig { pub(super) panel: Panel, pub(super) model: Arc<Script>, pub(super) db: PathBuf, pub(super) dir: PathBuf }
impl Drop for Rig {
    fn drop(&mut self) {
        self.model.hold.store(false, Ordering::SeqCst);
        self.panel.shutdown(Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Rig {
    pub(super) fn run(&mut self, line: &str) {
        self.panel.run_command(line);
        settle(&mut self.panel);
    }
    pub(super) fn say(&mut self, text: &str) {
        assert_eq!(self.panel.submit(text), Submit::Sent);
        settle(&mut self.panel);
    }
    pub(super) fn entries(&self) -> Vec<Entry> { self.panel.log().entries().cloned().collect() }
    pub(super) fn memory(&self) -> Memory { Memory::open(&self.db).unwrap() }
    pub(super) fn prompts(&self) -> Vec<String> { self.model.prompts.lock().unwrap().clone() }
    /// The id of the conversation the engine reads and writes now.
    pub(super) fn current(&self) -> String {
        self.memory().conversation_list("tui").into_iter().max_by_key(|c| c.opened_at).filter(|c| c.opened_at > 0).map(|c| c.id).unwrap_or_else(|| "tui".into())
    }
}

/// Waits for the job (or turn) to end and drains what it said.
pub(super) fn settle(panel: &mut Panel) {
    let start = Instant::now();
    while panel.busy() {
        panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "the job never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    panel.poll();
}

pub(super) fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-tui-conversations-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A chat over the database at `dir` (which must exist), answering with `replies`.
pub(super) fn rig_in(dir: PathBuf, replies: &[&str]) -> Rig {
    let db = dir.join(crate::persistence::DB_FILE);
    if !db.is_file() { drop(Memory::open(&db).unwrap()); }
    let model = Arc::new(Script { replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()), prompts: Mutex::new(vec![]), hold: AtomicBool::new(false) });
    let provider = model.clone();
    let parts = assistant::Parts { store: Arc::new(EventStore::new(32)), usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
    let chat = assistant::assemble_with(&db, parts, move || assistant::Providers {
        primary: provider, fallback: None, limits: crate::assistant::Limits::default(), key_reader: Arc::new(|| None),
    }, Arc::new(NoHost)).ok().expect("assembles over an existing database");
    Rig { panel: Panel::open(chat), model, db, dir }
}

pub(super) fn rig(replies: &[&str]) -> Rig { rig_in(scratch(), replies) }

pub(super) fn user(text: &str) -> Entry { Entry::User(text.into()) }
pub(super) fn aether(text: &str) -> Entry { Entry::Aether { text: text.into(), is_final: true } }

/// Every stored line of the `tui` family and every metadata row, as stored: what "nothing was deleted" compares.
pub(super) fn dump(db: &Path) -> (Vec<(i64, String, i64, String, String)>, Vec<(String, Option<String>)>) {
    let c = rusqlite::Connection::open(db).unwrap();
    let mut s = c.prepare("SELECT id, conversation, ts, role, text FROM aether_conversation_turns ORDER BY id").unwrap();
    let turns = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().flatten().collect();
    let mut s = c.prepare("SELECT conversation, title FROM aether_conversations ORDER BY conversation").unwrap();
    let meta = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
    (turns, meta)
}

#[test]
fn an_existing_database_with_only_tui_turns_opens_unchanged_and_empty_and_resume_shows_those_turns() {
    let dir = scratch();
    let db = dir.join(crate::persistence::DB_FILE);
    {
        let m = Memory::open(&db).unwrap();
        m.conversation_add_turn("tui", "user", "¿cómo va el build?", 100).unwrap();
        m.conversation_add_turn("tui", "aether", "Va bien: 3 tests pasan.", 200).unwrap();
    }
    // A database of the build before conversations had metadata.
    rusqlite::Connection::open(&db).unwrap().execute_batch("DROP TABLE aether_conversations;").unwrap();
    let mut r = rig_in(dir, &[r#"{"say":"Seguimos."}"#]);
    let (turns, meta) = dump(&r.db);
    assert_eq!(turns.len(), 2);
    assert!(meta.is_empty(), "opening writes no metadata row");
    assert!(r.entries().is_empty(), "the chat still opens empty (S27)");

    r.run("resume tui");
    assert_eq!(r.entries(), [user("¿cómo va el build?"), aether("Va bien: 3 tests pasan.")], "/resume shows where the user left off");
    assert_eq!(r.panel.note(), Some("De vuelta en «¿cómo va el build?» (tui) · 2 turnos guardados."));
    assert_eq!(dump(&r.db).0, turns, "going back rewrites no turn");
    r.say("¿y ahora?");
    assert!(r.prompts()[0].contains("<history>\nuser: ¿cómo va el build?\naether: Va bien: 3 tests pasan.\n</history>"), "{}", r.prompts()[0]);
}

#[test]
fn show_current_draws_the_last_turns_of_the_current_conversation() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    let mut again = rig_in(r.dir.clone(), &[r#"{"say":"Hola."}"#]);
    assert!(again.entries().is_empty(), "a new start opens empty");
    again.panel.show_current();
    assert_eq!(again.entries(), [user("hola"), aether("Hola.")]);
}

#[test]
fn bare_resume_lists_the_conversations_newest_first_numbered_with_the_current_one_marked() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("primera conversación");
    r.run("reset");
    r.say("segunda conversación");
    let new = r.current();
    r.run("resume");
    let Some(Entry::Output { title, body }) = r.entries().last().cloned() else { panic!("{:?}", r.entries()) };
    assert_eq!(title, "Conversaciones (2)");
    let rows: Vec<&str> = body.lines().collect();
    assert!(rows[0].starts_with(&format!("1. «segunda conversación» · {new} · ")) && rows[0].ends_with(" · 2 turnos · actual"), "{body}");
    assert!(rows[1].starts_with("2. «primera conversación» · tui · ") && rows[1].ends_with(" · 2 turnos"), "{body}");
    assert_eq!(rows[2], "/resume <n> o /resume <id> vuelve a una; /reset empieza otra; /rename <título> nombra la actual.");
    r.run("resume 2");
    assert_eq!(r.entries(), [user("primera conversación"), aether("Hola.")], "by number, as listed");
    assert_eq!(r.current(), "tui");
    r.run("resume 7");
    assert!(matches!(r.entries().last(), Some(Entry::Error(e)) if e == "No hay ninguna conversación «7»; /resume las lista. Uso: /resume [n|id]"), "{:?}", r.entries());
    assert_eq!(r.current(), "tui", "a refusal keeps the current one");
}

#[test]
fn reset_clears_the_screen_starts_a_new_conversation_and_deletes_nothing() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    let before = dump(&r.db).0;
    r.run("reset");
    assert!(r.entries().is_empty(), "the screen is cleared");
    let new = r.current();
    assert_ne!(new, "tui");
    assert_eq!(r.panel.note().map(str::to_owned), Some(format!("Conversación nueva ({new}): la anterior sigue guardada; /resume la lista.")));
    assert_eq!(dump(&r.db).0, before, "every stored line is still there, with its id");
    r.say("otra cosa");
    assert!(r.prompts()[1].contains("<history>\n</history>"), "the new conversation starts with no context: {}", r.prompts()[1]);
    let stored = r.memory().conversation_turns(&new, 10).into_iter().map(|t| t.text).collect::<Vec<_>>();
    assert_eq!(stored, ["otra cosa", "Hola."]);
    assert_eq!(r.memory().conversation_turns("tui", 10).len(), 2, "the old conversation is untouched");
}

#[test]
fn conversation_commands_are_refused_while_a_turn_runs_and_change_nothing() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.model.hold.store(true, Ordering::SeqCst);
    assert_eq!(r.panel.submit("hola"), Submit::Sent);
    for line in ["reset", "resume", "resume tui", "rename Algo"] {
        r.panel.run_command(line);
        assert_eq!(r.panel.note(), Some(BUSY_NOTE), "{line}");
    }
    r.model.hold.store(false, Ordering::SeqCst);
    settle(&mut r.panel);
    assert_eq!(dump(&r.db).1, Vec::<(String, Option<String>)>::new(), "nothing was created or renamed");
    assert_eq!(r.current(), "tui");
}

#[test]
fn rename_names_the_current_conversation_and_the_list_shows_it() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    r.run("rename   Arreglar el login  ");
    assert_eq!(r.panel.note(), Some("Conversación renombrada: «Arreglar el login» (tui)."));
    assert_eq!(dump(&r.db).1, [("tui".to_owned(), Some("Arreglar el login".to_owned()))]);
    assert_eq!(r.memory().conversation_turns("tui", 10).len(), 2, "metadata only");
    r.run("resume");
    assert!(r.entries().last().is_some_and(|e| matches!(e, Entry::Output { body, .. } if body.starts_with("1. «Arreglar el login» · tui · "))));
}

#[test]
fn undo_deletes_exactly_the_last_exchange_from_storage_and_screen_and_says_what_it_removed() {
    let mut r = rig(&[r#"{"say":"Uno."}"#, r#"{"say":"De la otra."}"#, r#"{"say":"Dos."}"#]);
    r.say("primera");
    r.run("reset");
    r.say("en la otra");
    let other = r.current();
    r.run("resume tui");
    r.say("segunda");
    r.run("help");
    let before = dump(&r.db);
    r.run("undo");
    let after = dump(&r.db);
    let gone: Vec<(String, String, String)> = before.0.iter().filter(|row| !after.0.contains(row)).map(|row| (row.1.clone(), row.3.clone(), row.4.clone())).collect();
    assert_eq!(gone, [("tui".into(), "user".into(), "segunda".into()), ("tui".into(), "aether".into(), "Dos.".into())], "exactly that exchange");
    assert_eq!(after.0.len(), before.0.len() - 2, "every other row is still there, identical");
    assert_eq!(after.1, before.1, "no metadata changed");
    assert_eq!(r.memory().conversation_turns(&other, 10).len(), 2, "the other conversation is untouched");
    assert_eq!(r.panel.note(), Some("Deshecho: borré tu mensaje «segunda» y la respuesta de AETHER de esta conversación."));
    let shown = r.entries();
    assert_eq!(shown[..2], [user("primera"), aether("Uno.")], "older turns stay on screen");
    assert!(matches!(&shown[2..], [Entry::Output { title, .. }] if title == "Comandos"), "what a command printed stays: {shown:?}");

    r.run("undo");
    assert_eq!(r.entries().len(), 1, "the next /undo takes the exchange before it");
    assert!(r.memory().conversation_turns("tui", 10).is_empty());
    r.run("undo");
    assert!(matches!(r.entries().last(), Some(Entry::Error(e)) if e == "No hay ningún mensaje tuyo que deshacer en esta conversación. Uso: /undo"), "{:?}", r.entries());
    assert_eq!(r.memory().conversation_turns(&other, 10).len(), 2);
}

#[test]
fn undo_after_clear_still_deletes_the_stored_exchange_and_says_it_was_not_on_screen() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    r.run("clear");
    r.run("undo");
    assert_eq!(r.panel.note(), Some("Deshecho: borré tu mensaje «hola» y la respuesta de AETHER de esta conversación (no estaba en pantalla)."));
    assert!(r.memory().conversation_turns("tui", 10).is_empty());
}

#[test]
fn undo_is_refused_while_a_turn_runs_and_deletes_nothing() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    let before = dump(&r.db);
    r.model.hold.store(true, Ordering::SeqCst);
    assert_eq!(r.panel.submit("otra"), Submit::Sent);
    r.panel.run_command("undo");
    assert_eq!(r.panel.note(), Some(BUSY_NOTE));
    r.model.hold.store(false, Ordering::SeqCst);
    settle(&mut r.panel);
    assert_eq!(dump(&r.db).0[..before.0.len()], before.0[..], "nothing stored before was deleted");
    assert_eq!(dump(&r.db).0.len(), before.0.len() + 2, "and the running turn was stored whole");
}

#[test]
fn without_a_chat_the_conversation_commands_say_so_and_wrong_arguments_get_the_usage() {
    let mut panel = Panel::no_session();
    for line in ["reset", "resume", "resume 1", "rename Algo", "undo"] {
        panel.run_command(line);
        assert_eq!(panel.note(), Some("Sin chat no hay conversaciones."), "{line}");
    }
    for (line, name) in [("reset ya", "reset"), ("resume uno dos", "resume"), ("rename", "rename"), ("undo 2", "undo")] {
        panel.run_command(line);
        assert_eq!(panel.note().map(str::to_owned), Some(usage_note(name)), "{line}");
    }
}
