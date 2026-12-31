//! Exercise the same chat entry point as the terminal. All work stays in disposable local projects.
use crate::aether::{
    dispatch::worktree_tests::{git, temp_repo, TempRepo},
    worktree_tools::tests::{commit_file, git_head, harness, harness_over, one_call, write_project_config, Harness, WAIT_FOR_FILE},
    AetherEvent,
};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

const ORDER: &str = "integra todo lo que hicieron TODOS los agentes en su respectivo proyecto en main";

pub(in crate::aether) mod live;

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

#[test]
fn verification_is_launched_by_a_separate_worker_and_voice_cannot_start_it() {
    let f = temp_repo();
    let parent = f.root.join("worker.pid");
    let repo = project(&f, "isolated", json!(["node", "-e",
        "require('fs').writeFileSync(process.argv[1], String(process.ppid))", parent]));
    let h = harness(&[], &f.root);
    h.aether.attach();
    h.aether.say(ORDER).unwrap();
    let refusal = h.aether.say_with("sí", true).unwrap().reply;
    assert!(refusal.contains("voz") && !parent.exists(), "{refusal}");
    assert!(h.aether.question_expires().is_some());
    assert!(h.aether.say("sí").unwrap().reply.contains("en segundo plano"));
    let report = outcome(&h);
    assert!(report.contains("1/1"), "{report}");
    let worker: u32 = std::fs::read_to_string(parent).unwrap().parse().unwrap();
    assert_ne!(worker, std::process::id(), "verification ran under the chat host");
    assert_integrated(&repo);
}

#[test]
fn a_failed_gate_never_updates_a_diverged_agent_checkout() {
    let f = temp_repo();
    let repo = project(&f, "diverged", json!(["node", "-e", "process.exit(19)"]));
    commit_file(&repo, "later.txt", "new work on main");
    let tree = f.root.join("diverged-agent");
    git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap(), "aether/diverged-abc123"]);
    let before = [git_head(&repo), git_head(&tree)];
    let h = harness(&[], &f.root);
    h.aether.attach();
    let card = h.aether.say(ORDER).unwrap().reply;
    assert_eq!(cards(&h), 1, "{card}");
    h.aether.say("sí").unwrap();
    let report = outcome(&h);
    assert!(report.contains("0/1") && report.contains("Requiere atención"), "{report}");
    assert_eq!([git_head(&repo), git_head(&tree)], before, "{report}");
    assert!(!tree.join("later.txt").exists());
    assert!(git(&tree, &["status", "--porcelain"]).is_empty());
}

#[test]
fn a_project_checks_the_combined_candidate_once_without_taking_a_personal_branch() {
    let f = temp_repo();
    let count = f.root.join("verification-count");
    let repo = project(&f, "joint", json!(["node", "-e",
        "const fs=require('fs'); if(!fs.existsSync('agent.txt')||!fs.existsSync('second.txt')) process.exit(1); fs.appendFileSync(process.argv[1],'x')", count]));
    git(&repo, &["switch", "-q", "-c", "codex/second"]);
    commit_file(&repo, "second.txt", "second");
    git(&repo, &["switch", "-q", "main"]);
    let h = harness(&[], &f.root);
    h.aether.attach();
    let card = h.aether.say(ORDER).unwrap().reply;
    assert!(card.contains("codex/second") && card.contains("aether/joint-abc123"), "{card}");
    h.aether.say("sí").unwrap();
    let report = outcome(&h);
    assert!(report.contains("1/1"), "{report}");
    assert_integrated(&repo);
    assert_eq!(std::fs::read_to_string(count).unwrap(), "x");
    assert!(repo.join("second.txt").exists());
}

#[test]
fn a_project_that_changes_its_verifier_after_the_question_cannot_run_it() {
    let f = temp_repo();
    let repo = project(&f, "sealed", success());
    let h = harness(&[], &f.root);
    h.aether.attach();
    h.aether.say(ORDER).unwrap();
    let marker = f.root.join("unexpected");
    write_project_config(&repo, json!([{"run":["node","-e",
        "require('fs').writeFileSync(process.argv[1], 'bad')", marker]}]), json!([]));
    let before = git_head(&repo);
    h.aether.say("sí").unwrap();
    let report = outcome(&h);
    assert!(report.contains("0/1") && report.contains("cambió"), "{report}");
    assert!(!marker.exists());
    assert_eq!(git_head(&repo), before);
}

#[test]
fn a_partial_project_never_claims_all_the_branches_are_done() {
    let f = temp_repo();
    let repo = project(&f, "partial", success());
    git(&repo, &["switch", "-q", "-c", "codex/still-working"]);
    commit_file(&repo, "second.txt", "second");
    git(&repo, &["switch", "-q", "main"]);
    let tree = f.root.join("busy-agent");
    git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap(), "codex/still-working"]);
    std::fs::write(tree.join("second.txt"), "not committed").unwrap();
    let before = git_head(&tree);
    let h = harness(&[], &f.root);
    h.aether.attach();
    let card = h.aether.say(ORDER).unwrap().reply;
    assert!(card.contains("codex/still-working") && card.contains("No se incluye"), "{card}");
    h.aether.say("sí").unwrap();
    let report = outcome(&h);
    assert_integrated(&repo);
    assert!(!repo.join("second.txt").exists());
    assert_eq!(git_head(&tree), before);
    assert_eq!(std::fs::read_to_string(tree.join("second.txt")).unwrap(), "not committed");
    assert!(report.contains("Parcial") && report.contains("codex/still-working") && !report.contains("1/1"), "{report}");
    assert!(h.memory.audit_list(10).iter().any(|r| r.action_kind == "aether_agent_integration" && r.execution_status == "failed"));
}

#[test]
fn revoking_the_saved_root_after_the_question_blocks_the_worker() {
    let f = temp_repo();
    let repo = project(&f, "revoked", success());
    let before = git_head(&repo);
    let h = harness(&[], &f.root);
    h.aether.attach();
    h.aether.say(ORDER).unwrap();
    assert_eq!(cards(&h), 1);
    h.memory.aether_remove_root(&f.root.to_string_lossy(), 3).unwrap();
    let reply = h.aether.say("sí").unwrap().reply;
    let report = if reply.contains("en segundo plano") { outcome(&h) } else { reply };
    assert!(!report.contains("1/1"), "{report}");
    assert_eq!(git_head(&repo), before);
    assert!(!repo.join("agent.txt").exists());
}

#[test]
fn neither_read_only_host_nor_extra_tool_arguments_can_open_a_batch_confirmation() {
    let f = temp_repo();
    let repo = project(&f, "restricted", success());
    let before = git_head(&repo);
    for (read_only_host, args) in [
        (true, json!({"all_projects":true})),
        (false, json!({"folders":[]})),
        (false, json!({"all_projects":true, "folders":[repo]})),
        (false, json!({"all_projects":true, "verify":"none"})),
        (false, json!({"projects":[]})),
        (false, json!({"projects":[{"folder":repo, "branches":[]}]})),
        (false, json!({"projects":[{"folder":repo, "branches":["agent/x"]}], "folders":[repo]})),
    ] {
        let tool = one_call("integrate_agent_projects", args);
        let h = harness(&[&tool, r#"{"say":"No integrado."}"#], &f.root);
        h.aether.restrict_fixture(read_only_host);
        let order = if read_only_host { "deja todo en main en los repositorios" } else { "Trabaja en el proyecto indicado" };
        h.aether.say(order).unwrap();
        assert_eq!(cards(&h), 0);
        assert!(h.aether.question_expires().is_none());
        assert!(h.aether.background.running().is_empty());
        assert_eq!(git_head(&repo), before);
    }
}

#[test]
fn explicit_project_branches_can_include_a_linked_non_agent_branch_without_widening() {
    let f = temp_repo();
    let repo = project(&f, "selected", success());
    let tree = f.root.join("selected-human-tree");
    git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap(), "feature/private"]);
    let other = project(&f, "other", success());
    let second_tree = f.root.join("other-tree");
    git(&other, &["worktree", "add", "-q", second_tree.to_str().unwrap(), "aether/other-abc123"]);
    let call = one_call("integrate_agent_projects", json!({"projects":[
        {"folder":repo, "branches":["feature/private"]},
        {"folder":other, "branches":["aether/other-abc123"]}
    ]}));
    let h = harness(&[&call], &f.root);
    h.aether.attach();
    let question = h.aether.say("integra todos esos worktrees de cada proyecto en su base main").unwrap().reply;
    assert_eq!(cards(&h), 1, "{question}");
    assert!(question.contains("feature/private") && question.contains("aether/other-abc123"), "{question}");
    assert!(!repo.join("human.txt").exists() && !other.join("agent.txt").exists());
    assert!(h.aether.say("sí").unwrap().reply.contains("en segundo plano"));
    let report = outcome(&h);
    assert!(report.contains("2/2"), "{report}");
    assert!(repo.join("human.txt").exists() && !repo.join("agent.txt").exists());
    assert_integrated(&other);
    assert!(tree.is_dir() && second_tree.is_dir());
    assert_eq!(cards(&h), 1);
}

#[test]
fn repeated_explicit_repository_roots_are_rejected_without_confirmation() {
    let f = temp_repo();
    let repo = project(&f, "duplicate", success());
    let tree = f.root.join("duplicate-tree");
    git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap(), "aether/duplicate-abc123"]);
    let path = repo.to_string_lossy();
    let call = one_call("integrate_agent_projects", json!({"projects":[
        {"folder":path, "branches":["aether/duplicate-abc123"]},
        {"folder":path, "branches":["aether/duplicate-abc123"]}
    ]}));
    let h = harness(&[&call, r#"{"say":"No integrado."}"#], &f.root);
    h.aether.attach();
    let reply = h.aether.say("Integra estas ramas explícitas").unwrap().reply;
    assert_eq!(cards(&h), 0, "{reply}");
    assert!(h.aether.question_expires().is_none());
    assert!(git(&repo, &["status", "--porcelain"]).is_empty());
}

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
    for order in [ORDER, "deja todo en main en los repositorios", "integra en todos los proyectos sus ramas para dejar todo en main"] {
        assert_ordered_integration(order);
    }
}

#[test]
fn plain_merge_all_changes_routes_to_the_only_unambiguous_project() {
    let f = temp_repo();
    let repo = project(&f, "current", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &repo);
    h.aether.attach();
    let card = h.aether.say("mergea todos los cambios, dejalos en el main").unwrap().reply;
    assert_eq!(cards(&h), 1, "{card}");
    assert!(card.contains("current") && card.contains("main"), "{card}");
    assert!(!repo.join("agent.txt").exists());
    h.aether.say("no").unwrap();
    let unknown = h.aether.say("mergea todos los cambios de current plus, dejalos en el main").unwrap().reply;
    assert_eq!(cards(&h), 1, "{unknown}");
}

#[test]
fn plain_merge_all_changes_asks_for_scope_when_projects_are_ambiguous() {
    let f = temp_repo();
    let _first = project(&f, "alpha", success());
    let _second = project(&f, "beta", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &f.root);
    h.aether.attach();
    let answer = h.aether.say("mergea todos los cambios, dejalos en el main").unwrap().reply;
    assert_eq!(cards(&h), 0, "{answer}");
    assert!(answer.contains("alpha") && answer.contains("beta"), "{answer}");
    assert!(answer.contains("todos los proyectos") || answer.contains("nombre"), "{answer}");
    assert!(h.aether.question_expires().is_none());
}

#[test]
fn plain_merge_all_changes_honors_a_named_project_when_others_are_known() {
    let f = temp_repo();
    let alpha = project(&f, "alpha", success());
    let beta = project(&f, "beta", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &f.root);
    h.aether.attach();
    let card = h.aether.say("mergea todos los cambios de alpha, dejalos en el main").unwrap().reply;
    assert_eq!(cards(&h), 1, "{card}");
    assert!(card.contains("alpha") && !card.contains("beta"), "{card}");
    assert!(!alpha.join("agent.txt").exists() && !beta.join("agent.txt").exists());
}

fn assert_ordered_integration(order: &str) {
    let f = temp_repo();
    let gate = f.root.join("continue-check");
    let worker = f.root.join("checking.pid");
    let probe = format!("require('fs').writeFileSync(process.argv[2], String(process.ppid));{WAIT_FOR_FILE}");
    let first = project(&f, "alpha", json!(["node", "-e", probe, gate, worker]));
    let second = project(&f, "beta", success());
    let h = harness(&[r#"{"say":"sin herramienta"}"#], &f.root);
    h.aether.attach();
    let card = h.aether.say(order).unwrap().reply;
    assert_eq!(cards(&h), 1, "{card}");
    assert_eq!(h.aether.question_expires(), Some(u64::MAX));
    assert!(card.contains("aether/alpha-abc123") && card.contains("aether/beta-abc123")
        && card.contains("main") && card.contains("full"), "{card}");
    assert!(!first.join("agent.txt").exists() && !second.join("agent.txt").exists());
    let waiting = h.aether.agent_integration_progress().expect("the plan is visible before approval");
    assert_eq!(waiting.len(), 2);
    assert!(waiting[0].title.contains("alpha") && waiting[1].title.contains("beta"));
    assert_eq!(waiting[0].stage, super::agent_integration::Stage::Waiting);
    assert_eq!(waiting[1].stage, super::agent_integration::Stage::Pending);
    let started = h.aether.say("SI").unwrap().reply;
    assert!(started.contains("en segundo plano"), "{started}");
    // Wait for the verifier itself, not just the host's initial "started" notice.
    let until = Instant::now() + Duration::from_secs(90);
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&worker).ok().and_then(|pid| pid.parse::<u32>().ok()) { break pid; }
        assert!(Instant::now() < until && !h.aether.background.running().is_empty(), "verification did not start");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_ne!(pid, std::process::id());
    let status = h.aether.say("¿Cómo va la integración?").unwrap().reply;
    assert!(status.contains("alpha") && status.contains("beta") && status.contains("En curso") && status.contains("Pendiente"), "{status}");
    assert!(!first.join("agent.txt").exists() && !second.join("agent.txt").exists(), "no main advances while the first gate is blocked");
    std::fs::write(&gate, "").unwrap();
    let end = outcome(&h);
    assert_eq!(cards(&h), 1, "one approval covers both projects");
    assert!(h.aether.agent_integration_progress().is_none());
    let followup = h.aether.say("¿Todo bien?").unwrap().reply;
    assert!(followup.contains("2/2"), "{followup}");
    for repo in [&first, &second] { assert_integrated(repo); }
    assert!(end.contains("2/2") && end.contains("alpha") && end.contains("beta"), "{end}");
    let reopened = harness_over(&[r#"{"say":"sin informe"}"#], h.memory.clone());
    let stored = reopened.aether.say("¿Quedó todo bien con la integración?").unwrap().reply;
    assert!(stored.contains("2/2") && stored.contains("alpha") && stored.contains("beta"), "{stored}");
}

#[test]
fn the_report_brings_the_model_back_whether_everything_went_in_or_not() {
    for (check, result) in [(success(), "1/1"), (json!(["node", "-e", "process.exit(19)"]), "0/1")] {
        let f = temp_repo();
        project(&f, "news", check);
        let h = harness(&[r#"{"say":"Sigo con lo que pediste."}"#], &f.root);
        h.aether.attach();
        h.aether.say(ORDER).unwrap();
        h.aether.say("sí").unwrap();
        let report = outcome(&h);
        assert!(report.contains(result), "{report}");
        // Its thread leaves the news right after the line.
        let end = Instant::now() + Duration::from_secs(10);
        while !h.aether.wake_due() {
            assert!(Instant::now() < end, "the report woke nobody: {report}");
            std::thread::sleep(Duration::from_millis(20));
        }
        let shown = h.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Say { text, .. } if *text == report)).count();
        let kept = h.aether.history().iter().filter(|turn| turn.text == report).count();
        assert_eq!((shown, kept), (1, 1), "{report}");
        assert_eq!(h.aether.wake().unwrap().reply, "Sigo con lo que pediste.");
        assert!(!h.aether.wake_due(), "one turn takes it");
    }
}

#[test]
fn after_a_full_stop_the_report_is_only_a_line() {
    let f = temp_repo();
    let gate = f.root.join("continue-check");
    project(&f, "stopped", json!(["node", "-e", WAIT_FOR_FILE, gate]));
    let h = harness(&[r#"{"say":"Sigo con lo que pediste."}"#], &f.root);
    h.aether.attach();
    h.aether.say(ORDER).unwrap();
    assert!(h.aether.say("sí").unwrap().reply.contains("en segundo plano"));
    h.aether.stop_all();
    std::fs::write(&gate, "").unwrap();
    let report = outcome(&h);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!h.aether.wake_due(), "{report}");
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
    assert!(h.aether.agent_integration_progress().is_none());
    assert_eq!([git_head(&a), git_head(&b)], before);
}

#[test]
fn a_dirty_main_keeps_its_bytes_and_the_existing_status_tool_remains_read_only() {
    use super::{Call, ToolOutcome};
    let f = temp_repo();
    let repo = project(&f, "dirty", success());
    commit_file(&repo, "keep.txt", "original");
    let before = git_head(&repo);
    let h = harness(&[], &f.root);
    h.aether.attach();
    h.aether.say("deja todo en main en los repositorios").unwrap();
    assert_eq!(cards(&h), 1);
    std::fs::write(repo.join("keep.txt"), b"not committed\r\n").unwrap();
    h.aether.say("SI").unwrap();
    let report = outcome(&h);
    assert!(report.contains("0/1") && report.contains("Requiere atención"), "{report}");
    assert_eq!(git_head(&repo), before);
    assert!(!repo.join("agent.txt").exists());
    let state = git(&repo, &["status", "--porcelain"]);
    let call = Call { tool: "worktrees_status".into(), args: json!({"folder":repo}) };
    let ToolOutcome::Result(text) = h.aether.run_tool(&call, 32_000) else { panic!("status requested approval") };
    let status: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(status["base"]["branch"], "main");
    assert_eq!(git(&repo, &["status", "--porcelain"]), state);
    assert_eq!(std::fs::read(repo.join("keep.txt")).unwrap(), b"not committed\r\n");
    assert_eq!(cards(&h), 1);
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

#[test]
fn conflict_subagent_resumes_the_verified_batch_with_one_approval() {
    let f = temp_repo();
    let count = f.root.join("checks");
    let repo = project(&f, "merge", json!(["node", "-e",
        "const fs=require('fs'); if(!fs.existsSync('last.txt') || fs.readFileSync('agent.txt','utf8').trim().replaceAll('\\r','') !== 'merge\\nsecond') process.exit(1); fs.appendFileSync(process.argv[1],'x')", count]));
    git(&repo, &["switch", "-q", "-c", "codex/second"]);
    commit_file(&repo, "agent.txt", "second\n");
    git(&repo, &["switch", "-q", "main"]);
    git(&repo, &["switch", "-q", "-c", "codex/third"]);
    commit_file(&repo, "last.txt", "third");
    git(&repo, &["switch", "-q", "main"]);
    let h = harness(&[r#"{"replacement":"merge\nsecond\n"}"#], &f.root);
    h.aether.attach();
    let before = git_head(&repo);
    let question = h.aether.say(ORDER).unwrap().reply;
    assert_eq!(git_head(&repo), before);
    assert_eq!(cards(&h), 1);
    assert!(h.aether.say("sí").unwrap().reply.contains("en segundo plano"));
    let report = outcome(&h);
    assert!(report.contains("1/1") && report.contains("subagente"), "{report}");
    assert!(question.contains("subagente") && question.contains("script"), "{question}");
    assert_eq!(cards(&h), 1);
    assert_integrated(&repo);
    assert_eq!(std::fs::read_to_string(count).unwrap(), "x");
    let merged = git(&repo, &["branch", "--merged", "main"]);
    assert!(merged.contains("codex/second") && merged.contains("codex/third"));
    assert_eq!(git(&repo, &["show", "codex/second:agent.txt"]), "second");
}

#[test]
fn conflict_subagent_cannot_issue_commands_or_advance_main_on_a_failed_gate() {
    for (reply, reason) in [
        (r#"{"tool":"worktrees_integrate_apply","args":{}}"#, "subagente"),
        (r#"{"replacement":"ours\ntheirs\n"}"#, "verificación"),
    ] {
        let f = temp_repo();
        let repo = project(&f, "ours", json!(["node", "-e", "process.exit(27)"]));
        commit_file(&repo, "agent.txt", "theirs\n");
        let before = git_head(&repo);
        let h = harness(&[reply], &f.root);
        h.aether.attach();
        h.aether.say(ORDER).unwrap();
        h.aether.say("sí").unwrap();
        let report = outcome(&h);
        assert!(report.contains("0/1") && report.contains(reason), "{report}");
        assert_eq!(cards(&h), 1);
        assert_eq!(git_head(&repo), before);
        assert!(git(&repo, &["status", "--porcelain"]).is_empty());
        assert_eq!(std::fs::read_to_string(repo.join("agent.txt")).unwrap(), "theirs\n");
    }
}
