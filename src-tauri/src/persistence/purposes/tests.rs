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
        "aether_purposes", "aether_purpose_parts", "aether_purpose_entries", "aether_purpose_deps",
        "aether_purpose_focus", "aether_purpose_exclusions",
        "aether_context_origins", "aether_context_withheld", "aether_agent_notices",
    ] {
        assert_eq!(count(table), 0, "{table} should be empty after Memory::clear");
    }
}

#[test]
fn migrate_purposes_v2_adds_columns_index_and_idempotently_backfills_v1_rows() {
    let dir = std::env::temp_dir().join(format!("aether-migrate-v2-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("radar_memory.db");

    // Create a genuine v1 database BEFORE the 6 v2 columns existed.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE aether_conversation_turns (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               conversation TEXT NOT NULL,
               ts INTEGER NOT NULL,
               role TEXT NOT NULL,
               text TEXT NOT NULL
             );
             CREATE TABLE aether_purposes (
               root INTEGER PRIMARY KEY,
               family TEXT NOT NULL,
               project TEXT,
               restricted INTEGER NOT NULL,
               title TEXT NOT NULL,
               touched INTEGER NOT NULL,
               revision INTEGER NOT NULL
             );
             CREATE TABLE aether_purpose_parts (
               root INTEGER NOT NULL,
               slot TEXT NOT NULL,
               user_turn INTEGER NOT NULL,
               observed INTEGER NOT NULL,
               body TEXT NOT NULL,
               session_id TEXT,
               PRIMARY KEY(root, slot)
             );
             INSERT INTO aether_conversation_turns(id, conversation, ts, role, text) VALUES
               (1, 'tui', 100, 'user', 'standalone'),
               (2, 'tui', 200, 'user', 'done goal'),
               (3, 'tui', 300, 'user', 'cancelled goal'),
               (4, 'tui', 400, 'user', 'tomorrow goal'),
               (5, 'tui', 500, 'user', 'blocked goal'),
               (6, 'tui', 600, 'user', 'open goal');
             INSERT INTO aether_purposes(root, family, project, restricted, title, touched, revision) VALUES
               (1, 'tui', NULL, 0, '', 100, 1),
               (2, 'tui', NULL, 0, 'Done goal', 200, 1),
               (3, 'tui', NULL, 0, 'Cancelled goal', 300, 1),
               (4, 'tui', NULL, 0, 'Tomorrow goal', 400, 1),
               (5, 'tui', NULL, 0, 'Blocked goal', 500, 1),
               (6, 'tui', NULL, 0, 'Open goal', 600, 1);
             INSERT INTO aether_purpose_parts(root, slot, user_turn, observed, body, session_id) VALUES
               (2, 'state', 2, 200, 'done', NULL),
               (3, 'state', 3, 300, 'cancelled', NULL),
               (4, 'state', 4, 400, 'tomorrow', NULL),
               (4, 'after', 4, 400, '9999999', NULL),
               (5, 'block', 5, 500, 'IAM permissions', NULL);",
        ).unwrap();
    }

    let db = Memory::open(&db_path).unwrap();
    let has_idx: i64 = db.conn.lock().unwrap().query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='aether_purposes_status_touched'",
        [], |r| r.get(0),
    ).unwrap();
    assert_eq!(has_idx, 1, "v2 status+touched index must be created");

    let scope = Scope { family: "tui".into(), chat: "tui".into(), project: None, overview: true };
    let book = db.purpose_book(&scope).unwrap().unwrap();
    let by_id = |id: i64| book.items.iter().find(|p| p.id == id).unwrap();
    assert_eq!(by_id(1).kind, "standalone");
    assert_eq!(by_id(1).status, "active");
    assert_eq!(by_id(2).status, "completed");
    assert_eq!(by_id(3).status, "abandoned");
    assert_eq!(by_id(4).status, "paused");
    assert_eq!(by_id(4).wake_at, Some(9_999_999));
    assert_eq!(by_id(5).status, "blocked");
    assert_eq!(by_id(6).kind, "goal");
    assert_eq!(by_id(6).status, "active");
    assert_eq!(by_id(6).epistemic, "user_direct");

    // Mutate a migrated row in v2, then reopen to prove migration is idempotent and does not clobber v2 state.
    let reopen_turn = db.insert_chat_turn("tui", "user", "Reopen goal 2", 700).unwrap();
    db.purpose_set_status(&scope, reopen_turn, 700, SetStatusInput {
        purpose_id: Some(2),
        entry_id: None,
        status: "active".into(),
        wake_at: None,
    }).unwrap();
    drop(db);

    let db2 = Memory::open(&db_path).unwrap();
    let book2 = db2.purpose_book(&scope).unwrap().unwrap();
    assert_eq!(book2.items.iter().find(|p| p.id == 2).unwrap().status, "active");
    drop(db2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn entries_support_all_11_types_8_epistemic_tiers_6_statuses_and_enforce_check_constraints() {
    let db = Memory::open_in_memory().unwrap();
    let scope = Scope { family: "tui".into(), chat: "tui".into(), project: Some("/work/a".into()), overview: false };
    let t1 = db.insert_chat_turn("tui", "user", "Configure GCP VM", 100).unwrap();
    let goal = db.purpose_upsert_goal(&scope, t1, 100, UpsertGoalInput {
        title: Some("Configure GCP VM".into()),
        epistemic: Some("user_direct".into()),
        ..Default::default()
    }).unwrap();
    assert_eq!(goal.purpose_id, t1);
    assert_eq!(goal.revision, 1);

    // Exercise all 11 entry types and all 8 epistemic tiers (including system-only tiers in DB layer).
    for (idx, entry_type) in ENTRY_TYPES.iter().enumerate() {
        let epistemic = EPISTEMIC_TIERS[idx % EPISTEMIC_TIERS.len()];
        let out = db.purpose_add_entry(&scope, t1, 101 + idx as u64, AddEntryInput {
            purpose_id: Some(t1),
            entry_type: (*entry_type).into(),
            epistemic: epistemic.into(),
            summary: format!("Entry for {entry_type} / {epistemic}"),
            rationale: Some(format!("Why {entry_type}")),
            discarded_alternatives: vec![DiscardedAlternative { option: "local laptop".into(), why: "overheats".into() }],
            due_at: (*entry_type == "commitment").then_some(500_000),
            session_id: None,
        }).unwrap();
        assert!(out.entry_id.is_some());
    }

    let loaded = db.purpose_book(&scope).unwrap().unwrap().items.remove(0);
    assert_eq!(loaded.entries.len(), 11);
    assert!(loaded.entries.iter().any(|e| e.entry_type == "decision"
        && e.rationale.as_deref() == Some("Why decision")
        && e.discarded_alternatives == vec![DiscardedAlternative { option: "local laptop".into(), why: "overheats".into() }]));

    // Exercise all 6 entry statuses via purpose_set_status (plus active).
    let entry_ids: Vec<i64> = loaded.entries.iter().map(|e| e.id).collect();
    for (i, st) in ["superseded", "lifted", "completed", "abandoned", "dismissed"].iter().enumerate() {
        let out = db.purpose_set_status(&scope, t1, 200 + i as u64, SetStatusInput {
            purpose_id: Some(t1),
            entry_id: Some(entry_ids[i]),
            status: (*st).into(),
            wake_at: None,
        }).unwrap();
        assert_eq!(out.status, *st);
        assert!(out.retired);
    }

    // Verify SQLite CHECK constraints directly reject invalid values and self-dependencies.
    let conn = db.conn.lock().unwrap();
    assert!(conn.execute(
        "INSERT INTO aether_purpose_entries(root,entry_type,epistemic,status,summary,source_turn,created_at,updated_at)
         VALUES (?1,'invalid_type','user_direct','active','x',?1,1,1)", [t1]
    ).is_err());
    assert!(conn.execute(
        "INSERT INTO aether_purpose_entries(root,entry_type,epistemic,status,summary,source_turn,created_at,updated_at)
         VALUES (?1,'decision','invalid_tier','active','x',?1,1,1)", [t1]
    ).is_err());
    assert!(conn.execute(
        "INSERT INTO aether_purpose_entries(root,entry_type,epistemic,status,summary,source_turn,created_at,updated_at)
         VALUES (?1,'decision','user_direct','invalid_status','x',?1,1,1)", [t1]
    ).is_err());
    assert!(conn.execute(
        "INSERT INTO aether_purpose_deps(root,depends_on,relation,source_turn) VALUES (?1,?1,'blocks',?1)", [t1]
    ).is_err(), "CHECK(root <> depends_on) must reject self-dependency");
    assert!(conn.execute(
        "INSERT INTO aether_purpose_deps(root,depends_on,relation,source_turn) VALUES (?1,?2,'invalid_rel',?1)", params![t1, t1 + 1]
    ).is_err());
}

#[test]
fn forget_v2_restores_superseded_entries_and_retires_readers_while_hide_v2_and_drop_v2_cascade() {
    let db = Memory::open_in_memory().unwrap();
    let owner = client("tui");
    let contrib = client("tui-contrib");
    let reader = client("tui-reader");

    // Turn 1 creates goal + decision entry E1.
    let t1 = db.insert_chat_turn("tui", "user", "Choose theme", 10).unwrap();
    db.purpose_upsert_goal(&owner, t1, 10, UpsertGoalInput {
        title: Some("Theme design".into()),
        ..Default::default()
    }).unwrap();
    let e1 = db.purpose_add_entry(&owner, t1, 11, AddEntryInput {
        purpose_id: Some(t1),
        entry_type: "preference".into(),
        epistemic: "user_preference".into(),
        summary: "Calipso palette".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
        session_id: None,
    }).unwrap().entry_id.unwrap();

    // Also add an entry attributed to an agent session so we can test hide_v2.
    let e_agent = db.purpose_add_entry(&owner, t1, 12, AddEntryInput {
        purpose_id: Some(t1),
        entry_type: "progress".into(),
        epistemic: "agent_claim".into(),
        summary: "Agent drafted styles".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
        session_id: Some("claude:sess-hidden-42".into()),
    }).unwrap().entry_id.unwrap();

    // Create goal 2 and link a dependency from goal 1 -> goal 2 on contrib turn.
    let t2 = db.insert_chat_turn("tui", "user", "Build assets", 15).unwrap();
    db.purpose_upsert_goal(&owner, t2, 15, UpsertGoalInput {
        title: Some("Build assets".into()),
        ..Default::default()
    }).unwrap();

    // Turn 3 in contrib supersedes E1 with E2 and links dep t1 -> t2.
    let t3 = db.insert_chat_turn("tui-contrib", "user", "Switch to amatista", 20).unwrap();
    let sup = db.purpose_supersede_entry(&contrib, t3, 20, SupersedeEntryInput {
        purpose_id: Some(t1),
        supersedes_id: e1,
        entry_type: None,
        epistemic: "user_preference".into(),
        summary: "Amatista palette".into(),
        rationale: Some("Better contrast".into()),
        discarded_alternatives: vec![DiscardedAlternative { option: "Calipso".into(), why: "too bright".into() }],
        due_at: None,
    }).unwrap();
    assert!(sup.retired);
    let e2 = sup.entry_id.unwrap();
    db.purpose_link_dep(&contrib, t3, 21, LinkDepInput {
        root: t1,
        depends_on: t2,
        relation: "requires".into(),
    }).unwrap();

    // Reader chat reads goal t1 after superseding.
    let r_turn = db.insert_chat_turn("tui-reader", "user", "What theme?", 30).unwrap();
    db.insert_chat_turn("tui-reader", "aether", "Amatista palette.", 31).unwrap();
    db.conversation_memory_edit("tui-reader", 32, |m| { m.summary = "Amatista summary".into(); }).unwrap();
    db.link_purpose_projection(&reader, r_turn, &std::collections::BTreeSet::from([t1])).unwrap();

    // /undo on contrib chat must: (a) retire reader's projection via retire_turns,
    // (b) delete E2 and the dep, (c) restore E1 to status='active' with changed_by_turn=NULL, (d) bump revision.
    let rev_before = db.purpose_book(&owner).unwrap().unwrap().items.into_iter().find(|p| p.id == t1).unwrap().revision();
    db.conversation_undo("tui-contrib").unwrap();
    assert!(db.context_turns("tui-reader", i64::MAX, 10).is_empty(), "undo of entry contributor must retire reader");
    assert!(db.conversation_memory("tui-reader").summary.is_empty());

    let p1 = db.purpose_book(&owner).unwrap().unwrap().items.into_iter().find(|p| p.id == t1).unwrap();
    assert!(p1.revision() > rev_before, "forget_v2 must bump revision");
    assert!(p1.entries.iter().all(|e| e.id != e2), "E2 must be deleted by forget_v2");
    let restored = p1.entries.iter().find(|e| e.id == e1).unwrap();
    assert_eq!(restored.status, "active", "forget_v2 must restore superseded entry to active");
    assert_eq!(restored.changed_by_turn, None, "forget_v2 must clear changed_by_turn");
    assert!(p1.deps.is_empty(), "forget_v2 must delete deps created by undone turn");

    // hide_v2: hiding bare session_id 'sess-hidden-42' deletes matching prefixed entry and bumps revision.
    let rev_before_hide = p1.revision();
    db.hide_agent("sess-hidden-42", 40).unwrap();
    let p1_hidden = db.purpose_book(&owner).unwrap().unwrap().items.into_iter().find(|p| p.id == t1).unwrap();
    assert!(p1_hidden.revision() > rev_before_hide, "hide_v2 must bump revision");
    assert!(p1_hidden.entries.iter().all(|e| e.id != e_agent), "hide_v2 must remove hidden session entry");

    // exclude_purposes on a contributor chat restores superseded entries, removes contributor entries/deps, and retires readers.
    let t4 = db.insert_chat_turn("tui-contrib", "user", "Switch to emerald", 50).unwrap();
    db.purpose_supersede_entry(&contrib, t4, 50, SupersedeEntryInput {
        purpose_id: Some(t1),
        supersedes_id: e1,
        entry_type: None,
        epistemic: "user_preference".into(),
        summary: "Emerald palette".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
    }).unwrap();
    db.purpose_link_dep(&contrib, t4, 51, LinkDepInput { root: t1, depends_on: t2, relation: "blocks".into() }).unwrap();
    let r2 = db.insert_chat_turn("tui-reader", "user", "Theme now?", 55).unwrap();
    db.insert_chat_turn("tui-reader", "aether", "Emerald.", 56).unwrap();
    db.link_purpose_projection(&reader, r2, &std::collections::BTreeSet::from([t1])).unwrap();
    let t_opt = db.insert_chat_turn("tui-contrib", "user", "Exclude me", 60).unwrap();
    db.exclude_purposes(&contrib, t_opt, true).unwrap();
    assert!(db.context_turns("tui-reader", i64::MAX, 10).is_empty(), "excluding entry contributor must retire reader");
    let p1_after_ex = db.purpose_book(&owner).unwrap().unwrap().items.into_iter().find(|p| p.id == t1).unwrap();
    assert_eq!(p1_after_ex.entries.iter().find(|e| e.id == e1).unwrap().status, "active");
    assert!(p1_after_ex.entries.iter().all(|e| e.summary != "Emerald palette"));
    assert!(p1_after_ex.deps.is_empty());

    // drop_v2: link t1 -> t2 on owner turn, then delete t2 -> dep row pointing to depends_on=t2 must cascade!
    db.purpose_link_dep(&owner, t1, 70, LinkDepInput { root: t1, depends_on: t2, relation: "related".into() }).unwrap();
    db.conn.lock().unwrap().execute("DELETE FROM aether_purposes WHERE root=?1", [t2]).unwrap();
    let deps_left: i64 = db.conn.lock().unwrap().query_row(
        "SELECT COUNT(*) FROM aether_purpose_deps WHERE root=?1 OR depends_on=?2", params![t1, t2], |r| r.get(0)
    ).unwrap();
    assert_eq!(deps_left, 0, "drop_v2 must remove deps referencing deleted purpose");
    db.conn.lock().unwrap().execute("DELETE FROM aether_purposes WHERE root=?1", [t1]).unwrap();
    let entries_left: i64 = db.conn.lock().unwrap().query_row(
        "SELECT COUNT(*) FROM aether_purpose_entries WHERE root=?1", [t1], |r| r.get(0)
    ).unwrap();
    assert_eq!(entries_left, 0, "drop_v2 must cascade delete entries");
}

#[test]
fn closed_goal_guard_limits_and_dep_scope_isolation_are_enforced() {
    let db = Memory::open_in_memory().unwrap();
    let scope_a = Scope { family: "tui".into(), chat: "tui".into(), project: Some("/work/a".into()), overview: false };
    let scope_b = Scope { family: "tui".into(), chat: "tui-b".into(), project: Some("/work/b".into()), overview: false };

    let ta = db.insert_chat_turn("tui", "user", "Goal A", 10).unwrap();
    db.purpose_upsert_goal(&scope_a, ta, 10, UpsertGoalInput { title: Some("Goal A".into()), ..Default::default() }).unwrap();
    let tb = db.insert_chat_turn("tui-b", "user", "Goal B", 11).unwrap();
    db.purpose_upsert_goal(&scope_b, tb, 11, UpsertGoalInput { title: Some("Goal B".into()), ..Default::default() }).unwrap();

    // Cross-project dependency link must be rejected.
    assert!(db.purpose_link_dep(&scope_a, ta, 12, LinkDepInput {
        root: ta,
        depends_on: tb,
        relation: "blocks".into(),
    }).is_err());

    // Closing Goal A blocks appending entries until explicit set_status -> active.
    db.purpose_set_status(&scope_a, ta, 13, SetStatusInput {
        purpose_id: Some(ta),
        entry_id: None,
        status: "completed".into(),
        wake_at: None,
    }).unwrap();
    assert!(db.purpose_add_entry(&scope_a, ta, 14, AddEntryInput {
        purpose_id: Some(ta),
        entry_type: "progress".into(),
        epistemic: "user_direct".into(),
        summary: "Late note".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
        session_id: None,
    }).is_err());
    assert!(db.purpose_set_status(&scope_a, ta, 15, SetStatusInput {
        purpose_id: Some(ta),
        entry_id: None,
        status: "paused".into(),
        wake_at: None,
    }).is_err(), "closed goal cannot jump straight to paused");

    // Reopening via explicit set_status -> active restores write ability.
    db.purpose_set_status(&scope_a, ta, 16, SetStatusInput {
        purpose_id: Some(ta),
        entry_id: None,
        status: "active".into(),
        wake_at: None,
    }).unwrap();

    // Cap at 64 active entries per purpose; 65th fails, but supersede_entry still succeeds!
    let mut first_entry = 0;
    for i in 0..MAX_ACTIVE_ENTRIES_PER_PURPOSE {
        let out = db.purpose_add_entry(&scope_a, ta, 100 + i as u64, AddEntryInput {
            purpose_id: Some(ta),
            entry_type: "goal_step".into(),
            epistemic: "user_direct".into(),
            summary: format!("Step {i}"),
            rationale: None,
            discarded_alternatives: vec![],
            due_at: None,
            session_id: None,
        }).unwrap();
        if i == 0 { first_entry = out.entry_id.unwrap(); }
    }
    assert!(db.purpose_add_entry(&scope_a, ta, 200, AddEntryInput {
        purpose_id: Some(ta),
        entry_type: "goal_step".into(),
        epistemic: "user_direct".into(),
        summary: "Step 65".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
        session_id: None,
    }).is_err(), "65th active entry must be rejected");
    let sup = db.purpose_supersede_entry(&scope_a, ta, 201, SupersedeEntryInput {
        purpose_id: Some(ta),
        supersedes_id: first_entry,
        entry_type: None,
        epistemic: "user_confirmed".into(),
        summary: "Step 0 revised".into(),
        rationale: None,
        discarded_alternatives: vec![],
        due_at: None,
    }).unwrap();
    assert!(sup.entry_id.is_some());

    // Cap at 256 active purposes per family; closing one allows adding another.
    let cap_scope = Scope { family: "capfam".into(), chat: "capfam".into(), project: None, overview: true };
    let mut first_cap_id = 0;
    for i in 0..MAX_ACTIVE_PURPOSES_PER_FAMILY {
        let t = db.insert_chat_turn("capfam", "user", &format!("Goal {i}"), 1000 + i as u64).unwrap();
        if i == 0 { first_cap_id = t; }
        db.purpose_upsert_goal(&cap_scope, t, 1000 + i as u64, UpsertGoalInput {
            title: Some(format!("Cap goal {i}")),
            ..Default::default()
        }).unwrap();
    }
    let t_over = db.insert_chat_turn("capfam", "user", "Goal 257", 2000).unwrap();
    assert!(db.purpose_upsert_goal(&cap_scope, t_over, 2000, UpsertGoalInput {
        title: Some("Cap goal 257".into()),
        ..Default::default()
    }).is_err(), "257th active purpose in family must be rejected");
    db.purpose_set_status(&cap_scope, t_over, 2001, SetStatusInput {
        purpose_id: Some(first_cap_id),
        entry_id: None,
        status: "completed".into(),
        wake_at: None,
    }).unwrap();
    db.purpose_upsert_goal(&cap_scope, t_over, 2002, UpsertGoalInput {
        title: Some("Cap goal 257".into()),
        ..Default::default()
    }).unwrap();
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
