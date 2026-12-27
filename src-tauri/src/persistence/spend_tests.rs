use super::spend::{read_api_spend, ApiSpend};
use super::*;

const DAY: u64 = 86_400_000;
/// 2026-11-15 12:00 UTC: the 14th to the 16th of November in any time zone.
const NOW: u64 = 1_794_744_000_000;

fn of<'a>(spend: &'a [ApiSpend], provider: &str) -> &'a ApiSpend {
    spend.iter().find(|s| s.provider == provider).unwrap_or_else(|| panic!("{provider} in {spend:?}"))
}

#[test]
fn calls_add_up_by_provider_for_the_local_day_and_the_calendar_month() {
    let m = Memory::open_in_memory().unwrap();
    assert!(m.api_spend(NOW).is_empty(), "nothing spent is nothing listed, never a zero row");
    m.record_api_spend("anthropic-api", "claude-sonnet-5-5", NOW, Some(1_200));
    m.record_api_spend("anthropic-api", "claude-sonnet-5-5", NOW, Some(800));
    m.record_api_spend("anthropic-api", "claude-opus-5-5", NOW, Some(5_000));
    // Ten days earlier: the same month, another day. Forty days earlier: another month.
    m.record_api_spend("anthropic-api", "claude-sonnet-5-5", NOW - 10 * DAY, Some(30_000));
    m.record_api_spend("anthropic-api", "claude-sonnet-5-5", NOW - 40 * DAY, Some(900_000));
    m.record_api_spend("openai-api", "gpt-6.1-sol", NOW - 10 * DAY, Some(4_000));
    let spend = m.api_spend(NOW);
    assert_eq!(spend.iter().map(|s| s.provider.as_str()).collect::<Vec<_>>(), ["anthropic-api", "openai-api"]);
    let anthropic = of(&spend, "anthropic-api");
    assert_eq!((anthropic.today_micro_usd, anthropic.month_micro_usd, anthropic.month_unpriced), (7_000, 37_000, 0));
    let openai = of(&spend, "openai-api");
    assert_eq!((openai.today_micro_usd, openai.month_micro_usd), (0, 4_000), "used this month but not today");
}

#[test]
fn a_provider_used_only_in_an_earlier_month_is_still_listed_with_zero_spent() {
    let m = Memory::open_in_memory().unwrap();
    m.record_api_spend("openai-api", "gpt-6.1-sol", NOW - 40 * DAY, Some(9_000));
    assert_eq!(m.api_spend(NOW), [ApiSpend { provider: "openai-api".into(), today_micro_usd: 0, month_micro_usd: 0, month_unpriced: 0 }]);
}

#[test]
fn a_call_without_a_price_is_counted_apart_and_never_as_free() {
    let m = Memory::open_in_memory().unwrap();
    m.record_api_spend("anthropic-api", "typed-by-hand", NOW, None);
    m.record_api_spend("anthropic-api", "typed-by-hand", NOW, None);
    m.record_api_spend("anthropic-api", "claude-sonnet-5-5", NOW, Some(100));
    let spend = m.api_spend(NOW);
    let anthropic = of(&spend, "anthropic-api");
    assert_eq!((anthropic.today_micro_usd, anthropic.month_micro_usd, anthropic.month_unpriced), (100, 100, 2));
}

#[test]
fn a_locked_database_answers_at_once_instead_of_waiting_for_the_writer() {
    let dir = std::env::temp_dir().join(format!("agent-radar-spend-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join(DB_FILE);
    Memory::open(&db).unwrap().record_api_spend("openai-api", "gpt-6.1-sol", NOW, Some(3_240));
    let writer = rusqlite::Connection::open(&db).unwrap();
    writer.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE").unwrap();
    let started = std::time::Instant::now();
    let read = read_api_spend(&db, NOW);
    assert!(started.elapsed() < std::time::Duration::from_millis(100), "the terminal's tick waited {:?} for the lock", started.elapsed());
    assert_eq!(read, None, "a busy database is not 'nothing spent': the terminal keeps the last sums");
    writer.execute_batch("COMMIT; PRAGMA locking_mode = NORMAL;").unwrap();
    drop(writer);
    assert_eq!(of(&read_api_spend(&db, NOW).unwrap(), "openai-api").today_micro_usd, 3_240);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn another_process_reads_what_this_one_wrote_and_an_absent_database_reads_as_nothing() {
    let dir = std::env::temp_dir().join(format!("agent-radar-spend-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join(DB_FILE);
    assert_eq!(read_api_spend(&db, NOW), Some(Vec::new()));
    assert!(!db.exists(), "reading never creates the database");
    {
        let m = Memory::open(&db).unwrap();
        m.record_api_spend("openai-api", "gpt-6.1-sol", NOW, Some(3_240));
        assert_eq!(read_api_spend(&db, NOW), Some(m.api_spend(NOW)), "the read-only reader sees the same sums while the writer is open");
    }
    assert_eq!(of(&read_api_spend(&db, NOW).unwrap(), "openai-api").today_micro_usd, 3_240);
    // The next local day: nothing today, the month keeps it (NOW is mid-month in every time zone).
    let tomorrow = read_api_spend(&db, NOW + DAY).unwrap();
    assert_eq!((of(&tomorrow, "openai-api").today_micro_usd, of(&tomorrow, "openai-api").month_micro_usd), (0, 3_240));
    std::fs::remove_dir_all(&dir).unwrap();
}
