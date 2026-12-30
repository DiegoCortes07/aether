use super::super::{Batch, Delivery};
use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo};
use crate::aether::workspace::{Runner, SystemRunner};
use crate::aether::worktree_tools::tests::harness;
use crate::aether::AetherEvent;
use serde_json::json;
use std::sync::Arc;

/// GitHub with the only run of `batch`, whose status and conclusion are `run`.
struct GitHub { repository: String, batch: Batch, run: (&'static str, Option<&'static str>) }

impl Runner for GitHub {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if program != "gh" { return SystemRunner.run(program, args, cwd); }
        if args[0] == "run" { return Ok((0, "the setup step failed".into())); }
        let b = &self.batch;
        let tip = |branch: &str, sha: &str| json!([{ "ref": format!("refs/heads/{branch}"), "object": { "type": "commit", "sha": sha } }]);
        let answer = match args[7].strip_prefix(&format!("repos/{}", self.repository)).unwrap_or(&args[7]) {
            "" => json!({ "full_name": self.repository, "default_branch": "main", "node_id": "N1", "archived": false }),
            "user" => json!({ "login": "someone" }),
            "/git/matching-refs/heads/develop" => tip("develop", &b.base),
            "/git/matching-refs/heads/main" => tip("main", &b.control),
            "/actions/runs/7" => json!({
                "id": 7, "run_attempt": 1, "event": "workflow_dispatch", "head_sha": b.control, "head_branch": "main",
                "display_title": b.title(), "path": ".github/workflows/aether-cloud.yml", "status": self.run.0, "conclusion": self.run.1,
                "repository": { "full_name": self.repository }
            }),
            "/actions/runs/7/attempts/1/jobs?per_page=100" => json!({ "total_count": 0, "jobs": [] }),
            // It ended before pushing a temporary branch.
            _ => json!([]),
        };
        Ok((0, answer.to_string()))
    }
}

/// One look at a run that was at `stage`: what the chat says of it, and whether the model goes on from there. When
/// `stopped`, the user stopped everything after asking to be told.
fn looked(stage: Stage, run: (&'static str, Option<&'static str>), stopped: bool) -> (Vec<String>, bool) {
    let f = temp_repo();
    let h = harness(&[""], &f.root);
    h.memory.cloud_enable_for_test(&f.repo);
    let mut p = h.memory.cloud_projects().unwrap().remove(0);
    git(&f.repo, &["remote", "add", "origin", &format!("https://github.com/{}.git", p.profile.repository)]);
    let delivery = Delivery { branch: "aether/uno".into(), sha: "a".repeat(40), summary: "one".into(), checks: vec![], pending: vec![], published: true };
    let batch = Batch { stage, run: Some(7), ..Batch::new(vec![delivery], "b".repeat(40), "c".repeat(40)) };
    p.batch = Some(batch.clone());
    p.notify = true;
    p.observer = Some("token".into());
    h.memory.cloud_store(&mut p).unwrap();
    let github = Arc::new(GitHub { repository: p.profile.repository.clone(), batch, run });
    let aether = Aether::with(h.aether.assistant.clone(), h.aether.monitor.clone(), h.aether.sink.clone(), github, Duration::from_secs(1));
    let _ = aether.me.set(Arc::downgrade(&aether));
    let origin = p.profile.origin(aether.runner.as_ref(), &p.root).unwrap();
    let chat = aether.origin();
    if stopped { aether.stop_all(); }
    aether.observer_tick(&p.root, &origin, 7, "token", &chat).unwrap();
    let about = |text: &str| text.contains(" · run 7: ");
    let kept: Vec<String> = aether.history().into_iter().map(|turn| turn.text).filter(|text| about(text)).collect();
    let shown: Vec<String> = h.events.lock().unwrap().iter().filter_map(|e| match e {
        AetherEvent::Say { text, .. } if about(text) => Some(text.clone()),
        _ => None,
    }).collect();
    assert_eq!(shown, kept);
    (kept, aether.wake_due())
}

#[test]
fn the_end_of_a_run_brings_the_model_back_and_its_progress_does_not() {
    assert_eq!(looked(Stage::Running, ("in_progress", None), false), (vec![], false));
    for (conclusion, end) in [("failure", "Owner decision required"), ("cancelled", "Cancelled")] {
        let (said, due) = looked(Stage::Running, ("completed", Some(conclusion)), false);
        assert_eq!((said.len(), due), (1, true), "{conclusion}: {said:?}");
        assert!(said[0].ends_with(&format!(" · run 7: {end}. No automatic delivery.")), "{said:?}");
    }
}

#[test]
fn a_run_the_user_cancelled_or_that_ends_after_a_full_stop_is_only_a_line() {
    for (stage, conclusion, stopped) in [(Stage::Cancelling, "cancelled", false), (Stage::Running, "failure", true)] {
        let (said, due) = looked(stage, ("completed", Some(conclusion)), stopped);
        assert_eq!((said.len(), due), (1, false), "{conclusion}: {said:?}");
    }
}
