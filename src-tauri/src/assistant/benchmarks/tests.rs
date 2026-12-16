use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const WEB: Weights = &[(Measure::On(Board::Web), 60.0), (Measure::On(Board::Agent), 40.0)];

fn table(date: &str, rows: &[(&str, f64, Option<f64>)]) -> Table {
    let filler = (rows.len()..ZERO_PLACE).map(|i| Row(format!("Filler Model{} 1", "x".repeat(i)), 0.0, i as u32 + 1, None));
    let rows = rows.iter().enumerate().map(|(i, (name, score, cost))| Row((*name).into(), *score, i as u32 + 1, *cost)).chain(filler).collect();
    Table { date: date.into(), rows }
}

fn boards(tables: &[(Board, Table)]) -> Boards {
    Boards::new(tables.iter().cloned().collect(), 1)
}

#[test]
fn a_model_gets_its_own_points_and_the_board_that_weighs_most_is_named_first() {
    let b = boards(&[(Board::Web, table("2026-12-15", &[("GPT-6.3 Astra (Max)", 100.0, None), ("Claude Opus 5.5 (Max)", 80.0, None)])),
        (Board::Agent, table("2026-12-14", &[("Claude Opus 5.5 (Max)", 50.0, Some(3.0)), ("GPT-6.3 Astra (Max)", 25.0, Some(3.0))]))]);
    let opus = b.score("claude-opus-5-5", WEB).unwrap();
    assert_eq!((opus.points.round(), opus.places, opus.estimated_from), (88.0, vec![(Board::Web, 2), (Board::Agent, 1)], None));
    let astra = b.score("openai-codex/gpt-6.3-astra", WEB).unwrap();
    assert_eq!(astra.points.round(), 80.0, "60 of the web board and half of the agent one");
    assert_eq!(b.provenance(WEB), Some(("2026-12-15".into(), "Arena".into())), "the newest day counts");
}

#[test]
fn a_model_no_board_has_yet_takes_the_place_of_the_version_before_it_and_says_so() {
    let b = boards(&[(Board::Web, table("2026-12-15", &[("GPT-6.3 Astra (Max)", 100.0, None), ("GPT-6.2 Astra (Max)", 60.0, None)])),
        (Board::Agent, table("2026-12-15", &[("GPT-6.3 Astra (Max)", 100.0, None), ("GPT-6.2 Astra (Max)", 60.0, None)]))]);
    let new = b.score("gpt-6.4-astra", WEB).unwrap();
    assert_eq!(new.estimated_from.as_deref(), Some("GPT-6.3 Astra"), "the newest of the older ones");
    assert!(new.points >= b.score("gpt-6.3-astra", WEB).unwrap().points && new.places.is_empty());
    for unknown in ["gpt-7-nova", "mystery-1", ""] { assert_eq!(b.score(unknown, WEB), None, "{unknown} is not guessed"); }
    assert_eq!(b.score("gpt-6.1-astra", WEB), None, "a later version says nothing of an earlier one");
}

#[test]
fn a_model_measured_on_part_of_the_work_counts_a_little_less() {
    let full = [("Claude Opus 5.5", 100.0, None), ("GPT-6.3 Astra", 100.0, None)];
    let b = boards(&[(Board::Web, table("2026-12-15", &full)), (Board::Agent, table("2026-12-15", &full[..1]))]);
    let (both, web) = (b.score("claude-opus-5-5", WEB).unwrap().points, b.score("gpt-6.3-astra", WEB).unwrap().points);
    assert_eq!((both.round(), web.round()), (100.0, 94.0));
}

#[test]
fn an_unknown_cost_is_not_a_low_one() {
    const THRIFTY: Weights = &[(Measure::On(Board::Writing), 75.0), (Measure::Thrift, 25.0)];
    let rows = [("Claude Opus 5.5", 100.0, None), ("GPT-6.3 Astra", 100.0, None)];
    let b = boards(&[(Board::Writing, table("2026-12-15", &rows)), (Board::Agent, table("2026-12-15", &[("Claude Opus 5.5", 100.0, Some(4.0))]))]);
    assert!(b.score("claude-opus-5-5", THRIFTY).unwrap().points > b.score("gpt-6.3-astra", THRIFTY).unwrap().points);
}

#[test]
fn cheap_work_is_judged_at_the_effort_that_suits_it() {
    const THRIFTY: Weights = &[(Measure::On(Board::Agent), 30.0), (Measure::Thrift, 70.0)];
    let b = boards(&[(Board::Agent, table("2026-12-15", &[("GPT-6 Luna (Max)", 60.0, Some(6.0)), ("GPT-6 Luna (Low)", 50.0, Some(0.05)), ("Claude Opus 5.5", 100.0, Some(6.0))]))]);
    let luna = b.score("gpt-6-luna", THRIFTY).unwrap();
    assert_eq!((luna.places, luna.cost), (vec![(Board::Agent, 2)], Some(0.05)), "the low effort row");
    assert!(luna.points > b.score("claude-opus-5-5", THRIFTY).unwrap().points);
    assert_eq!(b.score("claude-opus-5-5", &[(Measure::On(Board::Agent), 100.0)]).unwrap().cost, None, "a cost that did not count is not said");
}

#[test]
fn what_is_not_a_board_is_not_taken_for_one() {
    let row = |name: &str, score: f64, place: u32| Row(name.into(), score, place, Some(-1.0));
    let mut rows: Vec<Row> = (1..=25).map(|i| row(&format!("Model {i}"), f64::from(i), i)).collect();
    rows.extend([row("bad\u{1b}[31m", 99.0, 1), row("", 99.0, 1), row("No Place", 99.0, 0), row(&"x".repeat(200), 99.0, 1), row("Nan", f64::NAN, 1)]);
    let table = checked(Table { date: "2026-12-15".into(), rows: rows.clone() }).unwrap();
    assert_eq!((table.rows.len(), table.rows[0].0.as_str(), table.rows[0].3), (25, "Model 25", None), "best first, no noise and no negative price");
    assert!(checked(Table { date: "yesterday".into(), rows: rows.clone() }).is_none());
    assert!(checked(Table { date: "2026-12-15".into(), rows: rows[..MIN_ROWS - 1].to_vec() }).is_none());
}

#[test]
fn a_list_without_an_order_gets_the_best_models_on_top() {
    let order = ["Claude Opus 5.5", "GPT-6.2 Astra", "Gemini 4 Neon"];
    let _boards = inject(&[(Board::Agent, &order), (Board::Epoch, &order), (Board::Web, &order)]);
    let mut ids = vec!["anthropic/claude-opus-4-1", "antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5", "mystery/one", "mystery/two", "openai-codex/gpt-6.2-astra", "openai-codex/gpt-7-nova"];
    sort_best_first(&mut ids, |id| id);
    assert_eq!(ids, ["claude-bridge/claude-opus-5-5", "openai-codex/gpt-7-nova", "openai-codex/gpt-6.2-astra", "antigravity/gemini-4-neon",
        "anthropic/claude-opus-4-1", "mystery/one", "mystery/two"], "a new generation goes before its maker's best; the unknown keep their order below");
}

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self { Folder(std::env::temp_dir().join(format!("aether-benchmarks-{}", uuid::Uuid::new_v4().simple()))) }
    fn file(&self) -> PathBuf { self.0.join("model-benchmarks.json") }
}
impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// Every board with `name` on top.
fn every(name: &str) -> Tables {
    Board::ALL.into_iter().map(|board| (board, table("2027-01-01", &[(name, 100.0, None)]))).collect()
}

fn leader(boards: &Boards, board: Board) -> &str {
    &boards.tables[&board].rows[0].0
}

/// A shelf whose reading gives `answer` and counts how often it was asked.
fn shelf(answer: Tables, file: Option<PathBuf>, offline: bool) -> (Arc<Shelf>, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    (Shelf::new(Box::new(move || { count.fetch_add(1, Ordering::SeqCst); answer.clone() }), file, offline), asked)
}

fn settled(shelf: &Shelf) {
    for _ in 0..2_000 {
        if !shelf.state.lock().unwrap().reading { return; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the reading never ended");
}

#[test]
fn an_old_copy_is_read_again_once_in_the_background_and_saved() {
    let folder = Folder::new();
    let now = shipped().read_at + TTL;
    let (s, asked) = shelf(every("Nova 9"), Some(folder.file()), false);
    assert!(Arc::ptr_eq(&s.boards(now), &shipped()), "whoever asks first does not wait");
    settled(&s);
    assert_eq!((asked.load(Ordering::SeqCst), leader(&s.boards(now), Board::Web)), (1, "Nova 9"));
    s.boards(now + TTL - 1);
    settled(&s);
    assert_eq!(asked.load(Ordering::SeqCst), 1, "one reading a day");
    // The next start finds it, and asks nobody.
    let (again, asked) = shelf(Tables::new(), Some(folder.file()), false);
    assert_eq!((leader(&again.boards(now), Board::Web), asked.load(Ordering::SeqCst)), ("Nova 9", 0));
}

#[test]
fn a_board_that_did_not_come_keeps_its_last_copy_and_is_asked_for_again_soon() {
    let folder = Folder::new();
    let now = shipped().read_at + TTL;
    let mut some = every("Nova 9");
    some.remove(&Board::Epoch);
    let (s, asked) = shelf(some, Some(folder.file()), false);
    s.boards(now);
    settled(&s);
    let fresh = s.boards(now + RETRY - 1);
    assert_eq!((leader(&fresh, Board::Web), fresh.tables.get(&Board::Epoch)), ("Nova 9", shipped().tables.get(&Board::Epoch)));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    s.boards(now + RETRY);
    settled(&s);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    let (again, _) = shelf(Tables::new(), Some(folder.file()), true);
    assert_eq!(leader(&again.boards(now), Board::Web), "Nova 9", "what did come is kept");
}

#[test]
fn offline_or_without_an_answer_the_copy_at_hand_stays() {
    let now = shipped().read_at + TTL;
    let (offline, asked) = shelf(every("Nova 9"), None, true);
    assert!(Arc::ptr_eq(&offline.boards(now), &shipped()));
    assert!(!offline.state.lock().unwrap().reading && asked.load(Ordering::SeqCst) == 0, "AETHER_OFFLINE=1 never asks");
    let (down, asked) = shelf(Tables::new(), None, false);
    down.boards(now);
    settled(&down);
    assert!(Arc::ptr_eq(&down.boards(now + RETRY - 1), &shipped()));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "a failed reading waits");
    down.boards(now + RETRY);
    settled(&down);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_broken_saved_copy_is_not_used() {
    let folder = Folder::new();
    std::fs::create_dir_all(&folder.0).unwrap();
    for text in ["", "{", r#"{"read_at":99999999999,"boards":{}}"#, r#"{"read_at":99999999999,"boards":{"web":{"date":"2026-12-15","rows":[]}}}"#, r#"{"read_at":1,"boards":{}}"#] {
        std::fs::write(folder.file(), text).unwrap();
        let (s, _) = shelf(Tables::new(), Some(folder.file()), true);
        assert!(Arc::ptr_eq(&s.boards(0), &shipped()), "{text}");
    }
}

#[test]
fn an_arena_page_is_read_with_the_low_end_of_each_score() {
    let page = r#"{"features":[],"rows":[
        {"row_idx":0,"row":{"model_name":"GPT-6.3 Astra (Max)","rating":1948.99,"rating_lower":1928.12345,"rating_upper":1970.0,"rank":1,"category":"overall","leaderboard_publish_date":"2026-12-15"}},
        {"row_idx":1,"row":{"model_name":"Claude Fable 5.2 (Max)","score":0.33,"score_ci_lower":0.299,"cost_per_task_p50":4.5,"rank":2.0,"leaderboard_publish_date":"2026-12-15"}},
        {"row_idx":2,"row":{"model_name":"No place","rating":1.0,"rank":null,"leaderboard_publish_date":"2026-12-15"}},
        {"row_idx":3,"row":{"model_name":"No score","rank":3,"leaderboard_publish_date":"2026-12-15"}}],"num_rows_total":171,"partial":false}"#;
    let (table, total) = fetch::parse_arena(page).unwrap();
    assert_eq!((table.date.as_str(), total), ("2026-12-15", 171));
    assert_eq!(table.rows, [Row("GPT-6.3 Astra (Max)".into(), 1928.1235, 1, None), Row("Claude Fable 5.2 (Max)".into(), 0.299, 2, Some(4.5))]);
    for other in ["", "[]", "{}", r#"{"error":"busy"}"#, r#"{"rows":[],"num_rows_total":0}"#] { assert!(fetch::parse_arena(other).is_none(), "{other}"); }
}

#[test]
fn the_epoch_index_is_read_by_the_names_of_its_columns() {
    let csv = "Model,Display name,eci,eci_ci_low,eci_ci_high,date,Organization\n\
        \"DeepSeek-V2 (MoE-236B, May 2024)\",x,120.89,114.46,127.46,2024-05-07,\"A,B\"\n\
        GPT-6.3 Astra,GPT-6.3 Astra,174.91,171.2,178.0,2026-12-10,OpenAI\nNo Index,x,,,,2026-12-31,Y\n";
    let table = fetch::parse_epoch(csv).unwrap();
    assert_eq!(table.date, "2026-12-10");
    assert_eq!(table.rows, [Row("GPT-6.3 Astra".into(), 171.2, 1, None), Row("DeepSeek-V2 (MoE-236B, May 2024)".into(), 114.46, 2, None)]);
    for other in ["", "a,b\n1,2", "<!DOCTYPE html>\n<p>"] { assert!(fetch::parse_epoch(other).is_none(), "{other}"); }
}

/// What ships must be every board, whole, and must know models of the three programs that list theirs.
#[test]
fn every_board_ships_and_knows_the_models_that_are_launched() {
    let b = shipped();
    assert_eq!(b.tables.keys().copied().collect::<Vec<_>>(), Board::ALL);
    assert!(b.tables.values().all(|t| t.rows.len() > ZERO_PLACE && is_date(&t.date)));
    for engine in ["claude", "openai", "agy"] {
        assert!(crate::assistant::models::names(engine).iter().any(|m| b.score(m, ALL_ROUND).is_some_and(|s| s.estimated_from.is_none())), "{engine}");
    }
}

/// Brings `snapshot.json` up to date from the real boards (docs/aether-agent-routing-decisions.md). It uses the network, so it is run by hand:
/// `cargo test --lib benchmarks::tests::write_the_snapshot -- --ignored`.
#[test]
#[ignore = "reads the public boards and rewrites the copy that ships"]
fn write_the_snapshot() {
    let boards: Tables = fetch::all().into_iter().filter_map(|(board, table)| Some((board, checked(table)?))).collect();
    assert_eq!(boards.keys().copied().collect::<Vec<_>>(), Board::ALL, "a board did not answer: nothing is written");
    let read_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let line = |row: &Row| serde_json::to_string(row).unwrap();
    let tables: Vec<String> = boards.iter().map(|(board, t)| format!("{}:{{\"date\":\"{}\",\"rows\":[\n{}\n]}}", serde_json::to_string(board).unwrap(), t.date,
        t.rows.iter().map(line).collect::<Vec<_>>().join(",\n"))).collect();
    let text = format!("{{\"read_at\":{read_at},\"boards\":{{\n{}\n}}}}\n", tables.join(",\n"));
    assert!(serde_json::from_str::<Saved>(&text).is_ok_and(|s| s.boards == boards));
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/assistant/benchmarks/snapshot.json"), text).unwrap();
}
