use super::*;
use std::sync::Mutex;

/// A status line payload as `agy` 1.5.18 sends it (the shape of google-antigravity/antigravity-cli#543), with a
/// made-up account: Gemini in use, the third-party family not part of the account (epoch reset).
const RECORDED: &str = include_str!("../../tests/fixtures/agy/statusline-payload.json");
const T0: u64 = 1_795_000_000_000;

fn recorded() -> Value { serde_json::from_str(RECORDED).unwrap() }

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("aether-agy-statusline-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn reading(&self) -> PathBuf { self.0.join(READING_FILE) }
    fn settings(&self) -> PathBuf { self.0.join("settings.json") }
    fn sources(&self) -> Sources { Sources { reading: self.reading(), settings: Some(self.settings()) } }
}

impl Drop for Dir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn no_chain() -> impl FnMut(&str, &[u8]) { |command, _| panic!("nothing to chain to, got {command}") }

fn payload(quota: Value) -> Value { json!({ "quota": quota, "plan_tier": "Pro" }) }

#[test]
fn the_recorded_payload_becomes_the_gemini_windows_with_exact_fractions_and_the_plan() {
    let usage = Reading::from_status_line(&recorded(), T0).unwrap().plan_usage();
    assert_eq!((usage.agent, usage.updated_ms, usage.source.as_str()), (Agent::Agy, T0, "Antigravity status line"));
    assert_eq!(usage.plan.as_deref(), Some("Pro"), "«Google AI Pro» is «Pro» in the pill");
    let rows: Vec<_> = usage.windows.iter().map(|w| (w.label.as_str(), w.window_mins, w.resets_at)).collect();
    assert_eq!(rows, vec![
        ("5 hours", Some(300), parse_iso_ms("2026-11-27T05:00:28Z")),
        ("Weekly", Some(10_080), parse_iso_ms("2026-12-02T07:50:32Z")),
    ], "the two epoch buckets of the third-party family are left out");
    assert!((usage.windows[0].used_percent - 37.572193).abs() < 1e-9, "{}", usage.windows[0].used_percent);
    assert!((usage.windows[1].used_percent - 6.22).abs() < 1e-9, "{}", usage.windows[1].used_percent);
}

#[test]
fn only_the_quota_and_the_plan_are_kept_never_the_account_or_the_folder() {
    let stored = Reading::from_status_line(&recorded(), T0).unwrap().to_json();
    for private in ["someone", "example.com", "project", "email", "cwd", "context_window", "agent_state"] {
        assert!(!stored.contains(private), "{private} was stored: {stored}");
    }
    assert!(stored.contains("gemini-5h") && stored.contains("Google AI Pro"));
}

#[test]
fn two_families_in_use_say_whose_each_window_is_gemini_first() {
    let both = payload(json!({
        "3p-weekly": { "remaining_fraction": 0.5, "reset_time": "2026-12-02T07:50:32Z" },
        "3p-5h": { "remaining_fraction": 0.25, "reset_time": "2026-11-27T05:00:28Z" },
        "gemini-weekly": { "remaining_fraction": 0.75, "reset_time": "2026-12-02T07:50:32Z" },
        "gemini-5h": { "remaining_fraction": 1, "reset_time": "2026-11-27T05:00:28Z" },
    }));
    let usage = Reading::from_status_line(&both, T0).unwrap().plan_usage();
    let rows: Vec<_> = usage.windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.window_mins)).collect();
    assert_eq!(rows, vec![
        ("Gem · 5h", 0.0, Some(300)), ("Gem · weekly", 25.0, Some(10_080)),
        ("3P · 5h", 75.0, Some(300)), ("3P · weekly", 50.0, Some(10_080)),
    ]);
}

#[test]
fn a_disabled_or_epoch_or_shareless_bucket_is_left_out_and_never_guessed() {
    let mixed = payload(json!({
        "gemini-5h": { "remaining_fraction": 0.4, "reset_time": "2026-11-27T05:00:28Z", "disabled": true },
        "gemini-weekly": { "remaining_fraction": 0.4, "reset_time": "1970-01-01T00:00:00Z" },
        "3p-5h": { "remaining_amount": 12, "reset_time": "2026-11-27T05:00:28Z" },
        "3p-weekly": { "remaining_fraction": 1.5, "reset_time": "2026-11-27T05:00:28Z" },
        "3p-daily": { "remaining_fraction": 0.75, "reset_in_seconds": 60 },
        "mystery": { "remaining_fraction": 0.5, "reset_time": "not a time", "reset_in_seconds": 0 },
    }));
    let usage = Reading::from_status_line(&mixed, T0).unwrap().plan_usage();
    let rows: Vec<_> = usage.windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.window_mins, w.resets_at)).collect();
    assert_eq!(rows, vec![
        ("3P · daily", 25.0, Some(1_440), Some(T0 + 60_000)),
        ("mystery", 50.0, None, None),
    ], "a relative reset counts from when the reading was written; an unknown id keeps its name and no window length");
}

#[test]
fn a_payload_without_buckets_is_no_reading_and_all_buckets_off_is_an_empty_one() {
    for nothing in [json!({}), json!({ "quota": {} }), json!({ "quota": [] }), json!({ "quota": { "bad id!": {} } }), json!("text")] {
        assert_eq!(Reading::from_status_line(&nothing, T0), None, "{nothing}");
    }
    let off = payload(json!({ "gemini-5h": { "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z" } }));
    let usage = Reading::from_status_line(&off, T0).unwrap().plan_usage();
    assert!(usage.windows.is_empty() && usage.updated_ms == T0, "an answer with nothing in use, not a missing one");
}

#[test]
fn the_stored_reading_reads_back_the_same_and_garbage_is_unreadable() {
    let dir = Dir::new();
    assert_eq!(load(&dir.reading()), Loaded::Missing);
    let reading = Reading::from_status_line(&recorded(), T0).unwrap();
    write_reading(&dir.0, &reading).unwrap();
    assert_eq!(load(&dir.reading()), Loaded::Reading(reading));
    let left: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, vec![READING_FILE], "the temporary file was renamed over the reading, none is left");
    for garbage in ["", "{not json", "[]", r#"{"schema":1,"written_ms":1,"origin":"elsewhere","quota":{}}"#] {
        std::fs::write(dir.reading(), garbage).unwrap();
        assert_eq!(load(&dir.reading()), Loaded::Unreadable, "{garbage}");
    }
    std::fs::write(dir.reading(), vec![b' '; FILE_LIMIT as usize + 1]).unwrap();
    assert_eq!(load(&dir.reading()), Loaded::Unreadable, "an oversized file is not read");
}

#[test]
fn the_hook_writes_the_reading_whole_and_a_later_payload_replaces_it() {
    let dir = Dir::new();
    hook(&dir.0, RECORDED.as_bytes(), T0, &mut no_chain());
    let Loaded::Reading(first) = load(&dir.reading()) else { panic!("no reading") };
    assert_eq!((first.written_ms, first.origin, first.quota.len()), (T0, Origin::StatusLine, 4));
    let mut spent = recorded();
    spent["quota"]["gemini-5h"]["remaining_fraction"] = json!(0.5);
    hook(&dir.0, spent.to_string().as_bytes(), T0 + 1_000, &mut no_chain());
    let Loaded::Reading(second) = load(&dir.reading()) else { panic!("no reading") };
    assert_eq!((second.written_ms, second.quota["gemini-5h"]["remaining_fraction"].as_f64()), (T0 + 1_000, Some(0.5)));
}

#[test]
fn an_unchanged_quota_is_not_rewritten_within_a_minute_and_garbage_keeps_the_last_reading() {
    let dir = Dir::new();
    hook(&dir.0, RECORDED.as_bytes(), T0, &mut no_chain());
    // `reset_in_seconds` moves every second; the quota itself did not change.
    let mut later = recorded();
    later["quota"]["gemini-5h"]["reset_in_seconds"] = json!(7_200);
    hook(&dir.0, later.to_string().as_bytes(), T0 + 14_000, &mut no_chain());
    for garbage in [&b"{not json"[..], b"", br#"{"session_id":"s"}"#] { hook(&dir.0, garbage, T0 + 15_000, &mut no_chain()); }
    let Loaded::Reading(kept) = load(&dir.reading()) else { panic!("no reading") };
    assert_eq!(kept.written_ms, T0, "still the first write");
    hook(&dir.0, RECORDED.as_bytes(), T0 + REWRITE_AFTER_MS, &mut no_chain());
    let Loaded::Reading(fresh) = load(&dir.reading()) else { panic!("no reading") };
    assert_eq!(fresh.written_ms, T0 + REWRITE_AFTER_MS, "after a minute the same quota is written again, so its age is known");
}

#[test]
fn the_hook_hands_the_whole_payload_to_the_command_the_user_had_even_when_it_keeps_nothing() {
    let dir = Dir::new();
    std::fs::write(dir.0.join(HOOK_FILE), json!({ "chain": "node ~/my-line.js", "previous": null }).to_string()).unwrap();
    let mut calls: Vec<(String, Vec<u8>)> = Vec::new();
    for input in [RECORDED.as_bytes(), b"{not json"] {
        hook(&dir.0, input, T0, &mut |command, bytes| calls.push((command.to_owned(), bytes.to_vec())));
    }
    assert_eq!(calls, vec![("node ~/my-line.js".to_owned(), RECORDED.as_bytes().to_vec()), ("node ~/my-line.js".to_owned(), b"{not json".to_vec())]);
    // No command recorded, an empty one, or the hook itself (which would start itself again): nothing runs.
    for sidecar in [json!({ "chain": null }), json!({ "chain": "  " }), json!({ "chain": "\"C:\\x\\aether-agy-statusline.exe\"" }), json!([])] {
        std::fs::write(dir.0.join(HOOK_FILE), sidecar.to_string()).unwrap();
        hook(&dir.0, RECORDED.as_bytes(), T0, &mut no_chain());
    }
}

#[test]
fn the_chained_command_runs_in_the_shell_with_the_payload_on_its_stdin() {
    let dir = Dir::new();
    let out = dir.0.join("seen.txt");
    // `findstr` and `cat` copy stdin; the redirection proves the line went through the shell.
    let command = if cfg!(windows) { format!("findstr x > \"{}\"", out.display()) } else { format!("cat > '{}'", out.display()) };
    run_chained(&command, b"x-payload\n");
    assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "x-payload");
    run_chained("aether-no-such-command-anywhere", b"x");
}

#[test]
fn a_status_line_is_aethers_only_when_its_command_is_the_hook_and_it_is_on() {
    let line = |v: Value| json!({ "statusLine": v });
    assert!(installed(&line(json!({ "type": "command", "command": "\"C:\\bin\\aether-agy-statusline.exe\"" }))));
    assert!(installed(&line(json!({ "command": "'/opt/aether/aether-agy-statusline'", "enabled": true, "stack_with_default": true }))));
    for other in [json!({ "command": "node line.js" }), json!({ "command": "aether-agy-statusline", "enabled": false }), json!(true), json!({})] {
        assert!(!installed(&line(other.clone())), "{other}");
    }
    assert!(!installed(&json!({})));
}

#[test]
fn the_reader_says_why_there_is_no_reading_then_reads_each_new_one_once() {
    let dir = Dir::new();
    let mut watch = Watch::new(dir.sources());
    let status = |state| Some(AgyUsageStatus { state });
    assert_eq!(watch.poll(), Change { usage: None, status: status(AgyUsageState::NotInstalled) }, "no settings file at all");
    assert_eq!(watch.poll(), Change::default(), "nothing changed, nothing is said twice");

    std::fs::write(dir.settings(), json!({ "statusLine": { "command": "node other.js" } }).to_string()).unwrap();
    assert_eq!(watch.poll(), Change::default(), "another status line is still not installed");
    std::fs::write(dir.settings(), json!({ "statusLine": { "type": "command", "command": "\"/x/aether-agy-statusline\"" } }).to_string()).unwrap();
    assert_eq!(watch.poll().status, status(AgyUsageState::Waiting));

    hook(&dir.0, RECORDED.as_bytes(), T0, &mut no_chain());
    let found = watch.poll();
    assert_eq!(found.status, status(AgyUsageState::Available));
    assert_eq!(found.usage.as_ref().map(|u| (u.windows.len(), u.updated_ms)), Some((2, T0)));
    assert_eq!(watch.poll(), Change::default(), "the same file is not read again");

    let off = payload(json!({ "gemini-5h": { "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z" } }));
    hook(&dir.0, off.to_string().as_bytes(), T0 + 5_000, &mut no_chain());
    let found = watch.poll();
    assert_eq!(found.status, status(AgyUsageState::NoQuota));
    assert_eq!(found.usage.map(|u| u.windows.len()), Some(0), "the earlier windows are replaced, not kept");

    std::fs::write(dir.reading(), "{not json").unwrap();
    assert_eq!(watch.poll(), Change { usage: None, status: status(AgyUsageState::Unreadable) });
    std::fs::remove_file(dir.reading()).unwrap();
    let gone = watch.poll();
    assert_eq!(gone.status, status(AgyUsageState::Waiting));
    assert_eq!(gone.usage.map(|u| (u.agent, u.windows.len())), Some((Agent::Agy, 0)), "a removed reading clears what the panel showed");
    assert_eq!(watch.poll(), Change::default(), "and it is cleared once");
}

#[test]
fn the_reader_thread_delivers_what_it_finds_and_stops_at_once() {
    let dir = Dir::new();
    hook(&dir.0, RECORDED.as_bytes(), T0, &mut no_chain());
    let seen: Arc<Mutex<(Vec<PlanUsage>, Vec<AgyUsageStatus>)>> = Arc::default();
    let (usage, status) = (seen.clone(), seen.clone());
    let worker = spawn(dir.sources(), Arc::new(move |u| usage.lock().unwrap().0.push(u)), Arc::new(move |s| status.lock().unwrap().1.push(s)));
    let started = std::time::Instant::now();
    while seen.lock().unwrap().0.is_empty() && started.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(10)); }
    worker.join();
    assert!(started.elapsed() < POLL, "join does not wait for the next look");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.0.len(), 1);
    assert_eq!(seen.1, vec![AgyUsageStatus { state: AgyUsageState::Available }]);
}

#[test]
fn the_hook_binary_is_a_few_lines_that_only_call_the_hook() {
    let source = include_str!("../bin/aether-agy-statusline.rs");
    assert!(source.contains("agy_statusline::hook_main()"));
    let code = include_str!("../agy_statusline.rs");
    for forbidden in ["ureq", "tiny_http", "rusqlite", "keyring", "oauth", "credentials"] {
        assert!(!code.contains(forbidden), "the hook and the reader stay local and credential-free: {forbidden}");
    }
}
