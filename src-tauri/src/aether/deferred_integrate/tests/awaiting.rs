//! A batch waits for whoever still works on it as seen from outside: the terminals, their sessions and git. None of
//! these agents is a mission of this run, which is how they look after AETHER is reopened.
use super::*;
use crate::aether::worktree_tools::tests::{add_worktree, commit_file, git_head, harness, Harness};
use crate::aether::Call;
use crate::assistant::actions::Terminals;
use crate::model::{Agent, AgentEvent, Kind};
use crate::terminal::console::{AgentRun, PROGRAM_SHELL};
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub(super) const QUIET: u64 = 130_000;
const LONG: u64 = 700_000;

/// The terminal host, as each test says it is.
#[derive(Default)]
pub(super) struct Host {
    pub(super) list: Mutex<Vec<SessionInfo>>,
    broken: AtomicBool,
    /// Probes it misses before it answers.
    misses: AtomicUsize,
    up: AtomicBool,
}

impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        if self.broken.load(Ordering::SeqCst) { return Err(TermError::unavailable()); }
        let missed = self.misses.load(Ordering::SeqCst) > 0;
        if missed { self.misses.fetch_sub(1, Ordering::SeqCst); }
        self.up.store(!missed, Ordering::SeqCst);
        Ok(if missed { Vec::new() } else { self.list.lock().unwrap().clone() })
    }
    fn connected(&self) -> Option<bool> { Some(self.up.load(Ordering::SeqCst)) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::not_found()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Err(TermError::not_found()) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::not_found()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
}

pub(super) struct Case { pub(super) h: Harness, pub(super) host: Arc<Host>, pub(super) repo: TempRepo }

/// «uno» and «dos»: a branch with a commit each and, in its worktree, an agent whose terminal has been quiet for a while.
pub(super) fn case() -> Case {
    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let h = harness(&[""], &repo.root);
    let host = Arc::new(Host::default());
    h.aether.assistant.set_terminals(host.clone());
    let c = Case { repo, h, host };
    for slug in ["uno", "dos"] {
        let tree = add_worktree(&c.repo, slug, &format!("aether/{slug}-a1b2c3"));
        commit_file(&tree, &format!("{slug}.txt"), slug);
        c.host.list.lock().unwrap().push(SessionInfo {
            id: format!("t-{slug}"), program: "claude".into(), title: slug.into(), cwd: tree.to_string_lossy().into_owned(),
            linked_session_id: Some(format!("s-{slug}")), started_ms: 1, alive: true, exit_code: None, idle_ms: Some(QUIET), agents: vec![],
        });
    }
    c
}

impl Case {
    pub(super) fn tree(&self, slug: &str) -> PathBuf { self.repo.root.join(slug) }

    pub(super) fn terminal(&self, slug: &str, change: impl FnOnce(&mut SessionInfo)) {
        change(self.host.list.lock().unwrap().iter_mut().find(|t| t.title == slug).unwrap());
    }

    /// Leaves the agent of `slug` in a terminal that is not AETHER's.
    fn outside(&self, slug: &str) { self.host.list.lock().unwrap().retain(|t| t.title != slug); }

    /// From now on a silence of `ms` is quiet.
    pub(super) fn quiet_after(&self, ms: u64) { *self.h.aether.settle.lock().unwrap() = watch::Settle { active_ms: 10, idle_ms: ms, max_ms: 60_000 }; }

    /// An event of the agent of `slug`, `ago` ms old.
    pub(super) fn event(&self, slug: &str, kind: Kind, ago: u64, change: impl FnOnce(&mut AgentEvent)) {
        let mut event = AgentEvent::new(Agent::Claude, format!("s-{slug}"), crate::collector::now_ms() - ago, kind);
        event.project = Some(self.tree(slug).to_string_lossy().into_owned());
        change(&mut event);
        self.h.store.push(event);
    }

    /// Asks for both branches and returns what AETHER answers.
    pub(super) fn ask(&self, mode: &str) -> String { self.schedule(json!({ "branches": ["uno", "dos"], "mode": mode })) }

    fn schedule(&self, mut args: Value) -> String {
        args["repo"] = json!(self.repo.repo.to_string_lossy());
        match self.h.aether.run_tool(&Call { tool: "schedule_worktree_integration".into(), args }, 16_000) {
            ToolOutcome::Result(text) | ToolOutcome::Ask(text) => text,
        }
    }

    /// Asks for both branches without more questions, and says yes to the one that takes.
    pub(super) fn preauthorize(&self) {
        self.ask("preauthorized");
        let said = self.h.aether.say("sí").unwrap().reply;
        assert!(said.starts_with("Hecho."), "{said}");
    }

    pub(super) fn look(&self) -> String {
        self.h.aether.scheduled_tick();
        list_schedules_public(&self.h)["schedules"][0]["status"].as_str().unwrap().to_owned()
    }

    pub(super) fn waiting_on(&self) -> Vec<String> { self.h.aether.scheduled.list()[0].waiting_on.clone() }

    /// What AETHER said by itself about the integration.
    pub(super) fn said(&self) -> Vec<String> {
        self.h.events.lock().unwrap().iter().filter_map(|e| match e {
            AetherEvent::Say { text, is_final: true } if text.starts_with("Integración ") => Some(text.clone()),
            _ => None,
        }).collect()
    }
}

#[test]
fn an_agent_this_run_did_not_launch_is_waited_for_until_it_rests() {
    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    let said = c.ask("confirm_when_ready");
    assert!(said.contains("espero a [uno]"), "{said}");
    assert_eq!(c.look(), "waiting");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
    assert!(c.waiting_on().is_empty());
}

#[test]
fn a_branch_it_only_waits_for_needs_no_mission_either() {
    let c = case();
    c.terminal("dos", |t| t.idle_ms = Some(500));
    let said = c.schedule(json!({ "branches": ["uno"], "wait_for": ["dos"] }));
    assert!(said.contains("espero a [dos]"), "{said}");
    assert_eq!(c.look(), "waiting");
    c.event("dos", Kind::ToolStart, 0, |e| e.tool = Some("Bash".into()));
    c.terminal("dos", |t| t.alive = false);
    assert_eq!(c.look(), "ready");
    assert_eq!(c.h.aether.scheduled.list()[0].branches(), ["aether/uno-a1b2c3"]);
    assert!(c.said()[0].contains("El agente de «dos» se detuvo a medio trabajo."), "{:?}", c.said());
}

#[test]
fn a_silent_agent_with_uncommitted_work_holds_the_batch_and_is_said_once_after_a_while() {
    let c = case();
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.event("uno", Kind::TurnEnd, QUIET, |e| e.asks = true);
    let said = c.ask("confirm_when_ready");
    assert!(said.contains("espero a [uno (1 cambio sin commitear)]") && !said.contains("entra como está"), "{said}");
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.said(), Vec::<String>::new(), "a short silence is no news");

    c.terminal("uno", |t| t.idle_ms = Some(LONG));
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    let news = c.said();
    assert!(news.len() == 1 && news[0].contains("espero a «uno»") && news[0].contains("11 min") && news[0].contains("1 cambio sin commitear"), "{news:?}");

    commit_file(&c.tree("uno"), "a medias.txt", "x");
    assert_eq!(c.look(), "ready");
}

#[test]
fn an_agent_that_closed_with_nobody_to_commit_its_work_blocks_the_batch_as_before() {
    let c = case();
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.ask("confirm_when_ready");
    c.terminal("uno", |t| t.alive = false);
    assert_eq!(c.look(), "blocked");
    assert!(c.said()[0].contains("sin commitear") && c.said()[0].contains("No toqué Git"), "{:?}", c.said());
}

#[test]
fn an_agent_at_a_question_is_waited_for_and_said_once() {
    let c = case();
    // One that had closed its turn asking «¿algo más?» is answered by asking for its branch.
    c.event("dos", Kind::TurnEnd, QUIET, |e| e.asks = true);
    c.event("uno", Kind::ToolStart, QUIET, |e| e.tool = Some("AskUserQuestion".into()));
    let said = c.ask("confirm_when_ready");
    assert!(said.contains("El agente de «dos» cerró su turno con una pregunta: su rama entra como está."), "{said}");
    assert!(!said.contains("El agente de «uno» cerró"), "{said}");
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert_eq!(c.waiting_on(), ["uno (te espera en su terminal)"]);
    assert!(c.said().len() == 1 && c.said()[0].contains("te hizo una pregunta"), "{:?}", c.said());

    c.event("uno", Kind::TurnEnd, 0, |e| e.asks = true);
    assert_eq!(c.look(), "waiting", "a question that closes its turn now does count");
    c.event("uno", Kind::Prompt, 0, |_| {});
    c.event("uno", Kind::TurnEnd, 0, |_| {});
    assert_eq!(c.look(), "ready");
}

#[test]
fn a_question_counts_too_in_a_terminal_that_is_not_of_aether() {
    let c = case();
    c.outside("uno");
    c.event("uno", Kind::ToolStart, QUIET, |e| e.tool = Some("AskUserQuestion".into()));
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno (te espera en su terminal)".into()]));
    c.event("uno", Kind::SessionEnd, 0, |_| {});
    assert_eq!(c.look(), "ready", "it closed: nobody is there");
}

#[test]
fn an_agent_in_a_terminal_that_is_not_of_aether_is_waited_for_like_the_others() {
    let c = case();
    c.outside("uno");
    // It closes its turn with its tests running in the background.
    c.event("uno", Kind::Prompt, QUIET + 2, |_| {});
    c.event("uno", Kind::ToolStart, QUIET + 1, |e| { e.tool = Some("Bash".into()); e.text = Some(r#"{"command":"cargo test","run_in_background":true}"#.into()); });
    c.event("uno", Kind::TurnEnd, QUIET, |_| {});
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno (espera 1 proceso en segundo plano)".into()]));

    // It goes on, and closes again with something to commit.
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.event("uno", Kind::Prompt, 0, |_| {});
    c.event("uno", Kind::TurnEnd, 0, |_| {});
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]), "a turn that has just closed is no silence");
    c.quiet_after(20);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert_eq!(c.waiting_on(), ["uno (1 cambio sin commitear)"]);
    assert!(c.said().len() == 1 && c.said()[0].contains("1 cambio sin commitear"), "{:?}", c.said());
    commit_file(&c.tree("uno"), "a medias.txt", "x");
    assert_eq!(c.look(), "ready");
}

#[test]
fn an_agent_is_of_the_worktree_it_was_opened_in_or_is_in_now() {
    let c = case();
    let at = |slug: &str, ago: u64, folder: String| c.event(slug, Kind::ToolStart, ago, |e| { e.tool = Some("Bash".into()); e.project = Some(folder); });
    let written = |folder: PathBuf| folder.to_string_lossy().into_owned();
    // As Git Bash writes it.
    let bash = |folder: PathBuf| match written(folder).replace('\\', "/").split_once(":/") {
        Some((drive, rest)) => format!("/{}/{rest}", drive.to_lowercase()),
        None => written(c.tree("dos")),
    };
    for slug in ["uno", "dos"] { c.outside(slug); }
    at("uno", 2, written(c.tree("uno")));
    at("uno", 1, written(c.tree("uno").join("src")));
    at("dos", 3, written(c.repo.repo.clone()));
    at("dos", 1, bash(c.tree("dos")));
    // Read late from its transcript.
    at("dos", 2, written(c.repo.repo.clone()));
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into(), "dos".into()]));
    // Both go to the checkout: one still has its work here, the other only came by.
    for slug in ["uno", "dos"] { at(slug, 0, written(c.repo.repo.clone())); }
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]));
}

#[test]
fn a_session_that_goes_on_after_its_terminal_closed_is_waited_for() {
    let closed: [fn(&mut SessionInfo); 2] = [
        |t| { t.alive = false; t.exit_code = Some(0); },
        // Started from a console, which stays open.
        |t| {
            t.program = PROGRAM_SHELL.into();
            let ended = crate::collector::now_ms() - QUIET;
            t.agents = vec![AgentRun { run_id: None, agent: "claude".into(), cwd: t.cwd.clone(), started_ms: 1, ended_ms: Some(ended), session_id: t.linked_session_id.take() }];
        },
    ];
    for close in closed {
        let c = case();
        c.terminal("uno", close);
        c.event("uno", Kind::Prompt, QUIET, |_| {});
        c.terminal("dos", |t| t.idle_ms = Some(500));
        c.ask("confirm_when_ready");
        assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["dos".into()]), "it closed with its terminal");
        // It is resumed in a terminal that is not of AETHER.
        c.event("uno", Kind::Prompt, 0, |_| {});
        assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into(), "dos".into()]));
    }
}

#[test]
fn a_permission_asked_for_outside_aether_is_said_once_when_it_goes_unanswered() {
    let c = case();
    c.outside("uno");
    let asks = |ago: u64| {
        c.event("uno", Kind::ToolStart, ago + 1, |e| e.tool = Some("Bash".into()));
        c.event("uno", Kind::PermissionRequest, ago, |e| e.tool = Some("Bash".into()));
    };
    asks(QUIET);
    // The screen of this one shows that it was given: what it allowed is still running.
    c.event("dos", Kind::TurnEnd, QUIET + 1, |_| {});
    c.event("dos", Kind::PermissionRequest, QUIET, |e| {
        e.session_id = "s-dos-sub".into();
        e.parent_session_id = Some("s-dos".into());
        e.tool = Some("Bash".into());
    });
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert_eq!(c.waiting_on(), ["uno (pidió permiso en su terminal)", "dos"]);
    assert!(c.said().len() == 1 && c.said()[0].contains("su agente pidió un permiso en su terminal"), "{:?}", c.said());
    c.event("uno", Kind::ToolEnd, 0, |e| e.tool = Some("Bash".into()));
    asks(0);
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into(), "dos".into()]), "one it has just asked for may be answered already");
}

#[test]
fn a_question_that_was_never_answered_is_not_settled_without_the_user() {
    const HOUR: u64 = 60 * 60 * 1000;
    let c = case();
    c.outside("uno");
    c.terminal("dos", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.h.aether.scheduled.items.lock().unwrap()[0].created_ms -= 4 * HOUR;
    c.event("uno", Kind::TurnEnd, 3 * HOUR, |e| e.asks = true);
    c.terminal("dos", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
    assert!(c.said()[0].contains("El agente de «uno» te hizo una pregunta que sigue sin respuesta."), "{:?}", c.said());
}

#[test]
fn an_agent_whose_terminal_was_opened_in_another_folder_is_waited_for_too() {
    let c = case();
    c.terminal("uno", |t| t.cwd = c.repo.repo.to_string_lossy().into_owned());
    c.event("uno", Kind::Prompt, 1, |_| {});
    c.event("uno", Kind::TurnEnd, 0, |_| {});
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]));
    c.quiet_after(20);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(c.look(), "ready");
}

#[test]
fn an_agent_outside_aether_that_gave_no_sign_for_hours_is_gone() {
    let c = case();
    c.outside("uno");
    c.event("uno", Kind::TurnEnd, 3 * 60 * 60 * 1000, |_| {});
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    let said = c.ask("confirm_when_ready");
    assert!(said.starts_with("refused:") && said.contains("sin commitear"), "nobody is there to commit it: {said}");
}

#[test]
fn a_console_that_keeps_writing_holds_the_batch_and_is_said_once_after_a_while() {
    let c = case();
    // A server the user left on, say, and one whose agent left it a moment ago.
    for slug in ["uno", "dos"] {
        c.terminal(slug, |t| { t.program = PROGRAM_SHELL.into(); t.linked_session_id = None; t.idle_ms = Some(500); });
    }
    c.event("dos", Kind::TurnEnd, QUIET, |_| {});
    c.ask("confirm_when_ready");
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["uno (una consola sigue activa ahí)", "dos (una consola sigue activa ahí)"]);
    assert_eq!(c.said(), Vec::<String>::new());
    c.h.aether.scheduled.items.lock().unwrap()[0].created_ms -= LONG;
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert!(c.said().len() == 1 && c.said()[0].contains("espero a «uno»: una consola abierta en su worktree sigue activa"), "{:?}", c.said());
    for slug in ["uno", "dos"] { c.terminal(slug, |t| t.idle_ms = Some(QUIET)); }
    assert_eq!(c.look(), "ready");
}

#[test]
fn an_agent_whose_turn_was_cut_short_since_then_is_waited_for_until_it_goes_on() {
    let c = case();
    // Before the batch was asked for: whoever asked knew it, and wants the branch as it is.
    c.event("dos", Kind::Error, QUIET, |_| {});
    c.terminal("uno", |t| t.idle_ms = Some(500));
    let said = c.ask("confirm_when_ready");
    assert!(said.contains("El agente de «dos» se detuvo por un error: su rama entra como está."), "{said}");
    assert_eq!(c.waiting_on(), ["uno"]);

    // It runs into its usage limit.
    c.event("uno", Kind::Error, 0, |_| {});
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert_eq!(c.waiting_on(), ["uno (se detuvo sin terminar)"]);
    assert!(c.said().len() == 1 && c.said()[0].contains("se detuvo por un error, sin terminar"), "{:?}", c.said());

    c.event("uno", Kind::Prompt, 0, |_| {});
    c.event("uno", Kind::TurnEnd, 0, |_| {});
    assert_eq!(c.look(), "ready");
}

#[test]
fn a_session_at_work_counts_while_its_terminal_lives_or_none_is_known() {
    let c = case();
    // A long silent command: the terminal is quiet and its session is not.
    c.event("uno", Kind::ToolStart, QUIET, |e| e.tool = Some("Bash".into()));
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]));

    // The host forgot its terminal, or never had it: it works somewhere else.
    c.outside("uno");
    assert_eq!(c.look(), "waiting");
    c.event("uno", Kind::ToolEnd, 0, |e| e.tool = Some("Bash".into()));
    for kind in [Kind::Prompt, Kind::TurnEnd] { c.event("dos", kind, 0, |_| {}); }
    for slug in ["uno", "dos"] { c.event(slug, Kind::SessionEnd, 0, |_| {}); }
    assert_eq!(c.look(), "ready");
    let card = &c.said()[0];
    assert!(card.contains("El agente de «uno» se detuvo a medio trabajo.") && !card.contains("El agente de «dos»"), "{card}");
}

#[test]
fn the_others_in_the_folder_of_a_mission_without_git_are_not_its_agent() {
    let c = case();
    let mut notes = mission("m9", "notas", "", &c.repo.repo, &c.repo.repo);
    notes.settled = Some("se quedó en silencio".into());
    c.h.aether.missions.lock().unwrap().push(notes);
    c.terminal("dos", |t| { t.id = "h-m9".into(); t.cwd = c.repo.repo.to_string_lossy().into_owned(); });
    let said = c.schedule(json!({ "branches": ["uno"], "wait_for": ["notas"] }));
    assert!(said.contains("[uno]"), "{said}");
    c.event("uno", Kind::Error, 0, |e| { e.session_id = "s-otra".into(); e.project = Some(c.repo.repo.to_string_lossy().into_owned()); });
    assert_eq!((c.look(), c.waiting_on()), ("ready".into(), vec![]));
}

#[test]
fn what_a_closed_turn_left_running_is_waited_for_until_its_agent_is_done_with_it() {
    let c = case();
    let background = |ago: u64| {
        c.event("uno", Kind::Prompt, ago + 2, |_| {});
        c.event("uno", Kind::ToolStart, ago + 1, |e| { e.tool = Some("Bash".into()); e.text = Some(r#"{"command":"cargo test","run_in_background":true}"#.into()); });
        c.event("uno", Kind::TurnEnd, ago, |_| {});
    };
    background(QUIET);
    c.ask("confirm_when_ready");
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["uno (espera 1 proceso en segundo plano)"]);

    // A server left on is no pending work for an agent that says it finished.
    c.event("uno", Kind::Message, 0, |e| e.text = Some("Listo.\nRAMA LISTA PARA INTEGRAR: sí".into()));
    assert_eq!(c.look(), "ready");
}

#[test]
fn terminals_that_cannot_be_read_hold_everything_and_a_missed_probe_is_not_believed() {
    let c = case();
    // The background snapshot now probes independently. Reserve the deterministic missed-probe sequence for the integration itself.
    assert!(c.h.aether.freeze_snapshot_for_test(Duration::from_secs(10)));
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.host.broken.store(true, Ordering::SeqCst);
    c.ask("confirm_when_ready");
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["uno (no veo su terminal)", "dos (no veo su terminal)"]);

    // One missed probe reads as a host without terminals.
    c.host.broken.store(false, Ordering::SeqCst);
    c.host.misses.store(1, Ordering::SeqCst);
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]));

    // Exhausting the retries still says nothing about the running agents.
    c.host.misses.store(4, Ordering::SeqCst);
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["uno (no veo su terminal)", "dos (no veo su terminal)"]);
    assert_eq!((c.look(), c.waiting_on()), ("waiting".into(), vec!["uno".into()]));
}

#[test]
fn terminals_that_stay_unreadable_are_said_once() {
    let c = case();
    c.host.broken.store(true, Ordering::SeqCst);
    c.ask("confirm_when_ready");
    c.quiet_after(20);
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.said(), Vec::<String>::new(), "it may be a hiccup");
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    assert!(c.said().len() == 1 && c.said()[0].contains("sin poder leer las terminales"), "one for both agents: {:?}", c.said());
}

#[test]
fn a_branch_integrated_by_other_means_meanwhile_stays_out_and_the_rest_goes_on() {
    let c = case();
    c.terminal("dos", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    // It gets one more commit after it was asked for, then somebody integrates it and cleans it up.
    commit_file(&c.tree("uno"), "otro.txt", "x");
    assert_eq!(c.look(), "waiting");
    git(&c.repo.repo, &["merge", "-q", "--no-ff", "--no-edit", "aether/uno-a1b2c3"]);
    c.host.list.lock().unwrap().retain(|t| t.title != "uno");
    git(&c.repo.repo, &["worktree", "remove", &c.tree("uno").to_string_lossy()]);
    git(&c.repo.repo, &["branch", "-q", "-d", "aether/uno-a1b2c3"]);
    c.terminal("dos", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
    let card = &c.said()[0];
    assert!(card.contains("Fuera: «uno» (ya no existe y su último commit ya está en «main»)") && card.contains("aether/dos-a1b2c3"), "{card}");
}

#[test]
fn a_branch_that_vanished_with_its_commits_blocks_the_batch() {
    let c = case();
    c.ask("confirm_when_ready");
    c.host.list.lock().unwrap().retain(|t| t.title != "uno");
    git(&c.repo.repo, &["worktree", "remove", &c.tree("uno").to_string_lossy()]);
    git(&c.repo.repo, &["branch", "-q", "-D", "aether/uno-a1b2c3"]);
    assert_eq!(c.look(), "blocked");
    assert!(c.said()[0].contains("ya no existe"), "{:?}", c.said());
}

#[test]
fn an_agent_that_ends_without_commits_does_not_stop_the_others() {
    let c = case();
    git(&c.tree("uno"), &["reset", "-q", "--hard", "main"]);
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    let before = git_head(&c.repo.repo);
    assert_eq!(c.look(), "started");
    let outcome = wait_background_outcome(&c.h, Duration::from_secs(120));
    assert!(outcome.starts_with("Hecho."), "{outcome}");
    assert_ne!(git_head(&c.repo.repo), before);
    assert!(c.said().iter().any(|text| text.contains("Fuera: «uno» (sin commits por delante de «main»)")), "{:?}", c.said());
}

#[test]
fn nothing_left_to_integrate_ends_the_wait_saying_so() {
    let c = case();
    c.terminal("dos", |t| t.idle_ms = Some(500));
    c.preauthorize();
    git(&c.repo.repo, &["merge", "-q", "--no-edit", "aether/uno-a1b2c3", "aether/dos-a1b2c3"]);
    let item = c.h.aether.scheduled.waiting().remove(0);
    assert_eq!(leave_out(&item, &targets::Tips::default()).0.missions.len(), 2, "git failing to list the branches is not the branches gone");
    c.terminal("dos", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "cancelled");
    assert!(c.said().last().unwrap().contains("no queda nada por integrar"), "{:?}", c.said());
}

#[test]
fn a_batch_waits_for_the_operation_that_runs_in_its_repository() {
    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    let other = c.h.aether.background.start("aether_publish", &c.repo.repo.to_string_lossy(), "publicar", crate::collector::now_ms(), 1).unwrap();
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["la operación en curso en el repositorio"]);
    drop(other);
    assert_eq!(c.look(), "ready");
}

#[test]
fn a_batch_waits_for_the_answer_to_another_question() {
    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    // Another batch asks for its own yes.
    c.ask("preauthorized");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.waiting_on(), ["tu respuesta a otra pregunta"]);
    c.h.aether.say("no").unwrap();
    assert_eq!(c.look(), "ready");
}

#[test]
fn a_preauthorized_batch_asks_first_when_an_agent_says_it_is_not_ready_or_was_cut_short() {
    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    c.event("uno", Kind::Message, 0, |e| e.text = Some("RAMA LISTA PARA INTEGRAR: no, falta la migración".into()));
    c.event("uno", Kind::TurnEnd, 0, |_| {});
    assert_eq!(c.look(), "ready", "it asks instead of integrating");
    assert!(c.said().last().unwrap().contains("El agente de «uno» dice que su rama no está lista: falta la migración."), "{:?}", c.said());

    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.event("uno", Kind::ToolStart, 0, |e| e.tool = Some("Bash".into()));
    c.terminal("uno", |t| t.alive = false);
    assert_eq!(c.look(), "ready", "it asks instead of integrating");
    assert!(c.said().last().unwrap().contains("El agente de «uno» se detuvo a medio trabajo."), "{:?}", c.said());
}

#[test]
fn a_cloud_wait_holds_for_an_agent_that_says_it_is_not_ready_until_it_says_otherwise() {
    use crate::aether::cloud::Project;
    let c = case();
    let memory = c.h.aether.assistant.memory().unwrap();
    memory.cloud_enable_for_test(&c.repo.repo);
    let stored = || -> Project { memory.cloud_projects().unwrap().remove(0) };
    let mut p = stored();
    p.waiting = vec!["aether/uno-a1b2c3".into()];
    memory.cloud_store(&mut p).unwrap();
    // The agent says it and is closed: nobody is left in its worktree.
    let closes = |said: &str| {
        c.event("uno", Kind::Message, 0, |e| e.text = Some(said.into()));
        c.event("uno", Kind::TurnEnd, 0, |_| {});
        c.event("uno", Kind::SessionEnd, 0, |_| {});
    };
    c.terminal("uno", |t| t.alive = false);
    closes("RAMA LISTA PARA INTEGRAR: no, falta la migración");
    let mut chats = Default::default();
    c.h.aether.cloud_waiting_tick(&mut chats);
    let held = stored();
    assert!(held.queue.is_empty() && held.waiting.len() == 1, "{:?}", held.notice);
    let why = held.notice.unwrap();
    assert!(why.contains("falta la migración"), "{why}");
    closes("RAMA LISTA PARA INTEGRAR: sí");
    c.h.aether.cloud_waiting_tick(&mut chats);
    let queued = stored();
    assert!(queued.waiting.is_empty() && queued.queue.len() == 1, "{:?}", queued.notice);
}

#[test]
fn a_turn_nobody_saw_end_is_asked_about_however_old_it_is() {
    let c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    // Asked for before; its last command started so long ago that it no longer counts as work.
    c.h.aether.scheduled.items.lock().unwrap()[0].created_ms = 1;
    c.event("uno", Kind::ToolStart, 3 * 60 * 60 * 1000, |e| e.tool = Some("Bash".into()));
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready", "it asks instead of integrating");
    assert!(c.said().last().unwrap().contains("El agente de «uno» se detuvo a medio trabajo."), "{:?}", c.said());
}

#[test]
fn what_an_agent_said_before_is_on_the_card_and_not_asked_again() {
    let c = case();
    c.event("uno", Kind::Message, QUIET, |e| e.text = Some("RAMA LISTA PARA INTEGRAR: no, falta la migración".into()));
    c.event("uno", Kind::TurnEnd, QUIET, |_| {});
    let question = c.ask("preauthorized");
    assert!(question.contains("El agente de «uno» dice que su rama no está lista: falta la migración."), "{question}");
    assert!(c.h.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(c.look(), "started");
    wait_background_outcome(&c.h, Duration::from_secs(120));
}

#[test]
fn a_watch_that_ended_before_the_work_or_a_stop_of_the_user_does_not_fail_the_batch() {
    let (repo, wt) = (Path::new("/tmp/repo"), Path::new("/tmp/wt1"));
    let item = sample_schedule(repo, vec![expected("m1", "uno", "aether/uno-1", wt)], Mode::Preauthorized);
    let mut m = mission("m1", "uno", "aether/uno-1", repo, wt);
    m.settled_ms = Some(item.created_ms + 1);
    for why in ["se alcanzó el tiempo máximo de vigilancia", "dejé de vigilarla al llegar al tiempo máximo; su agente puede seguir trabajando",
        "vigilancia interrumpida: sin conexión con las terminales", "la detuviste tú (la terminal terminó con código 1)"] {
        m.settled = Some(why.into());
        m.failed = m.settled.clone();
        assert_eq!(decide(&item, &[m.clone()]), Decision::Due, "{why}");
    }
}

#[test]
fn it_looks_again_by_itself_until_the_batch_goes_in() {
    let c = case();
    // A silence of 60 ms is quiet here, so it looks every 10 ms.
    c.quiet_after(60);
    c.h.aether.attach();
    c.terminal("uno", |t| t.idle_ms = Some(1));
    c.ask("confirm_when_ready");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((list_schedules_public(&c.h)["schedules"][0]["status"].as_str(), c.waiting_on()), (Some("waiting"), vec!["uno".into()]));
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while list_schedules_public(&c.h)["schedules"][0]["status"] != "ready" {
        assert!(std::time::Instant::now() < end, "nobody looked again");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn finished_open_agy_terminal_is_not_busy_while_dirty_or_active_one_stays_busy() {
    let c = case();
    let tree = c.tree("uno");
    c.terminal("uno", |t| {
        t.program = "agy".into();
        t.idle_ms = Some(8_000);
    });
    c.event("uno", Kind::Prompt, 20_000, |e| e.agent = Agent::Agy);
    c.event("uno", Kind::Message, 9_000, |e| {
        e.agent = Agent::Agy;
        e.text = Some("Informe final.\nRAMA LISTA PARA INTEGRAR: sí".into());
    });
    c.event("uno", Kind::TurnEnd, 8_000, |e| e.agent = Agent::Agy);

    let who = expected("m1", "uno", "aether/uno-a1b2c3", &tree);
    let mut m = mission("m1", "uno", "aether/uno-a1b2c3", &c.repo.repo, &tree);
    m.hosted = "t-uno".into();
    m.started_ms = 1;

    // Even while the terminal stays open and idle_ms < quiet_ms (120s), TurnEnd + clean commit is NOT busy
    // (both with a settled/absent mission and with an unsettled mission during its report delay).
    let sight = c.h.aether.sight();
    assert!(!super::super::awaiting::busy(&who, &[], sight.as_ref()), "open finished AGY terminal must not be busy");
    assert!(!super::super::awaiting::busy(&who, std::slice::from_ref(&m), sight.as_ref()), "confirmed TurnEnd on unsettled mission must not block integration");

    // Uncommitted changes keep the quiet open terminal busy (also protecting targets::select deferred scheduling).
    std::fs::write(tree.join("wip.txt"), "uncommitted").unwrap();
    let sight_dirty = c.h.aether.sight();
    assert!(super::super::awaiting::busy(&who, &[], sight_dirty.as_ref()), "uncommitted work must keep open agent busy");
    std::fs::remove_file(tree.join("wip.txt")).unwrap();

    // A new running tool flips the agent back to busy immediately.
    c.event("uno", Kind::ToolStart, 100, |e| {
        e.agent = Agent::Agy;
        e.tool = Some("run_command".into());
    });
    c.terminal("uno", |t| t.idle_ms = Some(100));
    let sight_working = c.h.aether.sight();
    assert!(super::super::awaiting::busy(&who, &[], sight_working.as_ref()), "active tool must keep agent busy");
}
