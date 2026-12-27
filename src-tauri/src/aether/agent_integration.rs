//! One chat approval for an ordered set of local, verified agent integrations.
//! The model may choose projects, never strategies, commands, permissions or commits.
use super::{
    dispatch::router::fold,
    worktree_tools::{fit_json, projects::{ProjectIntegrationPlan, ProjectPlan}},
    Aether, Call, ConfirmPart, Op, ToolOutcome, PLAN_REFUSAL,
};
use crate::assistant::{clean, redact};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

mod resolver;
pub(super) use resolver::Target;
mod run;
mod scope;
pub(crate) mod worker;
pub(super) use run::Tracker;
pub(crate) use run::{Step, Stage};

const APPLY: &str = "integrate_agent_projects";
const STATUS: &str = "agent_integration_status";

fn visible(text: &str) -> String { clean(&redact(text), 2_000) }

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExplicitProject {
    folder: String,
    branches: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum IntegrationSelection {
    Automatic,
    Folders(Vec<String>),
    Projects(Vec<ExplicitProject>),
}

fn selection(args: &Value) -> Result<IntegrationSelection, &'static str> {
    const ERROR: &str = "indica solo all_projects: true, folders o projects con carpetas y ramas explícitas";
    let args = args.as_object().filter(|a| a.len() == 1).ok_or(ERROR)?;
    if args.get("all_projects") == Some(&Value::Bool(true)) { return Ok(IntegrationSelection::Automatic); }
    if let Some(paths) = args.get("folders").and_then(Value::as_array).filter(|p| !p.is_empty()) {
        let folders = paths.iter().map(|p| p.as_str().filter(|s| !s.trim().is_empty()).map(String::from).ok_or(ERROR))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(IntegrationSelection::Folders(folders));
    }
    let projects = args.get("projects").and_then(Value::as_array).filter(|p| !p.is_empty()).ok_or(ERROR)?;
    let mut parsed = Vec::with_capacity(projects.len());
    for project in projects {
        let fields = project.as_object().filter(|fields| fields.len() == 2).ok_or(ERROR)?;
        let folder = fields.get("folder").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or(ERROR)?.to_owned();
        let branches = fields.get("branches").and_then(Value::as_array).filter(|v| !v.is_empty()).ok_or(ERROR)?;
        let branches = branches.iter().map(|b| b.as_str().filter(|s| !s.trim().is_empty()).map(String::from).ok_or(ERROR))
            .collect::<Result<Vec<_>, _>>()?;
        let unique: BTreeSet<_> = branches.iter().collect();
        if unique.len() != branches.len() { return Err("no repitas ramas en un proyecto"); }
        parsed.push(ExplicitProject { folder, branches });
    }
    Ok(IntegrationSelection::Projects(parsed))
}

impl ProjectPlan {
    fn issues(&self) -> String {
        self.blockers.iter().chain(&self.skipped).map(|reason| visible(reason)).collect::<Vec<_>>().join("; ")
    }

    fn description(&self) -> String {
        let mut line = match &self.operation {
            Some(op) => format!("{}: {}", visible(&self.label), redact(&op.summary())),
            None => format!("{}: sin cambios en main ({})", visible(&self.label), visible(&self.path.to_string_lossy())),
        };
        let issues = self.issues();
        if !issues.is_empty() { line.push_str(&format!(" No se incluye: {issues}")); }
        line
    }
}

impl ProjectIntegrationPlan {
    pub(in crate::aether) fn summary(&self) -> String {
        let mut lines = vec!["integrar en main el trabajo de los agentes, en este orden y con verificación full. Conservaré las ramas y los worktrees. Un solo sí autoriza este plan local, sin publicar:".to_owned(),
            Target::consent(self.resolver.as_ref())];
        for (index, project) in self.projects.iter().enumerate() {
            lines.push(format!("{}. {}", index + 1, project.description()));
        }
        lines.join("\n")
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action("Integrar en main el trabajo de los agentes en orden, con verificación full. Un solo sí autoriza el plan local. Conservo ramas y worktrees; no publico nada.")];
        parts.push(ConfirmPart::action(Target::consent(self.resolver.as_ref())));
        for (index, project) in self.projects.iter().enumerate() {
            let label = if project.operation.is_some() { "Proyecto" } else { "Sin integrar" };
            parts.push(ConfirmPart::data(format!("{label} {}", index + 1), project.description()));
        }
        parts
    }
}

/// Deliberately narrow: a qualified request ("excepto…", "al terminar…", a named
/// project or a different base) still needs interpretation and must not expand to all.
fn all_agents_order(text: &str) -> bool {
    let text = text.strip_prefix("por favor ").unwrap_or(text);
    let Some((verb, rest)) = text.split_once(' ') else { return false };
    matches!(verb, "integra" | "fusiona" | "mergea" | "deja")
        && matches!(rest,
            "todo lo que hicieron todos los agentes en su respectivo proyecto en main"
            | "todo lo que hicieron todos los agentes en main"
            | "todo lo que hicieron los agentes en main"
            | "todo el trabajo de los agentes en main"
            | "en todos los proyectos sus ramas para dejar todo en main"
            | "todo en main en los repositorios" | "todo en main en todos los repositorios"
            | "todo en main en todos los proyectos" | "todo en main en los repos"
            | "las ramas de todos los agentes en main")
}

impl Aether {
    pub(super) fn agent_integration_chat(&self, user: &str) -> Option<String> {
        let words = fold(user.trim().trim_matches(['¿', '?', '¡', '!', '.'])).replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        if all_agents_order(&words) {
            return Some(match self.propose_agent_integrations(None) {
                ToolOutcome::Ask(message) | ToolOutcome::Result(message) => message,
            });
        }
        if scope::current_project_order(&words) {
            return Some(match scope::current_project(self, &words) {
                Ok(folder) => match self.propose_agent_integrations(Some(&[folder])) {
                    ToolOutcome::Ask(message) | ToolOutcome::Result(message) => message,
                },
                Err(message) => message,
            });
        }
        let specific = matches!(words.as_str(),
            "como va la integracion" | "como van las integraciones" | "como quedo la integracion" |
            "estado de la integracion" | "quedo todo bien con la integracion" | "como fue la integracion");
        let follow_up = matches!(words.as_str(), "quedo todo bien" | "esta todo bien" | "va todo bien" | "todo bien" | "ya quedo todo en main" | "como va todo" | "como va");
        if !specific && !follow_up { return None; }
        self.agent_integration_status(follow_up)
    }

    pub(super) fn agent_integration_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        if call.tool == STATUS {
            if !call.args.is_null() && !call.args.as_object().is_some_and(|map| map.is_empty()) {
                return self.refuse(STATUS, "el estado de la integración no acepta parámetros");
            }
            let text = self.agent_integration_status(false).unwrap_or_else(|| "No hay una integración de agentes registrada en este chat.".into());
            return ToolOutcome::Result(fit_json(json!({"origin":"local:integration", "status":text}), budget));
        }
        match selection(&call.args) {
            Ok(IntegrationSelection::Automatic) => self.propose_agent_integrations(None),
            Ok(IntegrationSelection::Folders(folders)) => self.propose_agent_integrations(Some(&folders)),
            Ok(IntegrationSelection::Projects(projects)) => self.propose_selected_agent_integrations(&projects),
            Err(why) => self.refuse(APPLY, why),
        }
    }

    fn propose_selected_agent_integrations(&self, projects: &[ExplicitProject]) -> ToolOutcome {
        if self.plan_mode() { return self.refuse(APPLY, PLAN_REFUSAL); }
        self.state("investigando");
        let selected: Vec<_> = projects.iter().map(|p| (p.folder.clone(), p.branches.clone())).collect();
        self.offer_integration_plan(self.agent_integration_selected_plan(&selected))
    }

    fn propose_agent_integrations(&self, folders: Option<&[String]>) -> ToolOutcome {
        if self.plan_mode() { return self.refuse(APPLY, PLAN_REFUSAL); }
        self.state("investigando");
        self.offer_integration_plan(self.agent_integration_plan(folders))
    }

    fn offer_integration_plan(&self, prepared: Result<ProjectIntegrationPlan, String>) -> ToolOutcome {
        let mut plan = match prepared {
            Ok(plan) => plan,
            Err(why) => return self.refuse(APPLY, &visible(&why)),
        };
        for project in &mut plan.projects {
            if let Some(operation) = &project.operation {
                if let Some(why) = crate::aether::cloud_policy::local_execution_refusal(self, &operation.repo, "integrar ramas") {
                    project.skipped.push(why);
                    project.operation = None;
                }
            }
        }
        if !plan.projects.iter().any(|p| p.operation.is_some()) {
            let mut text = "No encontré ramas de agentes listas para integrar en main en los proyectos permitidos. No cambié nada.".to_owned();
            for p in &plan.projects { text.push_str(&format!("\n• {}", p.description())); }
            return ToolOutcome::Result(text);
        }
        if self.stop.load(Ordering::SeqCst) || self.plan_mode() {
            return self.refuse(APPLY, "se canceló el plan de integración");
        }
        self.ask_op(Op::AgentIntegration(Box::new(plan)), vec![])
    }
}
