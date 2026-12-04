use super::budgets::{evaluate, BudgetKind, Level, DAY_MS, INVALID_BUDGET};
use super::usage_ledger::{PricingSource, Source, Totals, UsageRow};
use super::*;

const NOW: u64 = 1_794_744_000_000;

fn usd(v: f64, unpriced: u64) -> Totals { Totals { usd_known: Some(v), unpriced_rows: unpriced, rows: 1 + unpriced, ..Default::default() } }

fn level(kind: BudgetKind, cap: f64, totals: &Totals) -> Level { evaluate(kind, "", cap, totals).level }

fn audits(m: &Memory) -> usize { m.audit_list(1000).len() }

fn budgets_rows(m: &Memory) -> i64 { m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM budgets", [], |r| r.get(0)).unwrap() }

fn spend(m: &Memory, key: &str, ts: u64, project: &str, mission: Option<&str>, usd: Option<f64>, tokens: (u64, u64)) {
    m.usage_record(&UsageRow {
        ts_ms: ts, source: Source::AetherChat, project_key: Some(project.into()), mission_id: mission.map(str::to_owned), session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: tokens.0, cached_input_tokens: 0, output_tokens: tokens.1, estimated_usd: usd,
        pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown }, dedupe_key: key.into(),
    }).unwrap();
}

#[test]
fn usd_thresholds_are_ok_below_80_warning_from_80_and_exceeded_from_100_percent() {
    let k = BudgetKind::GlobalDailyUsd;
    assert_eq!(level(k, 100.0, &usd(79.9, 0)), Level::Ok);
    assert_eq!(level(k, 100.0, &usd(80.0, 0)), Level::Warning);
    assert_eq!(level(k, 100.0, &usd(99.9, 0)), Level::Warning);
    assert_eq!(level(k, 100.0, &usd(100.0, 0)), Level::Exceeded);
    assert_eq!(level(k, 100.0, &usd(250.0, 0)), Level::Exceeded);
    assert_eq!(level(k, 2.5, &usd(2.0, 0)), Level::Warning, "80 % of a fractional cap is exact");
}

#[test]
fn token_thresholds_use_tokens_and_ignore_money() {
    let k = BudgetKind::MissionMaxTokens;
    let t = |n: u64| Totals { input: n - 10, output: 10, rows: 1, unpriced_rows: 1, ..Default::default() };
    assert_eq!(level(k, 1000.0, &t(799)), Level::Ok);
    assert_eq!(level(k, 1000.0, &t(800)), Level::Warning);
    assert_eq!(level(k, 1000.0, &t(999)), Level::Warning);
    assert_eq!(level(k, 1000.0, &t(1000)), Level::Exceeded);
    assert!(!evaluate(k, "a", 1000.0, &t(1000)).lower_bound, "unpriced rows do not weaken a token cap");
}

#[test]
fn unknown_cost_never_counts_as_zero_spent_but_flags_a_lower_bound() {
    let none = Totals { rows: 3, unpriced_rows: 3, input: 9_999, ..Default::default() };
    let c = evaluate(BudgetKind::MissionMaxUsd, "abc123", 1.0, &none);
    assert_eq!((c.spent, c.level, c.lower_bound), (None, Level::Ok, true));
    let c = evaluate(BudgetKind::MissionMaxUsd, "abc123", 1.0, &usd(0.9, 2));
    assert_eq!((c.spent, c.level, c.lower_bound), (Some(0.9), Level::Warning, true));
    assert!(!evaluate(BudgetKind::MissionMaxUsd, "abc123", 1.0, &usd(0.9, 0)).lower_bound);
}

#[test]
fn setting_and_clearing_a_cap_is_audited_in_the_same_step() {
    let m = Memory::open_in_memory().unwrap();
    m.budget_set(BudgetKind::MissionMaxUsd, Some("abc123"), 2.5, "/budget set mission 2.50", NOW).unwrap();
    m.budget_set(BudgetKind::MissionMaxUsd, Some("abc123"), 3.0, "/budget set mission 3", NOW + 1).unwrap();
    m.budget_set(BudgetKind::GlobalDailyUsd, None, 10.0, "test", NOW + 2).unwrap();
    let list = m.budget_list().unwrap();
    assert_eq!(list.iter().map(|b| (b.kind, b.scope_key.as_str(), b.cap)).collect::<Vec<_>>(),
        [(BudgetKind::GlobalDailyUsd, "", 10.0), (BudgetKind::MissionMaxUsd, "abc123", 3.0)]);
    assert_eq!(audits(&m), 3);
    let second: serde_json::Value = serde_json::from_str(&m.audit_list(1000).iter().find(|a| a.timestamp == NOW + 1).unwrap().payload).unwrap();
    assert_eq!((second["before"].as_f64(), second["after"].as_f64(), second["origin"].as_str()), (Some(2.5), Some(3.0), Some("/budget set mission 3")));
    assert!(m.audit_list(1000).iter().all(|a| a.action_kind == "budget_set" && a.approved_by_user));
    assert_eq!(m.budget_clear(BudgetKind::MissionMaxUsd, Some("abc123"), "test", NOW + 3), Ok(true));
    assert_eq!(audits(&m), 4);
    assert_eq!(m.audit_list(1)[0].action_kind, "budget_clear");
    assert_eq!(m.budget_clear(BudgetKind::MissionMaxUsd, Some("abc123"), "test", NOW + 4), Ok(false));
    assert_eq!((audits(&m), budgets_rows(&m)), (4, 1), "clearing what is not there writes and audits nothing");
}

#[test]
fn invalid_caps_are_refused_with_a_fixed_error_and_change_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.budget_set(BudgetKind::GlobalDailyUsd, None, 5.0, "t", NOW).unwrap();
    let refused = [
        m.budget_set(BudgetKind::GlobalDailyUsd, None, 0.0, "t", NOW),
        m.budget_set(BudgetKind::GlobalDailyUsd, None, -1.0, "t", NOW),
        m.budget_set(BudgetKind::GlobalDailyUsd, None, f64::NAN, "t", NOW),
        m.budget_set(BudgetKind::GlobalDailyUsd, None, f64::INFINITY, "t", NOW),
        m.budget_set(BudgetKind::GlobalDailyUsd, Some("x"), 1.0, "t", NOW),
        m.budget_set(BudgetKind::MissionMaxUsd, None, 1.0, "t", NOW),
        m.budget_set(BudgetKind::MissionMaxUsd, Some("  "), 1.0, "t", NOW),
        m.budget_set(BudgetKind::ProjectDailyUsd, Some("a\nb"), 1.0, "t", NOW),
        m.budget_set(BudgetKind::MissionMaxTokens, Some("abc123"), 10.5, "t", NOW),
    ];
    assert!(refused.iter().all(|r| *r == Err(INVALID_BUDGET.to_owned())), "{refused:?}");
    assert_eq!(m.budget_clear(BudgetKind::MissionMaxUsd, None, "t", NOW), Err(INVALID_BUDGET.to_owned()));
    assert_eq!((audits(&m), budgets_rows(&m)), (1, 1));
    assert_eq!(m.budget_list().unwrap()[0].cap, 5.0);
}

#[test]
fn the_kinds_have_the_spec_names() {
    for name in ["global_daily_usd", "project_daily_usd", "mission_max_usd", "mission_max_tokens"] {
        assert_eq!(BudgetKind::parse(name).map(BudgetKind::as_str), Some(name));
    }
    assert_eq!(BudgetKind::parse("weekly"), None);
}

#[test]
fn status_covers_the_last_24_hours_for_daily_caps_and_all_time_for_a_mission() {
    let m = Memory::open_in_memory().unwrap();
    m.budget_set(BudgetKind::GlobalDailyUsd, None, 10.0, "t", NOW).unwrap();
    m.budget_set(BudgetKind::ProjectDailyUsd, Some(r"C:\Work\Proj"), 1.0, "t", NOW).unwrap();
    m.budget_set(BudgetKind::MissionMaxUsd, Some("abc123"), 1.0, "t", NOW).unwrap();
    m.budget_set(BudgetKind::MissionMaxTokens, Some("abc123"), 1000.0, "t", NOW).unwrap();
    m.budget_set(BudgetKind::MissionMaxUsd, Some("other1"), 1.0, "t", NOW).unwrap();
    // Another spelling of the cap's project: the same key on Windows, where keys ignore case; on Linux the same spelling.
    let proj = if cfg!(windows) { "c:/work/proj" } else { "C:/Work/Proj" };
    // Older than a day: counts for the mission, not for the daily caps.
    spend(&m, "old", NOW - DAY_MS - 1, proj, Some("abc123"), Some(0.4), (100, 100));
    spend(&m, "new", NOW - 1000, proj, Some("abc123"), Some(0.85), (300, 100));
    spend(&m, "unp", NOW - 500, proj, Some("abc123"), None, (0, 0));
    let status = m.budget_status(Some(r"C:\Work\Proj\"), Some("abc123"), NOW).unwrap();
    let by = |k: BudgetKind| status.iter().find(|c| c.kind == k).unwrap_or_else(|| panic!("{k:?} in {status:?}"));
    assert_eq!(by(BudgetKind::GlobalDailyUsd).spent, Some(0.85));
    let project = by(BudgetKind::ProjectDailyUsd);
    assert_eq!((project.spent, project.level, project.lower_bound), (Some(0.85), Level::Warning, true));
    assert_eq!((by(BudgetKind::MissionMaxUsd).spent, by(BudgetKind::MissionMaxUsd).level), (Some(1.25), Level::Exceeded));
    assert_eq!((by(BudgetKind::MissionMaxTokens).spent, by(BudgetKind::MissionMaxTokens).level), (Some(600.0), Level::Ok));
    assert_eq!(status.len(), 4, "another mission's cap is not part of this launch");
    // Without a project or a mission only the global cap applies.
    assert_eq!(m.budget_status(None, None, NOW).unwrap().len(), 1);
    // A day later the old and new rows have both left the daily window.
    let later = m.budget_status(None, None, NOW + DAY_MS + 1).unwrap();
    assert_eq!((later[0].spent, later[0].level), (None, Level::Ok));
}
