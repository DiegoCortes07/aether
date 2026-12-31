use super::*;
use crate::tui::tree::{header_id, tree};
use ratatui::style::Modifier;
use std::collections::HashSet;

/// The legend section of the help window: the sample, then what it means, from the same column on every row.
const ROWS: [&str; 18] = [
    "  ● ✻ claude        trabajando  <1m    una sesión que trabaja",
    "  ⚙ ⬡ codex         ejecutando  <1m    ejecuta una herramienta",
    "  ◆ ϟ opencode  espera permiso   3m    necesita tu permiso",
    "  ? ✻ claude       te pregunta   2m    te hizo una pregunta",
    "  ✕ ✦ agy            con error   4m    terminó con un error",
    "  ○ ◈ deepseek       en reposo  50m    en reposo, y hace cuánto",
    // panel-agentes-apodos S3: the nickname and the chips.
    "  ● ✻ claude·tests ✎  trabajando  <1m  apodo (programa·apodo) y lo que hace",
    "  ✎                                    edita",
    "  ⌕                                    lee o busca",
    "  ⌨                                    ejecuta un comando",
    "  ⏸                                    espera tu permiso",
    "  ?                                    espera tu respuesta",
    "  z                                    reposo",
    "  ✕                                    error",
    "  ⚙                                    otra herramienta",
    "  +2                                   subagentes: se listan al seleccionar su sesión",
    // terminal-manager S8: the «unread» dot.
    "  •                                    algo nuevo que aún no has visto",
    "  proyecto · 2 sesiones                un proyecto plegado",
];

fn text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn the_section_names_every_mark_of_the_list_word_for_word() {
    let drawn: Vec<String> = lines().iter().map(|line| text(&line.spans)).collect();
    assert_eq!(drawn, ROWS);
    // One row per mark of the radar, each with its explanation.
    assert_eq!(rows().len(), ROWS.len());
    assert!(rows().iter().all(|(sample, what)| !text(sample).trim().is_empty() && !what.is_empty()));
}

#[test]
fn every_sample_is_a_piece_of_a_real_list_with_the_style_the_list_gives_it() {
    // A radar that holds everything the legend names: a session at work with two sub-agents, one with a tool open, a
    // permission wait, an error, a resting one with something unseen, and a folded project of two sessions.
    let session = |id: &str, depth: usize, agent: &str, project: &str, state: &'static str, age_min: u64| RadarRow {
        id: id.into(),
        depth,
        agent: agent.into(),
        source: None,
        cloud_profile: None,
        project: Some(project.into()),
        model: None,
        state,
        word: state_word(state),
        age_ms: age_min * 60_000,
        open_tools: 0,
        role: None,
        unread: false,
        alias: None,
        done: false, tool: None, nick: None, task: None,
    };
    let fleet = vec![
        session("c", 0, "claude", "p", "working", 0),
        session("k", 0, "claude", "p", "working", 0),
        session("k1", 1, "claude", "p", "working", 0),
        session("k2", 1, "claude", "p", "working", 0),
        session("x", 0, "codex", "p", "running-tool", 0),
        session("o", 0, "opencode", "p", "waiting-permission", 3),
        session("q", 0, "claude", "p", "waiting-answer", 2),
        session("a", 0, "agy", "p", "error", 4),
        RadarRow { unread: true, ..session("d", 0, "deepseek", "p", "idle", 50) },
        session("d2", 0, "deepseek", "p", "idle", 50),
        RadarRow { nick: Some("tests".into()), tool: Some("Edit".into()), ..session("n", 0, "claude", "p", "working", 0) },
        RadarRow { tool: Some("Read".into()), ..session("n2", 0, "claude", "p", "working", 0) },
        RadarRow { tool: Some("Bash".into()), ..session("n3", 0, "claude", "p", "working", 0) },
        RadarRow { nick: Some("permission".into()), ..session("p1", 0, "claude", "p", "waiting-permission", 3) },
        RadarRow { nick: Some("question".into()), ..session("p2", 0, "claude", "p", "waiting-answer", 2) },
        RadarRow { nick: Some("rest".into()), ..session("p3", 0, "claude", "p", "idle", 50) },
        RadarRow { nick: Some("failed".into()), ..session("p4", 0, "claude", "p", "error", 4) },
        RadarRow { nick: Some("tool".into()), ..session("p5", 0, "claude", "p", "running-tool", 0) },
        session("f1", 0, "claude", "proyecto", "working", 5),
        session("f2", 0, "claude", "proyecto", "working", 6),
    ];
    let folded: HashSet<String> = [header_id(Some("proyecto"))].into();
    let list = roster::roster(&tree(&fleet, &folded), None, 200);
    // The classic radar still draws chips for named sessions; Riel spells out the activity.
    let rail = roster::rail(&tree(&fleet, &folded), None, 24);
    let on_the_radar: Vec<&Span> = list.marks.iter().chain(&rail.marks).flat_map(|mark| &mark.spans).collect();
    for (sample, what) in rows() {
        let drawn: Vec<&Span> = sample.iter().filter(|span| !span.content.trim().is_empty()).collect();
        assert!(!drawn.is_empty(), "{what}");
        for span in drawn {
            assert!(on_the_radar.contains(&span), "{what}: {span:?} is not drawn like this anywhere on the radar");
        }
    }
    // And those styles are the ones the list is read by, so a change of its look is seen here too.
    let style_of = |needle: &str| rows().into_iter().flat_map(|(sample, _)| sample).find(|span| span.content.contains(needle)).unwrap_or_else(|| panic!("{needle}")).style;
    let brand = |agent: &str| Style::new().fg(theme::identity(agent).color);
    assert_eq!(style_of("✻"), brand("claude").add_modifier(Modifier::BOLD), "a session at work: its brand glyph, bold");
    assert_eq!(style_of(" claude"), brand("claude").add_modifier(Modifier::BOLD), "and its name in its brand colour, bold");
    assert_eq!(style_of("◈"), brand("deepseek"), "a resting one keeps its brand glyph");
    assert_eq!(style_of(" deepseek"), Style::new().fg(theme::MUTED), "and its name is quiet");
    assert_eq!(style_of("50m"), Style::new().fg(theme::MUTED));
    assert_eq!(style_of("trabajando"), Style::new().fg(theme::EMERALD));
    assert_eq!(style_of("ejecutando"), Style::new().fg(theme::CYAN));
    assert_eq!(style_of("espera permiso"), Style::new().fg(theme::AMBER));
    assert_eq!(style_of("con error"), Style::new().fg(theme::RUBY));
    assert_eq!(style_of("en reposo"), Style::new().fg(theme::MUTED));
    assert_eq!(style_of("◆"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD), "the glyph of a permission wait");
    assert_eq!(style_of("✕"), Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD), "the glyph of an error");
    assert_eq!(style_of("+2"), Style::new().fg(theme::MUTED), "the count of sub-agents");
    assert_eq!(style_of(roster::UNREAD), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD), "the unread dot");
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

/// panel-agentes-apodos S3, S6: every chip of the panel is named with its meaning, and a sample row shows a nickname.
#[test]
fn the_legend_names_every_chip_and_shows_a_nickname() {
    let drawn: Vec<(String, &str)> = rows().iter().map(|(sample, what)| (text(sample), *what)).collect();
    for (chip, what) in [
        ("✎", "edita"),
        ("⌕", "lee o busca"),
        ("⌨", "ejecuta un comando"),
        ("⏸", "espera tu permiso"),
        ("?", "espera tu respuesta"),
        ("z", "reposo"),
        ("✕", "error"),
        ("⚙", "otra herramienta"),
    ] {
        assert!(drawn.iter().any(|(sample, said)| sample.trim() == chip && said.contains(what)), "{chip} {what}: {drawn:#?}");
    }
    assert!(drawn.iter().any(|(sample, what)| sample.contains("claude·tests ✎") && what.contains("apodo")), "{drawn:#?}");
    // Colour only reinforces: the glyph is the same one in every state it can be drawn for.
    assert_eq!(rows().len(), ROWS.len());
}
