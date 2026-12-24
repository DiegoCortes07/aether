//! Exercise the same chat entry point as the terminal. All work stays in disposable local projects.
use crate::aether::{
    dispatch::worktree_tests::{git, temp_repo, TempRepo},
    worktree_tools::tests::{commit_file, git_head, harness, harness_over, one_call, write_project_config, Harness, WAIT_FOR_FILE},
    AetherEvent,
};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

const ORDER: &str = "integra todo lo que hicieron TODOS los agentes en su respectivo proyecto en main";

fn project(fixture: &TempRepo, name: &str, check: Value) -> PathBuf {
    let path = fixture.root.join(name);
    std::fs::create_dir(&path).unwrap();
    git(&path, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "Test"), ("user.email", "local@example.invalid"), ("commit.gpgsign", "false")] {
        git(&path, &["config", key, value]);
    }
    write_project_config(&path, json!([{"run":check}]), json!([]));
    git(&path, &["switch", "-q", "-c", &format!("aether/{name}-abc123")]);
    commit_file(&path, "agent.txt", name);
    git(&path, &["switch", "-q", "main"]);
    git(&path, &["switch", "-q", "-c", "feature/private"]);
    commit_file(&path, "human.txt", "leave alone");
    git(&path, &["switch", "-q", "main"]);
    path
}

fn success() -> Value { json!(["git", "rev-parse", "--verify", "HEAD"]) }

fn outcome(h: &Harness) -> String {
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(text) = h.events.lock().unwrap().iter().find_map(|event| match event {
            AetherEvent::Say { text, is_final: true } if text.starts_with("Terminó la integración de agentes") => Some(text.clone()),
            _ => None,
        }) { return text; }
        assert!(Instant::now() < end, "no final integration notice: {:?}", h.memory.audit_list(4));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn cards(h: &Harness) -> usize {
    h.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count()
}

fn assert_integrated(path: &Path) {
    assert!(path.join("agent.txt").is_file());
    assert!(!path.join("human.txt").exists());
    assert_eq!(git(path, &["branch", "--show-current"]), "main");
    assert!(git(path, &["branch", "--merged", "main"]).contains("aether/"));
    assert!(git(path, &["status", "--porcelain"]).is_empty());
}

#[test]
fn one_yes_runs_the_ordered_verified_plan_while_the_chat_answers_and_keeps_the_report() {
    let f = temp_repo();
    let gate = f.root.join("continue-check");
    let first = project(&f, "alpha", json!(["node", "-e", WAIT_FOR_FILE, gate]));
    let second = project(&f, "beta", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &f.root);
    h.aether.attach();
    let card = h.aether.say(ORDER).unwrap().reply;
    assert_eq!(cards(&h), 1, "{card}");
    assert!(card.contains("aether/alpha-abc123") && card.contains("aether/beta-abc123")
        && card.contains("main") && card.contains("full"), "{card}");
    assert!(!first.join("agent.txt").exists() && !second.join("agent.txt").exists());
    let started = h.aether.say("SI").unwrap().reply;
    assert!(started.contains("en segundo plano"), "{started}");
    let status = h.aether.say("¿Cómo va la integración?").unwrap().reply;
    assert!(status.contains("alpha") && status.contains("beta") && status.contains("En curso"), "{status}");
    assert!(!second.join("agent.txt").exists(), "execution must be sequential");
    std::fs::write(&gate, "").unwrap();
    let end = outcome(&h);
    assert_eq!(cards(&h), 1, "one approval covers both projects");
    for repo in [&first, &second] { assert_integrated(repo); }
    assert!(end.contains("2/2") && end.contains("alpha") && end.contains("beta"), "{end}");
    let reopened = harness_over(&[r#"{"say":"sin informe"}"#], h.memory.clone());
    let stored = reopened.aether.say("¿Quedó todo bien con la integración?").unwrap().reply;
    assert!(stored.contains("2/2") && stored.contains("alpha") && stored.contains("beta"), "{stored}");
}

#[test]
fn refusal_does_not_change_either_main_or_consume_another_yes() {
    let f = temp_repo();
    let a = project(&f, "uno", success());
    let b = project(&f, "dos", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &f.root);
    let before = [git_head(&a), git_head(&b)];
    h.aether.say("deja todo en main en los repositorios").unwrap();
    assert_eq!(cards(&h), 1);
    h.aether.say("no").unwrap();
    assert!(h.aether.question_expires().is_none());
    assert!(h.aether.background.running().is_empty());
    assert_eq!([git_head(&a), git_head(&b)], before);
}

#[test]
fn changed_tip_and_failed_verification_are_not_success_and_other_projects_still_run() {
    let f = temp_repo();
    let a = project(&f, "alpha", success());
    let b = project(&f, "beta", json!(["node","-e","process.exit(18)"]));
    let c = project(&f, "gamma", success());
    let before = [git_head(&a), git_head(&b)];
    let call = one_call("integrate_agent_projects", json!({"folders":[c,b,a]}));
    let h = harness(&[&call], &f.root);
    h.aether.attach();
    let q = h.aether.say("Integra el trabajo de los agentes en gamma, beta y alpha").unwrap().reply;
    assert_eq!(cards(&h), 1, "{q}");
    assert!(q.find("gamma").unwrap() < q.find("alpha").unwrap(), "{q}");
    git(&a, &["switch", "-q", "aether/alpha-abc123"]);
    commit_file(&a, "late.txt", "not approved");
    git(&a, &["switch", "-q", "main"]);
    let start = h.aether.say("sí").unwrap().reply;
    assert!(start.contains("en segundo plano"), "{start}");
    let result = outcome(&h);
    assert_eq!([git_head(&a), git_head(&b)], before);
    assert_integrated(&c);
    assert!(result.contains("1/3") && result.contains("cambió") && result.contains("beta") && result.contains("alpha"), "{result}");
    assert_eq!(cards(&h), 1);
    assert!(h.memory.audit_list(10).iter().any(|r| r.approved_by_user && r.action_kind == "aether_agent_integration" && r.execution_status == "failed"));
}
