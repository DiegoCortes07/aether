//! Which already-observed work belongs in this turn's prompt. This is not an access check:
//! tools, code targets, action guards and the underlying Radar snapshot keep their full inputs.
use super::{context::work_state, prefetch, session_question, snapshot};
use crate::assistant::{self, SessionRow};
use crate::persistence::{Memory, ProjectMemory};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

pub(super) enum Ambient {
    Overview,
    Topic { sessions: HashSet<String>, projects: BTreeSet<String> },
}

impl Ambient {
    pub(super) fn for_turn(
        user: &str,
        anchor: Option<&str>,
        named_folder: Option<&Path>,
        rows: &[SessionRow],
        snapshot: &snapshot::Data,
    ) -> Self {
        let lower = user.to_lowercase();
        let words: HashSet<_> = lower.split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '#' | ':'))
            .map(|w| w.trim_end_matches(['.', ':'])).filter(|s| !s.is_empty()).collect();
        if ["todos los agentes", "todas las sesiones", "todos mis agentes", "all agents", "all sessions"]
            .iter().any(|phrase| lower.contains(phrase)) && named_folder.is_none() {
            return Self::Overview;
        }
        let mut sessions: HashSet<String> = anchor
            .filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
            .map(str::to_owned).into_iter().collect();
        let mut projects = BTreeSet::new();
        let tags: HashSet<_> = words.iter().filter_map(|s| s.strip_prefix('#')).filter(|s| !s.is_empty()).collect();
        // A short tag may collide. Show all matching candidates; never turn the match into a selection.
        for row in rows {
            if (!tags.is_empty() && (tags.contains(assistant::short_session(&row.id).to_lowercase().as_str())
                || tags.contains(row.id.to_lowercase().as_str())))
                || (row.id.len() >= 6 && words.contains(row.id.to_lowercase().as_str())) {
                sessions.insert(row.id.clone());
            }
        }
        if sessions.is_empty() && tags.is_empty() {
            if let Some(path) = named_folder {
                projects.insert(assistant::norm(&path.to_string_lossy()));
            }
            for row in rows {
                let Some(path) = &row.project else { continue };
                let key = assistant::norm(path);
                if projects.contains(&key) || words.contains(assistant::base_name(path).to_lowercase().as_str()) {
                    projects.insert(key);
                    sessions.insert(row.id.clone());
                }
            }
        }
        if sessions.is_empty() && projects.is_empty() {
            let q = work_state::fold(user);
            if tags.is_empty() && (session_question(&q) || prefetch::asks_about_an_agent(user)
                || ["radar", "terminal", "alertas", "permisos", "misiones", "mis proyectos", "proyectos activos",
                    "resumen general", "estado general", "como vamos", "como van", "que esta pasando",
                    "que hiciste", "auditoria", "activity", "overview", "all projects", "what did you do"]
                    .iter().any(|term| q.contains(term))
                || words.iter().any(|w| w.starts_with("t-"))) {
                return Self::Overview;
            }
            return Self::Topic { sessions, projects };
        }
        // Keep parent/child context even when a child has no project. Bound expansion as before,
        // counting distinct relatives instead of letting one noisy session spend the whole limit.
        let limit = sessions.len().saturating_add(32);
        let links: Vec<_> = rows.iter().filter_map(|r| r.parent.as_ref().map(|p| (&r.id, p)))
            .chain(snapshot.links.iter().map(|(child, parent)| (child, parent))).collect();
        loop {
            let before = sessions.len();
            for &(child, parent) in &links {
                if sessions.len() >= limit { break; }
                if sessions.contains(child) { sessions.insert(parent.clone()); }
                if sessions.contains(parent) { sessions.insert(child.clone()); }
            }
            if sessions.len() == before { break; }
        }
        for row in rows.iter().filter(|r| sessions.contains(&r.id)) {
            if let Some(path) = &row.project {
                projects.insert(assistant::norm(path));
            }
        }
        Self::Topic { sessions, projects }
    }

    pub(super) fn overview(&self) -> bool { matches!(self, Self::Overview) }
    pub(super) fn has_detail(&self) -> bool {
        !matches!(self, Self::Topic { sessions, .. } if sessions.is_empty())
    }
    pub(super) fn includes(&self, id: &str) -> bool {
        match self { Self::Overview => true, Self::Topic { sessions, .. } => sessions.contains(id) }
    }
    pub(super) fn includes_project(&self, path: &str) -> bool {
        match self { Self::Overview => true, Self::Topic { projects, .. } => projects.contains(&assistant::norm(path)) }
    }
    pub(super) fn memories(&self, db: &Memory) -> Vec<ProjectMemory> {
        match self {
            Self::Overview => db.top_projects(3),
            Self::Topic { projects, .. } => projects.iter().take(3).filter_map(|key| db.project(key)).collect(),
        }
    }
}
