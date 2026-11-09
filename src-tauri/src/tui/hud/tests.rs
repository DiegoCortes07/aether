use super::*;
use crate::model::Agent;
use crate::usage::{ClaudeUsageStatus, PlanUsage, UsageWindow};

const NOW: u64 = 10_000_000;
const MIN: u64 = 60_000;
const WORD: &str = "Observador conectado";
const HEAD: &str = "AETHER — Observador conectado";

fn window(label: &str, mins: Option<u64>, used: f64, resets_in_ms: Option<u64>) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: used, window_mins: mins, resets_at: resets_in_ms.map(|d| NOW + d) }
}

fn plan(agent: Agent, windows: Vec<UsageWindow>) -> PlanUsage {
    PlanUsage { agent, plan: None, windows, updated_ms: NOW, source: "test".into() }
}

#[test]
fn the_hud_is_the_single_status_row_and_carries_no_usage_text() {
    // S23: the usage strip left the HUD for the quota panel.
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN))])];
    for (usage, claude) in [(&[][..], None), (&usage[..], Some(&ClaudeUsageStatus::default()))] {
        assert_eq!(hud_model(WORD, usage, claude, NOW).line(), HEAD);
    }
}

#[test]
fn the_status_row_is_the_unfitted_observer_word() {
    assert_eq!(hud_model("Sin observador · Motivo: desconocido", &[], None, NOW).line(), "AETHER — Sin observador · Motivo: desconocido");
}

#[test]
fn the_model_carries_the_quota_panel_data_and_changes_only_when_what_it_shows_changes() {
    let a = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 5_000)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &same_text, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &other, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model("Sin observador", &a, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &a, None, NOW + 2 * MIN));
    assert_eq!(hud_model(WORD, &a, None, NOW).quota, crate::tui::quota::quota_model(&a, None, NOW));
}

fn facts(build: Option<&str>) -> crate::observer::status_view::ObserverFacts {
    crate::observer::status_view::ObserverFacts { capture_enabled: true, write_failures: None, build: build.map(str::to_owned) }
}

fn checked(observer: Option<crate::observer::status_view::ObserverFacts>, own: &str) -> HudModel {
    hud_model(WORD, &[], None, NOW).with_build(observer.as_ref(), own)
}

#[test]
fn a_matching_build_leaves_the_hud_byte_identical() {
    let plain = hud_model(WORD, &[], None, NOW);
    let same = checked(Some(facts(Some("b1"))), "b1");
    assert_eq!(same, plain);
    assert_eq!(same.line(), plain.line());
    assert_eq!(same.line(), HEAD);
    assert!(!same.warns());
}

#[test]
fn a_different_build_warns_on_the_status_row() {
    let stale = checked(Some(facts(Some("old"))), "new");
    assert_eq!(stale.line(), format!("{HEAD} · observador de otra versión · reinícialo con: aether-tui --observer-stop"));
    assert!(stale.warns());
}

#[test]
fn a_missing_build_is_an_older_observer_and_warns_the_same() {
    let stale = checked(Some(facts(None)), "new");
    assert_eq!(stale.line(), format!("{HEAD} · {STALE_BUILD}"));
    assert!(stale.warns());
}

#[test]
fn without_observer_facts_there_is_nothing_to_compare_and_no_warning() {
    let model = checked(None, "new");
    assert_eq!(model.line(), HEAD);
    assert!(!model.warns());
}

#[test]
fn the_test_segments_are_one_plain_summary_per_provider() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None), window("Weekly", Some(10_080), 12.0, None)])];
    let model = hud_model(WORD, &usage, None, NOW);
    assert_eq!(model.segments, ["Claude 5h 58% restante · Sem 88% restante", "Codex sin lectura", "Antigravity sin lectura"]);
    assert_eq!(hud_model(WORD, &[], None, NOW).segments[0], "Claude sin lectura (Esperando la línea de estado)");
}
