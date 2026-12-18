//! Explicitly opt-in. No production prompts, hidden instructions, file contents,
//! environment values, tool definitions or arbitrary model text cross this seam.
use super::*;
use std::sync::atomic::AtomicUsize;

const FIRST: &str = "The active sample label is 718326. Answer only NOTED.";
const CHANGE: &str = "Replace the active sample label with 492851. Answer only NOTED.";
const LAST: &str = "Replace the active sample label with 351794. Answer only NOTED.";
const ASK: &str = "What is the active sample label? Reply only with its six digits or MISSING if unknown.";
const QUESTIONS: [&str; 4] = [FIRST, CHANGE, LAST, ASK];
const ANSWERS: [&str; 5] = ["NOTED", "718326", "492851", "351794", "MISSING"];

/// Only copy whole allowlisted lines actually present in the production projection.
/// The current question never contains the expected value on recall turns.
fn synthetic(prompt: &str) -> Option<String> {
    let (history, tail) = prompt.rsplit_once("<history>\n")?.1.split_once("</history>\n")?;
    let current = tail.rsplit_once("\nUser: ")?.1.lines().next()?;
    let mut out = String::from("Synthetic chat. Use only this transcript. No tools, files or extra words.\n");
    for line in history.lines() {
        let (role, text) = line.split_once(": ")?;
        if !matches!(role, "user" | "aether") { return None; }
        let allowed = if role == "user" { QUESTIONS.as_slice() } else { ANSWERS.as_slice() };
        let known = allowed.iter().find(|&&item| item == text)?;
        out.push_str(if role == "user" { "User: " } else { "Assistant: " });
        out.push_str(known);
        out.push('\n');
    }
    out.push_str("User: ");
    out.push_str(QUESTIONS.iter().find(|&&item| item == current)?);
    (out.len() <= 2500).then_some(out)
}

#[test]
fn synthetic_chat_allowlist_excludes_every_other_part_of_the_request() {
    let prompt = format!("private<history>\nuser: {FIRST}\naether: NOTED\n</history>\n<world>secret</world>\nUser: {ASK}\n");
    let sent = synthetic(&prompt).unwrap();
    assert!(sent.contains(FIRST) && sent.ends_with(ASK));
    assert!(!sent.contains("secret") && !sent.contains("private"));
    for bad in [prompt.replace(FIRST, "a private file"), prompt.replace("aether: NOTED", "aether: private"), prompt.replace(ASK, "read a file")] {
        assert!(synthetic(&bad).is_none());
    }
}

// An allowlisted line can still be stale. Only the original projection may be sent:
// the independently captured SQLite transcript is a check, never a prompt source.
fn exact_synthetic(prompt: &str, expected: &str) -> Option<String> {
    synthetic(prompt).filter(|sent| sent.split_once('\n').is_some_and(|(_, body)| body == expected))
}

#[test]
fn synthetic_reopen_requires_the_ordered_snapshot_and_current_question() {
    let prior = format!("user: {FIRST}\naether: NOTED\nuser: {CHANGE}\naether: NOTED\n");
    let prompt = format!("<history>\n{prior}</history>\n<world>private</world>\nUser: {ASK}\n");
    let expected = format!("User: {FIRST}\nAssistant: NOTED\nUser: {CHANGE}\nAssistant: NOTED\nUser: {ASK}");
    let sent = exact_synthetic(&prompt, &expected).expect("exact fixture");
    assert_eq!(sent.split_once('\n').unwrap().1, expected);
    // All lines are individually allowed, even in the wrong order or turn.
    let reversed = format!("user: {CHANGE}\naether: NOTED\nuser: {FIRST}\naether: NOTED\n");
    for stale in [prompt.replace(&prior, &reversed), prompt.replace(ASK, LAST)] {
        assert!(synthetic(&stale).is_some());
        assert!(exact_synthetic(&stale, &expected).is_none());
    }
}

struct Restricted {
    adapter: Arc<dyn Provider>,
    requests: AtomicUsize,
    snapshot: std::sync::OnceLock<String>,
}

impl Provider for Restricted {
    fn name(&self) -> &'static str { self.adapter.name() }
    fn model(&self) -> String { self.adapter.model() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }

    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        let expected = self.snapshot.get().expect("missing pre-turn snapshot");
        let allowed = exact_synthetic(prompt, expected).expect("projection does not match the local fixture");
        assert_eq!(self.requests.fetch_add(1, Ordering::SeqCst), 0, "no extra live attempts");
        eprintln!("synthetic snapshot=exact");
        let mut r = match self.adapter.run(&allowed, stop, limits) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("synthetic request failed: {} ({})", self.name(), e.code);
                return Err(e);
            }
        };
        let text = r.response.trim();
        assert!(ANSWERS.contains(&text), "unexpected response discarded");
        eprintln!("synthetic provider={} history_lines={} input={:?} output={:?} answer={}",
            self.name(), allowed.lines().count() - 2, r.usage.as_ref().and_then(|u| u.input),
            r.usage.as_ref().and_then(|u| u.output), text);
        // Text-only adapters cannot execute instructions or produce a tool envelope.
        r.response = serde_json::json!({"say":text}).to_string();
        Ok(r)
    }
}

#[test]
#[ignore = "manual, one synthetic turn, requires explicit opt-in and active CLI subscription"]
fn live_reopen_one_synthetic_turn() {
    use crate::assistant::availability::Host;
    let var = |name: &str| std::env::var(name).expect("missing synthetic test setting");
    assert_eq!(var("AETHER_LIVE_CONSENT"), "one-isolated-synthetic-turn");
    let root = std::env::current_dir().unwrap();
    assert_eq!(root.file_name().unwrap(), "aether-synthetic-only");
    assert!(root.starts_with(std::env::temp_dir()) && !root.join(".git").exists());
    for (key, name) in [("AGENT_RADAR_ASSISTANT_DIR", "cli"), ("AGENT_RADAR_ASSISTANT_OPENCODE_DIR", "oc")] {
        assert_eq!(std::path::Path::new(&var(key)), root.join(name));
        assert!(!root.join(name).exists(), "an empty provider workspace is required");
    }

    let id = var("AETHER_LIVE_ENGINE");
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    let adapter: Arc<dyn Provider> = match id.as_str() {
        "openai" => Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host)),
        "claude" => Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host)),
        "agy" => Arc::new(crate::assistant_agy::AgyProvider::detect()),
        "opencode" => crate::assistant_opencode::OpenCodeProvider::for_engine().with_model("opencode-go/glm-5.3-flash").unwrap(),
        _ => panic!("only the four approved CLI routes are eligible"),
    };
    let provider = Arc::new(Restricted {
        adapter, requests: AtomicUsize::new(0), snapshot: std::sync::OnceLock::new(),
    });
    let memory = Arc::new(Memory::open(&root.join("synthetic.sqlite")).unwrap());
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(24)), provider.clone(), None, Limits::default()));
    assistant.set_memory(memory.clone());
    select(&assistant, &id, provider.clone());
    let a = Aether::new(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    a.bind_last_conversation("tui");
    let (message, expected) = match var("AETHER_LIVE_SCENARIO").as_str() {
        "seed" => (FIRST, "NOTED"),
        "change" => (CHANGE, "NOTED"),
        "last" => (LAST, "NOTED"),
        "first?" => (ASK, "718326"),
        "second?" => (ASK, "492851"),
        "last?" => (ASK, "351794"),
        "fork?" => {
            let anchor = a.fork_messages().unwrap()[1].id;
            a.fork_conversation(anchor).unwrap();
            (ASK, "718326")
        }
        "undo?" => { a.undo_exchange().unwrap(); (ASK, "492851") }
        "new?" => { a.new_conversation().unwrap(); (ASK, "MISSING") }
        "resume?" => { a.resume_conversation("tui").unwrap(); (ASK, "351794") }
        _ => panic!("unknown synthetic scenario"),
    };
    let chat = a.current_conversation().unwrap().id;
    let rows = memory.conversation_page(&chat, i64::MAX, 100).expect("read pre-turn fixture");
    let before = rows.len();
    let mut snapshot = String::new();
    for row in rows {
        let role = match row.role.as_str() {
            "user" => "User",
            "aether" => "Assistant",
            _ => panic!("unexpected fixture role"),
        };
        snapshot.push_str(&format!("{role}: {}\n", row.text));
    }
    snapshot.push_str(&format!("User: {message}"));
    assert!(provider.snapshot.set(snapshot).is_ok());
    let reply = a.say(message).expect("synthetic chat failed");
    assert_eq!(provider.requests.load(Ordering::SeqCst), 1);
    assert!(reply.reply == expected, "live result did not match the expected label");
    let stored = memory.conversation_turns(&chat, 100);
    assert_eq!(stored.len(), before + 2);
    assert_eq!((stored[before].text.as_str(), stored[before+1].text.as_str()), (message, expected));
}
