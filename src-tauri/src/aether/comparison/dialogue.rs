//! A draft has no launch authority. Only a new, fully validated pair can be confirmed.
use super::{request, Aether, Call, Pair, ToolOutcome, LAUNCH};
use crate::{
    aether::{dispatch::{models, router}, waits::Origin, workspace},
    assistant::actions::{is_literal_absolute_path, launch},
    collector::now_ms,
};
use serde_json::json;

#[derive(Default)]
pub(in crate::aether) struct State {
    draft: Option<Draft>,
    focus: Option<Focus>,
}

struct Draft {
    conversation: Option<String>,
    expires: u64,
    task: String,
    repo: Option<String>,
    models: Option<[String; 2]>,
}

fn path_reply(text: &str) -> Option<String> {
    let value = text.strip_prefix("en ").unwrap_or(text).trim();
    let path = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(value);
    is_literal_absolute_path(path).then(|| path.to_owned())
}

pub(super) const EDIT: &str = "Puedes responder «ver modelos», «usa <modelo A> y <modelo B>» o «cambia el segundo por <modelo>».";

impl Aether {
    /// A saved parent directory is not a repository. A cursor on an unrelated terminal
    /// is not an instruction to use that project either.
    fn comparison_repo(&self, task: &str) -> Option<String> {
        let saved = self.assistant.memory()?.aether_roots();
        let mut repos = self.recognized_projects_with(&self.assistant.events(), &saved);
        repos.retain(|repo| self.mission_repo_allowed(repo).is_ok() && repo.join(".git").exists());
        let selected = self.thread.destination(self.conversation_key().as_ref());
        let explicit: Vec<_> = repos.iter().filter(|p| task.contains(p.to_string_lossy().as_ref())).collect();
        let repo = match explicit.as_slice() {
            [path] => *path,
            [] if repos.len() == 1 => &repos[0],
            [] => repos.iter().find(|p| selected.as_ref().is_some_and(|s| &s.worktree == *p))?,
            _ => return None,
        };
        workspace::is_repo_root(&*self.runner, repo).ok()?;
        Some(repo.to_string_lossy().into_owned())
    }

    /// Prefer different available programs. Every suggestion still goes through the
    /// ordinary launch planner and preflight on both proposal and confirmation.
    fn comparison_models(&self, task: &str) -> Vec<String> {
        let Some(host) = self.assistant.terminals() else { return Vec::new() };
        let Ok(programs) = host.programs() else { return Vec::new() };
        let mut choices = Vec::new();
        // The agents with a catalogue, the best for the task first.
        let means = self.means(programs);
        let available: Vec<String> = router::ranked(task, &means).into_iter().map(|r| r.program)
            .filter(|p| launch::engine_for(p).is_some()).collect();
        let mut suggest = |program: &str, model: &str| {
            let Ok((id, name)) = launch::program_for_model(model) else { return };
            if id != program || name == "default" || choices.iter().any(|m| m == name) { return; }
            let Ok(options) = launch::validate(program, name, "", "") else { return };
            if host.preflight_launch(program, &options).is_ok() { choices.push(name.to_owned()); }
        };
        for program in &available {
            if let Some(name) = self.model_advice_with(program, task, &means.profiles, &means.quota).0 { suggest(program, &name); }
        }
        for program in &available {
            for (model, _) in models::choices(program).into_iter().take(5) { suggest(program, model); }
        }
        choices
    }

    fn clarify_comparison(&self, draft: Draft, message: &str) -> String {
        self.comparison_state.lock().unwrap().draft = Some(draft);
        message.to_owned()
    }

    fn offer_comparison(&self, mut draft: Draft) -> String {
        if draft.task.is_empty() {
            return self.clarify_comparison(draft, "¿Qué tarea quieres que hagan los dos agentes? Escribe «Tarea: …».");
        }
        let Some(repo) = draft.repo.as_ref() else {
            return self.clarify_comparison(draft, "¿En qué repositorio quieres las dos propuestas? Escribe la ruta completa del proyecto Git o «cancelar».");
        };
        if draft.models.is_none() {
            let choices = self.comparison_models(&draft.task);
            if choices.len() >= 2 { draft.models = Some([choices[0].clone(), choices[1].clone()]); }
        }
        let Some([a, b]) = &draft.models else {
            return self.clarify_comparison(draft, "No encontré dos modelos distintos disponibles. Indica «usa <modelo A> y <modelo B>» o «cancelar».");
        };
        let args = json!({"repo": repo, "task": draft.task, "model": a, "other_model": b});
        match self.propose_comparison(&Call { tool: LAUNCH.into(), args }) {
            ToolOutcome::Ask(question) => question,
            ToolOutcome::Result(reason) => {
                let reason = reason.trim_start_matches("refused: ");
                let message = format!("{reason}\nNo lancé nada. {EDIT} También puedes corregir la ruta o cancelar.");
                self.clarify_comparison(draft, &message)
            }
        }
    }
}

// A focused pair belongs to the conversation that launched or explicitly opened it.
// Do not silently switch the meaning of A/B when an older job stops in the background.
struct Focus {
    conversation: Option<String>,
    ids: [String; 2],
    /// The chat that launched the pair, until its report is told there; none for one that was only opened.
    origin: Option<Origin>,
}

impl Aether {
    pub(super) fn focus_pair(&self, pair: &crate::persistence::missions::MissionComparison, launching: bool) {
        let conversation = self.conversation_key();
        let origin = launching.then(|| self.origin());
        let mut state = self.comparison_state.lock().unwrap();
        state.draft = None;
        if state.focus.as_ref().is_some_and(|f| f.ids == pair.ids && f.conversation == conversation) { return; }
        state.focus = Some(Focus { conversation, ids: pair.ids.clone(), origin });
    }

    fn focused_pair(&self) -> Option<[String; 2]> {
        let key = self.conversation_key();
        let state = self.comparison_state.lock().unwrap();
        state.focus.as_ref().filter(|f| f.conversation == key).map(|f| f.ids.clone())
    }

    fn comparison_report(&self, id: &str, select: bool) -> String {
        let call = Call { tool: super::SHOW.into(), args: json!({"mission":id}) };
        let ToolOutcome::Result(raw) = self.read_comparison(&call, select) else { return "Comparación no disponible.".into() };
        let Ok(data) = serde_json::from_str(&raw) else { return raw.trim_start_matches("refused: ").to_owned() };
        super::display::present(&data, id).map(|(_, body)| body).unwrap_or_else(|why| why)
    }

    pub(super) fn follow_comparison(&self, text: &str) -> Option<String> {
        let folded = router::fold(text);
        let command = folded.trim_matches(['¿', '?', '.', '!']);
        let focused = self.focused_pair();
        for view in ["muestrame la comparacion", "ver comparacion", "ver la comparacion",
                "compara los resultados", "muestrame las propuestas", "como van los dos agentes",
                "cual de los dos es mejor", "quien va ganando"] {
            if command == view {
                return Some(match &focused {
                    Some(ids) => self.comparison_report(&ids[0], true),
                    None => "No hay una comparación seleccionada. Escribe «mis comparaciones» y luego «ver comparación <id>».".into(),
                });
            }
            if let Some(id) = command.strip_prefix(view).and_then(|s| s.strip_prefix(' ')) {
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return Some(self.comparison_report(id, true));
                }
            }
        }
        let ids = focused?;
        let pair = self.comparisons().into_iter().find(|p| p.ids == ids)?;
        self.comparison_choice(text, &pair)
    }

    /// The pair this mission belongs to, while its report is still to come. The chat open now does not matter.
    fn awaited_pair(&self, id: &str) -> Option<[String; 2]> {
        let state = self.comparison_state.lock().unwrap();
        state.focus.as_ref().filter(|f| f.origin.is_some() && f.ids.iter().any(|side| side == id)).map(|f| f.ids.clone())
    }

    /// Whether the report of its pair will tell how this mission went. Next to a discarded one it speaks for itself.
    pub(in crate::aether) fn comparison_leads(&self, id: &str) -> bool {
        let Some(ids) = self.awaited_pair(id) else { return false };
        let live = self.missions.lock().unwrap();
        ids.iter().all(|side| live.iter().any(|m| m.request.id == *side && !m.discarded))
    }

    /// Both watches can finish together or before launch returns. Take the origin of the report under
    /// one lock, then release it before reading Git/PNGs or bringing the model back.
    pub(in crate::aether) fn comparison_settled(&self, id: &str) {
        let Some(ids) = self.awaited_pair(id) else { return };
        let (whole, stopped) = {
            let live = self.missions.lock().unwrap();
            let sides = ids.each_ref().map(|side| live.iter().find(|m| m.request.id == *side && !m.discarded));
            if sides.iter().flatten().any(|m| m.settled.is_none()) { return; }
            (sides.iter().all(Option::is_some), sides.iter().flatten().any(|m| m.request.id == id && m.stopped_by_user()))
        };
        let origin = {
            let mut state = self.comparison_state.lock().unwrap();
            state.focus.as_mut().filter(|f| f.ids == ids).and_then(|f| f.origin.take())
        };
        // Without one of the two there is no pair to report, nor anything left to wait for.
        let (Some(origin), Some(memory), true) = (origin, self.assistant.memory(), whole) else { return };
        let text = self.comparison_report(&ids[0], false);
        let engine = self.me.get().cloned().unwrap_or_default();
        // The model does not go on from an end the user gave.
        Aether::arrive(&engine, &self.sink, &memory, &origin, text, (!stopped).then_some(""));
    }
}

impl Aether {
    pub(in crate::aether) fn comparison_revision(&self, pair: &Pair, text: &str) -> Option<String> {
        let left = &pair.candidates[0];
        if matches!(router::fold(text).trim_matches(['¿', '?', '.']), "ver modelos" | "que modelos hay" | "cambiar modelos") {
            let task = left.original.clone()?;
            let choices = self.comparison_models(&task);
            let menu = if choices.is_empty() { "No encontré modelos disponibles.".to_owned() }
                else { format!("Modelos disponibles: {}.", choices.join(", ")) };
            return Some(self.clarify_comparison(Draft {
                conversation: self.conversation_key(), expires: crate::assistant::actions::NO_DEADLINE,
                task, repo: Some(left.mission.plan.repo.to_string_lossy().into_owned()),
                models: Some(pair.record.models.clone()),
            }, &format!("{menu}\nA: {} · B: {}. Elige con «usa <modelo A> y <modelo B>» o cambia uno por nombre. No lancé nada.", pair.record.models[0], pair.record.models[1])));
        }
        let models = request::change(text, pair.record.models.clone())?;
        let draft = Draft {
            conversation: self.conversation_key(),
            expires: crate::assistant::actions::NO_DEADLINE,
            task: left.original.clone()?,
            repo: Some(left.mission.plan.repo.to_string_lossy().into_owned()),
            models: Some(models),
        };
        Some(self.offer_comparison(draft))
    }

    pub(super) fn natural_request(&self, text: &str) -> Option<String> {
        let conversation = self.conversation_key();
        let draft = self.comparison_state.lock().unwrap().draft.take();
        if let Some(request) = request::request(text) {
            return Some(self.offer_comparison(Draft {
                conversation, expires: crate::assistant::actions::NO_DEADLINE,
                repo: self.comparison_repo(&request.task), task: request.task,
                models: request.models,
            }));
        }
        let mut draft = draft.filter(|d| d.conversation == conversation && d.expires >= now_ms())?;
        if let Some(repo) = path_reply(text) {
            draft.repo = Some(repo);
        } else if let Some((_, task)) = text.split_once(':').filter(|(key, _)| router::fold(key) == "tarea") {
            draft.task = task.trim().to_owned();
            if draft.repo.is_none() { draft.repo = self.comparison_repo(&draft.task); }
        } else if matches!(router::fold(text).as_str(), "cancelar" | "cancela" | "no") {
            return Some("Comparación cancelada. No lancé ningún agente.".into());
        } else if let Some(models) = request::change(text, draft.models.clone().unwrap_or_default()) {
            draft.models = Some(models);
        } else {
            return None;
        }
        Some(self.offer_comparison(draft))
    }
}
