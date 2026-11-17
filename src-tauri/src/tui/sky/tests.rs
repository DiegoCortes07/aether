use super::*;
use crate::tui::radar::state_word;
use crate::tui::tree::{header_id, tree};
use std::collections::HashSet;

fn row(id: &str, depth: usize, agent: &str, project: &str, state: &'static str, age_min: u64) -> RadarRow {
    RadarRow { id: id.into(), depth, agent: agent.into(), source: None, project: Some(project.into()), model: None, state, word: state_word(state), age_ms: age_min * 60_000, open_tools: 0, role: None, unread: false, alias: None }
}

fn rose(mut row: RadarRow) -> RadarRow {
    row.source = Some("gentle-shell".into());
    row
}

fn role(mut row: RadarRow, role: &str) -> RadarRow {
    row.role = Some(role.into());
    row
}

/// The sample fleet of the preview (tui-constelacion S3): four projects, six sessions, five sub-agents.
fn fleet() -> Vec<RadarRow> {
    vec![
        rose(row("g", 0, "claude", "agent-radar", "running-tool", 0)),
        role(row("g1", 1, "claude", "agent-radar", "working", 0), "scout"),
        role(row("g2", 1, "claude", "agent-radar", "working", 1), "review-risk"),
        role(row("g3", 1, "claude", "agent-radar", "idle", 2), "general-purpose"),
        row("c", 0, "claude", "hackamine2026", "running-tool", 2),
        role(row("c1", 1, "claude", "hackamine2026", "working", 2), "Explore"),
        role(row("c2", 1, "claude", "hackamine2026", "error", 3), "general-purpose"),
        row("x", 0, "codex", "hackamine2026", "waiting-permission", 3),
        row("a", 0, "agy", "voybus", "error", 4),
        row("d", 0, "deepseek", "voybus", "idle", 50),
        row("o", 0, "opencode", "notes", "working", 6),
    ]
}

/// The tree lines of the fleet: 0 agent-radar, 1 gentle-shell, 2–4 its sub-agents, 5 hackamine2026, 6 claude, 7–8 its
/// sub-agents, 9 codex, 10 voybus, 11 agy, 12 deepseek, 13 notes, 14 opencode.
fn lines() -> Vec<TreeLine> {
    tree(&fleet(), &HashSet::new())
}

const GENTLE: usize = 1;
const REVIEW: usize = 3;
const CLAUDE: usize = 6;
const CODEX: usize = 9;
const AGY: usize = 11;
const DEEPSEEK: usize = 12;

fn text(mark: &Mark) -> String {
    mark.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// The sky as rows of text, `width` cells each, trailing spaces cut.
fn drawn(sky: &Sky, width: usize) -> Vec<String> {
    let mut grid = vec![vec![' '; width]; sky.height];
    for mark in &sky.marks {
        for (i, ch) in text(mark).chars().enumerate() {
            if mark.x + i < width {
                grid[mark.y][mark.x + i] = ch;
            }
        }
    }
    grid.into_iter().map(|row| row.into_iter().collect::<String>().trim_end().to_owned()).collect()
}

/// The marks that carry tree line `line`, top first.
fn marks_of(sky: &Sky, line: usize) -> Vec<&Mark> {
    let mut marks: Vec<&Mark> = sky.marks.iter().filter(|m| m.line == Some(line)).collect();
    marks.sort_by_key(|m| m.y);
    marks
}

fn colours(mark: &Mark) -> Vec<Color> {
    mark.spans.iter().filter(|s| !s.content.trim().is_empty()).filter_map(|s| s.style.fg).collect()
}

#[test]
fn the_fleet_is_four_constellations_in_view_at_the_width_of_a_140_column_terminal() {
    // 140 columns leave the radar 93 inner cells and 17 rows (layout.rs). Nothing is selected: three constellations fit
    // side by side, the second a row lower, and the fourth wraps below.
    let sky = sky(&lines(), None, 93);
    assert_eq!(
        drawn(&sky, 93),
        [
            "   agent-radar                                                     voybus",
            "    ❀ gentle-shell ∗∗∗        hackamine2026                         ✦ agy ✕",
            "                               ✻ claude ∗∗                          error · 4 min",
            "                                  ·                                    ·",
            "                                     ⬡ codex ◆                            ◈ deepseek 50 min",
            "                                     espera permiso · 3 min",
            "",
            "   notes",
            "    ϟ opencode",
        ]
    );
    assert!(sky.height <= 17, "every project is in view, where the cards showed two of four");
    assert_eq!(sky.selected, None);
}

#[test]
fn every_line_in_view_has_a_mark_and_no_two_marks_share_a_cell_at_any_width() {
    let lines = lines();
    // The sub-agents and the star (the range of tree lines) each of them belongs to.
    let satellites = [(2, 1..5), (3, 1..5), (4, 1..5), (7, 6..9), (8, 6..9)];
    for width in 12..180 {
        for selected in std::iter::once(None).chain((0..lines.len()).map(Some)) {
            let sky = sky(&lines, selected, width);
            for line in 0..lines.len() {
                // A project name and a star are always drawn; a sub-agent has a mark of its own only while its
                // constellation is open, else it is a satellite on its star's mark.
                let closed = satellites.iter().any(|(sub, star)| *sub == line && !selected.is_some_and(|s| star.contains(&s)));
                assert_eq!(marks_of(&sky, line).is_empty(), closed, "line {line} at width {width} with {selected:?} selected");
            }
            let mut taken = HashSet::new();
            for mark in &sky.marks {
                assert!(mark.x >= MARGIN && mark.y < sky.height, "{mark:?} in a sky of {} rows", sky.height);
                for x in mark.x..mark.x + mark.width() {
                    assert!(taken.insert((x, mark.y)), "two marks on cell ({x}, {}) at width {width} with {selected:?} selected", mark.y);
                }
            }
            match (selected, &sky.selected) {
                (Some(line), Some(rows)) => assert_eq!(marks_of(&sky, line)[0].y, rows.start, "the selected rows start at the selected line"),
                (None, None) => {}
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn a_star_is_its_brand_glyph_and_name_bright_while_it_works_and_dim_with_its_age_while_it_rests() {
    let sky = sky(&lines(), None, 120);
    // A star at work: the brand colour, bold, no state glyph and no age (S1).
    let claude = marks_of(&sky, CLAUDE)[0];
    assert_eq!(text(claude), "  ✻ claude ∗∗");
    assert_eq!(claude.spans[1].style, Style::new().fg(theme::identity("claude").color).add_modifier(Modifier::BOLD));
    // Gentle Shell keeps its rose identity; its provider is read in the detail panel.
    let gentle = marks_of(&sky, GENTLE)[0];
    assert_eq!(text(gentle), "  ❀ gentle-shell ∗∗∗");
    assert_eq!(gentle.spans[1].style.fg, Some(theme::identity("gentle-shell").color));
    // A star that rests: muted, not bold, with how long it has rested.
    let deepseek = marks_of(&sky, DEEPSEEK)[0];
    assert_eq!(text(deepseek), "  ◈ deepseek 50 min");
    assert!(deepseek.spans.iter().all(|s| s.content.trim().is_empty() || s.style == Style::new().fg(theme::MUTED)), "{deepseek:?}");
    // No star says its state with a glyph or with the working colours; only one that needs the user wears its badge
    // (terminal-manager S8: ◆ for a permission wait, ✕ for an error, `sky::badge`).
    for mark in &sky.marks {
        let badge = mark.line.and_then(|at| match &lines()[at] { TreeLine::Session { row, .. } => badge(row), TreeLine::Header { .. } => None });
        for glyph in ["●", "⚙", "○", "✕", "◆"] {
            let worn = badge.as_ref().is_some_and(|badge| badge.content == glyph) && mark.spans.iter().any(|s| s.content == glyph);
            assert!(worn || !text(mark).contains(glyph), "{:?}", text(mark));
        }
        assert!(!colours(mark).contains(&theme::EMERALD) && !colours(mark).contains(&theme::CYAN), "{mark:?}");
    }
}

#[test]
fn only_what_needs_a_look_is_amber_or_ruby() {
    let sky = sky(&lines(), None, 120);
    // A permission wait and an error add one line under their star, in their colour, with their age.
    let [star, wait] = marks_of(&sky, CODEX)[..] else { panic!("codex has its line and its alert") };
    assert_eq!((text(wait).as_str(), wait.y, wait.x), ("  espera permiso · 3 min", star.y + 1, star.x));
    assert_eq!(colours(wait), [theme::AMBER]);
    let [star, failed] = marks_of(&sky, AGY)[..] else { panic!("agy has its line and its alert") };
    assert_eq!((text(failed).as_str(), failed.y, failed.x), ("  error · 4 min", star.y + 1, star.x));
    assert_eq!(colours(failed), [theme::RUBY]);
    // The star itself stays in its brand colour: the alert is the line, not a repainted name.
    assert_eq!(star.spans[1].style.fg, Some(theme::identity("agy").color));
    // Elsewhere the only accents are the satellite of the sub-agent that failed and the badges of the two stars
    // (terminal-manager S8).
    let accents: Vec<(String, Color)> = sky
        .marks
        .iter()
        .flat_map(|m| m.spans.iter())
        .filter(|s| matches!(s.style.fg, Some(c) if c == theme::AMBER || c == theme::RUBY))
        .map(|s| (s.content.to_string(), s.style.fg.unwrap()))
        .collect();
    assert_eq!(accents, [("∗".to_string(), theme::RUBY), ("◆".to_string(), theme::AMBER), ("espera permiso · 3 min".to_string(), theme::AMBER), ("✕".to_string(), theme::RUBY), ("error · 4 min".to_string(), theme::RUBY)]);
    // A star with nothing wrong has one mark only.
    assert_eq!(marks_of(&sky, CLAUDE).len(), 1);
}

#[test]
fn sub_agents_are_satellites_until_their_constellation_is_selected_and_then_they_are_listed_by_role() {
    let lines = lines();
    // Closed: one satellite per sub-agent beside the star, quiet unless it needs a look.
    let closed = sky(&lines, None, 120);
    let claude = marks_of(&closed, CLAUDE)[0];
    let satellites: Vec<Option<Color>> = claude.spans.iter().filter(|s| s.content == SATELLITE).map(|s| s.style.fg).collect();
    assert_eq!(satellites, [Some(theme::MUTED), Some(theme::RUBY)]);
    assert!(marks_of(&closed, 7).is_empty() && marks_of(&closed, 8).is_empty(), "a satellite is part of its star's mark: a click on it picks the star");
    // The star selected: the constellation opens, the satellites leave the star's line and each sub-agent has its own.
    let open = sky(&lines, Some(GENTLE), 120);
    assert_eq!(text(marks_of(&open, GENTLE)[0]), "❯ ❀ gentle-shell ");
    let listed: Vec<String> = (2..5).map(|line| text(marks_of(&open, line)[0])).collect();
    assert_eq!(listed, ["  ∗ scout", "  ∗ review-risk", "  ∗ general-purpose"]);
    // One at work is brighter than one that rests.
    assert_eq!(colours(marks_of(&open, 2)[0]), [theme::NEUTRAL, theme::NEUTRAL]);
    assert_eq!(colours(marks_of(&open, 4)[0]), [theme::MUTED, theme::MUTED]);
    // Each sits under its star, on its own row, further right than the star's glyph.
    let star = marks_of(&open, GENTLE)[0];
    for (n, line) in (2..5).enumerate() {
        let sub = marks_of(&open, line)[0];
        assert_eq!(sub.y, star.y + 1 + n);
        assert!(sub.x > star.x, "{sub:?}");
    }
    // A sub-agent selected keeps its constellation open and wears the cursor and the band.
    let on_sub = sky(&lines, Some(REVIEW), 120);
    assert_eq!(text(marks_of(&on_sub, REVIEW)[0]), "❯ ∗ review-risk ");
    assert_eq!(text(marks_of(&on_sub, GENTLE)[0]), "  ❀ gentle-shell");
    // The other constellations stay closed.
    assert_eq!(text(marks_of(&on_sub, CLAUDE)[0]), "  ✻ claude ∗∗");
    // A failed sub-agent says so in ruby when it is listed; one nobody named is «subagente».
    let mut unnamed = fleet();
    unnamed[5].role = None;
    let tree = tree(&unnamed, &HashSet::new());
    let open = sky(&tree, Some(CLAUDE), 120);
    assert_eq!([text(marks_of(&open, 7)[0]), text(marks_of(&open, 8)[0])], ["  ∗ subagente", "  ∗ general-purpose falló"]);
    assert_eq!(colours(marks_of(&open, 8)[0]), [theme::RUBY, theme::NEUTRAL, theme::RUBY]);
}

#[test]
fn many_sub_agents_are_six_satellites_and_a_count() {
    let mut rows = vec![row("p", 0, "claude", "big", "working", 0)];
    rows.extend((0..9).map(|n| row(&format!("s{n}"), 1, "claude", "big", "working", 0)));
    let lines = tree(&rows, &HashSet::new());
    let sky = sky(&lines, None, 80);
    assert_eq!(text(marks_of(&sky, 1)[0]), "  ✻ claude ∗∗∗∗∗∗+3");
}

#[test]
fn the_selected_line_has_the_cursor_and_the_band_and_its_project_name_is_brighter() {
    let lines = lines();
    let sky_at = |selected: usize| sky(&lines, Some(selected), 120);
    let band = |mark: &Mark| mark.spans.iter().all(|s| s.style.bg == Some(theme::SELECTED_BG));
    // A star: the cyan cursor, the band from the cursor to one cell past the name, nothing reversed.
    let sky = sky_at(CODEX);
    let star = marks_of(&sky, CODEX)[0];
    assert_eq!(text(star), "❯ ⬡ codex ◆ ", "its badge inside the band (terminal-manager S8)");
    assert_eq!(star.spans[0].style, Style::new().fg(theme::CYAN).bg(theme::SELECTED_BG).add_modifier(Modifier::BOLD));
    assert!(band(star) && star.spans.iter().all(|s| !s.style.add_modifier.contains(Modifier::REVERSED)));
    // Its rows include the alert under it, so the scroll keeps both in view.
    assert_eq!(sky.selected, Some(star.y..star.y + 2));
    // Only the selected line is banded.
    assert_eq!(sky.marks.iter().filter(|m| m.spans.iter().any(|s| s.style.bg.is_some())).count(), 1);
    // A resting star selected: its quiet text moves one step up, since muted is not readable on the band.
    let sky = sky_at(DEEPSEEK);
    assert_eq!(colours(marks_of(&sky, DEEPSEEK)[0]), [theme::CYAN, theme::NEUTRAL, theme::NEUTRAL]);
    // The name of the project that holds the selection is in the text colour; the others are quiet. Both are bold.
    let names: Vec<Style> = [5, 10].iter().map(|&header| marks_of(&sky, header)[0].spans[1].style).collect();
    assert_eq!(names, [Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)]);
    // A project name selected.
    let sky = sky_at(5);
    assert_eq!(text(marks_of(&sky, 5)[0]), "❯ hackamine2026 ");
    assert!(band(marks_of(&sky, 5)[0]));
    assert_eq!(sky.selected.as_ref().map(|rows| rows.len()), Some(1));
}

#[test]
fn a_folded_project_is_its_name_and_how_many_sessions_it_hides() {
    let folded: HashSet<String> = [header_id(Some("hackamine2026")), header_id(Some("notes"))].into();
    let lines = tree(&fleet(), &folded);
    let sky = sky(&lines, None, 120);
    let names: Vec<String> = lines.iter().enumerate().filter(|(_, l)| l.is_header()).map(|(at, _)| text(marks_of(&sky, at)[0])).collect();
    // The sub-agents are part of their sessions: two sessions in hackamine2026, not four agents.
    assert_eq!(names, ["  agent-radar", "  hackamine2026 · 2 sesiones", "  voybus", "  notes · 1 sesión"]);
    assert!(!drawn(&sky, 120).join("\n").contains("codex"), "a folded project draws no star");
}

#[test]
fn the_stars_of_a_project_zigzag_and_are_joined_by_a_dot() {
    let rows: Vec<RadarRow> = (0..5).map(|n| row(&format!("s{n}"), 0, "claude", "p", "working", n)).collect();
    let lines = tree(&rows, &HashSet::new());
    let sky = sky(&lines, None, 60);
    assert_eq!(
        drawn(&sky, 60),
        [
            "   p",
            "    ✻ claude",
            "       ·",
            "          ✻ claude",
            "        ·",
            "      ✻ claude",
            "         ·",
            "            ✻ claude",
            "        ·",
            "    ✻ claude",
        ]
    );
    // A dot is only drawn: it carries no line, so a click on it picks nothing.
    let dots: Vec<&Mark> = sky.marks.iter().filter(|m| text(m) == LINK).collect();
    assert!(dots.len() == 4 && dots.iter().all(|m| m.line.is_none() && colours(m) == [theme::MUTED]));
}

#[test]
fn constellations_wrap_below_when_they_do_not_fit_and_keep_the_tree_order() {
    let lines = lines();
    let top_of = |sky: &Sky, header: usize| marks_of(sky, header)[0].y;
    // Too narrow for two side by side: one under the other, in the tree's order, nothing staggered.
    let narrow = sky(&lines, None, 30);
    let tops: Vec<usize> = [0, 5, 10, 13].iter().map(|&h| top_of(&narrow, h)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
    assert!([0, 5, 10, 13].iter().all(|&h| marks_of(&narrow, h)[0].x == MARGIN), "each starts at the left margin");
    // Wide enough for all four: one shelf; every second constellation starts a row lower, so it is not a table.
    let wide = sky(&lines, None, 120);
    assert_eq!([0, 5, 10, 13].map(|h| top_of(&wide, h)), [0, 1, 0, 1]);
    let lefts: Vec<usize> = [0, 5, 10, 13].iter().map(|&h| marks_of(&wide, h)[0].x).collect();
    assert!(lefts.windows(2).all(|pair| pair[0] < pair[1]), "{lefts:?}");
    // Three fit and the fourth wraps; narrower still, two fit and two wrap.
    let three = sky(&lines, None, 93);
    assert_eq!([0, 5, 10].map(|h| top_of(&three, h)), [0, 1, 0]);
    assert!(top_of(&three, 13) > top_of(&three, 10) && marks_of(&three, 13)[0].x == MARGIN, "the fourth project starts a new shelf at the left");
    let middle = sky(&lines, None, 60);
    assert_eq!([0, 5].map(|h| top_of(&middle, h)), [0, 1]);
    assert!(top_of(&middle, 10) > top_of(&middle, 5), "the third project starts a new shelf");
    // An empty tree is an empty sky.
    assert_eq!(sky(&[], None, 80), Sky::default());
}

#[test]
fn a_sky_taller_than_the_panel_scrolls_just_enough_to_show_the_selection() {
    let lines = lines();
    let narrow = |selected: Option<usize>| sky(&lines, selected, 30);
    let total = narrow(None).height;
    assert!(total > 10, "the fleet does not fit ten rows at 30 columns: {total}");
    // It fits: no scroll, whatever is selected.
    assert_eq!(scroll(&narrow(Some(14)), total), 0);
    assert_eq!(scroll(&narrow(Some(14)), total + 5), 0);
    // Nothing selected, or the selection already in view: the top.
    assert_eq!(scroll(&narrow(None), 6), 0);
    assert_eq!(scroll(&narrow(Some(GENTLE)), 6), 0);
    // Further down: the last row of the selection is the last row drawn, and the sky never scrolls past its end.
    for height in 1..total {
        for selected in 0..lines.len() {
            let sky = narrow(Some(selected));
            let rows = sky.selected.clone().unwrap();
            let first = scroll(&sky, height);
            assert!(first + height <= sky.height, "{first} + {height} in {}", sky.height);
            assert!(rows.end <= first + height, "the selection ends in view: {rows:?} from {first}, {height} rows");
            assert!(first == 0 || rows.end == first + height, "no more scroll than needed");
        }
    }
    assert_eq!(scroll(&narrow(Some(14)), 0), 0, "a panel with no row draws nothing");
}

// ---------- terminal-manager S8: the badge of a session that needs the user, and the «unread» dot ----------

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn a_star_that_needs_the_user_wears_its_badge_and_an_unseen_one_the_unread_dot() {
    let waiting = row("w", 0, "codex", "p", "waiting-permission", 3);
    let failed = row("e", 0, "agy", "p", "error", 4);
    let working = row("k", 0, "claude", "p", "working", 0);
    assert_eq!(plain(&star(&waiting, &[], false, false)), "  ⬡ codex ◆");
    assert_eq!(plain(&star(&failed, &[], false, false)), "  ✦ agy ✕");
    assert_eq!(plain(&star(&working, &[], false, false)), "  ✻ claude", "nothing that needs a look: no badge");
    let unseen = RadarRow { unread: true, ..working.clone() };
    assert_eq!(plain(&star(&unseen, &[], false, false)), "  ✻ claude •");
    let both = RadarRow { unread: true, ..waiting.clone() };
    assert_eq!(plain(&star(&both, &[], false, false)), "  ⬡ codex ◆ •", "the badge first, then the dot");
    let resting = RadarRow { unread: true, ..row("r", 0, "deepseek", "p", "idle", 50) };
    assert_eq!(plain(&star(&resting, &[], false, false)), "  ◈ deepseek • 50 min");
    // Their styles: the state's glyph and colour, bold; the dot bright cyan, bold. Selected, they keep the band.
    assert_eq!(badge(&waiting), Some(Span::styled("◆", Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD))));
    assert_eq!(badge(&failed), Some(Span::styled("✕", Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD))));
    assert_eq!(unread(), Span::styled(UNREAD, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)));
    assert!(star(&both, &[], false, true).iter().all(|span| span.style.bg == Some(theme::SELECTED_BG)));
    // A sub-agent is its star's business (tree::needs_user): its satellite takes the colour, it gets no badge.
    assert_eq!(badge(&row("s", 1, "claude", "p", "error", 1)), None);
    assert_eq!(badge(&row("s", 1, "claude", "p", "waiting-permission", 1)), None);
    // In a sky, the badge and the dot sit on the star's own row.
    let fleet = vec![waiting.clone(), RadarRow { unread: true, ..working.clone() }];
    let sky = sky(&tree(&fleet, &HashSet::new()), None, 120);
    let texts: Vec<String> = sky.marks.iter().map(|m| plain(&m.spans)).collect();
    assert!(texts.iter().any(|t| t.ends_with("⬡ codex ◆")) && texts.iter().any(|t| t.ends_with("✻ claude •")), "{texts:?}");
}

#[test]
fn a_named_terminal_wears_its_name_after_the_program_and_before_its_marks() {
    // terminal-manager S8: `r` / `/alias` name a hosted terminal on this computer; its star says the name.
    let named = RadarRow { alias: Some("revisor".into()), ..row("k", 0, "claude", "p", "working", 0) };
    assert_eq!(plain(&star(&named, &[], false, false)), "  ✻ claude «revisor»");
    let waiting = RadarRow { alias: Some("api".into()), unread: true, ..row("w", 0, "codex", "p", "waiting-permission", 3) };
    assert_eq!(plain(&star(&waiting, &[], false, false)), "  ⬡ codex «api» ◆ •", "the name, then the badge and the dot");
    let resting = RadarRow { alias: Some("docs".into()), ..row("r", 0, "deepseek", "p", "idle", 50) };
    assert_eq!(plain(&star(&resting, &[], false, false)), "  ◈ deepseek «docs» 50 min");
    // A terminal nobody named draws as before.
    assert_eq!(plain(&star(&row("k", 0, "claude", "p", "working", 0), &[], false, false)), "  ✻ claude");
}
