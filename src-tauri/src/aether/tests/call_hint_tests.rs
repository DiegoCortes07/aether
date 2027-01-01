//! odd/tasks/aether-mcp-native.md T17 (S16): the live row and the trace say how a session was read (the mode, the page, the
//! filters by name), never what it holds or what was searched.
use super::*;
use serde_json::json;

const ID: &str = "0a1b2c3d-1111-4222-8333-444455556666";

fn hint(tool: &str, args: serde_json::Value) -> String { call_hint(&Call { tool: tool.into(), args }) }
fn tag(id: &str) -> String { format!("#{}", &crate::assistant::fnv_hex(id)[..6]) }

#[test]
fn a_session_read_names_its_source_a_tag_of_the_id_and_how_it_read() {
    let t = tag(ID);
    assert_eq!(hint("session_read", json!({"source": "claude", "sessionId": ID, "view": "index", "kinds": ["user", "tool_use"]})), format!("claude {t} index kinds=user,tool_use"));
    assert_eq!(hint("session_read", json!({"source": "codex", "sessionId": ID, "query": "factura de marzo"})), format!("codex {t} query"));
    assert_eq!(hint("session_read", json!({"source": "claude", "sessionId": ID, "view": "text"})), format!("claude {t} text"));
    assert_eq!(hint("session_read", json!({"source": "claude", "sessionId": ID, "view": "text", "tail": true, "pageChars": 6000})), format!("claude {t} tail pageChars=6000"));
    assert_eq!(hint("session_read", json!({"sessionId": ID, "cursor": {"line": 4}})), format!("pi {t} cursor"));
    assert_eq!(hint("session_read", json!({"source": "claude", "machine": "aether-lab", "sessionId": ID, "at": 61})), format!("claude @aether-lab {t} at=61"));
    assert!(hint("session_read", json!({"sessionId": "cloud-0123456789abcdef"})).starts_with("? @cloud- #"));
    assert_eq!(hint("session_read", json!({"source": "claude", "sessionId": ID, "view": "text", "at": 12, "pageChars": 4000, "fromTs": "2026-11-24T00:00:00Z", "toTs": "2026-11-25T00:00:00Z"})), format!("claude {t} at=12 pageChars=4000 fromTs toTs"));
}

#[test]
fn the_tag_is_the_same_for_the_same_session_however_the_id_is_spelled_and_never_the_id() {
    let spelled = [ID.to_owned(), format!("claude:{ID}"), ID.to_uppercase()];
    let hints: Vec<String> = spelled.iter().map(|id| hint("session_read", json!({"source": "claude", "sessionId": id, "view": "index"}))).collect();
    assert!(hints.iter().all(|h| *h == hints[0]), "{hints:?}");
    assert!(!hints[0].contains("0a1b") && !hints[0].contains("6666") && !hints[0].contains("[redacted]"), "{}", hints[0]);
    assert_ne!(hint("session_read", json!({"sessionId": "otra-sesion", "view": "index"})), hint("session_read", json!({"sessionId": ID, "view": "index"})));
}

#[test]
fn a_session_read_hint_never_carries_the_query_words_or_the_names_it_was_given() {
    let h = hint("session_read", json!({"source": "claude", "sessionId": ID, "query": "api_key=sk-live-1234567890abcdef1234567890 factura", "kinds": ["user", "token=sk-ABCDEFGHIJKLMNOPQRSTUV"], "fromTs": "2026-11-24T00:00:00Z"}));
    assert!(!h.contains("factura") && !h.contains("sk-") && !h.contains("2026") && !h.contains(ID), "{h}");
    assert!(h.chars().count() <= 60, "{h}");
    assert!(h.starts_with("claude #") && h.contains(" query") && h.contains("fromTs"), "{h}");
}

#[test]
fn a_session_list_names_its_filters_and_never_their_values() {
    assert_eq!(hint("session_list", json!({"source": "claude", "skip": 40, "limit": 20, "query": "facturación marzo", "folder": "C:/Users/diego/secreto", "sinceHoursAgo": 48})), "claude skip=40 limit=20 query folder sinceHoursAgo=48");
    assert_eq!(hint("session_list", json!({"cursor": {"offset": 9}, "limit": 5})), "pi limit=5 cursor");
    assert_eq!(hint("session_list", json!({})), "pi");
    assert_eq!(hint("session_list", json!({"machine": "aether-lab", "limit": 5})), "? @aether-lab limit=5");
    assert_eq!(hint("session_list", json!({"machine": "no es un nombre", "source": "codex"})), "codex");
    let h = hint("session_list", json!({"query": "api_key=sk-live-1234567890abcdef1234567890", "folder": "C:/privado"}));
    assert!(!h.contains("sk-") && !h.contains("privado"), "{h}");
}

#[test]
fn every_other_tool_keeps_its_hint() {
    assert_eq!(hint("message_agent", json!({"target": "t-gs1", "text": "corre los tests"})), "t-gs1");
    assert_eq!(hint("read_file", json!({"folder": "C:/work", "path": "notes.md"})), "notes.md");
    assert_eq!(hint("search", json!({"query": "TODO", "folder": "C:/work"})), "C:/work");
    assert_eq!(hint("scan_projects", json!({"base": "C:/work", "pattern": "TODO"})), "C:/work");
    assert_eq!(hint("agent_status", json!({"sessionId": ID, "limit": 5})), "[redacted]");
    assert_eq!(hint("purpose_read", json!({"view": "pending", "query": "confidencial factura", "cursor": "100:5"})), "");
    assert_eq!(hint("x", json!({"text": "secreto"})), "");
}

#[test]
fn a_search_names_the_text_it_looks_for_masked_and_short_and_only_the_name_of_its_folder() {
    assert_eq!(hint("search", json!({"folder": "C:/Users/ana/work/aether/", "pattern": "PlanTracker"})), "«PlanTracker» en aether");
    assert_eq!(hint("search", json!({"pattern": "PlanTracker"})), "«PlanTracker»");
    let h = hint("search", json!({"folder": "C:/work/aether", "pattern": "api_key=sk-live-1234567890abcdef1234567890"}));
    assert!(!h.contains("sk-live"), "{h}");
    let h = hint("search", json!({"folder": "C:/work/aether", "pattern": "palabra ".repeat(20)}));
    assert!(h.chars().count() <= 60 && h.ends_with("…» en aether"), "{h}");
}

#[test]
fn git_says_what_it_is_asked_and_never_the_rest_of_its_command() {
    assert_eq!(hint("git", json!({"folder": "C:/Users/ana/work/aether", "args": ["log", "--oneline", "--author=ana"]})), "log en aether");
    assert_eq!(hint("git", json!({"folder": "C:/work/aether", "args": ["ls-files"]})), "ls-files en aether");
    // What is no operation of git's is not said.
    for args in [json!(["--exec-path=C:/secreto"]), json!(["token=sk-ABCDEFGHIJKLMNOPQRSTUV"]), json!([]), json!("log")] {
        assert_eq!(hint("git", json!({"folder": "C:/work/aether", "args": args})), "C:/work/aether");
    }
}

#[test]
fn a_long_path_keeps_its_end_and_this_same_folder_is_said_by_its_project() {
    let deep = format!("C:/Users/ana/{}/src-tauri/src/tui/chat.rs", "carpeta-larga/".repeat(6));
    let h = hint("read_file", json!({"path": deep}));
    assert!(h.chars().count() <= 60 && h.starts_with("…/") && h.ends_with("/src-tauri/src/tui/chat.rs"), "{h}");
    let h = hint("list_dir", json!({"path": format!("C:\\work\\{}\\docs\\", "a".repeat(70))}));
    assert_eq!(h, "…\\docs\\");
    // A name longer than the row is said from its start.
    let h = hint("read_file", json!({"path": format!("C:/work/informe-{}", "a".repeat(80))}));
    assert!(h.chars().count() <= 60 && h.starts_with("informe-") && h.ends_with('…'), "{h}");
    assert_eq!(hint("read_file", json!({"path": "C:/work/aether/src/tui/chat.rs"})), "C:/work/aether/src/tui/chat.rs");
    assert_eq!(hint("list_dir", json!({"folder": "C:/work/aether", "path": "."})), "C:/work/aether");
}

#[test]
fn the_result_of_a_call_says_what_it_acted_on_as_its_start_did() {
    let r = rig(&[r#"{"say":"","calls":[{"tool":"terminal_agents","args":{"target":"t-gs1","lines":5}}]}"#, r#"{"say":"Listo."}"#], none());
    let events = r.aether.console_events();
    r.aether.say("¿qué hace el agente?").unwrap();
    let (mut ended, mut returned) = (Vec::new(), Vec::new());
    for message in events.try_iter() {
        match message {
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Tool { tool, .. }, argument, call, .. }) => ended.push((tool, argument, call)),
            ConsoleMessage::Event(ConsoleEvent { event, argument, call, .. }) => assert_eq!((argument, call), (None, None), "only a call acts on something: {event:?}"),
            ConsoleMessage::ToolReturned { tool, hint, .. } => returned.push((tool, hint)),
            _ => {}
        }
    }
    let hint = Some("t-gs1".to_owned());
    assert!(ended.contains(&("terminal_agents".to_owned(), hint.clone(), hint)), "{ended:?}");
    assert!(returned.contains(&("terminal_agents".to_owned(), "t-gs1".to_owned())), "{returned:?}");
}

#[test]
fn what_a_call_acts_on_is_only_of_its_thread_and_ends_with_the_call() {
    let now = || ACTS_ON.with_borrow(Clone::clone);
    let outer = ActingOn::new("a.rs");
    std::thread::scope(|scope| { scope.spawn(|| assert_eq!(now(), None, "a call that runs at the same time")); });
    {
        // A call that names nothing is a call all the same.
        let _inner = ActingOn::new("");
        assert_eq!(now().as_deref(), Some(""));
    }
    assert_eq!(now().as_deref(), Some("a.rs"));
    drop(outer);
    assert_eq!(now(), None);
}

#[test]
fn the_tool_start_the_envelope_loop_emits_carries_the_reading_shape() {
    let r = rig(&[
        json!({"say": "Leo.", "calls": [{"tool": "session_read", "args": {"source": "claude", "sessionId": ID, "view": "index"}}, {"tool": "session_list", "args": {"query": "factura", "limit": 5}}]}).to_string().as_str(),
        r#"{"say":"Respuesta."}"#,
    ], none());
    r.aether.say("lee esa sesión").unwrap();
    let starts: Vec<(String, String)> = r.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::ToolStart { tool, summary } = e { Some((tool.clone(), summary.clone())) } else { None }).collect();
    let read = starts.iter().find(|(tool, _)| tool == "session_read").expect("the read started");
    assert_eq!(read.1, format!("claude {} index", tag(ID)));
    let listed = starts.iter().find(|(tool, _)| tool == "session_list").expect("the list started");
    assert_eq!(listed.1, "pi limit=5 query");
}

fn claude_session(r: &Rig, id: &str) {
    let text: String = (0..8).map(|k| format!("{}\n", json!({"type": "user", "timestamp": format!("2026-11-24T02:{k:02}:00.000Z"), "cwd": "C:/work/App", "message": {"role": "user", "content": format!("MARK-{k} palabra")}}))).collect();
    let dir = r.folder.join("native-claude").join("project");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), text).unwrap();
}

#[test]
fn the_envelope_loop_tallies_the_calls_it_skipped_by_reason_without_changing_what_the_model_reads() {
    let r = rig(&[r#"{"say":"Respuesta."}"#], none());
    claude_session(&r, "tally-main");
    r.on_the_claude_code_engine();
    // Loose pages (no `at`): the brake stops the 4th; reads of index rows with `at` have a higher cap.
    let page = |id: &str, k: usize| json!({"say": "Leo.", "calls": [{"tool": "session_read", "args": {"source": "claude", "sessionId": id, "view": "text", "fromTs": format!("2026-11-24T00:{k:02}:00Z")}}]}).to_string();
    let mut replies: Vec<String> = (0..4).map(|k| page("tally-main", k)).collect();
    replies.extend([page("ghost-session", 0), page("ghost-session", 1), r#"{"say":"Respuesta."}"#.to_owned()]);
    *r.seq.replies.lock().unwrap() = replies.into_iter().collect();
    assert_eq!(r.aether.take_skips(), SkipTally::default(), "nothing before the turn");
    r.aether.say("lee esa sesión").unwrap();
    assert_eq!(r.aether.take_skips(), SkipTally { page_brake: 1, missing_session: 1, already_read: 0, failed_git: 0 });
    assert_eq!(r.aether.take_skips(), SkipTally::default(), "taking the tally empties it");
}
