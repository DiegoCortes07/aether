//! One user-authored assignment, two isolated handoffs, one explicit approval.
//! Neither a model tool argument nor saved-root autonomy can authorize this operation.
use super::{autonomy_tools::Delegation, dispatch::{router, tools, worktree}, edit::handoff::HandoffBrief,
    protocol::Call, Aether, ConfirmPart, LaunchAuthorization, Op, ToolOutcome};
use crate::{assistant::clean, persistence::{missions::MissionComparison, Memory}};
use serde_json::{json, Value};

mod dialogue;
pub(crate) mod display;
mod preview;
mod request;
pub(super) use dialogue::State;

pub(super) const LAUNCH: &str = "compare_missions";
pub(super) const SHOW: &str = "mission_comparison";

#[derive(Clone)]
pub(super) struct Pair {
    pub candidates: [Delegation; 2],
    record: MissionComparison,
}

impl Pair {
    pub fn target(&self) -> String { self.record.ids.join(" / ") }

    pub fn summary(&self) -> String {
        let [a, b] = &self.candidates;
        let [left, right] = &self.record.models;
        format!("crear dos propuestas independientes para el mismo encargo: {}\nA · {} ({left})\nB · {} ({right})\nRepositorio: {} · base {}. Cada agente trabajará en su propia rama, sin los cambios locales sin commit",
            a.original.as_deref().unwrap_or_default(), a.mission.label, b.mission.label,
            clean(&a.mission.plan.repo.to_string_lossy(), 240), self.record.base.chars().take(10).collect::<String>())
    }

    pub fn parts(&self) -> Vec<ConfirmPart> {
        let [a, b] = &self.candidates;
        let [left, right] = &self.record.models;
        let mut parts = vec![
            ConfirmPart::action(format!("Misma tarea · A: {left} · B: {right}")),
            ConfirmPart::data("Encargo común", a.original.clone().unwrap_or_default()),
        ];
        parts.extend(a.mission.parts());
        parts.extend(b.mission.parts());
        parts
    }
}

impl Aether {
    pub(super) fn propose_comparison(&self, call: &Call) -> ToolOutcome {
        let original = call.text("task");
        let (original, mut danger, _) = match self.isolated_first_task(LAUNCH, &original) {
            Ok(accepted) => accepted, Err(outcome) => return outcome,
        };
        let (task, criteria) = original.split_once(" | ").unwrap_or((&original, ""));
        let task = task.trim();
        let criteria = criteria.trim();
        let slug = worktree::slugify(task);
        let stem = slug[..slug.len().min(29)].trim_end_matches('-');
        let nonce = tools::new_shortid();
        let plan = |side: &str, model: String| {
            // Only the user's explicit choices enter the normal dispatch planner. No folder,
            // no automatic model fallback, no separately authorized checkpoint to restore.
            let args = json!({"repo":call.text("repo"), "task":task, "model": model,
                "slug": format!("{stem}-{nonce}-{side}")});
            self.prepare_mission(&Call { tool: "dispatch_mission".into(), args }, LaunchAuthorization::Typed, None)
        };
        let left = match plan("a", call.text("model")) { Ok(p) => p, Err(outcome) => return outcome };
        let right = match plan("b", call.text("other_model")) { Ok(p) => p, Err(outcome) => return outcome };
        let (a, b) = (left.request, right.request);
        let models = [a.launch.model.clone().unwrap_or_default(), b.launch.model.clone().unwrap_or_default()];
        if models.iter().any(String::is_empty) || models[0].eq_ignore_ascii_case(&models[1]) {
            return self.refuse(LAUNCH, "elige dos modelos explícitos y distintos para la misma tarea");
        }
        if a.plan.commit_base != b.plan.commit_base || a.plan.source_branch != b.plan.source_branch || a.plan.repo != b.plan.repo {
            return self.refuse(LAUNCH, "la base cambió entre las dos propuestas; vuelve a comparar");
        }
        let record = MissionComparison { ids: [a.id.clone(), b.id.clone()], models,
            acceptance: clean(criteria, super::FIRST_TASK_CHARS), base: a.plan.commit_base.clone() };
        danger.extend(left.danger);
        danger.extend(right.danger);
        let mut handoff = |mission: tools::MissionRequest| {
            // Where the work starts from is AETHER's to say, as for any mission, in the same words for both: each
            // candidate's own branch and folder stay out, so the two receive the same assignment. Neither is told of
            // the other: the two proposals are meant to be independent.
            let brief = Self::ground_shared_brief(HandoffBrief {
                objective: task.to_owned(), acceptance: criteria.to_owned(),
                // The capture AETHER needs is a condition of the mission, not a format: the handoff's frame puts those in `constraints`.
                constraints: if preview::visual(task) { preview::INSTRUCTION.into() } else { String::new() },
                ..Default::default()
            }, &mission.plan);
            self.prepare_delegation(mission, brief, &mut danger, Some(&original), true, Vec::new())
        };
        let a = match handoff(a) { Ok(m) => m, Err(why) => return self.refuse(LAUNCH, &why) };
        let b = match handoff(b) { Ok(m) => m, Err(why) => return self.refuse(LAUNCH, &why) };
        danger.sort();
        danger.dedup();
        let budget = self.budget_gate(&a.mission.plan.repo, true);
        let note = [budget.exceeded, budget.notes].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let help = dialogue::EDIT;
        let note = if note.is_empty() { help.to_owned() } else { format!("{note}\n{help}") };
        let op = Pair { candidates: [a, b], record };
        self.ask_op_noted(Op::Compare(Box::new(op)), danger, Some(note))
    }

    pub(super) fn run_comparison(&self, pair: &Pair, memory: &Memory) -> Result<String, String> {
        let [a, b] = &pair.candidates;
        let host = self.assistant.terminals().ok_or("No hay conexión con el host de terminales")?;
        for op in &pair.candidates {
            let m = &op.mission;
            host.preflight_launch(&m.program, &m.host_check_options()).map_err(|e| crate::assistant::actions::launch::spawn_error(&m.program, &e))?;
            if worktree::plan(&*self.runner, &m.plan.repo, &m.plan.slug, &m.id)? != m.plan {
                return Err("La base cambió desde la propuesta; vuelve a comparar.".into());
            }
        }
        memory.reserve_comparison(&pair.record)?;
        let first = self.run_delegation(a)?;
        let id = &a.mission.id;
        // A launch cannot safely be rolled back: its agent may already be editing.
        let second = self.run_delegation(b).map_err(|why|
            format!("Comparación incompleta: A ({id}) se lanzó y sigue intacta. Falló B: {why}. Revisa /missions."))?;
        let saved = memory.mission_briefs();
        if !pair.record.ids.iter().all(|id| saved.iter().any(|brief| &brief.id == id)) {
            return Err("Ambos agentes se lanzaron, pero no se pudo conservar todo el vínculo. Revisa /missions.".into());
        }
        self.focus_pair(&pair.record, true);
        self.comparison_settled(id);
        Ok(format!("Misma tarea {id} · {}\n\nA · {first}\n\nB · {second}\n\nDi «muéstrame la comparación» o usa /compare {id}.",
            clean(a.original.as_deref().unwrap_or_default(), 160)))
    }

    pub(super) fn comparisons(&self) -> Vec<MissionComparison> {
        self.assistant.memory().map(|m| m.mission_comparisons()).unwrap_or_default()
    }

    pub(super) fn show_comparison(&self, call: &Call) -> ToolOutcome {
        self.read_comparison(call, true)
    }

    fn read_comparison(&self, call: &Call, select: bool) -> ToolOutcome {
        let wanted = call.text("mission");
        let saved = self.assistant.memory().map(|m| m.mission_briefs()).unwrap_or_default();
        let matched: Vec<_> = saved.iter().filter(|m| m.id == wanted || m.slug == wanted).collect();
        let [found] = matched.as_slice() else {
            return self.refuse(SHOW, "indica el id de una misión registrada sin ambigüedad");
        };
        let Some(pair) = self.comparisons().into_iter().find(|p| p.ids.contains(&found.id)) else {
            return self.refuse(SHOW, "esa misión no pertenece a una comparación registrada");
        };
        if select { self.focus_pair(&pair, false); }
        // Never reacquire authority to read a folder by trusting a historical path.
        let live = self.missions.lock().unwrap().clone();
        let missions = pair.ids.each_ref().map(|id| live.iter().find(|m| &m.request.id == id
            && m.request.plan.commit_base == pair.base && !m.discarded));
        let mut result = tools::comparison::compare(self, missions, &pair.acceptance);
        result["group"] = json!(pair.ids[0]);
        result["objective"] = json!(found.objective);
        if preview::visual(&found.objective) {
            result["preview"] = json!(preview::render(self, missions));
        }
        result["acceptance"] = json!(pair.acceptance);
        for (i, id) in pair.ids.iter().enumerate() {
            let row = &mut result["candidates"][i];
            let brief = saved.iter().find(|m| &m.id == id);
            row["id"] = json!(id);
            row["slug"] = json!(brief.map_or("sin registro", |m| m.slug.as_str()));
            row["model"] = json!(pair.models[i]);
            row["active"] = json!(missions[i].is_some_and(|m| m.settled.is_none()));
            row["available"] = json!(missions[i].is_some_and(|m| m.merged.is_none()));
            row["state"] = json!(match missions[i] {
                Some(m) if m.merged.is_some() => "integrada",
                Some(m) if m.failed.is_some() => "fallida",
                Some(m) if m.settled.is_some() => "detenida",
                Some(_) => "activa",
                None if live.iter().any(|m| &m.request.id == id && m.discarded) => "descartada",
                None if brief.is_some() => "histórica · estado actual no verificado",
                None => "sin lanzamiento registrado",
            });
        }
        ToolOutcome::Result(result.to_string())
    }

    /// A literal local chat request, not an instruction inferred from agent output or a model response.
    pub(super) fn comparison_chat(&self, text: &str) -> Option<String> {
        let text = text.trim();
        if let Some(answer) = self.natural_request(text).or_else(|| self.follow_comparison(text)) { return Some(answer); }
        let folded = router::fold(text);
        if matches!(folded.trim_start_matches('¿').trim_end_matches('?'), "que agentes tienen la misma tarea" | "cuales agentes tienen la misma tarea"
            | "que misiones comparten tarea" | "que agentes comparten tarea" | "mis comparaciones") {
            let saved = self.assistant.memory().map(|m| m.mission_briefs()).unwrap_or_default();
            let rows: Vec<_> = self.comparisons().iter().map(|pair| {
                let [a, b] = [0, 1].map(|i| {
                    let id = &pair.ids[i];
                    let name = saved.iter().find(|m| &m.id == id).map_or("sin registro", |m| m.slug.as_str());
                    format!("{} · {name} ({id})", pair.models[i])
                });
                format!("Misma tarea · A: {a} · B: {b} · /compare {}", pair.ids[0])
            }).collect();
            return Some(if rows.is_empty() { "No hay comparaciones registradas.".into() } else { rows.join("\n") });
        }
        const PREFIX: &str = "compara agentes en ";
        if !folded.starts_with(PREFIX) { return None; }
        let rest = text.get(PREFIX.len()..)?.trim();
        let args = || {
            let (repo, rest) = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split_once('"')?,
                None => rest.split_once(char::is_whitespace)?,
            };
            let (model, rest) = rest.trim().split_once(char::is_whitespace)?;
            let (other, task) = rest.trim().split_once(char::is_whitespace)?;
            Some(json!({"repo":repo,"model":model,"other_model":other,"task":task.trim()}))
        };
        let Some(args) = args() else {
            return Some("Escribe: compara agentes en \"<repo>\" <modelo A> <modelo B> <tarea> | <criterios>".into());
        };
        Some(match self.propose_comparison(&Call { tool: LAUNCH.into(), args }) {
            ToolOutcome::Ask(text) => text,
            ToolOutcome::Result(text) => text.trim_start_matches("refused: ").to_owned(),
        })
    }
}

pub(super) fn label(pairs: &[MissionComparison], id: &str) -> Option<Value> {
    pairs.iter().find_map(|pair| {
        let i = pair.ids.iter().position(|candidate| candidate == id)?;
        Some(json!(format!("misma tarea {} · {} · {} · par {}", pair.ids[0], ["A", "B"][i], pair.models[i], pair.ids[1-i])))
    })
}
