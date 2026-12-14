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
        // The host's terminals: asked once, and only when a claim names no mission.
        let mut terminals: Option<Vec<SessionInfo>> = None;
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
    fn known_agent(&self, said: &str, terminals: &mut Option<Vec<SessionInfo>>) -> Result<Known, &'static str> {
        let named = |id: &str, slug: &str| id == said || slug == said;
        // Its terminal names a mission too (`t-…`, as the host lists it): what AETHER recorded of the mission says more
        // than the terminal's label does.
        let hosts = |terminal: &str| !terminal.is_empty() && said.strip_prefix("t-").is_some_and(|id| id == terminal);
        let mission = self.missions.lock().unwrap().iter().rev()
            .find(|m| named(&m.request.id, &m.request.plan.slug) || hosts(&m.hosted)).cloned();
        if let Some(mission) = mission {
            // A discarded mission has no branch or folder left to coordinate with.
            return if mission.discarded { Err(DISCARDED) } else { Ok(run_mission(&mission)) };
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
        let list = terminals.get_or_insert_with(|| self.assistant.terminals().and_then(|host| host.list().ok()).unwrap_or_default());
        let agent = self.resolve_any(said, list).map_err(|_| UNKNOWN)?;
        // A terminal says whether its agent still runs; of a session with no terminal AETHER cannot tell.
        let state = agent.hosted.as_ref().and_then(|id| list.iter().find(|terminal| &terminal.id == id))
            .map(|terminal| if terminal.alive { "en curso" } else { "su terminal ya cerró" });
        let key = match (&agent.hosted, &agent.session) {
            (Some(terminal), _) => format!("t:{terminal}"),
            (None, session) => format!("s:{}", session.as_deref().unwrap_or(said)),
        };
        Ok(Known { key, name: agent.label, record: state.map(str::to_owned).into_iter().collect(), objective: None })
    }
}

/// A mission of this run as its record says it: its agent, its branch and folder, and how far it got.
fn run_mission(mission: &Mission) -> Known {
    let (request, plan) = (&mission.request, &mission.request.plan);
    let state = if mission.merged.is_some() {
        Some("ya integrada")
    } else if mission.settled.is_none() {
        Some("en curso")
    } else if plan.is_folder() {
        // A folder mission has no branch to integrate: once it settled there is no state to say.
        None
    } else {
        // No semicolon: the parts of a record are joined with one.
        Some("terminó y su rama sigue sin integrar")
    };
    let record = [
        (!request.label.is_empty()).then(|| request.label.clone()),
        (!plan.is_folder()).then(|| format!("rama `{}`", plan.branch)),
        Some(format!("carpeta `{}`", plan.path.to_string_lossy())),
        state.map(str::to_owned),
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
