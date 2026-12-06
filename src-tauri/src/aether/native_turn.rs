//! A turn answered with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T2, T4, T5): the model
//! calls AETHER's tools itself, through `mcp_bridge`, instead of writing calls in the JSON envelope. What migrates is the
//! transport, not the guards: every tool call still goes through `Aether::dispatch_call` (S8).
use super::{
    backlog, context, mcp_bridge, mcp_rpc, native_tools, protocol, response, Aether, AetherEvent, AssistantError, Call, ToolOutcome,
    MAX_STEPS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What replaces the envelope loop's reading budget: the longest the model may take, tools included (S5).
pub(crate) const NATIVE_WALL_CLOCK: Duration = Duration::from_secs(180);
/// What replaces `MAX_STEPS`: the model's own turns (`--max-turns`).
pub(crate) const NATIVE_MAX_TURNS: u32 = MAX_STEPS as u32;
/// How often a turn looks at the stop flag and the clock while the model runs.
const WATCH_EVERY: Duration = Duration::from_millis(50);

/// The two tools that change nothing: the answer's choices and the plan the user sees (S5). They exist in plan mode too.
pub(crate) const OFFER_OPTIONS: &str = "offer_options";
pub(crate) const PROPOSE_TASKS: &str = "propose_tasks";

/// What the model reads when its call made the engine ask the user (S3): never the card's arguments, never a phrase.
const ASKED_RESULT: &str = "Se preguntó al usuario y está esperando su respuesta. La respuesta es del usuario, no de ti: no la supongas ni la pidas por tu cuenta. Termina tu turno ahora, sin llamar a ninguna otra herramienta ni escribir nada más.";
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
}

/// What a native run answers: the text, the model the CLI reports it used (empty when it did not say) and its usage.
#[derive(Default)]
pub(crate) struct NativeAnswer { pub text: String, pub model: String, pub usage: Option<crate::assistant::usage::Usage> }

/// The provider side of a native turn (implemented per engine: claude, codex, the APIs).
pub(crate) trait NativeRunner: Send + Sync {
    /// Runs the model with its tools served over the bridge described by `req.mcp_config`. Returns promptly after `cancel` is set.
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError>;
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
    /// The turn's own prompt sections (`live_test_tools::prompt_for`, the pipeline, CI and MCP sections): their `{"tool":"` lines.
    pub extra_catalogs: &'a str,
    pub save_transcript: bool,
}

/// The call that made the engine ask the user: the turn ends on its question (the envelope loop's `ToolOutcome::Ask` arm).
struct Asked {
    question: String,
    call: Call,
    /// What the model called after it, in order: `Backlog::after_ask` keeps the acting ones behind the question.
    later: Vec<Call>,
}

/// Sets the flag when dropped, also while a panic unwinds: the watcher thread of a turn must never outlive the runner.
struct SetOnDrop<'a>(&'a AtomicBool);
impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}

/// The tools of one turn, served over the bridge. Calls arrive on the bridge thread, one at a time.
struct TurnTools {
    aether: Arc<Aether>,
    user: String,
    profile: Option<String>,
    delegation_only: Option<PathBuf>,
    budget: usize,
    extra_catalogs: String,
    sources: Mutex<response::Sources>,
    /// What `offer_options` collected: shown after the answer, never before.
    options: Mutex<Vec<String>>,
    /// The plan mode the last `tools/list` (or notification) was built for.
    listed_plan: AtomicBool,
    /// The turn's cancel flag, shared with the runner: set when a call asks, so the provider stops the CLI.
    cancel: Arc<AtomicBool>,
    /// The first call that asked. Once set, nothing else the model calls is dispatched.
    asked: Mutex<Option<Asked>>,
}

impl TurnTools {
    fn effect_free_tools() -> Vec<Value> {
        vec![
            json!({
                "name": OFFER_OPTIONS,
                "description": format!("Ofrece al usuario hasta {} alternativas cortas (máximo {} caracteres cada una, la que recomiendas primero) como botones junto a tu respuesta final. No hace nada por sí sola: se muestran cuando terminas de responder. Nunca ofrezcas un «sí» ni una confirmación: eso lo escribe el usuario.", protocol::MAX_OPTIONS, protocol::OPTION_CHARS),
                "inputSchema": {
                    "type": "object",
                    "properties": {"options": {"type": "array", "items": {"type": "string", "maxLength": protocol::OPTION_CHARS}, "maxItems": protocol::MAX_OPTIONS, "description": "Las alternativas, la recomendada primero"}},
                    "required": ["options"],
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
        let text = format!("Opciones registradas ({}): se mostrarán junto a tu respuesta final.", options.len());
        *self.options.lock().unwrap_or_else(|e| e.into_inner()) = options;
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
        if self.delegation_only.is_none() { self.aether.publish_tasks(tasks); }
        (text, false)
    }
}

impl mcp_rpc::ToolHost for TurnTools {
    fn tools(&self) -> Vec<Value> {
        let plan = self.aether.plan.load(Ordering::SeqCst);
        self.listed_plan.store(plan, Ordering::SeqCst);
        let mut tools = native_tools::tools_for(plan, &self.extra_catalogs);
        tools.extend(Self::effect_free_tools());
        tools
    }

    fn take_list_changed(&self) -> bool {
        let plan = self.aether.plan.load(Ordering::SeqCst);
        self.listed_plan.swap(plan, Ordering::SeqCst) != plan
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        // The turn ends on the question: what the model still calls is not run, only remembered for the backlog.
        if let Some(asked) = self.asked.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            if !matches!(name, OFFER_OPTIONS | PROPOSE_TASKS) { asked.later.push(Call { tool: name.to_owned(), args }); }
            return (WAITING_RESULT.to_owned(), true);
        }
        match name {
            OFFER_OPTIONS => return self.offer_options(&args),
            PROPOSE_TASKS => return self.propose_tasks(&args),
            _ => {}
        }
        // `dispatch_call` is the only gate (S8): plan mode, the delegation rule, mediation, the policy and the question.
        let call = Call { tool: name.to_owned(), args };
        // Rows the tool writes read `mcp`; the scope ends with this call, on this (bridge) thread only.
        let _transport = crate::persistence::transport_scope("mcp");
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        match self.aether.dispatch_call(&call, &self.user, self.profile.as_deref(), self.delegation_only.as_deref(), self.budget, Some(&mut sources)) {
            ToolOutcome::Result(text) => { let refused = text.starts_with("refused: "); (text, refused) }
            ToolOutcome::Ask(question) => {
                // `dispatch_call` already stored the `Pending` and showed the card. The turn is told to stop before the
                // model can read the result; the answer (a yes, or the phrase typed on the keyboard) is the user's.
                self.asked.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(Asked { question, call, later: Vec::new() });
                self.cancel.store(true, Ordering::SeqCst);
                (ASKED_RESULT.to_owned(), false)
            }
        }
    }
}

impl Aether {
    /// One turn answered with native tool calls (`NATIVE_WALL_CLOCK` to finish). `Err` with code `native_unavailable`
    /// means the turn did not start and the caller may answer it another way; any other outcome is an answer.
    pub(super) fn native_turn(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner) -> Result<String, AssistantError> {
        self.native_turn_within(input, runner, NATIVE_WALL_CLOCK)
    }

    fn native_turn_within(&self, input: &NativeInput<'_>, runner: &dyn NativeRunner, wall_clock: Duration) -> Result<String, AssistantError> {
        let unavailable = |why: String| AssistantError::new("native_unavailable", why);
        let Some(engine) = self.engine() else { return Err(unavailable("el motor no está listo para llamadas nativas".into())) };
        let exe = std::env::current_exe().map_err(|e| unavailable(format!("no encuentro el ejecutable de AETHER: {e}")))?;
        let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
        let cancel = Arc::new(AtomicBool::new(false));
        let host = Arc::new(TurnTools {
            aether: engine,
            user: input.user.to_owned(),
            profile: input.profile.map(str::to_owned),
            delegation_only: input.delegation_only.map(Path::to_path_buf),
            budget: context::TOOL_RESULT_BYTES.saturating_sub(128),
            extra_catalogs: input.extra_catalogs.to_owned(),
            sources: Mutex::new(response::Sources::default()),
            options: Mutex::new(Vec::new()),
            listed_plan: AtomicBool::new(self.plan.load(Ordering::SeqCst)),
            cancel: cancel.clone(),
            asked: Mutex::new(None),
        });
        let bridge_stop = Arc::new(AtomicBool::new(false));
        let bridge = mcp_bridge::serve(&label, &token, host.clone(), bridge_stop.clone())
            .map_err(|e| unavailable(format!("no pude abrir el puente MCP: {e}")))?;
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
        };
        let (done, timed_out) = (AtomicBool::new(false), AtomicBool::new(false));
        // Once a call asked, what the model says is discarded: the turn ends on the question.
        let streamed = |text: &str| {
            let asked = host.asked.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if input.save_transcript && !text.is_empty() && !asked { self.emit(AetherEvent::SayDelta { text: text.to_owned() }) }
        };
        let started = Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    if self.stop.load(Ordering::SeqCst) { cancel.store(true, Ordering::SeqCst); }
                    else if started.elapsed() >= wall_clock { timed_out.store(true, Ordering::SeqCst); cancel.store(true, Ordering::SeqCst); }
                    std::thread::sleep(WATCH_EVERY);
                }
            });
            let _done = SetOnDrop(&done);
            runner.run_native(&request, &cancel, &streamed)
        });
        // Whatever happened, the label is released before the turn answers.
        bridge_stop.store(true, Ordering::SeqCst);
        let _ = bridge.join();

        let sources = std::mem::take(&mut *host.sources.lock().unwrap_or_else(|e| e.into_inner()));
        let options = std::mem::take(&mut *host.options.lock().unwrap_or_else(|e| e.into_inner()));
        let finish = |text: &str| if input.delegation_only.is_some() { String::new() } else {
            self.publish_tasks(Vec::new());
            self.finish_turn(text, input.save_transcript)
        };
        let stopped_by_user = self.stop.load(Ordering::SeqCst);
        // The turn ends on the question exactly like the envelope loop's `Ask` arm. It wins over the runner's result (an
        // `Err("cancelled")` is our own stop), the wall clock and what the model said after. A stop of the user comes first:
        // `stop_all` already dropped the question, so nothing is left to wait for.
        let asked = host.asked.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|_| !stopped_by_user);
        if let Some(asked) = asked {
            if input.delegation_only.is_some() { return Ok(asked.question); }
            // What the model called after the question, and what the turn left, wait behind it instead of being dropped.
            self.keep_backlog(backlog::Backlog::after_ask(input.user, input.profile, &asked.call, &asked.later, &[], &[]));
            return Ok(self.finish_turn(&asked.question, input.save_transcript));
        }
        let ran_out = timed_out.load(Ordering::SeqCst) || matches!(&result, Err(e) if e.code == "timeout");
        match result {
            _ if stopped_by_user => Ok(finish(&self.stopped(&sources, false, false, "Me detuve.", "cancelado"))),
            Ok(answer) => {
                if input.delegation_only.is_some() { return Ok(String::new()); }
                let said = if answer.text.trim().is_empty() { "No tengo nada que decir sobre eso.".to_owned() } else { answer.text };
                let text = protocol::final_answer(&sources.finish(&said, false, false));
                self.publish_tasks(Vec::new());
                self.state("hablando");
                self.publish_turn_say(text.clone(), true, input.save_transcript);
                // What the answer leaves to the user to choose, right after the words it belongs to (chat-decision-selector S1b).
                if !options.is_empty() { self.emit(AetherEvent::Options { options }); }
                Ok(text)
            }
            Err(_) if ran_out && !sources.is_empty() => Ok(finish(&self.stopped(&sources, false, false, "Me quedé sin tiempo antes de concluir.", "tiempo agotado"))),
            Err(e) if e.code == "max_turns" && !sources.is_empty() => Ok(finish(&self.stopped(&sources, false, false, "Llegué al límite de pasos antes de concluir.", "límite de pasos"))),
            Err(e) if e.code == "cancelled" && !ran_out => Ok(finish(&self.stopped(&sources, false, false, "Me detuve.", "cancelado"))),
            Err(e) => {
                // Never just an apology: say why in plain words and what is visible right now.
                let why = if ran_out { "se agotó el tiempo sin que el modelo concluyera".to_owned() } else { e.message };
                let msg = super::fallback_say(&why, &self.assistant.events(), crate::collector::now_ms());
                Ok(finish(&sources.finish(&msg, false, false)))
            }
        }
    }
}

#[cfg(test)]
mod tests;
