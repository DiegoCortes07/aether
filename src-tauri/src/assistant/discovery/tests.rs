use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn ids(list: &[Found]) -> Vec<&str> {
    list.iter().map(|f| f.id.as_str()).collect()
}

fn one(id: &str) -> Vec<Found> {
    vec![Found { id: id.to_owned(), display: None, efforts: None, default_effort: None }]
}

/// A scratch folder under the temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        Scratch(std::env::temp_dir().join(format!("aether-discovery-{}", uuid::Uuid::new_v4())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---- parsers -------------------------------------------------------------------------------

#[test]
fn codex_lists_visible_models_with_their_declared_efforts_including_new_levels() {
    let text = json!({"models": [
        {"slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra", "visibility": "list", "default_reasoning_level": "medium",
         "supported_reasoning_levels": [{"effort": "low"}, {"effort": "medium"}, {"effort": "high"}, {"effort": "xhigh"},
                                        {"effort": "max"}, {"effort": "ultra"}, {"effort": "persistent"}, {"effort": "extreme"}]},
        {"slug": "gpt-5.6-sol", "display_name": "Sol", "visibility": "hide"},
        {"slug": "-rm", "visibility": "list"},
        {"slug": "a b", "visibility": "list"},
        {"slug": "gpt-6", "visibility": "list", "default_reasoning_level": "ultra",
         "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}]},
        {"slug": "gpt-plain"}
    ]}).to_string();
    let list = parse_codex(&text).unwrap();
    assert_eq!(ids(&list), ["gpt-6.3-astra", "gpt-6", "gpt-plain"]);
    assert_eq!(list[0].display.as_deref(), Some("GPT-6.3-Astra"));
    assert_eq!(list[0].efforts.as_deref(), Some(&["low".to_owned(), "medium".into(), "high".into(), "xhigh".into(), "max".into(), "ultra".into(), "persistent".into(), "extreme".into()][..]));
    assert_eq!(list[0].default_effort.as_deref(), Some("medium"));
    assert_eq!(list[1].efforts.as_deref(), Some(&["low".to_owned(), "high".into()][..]));
    assert_eq!(list[1].default_effort, None);
    assert_eq!(list[2].efforts, None);
}

#[test]
fn claude_lists_the_selector_models_in_order_and_reads_their_declared_efforts() {
    let text = r#"{"version":2,"catalog":{"surface":"cc","config":{"id":"cc","models":[
        {"id":"claude-opus-5-5","section":"main",
         "thinking":{"type":"effort","effort_options":[{"id":"low"},{"id":"medium"},{"id":"high"},{"id":"persistent"}]},
         "runtime":{"effort_levels":["low","medium","high","persistent"],"default_effort":"medium"}},
        {"id":"claude-sonnet-5-5","section":"main"},
        {"id":"bad id"},
        {"id":"claude-haiku-4-5","thinking":{"type":"none"}},
        {"id":"claude-opus-6","thinking":{"type":"effort","effort_options":[{"id":"low"},{"id":"extreme"}]}}
    ]}}}"#;
    let list = parse_claude(text).unwrap();
    assert_eq!(ids(&list), ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-4-5", "claude-opus-6"]);
    assert_eq!(list[0].efforts.as_deref(), Some(&["low".to_owned(), "medium".into(), "high".into(), "persistent".into()][..]));
    assert_eq!(list[0].default_effort.as_deref(), Some("medium"));
    assert_eq!(list[1].efforts, None, "a model whose catalog states no levels keeps them unknown");
    assert_eq!(list[2].efforts, Some(vec![]), "thinking.type none states it takes no effort");
    assert_eq!(list[2].default_effort, None);
    assert_eq!(list[3].efforts.as_deref(), Some(&["low".to_owned(), "extreme".into()][..]));
    assert_eq!(list[3].default_effort, None);
}

#[test]
fn agy_skips_the_progress_line_and_reads_id_and_display() {
    let text = "Fetching available models...\ngemini-pro-orchestrator\tGemini Pro Orchestrator\ngemini-flash\tGemini Flash\n\n";
    let list = parse_agy(text).unwrap();
    assert_eq!(ids(&list), ["gemini-pro-orchestrator", "gemini-flash"]);
    assert_eq!(list[0].display.as_deref(), Some("Gemini Pro Orchestrator"));
    assert_eq!(list[0].efforts, None);
}

#[test]
fn gentle_shell_reads_the_table_and_ignores_other_lines() {
    let text = "gentle-shell: Engram memory disabled (no server)\n\
                provider        model    context  max-out  thinking  images\n\
                anthropic       claude-opus-5-5  200000  64000  yes  yes\n\
                antigravity     gemini-4-carbon  1000000  64000  no  yes\n";
    let list = parse_gentle_shell(text).unwrap();
    assert_eq!(ids(&list), ["anthropic/claude-opus-5-5", "antigravity/gemini-4-carbon"]);
    assert_eq!(list[0].efforts, None);
    assert_eq!(list[1].efforts.as_deref(), Some(&["off".to_owned()][..]));
}

#[test]
fn opencode_reads_provider_slash_model_lines() {
    let list = parse_opencode("github-copilot/claude-opus-5.5\nopenai/gpt-5.6\nnoslash\n").unwrap();
    assert_eq!(ids(&list), ["github-copilot/claude-opus-5.5", "openai/gpt-5.6"]);
}

#[test]
fn unrecognized_input_is_not_a_catalog() {
    for text in ["garbage", "{}", "[]"] {
        assert!(parse_codex(text).is_none(), "codex {text:?}");
        assert!(parse_claude(text).is_none(), "claude {text:?}");
        assert!(parse_agy(text).is_none(), "agy {text:?}");
        assert!(parse_gentle_shell(text).is_none(), "gentle-shell {text:?}");
        assert!(parse_opencode(text).is_none(), "opencode {text:?}");
    }
}

#[test]
fn a_valid_empty_catalog_is_not_an_unrecognized_format() {
    assert_eq!(parse_codex(r#"{"models":[]}"#), Some(vec![]));
    assert_eq!(parse_claude(r#"{"catalog":{"config":{"models":[]}}}"#), Some(vec![]));
    assert_eq!(parse_codex(r#"{"models":[{"slug":"x","visibility":"hide"}]}"#), Some(vec![]));
    assert!(parse_codex(r#"{"models":[{"new_key":"x"}]}"#).is_none());
    assert_eq!(parse_opencode(""), Some(vec![]));
    assert!(parse_opencode("unexpected output").is_none());
}

#[test]
fn unchanged_success_and_failure_update_different_dates_on_disk() {
    let dir = Scratch::new();
    let script: Script = Arc::new(Mutex::new(vec![Some(one("fresh")), Some(one("fresh")), None, Some(vec![])]));
    let cat = Catalogs::simulated(scripted(script, Arc::new(AtomicUsize::new(0)), Duration::ZERO), Some(dir.0.clone()));
    let saved = || -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(dir.0.join(filename(Source::Codex))).unwrap()).unwrap()
    };
    let now = Instant::now();
    cat.current(Source::Codex, now);
    let first = saved();
    assert!(first["last_change"].is_number());
    std::thread::sleep(Duration::from_millis(25));
    cat.current(Source::Codex, now + FILE_TTL);
    let second = saved();
    assert_eq!(first["last_change"], second["last_change"]);
    assert!(second["last_success"].as_u64() > first["last_success"].as_u64());
    std::thread::sleep(Duration::from_millis(25));
    assert_eq!(ids(&cat.current(Source::Codex, now + FILE_TTL * 2).unwrap()), ["fresh"]);
    let stale = saved();
    assert_eq!(stale["last_success"], second["last_success"]);
    assert!(stale["last_attempt"].as_u64() > second["last_attempt"].as_u64());
    assert!(cat.current(Source::Codex, now + FILE_TTL * 2 + RETRY_AFTER).unwrap().is_empty());
    assert_eq!(saved()["models"], json!([]));
    assert_ne!(saved()["last_change"], first["last_change"]);
}

// ---- cache ---------------------------------------------------------------------------------

fn request(source: Source) -> Request {
    Request { source, url: None, key: None, path: None }
}

fn filename(source: Source) -> String {
    format!("{}.json", request(source).scope())
}

type Fetch = dyn Fn(Source) -> Option<Vec<Found>> + Send + Sync;

impl Catalogs {
    fn simulated(fetch: Box<Fetch>, dir: Option<PathBuf>) -> Arc<Self> {
        Self::new(Box::new(move |req| {
            let models = fetch(req.source).ok_or(Issue::Failed)?;
            Ok(Report { models, source_updated_at: None, vision: Sights::new() })
        }), dir)
    }

    fn current(self: &Arc<Self>, source: Source, now: Instant) -> Option<Arc<[Found]>> {
        self.snapshot(request(source), now).list
    }
}

#[test]
fn switching_connections_never_reuses_a_list_or_an_in_flight_refresh() {
    let scratch = Scratch::new();
    let dir = scratch.0.clone();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release = Mutex::new(release_rx);
    let cat = Catalogs::new(Box::new(move |req| {
        if req.url.as_deref() == Some("http://127.0.0.1:8888/models") {
            entered_tx.send(()).unwrap();
            release.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            Ok(Report { models: one("server-a"), source_updated_at: Some("a-date".into()), vision: Sights::new() })
        } else if req.key.as_deref() == Some("synthetic-key-b") {
            Ok(Report { models: one("server-b"), source_updated_at: Some("b-date".into()), vision: [("server-b".to_owned(), true), ("bad id".to_owned(), true)].into() })
        } else { Err(Issue::Unrecognized) }
    }), Some(dir.clone()));
    let req = |which: &str, key: &str| Request {
        source: Source::Api("mock"), url: Some(format!("http://127.0.0.1:{which}/models")),
        key: Some(key.into()), path: None,
    };
    let now = Instant::now();
    assert!(cat.snapshot(req("8888", "synthetic-key-a"), now).list.is_none());
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(cat.snapshot(req("8889", "synthetic-key-b"), now).list.is_none());
    let done = |catalogs: &Arc<Catalogs>, which: &str, key: &str, time| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let snapshot = catalogs.snapshot(req(which, key), time);
            if !snapshot.refreshing { break snapshot; }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(ids(done(&cat, "8889", "synthetic-key-b", now).list.as_ref().unwrap()), ["server-b"]);
    release_tx.send(()).unwrap();
    assert_eq!(ids(done(&cat, "8888", "synthetic-key-a", now).list.as_ref().unwrap()), ["server-a"]);
    assert_eq!(ids(done(&cat, "8889", "synthetic-key-b", now).list.as_ref().unwrap()), ["server-b"]);
    let b_path = dir.join(format!("{}.json", req("8889", "synthetic-key-b").scope()));
    let before = std::fs::read(&b_path).unwrap();
    let rejected = done(&cat, "8889", "different-synthetic-key", now);
    assert!(rejected.list.is_none());
    assert_eq!(rejected.issue, Some(Issue::Unrecognized));
    assert_eq!(std::fs::read(&b_path).unwrap(), before, "rejecting a different identity cannot alter the previous catalog");
    for file in std::fs::read_dir(&dir).unwrap() {
        let file = file.unwrap();
        assert!(!file.file_name().to_string_lossy().contains("synthetic-key"));
        let bytes = std::fs::read(file.path()).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("synthetic-key") && !text.contains("127.0.0.1"));
    }
    let restored = Catalogs::new(Box::new(|_| Err(Issue::Failed)), Some(dir.clone()));
    assert!(done(&restored, "8890", "synthetic-key-b", now).list.is_none());
    let stale = done(&restored, "8889", "synthetic-key-b", now);
    assert_eq!(ids(stale.list.as_ref().unwrap()), ["server-b"]);
    assert_eq!(stale.issue, Some(Issue::Failed));
    assert_eq!(stale.dates.source_updated_at.as_deref(), Some("b-date"));
    assert_eq!(stale.vision.iter().collect::<Vec<_>>(), [(&"server-b".to_owned(), &true)], "the saved copy keeps what each safe id takes");
    let empty = Catalogs::new(Box::new(|_| Ok(Report { models: vec![], source_updated_at: None, vision: Sights::new() })), Some(dir));
    let empty_snapshot = done(&empty, "8889", "synthetic-key-b", now);
    assert!(empty_snapshot.list.unwrap().is_empty());
    assert_eq!(empty_snapshot.issue, None);
    assert_eq!(empty_snapshot.vision.get("server-b"), Some(&true), "an answer that says nothing of images unsays nothing");
}

#[test]
fn source_dates_are_independent_of_read_time_and_format_failures() {
    let doc = json!({"fetched_at":"2026-12-10T00:00:00Z"});
    assert_eq!(source_date(&doc).as_deref(), Some("2026-12-10T00:00:00Z"));
    let cat = Catalogs::new(Box::new(|_| Err(Issue::Unrecognized)), None);
    assert_eq!(cat.snapshot(request(Source::Codex), Instant::now()).issue, Some(Issue::Unrecognized));
}

type Script = Arc<Mutex<Vec<Option<Vec<Found>>>>>;

/// A fetch that counts its calls and answers from `script` (the last answer repeats).
fn scripted(script: Script, calls: Arc<AtomicUsize>, delay: Duration) -> Box<Fetch> {
    Box::new(move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(delay);
        let mut s = script.lock().unwrap();
        if s.len() > 1 { s.remove(0) } else { s[0].clone() }
    })
}

fn settled(cat: &Arc<Catalogs>, watch: &mut Watch, source: Source, now: Instant) -> Arc<[Found]> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let seen = cat.observe(watch, source, now, || panic!("a poll must not rebuild the request"));
        if !seen.refreshing { return seen.list.unwrap(); }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn opening_an_engine_picker_notices_a_local_cli_catalog_replaced_before_ttl() {
    let dir = Scratch::new();
    std::fs::create_dir_all(&dir.0).unwrap();
    for (source, filename, id) in [
        (Source::Codex, "models_cache.json", "gpt-6.3-astra"),
        (Source::Claude, "models-cc.json", "claude-future"),
    ] {
        let file = dir.0.join(filename);
        let catalog = |model: &str| match source {
            Source::Codex => json!({"models": [{"slug": model, "visibility": "list"}]}),
            _ => json!({"catalog": {"config": {"models": [{"id": model}]}}}),
        };
        let req = || Request {
            path: Some(if source == Source::Codex { file.clone() } else { dir.0.clone() }),
            ..request(source)
        };
        let cat = Catalogs::new(Box::new(fetch_real), None);
        let now = Instant::now();
        std::fs::write(&file, catalog("earlier").to_string()).unwrap();
        assert_eq!(ids(&cat.snapshot(req(), now).list.unwrap()), ["earlier"]);
        std::fs::write(&file, catalog(id).to_string()).unwrap();
        let mut watch = Watch::default();
        let first = cat.observe(&mut watch, source, now, req);
        assert!(first.refreshing, "the picker reused the old {source:?} list without checking the CLI file");
        assert_eq!(ids(&first.list.unwrap()), ["earlier"]);
        assert_eq!(ids(&settled(&cat, &mut watch, source, now)), [id]);
        assert_eq!(ids(&cat.snapshot(req(), now).list.unwrap()), [id]);
    }
}

#[test]
fn engine_picker_observes_the_shared_connection_until_its_refresh_is_due() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script = Arc::new(Mutex::new(vec![Some(one("before")), Some(one("after"))]));
    let cat = Catalogs::simulated(scripted(script, calls.clone(), Duration::ZERO), None);
    let mut watch = Watch::default();
    let source = Source::Api("deepseek");
    let now = Instant::now();
    let read = || request(source);
    assert!(cat.observe(&mut watch, source, now, read).refreshing);
    assert_eq!(ids(&settled(&cat, &mut watch, source, now)), ["before"]);
    assert!(!cat.observe(&mut Watch::default(), source, now, read).refreshing, "opening must respect the API interval");
    assert_eq!(ids(&settled(&cat, &mut watch, source, now + API_TTL / 2)), ["before"]);
    let later = now + API_TTL;
    let pending = cat.observe(&mut watch, source, later, read);
    assert!(pending.refreshing);
    assert_eq!(ids(&pending.list.unwrap()), ["before"]);
    assert_eq!(ids(&settled(&cat, &mut watch, source, later)), ["after"]);
    assert_eq!(ids(&cat.current(source, later).unwrap()), ["after"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_file_source_is_read_once_per_ttl() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("a"))]));
    let cat = Catalogs::simulated(scripted(script, calls.clone(), Duration::ZERO), None);
    let now = Instant::now();
    assert_eq!(ids(&cat.current(Source::Codex, now).unwrap()), ["a"]);
    cat.current(Source::Codex, now);
    cat.current(Source::Codex, now + FILE_TTL - Duration::from_secs(1));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    cat.current(Source::Codex, now + FILE_TTL);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_failed_read_keeps_the_last_list_and_waits_before_retrying() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("a")), None]));
    let cat = Catalogs::simulated(scripted(script, calls.clone(), Duration::ZERO), None);
    let now = Instant::now();
    cat.current(Source::Codex, now);
    let t1 = now + FILE_TTL;
    assert_eq!(ids(&cat.current(Source::Codex, t1).unwrap()), ["a"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // Failed: the plain TTL no longer triggers a read.
    assert_eq!(ids(&cat.current(Source::Codex, t1 + FILE_TTL * 2).unwrap()), ["a"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(ids(&cat.current(Source::Codex, t1 + RETRY_AFTER - Duration::from_secs(1)).unwrap()), ["a"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(ids(&cat.current(Source::Codex, t1 + RETRY_AFTER).unwrap()), ["a"]);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[test]
fn a_new_instance_falls_back_to_the_saved_copy() {
    let dir = Scratch::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let ok: Script = Arc::new(Mutex::new(vec![Some(one("saved-model"))]));
    let first = Catalogs::simulated(scripted(ok, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    first.current(Source::Codex, Instant::now());
    let bad: Script = Arc::new(Mutex::new(vec![None]));
    let second = Catalogs::simulated(scripted(bad, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    assert_eq!(ids(&second.current(Source::Codex, Instant::now()).unwrap()), ["saved-model"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn nothing_known_and_a_failing_source_is_no_list() {
    let dir = Scratch::new();
    let script: Script = Arc::new(Mutex::new(vec![None]));
    let cat = Catalogs::simulated(scripted(script, Arc::new(AtomicUsize::new(0)), Duration::ZERO), Some(dir.0.clone()));
    assert!(cat.current(Source::Codex, Instant::now()).is_none());
}

#[test]
fn a_command_source_never_waits_and_refreshes_once_in_the_background() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("agy-model"))]));
    let cat = Catalogs::simulated(scripted(script, calls.clone(), Duration::from_millis(1500)), None);
    let now = Instant::now();
    let started = Instant::now();
    assert!(cat.current(Source::Agy, now).is_none());
    // Far below the command's 1.5 s, with room for a busy machine.
    assert!(started.elapsed() < Duration::from_millis(1000), "current waited for the command");
    let later = now + Duration::from_secs(1);
    let hammer: Vec<_> = (0..4)
        .map(|_| {
            let cat = Arc::clone(&cat);
            std::thread::spawn(move || {
                for _ in 0..20 {
                    cat.current(Source::Agy, later);
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(5);
    let list = loop {
        if let Some(list) = cat.current(Source::Agy, later) {
            break list;
        }
        assert!(Instant::now() < deadline, "the background refresh never filled the list");
        std::thread::sleep(Duration::from_millis(20));
    };
    for h in hammer {
        h.join().unwrap();
    }
    assert_eq!(ids(&list), ["agy-model"]);
    cat.current(Source::Agy, later + COMMAND_TTL - Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn an_equal_refetch_keeps_the_same_list() {
    let script: Script = Arc::new(Mutex::new(vec![Some(one("a")), Some(one("a")), Some(one("b"))]));
    let cat = Catalogs::simulated(scripted(script, Arc::new(AtomicUsize::new(0)), Duration::ZERO), None);
    let now = Instant::now();
    let first = cat.current(Source::Codex, now).unwrap();
    let second = cat.current(Source::Codex, now + FILE_TTL).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let third = cat.current(Source::Codex, now + FILE_TTL * 2).unwrap();
    assert!(!Arc::ptr_eq(&first, &third));
    assert_eq!(ids(&third), ["b"]);
}

// ---- names, injection ------------------------------------------------------------------------

#[test]
fn interning_returns_the_same_text_and_list_once() {
    let a = intern("discovery-test-model");
    let b = intern(&String::from("discovery-test-model"));
    assert!(std::ptr::eq(a, b));
    let l1 = intern_list(&["x-1", "x-2"]);
    let l2 = intern_list(&["x-1", "x-2"]);
    assert!(std::ptr::eq(l1, l2));
    assert_eq!(l1, ["x-1", "x-2"]);
    assert!(!std::ptr::eq(l1, intern_list(&["x-1"])));
}

#[test]
fn display_names_come_from_the_id() {
    assert_eq!(display_from_id("claude-opus-5-6"), "Claude Opus 5.6");
    assert_eq!(display_from_id("claude-haiku-4-5-20251001"), "Claude Haiku 4.5");
    assert_eq!(display_from_id("gpt-7-nova"), "Gpt 7 Nova");
}

#[test]
fn injection_lasts_as_long_as_its_guard() {
    assert!(current(Source::Codex).is_none());
    {
        let _guard = inject(Source::Codex, one("injected"));
        assert_eq!(ids(&current(Source::Codex).unwrap()), ["injected"]);
        assert!(current(Source::Claude).is_none());
    }
    assert!(current(Source::Codex).is_none());
}

#[test]
fn a_tampered_saved_copy_keeps_only_launchable_efforts_and_safe_ids() {
    let dir = Scratch::new();
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join(filename(Source::Codex)), json!({"saved_at": 0, "models": [
        {"id": "gpt-x", "display": "x".repeat(500), "efforts": ["low", "persistent", "high\" x", "low", "../x"], "default_effort": "persistent"},
        {"id": "gpt-y", "display": null, "efforts": ["low"], "default_effort": "evil"},
        {"id": "-bad", "display": null, "efforts": null, "default_effort": null}
    ]}).to_string()).unwrap();
    let cat = Catalogs::simulated(scripted(Arc::new(Mutex::new(vec![None])), Arc::new(AtomicUsize::new(0)), Duration::ZERO), Some(dir.0.clone()));
    let list = cat.current(Source::Codex, Instant::now()).unwrap();
    assert_eq!(ids(&list), ["gpt-x", "gpt-y"]);
    assert_eq!(list[0].efforts.as_deref(), Some(&["low".to_owned(), "persistent".into()][..]));
    assert_eq!(list[0].default_effort.as_deref(), Some("persistent"));
    assert_eq!(list[0].display, None, "an oversized display is dropped as when it is first read");
    assert_eq!(list[1].default_effort, None, "a default outside the levels is dropped");
}

#[test]
fn a_panicking_command_fetch_does_not_block_later_refreshes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let cat = Catalogs::simulated(Box::new(move |_| {
        if c.fetch_add(1, Ordering::SeqCst) == 0 { panic!("a source that panics") }
        Some(one("ok"))
    }), None);
    let now = Instant::now();
    cat.current(Source::Agy, now);
    let deadline = Instant::now() + Duration::from_secs(10);
    while calls.load(Ordering::SeqCst) == 0 { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(10)); }
    // Let the panicking thread unwind before asking again.
    std::thread::sleep(Duration::from_millis(300));
    cat.current(Source::Agy, now + RETRY_AFTER);
    let deadline = Instant::now() + Duration::from_secs(10);
    while calls.load(Ordering::SeqCst) < 2 { assert!(Instant::now() < deadline, "refreshing stayed set after the panic"); std::thread::sleep(Duration::from_millis(10)); }
}

// ---- api sources ---------------------------------------------------------------------------

#[test]
fn an_api_source_never_waits_and_keeps_the_last_list_when_a_later_fetch_fails() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("api-model")), None]));
    let cat = Catalogs::simulated(scripted(script, calls.clone(), Duration::ZERO), None);
    let now = Instant::now();
    let started = Instant::now();
    assert!(cat.current(Source::Api("openrouter"), now).is_none(), "the first ask never waits for the network");
    assert!(started.elapsed() < Duration::from_secs(1), "current waited for the request");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(list) = cat.current(Source::Api("openrouter"), now) {
            assert_eq!(ids(&list), ["api-model"]);
            break;
        }
        assert!(Instant::now() < deadline, "the background refresh never filled the list");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Past the TTL the failing fetch keeps the last list and waits RETRY_AFTER before trying again.
    let later = now + API_TTL;
    assert_eq!(ids(&cat.current(Source::Api("openrouter"), later).unwrap()), ["api-model"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < 2 { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(20)); }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(ids(&cat.current(Source::Api("openrouter"), later + RETRY_AFTER - Duration::from_secs(1)).unwrap()), ["api-model"]);
}

#[test]
fn an_api_source_falls_back_to_its_saved_copy() {
    let dir = Scratch::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let ok: Script = Arc::new(Mutex::new(vec![Some(one("saved-api-model"))]));
    let first = Catalogs::simulated(scripted(ok, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    first.current(Source::Api("groq"), Instant::now());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.0.join(filename(Source::Api("groq"))).exists() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(20)); }
    let bad: Script = Arc::new(Mutex::new(vec![None]));
    let second = Catalogs::simulated(scripted(bad, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    assert_eq!(ids(&second.current(Source::Api("groq"), Instant::now()).unwrap()), ["saved-api-model"]);
}

#[test]
fn api_sources_get_distinct_copy_files_that_never_hold_a_key() {
    let dir = Scratch::new();
    let fetch: Box<Fetch> = Box::new(|source| match source {
        Source::Api("openrouter") => Some(one("nous-hermes-405b")),
        Source::Api("groq") => Some(one("llama-3.3-70b-versatile")),
        _ => None,
    });
    let cat = Catalogs::simulated(fetch, Some(dir.0.clone()));
    let now = Instant::now();
    cat.current(Source::Api("openrouter"), now);
    cat.current(Source::Api("groq"), now);
    let deadline = Instant::now() + Duration::from_secs(5);
    for file in [filename(Source::Api("openrouter")), filename(Source::Api("groq"))] {
        while !dir.0.join(&file).exists() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(20)); }
    }
    let openrouter = std::fs::read_to_string(dir.0.join(filename(Source::Api("openrouter")))).unwrap();
    let groq = std::fs::read_to_string(dir.0.join(filename(Source::Api("groq")))).unwrap();
    assert!(openrouter.contains("nous-hermes-405b") && !openrouter.contains("llama-3.3-70b-versatile"));
    assert!(groq.contains("llama-3.3-70b-versatile") && !groq.contains("nous-hermes-405b"));
    assert!(!openrouter.contains("sk-secret") && !groq.contains("sk-secret"), "a copy never holds a key");
}

/// Reads this machine's real catalogs (no authentication file, programs run with no window). Ignored by default: it depends
/// on what is installed. Run with `node scripts/verify.mjs full -- --lib live_catalogs_of_this_machine -- --ignored --nocapture`.
#[test]
#[ignore]
fn live_catalogs_of_this_machine() {
    for source in [Source::Codex, Source::Claude, Source::Agy, Source::GentleShell, Source::OpenCode] {
        let started = std::time::Instant::now();
        let list = super::fetch_real(Request::new(source)).ok().map(|report| report.models);
        let ids: Vec<&str> = list.iter().flatten().map(|f| f.id.as_str()).collect();
        println!("{source:?}: {} models in {:?}: {}", ids.len(), started.elapsed(), ids.iter().take(40).copied().collect::<Vec<_>>().join(", "));
    }
}
