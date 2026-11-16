use super::*;
use crate::tui::tree::{header_id, tree};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use ratatui::Terminal;
use std::collections::HashSet;

/// The inside of the window as S8 draws it: the sample, then what it means, from the same column on every row.
const ROWS: [&str; 7] = [
    "  ✻ claude               una sesión que trabaja",
    "  ◈ deepseek 50 min      una en reposo, y hace cuánto",
    "  espera permiso · 3 min necesita tu respuesta",
    "  error · 4 min          terminó con un error",
    "  ∗                      un subagente (rubí: falló)",
    "  ·                      une las sesiones de un proyecto",
    "  proyecto · 2 sesiones  un proyecto plegado",
];

/// The legend drawn in a body that is the whole `w`×`h` screen.
fn drawn(w: u16, h: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, f.area())).unwrap();
    terminal.backend().buffer().clone()
}

fn row(buf: &Buffer, area: Rect, y: u16) -> String {
    (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect()
}

fn text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn the_window_is_the_one_of_the_mock_up_word_for_word() {
    let buf = drawn(62, 9);
    let whole = Rect::new(0, 0, 62, 9);
    assert_eq!(row(&buf, whole, 0), format!("╭ Leyenda {}╮", "─".repeat(51)));
    for (i, want) in ROWS.iter().enumerate() {
        assert_eq!(row(&buf, whole, 1 + i as u16), format!("│{want:<60}│"), "row {i}");
    }
    assert_eq!(row(&buf, whole, 8), format!("╰ cualquier tecla cierra {}╯", "─".repeat(36)));
    // One row per mark of the sky, each with its explanation.
    assert_eq!(rows().len(), ROWS.len());
    assert!(rows().iter().all(|(sample, what)| !text(sample).trim().is_empty() && !what.is_empty()));
}

#[test]
fn every_sample_is_a_piece_of_a_real_sky_with_the_style_the_sky_gives_it() {
    // A sky that holds everything the legend names: a working star with a sub-agent, a resting one, a permission
    // wait and an error in one project (so its stars are joined by dots), and a folded project of two sessions.
    let star = |id: &str, depth: usize, agent: &str, project: &str, state: &'static str, age_min: u64| RadarRow {
        id: id.into(),
        depth,
        agent: agent.into(),
        source: None,
        project: Some(project.into()),
        model: None,
        state,
        word: state_word(state),
        age_ms: age_min * 60_000,
        open_tools: 0,
        role: None,
    };
    let fleet = vec![
        star("c", 0, "claude", "p", "working", 0),
        star("c1", 1, "claude", "p", "working", 0),
        star("d", 0, "deepseek", "p", "idle", 50),
        star("x", 0, "codex", "p", "waiting-permission", 3),
        star("a", 0, "agy", "p", "error", 4),
        star("f1", 0, "claude", "proyecto", "working", 5),
        star("f2", 0, "claude", "proyecto", "working", 6),
    ];
    let folded: HashSet<String> = [header_id(Some("proyecto"))].into();
    let sky = sky::sky(&tree(&fleet, &folded), None, 200);
    let in_the_sky: Vec<&Span> = sky.marks.iter().flat_map(|mark| &mark.spans).collect();
    for (sample, what) in rows() {
        let drawn: Vec<&Span> = sample.iter().filter(|span| !span.content.trim().is_empty()).collect();
        assert!(!drawn.is_empty(), "{what}");
        for span in drawn {
            assert!(in_the_sky.contains(&span), "{what}: {span:?} is not drawn like this anywhere in the sky");
        }
    }
    // And those styles are the ones S8 names, so a change of the sky's look is seen here too.
    let style_of = |needle: &str| rows().into_iter().flat_map(|(sample, _)| sample).find(|span| span.content.contains(needle)).unwrap_or_else(|| panic!("{needle}")).style;
    assert_eq!(style_of("✻ claude"), Style::new().fg(theme::identity("claude").color).add_modifier(Modifier::BOLD), "the working star: its brand colour, bold");
    assert_eq!(style_of("◈ deepseek"), Style::new().fg(theme::MUTED), "the resting star: muted");
    assert_eq!(style_of("50 min"), Style::new().fg(theme::MUTED));
    assert_eq!(style_of("espera permiso"), Style::new().fg(theme::AMBER));
    assert_eq!(style_of("error"), Style::new().fg(theme::RUBY));
    assert_eq!(style_of(sky::SATELLITE), Style::new().fg(theme::MUTED));
}

#[test]
fn the_window_wears_the_lavender_halo_and_explains_in_quiet_text_on_the_lifted_surface() {
    let buf = drawn(62, 9);
    for (x, y) in [(0, 0), (61, 0), (0, 8), (61, 8), (30, 0), (0, 4)] {
        assert_eq!(buf[(x, y)].fg, theme::Halo::Lavender.color(), "the border at ({x},{y})");
    }
    for x in 2..9 {
        assert_eq!(buf[(x, 0)].fg, theme::Halo::Lavender.color(), "the title");
        assert!(buf[(x, 0)].modifier.contains(Modifier::BOLD), "the title is bold");
    }
    for x in 2..24 {
        assert_eq!(buf[(x, 8)].fg, theme::MUTED, "how to close it, quietly");
    }
    assert!(buf.content().iter().all(|cell| cell.bg == theme::SURFACE), "every cell of the window");
    // The explanations start at the same column on every row and are quiet text.
    let column = ROWS[0][..ROWS[0].find("una").unwrap()].chars().count() as u16 + 1;
    for (i, want) in ROWS.iter().enumerate() {
        let y = 1 + i as u16;
        let words = want.chars().count() as u16 + 1;
        assert_ne!(buf[(column, y)].symbol(), " ", "row {i} explains from column {column}");
        assert_eq!(buf[(column - 1, y)].symbol(), " ", "row {i}");
        assert!((column..words).all(|x| buf[(x, y)].fg == theme::MUTED && !buf[(x, y)].modifier.contains(Modifier::BOLD)), "row {i}");
    }
}

#[test]
fn the_window_is_centred_in_the_body_and_never_larger_than_it() {
    assert_eq!(area(Rect::new(0, 1, 140, 42)), Rect::new(39, 17, 62, 9));
    assert_eq!(area(Rect::new(0, 1, 120, 28)), Rect::new(29, 10, 62, 9));
    // A body smaller than the window: the window is the body, in that direction.
    assert_eq!(area(Rect::new(0, 1, 62, 9)), Rect::new(0, 1, 62, 9));
    assert_eq!(area(Rect::new(0, 1, 40, 10)), Rect::new(0, 1, 40, 9));
    assert_eq!(area(Rect::new(0, 1, 80, 4)), Rect::new(9, 1, 62, 4));
    assert_eq!(area(Rect::new(0, 1, 20, 4)), Rect::new(0, 1, 20, 4));
    assert_eq!(area(Rect::new(3, 2, 0, 0)), Rect::new(3, 2, 0, 0));
}

#[test]
fn a_narrow_or_short_body_cuts_the_rows_and_never_wraps_them() {
    // Narrow: every row keeps its own line, cut at the right edge.
    let buf = drawn(40, 9);
    let whole = Rect::new(0, 0, 40, 9);
    for (i, want) in ROWS.iter().enumerate() {
        let cut: String = want.chars().take(38).collect();
        assert_eq!(row(&buf, whole, 1 + i as u16), format!("│{cut:<38}│"), "row {i}");
    }
    assert!(row(&buf, whole, 0).starts_with("╭ Leyenda ─") && row(&buf, whole, 8).starts_with("╰ cualquier tecla cierra ─"));
    // Short: the first rows, in order; the rest is not drawn.
    let buf = drawn(62, 4);
    let whole = Rect::new(0, 0, 62, 4);
    for (i, want) in ROWS.iter().take(2).enumerate() {
        assert_eq!(row(&buf, whole, 1 + i as u16), format!("│{want:<60}│"), "row {i}");
    }
    assert!(row(&buf, whole, 3).starts_with('╰'));
    // The smallest body the panels leave (`layout::MIN_WIDTH` × 4 rows), and bodies with no room at all: nothing panics.
    let buf = drawn(20, 4);
    assert_eq!(row(&buf, Rect::new(0, 0, 20, 4), 1), "│  ✻ claude        │");
    for (w, h) in [(0, 0), (1, 1), (2, 2), (3, 3), (62, 2), (1, 9)] {
        drawn(w, h);
    }
}
