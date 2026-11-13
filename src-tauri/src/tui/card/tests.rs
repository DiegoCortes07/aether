use super::*;
use ratatui::style::Color;
use crate::assistant::session_rows;
use crate::model::{Agent, AgentEvent, Kind};
use crate::tui::radar::{radar_rows, Coverage};
use crate::tui::tree::tree;
use std::collections::HashSet;

const NOW: u64 = 10_000_000_000;
const TERRACOTTA: Color = Color::Rgb(244, 140, 95);

fn event(agent: Agent, id: &str, project: &str, source: Option<&str>, age_ms: u64) -> AgentEvent {
    let mut e = AgentEvent::new(agent, id, NOW - age_ms, Kind::Prompt);
    e.project = Some(project.to_owned());
    e.source = source.map(str::to_owned);
    e
}
fn lines_of(events: Vec<AgentEvent>, collapsed: &HashSet<String>) -> Vec<TreeLine> {
    tree(&radar_rows(&session_rows(&events), NOW, Coverage::Live).rows, collapsed)
}
fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}
/// The mascot cells of a card row: the 12 spans after `│ `.
fn sprite_spans(line: &Line<'static>) -> Vec<Span<'static>> {
    line.spans[1..1 + sprite::COLS].to_vec()
}

#[test]
fn an_expanded_project_is_a_card_with_its_orchestrator_mascot_beside_its_lines() {
    let tree = lines_of(vec![event(Agent::Claude, "c", "C:\\work\\proj", None, 1_000)], &HashSet::new());
    let rows = rows(&tree, Some(1), 60);
    assert_eq!(rows.lines.len(), 6, "top border, 4 mascot rows (header + 1 session + 2 blank), bottom border");
    assert!(rows.lines.iter().all(|l| l.width() == 60), "every row fills the panel so the right border lines up");
    assert!(text(&rows.lines[0]).starts_with('╭') && text(&rows.lines[0]).ends_with('╮'));
    assert!(text(&rows.lines[5]).starts_with('╰') && text(&rows.lines[5]).ends_with('╯'));
    let mascot = sprite::mascot("claude", None);
    for k in 0..4 {
        assert_eq!(sprite_spans(&rows.lines[1 + k]), mascot[k].spans, "mascot row {k}");
        assert!(text(&rows.lines[1 + k]).starts_with("│ ") && text(&rows.lines[1 + k]).ends_with(" │"));
    }
    let header = text(&rows.lines[1]);
    assert!(header.contains(&tree[0].line()), "the header's model text: {header:?}");
    assert!(text(&rows.lines[2]).contains(&tree[1].line()), "the session's model text");
    assert_eq!(rows.selected, Some(2));
    assert!(text(&rows.lines[2]).contains("❯ "));
}

#[test]
fn a_collapsed_project_stays_one_plain_line_without_a_mascot() {
    let open = lines_of(vec![event(Agent::Claude, "c", "C:\\work\\proj", None, 1_000)], &HashSet::new());
    let collapsed: HashSet<String> = [open[0].id().to_owned()].into();
    let tree = lines_of(vec![event(Agent::Claude, "c", "C:\\work\\proj", None, 1_000)], &collapsed);
    let rows = rows(&tree, Some(0), 60);
    assert_eq!(rows.lines.len(), 1);
    assert_eq!(text(&rows.lines[0]).trim_end(), format!("❯ {}", tree[0].line()));
    assert_eq!(rows.selected, Some(0));
}

#[test]
fn narrower_than_min_width_keeps_the_plain_tree() {
    let tree = lines_of(vec![event(Agent::Claude, "c", "C:\\work\\proj", None, 1_000)], &HashSet::new());
    let rows = rows(&tree, Some(1), MIN_WIDTH - 1);
    assert_eq!(rows.lines.iter().map(|l| text(l).trim_end().to_owned()).collect::<Vec<_>>(), vec![format!("  {}", tree[0].line()), format!("❯ {}", tree[1].line())]);
    assert_eq!(rows.selected, Some(1));
}

#[test]
fn the_focused_card_border_wears_the_mascot_colour_and_the_others_the_subtle_border() {
    let tree = lines_of(vec![
        event(Agent::Claude, "c", "C:\\work\\a", None, 1_000),
        event(Agent::Codex, "x", "C:\\work\\b", None, 5_000),
    ], &HashSet::new());
    let rows = rows(&tree, Some(1), 60);
    assert_eq!(rows.lines.len(), 12, "two cards of six rows");
    assert_eq!(border_color(&rows.lines[0]), Some(TERRACOTTA), "the selection is in the claude card");
    assert_eq!(border_color(&rows.lines[6]), Some(theme::BORDER));
    assert_eq!(sprite_spans(&rows.lines[7]), sprite::mascot("codex", None)[0].spans, "each card wears its own mascot");
}

#[test]
fn a_gentle_shell_project_wears_the_rose_and_a_long_line_is_cut_with_an_ellipsis() {
    let mut e = event(Agent::Claude, "g", "C:\\work\\proj", Some("gentle-shell"), 1_000);
    e.model = Some("claude-opus-5-5-with-a-very-long-model-name".into());
    let tree = lines_of(vec![e], &HashSet::new());
    let rows = rows(&tree, Some(1), MIN_WIDTH);
    assert_eq!(sprite_spans(&rows.lines[1]), sprite::mascot("claude", Some("gentle-shell"))[0].spans);
    let session = text(&rows.lines[2]);
    assert!(session.contains('…') && session.ends_with(" │"), "{session:?}");
    assert!(rows.lines.iter().all(|l| l.width() == MIN_WIDTH));
    // The selected background moves onto the cut spans.
    let cut = &rows.lines[2].spans[1 + sprite::COLS + 1..rows.lines[2].spans.len() - 1];
    assert!(cut.iter().all(|s| s.style.bg == Some(theme::SELECTED_BG)), "{cut:?}");
}

#[test]
fn every_drawn_row_knows_its_tree_line_and_card_header_for_the_mouse() {
    let events = vec![event(Agent::Claude, "c", r"C:\work\proj", None, 1_000), event(Agent::Claude, "d", r"C:\work\solo", None, 90_000)];
    let mut collapsed = HashSet::new();
    let full = lines_of(events.clone(), &collapsed);
    let solo = full.iter().position(|l| l.line().contains("solo")).unwrap();
    collapsed.insert(full[solo].id().to_owned());
    let tree = lines_of(events, &collapsed);
    let rows = rows(&tree, Some(1), 60);
    assert_eq!(rows.owners.len(), rows.lines.len(), "one owner per drawn row");
    let text_from = 2 + sprite::COLS + GAP;
    // The card: borders belong to the header, the header row and the session row carry their own line in the text columns.
    assert_eq!(rows.owners[0], Owner { line: 0, header: 0, text: 0..0 });
    assert_eq!(rows.owners[1], Owner { line: 0, header: 0, text: text_from..60 - 2 });
    assert_eq!(rows.owners[2], Owner { line: 1, header: 0, text: text_from..60 - 2 });
    assert_eq!(rows.owners[3], Owner { line: 0, header: 0, text: 0..0 }, "a mascot-only row");
    assert_eq!(rows.owners[5], Owner { line: 0, header: 0, text: 0..0 }, "the bottom border");
    // The collapsed project is one plain line: its text spans the whole row.
    assert_eq!(rows.owners[6], Owner { line: 2, header: 2, text: 0..60 });
}

#[test]
fn every_root_agent_of_a_project_wears_its_own_full_size_mascot_beside_its_sub_agents() {
    let mut sub_a = event(Agent::Claude, "ca", r"C:\work\proj", None, 2_000);
    sub_a.parent_session_id = Some("c".into());
    let mut sub_b = event(Agent::Codex, "xb", r"C:\work\proj", None, 3_000);
    sub_b.parent_session_id = Some("x".into());
    let events = vec![
        event(Agent::Claude, "c", r"C:\work\proj", None, 1_000), sub_a,
        event(Agent::Codex, "x", r"C:\work\proj", None, 4_000), sub_b,
    ];
    let tree = lines_of(events, &HashSet::new());
    let rows = rows(&tree, Some(1), 60);
    assert!(rows.lines.iter().all(|l| l.width() == 60), "every row fills the panel");
    let claude = sprite::mascot("claude", None);
    let codex = sprite::mascot("codex", None);
    let drawn = |mascot: &[Line<'static>]| (0..rows.lines.len().saturating_sub(sprite::ROWS as usize - 1))
        .filter(|&at| (0..sprite::ROWS as usize).all(|k| rows.lines[at + k].spans.get(1..1 + sprite::COLS) == Some(&mascot[k].spans[..])))
        .count();
    assert_eq!(drawn(&claude), 1, "the first root keeps its mascot at full size");
    assert_eq!(drawn(&codex), 1, "the second root is not left without an identity or shrunk");
    for line in &tree[1..] {
        assert!(rows.lines.iter().any(|l| text(l).contains(&line.line())), "line stays whole and readable: {}", line.line());
    }
}
