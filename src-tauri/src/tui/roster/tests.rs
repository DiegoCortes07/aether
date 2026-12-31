use super::*;
use crate::tui::radar::state_word;
use crate::tui::tree::{header_id, order::Order, tree, tree_grouped};
use std::collections::HashSet;

fn row(id: &str, depth: usize, agent: &str, project: &str, state: &'static str, age_min: u64) -> RadarRow {
    RadarRow { id: id.into(), depth, agent: agent.into(), source: None, cloud_profile: None, project: Some(project.into()), model: None, state, word: state_word(state), age_ms: age_min * 60_000, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None }
}

fn rose(mut row: RadarRow) -> RadarRow {
    row.source = Some("gentle-shell".into());
    row
}

fn role(mut row: RadarRow, role: &str) -> RadarRow {
    row.role = Some(role.into());
    row
}

fn tasked(mut row: RadarRow, task: &str) -> RadarRow {
    row.task = Some(task.into());
    row
}

fn with_model(mut row: RadarRow, model: &str) -> RadarRow {
    row.model = Some(model.into());
    row
}

/// The sample fleet: four projects, six sessions, five sub-agents.
fn fleet() -> Vec<RadarRow> {
    vec![
        rose(with_model(row("g", 0, "claude", "agent-radar", "running-tool", 0), "claude-opus-5-5")),
        role(row("g1", 1, "claude", "agent-radar", "working", 0), "scout"),
        role(row("g2", 1, "claude", "agent-radar", "working", 1), "review-risk"),
        role(row("g3", 1, "claude", "agent-radar", "idle", 2), "general-purpose"),
        with_model(row("c", 0, "claude", "hackamine2026", "running-tool", 2), "claude-sonnet-5-5"),
        role(row("c1", 1, "claude", "hackamine2026", "working", 2), "Explore"),
        role(row("c2", 1, "claude", "hackamine2026", "error", 3), "general-purpose"),
        with_model(row("x", 0, "codex", "hackamine2026", "waiting-permission", 3), "gpt-5.3-codex"),
        row("a", 0, "agy", "voybus", "error", 4),
        with_model(row("d", 0, "deepseek", "voybus", "idle", 50), "deepseek-chat"),
        row("o", 0, "opencode", "notes", "working", 6),
    ]
}

/// The tree lines of the fleet: 0 agent-radar, 1 gentle-shell, 2–4 its sub-agents, 5 hackamine2026, 6 claude, 7–8 its
/// sub-agents, 9 codex, 10 voybus, 11 agy, 12 deepseek, 13 notes, 14 opencode.
fn lines() -> Vec<TreeLine> {
    tree(&fleet(), &HashSet::new())
}

fn rail_lines() -> Vec<TreeLine> {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    lines()
}

fn line_id(lines: &[TreeLine], id: &str) -> usize {
    lines.iter().position(|line| line.id() == id).unwrap_or_else(|| panic!("missing tree line {id:?}"))
}

const GENTLE: usize = 1;
const REVIEW: usize = 3;
const CLAUDE: usize = 6;
const CODEX: usize = 9;
const AGY: usize = 11;
const DEEPSEEK: usize = 12;
const OPENCODE: usize = 14;

fn text(mark: &Mark) -> String {
    mark.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// The list as rows of text, `width` cells each, trailing spaces cut.
fn drawn(list: &Roster, width: usize) -> Vec<String> {
    let mut grid = vec![vec![' '; width]; list.height];
    for mark in &list.marks {
        for (i, ch) in text(mark).chars().enumerate() {
            if mark.x + i < width {
                grid[mark.y][mark.x + i] = ch;
            }
        }
    }
    grid.into_iter().map(|row| row.into_iter().collect::<String>().trim_end().to_owned()).collect()
}

fn mark_of(list: &Roster, line: usize) -> &Mark {
    list.marks.iter().find(|m| m.line == Some(line)).unwrap_or_else(|| panic!("no row carries line {line}"))
}

/// The style of the span of `mark` that holds `needle`.
fn style_of(mark: &Mark, needle: &str) -> Style {
    mark.spans.iter().find(|s| s.content.contains(needle)).unwrap_or_else(|| panic!("{needle:?} in {:?}", text(mark))).style
}

fn sp(cells: usize) -> String {
    " ".repeat(cells)
}

/// The row of tree line `line` as the panel shows it at `width`, trailing spaces cut.
fn row_at(lines: &[TreeLine], width: usize, line: usize) -> String {
    let list = roster(lines, None, width);
    drawn(&list, width)[mark_of(&list, line).y].clone()
}

/// The cell where `needle` starts in the row of tree line `line`.
fn column(list: &Roster, line: usize, needle: &str) -> usize {
    let row = text(mark_of(list, line));
    let byte = row.find(needle).unwrap_or_else(|| panic!("{needle:?} in {row:?}"));
    row[..byte].chars().count()
}

#[test]
fn the_fleet_is_one_aligned_row_per_session_under_its_project() {
    // S1 «Lista alineada»: the state glyph, the agent, its model, what it does and since when, in shared columns; the
    // sub-agents as a count. 58 cells: the inside of the radar beside the chat in a 190-column terminal. The widest
    // model gives up its end so that every other column is whole.
    let list = roster(&lines(), None, 58);
    assert_eq!(
        drawn(&list, 58),
        [
            "   agent-radar".to_owned(),
            format!("   ⚙ ❀ gentle-shell +3  claude-opus…{}ejecutando  <1m", sp(6)),
            String::new(),
            "   hackamine2026".to_owned(),
            format!("   ⚙ ✻ claude +2{}sonnet-5-5{}ejecutando   2m", sp(8), sp(8)),
            format!("   ◆ ⬡ codex{}gpt-5.3-cod…  espera permiso   3m", sp(12)),
            String::new(),
            "   voybus".to_owned(),
            format!("   ✕ ✦ agy{}con error   4m", sp(33)),
            format!("   ○ ◈ deepseek{}chat{}en reposo  50m", sp(9), sp(15)),
            String::new(),
            "   notes".to_owned(),
            format!("   ● ϟ opencode{}trabajando   6m", sp(27)),
        ]
    );
    assert_eq!(list.selected, None);
    assert_eq!(list.height, 13);
    // Every row ends at the same cell, one before the panel's edge: the ages read as one column.
    let rows = drawn(&list, 58);
    let ends: HashSet<usize> = [GENTLE, CLAUDE, CODEX, AGY, DEEPSEEK, OPENCODE].iter().map(|line| rows[mark_of(&list, *line).y].chars().count()).collect();
    assert_eq!(ends, HashSet::from([57]));
}

#[test]
fn the_selected_session_lists_its_sub_agents_by_role_with_what_each_one_does() {
    let list = roster(&lines(), Some(CLAUDE), 58);
    let rows = drawn(&list, 58);
    assert_eq!(
        rows[3..8],
        [
            "   hackamine2026".to_owned(),
            format!(" ❯ ⚙ ✻ claude{}sonnet-5-5{}ejecutando   2m", sp(11), sp(8)),
            format!("     ├ Explore{}trabajando", sp(28)),
            format!("     └ general-purpose{}con error", sp(21)),
            format!("   ◆ ⬡ codex{}gpt-5.3-cod…  espera permiso   3m", sp(12)),
        ]
    );
    // The count gave way to the list; the other session keeps its own.
    assert!(!rows[4].contains("+2") && rows[1].contains("+3"), "{rows:?}");
    assert_eq!(list.selected, Some(4..5));
    // A selected sub-agent keeps its session open, and is the selected row.
    let list = roster(&lines(), Some(CLAUDE + 2), 58);
    assert_eq!(list.selected, Some(6..7));
    assert!(text(mark_of(&list, CLAUDE + 2)).starts_with("❯   └ general-purpose"));
    assert!(text(mark_of(&list, CLAUDE + 1)).starts_with("    ├ Explore"));
    // Its role is what it was launched as; one nobody named is a «subagente».
    let mut fleet = fleet();
    fleet[1].role = None;
    let list = roster(&tree(&fleet, &HashSet::new()), Some(GENTLE), 58);
    assert!(text(mark_of(&list, GENTLE + 1)).contains("├ subagente"));
    assert!(text(mark_of(&list, REVIEW)).contains("├ review-risk") && text(mark_of(&list, REVIEW + 1)).contains("└ general-purpose"));
}

#[test]
fn every_line_in_view_has_one_row_and_no_two_rows_share_a_cell_at_any_width() {
    let lines = lines();
    let family = |at: usize| [GENTLE..=GENTLE + 3, CLAUDE..=CLAUDE + 2].into_iter().find(|family| family.contains(&at));
    for width in 0..=260 {
        for selected in std::iter::once(None).chain((0..lines.len()).map(Some)) {
            let list = roster(&lines, selected, width);
            // A header and a root session always have a row; a sub-agent only while its session is open.
            for (at, line) in lines.iter().enumerate() {
                let rows = list.marks.iter().filter(|m| m.line == Some(at)).count();
                let listed = match line {
                    TreeLine::Session { row, .. } if row.depth > 0 => selected.is_some_and(|s| family(at).is_some_and(|family| family.contains(&s))),
                    _ => true,
                };
                assert_eq!(rows, usize::from(listed), "line {at} at width {width}, selected {selected:?}");
            }
            if let Some(selected) = selected {
                let mark = mark_of(&list, selected);
                assert_eq!(list.selected, Some(mark.y..mark.y + 1), "width {width}");
            }
            for (i, a) in list.marks.iter().enumerate() {
                assert!(a.y < list.height);
                for b in &list.marks[i + 1..] {
                    let apart = a.y != b.y || a.x + a.width() <= b.x || b.x + b.width() <= a.x;
                    assert!(apart, "{:?} and {:?} overlap at width {width}", text(a), text(b));
                }
                // From the narrowest panel a row fits whole in, nothing runs past the edge.
                if width >= 24 {
                    assert!(a.x + a.width() <= width, "{:?} runs past the edge at width {width}", text(a));
                }
            }
        }
    }
    assert_eq!(roster(&[], None, 80), Roster::default());
}

#[test]
fn a_session_at_work_is_bright_in_its_brand_colour_and_one_that_rests_is_quiet() {
    let list = roster(&lines(), None, 58);
    let brand = |agent: &str| Style::new().fg(theme::identity(agent).color);
    let opencode = mark_of(&list, OPENCODE);
    assert_eq!(style_of(opencode, "ϟ"), brand("opencode").add_modifier(Modifier::BOLD));
    assert_eq!(style_of(opencode, " opencode"), brand("opencode").add_modifier(Modifier::BOLD));
    assert_eq!(style_of(opencode, "●"), Style::new().fg(theme::EMERALD));
    assert_eq!(style_of(opencode, "trabajando"), Style::new().fg(theme::EMERALD));
    assert_eq!(style_of(opencode, "6m"), Style::new().fg(theme::MUTED));
    // A Gentle Shell session wears the rose, whatever provider answers behind it; its model says which one.
    let gentle = mark_of(&list, GENTLE);
    assert_eq!(style_of(gentle, " gentle-shell"), brand("gentle-shell").add_modifier(Modifier::BOLD));
    assert_eq!(style_of(gentle, "⚙"), Style::new().fg(theme::CYAN));
    assert_eq!(style_of(gentle, "ejecutando"), Style::new().fg(theme::CYAN));
    assert_eq!(style_of(gentle, "claude-opus"), Style::new().fg(theme::MUTED));
    // Resting: the brand glyph stays, everything else is quiet.
    let deepseek = mark_of(&list, DEEPSEEK);
    assert_eq!(style_of(deepseek, "◈"), brand("deepseek"));
    for quiet in ["○", " deepseek", "chat", "en reposo", "50m"] {
        assert_eq!(style_of(deepseek, quiet), Style::new().fg(theme::MUTED), "{quiet}");
    }
}

#[test]
fn only_what_needs_a_look_is_amber_or_ruby() {
    let list = roster(&lines(), None, 58);
    let codex = mark_of(&list, CODEX);
    assert_eq!(style_of(codex, "◆"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD));
    assert_eq!(style_of(codex, "espera permiso"), Style::new().fg(theme::AMBER));
    let agy = mark_of(&list, AGY);
    assert_eq!(style_of(agy, "✕"), Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD));
    assert_eq!(style_of(agy, "con error"), Style::new().fg(theme::RUBY));
    // A session whose sub-agent failed says so on its count; one whose sub-agents are well keeps it quiet.
    assert_eq!(style_of(mark_of(&list, CLAUDE), "+2"), Style::new().fg(theme::RUBY));
    assert_eq!(style_of(mark_of(&list, GENTLE), "+3"), Style::new().fg(theme::MUTED));
    // A permission wait comes first: it is what stops the work.
    let mut fleet = fleet();
    fleet[5].state = "waiting-permission";
    let waiting = roster(&tree(&fleet, &HashSet::new()), None, 58);
    assert_eq!(style_of(mark_of(&waiting, CLAUDE), "+2"), Style::new().fg(theme::AMBER));
    // Listed, the failed one wears ruby on its branch and on its word; nothing else on the radar is amber or ruby.
    let open = roster(&lines(), Some(CLAUDE), 58);
    let failed = mark_of(&open, CLAUDE + 2);
    assert_eq!(style_of(failed, "└"), Style::new().fg(theme::RUBY));
    assert_eq!(style_of(failed, "con error"), Style::new().fg(theme::RUBY));
    assert_eq!(style_of(mark_of(&open, CLAUDE + 1), "├"), Style::new().fg(theme::MUTED));
    let loud = |mark: &Mark| mark.spans.iter().any(|s| matches!(s.style.fg, Some(c) if c == theme::AMBER || c == theme::RUBY));
    let calm: Vec<String> = list.marks.iter().filter(|m| ![CLAUDE, CODEX, AGY].iter().any(|l| m.line == Some(*l))).filter(|m| loud(m)).map(text).collect();
    assert!(calm.is_empty(), "{calm:?}");
}

#[test]
fn the_selected_row_has_the_cursor_and_the_band_across_it_and_its_project_name_is_brighter() {
    let list = roster(&lines(), Some(DEEPSEEK), 58);
    let selected = mark_of(&list, DEEPSEEK);
    assert!(text(selected).starts_with("❯ ○ ◈ deepseek"));
    assert_eq!(selected.spans[0].style.fg, Some(theme::CYAN));
    assert!(selected.spans.iter().all(|s| s.style.bg == Some(theme::SELECTED_BG)), "the band covers the whole row");
    assert_eq!(selected.width(), 57, "from the cursor to the cell after the age");
    // Quiet text is one step lighter on the band, so it stays readable.
    assert_eq!(style_of(selected, "en reposo").fg, Some(theme::NEUTRAL));
    assert_eq!(style_of(selected, " deepseek").fg, Some(theme::NEUTRAL));
    // No other row has a band or a cursor.
    for mark in list.marks.iter().filter(|m| m.line != Some(DEEPSEEK)) {
        assert!(mark.spans.iter().all(|s| s.style.bg.is_none()) && !text(mark).contains('❯'), "{:?}", text(mark));
    }
    // The project the selection is in has its name in the text colour; the others rest.
    let name = |line: usize| mark_of(&list, line).spans[1].style;
    assert_eq!(name(10), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD));
    assert_eq!(name(0), Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD));
    // A selected project header has the cursor and the band on its own text.
    let list = roster(&lines(), Some(10), 58);
    let header = mark_of(&list, 10);
    assert_eq!(text(header), "❯ voybus");
    assert!(header.spans.iter().all(|s| s.style.bg == Some(theme::SELECTED_BG)));
    assert_eq!(list.selected, Some(header.y..header.y + 1));
}

#[test]
fn a_folded_project_is_its_name_and_how_many_sessions_it_hides() {
    let folded: HashSet<String> = [header_id(Some("hackamine2026")), header_id(Some("notes"))].into();
    let lines = tree(&fleet(), &folded);
    let list = roster(&lines, None, 58);
    let rows = drawn(&list, 58);
    assert!(rows.contains(&"   hackamine2026 · 2 sesiones".to_owned()), "{rows:?}");
    assert!(rows.contains(&"   notes · 1 sesión".to_owned()), "{rows:?}");
    assert!(!rows.iter().any(|row| row.contains("codex") || row.contains("opencode")), "{rows:?}");
    assert_eq!(list.height, 10, "four headings, three sessions and a row between two projects: {rows:?}");
}

#[test]
fn an_unseen_session_wears_the_dot_and_a_named_terminal_its_name_before_the_count() {
    let mut fleet = fleet();
    fleet[4].unread = true;
    fleet[4].alias = Some("revisor".into());
    fleet[7].unread = true;
    let list = roster(&tree(&fleet, &HashSet::new()), None, 80);
    let claude = mark_of(&list, CLAUDE);
    assert!(text(claude).starts_with("  ⚙ ✻ claude «revisor» • +2 "), "{:?}", text(claude));
    assert_eq!(style_of(claude, UNREAD), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD));
    assert!(text(mark_of(&list, CODEX)).starts_with("  ◆ ⬡ codex • "));
    // The model column starts after the widest name cell, marks included, on every row.
    assert_eq!(column(&list, CLAUDE, "sonnet-5-5"), column(&list, CODEX, "gpt-5.3-codex"));
    assert_eq!(column(&list, CLAUDE, "sonnet-5-5"), column(&list, GENTLE, "claude-opus-5-5"));
    assert_eq!(column(&list, CLAUDE, "sonnet-5-5"), 4 + "✻ claude «revisor» • +2".chars().count() + 2);
}

#[test]
fn a_narrow_panel_gives_up_the_model_then_part_of_the_name_then_the_state_word_and_the_age() {
    let lines = lines();
    // Room for everything: nothing is cut.
    assert_eq!(row_at(&lines, 62, GENTLE), format!("   ⚙ ❀ gentle-shell +3  claude-opus-5-5{}ejecutando  <1m", sp(6)));
    // Less: the model is cut, down to eight cells…
    assert_eq!(row_at(&lines, 54, GENTLE), format!("   ⚙ ❀ gentle-shell +3  claude-…{}ejecutando  <1m", sp(6)));
    // …and then the whole column goes.
    assert_eq!(row_at(&lines, 53, GENTLE), format!("   ⚙ ❀ gentle-shell +3{}ejecutando  <1m", sp(15)));
    assert_eq!(row_at(&lines, 44, GENTLE), format!("   ⚙ ❀ gentle-shell +3{}ejecutando  <1m", sp(6)));
    // Then the name is cut, its marks whole…
    assert_eq!(row_at(&lines, 40, GENTLE), format!("   ⚙ ❀ gentle-… +3{}ejecutando  <1m", sp(6)));
    assert_eq!(row_at(&lines, 40, CODEX), format!("   ◆ ⬡ codex{}espera permiso   3m", sp(8)));
    // …then the state is its glyph alone, and at last the age goes too.
    assert_eq!(row_at(&lines, 30, GENTLE), format!("   ⚙ ❀ gentle-shell +3{}<1m", sp(4)));
    assert_eq!(row_at(&lines, 30, CODEX), format!("   ◆ ⬡ codex{}3m", sp(15)));
    assert_eq!(row_at(&lines, 18, GENTLE), "   ⚙ ❀ gentle… +3");
    assert_eq!(row_at(&lines, 18, CODEX), "   ◆ ⬡ codex");
}

#[test]
fn a_wide_panel_keeps_a_row_together_and_puts_the_projects_side_by_side() {
    let lines = lines();
    // Up to two lists' worth of cells, one list: its rows stop at 60 cells and the rest of the panel is empty.
    let one = roster(&lines, None, 100);
    assert!(one.marks.iter().all(|m| m.x == 1 && m.width() <= 60), "one list at the left");
    assert_eq!(mark_of(&one, GENTLE).width(), 60);
    assert_eq!(one.height, 13);
    // 130 cells: two lists, 62 cells apart, the projects in the tree's order, top to bottom and then left to right.
    let two = roster(&lines, None, 130);
    let at = |line: usize| (mark_of(&two, line).x, mark_of(&two, line).y);
    assert_eq!([at(0), at(5), at(10), at(13)], [(1, 0), (1, 3), (67, 0), (67, 4)]);
    assert_eq!(two.height, 6, "half as tall");
    assert_eq!(mark_of(&two, GENTLE).width(), 60);
    // The columns are the same in both lists, so the eye finds the state at the same place in each.
    assert_eq!(column(&two, GENTLE, "ejecutando"), column(&two, OPENCODE, "trabajando"));
    // The selection is found wherever its project went.
    let selected = roster(&lines, Some(AGY), 130);
    assert_eq!(selected.selected, Some(1..2));
    // One project never splits: a single one stays one list however wide the panel is.
    let alone = roster(&lines[..5], None, 200);
    assert!(alone.marks.iter().all(|m| m.x == 1));
}

#[test]
fn a_list_taller_than_the_panel_scrolls_just_enough_to_show_the_selection() {
    let lines = lines();
    let top = roster(&lines, Some(GENTLE), 58);
    assert_eq!(top.height, 16, "the selected session lists its three sub-agents");
    assert_eq!(scroll(&top, 6), 0, "the selection is in the first rows");
    assert_eq!(scroll(&top, 4), 1, "the expanded family fits when the parent scrolls to the top");
    assert_eq!(scroll(&top, 2), 1, "a family taller than the panel must never scroll its selected parent out");
    let low = roster(&lines, Some(OPENCODE), 58);
    assert_eq!(low.selected, Some(12..13));
    assert_eq!(scroll(&low, 6), 7, "the last row of the selection is the last row of the panel");
    assert_eq!(scroll(&low, 13), 0, "everything fits");
    assert_eq!(scroll(&low, 0), 0);
    // Nothing selected: the top.
    assert_eq!(scroll(&roster(&lines, None, 58), 4), 0);
}

#[test]
fn the_state_is_a_word_or_two_and_the_age_fits_a_narrow_column() {
    let words: Vec<&str> = ["working", "running-tool", "waiting-permission", "idle", "error", "ended", "host-alive", "host-exited", "host-stale", "other"].into_iter().map(word).collect();
    assert_eq!(words, ["trabajando", "ejecutando", "espera permiso", "en reposo", "con error", "terminada", "abierta", "cerrada", "sin host", "desconocido"]);
    const MINUTE: u64 = 60_000;
    let ages: Vec<String> = [0, 59_999, MINUTE, 59 * MINUTE, 60 * MINUTE, 125 * MINUTE, 1_439 * MINUTE, 1_440 * MINUTE, 3 * 1_440 * MINUTE].into_iter().map(age).collect();
    assert_eq!(ages, ["<1m", "<1m", "1m", "59m", "1h00", "2h05", "23h59", "1d", "3d"]);
}

#[test]
fn the_model_does_not_repeat_the_agents_name_except_for_gentle_shell() {
    let shown = |row: RadarRow| model(&row);
    assert_eq!(shown(with_model(row("a", 0, "claude", "p", "idle", 0), "claude-opus-5-5")), "opus-5-5");
    assert_eq!(shown(with_model(row("a", 0, "codex", "p", "idle", 0), "gpt-5.3-codex")), "gpt-5.3-codex");
    assert_eq!(shown(with_model(row("a", 0, "claude", "p", "idle", 0), "claude-")), "claude-", "nothing is left to say otherwise");
    assert_eq!(shown(rose(with_model(row("a", 0, "claude", "p", "idle", 0), "claude-opus-5-5"))), "claude-opus-5-5");
    assert_eq!(shown(row("a", 0, "claude", "p", "idle", 0)), "");
    // Mirrored text never brings a control character or a second line to the radar.
    let dirty = format!("gemini{}3.8{}[31m", char::from(10), char::from(27));
    assert_eq!(shown(with_model(row("a", 0, "agy", "p", "idle", 0), &dirty)), "gemini 3.8 [31m");
}

#[test]
fn a_root_session_that_just_finished_wears_a_gold_check_before_the_unread_dot() {
    let mut fleet = fleet();
    fleet[4].done = true;
    fleet[4].unread = true;
    let lines = tree(&fleet, &HashSet::new());
    let done_line = lines.iter().position(|line| line.id() == "c").unwrap();
    let list = roster(&lines, None, 80);
    let claude = mark_of(&list, done_line);
    assert!(text(claude).starts_with("  ⚙ ✻ claude ✔ • +2 "), "{:?}", text(claude));
    assert_eq!(style_of(claude, DONE), Style::new().fg(theme::GOLD).add_modifier(Modifier::BOLD));
    assert!(!text(mark_of(&list, CODEX)).contains(DONE), "only the one that finished");
}

/// bandeja-riel-orbita S9: «filas con marca de estado, icono de marca, nombre y puntos de subagentes (rubí si falló)»,
/// the cursor in the agent's colour; no model, no state word and no age. The same tree lines as the radar's list.
#[test]
fn the_rail_is_one_list_of_marks_icons_names_and_a_dot_per_sub_agent_with_the_cursor_in_the_agents_colour() {
    let tree = rail_lines();
    let codex_line = line_id(&tree, "x");
    let list = rail(&tree, Some(codex_line), 24);
    let rows = drawn(&list, 24);
    assert_eq!(list.height, 4 + 6 * 2 + 3, "four headings, two rows per session with no observed title, and a row between projects: {rows:#?}");
    assert!(list.marks.iter().all(|mark| mark.x == 0 && mark.width() <= 24), "{rows:#?}");
    for observed in ["espera permiso", "gpt-5.3", "3m", "50m"] {
        assert!(rows.iter().any(|row| row.contains(observed)), "observed card data {observed}: {rows:#?}");
    }
    let roomy = drawn(&rail(&tree, Some(codex_line), 44), 44);
    assert!(roomy.iter().any(|row| row.contains("claude-opus-5-5")), "{roomy:#?}");
    // Closed, a session says its sub-agents as dots at the right; the failed one is ruby.
    let claude_line = line_id(&tree, "c");
    let claude = mark_of(&list, claude_line);
    assert!(text(claude).trim_end().ends_with("••"), "{:?}", text(claude));
    let dots: Vec<Style> = claude.spans.iter().filter(|s| s.content == "•").map(|s| s.style).collect();
    assert_eq!(dots.iter().map(|s| s.fg).collect::<Vec<_>>(), [Some(theme::CYAN), Some(theme::RUBY)]);
    assert!(text(mark_of(&list, line_id(&tree, "g"))).trim_end().ends_with("•••"));
    // The selected row: the cursor in codex's colour, and the pane of light across its 24 cells.
    let codex = mark_of(&list, codex_line);
    assert!(text(codex).starts_with(CURSOR), "{:?}", text(codex));
    assert_eq!(style_of(codex, CURSOR.trim_end()).fg, Some(theme::identity_of("codex", None).color));
    assert_eq!(codex.width(), 24, "the pane is as wide as the rail");
    assert!(codex.spans.iter().all(|s| s.style.bg.is_some()), "{:?}", text(codex));
    // Its card is two rows: nobody observed a title for it, so it has no row for one.
    assert_eq!(list.selected, Some(mark_of(&list, codex_line).y..mark_of(&list, codex_line).y + 2));
    assert!(mark_of(&list, line_id(&tree, "a")).spans.iter().any(|s| s.content == "×" && s.style.fg == Some(theme::RUBY)));
}

/// Standing on a sub-agent, or on its session, lists the sub-agents under it as on the radar (each one its own line, so
/// the keys and a click reach it) and the session's dots go away; every line in view is carried by one row.
#[test]
fn standing_on_a_session_of_the_rail_lists_its_sub_agents_instead_of_its_dots() {
    let tree = rail_lines();
    let gentle_line = line_id(&tree, "g");
    let review_line = line_id(&tree, "g2");
    let list = rail(&tree, Some(review_line), 24);
    assert!(!text(mark_of(&list, gentle_line)).contains('•'), "{:?}", text(mark_of(&list, gentle_line)));
    for id in ["g1", "g2", "g3"] {
        let line = line_id(&tree, id);
        assert_eq!(list.marks.iter().filter(|m| m.line == Some(line)).count(), 1);
    }
    assert!(text(mark_of(&list, review_line)).contains("├ review-risk"));
    assert_eq!(list.selected, Some(mark_of(&list, review_line).y..mark_of(&list, review_line).y + 1));
    assert_eq!(list.height, 4 + 6 * 2 + 3 + 3, "expanded cards preserve every selected child row: {}", list.height);
}

/// bandeja-riel-orbita S12: one moon per root session of the rail, in its order, with what its agent does, its brand's
/// colour, and the one the cursor stands on (or on one of its sub-agents) selected.
#[test]
fn the_orbit_has_one_moon_per_root_session_with_what_its_agent_does_and_its_brands_colour() {
    use crate::tui::universe::orbit::Doing::{Failed, Idle, Waiting, Working};
    let tree = rail_lines();
    let selected_line = line_id(&tree, "g2");
    let orbit = moons(&tree, Some(selected_line), &Travel::default());
    assert_eq!(orbit.iter().map(|m| m.doing).collect::<Vec<_>>(), [Working, Working, Waiting, Failed, Idle, Working]);
    let gentle = orbit_families(&tree).position(|(row, _)| row.id == "g").unwrap();
    assert_eq!(orbit.iter().enumerate().filter_map(|(i, m)| m.selected.then_some(i)).collect::<Vec<_>>(), [gentle]);
    assert_eq!(orbit[2].colour, theme::identity_of("codex", None).color);
    assert_eq!(orbit[gentle].colour, theme::identity_of("claude", Some("gentle-shell")).color);
    assert!(moons(&tree, None, &Travel::default()).iter().all(|m| !m.selected));
    // The board notes only ids: working state cannot change the stable position.
    let ids: Vec<_> = orbit_families(&tree).map(|(row, _)| row.id.as_str()).collect();
    let mut travel = Travel::default();
    travel.note(ids.iter().copied());
    let noted = moons(&tree, None, &travel);
    assert_eq!(noted.iter().map(|m| m.leg).collect::<Vec<_>>(), ids.iter().map(|&id| travel.leg(id)).collect::<Vec<_>>());
    assert_eq!(noted[0].leg.place(), Travel::default().leg(ids[0]).place());
}

#[test]
fn the_orbit_keeps_the_first_session_of_a_project_even_when_its_parent_is_absent() {
    let session = |id: &str, depth, state| TreeLine::Session {
        row: row(id, depth, "codex", "aether", state, 0),
        last: depth > 0,
    };
    let lines = [
        session("root", 0, "running-tool"),
        session("child", 1, "working"),
        TreeLine::Header { id: header_id(Some("aether")), name: "aether".into(), collapsed: false, active: 2, resting: 1, sessions: 1 },
        session("orphan", 1, "idle"),
        session("nested", 2, "working"),
        session("next", 0, "working"),
    ];

    assert_eq!(orbit_families(&lines).map(|(row, _)| row.id.as_str()).collect::<Vec<_>>(), ["root", "orphan", "next"]);
    let selected = |at| moons(&lines, Some(at), &Travel::default()).into_iter().map(|moon| moon.selected).collect::<Vec<_>>();
    assert_eq!(selected(2), [false, false, false]);
    assert_eq!(selected(4), [false, true, false]);
}

#[test]
fn the_orbit_and_travel_exclude_finished_families_in_the_same_order() {
    let active = row("active", 0, "claude", "aether", "working", 0);
    let mut finished = row("finished", 0, "codex", "aether", "idle", 1);
    finished.done = true;
    let tree = tree(&[active, finished], &HashSet::new());
    let moons = moons(&tree, None, &Travel::default());
    let ids: Vec<_> = orbit_families(&tree).map(|(row, _)| row.id.as_str()).collect();
    assert_eq!(ids, ["active"]);
    assert_eq!(moons.len(), ids.len());
}

/// `row` with the nickname and the open tool the board gives a root session (panel-agentes-apodos T2).
fn nicked(mut row: RadarRow, nick: Option<&str>, tool: Option<&str>) -> RadarRow {
    row.nick = nick.map(Into::into);
    row.tool = tool.map(Into::into);
    row
}

/// The rows of the rail for `fleet` at 24 cells, project heading first, trailing spaces cut.
fn rail_rows(fleet: &[RadarRow], selected: Option<usize>) -> Vec<String> {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let list = rail(&tree(fleet, &HashSet::new()), selected, 24);
    assert!(list.marks.iter().all(|mark| mark.width() <= 24), "{:#?}", drawn(&list, 24));
    drawn(&list, 24)
}

#[test]
fn a_rail_agent_card_shows_its_observed_title_and_state_and_every_row_of_it_selects_the_session() {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let agent = tasked(row("task", 0, "claude", "aether", "waiting-permission", 2), "Migrar tests de autenticación");
    let lines = tree(&[agent], &HashSet::new());
    let list = rail(&lines, Some(1), 24);
    let rows = drawn(&list, 24);
    assert!(rows.iter().any(|line| line.contains("Migrar tests")), "{rows:#?}");
    assert!(rows.iter().any(|line| line.contains("espera")), "state is words as well as a glyph: {rows:#?}");
    assert_eq!(list.marks.iter().filter(|mark| mark.line == Some(1)).count(), 3, "every card row selects the same stable session id");
    assert_eq!(list.selected, Some(1..4), "the selection range covers the whole card");
    // A session whose title was not observed has no row for it: its card is the two rows that say something.
    let untitled = tree(&[row("task", 0, "claude", "aether", "waiting-permission", 2)], &HashSet::new());
    let list = rail(&untitled, Some(1), 24);
    let rows = drawn(&list, 24);
    assert!(rows.iter().all(|line| !line.contains("no observada")), "{rows:#?}");
    assert_eq!(list.marks.iter().filter(|mark| mark.line == Some(1)).count(), 2, "{rows:#?}");
    assert_eq!(list.selected, Some(1..3), "the selection range covers the whole card");
}

#[test]
fn a_rail_card_keeps_identity_task_and_status_separate_when_an_agent_has_an_alias() {
    let mut agent = tasked(row("task", 0, "claude", "aether", "waiting-permission", 2), "Revisar confirmaciones de permisos");
    agent.alias = Some("rev".into());
    let rows = rail_rows(&[agent], None);
    assert!(rows[1].contains("claude «rev»"), "identity stays distinct: {rows:#?}");
    assert!(!rows[1].contains("Revisar"), "the task is not duplicated on the identity row: {rows:#?}");
    assert!(rows[2].contains("Revisar confirma"), "task is readable on the narrow rail: {rows:#?}");
    assert!(rows[3].contains("espera"), "status remains separate: {rows:#?}");
}

#[test]
fn the_brief_card_keeps_an_aliased_identity_task_and_status_on_their_existing_rows() {
    let mut agent = tasked(row("task", 0, "claude", "aether", "working", 2), "Revisar confirmaciones de permisos");
    agent.alias = Some("rev".into());
    let lines = tree(&[agent], &HashSet::new());
    let list = brief(&lines, None, &[], 44, true);
    let rows = drawn(&list, 44);
    assert!(rows[1].contains("rev") && rows[1].contains("Revisar confirmaciones"), "alias and task share the first row next to the program icon: {rows:#?}");
    assert!(rows[2].contains("trabajando"), "status remains on the second row: {rows:#?}");
}

#[test]
fn a_selected_resting_session_keeps_its_known_assignment() {
    crate::tui::interface::set(crate::tui::interface::Interface::Horizon);
    let mut agent = tasked(row("task", 0, "claude", "aether", "idle", 2), "Revisar confirmaciones");
    agent.alias = Some("rev".into());
    let lines = tree(&[agent], &HashSet::new());
    let list = brief(&lines, Some(1), &[], 44, true);
    let rows = drawn(&list, 44);
    // A resting session keeps its card (b3ea38df): what it was asked on the first row, that it rests and since when under it.
    let at = rows.iter().position(|line| line.contains("rev · Revisar confirmaciones")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert!(rows[at + 1].contains("en reposo") && rows[at + 1].contains("2m"), "{rows:#?}");
    assert!(list.marks.iter().all(|mark| mark.x + mark.width() <= 44));
}

#[test]
fn the_classic_roster_shows_task_beside_identity_without_replacing_status() {
    let agent = tasked(row("task", 0, "claude", "aether", "working", 2), "Revisar confirmaciones de permisos");
    let lines = tree(&[agent], &HashSet::new());
    let width = natural_width(&lines);
    let rows = drawn(&roster(&lines, None, width), width);
    assert!(rows[1].contains("claude") && rows[1].contains("Revisar conf"), "{rows:#?}");
    assert!(rows[1].contains("trabajando"), "task must not replace status: {rows:#?}");
}

#[test]
fn alerts_keep_their_place_and_their_subagents() {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let rows = vec![
        row("quiet", 0, "claude", "aether", "working", 0),
        role(row("quiet-kid", 1, "claude", "aether", "working", 0), "scout"),
        row("attention", 0, "codex", "aether", "waiting-answer", 2),
        role(row("attention-kid", 1, "codex", "aether", "working", 2), "reviewer"),
    ];
    let lines = tree(&rows, &HashSet::new());
    let ids: Vec<&str> = lines.iter().filter_map(|line| match line { TreeLine::Session { row, .. } => Some(row.id.as_str()), _ => None }).collect();
    assert_eq!(ids, ["quiet", "quiet-kid", "attention", "attention-kid"], "the tree order is the keyboard and visual order");
    let visible = rail(&lines, None, 24);
    assert!(mark_of(&visible, 1).y < mark_of(&visible, 3).y);
    assert_eq!(style_of(mark_of(&visible, 3), "◆").fg, Some(theme::AMBER));
    let expanded = rail(&lines, Some(3), 24);
    let parent_rows: Vec<usize> = expanded.marks.iter().filter(|mark| mark.line == Some(3)).map(|mark| mark.y).collect();
    let child = mark_of(&expanded, 4).y;
    assert_eq!(Some(child), parent_rows.last().map(|row| row + 1), "the opened sub-agent stays under every row of its parent card");
}

#[test]
fn finishing_or_resting_updates_the_rail_in_place_even_when_the_feed_reorders() {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let mut rows = [
        row("finished", 0, "claude", "aether", "working", 0),
        row("recent", 0, "codex", "aether", "working", 0),
        row("active", 0, "agy", "aether", "working", 0),
        row("other", 0, "claude", "atlas", "working", 0),
    ];
    let mut order = Order::default();
    order.observe(&rows, &[]);
    let before = tree_grouped(&rows, &HashSet::new(), &[], &order);
    let original = rail(&before, Some(1), 24);
    assert_eq!(style_of(mark_of(&original, 1), "●").fg, Some(theme::CYAN));

    rows[0] = row("finished", 0, "claude", "aether", "idle", 1);
    rows[0].done = true;
    rows[1] = row("recent", 0, "codex", "aether", "interrupted", 2);
    rows[3] = row("other", 0, "claude", "atlas", "waiting-permission", 1);
    rows.reverse();
    order.observe(&rows, &[]);
    let project = header_id(Some("aether"));
    let atlas = header_id(Some("atlas"));
    let lines = tree_grouped(&rows, &HashSet::new(), &[], &order);
    assert_eq!(lines.iter().map(TreeLine::id).collect::<Vec<_>>(), [project.as_str(), "finished", "recent", "active", atlas.as_str(), "other"]);
    let cards = rail(&lines, Some(1), 24);
    assert_eq!(cards.selected, original.selected);
    let icon = theme::identity("claude").icon;
    assert_eq!(style_of(mark_of(&cards, 1), icon), style_of(mark_of(&original, 1), icon));
    for (id, glyph, colour) in [("active", "●", theme::CYAN), ("finished", "✓", theme::EMERALD), ("recent", "○", theme::MUTED)] {
        let mark = mark_of(&cards, line_id(&lines, id));
        assert_eq!(mark.y, mark_of(&original, line_id(&before, id)).y);
        assert!(mark.spans.iter().any(|span| span.content == glyph && span.style.fg == Some(colour)), "{id}: {}", text(mark));
    }
    let folded = tree_grouped(&rows, &HashSet::from([project.clone()]), &[], &order);
    assert_eq!(folded.iter().map(TreeLine::id).collect::<Vec<_>>(), [project.as_str(), atlas.as_str(), "other"]);
}

#[test]
fn a_completion_mark_alone_redraws_an_already_idle_card() {
    use crate::tui::{interface, Content};
    interface::set(interface::Interface::Rail);
    let frame = |done| {
        let mut agent = row("agent", 0, "claude", "aether", "idle", 1);
        agent.done = done;
        let tree = tree(&[agent], &HashSet::new());
        Content { radar: tree.iter().map(TreeLine::line).collect(), tree, ..Content::default() }
    };
    let idle = frame(false);
    let finished = frame(true);
    assert_eq!(idle.radar, finished.radar);
    assert!(!idle.same_screen(&finished), "the status colour changed without a change in radar text");
}

#[test]
fn a_paused_live_mission_keeps_its_status_and_its_recovered_bar() {
    let stage = Stage::from_phase(crate::aether::mission_card::Phase::Working, true);
    for state in ["interrupted", "error"] {
        let agent = row("m", 0, "codex", "project", state, 1);
        let lines = tree(&[agent], &HashSet::new());
        let rows = drawn(&brief(&lines, None, &[("m".into(), stage)], 44, true), 44);
        assert!(rows.iter().any(|r| r.contains(word(state)) && r.contains('━')), "{rows:?}");
    }
}

#[test]
fn completed_mission_stage_shows_five_of_five_without_saying_ready_to_join() {
    let agent = row("m", 0, "claude", "project", "idle", 1);
    let lines = tree(&[agent], &HashSet::new());
    let stage = Stage::finished(false);
    let rows = drawn(&brief(&lines, None, &[("m".into(), stage)], 44, true), 44);
    assert!(rows.iter().any(|line| line.contains("5/5")), "the completed task reaches the final roster stage: {rows:?}");
    assert!(rows.iter().any(|line| line.contains("Terminó")), "a wide card names the completed state: {rows:?}");
    let narrow = drawn(&brief(&lines, None, &[("m".into(), stage)], 23, true), 23);
    assert!(narrow.iter().any(|line| line.contains("5/5")), "reserve space for the count on a narrow card: {narrow:?}");
    assert!(rows.iter().all(|line| !line.contains("Listo para unir")), "task completion is not integration readiness: {rows:?}");
}

#[test]
fn a_restored_stage_draws_a_bar_before_feed_linking_but_never_over_an_alert_or_as_merge_advice() {
    let stage = Stage::from_phase(crate::aether::mission_card::Phase::Ready, true);
    for state in ["host-alive", "working", "idle"] {
        let agent = nicked(row("m", 0, "codex", "project", state, 1), Some("mission"), None);
        assert_eq!(telling(&agent, Some(stage)), Telling::Mission(stage));
        let lines = tree(&[agent], &HashSet::new());
        let rows = drawn(&brief(&lines, None, &[("m".into(), stage)], 30, true), 30);
        assert!(rows.iter().any(|r| r.contains(&"━".repeat(STAGE_BAR))), "{rows:?}");
        assert!(!rows.iter().any(|r| r.contains("Listo para unir")));
    }
    let waiting = row("m", 0, "codex", "project", "waiting-permission", 1);
    assert!(matches!(telling(&waiting, Some(stage)), Telling::Alert(..)));
    let mut asking = waiting;
    asking.word = "permiso · PTY";
    let lines = tree(&[asking], &HashSet::new());
    let drawn = drawn(&brief(&lines, None, &[("m".into(), stage)], 44, true), 44);
    assert!(drawn.iter().any(|r| r.contains("permiso · PTY") && r.contains('━')), "{drawn:?}");
    assert!(!drawn.iter().any(|r| r.contains("Listo para unir")));
}

#[test]
fn the_designs_list_keeps_resting_and_finished_cards_in_project_order() {
    crate::tui::interface::set(crate::tui::interface::Interface::Horizon);
    let mut finished = nicked(row("e", 0, "opencode", "aether", "idle", 1), Some("sprites"), None);
    finished.done = true;
    let fleet = [
        nicked(row("w", 0, "claude", "aether", "working", 2), Some("migrar"), Some("Bash")),
        nicked(row("m", 0, "codex", "aether", "working", 3), Some("paleta"), None),
        nicked(row("j", 0, "claude", "aether", "idle", 900), Some("temas"), None),
        nicked(row("r1", 0, "agy", "aether", "idle", 1), Some("notas"), None),
        finished,
        nicked(row("r2", 0, "deepseek", "aether", "idle", 900), Some("datos"), None),
    ];
    let lines = tree(&fleet, &HashSet::new());
    let stages = [("m".to_owned(), Stage { reached: 3, all: 5, recovered: false, completed: false }), ("j".to_owned(), Stage { reached: 5, all: 5, recovered: false, completed: false })];
    let list = brief(&lines, None, &stages, 30, true);
    let rows = drawn(&list, 30);
    let under = |name: &str| rows[rows.iter().position(|row| row.contains(name)).unwrap_or_else(|| panic!("{name} in {rows:#?}")) + 1].clone();
    assert!(under("migrar").contains("trabajando · Bash"), "{rows:#?}");
    assert!(under("paleta").contains(&"━".repeat(12)), "a mission shows its stages: {rows:#?}");
    assert!(under("temas").contains("Listo para unir"), "{rows:#?}");
    assert!(under("sprites").contains("Terminó"), "{rows:#?}");
    assert!(under("notas").contains("en reposo") && under("datos").contains("en reposo"), "{rows:#?}");
    assert!(!rows.iter().any(|row| row.contains("migrar") && row.contains("claude")), "one name each: {rows:#?}");
    let calm = line_id(&lines, "r1");
    let y = mark_of(&list, calm).y;
    assert!(y < mark_of(&list, line_id(&lines, "e")).y);
    let selected = brief(&lines, Some(calm), &stages, 30, true);
    assert_eq!(selected.selected, Some(y..y + 2));
}

#[test]
fn orbit_draws_the_agent_across_both_clickable_rows_without_displacing_the_status() {
    use crate::tui::interface::{self, Interface};

    for (agent, head, feet) in [
        ("codex", "⡴⢦⣀⡴⢦", "⣙⡯⠭⢽⣋"),
        ("agy", "⢐⣄⣶⣰⡆", "⠣⡧⢿⠿⠓"),
        ("claude", "⢦⢆⣀⡰⡴", "⢚⠯⣶⠽⡓"),
        ("deepseek", "⢀⣠⣴⡂⣤", "⠻⢾⣭⠟⠁"),
        ("opencode", "⢰⣤⣀⣤⡆", "⠸⣾⠭⣷⠇"),
        // One nobody knows has a portrait too, and the diamond in the other designs.
        ("mystery", "⣰⣄⣠⣆⢀", "⢻⡞⢳⡿⠼"),
    ] {
        let fleet = [nicked(row("a", 0, agent, "atlas", "working", 2), Some("acceso"), None)];
        let lines = tree(&fleet, &HashSet::new());
        let at = line_id(&lines, "a");
        for (design, width) in [(Interface::Orbit, 24), (Interface::Orbit, 16), (Interface::Horizon, 24), (Interface::Colony, 24)] {
            interface::set(design);
            let list = brief(&lines, Some(at), &[], width, false);
            let rows: Vec<_> = list.marks.iter().filter(|m| m.line == Some(at)).collect();
            assert_eq!(rows.len(), 2);
            assert_eq!(list.selected, Some(rows[0].y..rows[0].y + 2));
            assert!(rows.iter().all(|m| m.width() <= width));
            let (first, second) = (text(rows[0]), text(rows[1]));
            assert!(first.contains("acceso") && second.contains("2m"), "{first}\n{second}");
            if design == Interface::Orbit && width == 24 {
                assert!(first.starts_with(head) && second.starts_with(feet), "{first}\n{second}");
                assert!(second.contains("trabajando"));
                let face = crate::tui::sprite::portrait(agent, None, None).miniature();
                assert_eq!(rows[0].spans[0].style.fg, face[0][0].style.fg);
            } else {
                assert!(first.starts_with(theme::identity(agent).icon), "{first}");
            }
        }
    }
}

#[test]
fn orbit_shows_the_gentle_shell_snail_even_at_rest_regardless_of_provider() {
    use crate::tui::interface::{self, Interface};
    interface::set(Interface::Orbit);
    for (agent, state, status) in [("codex", "idle", "en reposo"), ("claude", "working", "trabajando")] {
        let lines = tree(&[rose(row("gs", 0, agent, "aether", state, 0))], &HashSet::new());
        let at = line_id(&lines, "gs");
        let list = brief(&lines, Some(at), &[], 28, false);
        let rows: Vec<_> = list.marks.iter().filter(|m| m.line == Some(at)).collect();
        assert_eq!(rows.len(), 2);
        assert!(text(rows[0]).starts_with("⢄⠄⡔⣒⢢ gentle-shell"));
        let second = text(rows[1]);
        assert!(second.starts_with(&format!("⢯⣧⣓⣚⣜ {status}")));
        assert!(second.trim_end().ends_with("<1m"));
        let snail = crate::tui::sprite::portrait("gentle-shell", None, None).miniature();
        assert_ne!(rows[0].spans[0].style.fg, rows[0].spans[3].style.fg);
        for (mark, portrait) in rows.iter().zip(&snail) {
            assert_eq!(&mark.spans[..portrait.len()], portrait.as_slice());
        }
    }
}

#[test]
fn orbit_keeps_the_resting_parent_beside_its_name_when_the_child_opens_or_takes_focus() {
    use crate::tui::interface::{self, Interface};
    interface::set(Interface::Orbit);
    for (agent, head, feet) in [
        ("agy", "⢐⣄⣶⣰⡆", "⠣⡧⢿⠿⠓"),
        ("gemini", "⢐⣄⣶⣰⡆", "⠣⡧⢿⠿⠓"),
        ("codex", "⡴⢦⣀⡴⢦", "⣙⡯⠭⢽⣋"),
    ] {
        let fleet = [
            nicked(row("parent", 0, agent, "atlas", "idle", 1), Some("investigar"), None),
            role(row("kid", 1, agent, "atlas", "working", 0), "scout"),
        ];
        let lines = tree(&fleet, &HashSet::new());
        let parent = line_id(&lines, "parent");
        let kid = line_id(&lines, "kid");
        for selected in [None, Some(parent), Some(kid)] {
            let list = brief(&lines, selected, &[], 24, false);
            let rows: Vec<_> = list.marks.iter().filter(|m| m.line == Some(parent)).collect();
            assert_eq!(rows.len(), 2);
            assert!(text(rows[0]).starts_with(&format!("{head} investigar")));
            assert!(text(rows[1]).starts_with(&format!("{feet} en reposo")));
            assert!(text(rows[1]).trim_end().ends_with("1m"));
            assert_eq!(text(rows[0]).contains("+1"), selected.is_none());
            assert_eq!(list.marks.iter().any(|m| m.line == Some(kid)), selected.is_some());
            if selected == Some(parent) {
                assert!(list.margin_cursor);
                assert_eq!(list.selected, Some(rows[0].y..rows[1].y + 1));
            }
        }
    }
}

#[test]
fn orbit_leaves_room_for_the_portrait_and_child_count_in_a_narrow_rail() {
    use crate::tui::interface::{self, Interface};
    interface::set(Interface::Orbit);
    let mut parent = nicked(row("a", 0, "codex", "atlas", "running-tool", 0), Some("corregir"), None);
    parent.unread = true;
    let lines = tree(&[parent, row("b", 1, "codex", "atlas", "working", 0)], &HashSet::new());
    let at = line_id(&lines, "a");
    let stages = [("a".to_owned(), Stage { reached: 3, all: 5, recovered: false, completed: false })];
    for width in 16..=24 {
        for selected in [None, Some(at)] {
            let list = brief(&lines, selected, &stages, width, false);
            let rows: Vec<_> = list.marks.iter().filter(|m| m.line == Some(at)).collect();
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|m| m.width() <= width));
            let (name, status) = (text(rows[0]), text(rows[1]));
            assert!(name.starts_with("⡴⢦⣀⡴⢦ ") && name.contains(UNREAD), "{name}");
            assert_eq!(name.contains("+1"), selected.is_none());
            assert!(status.starts_with("⣙⡯⠭⢽⣋ ━") && status.trim_end().ends_with("<1m"), "{status}");
        }
    }
}

#[test]
fn orbit_marks_both_rows_in_the_margin_without_tinting_the_portrait_or_shortening_the_hit_area() {
    use crate::tui::{interface, render_radar, Content};
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};

    interface::set(interface::Interface::Orbit);
    let fleet = [nicked(row("a", 0, "codex", "aether", "running-tool", 0), Some("corregir"), None)];
    let lines = tree(&fleet, &HashSet::new());
    let at = line_id(&lines, "a");
    let mut content = Content {
        tree: lines,
        selected: Some(at),
        stages: vec![("a".to_owned(), Stage { reached: 3, all: 5, recovered: false, completed: false })],
        ..Content::default()
    };
    let list = brief(&content.tree, content.selected, &content.stages, 24, true);
    let selected = list.selected.clone().unwrap();
    assert_eq!(selected.len(), 2);
    for mark in list.marks.iter().filter(|m| selected.contains(&m.y)) {
        assert_eq!((mark.line, mark.width()), (Some(at), 24));
        assert!(mark.spans.iter().all(|s| s.style.bg.is_none()));
    }
    let area = Rect::new(0, 0, 26, 10);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    for picked in [true, false] {
        content.selected = picked.then_some(at);
        terminal.draw(|frame| { render_radar(frame, area, &content, theme::Halo::Idle, false); }).unwrap();
        let buf = terminal.backend().buffer();
        let top = selected.start as u16 + 1;
        for y in 0..area.height {
            assert_eq!(buf[(0, y)].symbol() == "▎", picked && (top..top + 2).contains(&y));
        }
        assert_eq!(buf[(1, top)].symbol(), "⡴");
        assert_eq!(buf[(7, top)].symbol(), "c");
        assert!((7..19).all(|x| buf[(x, top + 1)].symbol() == "━"));
    }
}

#[test]
fn every_line_of_the_designs_list_is_on_it_once_and_nothing_overlaps_at_any_width() {
    let lines = rail_lines();
    let stages = [("c".to_owned(), Stage { reached: 2, all: 5, recovered: false, completed: false })];
    for (width, airy) in (16..60).flat_map(|width| [(width, true), (width, false)]) {
        for selected in std::iter::once(None).chain((0..lines.len()).map(Some)) {
            let list = brief(&lines, selected, &stages, width, airy);
            let mut taken = HashSet::new();
            for mark in &list.marks {
                let cells = mark.width();
                assert!(mark.x + cells <= width && mark.y < list.height, "{width} {selected:?}: {}", text(mark));
                for x in mark.x..mark.x + cells { assert!(taken.insert((x, mark.y)), "{width} {selected:?}: two marks on ({x}, {})", mark.y); }
            }
            for (at, line) in lines.iter().enumerate().filter(|(_, line)| matches!(line, TreeLine::Session { row, .. } if row.depth == 0)) {
                assert!(list.marks.iter().any(|mark| mark.line == Some(at)), "{width} {selected:?}: no row for {}", line.id());
            }
            assert_eq!(list.selected.is_some(), selected.is_some(), "{width} {selected:?}");
        }
    }
}

/// The three-line card keeps the observed mission title, semantic state and current tool at the rail's 24 cells.
#[test]
fn the_rail_cards_show_observed_titles_state_and_tool_activity() {
    let fleet = vec![
        nicked(row("c1", 0, "claude", "aether", "working", 0), Some("tests"), Some("Edit")),
        nicked(row("c2", 0, "claude", "aether", "waiting-permission", 0), Some("refactor"), None),
        role(row("c2k", 1, "claude", "aether", "working", 0), "scout"),
        nicked(row("a1", 0, "agy", "aether", "working", 0), Some("docs"), Some("Read")),
        row("a2", 0, "agy", "aether", "idle", 0),
    ];
    let rows = rail_rows(&fleet, None);
    assert!(rows[0].contains("aether"), "project context stays above its cards: {rows:#?}");
    assert!(rows.iter().any(|line| line.contains("claude·tests")), "the stable observed mission title remains on the identity line: {rows:#?}");
    assert!(rows.iter().any(|line| line.contains("tests")), "the observed title is readable in its own line: {rows:#?}");
    assert!(rows.iter().any(|line| line.contains("espera permiso")), "state is text as well as a glyph: {rows:#?}");
    assert!(rows.iter().any(|line| line.contains("Edit")), "the last observed open tool is available: {rows:#?}");
}

/// D1: the manual alias wins on the identity line; tool activity remains in the third card line.
#[test]
fn an_alias_keeps_its_label_and_the_chip_still_shows() {
    let mut aliased = nicked(row("c", 0, "claude", "aether", "working", 0), Some("tests"), Some("Edit"));
    aliased.alias = Some("rev".into());
    let rows = rail_rows(&[aliased], None);
    assert!(rows[1].contains("claude «rev»"), "{rows:#?}");
    assert!(rows.iter().any(|line| line.contains("Edit")), "{rows:#?}");
}

/// A long nickname is what is cut, never the program name; state/tool have their own readable card line.
#[test]
fn a_long_nickname_is_cut_before_the_program_name_and_the_chip() {
    let long = nicked(row("c", 0, "claude", "aether", "working", 0), Some("refactorización"), Some("Bash"));
    let rows = rail_rows(&[long], None);
    assert!(rows[1].contains("claude") && rows[1].contains("refacto") && rows[1].ends_with('…') && rows[2].contains("refactorización"), "{rows:#?}");
    assert!(rows.iter().any(|line| line.contains("Bash")), "{rows:#?}");
}

/// S5: no current tool is shown for stale host observations; D4: sub-agents have no root nickname or tool title.
#[test]
fn a_stale_host_row_has_no_chip_and_a_sub_agent_row_has_neither_nickname_nor_chip() {
    let fleet = vec![
        nicked(row("h", 0, "claude", "aether", "host-stale", 0), Some("tests"), None),
        nicked(role(row("k", 1, "claude", "aether", "working", 0), "scout"), Some("tests"), Some("Edit")),
    ];
    let rows = rail_rows(&fleet, None);
    assert!(rows[1].contains("◌") && rows[1].contains("claude·tests"), "{rows:#?}");
    assert!(!rows.iter().any(|line| line.contains("Edit")), "no tool for host-stale: {rows:#?}");
    let listed = rail_rows(&fleet, Some(1));
    assert!(listed[4].contains("└ scout"), "{listed:#?}");
    assert!(!listed[4].contains("tests") && !listed[4].contains('✎'));
}

/// The classic radar: the label rule and the chip right after it; a row with neither nickname nor tool is as it was.
#[test]
fn the_classic_row_says_the_nickname_and_the_chip_after_the_label_and_leaves_plain_rows_alone() {
    let fleet = vec![
        nicked(row("c", 0, "claude", "aether", "working", 0), Some("tests"), Some("Edit")),
        row("p", 0, "claude", "aether", "working", 0),
    ];
    let lines = tree(&fleet, &HashSet::new());
    let width = natural_width(&lines);
    let list = roster(&lines, None, width);
    let rows = drawn(&list, width);
    assert_eq!(rows[1], "   ● ✻ claude·tests ✎  trabajando  <1m");
    assert_eq!(rows[2], "   ● ✻ claude          trabajando  <1m");
}

#[test]
fn the_classic_row_keeps_the_alias_label_and_cuts_the_nickname_before_the_name() {
    let mut aliased = nicked(row("a", 0, "claude", "aether", "working", 0), Some("tests"), Some("Edit"));
    aliased.alias = Some("rev".into());
    let lines = tree(&[aliased], &HashSet::new());
    let rows = drawn(&roster(&lines, None, natural_width(&lines)), natural_width(&lines));
    assert_eq!(rows[1], "   ● ✻ claude «rev» · tests ✎  trabajando  <1m");
    let long = nicked(row("l", 0, "claude", "aether", "working", 0), Some("refactorización"), None);
    let narrow = drawn(&roster(&tree(&[long], &HashSet::new()), None, 16), 16);
    assert!(narrow[1].contains("claude·"), "{narrow:#?}");
}

/// The crystal look of the rail. The selected row is a pane of light, not a slab: the night with a little of the keys'
/// cyan at its first cell, less of it at every cell after it, each a colour `/theme` recolours; its text and its
/// colours are the row's own, and no other row has a band.
#[test]
fn the_selected_row_of_the_rail_is_a_pane_that_dissolves_into_the_night_and_keeps_its_text() {
    let tree = rail_lines();
    let codex_line = line_id(&tree, "x");
    let (plain, list) = (rail(&tree, None, 24), rail(&tree, Some(codex_line), 24));
    let codex = mark_of(&list, codex_line);
    let band: Vec<Color> = codex.spans.iter().map(|s| s.style.bg.expect("a band under every cell")).collect();
    assert_eq!(band.len(), 24, "a cell each: {:?}", text(codex));
    assert_eq!((band[0], band[23]), (theme::mix(NIGHT, theme::CYAN, 0.13), theme::mix(NIGHT, theme::CYAN, 0.13 * 0.15)));
    let light = |colour: &Color| match colour {
        Color::Rgb(r, g, b) => u32::from(*r) + u32::from(*g) + u32::from(*b),
        _ => 0,
    };
    assert!(band.windows(2).all(|pair| light(&pair[0]) >= light(&pair[1])) && light(&band[11]) < light(&band[0]), "never back towards the light: {band:?}");
    assert!(band.iter().all(|colour| theme::themed(*colour)), "{band:?}");
    // What the row says, and in which colours, is what it says unselected, but for the cursor.
    let rest = mark_of(&plain, codex_line);
    assert_eq!(text(codex).trim_start_matches(CURSOR).trim_end(), text(rest).trim_start().trim_end());
    assert_eq!(style_of(codex, "⬡").fg, style_of(rest, "⬡").fg);
    for mark in list.marks.iter().filter(|mark| mark.line != Some(codex_line)) {
        assert!(mark.spans.iter().all(|s| s.style.bg.is_none()), "{:?}", text(mark));
    }
    // A sub-agent's row and a project's heading take the same pane when they are the selected one.
    for line in [line_id(&tree, "g2"), 0] {
        let list = rail(&tree, Some(line), 24);
        let picked = mark_of(&list, line);
        assert!(text(picked).starts_with(CURSOR) && picked.spans.iter().all(|s| s.style.bg.is_some()), "{:?}", text(picked));
        assert_eq!(picked.spans[0].style.bg, Some(band[0]));
    }
}

/// The crystal look of the rail. A project's name is followed by a hairline that fades into the night, a cell of air
/// after the name and the row's last cell free; a name that leaves no room for two cells of it has none, and a folded
/// project keeps its count before it.
#[test]
fn a_project_of_the_rail_is_followed_by_a_hairline_that_fades_and_gives_way_to_a_long_name() {
    let fleet = |project: &str| vec![row("a", 0, "claude", project, "idle", 0), row("b", 0, "agy", project, "idle", 0)];
    let heading = |project: &str, folded: bool, width: usize| {
        let folded: HashSet<String> = if folded { [header_id(Some(project))].into() } else { HashSet::new() };
        let list = rail(&tree(&fleet(project), &folded), None, width);
        assert!(list.marks.iter().all(|mark| mark.width() <= width), "{:#?}", drawn(&list, width));
        mark_of(&list, 0).clone()
    };
    let open = heading("aether", false, 24);
    assert_eq!(text(&open), format!("▾ aether {} ", "─".repeat(14)));
    let line: Vec<Color> = open.spans.iter().filter(|s| s.content == "─").map(|s| s.style.fg.expect("a colour")).collect();
    assert_eq!((line[0], line[13]), (theme::mix(theme::CALM, NIGHT, 0.55), theme::mix(theme::CALM, NIGHT, 0.95)), "the stars' violet, into the night");
    assert!(line.iter().all(|colour| theme::themed(*colour)) && line.windows(2).all(|pair| pair[0] != pair[1]), "{line:?}");
    assert_eq!(text(&heading("aether", true, 24)), format!("▸ aether · 2 {} ", "─".repeat(10)));
    // Twenty cells of name leave one for the line: none is drawn, and nothing is cut from the name for it.
    let long = "a".repeat(20);
    assert_eq!(text(&heading(&long, false, 24)), format!("▾ {long}"));
    assert_eq!(text(&heading(&"a".repeat(18), false, 24)), format!("▾ {} ── ", "a".repeat(18)));
    assert!(hairline(0).is_empty() && hairline(1)[0].style.fg == Some(line[0]));
}

/// `/theme` recolours a fade a cell at a time, by the two colours each cell lies between (`theme::derived`). Under
/// every theme the pane and a hairline of any length still go one way, towards that theme's night: no cell is back
/// towards the light by more than a rounding's worth, which is what a patch in the fade would be.
#[test]
fn the_fades_of_the_rail_stay_in_order_under_every_theme() {
    // The most a cell may be nearer the light than the one before it, summed over its three channels.
    const ROUNDING: i32 = 10;
    let channels = |colour: Color| match colour {
        Color::Rgb(r, g, b) => [i32::from(r), i32::from(g), i32::from(b)],
        other => panic!("{other:?} is not a colour of the table"),
    };
    let mut fades: Vec<(String, Vec<Color>)> = vec![("the pane".to_owned(), (0..24).map(|x| pane_ink(x as f32 / 23.0)).collect())];
    fades.extend((2..=21).map(|cells| (format!("a hairline of {cells}"), hairline(cells).iter().map(|span| span.style.fg.expect("a colour")).collect())));
    for name in theme::theme_names() {
        let night = channels(theme::under(name, NIGHT));
        for (what, fade) in &fades {
            let away: Vec<i32> = fade.iter().map(|colour| channels(theme::under(name, *colour)).iter().zip(night).map(|(c, n)| (c - n).abs()).sum()).collect();
            assert!(away.windows(2).all(|pair| pair[1] - pair[0] <= ROUNDING), "{what} under «{name}» has a patch: {away:?}");
            assert!(away[0] > away[away.len() - 1] && away[0] >= 3 * ROUNDING, "{what} under «{name}» does not fade: {away:?}");
        }
    }
}

#[test]
fn mission_stage_progress_keeps_its_count_and_distinct_track_in_default_and_light_themes() {
    let tree = tree(&[row("mission", 0, "claude", "aether", "working", 0)], &HashSet::new());
    let stage = Stage { reached: 3, all: 5, recovered: false, completed: false };
    let original = theme::active_theme();
    for palette in ["constelación", "alba"] {
        assert!(theme::preview_theme(palette), "{palette} exists");
        let list = brief(&tree, None, &[("mission".into(), stage)], 48, false);
        let rows: Vec<_> = list.marks.iter().filter(|mark| mark.line == Some(line_id(&tree, "mission"))).collect();
        assert_eq!(rows.len(), 2, "the stage remains within the existing two-row card in {palette}");
        let label = text(rows[1]);
        assert!(label.contains("3/5"), "the real projected stage count is named in {palette}: {label}");
        assert!(label.contains('━'), "progress still has a visual track in {palette}: {label}");
        assert!(rows[1].width() <= 48, "no overflow in {palette}: {label}");
        let count = rows[1].spans.iter().find(|span| span.content.contains("3/5")).unwrap();
        assert_eq!(count.style.fg, Some(theme::NEUTRAL), "count remains legible on its tinted chip in {palette}");
        assert_eq!(count.style.bg, Some(theme::tint(theme::CYAN)), "the count uses the semantic progress tint in {palette}");
    }
    assert!(theme::preview_theme(original));
}
