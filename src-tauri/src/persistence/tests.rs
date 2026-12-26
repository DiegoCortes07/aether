use super::*;
use crate::model::Agent;

#[test]
fn autonomy_slice_metadata_is_scoped_and_rejects_invalid_input() {
    use super::autonomy_tools::ToolMetadata::*;
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("one", "user", "first", 1).unwrap();
    m.conversation_add_turn("two", "user", "second", 2).unwrap();
    let one = m.conversation_last_user_turn_id("one").unwrap().unwrap();
    let two = m.conversation_last_user_turn_id("two").unwrap().unwrap();
    m.record_turn_tool(one, 10, true, Check("cargo check --lib")).unwrap();
    m.record_turn_tool(two, 11, false, Other("search")).unwrap();
    let rows = m.recent_turn_tools("one", usize::MAX).unwrap();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!((r.turn_id, r.ts, r.kind.as_str(), r.tool.as_str(), r.ok, r.summary.as_str(), r.detail.as_str()),
        (one, 10, "check", "run_command", true, "ok", "cargo check"));
    assert_eq!(m.record_turn_tool(0, 10, true, Other("search")).unwrap_err(), "turn_id inválido para herramienta");
    assert!(m.record_turn_tool(two + 1, 10, true, Other("search")).is_err());
    assert!(m.record_turn_tool(one, u64::MAX, true, Other("search")).is_err());
    assert!(m.record_turn_tool(one, 10, true, Check("sh -c hidden")).is_err());
    assert!(m.record_turn_tool(one, 10, true, Read { project: Path::new("."), path: Path::new("src/.env") }).is_err());
    assert_eq!(m.turn_tools(one).unwrap(), rows);
    m.conversation_undo("one").unwrap();
    assert!(m.turn_tools(one).unwrap().is_empty());
    assert_eq!(m.turn_tools(two).unwrap().len(), 1);
}

#[test]
fn a_refused_launch_keeps_its_category_under_its_own_tool() {
    use super::autonomy_tools::ToolMetadata::{MissionRefusal, Other, StartRefusal};
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("one", "user", "first", 1).unwrap();
    let id = m.conversation_last_user_turn_id("one").unwrap().unwrap();
    m.record_turn_tool(id, 1, false, StartRefusal("Modo plan activo")).unwrap();
    m.record_turn_tool(id, 2, false, MissionRefusal("Lanzamiento rechazado")).unwrap();
    m.record_turn_tool(id, 3, false, Other("start_agent")).unwrap();
    let rows: Vec<_> = m.turn_tools(id).unwrap().into_iter().map(|r| (r.kind, r.tool, r.ok, r.summary, r.detail)).collect();
    let row = |tool: &str, detail: &str| ("tool".to_owned(), tool.to_owned(), false, "falló".to_owned(), detail.to_owned());
    assert_eq!(rows, [row("start_agent", "Modo plan activo"), row("dispatch_mission", "Lanzamiento rechazado"), row("start_agent", "")]);
}

/// QA 2026-12-21, finding 2: a failed local read keeps its fixed cause, and the path it named only when that path is
/// plain relative words that the secret redaction leaves alone.
#[test]
fn a_failed_local_read_keeps_its_cause_and_only_a_plain_relative_path() {
    use super::autonomy_tools::ToolMetadata::LocalFailure;
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("one", "user", "first", 1).unwrap();
    let id = m.conversation_last_user_turn_id("one").unwrap().unwrap();
    let failed = |tool: &'static str, cause: &'static str, argument: Option<&str>| m.record_turn_tool(id, 1, false, LocalFailure { tool, cause, argument });
    failed("list_dir", "La ruta no existe", Some("docs/missing/")).unwrap();
    failed("search", "La ruta no existe", None).unwrap();
    let token = format!("keys/ghp_{}", "a".repeat(36));
    // A secret-looking name is dropped here too, whatever the caller checked before.
    for dropped in ["C:/Users/dev/secreto", "/etc/hosts", "../fuera", "docs/./a", "a;rm -rf", "", token.as_str(), "src/.env", "keys/server.pem"] {
        failed("read_file", "Ruta protegida o no válida", Some(dropped)).unwrap();
    }
    let rows: Vec<_> = m.turn_tools(id).unwrap().into_iter().map(|r| (r.kind, r.tool, r.ok, r.summary, r.detail)).collect();
    let row = |tool: &str, detail: &str| ("tool".to_owned(), tool.to_owned(), false, "falló".to_owned(), detail.to_owned());
    let mut expected = vec![row("list_dir", "La ruta no existe: docs/missing"), row("search", "La ruta no existe")];
    expected.extend(vec![row("read_file", "Ruta protegida o no válida"); 9]);
    assert_eq!(rows, expected);
    // Only the three local reads, with a cause from the engine.
    assert!(failed("start_agent", "La ruta no existe", None).is_err());
    assert!(failed("list_dir", "", None).is_err());
    let long: &'static str = "x".repeat(81).leak();
    assert!(failed("list_dir", long, None).is_err());
}

#[test]
fn autonomy_slice_metadata_caps_rows_per_turn() {
    use super::autonomy_tools::ToolMetadata::Other;
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("one", "user", "first", 1).unwrap();
    let id = m.conversation_last_user_turn_id("one").unwrap().unwrap();
    for ts in 0..70 { m.record_turn_tool(id, ts, true, Other("search")).unwrap(); }
    let rows = m.turn_tools(id).unwrap();
    assert_eq!(rows.len(), 64);
    assert_eq!((rows[0].ts, rows[63].ts), (6, 69));
    assert_eq!(m.recent_turn_tools("one", 2).unwrap(), rows[62..]);
}

fn ev(session: &str, project: Option<&str>, kind: Kind, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = project.map(str::to_owned);
    e
}

fn edit(session: &str, project: &str, path: &str, ts: u64) -> AgentEvent {
    let mut e = ev(session, Some(project), Kind::ToolStart, ts);
    e.tool = Some("Edit".into());
    e.detail = Some(path.into());
    e
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_finished_turn_records_the_session_metadata_and_the_files_it_touched() {
    let m = Memory::open_in_memory().unwrap();
    let mut start = ev("s1", Some("C:/w/Alpha"), Kind::SessionStart, 1_000);
    start.model = Some("opus-x".into());
    start.source = Some("gentle-shell".into());
    m.observe(&start);
    m.observe(&edit("s1", "C:/w/Alpha", "src/lib.rs (+14/-3)", 2_000));
    let mut read = ev("s1", Some("C:/w/Alpha"), Kind::ToolStart, 2_500);
    read.tool = Some("Read".into());
    read.detail = Some("src/config.rs".into());
    m.observe(&read);
    assert!(m.session("s1").is_none(), "nothing is written before a turn or session ends");
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::TurnEnd, 3_000));
    let r = m.session("s1").unwrap();
    assert_eq!((r.agent.as_str(), r.source.as_str(), r.status.as_str()), ("claude", "gentle-shell", "idle"));
    assert_eq!((r.turn_count, r.started_at, r.closed_at), (1, 1_000, None));
    assert_eq!(r.model.as_deref(), Some("opus-x"));
    assert_eq!(r.project.as_deref(), Some(norm("C:/w/Alpha").as_str()));
    assert_eq!(r.touched_files, vec![
        FileTouch { path: "src/lib.rs".into(), kind: "modified".into(), delta: Some("+14/-3".into()) },
        FileTouch { path: "src/config.rs".into(), kind: "read".into(), delta: None },
    ]);
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::SessionEnd, 4_000));
    let r = m.session("s1").unwrap();
    assert_eq!((r.status.as_str(), r.closed_at, r.turn_count), ("closed", Some(4_000), 1));
}

#[test]
fn a_nested_agent_inherits_its_callers_project_and_keeps_its_parent() {
    let m = Memory::open_in_memory().unwrap();
    m.observe(&ev("main", Some("/w/p"), Kind::Prompt, 1));
    let mut child = ev("child", None, Kind::TurnEnd, 2);
    child.parent_session_id = Some("main".into());
    m.observe(&child);
    let r = m.session("child").unwrap();
    assert_eq!((r.parent_session_id.as_deref(), r.project.as_deref()), (Some("main"), Some("/w/p")));
}

#[test]
fn prompts_replies_and_commands_never_reach_the_database_file() {
    let dir = scratch("privacy");
    let path = dir.join(DB_FILE);
    let m = Memory::open(&path).unwrap();
    let mut prompt = ev("s", Some("/w/p"), Kind::Prompt, 1);
    prompt.text = Some("SECRET_PROMPT_TEXT".into());
    m.observe(&prompt);
    let mut reply = ev("s", Some("/w/p"), Kind::Message, 2);
    reply.text = Some("SECRET_REPLY_TEXT".into());
    m.observe(&reply);
    let mut bash = ev("s", Some("/w/p"), Kind::ToolEnd, 3);
    bash.tool = Some("Bash".into());
    bash.detail = Some("deploy --password SECRET_COMMAND".into());
    bash.status = Some(Status::Error);
    m.observe(&bash);
    m.observe(&edit("s", "/w/p", "src/main.rs", 4));
    m.observe(&ev("s", Some("/w/p"), Kind::TurnEnd, 5));
    drop(m);
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for secret in ["SECRET_PROMPT_TEXT", "SECRET_REPLY_TEXT", "SECRET_COMMAND"] {
        assert!(!text.contains(secret), "{secret} was written to disk");
    }
    assert!(text.contains("src/main.rs") && text.contains("Bash"), "paths and tool names are the metadata that is kept");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn history_survives_a_restart_and_the_turn_count_never_moves_backwards() {
    let dir = scratch("restart");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        m.observe(&edit("s", "/w/p", "src/a.rs", 10));
        for t in [20, 30, 40] { m.observe(&ev("s", Some("/w/p"), Kind::TurnEnd, t)); }
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.session("s").unwrap().turn_count, 3);
    let project = m.project("/w/p").unwrap();
    assert!(project.summary.starts_with("1 sessions recorded, 3 turns; agents: claude"), "{}", project.summary);
    // Only the last turn replays after the restart: the stored history is not lost to it.
    m.observe(&ev("s", Some("/w/p"), Kind::TurnEnd, 50));
    let r = m.session("s").unwrap();
    assert_eq!(r.turn_count, 3);
    assert_eq!((r.started_at, r.touched_files.len()), (10, 1), "start and touched files are merged, not replaced");
    assert_eq!(m.top_projects(5).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn radars_own_inference_sessions_are_never_remembered() {
    let m = Memory::open_in_memory().unwrap();
    let mut own = ev("agy:own", Some("/w/p"), Kind::Prompt, 1);
    own.text = Some(format!("{INFERENCE_MARKER}\nsummarise"));
    m.observe(&own);
    m.observe(&ev("agy:own", Some("/w/p"), Kind::TurnEnd, 2));
    assert!(m.session("agy:own").is_none());
    assert!(m.project("/w/p").is_none());
}

#[test]
fn failed_tools_become_difficulties_by_name_and_hot_files_become_learnings() {
    let m = Memory::open_in_memory().unwrap();
    for (i, session) in ["aaaa1111", "bbbb2222"].into_iter().enumerate() {
        let base = (i as u64 + 1) * 1_000;
        m.observe(&edit(session, "/w/p", "src/hot.rs", base));
        m.observe(&edit(session, "/w/p", &format!("src/only_{session}.rs"), base + 1));
        for k in 0..2 {
            let mut fail = ev(session, Some("/w/p"), Kind::ToolEnd, base + 10 + k);
            fail.tool = Some("Bash".into());
            fail.status = Some(Status::Error);
            m.observe(&fail);
        }
        m.observe(&ev(session, Some("/w/p"), Kind::TurnEnd, base + 100));
    }
    let p = m.project("/w/p").unwrap();
    assert_eq!(p.learnings, vec!["src/hot.rs was modified in 2 different sessions".to_string()]);
    assert_eq!(p.difficulties.len(), 2);
    assert_eq!((p.difficulties[0].tool.as_str(), p.difficulties[0].count, p.difficulties[0].session.as_str()), ("Bash", 2, "bbbb2222"));
    // Another turn of the same session replaces its entry instead of piling up duplicates.
    let mut again = ev("bbbb2222", Some("/w/p"), Kind::Error, 5_000);
    again.tool = Some("Bash".into());
    m.observe(&again);
    m.observe(&ev("bbbb2222", Some("/w/p"), Kind::TurnEnd, 5_001));
    let p = m.project("/w/p").unwrap();
    assert_eq!(p.difficulties.len(), 2);
    assert_eq!(p.difficulties[0].count, 3);
}

#[test]
fn clear_wipes_memory_and_records_but_never_the_audit_log_and_counting_starts_over() {
    let dir = scratch("clear");
    let path = dir.join(DB_FILE);
    let m = Memory::open(&path).unwrap();
    m.observe(&edit("s", "/w/UNIQUE_PROJECT_NAME", "src/UNIQUE_FILE_NAME.rs", 1));
    m.observe(&ev("s", Some("/w/UNIQUE_PROJECT_NAME"), Kind::TurnEnd, 2));
    {
        let conn = m.conn.lock().unwrap();
        conn.execute("INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES ('a', 1, 'term_write', 's', 'p', 1, 'ok')", []).unwrap();
    }
    assert!(m.project("/w/UNIQUE_PROJECT_NAME").is_some());
    m.clear().unwrap();
    assert!(m.session("s").is_none() && m.project("/w/UNIQUE_PROJECT_NAME").is_none() && m.top_projects(5).is_empty());
    let count = |t: &str| -> i64 { m.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap() };
    assert_eq!((count("project_memory"), count("session_records"), count("action_audit_log")), (0, 0, 1), "the audit log is not memory and survives a reset");
    m.observe(&ev("s", Some("/w/UNIQUE_PROJECT_NAME"), Kind::TurnEnd, 3));
    assert_eq!(m.session("s").unwrap().turn_count, 1, "the live counters were reset too");
    m.clear().unwrap();
    // `response_benchmarks` outlives a reset on purpose, with the project of each answer (docs/aether-benchmarks.md): without
    // its rows, nothing else in the file may name the project. Windows stores projects in lowercase, so compare in lowercase.
    assert_eq!(count("response_benchmarks"), 1, "the measurement of its answer survives a reset");
    m.conn.lock().unwrap().execute_batch("DELETE FROM response_benchmarks; VACUUM;").unwrap();
    drop(m);
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    assert!(!text.contains("unique_project_name") && !text.contains("unique_file_name"), "cleared content is gone from the file");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unusable_location_is_an_error_not_a_crash() {
    let dir = scratch("bad");
    let blocker = dir.join("file");
    std::fs::write(&blocker, "x").unwrap();
    assert!(Memory::open(&blocker.join("sub").join(DB_FILE)).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_most_recent_sessions_are_tracked_in_memory() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..(MAX_TRACKED as u64 + 20) { m.observe(&ev(&format!("s{i}"), Some("/w/p"), Kind::Prompt, i)); }
    assert!(m.acc.lock().unwrap().len() <= MAX_TRACKED);
}

#[test]
fn autonomy_is_off_by_default_survives_restarts_and_a_memory_reset_and_every_change_is_audited() {
    let dir = scratch("settings");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(m.settings(), AutonomySettings::default());
        assert!(!m.settings().enabled && !m.settings().auto_kill);
        let on = AutonomySettings { enabled: true, investigate: true, auto_message: true, ..Default::default() };
        m.set_settings(&on, 5_000).unwrap();
        assert_eq!(m.settings(), on);
        let audit = m.audit_list(5);
        assert_eq!((audit.len(), audit[0].action_kind.as_str(), audit[0].approved_by_user, audit[0].execution_status.as_str()), (1, "autonomy_settings", true, "ok"));
        assert!(audit[0].payload.contains("\"autoMessage\":true") && audit[0].payload.contains("\"autoKill\":false"));
        m.clear().unwrap();
        assert_eq!(m.settings(), on, "resetting the memory does not switch autonomy off or on");
    }
    let m = Memory::open(&path).unwrap();
    assert!(m.settings().auto_message);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_master_switch_turns_every_autonomy_off_and_a_damaged_value_reads_as_all_off() {
    let all = AutonomySettings { enabled: true, investigate: true, proactive: true, auto_message: true, auto_spawn: true, auto_kill: true, auto_create: true, edits: true, auto_verify: true };
    assert_eq!(all.effective(), all);
    assert_eq!(AutonomySettings { enabled: false, ..all }.effective(), AutonomySettings::default());
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT INTO jarvis_settings VALUES ('autonomy', 'not json')", []).unwrap();
    assert_eq!(m.settings(), AutonomySettings::default());
    // Fields added later default to off when an older value lacks them.
    m.conn.lock().unwrap().execute("UPDATE jarvis_settings SET value = '{\"enabled\":true}'", []).unwrap();
    assert_eq!(m.settings(), AutonomySettings { enabled: true, ..Default::default() });
    assert!(!m.settings().edits);
}

#[test]
fn edits_switch_defaults_off_round_trips_and_is_audited() {
    let dir = scratch("edits-settings");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert!(!m.settings().edits);
        assert!(!m.settings().effective().edits);
        let on = AutonomySettings { enabled: true, edits: true, ..Default::default() };
        m.set_settings(&on, 6_000).unwrap();
        assert_eq!(m.settings(), on);
        assert!(m.settings().effective().edits);
        let audit = m.audit_list(5);
        assert_eq!((audit.len(), audit[0].action_kind.as_str(), audit[0].approved_by_user, audit[0].execution_status.as_str()), (1, "autonomy_settings", true, "ok"));
        assert!(audit[0].payload.contains("\"edits\":true") && audit[0].payload.contains("\"enabled\":true"));
        let disabled = AutonomySettings { enabled: false, edits: true, ..Default::default() };
        assert!(!disabled.effective().edits, "master switch off zeroes edits");
    }
    let m = Memory::open(&path).unwrap();
    assert!(m.settings().edits);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_engine_is_automatic_with_a_fallback_until_chosen_and_the_choice_survives_restarts_and_is_audited() {
    let dir = scratch("engine");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(m.engine_settings(), EngineSettings { engine: "auto".into(), fallback: true });
        let chosen = EngineSettings { engine: "deepseek".into(), fallback: false };
        m.set_engine_settings(&chosen, 7_000).unwrap();
        assert_eq!(m.engine_settings(), chosen);
        let audit = m.audit_list(5);
        assert_eq!((audit.len(), audit[0].action_kind.as_str(), audit[0].approved_by_user, audit[0].execution_status.as_str()), (1, "engine_settings", true, "ok"));
        assert!(audit[0].payload.contains("\"engine\":\"deepseek\"") && audit[0].payload.contains("\"fallback\":false"));
        m.clear().unwrap();
        assert_eq!(m.engine_settings(), chosen, "resetting the memory does not change the engine");
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.engine_settings().engine, "deepseek");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unknown_engine_is_refused_and_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    let agy = EngineSettings { engine: "agy".into(), fallback: true };
    m.set_engine_settings(&agy, 1).unwrap();
    for bad in ["", "gpt", "DeepSeek", "agy ", "auto;drop table"] {
        assert!(m.set_engine_settings(&EngineSettings { engine: bad.into(), fallback: false }, 2).is_err(), "{bad:?}");
    }
    assert_eq!(m.engine_settings(), agy);
    assert_eq!(m.audit_list(10).len(), 1, "a refused change is not logged as a change");
}

#[test]
fn a_damaged_engine_value_reads_as_the_default_and_the_two_settings_do_not_touch_each_other() {
    let m = Memory::open_in_memory().unwrap();
    for junk in ["not json", "{\"engine\":\"made-up\",\"fallback\":true}", "[]", "null"] {
        m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('engine', ?1)", [junk]).unwrap();
        assert_eq!(m.engine_settings(), EngineSettings::default(), "{junk}");
    }
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    m.set_settings(&on, 1).unwrap();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: false }, 2).unwrap();
    assert_eq!(m.settings(), on, "choosing an engine leaves the autonomy switches alone");
    m.set_settings(&AutonomySettings::default(), 3).unwrap();
    assert_eq!(m.engine_settings().engine, "agy", "and the other way round");
}

#[test]
fn a_partial_engine_value_fills_in_the_defaults() {
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('engine', '{\"engine\":\"agy\"}')", []).unwrap();
    assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: true });
}

#[test]
fn residency_stays_in_the_tray_and_starts_with_the_user_only_when_asked_by_default() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.residency_settings(), ResidencySettings { close_to_tray: true, autostart: false });
    assert_eq!(m.residency_settings(), ResidencySettings::default());
    assert!(m.audit_list(5).is_empty(), "reading the defaults logs nothing");
}

#[test]
fn residency_saved_values_are_read_back_and_every_save_is_one_audit_row_that_leaves_the_other_settings_alone() {
    let m = Memory::open_in_memory().unwrap();
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    let engine = EngineSettings { engine: "agy".into(), fallback: false };
    m.set_settings(&on, 1).unwrap();
    m.set_engine_settings(&engine, 2).unwrap();
    let base = m.audit_list(50).len();
    let residency_rows = |m: &Memory| m.audit_list(50).into_iter().filter(|a| a.action_kind == "residency_settings").collect::<Vec<_>>();

    let first = ResidencySettings { close_to_tray: false, autostart: true };
    m.set_residency_settings(&first, 3_000).unwrap();
    assert_eq!(m.residency_settings(), first);
    let rows = residency_rows(&m);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].approved_by_user, rows[0].execution_status.as_str(), rows[0].target_session.as_deref()), (true, "ok", None));
    assert!(rows[0].payload.contains("\"closeToTray\":false") && rows[0].payload.contains("\"autostart\":true"));
    assert_eq!(m.audit_list(50).len(), base + 1);

    let second = ResidencySettings { close_to_tray: true, autostart: true };
    m.set_residency_settings(&second, 4_000).unwrap();
    assert_eq!(m.residency_settings(), second);
    assert_eq!(residency_rows(&m).len(), 2, "each save is its own row");
    assert_eq!(m.audit_list(50).len(), base + 2);

    assert_eq!(m.settings(), on, "residency leaves the autonomy switches alone");
    assert_eq!(m.engine_settings(), engine, "and the engine choice");
    m.set_settings(&AutonomySettings::default(), 5_000).unwrap();
    m.set_engine_settings(&EngineSettings::default(), 6_000).unwrap();
    assert_eq!(m.residency_settings(), second, "and the other way round");
}

#[test]
fn residency_unreadable_stored_values_read_as_the_defaults() {
    let m = Memory::open_in_memory().unwrap();
    for junk in ["not json", "[]", "null", "\"text\"", "{\"closeToTray\":\"yes\"}"] {
        m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('residency', ?1)", [junk]).unwrap();
        assert_eq!(m.residency_settings(), ResidencySettings::default(), "{junk}");
    }
}

#[test]
fn residency_a_partial_stored_value_fills_in_the_defaults() {
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('residency', '{\"autostart\":true}')", []).unwrap();
    assert_eq!(m.residency_settings(), ResidencySettings { close_to_tray: true, autostart: true });
}

#[test]
fn residency_survives_reopening_the_database_file_and_a_memory_reset() {
    let dir = scratch("residency");
    let path = dir.join(DB_FILE);
    let chosen = ResidencySettings { close_to_tray: false, autostart: true };
    {
        let m = Memory::open(&path).unwrap();
        m.set_residency_settings(&chosen, 9_000).unwrap();
        m.clear().unwrap();
        assert_eq!(m.residency_settings(), chosen, "resetting the memory does not change residency");
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.residency_settings(), chosen);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn notify_is_on_with_six_toasts_an_hour_by_default() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.notify_settings(), NotifySettings { enabled: true, per_hour: 6 });
    assert_eq!(m.notify_settings(), NotifySettings::default());
    assert!(m.audit_list(5).is_empty(), "reading the defaults logs nothing");
}

#[test]
fn notify_saved_values_are_read_back_and_every_save_is_one_audit_row_that_leaves_the_other_settings_alone() {
    let m = Memory::open_in_memory().unwrap();
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    let engine = EngineSettings { engine: "agy".into(), fallback: false };
    let residency = ResidencySettings { close_to_tray: false, autostart: true };
    m.set_settings(&on, 1).unwrap();
    m.set_engine_settings(&engine, 2).unwrap();
    m.set_residency_settings(&residency, 3).unwrap();
    let base = m.audit_list(50).len();
    let notify_rows = |m: &Memory| m.audit_list(50).into_iter().filter(|a| a.action_kind == "notify_settings").collect::<Vec<_>>();

    let first = NotifySettings { enabled: false, per_hour: 3 };
    m.set_notify_settings(&first, 3_000).unwrap();
    assert_eq!(m.notify_settings(), first);
    let rows = notify_rows(&m);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].approved_by_user, rows[0].execution_status.as_str(), rows[0].target_session.as_deref()), (true, "ok", None));
    assert!(rows[0].payload.contains("\"enabled\":false") && rows[0].payload.contains("\"perHour\":3"));
    assert_eq!(m.audit_list(50).len(), base + 1);

    let second = NotifySettings { enabled: true, per_hour: 10 };
    m.set_notify_settings(&second, 4_000).unwrap();
    assert_eq!(m.notify_settings(), second);
    assert_eq!(notify_rows(&m).len(), 2, "each save is its own row");
    assert_eq!(m.audit_list(50).len(), base + 2);

    assert_eq!(m.settings(), on, "notify leaves the autonomy switches alone");
    assert_eq!(m.engine_settings(), engine, "and the engine choice");
    assert_eq!(m.residency_settings(), residency, "and residency");
    m.set_settings(&AutonomySettings::default(), 5_000).unwrap();
    m.set_engine_settings(&EngineSettings::default(), 6_000).unwrap();
    m.set_residency_settings(&ResidencySettings::default(), 7_000).unwrap();
    assert_eq!(m.notify_settings(), second, "and the other way round");
}

#[test]
fn notify_per_hour_is_stored_within_one_to_sixty_and_the_audit_row_holds_the_same_values() {
    let m = Memory::open_in_memory().unwrap();
    let stored = |m: &Memory| m.conn.lock().unwrap().query_row("SELECT value FROM jarvis_settings WHERE key = 'notify'", [], |r| r.get::<_, String>(0)).unwrap();
    for (step, (asked, kept)) in [(0u32, 1u32), (1, 1), (60, 60), (1000, 60)].into_iter().enumerate() {
        m.set_notify_settings(&NotifySettings { enabled: false, per_hour: asked }, 100 + step as u64).unwrap();
        assert_eq!(m.notify_settings(), NotifySettings { enabled: false, per_hour: kept }, "{asked}");
        let raw = stored(&m);
        assert!(raw.contains(&format!("\"perHour\":{kept}")), "{asked}: {raw}");
        let rows = m.audit_list(50).into_iter().filter(|a| a.action_kind == "notify_settings").collect::<Vec<_>>();
        assert_eq!(rows[0].payload, raw, "{asked}: the newest audit row holds the sanitized JSON");
    }
    assert_eq!(NotifySettings { enabled: true, per_hour: 0 }.sanitized(), NotifySettings { enabled: true, per_hour: 1 });
    assert_eq!(NotifySettings { enabled: false, per_hour: 1000 }.sanitized(), NotifySettings { enabled: false, per_hour: 60 });
    assert_eq!(NotifySettings { enabled: true, per_hour: 7 }.sanitized(), NotifySettings { enabled: true, per_hour: 7 });

    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('notify', '{\"perHour\":1000}')", []).unwrap();
    assert_eq!(m.notify_settings().per_hour, 60, "an out-of-range stored value is clamped on read");
}

#[test]
fn notify_unreadable_stored_values_read_as_the_defaults() {
    let m = Memory::open_in_memory().unwrap();
    for junk in ["not json", "[]", "null", "\"text\"", "{\"enabled\":\"yes\"}", "{\"perHour\":\"many\"}", "{\"perHour\":-2}"] {
        m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('notify', ?1)", [junk]).unwrap();
        assert_eq!(m.notify_settings(), NotifySettings::default(), "{junk}");
    }
}

#[test]
fn notify_a_partial_stored_value_fills_in_the_defaults() {
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings VALUES ('notify', '{\"perHour\":3}')", []).unwrap();
    assert_eq!(m.notify_settings(), NotifySettings { enabled: true, per_hour: 3 });
}

#[test]
fn notify_survives_reopening_the_database_file_and_a_memory_reset() {
    let dir = scratch("notify");
    let path = dir.join(DB_FILE);
    let chosen = NotifySettings { enabled: false, per_hour: 12 };
    {
        let m = Memory::open(&path).unwrap();
        m.set_notify_settings(&chosen, 9_000).unwrap();
        m.clear().unwrap();
        assert_eq!(m.notify_settings(), chosen, "resetting the memory does not change notifications");
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.notify_settings(), chosen);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- the last time the window was looked at, and the sessions that closed while nobody watched --------------

fn close_session(m: &Memory, session: &str, parent: Option<&str>, ts: u64) {
    let mut start = ev(session, Some("C:/w/Alpha"), Kind::SessionStart, ts - 10);
    start.parent_session_id = parent.map(str::to_owned);
    m.observe(&start);
    let mut end = ev(session, Some("C:/w/Alpha"), Kind::SessionEnd, ts);
    end.parent_session_id = parent.map(str::to_owned);
    m.observe(&end);
}

#[test]
fn nothing_is_known_about_the_last_look_until_one_is_recorded_and_it_never_moves_backwards() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.last_seen(), None, "never looked: not zero");
    m.set_last_seen(5_000).unwrap();
    assert_eq!(m.last_seen(), Some(5_000));
    m.set_last_seen(9_000).unwrap();
    assert_eq!(m.last_seen(), Some(9_000));
    m.set_last_seen(2_000).unwrap();
    assert_eq!(m.last_seen(), Some(9_000), "an older look never rewinds it");
    m.set_last_seen(9_000).unwrap();
    assert_eq!(m.last_seen(), Some(9_000));
}

#[test]
fn recording_the_last_look_leaves_the_audit_log_and_every_setting_alone_and_survives_a_reopen() {
    let dir = scratch("last-seen");
    let path = dir.join("memory.db");
    let on = AutonomySettings { enabled: true, ..Default::default() };
    {
        let m = Memory::open(&path).unwrap();
        m.set_settings(&on, 1_000).unwrap();
        let before = m.audit_list(50).len();
        m.set_last_seen(7_000).unwrap();
        assert_eq!(m.audit_list(50).len(), before, "a look is not a decision the user made");
        assert_eq!(m.settings(), on);
        assert_eq!(m.notify_settings(), NotifySettings::default());
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.last_seen(), Some(7_000));
    m.clear().unwrap();
    assert_eq!(m.last_seen(), Some(7_000), "wiping the memory does not make you look again");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unreadable_stored_last_look_is_treated_as_never_looked() {
    let m = Memory::open_in_memory().unwrap();
    for junk in ["", "abc", "-5", "1.5", "99999999999999999999999"] {
        m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('away_last_seen', ?1)", [junk]).unwrap();
        assert_eq!(m.last_seen(), None, "{junk:?}");
    }
    m.set_last_seen(3_000).unwrap();
    assert_eq!(m.last_seen(), Some(3_000), "a good value replaces the junk");
}

#[test]
fn closed_root_sessions_between_two_instants_come_back_newest_first_and_nothing_else() {
    let m = Memory::open_in_memory().unwrap();
    close_session(&m, "before", None, 1_000);
    close_session(&m, "edge-low", None, 2_000);
    close_session(&m, "a", None, 3_000);
    close_session(&m, "b", None, 4_000);
    close_session(&m, "edge-high", None, 5_000);
    close_session(&m, "after", None, 6_000);
    close_session(&m, "child", Some("a"), 3_500);
    m.observe(&ev("idle", Some("C:/w/Alpha"), Kind::TurnEnd, 3_200));
    let got: Vec<String> = m.closed_roots_between(2_000, 5_000).into_iter().map(|r| r.session_id).collect();
    assert_eq!(got, vec!["edge-high", "b", "a"], "after the first instant, up to the second, roots only, closed only");
    assert!(m.closed_roots_between(5_000, 2_000).is_empty(), "an upside-down range is empty");
    assert!(m.closed_roots_between(0, 0).is_empty());
}

#[test]
fn closed_roots_carry_the_turns_and_modified_files_and_are_capped() {
    let m = Memory::open_in_memory().unwrap();
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::SessionStart, 100));
    m.observe(&edit("s1", "C:/w/Alpha", "src/lib.rs (+1/-0)", 150));
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::TurnEnd, 200));
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::SessionEnd, 300));
    let got = m.closed_roots_between(0, 1_000);
    assert_eq!(got.len(), 1);
    // The stored project key ignores the letter case on Windows only.
    let key = if cfg!(windows) { "c:/w/alpha" } else { "C:/w/Alpha" };
    assert_eq!((got[0].turn_count, got[0].closed_at, got[0].project.as_deref()), (1, Some(300), Some(key)));
    assert_eq!(got[0].touched_files.iter().filter(|f| f.kind == "modified").count(), 1);
    for i in 0..80u64 {
        close_session(&m, &format!("many{i}"), None, 2_000 + i);
    }
    assert_eq!(m.closed_roots_between(0, 10_000).len(), 50, "never an unbounded list");
    assert_eq!(m.closed_roots_between(0, 10_000)[0].session_id, "many79", "the newest are the ones kept");
}

// --- two connections on one database file (observer + client) ---

/// Holds the write lock of `path` from another connection for `hold`, signalling once it is taken.
fn hold_write_lock(path: &std::path::Path, hold: std::time::Duration) -> std::thread::JoinHandle<()> {
    let path = path.to_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        tx.send(()).unwrap();
        std::thread::sleep(hold);
        other.execute_batch("COMMIT").unwrap();
    });
    rx.recv_timeout(std::time::Duration::from_secs(5)).expect("lock holder started");
    handle
}

#[test]
fn a_session_end_waits_for_a_shorter_foreign_write_lock_instead_of_being_lost() {
    let dir = scratch("busy-short");
    let path = dir.join("radar_memory.db");
    let m = Memory::open(&path).unwrap();
    let holder = hold_write_lock(&path, std::time::Duration::from_millis(1_200));
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::SessionEnd, 1_000));
    holder.join().unwrap();
    assert_eq!(m.session("s1").map(|r| r.status), Some("closed".to_owned()));
    assert_eq!(m.write_failures(), 0);
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_write_that_outlasts_the_busy_timeout_stays_pending_and_lands_on_the_next_flush() {
    let dir = scratch("busy-long");
    let path = dir.join("radar_memory.db");
    let m = Memory::open(&path).unwrap();
    let holder = hold_write_lock(&path, std::time::Duration::from_millis(2_800));
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::SessionEnd, 1_000));
    assert!(m.write_failures() >= 1, "the failed write is counted");
    holder.join().unwrap();
    assert!(m.session("s1").is_none(), "nothing could be written while the lock was held");
    m.observe(&ev("s2", Some("C:/w/Alpha"), Kind::TurnEnd, 2_000));
    assert_eq!(m.session("s1").map(|r| r.status), Some("closed".to_owned()), "the pending session is retried");
    assert!(m.session("s2").is_some());
    let failures = m.write_failures();
    m.observe(&ev("s2", Some("C:/w/Alpha"), Kind::TurnEnd, 3_000));
    assert_eq!(m.write_failures(), failures, "the counter only moves on failures");
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn one_closing_event_waits_for_the_lock_at_most_once_however_many_sessions_are_pending() {
    let dir = scratch("busy-many");
    let path = dir.join("radar_memory.db");
    let m = std::sync::Arc::new(Memory::open(&path).unwrap());
    let ids: Vec<String> = (0..4).map(|i| format!("p{i}")).collect();
    for id in &ids {
        m.observe(&ev(id, Some("C:/w/Alpha"), Kind::ToolStart, 500));
        m.pending.lock().unwrap().insert(id.clone(), ("closed", Some(900), 900));
    }
    let holder = hold_write_lock(&path, std::time::Duration::from_millis(4_500));
    let (done, wait) = std::sync::mpsc::channel();
    let worker = { let m = m.clone(); std::thread::spawn(move || {
        let t = std::time::Instant::now();
        m.observe(&ev("now", Some("C:/w/Alpha"), Kind::SessionEnd, 1_000));
        let _ = done.send(t.elapsed());
    }) };
    let took = wait.recv_timeout(std::time::Duration::from_secs(12)).expect("one event must not wait once per pending session");
    assert!(took < std::time::Duration::from_millis(3_500), "one busy wait, not one per session: {took:?}");
    assert_eq!(m.write_failures(), 1, "the retry pass stops at the first failure");
    holder.join().unwrap();
    worker.join().unwrap();
    m.observe(&ev("later", Some("C:/w/Alpha"), Kind::SessionEnd, 2_000));
    for id in ids.iter().map(String::as_str).chain(["now", "later"]) {
        assert_eq!(m.session(id).map(|r| r.status), Some("closed".to_owned()), "{id}");
    }
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

// The three tests below were designed by the independent verifier of U13c.

#[test]
fn an_agent_digest_insert_waits_for_a_shorter_foreign_write_lock() {
    use crate::agent_digest::extract::{Confidence, Record, Source};
    use agent_digest::{AgentDigestInput, AgentDigestPolicy, SourcePointer};
    let dir = scratch("digest-busy");
    let path = dir.join("radar_memory.db");
    let m = Memory::open(&path).unwrap();
    let now = 4_000_000_000u64;
    let input = AgentDigestInput {
        pointer: SourcePointer { source: Source::Claude, session_id: "session-a".into(),
            actor_id: Some("actor-a".into()), call_id: Some("call-1".into()), sequence: 1 },
        timestamp_ms: now,
        record: Record { source: Source::Claude, session_id: "session-a".into(), call_id: Some("call-1".into()),
            command: Some("cargo test".into()), exit_code: Some(1), errors: vec!["error: failed".into()],
            traces: vec![], files_modified: vec![], confidence: Confidence::Structured },
    };
    let holder = hold_write_lock(&path, std::time::Duration::from_millis(1_200));
    assert_eq!(m.agent_store_insert(&input, now, AgentDigestPolicy::default()), Ok(()));
    holder.join().unwrap();
    assert_eq!(m.agent_store_rows(100).unwrap().len(), 1);
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_evicted_session_drops_its_pending_write_and_the_counter_does_not_move() {
    let dir = scratch("evict");
    let m = Memory::open(&dir.join("radar_memory.db")).unwrap();
    m.observe(&ev("victim", Some("C:/w/Alpha"), Kind::ToolStart, 1));
    m.pending.lock().unwrap().insert("victim".into(), ("closed", Some(2), 2));
    for i in 0..MAX_TRACKED {
        m.observe(&ev(&format!("fill{i}"), Some("C:/w/Alpha"), Kind::ToolStart, 100 + i as u64));
    }
    assert!(!m.acc.lock().unwrap().contains_key("victim"), "the oldest session was evicted");
    let failures = m.write_failures();
    m.observe(&ev("closer", Some("C:/w/Alpha"), Kind::SessionEnd, 10_000));
    assert!(m.pending.lock().unwrap().is_empty(), "the evicted session's pending write is dropped");
    assert!(m.session("victim").is_none(), "the dropped write is never written");
    assert_eq!(m.write_failures(), failures, "dropping is not a failure");
    assert_eq!(m.session("closer").map(|r| r.status), Some("closed".to_owned()));
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_non_closing_event_never_waits_on_a_foreign_lock() {
    let dir = scratch("nonclosing");
    let path = dir.join("radar_memory.db");
    let m = Memory::open(&path).unwrap();
    m.observe(&ev("s1", Some("C:/w/Alpha"), Kind::ToolStart, 500));
    m.pending.lock().unwrap().insert("s1".into(), ("closed", Some(900), 900));
    let holder = hold_write_lock(&path, std::time::Duration::from_millis(1_000));
    let t = std::time::Instant::now();
    m.observe(&edit("s1", "C:/w/Alpha", "src/lib.rs", 600));
    let took = t.elapsed();
    holder.join().unwrap();
    assert!(took < std::time::Duration::from_millis(200), "a non-closing event must not wait: {took:?}");
    assert!(m.session("s1").is_none());
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- conversation-scoped turns (named conversations, not the legacy aether_turns) ---------------------------------------

fn dump_legacy_turns(path: &std::path::Path) -> Vec<(i64, i64, String, String)> {
    let c = rusqlite::Connection::open(path).unwrap();
    let mut s = c.prepare("SELECT id, ts, role, text FROM aether_turns ORDER BY id").unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().flatten().collect()
}

#[test]
fn conversations_are_isolated_from_each_other_and_from_the_legacy_table() {
    let m = Memory::open_in_memory().unwrap();
    m.aether_add_turn("user", "legacy hello", 1).unwrap();
    m.conversation_add_turn("tui", "user", "tui hello", 2).unwrap();
    m.conversation_add_turn("other", "user", "other hello", 3).unwrap();
    let texts = |v: Vec<AetherTurn>| v.into_iter().map(|t| t.text).collect::<Vec<_>>();
    assert_eq!(texts(m.aether_turns(10)), ["legacy hello"], "the legacy list never sees a conversation");
    assert_eq!(texts(m.conversation_turns("tui", 10)), ["tui hello"]);
    assert_eq!(texts(m.conversation_turns("other", 10)), ["other hello"]);
    assert!(m.conversation_turns("nobody", 10).is_empty());

    m.conversation_clear_turns("tui").unwrap();
    assert!(m.conversation_turns("tui", 10).is_empty());
    assert_eq!(texts(m.conversation_turns("other", 10)), ["other hello"], "clearing one conversation leaves the others");
    assert_eq!(texts(m.aether_turns(10)), ["legacy hello"], "and the legacy table");

    m.aether_clear_turns().unwrap();
    assert_eq!(texts(m.conversation_turns("other", 10)), ["other hello"], "the legacy clear leaves conversations alone");
}

#[test]
fn universal_history_keeps_originals_beyond_the_recent_window() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..510u64 { m.conversation_add_turn("tui", "user", &format!("t{i}"), i).unwrap(); }
    m.conversation_add_turn("other", "user", "keep me", 1).unwrap();
    let all = m.conversation_turns("tui", 1_000);
    assert_eq!((all.len(), all[0].text.as_str(), all[509].text.as_str()), (510, "t0", "t509"));
    let last = m.conversation_turns("tui", 2);
    assert_eq!(last.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["t508", "t509"]);
    m.conversation_clear_turns("tui").unwrap();
    assert!(m.conversation_turns("tui", usize::MAX).is_empty());
    assert_eq!(m.conversation_turns("other", 10).len(), 1, "clearing one conversation never reaches another");
}

#[test]
fn opening_an_existing_database_adds_the_conversation_table_and_leaves_its_rows_alone() {
    let dir = scratch("conversation-additive");
    let path = dir.join("memory.db");
    {
        let m = Memory::open(&path).unwrap();
        m.aether_add_turn("user", "primera", 10).unwrap();
        m.aether_add_turn("aether", "segunda", 20).unwrap();
    }
    // An older build's database: no conversation table at all.
    rusqlite::Connection::open(&path).unwrap().execute_batch("DROP TABLE IF EXISTS aether_conversation_turns;").unwrap();
    let before = dump_legacy_turns(&path);
    assert_eq!(before.len(), 2);

    let m = Memory::open(&path).unwrap();
    assert_eq!(dump_legacy_turns(&path), before, "rows, ids and timestamps of aether_turns are identical");
    m.conversation_add_turn("tui", "user", "hola", 30).unwrap();
    assert_eq!(m.conversation_turns("tui", 10).len(), 1, "the new table is usable after the plain open");
    assert_eq!(dump_legacy_turns(&path), before, "a conversation write never touches aether_turns");
    assert_eq!(m.aether_turns(10).len(), 2);
    drop(m);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_database_written_only_through_the_legacy_calls_has_the_same_rows_as_before() {
    // Differential: the legacy `aether_*` calls produce exactly the rows the SQL always produced.
    let m = Memory::open_in_memory().unwrap();
    for i in 0..3u64 { m.aether_add_turn(if i % 2 == 0 { "user" } else { "aether" }, &format!("x{i}"), 100 + i).unwrap(); }
    let t = m.aether_turns(2);
    assert_eq!(t.iter().map(|t| (t.id, t.ts, t.role.as_str(), t.text.as_str())).collect::<Vec<_>>(), [(2, 101, "aether", "x1"), (3, 102, "user", "x2")]);
    let n: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_conversation_turns", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "the legacy calls write nothing to the conversation table");
    m.aether_clear_turns().unwrap();
    assert!(m.aether_turns(10).is_empty());
}

// Designed by the independent verifier.
#[test]
fn memory_clear_also_wipes_every_conversation() {
    let m = Memory::open_in_memory().unwrap();
    m.aether_add_turn("user", "legacy", 1).unwrap();
    m.conversation_add_turn("tui", "user", "tui secret", 2).unwrap();
    m.clear().unwrap();
    assert!(m.aether_turns(10).is_empty());
    assert!(m.conversation_turns("tui", 10).is_empty(), "the wipe leaves the TUI conversation behind");
}

// Designed by the independent verifier.
#[test]
fn windowing_one_conversation_keeps_its_archive_and_the_sparse_interleaved_chat() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..700u64 {
        m.conversation_add_turn("tui", "user", &format!("a{i}"), i).unwrap();
        if i % 3 == 0 { m.conversation_add_turn("rare", "user", &format!("r{i}"), i).unwrap(); }
    }
    let archive = m.conversation_turns("tui", 10_000);
    assert_eq!((archive.len(), archive[0].text.as_str(), archive[699].text.as_str()), (700, "a0", "a699"));
    let t = m.conversation_turns("tui", 500);
    assert_eq!((t.len(), t[0].text.as_str(), t[499].text.as_str()), (500, "a200", "a699"));
    assert_eq!(m.conversation_turns("rare", 10_000).len(), 234);
}

#[test]
fn removing_a_root_deletes_only_that_row_and_writes_its_audit_row_in_the_same_step() {
    let m = Memory::open_in_memory().unwrap();
    m.aether_add_root("C:/w/uno", 1).unwrap();
    m.aether_add_root("C:/w/dos", 2).unwrap();
    m.aether_remove_root("C:/w/uno", 9).unwrap();
    assert_eq!(m.aether_roots(), vec!["C:/w/dos"], "only the named root goes");
    let rows: Vec<_> = m.audit_list(10).into_iter().filter(|a| a.action_kind == "aether_root_remove").collect();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].payload.as_str(), rows[0].timestamp, rows[0].approved_by_user, rows[0].execution_status.as_str()), ("C:/w/uno", 9, true, "ok"));
}

#[test]
fn removing_a_root_that_is_not_saved_is_refused_and_writes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.aether_add_root("C:/w/uno", 1).unwrap();
    let audit = m.audit_list(50).len();
    assert_eq!(m.aether_remove_root("C:/w/otra", 9).unwrap_err(), "esa carpeta no está entre las raíces guardadas");
    assert_eq!(m.aether_roots(), vec!["C:/w/uno"]);
    assert_eq!(m.audit_list(50).len(), audit, "no audit row for a refusal");
}

#[test]
fn the_setup_offer_is_claimed_once_and_stays_claimed() {
    let m = Memory::open_in_memory().unwrap();
    assert!(!m.setup_offer_shown());
    assert!(m.claim_setup_offer(5), "the first claim wins");
    assert!(m.setup_offer_shown());
    assert!(!m.claim_setup_offer(6), "a second claim finds it taken");
    assert!(m.setup_offer_shown());
    assert!(m.audit_list(10).is_empty(), "showing a note is not a decision: no audit row");
}

#[test]
fn the_setup_offer_survives_reopening_the_database() {
    let dir = std::env::temp_dir().join(format!("agent-radar-setup-offer-{}", uuid::Uuid::new_v4()));
    let db = dir.join("radar_memory.db");
    assert!(Memory::open(&db).unwrap().claim_setup_offer(1));
    assert!(Memory::open(&db).unwrap().setup_offer_shown());
    assert!(!Memory::open(&db).unwrap().claim_setup_offer(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_local_model_is_saved_per_engine_reloads_and_loosens_no_other_engine() {
    let dir = scratch("local-model");
    let path = dir.join("m.db");
    {
        let m = Memory::open(&path).unwrap();
        m.set_engine_model("local", "qwen3:4b", 1).unwrap();
        m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
        assert!(m.set_engine_model("local", "two words", 3).is_err());
        assert!(m.set_engine_model("deepseek", "qwen3:4b", 3).is_err());
        assert!(m.set_engine_effort("local", "high", 4).is_err(), "local has no efforts");
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.engine_models().get("local").map(String::as_str), Some("qwen3:4b"), "the stored row survives a reload");
    assert_eq!(m.engine_models().get("deepseek").map(String::as_str), Some("deepseek-v4-pro"));
    m.set_engine_and_model("local", "llama3.2:3b", 5).unwrap();
    assert_eq!((m.engine_settings().engine, m.engine_models().get("local").cloned()), ("local".to_owned(), Some("llama3.2:3b".to_owned())));
    assert!(m.engine_settings().is_valid());
    m.clear_engine_model("local", 6).unwrap();
    assert!(m.engine_models().get("local").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
