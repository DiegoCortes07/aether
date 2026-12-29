//! A point-in-time local view. Keyboard actions go back through the normal command path.
use super::Panel;
use crate::{
    aether::cloud::{Project, Stage},
    tui::{chat::{tool_cell_clip, wrap_keeping_spaces}, commands::direct::{CloudAction, Direct}, keys::Question, theme},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};
use std::cell::Cell;
use crate::aether::visible_context::{UiSituation, ViewKind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Summary, Branches, Errors }

pub(super) struct View {
    projects: Vec<Project>,
    selected: usize,
    missing: Option<String>,
    tab: Tab,
    offset: Cell<usize>,
    end: Cell<usize>,
    /// Whether the last frame drew this view. Only then are the keys its own.
    shown: Cell<bool>,
    painted: Cell<Option<(usize, Tab)>>,
}

fn phase(p: &Project) -> &'static str {
    if p.pending.is_some() { return "Operation reserved"; }
    if !p.waiting.is_empty() { return "Waiting for agents"; }
    if !p.active() && !p.queue.is_empty() { return "Queued"; }
    match &p.batch {
        Some(b) if b.stage == Stage::Running && b.platforms.iter().any(|r| r.build == "in_progress") => "Building",
        Some(b) if b.stage == Stage::Running && b.platforms.iter().any(|r| r.test == "in_progress") => "Testing",
        Some(b) => b.stage.label(),
        None => "Idle",
    }
}

fn info(lines: &mut Vec<Line<'static>>, width: usize, color: Color, value: impl AsRef<str>) {
    for line in value.as_ref().split('\n') {
        for row in wrap_keeping_spaces(line, width) {
            lines.push(Line::styled(row, Style::default().fg(color)));
        }
    }
}

impl View {
    pub(super) fn new(projects: Vec<Project>, root: Option<&str>) -> Self {
        let mut projects: Vec<_> = projects.into_iter().filter(|p| p.enabled).collect();
        projects.sort_by(|a, b| a.root.cmp(&b.root));
        let found = root.and_then(|name| projects.iter().position(|p| {
            crate::assistant::norm(&p.root.to_string_lossy()) == crate::assistant::norm(name)
        }));
        Self {
            projects, selected: found.unwrap_or(0), missing: root.filter(|_| found.is_none()).map(str::to_owned),
            tab: Tab::Summary, offset: Cell::new(0), end: Cell::new(0), shown: Cell::new(false),
            painted: Cell::new(None),
        }
    }

    fn selected_root(&self) -> Option<String> {
        if self.missing.is_some() { return None; }
        Some(self.projects.get(self.selected)?.root.to_string_lossy().into_owned())
    }

    fn select(&mut self, tab: Tab) {
        self.tab = tab;
        self.offset.set(0);
    }

    fn move_by(&mut self, amount: isize) {
        self.selected = self.selected.saturating_add_signed(amount).min(self.projects.len().saturating_sub(1));
        self.offset.set(0);
    }

    fn details(&self, width: usize) -> Vec<Line<'static>> {
        let Some(p) = self.projects.get(self.selected) else { return vec![] };
        let mut rows = vec![];
        let mut show = |color, text: String| info(&mut rows, width, color, text);
        let profile = &p.profile;
        let b = p.batch.as_ref();
        let stage = b.map(|b| b.stage);
        show(theme::CYAN, format!("{}  →  {}", profile.repository, profile.target));
        show(theme::TEXT, phase(p).into());
        if let Some(reservation) = &p.pending { show(theme::AMBER, format!("Reserved: {reservation}")); }
        match self.tab {
            Tab::Summary => {
                let published = p.queue.iter().filter(|row| row.published).count();
                show(theme::MUTED, format!("Queue  {published}/{} published  ·  {} waiting", p.queue.len(), p.waiting.len()));
                if let Some(b) = b {
                    show(theme::TEXT, format!("\n{} · {} branches", b.title(), b.deliveries.len()));
                    show(theme::MUTED, format!("{} · {} corrections of {}", b.temporary(), b.fixes, profile.retries));
                    if let Some(sha) = &b.candidate { show(theme::TEXT, format!("Candidate  {sha}")); }
                    if let Some(run) = b.run { show(theme::MUTED, format!("Run #{run}")); }
                }
                show(theme::CYAN, "\nPlatform checks".into());
                for platform in &profile.platforms {
                    let result = b.and_then(|b| b.platforms.iter().find(|r| r.id == platform.id));
                    let status = match result {
                        Some(r) => format!("test {} · build {}{}", r.test, r.build,
                            r.artifact.map(|id| format!(" · artifact #{id}")).unwrap_or_default()),
                        None => "not observed".to_owned(),
                    };
                    show(theme::TEXT, format!("{:<10}  {status}", platform.id));
                }
                let fixer = match stage {
                    Some(Stage::Fix) => "correction requested locally · brief available",
                    Some(Stage::Escalated) => "stopped · needs owner",
                    _ => "no correction pending",
                };
                let review = match b.and_then(|b| b.approval.as_ref()) {
                    Some(vote) => format!("GitHub review #{} by {}", vote.id, vote.login),
                    None if stage == Some(Stage::Review) => "independent review pending".into(),
                    None => "no approval recorded".into(),
                };
                show(theme::TEXT, format!("\n{}  ·  {fixer}\n{}  ·  {review}", profile.fixer, profile.reviewer));
                if let Some(pr) = b.and_then(|b| b.pr) { show(theme::MUTED, format!("Review PR #{pr}")); }
                if b.is_some_and(|b| b.error.is_some()) { show(theme::AMBER, "See [e] Errors for details".into()); }
                if let Some(text) = &p.notice { show(theme::MUTED, format!("\n{text}")); }
                show(theme::MUTED, format!("\n{} · {:?} · control {}", p.root.display(), profile.local_policy, profile.control));
            }
            Tab::Branches => {
                if !p.waiting.is_empty() { show(theme::AMBER, format!("Waiting: {}", p.waiting.join(", "))); }
                if let Some(b) = b {
                    show(theme::MUTED, format!("Temporary  {}\nBase  {}\nControl  {}", b.temporary(), b.base, b.control));
                }
                let batch = b.map_or(&[][..], |b| b.deliveries.as_slice());
                for (label, deliveries) in [("Batch", batch), ("Local queue", p.queue.as_slice())] {
                    show(theme::CYAN, format!("\n{label}  ·  {}", deliveries.len()));
                    for d in deliveries {
                        let state = if d.published { "Published" } else { "Local only" };
                        show(theme::TEXT, format!("{}  ·  {state}\n{}\n{}", d.branch, d.sha, d.summary));
                        show(theme::MUTED, format!("Checked: {}\nPending at handoff: {}\n", d.checks.join(", "), d.pending.join(", ")));
                    }
                }
            }
            Tab::Errors => {
                if let Some(b) = b {
                    if let Some(run) = b.run {
                        show(theme::MUTED, format!("https://github.com/{}/actions/runs/{run}", profile.repository));
                    }
                    if let Some(pr) = b.pr {
                        show(theme::MUTED, format!("https://github.com/{}/pull/{pr}", profile.repository));
                    }
                }
                match b.and_then(|b| b.error.as_deref()) {
                    Some(error) => show(theme::AMBER, format!("\nUntrusted diagnostics\n{error}")),
                    None => show(theme::TEXT, "\nNo recorded failure. Missing evidence is not a pass.".into()),
                }
                if let Some(text) = &p.notice { show(theme::MUTED, format!("\nLast notice\n{text}")); }
            }
        }
        rows
    }

    /// The selected local snapshot, not a refresh, remote read, or approval.
    /// Keep redacted project basename, tab, phase, and redacted error; never keep a PR, branch list, log or full path.
    fn snapshot(&self) -> UiSituation {
        let mut view = UiSituation { view: Some(ViewKind::Integration), ..Default::default() };
        let Some(project) = self.projects.get(self.selected).filter(|_| self.missing.is_none()) else {
            view.blocker = Some("No enabled integration profile selected".into());
            return view;
        };
        let tab = match self.tab { Tab::Summary => "Status", Tab::Branches => "Branches", Tab::Errors => "Errors" };
        let project_name = crate::assistant::clean(&project.root.file_name().unwrap_or_default().to_string_lossy(), 48);
        view.focus = Some(if project_name.is_empty() {
            format!("{tab}: project {} of {}", self.selected + 1, self.projects.len())
        } else {
            format!("{tab}: {project_name} ({}/{})", self.selected + 1, self.projects.len())
        });
        view.status = Some(format!("Local snapshot ({tab}): {}", phase(project)));
        view.blocker = if !project.waiting.is_empty() {
            Some(format!("Waiting on {} agent(s)", project.waiting.len()))
        } else if project.pending.is_some() {
            Some("An operation is already reserved".into())
        } else if let Some(batch) = &project.batch {
            match batch.stage {
                Stage::Review if batch.approval.is_none() => Some("Independent review still pending".into()),
                Stage::Escalated => Some("Stopped: owner input required".into()),
                Stage::Fix => Some("A local correction has been requested".into()),
                _ => batch.error.as_deref().map(|err| {
                    let clean = crate::assistant::clean(err, 140);
                    if clean.is_empty() { "Failure recorded; see Errors for diagnostics".into() }
                    else { format!("Failure recorded: {clean}") }
                }),
            }
        } else { None };
        view.controls = vec!["Status / Branches / Errors".into(), "Refresh / Cancel".into()];
        view
    }

    fn render(&self, frame: &mut Frame, area: Rect) {
        self.painted.set(None);
        frame.render_widget(Clear, area);
        let footer = if area.width >= 70 {
            " ↑↓ select · PgUp/Dn scroll · r refresh · c cancel · Esc close "
        } else { " ↑↓ · r refresh · c cancel · Esc " };
        let outer = Block::default().title(" INTEGRATIONS  /  Local snapshot ").title_bottom(footer)
            .borders(Borders::ALL).border_style(Style::default().fg(theme::MUTED));
        let inner = outer.inner(area);
        frame.render_widget(outer, area);
        let message = if inner.width < 32 || inner.height < 5 {
            Some("Enlarge the terminal to view integrations. Esc closes this view.".into())
        } else if let Some(root) = &self.missing {
            Some(format!("No enabled profile for {root}. Close and use /integrations to list projects."))
        } else if self.projects.is_empty() {
            Some("No enabled projects. Ask Aether to enable external validation for a project first.".into())
        } else { None };
        if let Some(text) = message {
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), inner);
            return;
        }
        let right = if inner.width >= 75 {
            let panes = Layout::default().direction(Direction::Horizontal)
                .constraints([Constraint::Length(25), Constraint::Min(46)]).split(inner);
            let items = self.projects.iter().map(|p| {
                let name = p.root.file_name().unwrap_or_default().to_string_lossy();
                let count = p.batch.as_ref().filter(|_| p.active()).map_or(p.queue.len(), |b| b.deliveries.len());
                ListItem::new(vec![
                    Line::from(format!("{:<16}  {count:>2}", tool_cell_clip(&name, 16))),
                    Line::styled(tool_cell_clip(phase(p), 21), Style::default().fg(theme::MUTED)),
                ])
            });
            let mut state = ListState::default();
            state.select(Some(self.selected));
            let list = List::new(items).block(Block::default().title(" Projects     Branches ").borders(Borders::RIGHT))
                .highlight_symbol("› ").highlight_style(Style::default().fg(theme::CYAN).bg(theme::SELECTED_BG));
            frame.render_stateful_widget(list, panes[0], &mut state);
            panes[1]
        } else { inner };
        let panes = Layout::default().direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(1)]).split(right);
        let tabs = [(Tab::Summary, "[s] Status "), (Tab::Branches, "[b] Branches "), (Tab::Errors, "[e] Errors")];
        let mut spans: Vec<_> = tabs.iter().map(|(tab, label)| Span::styled(*label,
            Style::default().fg(if *tab == self.tab { theme::CYAN } else { theme::MUTED }))).collect();
        spans.push(Span::raw(format!("  {}/{}", self.selected + 1, self.projects.len())));
        frame.render_widget(Paragraph::new(Line::from(spans)), panes[0]);
        let lines = self.details(usize::from(panes[1].width));
        self.painted.set(Some((self.selected, self.tab)));
        let end = lines.len().saturating_sub(usize::from(panes[1].height));
        self.end.set(end);
        self.offset.set(self.offset.get().min(end));
        let body = lines.into_iter().skip(self.offset.get()).collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(body), panes[1]);
    }
}

impl Panel {
    /// The view that takes the conversation's place now. A question that waits is always seen: while one does, the
    /// conversation with its card is what is drawn, clicked and typed to, and the view comes back after it.
    fn integrations_view(&self) -> Option<&View> {
        self.integrations.as_ref().filter(|_| !self.question_waits() && self.question_keys() == Question::None)
    }

    /// Whether the conversation is covered, so nothing of it can be clicked or chosen.
    pub(super) fn integrations_cover(&self) -> bool { self.integrations_view().is_some() }

    /// A new frame starts: nothing is on it yet.
    pub(in crate::tui) fn integrations_frame(&self) {
        if let Some(view) = &self.integrations { view.shown.set(false); }
    }

    pub(in crate::tui) fn integrations_shown(&self) -> bool { self.integrations.as_ref().is_some_and(|view| view.shown.get()) }

    pub(in crate::tui) fn integrations_surface(&self) -> Option<UiSituation> {
        self.integrations_view().map(View::snapshot)
    }

    pub(in crate::tui) fn render_integrations(&self, frame: &mut Frame, area: Rect) -> bool {
        let Some(view) = self.integrations_view() else { return false };
        view.render(frame, area);
        view.shown.set(true);
        true
    }

    pub(in crate::tui) fn integrations_key(&mut self, key: KeyEvent) -> bool {
        if !self.integrations_shown() || !self.integrations_cover() { return false; }
        let Some(view) = self.integrations.as_mut() else { return false };
        if key.kind == KeyEventKind::Release { return true; }
        if !key.modifiers.is_empty() { return false; }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                let closed = (view.painted.get() == Some((view.selected, view.tab))).then(|| view.snapshot());
                self.integrations = None;
                if let Some(snapshot) = closed { self.remember_surface(snapshot); }
            }
            KeyCode::Up | KeyCode::Char('k') => view.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => view.move_by(1),
            KeyCode::Char('s') => view.select(Tab::Summary),
            KeyCode::Char('b') => view.select(Tab::Branches),
            KeyCode::Char('e') => view.select(Tab::Errors),
            KeyCode::PageUp => view.offset.set(view.offset.get().saturating_sub(8)),
            KeyCode::PageDown => view.offset.set((view.offset.get() + 8).min(view.end.get())),
            KeyCode::Char('r' | 'c') if key.kind == KeyEventKind::Press => {
                let Some(path) = view.selected_root() else { return true };
                let action = if key.code == KeyCode::Char('r') { CloudAction::Refresh } else { CloudAction::Cancel };
                self.integrations = None;
                self.direct_command(Direct::Integrations { action: Some(action), folder: Some(path) }, None);
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::cloud::Delivery;

    fn project(name: &str) -> Project {
        let profile = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap();
        Project::new(std::path::PathBuf::from(name), profile)
    }

    #[test]
    fn selection_is_scoped_to_enabled_projects_and_never_defaults_a_missing_request() {
        let mut off = project("hidden");
        off.enabled = false;
        let mut view = View::new(vec![project("two"), off, project("one")], None);
        assert_eq!(view.selected_root().as_deref(), Some("one"));
        view.move_by(1);
        assert_eq!(view.selected_root().as_deref(), Some("two"));
        assert!(View::new(vec![], None).selected_root().is_none());
        assert!(View::new(vec![project("one")], Some("other")).selected_root().is_none());
    }

    #[test]
    fn recent_surface_explains_a_hold_without_copying_deliveries_or_private_paths() {
        let mut p = project("private/one");
        p.waiting.push("a private branch".into());
        let view = View::new(vec![p], None);
        let facts = view.snapshot();
        assert!(facts.focus.as_deref().unwrap().contains("one"), "{facts:?}");
        assert!(facts.status.as_ref().unwrap().contains("Waiting for agents"));
        assert!(facts.status.as_ref().unwrap().contains("Status"));
        assert!(facts.blocker.is_some());
        assert!(!format!("{facts:?}").contains("private"));
    }

    #[test]
    fn snapshot_exposes_redacted_batch_error_and_active_tab() {
        let mut p = project("secret-dir/aether");
        p.batch = Some(crate::aether::cloud::Batch {
            id: "1".into(),
            stage: Stage::Running,
            base: "develop".into(),
            control: "main".into(),
            attempt: 1,
            revision: None,
            candidate: None,
            deliveries: vec![],
            run: None,
            pr: None,
            approval: None,
            platforms: vec![],
            fixes: 0,
            error: Some("CI failed: token=super-secret-token".into()),
        });
        let mut view = View::new(vec![p], None);
        view.select(Tab::Errors);
        let facts = view.snapshot();
        assert!(facts.focus.as_deref().unwrap().contains("Errors: aether"), "{facts:?}");
        assert!(facts.blocker.as_deref().unwrap().contains("CI failed"), "{facts:?}");
        assert!(!format!("{facts:?}").contains("super-secret-token"));
        assert!(!format!("{facts:?}").contains("secret-dir"));
    }

    #[test]
    fn local_and_published_tips_remain_distinct_from_external_evidence() {
        let mut p = project("sample");
        p.queue.push(Delivery { branch: "topic".into(), sha: "a".repeat(40), summary: "Summary".into(),
            checks: vec!["git show --check".into()], pending: vec!["external tests".into()], published: false });
        let mut view = View::new(vec![p], None);
        let lines = |view: &View| view.details(90).iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n");
        assert!(lines(&view).contains("0/1 published"));
        view.select(Tab::Branches);
        assert!(lines(&view).contains(&"a".repeat(40)));
        assert!(lines(&view).contains("Local only"));
        view.projects[0].queue[0].published = true;
        assert!(lines(&view).contains("Published"));
        view.select(Tab::Errors);
        assert!(lines(&view).contains("No recorded failure"));
    }
}
