//! `/merge` and `/discard` (aether-tui-terminal-manager S13): the only ways a mission's work reaches the user's tree or
//! is thrown away, and only from a command the user typed. They run only from `run_direct`: the model's tool table
//! (`run_tool_recorded`, `RULES`) does not name them, and `run_op` refuses them unless the user said yes.
//!
//! Both are AETHER's own operations (`Op`), like a dispatch: they need the git runner and the run's missions, which the
//! terminal registry has neither of. Each reads every precondition first (`dispatch::integrate`) and refuses in one
//! sentence before anything is asked; the card says what will happen; after the yes everything is read again and
//! compared with what the card showed (`merge_ready`, `discard_ready`), and only then the audit row goes in (`run_op`)
//! and git runs (`run_merge`, `run_discard`). A yes that the check stops runs nothing and leaves no row.
//!
//! A mission's agent counts as running while ANY terminal of the host runs in its worktree: the one it was dispatched
//! in (`Mission::hosted`, which a `/restart` moves to the new terminal) and every other one whose folder, or whose
//! running agent's reported folder, is the worktree or inside it.
use super::super::dispatch::integrate::{self, changes_word, commits_word, named, regenerable, DiscardFacts, MergeFacts};
use super::super::dispatch::tools::Mission;
use super::super::dispatch::worktree::Plan;
use crate::aether::protocol::Call;
use crate::aether::{Aether, ConfirmPart, Op, ToolOutcome};
use crate::assistant::{clean, norm};
use crate::terminal::protocol::SessionInfo;

pub(super) const MERGE: &str = "merge_mission";
pub(super) const DISCARD: &str = "discard_mission";

const NO_HOST: &str = "no puedo comprobar si el agente de la misión sigue activo (no hay conexión con el host de terminales); no borro nada mientras no lo sepa";

fn short(id: &str) -> &str { &id[..id.len().min(7)] }

/// A folder as the comparisons read it: `norm` (slashes, case on Windows, no trailing slash) without a `\\?\` prefix.
fn folder_key(path: &str) -> String {
    let n = norm(path);
    n.strip_prefix("//?/").map(str::to_owned).unwrap_or(n)
}

/// Whether `path` is `folder` or inside it. Nothing is inside an empty one.
pub(in crate::aether) fn inside(folder: &str, path: &str) -> bool {
    let (root, path) = (folder_key(folder), folder_key(path));
    !root.is_empty() && (path == root || path.starts_with(&format!("{root}/")))
}

/// The alive terminals of `list` that run in `folder` or inside it, the mission's own `hosted` one first: its own id,
/// its folder, or the folder a running agent of it reported (a console shell's agent).
pub(in crate::aether) fn live_in(list: &[SessionInfo], hosted: &str, folder: &str) -> Vec<String> {
    let mut ids: Vec<String> = list.iter()
        .filter(|s| s.alive && (s.id == hosted || inside(folder, &s.cwd) || s.agents.iter().any(|a| a.running() && inside(folder, &a.cwd))))
        .map(|s| s.id.clone()).collect();
    ids.sort_by_key(|id| id != hosted);
    ids
}

/// `t-a, t-b`, bounded.
fn refs(ids: &[String]) -> String { named(&ids.iter().map(|i| format!("t-{i}")).collect::<Vec<_>>()) }

/// `/stop t-a`, `/stop t-a y /stop t-b`, `/stop t-a, /stop t-b y /stop t-c`.
fn stops(ids: &[String]) -> String {
    let all: Vec<String> = ids.iter().map(|i| format!("/stop t-{i}")).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} y {last}", rest.join(", ")),
        _ => all.join(""),
    }
}

/// `1 ruta ignorada por git`, `3 rutas ignoradas por git`.
fn ignored_word(n: usize) -> String { if n == 1 { "1 ruta ignorada por git".into() } else { format!("{n} rutas ignoradas por git") } }

/// What a `/merge` asks the user, and what its yes is checked against.
#[derive(Debug, Clone)]
pub(in crate::aether) struct MergeOp {
    id: String,
    slug: String,
    plan: Plan,
    facts: MergeFacts,
    /// The terminals still running in the mission's worktree (`None`: the host could not say). A warning, never a refusal.
    alive: Option<Vec<String>>,
    hosted: String,
}

impl MergeOp {
    pub(in crate::aether) fn review_binding(&self) -> (&str, &str, &str, &str) {
        (&self.id, &self.plan.branch, &self.facts.source_head, &self.facts.tip)
    }

    pub(in crate::aether) fn target(&self) -> String {
        format!("{} | {} <- {} | {}", self.plan.repo.to_string_lossy(), self.facts.source_branch, self.plan.branch, short(&self.facts.tip))
    }

    /// One sentence: the question says it, the card starts with it.
    pub(in crate::aether) fn summary(&self) -> String {
        let f = &self.facts;
        let size = f.stat.last().map(|s| format!("; {}", clean(s, 120))).unwrap_or_default();
        const ONLY_NOW: &str = "solo se integra lo que ya está commiteado ahora";
        let agent = match self.alive.as_deref() {
            Some([]) => String::new(),
            Some([one]) if *one == self.hosted => format!("; ojo: su agente sigue activo (t-{one}) y {ONLY_NOW}"),
            Some([one]) => format!("; ojo: sigue activa una terminal dentro de su worktree (t-{one}) y {ONLY_NOW}"),
            Some(many) => format!("; ojo: siguen activas {} terminales dentro de su worktree ({}) y {ONLY_NOW}", many.len(), refs(many)),
            None => format!("; no pude comprobar si su agente sigue activo: {ONLY_NOW}"),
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

    /// `summary` and `details` said apart for the card (chat-prompts-y-estado S1a): the merge, then git's own lines.
    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(self.summary())];
        if !self.facts.stat.is_empty() {
            let lines: Vec<String> = self.facts.stat.iter().map(|l| clean(l, 160)).collect();
            parts.push(ConfirmPart::data(format!("git diff --stat {}...{}", self.facts.source_branch, self.plan.branch), lines.join("\n")));
        }
        parts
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

    /// The ignored paths a build or an install makes again (wholly ignored build folders, `regenerable`), and the rest.
    fn ignored(&self) -> (Vec<String>, Vec<String>) {
        let all = &self.facts.ignored;
        all.iter().cloned().partition(|p| regenerable(p, all))
    }

    /// What would be lost, in words; `None` when nothing would (ignored build output aside, see `regenerated`).
    fn lost(&self) -> Option<String> {
        let f = &self.facts;
        let (_, kept) = self.ignored();
        let mut parts = Vec::new();
        if f.unmerged > 0 { parts.push(format!("{} que ninguna otra rama tiene", commits_word(f.unmerged))); }
        if !f.dirty.is_empty() { parts.push(format!("{} sin commitear ({})", changes_word(f.dirty.len()), clean(&named(&f.dirty), 300))); }
        if !kept.is_empty() { parts.push(format!("{} ({})", ignored_word(kept.len()), clean(&named(&kept), 300))); }
        (!parts.is_empty()).then(|| parts.join(" y "))
    }

    /// The ignored build output and dependencies that go too, in words (`se borra` / `se borró`); `None` when there is none.
    fn regenerated(&self, verb: (&str, &str)) -> Option<String> {
        let (regen, _) = self.ignored();
        let (verb, can) = if regen.len() == 1 { (verb.0, "se puede") } else { (verb.1, "se pueden") };
        (!regen.is_empty()).then(|| format!("{verb} {} que {can} regenerar ({})", ignored_word(regen.len()), clean(&named(&regen), 300)))
    }

    /// The danger that makes a plain «sí» not enough: work that exists nowhere else.
    fn danger(&self) -> Vec<String> {
        self.lost().map(|lost| format!("se pierden {lost}; no se puede deshacer desde aquí")).into_iter().collect()
    }

    pub(in crate::aether) fn summary(&self) -> String {
        let regen = self.regenerated(("también se borra", "también se borran"));
        let loss = match (self.lost(), regen) {
            (Some(lost), None) => format!("se perderán {lost}"),
            (Some(lost), Some(regen)) => format!("se perderán {lost}; {regen}"),
            (None, Some(regen)) => format!("no se pierde trabajo: sus commits ya están en otra rama y no tiene cambios sin commitear; {regen}"),
            (None, None) => "no se pierde nada: sus commits ya están en otra rama y no tiene cambios sin commitear".to_owned(),
        };
        format!(
            "descartar la misión «{}»: borrar su worktree {} (git worktree remove --force) y su rama {} (git branch -D) en {}; {loss}; no toco tu árbol, tus otras ramas ni tus terminales",
            self.slug, clean(&self.plan.path.to_string_lossy(), 200), self.plan.branch, clean(&self.plan.repo.to_string_lossy(), 200),
        )
    }
}

impl Aether {
    /// The newest mission of this run with that id or slug.
    pub(in crate::aether) fn mission_named(&self, raw: &str) -> Result<Mission, String> {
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

    /// The terminals still running in the mission's worktree (`live_in`); `None` when the host cannot be asked.
    fn mission_alive(&self, m: &Mission) -> Option<Vec<String>> {
        let list = self.assistant.terminals()?.list().ok()?;
        Some(live_in(&list, &m.hosted, &m.request.plan.path.to_string_lossy()))
    }

    /// After a `/restart` of a mission's agent said yes and started `new` (a terminal action, `run_pending`): the mission
    /// follows its agent, so `/missions`, `/discard` and `/merge` name the terminal that runs it now.
    pub(in crate::aether) fn mission_restarted(&self, target: &str, new: &str) -> Result<(), &'static str> {
        use super::super::dispatch::watch::INTERRUPTED;
        use super::deliver::{Phase, Track};
        const UNBOUND: &str = "No pude confirmar el nuevo vínculo de la misión. Revisa la terminal antes de continuar; no reenvié la tarea.";
        let old = target.strip_prefix("t-").ok_or(UNBOUND)?;
        let previous = {
            let mut missions = self.missions.lock().unwrap();
            let mut linked = missions.iter().filter(|m| m.hosted == old
                && m.failed.as_deref().is_some_and(|why| why.starts_with(INTERRUPTED)));
            let Some(previous) = linked.next().cloned() else {
                // Ordinary typed restarts keep their previous host-rebinding behavior.
                for m in missions.iter_mut().filter(|m| m.hosted == old) { m.hosted = new.to_owned(); }
                return Ok(());
            };
            if linked.next().is_some() || previous.discarded || previous.merged.is_some() { return Err(UNBOUND); }
            previous
        };
        // Never hold the mission mutex while asking the terminal host.
        let terminals = self.assistant.terminals().and_then(|t| t.list().ok()).ok_or(UNBOUND)?;
        let mut old_hosts = terminals.iter().filter(|s| s.id == old);
        let prior = old_hosts.next().ok_or(UNBOUND)?;
        if old_hosts.next().is_some() || prior.program != previous.request.program
            || prior.alive || norm(&prior.cwd) != norm(&previous.request.plan.path.to_string_lossy()) { return Err(UNBOUND); }
        let linked = prior.linked_session_id.as_deref().filter(|id| !id.is_empty()).ok_or(UNBOUND)?;
        let mut new_hosts = terminals.iter().filter(|s| s.id == new);
        let resumed = new_hosts.next().ok_or(UNBOUND)?;
        if new_hosts.next().is_some() || !resumed.alive || resumed.program != previous.request.program
            || resumed.started_ms <= prior.started_ms
            || norm(&resumed.cwd) != norm(&previous.request.plan.path.to_string_lossy())
            || resumed.linked_session_id.as_deref() != Some(linked)
            || crate::assistant::actions::hosted_except(&terminals, linked, Some(new)).is_some() { return Err(UNBOUND); }
        let delivery = {
            let mut missions = self.missions.lock().unwrap();
            let current = missions.iter_mut().find(|m| m.request.id == previous.request.id && m.hosted == old
                && m.started_ms == previous.started_ms && !m.discarded && m.merged.is_none()
                && m.failed == previous.failed && m.settled_ms == previous.settled_ms).ok_or(UNBOUND)?;
            let mut deliveries = self.mission_deliveries.lock().unwrap();
            current.hosted = new.to_owned();
            current.settled = None;
            current.failed = None;
            current.settled_ms = None;
            current.ready = None;
            let track = std::sync::Arc::new(Track::new(current));
            // Never arm another first delivery. Missing evidence cannot establish that no text was sent.
            let sent = deliveries.get(&previous.request.id).is_some_and(|old| old.sent());
            track.set(if sent { Phase::Sent } else { Phase::PossiblyWritten });
            deliveries.insert(previous.request.id.clone(), track.clone());
            track
        };
        let saved = self.assistant.memory().is_some_and(|memory| {
            memory.mission_stage_rebind(old, prior.started_ms, &crate::persistence::missions::MissionStage {
                id: previous.request.id.clone(), created_ms: previous.started_ms,
                hosted: new.to_owned(), program: resumed.program.clone(), host_started_ms: Some(resumed.started_ms),
                phase: crate::aether::mission_card::Phase::Started, observed_ms: crate::collector::now_ms(),
            }).unwrap_or(false)
        });
        self.spawn_mission_watch(previous.request, delivery, previous.started_ms, resumed.started_ms);
        if saved { Ok(()) } else { Err("La vigilancia continúa, pero no pude guardar el vínculo de la misión para la próxima apertura.") }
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
        if self.integrators.changed(&m.request.id, &facts.tip) {
            return self.refuse(MERGE, "la rama de resolución cambió desde la comprobación de Aether; no integro un commit sin comprobar");
        }
        let op = MergeOp { id: m.request.id.clone(), slug: m.request.plan.slug.clone(), plan: m.request.plan.clone(), facts, alive: self.mission_alive(&m), hosted: m.hosted.clone() };
        self.ask_op(Op::MergeMission(Box::new(op)), vec![])
    }

    /// This entry is reachable only from run_direct, never from a model's batch_actions.
    pub(super) fn discard_many(&self, names: &str) -> ToolOutcome {
        if names.contains(':') { return self.refuse(DISCARD, "resuelve cada fase nocturna por separado"); }
        let calls: Vec<_> = names.split(',').map(|name| Call {
            tool: DISCARD.into(), args: serde_json::json!({"mission": name.trim()}),
        }).collect();
        let mut seen = std::collections::HashSet::new();
        self.collect_actions(&calls, |call| {
            let mission = match self.mission_named(&call.text("mission")) {
                Ok(m) => m,
                Err(why) => return self.refuse(DISCARD, &why),
            };
            if !seen.insert(mission.request.id.clone()) {
                return self.refuse(DISCARD, "no repitas la misma misión por id o nombre");
            }
            self.prepare_discard(mission)
        })
    }

    /// `/discard <misión>`: refused while a terminal runs in its worktree; the question says what would be lost, and
    /// losing work (gitignored files that no build makes again included) needs the exact phrase instead of a plain «sí».
    /// Nothing is deleted before the answer.
    pub(super) fn discard_mission(&self, call: &Call) -> ToolOutcome {
        self.state("investigando");
        let m = match self.mission_named(&call.text("mission")) { Ok(m) => m, Err(why) => return self.refuse(DISCARD, &why) };
        self.prepare_discard(m)
    }

    fn prepare_discard(&self, m: Mission) -> ToolOutcome {
        if m.discarded {
            return self.refuse(DISCARD, &format!("la misión «{}» ya se descartó", m.request.plan.slug));
        }
        if let Err(why) = self.mission_repo_allowed(&m.request.plan.repo) {
            return self.refuse(DISCARD, &format!("{why}; no borro nada"));
        }
        // Whether the folder is still the mission's own worktree comes first: only then do the terminals in it count.
        let facts = match integrate::discard_facts(&*self.runner, &m.request.plan) { Ok(f) => f, Err(why) => return self.refuse(DISCARD, &why) };
        if let Err(why) = self.agent_stopped(&m) {
            return self.refuse(DISCARD, &why);
        }
        let op = DiscardOp { id: m.request.id.clone(), slug: m.request.plan.slug.clone(), plan: m.request.plan.clone(), facts };
        let danger = op.danger();
        self.ask_op(Op::DiscardMission(Box::new(op)), danger)
    }

    /// A discard waits until no terminal runs in the mission's worktree, and until that can be told.
    fn agent_stopped(&self, m: &Mission) -> Result<(), String> {
        let slug = &m.request.plan.slug;
        match self.mission_alive(m).as_deref() {
            Some([]) => Ok(()),
            Some([one]) if *one == m.hosted => Err(format!(
                "el agente de la misión «{slug}» sigue activo (t-{one}): detén el agente primero con /stop t-{one} y vuelve a pedir /discard",
            )),
            Some([one]) => Err(format!(
                "sigue activa una terminal dentro del worktree de la misión «{slug}» (t-{one}): detenla primero con /stop t-{one} y vuelve a pedir /discard",
            )),
            Some(many) => Err(format!(
                "siguen activas {} terminales dentro del worktree de la misión «{slug}» ({}): detenlas primero con {} y vuelve a pedir /discard",
                many.len(), refs(many), stops(many),
            )),
            None => Err(NO_HOST.to_owned()),
        }
    }

    /// After the yes and before the audit row (`run_op`): the same mission, the same facts. A refusal here runs nothing.
    pub(in crate::aether) fn merge_ready(&self, op: &MergeOp) -> Result<(), String> {
        if self.cloud_git_only(&op.plan.repo) { return Err(crate::aether::cloud_policy::CLOUD_ALTERNATIVE.into()); }
        let m = self.mission_now(&op.id).map_err(|why| format!("{why}; no integré nada"))?;
        if m.discarded || m.request.plan != op.plan {
            return Err("la misión cambió desde la pregunta; no integré nada".into());
        }
        self.mission_repo_allowed(&op.plan.repo).map_err(|why| format!("{why}; no integré nada"))?;
        integrate::merge_check(&*self.runner, &op.plan, &op.facts)
    }

    /// After `merge_ready` and the audit row: the merge of the commit the card showed.
    pub(in crate::aether) fn run_merge(&self, op: &MergeOp) -> Result<String, String> {
        let feed = self.merge_feed(&op.plan.repo);
        feed.send("Integrando", &format!("{} → {}", op.plan.branch, op.facts.source_branch), crate::aether::merge_activity::Phase::Running);
        let result = integrate::merge(&*self.runner, &op.plan, &op.facts);
        feed.finish(&result);
        let merged = result?;
        if let Some(x) = self.missions.lock().unwrap().iter_mut().find(|x| x.request.id == op.id) {
            x.merged = Some(merged.commit.clone());
        }
        let moved = if merged.exact { String::new() } else { " Ojo: el commit de merge no tiene exactamente los padres de la pregunta (alguna rama se movió mientras); revísalo con git log.".to_owned() };
        // The merge took the card's exact commit: what the mission branch got after it stays out, and the user is told.
        let (branch, tip, slug) = (&op.plan.branch, short(&op.facts.tip), &op.slug);
        let later = match merged.later {
            Some(0) => String::new(),
            Some(1) => format!(" Ojo: después de la pregunta llegó 1 commit nuevo a la rama {branch} y NO se integró: integré solo hasta el commit {tip} de la pregunta; /merge {slug} lo integra."),
            Some(n) => format!(" Ojo: después de la pregunta llegaron {n} commits nuevos a la rama {branch} y NO se integraron: integré solo hasta el commit {tip} de la pregunta; /merge {slug} los integra."),
            None => format!(" Ojo: no pude contar si la rama {branch} recibió commits después de la pregunta; integré solo hasta el commit {tip} de la pregunta: revísalo con git log {tip}..{branch}."),
        };
        Ok(format!(
            "Integré la rama {} ({}) en tu rama {} de {} con el commit de merge {} (git merge --no-ff). No subí nada (sin push), no toqué otras ramas y la rama y el worktree de la misión siguen ahí; /discard {} los borra cuando quieras.{later}{moved}",
            op.plan.branch, commits_word(op.facts.commits), op.facts.source_branch, op.plan.repo.to_string_lossy(), short(&merged.commit), op.slug,
        ))
    }

    /// After the yes (and the phrase when work would be lost) and before the audit row (`run_op`): no terminal runs in
    /// the worktree, the same facts. A refusal here deletes nothing.
    pub(in crate::aether) fn discard_ready(&self, op: &DiscardOp) -> Result<(), String> {
        let m = self.mission_now(&op.id).map_err(|why| format!("{why}; no borré nada"))?;
        if m.discarded || m.request.plan != op.plan {
            return Err("la misión cambió desde la pregunta; no borré nada".into());
        }
        self.agent_stopped(&m).map_err(|why| format!("{why}; no borré nada"))?;
        self.mission_repo_allowed(&op.plan.repo).map_err(|why| format!("{why}; no borré nada"))?;
        integrate::discard_check(&*self.runner, &op.plan, &op.facts)
    }

    /// After `discard_ready` and the audit row: the deletion.
    pub(in crate::aether) fn run_discard(&self, op: &DiscardOp) -> Result<String, String> {
        integrate::discard(&*self.runner, &op.plan)?;
        if let Some(x) = self.missions.lock().unwrap().iter_mut().find(|x| x.request.id == op.id) {
            x.discarded = true;
            x.settled.get_or_insert_with(|| "descartada con /discard".to_owned());
        }
        // The images shared with its agent existed while the mission did.
        crate::aether::shared_images::release(&crate::aether::shared_images::base(), &crate::aether::shared_images::mission_key(&op.id));
        self.spawn_scheduled_tick();
        let lost = op.lost().map(|lost| format!(" Se perdieron {lost}.")).unwrap_or_default();
        let regen = op.regenerated(("También se borró", "También se borraron")).map(|r| format!(" {r}.")).unwrap_or_default();
        Ok(format!(
            "Descarté la misión «{}»: borré su worktree {} y su rama {}.{lost}{regen} Tu árbol, tus otras ramas y tus terminales no se tocaron.",
            op.slug, op.plan.path.to_string_lossy(), op.plan.branch,
        ))
    }
}
