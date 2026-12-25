use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::AetherEvent;
use std::path::PathBuf;

struct LinkedFixture {
    _repo: TempRepo,
    owner: PathBuf,
    linked: PathBuf,
    unrelated: TempRepo,
}

impl LinkedFixture {
    fn new() -> Self {
        let repo = temp_repo();
        let owner = repo.repo.clone();
        let linked = repo.root.join("linked-worktree");
        git(&owner, &["worktree", "add", "-q", "-b", "outside-feature", &linked.to_string_lossy()]);
        let linked = crate::aether::workspace::real_path(&linked).unwrap();
        let unrelated = temp_repo();
        Self { _repo: repo, owner, linked, unrelated }
    }
}

fn chat_call(r: &Rig, tool: &str, args: serde_json::Value) -> String {
    let response = serde_json::json!({"say":"Checking the requested local Git operation.", "calls":[{"tool":tool,"args":args}]}).to_string();
    r.seq.replies.lock().unwrap().clear();
    r.seq.replies.lock().unwrap().push_back(response);
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"I received the local Git result."}"#.to_owned());
    r.aether.say("Check the requested folder").unwrap().reply
}

fn set_final_reply(r: &Rig, text: &str) {
    r.seq.replies.lock().unwrap().clear();
    r.seq.replies.lock().unwrap().push_back(serde_json::json!({"say":text}).to_string());
}

#[test]
fn roots_permission_requires_one_typed_chat_approval_and_reuses_only_local_read_access() {
    let fixture = LinkedFixture::new();
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    r.memory.aether_add_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let initial_roots = r.aether.roots();
    assert!(initial_roots.iter().any(|root| PathBuf::from(root) == fixture.owner));
    let first = chat_call(&r, "git_status", serde_json::json!({"folder":fixture.linked}));
    assert!(first.contains("Para esto necesito tu OK"), "a typed question is shown before reading: {first}");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()), None, "asking did not persist a grant");
    assert!(r.aether.say_with("sí", true).unwrap().reply.contains("teclado"));
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()), None, "voice is not consent");

    set_final_reply(&r, "Estado local consultado.");
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho. ") && approved.contains("## outside-feature"), "approval completes with actual Git information: {approved}");
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()).as_deref(), Some(fixture.owner.to_string_lossy().as_ref()));
    assert_eq!(r.aether.roots(), initial_roots, "approval adds no working root");

    let again = chat_call(&r, "git_status", serde_json::json!({"folder":fixture.linked}));
    assert!(again.contains("I received the local Git result."), "the second read reuses the durable grant without a new question: {again}");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert_eq!(r.aether.roots(), initial_roots, "read reuse still does not widen roots");
    assert!(r.prompts().iter().any(|prompt| prompt.contains("## outside-feature")), "the second local status is delivered as a tool result: {:?}", r.prompts());

    let log = chat_call(&r, "git", serde_json::json!({"folder":fixture.linked,"args":["log","--oneline","-n","1"]}));
    assert!(log.contains("I received the local Git result."), "the already-granted path accepts a narrow local git log read: {log}");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert!(r.prompts().iter().any(|prompt| prompt.contains("init")), "git log output reaches the assistant: {:?}", r.prompts());

    let writer = chat_call(&r, "git", serde_json::json!({"folder":fixture.linked,"args":["checkout","-b","must-not-run"]}));
    assert!(writer.contains("I received the local Git result."), "write-like Git args are refused in the tool result: {writer}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Tool { tool, ok: false, .. } if tool == "git")), "write-like Git args are refused");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1, "write args are refused, not confirmed");
    assert!(git(&fixture.owner, &["branch", "--list", "must-not-run"]).is_empty());

    let before = r.events().len();
    let fetch = chat_call(&r, "git", serde_json::json!({"folder":fixture.linked,"args":["fetch"]}));
    assert!(fetch.contains("I received the local Git result."), "the non-allowlisted fetch is refused in the tool result: {fetch}");
    assert!(r.events()[before..].iter().any(|event| matches!(event, AetherEvent::Tool { tool, ok: false, .. } if tool == "git")), "fetch is refused");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);

    let launcher = chat_call(&r, "run_command", serde_json::json!({"folder":fixture.linked,"command":"cargo test"}));
    assert!(launcher.contains("No se ejecutó: run_command"), "the read grant never enables command execution: {launcher}");
    assert!(r.host.log.lock().unwrap().is_empty(), "no process was launched from the read grant");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1, "a read grant cannot approve a command launch");
    assert_eq!(r.aether.roots(), initial_roots, "launch attempt did not add a root");
}

#[test]
fn denied_or_unrelated_worktree_never_gets_a_durable_read_grant() {
    let fixture = LinkedFixture::new();
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    r.memory.aether_add_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let denied_worktree = fixture._repo.root.join("linked-denied");
    git(&fixture.owner, &["worktree", "add", "-q", "-b", "denied-feature", &denied_worktree.to_string_lossy()]);
    let denied_worktree = crate::aether::workspace::real_path(&denied_worktree).unwrap();
    let question = chat_call(&r, "git_status", serde_json::json!({"folder":denied_worktree}));
    assert!(question.contains("Para esto necesito tu OK"), "a second folder needs its own typed question: {question}");
    set_final_reply(&r, "No.");
    let refused = r.aether.say("no").unwrap().reply;
    assert!(!refused.starts_with("Hecho. "), "denial performs no read: {refused}");
    assert_eq!(r.memory.aether_worktree_read_owner(&denied_worktree.to_string_lossy()), None);

    let unrelated = chat_call(&r, "git_status", serde_json::json!({"folder":fixture.unrelated.repo}));
    assert!(unrelated.contains("I received the local Git result."), "the chat finishes without asking to grant an unrelated repository: {unrelated}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Tool { tool, ok: false, .. } if tool == "git_status")), "unrelated folder status is refused");
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.unrelated.repo.to_string_lossy()), None);

    r.aether.set_plan_mode(true);
    chat_call(&r, "git_status", serde_json::json!({"folder":fixture.linked}));
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()), None);
}
