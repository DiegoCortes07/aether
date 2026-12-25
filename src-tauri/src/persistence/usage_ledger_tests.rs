use super::usage_ledger::{init, LedgerScope, PricingSource, Source, Totals, UsageRow, INVALID_ROW};
use super::*;
use crate::assistant::usage::Usage;
use crate::model::{Agent, AgentEvent, Kind, Tokens};

const T0: u64 = 1_794_744_000_000;

fn row(key: &str, usd: Option<f64>) -> UsageRow {
    UsageRow {
        ts_ms: T0, source: Source::Claude, project_key: Some(r"C:\Work\Proj".into()), mission_id: None, session_id: "s1".into(),
        provider: "claude".into(), model: "m".into(), input_tokens: 100, cached_input_tokens: 40, output_tokens: 10, estimated_usd: usd,
        pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown }, dedupe_key: key.into(),
    }
}

fn count(m: &Memory) -> i64 { m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM usage_ledger", [], |r| r.get(0)).unwrap() }

fn call(session: &str, ts: u64, tokens: Tokens) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Opencode, session, ts, Kind::ModelCall);
    e.project = Some(r"C:\Work\Proj\sub".into());
    e.model = Some("p/m".into());
    e.tokens = Some(tokens);
    e
}

fn tokens(i: u64, o: u64, c: u64) -> Tokens { Tokens { input: Some(i), output: Some(o), cached: Some(c) } }

fn brief(id: &str, worktree: &str) -> MissionBrief {
    MissionBrief { id: id.into(), created_ms: 1, slug: "s".into(), branch: "b".into(), worktree: worktree.into(), objective: "o".into(), why: None }
}

#[test]
fn the_schema_is_idempotent_and_has_the_columns_and_indexes_of_the_spec() {
    let m = Memory::open_in_memory().unwrap();
    {
        let conn = m.conn.lock().unwrap();
        init(&conn).unwrap();
        init(&conn).unwrap();
        let cols: Vec<String> = conn.prepare("SELECT name FROM pragma_table_info('usage_ledger')").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(cols, ["id", "ts_ms", "source", "project_key", "mission_id", "session_id", "provider", "model", "input_tokens",
            "cached_input_tokens", "output_tokens", "estimated_usd", "pricing_source", "dedupe_key"]);
        let idx: Vec<String> = conn.prepare("SELECT name FROM pragma_index_list('usage_ledger') ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert!(idx.contains(&"usage_ledger_by_project".to_owned()) && idx.contains(&"usage_ledger_by_mission".to_owned()), "{idx:?}");
    }
    assert_eq!(count(&m), 0);
}

#[test]
fn the_same_dedupe_key_twice_is_one_row_and_the_second_write_reports_it() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.usage_record(&row("k", None)), Ok(true));
    assert_eq!(m.usage_record(&row("k", None)), Ok(false));
    assert_eq!(count(&m), 1);
    assert_eq!(m.usage_record(&row("k2", None)), Ok(true));
    assert_eq!(count(&m), 2);
}

#[test]
fn unpriced_rows_store_null_never_zero_and_totals_say_sin_datos() {
    let m = Memory::open_in_memory().unwrap();
    m.usage_record(&row("a", None)).unwrap();
    m.usage_record(&row("b", None)).unwrap();
    let nulls: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM usage_ledger WHERE estimated_usd IS NULL AND pricing_source = 'unknown'", [], |r| r.get(0)).unwrap();
    assert_eq!(nulls, 2);
    let t = m.usage_totals(&LedgerScope::Global, 0).unwrap();
    assert_eq!(t, Totals { input: 200, cached: 80, output: 20, usd_known: None, unpriced_rows: 2, rows: 2 });
    assert_eq!(m.usage_totals(&LedgerScope::Global, T0 + 1).unwrap(), Totals::default(), "nothing since then is nothing, with no cost figure");
}

#[test]
fn mixed_priced_and_unpriced_rows_sum_the_known_money_and_flag_the_lower_bound() {
    let m = Memory::open_in_memory().unwrap();
    m.usage_record(&row("a", Some(0.25))).unwrap();
    m.usage_record(&row("b", Some(0.5))).unwrap();
    m.usage_record(&row("c", None)).unwrap();
    let t = m.usage_totals(&LedgerScope::Global, 0).unwrap();
    assert_eq!((t.usd_known, t.unpriced_rows, t.rows, t.input), (Some(0.75), 1, 3, 300));
}

#[test]
fn scopes_filter_by_normalized_project_by_mission_and_by_time() {
    let m = Memory::open_in_memory().unwrap();
    m.usage_record(&row("a", None)).unwrap();
    let mut other = row("b", None);
    other.project_key = Some(r"C:\Work\Other".into());
    other.mission_id = Some("abc123".into());
    other.ts_ms = T0 + 10;
    m.usage_record(&other).unwrap();
    let spelled = if cfg!(windows) { "c:/work/proj/" } else { "C:/Work/Proj/" };
    assert_eq!(m.usage_totals(&LedgerScope::Project(spelled.into()), 0).unwrap().rows, 1, "spelling-insensitive on Windows keys");
    assert_eq!(m.usage_totals(&LedgerScope::Mission("abc123".into()), 0).unwrap().rows, 1);
    assert_eq!(m.usage_totals(&LedgerScope::Mission("zzzzzz".into()), 0).unwrap(), Totals::default());
    assert_eq!(m.usage_totals(&LedgerScope::Global, T0 + 5).unwrap().rows, 1, "since is inclusive and filters older rows");
}

#[test]
fn invalid_rows_are_refused_and_leave_the_table_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    let mut price_without_source = row("a", Some(1.0));
    price_without_source.pricing_source = PricingSource::Unknown;
    let mut source_without_price = row("b", None);
    source_without_price.pricing_source = PricingSource::LocalTable;
    for bad in [price_without_source, source_without_price, row("c", Some(f64::NAN)), row("d", Some(-1.0)), row("", None),
        UsageRow { session_id: String::new(), ..row("e", None) }] {
        assert_eq!(m.usage_record(&bad), Err(INVALID_ROW.to_owned()), "{bad:?}");
    }
    assert_eq!(count(&m), 0);
}

#[test]
fn retention_keeps_only_the_newest_rows() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..7 { assert_eq!(m.usage_record_capped(&row(&format!("k{i}"), None), 5), Ok(true)); }
    assert_eq!(count(&m), 5);
    let oldest: String = m.conn.lock().unwrap().query_row("SELECT dedupe_key FROM usage_ledger ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
    assert_eq!(oldest, "k2");
    assert_eq!(super::usage_ledger::MAX_ROWS, 50_000);
}

#[test]
fn an_api_call_row_has_no_project_a_fresh_key_and_null_cost_when_unpriced() {
    let m = Memory::open_in_memory().unwrap();
    let unknown = Usage { input: Some(10), output: Some(5), cache_read: Some(4), ..Usage::default() };
    let a = UsageRow::from_api_call("anthropic-api", "no-such-model", T0, &unknown);
    let b = UsageRow::from_api_call("anthropic-api", "no-such-model", T0, &unknown);
    assert_ne!(a.dedupe_key, b.dedupe_key);
    assert_eq!((a.source, a.project_key.clone(), a.mission_id.clone(), a.estimated_usd, a.pricing_source), (Source::AetherChat, None, None, None, PricingSource::Unknown));
    assert_eq!((a.input_tokens, a.cached_input_tokens, a.output_tokens), (10, 4, 5));
    assert_eq!((m.usage_record(&a), m.usage_record(&b)), (Ok(true), Ok(true)));
    let nothing = UsageRow::from_api_call("anthropic-api", "no-such-model", T0, &Usage::default());
    assert_eq!((nothing.input_tokens, nothing.output_tokens, nothing.estimated_usd), (0, 0, None));
}

#[test]
fn a_priced_api_call_carries_the_local_table_cost_in_usd() {
    let usage = Usage { input: Some(1_000), output: Some(1_000), cache_read: Some(0), ..Usage::default() };
    let provider_model = [("anthropic-api", "claude-sonnet-5-5"), ("openai-api", "gpt-6.1-sol")];
    let priced = provider_model.iter().find_map(|(p, md)| crate::assistant::pricing::cost_micro_usd(p, md, &usage).map(|micro| (*p, *md, micro)));
    let (p, md, micro) = priced.expect("one of the listed models is priced");
    let r = UsageRow::from_api_call(p, md, T0, &usage);
    assert_eq!((r.pricing_source, r.estimated_usd), (PricingSource::LocalTable, Some(micro as f64 / 1_000_000.0)));
}

// Chat review of 2026-12-25: «cache hit 6950074 %». These programs count the cached part apart from the input.
#[test]
fn a_cache_counted_apart_is_part_of_the_input_and_never_passes_100_percent() {
    let m = Memory::open_in_memory().unwrap();
    for (i, source) in [Source::GentleShell, Source::Opencode, Source::Agy, Source::Claude].into_iter().enumerate() {
        let apart = source != Source::Claude;
        let mission = format!("m{i}");
        let used = UsageRow { source, mission_id: Some(mission.clone()), input_tokens: if apart { 10 } else { 1_000 }, cached_input_tokens: 990, ..row(&mission, None) };
        assert_eq!(m.usage_record(&used), Ok(true));
        let t = m.usage_totals(&LedgerScope::Mission(mission), 0).unwrap();
        assert_eq!((t.input, t.cached, t.tokens(), t.cache_hit_pct()), (1_000, 990, 1_010, Some(99)), "{source:?}");
    }
    assert_eq!(Totals { input: 1, cached: 69_500, ..Totals::default() }.cache_hit_pct(), Some(100));
}

#[test]
fn observing_events_with_tokens_writes_rows_and_reobserving_the_same_ones_adds_none() {
    let m = Memory::open_in_memory().unwrap();
    m.mission_brief_save(&brief("abc123", r"C:\Work\Proj")).unwrap();
    // Re-reading a JSONL builds new events with new ids but the same content.
    let read = || vec![call("s1", T0, tokens(10, 2, 4)), call("s1", T0 + 1000, tokens(20, 3, 0)), AgentEvent::new(Agent::Opencode, "s1", T0 + 2000, Kind::TurnEnd)];
    for e in read() { m.observe(&e); }
    assert_eq!(count(&m), 2, "only the events that carry tokens write a row");
    for e in read() { m.observe(&e); }
    assert_eq!(count(&m), 2, "the same events again add nothing");
    let t = m.usage_totals(&LedgerScope::Mission("abc123".into()), 0).unwrap();
    assert_eq!((t.input, t.output, t.cached, t.usd_known, t.unpriced_rows), (34, 5, 4, None, 2), "OpenCode writes the cached part apart");
    m.observe(&call("s1", T0 + 3000, tokens(1, 1, 0)));
    m.observe(&AgentEvent::new(Agent::Opencode, "s1", T0 + 3500, Kind::TurnEnd));
    assert_eq!(count(&m), 3, "a different call is a new row");
    assert_eq!(m.write_failures(), 0);
}

#[test]
fn the_source_follows_the_agent_or_gentle_shell_and_outside_a_mission_there_is_none() {
    let m = Memory::open_in_memory().unwrap();
    let mut shell = call("s2", T0, tokens(1, 1, 0));
    shell.source = Some("gentle-shell".into());
    shell.project = Some(r"C:\Elsewhere".into());
    let mut agy = call("s3", T0, tokens(1, 1, 0));
    agy.agent = Agent::Agy;
    let mut deepseek = call("s4", T0, tokens(1, 1, 0));
    deepseek.agent = Agent::Deepseek;
    for e in [&shell, &agy, &deepseek] { m.observe(e); }
    for s in ["s2", "s3", "s4"] { m.observe(&AgentEvent::new(Agent::Opencode, s, T0 + 1, Kind::TurnEnd)); }
    let rows: Vec<(String, Option<String>, Option<String>)> = m.conn.lock().unwrap()
        .prepare("SELECT source, project_key, mission_id FROM usage_ledger ORDER BY session_id").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().flatten().collect();
    // Keys use forward slashes everywhere and ignore case only on Windows.
    let key = |k: &str| if cfg!(windows) { k.to_lowercase() } else { k.to_owned() };
    assert_eq!(rows, [("gentle_shell".to_owned(), Some(key("C:/Elsewhere")), None), ("agy".to_owned(), Some(key("C:/Work/Proj/sub")), None)]);
}

#[test]
fn a_session_folder_inside_a_mission_worktree_resolves_to_that_mission_only() {
    let m = Memory::open_in_memory().unwrap();
    m.mission_brief_save(&brief("abc123", r"C:\Work\Proj-worktrees\fix")).unwrap();
    let spelled = if cfg!(windows) { "c:/work/proj-worktrees/fix" } else { "C:/Work/Proj-worktrees/fix" };
    assert_eq!(m.mission_for_folder(spelled), Some("abc123".into()));
    assert_eq!(m.mission_for_folder(r"C:\Work\Proj-worktrees\fix\src"), Some("abc123".into()));
    assert_eq!(m.mission_for_folder(r"C:\Work\Proj-worktrees\fix2"), None, "a sibling folder with the same prefix is not inside");
    assert_eq!(m.mission_for_folder(r"C:\Work\Proj"), None);
    assert_eq!(m.mission_for_folder(""), None);
}

#[test]
fn a_deleted_agent_writes_no_usage() {
    let m = Memory::open_in_memory().unwrap();
    m.delete_agent("s9", T0).unwrap();
    m.observe(&call("s9", T0, tokens(1, 1, 0)));
    assert_eq!(count(&m), 0);
}

#[test]
fn rows_wait_in_memory_until_a_turn_end_and_a_burst_costs_at_most_ceil_n_over_batch_transactions() {
    use super::usage_ledger::USAGE_BATCH;
    let m = Memory::open_in_memory().unwrap();
    m.observe(&call("s1", T0, tokens(1, 1, 0)));
    assert_eq!((count(&m), m.usage_batches(), m.usage_buffered()), (0, 0, 1), "no database work on the hot path");
    m.observe(&AgentEvent::new(Agent::Opencode, "s1", T0 + 1, Kind::TurnEnd));
    assert_eq!((count(&m), m.usage_batches(), m.usage_buffered()), (1, 1, 0));
    let n = USAGE_BATCH * 2 + 5;
    for i in 0..n { m.observe(&call("s2", T0 + 10 + i as u64, tokens(1 + i as u64, 1, 0))); }
    assert_eq!(m.usage_batches() - 1, 2, "full batches write by themselves");
    assert_eq!(count(&m) as usize, 1 + USAGE_BATCH * 2);
    m.observe(&AgentEvent::new(Agent::Opencode, "s2", T0 + 5000, Kind::SessionEnd));
    assert_eq!(m.usage_batches() - 1, n.div_ceil(USAGE_BATCH) as u64);
    assert_eq!(count(&m) as usize, 1 + n);
    for i in 0..n { m.observe(&call("s2", T0 + 10 + i as u64, tokens(1 + i as u64, 1, 0))); }
    m.observe(&AgentEvent::new(Agent::Opencode, "s2", T0 + 5001, Kind::TurnEnd));
    assert_eq!(count(&m) as usize, 1 + n, "replaying the same events adds no row");
    assert_eq!(m.write_failures(), 0);
}

#[test]
fn a_mission_created_before_the_flush_is_resolved_at_the_flush_and_a_sibling_is_not() {
    let m = Memory::open_in_memory().unwrap();
    m.mission_brief_save(&brief("abc123", r"C:\Work\Proj")).unwrap();
    m.mission_brief_save(&brief("def456", r"C:\Work\Pro")).unwrap();
    let mut sibling = call("s2", T0, tokens(1, 1, 0));
    sibling.project = Some(r"C:\Work\Proj2".into());
    m.observe(&call("s1", T0, tokens(1, 1, 0)));
    m.observe(&sibling);
    m.observe(&AgentEvent::new(Agent::Opencode, "s1", T0 + 1, Kind::TurnEnd));
    let got: Vec<(String, Option<String>)> = m.conn.lock().unwrap()
        .prepare("SELECT session_id, mission_id FROM usage_ledger ORDER BY session_id").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
    assert_eq!(got, [("s1".to_owned(), Some("abc123".to_owned())), ("s2".to_owned(), None)]);
}

#[test]
fn a_failed_batch_is_counted_kept_and_written_at_the_next_flush_point() {
    let m = Memory::open_in_memory().unwrap();
    m.observe(&call("s1", T0, tokens(1, 1, 0)));
    m.conn.lock().unwrap().execute_batch("ALTER TABLE usage_ledger RENAME TO usage_ledger_off").unwrap();
    m.observe(&AgentEvent::new(Agent::Opencode, "s1", T0 + 1, Kind::TurnEnd));
    assert_eq!((m.write_failures(), m.usage_buffered()), (1, 1));
    m.conn.lock().unwrap().execute_batch("ALTER TABLE usage_ledger_off RENAME TO usage_ledger").unwrap();
    m.observe(&AgentEvent::new(Agent::Opencode, "s1", T0 + 2, Kind::TurnEnd));
    assert_eq!((count(&m), m.write_failures(), m.usage_buffered()), (1, 1, 0));
}
