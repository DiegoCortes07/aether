//! The workbench coordinator: keeps every running encargo moving after the chat turn that started it ended.
//!
//! The tick (`scheduled_tick`, whenever a mission settles) reads the settled mission's real worktree into the journal and
//! wakes the model. The wake is NOT a chat turn: it is one bounded model call on its own thread that never holds
//! `self.turn` and has no tools; the model answers with a JSON decision that Rust validates against the encargo's limits
//! and executes (notes, plan steps done, the next mission or the end). A reply that cannot be used is retried once with the
//! reason; a second failure leaves the encargo paused. YOLO lifts the encargo's own limits only: the budget caps, the
//! allowed roots, the stop epoch («parar todo») and the rule that nothing is pushed or merged hold in every mode.
//!
//! The launches were approved once by the encargo's confirmation; each is audited (`workbench_mission_launch`).
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;

use super::{self as wb, Area, EntryKind, LaunchCheck, Refusal, Status, Workbench};
use crate::aether::dispatch::tools::{new_shortid, Mission, MissionRequest, Motive};
use crate::aether::dispatch::worktree;
use crate::aether::pipeline::{KNOWN_PROGRAMS, TASK_CHARS};
use crate::aether::waits::Origin;
use crate::aether::Aether;
use crate::assistant::actions::launch;
use crate::assistant::clean;
use crate::model::Agent;
use crate::persistence::{AuditEntry, Memory};

/// Answers one wake: the prompt in, the model's raw reply out. Tests replace the model call with their own.
pub(in crate::aether) type Decide = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

const ORIGIN: &str = "workbench";
const LAUNCH_AUDIT: &str = "workbench_mission_launch";
/// Where the model's reply is read from: the notes, plan steps and next step it may name.
const MAX_NOTES: usize = 12;
const MAX_CONSTRAINTS: usize = 5;
const CONSTRAINT_CHARS: usize = 300;
const TAIL: usize = 12;
const COMMITS_SHOWN: usize = 5;
const BODY_CHARS: usize = 300;
const FILES_SHOWN: usize = 6;
const WHY_CHARS: usize = 200;
const DECIDED_NOTHING: &str = "el modelo no decidió el siguiente paso";
const FIRST_WAKE: &str = "El encargo acaba de confirmarse: aún no se lanzó ninguna misión.";
/// What a mission is told at the end of its task, so the next wake has something real to read.
const DOCUMENT_LINE: &str = "Al terminar, escribe en el cuerpo del commit qué hiciste, qué probaste y qué propondrías mejorar.";
const NO_PUSH_LINE: &str = "No hagas push ni merge.";
/// The objective keeps at least this much of the task line, whatever the constraints say.
const OBJECTIVE_MIN_CHARS: usize = 300;
/// A wake thread asks again at most this many times after a stop and a resume overlapped.
const WAKE_ROUNDS: usize = 3;
const CONTRACT: &str = "\nResponde SOLO con un objeto JSON, sin herramientas ni texto fuera del JSON: \
{\"say\":\"una frase para el usuario sobre lo hecho\",\"notes\":[{\"kind\":\"revision|prueba|propuesta|nota\",\"area\":\"rendimiento|diseno|seguridad|documentacion|features|pruebas|null\",\"text\":\"...\"}],\"plan_done\":[1],\
\"next\":{\"action\":\"launch\",\"program\":\"claude|codex|agy|opencode\",\"objective\":\"qué debe hacer el agente\",\"area\":\"una de las áreas\",\"constraints\":[\"...\"],\"worktree\":\"continue|fresh\"}} \
o \"next\":{\"action\":\"finish\",\"summary\":\"resumen para el usuario\"}. «continue» sigue en la rama de la misión anterior; «fresh» parte de la rama base.";

// The Codex CLI can still use its internal read tools. Never select it for
// a legacy JSON-only coordinator, including automatic fallback routes.
fn coordinator_route(direct_api:bool, order:&[&str])->bool {
    direct_api || !order.contains(&"openai")
}

pub(in crate::aether) struct State {
    /// One writer at a time: a tick, a wake applying its decision, a tool and «parar todo» never interleave a
    /// load-modify-save. Held for quick reads, stores and launches, never while the model is called.
    tick_lock: Mutex<()>,
    // The model may propose a plan, never replace the user's actual words.
    original: Mutex<Option<String>>,
    /// The encargos with a wake thread alive: at most one wake per encargo.
    waking: Mutex<BTreeSet<String>>,
    /// By encargo, only while it runs: what brings the model back to its chat.
    origins: Mutex<BTreeMap<String, Origin>>,
    /// `None`: the model call.
    decide: Mutex<Option<Decide>>,
    report_root: Mutex<Option<PathBuf>>,
    /// Wait before the wake that retries an unusable reply.
    retry_wait: Mutex<Duration>,
}

impl Default for State {
    fn default() -> Self {
        State {
            original: Mutex::new(None), tick_lock: Mutex::new(()), waking: Mutex::new(BTreeSet::new()), origins: Mutex::default(), decide: Mutex::new(None), report_root: Mutex::new(None),
            retry_wait: Mutex::new(if cfg!(test) { Duration::ZERO } else { Duration::from_secs(20) }),
        }
    }
}

pub(in crate::aether) struct Source<'a>(&'a State);

impl Drop for Source<'_> {
    fn drop(&mut self) {
        self.0.original.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

impl State {
    pub(in crate::aether) fn bind_original(&self, text: &str) -> Source<'_> {
        *self.original.lock().unwrap_or_else(PoisonError::into_inner) = Some(text.to_owned());
        Source(self)
    }

    pub(super) fn original(&self) -> Option<String> {
        self.original.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(in crate::aether) fn hold(&self) -> MutexGuard<'_, ()> { self.tick_lock.lock().unwrap_or_else(PoisonError::into_inner) }
    fn waking(&self) -> MutexGuard<'_, BTreeSet<String>> { self.waking.lock().unwrap_or_else(PoisonError::into_inner) }
    pub(super) fn origins(&self) -> MutexGuard<'_, BTreeMap<String, Origin>> { self.origins.lock().unwrap_or_else(PoisonError::into_inner) }
    /// The folder of the morning reports: the one set, else `<local state>/aether/encargos`; none while testing.
    pub(in crate::aether) fn report_dir(&self) -> Option<PathBuf> {
        let set = self.report_root.lock().unwrap_or_else(PoisonError::into_inner).clone();
        set.or_else(|| if cfg!(test) { None } else { crate::verify::runtime::default_base().map(|b| b.join("aether").join("encargos")) })
    }
    #[cfg(test)]
    pub(in crate::aether) fn set_decide(&self, decide: Decide) { *self.decide.lock().unwrap_or_else(PoisonError::into_inner) = Some(decide); }
    #[cfg(test)]
    pub(in crate::aether) fn set_report_root(&self, root: PathBuf) { *self.report_root.lock().unwrap_or_else(PoisonError::into_inner) = Some(root); }
    /// Waits until no wake is running (tests only: production never waits for one).
    #[cfg(test)]
    pub(in crate::aether) fn wait_idle(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !self.waking().is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(Duration::from_millis(10)); }
    }
}

/// Removes the wake marker when its thread ends, however it ends.
struct WakeMarker<'a> { state: &'a State, id: &'a str }

impl Drop for WakeMarker<'_> {
    fn drop(&mut self) { self.state.waking().remove(self.id); }
}

/// What the model decided, read from its JSON reply.
#[derive(Debug, PartialEq)]
struct Decision {
    say: Option<String>,
    notes: Vec<Note>,
    plan_done: Vec<usize>,
    next: Next,
}

#[derive(Debug, PartialEq)]
struct Note { kind: EntryKind, area: Option<Area>, text: String }

#[derive(Debug, PartialEq)]
enum Next {
    Launch(LaunchAsk),
    Finish(Option<String>),
}

#[derive(Debug, PartialEq)]
struct LaunchAsk { program: Option<String>, objective: String, area: Option<Area>, constraints: Vec<String>, fresh: bool }

/// Why a decision was not carried out. Either way the next wake is told why.
#[derive(Debug)]
enum Failure {
    /// The reply could not be read or is incomplete.
    Unusable(String),
    /// The reply is readable but asks for something the limits do not allow.
    Refused(String),
}

impl Failure {
    fn text(&self) -> &str { match self { Failure::Unusable(t) | Failure::Refused(t) => t } }
}

fn unusable<T>(why: &str) -> Result<T, Failure> { Err(Failure::Unusable(why.to_owned())) }

fn parse_decision(reply: &str) -> Result<Decision, Failure> {
    let value: Value = serde_json::from_str(crate::assistant::json_payload(reply)).or_else(|_| unusable("la respuesta no es un objeto JSON válido"))?;
    let Some(root) = value.as_object() else { return unusable("la respuesta no es un objeto JSON") };
    let next = root.get("next").and_then(Value::as_object).ok_or_else(|| Failure::Unusable("falta «next» con la acción launch o finish".to_owned()))?;
    let next = match next.get("action").and_then(Value::as_str).map(str::trim) {
        Some("launch") => {
            let objective = next.get("objective").and_then(Value::as_str).and_then(|t| wb::clean_field(t, wb::MAX_OBJECTIVE_CHARS));
            let Some(objective) = objective else { return unusable("«next.objective» es obligatorio para launch") };
            let area = match next.get("area") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.as_str().and_then(Area::parse).ok_or_else(|| Failure::Unusable(format!("«next.area» debe ser una de: {}", Area::words())))?),
            };
            let program = match next.get("program") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_str().map(str::trim) {
                    Some(p) if KNOWN_PROGRAMS.contains(&p) => Some(p.to_owned()),
                    _ => return unusable(&format!("«next.program» debe ser uno de: {}", KNOWN_PROGRAMS.join(", "))),
                },
            };
            let constraints = next.get("constraints").and_then(Value::as_array).map(|list| {
                list.iter().filter_map(Value::as_str).filter_map(|c| wb::clean_field(c, CONSTRAINT_CHARS)).take(MAX_CONSTRAINTS).collect()
            }).unwrap_or_default();
            let fresh = next.get("worktree").and_then(Value::as_str).is_some_and(|w| w.trim() == "fresh");
            Next::Launch(LaunchAsk { program, objective, area, constraints, fresh })
        }
        Some("finish") => Next::Finish(next.get("summary").and_then(Value::as_str).and_then(|t| wb::clean_field(t, wb::MAX_ENTRY_CHARS * 4))),
        _ => return unusable("«next.action» debe ser launch o finish"),
    };
    let notes = root.get("notes").and_then(Value::as_array).map(|list| {
        list.iter().filter_map(Value::as_object).filter_map(|n| {
            let text = wb::clean_field(n.get("text").and_then(Value::as_str)?, wb::MAX_ENTRY_CHARS)?;
            let kind = match n.get("kind").and_then(Value::as_str).map(wb::fold).as_deref().map(str::trim) {
                Some("revision") => EntryKind::Review,
                Some("prueba") => EntryKind::Test,
                Some("propuesta") => EntryKind::Proposal,
                _ => EntryKind::Note,
            };
            let area = n.get("area").and_then(Value::as_str).and_then(Area::parse);
            Some(Note { kind, area, text })
        }).take(MAX_NOTES).collect()
    }).unwrap_or_default();
    let plan_done = root.get("plan_done").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_u64).map(|n| n as usize).collect()).unwrap_or_default();
    let say = root.get("say").and_then(Value::as_str).and_then(|t| wb::clean_field(t, 600));
    Ok(Decision { say, notes, plan_done, next })
}

/// The provider whose subscription a program spends; `None` for one that reports no quota.
fn provider_of(program: &str) -> Option<(&'static str, Agent)> {
    match program {
        "claude" => Some(("claude", Agent::Claude)),
        "codex" => Some(("codex", Agent::Codex)),
        "agy" => Some(("agy", Agent::Agy)),
        _ => None,
    }
}

fn git(runner: &dyn crate::aether::workspace::Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run("git", &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), dir)
}

fn clean_cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_owned() } else { format!("{}…", text.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

impl Aether {
    /// Reads every settled mission of a running or paused encargo into its journal and wakes the model for the running
    /// ones. Called from `scheduled_tick`; quick: the model is called on a thread of its own.
    pub(in crate::aether) fn workbench_tick(&self) {
        let Some(memory) = self.assistant.memory() else { return };
        let _guard = self.workbenches.hold();
        let Ok(active) = memory.workbenches_active() else { return };
        let missions = self.missions.lock().unwrap().clone();
        for mut w in active.into_iter().filter(|w| w.night.is_none() && matches!(w.status, Status::Running | Status::Paused)) {
            if let Some(id) = w.in_flight.clone() {
                // A mission this run does not know (AETHER restarted) is not read: the encargo is paused until the user looks.
                let Some(mission) = missions.iter().find(|m| m.request.id == id).filter(|m| m.settled.is_some()) else { continue };
                let result = self.workbench_result_of(mission);
                if !w.settled(&id) { continue; }
                self.entry(&memory, &w.id, EntryKind::Result, None, Some(&id), &result);
                if !self.store(&memory, &w) { continue; }
                if w.status == Status::Running {
                    self.notice(&memory, &w, format!("Encargo {}: terminó la misión {id} (iteración {}). {} Reviso el trabajo y decido el siguiente paso.", w.id, w.iterations, clean(&result, 400)));
                }
            }
            if w.wants_wake() { self.spawn_wake(&w.id); }
        }
    }

    /// «parar todo»: every running encargo pauses and the pause is stored, so nothing is launched until the user resumes.
    /// The caller holds `State::hold`. How many paused.
    pub(in crate::aether) fn pause_workbenches_for_stop(&self) -> usize {
        let Some(memory) = self.assistant.memory() else { return 0 };
        let mut stopped = 0;
        let warn = |text: String| {
            let weak = self.me.get().cloned().unwrap_or_default();
            Aether::emit_background_notice(&weak, &self.sink, None, text);
        };
        let now = crate::collector::now_ms();
        match memory.night_pause_running(now) {
            Ok(paused) => for w in paused {
                stopped += 1;
                let reason = w.pause_reason.as_deref().unwrap_or("detenido por «parar todo»");
                if let Err(why) = memory.workbench_add_entry(&w.id, EntryKind::Pause, None, None, reason, now) {
                    warn(format!("Encargo {} en pausa, pero no pude anotarlo en el diario: {why}", w.id));
                }
                self.write_report(&memory, &w);
            },
            Err(why) => warn(format!("No pude confirmar la pausa de los encargos nocturnos: {why}. Pueden seguir ejecutándose.")),
        }
        let active = match memory.workbenches_active() {
            Ok(active) => active,
            Err(why) => { warn(format!("No pude consultar los encargos para pausarlos: {why}")); return stopped; }
        };
        for mut w in active.into_iter().filter(|w| w.night.is_none() && w.status == Status::Running) {
            if w.pause("detenido por «parar todo»").is_ok() && self.store(&memory, &w) {
                stopped += 1;
                self.entry(&memory, &w.id, EntryKind::Pause, None, None, "detenido por «parar todo»");
                self.store(&memory, &w);
            }
        }
        stopped
    }

    /// Restart safety: an encargo that had a mission in flight is paused by the store; one that was deciding when AETHER
    /// stopped is paused here too. Nothing is launched or resumed by loading.
    pub(in crate::aether) fn recover_workbenches(&self) {
        let Some(memory) = self.assistant.memory() else { return };
        let now = crate::collector::now_ms();
        let Ok(active) = memory.workbenches_recover_after_restart(ORIGIN, now) else { return };
        for mut w in active.into_iter().filter(|w| w.night.is_none()) {
            if w.status == Status::Running && w.pause("AETHER se reinició mientras decidía el siguiente paso; reanuda el encargo").is_ok() { self.store(&memory, &w); }
            let Some(reason) = w.pause_reason.clone().filter(|_| w.status == Status::Paused && w.pause_reason.as_deref().is_some_and(|r| r.starts_with("AETHER se reinició"))) else { continue };
            let last = memory.workbench_entries_tail(&w.id, 1).unwrap_or_default();
            if last.first().is_none_or(|e| e.kind != EntryKind::Pause || e.text != clean(&reason, wb::MAX_ENTRY_CHARS)) {
                self.entry(&memory, &w.id, EntryKind::Pause, None, None, &reason);
                self.write_report(&memory, &w);
            }
        }
    }

    /// Starts the wake thread of `id` unless one is alive.
    pub(in crate::aether) fn spawn_wake(&self, id: &str) {
        let Some(engine) = self.engine() else { return };
        if !self.workbenches.waking().insert(id.to_owned()) { return; }
        let id = id.to_owned();
        let thread_id = id.clone();
        let started = std::thread::Builder::new().name("workbench-wake".into()).spawn(move || {
            let marker = WakeMarker { state: &engine.workbenches, id: &thread_id };
            for round in 0..WAKE_ROUNDS {
                engine.wake_loop(&thread_id);
                // A resume that came while this wake was still deciding found its marker and started nothing: ask the
                // stored state again, with the lock held until the marker is gone so no resume falls in between.
                let guard = engine.workbenches.hold();
                if round + 1 < WAKE_ROUNDS && engine.workbench_due(&thread_id) { continue; }
                drop(marker);
                drop(guard);
                return;
            }
        });
        if started.is_err() { self.workbenches.waking().remove(&id); }
    }

    /// Whether the stored encargo is due a wake now.
    fn workbench_due(&self, id: &str) -> bool {
        self.assistant.memory().and_then(|m| m.workbench_load(id).ok().flatten()).is_some_and(|w| w.wants_wake())
    }

    /// Whether an encargo that runs waits for this mission: it decides what comes next, and brings the model back when it ends.
    pub(in crate::aether) fn workbench_leads(&self, id: &str) -> bool {
        let Some(active) = self.assistant.memory().and_then(|memory| memory.workbenches_active().ok()) else { return false };
        let origins = self.workbenches.origins();
        active.iter().any(|w| w.status == Status::Running && w.in_flight.as_deref() == Some(id) && origins.contains_key(&w.id))
    }

    /// One encargo's wakes: ask, apply, and ask again with the reason while the answer is unusable, up to `MAX_WAKES`.
    fn wake_loop(&self, id: &str) {
        let Some(memory) = self.assistant.memory() else { return };
        let epoch = self.mission_epoch.load(Ordering::SeqCst);
        let mut why = FIRST_WAKE.to_owned();
        let mut last: Option<Failure> = None;
        loop {
            let (prompt, conversation) = {
                let _guard = self.workbenches.hold();
                if self.mission_epoch.load(Ordering::SeqCst) != epoch { return; }
                let Ok(Some(mut w)) = memory.workbench_load(id) else { return };
                if w.status == Status::Running && w.in_flight.is_none() && w.needs_decision && w.wakes >= wb::MAX_WAKES {
                    let reason = match &last { Some(Failure::Refused(why)) => why.clone(), _ => DECIDED_NOTHING.to_owned() };
                    self.pause_workbench(&memory, &mut w, &reason);
                    return;
                }
                if !w.wants_wake() { return; }
                w.wakes += 1;
                if !self.store(&memory, &w) { return; }
                let recent = memory.workbench_entries_tail(id, TAIL).unwrap_or_default();
                (format!("{}{CONTRACT}", wb::wake_prompt(&w, &recent, &why)), w.conversation.clone())
            };
            let reply = self.decide(conversation.as_ref(), &prompt);
            let _guard = self.workbenches.hold();
            if self.mission_epoch.load(Ordering::SeqCst) != epoch { return; }
            let Ok(Some(mut w)) = memory.workbench_load(id) else { return };
            if !(w.status == Status::Running && w.in_flight.is_none() && w.needs_decision) { return; }
            let failure = match reply.map_err(|e| Failure::Unusable(format!("el modelo no respondió ({})", clean(&e, 160)))).and_then(|r| self.apply_decision(&memory, &mut w, &r)) {
                Ok(()) => { last = None; continue; }
                Err(failure) => failure,
            };
            self.entry(&memory, id, EntryKind::Note, None, None, &format!("decisión no aplicada: {}", failure.text()));
            why = format!("Tu decisión anterior no se pudo aplicar: {}. Corrígela.", failure.text());
            last = Some(failure);
            drop(_guard);
            let wait = *self.workbenches.retry_wait.lock().unwrap_or_else(PoisonError::into_inner);
            if !wait.is_zero() { std::thread::sleep(wait); }
        }
    }

    fn decide(&self, conversation: Option<&String>, prompt: &str) -> Result<String, String> {
        let injected = self.workbenches.decide.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(decide) = injected { return decide(prompt); }
        let engine = self.assistant.chat_snapshot(false, self.thread.chat_models(conversation));
        if !coordinator_route(engine.is_direct_api(), &engine.order(None)) {
            return Err("Codex CLI puede trabajar en una pista, pero no coordinar el encargo. Usa el flujo nocturno estructurado.".into());
        }
        if prompt.len() > engine.input_limit(None) { return Err("el contexto del encargo no cabe en una llamada del modelo".to_owned()); }
        // Its own stop flag: «parar todo» is honored by the epoch, and a chat turn's cancel never reaches this call.
        let stop = AtomicBool::new(false);
        let (reply, used) = engine.complete(prompt, &stop, None);
        self.note_engine(&used);
        reply.map(|r| r.response).map_err(|e| e.message)
    }

    /// Carries out a decision under the lock, `w` freshly loaded. The notes and plan marks are stored first (they are
    /// findings, true whatever happens to the launch); a launch the limits refuse stores nothing else.
    fn apply_decision(&self, memory: &Memory, w: &mut Workbench, reply: &str) -> Result<(), Failure> {
        let decision = parse_decision(reply)?;
        let recent = memory.workbench_entries_tail(&w.id, 40).unwrap_or_default();
        for note in &decision.notes {
            if recent.iter().any(|e| e.kind == note.kind && e.text == note.text) { continue; }
            self.entry(memory, &w.id, note.kind, note.area, None, &note.text);
        }
        if let Some(missing) = decision.plan_done.iter().find(|n| **n == 0 || **n > w.plan.len()) {
            self.entry(memory, &w.id, EntryKind::Note, None, None, &format!("el plan no tiene el paso {missing}"));
        } else if w.mark_plan_done(&decision.plan_done).is_ok() && !decision.plan_done.is_empty() && !self.store(memory, w) {
            return unusable("no pude guardar el plan");
        }
        match decision.next {
            Next::Finish(summary) => {
                let summary = summary.or(decision.say).unwrap_or_else(|| format!("El encargo se dio por cumplido tras {} iteraciones.", w.iterations));
                self.finish_workbench(memory, w, &summary);
                Ok(())
            }
            Next::Launch(ask) => self.launch_next(memory, w, &ask, decision.say.as_deref()),
        }
    }

    /// The next mission: the encargo's own limits, then the protections that hold in YOLO too, then the first program
    /// whose subscription passes. Ends or pauses the encargo (and says so) when only that is left.
    fn launch_next(&self, memory: &Memory, w: &mut Workbench, ask: &LaunchAsk, say: Option<&str>) -> Result<(), Failure> {
        let now = crate::collector::now_ms();
        let started = w.started_ms.unwrap_or(w.created_ms);
        // The encargo's own limits: iterations and hours end it; an area outside the limits is the model's to correct.
        let own = wb::Limits { quota_spend: None, quota_ceiling: None, ..w.limits.clone() };
        match wb::check_launch(&own, &LaunchCheck { iterations_done: w.iterations, started_ms: started, now_ms: now, area: ask.area, ..Default::default() }) {
            Err(Refusal::Exhausted(why)) => {
                self.finish_workbench(memory, w, &format!("El encargo se detuvo porque {why}. Iteraciones hechas: {}.", w.iterations));
                return Ok(());
            }
            Err(Refusal::Blocked(why)) => return Err(Failure::Refused(why)),
            Ok(()) => {}
        }
        // What holds in every mode: the roots and the /budget caps.
        let repo_dir = w.repo.clone();
        let repo = Path::new(&repo_dir);
        if let Err(why) = self.mission_repo_allowed(repo) {
            self.pause_workbench(memory, w, &format!("{why}; el encargo no lanza fuera de tus raíces"));
            return Ok(());
        }
        let previous = w.last_mission.clone();
        let gate = self.budget_gate_missions(repo, &previous.iter().cloned().collect::<Vec<_>>(), false);
        if let Some(why) = gate.exceeded {
            self.pause_workbench(memory, w, &format!("{why}; ajusta el tope o reanuda"));
            return Ok(());
        }
        let quota = self.quota_remaining();
        // What the encargo spent of each subscription, window resets included: the gate reads it as `now - spent`.
        let mut spent_since: std::collections::BTreeMap<&str, f64> = std::collections::BTreeMap::new();
        for (name, agent) in [("claude", Agent::Claude), ("codex", Agent::Codex), ("agy", Agent::Agy)] {
            let Some(remaining) = quota.remaining(agent) else { continue };
            let used = 100.0 - remaining;
            w.quota_start.entry(name.to_owned()).or_insert(used);
            spent_since.insert(name, used - w.observe_quota(name, used));
        }
        let Some(term) = self.assistant.terminals() else {
            self.pause_workbench(memory, w, "no hay conexión con las terminales de Radar");
            return Ok(());
        };
        let Ok(programs) = term.programs() else {
            self.pause_workbench(memory, w, "no pude consultar los programas del host de terminales");
            return Ok(());
        };
        let mut order: Vec<String> = ask.program.iter().cloned().collect();
        for p in ["claude", "codex", "agy", "opencode"] { if !order.iter().any(|o| o == p) { order.push(p.to_owned()); } }
        let mut blocked = Vec::new();
        let mut chosen = None;
        for program in order.iter().filter_map(|id| programs.iter().find(|p| &p.id == id && p.available)) {
            let provider = provider_of(&program.id);
            let check = LaunchCheck {
                iterations_done: w.iterations, started_ms: started, now_ms: now, area: ask.area, provider: provider.map(|(n, _)| n),
                used_now: provider.and_then(|(_, a)| quota.remaining(a)).map(|r| 100.0 - r),
                used_at_start: provider.and_then(|(n, _)| spent_since.get(n).copied()),
            };
            match wb::check_launch(&w.limits, &check) {
                Ok(()) => { chosen = Some(program.clone()); break; }
                Err(refusal) => blocked.push(format!("{}: {}", program.label, refusal.text())),
            }
        }
        let Some(program) = chosen else {
            let reason = if blocked.is_empty() { "no hay ningún agente disponible en este equipo".to_owned() } else { format!("no lancé la siguiente misión ({})", blocked.join("; ")) };
            self.pause_workbench(memory, w, &reason);
            return Ok(());
        };
        let options = match launch::validate(&program.id, "", "", "").and_then(|o| self.check_profile(o.profile.as_deref()).map(|()| o)) {
            Ok(o) => o,
            Err(why) => { self.pause_workbench(memory, w, &why); return Ok(()); }
        };
        let mission_id = new_shortid();
        let missions = self.missions.lock().unwrap().clone();
        // Every mission gets a worktree of its own (the agent of the last one may still be inside its tree). «continue» starts
        // it from the previous mission's branch, once its tree is checked clean; else from the base branch.
        let continue_from = previous.as_deref().filter(|_| !ask.fresh).and_then(|id| self.workbench_continuable_branch(&missions, id).ok());
        let slug = worktree::slugify(&format!("encargo {} {mission_id}", w.id));
        let plan_from = |start: &str| worktree::plan_from_branch(&*self.runner, repo, start, &w.base_branch, &slug, &mission_id);
        let (plan, continued) = match continue_from.as_deref().map(plan_from) {
            Some(Ok(plan)) => (plan, true),
            _ => match plan_from(&w.base_branch) {
                Ok(plan) => (plan, false),
                Err(why) => { self.pause_workbench(memory, w, &format!("no pude preparar el worktree: {}", clean(&why, 200))); return Ok(()); }
            },
        };
        let area_line = ask.area.map(|a| format!(" Trabaja solo en: {}.", a.label())).unwrap_or_default();
        // The task line stays within TASK_CHARS: what the agent must always be told is fixed, the constraints take what the
        // objective's minimum leaves, and the objective gets the rest.
        let policy = if memory.cloud_git_only(repo) { format!(" {}", crate::aether::cloud_policy::MISSION_INSTRUCTION) } else { String::new() };
        let closing = format!(" {NO_PUSH_LINE} {DOCUMENT_LINE}{policy}");
        let fixed = format!("{area_line}{closing}");
        let constraints_room = TASK_CHARS.saturating_sub(fixed.chars().count() + OBJECTIVE_MIN_CHARS);
        let constraints = if ask.constraints.is_empty() || constraints_room < 40 { String::new() } else {
            format!(" {}", clean_cut(&format!("Restricciones: {}.", ask.constraints.join("; ")), constraints_room))
        };
        let room = TASK_CHARS.saturating_sub(fixed.chars().count() + constraints.chars().count());
        let task = format!("{}{area_line}{constraints}{closing}", clean_cut(&ask.objective.split_whitespace().collect::<Vec<_>>().join(" "), room));
        let request = MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: mission_id.clone(), plan, program: program.id.clone(), label: program.label.clone(),
            reason: format!("iteración {} del encargo {}", w.iterations + 1, clean(&w.id, 40)), task: crate::aether::dispatch::tools::with_finish(task),
            note: None, launch: options, recommended: None, in_words: true,
            motive: Some(Motive { objective: clean(&ask.objective, WHY_CHARS), why: format!("iteración {} del encargo {}", w.iterations + 1, clean(&w.id, 40)) }),
            shared_images: Vec::new(),
        };
        // Claimed and stored before anything exists: a crash or a second tick finds the mission already counted.
        if w.launched(&mission_id).is_err() || !self.store(memory, w) { return unusable("no pude guardar el lanzamiento"); }
        let audit_id = uuid::Uuid::new_v4().to_string();
        let payload = serde_json::json!({
            "workbench": w.id, "iteration": w.iterations, "mission": mission_id, "program": program.id, "area": ask.area.map(Area::as_str),
            "continued": continued, "branch": request.plan.branch, "yolo": w.limits.yolo,
        });
        let audited = memory.audit_insert(&AuditEntry {
            id: audit_id.clone(), timestamp: now, action_kind: LAUNCH_AUDIT.into(), target_session: Some(clean(&request.plan.path.to_string_lossy(), 300)),
            payload: payload.to_string(), approved_by_user: true, execution_status: "pending".into(),
        });
        let launched = match audited {
            Err(_) => Err("no se pudo escribir el registro de auditoría; no se lanzó nada".to_owned()),
            Ok(_) => {
                // For the chat that started the encargo, whichever one is open by now.
                let asked = self.workbenches.origins().get(&w.id).cloned();
                Aether::acting_for(asked, || self.run_dispatch(&request))
            }
        };
        let _ = memory.audit_update_status(&audit_id, if launched.is_ok() { "ok" } else { "failed" });
        if let Err(why) = launched {
            w.in_flight = None;
            w.last_mission = previous.clone();
            w.iterations = w.iterations.saturating_sub(1);
            w.needs_decision = true;
            self.entry(memory, &w.id, EntryKind::Note, None, None, &format!("no pude lanzar la misión {mission_id}: {why}"));
            self.pause_workbench(memory, w, &format!("no pude lanzar la misión: {}", clean(&why, 200)));
            return Ok(());
        }
        let line = format!(
            "{} · {} · rama {}{} · {}", program.label, ask.area.map_or("sin área", Area::label), request.plan.branch,
            if continued { " (continúa la anterior)" } else { "" }, clean(&ask.objective, 400),
        );
        self.entry(memory, &w.id, EntryKind::Launch, ask.area, Some(&mission_id), &line);
        self.store(memory, w);
        let said = say.map(|s| format!("{s} ")).unwrap_or_default();
        self.notice(memory, w, format!("Encargo {}: {said}lancé la iteración {} con {}{} (misión {mission_id}). No hago push ni merge.", w.id, w.iterations, program.label, ask.area.map(|a| format!(" en {}", a.label())).unwrap_or_default()));
        Ok(())
    }

    /// The branch of the previous mission, when a new mission may start from it: it ended well, has a worktree and its tree
    /// is clean now (nothing uncommitted would be left behind).
    fn workbench_continuable_branch(&self, missions: &[Mission], id: &str) -> Result<String, String> {
        let mission = missions.iter().find(|m| m.request.id == id).ok_or_else(|| "la misión anterior ya no está registrada".to_owned())?;
        if mission.discarded || mission.failed.is_some() { return Err("la misión anterior no terminó bien".to_owned()); }
        let plan = &mission.request.plan;
        if plan.is_folder() || !plan.path.is_dir() { return Err("la misión anterior no tiene worktree".to_owned()); }
        match git(&*self.runner, &plan.path, &["status", "--porcelain", "--untracked-files=all"]) {
            Ok((0, out)) if out.trim().is_empty() => Ok(plan.branch.clone()),
            _ => Err("el worktree anterior no está limpio".to_owned()),
        }
    }

    /// What a settled mission left: how it ended, its commits (subject and body), its diff and whether its tree is clean.
    fn workbench_result_of(&self, m: &Mission) -> String {
        let plan = &m.request.plan;
        let range = format!("{}..HEAD", plan.commit_base);
        let lines = |args: &[&str]| -> Vec<String> {
            match git(&*self.runner, &plan.path, args) { Ok((0, out)) => out.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(), _ => Vec::new() }
        };
        let commits: Vec<String> = match git(&*self.runner, &plan.path, &["log", "--format=%s%x1f%b%x1e", "-n", &COMMITS_SHOWN.to_string(), &range]) {
            Ok((0, out)) => out.split('\x1e').map(str::trim).filter(|c| !c.is_empty()).map(|c| match c.split_once('\x1f') {
                Some((subject, body)) if !body.trim().is_empty() => format!("{} [{}]", subject.trim(), clean(body, BODY_CHARS)),
                Some((subject, _)) => subject.trim().to_owned(),
                None => c.to_owned(),
            }).collect(),
            _ => Vec::new(),
        };
        let stat = lines(&["diff", "--stat", &range]);
        let files = stat.iter().take(FILES_SHOWN).cloned().collect::<Vec<_>>().join(" | ");
        let total = stat.last().filter(|_| stat.len() > FILES_SHOWN).map(|l| format!(" … {l}")).unwrap_or_default();
        let dirty = match git(&*self.runner, &plan.path, &["status", "--porcelain", "--untracked-files=all"]) {
            Ok((0, out)) if out.trim().is_empty() => "árbol limpio",
            Ok((0, _)) => "con cambios sin commitear",
            _ => "estado del árbol desconocido",
        };
        let outcome = if m.discarded { "descartada con /discard".to_owned() } else if let Some(why) = &m.failed { format!("terminó mal: {}", clean(why, 160)) } else { m.settled.clone().unwrap_or_default() };
        format!(
            "Cierre: {outcome}; {dirty}; commits: {}; cambios: {}{total}",
            if commits.is_empty() { "ninguno".to_owned() } else { commits.join(" / ") },
            if files.is_empty() { "sin diff".to_owned() } else { files },
        )
    }

    pub(in crate::aether) fn entry(&self, memory: &Memory, id: &str, kind: EntryKind, area: Option<Area>, mission: Option<&str>, text: &str) {
        let _ = memory.workbench_add_entry(id, kind, area, mission, text, crate::collector::now_ms());
    }

    /// Saves the encargo and rewrites its report. `false`: the store refused the change.
    pub(in crate::aether) fn store(&self, memory: &Memory, w: &Workbench) -> bool {
        let stored = if w.night.is_some() {
            memory.night_save(&mut w.clone(), crate::collector::now_ms()).is_ok()
        } else {
            memory.workbench_update(w, ORIGIN, crate::collector::now_ms()).is_ok()
        };
        if stored { self.write_report(memory, w); }
        stored
    }

    pub(in crate::aether) fn report_path(&self, id: &str) -> Option<PathBuf> { self.workbenches.report_dir().map(|d| d.join(format!("{id}.md"))) }

    /// The morning report, `<report folder>/<id>.md`, rewritten after every change. Best effort: the journal is the record.
    pub(in crate::aether) fn write_report(&self, memory: &Memory, w: &Workbench) {
        let Some(path) = self.report_path(&w.id) else { return };
        let Ok(entries) = memory.workbench_entries(&w.id) else { return };
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let report = wb::render_report(w, &entries);
        // Preserve only object IDs observed by Git, never arbitrary long tokens.
        let safe = match &w.night {Some(n)=>n.redact_evidence(&report),None=>crate::assistant::redact(&report)};
        let _ = std::fs::write(path, safe);
    }

    pub(in crate::aether) fn report_line(&self, id: &str) -> String {
        self.report_path(id).map(|p| format!(" Informe: {}.", p.display())).unwrap_or_default()
    }

    /// Pauses the encargo with the reason, journals it and tells the user. The caller holds the lock.
    pub(in crate::aether) fn pause_workbench(&self, memory: &Memory, w: &mut Workbench, reason: &str) {
        if w.pause(reason).is_err() { return; }
        self.entry(memory, &w.id, EntryKind::Pause, None, None, reason);
        self.store(memory, w);
        self.end_notice(memory, w, format!("Encargo {} en pausa: {}.{} Puedes reanudarlo (workbench_resume) o cambiar los límites (workbench_limits); no hice push ni merge.", w.id, w.pause_reason.as_deref().unwrap_or(reason), self.report_line(&w.id)));
    }

    /// Ends the encargo with its summary, journals it and tells the user. The caller holds the lock.
    pub(in crate::aether) fn finish_workbench(&self, memory: &Memory, w: &mut Workbench, summary: &str) {
        if w.finish(summary).is_err() { return; }
        self.entry(memory, &w.id, EntryKind::Stop, None, None, summary);
        self.store(memory, w);
        self.end_notice(memory, w, format!("Encargo {} terminado tras {} iteraciones: {}{} No hice push ni merge.", w.id, w.iterations, clean(w.summary.as_deref().unwrap_or(summary), 600), self.report_line(&w.id)));
    }

    /// `notice` for an encargo that goes no further by itself: the model goes on from there in its chat.
    fn end_notice(&self, memory: &Memory, w: &Workbench, text: String) {
        self.notice(memory, w, text.clone());
        let origin = self.workbenches.origins().remove(&w.id);
        if let Some(origin) = origin { Aether::follow(&self.me.get().cloned().unwrap_or_default(), &origin, &text, ""); }
    }

    /// A line for the user: kept in the encargo's conversation and shown now when that conversation is the one open.
    pub(in crate::aether) fn notice(&self, memory: &Memory, w: &Workbench, text: String) {
        let known = self.workbenches.origins().get(&w.id).cloned();
        let chat = known.unwrap_or_else(|| self.waits.origin_named(w.conversation.as_ref()));
        Aether::tell(&self.me.get().cloned().unwrap_or_default(), Some(&self.sink), Some(memory), &chat, text, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_cli_cannot_be_the_coordinator_even_as_a_fallback() {
        assert!(!coordinator_route(false,&["openai"]));
        assert!(!coordinator_route(false,&["deepseek","openai"]));
        assert!(coordinator_route(true,&["openai"]));
        assert!(coordinator_route(false,&["claude","deepseek"]));
    }

    fn launch_json(extra: &str) -> String {
        format!(r#"{{"say":"ok","notes":[{{"kind":"propuesta","area":"seguridad","text":"validar rutas"}}],"plan_done":[1],"next":{{"action":"launch","program":"codex","objective":"mejora el caché","area":"rendimiento"{extra}}}}}"#)
    }

    #[test]
    fn a_launch_decision_is_read_with_its_notes_and_plan_marks() {
        let d = parse_decision(&launch_json(r#","constraints":["sin dependencias"],"worktree":"fresh""#)).ok().unwrap();
        assert_eq!(d.say.as_deref(), Some("ok"));
        assert_eq!(d.plan_done, vec![1]);
        assert_eq!(d.notes, vec![Note { kind: EntryKind::Proposal, area: Some(Area::Seguridad), text: "validar rutas".to_owned() }]);
        let Next::Launch(ask) = d.next else { panic!("launch") };
        assert_eq!((ask.program.as_deref(), ask.area, ask.fresh), (Some("codex"), Some(Area::Rendimiento), true));
        assert_eq!(ask.constraints, vec!["sin dependencias".to_owned()]);
    }

    #[test]
    fn a_reply_that_is_not_a_decision_is_unusable_with_a_reason() {
        for (reply, why) in [
            ("hola", "JSON válido"), ("[1]", "no es un objeto JSON"), (r#"{"say":"x"}"#, "falta «next»"), (r#"{"next":{"action":"dormir"}}"#, "launch o finish"),
            (r#"{"next":{"action":"launch"}}"#, "next.objective"), (r#"{"next":{"action":"launch","objective":"x","area":"cocina"}}"#, "next.area"),
            (r#"{"next":{"action":"launch","objective":"x","program":"rm"}}"#, "next.program"),
        ] {
            match parse_decision(reply) { Err(Failure::Unusable(text)) => assert!(text.contains(why), "{reply}: {text}"), other => panic!("{reply}: {other:?}") }
        }
    }

    #[test]
    fn a_finish_decision_keeps_its_summary_and_the_fenced_json_is_read() {
        let d = parse_decision("```json\n{\"next\":{\"action\":\"finish\",\"summary\":\"Listo\"}}\n```").ok().unwrap();
        assert_eq!(d.next, Next::Finish(Some("Listo".to_owned())));
    }
}
