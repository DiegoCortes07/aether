//! What AETHER itself adds to a handoff (handoffs-con-contexto S1, S2): where the mission works, and which of the other
//! agents its model related to the mission exist. The model only names an agent and says how its work crosses this
//! one; whether that agent is mentioned, and everything the handoff says of it, comes from AETHER's own records. No git
//! and no project card on this path: memory, the host's terminal list and one `is_dir`.
use std::path::Path;

use super::tools::Mission;
use super::worktree;
use crate::aether::agents::HANDOFF_TASK;
use crate::aether::edit::handoff::{HandoffBrief, ProjectFacts, RelatedAgent};
use crate::aether::Aether;
use crate::assistant::clean;
use crate::terminal::protocol::SessionInfo;

/// Characters kept of what another agent was asked.
const OBJECTIVE_CHARS: usize = 300;
/// Other agents one handoff mentions. A claim past them is said on the confirmation card with its reason (`TOO_MANY`).
const MAX_MENTIONS: usize = 5;
/// Why a claim is not mentioned, as the confirmation card says it.
const NO_RELATION: &str = "sin relación declarada";
const DISCARDED: &str = "descartada";
const UNKNOWN: &str = "no lo identifico entre los agentes que conozco";
const TOO_MANY: &str = "el encargo menciona hasta cinco agentes";

/// An agent AETHER found in its own records.
struct Known {
    /// One per agent however it was named (a mission by its id, its slug or its terminal): the first claim wins.
    key: String,
    name: String,
    record: Vec<String>,
    objective: Option<String>,
}

impl Aether {
    /// Fills what only AETHER may say in a brief (`project`, `agents`, `unresolved`), from the mission's own plan and
    /// from the claims its model wrote (`related`). A claim with no relation, about a discarded mission, about an
    /// agent AETHER cannot find, or past the `MAX_MENTIONS` a handoff mentions is kept apart with its reason, for the
    /// confirmation card: the handoff never mentions it. Only an agent that is mentioned counts towards that bound.
    pub(in crate::aether) fn ground_brief(&self, mut brief: HandoffBrief, plan: &worktree::Plan) -> HandoffBrief {
        brief.project = Some(project_facts(plan));
        let (mut agents, mut unresolved, mut seen) = (Vec::new(), Vec::new(), Vec::new());
        // The host's terminals: asked once, and only when a claim names a mission or a terminal.
        let mut terminals: Option<Option<Vec<SessionInfo>>> = None;
        for claim in &brief.related {
            let (said, relation) = (claim.agent.trim(), claim.relation.trim());
            let found = if relation.is_empty() { Err(NO_RELATION) } else { self.known_agent(said, &mut terminals) };
            let found = match found {
                Ok(known) if !seen.contains(&known.key) && agents.len() == MAX_MENTIONS => Err(TOO_MANY),
                found => found,
            };
            match found {
                Ok(known) if seen.contains(&known.key) => {}
                Ok(known) => {
                    seen.push(known.key);
                    agents.push(RelatedAgent { said: said.to_owned(), name: known.name, record: known.record, objective: known.objective, relation: relation.to_owned() });
                }
                Err(why) => {
                    let left_out = (said.to_owned(), why.to_owned());
                    if !unresolved.contains(&left_out) { unresolved.push(left_out); }
                }
            }
        }
        (brief.agents, brief.unresolved) = (agents, unresolved);
        brief
    }

    /// The same for the candidates of one comparison, in the same words for both: the repository and where each one's
    /// branch starts from, and nothing that tells them apart (their branches and folders), so both receive the same
    /// assignment. No claim is read: neither candidate is told of the other.
    pub(in crate::aether) fn ground_shared_brief(mut brief: HandoffBrief, plan: &worktree::Plan) -> HandoffBrief {
        brief.project = Some(match project_facts(plan) {
            ProjectFacts::Worktree { name, repo, source_branch, base, .. } => ProjectFacts::Shared { name, repo, source_branch, base },
            facts => facts,
        });
        brief
    }

    /// The agent a claim names, as AETHER's records know it: a mission of this run, else a recorded mission whose
    /// folder still exists, else a terminal of the host or a session AETHER has observed.
    fn known_agent(&self, said: &str, terminals: &mut Option<Option<Vec<SessionInfo>>>) -> Result<Known, &'static str> {
        let named = |id: &str, slug: &str| id == said || slug == said;
        // Its terminal names a mission too (`t-…`, as the host lists it): what AETHER recorded of the mission says more
        // than the terminal's label does.
        let hosts = |terminal: &str| !terminal.is_empty() && said.strip_prefix("t-").is_some_and(|id| id == terminal);
        let mission = self.missions.lock().unwrap().iter().rev()
            .find(|m| named(&m.request.id, &m.request.plan.slug) || hosts(&m.hosted)).cloned();
        if let Some(mission) = mission {
            // A discarded mission has no branch or folder left to coordinate with.
            if mission.discarded { return Err(DISCARDED); }
            // Live terminals are asked once so a restart or a takeover in the same folder is not missed.
            let list = terminals.get_or_insert_with(|| self.assistant.terminals().and_then(|host| host.list().ok()));
            return Ok(run_mission(&mission, list.as_deref()));
        }
        let saved = self.assistant.memory().and_then(|memory| memory.mission_briefs().into_iter().find(|brief| named(&brief.id, &brief.slug)));
        if let Some(saved) = saved.filter(|saved| Path::new(&saved.worktree).is_dir()) {
            let branch = (!saved.branch.is_empty()).then(|| format!("rama `{}`", saved.branch));
            return Ok(Known {
                key: format!("m:{}", saved.id),
                // AETHER does not know how far it got: only that it is not a mission of this run.
                record: branch.into_iter().chain([format!("carpeta `{}`", saved.worktree), "de una ejecución anterior de AETHER".to_owned()]).collect(),
                objective: asked(&saved.objective),
                name: saved.slug,
            });
        }
        let list = terminals.get_or_insert_with(|| self.assistant.terminals().and_then(|host| host.list().ok()));
        let available = list.as_deref();
        let agent = self.resolve_any(said, available.unwrap_or(&[])).map_err(|_| UNKNOWN)?;
        // A terminal says whether its agent still runs; without the host there is no live state to report.
        let state = available.and_then(|sessions| agent.hosted.as_ref().and_then(|id| sessions.iter().find(|terminal| &terminal.id == id))
            .map(|terminal| if terminal.alive { "en curso" } else { "su terminal ya cerró" }));
        let key = match (&agent.hosted, &agent.session) {
            (Some(terminal), _) => format!("t:{terminal}"),
            (None, session) => format!("s:{}", session.as_deref().unwrap_or(said)),
        };
        Ok(Known { key, name: agent.label, record: state.map(str::to_owned).into_iter().collect(), objective: None })
    }
}

/// A mission of this run as its record says it, contrasted with the live terminals of the host: its agent, its branch
/// and folder, and how far it got. A live terminal in the same folder that is not the one AETHER recorded as its own is
/// said as a takeover, never hidden behind a stale settled state.
fn run_mission(mission: &Mission, terminals: Option<&[SessionInfo]>) -> Known {
    let (request, plan) = (&mission.request, &mission.request.plan);
    let root = crate::assistant::norm(&plan.path.to_string_lossy());
    let same_folder = |cwd: &str| {
        let cwd = crate::assistant::norm(cwd);
        !cwd.is_empty() && (cwd == root || cwd.starts_with(&format!("{root}/")))
    };
    let current = terminals.and_then(|list| (!mission.hosted.is_empty()).then(|| list.iter().find(|s| s.id == mission.hosted)).flatten());
    let elsewhere = terminals.and_then(|list| list.iter().find(|s| s.alive && s.id != mission.hosted && same_folder(&s.cwd)));
    let settled = mission.settled.as_deref().map(|why| clean(why, 120)).filter(|why| !why.is_empty());
    let program = match current {
        Some(terminal) if request.label.trim().is_empty() => clean(&terminal.program, 40),
        Some(terminal) if terminal.program != request.program => format!("{} (su terminal actual usa {})", request.label, clean(&terminal.program, 40)),
        _ => request.label.clone(),
    };
    let state = if mission.merged.is_some() {
        Some("ya integrada".to_owned())
    } else if let Some(other) = elsewhere {
        Some(format!("otra terminal ({}) trabaja ahora en esa carpeta; el registro de esta misión puede estar desactualizado", clean(&other.program, 40)))
    } else if let Some(terminal) = current {
        if terminal.alive {
            if mission.settled.is_some() {
                Some("su terminal sigue abierta; la vigilancia de AETHER ya terminó".to_owned())
            } else {
                Some("en curso".to_owned())
            }
        } else {
            match settled {
                Some(why) => Some(format!("{why}; su rama no consta integrada")),
                None => Some("su terminal ya cerró; su rama no consta integrada".to_owned()),
            }
        }
    } else if plan.is_folder() {
        if mission.settled.is_none() { Some("en curso".to_owned()) } else { None }
    } else if terminals.is_some() && !mission.hosted.is_empty() {
        match settled {
            Some(why) => Some(format!("según el registro de AETHER: {why}; su rama no consta integrada")),
            None => Some("su terminal ya no aparece en el host; su rama no consta integrada".to_owned()),
        }
    } else {
        match settled {
            Some(why) => Some(format!("según el registro de AETHER: {why}; su rama no consta integrada")),
            None => Some("en curso".to_owned()),
        }
    };
    let record = [
        (!program.trim().is_empty()).then_some(program),
        (!plan.is_folder()).then(|| format!("rama `{}`", plan.branch)),
        Some(format!("carpeta `{}`", plan.path.to_string_lossy())),
        state,
    ];
    Known {
        // Its terminal names it too (`t-…`): both ways of naming it are one agent.
        key: if mission.hosted.is_empty() { format!("m:{}", request.id) } else { format!("t:{}", mission.hosted) },
        name: plan.slug.clone(),
        record: record.into_iter().flatten().collect(),
        objective: asked(request.purpose()),
    }
}

/// What an agent was asked, on one line; nothing when AETHER recorded no task, or only where its handoff is.
fn asked(objective: &str) -> Option<String> {
    let objective = clean(objective, OBJECTIVE_CHARS);
    (!objective.is_empty() && !objective.starts_with(HANDOFF_TASK)).then_some(objective)
}

/// Where the mission works, from its own plan.
fn project_facts(plan: &worktree::Plan) -> ProjectFacts {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let name = plan.repo.file_name().map_or_else(|| text(&plan.repo), |name| name.to_string_lossy().into_owned());
    if plan.is_folder() { return ProjectFacts::Folder { name, path: text(&plan.path) }; }
    ProjectFacts::Worktree {
        name, repo: text(&plan.repo), branch: plan.branch.clone(), source_branch: plan.source_branch.clone(),
        base: plan.commit_base.chars().take(7).collect(), worktree: text(&plan.path),
    }
}
