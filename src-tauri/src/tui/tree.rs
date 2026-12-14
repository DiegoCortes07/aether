//! Project tree of the radar (T12a; S20 item 2, S13, S14): the radar rows regrouped under their project. Pure: rows
//! in, lines out. The classification stays `assistant::session_rows` (through `radar::radar_rows`, S13); the tree only
//! regroups and counts it, it never reads an event.
//!
//! The radar panel draws these lines as an aligned list (`roster.rs`, tui-remodel S1): the lines, their order and their
//! ids are what is selected, folded and clicked, and `line()` stays the text model the board compares to decide
//! whether the screen changed. The tree below is that model as text; `spans` is its old drawing, kept for the tests.
//!
//! ```text
//! ▼ agent-radar (2 activos · 1 en reposo)        header, expanded
//!   ❀ gentle-shell · [✻ claude] · ● trabajando · 5 min
//!   ├─ ✻ subagente · ● trabajando · 18 min      sub-agent under its parent
//!   └─ ⬡ subagente · ○ en reposo · 20 min       the last one of its parent closes the branch
//! ▶ hackamine2026 (1 activo)                     header, collapsed: its sessions are hidden
//! ```
//!
//! Decisions (S20 leaves them open):
//! - Counters. «activos» = every listed session whose `session_rows` state is not `idle` (working, running-tool,
//!   waiting-permission, error: they are open and doing or needing something); «en reposo» = `idle`. Sub-agents count
//!   as agents. `ended` never reaches the radar (radar.rs lists live sessions only). A zero part is omitted;
//!   «1 activo»/«N activos», «en reposo» does not change with the number. Collapsed groups count everything they hide.
//! - Group = the project path of the row (`SessionRow.project`), except known Aether mission worktrees use their
//!   in-memory source repository for the header only; a sub-agent stays in the group of its parent even if
//!   its own project differs. Rows without a (non-blank) project go under the fixed group «sin proyecto».
//! - Listed projects (tui-remodel S5). A project is on the radar only while one of its sessions is active
//!   (`in_active_projects`, with `radar::keeps_project`): the board drops the rows of every other one before the tree is
//!   built, so the tree, the counts and the keys only ever see listed projects.
//! - Order: groups by their most recent activity (the smallest age among their rows), ties by first appearance; inside
//!   a group the radar's own order (newest root first, each sub-agent right under its parent).
//! - Lines. A session line is the radar text without the project (the header says it) and with the state glyph:
//!   `❀ gentle-shell · [✻ claude-opus-5-5] · ● trabajando · 5 min` for a Gentle Shell session (rose, then the real
//!   provider and model, S20 item 1; `theme::provider_tag`), `✻ claude · ● trabajando · 5 min` for any other, and
//!   `├─ ✻ subagente · ● trabajando · 18 min` for a sub-agent (its own provider's icon, no model), drawn under its
//!   parent's icon with `├─` and, for the last sub-agent of that parent, `└─` (S26). Ages keep the radar's «N min»
//!   words. Text-only `line()`; `spans(selected)` adds the `❯ `/`  ` gutter and the style, and removing the gutter
//!   gives back `line()` (a header's `line()` has no indent, its spans start after the gutter).
//! - Ids. A session line's id is its session id; a header's is `header_id(project)`, the project key behind a private
//!   prefix so it can never equal a session id. The collapsed set holds header ids.
use super::radar::{age_text, clean, RadarRow, RECENT_REST_MS};
use super::theme;
use crate::assistant::base_name;
use ratatui::style::Color;
#[cfg(test)]
use ratatui::style::{Modifier, Style};
#[cfg(test)]
use ratatui::text::{Line, Span};
use std::collections::HashSet;

#[cfg(test)]
mod tests;

const MAX_FIELD: usize = 40;
/// The gutter of the selected line.
pub(super) const CURSOR: &str = "❯ ";
/// The group of the sessions with no project.
const NO_PROJECT: &str = "sin proyecto";
/// Prefix of a header id; a control character, so no session id starts with it.
const HEADER_PREFIX: &str = "\u{1}project:";
const SECTION_PREFIX: &str = "\u{1}section:";

/// The id of the header of a project (`None`: the «sin proyecto» group).
pub(super) fn header_id(project: Option<&str>) -> String {
    format!("{HEADER_PREFIX}{}", project.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SectionKind { Finished, Recent }

impl SectionKind {
    pub(super) fn label(self) -> &'static str {
        match self { SectionKind::Finished => "Terminados", SectionKind::Recent => "Recientes" }
    }
    fn key(self) -> &'static str {
        match self { SectionKind::Finished => "finished", SectionKind::Recent => "recent" }
    }
}

/// A section's stable id is distinct from project headings and session ids.
pub(super) fn section_id(project_id: &str, kind: SectionKind) -> String {
    format!("{SECTION_PREFIX}{project_id}:{}", kind.key())
}

pub(super) fn is_header_id(id: &str) -> bool {
    id.starts_with(HEADER_PREFIX)
}

/// Observed non-idle session states count as active; host process facts alone
/// establish neither work nor rest.
pub(super) fn is_active(state: &str) -> bool {
    !matches!(state, "idle" | "interrupted" | "host-alive" | "host-exited" | "host-stale")
}

/// Whether a `session_rows` state is work in progress: `working` or `running-tool`.
pub(super) fn is_working(state: &str) -> bool {
    matches!(state, "working" | "running-tool")
}

/// Whether a radar row needs the user (tui-constelacion S1, S2): it waits for a permission or for the answer to a question
/// it asked, at any depth (nothing moves until it is answered), or it is a session that ended in an error. A failed
/// sub-agent is its parent's business: the radar marks it, but it is not an alert of its own.
pub(super) fn needs_user(row: &RadarRow) -> bool {
    matches!(row.state, "waiting-permission" | "waiting-answer") || (row.state == "error" && row.depth == 0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TreeLine {
    /// `sessions`: the root sessions of the group (a sub-agent is part of its session), what a folded constellation says it hides.
    Header { id: String, name: String, collapsed: bool, active: usize, resting: usize, sessions: usize },
    /// A collapsible display category under a project, containing only real session rows.
    Section { id: String, project_id: String, kind: SectionKind, collapsed: bool, sessions: usize },
    /// `last`: no later sub-agent of the same parent follows (it closes the branch with `└─`); false for a root session.
    Session { row: RadarRow, last: bool },
}

fn counters(active: usize, resting: usize) -> String {
    let mut parts = Vec::new();
    if active > 0 {
        parts.push(format!("{active} {}", if active == 1 { "activo" } else { "activos" }));
    }
    if resting > 0 {
        parts.push(format!("{resting} en reposo"));
    }
    parts.join(" · ")
}

/// The identity part of a session line.
#[cfg_attr(not(test), allow(dead_code))] // the colours are read by `spans`, which only the tests draw since the radar is drawn by `roster.rs`
struct Who {
    /// `❀ gentle-shell`, `✻ claude` or `✻ subagente`, in `color`.
    text: String,
    color: Color,
    /// The `[✻ claude-opus-5-5]` of a Gentle Shell session, in the provider's colour.
    tag: Option<(String, Color)>,
}

/// Indent (with the `├─ ` or `└─ ` of a sub-agent, under its parent's icon) and the identity of a session line.
fn session_parts(row: &RadarRow, last: bool) -> (String, Who) {
    if row.depth > 0 {
        let who = theme::identity(&row.agent);
        let indent = format!("{}{} ", " ".repeat(2 * row.depth), if last { "└─" } else { "├─" });
        return (indent, Who { text: format!("{} subagente", who.icon), color: who.color, tag: None });
    }
    let who = theme::identity_of(&row.agent, row.source.as_deref());
    let name = clean(theme::display_name(&row.agent, row.source.as_deref()), MAX_FIELD);
    let text = format!("{} {name}", who.icon);
    if row.source.as_deref() != Some("gentle-shell") {
        return ("  ".to_string(), Who { text, color: who.color, tag: None });
    }
    let (provider, label) = theme::provider_tag(&row.agent, row.model.as_deref());
    let tag = format!("[{} {}]", provider.icon, clean(&label, MAX_FIELD));
    ("  ".to_string(), Who { text, color: who.color, tag: Some((tag, provider.color)) })
}

/// ` · <age>[ · N herramienta(s) abierta(s)]`.
fn age_and_tools(row: &RadarRow) -> String {
    let mut text = format!(" · {}", age_text(row.age_ms));
    match row.open_tools {
        0 => {}
        1 => text.push_str(" · 1 herramienta abierta"),
        n => text.push_str(&format!(" · {n} herramientas abiertas")),
    }
    text
}

impl TreeLine {
    pub(super) fn id(&self) -> &str {
        match self {
            TreeLine::Header { id, .. } => id,
            TreeLine::Section { id, .. } => id,
            TreeLine::Session { row, .. } => &row.id,
        }
    }

    /// The project id for either a project header or one of its sections; sessions have no header identity.
    pub(super) fn project_id(&self) -> Option<&str> {
        match self {
            TreeLine::Header { id, .. } => Some(id),
            TreeLine::Section { project_id, .. } => Some(project_id),
            TreeLine::Session { .. } => None,
        }
    }

    pub(super) fn is_header(&self) -> bool {
        matches!(self, TreeLine::Header { .. } | TreeLine::Section { .. })
    }

    pub(super) fn is_project_header(&self) -> bool {
        matches!(self, TreeLine::Header { .. })
    }

    /// The model's text of the line: no gutter, no style.
    pub(super) fn line(&self) -> String {
        match self {
            TreeLine::Header { name, collapsed, active, resting, .. } => {
                format!("{} {name} ({})", if *collapsed { "▶" } else { "▼" }, counters(*active, *resting))
            }
            TreeLine::Section { kind, collapsed, sessions, .. } => {
                format!("{} {} ({} {})", if *collapsed { "▶" } else { "▼" }, kind.label(), sessions, if *sessions == 1 { "sesión" } else { "sesiones" })
            }
            TreeLine::Session { row, last } => {
                let (indent, who) = session_parts(row, *last);
                let tag = who.tag.map(|(t, _)| format!(" · {t}")).unwrap_or_default();
                let (glyph, _) = theme::state_glyph(row.state);
                format!("{indent}{}{tag} · {glyph} {}{}", who.text, row.word, age_and_tools(row))
            }
        }
    }

    /// The fixed project summary the detail shows while a header is selected; `None` for a session line.
    pub(super) fn summary(&self) -> Option<Vec<String>> {
        if let TreeLine::Section { kind, sessions, .. } = self {
            return Some(vec![format!("grupo: {}", kind.label()), format!("sesiones: {sessions}"), "selecciona el encabezado para plegar o desplegar".to_owned()]);
        }
        let TreeLine::Header { name, active, resting, .. } = self else { return None };
        let mut lines = vec![format!("proyecto: {name}"), format!("sesiones: {}", active + resting)];
        if *active > 0 {
            lines.push(format!("activos: {active}"));
        }
        if *resting > 0 {
            lines.push(format!("en reposo: {resting}"));
        }
        lines.push("selecciona una sesión para ver su detalle".to_string());
        Some(lines)
    }

    /// The line as drawn: a `❯ ` (bright cyan, bold) or two-space gutter, then `line()` styled: the project name bold
    /// with its active count in emerald, a session's name in its brand colour, its state in the state's colour, and the
    /// connectors, separators and ages muted. The selected line has the tinted background across the row (never REVERSED).
    #[cfg(test)] // the radar panel draws the list of `roster.rs` (tui-remodel S1); this stays as the S20 reference the tests pin
    pub(super) fn spans(&self, selected: bool) -> Line<'static> {
        // Secondary text: muted, and one step lighter on the tinted background of the selected row so it stays readable.
        let muted = Style::new().fg(if selected { theme::NEUTRAL } else { theme::MUTED });
        let gutter = if selected { Span::styled(CURSOR, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") };
        let mut spans = vec![gutter];
        match self {
            TreeLine::Header { name, collapsed, active, resting, .. } => {
                spans.push(Span::styled(if *collapsed { "▶ " } else { "▼ " }, muted));
                spans.push(Span::styled(name.clone(), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)));
                spans.push(Span::styled(" (", muted));
                let text = counters(*active, *resting);
                // «N activos» is the first part whenever anything is active.
                match text.split_once(" · ").filter(|_| *active > 0) {
                    Some((working, resting)) => {
                        spans.push(Span::styled(working.to_owned(), Style::new().fg(theme::EMERALD)));
                        spans.push(Span::styled(format!(" · {resting}"), muted));
                    }
                    None => spans.push(Span::styled(text, if *active > 0 { Style::new().fg(theme::EMERALD) } else { muted })),
                }
                spans.push(Span::styled(")", muted));
            }
            TreeLine::Section { kind, collapsed, sessions, .. } => {
                spans.push(Span::styled(if *collapsed { "▶ " } else { "▼ " }, muted));
                spans.push(Span::styled(kind.label(), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)));
                spans.push(Span::styled(format!(" ({} {})", sessions, if *sessions == 1 { "sesión" } else { "sesiones" }), muted));
            }
            TreeLine::Session { row, last } => {
                let (indent, who) = session_parts(row, *last);
                let (glyph, state_color) = theme::state_glyph(row.state);
                spans.push(Span::styled(indent, muted));
                spans.push(Span::styled(who.text, Style::new().fg(who.color).add_modifier(Modifier::BOLD)));
                if let Some((tag, color)) = who.tag {
                    spans.push(Span::styled(" · ", muted));
                    spans.push(Span::styled(tag, Style::new().fg(color).add_modifier(Modifier::BOLD)));
                }
                spans.push(Span::styled(" · ", muted));
                spans.push(Span::styled(format!("{glyph} {}", row.word), Style::new().fg(state_color)));
                spans.push(Span::styled(age_and_tools(row), muted));
            }
        }
        let line = Line::from(spans);
        if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
    }
}

/// The group a row belongs to and the name drawn for it: the project path, or none for a blank one.
fn project_of(row: &RadarRow, missions: &[(String, String)]) -> Option<(String, String)> {
    let actual = row.project.as_deref()?;
    // Exact path identity only: no basename heuristic, ancestor adoption or filesystem resolution.
    // Windows reporters may differ in separator, drive case or verbatim prefix.
    fn identity(path: &str) -> String {
        let normalized = crate::assistant::norm(path);
        normalized.strip_prefix("//?/").unwrap_or(&normalized).to_owned()
    }
    let key = identity(actual);
    let mapped = missions.iter().find(|(worktree, repo)| identity(worktree) == key || identity(repo) == key)
        .map(|(_, repo)| repo.as_str());
    let path = mapped.unwrap_or(actual);
    let name = clean(base_name(path), MAX_FIELD);
    (!name.is_empty()).then(|| (mapped.map_or_else(|| actual.to_owned(), identity), name))
}

/// The radar rows (already in radar order) as the visible tree lines: groups ordered by their newest activity, a
/// header per group, then its sessions unless the group's header id is in `collapsed`.
#[cfg(test)]
pub(super) fn tree(rows: &[RadarRow], collapsed: &HashSet<String>) -> Vec<TreeLine> {
    tree_grouped(rows, collapsed, &[])
}

/// The project each row is listed under, as its header id and the name drawn for it: a root session's own, a
/// sub-agent's parent's, whatever its own project says.
fn projects(rows: &[RadarRow], missions: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::with_capacity(rows.len());
    // The last row at each depth: a sub-agent follows its parent.
    let mut stack: Vec<usize> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let project = match row.depth.checked_sub(1).and_then(|d| stack.get(d).copied()) {
            Some(parent) => out[parent].clone(),
            None => match project_of(row, missions) {
                Some((path, name)) => (header_id(Some(&path)), name),
                None => (header_id(None), NO_PROJECT.to_string()),
            },
        };
        stack.truncate(row.depth);
        stack.push(at);
        out.push(project);
    }
    out
}

/// The rows of the projects that have an active session (tui-remodel S5), in their order: a project is listed only
/// while `active` holds for one of its rows, a sub-agent included, and then with every row it has. What an active
/// session is, is the caller's (`radar::keeps_project`, and a hosted terminal that is alive).
pub(super) fn in_active_projects(rows: &[RadarRow], missions: &[(String, String)], active: impl Fn(&RadarRow) -> bool) -> Vec<RadarRow> {
    let projects = projects(rows, missions);
    let kept: HashSet<&str> = rows.iter().zip(&projects).filter(|(row, _)| active(row)).map(|(_, (id, _))| id.as_str()).collect();
    rows.iter().zip(&projects).filter(|(_, (id, _))| kept.contains(id.as_str())).map(|(row, _)| row.clone()).collect()
}

/// Trusted mission worktree/source pairs affect headers only, never the session rows.
pub(super) fn tree_grouped(rows: &[RadarRow], collapsed: &HashSet<String>, missions: &[(String, String)]) -> Vec<TreeLine> {
    struct Group<'a> {
        id: String,
        name: String,
        rows: Vec<&'a RadarRow>,
    }
    let mut groups: Vec<Group> = Vec::new();
    for (row, (id, name)) in rows.iter().zip(projects(rows, missions)) {
        let at = match groups.iter().position(|g| g.id == id) {
            Some(at) => at,
            None => {
                groups.push(Group { id, name, rows: Vec::new() });
                groups.len() - 1
            }
        };
        groups[at].rows.push(row);
    }
    // Classic keeps the original activity ordering; Riel moves projects with attention ahead of other projects.
    // Stable ties keep the order the groups first appeared in.
    let rail = super::interface::rail();
    groups.sort_by_key(|g| (rail && !g.rows.iter().any(|row| needs_user(row)), g.rows.iter().map(|r| r.age_ms).min().unwrap_or(u64::MAX)));
    let mut lines = Vec::new();
    for g in groups {
        let active = g.rows.iter().filter(|r| is_active(r.state)).count();
        let project_collapsed = collapsed.contains(&g.id);
        let sessions = g.rows.iter().filter(|r| r.depth == 0).count();
        lines.push(TreeLine::Header { id: g.id.clone(), name: g.name, collapsed: project_collapsed, active, resting: g.rows.iter().filter(|r| r.state == "idle").count(), sessions });
        if !project_collapsed {
            let mut families: Vec<Vec<&RadarRow>> = Vec::new();
            for row in &g.rows {
                if row.depth == 0 || families.is_empty() { families.push(Vec::new()); }
                families.last_mut().expect("the first tree row starts a family").push(row);
            }
            // Classic keeps the radar's existing project and session ordering. The display sections and attention
            // promotion are an explicit Riel behavior, not a change to the shared keyboard/mouse index space.
            if !rail {
                append_families(&mut lines, families);
                continue;
            }
            // Keep parent/sub-agent branches contiguous while putting a family that needs the user's attention first.
            families.sort_by_key(|family| !family.iter().any(|row| needs_user(row)));
            let mut current = Vec::new();
            let mut finished = Vec::new();
            let mut recent = Vec::new();
            for family in families {
                let root = family.first().expect("a tree family has a row");
                if root.done {
                    finished.push(family);
                } else if root.age_ms < RECENT_REST_MS
                    && family.iter().all(|row| matches!(row.state, "idle" | "interrupted"))
                {
                    recent.push(family);
                } else {
                    current.push(family);
                }
            }
            append_families(&mut lines, current);
            append_section(&mut lines, &mut finished, &g.id, SectionKind::Finished, collapsed);
            append_section(&mut lines, &mut recent, &g.id, SectionKind::Recent, collapsed);
        }
    }
    lines
}

fn append_families(lines: &mut Vec<TreeLine>, families: Vec<Vec<&RadarRow>>) {
    let rows: Vec<&RadarRow> = families.into_iter().flatten().collect();
    for (i, row) in rows.iter().enumerate() {
        let sibling = rows[i + 1..].iter().find(|next| next.depth <= row.depth).is_some_and(|next| next.depth == row.depth);
        lines.push(TreeLine::Session { row: (*row).clone(), last: row.depth > 0 && !sibling });
    }
}

fn append_section(lines: &mut Vec<TreeLine>, families: &mut Vec<Vec<&RadarRow>>, project_id: &str, kind: SectionKind, collapsed_set: &HashSet<String>) {
    if families.is_empty() { return; }
    let id = section_id(project_id, kind);
    let collapsed = collapsed_set.contains(&id);
    let sessions = families.len();
    lines.push(TreeLine::Section { id, project_id: project_id.to_owned(), kind, collapsed, sessions });
    if !collapsed { append_families(lines, std::mem::take(families)); }
}
