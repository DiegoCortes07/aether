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
        m.aether_add_turn("user", "de la conversación antigua", 50).unwrap();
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
    assert_eq!(m.aether_turns(10).len(), 1, "the legacy conversation is not part of the family");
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
fn undo_deletes_exactly_the_last_user_line_and_what_followed_it_in_that_conversation_only() {
    let dir = scratch("undo");
    let path = dir.join("memory.db");
    let m = Memory::open(&path).unwrap();
    m.aether_add_turn("user", "de la conversación antigua", 1).unwrap();
    m.conversation_add_turn("tui", "user", "primera", 10).unwrap();
    m.conversation_add_turn("tui", "aether", "respuesta 1", 11).unwrap();
    m.conversation_add_turn("tui", "user", "segunda", 20).unwrap();
    // Another conversation's lines interleave by id with the exchange that goes.
    m.conversation_add_turn("tui-ffff6666", "user", "de la otra", 21).unwrap();
    m.conversation_add_turn("tui", "aether", "nota de progreso", 22).unwrap();
    m.conversation_add_turn("tui-ffff6666", "aether", "respuesta de la otra", 23).unwrap();
    m.conversation_add_turn("tui", "aether", "respuesta 2", 24).unwrap();
    m.conversation_rename("tui", "Con título", 25).unwrap();
    let before = dump(&path);

    let removed = m.conversation_undo("tui").unwrap();
    assert_eq!(removed.iter().map(|t| (t.role.as_str(), t.text.as_str(), t.ts)).collect::<Vec<_>>(),
        [("user", "segunda", 20), ("aether", "nota de progreso", 22), ("aether", "respuesta 2", 24)]);
    let gone: Vec<i64> = removed.iter().map(|t| t.id).collect();
    let after = dump(&path);
    let expected: Vec<_> = before.0.iter().filter(|row| !gone.contains(&row.0)).cloned().collect();
    assert_eq!(after.0, expected, "exactly those three rows went; every other row keeps its id, time and text");
    assert_eq!(after.1, before.1, "the metadata stays");
    assert_eq!(m.aether_turns(10).len(), 1, "the legacy conversation is untouched");

    assert_eq!(m.conversation_undo("tui").unwrap().iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["primera", "respuesta 1"]);
    assert!(m.conversation_undo("tui").unwrap().is_empty(), "no user line left: nothing to undo");
    assert_eq!(m.conversation_turns("tui-ffff6666", 10).len(), 2, "the other conversation keeps both lines");
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn undo_never_removes_lines_before_the_first_user_line() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui-abcd0000", Some(("aether", "Resumen de la conversación anterior: …")), 10).unwrap();
    assert!(m.conversation_undo("tui-abcd0000").unwrap().is_empty());
    assert_eq!(m.conversation_turns("tui-abcd0000", 10).len(), 1, "a compacted conversation keeps its summary");
    m.conversation_add_turn("tui-abcd0000", "user", "sigue", 20).unwrap();
    assert_eq!(m.conversation_undo("tui-abcd0000").unwrap().len(), 1);
    assert_eq!(m.conversation_turns("tui-abcd0000", 10).iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Resumen de la conversación anterior: …"]);
}

#[test]
fn the_full_wipe_also_forgets_the_conversation_metadata() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui-eeee5555", None, 10).unwrap();
    m.conversation_rename("tui-eeee5555", "Título privado", 11).unwrap();
    m.clear().unwrap();
    assert!(m.conversation_list("tui").is_empty(), "no title outlives the conversations it named");
}

#[test]
fn a_fork_copies_only_the_selected_prefix_and_links_the_child_to_its_parent() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui", None, 1).unwrap();
    m.conversation_add_turn("tui", "user", "first", 2).unwrap();
    m.conversation_add_turn("tui", "aether", "answer", 3).unwrap();
    m.conversation_add_turn("tui", "user", "later", 4).unwrap();
    let source = m.conversation_turns("tui", 10);

    let child = m.conversation_fork("tui", source[1].id, "tui-fork", 5).unwrap();

    assert_eq!(child, "tui-fork");
    assert_eq!(m.conversation_turns("tui", 10), source, "the source is never changed");
    assert_eq!(m.conversation_turns("tui-fork", 10).iter().map(|turn| turn.text.as_str()).collect::<Vec<_>>(), ["first", "answer"]);
    let related: std::collections::HashSet<String> = m.conversation_branches("tui-fork").unwrap().into_iter().map(|branch| branch.id).collect();
    assert_eq!(related, ["tui".to_owned(), "tui-fork".to_owned()].into_iter().collect());
}

#[test]
fn branch_copy_remaps_turn_metadata_and_keeps_only_source_pins_through_the_cutoff() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui", None, 1).unwrap();
    m.conversation_add_turn("tui", "user", "first", 2).unwrap();
    m.conversation_add_turn("tui", "aether", "answer", 3).unwrap();
    m.conversation_add_turn("tui", "user", "later", 4).unwrap();
    let turns = m.conversation_turns("tui", 10);
    m.conversation_memory_edit("tui", 4, |memory| {
        memory.summary = "summary includes later context".into();
        memory.pins = format!(r#"[{{"text":"early","turn_id":{}}},{{"text":"late","turn_id":{}}}]"#, turns[0].id, turns[2].id);
    }).unwrap();
    let child = m.conversation_fork("tui", turns[1].id, "tui-fork", 5).unwrap();
    let copied = m.conversation_turns(&child, 10);
    assert_ne!(copied[0].id, turns[0].id);
    assert_eq!(m.conversation_memory(&child).summary, "", "summary cutoff cannot be proven");
    let pins: serde_json::Value = serde_json::from_str(&m.conversation_memory(&child).pins).unwrap();
    assert_eq!(pins.as_array().unwrap().len(), 1);
    assert_eq!(pins[0]["text"], "early");
    assert_eq!(pins[0]["turn_id"], copied[0].id, "the retained pin follows the copied message id");
}

#[test]
fn chat_branch_copies_only_images_inside_the_prefix() {
    let m = Memory::open_in_memory().unwrap();
    let image = crate::aether::images::ImageInput { media_type:"image/png", bytes:b"\x89PNG\r\n\x1a\nsample".to_vec() };
    let first = m.insert_chat_turn_with_images("tui", "a", 1, &[image.clone()], &[0]).unwrap();
    m.insert_chat_turn_with_images("tui", "b", 2, &[image], &[0]).unwrap();
    let branch = m.conversation_fork("tui", first, "tui-other", 3).unwrap();
    let rows = m.conversation_turns(&branch, 10);
    assert_eq!(rows.len(), 1);
    m.conversation_clear_turns("tui").unwrap();
    let kept = m.chat_images(&branch, rows[0].id).unwrap();
    assert_eq!(kept.len(), 1, "branch owns its original bytes after the source was cleared");
}

#[test]
fn an_invalid_fork_does_not_create_a_branch_or_change_any_turn() {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_create("tui", None, 1).unwrap();
    m.conversation_add_turn("tui", "user", "first", 2).unwrap();
    let before = dump_db(&m);
    assert!(m.conversation_fork("tui", i64::MAX, "tui-fork", 3).is_err());
    assert_eq!(dump_db(&m).0, before.0);
    assert_eq!(m.conversation_branches("tui").unwrap().len(), 1);
}

fn dump_db(memory: &Memory) -> (Vec<(i64, String, i64, String, String)>, Vec<String>) {
    let conn = memory.conn.lock().unwrap();
    let turns = {
        let mut stmt = conn.prepare("SELECT id, conversation, ts, role, text FROM aether_conversation_turns ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().flatten().collect()
    };
    let branches = {
        let mut stmt = conn.prepare("SELECT conversation FROM aether_conversations ORDER BY conversation").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().flatten().collect()
    };
    (turns, branches)
}
