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
fn codex_lists_visible_models_with_their_efforts() {
    let text = json!({"models": [
        {"slug": "gpt-5.6", "display_name": "GPT-5.6", "visibility": "list", "default_reasoning_level": "medium",
         "supported_reasoning_levels": [{"effort": "low"}, {"effort": "medium"}, {"effort": "high"}, {"effort": "extreme"}]},
        {"slug": "gpt-5.6-sol", "display_name": "Sol", "visibility": "hide"},
        {"slug": "-rm", "visibility": "list"},
        {"slug": "a b", "visibility": "list"},
        {"slug": "gpt-6", "visibility": "list", "default_reasoning_level": "ultra",
         "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}]},
        {"slug": "gpt-plain"}
    ]}).to_string();
    let list = parse_codex(&text).unwrap();
    assert_eq!(ids(&list), ["gpt-5.6", "gpt-6", "gpt-plain"]);
    assert_eq!(list[0].display.as_deref(), Some("GPT-5.6"));
    assert_eq!(list[0].efforts.as_deref(), Some(&["low".to_owned(), "medium".into(), "high".into()][..]));
    assert_eq!(list[0].default_effort.as_deref(), Some("medium"));
    assert_eq!(list[1].efforts.as_deref(), Some(&["low".to_owned(), "high".into()][..]));
    assert_eq!(list[1].default_effort, None);
    assert_eq!(list[2].efforts, None);
}

#[test]
fn claude_lists_the_selector_models_in_order() {
    let text = r#"{"version":2,"catalog":{"surface":"cc","config":{"id":"cc","models":[
        {"id":"claude-opus-5-5","section":"main"},{"id":"claude-sonnet-5-5","section":"main"},{"id":"bad id"},{"id":"claude-haiku-5-5"}]}}}"#;
    assert_eq!(ids(&parse_claude(text).unwrap()), ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]);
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
fn garbage_and_empty_input_is_no_catalog() {
    for text in ["", "garbage", "{}", "[]", "\n\n"] {
        assert!(parse_codex(text).is_none(), "codex {text:?}");
        assert!(parse_claude(text).is_none(), "claude {text:?}");
        assert!(parse_agy(text).is_none(), "agy {text:?}");
        assert!(parse_gentle_shell(text).is_none(), "gentle-shell {text:?}");
        assert!(parse_opencode(text).is_none(), "opencode {text:?}");
    }
    assert!(parse_codex(r#"{"models":[{"slug":"x","visibility":"hide"}]}"#).is_none());
}

// ---- cache ---------------------------------------------------------------------------------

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

#[test]
fn a_file_source_is_read_once_per_ttl() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("a"))]));
    let cat = Catalogs::new(scripted(script, calls.clone(), Duration::ZERO), None);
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
    let cat = Catalogs::new(scripted(script, calls.clone(), Duration::ZERO), None);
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
    let first = Catalogs::new(scripted(ok, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    first.current(Source::Codex, Instant::now());
    let bad: Script = Arc::new(Mutex::new(vec![None]));
    let second = Catalogs::new(scripted(bad, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    assert_eq!(ids(&second.current(Source::Codex, Instant::now()).unwrap()), ["saved-model"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn nothing_known_and_a_failing_source_is_no_list() {
    let dir = Scratch::new();
    let script: Script = Arc::new(Mutex::new(vec![None]));
    let cat = Catalogs::new(scripted(script, Arc::new(AtomicUsize::new(0)), Duration::ZERO), Some(dir.0.clone()));
    assert!(cat.current(Source::Codex, Instant::now()).is_none());
}

#[test]
fn a_command_source_never_waits_and_refreshes_once_in_the_background() {
    let calls = Arc::new(AtomicUsize::new(0));
    let script: Script = Arc::new(Mutex::new(vec![Some(one("agy-model"))]));
    let cat = Catalogs::new(scripted(script, calls.clone(), Duration::from_millis(1500)), None);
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
    let cat = Catalogs::new(scripted(script, Arc::new(AtomicUsize::new(0)), Duration::ZERO), None);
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
    std::fs::write(dir.0.join("codex.json"), json!({"saved_at": 0, "models": [
        {"id": "gpt-x", "display": "x".repeat(500), "efforts": ["low", "high\" x", "high", "low"], "default_effort": "evil"},
        {"id": "-bad", "display": null, "efforts": null, "default_effort": null}
    ]}).to_string()).unwrap();
    let cat = Catalogs::new(scripted(Arc::new(Mutex::new(vec![None])), Arc::new(AtomicUsize::new(0)), Duration::ZERO), Some(dir.0.clone()));
    let list = cat.current(Source::Codex, Instant::now()).unwrap();
    assert_eq!(ids(&list), ["gpt-x"]);
    assert_eq!(list[0].efforts.as_deref(), Some(&["low".to_owned(), "high".to_owned()][..]));
    assert_eq!(list[0].default_effort, None);
    assert_eq!(list[0].display, None, "an oversized display is dropped as when it is first read");
}

#[test]
fn a_panicking_command_fetch_does_not_block_later_refreshes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let cat = Catalogs::new(Box::new(move |_| {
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
    let cat = Catalogs::new(scripted(script, calls.clone(), Duration::ZERO), None);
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
    let first = Catalogs::new(scripted(ok, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
    first.current(Source::Api("groq"), Instant::now());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.0.join("api-groq.json").exists() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(20)); }
    let bad: Script = Arc::new(Mutex::new(vec![None]));
    let second = Catalogs::new(scripted(bad, calls.clone(), Duration::ZERO), Some(dir.0.clone()));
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
    let cat = Catalogs::new(fetch, Some(dir.0.clone()));
    let now = Instant::now();
    cat.current(Source::Api("openrouter"), now);
    cat.current(Source::Api("groq"), now);
    let deadline = Instant::now() + Duration::from_secs(5);
    for file in ["api-openrouter.json", "api-groq.json"] {
        while !dir.0.join(file).exists() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(20)); }
    }
    let openrouter = std::fs::read_to_string(dir.0.join("api-openrouter.json")).unwrap();
    let groq = std::fs::read_to_string(dir.0.join("api-groq.json")).unwrap();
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
        let list = super::fetch_real(source);
        let ids: Vec<&str> = list.iter().flatten().map(|f| f.id.as_str()).collect();
        println!("{source:?}: {} models in {:?}: {}", ids.len(), started.elapsed(), ids.iter().take(40).copied().collect::<Vec<_>>().join(", "));
    }
}
