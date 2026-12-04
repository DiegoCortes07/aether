//! `/budget` (C3 T3): consumption, caps set and cleared, against a real in-memory `Memory` so what is stored and
//! audited is read back, never assumed.
use super::*;
use crate::persistence::budgets::BudgetKind;
use crate::persistence::usage_ledger::{PricingSource, Source, UsageRow};
use crate::persistence::{Memory, MissionBrief};
use std::sync::mpsc::channel;

struct Mem {
    memory: Option<Arc<Memory>>,
    folder: &'static str,
}

impl Engine for Mem {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
    fn live_memory(&self) -> Option<Arc<Memory>> { self.memory.clone() }
    fn session_folder(&self, row: &str) -> Option<String> { (row == "s1").then(|| self.folder.to_owned()) }
}

fn setup_in(folder: &'static str) -> (Arc<Memory>, Panel) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let engine = Arc::new(Mem { memory: Some(memory.clone()), folder });
    let (_tx, rx) = channel();
    (memory, Panel::new(engine, rx))
}

fn setup() -> (Arc<Memory>, Panel) { setup_in("C:/work/proj/sub") }

fn audits(memory: &Memory) -> usize {
    memory.audit_list(500).iter().filter(|e| e.action_kind.starts_with("budget_")).count()
}

fn last_output(panel: &Panel) -> String {
    match panel.log().entries().last() {
        Some(Entry::Output { body, .. }) => body.clone(),
        other => panic!("expected an output entry, got {other:?}"),
    }
}

fn row(key: &str, ts: u64, project: &str, mission: Option<&str>, usd: Option<f64>, tokens: (u64, u64, u64)) -> UsageRow {
    UsageRow {
        ts_ms: ts, source: Source::AetherChat, project_key: Some(project.into()), mission_id: mission.map(str::to_owned), session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: tokens.0, cached_input_tokens: tokens.1, output_tokens: tokens.2, estimated_usd: usd,
        pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown }, dedupe_key: key.into(),
    }
}

fn mission(memory: &Memory, id: &str, worktree: &str) {
    memory.mission_brief_save(&MissionBrief { id: id.into(), created_ms: 1, slug: "menu".into(), branch: "b".into(), worktree: worktree.into(), objective: "o".into(), why: None }).unwrap();
}

fn caps(memory: &Memory) -> Vec<(BudgetKind, String, f64)> {
    memory.budget_list().unwrap().into_iter().map(|b| (b.kind, b.scope_key, b.cap)).collect()
}

fn usage() -> String { crate::tui::commands::direct::usage_note("budget") }

#[test]
fn bare_budget_shows_today_and_week_for_global_project_and_mission_with_cache_and_cost() {
    let (memory, mut panel) = setup();
    mission(&memory, "abc123", "C:/work/proj");
    let now = crate::collector::now_ms();
    memory.usage_record(&row("a", now - 1_000, "C:/work/proj/sub", None, Some(0.5), (1000, 400, 200))).unwrap();
    memory.usage_record(&row("b", now - 3 * 86_400_000, "C:/work/proj/sub", None, Some(1.0), (500, 0, 100))).unwrap();
    memory.usage_record(&row("c", now - 2_000, "C:/other", None, None, (10, 0, 5))).unwrap();
    memory.budget_set(BudgetKind::GlobalDailyUsd, None, 1.0, "test", now).unwrap();
    let before = audits(&memory);
    panel.run_command_scoped("budget", Some("s1"));
    let body = last_output(&panel);
    for needle in ["Global", "Proyecto", "C:/work/proj/sub", "Misión abc123", "hoy", "semana", "1000", "400", "200", "cache hit 40 %", "US$0.50", "US$1.50"] {
        assert!(body.contains(needle), "{needle}: {body}");
    }
    // The global scope has an unpriced row today: a lower bound, not a total.
    assert!(body.contains("al menos US$0.50"), "{body}");
    assert!(body.contains("global_daily_usd") || body.contains("global"), "{body}");
    assert!(body.contains("aviso") || body.contains("ok") || body.contains("agotado"), "{body}");
    assert_eq!(audits(&memory), before, "reading changes nothing");
}

#[test]
fn bare_budget_says_sin_datos_and_never_zero_when_nothing_is_known() {
    let (memory, mut panel) = setup();
    panel.run_command_scoped("budget", None);
    let body = last_output(&panel);
    assert!(body.contains("sin datos de uso"), "{body}");
    assert!(!body.contains("US$0"), "{body}");

    let now = crate::collector::now_ms();
    memory.usage_record(&row("u", now - 5, "C:/work/proj/sub", None, None, (100, 0, 0))).unwrap();
    panel.run_command_scoped("budget", Some("s1"));
    let body = last_output(&panel);
    assert!(body.contains("costo: sin datos") && body.contains("cache hit 0 %"), "{body}");
    let (m2, mut p2) = setup_in("C:/z");
    m2.usage_record(&row("v", now - 5, "C:/z", None, None, (0, 0, 50))).unwrap();
    p2.run_command_scoped("budget", Some("s1"));
    let zero_input = last_output(&p2);
    assert!(zero_input.contains("cache hit sin datos"), "{zero_input}");
}

#[test]
fn budget_set_stores_audited_caps_for_the_selected_project_and_mission() {
    let (memory, mut panel) = setup();
    mission(&memory, "abc123", "C:/work/proj");
    panel.run_command_scoped("budget set mission 2.50", Some("s1"));
    assert!(panel.note().unwrap().contains("2.50"), "{:?}", panel.note());
    panel.run_command_scoped("budget set project 5", Some("s1"));
    panel.run_command_scoped("budget set mission-tokens 200000", Some("s1"));
    panel.run_command_scoped("budget set global 10", None);
    assert_eq!(
        caps(&memory),
        vec![
            (BudgetKind::GlobalDailyUsd, String::new(), 10.0),
            (BudgetKind::MissionMaxTokens, "abc123".into(), 200000.0),
            (BudgetKind::MissionMaxUsd, "abc123".into(), 2.5),
            (BudgetKind::ProjectDailyUsd, (if cfg!(windows) { "c:/work/proj/sub" } else { "C:/work/proj/sub" }).into(), 5.0),
        ],
    );
    assert_eq!(audits(&memory), 4);
    let audit = memory.audit_list(500).into_iter().find(|e| e.action_kind == "budget_set").unwrap();
    assert!(audit.payload.contains("/budget set"), "{}", audit.payload);
}

#[test]
fn budget_set_takes_explicit_project_and_mission_flags() {
    let (memory, mut panel) = setup();
    panel.run_command_scoped("budget set project 3 --project C:/elsewhere/app", None);
    panel.run_command_scoped("budget set mission 1.25 --mission ff00ee", None);
    let got = caps(&memory);
    assert!(got.iter().any(|c| c.0 == BudgetKind::ProjectDailyUsd && c.1.ends_with("elsewhere/app") && c.2 == 3.0), "{got:?}");
    assert!(got.iter().any(|c| c.0 == BudgetKind::MissionMaxUsd && c.1 == "ff00ee" && c.2 == 1.25), "{got:?}");
}

#[test]
fn budget_set_refuses_when_the_scope_cannot_be_determined() {
    let (memory, mut panel) = setup();
    panel.run_command_scoped("budget set project 5", None);
    assert!(panel.note().unwrap().contains("proyecto"), "{:?}", panel.note());
    // A folder that belongs to no mission.
    panel.run_command_scoped("budget set mission 2", Some("s1"));
    assert!(panel.note().unwrap().contains("misión"), "{:?}", panel.note());
    panel.run_command_scoped("budget clear mission-tokens", Some("s1"));
    assert!(panel.note().unwrap().contains("misión"), "{:?}", panel.note());
    assert!(caps(&memory).is_empty());
    assert_eq!(audits(&memory), 0);
}

#[test]
fn invalid_values_and_shapes_print_the_usage_and_change_nothing() {
    let (memory, mut panel) = setup();
    mission(&memory, "abc123", "C:/work/proj");
    for line in [
        "budget set global 0", "budget set global -3", "budget set global NaN", "budget set global inf", "budget set global mucho",
        "budget set mission-tokens 1.5", "budget set mission-tokens 0", "budget set mission-tokens abc", "budget set global",
        "budget set nada 5", "budget set global 5 6", "budget clear", "budget clear nada", "budget otra", "budget set project 5 --project",
    ] {
        panel.run_command_scoped(line, Some("s1"));
        assert_eq!(panel.note(), Some(usage().as_str()), "{line}");
    }
    assert!(caps(&memory).is_empty());
    assert_eq!(audits(&memory), 0);
}

#[test]
fn budget_clear_removes_a_cap_with_an_audit_row_and_says_when_there_was_none() {
    let (memory, mut panel) = setup();
    panel.run_command_scoped("budget set global 4", None);
    assert_eq!(audits(&memory), 1);
    panel.run_command_scoped("budget clear global", None);
    assert!(caps(&memory).is_empty());
    assert_eq!(audits(&memory), 2);
    assert!(memory.audit_list(500).iter().any(|e| e.action_kind == "budget_clear"));
    panel.run_command_scoped("budget clear global", None);
    assert!(panel.note().unwrap().contains("No había"), "{:?}", panel.note());
    assert_eq!(audits(&memory), 2);
}

#[test]
fn the_gate_hints_keep_working_as_commands() {
    let (memory, mut panel) = setup();
    panel.run_command_scoped("budget set project 5", Some("s1"));
    panel.run_command_scoped("budget set mission-tokens 400000 --mission abc123", None);
    assert_eq!(caps(&memory).len(), 2);
}

#[test]
fn without_a_memory_budget_says_so() {
    let engine = Arc::new(Mem { memory: None, folder: "C:/x" });
    let (_tx, rx) = channel();
    let mut panel = Panel::new(engine, rx);
    panel.run_command_scoped("budget", None);
    assert!(panel.note().unwrap().contains("memoria"), "{:?}", panel.note());
}
