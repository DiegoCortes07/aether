//! A turn answered with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T2, T4, T5): the model
//! calls AETHER's tools itself, through `mcp_bridge`, instead of writing calls in the JSON envelope. What migrates is the
//! transport, not the guards: every tool call still goes through `Aether::dispatch_call` (S8).
use super::{
    backlog, context, failed_git, mcp_bridge, mcp_rpc, missing_sessions, native_tools, page_brake, protocol, questionnaire, read_progress, research, response, Aether, AetherEvent, AssistantError, Call, ToolOutcome,
    MAX_STEPS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::turn_progress::{self, BeforeAsk, Brake, Draft, IdleClock, IDLE_TIMEOUT};
use super::request_steps::{Listed, Told};
use super::{ConsoleMessage, EngineStep, TurnStopReason};
/// What replaces `MAX_STEPS`: the model's own turns (`--max-turns`).
pub(crate) const NATIVE_MAX_TURNS: u32 = MAX_STEPS as u32;
/// Substantive native tool calls allowed per turn before the host soft checkpoint reserves a final answer step.
/// Stays strictly below `calls_budget` (`MAX_STEPS * 3`) so the host checkpoint always fires cleanly before CLI `max_turns`.
pub(crate) const NATIVE_MAX_TOOL_CALLS: usize = MAX_STEPS * 2 - 1;
/// Hard ceiling on non-substantive (effect-free presentation, guard-skipped, or locally refused) calls excluded from `budget_calls`.
const MAX_FREE_OVERHEAD_CALLS: usize = 32;
/// Maximum free overhead exemptions for repeated failures/refusals of the same mutating/action tool
/// before subsequent retries burn substantive `budget_calls`.
const MAX_FREE_ACTION_FAILURE_OVERHEAD: usize = 2;
/// How often a turn looks at the stop flag and the clock while the model runs.
const WATCH_EVERY: Duration = Duration::from_millis(50);

/// The code of the error that says a native turn did not run (nothing was started, or nothing acted before the provider
/// failed). It reaches the user as a clear, actionable error: the turn never falls back to the JSON envelope.
pub(crate) const NATIVE_UNAVAILABLE: &str = "native_unavailable";

/// What a native turn reads when the question is how something works (`DEPTH_NOTE` says the same for the envelope, in its words).
const NATIVE_DEPTH_NOTE: &str = "\n[The user asked how this works: use a bounded 2-step read strategy. Step 1: start from any prefetched data and run 1-3 targeted searches/headers in parallel to locate the defining files. Step 2: read the 2-4 core implementation files or symbols where the behavior is defined and enforced, then synthesize clearly with exact file:line citations and key limits. Do not exhaustively chase every transitive reference unless the user explicitly asked for a full audit.]\n";

/// The prefetch data line in a native turn's words: the model has functions, so it is told to use them for what the data lacks.
const NATIVE_DATA_LINE: &str = "[0] Before your first step Radar already read what your question names. It is data for your answer, not calls you can make: call your tools for anything it does not hold.\n";

/// The questions a request with several readings needs answered first (`questionnaire.rs`). It changes nothing either, but
/// the turn ends on it: no other call runs after it.
pub(crate) const ASK_USER: &str = "ask_user";

/// The tools that change nothing: the answer's choices, the plan the user sees (S5) and the replies the user could write
/// next. They exist in read-only access too.
pub(crate) const OFFER_OPTIONS: &str = "offer_options";
pub(crate) const PROPOSE_TASKS: &str = "propose_tasks";
pub(crate) const SUGGEST_REPLIES: &str = "suggest_replies";

/// What makes a promise to come back true (`waits::wait_for`), and what the chat left running. Neither changes anything.
pub(crate) const WAIT_FOR: &str = super::waits::wait_for::TOOL;
pub(crate) const BACKGROUND_STATUS: &str = "background_status";

/// The way to the groups of tools a turn does not list (`more_tools.rs`).
mod more_tools;
pub(crate) use more_tools::NAME as MORE_TOOLS;

/// How many times one request may use up its steps: each stretch that ends with something new goes on by itself, and the
/// last one asks.
const MAX_STRETCHES: u32 = 3;
/// What a stretch tells the next one of its calls when the provider keeps the conversation: it has them there, whole.
const STRETCH_NOTES: usize = 24;

/// The tools only a native turn has, in the order its catalog lists them (`TurnTools::effect_free_tools`).
pub(crate) const TURN_TOOLS: [&str; 7] = [OFFER_OPTIONS, SUGGEST_REPLIES, PROPOSE_TASKS, ASK_USER, WAIT_FOR, BACKGROUND_STATUS, MORE_TOOLS];

/// Whether `text` is a local refusal or invalid-argument response that should not consume substantive `budget_calls`.
fn is_local_refusal(text: &str) -> bool {
    text.starts_with("refused: ")
        || text.starts_with(r#"{"state":"refused""#)
        || text.starts_with("### lookup 1 (")
            && text.trim_end().split_once('\n').is_some_and(|(_, body)| body.starts_with("refused: ") && !body.contains('\n'))
}

/// Whether an action/command tool result represents a failure or local refusal that should count
/// toward consecutive retry-loop detection (even when `run_operation` exited non-zero with `failed == false`).
fn is_action_failure(name: &str, text: &str, failed: bool) -> bool {
    if failed || is_local_refusal(text) {
        return true;
    }
    if matches!(name, "run_operation" | "run_command" | "project_process") {
        let head = text.lines().next().unwrap_or("");
        return head.contains("terminó con código ")
            || head.contains("falló la ejecución")
            || head.contains("no se inició")
            || head.contains("tiempo agotado");
    }
    false
}

/// Whether `request` is a pure read/status/explanation question with no explicit absolute path
/// and no execution/editing intent, so it does not need a separate console-folder warm worker.
fn is_pure_read_or_status_turn(request: &str) -> bool {
    let trimmed = request.trim();
    if trimmed.is_empty() { return false; }
    let has_explicit_abs_path = trimmed
        .split(|c: char| c.is_whitespace() || "\"'«»`()[]{},;".contains(c))
        .any(|token| {
            let t = token.trim_end_matches(['.', ':']);
            Path::new(t).is_absolute() && (!t.starts_with('/') || (t.len() > 2 && t[1..].contains('/')))
        });
    if has_explicit_abs_path {
        return false;
    }
    let folded = super::investigation_intent::fold(trimmed);
    const ACTION_STEMS: &[&str] = &[
        "compil", "build", "ejecut", "corre ", "correr", "corre\t", "run ", "arregl",
        "fix ", "edit", "crea ", "crear ", "escrib", "cambia", "modific", "borra",
        "elimin", "instal", "commit", "push", "patch", "refactor", "actualiz", "deploy",
        "reinici", "merge", "test", "prob", "levant", "arranc", "deten", "mata",
        "cargo ", "npm ", "pnpm ", "pytest", "git add", "git commit", "git checkout",
    ];
    if ACTION_STEMS.iter().any(|stem| folded.contains(stem)) {
        return false;
    }
    trimmed.starts_with('¿')
        || trimmed.ends_with('?')
        || [
            "como va", "como esta", "que tal", "rendimiento", "cpu", "ram", "memoria",
            "disco", "temperatura", "pc", "procesos", "estado", "status", "rama", "branch",
            "agentes", "proyectos", "explica", "como funciona", "resume", "muestra", "lista",
            "hola", "gracias",
        ]
        .iter()
        .any(|cue| folded.contains(cue))
}

/// Whether `name` is an effect-free presentation tool (`ask_user` / `offer_options` / `propose_tasks` / `suggest_replies` /
/// `wait_for`), with or without the `mcp__aether__` server prefix. Text emitted in the same assistant turn as ONLY these
/// tools is part of the user-facing answer, not an intermediate tool-search note.
pub(crate) fn is_presentation_tool(name: &str) -> bool {
    let bare = name.strip_prefix("mcp__aether__").unwrap_or(name);
    matches!(bare, ASK_USER | OFFER_OPTIONS | PROPOSE_TASKS | SUGGEST_REPLIES | WAIT_FOR)
}

/// Combines substantive assistant text emitted alongside `offer_options`/`propose_tasks` (`preserved`) with the
/// final post-tool assistant message (`final_text`), so a short wrap-up like «Tienes las tres opciones debajo»
/// never discards the real answer the model wrote right before calling `offer_options`.
pub(crate) fn merge_presentation_answer(preserved: &str, final_text: &str) -> String {
    let prev = preserved.trim();
    let last = final_text.trim();
    if prev.is_empty() { return last.to_owned(); }
    if last.is_empty() { return prev.to_owned(); }
    if last.contains(prev) { return last.to_owned(); }
    if prev.contains(last) { return prev.to_owned(); }
    if looks_like_options_pointer(last) {
        return prev.to_owned();
    }
    if points_back(prev, last) { return prev.to_owned(); }
    if restates(prev, last) { return last.to_owned(); }
    format!("{prev}\n\n{last}")
}

/// Whether `last` opens by sending the reader back to `prev` («Ya está lo importante arriba: …») and only sums it up.
fn points_back(prev: &str, last: &str) -> bool {
    let opening: String = last.chars().take(90).collect::<String>().to_lowercase();
    last.chars().count() * 2 < prev.chars().count() && !last.contains(['?', '¿'])
        && opening.split(['.', '\n', ':']).next().is_some_and(|first| first.split_whitespace().any(|word| word.trim_matches(',') == "arriba"))
}

/// Whether `last` is `prev` written again: some models repeat their whole answer after `offer_options`, with a few
/// words changed. The five of the saved chats share 97 to 100 % of their words and have the same length within 4 %; two of
/// a live test share 86 and 90 % and one is a third shorter. All start the same. A summary of `prev` or an answer that
/// goes on from it does not reach that.
fn restates(prev: &str, last: &str) -> bool {
    fn words(text: &str) -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() > 3).map(str::to_lowercase).collect()
    }
    let (old, new) = (words(prev), words(last));
    let (short, long) = (old.len().min(new.len()), old.len().max(new.len()));
    if short < 12 || short * 10 < long * 6 || old[..4] != new[..4] { return false; }
    let mut left = std::collections::HashMap::<&str, usize>::new();
    for word in &old { *left.entry(word.as_str()).or_default() += 1; }
    let shared = new.iter().filter(|word| left.get_mut(word.as_str()).filter(|n| **n > 0).map(|n| *n -= 1).is_some()).count();
    shared * 10 >= short * 8
}

fn looks_like_options_pointer(text: &str) -> bool {
    if text.chars().count() > 280 { return false; }
    let lower = text.to_lowercase();
    const POINTERS: &[&str] = &[
        "ya te lo expliqué", "ya te lo explique", "expliqué arriba", "explique arriba",
        "tienes las", "elige una de las", "elige una opción", "elige una opcion",
        "dime cuál de las", "dime cual de las", "opciones debajo", "opciones de abajo",
        "opciones abajo", "para continuar", "quedan pendientes",
    ];
    POINTERS.iter().any(|p| lower.contains(p))
}

/// What the model reads when its call made the engine ask the user (S3): never the card's arguments, never a phrase.
const ASKED_RESULT: &str = "Se preguntó al usuario y está esperando su respuesta. La respuesta es del usuario, no de ti: no la supongas ni la pidas por tu cuenta. Termina tu turno ahora, sin llamar a ninguna otra herramienta ni escribir nada más.";
/// What the model reads for a call it makes after the user stopped the turn.
const STOPPED_RESULT: &str = "el usuario detuvo el turno: esta llamada no se ejecutó. Termina tu turno sin llamar a nada más.";
/// The envelope loop reports repeated reads once per step; native tools need one result per call.
const REPEATED_READ_RESULT: &str = "not run: that page was already read this turn (same session page or identical file read). Use the previous result, request a specific missing range, or answer.";
/// What the model reads for a call it wrote before the user's words came back with another one of the same message: they
/// may be about this very call. The envelope loop leaves the rest of its reply out too.
const WRITTEN_BEFORE_RESULT: &str = "not run: you wrote this call before reading what the user typed, which came with another result of this message. Make it again if it still applies.";
/// The envelope's synthesis idea (`synthesis_only`) once this many calls in a row were skipped.
const ANSWER_NOW_AFTER: usize = 3;
const ANSWER_NOW: &str = " [AETHER: no new evidence came back: answer now with what you have.]";
/// What the model reads for any call it makes after that: nothing runs once the turn waits for the user.
const WAITING_RESULT: &str = "el turno espera la respuesta del usuario a la pregunta ya hecha: esta llamada no se ejecutó. Termina tu turno sin llamar a nada más.";
/// The same for an acting call, which is not lost: it waits behind the question and asks its own when that one is answered.
/// Not an error, so no client gives up on the calls that come after it in the message.
const QUEUED_RESULT: &str = "En cola: el turno espera la respuesta del usuario a la pregunta ya hecha, así que esta llamada no se ejecutó todavía. AETHER la propondrá después, con su propia confirmación. No la repitas ni escribas nada más.";

/// What the provider needs to run one native turn.
pub(crate) struct NativeRequest<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    /// The `--mcp-config` JSON that makes the CLI spawn the bridge relay.
    pub mcp_config: Value,
    pub max_turns: u32,
    /// Observed model round, independent of text and the inactivity clock.
    pub on_step: &'a (dyn Fn(u32) + Sync),
    pub idle: IdleClock,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The images attached to this turn's message (aether-documents-and-images S4), only for an engine that sees them
    /// (`EngineInfo::vision`): empty on every other turn, whose request is then exactly what it always was.
    pub images: &'a [super::images::ImageInput],
}

/// What a native run answers: the text, the model the CLI reports it used (empty when it did not say; the books use the
/// configured model, as the envelope does, so only the live checks read it) and its usage.
#[cfg_attr(test, derive(Debug))]
#[derive(Default)]
pub(crate) struct NativeAnswer { pub text: String, #[allow(dead_code)] pub model: String, pub usage: Option<crate::assistant::usage::Usage> }

/// An explicit capability granted only to a saved chat turn. An ordinary invocation
/// (including an independent review) must never attach to an ambient CLI conversation.
pub struct NativeSession {
    pub(crate) console: Option<Arc<super::native_console::Access>>,
    /// True only when this session's `ChatBinding` explicitly hashed the canonical console folder
    /// and console rules into its `(slot, scope)`, permitting safe per-folder cursor persistence.
    pub(crate) console_resumable: bool,
    pub(crate) resume: Option<String>,
    pub(crate) meter_scope: u64,
    pub(crate) timing: Mutex<Option<super::latency::NativeTiming>>,
    /// Consumed only after ACP recovered this exact, up-to-date conversation.
    pub(crate) after_replay: Mutex<Option<String>>,
    reported: Mutex<Option<String>>,
    conflicting: AtomicBool,
}

impl NativeSession {
    pub(crate) fn new(resume: Option<String>) -> Self {
        Self { resume, console: None, console_resumable: false, meter_scope: 0, timing: Mutex::new(None), after_replay: Mutex::new(None), reported: Mutex::new(None), conflicting: AtomicBool::new(false) }
    }

    /// Only transport control frames may report identity, never assistant/tool text.
    pub(crate) fn observe(&self, id: &str) {
        if !Self::valid(id) { return; }
        let mut reported = self.reported.lock().unwrap();
        if self.resume.as_deref().is_some_and(|expected| expected != id)
            || reported.as_deref().is_some_and(|previous| previous != id)
        {
            self.conflicting.store(true, Ordering::Relaxed);
        } else {
            *reported = Some(id.to_owned());
        }
    }

    /// Only a validated ACP session/new response can replace a rejected cursor.
    /// An unsolicited identity change in an ordinary resume is still conflicting.
    pub(crate) fn observe_created(&self, id: &str) {
        let mut reported = self.reported.lock().unwrap();
        if !Self::valid(id) || reported.is_some() || self.resume.as_deref() == Some(id) {
            self.invalidate();
        } else {
            *reported = Some(id.to_owned());
        }
    }

    pub(crate) fn valid(id: &str) -> bool {
        (8..=128).contains(&id.len()) && id.as_bytes()[0].is_ascii_alphanumeric()
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    }

    pub(crate) fn observed(&self) -> Option<String> {
        let reported = self.reported.lock().unwrap();
        if self.conflicting.load(Ordering::Relaxed) { None } else { reported.clone() }
    }

    pub(crate) fn invalidate(&self) { self.conflicting.store(true, Ordering::Relaxed); }
}

pub(crate) use super::portable::HistoryTurn;

/// The provider side of a native turn (implemented per engine: claude, codex, the APIs).
pub(crate) trait NativeRunner: Send + Sync {
    /// Runs the model with its tools served over the bridge described by `req.mcp_config`. Returns promptly after `cancel` is set.
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError>;

    /// The host's own record that it served `tools/list` on this turn. A CLI that would answer without its tools keeps it to
    /// check before it sends the question; the host checks it again after the answer.
    fn watch_listing(&self, _listed: &Arc<AtomicBool>) {}

    /// Optional per-turn tool host for warm ACP workers that keep a single persistent MCP bridge relay alive across turns,
    /// and for direct API runners that dispatch tools in-process without spawning `mcp_bridge`.
    fn attach_host(&self, _host: Arc<dyn mcp_rpc::ToolHost + Send + Sync>) {}

    /// Whether this runner requires a per-turn `mcp_bridge` pipe and secret handoff file.
    /// Direct API runners return `false` and use `attach_host` directly.
    fn needs_bridge(&self) -> bool { true }

    /// Whether this runner manages its own `PersistentBridge` across turns and only needs
    /// the `bridge_exe` path (no throwaway per-turn `SecretFile`, pipe listener, or bridge thread).
    fn uses_persistent_bridge(&self) -> bool { false }

    fn accepts_history(&self, _effort: Option<&str>) -> bool { false }

    /// Whether this runner's MCP client loads tools lazily without exposing JSON parameter schemas to the model
    /// (e.g. AGY's restricted `radar-native` agent). When `true`, `native_branch` appends a compact schema reference
    /// built from the turn's exact active catalog.
    fn inline_tool_schemas(&self) -> bool { false }

    fn run_with_history(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), _history: &[HistoryTurn]) -> Result<NativeAnswer, AssistantError> {
        self.run_native(req, cancel, on_text)
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), _session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.run_native(req, cancel, on_text)
    }
}

/// What a native turn needs from the turn that starts it.
pub(super) struct NativeInput<'a> {
    pub draft: Arc<Mutex<Draft>>,
    /// The same user turn may continue in a second native invocation.
    unrun: Arc<Mutex<Vec<(String, String)>>>,
    /// The groups `more_tools` turned on, which last for the same turn.
    more: Arc<more_tools::TurnedOn>,
    /// Which of the `MAX_STRETCHES` of the request this is, from 1.
    stretch: u32,
    pub user: &'a str,
    pub profile: Option<&'a str>,
    pub delegation_only: Option<&'a Path>,
    /// The engine's name, for the bridge-session audit row.
    pub engine: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub system: &'a str,
    pub prompt: &'a str,
    pub history: &'a [HistoryTurn],
    /// The images the runner sends with `prompt` (`NativeRequest::images`).
    pub images: &'a [super::images::ImageInput],
    /// The turn's own prompt sections (`live_test_tools::prompt_for`, the pipeline, CI and MCP sections): their `{"tool":"` lines.
    pub extra_catalogs: &'a str,
    /// Whether `image_prompt` activated `look_at_image` for this turn.
    pub has_image_guide: bool,
    pub save_transcript: bool,
    /// The turn's metered provider when its engine is a CLI (`claude`, `openai`): where the envelope counts its calls, and so
    /// where the turn counts its own, once. `None` for the API engines, whose runner counts each request.
    pub meter: Option<Arc<dyn crate::assistant::Provider>>,
    /// What the turn's prefetch already read: the answer's sources footer includes it. Moved into the turn; given back
    /// here when the turn did not run (`NATIVE_UNAVAILABLE`), so the envelope loop starts from the same sources.
    pub sources: Mutex<response::Sources>,
    /// Initial ordered steps for this turn (empty -> derived from `user` when multi-part).
    pub remaining_steps: Vec<backlog::PlanStep>,
    /// Tool gate for continuations (`Normal`, `ReadOnly`, `Pair`).
    pub gate: backlog::OwnedToolGate,
    /// Whether this turn is already a continuation (disables automatic post-tool nudge loops).
    pub continuing: bool,
    /// It is the step to keep a promise or take it back (`Again::Promise`): the user has the answer that made it, and sees of
    /// this step only what it adds.
    pub mending: Option<super::promises::Promise>,
    /// How many agents of the request were left when the model was last sent on with them.
    pub sent_on: Option<usize>,
    /// Turn cap passed to the provider (`NATIVE_MAX_TURNS` normally, smaller for bounded continuations).
    pub max_turns: u32,
}

/// The call that made the engine ask the user: the turn ends on its question (the envelope loop's `ToolOutcome::Ask` arm).
struct Asked {
    /// Collective request with more calls in the same provider message.
    /// Hold the first call too; no partial approval is shown while it drains.
    deferred: bool,
    question: String,
    call: Call,
    /// What the model called after it, in order: `Backlog::after_ask` keeps the acting ones behind the question.
    later: Vec<Call>,
    /// What the model listed as left after them, in the same message.
    declared: Vec<String>,
    /// When the question was made.
    at: Instant,
}

/// Wakes the watcher thread as soon as the runner returns (including on panic unwind) instead of waiting out `WATCH_EVERY`.
struct DoneSignal {
    done: Mutex<bool>,
    cv: Condvar,
}
impl DoneSignal {
    fn new() -> Self { Self { done: Mutex::new(false), cv: Condvar::new() } }
}
struct NotifyOnDrop<'a>(&'a DoneSignal);
impl Drop for NotifyOnDrop<'_> {
    fn drop(&mut self) {
        *self.0.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.0.cv.notify_all();
    }
}

/// What the envelope loop remembers of a turn so it does not run the same thing twice (`think_with_seed`), kept per native turn
/// with the same helpers: pages already read, git calls that failed, sessions no store has, and the skips in a row.
#[derive(Default)]
struct Guardrails {
    plan: backlog::NativePlan,
    /// The actions that already ran in this turn: the model's list of what is left never holds them.
    made: Vec<Call>,
    reads: read_progress::ReadProgress,
    failed_git: failed_git::FailedGit,
    missing_sessions: missing_sessions::MissingSessions,
    page_brake: page_brake::PageBrake,
    skipped_in_a_row: usize,
}

impl Guardrails {
    /// Why the envelope loop would skip this call, in its words as a tool result; `None` when it runs.
    fn skip(&mut self, call: &Call, aether: &Aether, validation: Option<Option<&crate::assistant::lookups::local::FileStamp>>, observation: &mut Option<u64>) -> Option<String> {
        let why = if self.plan.repeats(call) {
            format!("{} -> not run: {}", super::clean(&call.tool, 30), backlog::REPEATED_TARGET)
        } else if let Some(previous) = validation.and_then(|stamp| self.reads.unchanged_plain(call, stamp)) {
            *observation = Some(previous);
            aether.skipped(|t| t.already_read += 1);
            "not run: that file page was already read this turn and has not changed. Use what you have or ask for something different.".into()
        } else if self.reads.already_read(call) {
            aether.skipped(|t| t.already_read += 1);
            REPEATED_READ_RESULT.to_owned()
        } else if let Some(why) = self.failed_git.blocked(call) {
            aether.skipped(|t| t.failed_git += 1);
            format!("{} -> not run: git already failed in this folder this turn ({why}). Do not repeat it: ask something else or answer with what you have.", super::clean(&call.tool, 30))
        } else if let Some(id) = self.missing_sessions.blocked(call) {
            aether.skipped(|t| t.missing_session += 1);
            super::missing_sessions::not_run(&super::clean(&id, 80))
        } else if let Some(id) = self.page_brake.blocked(call) {
            aether.skipped(|t| t.page_brake += 1);
            page_brake::not_run(&super::clean(&id, 80))
        } else {
            self.skipped_in_a_row = 0;
            return None;
        };
        self.skipped_in_a_row += 1;
        Some(if self.skipped_in_a_row >= ANSWER_NOW_AFTER { format!("{why}{ANSWER_NOW}") } else { why })
    }

    /// What a dispatched call returned, remembered the way the envelope loop remembers it.
    fn record(&mut self, call: &Call, text: &str, stamp: Option<crate::assistant::lookups::local::FileStamp>) -> Option<String> {
        let refused = text.starts_with("refused: ");
        // One that did not work is still to be done.
        if !refused && !super::READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !research::is_web_tool(&call.tool) && !super::is_local_memory_write(&call.tool) {
            if !text.starts_with("failed: ") { self.made.push(call.clone()); }
            self.failed_git.acted_by(call);
        }
        let attended = if refused {
            self.plan.refuse(call);
            None
        } else if super::completed_check(call, text) {
            self.plan.attend_checked_call(call)
        } else {
            self.plan.attend_call(call)
        };
        self.reads.record(call, text);
        self.reads.record_plain(call, stamp, text);
        self.failed_git.record(call, text);
        self.missing_sessions.record(call, text);
        self.page_brake.record(call, text);
        attended
    }
}

struct ToolLog {
    /// Short notes for the normal post-tool continuation.
    notes: Vec<String>,
    /// Bounded evidence for answer-only recovery. An action invalidates this path.
    answer_reads: Option<Vec<String>>,
}

/// The tools of one turn, served over the bridge. Calls arrive on the bridge thread, one at a time.
struct TurnTools {
    draft: Arc<Mutex<Draft>>,
    stream_visible: bool,
    /// Whether streamed pre-tool prose may be promoted into a confirmation card (`BeforeAsk`).
    /// Direct API engines stream `SayDelta` live for low TTFT while keeping pre-question drafts out of confirmation cards.
    promote_before_ask: bool,
    idle: IdleClock,
    window: Option<super::computer::Access>,
    ticket: Option<super::lease::Ticket>,
    aether: Arc<Aether>,
    /// Nobody asked for what the turn does (`waits::State::unasked`), whenever each of its calls ends.
    unasked: bool,
    user: String,
    original: Option<String>,
    profile: Option<String>,
    delegation_only: Option<PathBuf>,
    save_transcript: bool,
    budget: usize,
    extra_catalogs: String,
    has_image_guide: bool,
    sources: Mutex<response::Sources>,
    /// What `offer_options` collected: shown after the answer, never before.
    options: Mutex<Vec<String>>,
    /// What `ask_user` collected: shown after the answer. Once there is one, only another question or the list of what is
    /// left goes through (`dispatch`): whatever else the model calls would be done before the user decides.
    questions: Mutex<Vec<questionnaire::Question>>,
    /// What `suggest_replies` collected: shown after the answer (and its options), never before.
    suggestions: Mutex<Vec<String>>,
    /// The read-only access the last `tools/list` (or notification) was built for.
    listed_read_only: AtomicBool,
    /// The turn's cancel flag, shared with the runner: set when a call asks, so the provider stops the CLI.
    cancel: Arc<AtomicBool>,
    /// Serialize the decision to stop after a refusal with starting the next tool.
    dispatch_wait: Mutex<turn_progress::DispatchWait>,
    /// Fast atomic gate so per-token streaming and watcher ticks skip `dispatch_wait` lock when no refusal occurred.
    dispatch_wait_active: AtomicBool,
    /// The first call that asked. Once set, nothing else the model calls is dispatched.
    asked: Mutex<Option<Asked>>,
    /// Fast atomic mirror of `asked.is_some()` for the per-token streaming hot path.
    asked_flag: AtomicBool,
    /// How many tool calls the model made: a turn that failed before the first one has done nothing to repeat.
    calls: AtomicUsize,
    /// Substantive tool calls charged against `tool_steps` (excluding up to `MAX_FREE_OVERHEAD_CALLS` non-substantive calls).
    budget_calls: AtomicUsize,
    /// Non-substantive (presentation, guard-skipped, or locally refused) calls exempted from `budget_calls` so far.
    overhead_calls: AtomicUsize,
    /// Per-tool count of failed/refused mutating action calls so retries stop receiving free overhead after 2 hits.
    action_failure_overhead: Mutex<std::collections::HashMap<String, usize>>,
    /// Whether the host ever received `tools/list`: every MCP client lists at startup, so one that did not never reached the bridge.
    listed: Arc<AtomicBool>,
    /// What the turn already did, so the model is not allowed to repeat it (the envelope loop's own bookkeeping).
    guards: Mutex<Guardrails>,
    /// Independent of the provider's own turn accounting; reserve a closing step.
    progress: Mutex<turn_progress::Progress>,
    /// The message whose calls were written without the words of the user that one of them brought back.
    heard_in: Mutex<Option<usize>>,
    tool_steps: usize,
    /// Display only: the tighter of the local checkpoint and the CLI's
    /// call budget for this invocation, including short continuations.
    call_limit: Option<usize>,
    /// Streamed assistant text accumulated before a tool call (used to commit pre-Ask answers before confirmation cards).
    pre_tool_text: Mutex<String>,
    /// Substantive pre-Ask answers already published visibly before an action confirmation card.
    committed_answers: Mutex<Vec<String>>,
    /// At most one order refusal when the model tries to jump to an action before answering an explicit preceding question.
    order_nudged: AtomicBool,
    /// Continuation gate (`Normal`, `ReadOnly`, `Pair`).
    gate: backlog::OwnedToolGate,
    /// Non-security action refusals, for the backlog and the final launch status.
    unrun: Arc<Mutex<Vec<(String, String)>>>,
    more: Arc<more_tools::TurnedOn>,
    /// The provider's own terminal, when this turn lent it.
    console: Option<Arc<super::native_console::Access>>,
    tool_log: Mutex<ToolLog>,
}

impl TurnTools {
    fn before_ask(&self) -> Option<BeforeAsk> {
        (self.promote_before_ask && self.delegation_only.is_none()).then(|| BeforeAsk::Stream(self.draft.clone()))
    }

    fn effect_free_tools() -> Vec<Value> {
        vec![
            json!({
                "name": OFFER_OPTIONS,
                "description": format!("Ofrece al usuario hasta {} alternativas cortas (máximo {} caracteres cada una, la que recomiendas primero) como botones junto a tu respuesta final. Úsala SOLO cuando exista una decisión genuina entre caminos distintos que deba tomar el usuario: NUNCA en lugar de responder una pregunta, resumen, auditoría o explicación. Escribe siempre tu respuesta completa en tu mensaje final (después de llamar a esta herramienta) y nunca respondas solo «elige una opción» ni «ya te lo expliqué arriba». Nunca ofrezcas un «sí» ni una confirmación: eso lo escribe el usuario.", protocol::MAX_OPTIONS, protocol::OPTION_CHARS),
                "inputSchema": {
                    "type": "object",
                    "properties": {"options": {"type": "array", "items": {"type": "string", "maxLength": protocol::OPTION_CHARS}, "maxItems": protocol::MAX_OPTIONS, "description": "Las alternativas, la recomendada primero"}},
                    "required": ["options"],
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": SUGGEST_REPLIES,
                "description": format!("OPCIONAL: sugiere hasta {} mensajes cortos (máximo {} caracteres cada uno, el más útil primero) que el usuario podría escribirte a continuación, en su voz y en su idioma (por ejemplo «Agrega pruebas para ese caso» o «¿Qué falta para cerrarlo?»). Se muestran debajo de tu respuesta final; elegir uno solo rellena el campo de mensaje del usuario. NUNCA hagas una ronda extra de herramientas solo para llamarla cuando ya puedes responder directamente; omítela en respuestas simples, estados o despedidas, y solo inclúyela si aporta un siguiente paso útil. Nunca sugieras un «sí» ni una confirmación. Escribe siempre tu respuesta completa en tu mensaje final.", protocol::MAX_SUGGESTIONS, protocol::SUGGESTION_CHARS),
                "inputSchema": {
                    "type": "object",
                    "properties": {"replies": {"type": "array", "items": {"type": "string", "maxLength": protocol::SUGGESTION_CHARS}, "maxItems": protocol::MAX_SUGGESTIONS, "description": "Los mensajes sugeridos, el más útil primero"}},
                    "required": ["replies"],
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": PROPOSE_TASKS,
                "description": "Muestra al usuario, arriba a la derecha, los pasos de su petición y por cuál vas. Úsala ANTES de la primera acción siempre que la petición te tome tres pasos o más, también cuando lo haces todo tú aquí (investigar, diseñar, escribir, comprobar): en «tasks», TODOS los pasos en orden, de tres a ocho, cada uno una sola acción concreta, con su verbo y su objeto («Actualizar las pruebas del selector»). Al terminar cada uno llámala otra vez solo con «done», junto a la llamada del paso siguiente, y antes de tu respuesta final con todos los que terminaste. Nunca cuentes uno que no terminaste. No son pasos confirmar, esperar, vigilar o avisar, ni lo que hará el agente que lanzas. Con uno o dos pasos no la uses. No ejecuta nada y no da permiso para nada: cada paso que actúe sigue pidiendo su confirmación.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "tasks": {"type": "array", "items": {"type": "string"}, "description": "Todos los pasos, en orden; sin él siguen los que ya anotaste"},
                        "done": {"type": "integer", "minimum": 0, "description": "Cuántos pasos van terminados, contando desde el primero"},
                    },
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": ASK_USER,
                "description": format!("Pregunta al usuario antes de suponer, con un cuestionario. Úsala cuando su petición, con lo que ya sabes y lo que puedes consultar, todavía admite varias lecturas que llevan a resultados distintos: qué alcance, qué formato, a qué se refiere, qué conservar o borrar. Llámala antes de actuar, de lanzar un agente o de escribir su encargo. Una pregunta por decisión, todas en una sola llamada ({} como mucho), con {} a {} opciones concretas y lo que implica cada una; la que recomiendas, primero. No la uses para lo que puedes averiguar con tus herramientas, lo que el usuario ya dijo, el orden de tus pasos, un detalle menor (elígelo y dilo) ni para pedir permiso: eso lo hace la tarjeta de confirmación. El usuario puede además escribir otra respuesta o dejarte decidir. Sus respuestas llegan en su siguiente mensaje: después de llamarla, termina con una o dos frases.", questionnaire::MAX_QUESTIONS, questionnaire::MIN_CHOICES, questionnaire::MAX_CHOICES),
                "inputSchema": {
                    "type": "object",
                    "properties": {"questions": {"type": "array", "items": questionnaire::schema(), "maxItems": questionnaire::MAX_QUESTIONS, "description": "Las preguntas, primero la que más condiciona a las demás"}},
                    "required": ["questions"],
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": WAIT_FOR,
                "description": "Solo si el usuario pide expresamente un aviso futuro: espera la respuesta de un agente (agent) o el plazo solicitado (minutes). No se usa por despachar, para consultar el estado actual ni para repetir una espera. No dupliques un aviso ya confirmado. Vuelve enseguida; si se acepta, termina tu respuesta. Las noticias o el vencimiento abren un turno para cumplir solo lo pedido.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "agent": {"type": "string", "description": "El agente: su ref t-..., el id o nombre corto de su misión, o la #etiqueta de su sesión"},
                        "minutes": {"type": "integer", "minimum": 1, "maximum": super::waits::wait_for::MAX_MINUTES, "description": "Sin agent, cuánto esperar; con agent, cuánto como mucho"},
                        "then": {"type": "string", "maxLength": super::waits::wait_for::NOTE_CHARS, "description": "Qué harás cuando llegue, en una frase"},
                    },
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": BACKGROUND_STATUS,
                "description": "Dice qué dejó en marcha este chat (procesos, comandos, comprobaciones y esperas) y desde cuándo; con «id», lo que escribió uno, también después de terminar: las últimas líneas, o las que pidas con from_line y lines. Para leer una salida que no cupo o cuando el usuario pregunta cómo va; nunca para esperar a que termine, porque su final te abre un turno solo.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string", "description": "El trabajo: p1, p2..."},
                        "from_line": {"type": "integer", "minimum": 1, "description": "Desde qué línea de su salida; sin esto, las últimas"},
                        "lines": {"type": "integer", "minimum": 1, "description": "Cuántas; sin esto, las que quepan en la respuesta"},
                    },
                },
                "annotations": {"readOnlyHint": true},
            }),
            more_tools::schema(),
        ]
    }

    /// `wait_for`. A turn that only starts a second agent speaks to nobody, so it has nothing to come back to.
    fn wait_for(&self, args: &Value) -> (String, bool) {
        if self.delegation_only.is_some() {
            return (format!("refused: {WAIT_FOR} no se usa en este paso: termina con lo que tienes."), true);
        }
        Self::told(self.aether.wait_for(args))
    }

    fn told(result: Result<String, String>) -> (String, bool) {
        match result { Ok(text) => (text, false), Err(why) => (format!("refused: {why}."), true) }
    }

    /// Records the questions the turn ends on. Several calls of one turn add up to one form.
    fn ask_user(&self, args: &Value) -> (String, bool) {
        // A turn that only finishes something already decided (a second agent, a search, a failed check) asks nothing new.
        if self.delegation_only.is_some() || !matches!(self.gate, backlog::OwnedToolGate::Normal | backlog::OwnedToolGate::ReadOnly | backlog::OwnedToolGate::PairNoMoreLaunches) {
            return (format!("refused: {ASK_USER} no se usa en este paso: termina con lo que tienes."), true);
        }
        // What a web page says must not come back as the user's own words.
        if self.aether.web_tainted() {
            return ("refused: La consulta web cierra el cuestionario en este turno. Pregunta en tu mensaje.".into(), true);
        }
        // The answers come in a turn that no longer carries the messages the user selected.
        if self.aether.thread.portable.has_selection() {
            return ("refused: Este turno lleva mensajes elegidos por el usuario. Pregunta en tu mensaje.".into(), true);
        }
        let asked = match questionnaire::Question::list(args) { Ok(asked) => asked, Err(why) => return (why, true) };
        let mut form = self.questions.lock().unwrap_or_else(|e| e.into_inner());
        let new: Vec<_> = asked.into_iter().filter(|q| form.iter().all(|old| old.text != q.text)).collect();
        if form.len() + new.len() > questionnaire::MAX_QUESTIONS {
            return (format!("{ASK_USER}: ya hay {} preguntas y caben {}. Termina tu turno con las que están.", form.len(), questionnaire::MAX_QUESTIONS), true);
        }
        form.extend(new);
        (questionnaire::recorded(form.len()), false)
    }

    fn offer_options(&self, args: &Value) -> (String, bool) {
        let Some(items) = args.get("options").and_then(Value::as_array) else {
            return (format!("{OFFER_OPTIONS}: «options» debe ser una lista de textos"), true);
        };
        let Some(labels) = items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>() else {
            return (format!("{OFFER_OPTIONS}: cada opción debe ser un texto"), true);
        };
        let mut options = protocol::offered(&labels);
        if self.aether.web_tainted() {
            options.retain(|label| research::action(label).is_none() && !label.trim_start().starts_with("Buscar en internet:"));
        }
        if options.is_empty() {
            return (format!("{OFFER_OPTIONS}: ninguna opción sirve (vacías, o un «sí»/confirmación que solo escribe el usuario); no se ofreció nada"), true);
        }
        let text = format!("Opciones registradas ({}): se mostrarán como botones debajo de tu respuesta. Si ya la escribiste entera, termina sin repetirla; si no, escríbela ahora completa (nunca solo «elige una opción» ni «ya te lo expliqué arriba»).", options.len());
        *self.options.lock().unwrap_or_else(|e| e.into_inner()) = options;
        (text, false)
    }

    fn suggest_replies(&self, args: &Value) -> (String, bool) {
        let Some(items) = args.get("replies").and_then(Value::as_array) else {
            return (format!("{SUGGEST_REPLIES}: «replies» debe ser una lista de textos"), true);
        };
        let Some(texts) = items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>() else {
            return (format!("{SUGGEST_REPLIES}: cada respuesta sugerida debe ser un texto"), true);
        };
        let mut replies = protocol::suggested(&texts);
        if self.aether.web_tainted() {
            replies.retain(|label| research::action(label).is_none() && !label.trim_start().starts_with("Buscar en internet:"));
        }
        if replies.is_empty() {
            return (format!("{SUGGEST_REPLIES}: ninguna sugerencia sirve (vacías, o un «sí»/confirmación que solo escribe el usuario); no se sugirió nada"), true);
        }
        let text = format!("Sugerencias registradas ({}): el usuario las verá debajo de tu respuesta final y podrá copiarlas a su campo de mensaje; nada se envía solo. Escribe ahora tu respuesta completa.", replies.len());
        *self.suggestions.lock().unwrap_or_else(|e| e.into_inner()) = replies;
        (text, false)
    }

    /// The steps a `propose_tasks` lists, as the model wrote them, or why it is no list of steps.
    fn listed_tasks(args: &Value) -> Result<Vec<String>, String> {
        let items = args.get("tasks").and_then(Value::as_array).ok_or_else(|| format!("{PROPOSE_TASKS}: «tasks» debe ser una lista de textos"))?;
        let labels = items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>().ok_or_else(|| format!("{PROPOSE_TASKS}: cada paso debe ser un texto"))?;
        if labels.iter().all(|label| label.trim().is_empty()) { return Err(format!("{PROPOSE_TASKS}: ningún paso sirve; no se mostró nada")); }
        Ok(labels)
    }

    /// The message this turn answers: the one that began it all when it goes on after a question.
    fn request(&self) -> &str { self.original.as_deref().unwrap_or(&self.user) }

    fn listed_steps(&self) -> std::sync::MutexGuard<'_, Listed> { self.aether.listed_steps.lock().unwrap_or_else(|e| e.into_inner()) }

    /// What a `propose_tasks` leaves said of the steps of the request, or why it says nothing.
    fn told_steps(&self, args: &Value) -> Result<Told, String> {
        let given = |name: &str| args.get(name).filter(|value| !value.is_null());
        let tasks = given("tasks").map(|_| Self::listed_tasks(args)).transpose()?;
        let done = given("done").map(|done| done.as_u64().ok_or_else(|| format!("{PROPOSE_TASKS}: «done» debe ser cuántos pasos van terminados"))).transpose()?
            .map(|done| usize::try_from(done).unwrap_or(usize::MAX));
        // A failed-check continuation has steps of its own, which are not the request's.
        let told = if self.delegation_only.is_some() { Listed::default().tell(self.request(), tasks, done) } else { self.listed_steps().tell(self.request(), tasks, done) };
        told.map_err(|why| format!("{PROPOSE_TASKS}: {why}"))
    }

    fn propose_tasks(&self, args: &Value) -> (String, bool) {
        let Told { steps, done } = match self.told_steps(args) { Ok(told) => told, Err(why) => return (why, true) };
        let counted = args.get("done").is_some_and(|done| !done.is_null());
        let mut left = steps[done..].to_vec();
        // A failed-check continuation never changes the queue (the envelope loop's own rule).
        if self.delegation_only.is_none() {
            let labels = {
                let mut guards = self.guards.lock().unwrap_or_else(|e| e.into_inner());
                left = backlog::not_called(left, &guards.made);
                if counted || !left.is_empty() {
                    guards.plan.replace(&left);
                    guards.plan.written_in(self.idle.message.current());
                    if self.written_before_their_words() { guards.plan.amend(); }
                }
                guards.plan.labels()
            };
            // A list of nothing left to do changes nothing, unless it is the count that ends it.
            if counted || !left.is_empty() {
                // Without a count, the first ones that already had their call are behind.
                let called = if counted { 0 } else { steps[done..].iter().take_while(|step| !left.contains(step)).count() };
                self.show_steps(steps.clone(), done + called);
                self.aether.publish_tasks(labels);
            }
        }
        (Self::tasks_note(&steps, done, &left, counted), false)
    }

    /// The chat shows them where the user looks for what goes on.
    fn show_steps(&self, steps: Vec<String>, done: usize) {
        if steps.is_empty() || self.aether.stop.load(Ordering::SeqCst) { return; }
        self.aether.emit_console_block(|| ConsoleMessage::Steps { steps, done });
    }

    fn tasks_note(steps: &[String], done: usize, left: &[String], counted: bool) -> String {
        if steps.is_empty() || (left.is_empty() && !counted) { return format!("{PROPOSE_TASKS}: nada que anotar. Lo que ya llamaste, esperar, confirmar y avisar no son pasos pendientes: sigue sin lista."); }
        if counted { return format!("Pasos al día: van {done} de {}.", steps.len()); }
        format!("Pasos registrados ({}). Al terminar cada uno, llama otra vez a {PROPOSE_TASKS} solo con «done».", left.len())
    }

    /// What the model has to be told of its list after a call that worked. Never in a turn that is about something else, nor
    /// where it could not list anything.
    fn steps_note(&self) -> Option<String> {
        if self.delegation_only.is_some() || self.asked_flag.load(Ordering::Acquire) || !matches!(self.gate, backlog::OwnedToolGate::Normal) { return None; }
        let note = self.listed_steps().worked(self.request())?;
        let closing = self.progress.lock().unwrap_or_else(|e| e.into_inner()).closing.is_some();
        (!closing && !self.unasked && !self.cancel.load(Ordering::SeqCst) && !self.aether.web_tainted()).then_some(note)
    }
}

impl TurnTools {
    /// `desktop`: the tool that takes the user's screen, mouse and keyboard, when there is a model that can (`pilot_tools`).
    fn catalog(read_only: bool, extra: &str, window: Option<&super::computer::Access>, desktop: Vec<Value>) -> Vec<Value> {
        let mut tools = native_tools::turn_tools_for(read_only, extra);
        // Keep session-stable schemas + presentation tools in the common prefix, ahead of
        // per-turn volatile tools (`web_*`, `conversation_recall`) and turn-only `extra` tools.
        let split = native_tools::turn_stable_prefix_len(read_only).min(tools.len());
        tools.splice(split..split, Self::effect_free_tools());
        if !read_only {
            if let Some(access) = window { tools.extend(super::computer::tools(access)); }
            tools.extend(desktop);
        }
        tools
    }

    /// Names of the active catalog without materializing every JSON schema.
    fn catalog_names(read_only: bool, extra: &str, window: Option<&super::computer::Access>, desktop: &[Value]) -> Vec<String> {
        let mut names = native_tools::turn_names_for(read_only, extra);
        let split = native_tools::turn_stable_prefix_len(read_only).min(names.len());
        names.splice(split..split, TURN_TOOLS.map(str::to_owned));
        if !read_only {
            if let Some(access) = window {
                names.extend(super::computer::tools(access).into_iter().filter_map(|t| t["name"].as_str().map(str::to_owned)));
            }
            names.extend(desktop.iter().filter_map(|t| t["name"].as_str().map(str::to_owned)));
        }
        names
    }
}

impl mcp_rpc::ToolHost for TurnTools {
    fn tools(&self) -> Vec<Value> {
        if !self.listed.swap(true, Ordering::SeqCst) { self.idle.renew(); }
        let read_only = self.gate.requires_read_only() || self.aether.read_only_host();
        self.listed_read_only.store(read_only, Ordering::SeqCst);
        self.more.news.store(false, Ordering::SeqCst);
        self.listing(read_only)
    }

    fn take_list_changed(&self) -> bool {
        let read_only = self.gate.requires_read_only() || self.aether.read_only_host();
        let grew = self.more.news.swap(false, Ordering::SeqCst);
        self.listed_read_only.swap(read_only, Ordering::SeqCst) != read_only || grew
    }

    fn call_rich(&self, name: &str, args: Value) -> mcp_rpc::ToolResult {
        let (((text, is_error), ui_images), mut images) = super::computer::scoped(
            self.window.as_ref(),
            true,
            || super::visible_context::scoped_images(|| self.call(name, args)),
        );
        images.extend(ui_images);
        mcp_rpc::ToolResult { text, is_error, images: if is_error { Vec::new() } else { images } }
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let inner = more_tools::inner(name, &args);
        let (name, args) = match inner { Some((ref tool, args)) => (tool.as_str(), args), None => (name, args) };
        // Revoked generations are inert, including for the new turn's budget.
        if self.ticket.as_ref().is_some_and(|t| !t.active()) { return (STOPPED_RESULT.to_owned(), true); }
        // The user stopped the turn: nothing the model still calls runs, asks or is remembered (the envelope loop checks before every call).
        if self.aether.stop.load(Ordering::SeqCst) { return (STOPPED_RESULT.to_owned(), true); }
        let _call = self.unasked.then(|| self.aether.nobodys_call());
        let total_calls = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        self.idle.message.received();
        // The turn ends on the question: what the model still calls is not run, only remembered for the backlog.
        if self.asked_flag.load(Ordering::Acquire) {
            if let Some(asked) = self.asked.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                // The list of what is left, written in the message that asked: only an engine that says where its message ends tells it from a later one.
                if name == PROPOSE_TASKS && self.delegation_only.is_none() && self.idle.message.reported() {
                    let told = self.told_steps(&args);
                    self.end_after(asked);
                    return match told {
                        Ok(Told { steps, done }) => {
                            asked.declared = steps[done..].to_vec();
                            let note = Self::tasks_note(&steps, done, &asked.declared, args.get("done").is_some_and(|done| !done.is_null()));
                            self.show_steps(steps, done);
                            (note, false)
                        }
                        Err(why) => (why, true),
                    };
                }
                // Never queue a duplicate agent launch for the same target behind a pending launch picker
                // on a single-agent request, while still queuing distinct multi-project sibling launches.
                fn launch_target(a: &Value) -> Option<&str> {
                    a.get("repo").or_else(|| a.get("folder")).and_then(Value::as_str).map(str::trim)
                }
                let same_launch_target = launch_target(&args) == launch_target(&asked.call.args);
                let duplicate_single_launch = super::LAUNCH_TOOLS.contains(&name)
                    && super::LAUNCH_TOOLS.contains(&asked.call.tool.as_str())
                    && same_launch_target
                    && !self.expects_siblings();
                let queued = !duplicate_single_launch
                    && self.delegation_only.is_none()
                    && !super::READ_ONLY_TOOLS.contains(&name)
                    && !super::is_local_memory_write(name)
                    && !is_presentation_tool(name)
                    && !matches!(name, research::INTENT | research::TOOL | research::FETCH | BACKGROUND_STATUS | MORE_TOOLS);
                if queued { asked.later.push(Call { tool: name.to_owned(), args }); }
                self.end_after(asked);
                return if queued { (QUEUED_RESULT.to_owned(), false) } else { (WAITING_RESULT.to_owned(), true) };
            }
        }
        if self.cancel.load(Ordering::SeqCst) || self.idle.expired() { return (STOPPED_RESULT.to_owned(), true); }
        let _activity = self.idle.begin_tool();
        let action = turn_progress::action(name, &args);
        {
            let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
            if progress.closing.is_some() {
                // The provider ignored the reserved answer-only step. End the
                // run locally without dispatching or accepting another action.
                self.idle.mark_hard_stop();
                self.cancel.store(true, Ordering::SeqCst);
                return (format!("not run: {}", turn_progress::CLOSE), true);
            }
            if !progress.allow(action) { return (format!("not run: {}", turn_progress::CLOSE), true); }
        }
        if !self.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner()).begin_tool(Instant::now()) {
            self.idle.mark_hard_stop();
            self.cancel.store(true, Ordering::SeqCst);
            return (STOPPED_RESULT.to_owned(), true);
        }
        let mut observation = None;
        let mut skipped = false;
        let folder = args["folder"].as_str().unwrap_or_default().to_owned();
        let (mut text, failed) = self.dispatch(name, args, &mut observation, &mut skipped);
        if self.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner()).end_tool(Instant::now()) {
            self.idle.mark_hard_stop();
            self.cancel.store(true, Ordering::SeqCst);
        }
        let worked = !is_presentation_tool(name) && !matches!(name, MORE_TOOLS | BACKGROUND_STATUS) && !skipped && !failed && !is_local_refusal(&text);
        let is_read_only_or_meta = super::READ_ONLY_TOOLS.contains(&name)
            || research::is_web_tool(name)
            || super::is_local_memory_write(name)
            || is_presentation_tool(name)
            || matches!(name, MORE_TOOLS | BACKGROUND_STATUS);
        let action_failure = !is_read_only_or_meta && !skipped && is_action_failure(name, &text, failed);
        let immutable_dispatch_refusal = name == "dispatch_mission"
            && super::autonomy_tools::is_immutable_request_refusal(&text);
        let action_overhead_allowed = if action_failure {
            let mut counts = self.action_failure_overhead.lock().unwrap_or_else(|e| e.into_inner());
            let entry = counts.entry(name.to_owned()).or_insert(0);
            *entry += 1;
            *entry <= MAX_FREE_ACTION_FAILURE_OVERHEAD
        } else {
            true
        };
        let non_substantive = (is_presentation_tool(name) || skipped || failed || is_local_refusal(&text))
            && action_overhead_allowed;
        let free_overhead = non_substantive && {
            let mut cur = self.overhead_calls.load(Ordering::SeqCst);
            loop {
                if cur >= MAX_FREE_OVERHEAD_CALLS { break false; }
                match self.overhead_calls.compare_exchange_weak(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => break true,
                    Err(observed) => cur = observed,
                }
            }
        };
        let used = if free_overhead {
            self.budget_calls.load(Ordering::SeqCst)
        } else {
            let next = self.budget_calls.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some(limit) = self.call_limit {
                self.aether.emit_console_block(|| ConsoleMessage::EngineStep(EngineStep::Calls(next, limit)));
            }
            next
        };
        if !self.cancel.load(Ordering::SeqCst) {
            let left = self.tool_steps.saturating_sub(used);
            let overhead_exhausted = total_calls >= self.tool_steps.saturating_add(MAX_FREE_OVERHEAD_CALLS);
            let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
            let mut action_brake_msg: Option<&'static str> = None;
            if !is_read_only_or_meta && !skipped && !immutable_dispatch_refusal {
                match progress.observe_action_failure(name, &text, action_failure) {
                    Some(true) => { action_brake_msg = Some(turn_progress::CLOSE); }
                    Some(false) => { action_brake_msg = Some(turn_progress::REPEAT_FAILURE_WARNING); }
                    None => {}
                }
            }
            let loop_warned = match observation {
                Some(outcome) => progress.observe_fingerprint(action, outcome),
                None => progress.observe(action, &text, failed),
            };
            if left == 0 || overhead_exhausted {
                progress.closing = Some(Brake::Checkpoint);
                text.push_str(&format!(" {}", turn_progress::CLOSE));
            } else if let Some(msg) = action_brake_msg {
                text.push_str(&format!(" {msg}"));
            } else if loop_warned {
                text.push_str(&format!(" {}", turn_progress::WARNING));
            }
            let effective_left = if overhead_exhausted { 0 } else { left };
            if let Some(note) = page_brake::left_note(effective_left, "calls") { text.push_str(&format!(" {note}")); }
        }
        // Only Claude carries why a command of its terminal was refused: with the others the model saw a bare refusal.
        if let Some(why) = self.console.as_ref().and_then(|access| access.take_refusal()) {
            text.push_str(&format!(" [AETHER: your last terminal command did not run. refused: {why}]"));
        }
        super::steering::disarm(&mut text);
        super::project_rules::disarm(&mut text);
        if let Some(rules) = self.aether.project_rules(name, &folder, &text) { text.push_str(&format!("\n\n{rules}")); }
        if let Some(note) = worked.then(|| self.steps_note()).flatten() { text.push_str(&format!("\n\n{note}")); }
        // What the user typed meanwhile is the last thing the model reads.
        if let Some(note) = self.typed_meanwhile() { text.push_str(&format!("\n\n{note}")); }
        (text, failed)
    }
}

impl TurnTools {
    /// What this turn offers now. Asking changes nothing.
    fn listing(&self, read_only: bool) -> Vec<Value> {
        let window = self.window.as_ref().filter(|_| self.delegation_only.is_none());
        let desktop = if self.delegation_only.is_none() { self.aether.pilot_tools() } else { Vec::new() };
        let mut tools = Self::catalog(read_only, &self.extra_catalogs, window, desktop);
        let allow = self.aether.active_tool_filter(&self.gate, self.has_image_guide);
        tools.retain(|tool| tool["name"].as_str().is_some_and(&allow));
        if let Some(focus) = self.more.focus {
            let picker_active = self.aether.select_launch_model.load(Ordering::SeqCst);
            let (first, rest): (Vec<_>, Vec<_>) = tools.into_iter().partition(|t| focus.shows(t["name"].as_str().unwrap_or_default(), picker_active));
            tools = first;
            self.add_turned_on(&mut tools, read_only);
            if self.more.initial().is_none() {
                for tool in rest {
                    if !tools.iter().any(|t| t["name"] == tool["name"]) { tools.push(tool); }
                }
            }
            return tools;
        }
        self.add_turned_on(&mut tools, read_only);
        tools
    }

    /// What the user typed since the last result, unless the turn is ending or has its own closed list of tools. A prompt
    /// that goes on from here has it among the results, and in the message (`asked_since`).
    fn typed_meanwhile(&self) -> Option<String> {
        let asked = self.asked_flag.load(Ordering::Acquire) || !self.questions.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        let closing = self.progress.lock().unwrap_or_else(|e| e.into_inner()).closing.is_some();
        if asked || closing || self.cancel.load(Ordering::SeqCst) || self.delegation_only.is_some()
            || !matches!(self.gate, backlog::OwnedToolGate::Normal) { return None; }
        let note = super::steering::note(&self.aether.hear_typed()?);
        *self.heard_in.lock().unwrap_or_else(|e| e.into_inner()) = self.idle.message.current();
        self.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.amend();
        self.tool_log.lock().unwrap_or_else(|e| e.into_inner()).notes.push(format!("{note}\n"));
        Some(note)
    }

    /// Whether the message of the call that runs now was written before the words of the user that one of its results
    /// brought. Never for an engine that does not say where its messages end.
    fn written_before_their_words(&self) -> bool {
        let heard_in = *self.heard_in.lock().unwrap_or_else(|e| e.into_inner());
        heard_in.is_some() && heard_in == self.idle.message.current()
    }

    /// Whether the user's request expects multiple sibling actions or agents in this turn.
    fn expects_siblings(&self) -> bool {
        if super::batch::joint(&self.user) {
            return true;
        }
        let guards = self.guards.lock().unwrap_or_else(|e| e.into_inner());
        guards.plan.agents_left() > 1 || guards.plan.launches_left() > 1 || guards.plan.steps().len() > 1
    }

    /// Tells the provider to stop once the question has everything its message had to say: the calls written after the
    /// one that asked. The model never gets to read what the question returned.
    fn end_after(&self, asked: &Asked) {
        let single_launch = super::LAUNCH_TOOLS.contains(&asked.call.tool.as_str())
            && !self.expects_siblings()
            && !self.idle.message.has_pending_siblings();
        if single_launch || !self.idle.message.more_to_come(asked.at) {
            if !self.aether.stop.load(Ordering::SeqCst) && !self.idle.expired() {
                let _ = self.idle.mark_asked_stop();
            }
            self.cancel.store(true, Ordering::SeqCst);
        }
    }

    fn dispatch(&self, name: &str, args: Value, observation: &mut Option<u64>, skipped: &mut bool) -> (String, bool) {
        if matches!(self.gate, backlog::OwnedToolGate::LocalSources(_) | backlog::OwnedToolGate::Observations) && !self.gate.advertises(name) {
            let msg = if matches!(self.gate, backlog::OwnedToolGate::Observations) {
                "refused: Solo se permiten lecturas de observación en este turno."
            } else {
                "refused: Solo se permiten lecturas de las fuentes solicitadas."
            };
            return (msg.into(), true);
        }
        if !matches!(name, ASK_USER | PROPOSE_TASKS) && !self.questions.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return (questionnaire::WAITS.to_owned(), false);
        }
        match name {
            // Count a fabricated call against the normal budget without dispatching or storing its payload.
            research::INTENT => return (format!("refused: unknown tool {name}"), true),
            ASK_USER => return self.ask_user(&args),
            OFFER_OPTIONS => return self.offer_options(&args),
            SUGGEST_REPLIES => return self.suggest_replies(&args),
            WAIT_FOR => return self.wait_for(&args),
            BACKGROUND_STATUS => return Self::told(self.aether.background_status_overview(&args)),
            MORE_TOOLS => return self.more_tools(&args),
            PROPOSE_TASKS => {
                // A count of the steps listed before brings nothing of the web with it.
                if self.aether.web_tainted() && args.get("tasks").is_some() {
                    return ("refused: La consulta web cierra la propuesta de tareas en este turno.".into(), true);
                }
                return self.propose_tasks(&args);
            }
            _ => {}
        }
        // `dispatch_call` is the only gate (S8): read-only access, the delegation rule, mediation, the policy and the question.
        let call = Call { tool: name.to_owned(), args };
        if let Some(why) = self.gate.block_reason(&call) {
            return (format!("refused: {why}"), true);
        }
        self.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.reached(self.idle.message.current());
        let read_only = super::READ_ONLY_TOOLS.contains(&call.tool.as_str());
        let non_mutating = read_only || research::is_web_tool(&call.tool) || super::is_local_memory_write(&call.tool);
        if non_mutating {
            self.pre_tool_text.lock().unwrap_or_else(|e| e.into_inner()).clear();
        } else if self.delegation_only.is_none() {
            let preceding = self.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.preceding_reply().cloned();
            if let Some(step) = preceding {
                let draft = std::mem::take(&mut *self.pre_tool_text.lock().unwrap_or_else(|e| e.into_inner()));
                if backlog::is_substantive_pre_ask_answer(&draft) {
                    let answer = protocol::final_answer(&draft);
                    self.aether.state("hablando");
                    self.aether.publish_turn_say(answer.clone(), true, self.save_transcript);
                    self.draft.lock().unwrap_or_else(|e| e.into_inner()).published(&draft);
                    self.committed_answers.lock().unwrap_or_else(|e| e.into_inner()).push(answer);
                    let attended = self.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.mark_leading_replies_answered();
                    for label in attended {
                        self.aether.emit_console_block(|| super::ConsoleMessage::StepAttended(label));
                    }
                } else if !self.order_nudged.swap(true, Ordering::SeqCst) {
                    let tool = super::clean(name, 40);
                    let msg = format!(
                        "refused: El usuario pidió responder primero («{}») antes de proponer {tool}. Escribe primero tu respuesta completa para el usuario (usa herramientas de solo lectura si necesitas consultar datos) y luego vuelve a llamar a {tool}.",
                        step.label(),
                    );
                    return (msg, true);
                }
            } else {
                self.pre_tool_text.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
        }
        // What the envelope loop would skip is not dispatched (no audit row, no card). A skipped read is no effect, and a skip
        // can only follow a dispatched call, which already counted in `calls`: the fallback rule (never replay) is unchanged.
        let plain_candidate = !self.aether.web_tainted() && self.delegation_only.is_none()
            && self.guards.lock().unwrap_or_else(|e| e.into_inner()).reads.plain_candidate(&call);
        // Do not hold the guard lock across file validation; check against the records still held after it returns.
        let validation = plain_candidate.then(|| read_progress::ReadProgress::revalidate_plain(&call, &self.aether));
        // What the provider's terminal ran does not come through here.
        if let Some(access) = self.console.as_ref().filter(|access| access.take_ran()) {
            self.guards.lock().unwrap_or_else(|e| e.into_inner()).failed_git.acted(&access.folder().to_string_lossy());
        }
        if let Some(skip_text) = self.guards.lock().unwrap_or_else(|e| e.into_inner())
            .skip(&call, &self.aether, validation.as_ref().map(Option::as_ref), observation) {
            *skipped = true;
            return (skip_text, false);
        }
        if !non_mutating {
            let single_launch = super::LAUNCH_TOOLS.contains(&call.tool.as_str())
                && !self.expects_siblings()
                && !self.idle.message.has_pending_siblings();
            if !single_launch {
                // The user can only answer once the turn ends: ask when the message is whole.
                let stopped = || self.aether.stop.load(Ordering::SeqCst) || self.cancel.load(Ordering::SeqCst);
                self.idle.message.wait_end(stopped);
                if stopped() { return (STOPPED_RESULT.to_owned(), true); }
            }
        }
        if !read_only && self.written_before_their_words() {
            *skipped = true;
            return (WRITTEN_BEFORE_RESULT.to_owned(), false);
        }
        if !non_mutating {
            let at = Instant::now();
            if self.delegation_only.is_none() && matches!(self.gate, backlog::OwnedToolGate::Normal)
                && self.idle.message.more_to_come(at) && super::batch::automatic(name) && super::batch::joint(&self.user) {
                let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
                self.asked_flag.store(true, Ordering::Release);
                self.end_after(asked.get_or_insert(Asked {
                    deferred: true, question: String::new(), call, later: Vec::new(), declared: Vec::new(), at,
                }));
                return (ASKED_RESULT.to_owned(), false);
            }
        }
        // Rows the tool writes read `mcp`; the scope ends with this call, on this (bridge) thread only.
        // Do not hold `self.sources` across tool execution so parallel read-only calls never serialize on it.
        let _transport = crate::persistence::transport_scope("mcp");
        let mut call_sources = response::Sources::default();
        let mut stamp = None;
        let (outcome, published) = BeforeAsk::during(self.before_ask(), || {
            self.aether.dispatch_call_with_stamp(&call, &self.user, self.profile.as_deref(), self.delegation_only.as_deref(), self.budget, Some(&mut call_sources), self.original.as_deref(), Some(&mut stamp))
        });
        if let Some(answer) = published {
            self.committed_answers.lock().unwrap_or_else(|e| e.into_inner()).push(answer);
        }
        self.sources.lock().unwrap_or_else(|e| e.into_inner()).absorb(call_sources);
        if self.delegation_only.is_none() { self.aether.track_launch(&call, &outcome, super::unlaunched::Origin::Turn); }
        match outcome {
            ToolOutcome::Result(text) => {
                let (attended, left) = {
                    let mut guards = self.guards.lock().unwrap_or_else(|e| e.into_inner());
                    (guards.record(&call, &text, stamp), if guards.plan.agents_left() > 0 { guards.plan.labels() } else { Vec::new() })
                };
                if let Some(label) = attended { self.aether.emit_console_block(|| super::ConsoleMessage::StepAttended(label)); }
                // Some of several agents are at work: the user sees how many are left.
                if !left.is_empty() && self.delegation_only.is_none() { self.aether.publish_tasks(left); }
                let refused = text.starts_with("refused: ");
                // Only a real dispatch result counts. A skipped or out-of-order
                // call neither spends the correction nor clears an existing refusal.
                if name == "dispatch_mission" {
                    let mut wait = self.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner());
                    if refused && super::autonomy_tools::is_immutable_request_refusal(&text) {
                        wait.note_non_retryable();
                    } else {
                        if refused { self.dispatch_wait_active.store(true, Ordering::Release); }
                        wait.mission_result(refused, Instant::now());
                    }
                }
                if !non_mutating {
                    let tool = super::clean(&call.tool, 40);
                    let mut unrun = self.unrun.lock().unwrap_or_else(|e| e.into_inner());
                    unrun.retain(|(t, _)| *t != tool);
                    if let Some(why) = super::refusal::why(&text).map(|w| super::clean(w, 160)) {
                        if !why.starts_with("Bloqueado por seguridad") {
                            unrun.push((tool, why));
                        }
                    }
                }
                let mut log = self.tool_log.lock().unwrap_or_else(|e| e.into_inner());
                let tool = super::clean(&call.tool, 30);
                if !tool.starts_with("computer_") {
                    log.notes.push(format!("tool: {tool} -> {}\n", super::clean(&text, 400)));
                }
                if !non_mutating {
                    log.answer_reads = None;
                } else if let Some(reads) = log.answer_reads.as_mut().filter(|_| !refused) {
                    reads.push(context::tool_text(&format!("tool: {tool} -> {text}\n"), context::TOOL_RESULT_BYTES));
                }
                drop(log);
                (text, refused)
            }
            ToolOutcome::Ask(question) => {
                // `dispatch_call` already stored the `Pending` and showed the card. The turn is told to stop before the
                // model can read the result; the answer (a yes, or the phrase typed on the keyboard) is the user's.
                let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
                self.asked_flag.store(true, Ordering::Release);
                self.end_after(asked.get_or_insert(Asked { deferred: false, question, call, later: Vec::new(), declared: Vec::new(), at: Instant::now() }));
                (ASKED_RESULT.to_owned(), false)
            }
        }
    }
}

// This is guidance for a fresh, isolated attempt, not a translation of the rejected item.
// The actual capabilities and approvals are still decided by the new turn's bridge.
const CODEX_TOOL_RECOVERY: &str = "\n[AETHER] Continue the original request. The prior attempt was discarded before any AETHER tool call. Use only the tools on the `aether` MCP server listed for this turn. Do not use built-in commands, plans, file tools or other servers. If a step is unavailable, explain what is missing. Do not claim a step ran without its result.\n";
const AGY_TOOL_RECOVERY: &str = "\n[AETHER] Continue the original request. The prior attempt was discarded before any AETHER tool call. Use ONLY `call_mcp_tool` with `ServerName: \"aether\"` and an exact `ToolName` from the catalog listed for this turn. Do not call built-in tools, bare tool names without `call_mcp_tool`, or any other MCP server. If a step is unavailable, respond in plain text explaining what is missing without inventing results.\n";
/// What the provider's own terminal did is in none of AETHER's results.
const TERMINAL_WORKED: &str = "[AETHER] You also ran commands in your own terminal in this turn. They are done: never repeat one. If they already did a step that is listed as left, just say so in your answer.\n";
const MARKUP_RECOVERY: &str = "\n[AETHER] Continue the original request. The prior attempt was discarded before any AETHER tool call because raw tool-call markup was printed in assistant text. Never print raw tool-call markup or pseudo-XML/JSON tool invocations in assistant text: invoke tools through the active MCP transport or respond in plain text.\n";

enum NativeOutcome {
    Done(Result<String, AssistantError>),
    /// One fresh attempt before any bridge call or accepted output.
    Retry { sources: response::Sources, reason: RetryReason },
    Continue {
        tool_results: Vec<String>,
        remaining: Vec<backlog::PlanStep>,
        sources: response::Sources,
        committed: Vec<String>,
        sent_on: Option<usize>,
        carry_session: Option<(String, bool)>,
        why: Again,
    },
}

/// Why a turn that answered takes one more step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again {
    /// Part of the request is left.
    Steps,
    /// The user asked for a search, and it answered from memory.
    Search,
    /// Its answer, which the user already has, promises to come back, or seems to, and nothing will bring it back.
    Promise(super::promises::Promise),
    /// It ran out of steps while it still found something new.
    Stretch,
}

enum RetryReason {
    Reconnect,
    SmallerWindow(Vec<(String, String)>),
    WithoutImages,
    CodexToolRejected,
    AgyToolRejected,
    MarkupRejected,
}

impl Aether {
    /// One turn answered with native tool calls (`IDLE_TIMEOUT` without progress). A failure before any tool call returns
    /// `Err` with code `native_unavailable` and a clear actionable message (no silent fallback to the JSON envelope).
    pub(super) fn native_turn(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner) -> Result<String, AssistantError> {
        self.native_turn_within(input, runner, IDLE_TIMEOUT)
    }

    fn native_turn_within(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner, idle_timeout: Duration) -> Result<String, AssistantError> {
        match self.native_turn_with_origin(input, runner, idle_timeout, None, None, false, false, false) {
            NativeOutcome::Done(result) => result,
            NativeOutcome::Retry { .. } => unreachable!("native retry requires the chat history turn"),
            NativeOutcome::Continue { .. } => unreachable!("nudge disabled for direct native_turn_within"),
        }
    }

    fn native_turn_with_origin(
        &self,
        input: &NativeInput<'_>,
        runner: &dyn NativeRunner,
        idle_timeout: Duration,
        turn: Option<&NativeTurn<'_>>,
        mut binding: Option<&mut super::chat_session::ChatBinding>,
        allow_nudge: bool,
        allow_retry: bool,
        web_nudged: bool,
    ) -> NativeOutcome {
        let original = turn.and_then(|t| t.original);
        let unavailable = |why: String| AssistantError::new(NATIVE_UNAVAILABLE, why);
        let Some(engine) = self.engine() else { return NativeOutcome::Done(Err(unavailable("No pude iniciar el turno nativo por MCP: el motor no está listo. Reinicia el chat e inténtalo de nuevo.".into()))) };
        let needs_bridge = runner.needs_bridge();
        let persistent_bridge = needs_bridge && runner.uses_persistent_bridge();
        // Only a CLI starts the relay: the API engines speak to the host in-process and need no bridge pipe or secret file.
        let spawns_relay = needs_bridge
            && crate::assistant::registry::get(input.engine).is_some_and(|e| e.kind == crate::assistant::registry::Kind::Cli);
        let bridge_setup = if needs_bridge {
            let exe = match bridge_exe() {
                Ok(exe) => exe,
                Err(e) => return NativeOutcome::Done(Err(unavailable(format!("No pude iniciar el turno nativo por MCP: no encontré el ejecutable de AETHER ({e}). Reinstala o recompila aether-tui e inténtalo de nuevo.")))),
            };
            // Said before the CLI starts: it would only answer that the server «failed», a second later and without a reason.
            if spawns_relay && !exe.is_file() {
                return NativeOutcome::Done(Err(unavailable(format!("No pude iniciar el turno nativo de {}: {}. Recompila aether-tui y reinicia AETHER; mientras tanto puedes usar un motor por API con /provider.", engine_label(input.engine), missing_exe(&exe)))));
            }
            if persistent_bridge {
                Some((exe, None))
            } else {
                let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
                let secret = match mcp_bridge::SecretFile::create(&token) {
                    Ok(secret) => secret,
                    Err(_) => return NativeOutcome::Done(Err(unavailable("No pude preparar el secreto privado del puente MCP; no se inició el proveedor.".into()))),
                };
                Some((exe, Some((label, token, secret))))
            }
        } else {
            None
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let initial_plan = if !input.remaining_steps.is_empty() {
            backlog::PlanTracker::from_steps(input.remaining_steps.clone())
        } else if input.continuing || questionnaire::is_brief(input.user) {
            // After a form, what the request still had came in `remaining_steps`: none means that nothing is left.
            backlog::PlanTracker::default()
        } else {
            backlog::PlanTracker::from_request(input.user)
        };
        let max_turns = if input.max_turns == 0 { NATIVE_MAX_TURNS } else { input.max_turns };
        let budget = calls_budget(input.engine);
        let tool_steps = budget.unwrap_or(usize::MAX).min(NATIVE_MAX_TOOL_CALLS);
        let call_limit = budget.map(|_| tool_steps.min((max_turns as usize).saturating_mul(crate::assistant_codex_native::CALLS_PER_TURN as usize)));
        let host = Arc::new(TurnTools {
            draft: input.draft.clone(),
            stream_visible: input.save_transcript && input.mending.is_none(),
            promote_before_ask: input.save_transcript && input.mending.is_none() && crate::assistant::api::Engine::from_id(input.engine).is_none(),
            idle: idle_timeout.into(),
            window: if matches!(input.gate, backlog::OwnedToolGate::MessageThenSearch(_) | backlog::OwnedToolGate::LocalSources(_) | backlog::OwnedToolGate::Observations) { None }
                else { self.computer_access(input.engine, input.model.unwrap_or_default()) },
            ticket: binding.as_ref().map(|chat| chat.lease.ticket.clone()),
            aether: engine,
            unasked: self.waits.unasked(),
            user: questionnaire::chosen(input.user),
            original: original.map(str::to_owned),
            profile: input.profile.map(str::to_owned),
            delegation_only: input.delegation_only.map(Path::to_path_buf),
            save_transcript: input.save_transcript,
            budget: context::TOOL_RESULT_BYTES.saturating_sub(128),
            extra_catalogs: input.extra_catalogs.to_owned(),
            has_image_guide: input.has_image_guide,
            sources: Mutex::new(std::mem::take(&mut *input.sources.lock().unwrap_or_else(|e| e.into_inner()))),
            options: Mutex::new(Vec::new()),
            questions: Mutex::new(Vec::new()),
            suggestions: Mutex::new(Vec::new()),
            listed_read_only: AtomicBool::new(input.gate.requires_read_only() || self.read_only_host()),
            cancel: cancel.clone(),
            dispatch_wait: Mutex::default(),
            dispatch_wait_active: AtomicBool::new(false),
            asked: Mutex::new(None),
            asked_flag: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            budget_calls: AtomicUsize::new(0),
            overhead_calls: AtomicUsize::new(0),
            action_failure_overhead: Mutex::new(std::collections::HashMap::new()),
            listed: Arc::new(AtomicBool::new(false)),
            guards: Mutex::new(Guardrails { plan: initial_plan, ..Default::default() }),
            progress: Mutex::new(turn_progress::Progress::default()),
            heard_in: Mutex::default(),
            tool_steps,
            call_limit,
            pre_tool_text: Mutex::new(String::new()),
            committed_answers: Mutex::new(Vec::new()),
            order_nudged: AtomicBool::new(false),
            gate: input.gate.clone(),
            unrun: input.unrun.clone(),
            more: input.more.clone(),
            console: binding.as_ref().and_then(|chat| chat.session.console.clone()),
            tool_log: Mutex::new(ToolLog {
                notes: Vec::new(),
                answer_reads: ((input.engine == "openai" || (matches!(input.engine, "opencode" | "agy") && (!input.continuing || web_nudged)))
                    && input.delegation_only.is_none() && input.images.is_empty()).then(Vec::new),
            }),
        });
        let reach = Arc::new(mcp_bridge::Reach::default());
        struct ActiveBridge {
            label: String,
            _secret: mcp_bridge::SecretFile,
            stop: Arc<AtomicBool>,
            thread: std::thread::JoinHandle<()>,
        }
        let (mcp_config, bridge_exe_path, active_bridge) = match bridge_setup {
            Some((exe, Some((label, token, secret)))) => {
                let bridge_stop = Arc::new(AtomicBool::new(false));
                let bridge = match mcp_bridge::serve_watched(&label, &token, host.clone(), bridge_stop.clone(), reach.clone()) {
                    Ok(bridge) => bridge,
                    Err(e) => {
                        *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut *host.sources.lock().unwrap_or_else(|e| e.into_inner()));
                        return NativeOutcome::Done(Err(unavailable(format!("No pude abrir el puente MCP para el turno nativo: {e}. Comprueba permisos locales o reinicia AETHER e inténtalo de nuevo."))));
                    }
                };
                // One row per bridge session (S4). A failed write does not end the turn, but it is shown: the log is incomplete.
                if let Some(memory) = self.assistant.memory() {
                    if memory.audit_bridge_session(input.engine, input.model.unwrap_or(""), &token, crate::collector::now_ms()).is_err() {
                        self.emit(AetherEvent::Tool { tool: "mcp_bridge".into(), ok: false, summary: "no pude dejar constancia de la sesión del puente en el registro".into() });
                    }
                }
                let cfg = mcp_bridge::mcp_config(&exe, &label, secret.path());
                (cfg, Some(exe), Some(ActiveBridge { label, _secret: secret, stop: bridge_stop, thread: bridge }))
            }
            Some((exe, None)) => {
                // Pooled CLI runners manage their own `PersistentBridge` across turns: record the audit row
                // without creating a throwaway SecretFile, named pipe listener, or bridge thread.
                if let Some(memory) = self.assistant.memory() {
                    let token = mcp_bridge::new_token();
                    if memory.audit_bridge_session(input.engine, input.model.unwrap_or(""), &token, crate::collector::now_ms()).is_err() {
                        self.emit(AetherEvent::Tool { tool: "mcp_bridge".into(), ok: false, summary: "no pude dejar constancia de la sesión del puente en el registro".into() });
                    }
                }
                let cfg = mcp_bridge::mcp_config(&exe, "persistent", Path::new("persistent"));
                (cfg, Some(exe), None)
            }
            None => (Value::Null, None, None),
        };
        let model_step = |n: u32| EngineStep::Model(n as usize, max_turns as usize);
        let report = |n| {
            // Step one is already visible while the provider starts up.
            if n > 1 { self.emit_console_block(|| ConsoleMessage::EngineStep(model_step(n))); }
        };
        let request = NativeRequest {
            system: input.system,
            prompt: input.prompt,
            mcp_config,
            max_turns,
            on_step: &report,
            idle: host.idle.clone(),
            model: input.model,
            effort: input.effort,
            images: input.images,
        };
        let (done, timed_out) = (DoneSignal::new(), AtomicBool::new(false));
        let previous = input.draft.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Once a call asked, what the model says is discarded: the turn ends on the question.
        let streamed = |text: &str| {
            if text.is_empty() || host.asked_flag.load(Ordering::Acquire) { return; }
            if host.dispatch_wait_active.load(Ordering::Acquire)
                && !host.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner()).allow_text(text, Instant::now())
            {
                host.idle.mark_hard_stop();
                cancel.store(true, Ordering::SeqCst);
                return;
            }
            host.idle.pulse();
            let first_words = {
                let mut draft = host.pre_tool_text.lock().unwrap_or_else(|e| e.into_inner());
                let first = draft.trim_start().is_empty() && !text.trim().is_empty();
                draft.push_str(text);
                first
            };
            // Drop `input.draft` lock before emitting UI/console events so listeners cannot contend on `Draft`.
            let mut emit_delta = false;
            input.draft.lock().unwrap_or_else(|e| e.into_inner()).stream(text, || {
                emit_delta = true;
            });
            if emit_delta {
                if first_words { self.latency.first_text(); }
                if host.stream_visible {
                    self.emit(AetherEvent::SayDelta { text: text.to_owned() });
                } else if input.save_transcript && first_words && input.mending.is_none() {
                    self.emit_console_block(|| ConsoleMessage::Writing);
                }
            }
        };
        runner.watch_listing(&host.listed);
        runner.attach_host(host.clone());
        let (started, calls_before) = (Instant::now(), self.latency.calls());
        let console = binding.as_ref().and_then(|chat| chat.session.console.clone());
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut guard = done.done.lock().unwrap_or_else(|e| e.into_inner());
                let mut told = None;
                while !*guard {
                    if let Some(access) = &console {
                        if !access.active() {
                            host.idle.mark_hard_stop();
                            cancel.store(true, Ordering::SeqCst);
                        }
                        // While the user decides, or while a command that was approved works, the silence is not the model's.
                        if access.waiting() || access.running(super::native_console::COMMAND_LIMIT) { host.idle.renew(); }
                    }
                    if let Some(at) = host.idle.heard() { self.tell_sign(at, &mut told); }
                    if self.stop.load(Ordering::SeqCst)
                        || (host.dispatch_wait_active.load(Ordering::Acquire)
                            && host.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner()).should_stop(Instant::now()))
                    {
                        host.idle.mark_hard_stop();
                        cancel.store(true, Ordering::SeqCst);
                    } else if host.idle.expired() {
                        host.idle.mark_hard_stop();
                        timed_out.store(true, Ordering::SeqCst);
                        cancel.store(true, Ordering::SeqCst);
                    } else if host.asked_flag.load(Ordering::Acquire) {
                        if let Some(asked) = host.asked.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            // A call of that message that never arrives does not keep the question waiting.
                            host.end_after(asked);
                        }
                    }
                    let (g, _) = done.cv.wait_timeout(guard, WATCH_EVERY).unwrap_or_else(|e| e.into_inner());
                    guard = g;
                }
            });
            let _done = NotifyOnDrop(&done);
            if self.stop.load(Ordering::SeqCst) {
                return Err(AssistantError::new("cancelled", "Cancelado"));
            }
            self.emit_console_block(|| ConsoleMessage::EngineStep(call_limit.map_or_else(|| model_step(1), |limit| EngineStep::Calls(0, limit))));
            match binding.as_deref_mut() {
                Some(chat) => {
                    chat.dispatch();
                    runner.run_chat(&request, &cancel, &streamed, &chat.session)
                }
                None if !input.history.is_empty() => runner.run_with_history(&request, &cancel, &streamed, input.history),
                None => runner.run_native(&request, &cancel, &streamed),
            }
        });
        host.idle.end();
        let binding = binding.as_deref();
        // Whatever happened, the label is released before the turn answers.
        let current_lease = binding.is_none_or(|chat| chat.lease.ticket.active());
        if let Some(chat) = binding {
            if !current_lease { chat.session.invalidate(); }
            chat.lease.ticket.revoke();
        }
        if let Some(active) = active_bridge {
            active.stop.store(true, Ordering::SeqCst);
            mcp_bridge::wake(&active.label);
            let _ = active.thread.join();
        }
        // Observed session id eligible for warm same-turn continuations (plain or console-resumable).
        let carry_session = if current_lease {
            binding
                .filter(|chat| console.is_none() || chat.session.console_resumable)
                .and_then(|chat| chat.session.observed().map(|id| (id, chat.session.console_resumable)))
        } else {
            None
        };
        // Provider calls do not pass through the MCP counter. Once one was
        // attempted, a transport error must never silently replay the turn.
        let native_used = console.as_ref().is_some_and(|access| access.used());
        if let Some(timing) = binding.and_then(|chat| chat.session.timing.lock().unwrap().take()) {
            self.latency.native(timing);
        }
        self.latency.native_run(engine_label(input.engine), input.model.unwrap_or_default(), calls_before, &result, timed_out.load(Ordering::SeqCst));

        let sources = std::mem::take(&mut *host.sources.lock().unwrap_or_else(|e| e.into_inner()));
        let options = std::mem::take(&mut *host.options.lock().unwrap_or_else(|e| e.into_inner()));
        let suggestions = std::mem::take(&mut *host.suggestions.lock().unwrap_or_else(|e| e.into_inner()));
        let questions = std::mem::take(&mut *host.questions.lock().unwrap_or_else(|e| e.into_inner()));
        let committed = std::mem::take(&mut *host.committed_answers.lock().unwrap_or_else(|e| e.into_inner()));
        let missing_agent = match &input.gate {
            backlog::OwnedToolGate::PairRecover(agent) => Some(agent),
            _ => None,
        };
        // The bridge has drained. As in the envelope loop, only the last redacted
        // refusal of a launch that never got through belongs in the transcript.
        let mut launches: Vec<_> = host.unrun.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter(|(tool, _)| super::LAUNCH_TOOLS.contains(&tool.as_str())).cloned().collect();
        // Nor is one lost because another of its batch, or a security block, took its place there.
        if input.delegation_only.is_none() { self.add_unlaunched(&mut launches); }
        let finish = |text: &str| if input.delegation_only.is_some() { String::new() } else {
            self.publish_tasks(Vec::new());
            let text = super::unrun_note(text.to_owned(), &launches);
            if let Some(agent) = missing_agent.filter(|_| !self.stop.load(Ordering::SeqCst)) {
                self.finish_turn(&format!("{text}\n\n{}", agent.note()), input.save_transcript)
            } else {
                self.finish_turn(&text, input.save_transcript)
            }
        };
        let stopped_by_user = self.stop.load(Ordering::SeqCst);
        // The turn ends on the question exactly like the envelope loop's `Ask` arm. It wins over the runner's result (an
        // `Err("cancelled")` is our own stop), the idle timeout and what the model said after. A stop of the user comes first:
        // `stop_all` already dropped the question, so nothing is left to wait for.
        let asked = host.asked.lock().unwrap_or_else(|e| e.into_inner()).take();
        if asked.is_some() && stopped_by_user {
            // The question landed after `cancel_turn` had already emptied the slot: drop it the way that stop does. One
            // of a command typed since then is not the turn's.
            self.drop_own_question();
            self.close_backlog();
        }
        let asked = asked.filter(|_| !stopped_by_user);
        if let Some(mut asked) = asked {
            self.clear_offered_options();
            self.record_unanswered(input, started.elapsed());
            if input.delegation_only.is_some() { return NativeOutcome::Done(Ok(asked.question)); }
            let can_persist_ask_cursor = !timed_out.load(Ordering::SeqCst)
                && (result.is_ok() || (host.idle.is_asked_stop() && host.idle.is_asked_drained()));
            // If an early-opened picker/confirmation was already dismissed (e.g. Esc during CLI teardown),
            // do not re-publish the stale question or install a stale backlog after cancellation.
            if !asked.deferred && self.pending.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                self.publish_tasks(Vec::new());
                if input.save_transcript && current_lease && can_persist_ask_cursor {
                    if let Some(chat) = binding {
                        if !(input.continuing && chat.session.console.is_none() && chat.session.console_resumable) {
                            chat.completed();
                        }
                    }
                }
                return NativeOutcome::Done(Ok(committed.join("\n\n")));
            }
            let mut committed = committed;
            if asked.deferred {
                if !asked.later.is_empty() {
                    let mut group = vec![asked.call.clone()];
                    group.append(&mut asked.later);
                    let Some(batch) = super::batch::siblings(&group) else {
                        // Never fall back to an immediate first action and lose the rest.
                        let names = group.iter().map(|c| super::clean(&c.tool, 40)).collect::<Vec<_>>().join(", ");
                        return NativeOutcome::Done(Ok(finish(&format!("Estas acciones necesitan decisiones separadas. No ejecuté: {names}."))));
                    };
                    asked.call = batch;
                }
                let _transport = crate::persistence::transport_scope("mcp");
                let (outcome, published) = BeforeAsk::during(host.before_ask(), || {
                    self.dispatch_call_with_origin(&asked.call, input.user, input.profile, None, host.budget, None, original)
                });
                committed.extend(published);
                self.track_launch(&asked.call, &outcome, super::unlaunched::Origin::Turn);
                match outcome {
                    ToolOutcome::Ask(question) => asked.question = question,
                    ToolOutcome::Result(text) => return NativeOutcome::Done(Ok(finish(&text))),
                }
            }
            // What the model called after the question, and what the turn left, wait behind it instead of being dropped.
            if let Some(left) = self.unlaunched_before(&asked.call) {
                self.speak_turn(&left, true, input.save_transcript);
                committed.push(left);
            }
            let (plan, made) = {
                let mut guards = host.guards.lock().unwrap_or_else(|e| e.into_inner());
                (std::mem::take(&mut guards.plan), std::mem::take(&mut guards.made))
            };
            let later = plan.without_repeats(&asked.call, &asked.later);
            let declared = backlog::not_called(asked.declared, made.iter().chain([&asked.call]).chain(&later));
            let remaining = plan.clone().after_ask_declared(&asked.call, &later, &declared);
            // The plan on screen keeps the step it asks about: a plan advances, it does not shrink.
            if let Some(label) = plan.asked_step(&asked.call, &remaining) { self.emit_console_block(|| super::ConsoleMessage::StepAttended(label)); }
            let unrun = std::mem::take(&mut *host.unrun.lock().unwrap_or_else(|e| e.into_inner()));
            let is_pair_gate = matches!(input.gate, backlog::OwnedToolGate::PairRecover(_) | backlog::OwnedToolGate::PairNoMoreLaunches);
            self.keep_backlog(if let backlog::OwnedToolGate::MessageThenSearch(query) = &input.gate {
                backlog::Backlog::after_message(&asked.call, query)
            } else if missing_agent.is_some() {
                None
            } else {
                backlog::Backlog::behind(input.user, input.profile, &asked.call, &later, &unrun, &remaining, true).map(|b| {
                    let b = b.with_original(original).from_native_turn();
                    if is_pair_gate { b.without_more_launches() } else { b }
                })
            });
            let shown = self.finish_turn(&asked.question, input.save_transcript);
            // Persist the observed provider session cursor on Ask only when the CLI runner confirmed
            // a clean turn-boundary drain (or completed Ok), never after a timeout or mid-tool crash.
            if input.save_transcript && current_lease && can_persist_ask_cursor {
                if let Some(chat) = binding {
                    if !(input.continuing && chat.session.console.is_none() && chat.session.console_resumable) {
                        chat.completed();
                    }
                }
            }
            let combined = if committed.is_empty() { shown } else { format!("{}\n\n{shown}", committed.join("\n\n")) };
            return NativeOutcome::Done(Ok(combined));
        }
        let ran_out = timed_out.load(Ordering::SeqCst) || matches!(&result, Err(e) if e.code == "timeout");
        // A provider rejection invalidates this attempt's prose even when
        // a loop checkpoint or Esc also fired. Keep prior progress and reads.
        if matches!(&result, Err(e) if matches!(e.code, "tool_use" | super::NATIVE_MARKUP)) {
            *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = previous;
        }
        let close = |reason| {
            if input.delegation_only.is_some() { return String::new(); }
            let mut pending = host.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.labels();
            pending.extend(launches.iter().map(|(tool, why)| format!("No se ejecutó: {tool} — {why}")));
            let draft = input.draft.lock().unwrap_or_else(|e| e.into_inner());
            let text = self.interrupt_turn(reason, &draft, &pending, &sources, false, false, input.save_transcript);
            if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) }
        };
        // The questions are what this turn had to say. Only the words that lead to them were left, so a model that writes none,
        // or a provider that fails there, does not cost the user the form.
        if !questions.is_empty() && !stopped_by_user && result.is_err() {
            if let Err(e) = &result {
                if !matches!(e.code, "invalid_response" | "cancelled") { self.record_engine_failure(input.engine, input.model.unwrap_or(""), e); }
            }
            self.record_unanswered(input, started.elapsed());
            let mut said = input.draft.lock().unwrap_or_else(|e| e.into_inner()).words();
            if said.trim().is_empty() { said = questionnaire::LEAD.to_owned(); }
            let left = std::mem::take(&mut host.guards.lock().unwrap_or_else(|e| e.into_inner()).plan);
            self.keep_for_the_answer(left.into_steps(), &said);
            let said = super::unrun_note(said, &launches);
            self.publish_tasks(Vec::new());
            self.clear_offered_options();
            self.state("hablando");
            self.publish_turn_say_as(said.clone(), Some(&questionnaire::written(&said, &questions)), true, input.save_transcript);
            self.open_form(questions, original.unwrap_or(input.user));
            return NativeOutcome::Done(Ok(if committed.is_empty() { said } else { format!("{}\n\n{said}", committed.join("\n\n")) }));
        }
        let dispatch_stop = host.dispatch_wait.lock().unwrap_or_else(|e| e.into_inner()).closed;
        if let Some(reason) = dispatch_stop.filter(|_| !stopped_by_user) {
            return NativeOutcome::Done(Ok(close(reason)));
        }
        let has_draft = !input.draft.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        // A turn that asks ends there by itself, whatever room it had left.
        let closing = host.progress.lock().unwrap_or_else(|e| e.into_inner()).closing.filter(|_| questions.is_empty());
        // Check only after the bridge has drained and any pending question has won. The failed
        // session may already contain the input, so the next attempt must rebuild from local history.
        let claude_disconnect = input.engine == "claude"
            && matches!(&result, Err(e) if e.code == "network" || e.detail.as_deref() == Some(crate::assistant_claude_native::DISCONNECTED));
        let opencode_disconnect = input.engine == "opencode"
            && matches!(&result, Err(e) if e.detail.as_deref() == Some(crate::assistant_opencode_native::DISCONNECTED));
        let agy_disconnect = input.engine == "agy"
            && matches!(&result, Err(e) if e.detail.as_deref() == Some(crate::assistant_agy_native::DISCONNECTED));
        let reconnect = claude_disconnect || opencode_disconnect || agy_disconnect;
        let overflow = matches!(&result, Err(e) if e.code == "context_overflow" && e.detail.is_none());
        // A model nobody vouches for (`vision`) whose provider may have refused the images: the same turn once more, in words.
        let refused = !input.images.is_empty()
            && matches!(&result, Err(e) if crate::assistant::vision::may_be_about_images(input.engine, input.model.unwrap_or_default(), e));
        let codex_rejected = current_lease && input.engine == "openai" && matches!(&result, Err(e) if e.code == "tool_use");
        let agy_rejected = current_lease && input.engine == "agy" && matches!(&result, Err(e) if e.code == "tool_use");
        let markup_rejected = current_lease && matches!(input.engine, "agy" | "opencode")
            && matches!(&result, Err(e) if e.code == super::NATIVE_MARKUP);
        let tool_rejected = codex_rejected || agy_rejected || markup_rejected;
        let retryable = reconnect || overflow || refused || tool_rejected;
        let partial = retryable && !host.pre_tool_text.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        if retryable && allow_retry && !native_used && !stopped_by_user && !ran_out && closing.is_none()
            && !cancel.load(Ordering::SeqCst) && host.calls.load(Ordering::SeqCst) == 0 && committed.is_empty()
            && (!partial || tool_rejected) && !host.idle.expired()
        {
            let reason = if tool_rejected {
                // The rejected draft was rolled back above. Replace any live preview too: it must
                // not prefix the new attempt's deltas, enter the transcript or become a tool input.
                if partial && input.save_transcript {
                    let notice = if codex_rejected {
                        "Descarté el borrador de Codex. Reintento con las herramientas de Aether."
                    } else if agy_rejected {
                        "Descarté el borrador de Antigravity. Reintento con las herramientas de Aether."
                    } else {
                        "Descarté el borrador con marcado interno de herramientas. Reintento con las herramientas de Aether."
                    };
                    self.emit(AetherEvent::Say {
                        text: notice.into(),
                        is_final: false,
                    });
                }
                Some(if codex_rejected {
                    RetryReason::CodexToolRejected
                } else if agy_rejected {
                    RetryReason::AgyToolRejected
                } else {
                    RetryReason::MarkupRejected
                })
            } else if refused {
                Some(RetryReason::WithoutImages)
            } else if reconnect {
                Some(RetryReason::Reconnect)
            } else {
                turn.filter(|t| t.results.is_empty()
                    && (!t.history.is_empty() || binding.is_some_and(|chat| chat.session.resume.is_some())))
                    .and_then(|t| context::recovery_history(t.history)).map(RetryReason::SmallerWindow)
            };
            if let Some(reason) = reason {
                if let Some(chat) = binding { chat.session.invalidate(); }
                return NativeOutcome::Retry { sources, reason };
            }
        }
        let api_disconnect = crate::assistant::registry::get(input.engine)
            .is_some_and(|row| row.kind == crate::assistant::registry::Kind::Api)
            && matches!(&result, Err(e) if e.code == "network" || e.detail.as_deref() == Some("interrupted_stream"));
        // A delegation-only attempt is not the reply. A successful retry or synthesis is not a stop.
        let report_stop = |cause| {
            if input.delegation_only.is_none() { self.report_turn_stop(cause); }
        };
        // The envelope counts the step that asked, timed out or failed; so does a native turn that called something and did not answer.
        if host.calls.load(Ordering::SeqCst) > 0 && !stopped_by_user && matches!(&result, Err(e) if ran_out || e.code != "cancelled") { self.record_unanswered(input, started.elapsed()); }
        // The user has their answer. The failure of a step added to it says nothing of its own: its caller sees what is left.
        if input.mending.is_some() && !stopped_by_user {
            if let Err(e) = result { return NativeOutcome::Done(Err(e)); }
        }
        // After bridge shutdown, confirmations and cancellation take priority.
        // Never replay the native turn after a tool; only synthesize from its reads.
        let synthesis = match &result {
            Err(e) if input.engine == "openai" && e.code == "tool_use" => Some("openai"),
            Err(e) if opencode_disconnect || (input.engine == "opencode" && e.code == super::NATIVE_MARKUP) => Some("opencode"),
            Err(e) if agy_disconnect || (input.engine == "agy" && matches!(e.code, "tool_use" | super::NATIVE_MARKUP)) => Some("agy"),
            _ => None,
        };
        let recover_web = |committed: &[String]| {
            if input.delegation_only.is_some() { return String::new(); }
            let text = self.finalize_web_reply("");
            self.clear_offered_options();
            self.publish_tasks(Vec::new());
            let text = self.publish_web_answer(text, input.save_transcript);
            if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) }
        };
        if let Some(engine) = synthesis.filter(|_| !native_used && closing.is_none() && !stopped_by_user && !ran_out && (!sources.is_empty() || self.has_web_evidence())) {
            let reads = host.tool_log.lock().unwrap_or_else(|e| e.into_inner()).answer_reads.take();
            if let Some((turn, reads)) = turn.zip(reads) {
                let answer = self.read_answer(engine, turn, reads, host.idle.remaining());
                if self.stop.load(Ordering::SeqCst) {
                    return NativeOutcome::Done(Ok(close(Brake::Stop)));
                }
                if answer.is_none() && self.has_web_evidence() {
                    if let Err(e) = &result { self.record_engine_failure(input.engine, input.model.unwrap_or(""), e); }
                    return NativeOutcome::Done(Ok(recover_web(&committed)));
                }
                if answer.is_none() && (opencode_disconnect || agy_disconnect) {
                    if let Err(e) = &result { self.record_engine_failure(input.engine, input.model.unwrap_or(""), e); }
                    return NativeOutcome::Done(Ok(close(Brake::Disconnect)));
                }
                let (said, omitted, shortened) = answer.unwrap_or_else(|| {
                    if let Err(e) = &result { report_stop(TurnStopReason::from_error(e)); }
                    ("No pude completar una respuesta verificable con estas fuentes.".to_owned(), false, false)
                });
                let text = self.finalize_web_reply(&protocol::final_answer(&sources.finish(&said, omitted, shortened)));
                self.clear_offered_options();
                self.publish_tasks(Vec::new());
                self.state("hablando");
                self.publish_turn_say(text.clone(), true, input.save_transcript);
                return NativeOutcome::Done(Ok(text));
            }
        }
        let worked = console.as_ref().is_some_and(|access| access.worked());
        let out_of_steps = match &result {
            Ok(_) => closing == Some(Brake::Checkpoint),
            Err(e) => (e.code == "max_turns" && closing.is_none_or(|brake| brake == Brake::Checkpoint))
                || (e.code == "cancelled" && closing == Some(Brake::Checkpoint)),
        };
        let pure_explanation = turn.is_some_and(|t| t.deep)
            && !worked
            && host.guards.lock().unwrap_or_else(|e| e.into_inner()).made.is_empty()
            && launches.is_empty();
        let goes_on = out_of_steps && turn.is_some() && self.direct_chat() && input.stretch < MAX_STRETCHES
            && !pure_explanation
            && !stopped_by_user && !ran_out && questions.is_empty() && options.is_empty() && !self.has_web_evidence()
            && input.mending.is_none() && input.delegation_only.is_none() && matches!(input.gate, backlog::OwnedToolGate::Normal | backlog::OwnedToolGate::ReadOnly)
            && (worked || host.progress.lock().unwrap_or_else(|e| e.into_inner()).fresh());
        if goes_on && result.is_err() {
            let remaining = std::mem::take(&mut host.guards.lock().unwrap_or_else(|e| e.into_inner()).plan);
            return NativeOutcome::Continue {
                tool_results: self.next_stretch(input, &host, &remaining, "", worked, false),
                remaining: remaining.into_steps(),
                sources,
                committed,
                sent_on: input.sent_on,
                // The provider ended that conversation halfway through a call.
                carry_session: None,
                why: Again::Stretch,
            };
        }
        if let Some(reason) = closing.filter(|_| result.is_err() && !stopped_by_user) {
            if self.has_web_evidence() {
                if let Err(e) = &result { self.record_engine_failure(input.engine, input.model.unwrap_or(""), e); }
                return NativeOutcome::Done(Ok(recover_web(&committed)));
            }
            return NativeOutcome::Done(Ok(close(reason)));
        }
        match result {
            // A terminal, authenticated response already won the race with
            // Esc. Save it, but do not nudge, retry or offer another action.
            _ if stopped_by_user && !matches!(&result, Ok(a) if !a.text.trim().is_empty() && host.listed.load(Ordering::SeqCst)) =>
                NativeOutcome::Done(Ok(close(Brake::Stop))),
            // The model answered but its host never listed the tools (CLI without MCP, failed bridge startup, or invalid token):
            // fail clearly instead of silently falling back to the JSON envelope.
            Ok(_) if !native_used && !ran_out && !host.listed.load(Ordering::SeqCst) && host.calls.load(Ordering::SeqCst) == 0 => {
                report_stop(TurnStopReason::BridgeUnavailable);
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
                NativeOutcome::Done(Err(unavailable(format!("El turno nativo de {} terminó sin conectar con el puente MCP de AETHER (no recibió las herramientas{}). Comprueba que la CLI soporte MCP y pueda lanzar aether-tui, o cambia de motor con /provider.", engine_label(input.engine),
                    if spawns_relay && !persistent_bridge { bridge_exe_path.as_deref().map_or_else(String::new, |exe| format!("; {}", bridge_cause(exe, &reach))) } else { String::new() }))))
            }
            Ok(answer) => {
                self.record_native_run(input, &answer, started.elapsed());
                if input.delegation_only.is_some() { return NativeOutcome::Done(Ok(String::new())); }
                // One-shot continuation when tools ran without confirmation (e.g. hide_agent / auto_create / reads)
                // and unattended steps remain from the user's request or propose_tasks.
                let mut remaining = std::mem::take(&mut host.guards.lock().unwrap_or_else(|e| e.into_inner()).plan);
                remaining.close(input.sent_on.is_some(), &answer.text);
                if backlog::is_substantive_pre_ask_answer(&answer.text) && host.listed_steps().ends_with_the_answer(host.request()) { remaining.finish_listed(); }
                if goes_on {
                    return NativeOutcome::Continue {
                        tool_results: self.next_stretch(input, &host, &remaining, &answer.text, worked, carry_session.is_some()),
                        remaining: remaining.into_steps(),
                        sources,
                        committed,
                        sent_on: input.sent_on,
                        carry_session,
                        why: Again::Stretch,
                    };
                }
                // The user already asked for every agent, so leaving some is no answer and neither is asking whether to go on.
                // Only while each time does more of them than the one before.
                let agents_left = remaining.agents_left();
                let owed = turn.is_some() && agents_left > 0 && input.sent_on != Some(agents_left) && questions.is_empty();
                let chained = allow_nudge && !pure_explanation && questions.is_empty() && !input.continuing && (worked || host.calls.load(Ordering::SeqCst) > 0) && options.is_empty()
                    && !answer.text.contains('?') && !remaining.is_empty()
                    && (remaining.has_unattended_action_or_read() || !backlog::is_substantive_pre_ask_answer(&answer.text));
                if (owed || chained) && closing.is_none() && !ran_out && !stopped_by_user && !self.read_only_host() {
                    let mut tool_results = std::mem::take(&mut host.tool_log.lock().unwrap_or_else(|e| e.into_inner()).notes);
                    if owed {
                        // A halfway stop while agents are still owed is discarded, never flushed ahead of the next Ask card.
                        *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = Draft::default();
                    }
                    if !answer.text.trim().is_empty() {
                        if !owed {
                            let mut draft = input.draft.lock().unwrap_or_else(|e| e.into_inner());
                            if draft.is_empty() { draft.push(&answer.text); }
                            draft.push("\n\n");
                        }
                        tool_results.push(format!("[AETHER] Partial note before remaining steps: {}\n", super::clean(&answer.text, 300)));
                    }
                    if worked { tool_results.push(TERMINAL_WORKED.to_owned()); }
                    self.publish_tasks(remaining.labels());
                    return NativeOutcome::Continue {
                        tool_results,
                        remaining: remaining.into_steps(),
                        sources,
                        committed,
                        sent_on: if owed { Some(agents_left) } else { input.sent_on },
                        carry_session,
                        why: Again::Steps,
                    };
                }
                let web_user = questionnaire::asked_for(turn.and_then(|t| t.original).unwrap_or(input.user));
                let no_other_tools = !native_used && host.calls.load(Ordering::SeqCst) == 0
                    || (sources.is_empty() && committed.is_empty() && launches.is_empty()
                        && host.guards.lock().unwrap_or_else(|e| e.into_inner()).made.is_empty());
                if allow_nudge
                    && questions.is_empty()
                    && !input.continuing
                    && !web_nudged
                    && no_other_tools
                    && matches!(input.gate, backlog::OwnedToolGate::Normal)
                    && closing.is_none()
                    && !ran_out
                    && !stopped_by_user
                    && !self.read_only_host()
                    && self.can_nudge_web_search()
                    && super::research::requires_explicit_web_call(web_user)
                {
                    *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = Draft::default();
                    return NativeOutcome::Continue {
                        tool_results: Vec::new(),
                        remaining: Vec::new(),
                        sources,
                        committed,
                        sent_on: input.sent_on,
                        carry_session,
                        why: Again::Search,
                    };
                }
                if web_nudged
                    && questions.is_empty()
                    && no_other_tools
                    && !self.web_tainted()
                    && matches!(input.gate, backlog::OwnedToolGate::Normal)
                    && closing.is_none()
                    && !ran_out
                    && !stopped_by_user
                    && !self.read_only_host()
                    && self.can_nudge_web_search()
                    && super::research::requires_explicit_web_call(web_user)
                    && crate::web_research::settings::load().mode != crate::web_research::settings::Mode::Ask
                {
                    if let Some(turn) = turn {
                        let query = super::research::topic(web_user)
                            .or_else(|| super::research::validate_query(web_user).is_ok().then(|| web_user.to_owned()));
                        if let Some(q) = query {
                            *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = Draft::default();
                            let text = self.public_question(q, true, turn.engine);
                            self.publish_tasks(Vec::new());
                            self.clear_offered_options();
                            let text = self.publish_web_answer(text, input.save_transcript);
                            let combined = if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) };
                            return NativeOutcome::Done(Ok(combined));
                        }
                    }
                }
                use super::portable::Route;
                let mode = match binding {
                    None => Route::Native,
                    Some(chat) => match chat.session.resume.as_deref() {
                        Some(requested) if chat.session.observed().as_deref() == Some(requested) => Route::CursorMatched,
                        Some(_) if chat.session.observed().is_some() => Route::New,
                        Some(_) => Route::ResumeRequested,
                        None => Route::New,
                    },
                };
                self.thread.portable.answered(input.engine, &answer.model, answer.usage.as_ref(), mode);
                // The step to keep a promise or take it back has nothing to add. Its caller sees how true that answer is.
                if input.mending.is_some() && closing.is_none() && !stopped_by_user && questions.is_empty() && options.is_empty()
                    && super::promises::adds_nothing(&answer.text) {
                    self.publish_tasks(Vec::new());
                    return NativeOutcome::Done(Ok(committed.join("\n\n")));
                }
                self.emit_console_block(|| super::ConsoleMessage::ResponseOrigin {
                    model: answer.model.clone(),
                    effort: input.effort.filter(|_| input.model == Some(answer.model.as_str())).map(str::to_owned),
                    continuity: match mode {
                        Route::CursorMatched => "cursor coincidente",
                        Route::ResumeRequested => "reanudación sin confirmar",
                        Route::New => "sesión nueva",
                        _ => "contexto local por turno",
                    },
                });
                let clean_completion = !answer.text.trim().is_empty() && host.listed.load(Ordering::SeqCst);
                let unsaid = backlog::says_nothing(&answer.text);
                let mut said = if !answer.text.trim().is_empty() { answer.text }
                    else if questions.is_empty() { "No tengo nada que decir sobre eso.".to_owned() } else { questionnaire::LEAD.to_owned() };
                let promise = clean_completion.then(|| super::promises::promise(&said)).flatten();
                let asks_back = said.contains('?') || !options.is_empty() || !questions.is_empty();
                if asks_back && closing.is_none() { self.keep_for_the_answer(remaining.clone().into_steps(), &said); }
                // «Listo.» says nothing of an order that had no call; a full answer may have done it with words.
                let brief = input.continuing && !asks_back && !backlog::is_substantive_pre_ask_answer(&said);
                said = super::unrun_note(said, &launches);
                if closing.is_none() && questions.is_empty() && !self.crosses() { said = backlog::left_undone(&said, &if brief { remaining.undone_labels(unsaid) } else { remaining.owed_labels(unsaid) }); }
                if let Some(agent) = missing_agent {
                    said = format!("{said}\n\n{}", agent.note());
                }
                // «Te aviso cuando conteste», with nothing running that would bring it back: one more step, after its answer,
                // to leave a real wait or take it back. Only the model knows what it meant by a doubtful one. If that step
                // clearly promises again, the answer itself says how it is. What it says it will do once the user picks an
                // option promises nothing yet.
                let unkept = promise.filter(|_| closing.is_none() && !ran_out && questions.is_empty() && options.is_empty() && !self.keeps_word(&said));
                // Pure read-only observation turns (read tools ran, zero mutating actions/launches/shell work)
                // never warrant a hidden mending turn for a merely Doubtful phrase. Zero-tool answers still mend
                // genuine/doubtful promises (e.g. "Te aviso cuando termine. ¿Quieres que revise la otra rama?").
                let pure_read_only_obs = host.calls.load(Ordering::SeqCst) > 0
                    && !worked
                    && host.guards.lock().unwrap_or_else(|e| e.into_inner()).made.is_empty()
                    && launches.is_empty();
                let mend = unkept.filter(|sure| {
                    !(*sure == super::promises::Promise::Doubtful && pure_read_only_obs)
                        && allow_nudge && !input.continuing && turn.is_some() && suggestions.is_empty()
                        && self.goes_on_alone() && !self.web_tainted() && matches!(input.gate, backlog::OwnedToolGate::Normal)
                });
                if mend.is_none() && unkept == Some(super::promises::Promise::Clear) { said = format!("{said}\n\n{}", super::promises::note(self.server_up())); }
                let text = if let Some(reason) = closing {
                    let mut draft = input.draft.lock().unwrap_or_else(|e| e.into_inner());
                    if clean_completion { draft.conclude(&said); }
                    self.interrupt_turn(reason, &draft, &remaining.labels(), &sources, false, false, input.save_transcript)
                } else {
                    let text = self.finalize_web_reply(&protocol::final_answer(&sources.finish(&said, false, false)));
                    self.publish_tasks(Vec::new());
                    self.state("hablando");
                    let kept = (!questions.is_empty()).then(|| questionnaire::written(&text, &questions));
                    self.publish_turn_say_as(text.clone(), kept.as_deref(), true, input.save_transcript);
                    text
                };
                if input.save_transcript && (!ran_out || clean_completion) {
                    if let Some(chat) = binding {
                        // A continuation carried from a console-scoped turn binds a non-console continuation
                        // slot; keep the already-saved console cursor intact and never persist it into the plain slot.
                        if !(input.continuing && chat.session.console.is_none() && chat.session.console_resumable) {
                            chat.completed();
                        }
                    }
                }
                if stopped_by_user || closing.is_some() {
                    self.thread.portable.preserve_progress();
                    self.clear_offered_options();
                    return NativeOutcome::Done(Ok(if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) }));
                }
                // What the answer leaves to the user to choose, right after the words it belongs to (chat-decision-selector S1b).
                if !questions.is_empty() {
                    // One thing to answer at a time: the form takes the place of options and suggestions.
                    self.clear_offered_options();
                    self.open_form(questions, original.unwrap_or(input.user));
                    return NativeOutcome::Done(Ok(if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) }));
                }
                if !options.is_empty() {
                    self.record_offered_options(&options);
                    self.emit(AetherEvent::Options { options });
                } else {
                    self.clear_offered_options();
                }
                // What the user could write next, after the answer and its options: it only fills the user's input.
                if !suggestions.is_empty() { self.emit(AetherEvent::Suggestions { suggestions }); }
                if let Some(sure) = mend {
                    *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = Draft::default();
                    let answered = format!("[AETHER] The user already has this answer of yours:\n{}\n", context::tool_text(&text, context::TOOL_RESULT_BYTES));
                    let mut committed = committed;
                    committed.push(text);
                    let mut tool_results = std::mem::take(&mut host.tool_log.lock().unwrap_or_else(|e| e.into_inner()).notes);
                    tool_results.extend([answered, format!("[AETHER] {}\n", super::promises::nudge(self.server_up()))]);
                    return NativeOutcome::Continue {
                        tool_results,
                        remaining: Vec::new(),
                        sources: Default::default(),
                        committed,
                        sent_on: input.sent_on,
                        carry_session,
                        why: Again::Promise(sure),
                    };
                }
                let combined = if committed.is_empty() { text } else { format!("{}\n\n{text}", committed.join("\n\n")) };
                NativeOutcome::Done(Ok(combined))
            }
            Err(e) if e.code == "cancelled" && !ran_out => NativeOutcome::Done(Ok(close(Brake::Stop))),
            Err(e) if !stopped_by_user && self.has_web_evidence() => {
                self.record_engine_failure(input.engine, input.model.unwrap_or(""), &e);
                NativeOutcome::Done(Ok(recover_web(&committed)))
            }
            Err(e) if !stopped_by_user
                && input.delegation_only.is_none()
                && matches!(e.code, "tool_use" | super::NATIVE_MARKUP | "invalid")
                && sources.is_empty()
                && committed.is_empty()
                && launches.is_empty()
                && matches!(input.gate, backlog::OwnedToolGate::Normal)
                && !self.read_only_host()
                && self.can_nudge_web_search()
                && super::research::requires_explicit_web_call(questionnaire::asked_for(turn.and_then(|t| t.original).unwrap_or(input.user)))
                && crate::web_research::settings::load().mode != crate::web_research::settings::Mode::Ask
                && turn.is_some()
            => {
                let t = turn.unwrap();
                let web_user = questionnaire::asked_for(t.original.unwrap_or(input.user));
                let query = super::research::topic(web_user).or_else(|| {
                    let clean = crate::web_research::normalize_public_query(web_user);
                    (crate::assistant::redact(web_user) == web_user && super::research::validate_query(&clean).is_ok())
                        .then_some(clean)
                });
                if let Some(q) = query {
                    *input.draft.lock().unwrap_or_else(|e| e.into_inner()) = Draft::default();
                    let text = self.public_question(q, true, t.engine);
                    self.publish_tasks(Vec::new());
                    self.clear_offered_options();
                    let text = self.publish_web_answer(text, input.save_transcript);
                    return NativeOutcome::Done(Ok(text));
                }
                self.record_engine_failure(input.engine, input.model.unwrap_or(""), &e);
                report_stop(TurnStopReason::from_error(&e));
                NativeOutcome::Done(Err(e))
            }
            Err(_) if ran_out && (has_draft || !sources.is_empty()) => NativeOutcome::Done(Ok(close(Brake::Idle))),
            // The stretch before this one did find something: what it says is what the limit would have said without it.
            Err(e) if input.stretch > 1 && !native_used && host.calls.load(Ordering::SeqCst) == 0 && (has_draft || !sources.is_empty()) => {
                self.record_engine_failure(input.engine, input.model.unwrap_or(""), &e);
                NativeOutcome::Done(Ok(close(Brake::Checkpoint)))
            }
            Err(e) if e.code == "max_turns" && (has_draft || !sources.is_empty()) => NativeOutcome::Done(Ok(close(Brake::Checkpoint))),
            Err(e) if (opencode_disconnect || agy_disconnect) && has_draft => {
                self.record_engine_failure(input.engine, input.model.unwrap_or(""), &e);
                NativeOutcome::Done(Ok(close(Brake::Disconnect)))
            }
            // The provider failed before the model made any call: fail clearly and actionably instead of silently falling back
            // to the JSON envelope. (A timeout, the turn limit and a stop are answers, above.)
            Err(e) if !native_used && !ran_out && (reconnect || api_disconnect) && host.calls.load(Ordering::SeqCst) == 0 => {
                if has_draft && host.listed.load(Ordering::SeqCst) { close(Brake::Disconnect); }
                else { report_stop(TurnStopReason::Disconnected); }
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
                let cause = if api_disconnect { e.message }
                    else if opencode_disconnect {
                        if !allow_retry && !input.continuing && turn.is_some() {
                            "OpenCode se desconectó. AETHER reintentó el turno sin éxito.".into()
                        } else { format!("{}.", e.message) }
                    }
                    else if agy_disconnect {
                        if !allow_retry && !input.continuing && turn.is_some() {
                            "Antigravity se desconectó. AETHER reintentó el turno sin éxito.".into()
                        } else { format!("{}.", e.message) }
                    }
                    else if partial { "La respuesta de Claude Code quedó incompleta al perder la conexión. No se repitió el texto ya recibido.".into() }
                    else if !allow_retry && !input.continuing && turn.is_some() { "Claude Code perdió la conexión. AETHER reintentó el turno sin éxito.".into() }
                    else { "Claude Code perdió la conexión.".into() };
                let next = if input.continuing { "Revisa los pasos ya realizados antes de volver a intentarlo." }
                    else { "Comprueba tu conexión y vuelve a enviar el mensaje." };
                NativeOutcome::Done(Err(unavailable(format!("{cause} {next}"))))
            }
            Err(e) if !native_used && !ran_out && host.calls.load(Ordering::SeqCst) == 0 && !matches!(e.code, "cancelled" | "timeout" | "max_turns") => {
                report_stop(TurnStopReason::from_error(&e));
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
                if codex_rejected && !allow_retry && !input.continuing && turn.is_some() {
                    return NativeOutcome::Done(Err(unavailable("Codex intentó usar una herramienta no admitida en el reintento. No se llamó a ninguna herramienta de Aether. Cambia de modelo con /model o de motor con /provider y vuelve a intentarlo.".into())));
                }
                if agy_rejected && !allow_retry && !input.continuing && turn.is_some() {
                    return NativeOutcome::Done(Err(unavailable("Antigravity intentó usar una herramienta no admitida en el reintento. No se llamó a ninguna herramienta de Aether. Cambia de modelo con /model o de motor con /provider y vuelve a intentarlo.".into())));
                }
                if markup_rejected && !allow_retry && !input.continuing && turn.is_some() {
                    return NativeOutcome::Done(Err(unavailable("El motor imprimió marcado interno de herramientas en el reintento. No se llamó a ninguna herramienta de Aether. Cambia de modelo con /model o de motor con /provider y vuelve a intentarlo.".into())));
                }
                let label = engine_label(input.engine);
                let detail = format!(
                    "{}{}",
                    e.message.trim_end_matches('.'),
                    if !persistent_bridge && e.detail.as_deref().is_some_and(|d| d.starts_with(BRIDGE_STATUS)) {
                        bridge_exe_path.as_deref().map_or_else(String::new, |exe| format!("; {}", bridge_cause(exe, &reach)))
                    } else { String::new() }
                );
                let message = if input.continuing {
                    format!("La continuación del turno nativo de {label} falló antes de hacer nuevas llamadas a herramientas de AETHER: {detail}. Revisa la configuración o versión de esa CLI/API, o cambia de motor con /provider.")
                } else {
                    format!("El turno nativo de {label} falló antes de llamar a las herramientas de AETHER: {detail}. Revisa la configuración o versión de esa CLI/API, o cambia de motor con /provider.")
                };
                NativeOutcome::Done(Err(unavailable(message)))
            }
            Err(e) => {
                self.record_engine_failure(input.engine, input.model.unwrap_or(""), &e);
                // Never just an apology: say why in plain words and what is visible right now.
                if !ran_out && (reconnect || api_disconnect) {
                    if has_draft { return NativeOutcome::Done(Ok(close(Brake::Disconnect))); }
                    report_stop(TurnStopReason::Disconnected);
                    let cause = if claude_disconnect { "Claude Code perdió la conexión." }
                        else if opencode_disconnect { "OpenCode terminó sin completar el turno." }
                        else if agy_disconnect { "Antigravity terminó sin completar el turno." } else { &e.message };
                    let msg = format!("{cause} Ya se llamaron herramientas; revisa los resultados antes de repetir una acción.");
                    return NativeOutcome::Done(Ok(finish(&sources.finish(&msg, false, false))));
                }
                // The watchdog cancels the runner; that cancellation was not the user's.
                report_stop(if timed_out.load(Ordering::SeqCst) { TurnStopReason::Idle } else { TurnStopReason::from_error(&e) });
                let why = if ran_out { "se agotó el tiempo sin que el modelo concluyera".to_owned() } else { e.message };
                let msg = super::fallback_say(&why, &self.assistant.events(), crate::collector::now_ms());
                NativeOutcome::Done(Ok(finish(&sources.finish(&msg, false, false))))
            }
        }
    }

    /// What a stretch that ran out of steps leaves to the next one. The user sees that the turn goes on, not a question.
    fn next_stretch(&self, input: &NativeInput<'_>, host: &TurnTools, remaining: &backlog::NativePlan, said: &str, worked: bool, carried: bool) -> Vec<String> {
        let mut notes = std::mem::take(&mut host.tool_log.lock().unwrap_or_else(|e| e.into_inner()).notes);
        if carried { notes.drain(..notes.len().saturating_sub(STRETCH_NOTES)); }
        {
            let mut draft = input.draft.lock().unwrap_or_else(|e| e.into_inner());
            if draft.is_empty() { draft.push(said); }
            draft.push("\n\n");
        }
        if !said.trim().is_empty() {
            notes.push(format!("[AETHER] Your own summary when the steps ran out:\n{}\n", context::tool_text(said, context::TOOL_RESULT_BYTES)));
        }
        if worked { notes.push(TERMINAL_WORKED.to_owned()); }
        self.publish_tasks(remaining.labels());
        if input.save_transcript {
            self.emit(AetherEvent::Say { text: format!("Llegué al límite de pasos de este tramo y sigo ({} de {MAX_STRETCHES}).", input.stretch + 1), is_final: false });
        }
        notes
    }

    /// A fresh, ephemeral request: no bridge, native session, streamed draft or dispatch loop.
    /// Use the frozen provider directly so a failed synthesis cannot hop to a different engine.
    fn read_answer(&self, engine: &'static str, turn: &NativeTurn<'_>, reads: Vec<String>, remaining: Duration) -> Option<(String, bool, bool)> {
        if remaining.is_zero() || self.stop.load(Ordering::SeqCst) || (reads.is_empty() && turn.results.is_empty()) { return None; }
        let provider = turn.engine.provider_for(engine)?;
        let mut limits = turn.engine.limits_for(engine);
        limits.timeout = limits.timeout.min(remaining);
        let budget = context::Budget::for_model(limits.input_bytes, engine, &provider.model(), 0);
        let mut results = turn.results.to_vec();
        results.extend(reads);
        let (mut omitted, mut shortened) = (turn.omitted, turn.shortened);
        let asked = self.asked_since(turn.user);
        let (prompt, _, _) = super::fit_prompt(
            "", turn.history, &asked, &mut results, &mut omitted, &mut shortened, true, turn.user_limit,
            budget, super::ANSWER_NOW, turn.digest, turn.guests,
        );
        let answer = provider.run(&prompt, &self.stop, &limits).ok()?;
        self.latency.model_call(super::latency::ModelCall { engine, model: answer.model.clone(), usage: answer.usage.unwrap_or_default(), answered: true, single: true }, false);
        if self.stop.load(Ordering::SeqCst) || protocol::leaked_native_tools(&answer.response) { return None; }
        let reply = protocol::parse_reply(&answer.response);
        if !reply.calls.is_empty() || reply.say.trim().is_empty() || super::progress_note(&reply) { return None; }
        self.note_engine(&crate::assistant::engine::EngineUse { engine, fell_back_from: None, reason: None });
        self.thread.portable.answered(engine, &answer.model, answer.usage.as_ref(), super::portable::Route::Envelope);
        Some((reply.say, omitted, shortened))
    }
}

/// How `AssistantError::detail` starts when a CLI reported that AETHER's MCP server was not connected: then, and only then,
/// the message also says what the engine knows of its own bridge.
pub(crate) const BRIDGE_STATUS: &str = "bridge_status=";

/// The copy of this build made at startup (`keep_bridge_copy`), for when the running executable leaves the disk.
static BRIDGE_COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(test)]
thread_local! {
    /// The executable the turns of this thread find, in place of the test binary.
    static TEST_EXE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Keeps a copy of the running executable under `data_root` (the observer's own per-build copy: nothing is copied when it is
/// there). On Windows a running build can lose its name on disk (`cargo clean`, a deleted `target`) and goes on running, but
/// from then on no CLI could start the relay from it. Best effort: without a copy the turn says what is missing.
pub(crate) fn keep_bridge_copy(data_root: &Path) {
    let copy = std::env::current_exe().and_then(|exe| crate::observer::exe_copy::ensure_copy(&exe, data_root));
    if let Ok(copy) = copy { let _ = BRIDGE_COPY.set(copy); }
}

/// `current` while it is on disk, else the startup copy while that one is; with neither, `current`, so the error names it.
fn pick_bridge_exe(current: PathBuf, copy: Option<&Path>) -> PathBuf {
    if current.is_file() { return current; }
    copy.filter(|c| c.is_file()).map(Path::to_path_buf).unwrap_or(current)
}

fn missing_exe(exe: &Path) -> String {
    format!("el ejecutable de AETHER que sirve sus herramientas ya no está en «{}» (la compilación se borró o se movió con AETHER abierto)", exe.display())
}

/// Why the CLI did not get the tools, from this side: what is on disk and how far the relay process got.
fn bridge_cause(exe: &Path, reach: &mcp_bridge::Reach) -> String {
    if !exe.is_file() { missing_exe(exe) }
    else if reach.authenticated() { "el puente sí conectó con AETHER, así que el fallo vino después, en la CLI".into() }
    else if reach.connected() { "el proceso del puente llegó a AETHER pero no completó la autenticación del turno".into() }
    else { format!("el proceso del puente («{} {}») no llegó a conectar con AETHER: no arrancó o terminó antes", exe.display(), mcp_bridge::FLAG) }
}

/// The executable the CLI spawns as the bridge relay: this one, which serves `--mcp-bridge` in the app (or its startup copy,
/// see `pick_bridge_exe`). In a test build `current_exe()` is the test binary, which does not: a live evaluation names the
/// built `aether-tui` in `AETHER_EVAL_BRIDGE_EXE`.
pub(crate) fn bridge_exe() -> std::io::Result<PathBuf> {
    #[cfg(test)]
    if let Some(exe) = TEST_EXE.with(|e| e.borrow().clone()) { return Ok(exe); }
    #[cfg(test)]
    if let Some(exe) = std::env::var_os("AETHER_EVAL_BRIDGE_EXE").filter(|v| !v.is_empty()) { return Ok(PathBuf::from(exe)); }
    Ok(pick_bridge_exe(std::env::current_exe()?, BRIDGE_COPY.get().map(PathBuf::as_path)))
}

/// Provider safety ceiling when its unit is a call, not a model turn. The
/// host's earlier checkpoint is shared across both kinds of runner.
fn calls_budget(engine: &str) -> Option<usize> {
    crate::assistant::registry::get(engine).is_some_and(|e| e.counts_calls).then(|| NATIVE_MAX_TURNS as usize * crate::assistant_codex_native::CALLS_PER_TURN as usize)
}

/// Short-TTL cache for positive CLI provider detections so consecutive turns avoid redundant `Host::current()`,
/// `PATH` scans, and `Provider::detect_with` probes. Negative results are never cached so installing a CLI or
/// signing in takes effect immediately on the next turn.
#[cfg(not(test))]
fn cached_cli_runner(id: &str, codex_counters: &Arc<crate::assistant_codex_native::Counters>) -> Option<Arc<dyn NativeRunner>> {
    use crate::assistant::availability::{self, Availability, Host};
    use std::sync::OnceLock;

    const CLI_CACHE_TTL: Duration = Duration::from_secs(30);

    #[derive(Default)]
    struct CliCache {
        claude: Option<(Instant, crate::assistant_claude::ClaudeProvider)>,
        openai: Option<(Instant, crate::assistant_codex::OpenAiProvider)>,
        agy: Option<(Instant, crate::assistant_agy::AgyProvider)>,
        opencode: Option<(Instant, crate::assistant_opencode::OpenCodeProvider)>,
    }

    static CACHE: OnceLock<Mutex<CliCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(CliCache::default()));
    let now = Instant::now();
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        match id {
            "claude" => if let Some((at, provider)) = &guard.claude {
                if now.saturating_duration_since(*at) < CLI_CACHE_TTL {
                    return Some(Arc::new(provider.native_runner()));
                }
            },
            "openai" => if let Some((at, provider)) = &guard.openai {
                if now.saturating_duration_since(*at) < CLI_CACHE_TTL {
                    return Some(Arc::new(provider.native_runner().with_counters(codex_counters.clone())));
                }
            },
            "agy" => if let Some((at, provider)) = &guard.agy {
                if now.saturating_duration_since(*at) < CLI_CACHE_TTL {
                    return Some(Arc::new(provider.native_runner()));
                }
            },
            "opencode" => if let Some((at, provider)) = &guard.opencode {
                if now.saturating_duration_since(*at) < CLI_CACHE_TTL {
                    return Some(Arc::new(provider.native_runner()));
                }
            },
            _ => return None,
        }
    }
    let host = Host::current();
    match id {
        "claude" => {
            if availability::claude(&host) == Availability::Ready {
                let provider = crate::assistant_claude::ClaudeProvider::detect_with(&host);
                let runner: Arc<dyn NativeRunner> = Arc::new(provider.native_runner());
                cache.lock().unwrap_or_else(|e| e.into_inner()).claude = Some((now, provider));
                Some(runner)
            } else {
                cache.lock().unwrap_or_else(|e| e.into_inner()).claude = None;
                None
            }
        }
        "openai" => {
            if availability::openai(&host) == Availability::Ready {
                let provider = crate::assistant_codex::OpenAiProvider::detect_with(&host);
                let runner: Arc<dyn NativeRunner> = Arc::new(provider.native_runner().with_counters(codex_counters.clone()));
                cache.lock().unwrap_or_else(|e| e.into_inner()).openai = Some((now, provider));
                Some(runner)
            } else {
                cache.lock().unwrap_or_else(|e| e.into_inner()).openai = None;
                None
            }
        }
        "agy" => {
            if availability::agy(&host) == Availability::Ready {
                let provider = crate::assistant_agy::AgyProvider::detect();
                let runner: Arc<dyn NativeRunner> = Arc::new(provider.native_runner());
                cache.lock().unwrap_or_else(|e| e.into_inner()).agy = Some((now, provider));
                Some(runner)
            } else {
                cache.lock().unwrap_or_else(|e| e.into_inner()).agy = None;
                None
            }
        }
        "opencode" => {
            if crate::assistant_opencode::executable_on(&host.path) {
                let provider = crate::assistant_opencode::OpenCodeProvider::for_engine();
                let runner: Arc<dyn NativeRunner> = Arc::new(provider.native_runner());
                cache.lock().unwrap_or_else(|e| e.into_inner()).opencode = Some((now, provider));
                Some(runner)
            } else {
                cache.lock().unwrap_or_else(|e| e.into_inner()).opencode = None;
                None
            }
        }
        _ => None,
    }
}

/// The engine id the envelope's usage rows use, as the `EngineUse` label of a native turn.
fn engine_label(id: &str) -> &'static str {
    crate::assistant::registry::get(id).filter(|e| e.native).map_or("unknown", |e| e.id)
}

/// A native runner the turn can use, with the model and effort it asks for.
pub(super) struct NativeEngine {
    id: &'static str,
    runner: Arc<dyn NativeRunner>,
    model: String,
    effort: Option<String>,
    saved_effort_explicit: bool,
    saved_model_explicit: bool,
    meter: Option<Arc<dyn crate::assistant::Provider>>,
}

/// The part of the turn's loop state a native turn is built from (everything is what the first envelope step would use).
pub(super) struct NativeTurn<'a> {
    pub user: &'a str,
    pub original: Option<&'a str>,
    pub user_limit: usize,
    pub history: &'a [(String, String)],
    pub session_id: Option<&'a str>,
    pub engine: &'a crate::assistant::engine::EngineSnapshot,
    pub profile: Option<&'a str>,
    pub world: &'a str,
    pub digest: &'a str,
    pub cut: &'a str,
    pub deep: bool,
    pub terminals: &'a [crate::terminal::protocol::SessionInfo],
    pub results: &'a [String],
    pub omitted: bool,
    pub shortened: bool,
    pub sources: &'a mut response::Sources,
    /// The turn's guest list: the ids of known sessions the user's own words may carry (`known_sessions`).
    pub guests: &'a super::known_sessions::Guests<'a>,
    /// Whether this turn is continuing after a resolved confirmation/action.
    pub continuing: bool,
    /// Remaining steps for this turn or continuation.
    pub remaining_steps: &'a [backlog::PlanStep],
    /// Tool gate for continuations (`Normal`, `ReadOnly`, `Pair`).
    pub gate: backlog::ToolGate<'a>,
    /// Turn cap (`MAX_STEPS` or `CONTINUE_STEPS`).
    pub max_steps: usize,
}

impl Aether {
    /// Builds the default native system prompt for `engine` matching a live TUI saved chat's
    /// Turn 1 capability flags, used by asynchronous CLI worker pre-warming.
    pub(crate) fn default_native_system(&self, engine: &str) -> String {
        let mut caps = self.rule_capabilities();
        caps.ui = true;
        if !self.is_chat_excluded() {
            caps.purposes = true;
        }
        format!(
            "{}\n{}",
            crate::assistant::INFERENCE_MARKER,
            native_tools::turn_rules_for_capabilities(engine, caps),
        )
    }

    /// Whether this resolved engine supports native tools over the MCP bridge.
    /// Always covers every supported engine (`claude`, `openai`, `agy`, `opencode`, `anthropic-api`, `openai-api`, `deepseek`, `local`, compat).
    fn native_covers(&self, engine: &str) -> bool {
        #[cfg(test)]
        if self.force_envelope.load(Ordering::SeqCst) { return false; }
        crate::assistant::registry::get(engine).is_some_and(|e| e.native)
    }

    /// Whether the turn is answered natively: the resolved engine has native tools and nothing makes this a turn the envelope
    /// must keep. A failed-check continuation (`delegation_only`), a post-edit verification suffix (`append_unverified`),
    /// a question the prefetch already answers (`synthesis_only`, one call) keep the envelope. Continuations after confirmations stay native on
    /// native engines so every provider keeps its native tools and capabilities.
    pub(super) fn native_applies(
        &self,
        snapshot: &crate::assistant::engine::EngineSnapshot,
        delegation_only: Option<&Path>,
        synthesis_only: bool,
        append_unverified: bool,
    ) -> bool {
        delegation_only.is_none() && !append_unverified && !synthesis_only && self.engine().is_some() && self.native_covers(snapshot.effective_engine())
    }

    /// The runner of the engine this turn resolves to (`auto` included), when that engine has native tools: the Claude and
    /// Codex CLIs, AGY (`agy acp`), OpenCode (`opencode acp`), and the `anthropic-api`, `openai-api`, `deepseek`, `local` and compat APIs. An engine without a ready runner
    /// keeps the envelope. Model and effort are the ones the envelope would use for that engine.
    fn native_engine(&self, snapshot: &crate::assistant::engine::EngineSnapshot) -> Option<NativeEngine> {
        let id = snapshot.effective_engine();
        if !self.native_covers(id) { return None; }
        let provider = snapshot.provider_for(id);
        // OpenCode has no default model: without one it is not ready, and the turn takes the hop the user allowed, as any
        // engine that is not ready does.
        if id == "opencode" && provider.as_ref().is_none_or(|p| p.model().is_empty()) { return None; }
        let runner: Arc<dyn NativeRunner> = {
            // A test never finds a real CLI or key: it names the runner it wants (`set_native_runner_for`).
            #[cfg(test)]
            { let hook = self.native_runner_for.lock().unwrap_or_else(|e| e.into_inner()).clone()?; hook(id)? }
            #[cfg(not(test))]
            {
                if id == "deepseek" || crate::assistant::api::Engine::from_id(id).is_some() {
                    // The API providers (every direct API row, compat ones included) the turn's snapshot built, with the model and effort applied (None: a CLI, or a disallowed DeepSeek base).
                    Arc::new(provider.as_ref()?.native_runner()?.with_call_hook(self.latency.request_hook(id)))
                } else {
                    cached_cli_runner(id, &self.thread.codex_counters)?
                }
            }
        };
        // What the turn's own snapshot provider carries is what the envelope sends on this turn (a file review's snapshot
        // thinks one effort level deeper); without one, the saved choices.
        let saved_effort = self.assistant.memory().and_then(|m| m.engine_efforts().remove(id));
        let saved_effort_explicit = saved_effort.is_some();
        let saved_model_explicit = self.assistant.memory().and_then(|m| m.engine_models().remove(id)).is_some()
            || self.conversation_key().is_some_and(|chat| {
                self.thread.chat_models(Some(&chat)).iter().any(|(engine, _)| engine == id)
            });
        let model = provider.as_ref().map_or_else(|| self.assistant.engine_model(id), |p| p.model());
        let effort = saved_effort.or_else(|| provider.as_ref().and_then(|p| p.effort()));
        // A CLI engine's native turn is counted once on the provider the envelope counts its calls on (`record_native_run`).
        let meter = provider.filter(|_| crate::assistant::registry::get(id).is_some_and(|e| e.kind == crate::assistant::registry::Kind::Cli));
        Some(NativeEngine { id, runner, model, effort, saved_effort_explicit, saved_model_explicit, meter })
    }

    /// The native turn, when it applies and its engine has native tools. `None` means the turn goes on exactly as it
    /// would have without it: the envelope loop, with the inputs it was given.
    pub(super) fn native_branch(&self, t: NativeTurn<'_>) -> Option<Result<String, AssistantError>> {
        let native = self.native_engine(t.engine)?;
        let is_observation = matches!(t.gate, backlog::ToolGate::Observations(_));
        let (catalogs, autonomy, prose, image_guide) = if is_observation {
            (String::new(), String::new(), String::new(), "")
        } else {
            let autonomy = self.autonomy_prompt(t.session_id, t.terminals);
            // The tool lines of these sections become the tool list; the prose stays in the message.
            let image_guide = self.image_prompt(t.engine, native.id, &native.model);
            let sections = [self.orders_prompt(t.original.unwrap_or(t.user)), super::live_test_tools::prompt_for(t.user).to_owned(), self.pipeline_prompt(t.user).to_owned(), self.workbench_prompt(t.user).to_owned(), super::github_ci::prompt_for(t.user).to_owned(), self.resume_prompt(t.user).to_owned(), self.mcp_prompt(),
                super::cloud_guide::prompt_for(t.user).to_owned(), self.cloud_machine_prompt(t.user).to_owned(), self.local_checks.guide(t.original).to_owned(),
                image_guide.to_owned()];
            // AETHER's own edits and checks join the list the same way, only in a turn that has them on.
            let catalogs = sections.concat() + &native_tools::only_catalog_lines(&autonomy);
            let autonomy = native_tools::strip_catalog_lines(&autonomy);
            let prose: String = sections.iter().map(|s| native_tools::strip_catalog_lines(s)).collect();
            (catalogs, autonomy, prose, image_guide)
        };
        let turn_model: std::borrow::Cow<'_, str> = if !native.saved_model_explicit && !t.deep && !t.engine.is_deeper() {
            crate::assistant::engine::scoped_observation_model(native.id, &native.model)
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Borrowed(&native.model))
        } else {
            std::borrow::Cow::Borrowed(&native.model)
        };
        let turn_effort: Option<&str> = if !native.saved_effort_explicit && !t.deep && !t.engine.is_deeper() {
            if is_observation {
                crate::assistant::engine::routine_turn_effort(native.id, &turn_model, true)
                    .or(native.effort.as_deref())
            } else {
                native.effort.as_deref()
                    .or_else(|| crate::assistant::engine::routine_turn_effort(native.id, &turn_model, false))
            }
        } else {
            native.effort.as_deref()
        };
        let limit = t.engine.input_limit(None);
        let budget = context::Budget::for_model(limit, native.id, &turn_model, catalogs.len())
            .with_persistent_chat(self.thread.portable.persistent_chat());
        let rule_caps = self.rule_capabilities();
        let ordinary_system = if is_observation {
            format!(
                "{}\n{}",
                crate::assistant::INFERENCE_MARKER,
                native_tools::grounded_rules_for(native.id),
            )
        } else {
            format!(
                "{}\n{}",
                crate::assistant::INFERENCE_MARKER,
                native_tools::turn_rules_for_capabilities(native.id, rule_caps),
            )
        };
        let attached = t.engine.images();
        let mut sees = !t.engine.blind(native.id, &turn_model);
        let save_transcript = self.thread.portable.saves_transcript(t.engine);

        let mut results = t.results.to_vec();
        for line in results.iter_mut().filter(|r| r.as_str() == super::PREFETCH_DATA_LINE) { *line = NATIVE_DATA_LINE.to_owned(); }
        let (mut omitted, mut shortened) = (t.omitted, t.shortened);
        let mut remaining_steps = t.remaining_steps.to_vec();
        let mut continuing = t.continuing;
        let scoped = matches!(t.gate, backlog::ToolGate::Observations(_) | backlog::ToolGate::LocalSources(_));
        let mut gate = t.gate.to_owned();
        let mut sources = std::mem::take(t.sources);
        let mut prior_committed: Vec<String> = Vec::new();
        let draft = Arc::new(Mutex::new(Draft::default()));
        let unrun = Arc::new(Mutex::new(Vec::new()));
        let focus = if !t.continuing && !t.deep && matches!(gate, backlog::OwnedToolGate::Normal)
            && !self.read_only_host() && !self.web_tainted() && !self.asks_for_an_order() && attached.is_empty() {
            more_tools::Focus::for_request(self, t.original.unwrap_or(t.user), catalogs.contains("\"cloud_machine\""))
        } else { None };
        let more = Arc::new(more_tools::TurnedOn::for_focus(focus));
        let mut stretch = 1;
        // The attempt that runs is a whole stretch, not what was left of one.
        let mut stretches = false;
        let mut allow_nudge = !t.continuing;
        let mut web_nudged = false;
        // The attempt that runs is the step to keep a promise or take it back: the user has the answer that made it.
        let mut mending = None;
        let mut sent_on = None;
        let mut carry_session: Option<(String, bool)> = None;
        let mut retried = false;
        let mut reduced_history = None;
        let mut refused_images = false;
        let mut retry_note: Option<&'static str> = None;
        let mut attempt = 0;

        // One shared retry budget on the initial step and one continuation after tools.
        // Neither failure may fall through into the envelope, which would replay the input.
        loop {
            let chain = if continuing && remaining_steps.iter().any(backlog::PlanStep::shown) {
                backlog::steps_seed(&remaining_steps)
            } else { String::new() };
            // The images in words for a model that does not see them: inside the budget, like everything else it reads.
            let seen = if sees || attached.is_empty() { String::new() } else { format!("\n{}\n", t.engine.image_text(native.id)) };
            let max_turns = if mending.is_some() {
                2
            } else if attempt > 0 && !stretches {
                backlog::CONTINUE_STEPS as u32
            } else {
                (t.max_steps as u32).clamp(1, NATIVE_MAX_TURNS)
            };
            let effective_effort = if mending.is_some() {
                crate::assistant::engine::routine_turn_effort(native.id, &turn_model, true).or(turn_effort)
            } else {
                turn_effort
            };
            let window = if matches!(gate, backlog::OwnedToolGate::MessageThenSearch(_) | backlog::OwnedToolGate::LocalSources(_) | backlog::OwnedToolGate::Observations) { None }
                else { self.computer_access(native.id, &turn_model) };
            let inspection = if self.read_only_host() { super::INSPECTION_RULES } else { "" };
            let read_only = gate.requires_read_only() || !inspection.is_empty();
            let pilot = self.pilot_tools();
            let mut catalog = TurnTools::catalog_names(read_only, &catalogs, window.as_ref(), &pilot);
            let focus = more.initial().filter(|_| !read_only);
            let picker_active = self.select_launch_model.load(Ordering::SeqCst);
            if let Some(focus) = focus { catalog.retain(|name| focus.shows(name, picker_active)); }
            let available = self.active_tools(&catalog, &gate, !image_guide.is_empty());
            // For lazy-schema runners (AGY), hoist ONLY the session-stable unfocused tool prefix out of per-turn
            // `req.prompt` into `req.system` (and `extra_system_hash`) so transient `Focus` narrowing and
            // volatile/domain-intent/extra tools never shift `req.system` or invalidate the resumed AGY cursor.
            let (active, hoisted_schemas) = if native.runner.inline_tool_schemas() && !available.names().is_empty() {
                let mut all_tools = TurnTools::catalog(read_only, &catalogs, window.as_ref(), pilot);
                let stable_cut = (native_tools::turn_stable_prefix_len(read_only) + TURN_TOOLS.len()).min(all_tools.len());
                let mut volatile_tools = all_tools.split_off(stable_cut);
                let stable_allow = self.active_tool_filter(&gate, !image_guide.is_empty());
                all_tools.retain(|tool| tool["name"].as_str().is_some_and(&stable_allow));
                volatile_tools.retain(|tool| tool["name"].as_str().is_some_and(|name| available.contains(name)));
                let mut active_prompt = available.prompt(context::ToolList::InlineSchemas);
                if !volatile_tools.is_empty() {
                    let extra_ref = native_tools::compact_tool_reference(&volatile_tools);
                    if let Some((_, body)) = extra_ref.trim_start_matches('\n').split_once('\n') {
                        if !body.is_empty() {
                            active_prompt.push_str("\nAdditional turn tool schemas:\n");
                            active_prompt.push_str(body);
                        }
                    }
                }
                (active_prompt, native_tools::compact_tool_reference(&all_tools))
            } else {
                (available.prompt(context::ToolList::Names), String::new())
            };
            let extra_system_hash = if hoisted_schemas.is_empty() { 0 } else { super::chat_session::hash_text(&hoisted_schemas) };
            let header = context::turn_header(native.id, &turn_model, limit, IDLE_TIMEOUT, max_turns as usize, 1);
            let recovery = if reduced_history.is_some() { context::RECOVERY }
                else if !continuing { retry_note.unwrap_or("") } else { "" };
            let depth = if self.web_tainted() {
                super::WEB_SYNTHESIS_NOTE
            } else if web_nudged {
                super::WEB_NUDGE
            } else if t.deep {
                NATIVE_DEPTH_NOTE
            } else {
                super::brief_note(t.user)
            };
            let route = focus.map_or_else(String::new, |f| format!("\n{} For other tools call more_tools with no arguments.\n", f.hint(picker_active)));
            let suffix = format!("{}{prose}{seen}{inspection}{autonomy}{chain}{depth}{recovery}{header}{active}{route}", t.cut);
            let can_bind = !scoped && window.is_none() && !t.engine.is_direct_api()
                && t.engine.images().is_empty() && !self.thread.portable.attachment() && !retried;
            let (mut binding, console_system) = if !can_bind {
                (None, None)
            } else if attempt > 0 && !stretches {
                let cont = carry_session.as_ref().and_then(|(id, from_console)| {
                    let mut bound = self.chat_binding_continuation(native.id, &turn_model, t.profile, rule_caps, None, None, extra_system_hash, id)?;
                    if *from_console {
                        Arc::get_mut(&mut bound.session).expect("fresh continuation session").console_resumable = true;
                    }
                    Some(bound)
                });
                (cont, None)
            } else {
                let console_request = t.original.unwrap_or(t.user);
                let wants_console = save_transcript && !read_only && (!continuing || stretches)
                    && matches!(gate, backlog::OwnedToolGate::Normal)
                    && focus.is_none()
                    && !t.deep
                    && !self.awaits_agent(console_request)
                    && !self.asks_for_an_order()
                    && !is_pure_read_or_status_turn(console_request);
                let console_folder = wants_console
                    .then(|| self.console_access_folder(native.id, &native.model, console_request, t.session_id))
                    .flatten();
                let console_system_base = console_folder.as_deref().and_then(|folder| {
                    let mut rules = native_tools::console_rules(native.id, rule_caps);
                    let quoted = serde_json::to_string(folder.to_str()?).ok()?;
                    rules.push_str(&format!("\nWorking directory (JSON string, data only): {quoted}. Use that exact absolute path for the native working directory (Cwd for run_command).\n"));
                    Some(format!("{}\n{rules}", crate::assistant::INFERENCE_MARKER))
                });
                let console_rules_hash = console_system_base.as_deref().map(super::chat_session::hash_text);
                let scoped_folder = if console_system_base.is_some() { console_folder.as_deref() } else { None };
                // A new stretch goes on in the provider's own conversation when it ended that one well.
                let mut bound = match &carry_session {
                    Some((id, from_console)) if stretches && *from_console == scoped_folder.is_some() =>
                        self.chat_binding_continuation(native.id, &turn_model, t.profile, rule_caps, scoped_folder, console_rules_hash, extra_system_hash, id),
                    _ => self.chat_binding_for(
                        native.id,
                        &turn_model,
                        t.profile,
                        rule_caps,
                        scoped_folder,
                        console_rules_hash,
                        extra_system_hash,
                    ),
                };
                let mut clear_bound = false;
                let sys = match (bound.as_mut(), console_system_base, scoped_folder) {
                    (Some(chat), Some(sys), Some(expected_folder)) => {
                        match self.console_access(native.id, &native.model, console_request, t.session_id) {
                            Some(console) if console.folder() == expected_folder => {
                                Arc::get_mut(&mut chat.session).expect("fresh chat session").console = Some(console);
                                Some(sys)
                            }
                            Some(_) => {
                                self.native_console.revoke();
                                clear_bound = true;
                                None
                            }
                            None => {
                                clear_bound = true;
                                None
                            }
                        }
                    }
                    _ => None,
                };
                if clear_bound { bound = None; }
                (bound, sys)
            };
            let base_system = console_system.as_deref().unwrap_or(&ordinary_system);
            let full_system: std::borrow::Cow<'_, str> = if hoisted_schemas.is_empty() {
                std::borrow::Cow::Borrowed(base_system)
            } else {
                std::borrow::Cow::Owned(format!("{base_system}{hoisted_schemas}"))
            };
            let system = full_system.as_ref();
            self.remember_chat_tools(native.id, available.names(), console_system.is_some());
            let local = reduced_history.as_deref().unwrap_or(t.history);
            let attached = if reduced_history.is_some() {
                &attached[..self.thread.portable.current_image_count(attached.len())]
            } else { attached };
            let history = binding.as_ref().map_or(std::borrow::Cow::Borrowed(local), |chat| chat.history_with_delta(local));
            let history = history.as_ref();
            let asked = self.asked_since(t.user);
            let mut typed = None;
            if !scoped && reduced_history.is_none() && binding.is_none() && native.runner.accepts_history(effective_effort) {
                if let Some(mut projection) = self.thread.portable.api_history(history, budget, t.user_limit, t.guests, if sees { attached } else { &[] }) {
                    // A failed fit must not mutate the normal fallback's tool results.
                    let (mut trial, mut om, mut sh) = (results.clone(), omitted, shortened);
                    let (mut prompt, _, _) = super::fit_prompt(t.world, &projection.context, &asked, &mut trial, &mut om, &mut sh, false, t.user_limit, budget, &suffix, t.digest, t.guests);
                    let fixed = prompt.len() + system.len() + budget.reply + budget.margin + budget.catalog + t.digest.len();
                    prompt.push_str(&projection.fit_with_notice(budget.limit.saturating_sub(fixed)));
                    if !projection.turns.is_empty() {
                        (results, omitted, shortened) = (trial, om, sh);
                        typed = Some((prompt, projection.turns.len() * 2, projection.turns, projection.current_images));
                    }
                }
            }
            let (prompt, kept, prior, image_count) = typed.unwrap_or_else(|| {
                let (prompt, _, kept) = super::fit_prompt(t.world, history, &asked, &mut results, &mut omitted, &mut shortened, false, t.user_limit, budget, &suffix, t.digest, t.guests);
                (prompt, kept, Vec::new(), attached.len())
            });
            let replay = binding.as_ref().filter(|_| kept > 0).and_then(|chat| {
                let memory = chat.after_replay(history)?;
                let (short, _, _) = super::fit_prompt(t.world, memory.as_ref(), &asked, &mut results.clone(), &mut omitted,
                    &mut shortened, false, t.user_limit, budget, &suffix, t.digest, t.guests);
                let short = short.strip_prefix(super::stable_prompt_prefix())?;
                *chat.session.after_replay.lock().unwrap() = Some(short.to_owned());
                Some(chat.session.clone())
            });
            if replay.is_none() { self.show_history_window(history, kept, &prompt); }
            let message = prompt.strip_prefix(super::stable_prompt_prefix())?;
            if results.len() == 1 && results[0].len() > context::results_budget(limit) { sources.clipped(); }
            let images = if sees { &attached[..image_count] } else { &[][..] };
            let input = NativeInput {
                draft: draft.clone(),
                unrun: unrun.clone(),
                more: more.clone(),
                stretch,
                user: t.user, profile: t.profile, delegation_only: None, engine: native.id, model: Some(turn_model.as_ref()), effort: effective_effort,
                system, prompt: message, history: &prior, images, extra_catalogs: &catalogs,
                has_image_guide: !image_guide.is_empty(),
                save_transcript, meter: native.meter.clone(),
                sources: Mutex::new(sources),
                remaining_steps: remaining_steps.clone(),
                gate: gate.clone(),
                continuing,
                mending,
                sent_on,
                max_turns,
            };
            let outcome = self.native_turn_with_origin(&input, native.runner.as_ref(), IDLE_TIMEOUT, Some(&t), binding.as_mut(), allow_nudge, !continuing && !retried, web_nudged);
            if let Some(session) = replay {
                let recovered = session.after_replay.lock().unwrap().is_none();
                // Recovered, the engine read this very conversation back by itself: nothing of it was left out.
                self.show_history_window(history, if recovered { history.len() } else { kept }, &prompt);
            }
            match outcome {
                NativeOutcome::Done(result) => {
                    if let Err(e) = &result { self.record_engine_failure(native.id, &turn_model, e); }
                    // Its provider refused the images and answered without them: it is blind from now on.
                    else if refused_images { crate::assistant::vision::refused(native.id, &turn_model); }
                    if let Some(sure) = mending.filter(|_| !result.as_ref().is_ok_and(|reply| !reply.is_empty())) {
                        // It failed, or had nothing to add. That answer stands, and what it promised is as true as what the
                        // step left running.
                        if sure == super::promises::Promise::Clear && prior_committed.last().is_some_and(|answer| !self.keeps_word(answer)) {
                            prior_committed.push(self.finish_turn(super::promises::note(self.server_up()), save_transcript));
                        }
                        return Some(Ok(prior_committed.join("\n\n")));
                    }
                    return Some(result.map(|reply| {
                        if prior_committed.is_empty() { reply }
                        else if reply.is_empty() { prior_committed.join("\n\n") }
                        else { format!("{}\n\n{reply}", prior_committed.join("\n\n")) }
                    }));
                }
                NativeOutcome::Retry { sources: carried, reason } => {
                    if self.stop.load(Ordering::SeqCst) {
                        self.report_turn_stop(TurnStopReason::Cancelled);
                        return Some(Ok(protocol::final_answer(&carried.finish("Me detuve.", false, false))));
                    }
                    sources = carried;
                    retried = true;
                    carry_session = None;
                    self.told_rules.clear();
                    match reason {
                        RetryReason::Reconnect => {}
                        RetryReason::SmallerWindow(history) => reduced_history = Some(history),
                        RetryReason::WithoutImages => (sees, refused_images) = (false, true),
                        RetryReason::CodexToolRejected => retry_note = Some(CODEX_TOOL_RECOVERY),
                        RetryReason::AgyToolRejected => retry_note = Some(AGY_TOOL_RECOVERY),
                        RetryReason::MarkupRejected => retry_note = Some(MARKUP_RECOVERY),
                    }
                }
                NativeOutcome::Continue { tool_results, remaining, sources: carried, committed, sent_on: again, carry_session: next_session, why } => {
                    sent_on = again;
                    carry_session = next_session;
                    // Another conversation of the provider never read them.
                    if carry_session.is_none() { self.told_rules.clear(); }
                    prior_committed.extend(committed);
                    sources = carried;
                    results.extend(tool_results);
                    if why == Again::Steps {
                        // What the user may have taken back is asked about (`steps_seed`), not pushed on.
                        results.push(if backlog::amended(&remaining) {
                            "[AETHER] You already ran the tool(s) above: do not repeat what already ran. What you wrote after them does not stay in the chat, so write your answer whole.\n"
                        } else {
                            "[AETHER] You already ran the tool(s) above. Continue now and complete the remaining part(s) of the user's request without repeating what already ran.\n"
                        }.to_owned());
                    }
                    stretches = why == Again::Stretch;
                    if stretches {
                        stretch += 1;
                        results.push("[AETHER] You ran out of steps and have a new stretch of them for the same request. The user has read nothing of yours yet. Go on from the results above: never repeat what changed something, and read again only what you need in full. When the request is done, write the whole final answer. Do not ask whether to continue.\n".to_owned());
                    }
                    let read_or_reply_only = !stretches && !remaining.is_empty()
                        && remaining.iter().all(|s| matches!(s.kind, backlog::StepKind::Reply | backlog::StepKind::Read));
                    mending = if let Again::Promise(sure) = why { Some(sure) } else { None };
                    // To keep a promise it only looks, or leaves a wait: what it did is done.
                    if read_or_reply_only || mending.is_some() {
                        // A pending check (possibly after an approval card) must still be runnable. Keep the existing
                        // no-more-launches gate for it: the recorded progress guards prevent replay of the resolved action,
                        // while the gate keeps this continuation from gaining agent-launch authority.
                        gate = if mending.is_none() && backlog::PlanTracker::has_check(&remaining) {
                            backlog::OwnedToolGate::PairNoMoreLaunches
                        } else {
                            backlog::OwnedToolGate::ReadOnly
                        };
                    }
                    remaining_steps = remaining;
                    continuing = true;
                    allow_nudge = false;
                    web_nudged |= why == Again::Search;
                    retried = false;
                    retry_note = None;
                    attempt += 1;
                }
            }
        }
    }

    /// One call of this turn in the books, like the envelope's steps: who answered, and (CLI engines) the entry in the usage
    /// log `/cost` and `/usage` read, once per native turn whatever the number of model turns inside the run. No ledger row
    /// and no API spend: the envelope writes none for these engines. The API engines count each request through their
    /// runner, where the envelope counts its calls (`Metered`, DeepSeek's spend log): counting here would count the turn twice.
    fn record_native_run(&self, input: &NativeInput<'_>, answer: &NativeAnswer, elapsed: Duration) {
        let engine = engine_label(input.engine);
        self.note_engine(&crate::assistant::engine::EngineUse { engine, fell_back_from: None, reason: None });
        if let Some(meter) = &input.meter { meter.meter_native_turn(&answer.usage.unwrap_or_default(), elapsed.as_millis() as u64); }
    }

    /// A native CLI turn that called a tool and did not answer (it asked, ran out of time or turns, or failed) is one call in the
    /// usage log with unknown tokens, like the envelope step that asked. Only the CLI engines carry a `meter`: the API runners
    /// already count each request, so nothing is added for them.
    fn record_unanswered(&self, input: &NativeInput<'_>, elapsed: Duration) {
        if let Some(meter) = &input.meter { meter.meter_native_turn(&Default::default(), elapsed.as_millis() as u64); }
    }
}

#[cfg(test)]
mod tests;
