//! `/merge` and `/discard` (aether-tui-terminal-manager S13): the only ways a mission's work reaches the user's tree or
//! is thrown away, and only from a command the user typed. They run only from `run_direct`: the model's tool table
//! (`run_tool_recorded`, `RULES`) does not name them, and `run_op` refuses them unless the user said yes.
//!
//! Both are AETHER's own operations (`Op`), like a dispatch: they need the git runner and the run's missions, which the
//! terminal registry has neither of. Each reads every precondition first (`dispatch::integrate`) and refuses in one
//! sentence before anything is asked; the card says what will happen; after the yes everything is read again and
//! compared with what the card showed, the audit row goes in (`run_op`) and only then git runs.
use super::super::dispatch::integrate::{self, changes_word, commits_word, named, DiscardFacts, MergeFacts};
use super::super::dispatch::tools::Mission;
use super::super::dispatch::worktree::Plan;
use crate::aether::protocol::Call;
use crate::aether::{Aether, Op, ToolOutcome};
use crate::assistant::clean;

pub(super) const MERGE: &str = "merge_mission";
pub(super) const DISCARD: &str = "discard_mission";

const NO_HOST: &str = "no puedo comprobar si el agente de la misión sigue activo (no hay conexión con el host de terminales); no borro nada mientras no lo sepa";

fn short(id: &str) -> &str { &id[..id.len().min(7)] }

/// What a `/merge` asks the user, and what its yes is checked against.
#[derive(Debug, Clone)]
pub(in crate::aether) struct MergeOp {
    id: String,
    slug: String,
    plan: Plan,
    facts: MergeFacts,
    /// Whether the mission's agent still runs (`None`: the host could not say). A warning, never a refusal.
    alive: Option<bool>,
    hosted: String,
}

impl MergeOp {
    pub(in crate::aether) fn target(&self) -> String {
        format!("{} | {} <- {} | {}", self.plan.repo.to_string_lossy(), self.facts.source_branch, self.plan.branch, short(&self.facts.tip))
    }

    /// One sentence: the question says it, the card starts with it.
    pub(in crate::aether) fn summary(&self) -> String {
        let f = &self.facts;
        let size = f.stat.last().map(|s| format!("; {}", clean(s, 120))).unwrap_or_default();
        let agent = match self.alive {
            Some(false) => String::new(),
            Some(true) => format!("; ojo: su agente sigue activo (t-{}) y solo se integra lo que ya está commiteado ahora", self.hosted),
            None => "; no pude comprobar si su agente sigue activo: solo se integra lo que ya está commiteado ahora".to_owned(),
        };
        format!(
            "integrar la rama {} de la misión «{}» ({}{size}, hasta el commit {}) en tu rama {} de {} (commit {}) con git merge --no-ff --no-edit; si hay conflictos lo aborto y tu repositorio queda como estaba; no subo nada (sin push), no toco otras ramas y conservo la rama y el worktree de la misión{agent}",
            self.plan.branch, self.slug, commits_word(f.commits), short(&f.tip), f.source_branch, clean(&self.plan.repo.to_string_lossy(), 200), short(&f.source_head),
        )
    }

    /// The card's lines under the sentence: `git diff --stat` of what the merge brings.
    pub(in crate::aether) fn details(&self) -> String {
        if self.facts.stat.is_empty() {
            return "\n(git no dio el resumen de cambios)".to_owned();
        }
        let lines: Vec<String> = self.facts.stat.iter().map(|l| format!("│ {}", clean(l, 160))).collect();
        format!("\ngit diff --stat {}...{}:\n{}", self.facts.source_branch, self.plan.branch, lines.join("\n"))
    }
}

/// What a `/discard` asks the user, and what its yes is checked against.
#[derive(Debug, Clone)]
pub(in crate::aether) struct DiscardOp {
    id: String,
    slug: String,
    plan: Plan,
    facts: DiscardFacts,
}

impl DiscardOp {
    pub(in crate::aether) fn target(&self) -> String {
        format!("{} | {} | {}", self.plan.repo.to_string_lossy(), self.plan.path.to_string_lossy(), self.plan.branch)
    }

    /// What would be lost, in words; `None` when nothing would.
    fn lost(&self) -> Option<String> {
        let f = &self.facts;
        let mut parts = Vec::new();
        if f.unmerged > 0 { parts.push(format!("{} que ninguna otra rama tiene", commits_word(f.unmerged))); }
        if !f.dirty.is_empty() { parts.push(format!("{} sin commitear ({})", changes_word(f.dirty.len()), clean(&named(&f.dirty), 300))); }
        (!parts.is_empty()).then(|| parts.join(" y "))
    }

    /// The danger that makes a plain «sí» not enough: work that exists nowhere else.
    fn danger(&self) -> Vec<String> {
        self.lost().map(|lost| format!("se pierden {lost}; no se puede deshacer desde aquí")).into_iter().collect()
    }

    pub(in crate::aether) fn summary(&self) -> String {
        let loss = match self.lost() {
            Some(lost) => format!("se perderán {lost}"),
            None => "no se pierde nada: sus commits ya están en otra rama y no tiene cambios sin commitear".to_owned(),
        };
        format!(
            "descartar la misión «{}»: borrar su worktree {} (git worktree remove --force) y su rama {} (git branch -D) en {}; {loss}; no toco tu árbol, tus otras ramas ni tus terminales",
            self.slug, clean(&self.plan.path.to_string_lossy(), 200), self.plan.branch, clean(&self.plan.repo.to_string_lossy(), 200),
        )
    }
}

impl Aether {
    /// The newest mission of this run with that id or slug.
    fn mission_named(&self, raw: &str) -> Result<Mission, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("falta decir qué misión: su id o su slug; /missions las lista".into());
        }
        self.missions.lock().unwrap().iter().rev().find(|m| m.request.id == raw || m.request.plan.slug == raw).cloned()
            .ok_or_else(|| format!("no hay ninguna misión «{}» en esta sesión; /missions las lista", clean(raw, 40)))
    }

    /// The mission with exactly that id, as it is now (a yes checks it again).
    fn mission_now(&self, id: &str) -> Result<Mission, String> {
        self.missions.lock().unwrap().iter().find(|m| m.request.id == id).cloned()
            .ok_or_else(|| "la misión ya no está en esta sesión".to_owned())
    }

    /// Whether the mission's terminal still runs; `None` when the host cannot be asked.
    fn mission_alive(&self, m: &Mission) -> Option<bool> {
        let list = self.assistant.terminals()?.list().ok()?;
        Some(list.iter().any(|s| s.id == m.hosted && s.alive))
    }

    /// `/merge <misión>`: every precondition, then one question. Nothing is written before the yes.
    pub(super) fn merge_mission(&self, call: &Call) -> ToolOutcome {
        self.state("investigando");
        let m = match self.mission_named(&call.text("mission")) { Ok(m) => m, Err(why) => return self.refuse(MERGE, &why) };
        if m.discarded {
            return self.refuse(MERGE, &format!("la misión «{}» ya se descartó: su rama ya no existe", m.request.plan.slug));
        }
        if let Err(why) = self.mission_repo_allowed(&m.request.plan.repo) {
            return self.refuse(MERGE, &format!("{why}; no integro nada"));
        }
        let facts = match integrate::merge_facts(&*self.runner, &m.request.plan) { Ok(f) => f, Err(why) => return self.refuse(MERGE, &why) };
        let op = MergeOp { id: m.request.id.clone(), slug: m.request.plan.slug.clone(), plan: m.request.plan.clone(), facts, alive: self.mission_alive(&m), hosted: m.hosted.clone() };
        self.ask_op(Op::MergeMission(Box::new(op)), vec![])
    }

    /// `/discard <misión>`: refused while its agent runs; the question says what would be lost, and losing work needs
    /// the exact phrase instead of a plain «sí». Nothing is deleted before the answer.
    pub(super) fn discard_mission(&self, call: &Call) -> ToolOutcome {
        self.state("investigando");
        let m = match self.mission_named(&call.text("mission")) { Ok(m) => m, Err(why) => return self.refuse(DISCARD, &why) };
        if m.discarded {
            return self.refuse(DISCARD, &format!("la misión «{}» ya se descartó", m.request.plan.slug));
        }
        if let Err(why) = self.agent_stopped(&m) {
            return self.refuse(DISCARD, &why);
        }
        if let Err(why) = self.mission_repo_allowed(&m.request.plan.repo) {
            return self.refuse(DISCARD, &format!("{why}; no borro nada"));
        }
        let facts = match integrate::discard_facts(&*self.runner, &m.request.plan) { Ok(f) => f, Err(why) => return self.refuse(DISCARD, &why) };
        let op = DiscardOp { id: m.request.id.clone(), slug: m.request.plan.slug.clone(), plan: m.request.plan.clone(), facts };
        let danger = op.danger();
        self.ask_op(Op::DiscardMission(Box::new(op)), danger)
    }

    /// A discard waits until the mission's agent no longer runs, and until that can be told.
    fn agent_stopped(&self, m: &Mission) -> Result<(), String> {
        match self.mission_alive(m) {
            Some(false) => Ok(()),
            Some(true) => Err(format!(
                "el agente de la misión «{}» sigue activo (t-{}): detén el agente primero con /stop t-{} y vuelve a pedir /discard",
                m.request.plan.slug, m.hosted, m.hosted,
            )),
            None => Err(NO_HOST.to_owned()),
        }
    }

    /// After the yes (inside `run_op`, so the audit row already exists): the same mission, the same facts, the merge.
    pub(in crate::aether) fn run_merge(&self, op: &MergeOp) -> Result<String, String> {
        let m = self.mission_now(&op.id).map_err(|why| format!("{why}; no integré nada"))?;
        if m.discarded || m.request.plan != op.plan {
            return Err("la misión cambió desde la pregunta; no integré nada".into());
        }
        self.mission_repo_allowed(&op.plan.repo).map_err(|why| format!("{why}; no integré nada"))?;
        let merged = integrate::merge(&*self.runner, &op.plan, &op.facts)?;
        if let Some(x) = self.missions.lock().unwrap().iter_mut().find(|x| x.request.id == op.id) {
            x.merged = Some(merged.commit.clone());
        }
        let moved = if merged.exact { String::new() } else { " Ojo: el commit de merge no tiene exactamente los padres de la pregunta (alguna rama se movió mientras); revísalo con git log.".to_owned() };
        Ok(format!(
            "Integré la rama {} ({}) en tu rama {} de {} con el commit de merge {} (git merge --no-ff). No subí nada (sin push), no toqué otras ramas y la rama y el worktree de la misión siguen ahí; /discard {} los borra cuando quieras.{moved}",
            op.plan.branch, commits_word(op.facts.commits), op.facts.source_branch, op.plan.repo.to_string_lossy(), short(&merged.commit), op.slug,
        ))
    }

    /// After the yes (and the phrase when work would be lost): the agent still stopped, the same facts, the deletion.
    pub(in crate::aether) fn run_discard(&self, op: &DiscardOp) -> Result<String, String> {
        let m = self.mission_now(&op.id).map_err(|why| format!("{why}; no borré nada"))?;
        if m.discarded || m.request.plan != op.plan {
            return Err("la misión cambió desde la pregunta; no borré nada".into());
        }
        self.agent_stopped(&m).map_err(|why| format!("{why}; no borré nada"))?;
        self.mission_repo_allowed(&op.plan.repo).map_err(|why| format!("{why}; no borré nada"))?;
        integrate::discard(&*self.runner, &op.plan, &op.facts)?;
        if let Some(x) = self.missions.lock().unwrap().iter_mut().find(|x| x.request.id == op.id) {
            x.discarded = true;
            x.settled.get_or_insert_with(|| "descartada con /discard".to_owned());
        }
        let lost = op.lost().map(|lost| format!(" Se perdieron {lost}.")).unwrap_or_default();
        Ok(format!(
            "Descarté la misión «{}»: borré su worktree {} y su rama {}.{lost} Tu árbol, tus otras ramas y tus terminales no se tocaron.",
            op.slug, op.plan.path.to_string_lossy(), op.plan.branch,
        ))
    }
}
