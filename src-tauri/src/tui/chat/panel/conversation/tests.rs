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
use crate::aether::{HISTORY_USER_CHARS_LARGE, MAX_HISTORY_TURN_CHARS, MAX_HISTORY_TURNS, USER_CHARS_LARGE};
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
        Ok(ProviderReply { response: r, model: "script".into(), usage: None })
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

pub(super) struct Rig {
    pub(super) panel: Panel,
    pub(super) model: Arc<Script>,
    pub(super) db: PathBuf,
    pub(super) dir: PathBuf,
    /// The spend log of the assembly, as the DeepSeek provider holds it.
    pub(super) spend: Arc<crate::assistant_deepseek::SpendLog>,
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.model.hold.store(false, Ordering::SeqCst);
        self.panel.shutdown(Duration::from_secs(2));
        // The panel holds the database open; Windows removes no open file, so it goes first.
        drop(std::mem::replace(&mut self.panel, Panel::no_session()));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Rig {
    pub(super) fn run(&mut self, line: &str) {
        self.panel.run_command(line);
        settle(&mut self.panel);
    }
    pub(super) fn run_scoped(&mut self, line: &str, session: &str) {
        self.panel.run_command_scoped(line, Some(session));
        settle(&mut self.panel);
    }
    pub(super) fn last_error(&self) -> String {
        match self.entries().last() { Some(Entry::Error(e)) => e.clone(), other => panic!("not an error: {other:?}") }
    }
    pub(super) fn last_output(&self) -> (String, String) {
        match self.entries().last() { Some(Entry::Output { title, body }) => (title.clone(), body.clone()), other => panic!("not an output: {other:?}") }
    }
    pub(super) fn last_usage(&self) -> crate::tui::chat::UsageCard {
        match self.entries().last() { Some(Entry::Usage(card)) => card.clone(), other => panic!("not a usage card: {other:?}") }
    }
    pub(super) fn say(&mut self, text: &str) {
        assert_eq!(self.panel.submit(text), Submit::Sent);
        settle(&mut self.panel);
    }
    /// What is on screen, without the time of the user's messages: it is this machine's clock.
    pub(super) fn entries(&self) -> Vec<Entry> { self.panel.log().entries().map(Entry::untimed).collect() }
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
    let spend = chat.spend.clone();
    Rig { panel: Panel::open(chat), model, db, dir, spend }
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
fn an_existing_database_with_only_tui_turns_reopens_visible_without_rewriting_the_turns() {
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
    assert_eq!(r.entries(), [user("¿cómo va el build?"), aether("Va bien: 3 tests pasan.")]);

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
    assert_eq!(again.entries(), [user("hola"), aether("Hola.")]);
    again.panel.show_current();
    assert_eq!(again.entries(), [user("hola"), aether("Hola.")]);
}

#[test]
fn persistent_chat_ui_reset_and_resume_restore_the_selected_chat_without_activation() {
    let mut r = rig(&[r#"{"say":"Respuesta."}"#]);
    let original = r.current();
    r.say("conservar esto");
    r.run("reset");
    assert_ne!(r.current(), original);
    r.say("otro hilo");
    let mut next = rig_in(r.dir.clone(), &[r#"{"say":"Respuesta."}"#]);
    assert_eq!(next.entries(), [user("otro hilo"), aether("Respuesta.")]);
    next.run(&format!("resume {original}"));
    let restarted = rig_in(r.dir.clone(), &[r#"{"say":"Respuesta."}"#]);
    assert_eq!(restarted.current(), original);
    assert_eq!(restarted.entries(), [user("conservar esto"), aether("Respuesta.")]);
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
fn fork_lists_message_numbers_then_opens_an_isolated_prefix_and_tree_navigates_by_resume() {
    let mut r = rig(&[r#"{"say":"first answer"}"#, r#"{"say":"second answer"}"#]);
    let source = r.current();
    r.say("first question");
    r.say("second question");
    let original = r.memory().conversation_turns(&source, 10);
    r.run("fork");
    let (_, menu) = r.last_output();
    assert!(menu.contains("1. user: first question") && menu.contains("4. aether: second answer"), "{menu}");

    r.run("fork 2");
    let branch = r.current();
    assert_ne!(branch, source);
    assert_eq!(r.memory().conversation_turns(&branch, 10).iter().map(|turn| turn.text.as_str()).collect::<Vec<_>>(), ["first question", "first answer"]);
    assert_eq!(r.memory().conversation_turns(&source, 10), original);
    let restarted = rig_in(r.dir.clone(), &[r#"{"say":"unused"}"#]);
    assert_eq!(restarted.current(), branch, "the last-opened branch is the restart target");
    assert_eq!(restarted.entries(), [user("first question"), aether("first answer")]);

    r.run("tree");
    let (_, tree) = r.last_output();
    assert!(tree.contains(&source) && tree.contains(&branch), "{tree}");
    assert!(tree.contains("↳") && tree.contains("mensaje 2"), "show the parent edge, not a second flat resume list: {tree}");
    r.run(&format!("resume {source}"));
    assert_eq!(r.current(), source, "navigation uses the normal saved-chat resume path");
}

#[test]
fn fork_numbers_the_stored_history_instead_of_renumbering_the_last_fifty_rows() {
    let mut r = rig(&[]);
    let source = r.current();
    for n in 0..64 { r.memory().conversation_add_turn(&source, "user", &format!("message {n}"), n + 1).unwrap(); }
    r.run("fork");
    let (_, menu) = r.last_output();
    assert!(menu.contains("1. user: message 0\n") && menu.contains("64. user: message 63"), "{menu}");
    r.run("fork 1");
    assert_ne!(r.current(), source);
    assert_eq!(r.memory().conversation_turns(&r.current(), 100).len(), 1);
}

#[test]
fn clone_copies_the_whole_saved_transcript_without_changing_its_source() {
    let mut r = rig(&[r#"{"say":"answer"}"#]);
    let source = r.current();
    r.say("question");
    let original = r.memory().conversation_turns(&source, 10);
    r.run("clone");
    let child = r.current();
    assert_ne!(child, source);
    let copied = r.memory().conversation_turns(&child, 10);
    assert_eq!(copied.iter().map(|turn| (&turn.role, &turn.text)).collect::<Vec<_>>(), original.iter().map(|turn| (&turn.role, &turn.text)).collect::<Vec<_>>());
    assert!(copied.iter().zip(original.iter()).all(|(new, old)| new.id != old.id));
    assert_eq!(r.memory().conversation_turns(&source, 10), original);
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
fn public_reset_keeps_the_agy_worker_but_starts_a_fresh_session_and_history() {
    use serde_json::Value;
    let (provider, dir) = crate::assistant_agy::fake_acp(r#"
      const history = text.split('<history>\n')[1]?.split('</history>')[0];
      const state = { generation, initCount, sid, promptCount: prompts.length,
        first: text.includes('first-fixture-marker'), second: text.includes('second-fixture-marker'),
        emptyHistory: history === '' };
      emitChunk(JSON.stringify({say: JSON.stringify(state), calls: []}));
      complete();
    "#);
    // Use the rig's shutdown/cleanup even if an assertion fails; only the fake AGY answers.
    let db = dir.join(crate::persistence::DB_FILE);
    drop(Memory::open(&db).unwrap());
    let parts = assistant::Parts { store: Arc::new(EventStore::new(32)), usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
    let chat = assistant::assemble_with(&db, parts, move || assistant::Providers {
        primary: Arc::new(provider), fallback: None, limits: crate::assistant::Limits::default(), key_reader: Arc::new(|| None),
    }, Arc::new(NoHost)).ok().unwrap();
    let spend = chat.spend.clone();
    let model = Arc::new(Script { replies: Mutex::default(), prompts: Mutex::default(), hold: AtomicBool::new(false) });
    let mut r = Rig { panel: Panel::open(chat), model, db, dir, spend };
    let read = |r: &Rig, id: &str| {
        let turns = r.memory().conversation_turns(id, 10);
        assert_eq!(turns.len(), 2);
        serde_json::from_str::<Value>(&turns[1].text).unwrap()
    };
    let old = r.current();
    r.say("first-fixture-marker");
    let first = read(&r, &old);
    r.run("reset");
    let new = r.current();
    assert_ne!(old, new);
    r.say("second-fixture-marker");
    let second = read(&r, &new);
    assert_eq!(first["first"], true);
    assert_eq!(first["initCount"], 1);
    assert_eq!(second["generation"], first["generation"]);
    assert_eq!(second["initCount"], 1);
    assert_ne!(second["sid"], first["sid"]);
    assert_eq!(second["promptCount"], 1);
    assert_eq!(second["second"], true);
    assert_eq!(second["first"], false);
    assert_eq!(second["emptyHistory"], true);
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
fn compact_summarises_with_the_model_and_the_screen_shows_the_new_conversation_starting_with_the_summary() {
    let mut r = rig(&[r#"{"say":"Hola."}"#, r#"{"say":"Hablamos del login; falta probarlo."}"#, r#"{"say":"Sigo."}"#]);
    r.say("arregla el login");
    let before = dump(&r.db);
    r.run("compact");
    let summary = "Resumen de la conversación anterior «arregla el login» (tui): Hablamos del login; falta probarlo.";
    assert_eq!(r.entries(), [aether(summary)], "the screen shows the new conversation: its summary");
    assert_eq!(r.panel.inspector_memory().compactions, 1);
    let new = r.current();
    assert_eq!(r.panel.note().map(str::to_owned), Some(format!(
        "Resumida con el modelo (agy): sigues en «sin título» ({new}), que empieza con ese resumen; «arregla el login» (tui) sigue guardada (/resume).")));
    assert!(r.prompts()[1].starts_with(crate::assistant::INFERENCE_MARKER), "one explicit model call, never recorded as an agent session");
    let after = dump(&r.db);
    assert!(before.0.iter().all(|row| after.0.contains(row)), "nothing stored was deleted");
    assert_eq!(after.0.len(), before.0.len() + 1, "one line was added: the summary");
    r.say("¿y ahora?");
    assert!(r.prompts()[2].contains(&format!("<history>\naether: {summary}\n</history>")), "{}", r.prompts()[2]);
}

#[test]
fn a_compact_whose_summary_fails_changes_nothing_on_screen_or_in_storage() {
    let mut r = rig(&[r#"{"say":"Hola."}"#, "   "]);
    r.say("hola");
    let before = dump(&r.db);
    r.run("compact");
    assert_eq!(r.last_error(), "El modelo no devolvió ningún resumen; no se cambió nada. Uso: /compact");
    assert_eq!(r.panel.inspector_memory().compactions, 0);
    assert_eq!(r.entries()[..2], [user("hola"), aether("Hola.")], "the conversation stays on screen");
    assert_eq!(dump(&r.db), before);
    assert_eq!(r.current(), "tui");
}

#[test]
fn export_writes_new_markdown_files_in_the_exports_folder_never_overwriting_and_reports_the_absolute_path() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    let exports = r.dir.join("exports");
    let day = &crate::assistant::fmt_utc(crate::collector::now_ms())[..10];
    r.run("export");
    let first = exports.join(format!("aether-hola-{day}.md"));
    let shown = |p: &Path| std::path::absolute(p).unwrap().display().to_string();
    assert_eq!(r.panel.note().map(str::to_owned), Some(format!("Exportada «hola» (tui) (2 turnos) a {}", shown(&first))));
    let text = std::fs::read_to_string(&first).unwrap();
    assert!(text.starts_with("# hola\n\n- Conversación: `tui`\n- Exportada: ") && text.contains("\n- Proveedor: ") && text.contains("- Turnos: 2\n"), "{text}");
    assert!(text.contains("\n### Tú · ") && text.contains("\n\nhola\n") && text.contains("\n### AETHER · ") && text.ends_with("\n\nHola.\n"), "{text}");
    r.run("export");
    assert!(exports.join(format!("aether-hola-{day}-2.md")).is_file(), "a second export is a new file");
    assert_eq!(std::fs::read_to_string(&first).unwrap(), text, "and the first is untouched");
    r.run("export notas");
    assert!(exports.join("notas.md").is_file());
    r.run("export notas.md");
    assert_eq!(r.last_error(), format!("Ya existe {}: no lo sobrescribo; elige otro nombre. Uso: /export [archivo]", shown(&exports.join("notas.md"))));
    r.run("reset");
    r.run("export");
    assert_eq!(r.last_error(), "Esta conversación no tiene turnos guardados: no hay nada que exportar. Uso: /export [archivo]");
}

#[test]
fn copy_hands_the_loop_the_last_answer_the_nth_one_or_the_last_code_block() {
    let mut r = rig(&[r#"{"say":"Primera."}"#, r#"{"say":"Mira:\n```rust\nfn main() {}\n```\nListo."}"#]);
    r.run("copy");
    assert_eq!(r.panel.note(), Some("No hay ninguna respuesta de AETHER en pantalla que copiar. Uso: /copy [n|código]"));
    r.say("uno");
    r.say("dos");
    r.run("copy");
    assert_eq!(r.panel.take_requests(), [Request::Copy("Mira:\n```rust\nfn main() {}\n```\nListo.".into())]);
    assert_eq!(r.panel.note(), Some("Copiando la última respuesta de AETHER (37 caracteres)."));
    r.run("copy 2");
    assert_eq!(r.panel.take_requests(), [Request::Copy("Primera.".into())]);
    assert_eq!(r.panel.note(), Some("Copiando la respuesta 2 contando desde la última (8 caracteres)."));
    r.run("copy código");
    assert_eq!(r.panel.take_requests(), [Request::Copy("fn main() {}".into())]);
    assert_eq!(r.panel.note(), Some("Copiando el último bloque de código de la última respuesta (1 línea)."));
    r.run("copy 3");
    assert_eq!(r.panel.note(), Some("Solo hay 2 respuestas de AETHER en pantalla. Uso: /copy [n|código]"));
    r.run("copy todo");
    assert_eq!(r.panel.note().map(str::to_owned), Some(usage_note("copy")));
    assert!(r.panel.take_requests().is_empty(), "a refusal asks the loop for nothing");
    assert_eq!(r.prompts().len(), 2, "copying never reaches the model");
}

#[test]
fn retry_resends_the_last_message_as_a_new_turn_and_is_refused_without_one_or_while_busy() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.run("retry");
    assert_eq!(r.panel.note(), Some("Todavía no enviaste ningún mensaje en esta conversación. Uso: /retry"));
    r.say("¿cómo va el build?");
    r.panel.run_command("retry");
    assert_eq!(r.panel.note(), Some("Reenviado: «¿cómo va el build?»."), "said while the turn runs");
    settle(&mut r.panel);
    assert_eq!(r.entries()[2..], [user("¿cómo va el build?"), aether("Hola.")], "the message is on screen again, with its answer");
    assert_eq!(r.prompts().len(), 2);
    assert!(r.prompts()[1].contains("User: ¿cómo va el build?"), "{}", r.prompts()[1]);
    let texts: Vec<String> = r.memory().conversation_turns("tui", 10).into_iter().map(|t| t.text).collect();
    assert_eq!(texts, ["¿cómo va el build?", "Hola.", "¿cómo va el build?", "Hola."], "a new turn; nothing deleted");
    r.model.hold.store(true, Ordering::SeqCst);
    assert_eq!(r.panel.submit("otra"), Submit::Sent);
    r.panel.run_command("retry");
    assert_eq!(r.panel.note(), Some(BUSY_NOTE));
    r.model.hold.store(false, Ordering::SeqCst);
    settle(&mut r.panel);
    r.run("reset");
    r.run("retry");
    assert_eq!(r.panel.note(), Some("Todavía no enviaste ningún mensaje en esta conversación. Uso: /retry"), "the message was the other conversation's");
}

#[test]
fn context_says_what_the_model_sees_now() {
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.say("hola");
    r.run_scoped("context", "sess-1");
    let (title, body) = r.last_output();
    assert_eq!(title, "Contexto");
    let lines: Vec<&str> = body.lines().collect();
    assert!(lines[0].starts_with("Proveedor: auto (responde agy) · modelo: "), "{body}");
    assert_eq!(lines[1], "Conversación: «hola» (tui) · 2 turnos guardados");
    // AGY reads as much as DeepSeek since 7f4d163; its prompt history can use the bounded large-budget window.
    assert_eq!(lines[2], format!("Al modelo van, en cada paso de un turno: los últimos 2 de esos turnos (hasta {MAX_HISTORY_TURNS}; los tuyos hasta {HISTORY_USER_CHARS_LARGE} caracteres, los de AETHER hasta {MAX_HISTORY_TURN_CHARS} o completos si queda espacio), tu mensaje (hasta {USER_CHARS_LARGE} caracteres con este motor, con sus saltos de línea) y lo que Radar observa en ese momento (agentes, alertas, proyectos y cuota)"));
    assert_eq!(lines[3..], [
        "Todos los motores, incluido el local, guardan el historial del chat en este equipo. Si cambias de proveedor, puede recibir contexto de los mensajes anteriores.",
        "Sesión seleccionada en el radar: sess-1 (va como contexto, nunca como orden)",
        "Pregunta pendiente: no",
        "Lo que me pides lo hago sin volver a preguntar: leer, editar, ejecutar comandos, lanzar agentes y escribirles.",
        "Al lanzar un solo agente, tú eliges el modelo en su pantalla.",
        "Siempre pregunto antes de cerrar, borrar o reiniciar un agente. Publicar o usar una máquina de pago, solo si lo dices.",
        "auto_spawn, auto_create, auto_kill y auto_verify no cambian nada en este chat.",
        "Autonomía (edits): T0 · solo lectura · proyecto: ninguno · agentes vivos: 0 · motivo: project_not_allowed (la sesión seleccionada no tiene una carpeta conocida: selecciona otra del proyecto) · último checkpoint: ninguno",
        "Última respuesta según el adaptador: agy · modelo script · transporte CLI con protocolo de Aether · uso no disponible · continuidad: contexto local",
    ]);
    r.run("context");
    assert!(r.last_output().1.contains("Sesión seleccionada en el radar: ninguna"));
}

#[test]
fn cost_and_usage_show_this_process_spend_per_provider_without_inventing_zeros() {
    use crate::tui::chat::usage_card::{self, CostKind};
    let mut r = rig(&[r#"{"say":"Hola."}"#]);
    r.run("cost");
    let card = r.last_usage();
    assert_eq!(card.total_calls, 0);
    assert_eq!(card.total_usd_micros, None, "no spend is shown as none, not as zeros");
    assert!(card.rows.is_empty());
    assert!(card.active_engine.starts_with("auto (responde agy) · modelo: "), "{card:?}");
    assert!(card.provider_totals.is_empty());
    let rendered = usage_card::render(&card, 80)
        .into_iter()
        .map(|l| l.spans.into_iter().map(|s| s.content.into_owned()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rendered.contains("CONSUMO DE ESTA SESIÓN"), "{rendered}");
    assert!(!rendered.contains("CUOTAS CONOCIDAS"), "the quota section is not part of the card: {rendered}");

    // What the DeepSeek provider of this chat writes, through the same handle.
    let now = crate::collector::now_ms();
    r.spend.add_for("deepseek-flash", now, crate::assistant_deepseek::Usage { cache_hit: 1_000, cache_miss: 2_000, output: 500 });
    r.spend.add_for("deepseek-flash", now, crate::assistant_deepseek::Usage { cache_hit: 0, cache_miss: 1_000, output: 100 });
    r.run("usage");
    let usage = r.last_usage();
    assert_eq!(usage.total_calls, 2);
    assert_eq!(usage.rows.len(), 1);
    assert_eq!(usage.rows[0].model, "deepseek-flash");
    assert_eq!(usage.rows[0].calls, 2);
    assert_eq!(usage.rows[0].cost, CostKind::EstimatedUsd(1_626));
    assert_eq!(usage.rows[0].cache_hit_bps, Some(2_500));
    r.run("cost");
    assert_eq!(r.last_usage(), usage, "/cost and /usage produce the same card");

    // A second model gets its own row, priced at its own rates; the total is both.
    r.spend.add_for("deepseek-v4-pro", now, crate::assistant_deepseek::Usage { cache_hit: 800, cache_miss: 200, output: 50 });
    r.run("cost");
    let card = r.last_usage();
    assert_eq!(card.total_calls, 3);
    assert_eq!(card.total_usd_micros, Some(1_626 + 497));
    assert_eq!(card.rows.iter().map(|row| (row.model.as_str(), row.calls)).collect::<Vec<_>>(), [
        ("deepseek-flash", 2),
        ("deepseek-v4-pro", 1),
    ]);
    assert_eq!(r.prompts().len(), 0, "no model call, no request");
}

#[test]
fn without_a_chat_the_conversation_commands_say_so_and_wrong_arguments_get_the_usage() {
    let mut panel = Panel::no_session();
    for line in ["reset", "resume", "resume 1", "rename Algo", "undo", "compact", "export", "export x.md"] {
        panel.run_command(line);
        assert_eq!(panel.note(), Some("Sin chat no hay conversaciones."), "{line}");
    }
    panel.run_command("retry");
    assert_eq!(panel.note(), Some("Sin chat no hay mensaje que reenviar."));
    panel.run_command("context");
    assert_eq!(panel.note(), Some("Sin chat no hay contexto que mostrar."));
    panel.run_command("copy");
    assert_eq!(panel.note(), Some("No hay ninguna respuesta de AETHER en pantalla que copiar. Uso: /copy [n|código]"));
    for line in ["cost", "usage"] {
        panel.run_command(line);
        assert_eq!(panel.note(), Some("Sin chat no hay consumo que mostrar."), "{line}");
    }
    for (line, name) in [("reset ya", "reset"), ("resume uno dos", "resume"), ("rename", "rename"), ("undo 2", "undo"), ("compact ya", "compact"),
        ("copy 0", "copy"), ("retry ya", "retry"), ("context x", "context"), ("cost hoy", "cost"), ("usage hoy", "usage")] {
        panel.run_command(line);
        assert_eq!(panel.note().map(str::to_owned), Some(usage_note(name)), "{line}");
    }
}
