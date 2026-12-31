//! What the end of an integrator leaves for the model to go on from (`waits.rs`). What it resolves and refuses is in
//! `direct/tests/mission.rs`.
use super::*;
use crate::aether::direct::Direct;
use crate::aether::dispatch::worktree_tests::{temp_repo, TempRepo};
use crate::aether::protocol::Call;
use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, Harness};
use crate::terminal::protocol::{native_launch_run, ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use std::sync::{atomic::Ordering, Arc};

/// A host whose only agent waits at a question for the user until its terminal ends.
#[derive(Default)]
struct Host {
    /// Whether it starts terminals.
    starts: bool,
    /// Whether it says that it ended the one it was told to end.
    obeys: bool,
    list: Mutex<Vec<SessionInfo>>,
}

impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.list.lock().unwrap().clone()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true }])
    }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::io()) }
    fn kill(&self, _: &str) -> Result<(), TermError> {
        for terminal in self.list.lock().unwrap().iter_mut() { terminal.alive = false; }
        if self.obeys { Ok(()) } else { Err(TermError::io()) }
    }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec!["Do you trust the files in this folder?".into()]) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> {
        if !self.starts { return Err(TermError::spawn_failed()); }
        self.list.lock().unwrap().push(SessionInfo {
            id: "n1".into(), program: program.into(), title: title.into(), cwd: cwd.into(), linked_session_id: None, started_ms: 1,
            alive: true, exit_code: None, idle_ms: Some(5_000), agents: native_launch_run("n1", program, cwd, 1).into_iter().collect(),
        });
        Ok("n1".into())
    }
}

/// Runs `tool` on «uno» as its command does, and says yes to its card.
fn confirmed(h: &Harness, tool: &str) {
    let asked = h.aether.run_direct(&Call { tool: tool.into(), args: serde_json::json!({ "mission": "uno" }) }).unwrap();
    assert!(matches!(asked, Direct::Asked(_)), "{asked:?}");
    let said = h.aether.say("sí").unwrap().reply;
    assert!(!said.contains("No pude"), "{said}");
}

/// An integrator at work on «uno», a mission whose README no longer goes into `main`.
fn integrating(host: Arc<Host>) -> (TempRepo, Harness) {
    let repo = temp_repo();
    let path = add_worktree(&repo, "uno", "aether/uno-a1b2c3");
    commit_file(&path, "README.md", "# uno\n");
    commit_file(&repo.repo, "README.md", "# main\n");
    let h = harness(&[""], &repo.root);
    let _ = h.aether.me.set(Arc::downgrade(&h.aether));
    h.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    h.aether.assistant.set_terminals(host);
    let plan = worktree::Plan { repo: repo.repo.clone(), path, branch: "aether/uno-a1b2c3".into(), slug: "uno".into(), commit_base: "deadbee".into(),
        source_branch: Some("main".into()), folder_reason: None };
    let request = tools::MissionRequest { id: "m-uno".into(), plan, program: "claude".into(), label: "Claude Code".into(), reason: "r".into(),
        web_policy: crate::aether::mission_web::Policy::No, task: "t".into(), note: None, launch: LaunchOptions::default(), recommended: None,
        in_words: false, motive: None, shared_images: Vec::new() };
    h.aether.missions.lock().unwrap().push(tools::Mission { request, hosted: String::new(), started_ms: 1, settled: Some("el agente terminó".into()),
        failed: None, merged: None, discarded: false, settled_ms: Some(1), ready: None });
    confirmed(&h, TOOL);
    (repo, h)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What the chat shows at its end, which its conversation keeps once.
fn ended(h: &Harness) -> String {
    let shown = || h.events.lock().unwrap().iter().filter_map(|e| match e {
        AetherEvent::IntegratorResult { text } => Some(text.clone()),
        _ => None,
    }).collect::<Vec<_>>();
    wait_until("the integrator never ended", || !shown().is_empty());
    let shown = shown();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(h.aether.history().iter().filter(|turn| turn.text == shown[0]).count(), 1, "{shown:?}");
    shown[0].clone()
}

#[test]
fn an_integrator_that_fails_brings_the_model_back() {
    let (_repo, h) = integrating(Arc::default());
    let said = ended(&h);
    assert!(said.starts_with("Integrador «uno»: No se pudo iniciar la terminal."), "{said}");
    wait_until("its failure woke nobody", || h.aether.wake_due());
}

#[test]
fn an_integrator_the_user_stopped_opens_no_turn_even_if_its_terminal_did_not_obey() {
    for (obeys, end) in [(true, "detenido."), (false, "no pude detener la terminal aislada")] {
        let host = Arc::new(Host { starts: true, obeys, ..Default::default() });
        let (_repo, h) = integrating(host.clone());
        wait_until("its terminal never started", || !host.list.lock().unwrap().is_empty());
        confirmed(&h, STOP);
        let said = ended(&h);
        assert!(said.starts_with(&format!("Integrador «uno»: {end}")), "{said}");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!h.aether.wake_due(), "{said}");
    }
}
