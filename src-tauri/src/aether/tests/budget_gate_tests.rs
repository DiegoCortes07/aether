//! odd/tasks/aether-c3-budget-attribution.md T2 (S2, S7): a cap that is reached stops AETHER's automatic launches and
//! asks instead, saying why and how to adjust; 80 % warns without blocking; the user's typed launches are never blocked.
use super::*;
use crate::persistence::budgets::BudgetKind;
use crate::persistence::usage_ledger::{PricingSource, Source, UsageRow};

const ROUTINE: &str = "organiza el recomendador por familias y proveedores";

fn routine_global() -> AutonomySettings { AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..none() } }

fn spawns(r: &Rig) -> usize { r.host.log.lock().unwrap().iter().filter(|l| l.starts_with("spawn ")).count() }

fn mission_rig(repo: &dispatch::worktree_tests::TempRepo) -> Rig {
    let call = one_call("dispatch_mission", serde_json::json!({"repo": repo.repo, "program": "claude", "slug": "familias", "task": "Organiza el recomendador por familias y proveedores"}));
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([call, r#"{"say":"Listo."}"#.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, routine_global());
    save_root(&r, &repo.root);
    r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    r
}

fn project(repo: &dispatch::worktree_tests::TempRepo) -> String { repo.repo.to_string_lossy().into_owned() }

fn cap_project(r: &Rig, repo: &dispatch::worktree_tests::TempRepo, usd: f64) {
    r.memory.budget_set(BudgetKind::ProjectDailyUsd, Some(&project(repo)), usd, "test", 10).unwrap();
}

pub(super) fn spend(r: &Rig, repo: &dispatch::worktree_tests::TempRepo, key: &str, usd: Option<f64>) {
    r.memory.usage_record(&UsageRow {
        ts_ms: crate::collector::now_ms() - 60_000, source: Source::AetherChat, project_key: Some(project(repo)), mission_id: None, session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: 1000, cached_input_tokens: 0, output_tokens: 100, estimated_usd: usd,
        pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown }, dedupe_key: key.into(),
    }).unwrap();
}

fn typed(r: &Rig, repo: &dispatch::worktree_tests::TempRepo) -> direct::Direct {
    r.aether.run_direct(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo": repo.repo, "program": "claude", "slug": "familias", "task": "Organiza el recomendador por familias y proveedores"}) }).unwrap()
}

#[test]
fn an_exceeded_project_cap_makes_a_routine_mission_ask_with_the_reason_and_how_to_adjust() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    spend(&r, &repo, "a", Some(2.51));
    let reply = r.aether.say(ROUTINE).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK") || reply.contains("Para esto necesito tu OK"), "{reply}");
    assert!(reply.contains("Presupuesto agotado: proyecto "), "{reply}");
    assert!(reply.contains("gastó US$2.51 de US$2.50 hoy (últimas 24 h)"), "{reply}");
    assert!(reply.contains("/budget set project 5") && reply.contains("o confirma esta vez"), "{reply}");
    assert_eq!(spawns(&r), 0, "asking starts nothing");
}

#[test]
fn the_users_yes_after_the_budget_question_launches_the_mission() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    spend(&r, &repo, "a", Some(2.51));
    r.aether.say(ROUTINE).unwrap();
    r.aether.say("sí").unwrap();
    assert_eq!(spawns(&r), 1, "an explicit yes authorizes the launch");
}

#[test]
fn an_exceeded_global_cap_also_makes_it_ask() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    r.memory.budget_set(BudgetKind::GlobalDailyUsd, None, 1.0, "test", 10).unwrap();
    spend(&r, &repo, "a", Some(1.0));
    let reply = r.aether.say(ROUTINE).unwrap().reply;
    assert!(reply.contains("Presupuesto agotado: global gastó US$1.00 de US$1.00 hoy"), "{reply}");
    assert!(reply.contains("/budget set global 2"), "{reply}");
    assert_eq!(spawns(&r), 0);
}

#[test]
fn under_the_cap_the_routine_mission_runs_alone_with_no_budget_text() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    spend(&r, &repo, "a", Some(0.50));
    assert_eq!(r.aether.say(ROUTINE).unwrap().reply, "Listo.");
    assert_eq!(spawns(&r), 1);
    assert!(r.prompts().iter().all(|p| !p.to_lowercase().contains("presupuesto")), "nothing about budgets under 80 %");
}

#[test]
fn at_80_percent_the_mission_runs_alone_and_the_warning_reaches_the_model() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    spend(&r, &repo, "a", Some(2.0));
    assert_eq!(r.aether.say(ROUTINE).unwrap().reply, "Listo.");
    assert_eq!(spawns(&r), 1, "a warning never blocks");
    let prompts = r.prompts();
    assert!(prompts.iter().any(|p| p.contains("Aviso de presupuesto") && p.contains("US$2.00 de US$2.50")), "{prompts:?}");
}

#[test]
fn a_typed_launch_is_never_blocked_by_an_exceeded_cap_only_annotated() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    spend(&r, &repo, "a", Some(2.51));
    let out = typed(&r, &repo);
    let direct::Direct::Answer(text) = &out else { panic!("{out:?}") };
    assert!(text.contains("Presupuesto agotado: proyecto "), "{text}");
    assert!(!text.contains("o confirma esta vez"), "the user already decided: {text}");
    assert_eq!(spawns(&r), 1);
}

#[test]
fn with_no_caps_set_the_launch_and_its_text_carry_no_budget_words() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    spend(&r, &repo, "a", Some(99.0));
    assert_eq!(r.aether.say(ROUTINE).unwrap().reply, "Listo.");
    assert_eq!(spawns(&r), 1);
    assert!(r.prompts().iter().all(|p| !p.to_lowercase().contains("presupuesto")));
    let typed_repo = dispatch::worktree_tests::temp_repo();
    let t = mission_rig(&typed_repo);
    let direct::Direct::Answer(text) = typed(&t, &typed_repo) else { panic!() };
    assert!(!text.to_lowercase().contains("presupuesto"), "{text}");
}

#[test]
fn unpriced_only_spend_under_a_usd_cap_does_not_block_and_says_sin_datos_once() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    cap_project(&r, &repo, 2.50);
    r.memory.budget_set(BudgetKind::GlobalDailyUsd, None, 5.0, "test", 10).unwrap();
    spend(&r, &repo, "a", None);
    spend(&r, &repo, "b", None);
    assert_eq!(r.aether.say(ROUTINE).unwrap().reply, "Listo.");
    assert_eq!(spawns(&r), 1, "unknown cost is not Exceeded");
    let prompts = r.prompts();
    let text = prompts.iter().find(|p| p.contains("Presupuesto en USD sin datos de costo")).expect("the note reaches the model");
    assert!(!text.contains("Presupuesto agotado"), "{text}");
    assert_eq!(text.matches("Presupuesto en USD sin datos").count(), 1, "said once, not per cap");
}

#[test]
fn the_world_mentions_budgets_only_when_one_is_at_warning_or_exceeded() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo);
    assert!(!r.aether.world().contains("Presupuesto"), "no caps, no line");
    cap_project(&r, &repo, 2.50);
    // The world also carries freshness words that depend on elapsed time; only its budget lines matter here.
    let budget_lines = |world: String| world.lines().filter(|l| l.contains("Presupuesto")).map(str::to_owned).collect::<Vec<_>>();
    spend(&r, &repo, "a", Some(0.10));
    assert!(budget_lines(r.aether.world()).is_empty(), "a cap that is Ok adds nothing: {}", r.aether.world());
    spend(&r, &repo, "b", Some(2.0));
    let world = r.aether.world();
    assert!(world.contains("Presupuesto: ") && world.contains("80 %"), "{world}");
    spend(&r, &repo, "c", Some(1.0));
    assert!(r.aether.world().contains("agotado"), "{}", r.aether.world());
}
