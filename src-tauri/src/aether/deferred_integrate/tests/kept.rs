//! What waits outlives the window it was asked in, and one window at a time attends it.
use super::awaiting::{case, Case, QUIET};
use super::*;
use crate::aether::worktree_tools::tests::{commit_file, git_head, harness_over, Harness};
use crate::aether::Call;

/// A window over `memory` that sees the terminals of `c`.
fn over(c: &Case, memory: Arc<Memory>) -> Harness {
    let h = harness_over(&[""], memory);
    h.aether.assistant.set_terminals(c.host.clone());
    h
}

/// A case whose window keeps what waits in a file, as the real one does.
fn on_disk() -> Case {
    let mut c = case();
    let memory = Memory::open(&c.repo.root.join("radar.db")).unwrap();
    memory.set_settings(&crate::persistence::AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&c.repo.root.to_string_lossy(), 2).unwrap();
    c.h = over(&c, Arc::new(memory));
    c
}

/// Another window, with the one of `c` still open.
fn window(c: &Case) -> Harness { over(c, c.h.memory.clone()) }

/// Closes AETHER and opens it again.
fn reopen(c: &mut Case) {
    let memory = c.h.memory.clone();
    c.h = harness_over(&[""], Arc::new(Memory::open_in_memory().unwrap()));
    c.h = over(c, memory);
}

/// Runs `act` while the database of `c` fails for what waits.
fn without_disk<T>(c: &Case, act: impl FnOnce() -> T) -> T {
    let rename = |from: &str, to: &str| {
        rusqlite::Connection::open(c.repo.root.join("radar.db")).unwrap().execute_batch(&format!("ALTER TABLE {from} RENAME TO {to};")).unwrap()
    };
    rename("aether_deferred_integrations", "away");
    let done = act();
    rename("away", "aether_deferred_integrations");
    done
}

/// The cards shown, by what they ask.
fn cards(h: &Harness) -> Vec<String> {
    h.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::Confirm { what, .. } => Some(what.clone()), _ => None }).collect()
}

fn cancel(h: &Harness, repo: &Path) -> String {
    let call = Call { tool: "cancel_scheduled_integration".into(), args: json!({ "repo": repo.to_string_lossy() }) };
    match h.aether.run_tool(&call, 16_000) { ToolOutcome::Result(text) | ToolOutcome::Ask(text) => text }
}

#[test]
fn a_batch_goes_on_waiting_when_aether_is_opened_again_and_its_yes_is_asked_for_once() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    let said = |x: &DeferredIntegration| (x.id.clone(), x.repo.clone(), x.base.clone(), x.missions.clone(), x.strategy, x.verify, x.created_ms);
    // A copy of the batch itself would keep it attended after its window closed.
    let before = said(&c.h.aether.scheduled.list()[0]);
    reopen(&mut c);
    let after = c.h.aether.scheduled.list().remove(0);
    assert_eq!(said(&after), before);
    assert_eq!(after.mode, Mode::ConfirmWhenReady, "nothing acts just because it was loaded");

    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    let asked = cards(&c.h);
    assert!(asked.len() == 1 && asked[0].contains("cuando terminen [uno]") && asked[0].contains("La programaste en una ventana de AETHER que ya se cerró"), "{asked:?}");
    assert!(c.h.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(c.h.aether.scheduled.list().len(), 1, "it is the same one");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "started");
    wait_background_outcome(&c.h, std::time::Duration::from_secs(120));
}

#[test]
fn without_a_new_yes_the_batch_is_asked_for_when_it_is_ready() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    reopen(&mut c);
    assert_eq!(c.look(), "waiting");
    assert_eq!(c.h.aether.say("no").unwrap().reply, "De acuerdo. Sigue en espera: te preguntaré cuando esté lista.");
    // It is not asked again, not even by the next AETHER.
    reopen(&mut c);
    assert_eq!(c.look(), "waiting");
    assert_eq!(cards(&c.h), Vec::<String>::new());
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
}

#[test]
fn only_what_still_waits_is_kept() {
    let ends: [fn(&Case); 3] = [
        |c| { c.h.aether.scheduled.cancel_by_id(&c.h.aether.scheduled.list()[0].id, "cancelada por el usuario").unwrap(); },
        |c| c.h.aether.stop_all(),
        |c| { c.terminal("uno", |t| t.idle_ms = Some(QUIET)); assert_eq!(c.look(), "ready"); },
    ];
    for end in ends {
        let mut c = on_disk();
        c.terminal("uno", |t| t.idle_ms = Some(500));
        c.ask("confirm_when_ready");
        reopen(&mut c);
        assert_eq!(c.h.aether.scheduled.waiting().len(), 1);
        end(&c);
        reopen(&mut c);
        assert!(c.h.aether.scheduled.list().is_empty());
    }
}

#[test]
fn a_batch_that_could_not_be_kept_says_so_and_still_goes_in() {
    let fails: [fn(&Case) -> String; 2] = [
        |c| without_disk(c, || c.ask("confirm_when_ready")),
        // It cannot be locked, so another window could take it for its own.
        |c| { std::fs::write(c.repo.root.join("deferred"), "").unwrap(); c.ask("confirm_when_ready") },
    ];
    for ask in fails {
        let c = on_disk();
        let said = ask(&c);
        assert!(said.ends_with("No pude guardarla en disco: se perderá si cierras AETHER."), "{said}");
        assert!(window(&c).aether.scheduled.list().is_empty());
        assert_eq!(c.look(), "ready");
    }
}

#[test]
fn a_batch_that_ended_while_the_database_failed_does_not_come_back() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    let said = without_disk(&c, || cancel(&c.h, &c.repo.repo));
    assert!(said.starts_with("Cancelada(s) 1"), "{said}");
    assert_eq!(c.look(), "cancelled");
    reopen(&mut c);
    assert!(c.h.aether.scheduled.list().is_empty());
}

#[test]
fn a_batch_belongs_to_the_window_it_was_asked_in_while_that_one_is_open() {
    let c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    let other = window(&c);
    other.aether.scheduled_tick();
    let shown = list_schedules_public(&other);
    assert_eq!((shown["waiting"].as_u64(), shown["schedules"][0]["attendedBy"].as_str()), (Some(1), Some("otra ventana de AETHER")), "{shown}");
    assert_eq!(shown["schedules"][0]["mode"], "preauthorized", "{shown}");
    // The other one looks first when the work ends, and leaves it alone.
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    other.aether.scheduled_tick();
    assert_eq!(cards(&other), Vec::<String>::new());
    assert_eq!(c.look(), "started");
    let outcome = wait_background_outcome(&c.h, std::time::Duration::from_secs(120));
    assert!(outcome.starts_with("Hecho."), "{outcome}");
    assert_eq!(list_schedules_public(&other)["count"], 0);
}

#[test]
fn another_window_takes_over_what_waits_when_its_own_closes() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    let other = window(&c);
    other.aether.scheduled_tick();
    assert_eq!(cards(&other), Vec::<String>::new());
    c.h = other;
    assert_eq!(c.look(), "waiting");
    assert_eq!(cards(&c.h).len(), 1, "it asks for a new yes");
}

#[test]
fn a_batch_can_be_cancelled_from_another_window_and_its_own_says_so() {
    let ends: [fn(&Harness, &Path); 2] = [
        |h, repo| assert!(cancel(h, repo).starts_with("Cancelada(s) 1 integración(es) diferida(s)")),
        |h, _| h.aether.stop_all(),
    ];
    for end in ends {
        let c = on_disk();
        c.terminal("uno", |t| t.idle_ms = Some(500));
        c.preauthorize();
        let before = git_head(&c.repo.repo);
        end(&window(&c), &c.repo.repo);
        c.terminal("uno", |t| t.idle_ms = Some(QUIET));
        assert_eq!((c.look(), c.look()), ("cancelled".into(), "cancelled".into()));
        assert!(c.said().len() == 1 && c.said()[0].contains("otra ventana de AETHER la canceló"), "{:?}", c.said());
        assert_eq!(git_head(&c.repo.repo), before);
    }
}

#[test]
fn a_cancel_that_does_not_reach_the_other_window_is_not_said_to_be_nothing() {
    let c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    let other = window(&c);
    let (said, listed) = without_disk(&c, || (cancel(&other, &c.repo.repo), list_schedules_public(&other)));
    assert!(said.starts_with("refused:") && said.contains("no pude leer las integraciones guardadas"), "{said}");
    assert!(listed["unread"].as_str().is_some_and(|why| why.contains("otras ventanas de AETHER")), "{listed}");
    assert!(list_schedules_public(&other).get("unread").is_none());
    assert!(cancel(&other, &c.repo.repo).starts_with("Cancelada(s) 1"));
    assert_eq!(c.look(), "cancelled");
}

#[test]
fn a_yes_given_here_after_a_cancel_elsewhere_is_good_in_this_window_only() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    reopen(&mut c);
    assert_eq!(c.look(), "waiting");
    let other = window(&c);
    assert!(cancel(&other, &c.repo.repo).starts_with("Cancelada(s) 1"));
    assert!(c.h.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    other.aether.scheduled_tick();
    assert_eq!(cards(&other), Vec::<String>::new());
    assert_eq!(list_schedules_public(&other)["schedules"][0]["attendedBy"], "otra ventana de AETHER");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "started");
    wait_background_outcome(&c.h, std::time::Duration::from_secs(120));
}

#[test]
fn two_windows_never_act_on_the_same_batch() {
    // Over a disk without locks both attend it, and the first one that acts has it.
    let c = case();
    c.ask("confirm_when_ready");
    let (other, third) = (window(&c), window(&c));
    assert_eq!(c.look(), "ready");
    let said = cancel(&third, &c.repo.repo);
    assert!(said.starts_with("refused:"), "what another window already asks for is not said to be cancelled: {said}");
    other.aether.scheduled_tick();
    assert_eq!(list_schedules_public(&other)["schedules"][0]["status"], "cancelled");
    assert_eq!(cards(&other), Vec::<String>::new());
}

#[test]
fn a_branch_integrated_while_aether_was_closed_stays_out() {
    let mut c = on_disk();
    c.terminal("dos", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    commit_file(&c.tree("uno"), "otro.txt", "x");
    assert_eq!(c.look(), "waiting");
    git(&c.repo.repo, &["merge", "-q", "--no-ff", "--no-edit", "aether/uno-a1b2c3"]);
    git(&c.repo.repo, &["worktree", "remove", &c.tree("uno").to_string_lossy()]);
    git(&c.repo.repo, &["branch", "-q", "-d", "aether/uno-a1b2c3"]);
    c.host.list.lock().unwrap().retain(|t| t.title != "uno");
    c.terminal("dos", |t| t.idle_ms = Some(QUIET));
    reopen(&mut c);
    assert_eq!(c.look(), "ready");
    assert!(c.said()[0].contains("Fuera: «uno» (ya no existe y su último commit ya está en «main»)"), "{:?}", c.said());
}

#[test]
fn a_damaged_row_does_not_hide_the_others() {
    let mut c = on_disk();
    c.ask("confirm_when_ready");
    c.h.memory.deferred_add("int-rota", 1, "{").unwrap();
    reopen(&mut c);
    assert_eq!(c.h.aether.scheduled.waiting().len(), 1);
}

#[test]
fn aether_looks_at_what_waited_as_soon_as_it_is_opened() {
    let mut c = on_disk();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    reopen(&mut c);
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    c.quiet_after(60);
    c.h.aether.attach();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while list_schedules_public(&c.h)["schedules"][0]["status"] != "ready" {
        assert!(std::time::Instant::now() < end, "nobody looked");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
