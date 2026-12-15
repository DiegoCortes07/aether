//! Optional real cursor probe. Use the authenticated local harness for bridge
//! registration only; never send the server config, project context or tools.
use super::*;
use crate::aether::native_turn::NativeSession;
use crate::assistant_codex::{DEFAULT_MODEL, DISABLED_FEATURES, SCRUBBED_ENV};
use crate::assistant_codex_native::{Event, Stream};

const SEED: &str = "The synthetic sample label is 785316. Answer only NOTED.";
const CHANGE: &str = "Replace the active sample label with 259473. Answer only UPDATED.";
const ASK: &str = "What is the latest sample label? Reply only with six digits or MISSING if unknown.";

struct CursorProbe {
    count: AtomicUsize,
    first: Mutex<Option<String>>,
}

impl NativeRunner for CursorProbe {
    fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        panic!("local cursor binding was lost");
    }

    fn run_chat(&self, req: &NativeRequest<'_>, stop: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession)
        -> Result<NativeAnswer, AssistantError>
    {
        use crate::assistant::availability::{locate, Host};
        let _local = Mcp::open(&req.mcp_config);
        let n = self.count.fetch_add(1, Ordering::SeqCst);
        let earlier = req.prompt.rsplit_once("<history>\n").unwrap().1.split_once("</history>").unwrap().0;
        let current = req.prompt.rsplit_once("\nUser: ").unwrap().1.lines().next().unwrap();
        let (delta, message, expected) = match n {
            0 => (String::new(), SEED, "NOTED"),
            1 => (String::new(), ASK, "785316"),
            2 => (format!("user: {CHANGE}\naether: UPDATED\n"), ASK, "259473"),
            _ => panic!("no additional requests"),
        };
        assert_eq!(earlier, delta);
        assert_eq!(current, message);
        assert!(session.resume.as_deref() == self.first.lock().unwrap().as_deref(), "unexpected cursor");
        assert_eq!(session.resume.is_some(), n > 0);
        let cwd = std::env::current_dir().unwrap();
        let host = Host::from_lookup(&|k| std::env::var_os(k));
        let mut command = std::process::Command::new(locate("codex", &host).unwrap());
        command.args(["exec", "--sandbox", "read-only", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"])
            .arg(&cwd).arg("--json");
        for feature in DISABLED_FEATURES { command.args(["--disable", feature]); }
        command.args(["-c", "features.memories=false", "-c", "web_search=disabled", "-c", "project_doc_max_bytes=0"]);
        for key in SCRUBBED_ENV { command.env_remove(key); }
        // Only a UUID reported by this test's own initial response is eligible.
        if let Some(id) = &session.resume { command.args(["resume", id]); }
        command.arg("-").current_dir(&cwd);
        let text = format!("Synthetic chat. Do not use tools.\n{delta}user: {message}");
        let response = crate::opencode_process::run_with_input(command, text.as_bytes(), stop,
            Duration::from_secs(120), Limits::default().output_bytes).unwrap_or_else(|_| panic!("Codex transport failed"));
        let checked = crate::assistant_codex::parse_stream(&response.bytes, DEFAULT_MODEL)?;
        assert!(response.success && checked.response.trim() == expected, "unexpected live answer");
        let mut stream = Stream::new(1, DEFAULT_MODEL);
        for line in response.bytes.split(|c| *c == b'\n') {
            match stream.feed(line) {
                Event::Thread(id) => session.observe(&id),
                Event::Done(answer) => {
                    let id = session.observed().expect("Codex did not acknowledge a unique thread");
                    let mut first = self.first.lock().unwrap();
                    if n == 0 { *first = Some(id.clone()); }
                    assert!(first.as_ref() == Some(&id), "Codex silently changed threads");
                    assert!(answer.text.trim() == expected);
                    eprintln!("cursor turn={} resumed={} missing_lines={} matched=true", n + 1, n > 0, earlier.lines().count());
                    return Ok(answer);
                }
                Event::Fail(e) => return Err(e),
                _ => {}
            }
        }
        panic!("no terminal event")
    }
}

#[test]
#[ignore = "manual: three isolated Codex requests; keeps a synthetic native thread"]
fn live_codex_resumes_its_own_cursor_and_receives_only_missing_turns() {
    assert!(std::env::var("AETHER_LIVE_CONSENT").is_ok_and(|s| s == "three-isolated-codex-turns"));
    let root = std::env::current_dir().unwrap();
    assert!(root.starts_with(std::env::temp_dir()) && root.file_name().unwrap() == "aether-synthetic-only");
    assert!(root.read_dir().unwrap().next().is_none());
    let (r, _) = saved_chat();
    let a = &r.aether;
    let runner = Arc::new(CursorProbe { count: AtomicUsize::new(0), first: Mutex::new(None) });
    a.set_native_runner_for(Arc::new(move |id| (id == "openai").then(|| runner.clone() as Arc<dyn NativeRunner>)));
    a.assistant.set_engine("openai", false, 2).unwrap();
    assert_eq!(a.say(SEED).unwrap().reply, "NOTED");
    assert_eq!(a.say(ASK).unwrap().reply, "785316");
    a.assistant.set_opencode(Envelope::new(&[r#"{"say":"UPDATED"}"#]));
    a.assistant.set_engine("opencode", false, 3).unwrap();
    assert_eq!(a.say(CHANGE).unwrap().reply, "UPDATED");
    a.assistant.set_engine("openai", false, 4).unwrap();
    assert_eq!(a.say(ASK).unwrap().reply, "259473");
}
