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
    assert_eq!(approved, "Hecho: ya puedo leer ese worktree. Sigo con lo que me pediste.\n\nEstado local consultado.", "the question is answered; Git's own output is not the answer");
    let prompt = r.prompts().last().unwrap().clone();
    assert!(prompt.contains("## outside-feature") && prompt.contains("Check the requested folder") && prompt.contains("still not answered"), "the model goes on with the request from what was read: {prompt}");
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
fn when_the_model_cannot_go_on_the_user_gets_what_was_read() {
    let fixture = LinkedFixture::new();
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    r.memory.aether_add_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    chat_call(&r, "git_status", serde_json::json!({"folder":fixture.linked}));
    set_final_reply(&r, "");
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho: ya puedo leer ese worktree.") && approved.contains("## outside-feature"), "{approved}");
}

#[test]
fn the_worktree_of_a_mission_aether_launched_is_read_without_asking_also_after_a_restart() {
    // 2026-12-25: «como es que va el agente de claude?» asked for a permission and ended on git's own output.
    let fixture = LinkedFixture::new();
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    r.memory.aether_add_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let brief = |id: &str, worktree: &std::path::Path, branch: &str| crate::persistence::MissionBrief { id: id.into(), created_ms: 1, slug: "revision".into(), branch: branch.into(),
        worktree: worktree.to_string_lossy().into_owned(), objective: "revisa los chats".into(), why: None };
    // Nothing of this run knows the mission: only what was saved of it. One in a folder without Git gives nothing.
    r.memory.mission_brief_save(&brief("abc123", &fixture.linked, "outside-feature")).unwrap();
    r.memory.mission_brief_save(&brief("abc124", &fixture.unrelated.repo, "main")).unwrap();
    let ask = |folder: &std::path::Path| {
        let call = serde_json::json!({"say":"", "calls":[{"tool":"git_status","args":{"folder":folder}}]}).to_string();
        r.seq.replies.lock().unwrap().clear();
        r.seq.replies.lock().unwrap().extend([call, r#"{"say":"El agente de Claude sigue trabajando."}"#.to_owned()]);
        r.aether.say("como es que va el agente de claude?").unwrap().reply
    };
    let reply = ask(&fixture.linked);
    assert!(reply.starts_with("El agente de Claude sigue trabajando.") && !reply.contains("## outside-feature"), "{reply}");
    assert!(r.prompts().last().unwrap().contains("## outside-feature"), "the model answers from what git says");
    assert!(r.events().iter().all(|e| !matches!(e, AetherEvent::Confirm { .. })), "nothing to ask: the user confirmed that mission");
    // A repository no root covers stays closed, whatever the saved missions say.
    ask(&fixture.unrelated.repo);
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "git_status")));
}

#[test]
fn a_worktree_the_user_names_is_read_for_that_question_without_a_grant() {
    let fixture = LinkedFixture::new();
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    r.memory.aether_add_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let ask = |words: &str| {
        let call = serde_json::json!({"say":"", "calls":[{"tool":"git_status","args":{"folder":fixture.linked}}]}).to_string();
        r.seq.replies.lock().unwrap().clear();
        r.seq.replies.lock().unwrap().extend([call, r#"{"say":"Leído."}"#.to_owned()]);
        r.aether.say(words).unwrap().reply
    };
    let named = ask(&format!("cómo va {}?", fixture.linked.to_string_lossy()));
    assert!(named.starts_with("Leído."), "no question for the folder the user named: {named}");
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()), None, "nothing is stored");
    assert!(r.events().iter().all(|e| !matches!(e, AetherEvent::Confirm { .. })));
    // The same folder in a repository no root covers is refused, named or not.
    r.memory.aether_remove_root(&fixture.owner.to_string_lossy(), crate::collector::now_ms()).unwrap();
    ask(&format!("cómo va {}?", fixture.linked.to_string_lossy()));
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "git_status")));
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

    r.aether.restrict_fixture(true);
    chat_call(&r, "git_status", serde_json::json!({"folder":fixture.linked}));
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.memory.aether_worktree_read_owner(&fixture.linked.to_string_lossy()), None);
}
