//! `/benchmarks` against a real in-memory `Memory`: what is written is what the card compares.
use super::*;
use crate::measure::AnswerShape;
use crate::persistence::response_benchmarks::{CostBasis, Origin, Outcome, ResponseRow};
use crate::persistence::{Memory, MissionBrief};
use crate::tui::chat::benchmark_card::BenchmarkCard;
use std::sync::mpsc::channel;

struct Mem(Option<Arc<Memory>>);
impl Engine for Mem {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
    fn live_memory(&self) -> Option<Arc<Memory>> { self.0.clone() }
}

fn panel(memory: Option<Arc<Memory>>) -> Panel {
    let (_tx, rx) = channel();
    Panel::new(Arc::new(Mem(memory)), rx)
}

fn row(key: &str, program: &str, provider: &str, model: &str, days_ago: u64) -> ResponseRow {
    ResponseRow {
        ended_ms: crate::collector::now_ms() - days_ago * 86_400_000 - 1_000, origin: if program == "aether" { Origin::Chat } else { Origin::Agent },
        program: program.into(), engine: None, provider: provider.into(), model: model.into(), effort: Some("high".into()), project_key: Some("C:/work/tienda".into()),
        mission_id: None, session_id: "s".into(), actor: None, outcome: Outcome::Ok, first_ms: Some(300), total_ms: Some(900), model_calls: Some(1), tool_calls: Some(0),
        input: Some(100), output: Some(20), cache_read: Some(50), cache_write: None, cost: Some((1_500, CostBasis::List)), answer: Some(AnswerShape::of("Dos palabras")),
        dedupe_key: key.into(),
    }
}

fn setup() -> (Arc<Memory>, Panel) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    for r in [
        row("a", "claude-code", "anthropic", "claude-opus-5-5", 0), row("b", "codex", "openai", "gpt-6.2-sol", 3), row("c", "aether", "anthropic", "claude-opus-5-5", 0),
        row("d", "codex", "openai", "gpt-6.2-sol", 60),
        ResponseRow { outcome: Outcome::Cancelled, ..row("e", "claude-code", "anthropic", "claude-opus-5-5", 0) },
    ] { memory.benchmark_record(&r).unwrap(); }
    let p = panel(Some(memory.clone()));
    (memory, p)
}

fn card(panel: &mut Panel, line: &str) -> BenchmarkCard {
    panel.run_command_scoped(line, None);
    match panel.log().entries().last() { Some(Entry::Benchmarks(card)) => card.clone(), other => panic!("{line}: expected a card, got {other:?} / {:?}", panel.note) }
}

fn shown(card: &BenchmarkCard) -> Vec<(Origin, &str, u64)> { card.groups.iter().map(|g| (g.origin, g.label.as_str(), g.ok + g.cancelled)).collect() }

#[test]
fn bare_benchmarks_compares_the_models_of_the_last_30_days_and_writes_nothing() {
    let (memory, mut p) = setup();
    let c = card(&mut p, "benchmarks");
    assert_eq!(shown(&c), [(Origin::Chat, "claude-opus-5-5", 1), (Origin::Agent, "claude-opus-5-5", 2), (Origin::Agent, "gpt-6.2-sol", 1)]);
    assert_eq!(c.title, "Benchmarks por modelo · últimos 30 días · 4 respuestas (1 sin terminar)");
    assert_eq!(memory.benchmark_rows(0).unwrap().len(), 5);
}

#[test]
fn the_words_choose_the_grouping_the_time_and_the_filter_in_any_order() {
    let (memory, mut p) = setup();
    assert_eq!(shown(&card(&mut p, "benchmarks agentes todo")), [(Origin::Chat, "AETHER", 1), (Origin::Agent, "Claude Code", 2), (Origin::Agent, "Codex", 2)]);
    assert_eq!(shown(&card(&mut p, "benchmarks 24h proveedores")), [(Origin::Chat, "Anthropic", 1), (Origin::Agent, "Anthropic", 2)]);
    let filtered = card(&mut p, "benchmarks Claude Code");
    assert_eq!(shown(&filtered), [(Origin::Agent, "claude-opus-5-5", 2)]);
    assert!(filtered.title.contains("«claude code»"), "{}", filtered.title);
    memory.mission_brief_save(&MissionBrief { id: "id-1".into(), created_ms: 1, slug: "menu-nuevo".into(), branch: "b".into(), worktree: "C:/work/otra".into(), objective: "o".into(), why: None }).unwrap();
    memory.benchmark_record(&ResponseRow { mission_id: Some("id-1".into()), ..row("m", "opencode", "zai", "glm-5.4", 0) }).unwrap();
    assert_eq!(shown(&card(&mut p, "benchmarks menu-nuevo")), [(Origin::Agent, "glm-5.4", 1)]);
}

#[test]
fn nothing_measured_a_flag_and_no_memory_are_said_in_words() {
    let (_, mut p) = setup();
    p.run_command_scoped("benchmarks nadie", None);
    assert!(p.note.as_deref().is_some_and(|n| n.contains("Sin respuestas medidas con «nadie»")), "{:?}", p.note);
    p.run_command_scoped("benchmarks --modelos", None);
    assert_eq!(p.note.as_deref(), Some(crate::tui::commands::direct::usage_note("benchmarks").as_str()));
    let mut p = panel(None);
    p.run_command_scoped("benchmarks", None);
    assert!(p.note.as_deref().is_some_and(|n| n.contains("memoria de AETHER no está disponible")), "{:?}", p.note);
}
