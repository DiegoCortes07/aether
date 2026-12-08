use super::*;
use serde_json::json;

fn jsonl(records: &[Value]) -> String { records.iter().map(|r| format!("{r}\n")).collect() }

fn user(ts: &str, text: &str) -> Value {
    json!({"type":"user","timestamp":ts,"cwd":"C:\\Users\\d\\App","gitBranch":"main","origin":{"kind":"human"},"message":{"role":"user","content":text}})
}
fn say(ts: &str, text: &str) -> Value {
    json!({"type":"assistant","timestamp":ts,"cwd":"C:\\Users\\d\\App","message":{"role":"assistant","content":[{"type":"text","text":text}]}})
}
fn call(ts: &str, id: &str, tool: &str, input: Value) -> Value {
    json!({"type":"assistant","timestamp":ts,"cwd":"C:\\Users\\d\\App","message":{"role":"assistant","content":[{"type":"tool_use","id":id,"name":tool,"input":input}]}})
}
fn result(ts: &str, id: &str, text: &str, failed: bool) -> Value {
    json!({"type":"user","timestamp":ts,"cwd":"C:\\Users\\d\\App","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":text,"is_error":failed}]}})
}

/// A session shaped like the audited one: boilerplate first, then a prompt, a worktree of its own, edits, a failing
/// test, a quiet commit inside the worktree and a closing report.
fn audited() -> String {
    jsonl(&[
        json!({"type":"mode","mode":"default","sessionId":"s"}),
        json!({"type":"attachment","timestamp":"2026-11-24T02:03:40.000Z","attachment":{"text":"x".repeat(9000)}}),
        json!({"type":"user","timestamp":"2026-11-24T02:03:45.000Z","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>ignore</local-command-caveat>"}}),
        json!({"type":"user","timestamp":"2026-11-24T02:03:45.100Z","message":{"role":"user","content":"<command-name>/model</command-name>"}}),
        user("2026-11-24T02:03:47.000Z", "Quiero eliminar tres dolores de cabeza.\n<system-reminder>\nnoise the user never typed\n</system-reminder>\nInvestiga primero."),
        call("2026-11-24T02:07:07.000Z", "t1", "Bash", json!({"command":"cd /c/Users/d/App && git worktree add -b feat/launch ../App-worktrees/launch main 2>&1 | tail -2"})),
        result("2026-11-24T02:07:08.000Z", "t1", "Preparing worktree (new branch 'feat/launch')", false),
        call("2026-11-24T02:20:00.000Z", "t2", "Edit", json!({"file_path":"C:\\Users\\d\\App-worktrees\\launch\\src\\a.rs","old_string":"old","new_string":"new"})),
        result("2026-11-24T02:20:01.000Z", "t2", "The file has been updated", false),
        call("2026-11-24T02:20:30.000Z", "t3", "Edit", json!({"file_path":"C:\\Users\\d\\App-worktrees\\launch\\src\\a.rs","old_string":"x","new_string":"y"})),
        result("2026-11-24T02:20:31.000Z", "t3", "The file has been updated", false),
        call("2026-11-24T02:30:00.000Z", "t4", "Bash", json!({"command":"cd /c/Users/d/App-worktrees/launch/src-tauri && cargo test --lib launch"})),
        result("2026-11-24T02:31:00.000Z", "t4", "Exit code 101\nrunning 3 tests\ntest launch::waits ... FAILED\ntest result: FAILED. 2 passed; 1 failed", true),
        call("2026-11-24T02:34:00.000Z", "t5", "Bash", json!({"command":"cd /c/Users/d/App-worktrees/launch && git add src && git commit -q -F - <<'MSG'\nfix(aether): a launch waiting for its question is not stuck\n\nbody\nMSG"})),
        result("2026-11-24T02:34:01.000Z", "t5", "", false),
        call("2026-11-24T02:40:00.000Z", "t6", "Read", json!({"file_path":"C:\\Users\\d\\App\\README.md"})),
        result("2026-11-24T02:40:01.000Z", "t6", "readme body with the word zeppelin inside a long output", false),
        say("2026-11-24T02:41:00.000Z", "Quedó hecho: un commit en la rama feat/launch."),
        user("2026-11-24T04:30:00.000Z", "Ahora intégralo en main."),
        call("2026-11-24T04:45:54.000Z", "t7", "Bash", json!({"command":"cd /c/Users/d/App && git merge --no-ff feat/launch"})),
        result("2026-11-24T04:45:55.000Z", "t7", "Merge made by the 'ort' strategy.", false),
    ])
}

fn timeline() -> Timeline { Timeline::parse(Format::Claude, &audited(), None) }
fn rows(v: &Value) -> Vec<String> { v["rows"].as_array().expect("rows").iter().map(|r| r.as_str().unwrap().to_owned()).collect() }
fn ms(s: &str) -> u64 { crate::timeutil::parse_iso_ms(s).unwrap() }

#[test]
fn the_index_lists_the_milestones_with_time_and_entry_number_and_none_of_the_boilerplate() {
    let page = timeline().page(&Request { view: View::Index, ..Request::default() });
    let rows = rows(&page);
    assert_eq!(page["view"], "index");
    assert_eq!(page["times"], "UTC");
    assert!(rows[0].contains("11-24 02:03:47 prompt Quiero eliminar tres dolores de cabeza. Investiga primero."), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("local-command") || r.contains("/model") || r.contains("noise the user never typed")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("02:07:07 worktree") && r.contains("feat/launch")), "{rows:?}");
    // Two edits in a row of one file are one row.
    assert_eq!(rows.iter().filter(|r| r.contains(" edit ")).count(), 1, "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" edit ") && r.contains("src/a.rs") && r.contains("×2")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("02:30:00 test") && r.contains("cargo test --lib launch")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("02:31:00 fail") && r.contains("test result: FAILED. 2 passed; 1 failed")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("02:34:00 commit") && r.contains("fix(aether): a launch waiting for its question is not stuck") && r.contains("@launch")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("02:41:00 report") && r.contains("Quedó hecho")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("04:45:54 git") && r.contains("git merge --no-ff feat/launch")), "{rows:?}");
    // A plain read is not a milestone.
    assert!(!rows.iter().any(|r| r.contains("README")), "{rows:?}");
    // Every row starts with the entry number a later read takes as `at`.
    assert!(rows.iter().all(|r| r.starts_with('#')), "{rows:?}");
    assert_eq!(page["eof"], true);
    assert!(page["next"].is_null());
}

#[test]
fn the_index_says_where_the_session_really_worked_when_it_is_not_where_it_started() {
    let page = timeline().page(&Request { view: View::Index, ..Request::default() });
    let dirs = page["session"]["workingDirectories"].as_array().expect("dirs");
    let own = dirs.iter().find(|d| d["dir"] == "C:/Users/d/App-worktrees/launch").expect("the worktree it made");
    assert_eq!(own["branch"], "feat/launch");
    assert_eq!(own["createdByThisSession"], true);
    assert_eq!(own["edits"], 2);
    assert_eq!(own["commits"], 1);
    assert_eq!(own["firstTs"], "2026-11-24T02:07:07Z");
    let start = dirs.iter().find(|d| d["dir"] == "C:/Users/d/App").expect("where it started");
    assert_eq!(start["started"], true);
    assert_eq!(start["commits"], 0);
    assert!(page["session"]["note"].as_str().unwrap().contains("C:/Users/d/App-worktrees/launch"), "{page}");
}

#[test]
fn a_time_window_keeps_only_what_happened_inside_it() {
    let cut = Request { view: View::Index, to: Some(ms("2026-11-24T04:14:50Z")), ..Request::default() };
    let rows = rows(&timeline().page(&cut));
    assert!(rows.iter().any(|r| r.contains(" commit ")), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("git merge") || r.contains("intégralo")), "the merge came after the cut: {rows:?}");
    let after = Request { view: View::Index, from: Some(ms("2026-11-24T04:14:50Z")), ..Request::default() };
    let rows = self::rows(&timeline().page(&after));
    assert!(rows.iter().all(|r| r.contains(" 04:")), "{rows:?}");
    assert_eq!(rows.len(), 2);
}

#[test]
fn a_query_finds_entries_by_their_text_or_their_output_and_shows_the_place_it_matched() {
    let page = timeline().page(&Request { query: Some("ZEPPELIN".into()), ..Request::default() });
    assert_eq!(page["view"], "search");
    assert_eq!(page["matches"], 1);
    let rows = rows(&page);
    assert!(rows[0].contains("README.md") && rows[0].contains("zeppelin inside a long output"), "{rows:?}");
    // Every word must be in the same entry.
    assert_eq!(timeline().page(&Request { query: Some("cargo launch".into()), ..Request::default() })["matches"], 2);
    let none = timeline().page(&Request { query: Some("cargo zeppelin".into()), ..Request::default() });
    assert_eq!(none["matches"], 0);
    assert_eq!(none["rows"].as_array().unwrap().len(), 0);
}

#[test]
fn the_text_view_reads_real_content_from_an_entry_and_pages_by_entry_number() {
    let t = timeline();
    let first = t.page(&Request { view: View::Text, page_chars: 200, ..Request::default() });
    let content = first["content"].as_str().unwrap();
    assert!(content.starts_with("#0 11-24 02:03:47 prompt"), "{content}");
    assert!(content.contains("Quiero eliminar tres dolores de cabeza."), "{content}");
    assert!(!content.contains("x".repeat(50).as_str()) && !content.contains("local-command"), "{content}");
    assert_eq!(first["eof"], false);
    let next = first["next"].as_u64().expect("next entry") as usize;
    let second = t.page(&Request { view: View::Text, at: Some(next), page_chars: 400, ..Request::default() });
    assert!(second["content"].as_str().unwrap().starts_with(&format!("#{next} ")), "{second}");
    // The failing test's whole output is there to be read.
    let fail = t.page(&Request { query: Some("FAILED".into()), ..Request::default() });
    let n: usize = rows(&fail)[0].trim_start_matches('#').split(' ').next().unwrap().parse().unwrap();
    let body = t.page(&Request { view: View::Text, at: Some(n), page_chars: 4000, ..Request::default() });
    assert!(body["content"].as_str().unwrap().contains("test launch::waits ... FAILED"), "{body}");
}

#[test]
fn tail_returns_the_end_of_the_session_and_counts_what_came_before() {
    let page = timeline().page(&Request { view: View::Text, tail: true, page_chars: 300, ..Request::default() });
    let content = page["content"].as_str().unwrap();
    assert!(content.contains("git merge --no-ff feat/launch") && content.contains("Merge made by"), "{content}");
    assert!(!content.contains("Quiero eliminar"), "{content}");
    assert!(page["skippedEntries"].as_u64().unwrap() > 0);
    assert_eq!(page["eof"], true);
}

#[test]
fn a_long_body_is_cut_unless_it_is_the_entry_asked_for() {
    let long = "línea\n".repeat(2000);
    let text = jsonl(&[user("2026-11-24T02:00:00.000Z", "empieza"), call("2026-11-24T02:00:01.000Z", "a", "Bash", json!({"command":"ls"})), result("2026-11-24T02:00:02.000Z", "a", &long, false)]);
    let t = Timeline::parse(Format::Claude, &text, None);
    let all = t.page(&Request { view: View::Text, page_chars: 16_000, ..Request::default() });
    let content = all["content"].as_str().unwrap();
    assert!(content.chars().count() < 3000 && content.contains("more characters; read it whole with at=2"), "{content}");
    let whole = t.page(&Request { view: View::Text, at: Some(2), page_chars: 16_000, ..Request::default() });
    assert!(whole["content"].as_str().unwrap().chars().count() > 10_000);
}

#[test]
fn timestamps_take_an_explicit_offset_and_refuse_a_bare_local_time() {
    assert_eq!(parse_ts(&json!("2026-11-24T01:14:50-03:00")).unwrap(), Some(ms("2026-11-24T04:14:50Z")));
    assert_eq!(parse_ts(&json!("2026-11-24T04:14:50Z")).unwrap(), Some(ms("2026-11-24T04:14:50Z")));
    assert_eq!(parse_ts(&json!("2026-11-24 04:14Z")).unwrap(), Some(ms("2026-11-24T04:14:00Z")));
    assert_eq!(parse_ts(&json!(1_795_493_690_000u64)).unwrap(), Some(1_795_493_690_000));
    assert_eq!(parse_ts(&Value::Null).unwrap(), None);
    assert!(parse_ts(&json!("2026-11-24T01:14:50")).unwrap_err().contains("offset"));
    assert!(parse_ts(&json!("ayer")).is_err());
}

#[test]
fn a_pi_session_gives_the_same_kind_of_index() {
    let text = jsonl(&[
        json!({"type":"message","id":"a","message":{"role":"system","content":"[system prompt omitted]"}}),
        json!({"type":"message","id":"b","message":{"role":"user","timestamp":1_795_485_827_000u64,"content":[{"type":"text","text":"Reduce la espera del arranque"}]}}),
        json!({"type":"message","id":"c","message":{"role":"assistant","timestamp":1_795_485_830_000u64,"content":[{"type":"thinking","thinking":"hmm"},{"type":"toolCall","id":"k1","name":"bash","arguments":{"command":"npm test"}}]}}),
        json!({"type":"message","id":"d","message":{"role":"toolResult","timestamp":1_795_485_840_000u64,"toolCallId":"k1","toolName":"bash","isError":true,"content":[{"type":"text","text":"1 failing"}]}}),
        json!({"type":"message","id":"e","message":{"role":"assistant","timestamp":1_795_485_850_000u64,"content":[{"type":"toolCall","id":"k2","name":"edit","arguments":{"path":"src/boot.ts","oldText":"a","newText":"b"}}]}}),
        json!({"type":"message","id":"f","message":{"role":"toolResult","timestamp":1_795_485_851_000u64,"toolCallId":"k2","toolName":"edit","isError":false,"content":[{"type":"text","text":"ok"}]}}),
    ]);
    let page = Timeline::parse(Format::Pi, &text, Some("C:\\w\\boot")).page(&Request { view: View::Index, ..Request::default() });
    let rows = rows(&page);
    assert!(rows[0].contains("prompt Reduce la espera del arranque"), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" test npm test")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" fail ") && r.contains("1 failing")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" edit src/boot.ts")), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("system prompt") || r.contains("hmm")), "{rows:?}");
    assert_eq!(page["session"]["workingDirectories"][0]["dir"], "C:/w/boot");
}

#[test]
fn a_codex_session_gives_the_same_kind_of_index() {
    let text = jsonl(&[
        json!({"timestamp":"2026-11-24T04:27:14.000Z","type":"session_meta","payload":{"cwd":"C:\\w\\app"}}),
        json!({"timestamp":"2026-11-24T04:27:15.000Z","type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"harness instructions"}]}}),
        json!({"timestamp":"2026-11-24T04:27:16.000Z","type":"event_msg","payload":{"type":"user_message","message":"Arregla el cierre"}}),
        json!({"timestamp":"2026-11-24T04:27:17.000Z","type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"c1","arguments":"{\"command\":[\"bash\",\"-lc\",\"cargo test close\"],\"workdir\":\"C:\\\\w\\\\app\\\\core\"}"}}),
        json!({"timestamp":"2026-11-24T04:27:30.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"{\"output\":\"test result: FAILED. 0 passed; 1 failed\",\"metadata\":{\"exit_code\":101}}"}}),
        json!({"timestamp":"2026-11-24T04:28:00.000Z","type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"c2","input":"*** Begin Patch\n*** Update File: core/close.rs\n@@\n-a\n+b\n*** End Patch"}}),
        json!({"timestamp":"2026-11-24T04:28:01.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c2","output":"Success"}}),
        json!({"timestamp":"2026-11-24T04:29:00.000Z","type":"event_msg","payload":{"type":"agent_message","message":"Listo: el cierre ya no falla."}}),
    ]);
    let page = Timeline::parse(Format::Codex, &text, None).page(&Request { view: View::Index, ..Request::default() });
    let rows = rows(&page);
    assert!(rows[0].contains("04:27:16 prompt Arregla el cierre"), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" test cargo test close")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" fail ") && r.contains("test result: FAILED")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" edit core/close.rs")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" report Listo")), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("harness instructions")), "{rows:?}");
}

#[test]
fn an_index_longer_than_the_page_says_where_to_continue() {
    let t = timeline();
    let first = t.page(&Request { view: View::Index, page_chars: 260, ..Request::default() });
    assert_eq!(first["eof"], false);
    let next = first["next"].as_u64().expect("next") as usize;
    let rest = t.page(&Request { view: View::Index, at: Some(next), page_chars: 16_000, ..Request::default() });
    let (a, b) = (rows(&first), rows(&rest));
    assert!(!a.is_empty() && !b.is_empty());
    assert!(b[0].starts_with(&format!("#{next} ")), "{b:?}");
    let whole = rows(&t.page(&Request { view: View::Index, ..Request::default() }));
    assert_eq!([a, b].concat(), whole);
    // Only the first page carries the session's facts.
    assert!(rest.get("session").is_none());
}

/// What the real audited session showed (odd/tasks/deep-session-audit.md L4): scripts typed through a heredoc,
/// suites behind a pipe, scratch files and long runs of edits.
fn noisy() -> Timeline {
    let cd = "cd /c/Users/d/App && ";
    Timeline::parse(Format::Claude, &jsonl(&[
        user("2026-11-24T02:00:00.000Z", "<pasted_content id=\"648d\">\nMide el arranque\n</pasted_content id=\"648d\">"),
        call("2026-11-24T02:01:00.000Z", "h", "Bash", json!({"command": format!("{cd}cat > measure.sh <<'EOF'\n#!/usr/bin/env bash\ncargo test --lib\nEOF\nchmod +x measure.sh")})),
        result("2026-11-24T02:01:01.000Z", "h", "", false),
        call("2026-11-24T02:02:00.000Z", "s", "Write", json!({"file_path":"C:\\Users\\d\\AppData\\Local\\Temp\\claude\\x\\scratchpad\\probe.sh","content":"echo"})),
        result("2026-11-24T02:02:01.000Z", "s", "File created", false),
        call("2026-11-24T02:03:00.000Z", "p", "Bash", json!({"command": format!("{cd}export TEMP='C:\\t' && node --test ui/a.test.cjs 2>&1 | tail -3")})),
        result("2026-11-24T02:03:30.000Z", "p", "✖ failing tests:\nℹ pass 11\nℹ fail 1\nShell cwd was reset to C:\\Users\\d\\App", false),
        call("2026-11-24T02:04:00.000Z", "g", "Bash", json!({"command": format!("{cd}grep -rn nothing src")})),
        result("2026-11-24T02:04:01.000Z", "g", "Exit code 1", true),
        call("2026-11-24T02:05:00.000Z", "e1", "Edit", json!({"file_path":"C:\\Users\\d\\App\\src\\a.rs","old_string":"a","new_string":"b"})),
        result("2026-11-24T02:05:01.000Z", "e1", "updated", false),
        call("2026-11-24T02:05:10.000Z", "e2", "Edit", json!({"file_path":"C:\\Users\\d\\App\\src\\b.rs","old_string":"a","new_string":"b"})),
        result("2026-11-24T02:05:11.000Z", "e2", "updated", false),
        call("2026-11-24T02:05:20.000Z", "e3", "Edit", json!({"file_path":"C:\\Users\\d\\App\\src\\a.rs","old_string":"c","new_string":"d"})),
        result("2026-11-24T02:05:21.000Z", "e3", "updated", false),
        call("2026-11-24T02:06:00.000Z", "c", "Bash", json!({"command": format!("{cd}git commit -q -m \"feat: measure the start\"")})),
        result("2026-11-24T02:06:01.000Z", "c", "", false),
    ]), None)
}

#[test]
fn a_script_typed_into_a_file_is_not_a_test_that_ran_and_a_piped_suite_is_quoted_not_judged() {
    let rows = rows(&noisy().page(&Request { view: View::Index, ..Request::default() }));
    assert_eq!(rows[0], "#0 11-24 02:00:00 prompt Mide el arranque", "the paste marks are not the user's words");
    assert!(!rows.iter().any(|r| r.contains("measure.sh")), "a heredoc that mentions cargo test is not a test: {rows:?}");
    // The milestone shows from the words that make it one, not from the exports before them.
    assert!(rows.iter().any(|r| r.contains("02:03:00 test node --test ui/a.test.cjs")), "{rows:?}");
    let outcome = rows.iter().find(|r| r.contains("02:03:30")).expect("the suite's own line");
    assert!(outcome.contains(" result ") && outcome.contains("ℹ fail 1"), "{outcome}");
    assert!(!outcome.contains("ok") && !outcome.contains("passed") && !outcome.contains("Shell cwd"), "exit 0 behind a pipe proves nothing: {outcome}");
    assert!(!rows.iter().any(|r| r.contains("grep -rn nothing")), "a search that found nothing is not a milestone: {rows:?}");
}

#[test]
fn scratch_files_are_not_milestones_and_a_run_of_edits_is_one_row() {
    let page = noisy().page(&Request { view: View::Index, ..Request::default() });
    let rows = rows(&page);
    assert!(!rows.iter().any(|r| r.contains("probe.sh")), "{rows:?}");
    let edits: Vec<&String> = rows.iter().filter(|r| r.contains(" edit ")).collect();
    assert_eq!(edits.len(), 1, "{rows:?}");
    assert!(edits[0].contains("3 edits in 2 files: src/a.rs, src/b.rs"), "{edits:?}");
    let dirs = page["session"]["workingDirectories"].as_array().unwrap();
    assert_eq!(dirs.len(), 1, "the temporary folder is not a place the session worked in: {dirs:?}");
    assert_eq!((dirs[0]["edits"].as_u64(), dirs[0]["commits"].as_u64()), (Some(3), Some(1)));
    // The scratch file is still there to be found.
    assert_eq!(noisy().page(&Request { query: Some("probe.sh".into()), ..Request::default() })["matches"], 2);
}

#[test]
fn an_index_can_keep_only_the_kinds_asked_for() {
    let only = noisy().page(&Request { view: View::Index, kinds: vec!["commit".into(), "prompt".into()], ..Request::default() });
    assert_eq!(rows(&only), ["#0 11-24 02:00:00 prompt Mide el arranque", "#15 11-24 02:06:00 commit feat: measure the start"]);
}

#[test]
fn an_entry_longer_than_a_page_is_read_to_its_end_in_pieces() {
    let long: String = (0..4000).map(|i| format!("línea {i:04}\n")).collect();
    let text = jsonl(&[user("2026-11-24T02:00:00.000Z", "empieza"), call("2026-11-24T02:00:01.000Z", "a", "Bash", json!({"command":"ls"})), result("2026-11-24T02:00:02.000Z", "a", &long, false), say("2026-11-24T02:00:03.000Z", "fin")]);
    let t = Timeline::parse(Format::Claude, &text, None);
    let (mut seen, mut at_char, mut pages) = (String::new(), None, 0);
    loop {
        let page = t.page(&Request { view: View::Text, at: Some(2), at_char, page_chars: 16_000, ..Request::default() });
        let content = page["content"].as_str().unwrap();
        // Each page of the entry starts with its row; what follows is the piece of its body.
        let body = &content[content.find('\n').unwrap() + 1..];
        let piece = body.split("\n[… ").next().unwrap();
        seen.push_str(piece.strip_suffix("\n#3 11-24 02:00:03 say fin\n").unwrap_or(piece));
        pages += 1;
        match page["nextChar"].as_u64() {
            Some(next) => { assert_eq!((page["next"].as_u64(), page["eof"].as_bool()), (Some(2), Some(false)), "the same entry continues"); at_char = Some(next as usize); }
            None => { assert!(content.contains("#3 11-24 02:00:03 say fin"), "after its end the next entries follow: {}", &content[content.len().saturating_sub(120)..]); break; }
        }
        assert!(pages < 10, "it ends");
    }
    assert!(pages >= 3, "{pages}");
    assert_eq!(seen.trim_end(), long.trim_end(), "every character once, in order");
}

// ---- reasoning: the plain thinking a harness kept, asked for by kind, masked; opaque blocks never shown ----------

const REASONING_SECRET: &str = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";

/// The `#n` of the first row that contains `needle`.
fn entry_of(rows: &[String], needle: &str) -> usize {
    let row = rows.iter().find(|r| r.contains(needle)).unwrap_or_else(|| panic!("no row with {needle}: {rows:?}"));
    row[1..row.find(' ').unwrap()].parse().unwrap()
}
fn reasoning_rows(t: &Timeline) -> Vec<String> { rows(&t.page(&Request { view: View::Index, kinds: vec!["reasoning".into()], ..Request::default() })) }
fn text_at(t: &Timeline, at: usize) -> String { t.page(&Request { view: View::Text, at: Some(at), ..Request::default() })["content"].as_str().unwrap().to_owned() }
fn whole(t: &Timeline) -> String {
    let index = rows(&t.page(&Request { view: View::Index, kinds: KINDS.iter().map(|k| (*k).to_owned()).collect(), ..Request::default() })).join("\n");
    format!("{index}\n{}", text_at(t, 0))
}

#[test]
fn a_claude_thinking_block_is_a_reasoning_row_only_when_asked_and_opaque_blocks_never_show() {
    let text = jsonl(&[
        user("2026-11-24T02:00:00.000Z", "Arregla la caché"),
        json!({"type":"assistant","timestamp":"2026-11-24T02:00:05.000Z","message":{"role":"assistant","content":[
            {"type":"thinking","thinking":format!("**Weighing the cache** against a rebuild.\nThe token {REASONING_SECRET} must not leak."),"signature":"SIGNATURE_OPAQUE_123"},
            {"type":"redacted_thinking","data":"OPAQUE_REDACTED_DATA"},
            "[redacted thinking omitted]",
            {"type":"thinking","thinking":"   ","signature":"EMPTY_SIG"},
            {"type":"text","text":"Voy a reconstruirla."}]}}),
        call("2026-11-24T02:00:10.000Z", "t1", "Bash", json!({"command":"cargo test cache"})),
    ]);
    let t = Timeline::parse(Format::Claude, &text, None);
    let default = rows(&t.page(&Request { view: View::Index, ..Request::default() }));
    assert!(!default.iter().any(|r| r.contains(" reasoning ")), "reasoning is asked for, not in every index: {default:?}");
    let only = reasoning_rows(&t);
    assert_eq!(only.len(), 1, "one plain block; the redacted and the empty ones are not reasoning: {only:?}");
    assert!(only[0].contains("11-24 02:00:05 reasoning Weighing the cache against a rebuild."), "{only:?}");
    let mixed = rows(&t.page(&Request { view: View::Index, kinds: vec!["reasoning".into(), "test".into()], ..Request::default() }));
    assert_eq!(mixed.len(), 2, "kinds mixes reasoning with milestones: {mixed:?}");
    let at = entry_of(&only, " reasoning ");
    let read = text_at(&t, at);
    assert!(read.starts_with(&format!("#{at} 11-24 02:00:05 reasoning Weighing")), "{read}");
    assert!(read.contains("must not leak"), "the text view reads the reasoning body: {read}");
    let all = whole(&t);
    for opaque in [REASONING_SECRET, "SIGNATURE_OPAQUE_123", "OPAQUE_REDACTED_DATA", "redacted thinking omitted", "EMPTY_SIG", "**"] {
        assert!(!all.contains(opaque), "{opaque} leaked: {all}");
    }
}

#[test]
fn a_codex_reasoning_summary_is_a_reasoning_row_and_its_encrypted_content_is_never_read() {
    let text = jsonl(&[
        json!({"timestamp":"2026-11-24T04:27:16.000Z","type":"event_msg","payload":{"type":"user_message","message":"Arregla el cierre"}}),
        json!({"timestamp":"2026-11-24T04:27:17.000Z","type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":format!("**Choosing a fix**\n\nRetry the close or drop the lock; key {REASONING_SECRET}.")}],"content":null,"encrypted_content":"gAAAAB_ENCRYPTED_BLOB"}}),
        json!({"timestamp":"2026-11-24T04:27:17.100Z","type":"event_msg","payload":{"type":"agent_reasoning","text":"**Choosing a fix**"}}),
        json!({"timestamp":"2026-11-24T04:27:18.000Z","type":"response_item","payload":{"type":"reasoning","summary":[],"encrypted_content":"gAAAAB_ONLY_ENCRYPTED"}}),
        json!({"timestamp":"2026-11-24T04:27:19.000Z","type":"response_item","payload":{"type":"reasoning","summary":[],"content":[{"type":"reasoning_text","text":"Plain reasoning text kept by the harness."}]}}),
        json!({"timestamp":"2026-11-24T04:29:00.000Z","type":"event_msg","payload":{"type":"agent_message","message":"Listo."}}),
    ]);
    let t = Timeline::parse(Format::Codex, &text, None);
    let only = reasoning_rows(&t);
    assert_eq!(only.len(), 2, "the summary and the plain text, once each; the encrypted-only item is nothing: {only:?}");
    assert!(only[0].contains("04:27:17 reasoning Choosing a fix Retry the close or drop the lock"), "{only:?}");
    assert!(only[1].contains("04:27:19 reasoning Plain reasoning text kept by the harness."), "{only:?}");
    let both = rows(&t.page(&Request { view: View::Index, kinds: vec!["prompt".into(), "reasoning".into()], ..Request::default() }));
    assert!(both[0].contains(" prompt Arregla el cierre") && both[1].contains(" reasoning "), "{both:?}");
    let read = text_at(&t, entry_of(&only, "Choosing a fix"));
    assert!(read.contains("reasoning Choosing a fix"), "{read}");
    let all = whole(&t);
    for opaque in [REASONING_SECRET, "ENCRYPTED_BLOB", "ONLY_ENCRYPTED", "encrypted_content"] {
        assert!(!all.contains(opaque), "{opaque} leaked: {all}");
    }
}

#[test]
fn a_pi_thinking_block_is_a_reasoning_row_without_its_signature_or_a_redacted_block() {
    let text = jsonl(&[
        json!({"type":"message","id":"b","message":{"role":"user","timestamp":1_795_485_827_000u64,"content":[{"type":"text","text":"Reduce la espera del arranque"}]}}),
        json!({"type":"message","id":"c","message":{"role":"assistant","timestamp":1_795_485_830_000u64,"content":[
            {"type":"thinking","thinking":format!("Lazy-load the plugins or cache the index? Token {REASONING_SECRET}."),"thinkingSignature":"PI_SIGNATURE_OPAQUE"},
            {"type":"thinking","thinking":"REDACTED_PI_THOUGHT","thinkingSignature":"PI_REDACTED_SIG","redacted":true},
            {"type":"toolCall","id":"k1","name":"bash","arguments":{"command":"npm test"}}]}}),
    ]);
    let t = Timeline::parse(Format::Pi, &text, Some("C:\\w\\boot"));
    let only = reasoning_rows(&t);
    assert_eq!(only.len(), 1, "{only:?}");
    assert!(only[0].contains(" reasoning Lazy-load the plugins or cache the index?"), "{only:?}");
    let read = text_at(&t, entry_of(&only, " reasoning "));
    assert!(read.contains("reasoning Lazy-load"), "{read}");
    let all = whole(&t);
    for opaque in [REASONING_SECRET, "PI_SIGNATURE_OPAQUE", "REDACTED_PI_THOUGHT", "PI_REDACTED_SIG"] {
        assert!(!all.contains(opaque), "{opaque} leaked: {all}");
    }
}

#[test]
fn a_long_reasoning_block_is_a_bounded_summary() {
    let long = format!("Plan. {}", "alternativa ".repeat(1000));
    let text = jsonl(&[json!({"type":"assistant","timestamp":"2026-11-24T02:00:05.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":long}]}})]);
    let t = Timeline::parse(Format::Claude, &text, None);
    let row = &reasoning_rows(&t)[0];
    assert!(row.chars().count() <= 200 && row.ends_with('…'), "{row}");
    let read = text_at(&t, 0);
    // The page is the row plus the bounded body.
    assert!(read.chars().count() <= REASONING_CHARS + HEAD_CHARS + 60 && read.contains('…'), "{}", read.chars().count());
}

/// S8: the history of one file is its edits in order, each with what it changed and the words the agent wrote just
/// before it (why it made it), and nothing about other files.
#[test]
fn a_file_history_lists_its_edits_in_order_with_the_change_and_the_words_before_each() {
    let t = Timeline::parse(Format::Claude, &jsonl(&[
        user("2026-11-24T02:00:00.000Z", "Haz un Tetris."),
        say("2026-11-24T02:01:00.000Z", "Primero el tablero y las piezas."),
        call("2026-11-24T02:01:10.000Z", "w1", "Write", json!({"file_path":"C:/Users/d/App/game.js","content":"const ROWS = 20;\nfunction collides() {}\n"})),
        call("2026-11-24T02:02:00.000Z", "w2", "Write", json!({"file_path":"C:/Users/d/App/index.html","content":"<canvas>"})),
        say("2026-11-24T02:03:00.000Z", "Las rotaciones atravesaban la pared: collides recibe ahora la matriz rotada."),
        call("2026-11-24T02:03:10.000Z", "e1", "Edit", json!({"file_path":"C:/Users/d/App/game.js","old_string":"function collides() {}","new_string":"function collides(matrix, x, y) { return false; }"})),
    ]), None);
    let page = t.page(&Request { file: Some("game.js".into()), ..Request::default() });
    assert_eq!(page["view"], "file");
    assert_eq!(page["edits"], 2);
    let content = page["content"].as_str().unwrap();
    let (first, second) = (content.find("const ROWS = 20;").expect("the write"), content.find("--- before\nfunction collides() {}\n+++ after\nfunction collides(matrix, x, y)").expect("the edit"));
    assert!(first < second, "in order: {content}");
    assert!(content.contains("Primero el tablero y las piezas.") && content.contains("Las rotaciones atravesaban la pared"), "the words before each: {content}");
    assert!(!content.contains("<canvas>"), "never another file: {content}");
    // A file it never edited: none, said so.
    let none = t.page(&Request { file: Some("styles.css".into()), ..Request::default() });
    assert_eq!((none["edits"].as_u64(), none["content"].as_str()), (Some(0), Some("")));
    // Over the page, the newest edits keep their change and the oldest keep their line.
    let small = t.page(&Request { file: Some("game.js".into()), page_chars: 260, ..Request::default() });
    let small = small["content"].as_str().unwrap();
    assert!(small.contains("function collides(matrix, x, y)") && !small.contains("const ROWS = 20;") && small.contains("game.js"), "{small}");
}

#[test]
fn agy_transcript_builds_a_navigable_timeline_with_prompts_tools_and_report() {
    let t = Timeline::parse(Format::Agy, &jsonl(&[
        json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "created_at": "2026-12-08T16:13:00Z", "content": "<USER_REQUEST>Investiga /live visual</USER_REQUEST>"}),
        json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-12-08T16:14:00Z", "tool_calls": [
            {"name": "default_api:write_file", "args": {"Path": "C:/Users/d/Aether/docs/aether-live-visual-proposals.md", "Content": "# Propuestas\nFase 1"}},
            {"name": "default_api:run_command", "args": {"CommandLine": "cargo test --lib live_test", "Cwd": "C:/Users/d/Aether"}},
            {"name": "default_api:invoke_subagent", "args": {"Role": "Live Explorer", "Prompt": "Revisa live_test"}}
        ]}),
        json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE", "created_at": "2026-12-08T16:15:00Z", "content": "test result: ok. 12 passed; 0 failed"}),
        json!({"step_index": 3, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-12-08T16:16:00Z", "content": "Informe listo en docs/aether-live-visual-proposals.md con 3 fases."}),
    ]), None);
    let idx = t.page(&Request::default());
    assert_eq!(idx["state"], "available");
    let rows = rows(&idx).join("\n");
    assert!(rows.contains("prompt") && rows.contains("Investiga /live visual"), "{rows}");
    assert!(rows.contains("edit") && rows.contains("aether-live-visual-proposals.md"), "{rows}");
    assert!(rows.contains("test") && rows.contains("cargo test --lib live_test"), "{rows}");
    assert!(rows.contains("agent"), "{rows}");
    assert!(rows.contains("report") && rows.contains("Informe listo"), "{rows}");
    let tail = t.page(&Request { view: View::Text, tail: true, ..Request::default() });
    assert!(tail["content"].as_str().unwrap().contains("Informe listo en docs/aether-live-visual-proposals.md"));
}
