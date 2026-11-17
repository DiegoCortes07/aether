//! The terminal client's conversations (aether-tui-terminal-manager S12): listing, metadata and what opening writes.
use super::*;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-conversations-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every row of both conversation tables, as stored.
fn dump(path: &std::path::Path) -> (Vec<(i64, String, i64, String, String)>, Vec<(String, Option<String>, i64, i64)>) {
    let c = rusqlite::Connection::open(path).unwrap();
    let mut s = c.prepare("SELECT id, conversation, ts, role, text FROM aether_conversation_turns ORDER BY id").unwrap();
    let turns = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().flatten().collect();
    let meta = match c.prepare("SELECT conversation, title, created_at, opened_at FROM aether_conversations ORDER BY conversation") {
        Ok(mut s) => s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().flatten().collect(),
        Err(_) => Vec::new(),
    };
    (turns, meta)
}

#[test]
fn an_existing_database_with_only_tui_turns_opens_unchanged_and_lists_that_conversation_from_its_turns() {
    let dir = scratch("legacy");
    let path = dir.join("memory.db");
    {
        let m = Memory::open(&path).unwrap();
        m.conversation_add_turn("tui", "user", "¿cómo va el build?", 100).unwrap();
        m.conversation_add_turn("tui", "aether", "Va bien.", 200).unwrap();
        m.aether_add_turn("user", "del escritorio", 50).unwrap();
    }
    // A database of the build before this one: no metadata table at all.
    rusqlite::Connection::open(&path).unwrap().execute_batch("DROP TABLE aether_conversations;").unwrap();
    let before = dump(&path);

    let m = Memory::open(&path).unwrap();
    let list = m.conversation_list("tui");
    assert_eq!(dump(&path).0, before.0, "opening and listing rewrite no turn");
    assert!(dump(&path).1.is_empty(), "and write no metadata row");
    assert_eq!(list, [ConversationRow { id: "tui".into(), title: None, first_user: Some("¿cómo va el build?".into()), created_at: 100, updated_at: 200, opened_at: 0, turns: 2 }]);
    assert_eq!(m.conversation_last_opened("tui"), None, "an old database has no conversation the client switched to");
    assert_eq!(m.aether_turns(10).len(), 1, "the desktop's conversation is not part of the family");
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_list_is_one_family_newest_first_with_titles_counts_and_dates() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("tui", "user", "vieja", 10).unwrap();
    m.conversation_create("tui-aaaa1111", None, 20).unwrap();
    m.conversation_add_turn("tui-aaaa1111", "user", "media", 30).unwrap();
    m.conversation_add_turn("tui-aaaa1111", "aether", "respuesta", 31).unwrap();
    m.conversation_create("tui-bbbb2222", None, 40).unwrap();
    m.conversation_add_turn("otra", "user", "de otro cliente", 50).unwrap();
    m.conversation_add_turn("tuix", "user", "no es de la familia", 60).unwrap();
    m.conversation_rename("tui-aaaa1111", "Arreglar el login", 45).unwrap();

    let list = m.conversation_list("tui");
    let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["tui-bbbb2222", "tui-aaaa1111", "tui"], "newest first, only `tui` and `tui-…`");
    assert_eq!((list[0].turns, list[0].created_at, list[0].updated_at, list[0].first_user.as_deref()), (0, 40, 40, None));
    assert_eq!((list[1].title.as_deref(), list[1].turns, list[1].created_at, list[1].updated_at), (Some("Arreglar el login"), 2, 20, 31));
    assert_eq!(list[1].first_user.as_deref(), Some("media"));
    assert_eq!(m.conversation_last_opened("tui").as_deref(), Some("tui-bbbb2222"), "the last one created is the last opened");
}

#[test]
fn opening_a_conversation_moves_it_first_and_makes_it_the_last_opened_without_touching_a_turn() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("tui", "user", "hola", 10).unwrap();
    m.conversation_create("tui-cccc3333", None, 20).unwrap();
    let turns = m.conversation_turns("tui", 10);
    m.conversation_open("tui", 30).unwrap();
    assert_eq!(m.conversation_last_opened("tui").as_deref(), Some("tui"));
    let list = m.conversation_list("tui");
    assert_eq!(list[0].id, "tui");
    assert_eq!((list[0].created_at, list[0].opened_at, list[0].updated_at), (10, 30, 30), "a legacy conversation keeps the date of its first turn");
    assert_eq!(m.conversation_turns("tui", 10), turns);
}

#[test]
fn creating_refuses_an_existing_id_and_writes_the_first_turn_with_its_row() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("tui", "user", "hola", 10).unwrap();
    assert!(m.conversation_create("tui", None, 20).is_err(), "an id with turns already exists");
    m.conversation_create("tui-dddd4444", Some(("aether", "Resumen: hablamos del login.")), 30).unwrap();
    assert!(m.conversation_create("tui-dddd4444", None, 40).is_err(), "an id with a row already exists");
    let first: Vec<(String, String, u64)> = m.conversation_turns("tui-dddd4444", 10).into_iter().map(|t| (t.role, t.text, t.ts)).collect();
    assert_eq!(first, [("aether".to_owned(), "Resumen: hablamos del login.".to_owned(), 30)]);
    assert_eq!(m.conversation_turns("tui", 10).len(), 1, "the other conversation is untouched");
}

#[test]
fn a_rename_of_a_legacy_conversation_adds_its_row_and_keeps_its_turns() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("tui", "user", "hola", 10).unwrap();
    m.conversation_rename("tui", "Primera", 20).unwrap();
    m.conversation_rename("tui", "Primera de verdad", 25).unwrap();
    let row = m.conversation_list("tui").remove(0);
    assert_eq!((row.title.as_deref(), row.created_at, row.opened_at, row.turns), (Some("Primera de verdad"), 10, 0, 1), "a rename does not open it");
}

#[test]
fn the_desktop_wipe_also_forgets_the_conversation_metadata() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui-eeee5555", None, 10).unwrap();
    m.conversation_rename("tui-eeee5555", "Título privado", 11).unwrap();
    m.clear().unwrap();
    assert!(m.conversation_list("tui").is_empty(), "no title outlives the conversations it named");
}
