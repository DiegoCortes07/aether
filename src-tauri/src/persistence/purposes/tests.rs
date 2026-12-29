use super::*;

fn client(chat: &str) -> Scope {
    Scope { family: "tui".into(), chat: chat.into(), project: None, overview: false }
}

fn begin(db: &Memory, scope: &Scope) -> Purpose {
    let id = db.insert_chat_turn(&scope.chat, "user", "Quiero preparar el entorno", 10).unwrap();
    let purpose = Purpose::new(scope, id, 10, "Preparar el entorno".into());
    db.edit_purposes(scope, id, &[&purpose], Some(id)).unwrap();
    db.purpose_book(scope).unwrap().unwrap().items.remove(0)
}

#[test]
fn projects_private_chats_and_families_are_separate_even_for_overviews() {
    let db = Memory::open_in_memory().unwrap();
    let mut owner = client("tui");
    owner.project = Some("/work/a".into());
    let mut item = begin(&db, &owner);
    let mut next = client("tui-new");
    next.project = Some("/work/b".into());
    assert!(db.purpose_book(&next).unwrap().unwrap().items.is_empty());
    next.project = Some("/work/a".into());
    assert_eq!(db.purpose_book(&next).unwrap().unwrap().items.len(), 1);
    let other = Scope { chat: "different".into(), family: "different".into(), ..next.clone() };
    assert!(db.purpose_book(&other).unwrap().unwrap().items.is_empty());
    let control = db.insert_chat_turn("tui", "user", "Solo este proyecto", 12).unwrap();
    item.restricted = true;
    db.edit_purposes(&owner, control, &[&item], Some(item.id)).unwrap();
    next.project = None;
    next.overview = true;
    assert!(db.purpose_book(&next).unwrap().unwrap().items.is_empty());
    db.exclude_purposes(&owner, control, true).unwrap();
    assert!(db.purpose_book(&owner).unwrap().is_none());
    db.exclude_purposes(&owner, control, false).unwrap();
    assert!(db.purpose_book(&owner).unwrap().unwrap().items.is_empty(), "no resurrection");
}

#[test]
fn undo_forget_and_late_notices_obey_the_source_turn_and_revision() {
    let db = Memory::open_in_memory().unwrap();
    let source = client("tui");
    let other = client("tui-next");
    let mut item = begin(&db, &source);
    let turn = db.insert_chat_turn("tui-next", "user", "Falta verificar", 20).unwrap();
    item.put("next", turn, 20, "Verificar");
    assert!(db.edit_purposes(&source, turn, &[&item], Some(item.id)).is_err(), "wrong user turn");
    db.edit_purposes(&other, turn, &[&item], Some(item.id)).unwrap();
    let mut seen = db.purpose_book(&other).unwrap().unwrap();
    assert_eq!(seen.focus, Some(item.id));
    let mut updated = seen.items.remove(0);
    updated.put("signal", turn, 30, "reportado");
    db.observe_purpose(&other, &updated, Some(("Informe, no verificación", 30))).unwrap();
    assert!(db.observe_purpose(&other, &updated, Some(("duplicado", 31))).is_err());
    assert_eq!(db.conversation_turns("tui-next", 8).len(), 2);
    db.conversation_undo("tui-next").unwrap();
    let surviving = db.purpose_book(&source).unwrap().unwrap().items.remove(0);
    assert!(surviving.parts.is_empty());
    assert_eq!(surviving.id, item.id);
    db.conversation_clear_turns("tui").unwrap();
    assert!(db.purpose_book(&other).unwrap().unwrap().items.is_empty());
    assert!(db.observe_purpose(&other, &surviving, Some(("fantasma", 40))).is_err());
}

#[test]
fn a_late_write_cannot_publish_in_an_excluded_chat_or_resurrect_a_forgotten_goal() {
    let db = Memory::open_in_memory().unwrap();
    let source = client("tui");
    let mut item = begin(&db, &source);
    let next = client("tui-other");
    let turn = db.insert_chat_turn(&next.chat, "user", "No uses este chat", 20).unwrap();
    db.exclude_purposes(&next, turn, true).unwrap();
    assert!(!db.watch_goal(&next.chat, turn, "example-agent", "claude", 21).unwrap());
    assert!(db.observe_purpose(&next, &item, Some(("private", 21))).is_err());
    assert_eq!(db.conversation_turns(&next.chat, 8).len(), 1);
    let erase = db.insert_chat_turn("tui", "user", "Olvídalo", 22).unwrap();
    item.forget = true;
    db.edit_purposes(&source, erase, &[&item], None).unwrap();
    item.forget = false;
    assert!(db.observe_purpose(&source, &item, Some(("late", 23))).is_err());
    assert!(db.purpose_book(&source).unwrap().unwrap().items.is_empty());
}

#[test]
fn excluding_a_reader_chat_never_wipes_the_owner_chat_while_excluding_a_contributor_retires_readers() {
    let db = Memory::open_in_memory().unwrap();
    let owner = client("tui");
    let reader = client("tui-reader");
    let item = begin(&db, &owner);
    db.insert_chat_turn("tui", "aether", "Entendido el entorno.", 11).unwrap();
    db.conversation_memory_edit("tui", 12, |m| { m.summary = "Resumen de tui".into(); }).unwrap();
    let read_turn = db.insert_chat_turn("tui-reader", "user", "¿Cómo vamos?", 20).unwrap();
    db.insert_chat_turn("tui-reader", "aether", "Entorno pendiente.", 21).unwrap();
    let roots = std::collections::BTreeSet::from([item.id]);
    db.link_purpose_projection(&reader, read_turn, &roots).unwrap();

    // Excluding a read-only viewer must leave the owner chat intact.
    let opt_out = db.insert_chat_turn("tui-reader", "user", "No uses este chat", 22).unwrap();
    db.exclude_purposes(&reader, opt_out, true).unwrap();
    assert_eq!(db.context_turns("tui", i64::MAX, 10).len(), 2, "owner turns must stay visible");
    assert_eq!(db.conversation_memory("tui").summary, "Resumen de tui");
    assert!(db.context_turns("tui-reader", i64::MAX, 10).is_empty(), "excluded reader stays withheld");
    let reader_origins: i64 = db.conn.lock().unwrap()
        .query_row("SELECT COUNT(*) FROM aether_context_origins WHERE turn_id=?1", [read_turn], |r| r.get(0)).unwrap();
    assert_eq!(reader_origins, 0, "reader's own origins must be removed");

    // A contributor chat that mutated the purpose MUST retire readers when excluded.
    let contributor = client("tui-contrib");
    let watcher = client("tui-watch");
    let mut updated = db.purpose_book(&contributor).unwrap().unwrap().items.remove(0);
    let contrib_turn = db.insert_chat_turn("tui-contrib", "user", "Decidimos usar rustls", 30).unwrap();
    updated.put("decision:0", contrib_turn, 30, "Usar rustls");
    db.edit_purposes(&contributor, contrib_turn, &[&updated], Some(updated.id)).unwrap();
    let watch_turn = db.insert_chat_turn("tui-watch", "user", "¿Qué decidimos?", 40).unwrap();
    db.insert_chat_turn("tui-watch", "aether", "Usar rustls.", 41).unwrap();
    db.conversation_memory_edit("tui-watch", 42, |m| { m.summary = "Resumen rustls".into(); }).unwrap();
    db.link_purpose_projection(&watcher, watch_turn, &roots).unwrap();

    let contrib_out = db.insert_chat_turn("tui-contrib", "user", "No uses este chat", 50).unwrap();
    db.exclude_purposes(&contributor, contrib_out, true).unwrap();
    assert!(db.context_turns("tui-watch", i64::MAX, 10).is_empty(), "reader of mutated purpose must be retired");
    assert!(db.conversation_memory("tui-watch").summary.is_empty());
}

#[test]
fn undo_clear_fork_pins_and_memory_clear_close_all_revocation_leaks() {
    let db = Memory::open_in_memory().unwrap();
    let owner = client("tui");
    let reader = client("tui-reader");
    let item = begin(&db, &owner);
    let read_turn = db.insert_chat_turn("tui-reader", "user", "Consulta", 20).unwrap();
    db.insert_chat_turn("tui-reader", "aether", "Respuesta basada en propósito", 21).unwrap();
    db.conversation_memory_edit("tui-reader", 22, |m| { m.summary = "Resumen lector".into(); }).unwrap();
    db.link_purpose_projection(&reader, read_turn, &std::collections::BTreeSet::from([item.id])).unwrap();

    // /undo in owner must retire reader's projection BEFORE DELETE triggers erase origins.
    db.conversation_undo("tui").unwrap();
    assert!(db.context_turns("tui-reader", i64::MAX, 10).is_empty(), "undo must retire cross-chat origins");
    assert!(db.context_page("tui-reader", i64::MAX, 10).unwrap().is_empty());
    assert!(db.conversation_memory("tui-reader").summary.is_empty());

    // /clear in owner must also retire cross-chat projections.
    let item2 = begin(&db, &owner);
    let read2 = db.insert_chat_turn("tui-reader", "user", "Consulta 2", 30).unwrap();
    db.insert_chat_turn("tui-reader", "aether", "Respuesta 2", 31).unwrap();
    db.conversation_memory_edit("tui-reader", 32, |m| { m.summary = "Resumen lector 2".into(); }).unwrap();
    db.link_purpose_projection(&reader, read2, &std::collections::BTreeSet::from([item2.id])).unwrap();
    db.conversation_clear_turns("tui").unwrap();
    assert!(db.context_page("tui-reader", i64::MAX, 10).unwrap().is_empty(), "clear must retire cross-chat origins");
    assert!(db.conversation_memory("tui-reader").summary.is_empty());

    // Forking a chat must drop pins backed by withheld turn IDs while keeping valid pins.
    let kept_turn = db.insert_chat_turn("tui-forksrc", "user", "Fijar: usar SQLite WAL", 40).unwrap();
    let withheld_turn = db.insert_chat_turn("tui-forksrc", "user", "Fijar: paleta calipso", 41).unwrap();
    db.conn.lock().unwrap().execute("INSERT INTO aether_context_withheld VALUES (?1)", [withheld_turn]).unwrap();
    let pins_json = serde_json::json!([
        {"text": "usar SQLite WAL", "turn_id": kept_turn},
        {"text": "paleta calipso", "turn_id": withheld_turn},
    ]).to_string();
    db.conversation_memory_edit("tui-forksrc", 42, |m| { m.summary = "Resumen".into(); m.pins = pins_json.clone(); }).unwrap();
    db.conversation_clone("tui-forksrc", "tui-forkdst", 43).unwrap();
    let cloned_pins = db.conversation_memory("tui-forkdst").pins;
    assert!(cloned_pins.contains("SQLite WAL") && !cloned_pins.contains("calipso"), "{cloned_pins}");

    // Memory::clear must wipe every purpose/context/notice table before VACUUM.
    let s = client("tui-wipe");
    let _ = begin(&db, &s);
    db.add_agent_notice(Some("tui-wipe"), "sess-1", "done", 1, "Aviso", 50).unwrap();
    let t_ex = db.insert_chat_turn("tui-excl", "user", "No usar", 51).unwrap();
    db.exclude_purposes(&client("tui-excl"), t_ex, true).unwrap();
    db.clear().unwrap();
    let count = |table: &str| -> i64 {
        db.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    };
    for table in [
        "aether_purposes", "aether_purpose_parts", "aether_purpose_focus", "aether_purpose_exclusions",
        "aether_context_origins", "aether_context_withheld", "aether_agent_notices",
    ] {
        assert_eq!(count(table), 0, "{table} should be empty after Memory::clear");
    }
}

#[test]
fn purpose_page_orders_by_touched_cursor_filters_view_in_sql_and_allows_id_across_views() {
    let db = Memory::open_in_memory().unwrap();
    let scope = Scope { family: "tui".into(), chat: "tui".into(), project: None, overview: true };
    let t1 = db.insert_chat_turn("tui", "user", "Objetivo antiguo", 10).unwrap();
    let p1 = Purpose::new(&scope, t1, 10, "Antiguo".into());
    db.edit_purposes(&scope, t1, &[&p1], Some(t1)).unwrap();

    let t2 = db.insert_chat_turn("tui", "user", "Objetivo cerrado", 20).unwrap();
    let mut p2 = Purpose::new(&scope, t2, 20, "Cerrado".into());
    p2.put("state", t2, 20, "done");
    db.edit_purposes(&scope, t2, &[&p2], None).unwrap();

    let t3 = db.insert_chat_turn("tui", "user", "Solo recuerdo", 30).unwrap();
    let mut p3 = Purpose::new(&scope, t3, 30, String::new());
    p3.put("decision:0", t3, 30, "Usar modo oscuro");
    db.edit_purposes(&scope, t3, &[&p3], None).unwrap();

    let t4 = db.insert_chat_turn("tui", "user", "Objetivo reciente", 40).unwrap();
    let p4 = Purpose::new(&scope, t4, 40, "Reciente".into());
    db.edit_purposes(&scope, t4, &[&p4], Some(t4)).unwrap();

    // Touch the oldest goal at ts=100 so p.touched DESC puts p1 ahead of p4.
    let mut p1_refreshed = db.purpose_book(&scope).unwrap().unwrap().items.into_iter().find(|p| p.id == t1).unwrap();
    let t5 = db.insert_chat_turn("tui", "user", "Avance antiguo", 100).unwrap();
    p1_refreshed.put("progress", t5, 100, "Avance");
    db.edit_purposes(&scope, t5, &[&p1_refreshed], Some(t1)).unwrap();

    let pending = db.purpose_page(&scope, PageQuery { view: View::Pending, ..Default::default() }).unwrap().unwrap();
    let pending_ids: Vec<i64> = pending.items.iter().map(|p| p.id).collect();
    assert_eq!(pending_ids, vec![t1, t4], "pending must order by touched DESC, root DESC and exclude closed/standalone");

    let next_page = db.purpose_page(&scope, PageQuery { view: View::Pending, cursor: Some((100, t1)), ..Default::default() }).unwrap().unwrap();
    assert_eq!(next_page.items.iter().map(|p| p.id).collect::<Vec<_>>(), vec![t4]);

    let closed = db.purpose_page(&scope, PageQuery { view: View::Closed, ..Default::default() }).unwrap().unwrap();
    assert_eq!(closed.items.iter().map(|p| p.id).collect::<Vec<_>>(), vec![t2]);

    // Reading by id ignores view filter (VISIBLE only).
    let by_id = db.purpose_page(&scope, PageQuery { view: View::Pending, id: t2, ..Default::default() }).unwrap().unwrap();
    assert_eq!(by_id.items.len(), 1);
    assert_eq!(by_id.items[0].id, t2);
}
