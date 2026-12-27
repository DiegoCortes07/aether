use super::*;
use crate::assistant::session_rows;
use crate::model::{Agent, AgentEvent, Kind};
use crate::tui::radar::{radar_rows, Coverage};
use ratatui::style::{Color, Modifier};

const NOW: u64 = 10_000_000_000;
const ROSE: Color = Color::Rgb(255, 46, 136);
const TERRACOTTA: Color = Color::Rgb(244, 140, 95);

fn at(agent: Agent, id: &str, project: Option<&str>, kind: Kind, age_ms: u64) -> AgentEvent {
    let mut e = AgentEvent::new(agent, id, NOW - age_ms, kind);
    e.project = project.map(str::to_owned);
    e
}
fn claude(id: &str, project: Option<&str>, kind: Kind, age_ms: u64) -> AgentEvent {
    at(Agent::Claude, id, project, kind, age_ms)
}
fn child_of(mut e: AgentEvent, parent: &str) -> AgentEvent {
    e.parent_session_id = Some(parent.to_string());
    e
}
fn gentle(mut e: AgentEvent, model: Option<&str>) -> AgentEvent {
    e.source = Some("gentle-shell".into());
    e.model = model.map(str::to_owned);
    e
}
fn rows_of(events: Vec<AgentEvent>) -> Vec<RadarRow> {
    radar_rows(&session_rows(&events), NOW, Coverage::Live).rows
}
fn tree_of(events: Vec<AgentEvent>) -> Vec<TreeLine> {
    tree(&rows_of(events), &HashSet::new())
}
fn texts(lines: &[TreeLine]) -> Vec<String> {
    lines.iter().map(TreeLine::line).collect()
}
fn plain(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}
/// The style of the span that holds `needle` (the needle is one whole span).
fn style_of(line: &Line<'static>, needle: &str) -> Style {
    line.spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle:?} in {:?}", plain(line))).style
}

const PROJECT: &str = "C:\\work\\agent-radar";

// ---------- grouping, headers and counters (S20 item 2) ----------

#[test]
fn known_mission_worktree_shares_source_header_without_rewriting_sessions() {
    let worktree = "C:\\work\\agent-radar-worktrees\\mission";
    let rows = rows_of(vec![
        claude("root", Some(PROJECT), Kind::Prompt, 1_000),
        claude("mission", Some(worktree), Kind::TurnEnd, 2_000),
        child_of(claude("kid", Some("elsewhere"), Kind::Prompt, 3_000), "mission"),
    ]);
    let mapping = vec![(worktree.to_owned(), PROJECT.to_owned())];
    let lines = tree_grouped(&rows, &HashSet::new(), &mapping, &order::Order::default());
    let headers: Vec<_> = lines.iter().filter(|l| l.is_header()).collect();
    assert_eq!(headers.len(), 1, "source and known worktree must not have duplicate headers");
    assert_eq!(headers[0].id(), header_id(Some(&crate::assistant::norm(PROJECT))));
    assert_eq!(headers[0].line(), "▼ agent-radar (2 activos · 1 en reposo)");
    let sessions: Vec<_> = lines.iter().filter_map(|line| match line {
        TreeLine::Session { row, .. } => Some(row.clone()), _ => None,
    }).collect();
    assert_eq!(sessions, rows, "identity, actual project/cwd, state and subagent depth survive grouping");
    let folded = tree_grouped(&rows, &HashSet::from([header_id(Some(&crate::assistant::norm(PROJECT)))]), &mapping, &order::Order::default());
    assert_eq!(folded.len(), 1);
    assert!(matches!(folded[0], TreeLine::Header { sessions: 2, active: 2, resting: 1, collapsed: true, .. }));
}

#[test]
fn mission_mapping_does_not_adopt_external_paths_or_unrelated_projects() {
    let worktree = "C:/work/agent-radar-worktrees/mission";
    let rows = rows_of(vec![
        claude("root", Some(PROJECT), Kind::Prompt, 1_000),
        claude("external", Some("C:/work/agent-radar-worktrees/external"), Kind::Prompt, 2_000),
        claude("nested", Some("C:/work/agent-radar-worktrees/mission/nested"), Kind::Prompt, 3_000),
        claude("other", Some("C:/other/agent-radar"), Kind::TurnEnd, 4_000),
        claude("blank", None, Kind::Prompt, 5_000),
    ]);
    let mapping = vec![(worktree.to_owned(), PROJECT.to_owned())];
    assert_eq!(tree_grouped(&rows, &HashSet::new(), &mapping, &order::Order::default()), tree(&rows, &HashSet::new()));
}

#[cfg(windows)]
#[test]
fn trusted_windows_paths_match_reporter_spelling_without_rewriting_the_row() {
    let rows = rows_of(vec![
        claude("root", Some("c:/WORK/agent-radar/"), Kind::Prompt, 1_000),
        claude("mission", Some("\\\\?\\C:\\work\\agent-radar-worktrees\\mission"), Kind::Prompt, 2_000),
    ]);
    let mapping = vec![("C:/work/agent-radar-worktrees/mission".into(), PROJECT.into())];
    let lines = tree_grouped(&rows, &HashSet::new(), &mapping, &order::Order::default());
    assert_eq!(lines.iter().filter(|l| l.is_header()).count(), 1);
    assert_eq!(lines[0].id(), header_id(Some(&crate::assistant::norm(PROJECT))));
    let shown: Vec<_> = lines.iter().filter_map(|l| match l { TreeLine::Session { row, .. } => Some(row), _ => None }).collect();
    assert_eq!(shown, rows.iter().collect::<Vec<_>>());
}

#[test]
fn sessions_are_grouped_under_their_project_with_the_counters_of_the_spec() {
    let lines = tree_of(vec![
        gentle(claude("g", Some(PROJECT), Kind::Prompt, 300_000), Some("claude-opus-5-5")),
        claude("w", Some(PROJECT), Kind::Prompt, 200_000),
        claude("i", Some(PROJECT), Kind::TurnEnd, 100_000),
        child_of(claude("kid", Some(PROJECT), Kind::Prompt, 18 * 60_000), "g"),
    ]);
    assert_eq!(
        texts(&lines),
        vec![
            "▼ agent-radar (3 activos · 1 en reposo)",
            "  ✻ claude · ○ en reposo · 1 min",
            "  ✻ claude · ● trabajando · 3 min",
            "  ❀ gentle-shell · [✻ claude-opus-5-5] · ● trabajando · 5 min",
            "  └─ ✻ subagente · ● trabajando · 18 min",
        ]
    );
}

#[test]
fn classic_tree_keeps_project_and_radar_order() {
    let mut rows = rows_of(vec![
        claude("finished", Some(PROJECT), Kind::TurnEnd, 60_000),
        claude("recent", Some(PROJECT), Kind::TurnEnd, 120_000),
        claude("active", Some(PROJECT), Kind::Prompt, 1_000),
    ]);
    rows.iter_mut().find(|row| row.id == "finished").unwrap().done = true;
    let lines = tree(&rows, &HashSet::new());
    assert_eq!(lines.iter().filter(|line| line.is_header()).count(), 1);
    let sessions: Vec<_> = lines.iter().filter_map(|line| match line {
        TreeLine::Session { row, .. } => Some(row.id.as_str()),
        _ => None,
    }).collect();
    assert_eq!(sessions, rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), "the classic tree preserves radar order");

    let projects = rows_of(vec![
        claude("old-attention", Some("older"), Kind::PermissionRequest, 90_000),
        claude("new-active", Some("newer"), Kind::Prompt, 1_000),
    ]);
    let grouped = tree(&projects, &HashSet::new());
    let headers: Vec<_> = grouped.iter().filter(|line| line.is_header()).map(TreeLine::id).collect();
    assert_eq!(headers, [header_id(Some("newer")).as_str(), header_id(Some("older")).as_str()]);
}

#[test]
fn classic_project_headers_keep_their_first_order_when_activity_ages_change() {
    let rows = rows_of(vec![
        claude("first", Some("first"), Kind::Prompt, 1_000),
        claude("second", Some("second"), Kind::Prompt, 2_000),
    ]);
    let mut ordered = rows;
    let mut order = order::Order::default();
    order.observe(&ordered, &[]);
    ordered.reverse();
    ordered[0].age_ms = 1;
    ordered[1].age_ms = 50_000;
    order.observe(&ordered, &[]);

    let lines = tree_grouped(&ordered, &HashSet::new(), &[], &order);
    let headers: Vec<_> = lines.iter().filter(|line| line.is_header()).map(TreeLine::id).collect();
    assert_eq!(headers, [header_id(Some("first")).as_str(), header_id(Some("second")).as_str()]);
}

#[test]
fn stable_order_keeps_project_families_and_their_children_together_when_feed_reorders() {
    let mut rows = rows_of(vec![
        claude("one", Some("C:/work/repo"), Kind::Prompt, 1_000),
        child_of(claude("one-child", Some("C:/work/repo"), Kind::Prompt, 1_100), "one"),
        child_of(claude("grandchild", None, Kind::Prompt, 1_200), "one-child"),
        child_of(claude("sibling", None, Kind::Prompt, 1_300), "one"),
        claude("two", Some("C:/work/repo"), Kind::Prompt, 2_000),
        claude("other", Some("C:/work/other"), Kind::Prompt, 3_000),
    ]);
    let mut order = order::Order::default();
    order.observe(&rows, &[]);
    rows = [5, 4, 0, 3, 1, 2].into_iter().map(|i| rows[i].clone()).collect();
    order.observe(&rows, &[]);
    let lines = tree_grouped(&rows, &HashSet::new(), &[], &order);
    let sessions: Vec<_> = lines.iter().filter(|line| !line.is_header()).map(TreeLine::id).collect();
    assert_eq!(sessions, ["one", "one-child", "grandchild", "sibling", "two", "other"]);
}

#[test]
fn counters_are_singular_or_plural_and_a_zero_part_is_omitted() {
    let header = |events: Vec<AgentEvent>| tree_of(events)[0].line();
    assert_eq!(header(vec![claude("a", Some("p"), Kind::Prompt, 1_000)]), "▼ p (1 activo)");
    assert_eq!(header(vec![claude("a", Some("p"), Kind::Prompt, 1_000), claude("b", Some("p"), Kind::Prompt, 2_000)]), "▼ p (2 activos)");
    assert_eq!(header(vec![claude("a", Some("p"), Kind::TurnEnd, 1_000)]), "▼ p (1 en reposo)");
    assert_eq!(header(vec![claude("a", Some("p"), Kind::TurnEnd, 1_000), claude("b", Some("p"), Kind::TurnEnd, 2_000)]), "▼ p (2 en reposo)");
    assert_eq!(
        header(vec![claude("a", Some("p"), Kind::Prompt, 1_000), claude("b", Some("p"), Kind::TurnEnd, 2_000)]),
        "▼ p (1 activo · 1 en reposo)"
    );
}

#[test]
fn counter_rule_every_non_idle_live_state_is_active_and_only_idle_is_resting() {
    // The state comes from session_rows alone (S13); the tree only counts it.
    let table = [
        (Kind::Prompt, "working", true),
        (Kind::ToolStart, "running-tool", true),
        (Kind::PermissionRequest, "waiting-permission", true),
        (Kind::Error, "error", true),
        (Kind::TurnEnd, "idle", false),
    ];
    for (kind, state, active) in table {
        let rows = rows_of(vec![claude("s", Some("p"), kind, 1_000)]);
        assert_eq!(rows[0].state, state);
        assert_eq!(is_active(state), active, "{state}");
        let want = if active { "▼ p (1 activo)" } else { "▼ p (1 en reposo)" };
        assert_eq!(tree(&rows, &HashSet::new())[0].line(), want, "{state}");
    }
}

#[test]
fn a_collapsed_group_shows_only_its_header_with_the_closed_arrow_and_still_counts_everything() {
    let events = vec![
        claude("a", Some("C:\\work\\hackamine2026"), Kind::Prompt, 1_000),
        claude("b", Some(PROJECT), Kind::Prompt, 2_000),
        child_of(claude("kid", Some(PROJECT), Kind::Prompt, 3_000), "b"),
    ];
    let rows = rows_of(events);
    let id = tree(&rows, &HashSet::new()).iter().find(|l| l.line().starts_with("▼ agent-radar")).map(|l| l.id().to_owned()).unwrap();
    let lines = tree(&rows, &HashSet::from([id]));
    assert_eq!(
        texts(&lines),
        vec!["▼ hackamine2026 (1 activo)", "  ✻ claude · ● trabajando · <1 min", "▶ agent-radar (2 activos)"],
        "children and sub-agents are hidden, the header keeps counting them"
    );
}

#[test]
fn sessions_without_a_project_go_under_the_fixed_group_sin_proyecto() {
    let lines = tree_of(vec![claude("a", None, Kind::Prompt, 1_000), claude("b", Some("  "), Kind::TurnEnd, 2_000)]);
    assert_eq!(texts(&lines)[0], "▼ sin proyecto (1 activo · 1 en reposo)");
    assert_eq!(lines.len(), 3);
}

#[test]
fn groups_are_ordered_by_their_most_recent_activity_and_keep_the_radar_order_inside() {
    let lines = tree_of(vec![
        claude("old", Some("old-p"), Kind::Prompt, 90_000),
        claude("new-b", Some("new-p"), Kind::Prompt, 20_000),
        claude("none", None, Kind::Prompt, 50_000),
        claude("new-a", Some("new-p"), Kind::Prompt, 5_000),
    ]);
    let headers: Vec<String> = lines.iter().filter(|l| l.is_header()).map(TreeLine::line).collect();
    assert_eq!(headers, vec!["▼ new-p (2 activos)", "▼ sin proyecto (1 activo)", "▼ old-p (1 activo)"]);
    let ids: Vec<&str> = lines.iter().map(TreeLine::id).collect();
    assert_eq!(&ids[..3], &[header_id(Some("new-p")).as_str(), "new-a", "new-b"], "newest session first inside the group");
}

#[test]
fn a_sub_agent_stays_under_its_parent_even_when_its_own_project_differs() {
    let lines = tree_of(vec![
        claude("top", Some("one"), Kind::Prompt, 10_000),
        child_of(claude("kid", Some("two"), Kind::Prompt, 1_000), "top"),
    ]);
    assert_eq!(texts(&lines), vec!["▼ one (2 activos)", "  ✻ claude · ● trabajando · <1 min", "  └─ ✻ subagente · ● trabajando · <1 min"]);
}

#[test]
fn ids_are_the_session_id_and_a_prefixed_project_key_and_never_collide() {
    let lines = tree_of(vec![claude("s1", Some("proj"), Kind::Prompt, 1_000), claude("project:proj", None, Kind::Prompt, 2_000)]);
    let ids: Vec<&str> = lines.iter().map(TreeLine::id).collect();
    let unique: HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "a session named like a project key is another id: {ids:?}");
    assert!(ids.contains(&header_id(Some("proj")).as_str()) && ids.contains(&"s1") && ids.contains(&"project:proj"));
    assert!(lines.iter().filter(|l| l.is_header()).all(|l| is_header_id(l.id())));
    assert!(!is_header_id("s1"));
    assert!(is_header_id(&header_id(None)) && is_header_id(&header_id(Some("proj"))));
}

#[test]
fn open_tools_are_still_listed_on_the_session_line() {
    let mut start = claude("s", Some("p"), Kind::ToolStart, 1_000);
    start.tool = Some("Bash".into());
    start.call_id = Some("c".into());
    assert_eq!(texts(&tree_of(vec![start]))[1], "  ✻ claude · ⚙ ejecutando herramienta · <1 min · 1 herramienta abierta");
}

// ---------- dual identity (S20 item 1) ----------

#[test]
fn a_gentle_shell_session_shows_the_rose_and_the_real_provider_and_model() {
    let table = [
        (Agent::Claude, "claude-opus-5-5", "❀ gentle-shell · [✻ claude-opus-5-5]"),
        (Agent::Codex, "gpt-5.5", "❀ gentle-shell · [⬡ gpt-5.5]"),
        (Agent::Agy, "gemini-3-pro", "❀ gentle-shell · [✦ gemini-3-pro]"),
        (Agent::Deepseek, "deepseek-v4", "❀ gentle-shell · [◈ deepseek-v4]"),
    ];
    for (agent, model, want) in table {
        let lines = tree_of(vec![gentle(at(agent, "g", Some("p"), Kind::Prompt, 1_000), Some(model))]);
        assert_eq!(lines[1].line(), format!("  {want} · ● trabajando · <1 min"), "{model}");
    }
}

#[test]
fn an_unknown_model_shows_only_the_provider_and_an_unknown_provider_the_robot() {
    let one = |e: AgentEvent| tree_of(vec![e])[1].line();
    assert_eq!(one(gentle(claude("g", Some("p"), Kind::Prompt, 1_000), None)), "  ❀ gentle-shell · [✻ claude] · ● trabajando · <1 min");
    let mut unknown = gentle(claude("g", Some("p"), Kind::Prompt, 1_000), Some("mystery-1"));
    let mut rows = rows_of(vec![unknown.clone()]);
    rows[0].agent = String::new();
    assert_eq!(tree(&rows, &HashSet::new())[1].line(), "  ❀ gentle-shell · [◇ mystery-1] · ● trabajando · <1 min");
    unknown.model = None;
    let mut rows = rows_of(vec![unknown]);
    rows[0].agent = String::new();
    assert_eq!(tree(&rows, &HashSet::new())[1].line(), "  ❀ gentle-shell · [◇ desconocido] · ● trabajando · <1 min");
}

#[test]
fn a_session_that_is_not_gentle_shell_keeps_its_single_identity() {
    let mut e = claude("c", Some("p"), Kind::Prompt, 1_000);
    e.model = Some("claude-opus-5-5".into());
    let lines = tree_of(vec![e, at(Agent::Codex, "x", Some("q"), Kind::Prompt, 2_000)]);
    assert_eq!(lines[1].line(), "  ✻ claude · ● trabajando · <1 min");
    assert_eq!(lines[3].line(), "  ⬡ codex · ● trabajando · <1 min");
}

// ---------- the styled lines (the text is the model's) ----------

#[test]
fn the_dual_identity_is_styled_rose_bold_then_the_provider_colour() {
    let lines = tree_of(vec![gentle(claude("g", Some("p"), Kind::Prompt, 1_000), Some("claude-opus-5-5"))]);
    let line = lines[1].spans(false);
    assert_eq!(plain(&line), format!("  {}", lines[1].line()));
    assert_eq!(style_of(&line, "❀ gentle-shell"), Style::new().fg(ROSE).add_modifier(Modifier::BOLD));
    assert_eq!(style_of(&line, "[✻ claude-opus-5-5]"), Style::new().fg(TERRACOTTA).add_modifier(Modifier::BOLD));
    assert_eq!(style_of(&line, "● trabajando").fg, Some(theme::EMERALD));
}

#[test]
fn the_provider_colours_of_the_other_families() {
    let table = [
        (Agent::Codex, "gpt-5.5", "[⬡ gpt-5.5]", Color::Rgb(66, 214, 166)),
        (Agent::Agy, "gemini-3-pro", "[✦ gemini-3-pro]", Color::Rgb(187, 150, 255)),
        (Agent::Deepseek, "deepseek-v4", "[◈ deepseek-v4]", Color::Rgb(77, 107, 254)),
    ];
    for (agent, model, tag, color) in table {
        let lines = tree_of(vec![gentle(at(agent, "g", Some("p"), Kind::Prompt, 1_000), Some(model))]);
        assert_eq!(style_of(&lines[1].spans(false), tag).fg, Some(color), "{tag}");
    }
}

#[test]
fn a_single_identity_session_and_a_sub_agent_are_bold_in_their_own_brand_colour() {
    let lines = tree_of(vec![claude("c", Some("p"), Kind::Prompt, 9_000), child_of(claude("kid", Some("p"), Kind::TurnEnd, 1_000), "c")]);
    let top = lines[1].spans(false);
    assert_eq!(style_of(&top, "✻ claude"), Style::new().fg(TERRACOTTA).add_modifier(Modifier::BOLD));
    let sub = lines[2].spans(false);
    assert_eq!(plain(&sub), "    └─ ✻ subagente · ○ en reposo · <1 min");
    assert_eq!(style_of(&sub, "✻ subagente"), Style::new().fg(TERRACOTTA).add_modifier(Modifier::BOLD));
    assert_eq!(style_of(&sub, "○ en reposo").fg, Some(theme::MUTED));
    assert_eq!(style_of(&sub, "  └─ ").fg, Some(theme::MUTED), "the connector is quiet");
}

#[test]
fn headers_and_the_selected_line_are_styled_without_changing_their_text() {
    let lines = tree_of(vec![claude("c", Some("p"), Kind::Prompt, 1_000)]);
    let header = lines[0].spans(false);
    assert_eq!(plain(&header), format!("  {}", lines[0].line()));
    assert!(style_of(&header, "p").add_modifier.contains(Modifier::BOLD));
    assert_eq!(style_of(&header, "1 activo").fg, Some(theme::EMERALD), "what is active reads emerald");
    assert_eq!(style_of(&header, " (").fg, Some(theme::MUTED));
    let selected = lines[1].spans(true);
    assert_eq!(plain(&selected), format!("❯ {}", lines[1].line()));
    assert_eq!(selected.spans[0].style, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD));
    assert_eq!(selected.style, Style::new().bg(theme::SELECTED_BG));
    assert_eq!(plain(&lines[0].spans(true)), format!("❯ {}", lines[0].line()));
    // On the tinted row the secondary text is one step lighter, so it stays readable (theme: contrast).
    assert_eq!(style_of(&selected, " · ").fg, Some(theme::NEUTRAL));
    assert_eq!(style_of(&lines[1].spans(false), " · ").fg, Some(theme::MUTED));
}

// ---------- the project summary shown in the detail ----------

#[test]
fn the_summary_of_a_group_is_fixed_copy_with_its_counts() {
    let lines = tree_of(vec![
        claude("a", Some(PROJECT), Kind::Prompt, 1_000),
        claude("b", Some(PROJECT), Kind::TurnEnd, 2_000),
        child_of(claude("kid", Some(PROJECT), Kind::Prompt, 3_000), "a"),
    ]);
    assert_eq!(
        lines[0].summary().unwrap(),
        vec![
            "proyecto: agent-radar".to_string(),
            "sesiones: 3".to_string(),
            "activos: 2".to_string(),
            "en reposo: 1".to_string(),
            "selecciona una sesión para ver su detalle".to_string(),
        ]
    );
    assert!(lines[1].summary().is_none());
}

// ---------- sub-agent connectors (S26) ----------

#[test]
fn sub_agents_hang_from_their_parent_with_a_tee_and_the_last_one_closes_the_branch() {
    // S26: «sangrías limpias para sub-agentes (`├─`, `└─`)». The radar lists each sub-agent right under its parent.
    let lines = tree_of(vec![
        claude("top", Some("p"), Kind::Prompt, 50_000),
        child_of(claude("a", Some("p"), Kind::Prompt, 40_000), "top"),
        child_of(claude("b", Some("p"), Kind::Prompt, 30_000), "top"),
        child_of(claude("deep", Some("p"), Kind::Prompt, 20_000), "b"),
        claude("other", Some("p"), Kind::Prompt, 90_000),
    ]);
    let connectors: Vec<String> = texts(&lines).into_iter().map(|l| l.split('✻').next().unwrap().to_owned()).collect();
    let by_id: Vec<(&str, &str)> = lines.iter().map(TreeLine::id).zip(connectors.iter().map(String::as_str)).skip(1).collect();
    let of = |id: &str| by_id.iter().find(|(i, _)| *i == id).unwrap_or_else(|| panic!("{id} in {by_id:?}")).1;
    assert_eq!(of("top"), "  ", "a root session has no connector");
    assert_eq!(of("other"), "  ");
    // `top` has two sub-agents: the first one has a sibling after it, the second one closes the branch.
    let (first, second) = if lines.iter().position(|l| l.id() == "a") < lines.iter().position(|l| l.id() == "b") { ("a", "b") } else { ("b", "a") };
    assert_eq!(of(first), "  ├─ ");
    assert_eq!(of(second), "  └─ ");
    // A sub-agent of a sub-agent is one level deeper and, alone, closes its own branch.
    assert_eq!(of("deep"), "    └─ ");
}

// ---------- only the projects with an active session (tui-remodel S5) ----------

#[test]
fn a_project_is_listed_only_while_one_of_its_sessions_is_active_and_then_whole() {
    // S5: «Si un proyecto no tiene una sesion activa de cualquier agente, no tiene sentido mostrar el proyecto.»
    const MINUTE: u64 = 60_000;
    let rows = rows_of(vec![
        // `live`: one session works and another rests since long ago; both stay, the project has an active session.
        claude("works", Some("C:/work/live"), Kind::Prompt, 2 * MINUTE),
        claude("rests", Some("C:/work/live"), Kind::TurnEnd, 50 * MINUTE),
        // `asleep`: everything rests since more than 30 min.
        claude("old", Some("C:/work/asleep"), Kind::TurnEnd, 45 * MINUTE),
        // `kid`: the session rests since long ago but its sub-agent still works, in a folder of its own.
        claude("parent", Some("C:/work/kid"), Kind::TurnEnd, 40 * MINUTE),
        child_of(claude("child", Some("C:/elsewhere"), Kind::Prompt, MINUTE), "parent"),
    ]);
    let kept = in_active_projects(&rows, &[], crate::tui::radar::keeps_project);
    let mut ids: Vec<&str> = kept.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["child", "parent", "rests", "works"]);
    // The rows keep their order and their content: the tree of what is kept is the tree without the hidden project.
    let headers: Vec<String> = tree(&kept, &HashSet::new()).iter().filter(|l| l.is_header()).map(|l| l.line()).collect();
    assert_eq!(headers.len(), 2, "{headers:?}");
    assert!(headers.iter().all(|h| !h.contains("asleep")), "{headers:?}");
    // Nothing active anywhere: nothing is listed.
    assert!(in_active_projects(&rows, &[], |_| false).is_empty());
    // A known mission worktree counts for its source project's header (one group, one decision).
    let worktree = "C:/work/asleep-worktrees/mission";
    let with_mission = rows_of(vec![claude("old", Some("C:/work/asleep"), Kind::TurnEnd, 45 * MINUTE), claude("mission", Some(worktree), Kind::Prompt, MINUTE)]);
    let mapping = vec![(worktree.to_owned(), "C:/work/asleep".to_owned())];
    assert_eq!(in_active_projects(&with_mission, &mapping, crate::tui::radar::keeps_project).len(), 2);
    assert_eq!(in_active_projects(&with_mission, &[], crate::tui::radar::keeps_project).len(), 1);
}
