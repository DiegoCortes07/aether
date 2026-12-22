//! What waits outlives the window it was asked in.
use super::awaiting::{case, Case, QUIET};
use super::*;
use crate::aether::worktree_tools::tests::{commit_file, harness_over, Harness};
use crate::aether::Call;

/// Another AETHER over the same disk and the same terminals.
fn window(c: &Case) -> Harness {
    let h = harness_over(&[""], c.h.memory.clone());
    h.aether.assistant.set_terminals(c.host.clone());
    h
}

/// The cards shown, by what they ask.
fn cards(h: &Harness) -> Vec<String> {
    h.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::Confirm { what, .. } => Some(what.clone()), _ => None }).collect()
}

#[test]
fn a_batch_goes_on_waiting_when_aether_is_opened_again_and_its_yes_is_asked_for_once() {
    let mut c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    let before = c.h.aether.scheduled.list().remove(0);
    c.h = window(&c);
    let after = c.h.aether.scheduled.list().remove(0);
    let said = |x: &DeferredIntegration| (x.id.clone(), x.repo.clone(), x.base.clone(), x.missions.clone(), x.strategy, x.verify, x.created_ms);
    assert_eq!(said(&after), said(&before));
    assert_eq!(after.mode, Mode::ConfirmWhenReady, "nothing acts just because it was loaded");

    assert_eq!((c.look(), c.look()), ("waiting".into(), "waiting".into()));
    let asked = cards(&c.h);
    assert!(asked.len() == 1 && asked[0].contains("cuando terminen [uno]") && asked[0].contains("La programaste antes de abrir esta ventana"), "{asked:?}");
    assert!(c.h.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(c.h.aether.scheduled.list().len(), 1, "it is the same one");
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "started");
    wait_background_outcome(&c.h, std::time::Duration::from_secs(120));
}

#[test]
fn without_a_new_yes_the_batch_is_asked_for_when_it_is_ready() {
    let mut c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.h = window(&c);
    assert_eq!(c.look(), "waiting");
    c.h.aether.say("no").unwrap();
    // It is not asked again, not even by the next AETHER.
    c.h = window(&c);
    assert_eq!(c.look(), "waiting");
    assert_eq!(cards(&c.h), Vec::<String>::new());
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
}

#[test]
fn only_what_still_waits_is_kept() {
    let ends: [fn(&Case); 3] = [
        |c| { c.h.aether.scheduled.cancel_by_id(&c.h.aether.scheduled.list()[0].id, "cancelada por el usuario"); },
        |c| c.h.aether.stop_all(),
        |c| { c.terminal("uno", |t| t.idle_ms = Some(QUIET)); assert_eq!(c.look(), "ready"); },
    ];
    for end in ends {
        let mut c = case();
        c.terminal("uno", |t| t.idle_ms = Some(500));
        c.ask("confirm_when_ready");
        assert_eq!(window(&c).aether.scheduled.waiting().len(), 1);
        end(&c);
        c.h = window(&c);
        assert!(c.h.aether.scheduled.list().is_empty());
    }
}

#[test]
fn a_batch_that_could_not_be_kept_says_so_and_still_goes_in() {
    let mut c = case();
    let db = c.repo.root.join("radar.db");
    let memory = Arc::new(Memory::open(&db).unwrap());
    memory.set_settings(&crate::persistence::AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&c.repo.root.to_string_lossy(), 2).unwrap();
    c.h = harness_over(&[""], memory);
    c.h.aether.assistant.set_terminals(c.host.clone());
    let rename = |from: &str, to: &str| rusqlite::Connection::open(&db).unwrap().execute_batch(&format!("ALTER TABLE {from} RENAME TO {to};")).unwrap();
    // The database fails for that write only.
    rename("aether_deferred_integrations", "away");
    let said = c.ask("confirm_when_ready");
    rename("away", "aether_deferred_integrations");
    assert!(said.ends_with("No pude guardarla en disco: se perderá si cierras AETHER."), "{said}");
    assert_eq!(c.look(), "ready");
    drop(c.h);
}

#[test]
fn two_windows_never_act_on_the_same_batch() {
    let c = case();
    c.ask("confirm_when_ready");
    let (other, third) = (window(&c), window(&c));
    assert_eq!(c.look(), "ready");
    let repo = c.repo.repo.to_string_lossy();
    let cancel = Call { tool: "cancel_scheduled_integration".into(), args: json!({ "repo": repo }) };
    let ToolOutcome::Result(said) = third.aether.run_tool(&cancel, 16_000) else { panic!("cancelling asks nothing") };
    assert!(said.starts_with("refused:"), "what another window already asks for is not said to be cancelled: {said}");
    other.aether.scheduled_tick();
    let late = &list_schedules_public(&other)["schedules"][0];
    assert_eq!((late["status"].as_str(), late["detail"].as_str()), (Some("cancelled"), Some("la atendió otra ventana de AETHER")));
    assert_eq!(cards(&other), Vec::<String>::new());
}

#[test]
fn a_branch_integrated_while_aether_was_closed_stays_out() {
    let mut c = case();
    c.terminal("dos", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    commit_file(&c.tree("uno"), "otro.txt", "x");
    assert_eq!(c.look(), "waiting");
    git(&c.repo.repo, &["merge", "-q", "--no-ff", "--no-edit", "aether/uno-a1b2c3"]);
    git(&c.repo.repo, &["worktree", "remove", &c.tree("uno").to_string_lossy()]);
    git(&c.repo.repo, &["branch", "-q", "-d", "aether/uno-a1b2c3"]);
    c.host.list.lock().unwrap().retain(|t| t.title != "uno");
    c.terminal("dos", |t| t.idle_ms = Some(QUIET));
    c.h = window(&c);
    assert_eq!(c.look(), "ready");
    assert!(c.said()[0].contains("Fuera: «uno» (ya no existe y su último commit ya está en «main»)"), "{:?}", c.said());
}

#[test]
fn a_damaged_row_does_not_hide_the_others() {
    let c = case();
    c.ask("confirm_when_ready");
    c.h.memory.deferred_add("int-rota", 1, "{").unwrap();
    assert_eq!(window(&c).aether.scheduled.waiting().len(), 1);
}

#[test]
fn aether_looks_at_what_waited_as_soon_as_it_is_opened() {
    let mut c = case();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    c.h = window(&c);
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    *c.h.aether.settle.lock().unwrap() = watch::Settle { active_ms: 10, idle_ms: 60, max_ms: 60_000 };
    c.h.aether.attach();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while list_schedules_public(&c.h)["schedules"][0]["status"] != "ready" {
        assert!(std::time::Instant::now() < end, "nobody looked");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
