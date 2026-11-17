use super::*;
use crate::tui::tree::{header_id, tree};
use ratatui::style::Modifier;
use std::collections::HashSet;

/// The legend section of the help window as S8 draws it: the sample, then what it means, from the same column on every row.
const ROWS: [&str; 9] = [
    "  ✻ claude               una sesión que trabaja",
    "  ◈ deepseek 50 min      una en reposo, y hace cuánto",
    "  espera permiso · 3 min necesita tu respuesta",
    "  error · 4 min          terminó con un error",
    "  ∗                      un subagente (rubí: falló)",
    "  ·                      une las sesiones de un proyecto",
    "  proyecto · 2 sesiones  un proyecto plegado",
    // terminal-manager S8: the badge of a session that needs the user, and the «unread» dot.
    "  ◆ ✕                    te necesita: espera permiso o falló",
    "  •                      algo nuevo que aún no has visto",
];

fn text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn the_section_is_the_one_of_the_mock_up_word_for_word() {
    let drawn: Vec<String> = lines().iter().map(|line| text(&line.spans)).collect();
    assert_eq!(drawn, ROWS);
    // One row per mark of the sky, each with its explanation.
    assert_eq!(rows().len(), ROWS.len());
    assert!(rows().iter().all(|(sample, what)| !text(sample).trim().is_empty() && !what.is_empty()));
}

#[test]
fn every_sample_is_a_piece_of_a_real_sky_with_the_style_the_sky_gives_it() {
    // A sky that holds everything the legend names: a working star with a sub-agent, a resting one with something
    // unseen, a permission wait and an error in one project (so its stars are joined by dots), and a folded project of
    // two sessions.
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
        unread: false,
        alias: None,
    };
    let fleet = vec![
        star("c", 0, "claude", "p", "working", 0),
        star("c1", 1, "claude", "p", "working", 0),
        RadarRow { unread: true, ..star("d", 0, "deepseek", "p", "idle", 50) },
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
    assert_eq!(style_of("◆"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD), "the badge of a permission wait");
    assert_eq!(style_of("✕"), Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD), "the badge of an error");
    assert_eq!(style_of(sky::UNREAD), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD), "the unread dot");
}

#[test]
fn every_explanation_is_quiet_text_from_the_same_column() {
    let column = ROWS[0][..ROWS[0].find("una").unwrap()].chars().count();
    for (i, line) in lines().iter().enumerate() {
        let what = line.spans.last().unwrap();
        assert_eq!(what.style, Style::new().fg(theme::MUTED), "row {i}");
        let before: usize = line.spans[..line.spans.len() - 1].iter().map(Span::width).sum();
        assert_eq!(before, column, "row {i} explains from column {column}");
    }
}
