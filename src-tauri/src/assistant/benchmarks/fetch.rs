//! Reads the public boards (`super`): plain requests to two fixed addresses, with no key, no redirect and a cap on what is read.
use super::{Board, Row, Table, Tables, MAX_ROWS};
use std::io::Read;
use std::time::Duration;

const ARENA: &str = "https://datasets-server.huggingface.co/filter";
const ARENA_DATASET: &str = "lmarena-ai/leaderboard-dataset";
const EPOCH: &str = "https://epoch.ai/data/eci_scores.csv";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// The most rows the service gives at once.
const PAGE: usize = 100;

/// Where Arena's dataset keeps a board: its configuration and its category.
fn arena(board: Board) -> Option<(&'static str, &'static str)> {
    match board {
        Board::Web => Some(("webdev", "overall")),
        Board::Agent => Some(("agent", "overall")),
        Board::Coding => Some(("text", "coding")),
        Board::Expert => Some(("text", "expert")),
        Board::Writing => Some(("text", "industry_writing_and_literature_and_language")),
        Board::Epoch => None,
    }
}

/// Every board that answered.
pub(super) fn all() -> Tables {
    Board::ALL.into_iter().filter_map(|board| Some((board, match arena(board) {
        Some((config, category)) => arena_board(config, category)?,
        None => parse_epoch(&body(agent().get(EPOCH))?)?,
    }))).collect()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().redirects(0).timeout(TIMEOUT).build()
}

fn body(request: ureq::Request) -> Option<String> {
    let response = request.call().ok().filter(|r| r.status() == 200)?;
    let mut text = String::new();
    response.into_reader().take(MAX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

/// A whole board, or nothing: half of one would put its models in the wrong place.
fn arena_board(config: &str, category: &str) -> Option<Table> {
    let mut board: Option<Table> = None;
    for offset in (0..MAX_ROWS).step_by(PAGE) {
        let request = agent().get(ARENA).query("dataset", ARENA_DATASET).query("config", config).query("split", "latest")
            .query("where", &format!("\"category\"='{category}'")).query("orderby", "\"rank\"")
            .query("offset", &offset.to_string()).query("length", &PAGE.to_string());
        let (page, total) = parse_arena(&body(request)?)?;
        match &mut board {
            Some(board) => board.rows.extend(page.rows),
            None => board = Some(page),
        }
        if offset + PAGE >= total { break; }
    }
    board
}

/// Four decimals are more than any board means.
fn rounded(n: f64) -> f64 {
    (n * 1e4).round() / 1e4
}

/// A page of a board and how many rows the whole board has. Most boards rate (`rating`), the agent one scores (`score`); both
/// give the low end of the interval, which is what is kept.
pub(super) fn parse_arena(text: &str) -> Option<(Table, usize)> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let total = usize::try_from(doc["num_rows_total"].as_u64()?).ok()?;
    let rows: Vec<&serde_json::Value> = doc["rows"].as_array()?.iter().map(|row| &row["row"]).collect();
    let date = rows.first()?["leaderboard_publish_date"].as_str()?.to_owned();
    let rows = rows.into_iter().filter_map(|row| {
        let score = ["rating_lower", "score_ci_lower", "rating", "score"].iter().find_map(|field| row[*field].as_f64())?;
        // The text boards write it as a decimal (`1.0`).
        let place = row["rank"].as_f64().filter(|place| (1.0..1e6).contains(place))? as u32;
        Some(Row(row["model_name"].as_str()?.to_owned(), rounded(score), place, row["cost_per_task_p50"].as_f64().map(rounded)))
    }).collect();
    Some((Table { date, rows }, total))
}

/// One line of a CSV: its fields, a quoted one without its quotes.
fn fields(line: &str) -> Vec<String> {
    let (mut out, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => { field.push('"'); chars.next(); }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    out.push(field);
    out
}

/// Epoch AI's index: `Model`, `eci`, `eci_ci_low` and the day of each model; the newest one dates the table.
pub(super) fn parse_epoch(text: &str) -> Option<Table> {
    let mut lines = text.lines();
    let head = fields(lines.next()?.trim_start_matches('\u{feff}'));
    let column = |name: &str| head.iter().position(|h| h == name);
    let (model, index, low, day) = (column("Model")?, column("eci")?, column("eci_ci_low")?, column("date")?);
    let mut read: Vec<(String, f64, f64, String)> = lines.map(fields).filter_map(|f| {
        let number = |at: usize| f.get(at).and_then(|n| n.trim().parse::<f64>().ok()).filter(|n| n.is_finite());
        let score = number(index)?;
        Some((f.get(model)?.clone(), score, number(low).unwrap_or(score), f.get(day).cloned().unwrap_or_default()))
    }).collect();
    read.sort_by(|a, b| b.1.total_cmp(&a.1));
    let date = read.iter().map(|(.., day)| day.as_str()).max()?.to_owned();
    let rows = (1..).zip(read).map(|(place, (name, _, low, _))| Row(name, rounded(low), place, None)).collect();
    Some(Table { date, rows })
}
