//! S2 over the typed API: a real mission's Git state and the exact bytes sent to its synthetic terminal.
use super::*;
use crate::aether::dispatch::worktree_tests::git;
use crate::aether::edit::handoff::FINISH_LINE;
use serde_json::json;

const WAIT: Duration = Duration::from_millis(250);
const TASK: &str = "agrega  dos tests para ñ y Ω";
const TRUST: &[&str] = &["Do you trust the files in this folder?", "1. Yes, proceed"];
const GAVE_UP: &str = "El agente de la misión «prueba» parece estar preguntándote algo (por ejemplo si confías en la carpeta). Respóndele en su terminal y usa /deliver prueba para pasarle la tarea aprobada.";

fn screen(r: &Rig, lines: &[&str]) {
    *r.host.tail.lock().unwrap() = lines.iter().map(|s| (*s).into()).collect();
}

fn dispatched(lines: &[&str]) -> (Rig, Vec<String>) {
    let r = rig_with_wait(Arc::new(workspace::SystemRunner), WAIT);
    screen(&r, lines);
    // The worktree exists at spawn, but delivery cannot start until spawn returns.
    // Four Git processes after the first screen read can exhaust the entire trust wait.
    let repo = r.t.repo.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    *r.host.on_spawn.lock().unwrap() = Some(Box::new(move || tx.send(snapshot(&repo)).unwrap()));
    let started = r.direct("dispatch_mission", json!({"repo": r.repo(), "program": "claude", "task": TASK, "slug": "prueba"}));
    assert!(matches!(&started, Direct::Answer(s) if s.contains("La tarea queda pendiente")), "{started:?}");
    assert!(wait_for(|| r.host.tail_reads.load(Ordering::SeqCst) > 0), "delivery read the screen");
    let git = rx.try_recv().expect("captured the worktree before task delivery");
    (r, git)
}

fn snapshot(repo: &std::path::Path) -> Vec<String> {
    [vec!["rev-parse", "HEAD"], vec!["status", "--porcelain"], vec!["show-ref"], vec!["worktree", "list", "--porcelain"]]
        .into_iter().map(|args| git(repo, &args)).collect()
}

fn said(r: &Rig, predicate: impl Fn(&str) -> bool) -> bool {
    r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: true } if predicate(text)))
}

fn input(r: &Rig) -> Vec<String> { r.writes().into_iter().filter(|w| w.starts_with("n5:")).collect() }

/// What the approved mission types: the task, what it may do on the web and AETHER's closing line.
fn typed() -> String { format!("{TASK} {} {FINISH_LINE}", crate::aether::mission_web::Policy::Ask.notice("claude")) }

fn delivered(r: &Rig, before: Vec<String>) {
    assert!(wait_for(|| said(r, |s| s == "Ya le pasé la tarea al agente nuevo (claude); aún no veo actividad suya.")), "automatic delivery did not resume");
    assert_eq!(input(r), [format!("n5:{}", typed()), "n5:\r".into()]);
    assert_eq!(r.audit("aether_task"), [(true, "ok".into())]);
    assert_eq!(snapshot(&r.t.repo), before);
    assert_eq!(r.model_calls(), 0);
}

fn deliver(r: &Rig, mission: &str) -> Result<Direct, String> {
    r.aether.run_direct(&Call { tool: "deliver_mission".into(), args: json!({"mission": mission}) })
}

/// 2026-12-22: two agents stood at Codex's hooks question for minutes, and the user learned it by asking.
#[test]
fn an_agent_that_stops_at_a_question_of_its_own_is_told_once_with_what_it_asks() {
    const HOOKS: [&str; 6] = ["Hooks need review", "6 hooks are new or changed.", "", "› 1. Review hooks", "  2. Trust all and continue", "  3. Continue without trusting (hooks won't run)"];
    let told = |r: &Rig| -> Vec<String> {
        r.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::Say { text, is_final: true } if text.contains("espera tu respuesta en su terminal") => Some(text.clone()), _ => None }).collect()
    };
    let (r, git) = dispatched(&HOOKS);
    assert!(wait_for(|| !told(&r).is_empty()), "nobody said that the agent is waiting");
    std::thread::sleep(WAIT);
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("«prueba»") && notices[0].contains("Hooks need review") && notices[0].contains("6 hooks are new or changed"), "{notices:?}");
    assert!(input(&r).is_empty(), "the question is the user's to answer");
    screen(&r, &[HOOKS[0], HOOKS[1], "Claude Code", "❯", "? for shortcuts"]);
    delivered(&r, git);
    assert_eq!(told(&r).len(), 1);
}

/// The host answers the folder question of a new agent by itself: a dialog that comes and goes is nobody's business.
#[test]
fn a_question_that_is_gone_at_once_is_not_told() {
    let r = rig_with_wait(Arc::new(workspace::SystemRunner), Duration::from_secs(12));
    screen(&r, TRUST);
    start(&r, "claude");
    assert!(wait_for(|| r.host.tail_reads.load(Ordering::SeqCst) > 1), "delivery read the screen");
    screen(&r, &["Claude Code", "❯", "? for shortcuts"]);
    assert!(wait_for(|| !input(&r).is_empty()), "the task goes in once the question is gone");
    assert!(!said(&r, |s| s.contains("espera tu respuesta en su terminal")));
}

#[test]
fn question_pauses_the_readiness_budget_but_not_the_total_cap() {
    let (r, git) = dispatched(TRUST);
    std::thread::sleep(WAIT * 2);
    assert!(!said(&r, |s| s.contains("parece estar preguntándote algo")), "the readiness deadline expired on a question");
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert!(wait_for(|| said(&r, |s| s == GAVE_UP)), "the total cap must stop the wait");
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn ending_a_mission_at_a_question_does_not_suggest_writing_to_a_dead_terminal() {
    let (r, git) = dispatched(TRUST);
    r.host.exit("n5", 1);
    assert!(wait_for(|| said(&r, |s| s.contains("terminal original") || s.contains("/deliver prueba"))));
    assert!(!said(&r, |s| s.contains("/deliver prueba") || s.contains("Respóndele")));
    assert!(said(&r, |s| s.contains("No le pasé la tarea") && s.contains("terminal original")));
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Refused("la terminal de la misión «prueba» ya no está activa en el host".into())));
    assert_eq!(r.confirms(), 0);
    assert!(input(&r).is_empty() && r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn duplicate_terminal_ids_cannot_authorize_a_delivery_retry() {
    let (r, git) = dispatched(TRUST);
    assert!(wait_for(|| said(&r, |s| s == GAVE_UP)));
    {
        let mut sessions = r.host.sessions.lock().unwrap();
        let duplicate = sessions.iter().find(|s| s.id == "n5").unwrap().clone();
        sessions.push(duplicate);
    }
    assert!(matches!(deliver(&r, "prueba"), Ok(Direct::Refused(_))));
    assert_eq!(r.confirms(), 0);
    assert!(input(&r).is_empty() && r.audit("aether_deliver_mission").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_cleared_question_is_not_reported_again_if_the_terminal_never_becomes_ready() {
    let (r, git) = dispatched(TRUST);
    screen(&r, &[]);
    assert!(wait_for(|| said(&r, |s| s.contains("/deliver prueba"))));
    assert!(!said(&r, |s| s.contains("Respóndele")));
    assert!(said(&r, |s| s.contains("no estuvo listo a tiempo")));
    assert!(input(&r).is_empty() && r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn after_trust_clears_the_exact_approved_task_is_delivered_automatically() {
    let (r, git) = dispatched(TRUST);
    std::thread::sleep(WAIT * 2);
    assert!(input(&r).is_empty(), "no text or Enter while the question is on screen");
    // The host returns a transcript, so the welcome screen can appear below the old question.
    screen(&r, &[TRUST[0], TRUST[1], "Claude Code", "❯", "? for shortcuts"]);
    delivered(&r, git);
}

#[test]
fn external_claude_submits_a_wrapped_task_after_manual_trust_clearance() {
    const CWD: &str = r"C:\Synthetic\OneDrive - Example\Desarrollo Power Platform";
    const ID: &str = "external-claude";
    const TASK: &str = "Revisa el flujo de Power Platform y explica cómo validarlo sin cambiar las reglas de trust";
    const DIALOG: [&str; 4] = [TRUST[0], "❯ 1. Yes, proceed", "  2. No, exit", "Enter to confirm · Esc to exit"];
    const EMPTY: [&str; 5] = ["Claude Code", "╭─────────────────────────────────────────────╮", "│ ❯                                           │", "╰─────────────────────────────────────────────╯", "  ? for shortcuts"];
    const WRAPPED: [&str; 7] = [EMPTY[0], EMPTY[1],
        "│ ❯ Revisa el flujo de Power Platform y       │",
        "│   explica cómo validarlo sin cambiar las    │",
        "│   reglas de trust                           │",
        EMPTY[3], EMPTY[4]];

    #[derive(Default)]
    struct State {
        cleared: bool,
        trust_reads: usize,
        echo_read: bool,
        writes: Vec<Vec<u8>>,
    }
    struct ClaudeHost {
        launch: SessionInfo,
        state: Mutex<State>,
    }
    impl Terminals for ClaudeHost {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![self.launch.clone()]) }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { unreachable!("already launched") }
        fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { unreachable!("synthetic launch") }
        fn kill(&self, _: &str) -> Result<(), TermError> { unreachable!("only observing delivery") }
        fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
            assert_eq!(id, ID);
            assert!(crate::terminal::protocol::accepts_owner(&self.launch, owner));
            let mut state = self.state.lock().unwrap();
            assert!(state.cleared, "Aether wrote into the live trust dialog: {bytes:?}");
            if bytes == b"\r" { assert!(state.echo_read, "Enter preceded observation of the wrapped echo"); }
            state.writes.push(bytes.to_vec());
            Ok(())
        }
        fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> {
            assert_eq!(id, ID);
            let state = self.state.lock().unwrap();
            let mut rows = DIALOG.map(String::from).to_vec();
            // Cursor repaints leave history and fragments in the transcript, not the intact composer.
            if state.cleared { rows.push(EMPTY[0].into()); }
            if !state.writes.is_empty() {
                rows.extend([WRAPPED[2], "explica cómo validarlo sincambiar las", "│ trust │"].map(String::from));
            }
            Ok(rows)
        }
        fn screen(&self, id: &str) -> Result<Vec<String>, TermError> {
            assert_eq!(id, ID);
            let mut state = self.state.lock().unwrap();
            let rows: &[&str] = if !state.cleared {
                state.trust_reads += 1;
                &DIALOG
            } else if state.writes.is_empty() || state.writes.last().is_some_and(|bytes| bytes.as_slice() == b"\r") {
                &EMPTY
            } else {
                state.echo_read = true;
                &WRAPPED
            };
            Ok(rows.iter().copied().map(String::from).collect())
        }
    }

    let r = rig();
    // The external path exists only as host metadata; no access to OneDrive or real Claude process.
    let host = Arc::new(ClaudeHost { launch: agent(ID, "claude", "Power Platform", CWD, true), state: Mutex::default() });
    r.aether.assistant.set_terminals(host.clone());
    r.aether.deliver_later(ID.into(), TASK.into(), false);
    assert!(wait_for(|| host.state.lock().unwrap().trust_reads >= 2), "delivery did not poll the trust dialog");
    {
        let mut state = host.state.lock().unwrap();
        assert!(state.writes.is_empty(), "no text or Enter while trust is live");
        assert!(r.audit("aether_task").is_empty());
        state.cleared = true; // Simulate the user clearing trust, without an Aether write.
    }
    assert!(wait_for(|| said(&r, |s| s == "Ya le pasé la tarea al agente nuevo (claude); aún no veo actividad suya.")),
        "delivery did not submit: writes {:?}; events {:?}", host.state.lock().unwrap().writes, r.events.lock().unwrap().iter().filter_map(|e| match e {
            AetherEvent::Say { text, .. } => Some(text), _ => None,
        }).collect::<Vec<_>>());
    assert_eq!(host.state.lock().unwrap().writes, [TASK.as_bytes().to_vec(), b"\r".to_vec()]);
    assert_eq!(r.audit("aether_task"), [(true, "ok".into())]);
    assert_eq!(r.model_calls(), 0);
}

/// 2026-12-19, twice: Claude Code folded the task into «[Pasted text #1 +N lines]», drew «paste again to expand» in its
/// footer, and Aether reported a question instead of pressing Enter.
#[test]
fn claude_gets_its_enter_when_its_input_folds_the_task_into_a_paste_marker() {
    const ID: &str = "folding-claude";
    const RULE: &str = "────────────────────────────────────────────────────────────────────";
    const BANNER: [&str; 4] = [" ▐▛███▜▌   Claude Code v2.1.353", "▝▜█████▛▘  Fable 5.2 · Claude Max", "  ▘▘ ▝▝    ~\\Aether-worktrees\\demo", ""];
    const EMPTY: [&str; 4] = [RULE, "❯ ", RULE, "  ⏵⏵ bypass permissions on (shift+tab to cycle)"];
    const FOLDED: [&str; 4] = [RULE, "❯ [Pasted text #1 +41 lines]", RULE, "  ⏵⏵ bypass permissions on (shift+tab to cycle)                 paste again to expand"];

    #[derive(Default)]
    struct State {
        marker_read: bool,
        writes: Vec<Vec<u8>>,
    }
    struct FoldingClaude {
        launch: SessionInfo,
        state: Mutex<State>,
    }
    impl FoldingClaude {
        /// The input holds the task from the moment its text arrives until Enter sends it.
        fn holds_task(state: &State) -> bool { state.writes.last().is_some_and(|bytes| bytes.as_slice() != b"\r") }
    }
    impl Terminals for FoldingClaude {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![self.launch.clone()]) }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { unreachable!("already launched") }
        fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { unreachable!("synthetic launch") }
        fn kill(&self, _: &str) -> Result<(), TermError> { unreachable!("only observing delivery") }
        fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
            assert_eq!(id, ID);
            assert!(crate::terminal::protocol::accepts_owner(&self.launch, owner));
            let mut state = self.state.lock().unwrap();
            if bytes == b"\r" { assert!(state.marker_read, "Enter preceded observation of the folded task"); }
            state.writes.push(bytes.to_vec());
            Ok(())
        }
        // The transcript keeps what was drawn in the order it arrived: the empty input, then the folded one.
        fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> {
            assert_eq!(id, ID);
            let state = self.state.lock().unwrap();
            let mut rows: Vec<String> = BANNER.iter().chain(&EMPTY).copied().map(String::from).collect();
            if !state.writes.is_empty() { rows.extend(FOLDED.map(String::from)); }
            Ok(rows)
        }
        fn screen(&self, id: &str) -> Result<Vec<String>, TermError> {
            assert_eq!(id, ID);
            let mut state = self.state.lock().unwrap();
            let input = if Self::holds_task(&state) { state.marker_read = true; &FOLDED } else { &EMPTY };
            Ok(BANNER.iter().chain(input).copied().map(String::from).collect())
        }
    }

    let task = "Lee primero el handoff de la misión y corrige los tres defectos con sus pruebas. ".repeat(12);
    let task = task.trim();
    let r = rig();
    let host = Arc::new(FoldingClaude { launch: agent(ID, "claude", "demo", r"C:\Synthetic\demo", true), state: Mutex::default() });
    r.aether.assistant.set_terminals(host.clone());
    r.aether.deliver_later(ID.into(), task.into(), false);
    assert!(wait_for(|| said(&r, |s| s.contains("(claude)"))), "delivery reported nothing: writes {:?}", host.state.lock().unwrap().writes.len());
    let reports: Vec<String> = r.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::Say { text, .. } => Some(text.clone()), _ => None }).collect();
    assert!(!reports.iter().any(|s| s.contains("preguntándote")), "{reports:?}");
    assert!(reports.iter().any(|s| s.starts_with("Ya le pasé la tarea al agente nuevo (claude)")), "{reports:?}");
    assert_eq!(host.state.lock().unwrap().writes, [task.as_bytes().to_vec(), b"\r".to_vec()]);
    assert_eq!(r.audit("aether_task"), [(true, "ok".into())]);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn typed_delivery_after_give_up_uses_a_card_yes_and_the_original_bytes() {
    let (r, git) = dispatched(TRUST);
    assert!(wait_for(|| said(&r, |s| s.contains("parece estar preguntándote algo"))));
    assert_eq!(deliver(&r, "inexistente"), Ok(Direct::Refused("no hay ninguna misión «inexistente» en esta sesión; /missions las lista".into())));
    let cards = r.confirms();
    assert_eq!(cards, 0);
    let session = r.host.sessions.lock().unwrap().pop().unwrap();
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Refused("la terminal de la misión «prueba» ya no está activa en el host".into())));
    assert_eq!(r.confirms(), cards);
    assert!(r.aether.question_expires().is_none());
    assert!(r.audit("aether_deliver_mission").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    r.host.sessions.lock().unwrap().push(session);
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Asked("Para esto necesito tu OK: voy a pasarle la tarea aprobada de la misión «prueba» a t-n5 cuando su terminal esté lista. ¿Lo hago? (responde sí o no)".into())));
    assert_eq!(r.confirms(), cards + 1);
    let event_log = r.events.lock().unwrap();
    assert!(event_log.iter().any(|e| matches!(e, AetherEvent::Confirm { title, parts, .. }
        if title == "aether_deliver_mission" && parts.iter().any(|p| p.label == "Tarea aprobada" && p.text == typed()))));
    drop(event_log);
    assert!(r.audit("aether_deliver_mission").is_empty());
    assert_eq!(r.aether.say_with("sí", true).unwrap().reply, "Por seguridad, reenviar la tarea de una misión solo lo autorizo si lo escribes con el teclado. Por voz solo puedes decir «no».");
    assert!(input(&r).is_empty());
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. La tarea aprobada de la misión «prueba» queda pendiente hasta que su terminal esté lista.");
    assert!(input(&r).is_empty(), "the yes confirms AETHER's card, not the terminal's trust prompt");
    screen(&r, &["ready"]);
    delivered(&r, git);
    assert_eq!(r.audit("aether_deliver_mission"), [(true, "ok".into())]);
    assert_eq!(deliver(&r, "prueba"), Ok(Direct::Refused("la tarea de la misión «prueba» ya se envió a su terminal".into())));
    assert_eq!(r.confirms(), cards + 1);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn stop_all_during_the_question_wait_cancels_without_writing() {
    let (r, git) = dispatched(TRUST);
    r.aether.stop_all();
    screen(&r, &["ready"]);
    std::thread::sleep(WAIT * 2);
    assert!(!said(&r, |s| s == GAVE_UP || s.starts_with("Ya le pasé")));
    assert!(input(&r).is_empty());
    assert!(r.audit("aether_task").is_empty());
    assert_eq!(snapshot(&r.t.repo), git);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_ready_agent_still_gets_its_task_without_a_second_card() {
    let (r, git) = dispatched(&["ready"]);
    delivered(&r, git);
    assert_eq!(r.confirms(), 0);
}
