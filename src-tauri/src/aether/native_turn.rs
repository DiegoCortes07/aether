//! A turn answered with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T2, T4, T5): the model
//! calls AETHER's tools itself, through `mcp_bridge`, instead of writing calls in the JSON envelope. What migrates is the
//! transport, not the guards: every tool call still goes through `Aether::dispatch_call` (S8).
use super::{
    backlog, context, failed_git, mcp_bridge, mcp_rpc, missing_sessions, native_tools, page_brake, protocol, read_progress, research, response, Aether, AetherEvent, AssistantError, Call, ToolOutcome,
    MAX_STEPS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What replaces the envelope loop's reading budget: the longest the model may take, tools included (S5).
pub(crate) const NATIVE_WALL_CLOCK: Duration = Duration::from_secs(180);
/// What replaces `MAX_STEPS`: the model's own turns (`--max-turns`).
pub(crate) const NATIVE_MAX_TURNS: u32 = MAX_STEPS as u32;
/// How often a turn looks at the stop flag and the clock while the model runs.
const WATCH_EVERY: Duration = Duration::from_millis(50);

/// The code of the error that says a native turn did not run (nothing was started, or nothing acted before the provider
/// failed). It reaches the user as a clear, actionable error: the turn never falls back to the JSON envelope.
pub(crate) const NATIVE_UNAVAILABLE: &str = "native_unavailable";

/// What a native turn reads when the question is how something works (`DEPTH_NOTE` says the same for the envelope, in its words).
const NATIVE_DEPTH_NOTE: &str = "\n[The user asked how this works: the documents only name the parts. Call read_file and search for every part they name, where it is defined and where it is enforced; then explain each layer with its file and line, and the limits you saw. The README alone is not enough here.]\n";

/// The prefetch data line in a native turn's words: the model has functions, so it is told to use them for what the data lacks.
const NATIVE_DATA_LINE: &str = "[0] Before your first step Radar already read what your question names. It is data for your answer, not calls you can make: call your tools for anything it does not hold.\n";

/// The tools that change nothing: the answer's choices, the plan the user sees (S5) and the replies the user could write
/// next. They exist in plan mode too.
pub(crate) const OFFER_OPTIONS: &str = "offer_options";
pub(crate) const PROPOSE_TASKS: &str = "propose_tasks";
pub(crate) const SUGGEST_REPLIES: &str = "suggest_replies";

/// Whether `name` is an effect-free presentation tool (`offer_options` / `propose_tasks` / `suggest_replies`), with or
/// without the `mcp__aether__` server prefix. Text emitted in the same assistant turn as ONLY these tools is part of the
/// user-facing answer, not an intermediate tool-search note.
pub(crate) fn is_presentation_tool(name: &str) -> bool {
    let bare = name.strip_prefix("mcp__aether__").unwrap_or(name);
    matches!(bare, OFFER_OPTIONS | PROPOSE_TASKS | SUGGEST_REPLIES)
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
    format!("{prev}\n\n{last}")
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
/// What the model reads for a call the envelope loop would have skipped as a page already read this turn (the envelope says
/// it once for the whole step: «Repeated session_read pages or ranged read_file calls were skipped»).
const REPEATED_READ_RESULT: &str = "not run: that page was already read this turn (same session page or same file range): asking again returns the same thing. Use what you have or ask for something different.";
/// The envelope's synthesis idea (`synthesis_only`) once this many calls in a row were skipped.
const ANSWER_NOW_AFTER: usize = 3;
const ANSWER_NOW: &str = " [AETHER: no new evidence came back: answer now with what you have.]";
/// What the model reads for any call it makes after that: nothing runs once the turn waits for the user.
const WAITING_RESULT: &str = "el turno espera la respuesta del usuario a la pregunta ya hecha: esta llamada no se ejecutó. Termina tu turno sin llamar a nada más.";

/// What the provider needs to run one native turn.
pub(crate) struct NativeRequest<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    /// The `--mcp-config` JSON that makes the CLI spawn the bridge relay.
    pub mcp_config: Value,
    pub max_turns: u32,
    pub wall_clock: Duration,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The images attached to this turn's message (aether-documents-and-images S4), only for an engine that sees them
    /// (`EngineInfo::vision`): empty on every other turn, whose request is then exactly what it always was.
    pub images: &'a [super::images::ImageInput],
}

/// What a native run answers: the text, the model the CLI reports it used (empty when it did not say; the books use the
/// configured model, as the envelope does, so only the live checks read it) and its usage.
#[derive(Default)]
pub(crate) struct NativeAnswer { pub text: String, #[allow(dead_code)] pub model: String, pub usage: Option<crate::assistant::usage::Usage> }

/// An explicit capability granted only to a saved chat turn. An ordinary invocation
/// (including an independent review) must never attach to an ambient CLI conversation.
pub struct NativeSession {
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
        Self { resume, meter_scope: 0, timing: Mutex::new(None), after_replay: Mutex::new(None), reported: Mutex::new(None), conflicting: AtomicBool::new(false) }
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

/// The provider side of a native turn (implemented per engine: claude, codex, the APIs).
pub(crate) trait NativeRunner: Send + Sync {
    /// Runs the model with its tools served over the bridge described by `req.mcp_config`. Returns promptly after `cancel` is set.
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError>;

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), _session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.run_native(req, cancel, on_text)
    }
}

/// What a native turn needs from the turn that starts it.
pub(super) struct NativeInput<'a> {
    pub user: &'a str,
    pub profile: Option<&'a str>,
    pub delegation_only: Option<&'a Path>,
    /// The engine's name, for the bridge-session audit row.
    pub engine: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub system: &'a str,
    pub prompt: &'a str,
    /// The images the runner sends with `prompt` (`NativeRequest::images`).
    pub images: &'a [super::images::ImageInput],
    /// The turn's own prompt sections (`live_test_tools::prompt_for`, the pipeline, CI and MCP sections): their `{"tool":"` lines.
    pub extra_catalogs: &'a str,
    /// The typed request, only on a turn the envelope would offer `web_research_intent` on (step 1, nothing prefetched, not plan mode).
    pub research: Option<&'a str>,
    pub save_transcript: bool,
    /// The turn's metered provider when its engine is a CLI (`claude`, `openai`): where the envelope counts its calls, and so
    /// where the turn counts its own, once. `None` for the API engines, whose runner counts each request.
    pub meter: Option<Arc<dyn crate::assistant::Provider>>,
    /// What the turn's prefetch already read: the answer's sources footer includes it. Moved into the turn; given back
    /// here when the turn did not run (`NATIVE_UNAVAILABLE`), so the envelope loop starts from the same sources.
    pub sources: Mutex<response::Sources>,
}

/// The call that made the engine ask the user: the turn ends on its question (the envelope loop's `ToolOutcome::Ask` arm).
struct Asked {
    question: String,
    call: Call,
    /// What the model called after it, in order: `Backlog::after_ask` keeps the acting ones behind the question.
    later: Vec<Call>,
    /// The research card: like the envelope loop, the turn ends on it and nothing waits behind it.
    intent: bool,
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
    reads: read_progress::ReadProgress,
    failed_git: failed_git::FailedGit,
    missing_sessions: missing_sessions::MissingSessions,
    page_brake: page_brake::PageBrake,
    skipped_in_a_row: usize,
}

impl Guardrails {
    /// Why the envelope loop would skip this call, in its words as a tool result; `None` when it runs.
    fn skip(&mut self, call: &Call, aether: &Aether) -> Option<String> {
        let why = if self.reads.already_read(call) {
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
    fn record(&mut self, call: &Call, text: &str) {
        if !text.starts_with("refused: ") { self.plan.attend(call); }
        self.reads.record(call, text);
        self.failed_git.record(call, text);
        self.missing_sessions.record(call, text);
        self.page_brake.record(call, text);
    }
}

/// The tools of one turn, served over the bridge. Calls arrive on the bridge thread, one at a time.
struct TurnTools {
    ticket: Option<super::lease::Ticket>,
    aether: Arc<Aether>,
    user: String,
    original: Option<String>,
    profile: Option<String>,
    delegation_only: Option<PathBuf>,
    budget: usize,
    extra_catalogs: String,
    /// The typed request `web_research_intent` builds its question from; `None` when that tool does not exist this turn.
    research: Option<String>,
    sources: Mutex<response::Sources>,
    /// What `offer_options` collected: shown after the answer, never before.
    options: Mutex<Vec<String>>,
    /// What `suggest_replies` collected: shown after the answer (and its options), never before.
    suggestions: Mutex<Vec<String>>,
    /// The plan mode the last `tools/list` (or notification) was built for.
    listed_plan: AtomicBool,
    /// The turn's cancel flag, shared with the runner: set when a call asks, so the provider stops the CLI.
    cancel: Arc<AtomicBool>,
    /// The first call that asked. Once set, nothing else the model calls is dispatched.
    asked: Mutex<Option<Asked>>,
    /// How many tool calls the model made: a turn that failed before the first one has done nothing to repeat.
    calls: AtomicUsize,
    /// Whether the host ever received `tools/list`: every MCP client lists at startup, so one that did not never reached the bridge.
    listed: AtomicBool,
    /// What the turn already did, so the model is not allowed to repeat it (the envelope loop's own bookkeeping).
    guards: Mutex<Guardrails>,
    /// How many tool calls the engine lets this turn make, only when the host knows it in the unit it counts (`calls_budget`).
    call_budget: Option<usize>,
}

impl TurnTools {
    /// `text` with the remaining-calls line when this was one of the last calls the engine allows (`page_brake::left_note`).
    fn with_calls_left(&self, text: String, made: usize) -> String {
        match self.call_budget.and_then(|budget| page_brake::left_note(budget.saturating_sub(made), "calls")) {
            Some(note) => format!("{text} {note}"),
            None => text,
        }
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
                "description": format!("Sugiere hasta {} mensajes cortos (máximo {} caracteres cada uno, el más útil primero) que el usuario podría escribirte a continuación, en su voz y en su idioma (por ejemplo «Agrega pruebas para ese caso» o «¿Qué falta para cerrarlo?»). Se muestran debajo de tu respuesta final; elegir uno solo rellena el campo de mensaje del usuario, que decide si lo edita y lo envía. Úsala al terminar una respuesta cuando haya un siguiente paso natural. Nunca sugieras un «sí» ni una confirmación: eso lo escribe el usuario. Escribe siempre tu respuesta completa en tu mensaje final.", protocol::MAX_SUGGESTIONS, protocol::SUGGESTION_CHARS),
                "inputSchema": {
                    "type": "object",
                    "properties": {"replies": {"type": "array", "items": {"type": "string", "maxLength": protocol::SUGGESTION_CHARS}, "maxItems": protocol::MAX_SUGGESTIONS, "description": "Los mensajes sugeridos, el más útil primero"}},
                    "required": ["replies"],
                },
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": PROPOSE_TASKS,
                "description": "Muestra al usuario los pasos ordenados que quedan de su petición. No ejecuta nada y no da permiso para nada: cada paso que actúe sigue pidiendo su confirmación.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"tasks": {"type": "array", "items": {"type": "string"}, "description": "Los pasos, en orden"}},
                    "required": ["tasks"],
                },
                "annotations": {"readOnlyHint": true},
            }),
        ]
    }

    /// The effect-free tool of the research card: no arguments, described by the envelope's own catalogue line.
    fn research_intent_tool() -> Value {
        let line = research::INTENT_CATALOGUE.trim();
        json!({
            "name": research::INTENT,
            "description": line.split_once(" — ").map_or(line, |(_, what)| what),
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        })
    }

    /// `web_research_intent`, only as the first call of the turn: the question is built from the user's typed text (the
    /// model supplies no query) and the turn ends on it, like an Ask.
    fn research_intent(&self, first: bool) -> (String, bool) {
        let Some(request) = self.research.as_deref().filter(|_| first) else {
            return (format!("{}: solo vale como la primera y única llamada del turno, y solo cuando el usuario pidió investigar un tema público; no se ejecutó nada", research::INTENT), true);
        };
        // The plan was switched on after `tools/list`: the card is a question that stores a `Pending`, and plan mode asks nothing.
        if self.aether.plan.load(Ordering::SeqCst) {
            return (format!("{}: el modo plan está activo, así que no se preguntó nada al usuario ni se ejecutó nada", research::INTENT), true);
        }
        let _transport = crate::persistence::transport_scope("mcp");
        let question = self.aether.propose_web_search(research::intent_topic(request), &self.aether.assistant.engine_snapshot());
        let call = Call { tool: research::INTENT.to_owned(), args: json!({}) };
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(Asked { question, call, later: Vec::new(), intent: true });
        self.cancel.store(true, Ordering::SeqCst);
        (ASKED_RESULT.to_owned(), false)
    }

    fn offer_options(&self, args: &Value) -> (String, bool) {
        let Some(items) = args.get("options").and_then(Value::as_array) else {
            return (format!("{OFFER_OPTIONS}: «options» debe ser una lista de textos"), true);
        };
        let Some(labels) = items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>() else {
            return (format!("{OFFER_OPTIONS}: cada opción debe ser un texto"), true);
        };
        let options = protocol::offered(&labels);
        if options.is_empty() {
            return (format!("{OFFER_OPTIONS}: ninguna opción sirve (vacías, o un «sí»/confirmación que solo escribe el usuario); no se ofreció nada"), true);
        }
        let text = format!("Opciones registradas ({}): se mostrarán como botones debajo de tu respuesta final. Escribe ahora tu respuesta completa al usuario (nunca respondas solo «elige una opción» ni «ya te lo expliqué arriba»).", options.len());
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
        let replies = protocol::suggested(&texts);
        if replies.is_empty() {
            return (format!("{SUGGEST_REPLIES}: ninguna sugerencia sirve (vacías, o un «sí»/confirmación que solo escribe el usuario); no se sugirió nada"), true);
        }
        let text = format!("Sugerencias registradas ({}): el usuario las verá debajo de tu respuesta final y podrá copiarlas a su campo de mensaje; nada se envía solo. Escribe ahora tu respuesta completa.", replies.len());
        *self.suggestions.lock().unwrap_or_else(|e| e.into_inner()) = replies;
        (text, false)
    }

    fn propose_tasks(&self, args: &Value) -> (String, bool) {
        let Some(items) = args.get("tasks").and_then(Value::as_array) else {
            return (format!("{PROPOSE_TASKS}: «tasks» debe ser una lista de textos"), true);
        };
        let Some(labels) = items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>() else {
            return (format!("{PROPOSE_TASKS}: cada paso debe ser un texto"), true);
        };
        let tasks = backlog::clean_steps(labels);
        if tasks.is_empty() {
            return (format!("{PROPOSE_TASKS}: ningún paso sirve; no se mostró nada"), true);
        }
        let text = format!("Pasos registrados ({}).", tasks.len());
        // A failed-check continuation never changes the queue (the envelope loop's own rule).
        if self.delegation_only.is_none() {
            self.guards.lock().unwrap_or_else(|e| e.into_inner()).plan.replace(&tasks);
            self.aether.publish_tasks(tasks);
        }
        (text, false)
    }
}

impl mcp_rpc::ToolHost for TurnTools {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        let plan = self.aether.plan.load(Ordering::SeqCst);
        self.listed_plan.store(plan, Ordering::SeqCst);
        let mut tools = native_tools::tools_for(plan, &self.extra_catalogs);
        tools.extend(Self::effect_free_tools());
        if self.research.is_some() && !plan { tools.push(Self::research_intent_tool()); }
        tools
    }

    fn take_list_changed(&self) -> bool {
        let plan = self.aether.plan.load(Ordering::SeqCst);
        self.listed_plan.swap(plan, Ordering::SeqCst) != plan
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        // Revoked generations are inert, including for the new turn's budget.
        if self.ticket.as_ref().is_some_and(|t| !t.active()) { return (STOPPED_RESULT.to_owned(), true); }
        // The user stopped the turn: nothing the model still calls runs, asks or is remembered (the envelope loop checks before every call).
        if self.aether.stop.load(Ordering::SeqCst) { return (STOPPED_RESULT.to_owned(), true); }
        let before = self.calls.fetch_add(1, Ordering::SeqCst);
        // The turn ends on the question: what the model still calls is not run, only remembered for the backlog.
        if let Some(asked) = self.asked.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            if !matches!(name, OFFER_OPTIONS | PROPOSE_TASKS | SUGGEST_REPLIES | research::INTENT) { asked.later.push(Call { tool: name.to_owned(), args }); }
            return (WAITING_RESULT.to_owned(), true);
        }
        match name {
            research::INTENT => return self.research_intent(before == 0),
            OFFER_OPTIONS => return self.offer_options(&args),
            SUGGEST_REPLIES => return self.suggest_replies(&args),
            PROPOSE_TASKS => return self.propose_tasks(&args),
            _ => {}
        }
        // `dispatch_call` is the only gate (S8): plan mode, the delegation rule, mediation, the policy and the question.
        let call = Call { tool: name.to_owned(), args };
        // What the envelope loop would skip is not dispatched (no audit row, no card). A skipped read is no effect, and a skip
        // can only follow a dispatched call, which already counted in `calls`: the fallback rule (never replay) is unchanged.
        if let Some(skipped) = self.guards.lock().unwrap_or_else(|e| e.into_inner()).skip(&call, &self.aether) { return (self.with_calls_left(skipped, before + 1), false); }
        // Rows the tool writes read `mcp`; the scope ends with this call, on this (bridge) thread only.
        let _transport = crate::persistence::transport_scope("mcp");
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        match self.aether.dispatch_call_with_origin(&call, &self.user, self.profile.as_deref(), self.delegation_only.as_deref(), self.budget, Some(&mut sources), self.original.as_deref()) {
            ToolOutcome::Result(text) => {
                self.guards.lock().unwrap_or_else(|e| e.into_inner()).record(&call, &text);
                let refused = text.starts_with("refused: ");
                (self.with_calls_left(text, before + 1), refused)
            }
            ToolOutcome::Ask(question) => {
                // `dispatch_call` already stored the `Pending` and showed the card. The turn is told to stop before the
                // model can read the result; the answer (a yes, or the phrase typed on the keyboard) is the user's.
                self.asked.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(Asked { question, call, later: Vec::new(), intent: false });
                self.cancel.store(true, Ordering::SeqCst);
                (ASKED_RESULT.to_owned(), false)
            }
        }
    }
}

impl Aether {
    /// One turn answered with native tool calls (`NATIVE_WALL_CLOCK` to finish). A failure before any tool call returns
    /// `Err` with code `native_unavailable` and a clear actionable message (no silent fallback to the JSON envelope).
    pub(super) fn native_turn(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner) -> Result<String, AssistantError> {
        self.native_turn_within(input, runner, NATIVE_WALL_CLOCK)
    }

    fn native_turn_within(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner, wall_clock: Duration) -> Result<String, AssistantError> {
        self.native_turn_with_origin(input, runner, wall_clock, None, None)
    }

    fn native_turn_with_origin(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner, wall_clock: Duration, original: Option<&str>, binding: Option<&super::chat_session::ChatBinding>) -> Result<String, AssistantError> {
        let unavailable = |why: String| AssistantError::new(NATIVE_UNAVAILABLE, why);
        let Some(engine) = self.engine() else { return Err(unavailable("No pude iniciar el turno nativo por MCP: el motor no está listo. Reinicia el chat e inténtalo de nuevo.".into())) };
        let exe = bridge_exe().map_err(|e| unavailable(format!("No pude iniciar el turno nativo por MCP: no encontré el ejecutable de AETHER ({e}). Reinstala o recompila aether-tui e inténtalo de nuevo.")))?;
        let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
        let cancel = Arc::new(AtomicBool::new(false));
        let host = Arc::new(TurnTools {
            ticket: binding.map(|chat| chat.lease.ticket.clone()),
            aether: engine,
            user: input.user.to_owned(),
            original: original.map(str::to_owned),
            profile: input.profile.map(str::to_owned),
            delegation_only: input.delegation_only.map(Path::to_path_buf),
            budget: context::TOOL_RESULT_BYTES.saturating_sub(128),
            extra_catalogs: input.extra_catalogs.to_owned(),
            research: input.research.map(str::to_owned),
            sources: Mutex::new(std::mem::take(&mut *input.sources.lock().unwrap_or_else(|e| e.into_inner()))),
            options: Mutex::new(Vec::new()),
            suggestions: Mutex::new(Vec::new()),
            listed_plan: AtomicBool::new(self.plan.load(Ordering::SeqCst)),
            cancel: cancel.clone(),
            asked: Mutex::new(None),
            calls: AtomicUsize::new(0),
            listed: AtomicBool::new(false),
            guards: Mutex::new(Guardrails { plan: backlog::NativePlan::new(input.user), ..Default::default() }),
            call_budget: calls_budget(input.engine),
        });
        let bridge_stop = Arc::new(AtomicBool::new(false));
        let bridge = match mcp_bridge::serve(&label, &token, host.clone(), bridge_stop.clone()) {
            Ok(bridge) => bridge,
            Err(e) => {
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut *host.sources.lock().unwrap_or_else(|e| e.into_inner()));
                return Err(unavailable(format!("No pude abrir el puente MCP para el turno nativo: {e}. Comprueba permisos locales o reinicia AETHER e inténtalo de nuevo.")));
            }
        };
        // One row per bridge session (S4). A failed write does not end the turn, but it is shown: the log is incomplete.
        if let Some(memory) = self.assistant.memory() {
            if memory.audit_bridge_session(input.engine, input.model.unwrap_or(""), &token, crate::collector::now_ms()).is_err() {
                self.emit(AetherEvent::Tool { tool: "mcp_bridge".into(), ok: false, summary: "no pude dejar constancia de la sesión del puente en el registro".into() });
            }
        }
        let request = NativeRequest {
            system: input.system,
            prompt: input.prompt,
            mcp_config: mcp_bridge::mcp_config(&exe, &label, &token),
            max_turns: NATIVE_MAX_TURNS,
            wall_clock,
            model: input.model,
            effort: input.effort,
            images: input.images,
        };
        let (done, timed_out) = (DoneSignal::new(), AtomicBool::new(false));
        // Once a call asked, what the model says is discarded: the turn ends on the question.
        let streamed = |text: &str| {
            let asked = host.asked.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if input.save_transcript && !text.is_empty() && !asked { self.emit(AetherEvent::SayDelta { text: text.to_owned() }) }
        };
        let started = Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut guard = done.done.lock().unwrap_or_else(|e| e.into_inner());
                while !*guard {
                    if self.stop.load(Ordering::SeqCst) { cancel.store(true, Ordering::SeqCst); }
                    else if started.elapsed() >= wall_clock { timed_out.store(true, Ordering::SeqCst); cancel.store(true, Ordering::SeqCst); }
                    let (g, _) = done.cv.wait_timeout(guard, WATCH_EVERY).unwrap_or_else(|e| e.into_inner());
                    guard = g;
                }
            });
            let _done = NotifyOnDrop(&done);
            match binding {
                Some(chat) => runner.run_chat(&request, &cancel, &streamed, &chat.session),
                None => runner.run_native(&request, &cancel, &streamed),
            }
        });
        // Whatever happened, the label is released before the turn answers.
        if let Some(chat) = binding { chat.lease.ticket.revoke(); }
        bridge_stop.store(true, Ordering::SeqCst);
        mcp_bridge::wake(&label);
        let _ = bridge.join();
        if let Some(timing) = binding.and_then(|chat| chat.session.timing.lock().unwrap().take()) {
            self.latency.native(timing);
        }

        let sources = std::mem::take(&mut *host.sources.lock().unwrap_or_else(|e| e.into_inner()));
        let options = std::mem::take(&mut *host.options.lock().unwrap_or_else(|e| e.into_inner()));
        let suggestions = std::mem::take(&mut *host.suggestions.lock().unwrap_or_else(|e| e.into_inner()));
        let finish = |text: &str| if input.delegation_only.is_some() { String::new() } else {
            self.publish_tasks(Vec::new());
            self.finish_turn(text, input.save_transcript)
        };
        let stopped_by_user = self.stop.load(Ordering::SeqCst);
        // The turn ends on the question exactly like the envelope loop's `Ask` arm. It wins over the runner's result (an
        // `Err("cancelled")` is our own stop), the wall clock and what the model said after. A stop of the user comes first:
        // `stop_all` already dropped the question, so nothing is left to wait for.
        let asked = host.asked.lock().unwrap_or_else(|e| e.into_inner()).take();
        if asked.is_some() && stopped_by_user {
            // The question landed after `cancel_turn` had already emptied the slot: drop it the way that stop does.
            drop(self.take_pending());
            self.close_backlog();
        }
        let asked = asked.filter(|_| !stopped_by_user);
        if let Some(asked) = asked {
            self.clear_offered_options();
            self.record_unanswered(input, started.elapsed());
            if input.delegation_only.is_some() { return Ok(asked.question); }
            // What the model called after the question, and what the turn left, wait behind it instead of being dropped
            // (the research card keeps nothing behind it, as in the envelope loop).
            if !asked.intent {
                let plan = std::mem::take(&mut host.guards.lock().unwrap_or_else(|e| e.into_inner()).plan);
                let remaining = plan.after_ask(&asked.call, &asked.later);
                self.keep_backlog(backlog::Backlog::after_ask(input.user, input.profile, &asked.call, &asked.later, &[], &remaining)
                    .map(|b| b.with_original(original).from_native_turn()));
            }
            return Ok(self.finish_turn(&asked.question, input.save_transcript));
        }
        let ran_out = timed_out.load(Ordering::SeqCst) || matches!(&result, Err(e) if e.code == "timeout");
        // The envelope counts the step that asked, timed out or failed; so does a native turn that called something and did not answer.
        if host.calls.load(Ordering::SeqCst) > 0 && !stopped_by_user && matches!(&result, Err(e) if ran_out || e.code != "cancelled") { self.record_unanswered(input, started.elapsed()); }
        match result {
            _ if stopped_by_user => Ok(finish(&self.stopped(&sources, false, false, "Me detuve.", "cancelado"))),
            // The model answered but its host never listed the tools (CLI without MCP, failed bridge startup, or invalid token):
            // fail clearly instead of silently falling back to the JSON envelope.
            Ok(_) if !ran_out && !host.listed.load(Ordering::SeqCst) && host.calls.load(Ordering::SeqCst) == 0 => {
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
                Err(unavailable(format!("El turno nativo de {} terminó sin conectar con el puente MCP de AETHER (no recibió las herramientas). Comprueba que la CLI soporte MCP y pueda lanzar aether-tui, o cambia de motor con /provider.", engine_label(input.engine))))
            }
            Ok(answer) => {
                self.record_native_run(input, &answer, started.elapsed());
                if input.delegation_only.is_some() { return Ok(String::new()); }
                use super::portable::Route;
                let mode = match binding {
                    None => Route::Native,
                    Some(chat) => match chat.session.resume.as_deref() {
                        Some(requested) if chat.session.observed().as_deref() == Some(requested) => Route::CursorMatched,
                        Some(_) => Route::ResumeRequested,
                        None => Route::New,
                    },
                };
                self.thread.portable.answered(input.engine, &answer.model, answer.usage.as_ref(), mode);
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
                let said = if answer.text.trim().is_empty() { "No tengo nada que decir sobre eso.".to_owned() } else { answer.text };
                let text = protocol::final_answer(&sources.finish(&said, false, false));
                self.publish_tasks(Vec::new());
                self.state("hablando");
                self.publish_turn_say(text.clone(), true, input.save_transcript);
                if !ran_out && input.save_transcript {
                    if let Some(chat) = binding { chat.completed(); }
                }
                // What the answer leaves to the user to choose, right after the words it belongs to (chat-decision-selector S1b).
                if !options.is_empty() {
                    self.record_offered_options(&options);
                    self.emit(AetherEvent::Options { options });
                } else {
                    self.clear_offered_options();
                }
                // What the user could write next, after the answer and its options: it only fills the user's input.
                if !suggestions.is_empty() { self.emit(AetherEvent::Suggestions { suggestions }); }
                Ok(text)
            }
            Err(_) if ran_out && !sources.is_empty() => Ok(finish(&self.stopped(&sources, false, false, "Me quedé sin tiempo antes de concluir.", "tiempo agotado"))),
            Err(e) if e.code == "max_turns" && !sources.is_empty() => Ok(finish(&self.stopped(&sources, false, false, "Llegué al límite de pasos antes de concluir.", "límite de pasos"))),
            Err(e) if e.code == "cancelled" && !ran_out => Ok(finish(&self.stopped(&sources, false, false, "Me detuve.", "cancelado"))),
            // The provider failed before the model made any call: fail clearly and actionably instead of silently falling back
            // to the JSON envelope. (A timeout, the turn limit and a stop are answers, above.)
            Err(e) if !ran_out && host.calls.load(Ordering::SeqCst) == 0 && !matches!(e.code, "cancelled" | "timeout" | "max_turns") => {
                *input.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
                Err(unavailable(format!("El turno nativo de {} falló antes de llamar a las herramientas de AETHER: {}. Revisa la configuración o versión de esa CLI/API, o cambia de motor con /provider.", engine_label(input.engine), e.message)))
            }
            Err(e) => {
                // Never just an apology: say why in plain words and what is visible right now.
                let why = if ran_out { "se agotó el tiempo sin que el modelo concluyera".to_owned() } else { e.message };
                let msg = super::fallback_say(&why, &self.assistant.events(), crate::collector::now_ms());
                Ok(finish(&sources.finish(&msg, false, false)))
            }
        }
    }
}

/// The executable the CLI spawns as the bridge relay: this one, which serves `--mcp-bridge` in the app. In a test build
/// `current_exe()` is the test binary, which does not: a live evaluation names the built `aether-tui` in `AETHER_EVAL_BRIDGE_EXE`.
fn bridge_exe() -> std::io::Result<PathBuf> {
    #[cfg(test)]
    if let Some(exe) = std::env::var_os("AETHER_EVAL_BRIDGE_EXE").filter(|v| !v.is_empty()) { return Ok(PathBuf::from(exe)); }
    std::env::current_exe()
}

/// The calls the host knows an engine allows a turn, in the unit the host counts (one per `tools/call`): Codex and AGY,
/// whose runners stop the CLI past `NATIVE_MAX_TURNS` x `CALLS_PER_TURN` calls. The Claude CLI and the API engines limit
/// model turns (a turn can carry several calls) and the host cannot see those, so a call count would announce an end that is
/// not near: no note.
fn calls_budget(engine: &str) -> Option<usize> {
    crate::assistant::registry::get(engine).is_some_and(|e| e.counts_calls).then(|| NATIVE_MAX_TURNS as usize * crate::assistant_codex_native::CALLS_PER_TURN as usize)
}

/// The engine id the envelope's usage rows use, as the `EngineUse` label of a native turn.
fn engine_label(id: &str) -> &'static str {
    crate::assistant::registry::get(id).filter(|e| e.native).map_or("unknown", |e| e.id)
}

/// A native runner the turn can use, with the model and effort it asks for.
pub(super) struct NativeEngine { id: &'static str, runner: Arc<dyn NativeRunner>, model: String, effort: Option<String>, meter: Option<Arc<dyn crate::assistant::Provider>> }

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
    /// The typed request, when the envelope would offer the research intent on this turn (nothing prefetched).
    pub research: Option<&'a str>,
    pub sources: &'a mut response::Sources,
    /// The turn's guest list: the ids of known sessions the user's own words may carry (`known_sessions`).
    pub guests: &'a super::known_sessions::Guests<'a>,
}

impl Aether {
    /// Whether this resolved engine supports native tools over the MCP bridge.
    /// Always covers every supported engine (`claude`, `openai`, `agy`, `anthropic-api`, `openai-api`, `deepseek`, `local`).
    fn native_covers(&self, engine: &str) -> bool {
        #[cfg(test)]
        if self.force_envelope.load(Ordering::SeqCst) { return false; }
        crate::assistant::registry::get(engine).is_some_and(|e| e.native)
    }

    /// Whether the turn is answered natively: the resolved engine has native tools and nothing makes this a turn the envelope
    /// must keep. A failed-check continuation (`delegation_only`), a seeded follow-up (`continuing`), an explicit web-research
    /// request (its confirmation card is opened by the envelope loop) and a question the prefetch already answers
    /// (`synthesis_only`, one call) never are. `typed_research` is every typed message, not only research ones
    /// (`say_scoped`), so only a request that names a public topic (`research::topic`) keeps the envelope.
    pub(super) fn native_applies(&self, snapshot: &crate::assistant::engine::EngineSnapshot, delegation_only: Option<&Path>, continuing: bool, typed_research: Option<&str>, synthesis_only: bool) -> bool {
        let research = typed_research.is_some_and(|typed| super::research::topic(typed.trim().trim_matches(['¿', '?', '¡', '!']).trim()).is_some());
        delegation_only.is_none() && !continuing && !research && !synthesis_only && self.engine().is_some() && self.native_covers(snapshot.effective_engine())
    }

    /// The runner of the engine this turn resolves to (`auto` included), when that engine has native tools: the Claude and
    /// Codex CLIs, AGY (`agy acp`), and the `anthropic-api`, `openai-api`, `deepseek` and `local` APIs. An engine without a ready runner
    /// keeps the envelope. Model and effort are the ones the envelope would use for that engine.
    fn native_engine(&self, snapshot: &crate::assistant::engine::EngineSnapshot) -> Option<NativeEngine> {
        let id = snapshot.effective_engine();
        if !self.native_covers(id) { return None; }
        let runner: Arc<dyn NativeRunner> = {
            // A test never finds a real CLI or key: it names the runner it wants (`set_native_runner_for`).
            #[cfg(test)]
            { let _ = snapshot; let hook = self.native_runner_for.lock().unwrap_or_else(|e| e.into_inner()).clone()?; hook(id)? }
            #[cfg(not(test))]
            {
                use crate::assistant::availability::{self, Availability, Host};
                let host = Host::current();
                match id {
                    "claude" if availability::claude(&host) == Availability::Ready => Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host).native_runner()),
                    "openai" if availability::openai(&host) == Availability::Ready => Arc::new(
                        crate::assistant_codex::OpenAiProvider::detect_with(&host).native_runner()
                            .with_counters(self.thread.codex_counters.clone())
                    ),
                    "agy" if availability::agy(&host) == Availability::Ready => Arc::new(crate::assistant_agy::AgyProvider::detect().native_runner()),
                    // The API providers (every direct API row, compat ones included) the turn's snapshot built, with the model and effort applied (None: a CLI, or a disallowed DeepSeek base).
                    id if id == "deepseek" || crate::assistant::api::Engine::from_id(id).is_some() => Arc::new(snapshot.provider_for(id)?.native_runner()?),
                    _ => return None,
                }
            }
        };
        // What the turn's own snapshot provider carries is what the envelope sends on this turn (a file review's snapshot
        // thinks one effort level deeper); without one, the saved choices.
        let saved_effort = self.assistant.memory().and_then(|m| m.engine_efforts().remove(id));
        let provider = snapshot.provider_for(id);
        let model = provider.as_ref().map_or_else(|| self.assistant.engine_model(id), |p| p.model());
        let effort = saved_effort.or_else(|| provider.as_ref().and_then(|p| p.effort()));
        // A CLI engine's native turn is counted once on the provider the envelope counts its calls on (`record_native_run`).
        let meter = provider.filter(|_| crate::assistant::registry::get(id).is_some_and(|e| e.kind == crate::assistant::registry::Kind::Cli));
        Some(NativeEngine { id, runner, model, effort, meter })
    }

    /// The native turn, when it applies and its engine has native tools. `None` means the turn goes on exactly as it
    /// would have without it: the envelope loop, with the inputs it was given.
    pub(super) fn native_branch(&self, t: NativeTurn<'_>) -> Option<Result<String, AssistantError>> {
        let native = self.native_engine(t.engine)?;
        let plan = if self.plan.load(Ordering::SeqCst) { super::plan_rules() } else { String::new() };
        let autonomy = if self.turn_edits_frozen() { self.autonomy_prompt(t.session_id, t.terminals) } else { String::new() };
        let depth = if t.deep { NATIVE_DEPTH_NOTE } else { "" };
        // The tool lines of these sections become the tool list; the prose stays in the message.
        let sections = [super::live_test_tools::prompt_for(t.user).to_owned(), self.pipeline_prompt(t.user).to_owned(), super::github_ci::prompt_for(t.user).to_owned(), self.mcp_prompt()];
        let catalogs = sections.concat();
        let prose: String = sections.iter().map(|s| native_tools::strip_catalog_lines(s)).collect();
        let suffix = format!("{}{prose}{plan}{autonomy}{depth}", t.cut);
        // The same message the first envelope step builds (history, world, prefetch results, the user's words), on copies:
        // a turn that falls back to the envelope starts from what it was given.
        let (mut results, mut omitted, mut shortened) = (t.results.to_vec(), t.omitted, t.shortened);
        // Only the engine's own prefetch data line says «no functions»; it is swapped as an element, never inside a text.
        for line in results.iter_mut().filter(|r| r.as_str() == super::PREFETCH_DATA_LINE) { *line = NATIVE_DATA_LINE.to_owned(); }
        let limit = t.engine.input_limit(None);
        let budget = context::Budget::for_model(limit, native.id, &native.model, catalogs.len());
        let binding = if t.engine.is_direct_api() || !t.engine.images().is_empty() || self.thread.portable.attachment() { None }
            else { self.chat_binding(native.id, &native.model, t.profile, t.session_id, t.terminals) };
        let history = binding.as_ref().map_or(t.history, |chat| chat.history(t.history));
        let (prompt, _, kept) = super::fit_prompt(t.world, history, t.user, &mut results, &mut omitted, &mut shortened, false, t.user_limit, budget, &suffix, t.digest, t.guests);
        // AGY can start fresh before sending the prompt. Fit both versions locally;
        // neither the provider nor replayed text edits the new prompt.
        let replay = binding.as_ref().filter(|_| kept > 0).and_then(|chat| {
            let memory = chat.after_replay(history)?;
            let (short, _, _) = super::fit_prompt(t.world, memory, t.user, &mut results.clone(), &mut omitted,
                &mut shortened, false, t.user_limit, budget, &suffix, t.digest, t.guests);
            let short = short.strip_prefix(super::stable_prompt_prefix())?;
            *chat.session.after_replay.lock().unwrap() = Some(short.to_owned());
            Some(&chat.session)
        });
        if replay.is_none() { self.show_history_window(history, kept); }
        // The rules travel as the system prompt (`native_tools::turn_rules`), so the stable prefix leaves the message.
        let message = prompt.strip_prefix(super::stable_prompt_prefix())?;
        let mut sources = std::mem::take(t.sources);
        if results.len() == 1 && results[0].len() > context::results_budget(limit) { sources.clipped(); }
        // The stable prefix as the envelope's Claude provider sends it: the marker, then the rules (fixed text only).
        let system = format!("{}\n{}", crate::assistant::INFERENCE_MARKER, native_tools::turn_rules());
        let research = t.research.filter(|_| !self.plan.load(Ordering::SeqCst));
        // The attached images go to an engine that sees them; any other reads that it cannot (aether-documents-and-images S4).
        let attached = t.engine.images();
        let sees = crate::assistant::registry::get(native.id).is_some_and(|e| e.vision);
        let (images, message) = if attached.is_empty() || sees { (attached, std::borrow::Cow::Borrowed(message)) }
            else { (&[][..], std::borrow::Cow::Owned(super::images::with_unseen_note(message, attached.len()))) };
        let input = NativeInput {
            user: t.user, profile: t.profile, delegation_only: None, engine: native.id, model: Some(&native.model), effort: native.effort.as_deref(),
            system: &system, prompt: &message, images, extra_catalogs: &catalogs,
            save_transcript: !t.engine.is_direct_api() && !self.thread.portable.attachment(), meter: native.meter.clone(), research, sources: Mutex::new(sources),
        };
        let result = self.native_turn_with_origin(&input, native.runner.as_ref(), NATIVE_WALL_CLOCK, t.original, binding.as_ref());
        if let Some(session) = replay {
            let recovered = session.after_replay.lock().unwrap().is_none();
            self.show_history_window(history, if recovered { 0 } else { kept });
        }
        Some(result)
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
