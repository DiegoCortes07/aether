//! Which already-observed work belongs in this turn's prompt. This is not an access check:
//! tools, code targets, action guards and the underlying Radar snapshot keep their full inputs.
use super::{context::work_state, prefetch, research, snapshot, thread};
use crate::assistant::{self, SessionRow};
use crate::persistence::{Memory, ProjectMemory};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

const MAX_LIVE_RELATIVES: usize = 24;
const MAX_ENDED_RELATIVES: usize = 8;
pub(super) const MAX_PROJECT_MEMORIES: usize = 5;
const PROJECT_MEMORY_FETCH_LIMIT: usize = 64;

/// Generic folder basenames that appear constantly in ordinary prose and must never
/// pull a project into `Focused` unless preceded by an explicit folder cue or resolved
/// via `CodeTarget` (`Via::User`).
const GENERIC_BASENAMES: &[&str] = &[
    "app", "api", "web", "docs", "test", "src", "ui", "tui", "cli",
    "dev", "work", "main", "data", "code", "chat", "agent", "aether",
];

const FOLDER_CUES: &[&str] = &[
    "proyecto", "repo", "carpeta", "worktree", "project", "folder",
];

const AGENT_LOCATION_CUES: &[&str] = &[
    "agente en", "agentes en", "sesion en", "agent in", "agents in", "session in",
];

#[derive(Debug)]
pub(super) enum Ambient {
    Overview,
    Focused {
        sessions: HashSet<String>,
        projects: BTreeSet<String>,
    },
    Minimal,
}

fn folded_padded(folded: &str) -> String {
    let spaced: String = folded
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    format!(" {} ", spaced.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn token_padded(folded: &str) -> String {
    let spaced: String = folded
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { ' ' })
        .collect();
    let trimmed: Vec<&str> = spaced
        .split_whitespace()
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty())
        .collect();
    format!(" {} ", trimmed.join(" "))
}

/// True ONLY when the user explicitly refers to the currently selected Radar session/agent
/// via deictic cues (never ordinary prose).
pub(super) fn references_selected_session(user: &str) -> bool {
    let padded = folded_padded(&work_state::fold(user));
    const CUES: &[&str] = &[
        "este agente", "ese agente", "aquel agente",
        "esta sesion", "esa sesion", "aquella sesion",
        "este mismo agente", "ese mismo agente",
        "esta misma sesion", "esa misma sesion",
        "el seleccionado", "la seleccionada",
        "agente seleccionado", "sesion seleccionada",
        "el que seleccione", "la que seleccione",
        "el que tengo seleccionado", "la que tengo seleccionada",
        "this agent", "that agent", "this session", "that session",
        "selected agent", "selected session", "the selected",
    ];
    CUES.iter().any(|cue| padded.contains(&format!(" {cue} ")))
}

/// Explicit fleet / cross-project overview phrases (expects already-folded input from `work_state::fold`).
pub(super) fn asks_fleet_overview(folded: &str) -> bool {
    let padded = folded_padded(folded);
    const PHRASES: &[&str] = &[
        "todos los agentes", "todas las sesiones", "todos mis agentes", "todos los proyectos",
        "all agents", "all sessions", "all projects", "every agent",
        "mis proyectos", "proyectos activos", "en que proyectos", "active projects", "my projects",
        "que novedades", "que hay de nuevo", "what is new", "whats new", "novedades",
        "como vamos", "como van", "como estan los agentes", "que estan haciendo los agentes",
        "que hacen los agentes", "que agentes", "agentes activos", "sesiones activas",
        "resumen general", "estado general", "panorama general", "vista general", "overview",
        "que esta pasando", "what is happening", "radar",
        "que hiciste", "what did you do", "auditoria", "audit log",
        "alertas", "open alerts",
        "terminales", "hosted terminals", "open terminals",
        "misiones", "active missions",
        "permisos pendientes", "esperando permiso", "pidiendo permiso", "waiting permission",
    ];
    PHRASES.iter().any(|phrase| padded.contains(&format!(" {phrase} ")))
}

fn is_distinctive_basename(base_folded: &str) -> bool {
    !base_folded.is_empty()
        && !GENERIC_BASENAMES.contains(&base_folded)
        && (base_folded.chars().count() >= 5 || base_folded.contains(['-', '_']))
}

fn preceded_by_folder_cue(padded_tokens: &str, base_folded: &str) -> bool {
    if base_folded.is_empty() {
        return false;
    }
    FOLDER_CUES.iter().any(|cue| {
        padded_tokens.contains(&format!(" {cue} {base_folded} "))
            || padded_tokens.contains(&format!(" {cue} de {base_folded} "))
            || padded_tokens.contains(&format!(" {cue} del {base_folded} "))
    }) || AGENT_LOCATION_CUES.iter().any(|cue| {
        padded_tokens.contains(&format!(" {cue} {base_folded} "))
    })
}

fn matches_project_basename(padded_tokens: &str, words_folded: &HashSet<String>, path: &str) -> bool {
    let base = work_state::fold(assistant::base_name(path));
    let base = base.trim_matches('.');
    if base.is_empty() {
        return false;
    }
    preceded_by_folder_cue(padded_tokens, base)
        || (is_distinctive_basename(base) && words_folded.contains(base))
}

/// Sessions matching an explicitly named harness/agent in an agent-status query
/// (e.g. "¿Qué está haciendo Claude?" or "¿Cómo va Gentle Shell?"), never ordinary prose
/// and never explicit web searches about a CLI product.
fn named_harness_sessions(user: &str, padded_tokens: &str, rows: &[SessionRow]) -> HashSet<String> {
    if research::is_explicit_web_turn(user) || !prefetch::asks_about_an_agent(user) {
        return HashSet::new();
    }
    let has = |cue: &str| padded_tokens.contains(&format!(" {cue} "));
    let mut matched = HashSet::new();
    let mut add_matching = |pred: &dyn Fn(&SessionRow) -> bool| {
        for row in rows {
            if pred(row) {
                matched.insert(row.id.clone());
            }
        }
    };
    for source in ["claude", "codex", "pi", "agy", "opencode"] {
        let hit = thread::harness_words(source).iter().any(|w| has(w))
            || (source == "pi" && has("pi"))
            || (source == "opencode" && has("open code"));
        if !hit {
            continue;
        }
        match source {
            "pi" => add_matching(&|r| {
                r.source.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("gentle-shell") || s.eq_ignore_ascii_case("pi"))
            }),
            "opencode" => add_matching(&|r| {
                r.agent.eq_ignore_ascii_case("opencode")
                    || r.source.as_deref().is_some_and(|s| s.to_ascii_lowercase().contains("opencode"))
            }),
            other => add_matching(&|r| {
                r.agent.eq_ignore_ascii_case(other)
                    || r.source.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(other))
            }),
        }
    }
    for family in ["gemini", "deepseek"] {
        if has(family) {
            add_matching(&|r| {
                r.agent.eq_ignore_ascii_case(family)
                    || r.model.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains(family))
            });
        }
    }
    matched
}

impl Ambient {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn for_turn(
        user: &str,
        anchor: Option<&str>,
        named_folder: Option<&Path>,
        held_folder: Option<&Path>,
        goal_project: Option<&str>,
        rows: &[SessionRow],
        snapshot: &snapshot::Data,
        now: u64,
    ) -> Self {
        Self::for_turn_with_roots(user, anchor, named_folder, held_folder, goal_project, rows, &[], snapshot, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn for_turn_with_roots(
        user: &str,
        anchor: Option<&str>,
        named_folder: Option<&Path>,
        held_folder: Option<&Path>,
        goal_project: Option<&str>,
        rows: &[SessionRow],
        roots: &[String],
        snapshot: &snapshot::Data,
        now: u64,
    ) -> Self {
        let lower = user.to_lowercase();
        let folded = work_state::fold(user);
        let words: HashSet<&str> = lower
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '#' | ':'))
            .map(|w| w.trim_end_matches(['.', ':']))
            .filter(|s| !s.is_empty())
            .collect();
        let words_folded: HashSet<String> = folded
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '#' | ':'))
            .map(|w| w.trim_end_matches(['.', ':']))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let padded_tokens = token_padded(&folded);
        let tags: HashSet<&str> = words
            .iter()
            .filter_map(|s| s.strip_prefix('#'))
            .filter(|s| !s.is_empty())
            .collect();

        // Precompute explicit #tag / session ID matches and explicit folder matches so Step 1
        // knows whether a single folder or tag narrows the turn.
        let mut explicit_sessions = HashSet::new();
        for row in rows {
            if (!tags.is_empty()
                && (tags.contains(assistant::short_session(&row.id).to_lowercase().as_str())
                    || tags.contains(row.id.to_lowercase().as_str())))
                || (row.id.len() >= 6 && words.contains(row.id.to_lowercase().as_str()))
            {
                explicit_sessions.insert(row.id.clone());
            }
        }

        let mut explicit_projects = BTreeSet::new();
        if let Some(path) = named_folder {
            explicit_projects.insert(assistant::norm(&path.to_string_lossy()));
        }
        for row in rows {
            let Some(path) = &row.project else { continue };
            if matches_project_basename(&padded_tokens, &words_folded, path) {
                explicit_projects.insert(assistant::norm(path));
            }
        }
        for root in roots {
            if matches_project_basename(&padded_tokens, &words_folded, root) {
                explicit_projects.insert(assistant::norm(root));
            }
        }

        let narrowed_by_tag_or_id = !tags.is_empty() || !explicit_sessions.is_empty();
        let narrowed_by_single_folder = explicit_projects.len() == 1;
        let mentions_hosted_terminal = snapshot.terminals.iter().any(|t| {
            let reference = format!("t-{}", t.id).to_lowercase();
            words.contains(reference.as_str())
        });

        // (1) Explicit fleet/overview phrases when no single folder or tag narrows it -> Overview.
        // Never pull local fleet/audit context into an explicit web-search turn.
        if !research::is_explicit_web_turn(user)
            && !narrowed_by_tag_or_id
            && !narrowed_by_single_folder
            && (asks_fleet_overview(&folded) || mentions_hosted_terminal)
        {
            return Self::Overview;
        }

        // An explicit #tag that matches no observed session must not silently substitute another session or project.
        if !tags.is_empty() && explicit_sessions.is_empty() {
            return Self::Minimal;
        }

        // (2) Explicit #tag / session ID / guarded anchor -> Focused.
        let mut sessions = explicit_sessions;
        if let Some(id) = anchor.filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control)) {
            sessions.insert(id.to_owned());
        }
        if !sessions.is_empty() {
            return Self::expand_focused(sessions, BTreeSet::new(), rows, snapshot, now);
        }

        // (3) Explicit `named_folder` (`Via::User`) or cued / distinctive basename match -> Focused.
        if !explicit_projects.is_empty() {
            let mut folder_sessions = HashSet::new();
            for row in rows {
                if let Some(path) = &row.project {
                    if explicit_projects.contains(&assistant::norm(path)) {
                        folder_sessions.insert(row.id.clone());
                    }
                }
            }
            return Self::expand_focused(folder_sessions, explicit_projects, rows, snapshot, now);
        }

        // Explicit named harness/agent status query (e.g. "¿Qué está haciendo Claude?") -> Focused on that harness.
        let harness_sessions = named_harness_sessions(user, &padded_tokens, rows);
        if !harness_sessions.is_empty() {
            return Self::expand_focused(harness_sessions, BTreeSet::new(), rows, snapshot, now);
        }

        // (4) Active `goal_project` or `held_folder` (`Via::Thread`) -> Focused (project Mental Desk).
        let desk_project = goal_project
            .filter(|s| !s.is_empty())
            .map(assistant::norm)
            .or_else(|| held_folder.map(|p| assistant::norm(&p.to_string_lossy())));
        if let Some(project) = desk_project {
            let mut projects = BTreeSet::new();
            let mut desk_sessions = HashSet::new();
            projects.insert(project);
            for row in rows {
                if let Some(path) = &row.project {
                    if projects.contains(&assistant::norm(path)) {
                        desk_sessions.insert(row.id.clone());
                    }
                }
            }
            return Self::expand_focused(desk_sessions, projects, rows, snapshot, now);
        }

        // (5)-(6) No `asks_about_an_agent` catch-all: ordinary turns fall back to Minimal.
        Self::Minimal
    }

    /// Expand parent/child relatives while prioritizing live relatives (`+24`) before ended relatives (`+8`).
    fn expand_focused(
        mut sessions: HashSet<String>,
        mut projects: BTreeSet<String>,
        rows: &[SessionRow],
        snapshot: &snapshot::Data,
        now: u64,
    ) -> Self {
        let live_ids: HashSet<&str> = rows
            .iter()
            .filter(|r| r.live_at(now))
            .map(|r| r.id.as_str())
            .collect();
        let recency: HashMap<&str, u64> = rows.iter().map(|r| (r.id.as_str(), r.last_ts)).collect();
        let mut links: Vec<(&str, &str)> = rows
            .iter()
            .filter_map(|r| r.parent.as_ref().map(|p| (r.id.as_str(), p.as_str())))
            .chain(snapshot.links.iter().map(|(child, parent)| (child.as_str(), parent.as_str())))
            .collect();
        links.sort_by_key(|&(child, parent)| {
            let child_live = live_ids.contains(child);
            let parent_live = live_ids.contains(parent);
            let ts = recency.get(child).copied().unwrap_or(0).max(recency.get(parent).copied().unwrap_or(0));
            (!(child_live || parent_live), std::cmp::Reverse(ts))
        });

        let mut live_added = 0usize;
        let mut ended_added = 0usize;
        let expand_live = |sessions: &mut HashSet<String>, live_added: &mut usize| {
            loop {
                let before = sessions.len();
                for &(child, parent) in &links {
                    if *live_added >= MAX_LIVE_RELATIVES {
                        break;
                    }
                    if sessions.contains(child) && !sessions.contains(parent) && live_ids.contains(parent) {
                        sessions.insert(parent.to_owned());
                        *live_added += 1;
                    }
                    if *live_added >= MAX_LIVE_RELATIVES {
                        break;
                    }
                    if sessions.contains(parent) && !sessions.contains(child) && live_ids.contains(child) {
                        sessions.insert(child.to_owned());
                        *live_added += 1;
                    }
                }
                if sessions.len() == before || *live_added >= MAX_LIVE_RELATIVES {
                    break;
                }
            }
        };

        // Pass 1: live relatives first, up to +24.
        expand_live(&mut sessions, &mut live_added);

        // Pass 2: ended/unknown-liveness relatives, up to +8.
        loop {
            let before = sessions.len();
            for &(child, parent) in &links {
                if ended_added >= MAX_ENDED_RELATIVES {
                    break;
                }
                if sessions.contains(child) && !sessions.contains(parent) && !live_ids.contains(parent) {
                    sessions.insert(parent.to_owned());
                    ended_added += 1;
                }
                if ended_added >= MAX_ENDED_RELATIVES {
                    break;
                }
                if sessions.contains(parent) && !sessions.contains(child) && !live_ids.contains(child) {
                    sessions.insert(child.to_owned());
                    ended_added += 1;
                }
            }
            if sessions.len() == before || ended_added >= MAX_ENDED_RELATIVES {
                break;
            }
        }

        // Pass 3: if an ended intermediate parent was just pulled in, still let live relatives under it join up to +24.
        if ended_added > 0 && live_added < MAX_LIVE_RELATIVES {
            expand_live(&mut sessions, &mut live_added);
        }

        for row in rows.iter().filter(|r| sessions.contains(&r.id)) {
            if let Some(path) = &row.project {
                projects.insert(assistant::norm(path));
            }
        }
        Self::Focused { sessions, projects }
    }

    pub(super) fn overview(&self) -> bool {
        matches!(self, Self::Overview)
    }
    pub(super) fn minimal(&self) -> bool {
        matches!(self, Self::Minimal)
    }
    pub(super) fn focused_projects(&self) -> Option<&BTreeSet<String>> {
        match self {
            Self::Focused { projects, .. } => Some(projects),
            Self::Overview | Self::Minimal => None,
        }
    }
    pub(super) fn has_detail(&self) -> bool {
        match self {
            Self::Overview => true,
            Self::Focused { sessions, .. } => !sessions.is_empty(),
            Self::Minimal => false,
        }
    }
    pub(super) fn includes(&self, id: &str) -> bool {
        match self {
            Self::Overview => true,
            Self::Focused { sessions, .. } => sessions.contains(id),
            Self::Minimal => false,
        }
    }
    pub(super) fn includes_project(&self, path: &str) -> bool {
        match self {
            Self::Overview => true,
            Self::Focused { projects, .. } => projects.contains(&assistant::norm(path)),
            Self::Minimal => false,
        }
    }
    pub(super) fn memories(&self, db: &Memory) -> Vec<ProjectMemory> {
        match self {
            Self::Overview => db.top_projects(PROJECT_MEMORY_FETCH_LIMIT),
            Self::Focused { projects, .. } => projects
                .iter()
                .take(PROJECT_MEMORY_FETCH_LIMIT)
                .filter_map(|key| db.project(key))
                .collect(),
            Self::Minimal => Vec::new(),
        }
    }
}
