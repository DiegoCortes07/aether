//! The live side of AETHER's panel (T16c; S22): the engine, its event stream and the one background turn.
//!
//! Threading. The UI thread never waits for a turn. Enter (`submit`) starts ONE `std::thread` that calls the engine's
//! `say` (blocking, up to six model calls) and reports its result through a channel. The engine's own events
//! (`AetherEvent`) arrive on the receiver the assembly built and are drained with `try_recv`, at most `MAX_PER_TICK` per
//! `poll` (the loop polls on every tick and after every key), so a burst cannot hold a frame. The result is only looked
//! at once the events are drained, so an answer is never shown after its own error.
//!
//! The message queue (aether-tui-terminal-manager S14). An Enter while a turn runs is not refused: the message (its
//! chips already expanded by the key machine, so the queued text is what will be sent) waits in `queue` with the radar
//! row it was typed under, and `poll` sends the oldest one through the very path of Enter (`send_now`) once no turn runs.
//! The queue lives here, not in the engine, whose `cancel_turn` drops whatever it still had to deliver: cancelling a
//! turn keeps the queue, whose next message then goes. A question waiting for its answer pauses it (`question_waits`),
//! so a queued line never answers a question; it goes on once the question is answered, cancelled or expired. Up on an
//! empty input takes the newest message back to be edited (`unqueue_last`, `keys` rule 19).
//!
//! The open question (S14). A `Confirm` is kept as `question` (its danger and its expiry), and once no turn runs `poll`
//! asks the engine whether it still holds it (`sync_question`): then the card's keys answer it (`question_keys`); past
//! its expiry the card says it expired and `asking` ends; an answered one is closed. While a turn runs nothing is
//! decided: the engine announces a question before it stores it.
//!
//! The selector (chat-decision-selector). What the buttons of the open selector do is decided here, never by the log
//! (`choices`): a card's follow `question_keys`; the options of an answer are offered only while no turn runs and no
//! question of Radar's waits, drawn or not, so a label the model wrote can never be what answers a confirmation.
//! `buttons` gives the loop the cells the last frame drew them on, and `choices_on_screen` what each digit chooses: only
//! a button that frame showed, so a digit chooses what a click could. A choice arrives like a typed line (`submit_input`);
//! `send_now` notes which button the words chose (`chosen_button`), so it stays lit, and every turn that starts
//! (`start`) closes the options that still waited.
//!
//! Cancelling. Explicit Ctrl+X calls the engine's `cancel_turn` while a turn runs, or while a confirmation waits for its answer (it
//! discards that question). The turn then ends by itself (its provider notices the stop flag) and its error, if any, is shown.
//!
//! Quitting. `shutdown` cancels a running turn and waits at most `QUIT_WAIT` for it to end. If it does not, the thread is
//! left to the process exit: it only owns the engine and a channel and never touches the terminal, so the terminal guard
//! restores the screen right after, as before. `Drop` runs the same shutdown, so a panic or an early return cannot leave a turn behind.
//!
//! Agent commands (aether-tui-terminal-manager S11). `/agents`, `/tail`, `/send`, `/stop`, `/new`, `/open`, `/mission`,
//! `/missions`, `/diff` and `/recommend` run on that same turn thread (they ask the terminal host, which may block) through
//! `Engine::direct`: AETHER's own tools with no model call, behind the confirmation and audit of the model's calls. They
//! are refused while a turn runs, but for `/agents`, `/send`, `/interrupt` and `/stop`, which run beside it (`aside.rs`).
//! A typed line waits in the queue, where the running turn may read it (`steering.rs`). What they print lands in the log as an `Entry::Output`; a question
//! arrives as the usual card and is answered by the user's next message. What only the loop can do (open a terminal view)
//! is left in `take_requests`. `/help` and `/status` answer at once, on the UI thread, from what is already known.
//!
//! Work control (S13). `/approve`, `/deny`, `/interrupt`, `/restart`, `/alerts`, `/worktrees`, `/project`, `/memory` and
//! `/profile` run on that same turn thread. `/profile <perfil>` sets the Gentle Shell profile `/new gentle-shell` (and a
//! `/restart` of Gentle Shell) takes for this run; it is never saved. `/watch <agente>` keeps a terminal in a list of
//! this panel: on each listing the host observation already makes (no thread of its own), `poll` posts one entry when a
//! watched agent ends, starts waiting for permission or goes idle after working, and leaves a `Request::Bell`.
//!
//! Conversations (S12). `/reset`, `/resume` and `/rename` run on that same turn thread against AETHER's conversations
//! (`conversation`); a switch replaces what is on screen with the new current conversation's turns.
//!
//! The `!` prefix (S14, `bang`). A line the user typed with a `!` first runs in the system shell on a thread of its own,
//! never the turn thread: it is no turn (`busy` stays false), it is never queued, said to the engine, stored or resent
//! by `/retry`, and it runs even while a turn does. Its output is an `Entry::Output` in the log. Only the loop starts one,
//! for the key machine's `Action::Shell`; Ctrl+C (`kill_shell`) and `shutdown` stop its whole process tree.
use crate::tui::assistant;
use crate::tui::commands;
use crate::tui::commands::conversation::Conv;
use crate::tui::commands::direct::Direct;
use crate::assistant::{models, vision};
use super::{Card, Entry, Log, Owner};
use crate::tui::keys::{Choice, Question, Scroll};
use std::collections::VecDeque;
use crate::tui::provider::{Launch, Picker};
use crate::tui::secret::Secret;
use crate::tui::theme;
use crate::deepseek_balance::{self, KeyStore};
use crate::persistence::AuditEntry;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use ratatui::text::Line;
use crate::aether::{self, AetherEvent};
use crate::aether::conversation::Conversation;
use crate::observer::backend::Backend;
use crate::persistence::AetherTurn;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod autonomy;
mod answers;
mod aside;
mod steering;
mod inspector;
mod integrations;
pub(in crate::tui) use inspector::InspectorMemory;
mod budget;
mod benchmarks;
mod bang;
mod computer_models;
mod conversation;
mod direct;
mod export;
mod find;
mod details;
mod pick;
mod mcp;
mod pipelines;
mod prompt;
mod visible_context;
mod running;
mod voice;
#[cfg(test)]
mod autonomy_tests;
#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod benchmarks_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod mcp_tests;
#[cfg(test)]
mod pipelines_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wake_tests;
mod watch;

/// How long the header's engine label and the model hint may go without being read again when nothing in the panel changed them.
const ENGINE_VIEW_EVERY: Duration = Duration::from_secs(5);
/// How long cached mission briefs and comparisons stay fresh before re-reading SQLite on idle ticks.
/// Local commands, turns, and mission events invalidate immediately so external writers (e.g. `night_worker`)
/// still appear within seconds while idle 250 ms ticks do zero SQLite queries.
const MISSION_CACHE_TTL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct MissionCache {
    roster: Option<(Instant, u64, (Vec<crate::persistence::MissionBrief>, Vec<crate::persistence::missions::MissionStage>))>,
    comparisons: Option<(Instant, Vec<crate::persistence::missions::MissionComparison>)>,
}

/// What the header and the `/model ` hint show, read once and kept: reading it costs a credential-store read and a few queries, which
/// a redraw (every key, every tick) must not pay. Refreshed where something can have changed it (see `Panel::refresh_engine_view`).
struct EngineView {
    label: Option<String>,
    choices: Vec<&'static str>,
    direct_api: bool,
    /// The levels the hint row of `/effort ` lists: the active model's, then `default`; empty when it has none.
    efforts: Vec<&'static str>,
    /// Whether the model that answers sees images, and who reads them when it does not.
    eyes: Option<crate::tui::attachments::Eyes>,
    at: Instant,
}

/// Events applied per `poll`.
pub(in crate::tui) const MAX_PER_TICK: usize = 64;
/// How long quitting waits for a cancelled turn.
pub(in crate::tui) const QUIT_WAIT: Duration = Duration::from_secs(2);

const BUSY_NOTE: &str = "AETHER sigue con el turno anterior: espera o pulsa Ctrl+X para cancelarlo";
const CANCELLING_NOTE: &str = "cancelando…";
/// Something that would start while a «para todo» is still stopping things.
const STOPPING_NOTE: &str = "Sigo deteniendo lo que había: repítelo en un momento.";
const QUESTION_CANCELLED_NOTE: &str = "confirmación cancelada";
const FORM_DROPPED_NOTE: &str = "preguntas descartadas";
/// Esc on the launch screen, also while its choice was being prepared.
const LAUNCH_CANCELLED: &str = "Inicio cancelado. No hice nada.";
/// The one note of the first run (aether-install-setup S4): no engine is ready yet.
const FIRST_RUN_SETUP: &str = "Aún no hay ningún proveedor listo. Escribe /setup para ver cómo configurarlo, o ejecuta `aether setup` en una terminal.";
const LOGIN_USAGE: &str = "Uso: /login openai (te dice cómo iniciar sesión en Codex)";
/// `/login openai`: Radar never starts a login; OpenAI answers with the user's own Codex session.
const LOGIN_OPENAI: &str = "OpenAI usa tu sesión de Codex: inicia sesión con `codex login` en otra terminal. Radar no inicia sesiones.";
const NO_MODEL_CHAT: &str = "Sin chat no hay modelo que cambiar.";
const EFFORT_USAGE: &str = "uso: /effort <nivel> (o /effort default)";
const EFFORT_NOT_SAVED: &str = "No se pudo guardar el esfuerzo; no se cambió nada.";
const MODEL_NOT_SAVED: &str = "No se pudo guardar el modelo; no se cambió nada.";
const LOCAL_MODEL_HINT: &str = "Escribe /model <nombre> (por ejemplo qwen3:4b).";
const PROVIDER_NOT_SAVED: &str = "No se pudo guardar el proveedor; no se cambió nada.";
const PAIR_NOT_SAVED: &str = "No se pudo guardar el proveedor y el modelo; no se cambió nada.";
const NO_PROVIDER_CHAT: &str = "Sin chat no hay ajustes que cambiar.";
const KEY_USAGE: &str = "Uso: /key (elige el proveedor en una lista) o /key deepseek | /key anthropic | /key openai | /key opencode-go";
/// Enter on an empty secret entry: it stays open, and says what it waits for.
const KEY_EMPTY: &str = "Escribe o pega la clave antes de Enter; Esc cancela. No se guardó nada.";
const KEY_REJECTED: &str = "La clave no tiene un formato válido; no se guardó nada.";
const KEY_NOT_SAVED: &str = "No se pudo guardar la clave; no se guardó nada.";

/// What a failed save says: the store's own fixed sentence when it is the «no secret service» one (Linux without a desktop, it names
/// the variable to export), otherwise the generic words. No other store error reaches the screen.
fn key_not_saved(store_error: String) -> String {
    if store_error.starts_with(deepseek_balance::NO_SERVICE_PREFIX) { store_error } else { KEY_NOT_SAVED.to_owned() }
}
const KEY_AUDIT_OPEN: &str = "No se pudo escribir el registro de auditoría; no se guardó nada.";
const NO_KEY_CHAT: &str = "Sin chat no hay dónde guardar la clave.";
const CLEAR_DONE: &str = "Conversación limpiada en pantalla; lo guardado sigue como contexto de AETHER.";
const CLEAR_BUSY: &str = "AETHER sigue con un turno o espera tu respuesta: termina o pulsa Ctrl+X antes de /clear.";
const CLEAR_USAGE: &str = "Uso: /clear (sin argumentos)";
const NO_CLEAR_CHAT: &str = "Sin chat no hay conversación que limpiar.";
/// Clearing the radar (`/clear`, `D`): nothing listed, or no database to keep the flag in.
const RADAR_EMPTY: &str = "El radar ya estaba vacío: no había nada que ocultar.";
const NO_CLEAR_RADAR: &str = "Sin la base de datos de Radar no puedo ocultar nada del radar.";

/// What clearing the radar says it did (`Panel::hide_radar`).
fn radar_note(done: &crate::aether::visibility::HideAll) -> String {
    if done.hidden == 0 && done.failed == 0 {
        return RADAR_EMPTY.to_owned();
    }
    let mut said = if done.hidden > 0 {
        let rows = if done.hidden == 1 { "1 fila".to_owned() } else { format!("{} filas", done.hidden) };
        format!("Oculté {rows} del radar: no borré nada ni detuve ningún proceso; /open o /unhide vuelven a mostrar la que elijas.")
    } else {
        String::new()
    };
    if done.failed > 0 {
        let why = done.why.as_deref().map(|w| format!(": {}", crate::assistant::clean(w, 120))).unwrap_or_default();
        let rows = if done.failed == 1 { "1 fila".to_owned() } else { format!("{} filas", done.failed) };
        if !said.is_empty() { said.push(' '); }
        said.push_str(&format!("No pude ocultar {rows}{why}."));
    }
    said
}
/// An engine without AETHER's tools (a fake) answering a command.
const NO_DIRECT: &str = "este chat no puede ejecutar comandos de agentes";
/// Why `h` shows nothing without AETHER: only its missions have a request to read back.
const NO_SENT: &str = "Sin AETHER no hay peticiones enviadas que ver: solo sus misiones tienen handoff.";
/// A typed write while a question waits for its answer.
const QUESTION_FIRST: &str = "Hay una pregunta pendiente: responde sí o no primero.";
/// The state a command's job starts in, before the tool reports one.
const STATE_COMMAND: &str = "actuando";
const KEY_ACTION: &str = "deepseek_key";
const NO_SESSION: &str = "Chat no disponible: esta sesión no tiene datos de Radar con los que armarlo.";
const DIED: &str = "AETHER se detuvo de forma inesperada";
const NOT_STARTED: &str = "no se pudo iniciar el turno";
const STATE_IDLE: &str = "reposo";
/// The state a turn starts in, before the engine reports one: the message was taken.
const STATE_HEARD: &str = "escuchando";
/// Shown in the chat's live row while a VM launch is prepared off the UI thread.
const STATE_CLOUD_PREP: &str = "preparando la máquina virtual…";
/// How long one frame of the live rows (a running turn, its tool row, a `!` line) lasts: the animations' frame
/// (`motion.rs`, 10 fps). While one of them is on screen the loop wakes for every frame.
const FRAME: Duration = crate::tui::motion::FRAME;
/// What the log puts before a message the user spoke, so a transcription reads differently from typed text.
pub(super) const VOICE_MARK: &str = "🎙 ";
const CLIPBOARD_NOTE_TTL: Duration = Duration::from_secs(3);

/// What the panel needs from AETHER; `aether::Aether` is the real one.
pub(in crate::tui) trait Engine: Send + Sync + 'static {
    fn alternative(&self, _answer: &str) -> Result<(String, String), String> {
        Err("Este motor no admite alternativas de texto.".into())
    }
    /// One whole turn; the error is the text to show.
    /// `session` is the Radar row the user has selected (full id), given to the model as context, never as a command.
    fn say(&self, text: &str, session: Option<&str>) -> Result<(), String>;
    /// A turn whose message was spoken (voice-windows D4): the engine then lets the voice answer only «no» to a question
    /// (`Aether::say_scoped` with `voice`). The panel itself never sends a spoken yes, phrase or option choice while a
    /// question waits (`refuse_spoken_approval`), so by voice you can ask and answer «no»; approving any confirmation
    /// needs the keyboard. Other engines hear the words.
    fn say_voice(&self, text: &str, session: Option<&str>) -> Result<(), String> { self.say(text, session) }
    fn say_with_origin(&self, text: &str, session: Option<&str>, _prompt_save: Option<&OnceLock<bool>>) -> Result<(), String> {
        self.say(text, session)
    }
    /// A turn whose message carries images (aether-documents-and-images S4): `images` are the files' paths, in the order of
    /// the `[Imagen #N]` markers in `text`. An engine that takes no images hears the words alone.
    fn say_with_images(&self, text: &str, _images: &[String], session: Option<&str>, prompt_save: Option<&OnceLock<bool>>) -> Result<(), String> {
        self.say_with_origin(text, session, prompt_save)
    }
    /// An explicit typed question about the chat frame, not an approval.
    fn say_about_view(&self, text: &str, session: Option<&str>, prompt_save: Option<&OnceLock<bool>>, _view: &aether::visible_context::ChatView) -> Result<(), String> {
        self.say_with_origin(text, session, prompt_save)
    }
    /// A typed question with optional images and visible UI context.
    fn say_with_images_and_view(&self, text: &str, images: &[String], session: Option<&str>, prompt_save: Option<&OnceLock<bool>>, view: &aether::visible_context::ChatView) -> Result<(), String> {
        if images.is_empty() {
            self.say_about_view(text, session, prompt_save, view)
        } else {
            self.say_with_images(text, images, session, prompt_save)
        }
    }
    fn cancel(&self);
    /// «Para todo»: stops the turn (`turn`: one ran when the user asked), the jobs and what goes on alone, and says what
    /// it stopped. Blocking. `None` for an engine that has nothing else to stop.
    fn stop_everything(&self, _turn: bool) -> Option<String> { None }
    /// `direct` for a command that does not wait for the running turn (`direct::goes_beside`).
    fn direct_beside(&self, call: &aether::protocol::Call) -> Result<aether::direct::Direct, String> { self.direct(call) }
    /// Whether the open question is of one of those: it is answered now, whatever the turn does.
    fn asks_beside(&self) -> bool { false }
    /// The typed answer to it, and what came of it.
    fn answer_beside(&self, _text: &str) -> Result<String, String> { Err(NO_DIRECT.to_owned()) }
    /// Typed words for the orders, which need no turn: what does what they ask and answers in the chat, which takes long enough
    /// not to be done by who draws. `None`: they are a message like any other.
    fn order_control(&self, _text: &str) -> Option<Box<dyn FnOnce() + Send>> { None }
    /// Called about once a second, and never by who draws: what the orders need of an open window.
    fn orders_tick(&self) {}
    /// Called as often, by the same thread: tells the chat what each of its jobs wrote last.
    fn tell_job_lines(&self) {}
    /// Leaves a line for the running turn to read between two of its calls; `None` when this engine's turns do not.
    fn steer(&self, _text: &str) -> Option<u64> { None }
    /// Takes it back. False: a turn already read it.
    fn unsteer(&self, _id: u64) -> bool { true }
    /// A directly typed, local process-control request. `None` means ordinary chat should continue.
    fn process_control(&self, _text: &str) -> Option<String> { None }
    /// A compact local-only status for supervised processes that are still alive.
    fn process_indicator(&self) -> Option<String> { None }
    /// Concise local explanation of the most recent web-search decision; never includes a query or credential.
    fn web_decision(&self) -> String { String::new() }
    /// Explicit application shutdown; ordinary conversation changes must not stop these processes.
    fn shutdown_processes(&self) {}
    fn live_memory(&self) -> Option<Arc<crate::persistence::Memory>> { None }
    fn ui_bridge(&self) -> Option<Arc<aether::visible_context::UiBridge>> { None }
    fn live_roots(&self) -> Vec<String> { Vec::new() }
    /// Trusted run-local worktree/source pairs; empty for engines without mission metadata.
    fn mission_project_groups(&self) -> Vec<(String, String)> { Vec::new() }
    /// Explicitly reserved mission pairs; text similarity never creates a comparison badge.
    fn mission_comparisons(&self) -> Vec<crate::persistence::missions::MissionComparison> { Vec::new() }
    /// The missions of this run that wait for the user (bandeja S2): failed, or with a branch ready to integrate. Read
    /// from memory; empty for engines without missions.
    fn inbox_missions(&self) -> Vec<aether::dispatch::tools::MissionNote> { Vec::new() }
    fn screen_waits(&self) -> Vec<aether::live_wait::Signal> { Vec::new() }
    fn stage_updates(&self) -> Option<crate::persistence::missions::StageUpdates> { None }
    /// Current integration progress, as a snapshot; `None` once that chat has no active integration.
    fn agent_integration_progress(&self) -> Option<Vec<aether::agent_integration::Step>> { None }
    /// Persisted, app-local Cloud Integration records. Read once per command, never during draw.
    fn cloud_projects(&self) -> Result<Vec<crate::aether::cloud::Project>, String> { Ok(Vec::new()) }
    /// What AETHER sent the agent of host terminal `hosted` or whose first prompt is `prompt` (`Aether::sent_request`).
    /// An engine without missions has none to show.
    fn sent_request(&self, _hosted: Option<&str>, _prompt: Option<&str>) -> Result<aether::SentRequest, String> { Err(NO_SENT.to_owned()) }
    fn cloud_handoff(&self, _tab: &aether::compute::CloudTab) -> Result<aether::SentRequest, String> { Err(NO_SENT.to_owned()) }
    /// One of AETHER's agent tools for a command, with no model call (S11; `Aether::run_direct`). Blocking: called on
    /// the turn thread. The default engine has none.
    fn direct(&self, _call: &aether::protocol::Call) -> Result<aether::direct::Direct, String> { Err(NO_DIRECT.to_owned()) }
    /// A direct, user-typed Compute command. It is separate from the model's tool dispatcher.
    fn compute_command(&self, _command: &str, _args: &str, _folder: Option<&str>) -> Result<String, String> {
        Err(NO_DIRECT.to_owned())
    }
    fn cloud_tabs(&self) -> Result<Vec<aether::compute::CloudTab>, String> { Ok(Vec::new()) }
    fn open_cloud_tab(&self, _tab: &aether::compute::CloudTab) -> Result<crate::terminal::protocol::SessionInfo, String> {
        Err(NO_DIRECT.into())
    }
    /// The exact host terminal id the user's word names (`/open`). Blocking.
    fn resolve_terminal(&self, _reference: &str) -> Result<String, String> { Err(NO_DIRECT.to_owned()) }
    /// `/open` of a terminal the user had hidden: shows it again and returns it; `None` when it was not hidden. Blocking.
    fn show_terminal(&self, _id: &str) -> Result<Option<crate::terminal::protocol::SessionInfo>, String> { Ok(None) }
    /// The agents the user hid or deleted, named with what `terminals` (the host's, already listed) and the store know.
    fn hidden_rows(&self, _terminals: &[crate::terminal::protocol::SessionInfo]) -> Vec<aether::visibility::HiddenRow> { Vec::new() }
    /// The folder of a radar row (`/new` without `@carpeta`). Blocking.
    fn session_folder(&self, _row: &str) -> Option<String> { None }
    /// When the open question expires (ms), if one is open (`/status`). Reads one slot.
    fn question_expires(&self) -> Option<u64> { None }
    /// The questions AETHER left to the user in this conversation, while they wait (`Aether::waiting_form`). Reads a slot.
    fn waiting_form(&self) -> Option<aether::questionnaire::Form> { None }
    /// One whole turn that goes on with the answers to the form `id`; `session` as in `say`. They authorize nothing.
    fn answer_form(&self, _id: u64, _replies: &[aether::questionnaire::Reply], _session: Option<&str>) -> Result<(), String> { Err(NO_DIRECT.into()) }
    /// Whether something the chat left running has news and nothing holds the model back (`Aether::wake_due`). Reads slots.
    fn wake_due(&self) -> bool { false }
    /// One whole turn that goes on with those news, with no message of the user's.
    fn wake(&self) -> Result<(), String> { Err(NO_DIRECT.into()) }
    fn launch_selection(&self) -> Option<aether::LaunchSelection> { None }
    fn reopen_launch_selection(&self, _id: &str) -> bool { false }
    fn launch_approval(&self) -> Option<aether::LaunchApproval> { None }
    fn choose_launch_model(&self, _id: &str, _model: &str) -> Result<aether::ChosenLaunch, String> { Err(NO_DIRECT.into()) }
    /// The profile, the model and the effort chosen together (a Gentle Shell launch): `None` keeps the request's own value, `Some("")` is none.
    fn choose_launch(&self, _id: &str, _model: &str, _effort: Option<&str>, _profile: Option<&str>) -> Result<aether::ChosenLaunch, String> { Err(NO_DIRECT.into()) }
    /// Engines without tab or mode support can only start their own agent in its normal mode.
    fn choose_launch_for(&self, id: &str, launch: &Launch) -> Result<aether::ChosenLaunch, String> {
        if launch.mode.is_some() || launch.program.as_deref().is_some_and(|p| self.launch_selection().is_none_or(|s| s.program != p)) { return Err(NO_DIRECT.into()); }
        match &launch.rest {
            Some((effort, profile)) => self.choose_launch(id, &launch.model, Some(effort), Some(profile)),
            None => self.choose_launch_model(id, &launch.model),
        }
    }
    /// Launches the selected VM agent, with its mode, if the picker showed everything this choice authorizes.
    fn choose_cloud_launch(&self, _id: &str, _launch: &Launch, _shown: bool) -> Result<String, String> { Err(NO_DIRECT.into()) }
    /// Starts a read-only VM pre-survey in the background once the user selects "Máquina virtual" in the launch picker.
    fn warm_cloud_launch(&self, _id: &str, _program: Option<&str>) {}
    /// Whether this conversation has an active guided VM login waiting for user code/callback input.
    fn cloud_auth_awaiting_input(&self) -> bool { false }
    /// Whether the active guided VM login accepts an empty submission (Enter-only prompt).
    fn cloud_auth_allows_empty_secret(&self) -> bool { false }
    /// Zero-leak chat intercept for active guided VM login sessions.
    fn cloud_auth_intercept_chat(&self, _text: &str) -> Option<Result<String, String>> { None }
    /// Sends a masked code/callback URL directly to the active VM login PTY without logging it.
    fn submit_cloud_auth_code(&self, _raw: &str) -> Result<String, String> { Err(NO_DIRECT.to_owned()) }
    /// Starts the launch `id` the user just chose on its screen, which said the risks `accepted`: that choice was the
    /// confirmation. One whole turn; `session` as in `say`.
    fn launch_chosen(&self, _id: &str, _accepted: &[String], _session: Option<&str>) -> Result<(), String> { Err(NO_DIRECT.into()) }
    fn cancel_launch_selection(&self, _id: &str) -> bool { false }
    /// The picker of selection `id` is on screen: keeps the request waiting for the user's choice.
    fn hold_launch_selection(&self, _id: &str) {}
    /// The characters of a message the engine reads now (`aether::user_chars`): a longer one is cut there, and the chat
    /// says so when it is sent. Reads the engine settings: called on the UI thread. `None`: the engine never cuts.
    fn message_chars(&self) -> Option<usize> { None }
    fn context_limits(&self) -> Option<(usize, usize, usize)> { None }
    fn last_chat_run(&self) -> Option<String> { None }
    /// The state each session's events last showed (`/watch`), in order; `None` when unknown. Reads memory only: called
    /// on the UI thread. The default engine knows none.
    fn session_states(&self, _sessions: &[String]) -> Vec<Option<&'static str>> { Vec::new() }
    /// The stored conversations, the most recently used first (S12 `/resume`). Blocking: the turn thread.
    fn conversations(&self) -> Result<Vec<Conversation>, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    fn related_conversations(&self, _id: &str) -> Result<Vec<aether::conversation::Branch>, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    fn fork_messages(&self) -> Result<Vec<AetherTurn>, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/reset`: a new conversation becomes the current one. Blocking.
    fn reset_conversation(&self) -> Result<Conversation, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/resume <n|id>`: that conversation becomes current; its last turns for the screen. Blocking.
    fn resume_conversation(&self, _reference: &str) -> Result<(Conversation, Vec<AetherTurn>), String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    fn fork_conversation(&self, _message_id: i64) -> Result<(Conversation, Vec<AetherTurn>), String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    fn clone_conversation(&self) -> Result<(Conversation, Vec<AetherTurn>), String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/rename <título>`. Blocking.
    fn rename_conversation(&self, _title: &str) -> Result<Conversation, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// The last turns of the current conversation (`Panel::show_current`). Reads the database.
    fn current_turns(&self) -> Vec<AetherTurn> { Vec::new() }
    /// `/undo`: deletes the last exchange of the current conversation and returns its lines. Blocking.
    fn undo_exchange(&self) -> Result<Vec<AetherTurn>, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/undo` with any restored checkpoint files.
    fn undo_exchange_with_files(&self) -> Result<aether::conversation::UndoneExchange, String> {
        self.undo_exchange().map(|turns| aether::conversation::UndoneExchange { turns, restored_files: Vec::new() })
    }
    /// The current conversation (`/context`). One database read: called on the UI thread, like `/status`'s reads.
    fn conversation(&self) -> Result<Conversation, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/compact`: one model call, then a new conversation that starts with the summary. Blocking (the model).
    fn compact_conversation(&self) -> Result<aether::conversation::Compacted, String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// `/export`: the current conversation and every turn it keeps. Blocking.
    fn export_conversation(&self) -> Result<(Conversation, Vec<AetherTurn>), String> { Err(conversation::NO_CONVERSATIONS.to_owned()) }
    /// Whether bounded micro-edits (`/edits`) are active.
    fn current_turn_tools(&self) -> Result<Vec<crate::persistence::autonomy_tools::TurnTool>, String> { Ok(Vec::new()) }
    fn pending_console_diff(&self, _session: &str, _terminals: &[crate::terminal::protocol::SessionInfo]) -> Result<Option<String>, String> { Ok(None) }
    fn edits_enabled(&self) -> bool { false }
    /// `/mcp`: the configured MCP servers and their state; `None` for engines without MCP. Starts nothing.
    fn mcp_overview(&self) -> Option<aether::McpOverview> { None }
    /// `/mcp enable|disable <nombre>`: the user's own command, persisted in `mcp-servers.json`.
    fn mcp_set_enabled(&self, _server: &str, _on: bool) -> Result<String, String> { Err(NO_DIRECT.to_owned()) }
    /// `/mcp restart <nombre>`: the tools it lists, or why it failed.
    fn mcp_restart(&self, _server: &str) -> Result<Vec<String>, String> { Err(NO_DIRECT.to_owned()) }
    /// The panel is closing: every MCP child ends now.
    fn mcp_shutdown(&self) {}
    /// Enables or disables bounded micro-edits (`/edits on|off`).
    fn set_edits_enabled(&self, _on: bool) -> Result<(), String> { Err(NO_DIRECT.to_owned()) }
    /// Whether the optional AI synthesis of the chat memory is on (`/synthesis`); `None` without a saved memory.
    fn memory_synthesis(&self) -> Option<bool> { None }
    /// `/synthesis on|off`: persists the setting that authorizes the auxiliary provider call.
    fn set_memory_synthesis(&self, _on: bool) -> Result<(), String> { Err(NO_DIRECT.to_owned()) }
    /// Concise autonomy line for `/status` when `/edits` is active; `None` when off.
    fn autonomy_status_line(&self, _session: Option<&str>, _terminals: &[crate::terminal::protocol::SessionInfo]) -> Option<String> { None }
    /// How free the chat is right now, as its gates answer (`aether/freedom.rs`).
    fn freedom(&self, _session: Option<&str>, _terminals: &[crate::terminal::protocol::SessionInfo]) -> Option<String> { None }
}

impl Engine for aether::Aether {
    fn alternative(&self, answer: &str) -> Result<(String, String), String> {
        self.regenerate_text(answer)
    }
    fn live_memory(&self) -> Option<Arc<crate::persistence::Memory>> { self.live_memory() }
    fn ui_bridge(&self) -> Option<Arc<aether::visible_context::UiBridge>> { Some(self.ui_bridge()) }
    fn live_roots(&self) -> Vec<String> { self.roots() }
    fn say(&self, text: &str, session: Option<&str>) -> Result<(), String> {
        aether::Aether::say_scoped(self, text, false, session).map(drop).map_err(|e| e.message)
    }
    fn say_voice(&self, text: &str, session: Option<&str>) -> Result<(), String> {
        aether::Aether::say_scoped(self, text, true, session).map(drop).map_err(|e| e.message)
    }
    fn say_with_origin(&self, text: &str, session: Option<&str>, prompt_save: Option<&OnceLock<bool>>) -> Result<(), String> {
        self.say_scoped_with_origin(text, false, session, prompt_save).map(drop).map_err(|e| e.message)
    }
    fn say_with_images(&self, text: &str, images: &[String], session: Option<&str>, prompt_save: Option<&OnceLock<bool>>) -> Result<(), String> {
        aether::Aether::say_with_images(self, text, images, false, session, prompt_save).map(drop).map_err(|e| e.message)
    }
    fn say_about_view(&self, text: &str, session: Option<&str>, prompt_save: Option<&OnceLock<bool>>, view: &aether::visible_context::ChatView) -> Result<(), String> {
        self.say_with_visible_context(text, &[], false, session, prompt_save, Some(view)).map(drop).map_err(|e| e.message)
    }
    fn say_with_images_and_view(&self, text: &str, images: &[String], session: Option<&str>, prompt_save: Option<&OnceLock<bool>>, view: &aether::visible_context::ChatView) -> Result<(), String> {
        self.say_with_visible_context(text, images, false, session, prompt_save, Some(view)).map(drop).map_err(|e| e.message)
    }
    fn message_chars(&self) -> Option<usize> {
        Some(aether::Aether::message_chars(self))
    }
    fn context_limits(&self) -> Option<(usize, usize, usize)> {
        Some(aether::Aether::context_limits(self))
    }
    fn last_chat_run(&self) -> Option<String> { aether::Aether::last_chat_run(self) }
    fn cancel(&self) {
        let _ = self.cancel_turn();
    }
    fn stop_everything(&self, turn: bool) -> Option<String> { Some(aether::Aether::stop_everything(self, turn)) }
    fn process_control(&self, text: &str) -> Option<String> { aether::Aether::process_control(self, text) }
    fn process_indicator(&self) -> Option<String> { aether::Aether::process_indicator(self) }
    fn web_decision(&self) -> String { aether::Aether::web_decision(self) }
    fn shutdown_processes(&self) { aether::Aether::shutdown_processes(self); }
    fn mission_project_groups(&self) -> Vec<(String, String)> {
        aether::Aether::mission_project_groups(self)
    }
    fn mission_comparisons(&self) -> Vec<crate::persistence::missions::MissionComparison> {
        self.live_memory().map_or_else(Vec::new, |memory| memory.mission_comparisons())
    }
    fn inbox_missions(&self) -> Vec<aether::dispatch::tools::MissionNote> { aether::Aether::inbox_missions(self) }
    fn screen_waits(&self) -> Vec<aether::live_wait::Signal> { aether::Aether::screen_waits(self) }
    fn stage_updates(&self) -> Option<crate::persistence::missions::StageUpdates> { Some(aether::Aether::stage_updates(self)) }
    fn agent_integration_progress(&self) -> Option<Vec<aether::agent_integration::Step>> { self.agent_integration_progress() }
    fn cloud_projects(&self) -> Result<Vec<crate::aether::cloud::Project>, String> { aether::Aether::cloud_projects(self) }
    fn sent_request(&self, hosted: Option<&str>, prompt: Option<&str>) -> Result<aether::SentRequest, String> { aether::Aether::sent_request(self, hosted, prompt) }
    fn cloud_handoff(&self, tab: &aether::compute::CloudTab) -> Result<aether::SentRequest, String> { aether::Aether::cloud_handoff(self, tab) }
    fn direct(&self, call: &aether::protocol::Call) -> Result<aether::direct::Direct, String> {
        self.run_direct(call)
    }
    fn direct_beside(&self, call: &aether::protocol::Call) -> Result<aether::direct::Direct, String> { self.run_beside(call) }
    fn order_control(&self, text: &str) -> Option<Box<dyn FnOnce() + Send>> { aether::Aether::order_control(self, text) }
    fn orders_tick(&self) { aether::Aether::orders_tick(self); }
    fn tell_job_lines(&self) { aether::Aether::tell_job_lines(self); }
    fn steer(&self, text: &str) -> Option<u64> { aether::Aether::steer(self, text) }
    fn unsteer(&self, id: u64) -> bool { aether::Aether::unsteer(self, id) }
    fn asks_beside(&self) -> bool { aether::Aether::asks_beside(self) }
    fn answer_beside(&self, text: &str) -> Result<String, String> { aether::Aether::answer_beside(self, text) }
    fn compute_command(&self, command: &str, args: &str, folder: Option<&str>) -> Result<String, String> {
        aether::Aether::compute_command(self, command, args, folder)
    }
    fn cloud_tabs(&self) -> Result<Vec<aether::compute::CloudTab>, String> { self.cloud_tabs() }
    fn open_cloud_tab(&self, tab: &aether::compute::CloudTab) -> Result<crate::terminal::protocol::SessionInfo, String> {
        self.open_cloud_tab(tab)
    }
    fn resolve_terminal(&self, reference: &str) -> Result<String, String> {
        aether::Aether::resolve_terminal(self, reference)
    }
    fn show_terminal(&self, id: &str) -> Result<Option<crate::terminal::protocol::SessionInfo>, String> {
        aether::Aether::show_terminal(self, id)
    }
    fn hidden_rows(&self, terminals: &[crate::terminal::protocol::SessionInfo]) -> Vec<aether::visibility::HiddenRow> {
        aether::Aether::hidden_rows(self, terminals)
    }
    fn session_folder(&self, row: &str) -> Option<String> {
        aether::Aether::session_folder(self, row)
    }
    fn question_expires(&self) -> Option<u64> {
        aether::Aether::question_expires(self)
    }
    fn waiting_form(&self) -> Option<aether::questionnaire::Form> { aether::Aether::waiting_form(self) }
    fn answer_form(&self, id: u64, replies: &[aether::questionnaire::Reply], session: Option<&str>) -> Result<(), String> {
        aether::Aether::answer_form(self, id, replies, session, None).map(drop).map_err(|e| e.message)
    }
    fn wake_due(&self) -> bool { aether::Aether::wake_due(self) }
    fn wake(&self) -> Result<(), String> { aether::Aether::wake(self).map(drop).map_err(|e| e.message) }
    fn launch_selection(&self) -> Option<aether::LaunchSelection> { aether::Aether::launch_selection(self) }
    fn reopen_launch_selection(&self, id: &str) -> bool { aether::Aether::reopen_launch_selection(self, id) }
    fn launch_approval(&self) -> Option<aether::LaunchApproval> { aether::Aether::launch_approval(self) }
    fn choose_launch_model(&self, id: &str, model: &str) -> Result<aether::ChosenLaunch, String> { aether::Aether::choose_launch_model(self, id, model) }
    fn choose_launch_for(&self, id: &str, launch: &Launch) -> Result<aether::ChosenLaunch, String> {
        let (effort, profile) = launch.effort_profile();
        aether::Aether::choose_launch_with_mode(self, id, launch.program.as_deref(), &launch.model, effort, profile, launch.mode)
    }
    fn choose_cloud_launch(&self, id: &str, launch: &Launch, shown: bool) -> Result<String, String> {
        let (effort, profile) = launch.effort_profile();
        aether::Aether::choose_cloud_launch_with_mode(self, id, launch.program.as_deref(), &launch.model, effort, profile, launch.mode, shown)
    }
    fn warm_cloud_launch(&self, id: &str, program: Option<&str>) {
        aether::Aether::warm_cloud_launch(self, id, program);
    }
    fn cloud_auth_awaiting_input(&self) -> bool {
        aether::Aether::cloud_auth_awaiting_input(self)
    }
    fn cloud_auth_allows_empty_secret(&self) -> bool {
        aether::Aether::cloud_auth_allows_empty_secret(self)
    }
    fn cloud_auth_intercept_chat(&self, text: &str) -> Option<Result<String, String>> {
        aether::Aether::cloud_auth_intercept_chat(self, text)
    }
    fn submit_cloud_auth_code(&self, raw: &str) -> Result<String, String> {
        aether::Aether::submit_cloud_auth_code(self, raw)
    }
    fn choose_launch(&self, id: &str, model: &str, effort: Option<&str>, profile: Option<&str>) -> Result<aether::ChosenLaunch, String> { aether::Aether::choose_launch(self, id, model, effort, profile) }
    fn launch_chosen(&self, id: &str, accepted: &[String], session: Option<&str>) -> Result<(), String> {
        aether::Aether::launch_chosen(self, id, accepted, session).map(drop).map_err(|e| e.message)
    }
    fn cancel_launch_selection(&self, id: &str) -> bool { aether::Aether::cancel_launch_selection(self, id) }
    fn hold_launch_selection(&self, id: &str) { aether::Aether::hold_launch_selection(self, id) }
    fn session_states(&self, sessions: &[String]) -> Vec<Option<&'static str>> {
        aether::Aether::session_states(self, sessions)
    }
    fn conversations(&self) -> Result<Vec<Conversation>, String> {
        aether::Aether::conversations(self)
    }
    fn fork_messages(&self) -> Result<Vec<AetherTurn>, String> {
        aether::Aether::fork_messages(self)
    }
    fn related_conversations(&self, id: &str) -> Result<Vec<aether::conversation::Branch>, String> {
        aether::Aether::related_conversations(self, id)
    }
    fn reset_conversation(&self) -> Result<Conversation, String> {
        self.new_conversation()
    }
    fn resume_conversation(&self, reference: &str) -> Result<(Conversation, Vec<AetherTurn>), String> {
        aether::Aether::resume_conversation(self, reference)
    }
    fn fork_conversation(&self, message_id: i64) -> Result<(Conversation, Vec<AetherTurn>), String> {
        aether::Aether::fork_conversation(self, message_id)
    }
    fn clone_conversation(&self) -> Result<(Conversation, Vec<AetherTurn>), String> {
        aether::Aether::clone_conversation(self)
    }
    fn rename_conversation(&self, title: &str) -> Result<Conversation, String> {
        aether::Aether::rename_conversation(self, title)
    }
    fn current_turns(&self) -> Vec<AetherTurn> {
        self.history()
    }
    fn undo_exchange(&self) -> Result<Vec<AetherTurn>, String> {
        aether::Aether::undo_exchange(self)
    }
    fn undo_exchange_with_files(&self) -> Result<aether::conversation::UndoneExchange, String> {
        aether::Aether::undo_exchange_with_files(self)
    }
    fn edits_enabled(&self) -> bool {
        aether::Aether::edits_enabled(self)
    }
    fn mcp_overview(&self) -> Option<aether::McpOverview> { Some(aether::Aether::mcp_overview(self)) }
    fn mcp_set_enabled(&self, server: &str, on: bool) -> Result<String, String> { aether::Aether::mcp_set_enabled(self, server, on) }
    fn mcp_restart(&self, server: &str) -> Result<Vec<String>, String> { aether::Aether::mcp_restart(self, server) }
    fn mcp_shutdown(&self) { aether::Aether::mcp_shutdown(self) }
    fn current_turn_tools(&self) -> Result<Vec<crate::persistence::autonomy_tools::TurnTool>, String> {
        aether::Aether::current_turn_tools(self)
    }
    fn pending_console_diff(&self, session: &str, terminals: &[crate::terminal::protocol::SessionInfo]) -> Result<Option<String>, String> {
        aether::Aether::pending_console_diff(self, session, terminals)
    }
    fn set_edits_enabled(&self, on: bool) -> Result<(), String> {
        aether::Aether::set_edits_enabled(self, on).map(drop)
    }
    fn memory_synthesis(&self) -> Option<bool> { aether::Aether::memory_synthesis(self) }
    fn set_memory_synthesis(&self, on: bool) -> Result<(), String> { aether::Aether::set_memory_synthesis(self, on) }
    fn autonomy_status_line(&self, session: Option<&str>, terminals: &[crate::terminal::protocol::SessionInfo]) -> Option<String> {
        aether::Aether::autonomy_status_line(self, session, terminals)
    }
    fn freedom(&self, session: Option<&str>, terminals: &[crate::terminal::protocol::SessionInfo]) -> Option<String> {
        aether::Aether::freedom(self, session, terminals)
    }
    fn conversation(&self) -> Result<Conversation, String> {
        self.current_conversation()
    }
    fn compact_conversation(&self) -> Result<aether::conversation::Compacted, String> {
        aether::Aether::compact_conversation(self)
    }
    fn export_conversation(&self) -> Result<(Conversation, Vec<AetherTurn>), String> {
        self.conversation_export()
    }
}

/// What a command asks of the loop, which owns the screen (S11). Taken with `Panel::take_requests` after `poll`.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::tui) enum Request {
    /// `/open <agente>`: show this host terminal (its exact id, without `t-`) in the terminal view. Nothing was written to it.
    OpenTerminal(String),
    /// `/open` of a terminal the user had hidden, which that command just showed again.
    OpenShown(Box<crate::terminal::protocol::SessionInfo>),
    /// Observe only the visible host screen of this exact terminal id.
    ObserveTerminal(String),
    OpenIntegratorPrompt(Box<crate::terminal::protocol::SessionInfo>),
    /// `/watch` (S13): a watched agent ended, started waiting for permission or went idle after working; its entry is
    /// already in the log. The loop rings the terminal bell. Nothing was written to any terminal.
    Bell,
    /// `/copy` (S12): put this text on the clipboard (native, or OSC 52 where there is none). The note already says what
    /// is being copied; the loop may report the outcome with `Panel::tell`. Nothing else was done.
    Copy(String),
    /// `/prompt <nombre>` (S14): put this saved prompt's text into the input, to be edited; nothing was sent.
    Fill(String),
}

/// What a finished job changes in the panel itself (S13).
#[derive(Debug)]
enum Effect {
    Alternative(String, String),
    /// `/watch <agente>`: watch this host terminal (its exact id, without `t-`).
    Watch(String),
    /// `/profile <perfil>`: the Gentle Shell profile of `/new gentle-shell` for the rest of this run.
    Profile(String),
    /// S12 `/reset`, `/resume`: the current conversation changed; the screen shows these turns of it instead.
    Switched(Vec<AetherTurn>),
    /// Only a successful /compact creates a new conversation from a summary.
    Compacted(Vec<AetherTurn>),
    /// S12 `/undo`: these stored lines were deleted (the user's first) and any restored files; the screen drops them too.
    Undone(Vec<AetherTurn>, Vec<std::path::PathBuf>),
}

/// What a finished background job leaves besides its events: a readable entry, a request for the loop, a note.
#[derive(Debug, Default)]
struct Finished {
    output: Option<(String, String)>,
    request: Option<Request>,
    note: Option<String>,
    effect: Option<Effect>,
    /// What the user just chose in the launch picker, shown in the conversation as its «Elección de inicio» card, and the
    /// launch it is of, which then starts by itself.
    chosen: Option<(aether::ChosenLaunch, Picked)>,
}

/// A launch chosen on its screen and not started yet: its id and the risks that screen said; `None` when it had no room for
/// everything that launching settles.
#[derive(Debug)]
struct Picked {
    id: String,
    accepted: Option<Vec<String>>,
}

/// Choice pressed in a launch picker that opened early while the originating turn was finishing CLI teardown;
/// dispatched immediately in `finish_turn` so the user's Enter is never dropped.
#[derive(Debug)]
enum PendingChoice {
    Local { id: String, launch: Launch, accepted: Option<Vec<String>> },
    Cloud { id: String, launch: Launch, shown: bool },
}

impl PendingChoice {
    fn matches_id(&self, id: &str) -> bool {
        match self {
            Self::Local { id: own, .. } | Self::Cloud { id: own, .. } => own == id,
        }
    }
}

/// The view before the first draw tells the real one.
const DEFAULT_VIEW: (usize, usize) = (80, 20);
/// Rows a `Ctrl+↑`/`Ctrl+↓` moves.
const LINE_STEP: usize = 3;

/// What `submit` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Submit {
    Sent,
    /// A turn is running: the message waits in the queue and goes once the turns before it end (S14).
    Queued,
    /// There is no chat: refused.
    Unavailable,
    /// Longer than the engine reads: said, and back in the input. Sent again as it is, it goes.
    TooLong,
    /// Blank text.
    Empty,
}

/// What a running turn shows on its live row (`chat::render`): the last state the engine announced, the animation frame
/// and the seconds since Enter. All of it is measured here; none of it comes from the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Activity {
    pub(super) step: Option<aether::EngineStep>,
    pub(in crate::tui) state: &'static str,
    pub(in crate::tui) frame: usize,
    pub(in crate::tui) secs: u64,
    /// Cancellation was requested and the turn has not ended yet.
    pub(in crate::tui) cancelling: bool,
    /// Who works during a long wait of a turn that says nothing of its steps, never the provider's internal reasoning.
    pub(in crate::tui) progress: Option<String>,
}

/// The wait of a running turn for its model: who it is, how long ago it was asked and, once it gave a sign of working on
/// it, how long ago the last one was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wait {
    pub(super) model: Option<String>,
    pub(super) asked: Duration,
    pub(super) heard: Option<Duration>,
}

fn long_wait_progress(elapsed: Duration, engine: Option<&str>) -> Option<String> {
    (elapsed >= Duration::from_secs(15)).then(|| format!("{} · esperando respuesta", engine.unwrap_or("Aether")))
}

/// A message Enter queued while a turn ran (S14): the text as it will be sent and the radar row it was typed under.
#[derive(Debug)]
struct Queued {
    text: String,
    /// The option it picks among those on the screen when Enter sent it, word for word. A turn that opened by itself leaves
    /// them there while it runs, and may end with others.
    choice: Option<String>,
    view: Option<aether::visible_context::ChatView>,
    /// The paths of the images the message carries (`Engine::say_with_images`).
    images: Vec<String>,
    session: Option<String>,
    prompt_save: Option<Arc<OnceLock<bool>>>,
    /// The message was spoken: it goes to the engine as voice (`Engine::say_voice`).
    voice: bool,
    /// The running turn may read it before it ends (`steering.rs`): under which name.
    offered: Option<u64>,
    /// What the user typed of it, when they pasted or quoted the rest.
    written: Option<String>,
}

/// The newest question a `Confirm` announced (S14): whether it is dangerous, when it was asked and when it expires (ms
/// since the epoch).
#[derive(Clone, Copy, Debug)]
struct Asked {
    step: Option<aether::EngineStep>,
    danger: bool,
    asked_at: u64,
    expires_at: u64,
}

/// What the live row of an open question says (chat-design-proposals, proposal 8): how long it still waits for the
/// user. Only the picture of it: whether the question expired is the engine's to say (`question_expires`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Waiting {
    /// Whole seconds left, the started one included, as the Bandeja counts them; none for a question without a deadline
    /// worth counting.
    pub(in crate::tui) left: Option<u64>,
    /// How much of its time is left, in the cells of a bar of `Waiting::BAR`.
    pub(in crate::tui) lit: usize,
}

impl Waiting {
    /// Cells of the bar that empties beside the seconds.
    pub(in crate::tui) const BAR: usize = 10;
    /// The longest wait that is counted: only short, finite deadlines have a countdown.
    const LONGEST_MS: u64 = 60 * 60 * 1000;

    /// The question asked at `asked_at` that expires at `expires_at`, seen at `now` (ms since the epoch).
    fn at(asked_at: u64, expires_at: u64, now: u64) -> Waiting {
        if expires_at == crate::assistant::actions::NO_DEADLINE { return Waiting { left: None, lit: 0 }; }
        let total = expires_at.saturating_sub(asked_at);
        if total == 0 || total > Self::LONGEST_MS { return Waiting { left: None, lit: 0 }; }
        let left = expires_at.saturating_sub(now).min(total).div_ceil(1000);
        Waiting { left: Some(left), lit: (left as usize * Self::BAR).div_ceil(total.div_ceil(1000) as usize).min(Self::BAR) }
    }
}

struct Turn {
    step: Option<aether::EngineStep>,
    /// Display only: the provider's stream or an actual tool result may
    /// arrive without a new global state event.
    phase: &'static str,
    /// Only the latest fixed category, never a tool argument or raw diagnostic.
    dispatch_refusal: Option<&'static str>,
    /// A concrete stop event retained until the turn's final answer is in the log.
    stop_reason: Option<aether::TurnStopReason>,
    /// It sends a message `/retry` would send again: not a command's job nor the answer to a question.
    resendable: bool,
    /// It only prepares the launch chosen on its screen, which stays open until it ends (`choosing_launch`).
    choosing: bool,
    /// Selection id already pending before this turn started, so `sync_launch_picker` distinguishes a new selection
    /// staged by this turn (may open immediately) from an older selection waiting to be cleared by this turn.
    pre_selection: Option<String>,
    /// Nobody asked for it (`Panel::wake`): the note of the user's last command is not about it, and stays.
    alone: bool,
    /// The radar row its message was typed under.
    session: Option<String>,
    handle: JoinHandle<()>,
    /// When Enter started it: the clock of the live row.
    started: Instant,
    /// The engine this turn runs on, as the header said when it started: the backend pins it for the whole turn, so a
    /// provider picked meanwhile is for the next turn and never relabels this one. A fallback hop puts the engine that
    /// answered here.
    engine_label: Option<String>,
    /// Its model, as a person knows it.
    model: Option<String>,
    /// Since when the turn waits for that model: its first step, or the last result it was given. `None` before, and once
    /// AETHER has the answer.
    asked: Option<Instant>,
    /// The last sign the model gave (`ConsoleMessage::Heard`).
    heard: Option<Instant>,
    done: Receiver<Result<Finished, String>>,
    /// The result once read (`Some(None)`: the thread died without one); read before the events are drained.
    result: Option<Option<Result<Finished, String>>>,
    /// The message was spoken: its final answer is read aloud and its end is told to the voice.
    voice: bool,
    /// The call to the keyboard of a confirmation this voice turn asked, held to open the final answer (or to be spoken
    /// alone when the turn ends without one).
    call: RefCell<Option<String>>,
}

type RenderKey = (usize, Option<crate::tui::interface::Interface>);
type RenderedEntry = (RenderKey, Rc<Vec<Line<'static>>>, super::Noted);

/// Two-slot MRU cache of the laid-out transcript so toggling between two pane widths
/// (e.g. terminal attach/detach or zoom) avoids relayout thrashing on every switch.
#[derive(Default)]
struct RenderedCache {
    slots: [Option<RenderedEntry>; 2],
}

impl RenderedCache {
    fn is_populated(&self) -> bool {
        self.slots[0].is_some()
    }

    fn as_ref(&self) -> Option<&RenderedEntry> {
        self.slots[0].as_ref()
    }

    fn get(&self, key: RenderKey) -> Option<&RenderedEntry> {
        if self.slots[0].as_ref().is_some_and(|e| e.0 == key) {
            return self.slots[0].as_ref();
        }
        if self.slots[1].as_ref().is_some_and(|e| e.0 == key) {
            return self.slots[1].as_ref();
        }
        None
    }

    fn get_or_insert(
        &mut self,
        key: RenderKey,
        build: impl FnOnce(bool) -> (Vec<Line<'static>>, super::Noted),
    ) -> &RenderedEntry {
        if self.slots[0].as_ref().is_some_and(|e| e.0 == key) {
            return self.slots[0].as_ref().unwrap();
        }
        if self.slots[1].as_ref().is_some_and(|e| e.0 == key) {
            self.slots.swap(0, 1);
            return self.slots[0].as_ref().unwrap();
        }
        let had_prior = self.slots[0].is_some();
        let (rows, noted) = build(had_prior);
        self.slots[1] = self.slots[0].take();
        self.slots[0] = Some((key, Rc::new(rows), noted));
        self.slots[0].as_ref().unwrap()
    }
}

pub(in crate::tui) struct Panel {
    origins: answers::Origins,
    pub(in crate::tui) merges: super::merge::Strip,
    pub(in crate::tui) orders: super::orders::List,
    /// What was left running, over the composer.
    dock: super::dock::Dock,
    /// Fallback ticker for `tell_job_lines()` when SQLite live memory is unavailable (`watch_orders`).
    job_lines_watcher: Option<std::sync::mpsc::Sender<()>>,
    log: Log,
    /// What arrived while it was looked at and still settles: since when, and the frame it is drawn at. One of a kind.
    arrivals: Vec<(super::Arrival, Instant, usize)>,
    pub(in crate::tui) live_test: super::super::live_test_view::Viewer,
    /// The whole conversation as drawn at up to two recent `(width, design)` pairs (`rendered_rows`), and where the
    /// buttons of its open selector (`buttons`) and its newest entries (`newest`) are in it; invalidated when the log changes.
    rendered: RefCell<RenderedCache>,
    selection_held: Cell<bool>,
    host: Option<assistant::HostObservation>,
    live_hidden: Option<crate::persistence::Hidden>,
    engine: Option<Arc<dyn Engine>>,
    events: Option<ReadEvent>,
    turn: Option<Turn>,
    state: &'static str,
    memory_state: &'static str,
    note: Option<String>,
    note_expires: Option<(Instant, String)>,
    /// The frame of the live row the next draw shows (`animate`); 0 when a turn starts.
    frame: usize,
    /// Explicit cancellation was requested and the turn has not ended yet.
    cancelling: bool,
    /// A confirmation was shown and no message has answered it since.
    asking: bool,
    /// Rows between the view and the newest row (0: pinned to the bottom). Clamped when drawn, so a `Cell`.
    scroll: Cell<usize>,
    /// The text area of the last draw (columns, rows): what the scroll limits and a page are measured in.
    view: Cell<(usize, usize)>,
    /// `Log::pushed` when the view left the bottom; what arrived since is `unseen`.
    mark: usize,
    /// Where `/key deepseek` writes (the OS credential store, or a fake in the tests); `None` without a chat.
    keys: Option<deepseek_balance::Service>,
    /// Keeps the assembly alive (its engine, assistant and database); `None` for fakes.
    _backend: Option<Backend>,
    /// The cached header label and model choices (T3, S11).
    view_cache: EngineView,
    /// What commands asked of the loop since it last took them (`take_requests`).
    requests: Vec<Request>,
    /// The terminals `/watch` keeps an eye on in this run.
    watch: watch::Watch,
    /// The Gentle Shell profile `/profile` chose for this run (never saved).
    profile: Option<String>,
    /// The last message the user sent in the current conversation (`/retry`), never an answer to a question; forgotten
    /// when the conversation changes.
    last_submitted: Option<String>,
    /// The message the user was told is longer than the engine reads, still not sent.
    long_told: Option<String>,
    /// The paths of the images `last_submitted` carried, which `/retry` sends again with it.
    last_images: Vec<String>,
    /// What was typed of it, when the rest was pasted or quoted.
    last_written: Option<String>,
    /// The same of the message that is sent next (`only_wrote`).
    written: Option<String>,
    /// The model that does not see, and who reads for it, as this conversation was last told (`tell_reader`).
    told_reader: Option<(String, Option<String>)>,
    /// One receipt for the newest accepted input-history line. Queued lines start with no eligibility.
    last_input_origin: Option<Arc<OnceLock<bool>>>,
    /// Where `/export` writes by default (`exports` next to the database); `None` without a chat.
    exports: Option<std::path::PathBuf>,
    /// The spend log the DeepSeek provider of this chat writes to (`/cost`); `None` without a chat.
    spend: Option<Arc<crate::assistant_deepseek::SpendLog>>,
    /// The quota brief AETHER's world reads (`/cost`); `None` without a chat.
    quota: Option<Arc<dyn Fn() -> String + Send + Sync>>,
    /// Messages Enter queued while a turn ran (S14), oldest first.
    queue: VecDeque<Queued>,
    /// Tasks still pending in the engine, in execution order.
    pending_tasks: Vec<String>,
    /// A run-local integration snapshot, refreshed on poll; `None` hides it without inventing a terminal result.
    integration_progress: Option<Vec<aether::agent_integration::Step>>,
    recent_surface: Option<visible_context::Recent>,
    /// Local snapshot only. Never polls while drawing.
    integrations: Option<integrations::View>,
    /// The newest question a `Confirm` announced, until it is answered, cancelled or expires (S14).
    question: Option<Asked>,
    /// The questions that wait under the conversation, with what was answered so far (`sync_form`).
    form: Option<super::ask::Ask>,
    /// What its live row says, as of the last `poll`: the row is drawn again when this changes, once a second.
    waiting: Option<Waiting>,
    /// Last visible counters, not part of the conversation's layout cache.
    pub(in crate::tui) computer_tick: Cell<Option<aether::computer::Indicator>>,
    /// The user's task on the desktop, as of the last `poll`: its rows are drawn again when it changes and not before.
    desktop: Option<aether::pilot::Progress>,
    scoped_approval: Option<String>,
    /// The launch the user just chose on its screen, from the end of its choice to its start (`sync_launch_approval`).
    picked: Option<Picked>,
    /// Choice pressed while the originating turn was still tearing down its CLI after staging the selection.
    pending_choice: Option<PendingChoice>,
    /// What the running turn is at: its calls until their results arrive (S14) and the parts of a long action.
    running: running::Running,
    edits: bool,
    /// The Radar row the user has selected and the `AUTO: <perfil>` badge of its project (`autonomy`).
    selected: Option<String>,
    selected_folder: Option<String>,
    selected_folder_known: bool,
    autonomy_badge: Option<String>,
    /// Short-TTL cache of mission briefs/comparisons so 250 ms idle ticks do not query SQLite repeatedly.
    mission_cache: RefCell<MissionCache>,
    /// Last known total row count of the laid-out transcript for `(width, design)` so pinned `scroll == 0`
    /// renders can size the scroll thumb without forcing a full `rendered_rows()` walk on every `SayDelta`.
    last_total_rows: Cell<Option<((usize, Option<crate::tui::interface::Interface>), usize)>>,
    /// Row count of the active streaming draft observed on the last draw, keeping long-draft protection working
    /// even when `self.rendered` is kept lazy during streaming.
    draft_rows: Cell<usize>,
    /// The open chat search (S14, `Ctrl+F`), as the key machine's query last said.
    find: Option<find::Find>,
    /// The `!` line running now (S14), never a turn of AETHER's.
    shell: Option<bang::Job>,
    /// What runs a `!` line (the system shell; a test's fake), and how long it may.
    shell_runner: Arc<dyn crate::tui::shell::Runner>,
    shell_timeout: Duration,
    /// The voice (voz-windows D4); `None` while it is off. Started from the saved settings when the chat opens, never in tests.
    voice: Option<crate::voice::runtime::VoiceHandle>,
    /// This voice was told that the desktop is open: its microphone stays on and «para» stops the hands.
    voice_on_desktop: bool,
    /// What runs beside the turn (`aside.rs`).
    asides: Vec<aside::Job>,
    /// Where the voice settings live; `None`: `voice::dir()`. A test points it at a folder of its own.
    voice_dir: Option<std::path::PathBuf>,
    /// The radar row selected when F2 was pressed: the context of the message that follows.
    voice_session: Option<String>,
}

impl EngineView {
    fn empty() -> Self { Self { label: None, choices: Vec::new(), efforts: Vec::new(), direct_api: false, eyes: None, at: Instant::now() } }
}

enum PanelEvent { Plain(AetherEvent), Console(aether::ConsoleMessage), Omitted(usize) }
type ReadEvent = Box<dyn Fn() -> Result<PanelEvent, TryRecvError>>;

impl Panel {
    pub(in crate::tui) fn observe_host(self, hidden: crate::persistence::Hidden) -> Self {
        self.observe_host_with(Arc::new(assistant::HostTerminals::system()), hidden)
    }

    /// `observe_host` over any terminals (a test's fake host).
pub(in crate::tui) fn observe_host_with(mut self, terminals: Arc<dyn crate::assistant::actions::Terminals>, hidden: crate::persistence::Hidden) -> Self {
        self.live_hidden = Some(hidden.clone());
        self.host = Some(assistant::HostObservation::start(terminals, hidden));
        self
    }

    pub(in crate::tui) fn live_hidden(&self) -> Option<crate::persistence::Hidden> {
        // A default radar observation can exist before the visibility database is loaded.
        // Unlike the ordinary radar, this screen reader must refuse without that policy.
        self._backend.as_ref()?;
        self.live_hidden.clone()
    }

    pub(in crate::tui) fn hosted_snapshot(&self) -> Option<(Instant, Result<Vec<crate::terminal::protocol::SessionInfo>, ()>)> {
        self.host.as_ref().and_then(assistant::HostObservation::take)
    }

    /// The missions that wait for the user, for the Bandeja (bandeja S2): read from the engine's memory, no git.
    pub(in crate::tui) fn inbox_missions(&self) -> Vec<aether::dispatch::tools::MissionNote> {
        self.engine.as_ref().map_or_else(Vec::new, |engine| engine.inbox_missions())
    }

    pub(in crate::tui) fn screen_waits(&self) -> Vec<aether::live_wait::Signal> {
        self.engine.as_ref().map_or_else(Vec::new, |engine| engine.screen_waits())
    }

    pub(in crate::tui) fn stage_updates(&self) -> Option<crate::persistence::missions::StageUpdates> {
        self.engine.as_ref().and_then(|engine| engine.stage_updates())
    }

    /// The user's working roots, read when asked and not before: a thread of «Cambios» does it (`tui::changes`).
    pub(in crate::tui) fn work_roots(&self) -> crate::tui::changes::Roots {
        let engine = self.engine.clone();
        Arc::new(move || engine.as_ref().map(|engine| engine.live_roots()).unwrap_or_default())
    }

    /// What the command selectors list that only the chat knows (`commands::choices::Data`): the state of each engine a
    /// key can be saved for, edits, the roots, the MCP servers, the approved folders, the watched agents,
    /// the user's prompts, the hidden agents and, while no turn holds the database, the conversations. Read once, when a
    /// selector opens (a key the user pressed) or its popup is refreshed, never while drawing, and only what `command`
    /// lists. Never reads or returns a key: only whether an engine is ready, as the provider picker says it.
    pub(in crate::tui) fn choice_data(&self, command: &str) -> commands::choices::Data {
        let of = |names: &[&str]| names.contains(&command);
        let key_states = self.provider_state().filter(|_| of(&["key"])).map(|(caps, _)| caps.iter().map(|c| (c.engine, crate::tui::provider::state_word(c))).collect()).unwrap_or_default();
        let engine = self.engine.as_ref();
        let conversations = engine.filter(|_| of(&["resume", "tree"]) && !self.busy()).and_then(|e| e.conversations().ok()).unwrap_or_default();
        let messages = engine.filter(|_| of(&["fork"]) && !self.busy()).and_then(|e| e.fork_messages().ok()).unwrap_or_default();
        let night_tracks = if of(&["diff", "merge", "discard"]) && !self.busy() {
            let recent = engine
                .and_then(|e| e.live_memory())
                .and_then(|m| m.workbenches_recent(8).ok())
                .unwrap_or_default();
            let mut tracks = Vec::new();
            for w in recent {
                let Some(n) = &w.night else { continue };
                if n.attempts.iter().any(|a| matches!(a.state.as_str(), "launching" | "running")) {
                    continue;
                }
                let decidable = w.status.is_final()
                    || (!n.grant.cloud && w.status == aether::workbench::Status::Paused);
                fn is_valid_sha(sha: &str) -> bool {
                    matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
                }
                for t in &n.tracks {
                    let include = match command {
                        "diff" => {
                            n.candidates.iter().any(|c| {
                                c.track == t.id
                                    && matches!(
                                        c.stage.as_str(),
                                        "delivered"
                                            | "implemented_pending_verification"
                                            | "verified"
                                            | "partial"
                                            | "reviewed"
                                            | "accepted"
                                            | "rejected"
                                            | "no_gain"
                                    )
                            }) || n.attempts.iter().any(|a| {
                                a.track == t.id
                                    && a.state == "uncertain"
                                    && a.head.as_deref().is_some_and(is_valid_sha)
                            })
                        }
                        "merge" => {
                            decidable
                                && !n.base_moved
                                && !matches!(t.status.as_str(), "accepted" | "rejected")
                                && n.candidates.iter().any(|c| {
                                    c.track == t.id
                                        && c.stage == "reviewed"
                                        && t.last.as_deref() == Some(c.id.as_str())
                                })
                        }
                        "discard" => {
                            decidable && !matches!(t.status.as_str(), "accepted" | "rejected")
                        }
                        _ => false,
                    };
                    if include {
                        tracks.push((
                            format!("{}:{}", w.id, t.id),
                            format!(
                                "{} · {} · {}",
                                t.goal_state.label(),
                                t.verification_state.label(),
                                crate::tui::radar::clean(&t.title, 60)
                            ),
                        ));
                    }
                }
            }
            tracks
        } else {
            Vec::new()
        };
        let now = crate::collector::now_ms();
        commands::choices::Data {
            key_states,
            messages: messages.into_iter().map(|turn| (turn.role, crate::tui::radar::clean(&turn.text, 120))).collect(),
            synthesis: engine.and_then(|e| e.memory_synthesis()),
            voice: self.voice_folder().filter(|_| of(&["voz"])).map(|dir| crate::voice::Settings::load(&dir)).map(|s| (s.mode, s.muted, s.conversation)),
            motor: engine.filter(|_| of(&["computer"])).and_then(|e| e.live_memory()).and_then(|m| m.desktop_motor()),
            edits: self._backend.is_some().then(|| self.edits_mode()),
            vision: self._backend.as_ref().filter(|_| of(&["vision"])).map(|b| b.assistant.image_reader_options()).unwrap_or_default(),
            roots: engine.filter(|_| of(&["roots"])).map(|e| e.live_roots()).unwrap_or_default(),
            mcp: engine.filter(|_| of(&["mcp"])).and_then(|e| e.mcp_overview()).map(|o| o.servers.into_iter().map(|s| (s.name, s.enabled)).collect()).unwrap_or_default(),
            folders: self._backend.as_ref().filter(|_| of(&["folders"])).map(|b| b.assistant.launch_folders()).unwrap_or_default(),
            watched: self.watch.choices(),
            prompts: self.data_root().filter(|_| of(&["prompt"])).map(|root| crate::tui::prompts::listing(&root.join(crate::tui::prompts::PROMPTS), |_| false).names).unwrap_or_default(),
            conversations: conversations.into_iter().map(|c| commands::choices::Conversation {
                idle_ms: now.saturating_sub(c.updated_at), id: c.id, title: c.title, turns: c.turns, current: c.current,
            }).collect(),
            night_tracks,
            ..Default::default()
        }
    }

    /// The terminals of the host the user hid and did not delete, as last observed.
    pub(in crate::tui) fn hidden_terminals(&self) -> Vec<crate::terminal::protocol::SessionInfo> {
        let (Some(host), Some(hidden)) = (&self.host, self.live_hidden()) else { return Vec::new() };
        host.every_session().into_iter().filter(|s| hidden.hid_terminal(s)).collect()
    }

    /// The agents the user hid or deleted, named (`Aether::hidden_rows`).
    pub(in crate::tui) fn hidden_agents(&self) -> Vec<aether::visibility::HiddenRow> {
        let terminals = self.host.as_ref().map(assistant::HostObservation::every_session).unwrap_or_default();
        self.engine.as_ref().map_or_else(Vec::new, |engine| engine.hidden_rows(&terminals))
    }

    /// What AETHER sent an agent, for the help window (`h` on the radar): its handoff, else the task it typed.
    pub(in crate::tui) fn sent_request(&self, hosted: Option<&str>, prompt: Option<&str>) -> Result<aether::SentRequest, String> {
        self.engine.as_ref().map_or_else(|| Err(NO_SENT.to_owned()), |engine| engine.sent_request(hosted, prompt))
    }

    pub(in crate::tui) fn cloud_handoff(&self, tab: &aether::compute::CloudTab) -> Result<aether::SentRequest, String> {
        self.engine.as_ref().ok_or(NO_SENT)?.cloud_handoff(tab)
    }

    /// AETHER's question that waits for the user's «sí», for the Bandeja (bandeja S2): only while its keys may answer
    /// it (`question_keys`: no turn runs and the engine still holds it unexpired), with the newest card's words.
    /// A turn starts here, or the one that ran ended.
    pub(in crate::tui) fn ui_bridge(&self) -> Option<Arc<aether::visible_context::UiBridge>> {
        self._backend.as_ref().map(|b| b.aether.ui_bridge())
            .or_else(|| self.engine.as_ref().and_then(|e| e.ui_bridge()))
    }

    pub(in crate::tui) fn conversation_key(&self) -> Option<String> {
        self._backend.as_ref().and_then(|b| b.aether.conversation_id())
    }

    pub(in crate::tui) fn chat_excluded(&self) -> bool {
        self._backend.as_ref().is_some_and(|b| b.aether.is_chat_excluded())
    }

    pub(in crate::tui) fn open_question(&self) -> Option<crate::tui::inbox::Asked> {
        let asked = self.question.filter(|_| self.question_keys() != Question::None)?;
        let (title, what) = self.log.last_confirm()?;
        Some(crate::tui::inbox::Asked { title: title.to_owned(), what: what.to_owned(), danger: asked.danger, asked_at: asked.asked_at, expires_at: asked.expires_at })
    }

    /// Read-only display metadata from the existing engine; no terminal or filesystem query.
    pub(in crate::tui) fn mission_project_groups(&self) -> Vec<(String, String)> {
        self.engine.as_ref().map_or_else(Vec::new, |engine| engine.mission_project_groups())
    }

    /// Invalidates cached SQLite mission metadata after a local change.
    pub(in crate::tui) fn invalidate_mission_cache(&self) {
        let mut cache = self.mission_cache.borrow_mut();
        cache.roster = None;
        cache.comparisons = None;
    }

    pub(in crate::tui) fn mission_roster(&self) -> (Vec<crate::persistence::MissionBrief>, Vec<crate::persistence::missions::MissionStage>) {
        let revision = self.stage_updates().map_or(0, |updates| updates.revision());
        let mut cache = self.mission_cache.borrow_mut();
        if let Some((at, saved_revision, ref cached)) = cache.roster {
            if revision == saved_revision && at.elapsed() < MISSION_CACHE_TTL { return cached.clone(); }
        }
        let fresh = self.engine.as_ref().and_then(|e| e.live_memory()).map_or_else(Default::default, |m| m.mission_roster());
        cache.roster = Some((Instant::now(), revision, fresh.clone()));
        fresh
    }

    pub(in crate::tui) fn mission_comparisons(&self) -> Vec<crate::persistence::missions::MissionComparison> {
        let mut cache = self.mission_cache.borrow_mut();
        if let Some((at, ref cached)) = cache.comparisons {
            if at.elapsed() < MISSION_CACHE_TTL {
                return cached.clone();
            }
        }
        let fresh = self.engine.as_ref().map_or_else(Vec::new, |engine| engine.mission_comparisons());
        cache.comparisons = Some((Instant::now(), fresh.clone()));
        fresh
    }

    /// Construct the panel. The terminal assembly restores its saved history in `open_with_keys`.
    pub(in crate::tui) fn new(engine: Arc<dyn Engine>, events: Receiver<AetherEvent>) -> Self {
        let log = Log::default();
        let edits = engine.edits_enabled();
        Self { recent_surface: None, last_written: None, written: None, origins: Default::default(), edits, selected: None, selected_folder: None, selected_folder_known: false, autonomy_badge: None, mission_cache: RefCell::default(), last_total_rows: Cell::new(None), draft_rows: Cell::new(0), last_input_origin: None, log, arrivals: Vec::new(), merges: Default::default(), orders: Default::default(), dock: Default::default(), job_lines_watcher: None, live_test: Default::default(), rendered: RefCell::default(), selection_held: Cell::new(false), host: None, live_hidden: None, engine: Some(engine), events: Some(Box::new(move || events.try_recv().map(PanelEvent::Plain))), turn: None, state: STATE_IDLE, memory_state: "unavailable", note: None, note_expires: None, frame: 0, cancelling: false, asking: false, scroll: Cell::new(0), view: Cell::new(DEFAULT_VIEW), mark: 0, keys: None, _backend: None, view_cache: EngineView::empty(), requests: Vec::new(), watch: watch::Watch::default(), profile: None, last_submitted: None, last_images: Vec::new(), long_told: None, told_reader: None, exports: None, spend: None, quota: None, queue: VecDeque::new(), pending_tasks: Vec::new(), integration_progress: None, integrations: None, question: None, form: None, waiting: None, computer_tick: Cell::new(None), desktop: None, scoped_approval: None, picked: None, pending_choice: None, running: Default::default(), find: None, shell: None, shell_runner: Arc::new(crate::tui::shell::System), shell_timeout: crate::tui::shell::TIMEOUT, voice: None, voice_dir: None, voice_session: None, voice_on_desktop: false, asides: Vec::new() }
    }

    /// Best-effort standby CLI prewarm in the background (on startup after `Panel::open` initializes chat state,
    /// and after interactive provider/model/effort/edits/conversation changes) so Turn 1 hits the hot CLI worker.
    pub(in crate::tui) fn prewarm_active_cli(&self) {
        #[cfg(not(test))]
        if let Some(backend) = &self._backend {
            let aether = backend.aether.clone();
            let assistant_ref = backend.assistant.clone();
            let _ = std::thread::Builder::new().name("aether-cli-prewarm".into()).spawn(move || {
                let bridge_exe = crate::aether::native_turn::bridge_exe().ok();
                assistant_ref.prewarm_active_cli(
                    |engine| aether.default_native_system(engine),
                    bridge_exe,
                );
            });
        }
    }

    /// `/provider <name>` (T10, S10, S11): saves the choice through the assistant (one audited, atomic write), reads it back, and
    /// reports the saved state in the note in the same tick. An unknown name is refused
    /// before anything is written, so a failed change is never shown as applied.
    /// True when the choice was saved and read back.
    pub(in crate::tui) fn set_provider(&mut self, name: &str) -> bool {
        let (note, saved) = match self.choose_provider(name) {
            Ok(note) => (note, true),
            Err(refusal) => (refusal, false),
        };
        self.note = Some(note);
        self.refresh_engine_view();
        if saved { self.prewarm_active_cli(); }
        saved
    }

    /// The `/model` picker's Enter on a model (T9, S17): saves the provider AND its model through the assistant in one audited, atomic
    /// write, reads both back, and reports them in the note on the same redraw (the header cache is refreshed before it). A refusal
    /// (no chat, a model that is not the provider's, a write that failed or did not read back) saves nothing and says so; what was
    /// refused is never echoed. True when it was saved.
    pub(in crate::tui) fn set_provider_model(&mut self, engine: &str, model: &str) -> bool {
        let (note, saved) = match self.choose_provider_model(engine, model) {
            Ok(note) => (note, true),
            Err(refusal) => (refusal, false),
        };
        self.note = Some(note);
        self.refresh_engine_view();
        if saved { self.prewarm_active_cli(); }
        saved
    }

    fn choose_provider_model(&self, engine: &str, model: &str) -> Result<String, String> {
        let backend = self._backend.as_ref().ok_or_else(|| NO_PROVIDER_CHAT.to_owned())?;
        let (info, saved) = backend.assistant.set_engine_and_model(engine, model, crate::collector::now_ms()).map_err(|_| PAIR_NOT_SAVED.to_owned())?;
        if info.engine != engine || backend.assistant.engine_model(engine) != saved {
            return Err(PAIR_NOT_SAVED.to_owned());
        }
        backend.aether.set_chat_model_override(engine, None);
        let key = if engine == "deepseek" && !info.deepseek_ready { " (sin clave: usa /key deepseek)" } else { "" };
        Ok(format!("Proveedor: {} · modelo: {saved} · responde: {} (desde el próximo turno){key}", info.engine, info.effective))
    }

    /// The model step's «(actual)» (T9): the model saved for `engine`, or, when `engine` is the saved provider and none is saved, the
    /// model it answers with. `None` for any other provider and without a chat. Reads only the local database.
    pub(in crate::tui) fn saved_model(&self, engine: &str) -> Option<String> {
        let assistant = &self._backend.as_ref()?.assistant;
        let stored = assistant.memory().and_then(|m| m.engine_models().remove(engine));
        stored.or_else(|| (assistant.engine_settings().engine == engine).then(|| assistant.engine_model(engine))).map(|m| models::canonical(engine, &m).to_owned())
    }

    /// A command line of the input bar (prefix stripped) that the chat panel answers in its note on the same redraw (T10):
    /// `provider <name>` saves the choice, `model [name]` shows or saves the active provider's model (T3), `login` answers with a fixed word, anything else is said not to exist.
    /// Nothing typed after the command word is ever echoed, and no command reaches the model.
    /// `run_command_scoped` without a radar selection.
    pub(in crate::tui) fn run_command(&mut self, text: &str) {
        self.run_command_scoped(text, None);
    }

    /// `run_command` with the radar row the user has selected (`tui::radar::host_row_id`: a linked session id or `t-<id>`),
    /// which `/new` uses: without a folder typed the agent starts in that row's folder. The agent commands (S11) start a
    /// job on the turn thread; `/help` and `/status` (S12) print at once; the rest answer in the note as before.
    pub(in crate::tui) fn run_command_scoped(&mut self, text: &str, session: Option<&str>) {
        let text = text.trim();
        let (word, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        if matches!(word.to_ascii_lowercase().as_str(), "processes" | "procesos" | "kill") {
            if !self.control_process(&format!("/{text}")) { self.tell(NO_SESSION.into()); }
            return;
        }
        match word {
            "provider" if !arg.is_empty() => drop(self.set_provider(arg)),
            "setup" => self.setup_command(arg),
            "live" => self.live_command(arg),
            "computer" if matches!(arg.split_whitespace().next(), Some("models" | "model")) => {
                // A listing is local. On an explicit switch set_provider_model already refreshes the view.
                return self.computer_model_command(arg);
            }
            "computer" if arg.split_whitespace().next() == Some("window") => {
                if self.turn.is_some() {
                    self.note = Some(BUSY_NOTE.into());
                } else if let (Some(backend), Some(engine)) = (&self._backend, self.engine.clone()) {
                    let aether = backend.aether.clone();
                    let picking = arg.split_whitespace().nth(1) == Some("pick");
                    let request = arg.to_owned();
                    if self.start(engine, STATE_COMMAND, move |_| {
                        let result = aether.computer_command(&request);
                        Ok(Finished { output: Some(("Computer Use (local preview)".into(), result)), ..Finished::default() })
                    }) && picking {
                        self.note = Some("Focus the target within 4 seconds, then return to review. No screen content is read yet.".into());
                    }
                } else {
                    self.note = Some("Computer Use requires a local Aether session.".into());
                }
            }
            // Another program's own command adds the server: that takes seconds, so it runs like a turn.
            "computer" if aether::pilot::connects(arg) => {
                if self.turn.is_some() {
                    self.note = Some(BUSY_NOTE.into());
                } else if let (Some(backend), Some(engine)) = (&self._backend, self.engine.clone()) {
                    let (aether, request) = (backend.aether.clone(), arg.to_owned());
                    self.start(engine, STATE_COMMAND, move |_| {
                        let result = aether.pilot_command(&request).unwrap_or_default();
                        Ok(Finished { output: Some(("Escritorio · Conectar un agente".into(), result)), ..Finished::default() })
                    });
                }
            }
            "computer" => {
                let result = match &self._backend {
                    // Opening, correcting and stopping the desktop never wait for the chat.
                    Some(backend) => match backend.aether.pilot_command(arg) {
                        Some(result) => {
                            if let Some(goal) = aether::pilot::goal(arg).map(str::to_owned) { self.show_desktop_words(&goal, false); }
                            result
                        }
                        None if !matches!(arg.trim(), "off" | "status" | "") && self.turn.is_some() => BUSY_NOTE.to_owned(),
                        None => backend.aether.computer_command(arg),
                    },
                    None => "Computer Use requires a local Aether session.".into(),
                };
                if result.is_empty() {
                    self.note = None;
                } else if result.contains('\n') {
                    self.note = None;
                    self.print(("Computer Use · Estado al consultar".into(), result));
                } else {
                    self.note = Some(result);
                }
            }
            "login" => {
                self.note = Some(if arg.trim().eq_ignore_ascii_case("openai") { LOGIN_OPENAI } else { LOGIN_USAGE }.to_owned());
            }
            "model" => self.note = Some(self.model_command(arg)),
            "effort" => self.note = Some(self.effort_command(arg)),
            "clear" => self.note = Some(self.clear_command(arg).to_owned()),
            "help" => self.help_command(arg),
            "status" => self.status_command(arg, session),
            "web" => self.web_command(arg),
            "theme" => self.note = Some(theme_note(arg)),
            "planet" => self.note = Some(planet_note(arg)),
            "interfaz" => self.note = Some(crate::tui::interface::command(arg)),
            "cuotas" => self.note = Some(crate::tui::quota::shown::command(arg)),
            "edits" => self.edits_command(arg),
            "synthesis" => self.synthesis_command(arg),
            "autonomy" => self.autonomy_command(arg, session),
            "budget" => self.budget_command(arg, session),
            "benchmarks" => self.benchmarks_command(arg),
            "pipelines" => self.pipelines_command(arg),
            "mcp" => self.mcp_command(arg),
            "tools" => self.tools_command(arg),
            "diff" if arg.trim().is_empty() && self.engine.as_ref().is_some_and(|e| e.edits_enabled()) => self.pending_diff_command(session),
            // The loop hands the input's history over (`prompt_command`); typed here, there is no last message to save.
            "prompt" => self.prompt_command(arg, None),
            // `/keys` alone is the help window, which the key machine opens (`keys::State::command`); what reaches the
            // chat had something after the word.
            "keys" => self.note = Some(commands::direct::usage_note(commands::KEYS)),
            "voz" => self.voice_command(arg),
            "vision" => self.note = Some(self.vision_command(arg)),
            "triage" => self.note = Some(self.triage_command(arg)),
            _ => match Conv::parse(word, arg) {
                Some(Ok(command)) => self.conversation_command(command, session),
                Some(Err(usage)) => self.note = Some(usage),
                None => match Direct::parse(word, arg) {
                    Some(Ok(command)) => self.direct_command(command, session),
                    Some(Err(usage)) => self.note = Some(usage),
                    // The user's own commands (S14) come after every built-in, which always wins.
                    None if self.user_command(word, arg, session) => {}
                    None => self.note = Some(commands::unknown_note(word)),
                },
            },
        }
        self.invalidate_mission_cache();
        self.refresh_engine_view();
    }

    fn live_command(&mut self, arg: &str) {
        let arg = arg.trim();
        let (verb, target) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
        let memory = || self.engine.as_ref().and_then(|e| e.live_memory());
        if matches!(verb, "note" | "history" | "show") {
            self.note = Some(self.live_test.journal_command(verb, target.trim(), memory()));
        } else if arg == "open" {
            let engine = self.engine.clone();
            self.note = Some(self.live_test.open_preview(move || engine.map(|e| e.live_roots()).unwrap_or_default()));
        } else if verb == "terminal" {
            if let Some(id) = super::super::live_terminal::exact_id(target) {
                self.requests.push(Request::ObserveTerminal(id.to_owned()));
            } else {
                self.note = Some("Uso: /live terminal <t-ID exacto>.".into());
            }
        } else {
            self.note = Some(self.live_test.command(arg, crate::live_test::snapshot, crate::live_test::web::open));
            if arg.is_empty() { self.live_test.restore_if_empty(memory()); }
        }
    }

    fn pending_diff_command(&mut self, session: Option<&str>) {
        let Some(session) = session else {
            self.note = Some("Selecciona una sesión del proyecto para ver los cambios pendientes de AETHER.".into());
            return;
        };
        let Some(engine) = self.engine.as_ref() else { return; };
        let terminals = self.host.as_ref().map(assistant::HostObservation::latest_sessions).unwrap_or_default();
        match engine.pending_console_diff(session, &terminals) {
            Ok(Some(diff)) => {
                let body = crate::tui::last::sanitize_head(&diff, super::OUTPUT_CHARS - 64);
                self.note = None;
                self.print(("Cambios pendientes de AETHER".into(), body));
            }
            Ok(None) => self.note = Some("No hay cambios pendientes de AETHER en este proyecto.".into()),
            Err(why) => self.note = Some(format!("No se pudieron comprobar los cambios pendientes de AETHER: {}.", why.trim_start_matches("changed_since_proposal: ").trim_end_matches('.'))),
        }
    }

    fn tools_command(&mut self, arg: &str) {
        if arg.trim().eq_ignore_ascii_case("disponibles") {
            if !self.control_process("/tools disponibles") { self.tell(NO_SESSION.into()); }
            return;
        }
        if !arg.trim().is_empty() {
            self.note = Some(commands::direct::usage_note("tools"));
            return;
        }
        let Some(engine) = self.engine.as_ref().filter(|engine| engine.edits_enabled()) else {
            self.note = Some("/tools requiere /edits on.".into());
            return;
        };
        match engine.current_turn_tools() {
            Ok(rows) if rows.is_empty() => self.note = Some("No hay herramientas registradas en este turno.".into()),
            Ok(rows) => {
                let body = rows.iter().take(64).map(|row| {
                    let name = super::tool_ui_text(&row.tool, 48);
                    let status = if row.ok { "ok" } else { "falló" };
                    let detail = super::tool_ui_text(&row.detail, 180);
                    let mut line = format!("{name} · {status}");
                    if !detail.is_empty() { line.push_str(&format!(" · {detail}")); }
                    if row.elapsed_ms >= 1000 {
                        line.push_str(&format!(" · +{}", super::elapsed(row.elapsed_ms / 1000)));
                    }
                    line
                }).collect::<Vec<_>>().join("\n");
                self.note = None;
                self.print(("Herramientas del turno".into(), body));
            }
            Err(_) => self.note = Some("No se pudieron consultar las herramientas del turno.".into()),
        }
    }

    /// The activity Ctrl+O acts on: the nearest one at or above the bottom of the view, so scrolling chooses it. Pinned
    /// to the bottom, that is the newest one.
    pub(super) fn focused_activity(&self) -> Option<super::Shown> {
        self.rendered_rows();
        let below = self.scroll.get();
        self.rendered.borrow().get(self.render_key()).and_then(|entry| entry.2.activity.iter().copied().find(|shown| shown.up >= below))
    }

    /// Ctrl+O: opens the activity in focus (every call, what it acted on and how long it took; of a finished turn, also
    /// what AETHER said on the way and the sources of its answer), or closes it. A view
    /// that is scrolled up keeps the summary on its row while the trail opens under it; a summary that is out of the
    /// view comes back to its top, so the key always shows what it did.
    pub(in crate::tui) fn toggle_activity(&mut self) {
        let Some(shown) = self.focused_activity() else { return };
        let (before, now) = (self.rendered_rows().len(), self.scroll.get());
        if !self.log.toggle_activity(&shown) { return; }
        self.rendered.take();
        let after = self.rendered_rows().len();
        let mut next = if now > 0 { (now + after).saturating_sub(before) } else { 0 };
        let up = self.rendered.borrow().get(self.render_key()).and_then(|entry| entry.2.activity.iter().find(|a| a.first == shown.first).map(|a| a.up));
        let height = self.view.get().1;
        if let Some(up) = up.filter(|up| height > 0 && *up >= next + height) { next = up + 1 - self.clear_rows(); }
        self.scroll_by(next as isize - now as isize);
    }

    /// `/edits on|off`: controls bounded file changes and local commands. Fresh local chats already allow proposals.
    fn edits_command(&mut self, arg: &str) {
        let on = match arg.trim().to_lowercase().as_str() {
            "on" | "sí" | "si" | "activar" => true,
            "off" | "no" | "desactivar" => false,
            _ => {
                self.note = Some(commands::direct::usage_note("edits"));
                return;
            }
        };
        let Some(engine) = self.engine.as_ref() else {
            self.note = Some("No hay un chat de AETHER activo para cambiar /edits.".to_owned());
            return;
        };
        let changed = engine.set_edits_enabled(on);
        let ok = changed.is_ok();
        self.note = Some(match changed {
            Ok(()) if on => "Ediciones activadas: crear, editar, borrar o renombrar hasta 200 archivos por petición, que /undo devuelve, y ejecutar comandos locales.".to_owned(),
            Ok(()) => "Ediciones apagadas. También se desactivan los comandos locales del chat.".to_owned(),
            Err(why) => why,
        });
        if ok { self.prewarm_active_cli(); }
    }

    /// `/synthesis [on|off]`: alone it says whether the AI synthesis of the chat memory is on; `on` or `off` sets it.
    /// Turning it on is the user's explicit authorization of the auxiliary provider call.
    fn synthesis_command(&mut self, arg: &str) {
        let on = match arg.trim().to_lowercase().as_str() {
            "" => None,
            "on" | "sí" | "si" | "activar" => Some(true),
            "off" | "no" | "desactivar" => Some(false),
            _ => {
                self.note = Some(commands::direct::usage_note("synthesis"));
                return;
            }
        };
        let Some(engine) = self.engine.as_ref().filter(|e| e.memory_synthesis().is_some()) else {
            self.note = Some("No hay una memoria de chat de AETHER para cambiar /synthesis.".to_owned());
            return;
        };
        self.note = Some(match on {
            None => {
                let state = if engine.memory_synthesis() == Some(true) { "activada" } else { "desactivada" };
                format!("Síntesis con IA de la memoria: {state}. Solo se ejecuta cuando un chat largo se compacta, solo con deepseek, anthropic-api u openai-api, y consume cuota del proveedor activo. Cambia con /synthesis on|off.")
            }
            Some(on) => match engine.set_memory_synthesis(on) {
                Ok(()) if on => "Síntesis con IA activada: al compactar un chat largo usará una llamada al proveedor activo (solo APIs directas) y consumirá cuota.".to_owned(),
                Ok(()) => "Síntesis con IA desactivada: la compactación usa solo la vía local.".to_owned(),
                Err(why) => format!("No se guardó el cambio de /synthesis: {why}"),
            },
        });
    }

    /// `/vision [auto|texto|off|ui on|ui off|<motor> [modelo]]` (docs/aether-images.md, docs/aether-tui.md):
    /// who reads images for a model that cannot see them, plus opt-in pure-Rust TUI visual inspection (`/vision ui on|off`).
    fn vision_command(&self, arg: &str) -> String {
        use crate::assistant::image_reader::Choice;
        let Some(backend) = self._backend.as_ref() else { return NO_MODEL_CHAT.to_owned() };
        let assistant = &backend.assistant;
        let arg = arg.trim().to_lowercase();
        let mut words = arg.split_whitespace();
        let first = words.next();
        let second = words.next();
        let third = words.next();
        if first == Some("ui") {
            let on = match (second, third) {
                (None, None) => {
                    let state = if backend.aether.ui_bridge().visual_enabled() { "activada" } else { "desactivada" };
                    return format!("Inspección visual de la UI de AETHER: {state}. Usa /vision ui on o /vision ui off.");
                }
                (Some("on" | "sí" | "si" | "activar"), None) => true,
                (Some("off" | "no" | "desactivar"), None) => false,
                _ => return commands::direct::usage_note("vision"),
            };
            return match backend.aether.set_ui_visual_inspect(on, crate::collector::now_ms()) {
                Ok(()) if on => "Inspección visual de la UI activada (solo la ventana de AETHER en memoria; terminal adjunta, editor y entrada secreta siempre enmascarados). /vision ui off la desactiva.".to_owned(),
                Ok(()) => "Inspección visual de la UI desactivada. La lectura semántica (ui_read) sigue disponible.".to_owned(),
                Err(why) => format!("No se guardó el cambio de /vision ui: {why}"),
            };
        }
        let choice = match (first, second, third) {
            (None, ..) => None,
            (Some("auto"), None, _) => Some(Choice::Auto),
            (Some("texto" | "text" | "ocr"), None, _) => Some(Choice::Text),
            (Some("off" | "no" | "nadie"), None, _) => Some(Choice::Off),
            (Some(engine), model, None) => Some(Choice::Engine { engine: if engine == "codex" { "openai" } else { engine }.to_owned(), model: model.map(str::to_owned) }),
            _ => return commands::direct::usage_note("vision"),
        };
        if let Some(Err(why)) = choice.map(|choice| assistant.set_image_reader(choice, crate::collector::now_ms())) { return why; }
        let asking = assistant.engine_info().effective;
        let readers: Vec<String> = assistant.image_readers(asking).into_iter().map(|reader| reader.name).collect();
        match readers.split_first() {
            None => "Nadie lee las imágenes cuando el modelo no las ve: te dirá que no puede verlas.".to_owned(),
            Some((first, [])) => format!("Cuando el modelo no ve imágenes, las lee {first}."),
            Some((first, rest)) => format!("Cuando el modelo no ve imágenes, las lee {first}; si falla, {}.", rest.join(" y después ")),
        }
    }

    /// `/triage [off|auto|<motor> [modelo]]`: optional lightweight direct-API/local helper for
    /// background event-to-goal matching (default `off`, deterministic fallback, never spawns CLIs).
    fn triage_command(&self, arg: &str) -> String {
        use crate::aether::purpose::triage::TriageChoice;
        let Some(memory) = self._backend.as_ref().and_then(|b| b.assistant.memory()) else {
            return "No hay una memoria local de AETHER para cambiar /triage.".to_owned();
        };
        let parsed = match TriageChoice::parse_arg(arg) {
            Ok(choice) => choice,
            Err(why) => return why,
        };
        if let Some(choice) = parsed {
            if let Err(why) = memory.set_triage_model(&choice, crate::collector::now_ms()) {
                return format!("No se guardó /triage: {why}");
            }
            return format!(
                "Triaje auxiliar guardado: {}. Nunca lanza agentes CLI ni ejecuta acciones; cualquier fallo vuelve al enrutamiento determinista.",
                choice.describe()
            );
        }
        let current = memory.triage_model();
        format!(
            "Triaje auxiliar de seguimiento: {}. Cambia con /triage off|auto|<motor> [modelo] (solo APIs directas sin herramientas o `local`).",
            current.describe()
        )
    }

    pub(in crate::tui) fn edits_mode(&self) -> bool { self.edits }

    pub(in crate::tui) fn computer_indicator(&self) -> Option<aether::computer::Indicator> {
        self._backend.as_ref()?.aether.computer_indicator()
    }


    /// What commands asked of the loop since the last call (S11 `/open`, S13 `/watch`, S12 `/copy`), oldest first. The
    /// loop takes them after every `poll`.
    pub(in crate::tui) fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Tests only: `request` waits for the loop as if a command had left it.
    #[cfg(test)]
    pub(in crate::tui) fn push_request(&mut self, request: Request) {
        self.requests.push(request);
    }

    /// What the last listing showed of a watched terminal (`None`: not watched, or no baseline yet).
    #[cfg(test)]
    pub(in crate::tui) fn watched(&self, id: &str) -> Option<String> {
        self.watch.activity_of(id)
    }

    /// Puts what a command printed at the bottom of the log, and the view with it.
    fn print(&mut self, (title, body): (String, String)) {
        self.log.push(Entry::Output { title, body });
        self.rendered.take();
        self.scroll.set(0);
    }

    /// Local command output is scrollable and is not a user/assistant message, even during another turn.
    fn control_process(&mut self, text: &str) -> bool {
        let Some(result) = self.engine.as_ref().and_then(|engine| engine.process_control(text)) else { return false };
        if result.contains('\n') || result.chars().count() > 42 {
            let body = result.strip_prefix("Procesos del chat:\n").unwrap_or(&result);
            let title = if text.eq_ignore_ascii_case("/tools disponibles") {
                "Herramientas disponibles"
            } else { "Procesos del chat" };
            self.print((title.into(), body.to_owned()));
        } else {
            self.tell(result);
        }
        true
    }

    /// Puts a structured cosmic usage card at the bottom of the log, and the view with it.
    fn print_usage(&mut self, card: super::UsageCard) {
        self.log.push(Entry::Usage(card));
        self.rendered.take();
        self.scroll.set(0);
    }

    /// Puts the compared benchmarks at the bottom of the log, and the view with them.
    fn print_benchmarks(&mut self, card: super::benchmark_card::BenchmarkCard) {
        self.log.push(Entry::Benchmarks(card));
        self.rendered.take();
        self.scroll.set(0);
    }

    /// `/help` (S12): every command of the table and where the shortcuts are. Works with or without a chat.
    fn help_command(&mut self, arg: &str) {
        if !arg.trim().is_empty() {
            self.note = Some(commands::direct::usage_note("help"));
            return;
        }
        self.note = None;
        let (title, mut body) = commands::direct::help_text();
        if self.engine.as_ref().is_some_and(|e| e.edits_enabled()) {
            body.push_str("\n/diff — sin argumentos, muestra los cambios pendientes de AETHER en el proyecto seleccionado.");
        }
        self.print((title, format!("{body}\n\n{}\n{}\n/model <nombre> guarda el modelo predeterminado; /model --chat <nombre> lo cambia solo en esta conversación (RAM, no se guarda). /model --chat default quita ese cambio.", commands::PROVIDER_USAGE, commands::API_HELP)));
    }

    /// `/status` (S12): provider, model and effort, the terminal host and its terminals, the missions and an open
    /// question. Only what is already known here: the host as its observation last saw it, never asked again on this thread.
    fn status_command(&mut self, arg: &str, session: Option<&str>) {
        if !arg.trim().is_empty() {
            self.note = Some(commands::direct::usage_note("status"));
            return;
        }
        self.note = None;
        let body = self.status_text(session);
        self.print(("Estado".to_owned(), body));
    }

    /// `/web` exposes the private web-search preference without ever reading or displaying credential contents.
    fn web_command(&mut self, arg: &str) {
        use crate::web_research::settings::{Mode, Provider};

        let arg = arg.trim();
        if arg.is_empty() || arg.eq_ignore_ascii_case("status") {
            let mut lines = vec![crate::web_research::settings::status()];
            if let Some(decision) = self.engine.as_ref().map(|engine| engine.web_decision()).filter(|s| !s.is_empty()) {
                lines.push(format!("Última decisión: {decision}"));
            }
            lines.push("Respuestas: «Buscar en internet», «Reintentar búsqueda» o «Cambiar de proveedor».".into());
            self.note = None;
            self.print(("Búsqueda web".into(), lines.join("\n")));
            return;
        }

        if arg.eq_ignore_ascii_case("probar") {
            if crate::offline::enabled() {
                self.note = Some("La prueba no se ejecutó: AETHER_OFFLINE bloquea la red.".into());
                return;
            }
            if self.turn.is_some() {
                self.note = Some(BUSY_NOTE.into());
                return;
            }
            let engine = self.engine.clone();
            if let Some(engine) = engine {
                self.start(engine, STATE_COMMAND, move |_| {
                    let stop = std::sync::atomic::AtomicBool::new(false);
                    let result = crate::web_research::settings::test(&stop);
                    Ok(Finished { output: Some(("Prueba de conexión web".into(), match result {
                        Ok(message) | Err(message) => message,
                    })), ..Finished::default() })
                });
            } else {
                self.note = Some("Abre una sesión de Aether para probar la conexión web.".into());
            }
            return;
        }

        let mut current = crate::web_research::settings::load();
        let result = if let Some(value) = arg.strip_prefix("modo ").or_else(|| arg.strip_prefix("mode ")) {
            match value.trim().to_ascii_lowercase().as_str() {
                "auto" | "automatico" | "automático" => { current.mode = Mode::Auto; Ok("Modo web: automático en chat (el modelo decide); misiones preguntan salvo solicitud explícita.".to_owned()) }
                "preguntar" | "ask" => { current.mode = Mode::Ask; Ok("Modo web: preguntar antes de buscar.".to_owned()) }
                "siempre" | "always" => { current.mode = Mode::Always; Ok("Modo web: siempre que la política lo permita.".to_owned()) }
                "local" | "solo local" => { current.mode = Mode::Local; Ok("Modo web: solo local; no se harán búsquedas.".to_owned()) }
                _ => Err("Uso: /web modo auto|preguntar|siempre|local".to_owned()),
            }
        } else if let Some(value) = arg.strip_prefix("proveedor ").or_else(|| arg.strip_prefix("provider ")) {
            match value.trim().to_ascii_lowercase().as_str() {
                "auto" => { current.provider = Provider::Auto; Ok("Proveedor web automático: nativo, Tavily si hay clave o Exa.".to_owned()) }
                "exa" => { current.provider = Provider::Exa; Ok("Proveedor web preferido: Exa.".to_owned()) }
                "tavily" => { current.provider = Provider::Tavily; Ok("Proveedor web preferido: Tavily.".to_owned()) }
                _ => Err("Uso: /web proveedor auto|exa|tavily".to_owned()),
            }
        } else if let Some(path) = arg.strip_prefix("clave-archivo ").or_else(|| arg.strip_prefix("key-file ")) {
            let path = path.trim().trim_matches('"').trim_matches('\'');
            if path.is_empty() {
                Err("Uso: /web clave-archivo <ruta-local-absoluta>".to_owned())
            } else {
                current.key_file = Some(std::path::PathBuf::from(path));
                Ok("Ruta local de clave guardada; el contenido no se lee ni se muestra aquí.".to_owned())
            }
        } else if arg.eq_ignore_ascii_case("sin-clave") || arg.eq_ignore_ascii_case("clear-key") {
            current.key_file = None;
            Ok("Referencia a archivo de clave eliminada.".to_owned())
        } else {
            Err("Uso: /web [status|modo auto|preguntar|siempre|local|proveedor auto|exa|tavily|clave-archivo <ruta>|sin-clave|probar]".to_owned())
        };

        self.note = Some(match result {
            Ok(message) => match crate::web_research::settings::save(&current) {
                Ok(()) => message,
                Err(error) => error,
            },
            Err(error) => error,
        });
    }

    fn status_text(&self, session: Option<&str>) -> String {
        let mut lines = vec![self.engine_line()];
        lines.push(match self.host.as_ref().and_then(assistant::HostObservation::seen) {
            None => "Host de terminales: sin observar todavía".to_owned(),
            Some(seen) if seen.connected == Some(false) => "Host de terminales: no está activo (ábrelo desde Radar)".to_owned(),
            Some(seen) => {
                let up = if seen.connected == Some(true) { "conectado · " } else { "" };
                format!("Host de terminales: {up}{} terminales ({} activas, {} terminadas)", seen.alive + seen.ended, seen.alive, seen.ended)
            }
        });
        lines.push(format!("Misiones de esta sesión: {}", self.mission_project_groups().len()));
        lines.push(self.question_line());
        lines.push(if self.busy() { format!("Turno: en curso ({})", self.state) } else { "Turno: ninguno".to_owned() });
        lines.push(crate::web_research::settings::status());
        if let Some(decision) = self.engine.as_ref().map(|engine| engine.web_decision()).filter(|s| !s.is_empty()) {
            lines.push(format!("Última decisión web: {decision}"));
        }
        lines.extend(self.autonomy_details(session));
        if !self.queue.is_empty() {
            lines.push(format!("Mensajes en cola: {}", self.queue.len()));
        }
        lines.join("\n")
    }

    fn autonomy_details(&self, session: Option<&str>) -> Option<String> {
        let engine = self.engine.as_ref()?;
        let terminals = self.host.as_ref().map(assistant::HostObservation::latest_sessions).unwrap_or_default();
        let edits = engine.edits_enabled().then(|| engine.autonomy_status_line(session, &terminals)).flatten();
        let lines: Vec<String> = engine.freedom(session, &terminals).into_iter().chain(edits).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// `Pregunta pendiente: …` of `/status` and `/context`.
    fn question_line(&self) -> String {
        let now = crate::collector::now_ms();
        match self.engine.as_ref().and_then(|e| e.question_expires()) {
            Some(crate::assistant::actions::NO_DEADLINE) => "Pregunta pendiente: sí, responde «sí» o «no»".into(),
            Some(at) => format!("Pregunta pendiente: sí, responde «sí» o «no» (caduca en {} s)", at.saturating_sub(now).div_ceil(1000)),
            None => "Pregunta pendiente: no".to_owned(),
        }
    }

    /// `Proveedor: … · modelo: … · esfuerzo: …` of `/status`, `/context` and the header of `/export`.
    fn engine_line(&self) -> String {
        match self._backend.as_ref() {
            Some(backend) => {
                let assistant = &backend.assistant;
                let info = assistant.engine_info();
                let engine = info.effective;
                let provider = if info.engine == "auto" { format!("auto (responde {engine})") } else { info.engine.clone() };
                let chat_model = backend.aether.chat_model_override(engine);
                let model = chat_model.clone().unwrap_or_else(|| assistant.engine_model(engine));
                let model = models::canonical(engine, &model);
                let name = models::display_name(engine, model).filter(|n| *n != model).map(|n| format!("{n} ({model})")).unwrap_or_else(|| model.to_owned());
                let effort = if models::effort_is_in_model(engine) {
                    "el del modelo".to_owned()
                } else if models::efforts_for(engine, model).is_empty() {
                    "sin niveles".to_owned()
                } else {
                    assistant.engine_effort(engine).unwrap_or_else(|| match models::default_effort(engine, model) {
                        Some(default) => format!("{default} (predeterminado)"),
                        None => "predeterminado".to_owned(),
                    })
                };
                let scope = if chat_model.is_some() { " · solo este chat" } else { "" };
                format!("Proveedor: {provider} · modelo: {name} · esfuerzo: {effort}{scope}")
            }
            None => "Proveedor: sin chat (no hay base de datos de Aether con la que armarlo)".to_owned(),
        }
    }

    /// This picker belongs to the keyboard, not the chat turn. Do not interrupt a
    /// running model or pass it a command, the selection, or any terminal input.
    pub(in crate::tui) fn cloud_picker(&self, tab: Option<aether::compute::CloudTab>)
        -> Result<Receiver<Result<crate::tui::picker::CloudReply, String>>, String>
    {
        use crate::tui::picker::CloudReply;
        let engine = self.engine.clone().ok_or(NO_DIRECT)?;
        if tab.is_some() && self.question_waits() { return Err(QUESTION_FIRST.into()); }
        let (tx, rx) = channel();
        thread::Builder::new().name("aether-terminal-picker".into()).spawn(move || {
            let result = match tab {
                None => engine.cloud_tabs().map(CloudReply::Tabs),
                Some(tab) => engine.open_cloud_tab(&tab).map(|s| CloudReply::Open(Box::new(s))),
            };
            let _ = tx.send(result);
        }).map_err(|_| "No se pudo consultar la terminal de la nube.")?;
        Ok(rx)
    }

    /// An agent command (S11, S13): refused at once when there is no chat, a turn runs (but for `direct::goes_beside`,
    /// which run beside it), a write comes while a question
    /// waits for its answer (only one is open at a time: the new one would replace it), or `/new` or `/project` has no
    /// folder to go to; otherwise a job on the turn thread (`direct::run`). Its result lands in the log when `poll` sees
    /// it end. `/watch` alone and `/watch off` answer at once from the panel's own list.
    fn direct_command(&mut self, command: Direct, session: Option<&str>) {
        if let Direct::Integrations { action: None, folder } = &command {
            let Some(engine) = &self.engine else {
                self.note = Some("Sin chat no hay AETHER que lea las integraciones.".into());
                return;
            };
            match engine.cloud_projects() {
                Ok(projects) => self.integrations = Some(integrations::View::new(projects, folder.as_deref())),
                Err(why) => self.note = Some(format!("No pude leer el estado local de integraciones: {why}")),
            }
            return;
        }
        match &command {
            Direct::WatchList => return self.watch_list(),
            Direct::Unwatch { agent } => {
                let agent = agent.clone();
                return self.unwatch(&agent);
            }
            _ => {}
        }
        let Some(engine) = self.engine.clone() else {
            self.note = Some(format!("Sin chat no hay AETHER que ejecute /{}.", command.name()));
            return;
        };
        let beside = self.turn.is_some() && direct::goes_beside(&command);
        if self.turn.is_some() && !beside {
            self.note = Some(BUSY_NOTE.to_owned());
            return;
        }
        if command.is_write() && self.question_waits() {
            self.note = Some(QUESTION_FIRST.to_owned());
            return;
        }
        if beside {
            if command.is_write() && self.halting() {
                self.note = Some(STOPPING_NOTE.to_owned());
                return;
            }
            self.note = None;
            self.run_aside(engine, false, move |engine| direct::run_beside(engine, command));
            return;
        }
        if command.needs_selected_folder() && session.is_none() {
            self.note = Some(commands::direct::refusal(direct::NO_FOLDER, "new"));
            return;
        }
        if matches!(command, Direct::Project { folder: None }) && session.is_none() {
            self.note = Some(commands::direct::refusal(direct::NO_PROJECT, "project"));
            return;
        }
        let (session, profile) = (session.map(str::to_owned), self.profile.clone());
        self.start(engine, STATE_COMMAND, move |engine| direct::run(engine, command, session, profile));
    }

    /// `/watch` alone: the terminals watched in this run.
    fn watch_list(&mut self) {
        let labels = self.watch.labels();
        if labels.is_empty() {
            self.note = Some(format!("No vigilas ningún agente. {}", commands::direct::usage_note("watch")));
            return;
        }
        self.note = None;
        let mut body = labels.join("\n");
        body.push_str("\nTe aviso cuando terminen, pidan permiso o queden en reposo tras trabajar. /watch off <agente> deja de vigilar uno.");
        self.print((format!("Vigilados ({})", labels.len()), body));
    }

    /// `/watch off <agente>`: stops watching one of the watched terminals (its ref, id or the start of its program or title).
    fn unwatch(&mut self, agent: &str) {
        self.note = Some(match self.watch.remove(agent) {
            Ok(label) => format!("Ya no vigilo {label}."),
            Err(many) if many.is_empty() => commands::direct::refusal(&format!("no vigilas ningún agente «{}»; /watch los lista", crate::assistant::clean(agent, 40)), "watch"),
            Err(many) => commands::direct::refusal(&format!("«{}» puede ser varios agentes vigilados: {}; escribe su ref t-…", crate::assistant::clean(agent, 40), many.join(", ")), "watch"),
        });
    }

    /// Compares the newest host listing with the last one for the watched terminals (`poll`). The UI thread only reads
    /// memory here: the listing the observation already made and the engine's events. True when an entry was posted.
    fn observe_watch(&mut self) -> bool {
        if self.watch.is_empty() {
            return false;
        }
        let Some((seq, list)) = self.host.as_ref().and_then(|h| h.latest_after(self.watch.seen())) else { return false };
        let sessions = self.watch.sessions(&list);
        let states = self.engine.as_ref().map(|e| e.session_states(&sessions)).unwrap_or_default();
        let waits = self.screen_waits();
        let said = self.watch.observe_with_waits(seq, &list, &states, &waits);
        for text in &said {
            self.log.push(Entry::Notice(text.clone()));
            self.requests.push(Request::Bell);
        }
        !said.is_empty()
    }

    /// Starts what the user asked for on the one background thread. False when it could not be started (said in the log) or
    /// a «para todo» has not ended: it would stop this too, or this would undo it. The caller has already refused a second
    /// one.
    fn start(&mut self, engine: Arc<dyn Engine>, state: &'static str, work: impl FnOnce(&dyn Engine) -> Result<Finished, String> + Send + 'static) -> bool {
        if self.halting() {
            self.note = Some(STOPPING_NOTE.to_owned());
            return false;
        }
        if !self.run_turn(engine, state, work) { return false; }
        self.note = None;
        // The options the last answer left no longer wait (chat-decision-selector S2d). A message that chose one lights its
        // button right after (`send_now`).
        self.log.close_options(None);
        self.rendered.take();
        self.scroll.set(0);
        true
    }

    /// What the model goes on with alone (`Engine::wake`), once nothing of the user's waits: no turn, no queued message, no
    /// question, no form and no change of autonomy. It is nobody's message, so none is shown, the options of the last answer
    /// stay open and a view that is scrolled up stays where it was.
    fn wake(&mut self) -> bool {
        let asks = self.question_waits() || self.form.is_some();
        if self.turn.is_some() || !self.queue.is_empty() || asks || self.halting() { return false; }
        // A thread that could not start is tried again when something else happened, not on every tick.
        if matches!(self.log.entries.back(), Some(Entry::Error(why)) if why == NOT_STARTED) { return false; }
        let Some(engine) = self.engine.clone().filter(|engine| engine.wake_due()) else { return false };
        let rows = (self.scroll.get() > 0 || self.selection_held.get()).then(|| self.rendered_rows().len());
        self.run_turn(engine, "pensando", |engine| engine.wake().map(|()| Finished::default()));
        if let Some(turn) = &mut self.turn { turn.alone = true; }
        self.keep_scrolled_rows(rows);
        true
    }

    /// Runs `work` as a turn on the one background thread (`aether-turn`).
    fn run_turn(&mut self, engine: Arc<dyn Engine>, state: &'static str, work: impl FnOnce(&dyn Engine) -> Result<Finished, String> + Send + 'static) -> bool {
        let pre_selection = self.launch_selection().map(|s| s.id);
        let (tx, done) = channel();
        let handle = match thread::Builder::new().name("aether-turn".into()).spawn(move || {
            let _ = tx.send(work(&*engine));
        }) {
            Ok(handle) => handle,
            Err(_) => {
                self.log.push(Entry::Error(NOT_STARTED.into()));
                return false;
            }
        };
        self.state = state;
        self.origins.reset_turn();
        (self.frame, self.cancelling, self.running) = (0, false, Default::default());
        // The replies the last answer suggested (chat-suggested-replies) are about what was said before this turn.
        self.log.close_suggestions();
        self.log.follow_turn(true);
        self.rendered.take();
        self.turn = Some(Turn {
            step: None, phase: "pensando", dispatch_refusal: None, stop_reason: None,
            resendable: false, choosing: false, pre_selection, alone: false, session: None, handle, started: Instant::now(), engine_label: self.view_cache.label.clone(), done, result: None,
            model: self.view_cache.eyes.as_ref().map(|eyes| eyes.model.clone()), asked: None, heard: None,
            voice: false, call: RefCell::new(None),
        });
        true
    }

    /// `/clear` (tui-five-adjustments S3): empties the conversation on screen for this session and puts the view back at
    /// the bottom. Nothing stored is deleted (the engine still gives the earlier turns to the model as context) and nothing
    /// is sent. Refused while a turn runs or a question waits for its answer, so no late event of that turn lands on a
    /// cleared view and no question is hidden; a panel without a chat keeps the reason it shows.
    fn clear_command(&mut self, arg: &str) -> &'static str {
        if !arg.trim().is_empty() {
            return CLEAR_USAGE;
        }
        if self.engine.is_none() {
            return NO_CLEAR_CHAT;
        }
        if self.busy() || self.asking {
            return CLEAR_BUSY;
        }
        self.log.clear();
        self.arrivals.clear();
        self.rendered.take();
        self.scroll.set(0);
        self.mark = self.log.pushed();
        CLEAR_DONE
    }

    /// `/clear` typed in the input bar (the loop hands the radar's rows over): hides every row of the radar
    /// (`hide_radar`) and clears the conversation on screen (`clear_command`), both in one note. The chat's own refusals
    /// (a turn running, a question waiting) only keep the conversation on screen; the radar is cleared anyway, since
    /// hiding touches no turn. With an argument nothing is done.
    /// The ids now hidden, for the radar to drop at once.
    pub(in crate::tui) fn clear_all(&mut self, arg: &str, radar: &[String]) -> Vec<String> {
        if !arg.trim().is_empty() {
            self.note = Some(CLEAR_USAGE.to_owned());
            return Vec::new();
        }
        self.pending_choice = None;
        let (hidden, gone) = self.hide_radar(radar);
        let chat = self.clear_command("");
        self.note = Some(format!("{hidden} {chat}"));
        gone
    }

    /// Clears the radar (`/clear`, `D` on the radar): every row it lists (`ids`, as `tui::radar::host_row_id` names
    /// them) gets the hidden flag `/hide` writes (`aether::visibility::hide_all`), audited, without asking. Nothing is
    /// erased and no terminal is stopped: a live process keeps running and `/unhide` brings any row back. The sentence
    /// to show, and the ids that are hidden now (the ones the radar can drop at once).
    pub(in crate::tui) fn hide_radar(&self, ids: &[String]) -> (String, Vec<String>) {
        let Some(memory) = self._backend.as_ref().and_then(|b| b.assistant.memory()) else { return (NO_CLEAR_RADAR.to_owned(), Vec::new()) };
        let done = crate::aether::visibility::hide_all(&memory, ids, crate::collector::now_ms());
        let gone = ids.iter().filter(|id| memory.is_agent_hidden(id)).cloned().collect();
        (radar_note(&done), gone)
    }
    /// `/model [name]` (T3, S10): with a name, saves the model of the ACTIVE provider (what `auto` resolves to) through the
    /// assistant (one audited, atomic write) and reads it back; `--chat <name>` is a RAM-only override for this conversation. Without one, says the current model and the valid names. An unknown
    /// name, or more than one word, is refused with the valid names before anything is written, and what was typed is never
    /// echoed. The models of claude and openai come from the same table (T4: both engines are enabled).
    fn model_command(&self, arg: &str) -> String {
        let Some(backend) = self._backend.as_ref() else { return NO_MODEL_CHAT.to_owned() };
        let assistant = &backend.assistant;
        let info = assistant.engine_info();
        let engine = info.effective;
        let free = models::is_free(engine);
        let valid = if free { LOCAL_MODEL_HINT.to_owned() } else { models::listing(engine) };
        let target = if info.engine == "auto" { format!("{engine} (auto)") } else { engine.to_owned() };
        let arg = arg.trim();
        let mut words = arg.split_whitespace();
        let chat_only = words.next() == Some("--chat");
        let model_arg = if chat_only { words.next() } else { Some(arg) };
        if chat_only && (model_arg.is_none() || words.next().is_some()) {
            return format!("Uso: /model --chat <nombre> (o /model --chat default). Válidos para {engine}: {valid}");
        }
        if arg.is_empty() {
            let chat_model = backend.aether.chat_model_override(engine);
            let temporary = chat_model.is_some();
            let model = chat_model.unwrap_or_else(|| assistant.engine_model(engine));
            let scope = if temporary { " · solo este chat" } else { "" };
            if free { return format!("Modelo de {target}: {}{scope} · {valid}", if model.is_empty() { "sin configurar" } else { &model }); }
            return format!("Modelo de {target}: {model}{scope} · válidos: {valid} · uso: /model <nombre> o /model --chat <nombre>");
        }
        if chat_only {
            let requested = model_arg.unwrap_or_default();
            if requested == "default" {
                if !backend.aether.set_chat_model_override(engine, None) { return NO_MODEL_CHAT.to_owned(); }
                return format!("Modelo de {target}: {} (este chat vuelve al predeterminado)", assistant.engine_model(engine));
            }
            let model = if free { models::is_valid(engine, requested).then_some(requested) } else { models::find(engine, requested) };
            let Some(model) = model else { return if free { format!("Nombre de modelo no válido para {engine}. {valid}") } else { format!("Modelo desconocido para {engine}; válidos: {valid}. Uso: /model --chat <nombre>") } };
            if !backend.aether.set_chat_model_override(engine, Some(model)) { return NO_MODEL_CHAT.to_owned(); }
            return format!("Modelo de {target}: {model} (solo este chat, desde el próximo turno)");
        }
        if matches!(arg, "default" | "-") {
            return match assistant.clear_model(engine, crate::collector::now_ms()) {
                Ok(()) => {
                    backend.aether.set_chat_model_override(engine, None);
                    self.prewarm_active_cli();
                    format!("Modelo de {target}: {} (predeterminado, desde el próximo turno)", assistant.engine_model(engine))
                }
                Err(_) => MODEL_NOT_SAVED.to_owned(),
            };
        }
        let refusal = || format!("Modelo desconocido para {engine}; válidos: {valid}. Uso: /model <nombre> (o /model default)");
        let model = if free { models::is_valid(engine, arg).then_some(arg) } else { models::find(engine, arg) };
        let Some(model) = model else { return if free { format!("Nombre de modelo no válido para {engine}. {valid}") } else { refusal() } };
        match assistant.set_model(engine, model, crate::collector::now_ms()) {
            Ok(saved) if assistant.engine_model(engine) == saved => {
                backend.aether.set_chat_model_override(engine, None);
                self.prewarm_active_cli();
                format!("Modelo de {target}: {saved} (predeterminado guardado, desde el próximo turno)")
            }
            Ok(_) | Err(_) => MODEL_NOT_SAVED.to_owned(),
        }
    }

    /// `/effort [level]` (T4, S2, S3): acts on the ACTIVE provider and its model (what `auto` resolves to). Without a level it says
    /// the model, its current effort, the default and the levels; `default` forgets the saved level; a level the model accepts is
    /// saved through the assistant (one audited, atomic write) and read back. An unknown level, one the model lacks, or more than one
    /// word is refused with the valid ones before anything is written, and what was typed is never echoed. It only answers in the
    /// note: the bare command opens the effort modal in the loop (`effort_picker`) and only falls back to this answer when there is none.
    fn effort_command(&self, arg: &str) -> String {
        let Some(backend) = self._backend.as_ref() else { return NO_MODEL_CHAT.to_owned() };
        let assistant = &backend.assistant;
        let info = assistant.engine_info();
        let engine = info.effective;
        let model = assistant.engine_model(engine);
        let model = models::canonical(engine, &model);
        let name = models::display_name(engine, model).unwrap_or(model);
        let levels = models::efforts_for(engine, model);
        let target = if info.engine == "auto" { format!("{engine} (auto)") } else { engine.to_owned() };
        let arg = arg.trim();
        if levels.is_empty() {
            let tail = if arg.is_empty() { "." } else { "; no se cambió nada." };
            return format!("Esfuerzo de {engine} · {name}: este modelo no tiene niveles de esfuerzo{tail}");
        }
        let current = assistant.engine_effort(engine);
        if arg.is_empty() {
            // AGY's default is just the level its id carries: nothing to mark.
            let default = models::default_effort(engine, model).filter(|_| !models::effort_is_in_model(engine));
            let marked: Vec<String> = levels
                .iter()
                .map(|l| {
                    let default = if default == Some(*l) { " (predeterminado)" } else { "" };
                    let actual = if current.as_deref() == Some(*l) { " (actual)" } else { "" };
                    format!("{l}{default}{actual}")
                })
                .collect();
            return format!("Esfuerzo de {engine} · {name}: {} · {EFFORT_USAGE}", marked.join(", "));
        }
        if arg.eq_ignore_ascii_case("default") {
            return match assistant.clear_effort(engine, crate::collector::now_ms()) {
                Ok(()) => {
                    self.prewarm_active_cli();
                    match models::default_effort(engine, model) {
                        Some(default) => format!("Esfuerzo de {target}: {default} (predeterminado, desde el próximo turno)"),
                        None => format!("Esfuerzo de {target}: el predeterminado del modelo (desde el próximo turno)"),
                    }
                }
                Err(refusal) => refusal,
            };
        }
        let Some(level) = models::find_effort(engine, model, arg) else {
            let valid: Vec<&str> = levels.iter().copied().chain(["default"]).collect();
            return format!("Esfuerzo desconocido para {name}; válidos: {}. Uso: /effort <nivel> (o /effort default)", valid.join(", "));
        };
        match assistant.set_effort(engine, level, crate::collector::now_ms()) {
            Ok((level, saved)) if models::effort_is_in_model(engine) => {
                if assistant.engine_model(engine) == saved {
                    self.prewarm_active_cli();
                    format!("Esfuerzo de {target}: {level} · modelo: {saved} (desde el próximo turno)")
                } else { EFFORT_NOT_SAVED.to_owned() }
            }
            Ok((level, _)) if assistant.engine_effort(engine).as_deref() == Some(level.as_str()) => {
                self.prewarm_active_cli();
                format!("Esfuerzo de {target}: {level} (desde el próximo turno)")
            }
            Ok(_) | Err(_) => EFFORT_NOT_SAVED.to_owned(),
        }
    }

    /// What the AETHER header adds to its title (T3, S11): `<engine> · <model>`, with `auto→<effective>` for `auto`. `None`
    /// without a chat (the header is then the plain title). The cached value: it costs nothing per redraw, and every change made
    /// through this panel (`/provider`, the picker, `/model`, `/key`) refreshes it before the redraw that shows it.
    pub(in crate::tui) fn engine_label(&self) -> Option<String> {
        self.view_cache.label.clone()
    }

    pub(in crate::tui) fn has_direct_api_model(&self) -> bool { self.view_cache.direct_api }

    /// Whether the model that will answer sees images, and who reads them when it does not; `None` without a chat. Cached
    /// like the label.
    pub(in crate::tui) fn eyes(&self) -> Option<crate::tui::attachments::Eyes> { self.view_cache.eyes.clone() }

    /// The models the active provider accepts (the hint row of `/model `); empty without a chat. Cached like the label.
    pub(in crate::tui) fn model_choices(&self) -> Vec<&'static str> {
        self.view_cache.choices.clone()
    }

    /// The modal of a bare `/effort` (T6, S6): the levels of the ACTIVE engine's model (what `effort_command` acts on), with the table
    /// default and the effort in use marked and the cursor on the one in use. `None` without a chat or for a model with no levels:
    /// the command then answers in the note, as before. Reads only; nothing is written.
    pub(in crate::tui) fn effort_picker(&self) -> Option<Picker> {
        let assistant = &self._backend.as_ref()?.assistant;
        let engine = assistant.engine_info().effective;
        let model = assistant.engine_model(engine);
        let model = models::canonical(engine, &model);
        let name = models::display_name(engine, model).unwrap_or(model);
        let levels = models::efforts_for(engine, model);
        Picker::for_efforts(engine, format!("Esfuerzo · {engine} · {name}"), &levels, models::default_effort(engine, model), assistant.engine_effort(engine).as_deref())
    }

    /// Enter in the effort modal: the chosen level (or `default`) goes through the very path of the typed `/effort <level>`, so the
    /// stored value, the audit row, the answer in the note and every refusal are the same.
    pub(in crate::tui) fn apply_effort(&mut self, level: &str) {
        self.run_command(&format!("effort {level}"));
    }

    /// The levels of the active model plus `default` (the hint row of `/effort `); empty without a chat or for a model with none.
    pub(in crate::tui) fn effort_choices(&self) -> Vec<&'static str> {
        self.view_cache.efforts.clone()
    }

    /// Reads the engine, its model and the models it accepts again (one `engine_info`: one credential-store read) and keeps them.
    /// Called where they can change: the commands, the picker, a stored key, a finished turn and, for a change made by another
    /// process (the settings live in the shared database), every `ENGINE_VIEW_EVERY`. True when what is on screen changed.
    fn refresh_engine_view(&mut self) -> bool {
        let fresh = match self._backend.as_ref() {
            Some(backend) => {
                let info = backend.assistant.engine_info();
                let chat_model = backend.aether.chat_model_override(info.effective);
                let model = chat_model.clone().unwrap_or_else(|| backend.assistant.engine_model(info.effective));
                let direct_api = crate::assistant::api::Engine::from_id(info.effective).is_some();
                let sight = vision::sight(info.effective, &model);
                let eyes = crate::tui::attachments::Eyes {
                    model: vision::name(info.effective, &model),
                    sight,
                    // Looked for only when somebody else would have to read: it asks the disk who is signed in.
                    reader: if sight == vision::Sight::Yes { None } else { backend.assistant.who_reads(info.effective) },
                };
                let model = if direct_api && model.is_empty() { "sin configurar" } else { models::canonical(info.effective, &model) };
                let engine = if info.engine == "auto" { format!("auto→{}", info.effective) } else { info.engine };
                let mut efforts = models::efforts_for(info.effective, model);
                // AGY's level is the end of its id, which the label already shows.
                let applied = if models::effort_is_in_model(info.effective) { None } else { backend.assistant.engine_effort(info.effective).filter(|_| !efforts.is_empty()) };
                if !efforts.is_empty() {
                    efforts.push("default");
                }
                let label = match applied {
                    Some(effort) if chat_model.is_some() => format!("{engine} · {model} · {effort} · solo este chat"),
                    Some(effort) => format!("{engine} · {model} · {effort}"),
                    None if chat_model.is_some() => format!("{engine} · {model} · solo este chat"),
                    None => format!("{engine} · {model}"),
                };
                EngineView { label: Some(label), choices: models::names(info.effective), efforts, direct_api, eyes: Some(eyes), at: Instant::now() }
            }
            None => EngineView::empty(),
        };
        let edits = self.engine.as_ref().is_some_and(|engine| engine.edits_enabled());
        let badge = self.autonomy_badge_now();
        let changed = fresh.label != self.view_cache.label || fresh.choices != self.view_cache.choices || fresh.efforts != self.view_cache.efforts || fresh.eyes != self.view_cache.eyes || self.edits != edits || self.autonomy_badge != badge;
        self.edits = edits;
        self.autonomy_badge = badge;
        self.view_cache = fresh;
        self.tell_reader() || changed
    }

    /// The images this chat already has would reach whoever reads for a model that does not see, when a question needs them
    /// or they are sent again: the conversation says who as soon as such a model is chosen, once, before anything is sent. It
    /// is a row of its own because the note is cut to one line. A new image says it over the line (`tui::attachments`).
    fn tell_reader(&mut self) -> bool {
        let Some(eyes) = self.view_cache.eyes.as_ref() else { return false };
        let Some(said) = eyes.of_the_chat() else { return false };
        let who = Some((eyes.model.clone(), eyes.reader.clone()));
        if self.told_reader == who || !self.has_images() { return false; }
        self.told_reader = who;
        self.log.push_background(Entry::Notice(said));
        self.rendered.take();
        true
    }

    /// A message written with images was sent under the rows that named who reads them: it is not said again.
    fn told_over_the_line(&mut self, images: &[String]) {
        if images.is_empty() { return; }
        if let Some(eyes) = &self.view_cache.eyes { self.told_reader = Some((eyes.model.clone(), eyes.reader.clone())); }
    }

    /// Whether some message of this chat, sent or waiting, carries images.
    fn has_images(&self) -> bool {
        !self.last_images.is_empty() || self.queue.iter().any(|queued| !queued.images.is_empty()) || self.log.has_images()
    }

    /// Makes the cache look `age` old, so the next `poll` refreshes it.
    #[cfg(test)]
    pub(in crate::tui) fn refresh_after(&mut self, age: Duration) {
        self.view_cache.at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
    }

    /// True when `provider_state` has something to show; unlike it, probes nothing (no file is stat-ed).
    pub(in crate::tui) fn has_provider_state(&self) -> bool { self._backend.is_some() }

    /// What the provider modal shows (T21a, S28): the capability table with DeepSeek's readiness and the saved engine. Reads only
    /// local state (DeepSeek's readiness is a credential-store read; AGY is never probed, no CLI is spawned, no network) and writes
    /// nothing. `None` without a chat and its backend: the modal then keeps its unchecked rows.
    pub(in crate::tui) fn provider_state(&self) -> Option<(Vec<crate::assistant::engine::EngineCapability>, String)> {
        let backend = self._backend.as_ref()?;
        Some((backend.assistant.engine_capabilities(), backend.assistant.engine_settings().engine))
    }

    fn choose_provider(&self, name: &str) -> Result<String, String> {
        let name = name.trim().to_ascii_lowercase();
        let api = crate::assistant::api::Engine::from_id(&name);
        if crate::assistant::registry::get(&name).is_none() {
            return Err(format!("Uso: {}", commands::PROVIDER_USAGE));
        }
        let backend = self._backend.as_ref().ok_or_else(|| NO_PROVIDER_CHAT.to_owned())?;
        let fallback = backend.assistant.engine_settings().fallback;
        let info = backend.assistant.set_engine(&name, fallback, crate::collector::now_ms()).map_err(|_| PROVIDER_NOT_SAVED.to_owned())?;
        backend.aether.computer_command("off");
        if info.engine != name {
            return Err(PROVIDER_NOT_SAVED.to_owned());
        }
        let key = if name == "deepseek" && !info.deepseek_ready { " (sin clave: usa /key deepseek)" } else { "" };
        if let Some(api) = api {
            let model = backend.assistant.engine_model(api.id());
            let unset = model.is_empty();
            let model = if unset { "sin configurar" } else { &model };
            if !api.keyed() {
                let hint = if unset { format!(". {LOCAL_MODEL_HINT}") } else { String::new() };
                return Ok(format!("Proveedor: {} (servidor local, sin clave) · modelo: {model} · sin respaldo{hint}", api.id()));
            }
            let fallback = if !info.fallback { "sin respaldo" } else if info.deepseek_ready { "respaldo: DeepSeek" } else { "respaldo: AGY" };
            return Ok(format!("Proveedor: {} (facturación por clave API) · modelo: {model} · {fallback}", api.id()));
        }
        Ok(format!("Proveedor: {} · responde: {}{key}", info.engine, info.effective))
    }

    /// A conversation already on screen, for the tests and the preview that need one.
    #[cfg(test)]
    pub(in crate::tui) fn seeded(mut self, turns: &[AetherTurn]) -> Self {
        self.log = Log::from_history(turns);
        self.rendered.take();
        self
    }

    pub(in crate::tui) fn set_console_events(&mut self, events: aether::console_queue::Receiver) {
        // The count of discarded progress events comes before the next message: the notice sits where they were.
        self.events = Some(Box::new(move || match events.take_omitted() {
            0 => events.try_recv().map(PanelEvent::Console),
            omitted => Ok(PanelEvent::Omitted(omitted)),
        }));
    }

    /// The assembled chat of `assistant::open`.
    pub(in crate::tui) fn open(chat: assistant::Chat) -> Self {
        chat.backend.aether.enable_launch_selection();
        Self::open_with_keys(chat, default_store()).with_saved_voice()
    }

    /// `open` with the store `/key deepseek` writes to (built like `Providers::from_env` does, over any `KeyStore`).
    pub(in crate::tui) fn open_with_keys(chat: assistant::Chat, store: Box<dyn KeyStore>) -> Self {
        let assistant::Chat { backend, events, exports, spend, quota } = chat;
        let mut panel = Self::new(backend.aether.clone(), events);
        panel.show_current();
        panel.set_console_events(backend.aether.console_events());
        (panel.exports, panel.spend, panel.quota) = (Some(exports), Some(spend), Some(quota));
        // The first frame already says «comprobando» instead of a «no disponible» nobody measured (this starts the probe).
        panel.memory_state = backend.aether.memory_status();
        panel._backend = Some(backend);
        panel.refresh_engine_view();
        panel.keys = Some(deepseek_balance::Service::new(store, deepseek_balance::BASE));
        // A test starts it by itself, over the orders it made.
        if !cfg!(test) { panel.watch_orders(); }
        panel
    }

    /// From now on the list of orders shows the ones of this chat's database, and the engine does what they need of an open
    /// window. Its thread ends with the panel, and does not keep the engine.
    pub(in crate::tui) fn watch_orders(&mut self) {
        let Some(engine) = self.engine.as_ref().map(Arc::downgrade) else { return };
        if let Some(memory) = self.engine.as_ref().and_then(|engine| engine.live_memory()) {
            self.job_lines_watcher = None;
            self.orders = super::orders::List::watch(&memory, move || if let Some(engine) = engine.upgrade() {
                engine.tell_job_lines();
                engine.orders_tick();
            });
            return;
        }
        // Even without SQLite live memory, keep streaming live output tails for running chat processes.
        let (stop, watch) = channel::<()>();
        let every = Duration::from_millis(if cfg!(test) { 10 } else { 1_000 });
        if thread::Builder::new().name("aether-job-lines".into()).spawn(move || loop {
            let Some(engine) = engine.upgrade() else { break };
            engine.tell_job_lines();
            drop(engine);
            match watch.recv_timeout(every) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }).is_ok() {
            self.job_lines_watcher = Some(stop);
        }
    }

    /// Whether an agent of an order that goes on works in `folder`.
    pub(in crate::tui) fn an_order_works_in(&self, folder: &str) -> bool { self.orders.works_in(folder) }

    /// Of the message that is sent next, the user typed only this: the rest they pasted or quoted.
    pub(in crate::tui) fn only_wrote(&mut self, written: Option<String>) { self.written = written; }

    /// What was left running in this conversation, in at most `most` rows of `width` cells.
    pub(super) fn docked(&self, width: usize, most: usize) -> super::dock::Rows { self.dock.rows(&self.conversation_key(), width, most) }

    /// This frame has drawn nothing of it, yet.
    pub(super) fn dock_unseen(&self) { self.dock.unseen(); }

    /// This frame drew `rows` of it in `area`.
    pub(super) fn dock_drawn(&self, rows: &super::dock::Rows, area: ratatui::layout::Rect) { self.dock.drawn(rows, area); }

    /// Whether the last frame has a job that takes a press at `at`.
    pub(in crate::tui) fn dock_takes(&self, at: ratatui::layout::Position) -> bool { self.dock.takes(at) }

    /// That press: it opens or closes the job. False when there is none there.
    pub(in crate::tui) fn dock_click(&mut self, at: ratatui::layout::Position) -> bool { self.dock.click(at) }

    /// Keyboard toggle (`Ctrl+P`): expands, cycles through, or closes the running jobs pinned over the composer.
    pub(in crate::tui) fn dock_toggle(&mut self) -> bool { self.dock.toggle_open(&self.conversation_key()) }

    /// These orders in the list, for the tests and the preview that need some.
    #[cfg(test)]
    pub(in crate::tui) fn with_orders(mut self, orders: &[crate::aether::orders::Order]) -> Self {
        self.orders = super::orders::List::of(orders);
        self
    }

    pub(in crate::tui) fn launch_selection(&self) -> Option<aether::LaunchSelection> {
        self.engine.as_ref()?.launch_selection()
    }

    /// True when selection `id` may open or stay open in the launch picker: either idle, or the currently running turn
    /// itself staged `id` (its `pre_selection` was not `id`), so the picker appears immediately without waiting for
    /// native CLI subprocess teardown.
    pub(in crate::tui) fn selection_ready(&self, id: &str) -> bool {
        !self.busy() || self.turn.as_ref().is_some_and(|t| !t.choosing && t.pre_selection.as_deref() != Some(id))
    }

    pub(in crate::tui) fn is_halting(&self) -> bool { self.halting() }

    pub(in crate::tui) fn hold_launch_selection(&self, id: &str) {
        if let Some(engine) = &self.engine { engine.hold_launch_selection(id); }
    }

    /// The complete choice made in the launch picker, including its mode. `accepted`: the risks of the task the
    /// picker showed, `None` when it could not say everything
    /// that launching settles (`Picker::launch_accepts`). The choice is the whole confirmation: once it is prepared,
    /// `sync_launch_approval` starts the agent, or asks for what the picker left unsaid.
    pub(in crate::tui) fn choose_launch(&mut self, id: &str, launch: Launch, accepted: Option<&[String]>) {
        if self.picked.is_some() || self.pending_choice.is_some() { return; }
        if self.turn.is_some() {
            if self.selection_ready(id) {
                self.pending_choice = Some(PendingChoice::Local {
                    id: id.to_owned(),
                    launch,
                    accepted: accepted.map(<[String]>::to_vec),
                });
            }
            return;
        }
        let Some(engine) = self.engine.clone() else { return };
        let id = id.to_owned();
        let accepted = accepted.map(<[String]>::to_vec);
        let started = self.start(engine, STATE_HEARD, move |engine| {
            let chosen = engine.choose_launch_for(&id, &launch);
            // The choice is shown in the conversation as its «Elección de inicio» card; a refusal stays a note.
            Ok(match chosen {
                Ok(chosen) => Finished { chosen: Some((chosen, Picked { id, accepted })), ..Finished::default() },
                Err(why) => Finished { note: Some(why), ..Finished::default() },
            })
        });
        if let Some(turn) = self.turn.as_mut().filter(|_| started) { turn.choosing = true; }
    }

    /// Starts a read-only VM pre-survey in the background once the user selects "Máquina virtual" in the launch picker.
    pub(in crate::tui) fn warm_cloud_launch(&self, id: &str, program: Option<&str>) {
        if let Some(engine) = &self.engine { engine.warm_cloud_launch(id, program); }
    }

    /// Keep the chat responsive while preparing the selected VM launch, without creating a local choice.
    pub(in crate::tui) fn choose_cloud_launch(&mut self, id: &str, launch: Launch, shown: bool) {
        if self.picked.is_some() || self.pending_choice.is_some() { return; }
        if self.turn.is_some() {
            if self.selection_ready(id) {
                self.pending_choice = Some(PendingChoice::Cloud { id: id.to_owned(), launch, shown });
            }
            return;
        }
        let Some(engine) = self.engine.clone() else { return };
        let id = id.to_owned();
        self.start(engine, STATE_CLOUD_PREP, move |engine| {
            let reply = engine.choose_cloud_launch(&id, &launch, shown)?;
            Ok(Finished { note: Some(reply), ..Finished::default() })
        });
    }

    /// The launch chosen in the picker is being prepared: until it is, the picker keeps its place and its Esc.
    pub(in crate::tui) fn choosing_launch(&self) -> bool {
        self.picked.is_some() || self.pending_choice.is_some() || self.turn.as_ref().is_some_and(|turn| turn.choosing)
    }

    pub(in crate::tui) fn cancel_launch_selection(&mut self, id: &str) {
        if self.pending_choice.as_ref().is_some_and(|c| c.matches_id(id)) {
            self.pending_choice = None;
        }
        if self.engine.as_ref().is_some_and(|e| e.cancel_launch_selection(id)) {
            self.picked = None;
            self.pending_choice = None;
            self.tell(LAUNCH_CANCELLED.into());
        }
    }

    /// The choice was prepared: it goes in the conversation, and its turn's end starts it. Withdrawn with Esc meanwhile,
    /// there is no launch left to show, and the note says so.
    fn launch_was_chosen(&mut self, chosen: aether::ChosenLaunch, picked: Picked) -> Option<String> {
        let approval = self.engine.as_ref().and_then(|e| e.launch_approval()).filter(|approval| approval.id == picked.id);
        let Some(approval) = approval else { return Some(LAUNCH_CANCELLED.to_owned()) };
        if let Some(asked) = approval.superseded_choice() { self.drop_answered_choice(asked); }
        self.log.push(Entry::Choice(chosen));
        self.picked = Some(picked);
        None
    }

    /// Takes off the conversation the words that only asked for the choice just made: the last answer, or its end when it
    /// says something else first. What only introduced them («Siguiente encargo (2 de 3), «menú»:») goes too.
    fn drop_answered_choice(&mut self, asked: &str) {
        let last = self.log.entries.len().saturating_sub(1);
        let Some(Entry::Aether { text, is_final: true }) = self.log.entries.back_mut() else { return };
        let Some(rest) = text.trim_end().strip_suffix(asked.trim()).map(str::trim_end) else { return };
        let rest = if rest.ends_with(':') { rest.rfind("\n\n").map_or("", |at| rest[..at].trim_end()) } else { rest }.to_owned();
        if !rest.is_empty() {
            *text = rest;
            return;
        }
        self.log.details.entry_shift(last, false);
        self.log.entries.pop_back();
        self.log.details.replies.pop_back();
        self.log.details.focus = None;
    }

    /// Whether a key can be saved here: there is a chat with its database (for the audit row) and a store.
    pub(in crate::tui) fn can_set_key(&self) -> bool {
        self.keys.is_some() && self._backend.as_ref().is_some_and(|b| b.assistant.memory().is_some())
    }

    /// `/key deepseek` where nothing can be saved (no chat, no database): a fixed refusal, asked before the key is typed.
    pub(in crate::tui) fn key_unavailable(&mut self) {
        self.note = Some(NO_KEY_CHAT.to_owned());
    }

    /// A note from the terminal itself (tui-five-adjustments S5: what a copy or a paste did), shown like a command's answer.
    pub(in crate::tui) fn tell(&mut self, note: String) {
        self.note_expires = None;
        self.note = Some(note);
    }

    pub(in crate::tui) fn tell_transient(&mut self, note: String) {
        self.note_expires = Some((Instant::now() + CLIPBOARD_NOTE_TTL, note.clone()));
        self.note = Some(note);
    }

    #[cfg(test)]
    pub(in crate::tui) fn set_note_age(&mut self, age: Duration) {
        if let Some((expires, _)) = self.note_expires.as_mut() {
            let end = Instant::now() + CLIPBOARD_NOTE_TTL;
            *expires = end.checked_sub(age).unwrap_or_else(Instant::now);
        }
    }

    /// Whether this conversation currently has a guided VM login awaiting a code/callback.
    pub(in crate::tui) fn cloud_auth_awaiting_input(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.cloud_auth_awaiting_input())
    }

    /// Whether the active guided VM login accepts an empty submission (Enter-only prompt).
    pub(in crate::tui) fn cloud_auth_allows_empty_secret(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.cloud_auth_allows_empty_secret())
    }

    /// Zero-leak chat intercept for active guided VM login sessions.
    /// Returns `true` when `text` was consumed as a code/callback URL or cancel phrase: pushes only
    /// a neutral `Entry::Notice` (never `Entry::User(raw)`), records nothing in history, and never
    /// forwards to the LLM.
    pub(in crate::tui) fn try_intercept_cloud_auth(&mut self, text: &str) -> bool {
        let Some(engine) = self.engine.as_ref() else { return false };
        let Some(outcome) = engine.cloud_auth_intercept_chat(text) else { return false };
        let message = match outcome {
            Ok(msg) => msg,
            Err(why) => format!("No se pudo enviar la entrada al login de la VM: {why}"),
        };
        self.log.push(Entry::Notice(message));
        self.rendered.take();
        self.scroll.set(0);
        true
    }

    /// Delivers the masked `/codigo` secret directly to the VM login PTY and wipes it immediately.
    pub(in crate::tui) fn submit_cloud_auth_secret(&mut self, mut secret: Secret) -> bool {
        let result = match self.engine.as_ref() {
            Some(engine) => engine.submit_cloud_auth_code(secret.expose()),
            None => Err("No hay chat activo para enviar el código a la VM.".into()),
        };
        secret.wipe();
        match result {
            Ok(msg) => {
                self.note = None;
                self.log.push(Entry::Notice(msg));
                self.rendered.take();
                self.scroll.set(0);
                true
            }
            Err(why) => {
                self.tell(format!("No se pudo enviar el código a la VM: {why}"));
                false
            }
        }
    }

    /// The secret entry just opened for `target`: what it asks for and how it ends. Says nothing of a key (none is typed yet).
    pub(in crate::tui) fn key_prompt(&mut self, target: crate::tui::keys::SecretTarget) {
        if target == crate::tui::keys::SecretTarget::CloudAuth {
            self.tell("Pega el código de verificación para la VM (oculto; no se guarda ni se envía al modelo). Enter envía · Esc cancela.".into());
            return;
        }
        self.tell(format!("Escribe o pega la clave de {}: no se muestra, se valida y se guarda en el almacén del sistema. Enter guarda · Esc cancela.", target.label()));
    }

    /// Enter on the secret entry with nothing typed: it stays open; nothing is checked, stored or audited.
    pub(in crate::tui) fn key_empty(&mut self) {
        self.tell(KEY_EMPTY.to_owned());
    }

    /// `/key <other>` or `/key` with more than one word: a fixed refusal; nothing is written.
    pub(in crate::tui) fn key_refused(&mut self) {
        self.note = Some(KEY_USAGE.to_owned());
        self.refresh_engine_view();
    }

    /// Submit of the secret entry: checks the format, writes through the credential store and audits it
    /// (`deepseek_key` / `anthropic_key` / `openai_key` / `<id>_key` of a compat engine, payload `set`, never the key or its length): `pending` before,
    /// `ok` or `error` after. The note says what happened in the same redraw and success is shown only after the write.
    /// The buffer is wiped before returning.
    pub(in crate::tui) fn set_api_key(&mut self, target: crate::tui::keys::SecretTarget, mut secret: Secret) -> bool {
        if target == crate::tui::keys::SecretTarget::CloudAuth {
            return self.submit_cloud_auth_secret(secret);
        }
        let (note, stored) = self.store_key_for(target, &secret);
        self.note = Some(note);
        secret.wipe();
        self.refresh_engine_view();
        stored
    }

    #[cfg(test)]
    pub(in crate::tui) fn set_deepseek_key(&mut self, secret: Secret) -> bool {
        self.set_api_key(crate::tui::keys::SecretTarget::DeepSeek, secret)
    }

    fn store_key_for(&self, target: crate::tui::keys::SecretTarget, secret: &Secret) -> (String, bool) {
        use crate::tui::keys::SecretTarget;
        let Some(backend) = self._backend.as_ref() else { return (NO_KEY_CHAT.to_owned(), false) };
        let Some(memory) = backend.assistant.memory() else { return (NO_KEY_CHAT.to_owned(), false) };
        let (action_kind, label) = match target {
            SecretTarget::DeepSeek => (KEY_ACTION, "DeepSeek"),
            SecretTarget::Anthropic => (crate::assistant::api::Engine::Anthropic.audit_kind().expect("a keyed engine"), "Anthropic"),
            SecretTarget::OpenAi => (crate::assistant::api::Engine::OpenAi.audit_kind().expect("a keyed engine"), "OpenAI"),
            SecretTarget::Compat(id) => (crate::assistant::api::Engine::Compat(id).audit_kind().expect("a keyed engine"), target.label()),
            SecretTarget::OpenCodeGo => (crate::opencode_go_usage::AUDIT_KIND, target.label()),
            SecretTarget::CloudAuth => {
                return ("El código de login de la VM se envía directamente a la máquina, no al almacén local de claves.".into(), false);
            }
        };
        if target == SecretTarget::DeepSeek && self.keys.is_none() {
            return (NO_KEY_CHAT.to_owned(), false);
        }
        let id = uuid::Uuid::new_v4().to_string();
        let audit = |status: &str| AuditEntry {
            id: id.clone(), timestamp: crate::collector::now_ms(), action_kind: action_kind.into(), target_session: None,
            payload: "set".into(), approved_by_user: true, execution_status: status.into(),
        };
        if memory.audit_insert(&audit("pending")).is_err() {
            return (KEY_AUDIT_OPEN.to_owned(), false);
        }
        let outcome = deepseek_balance::validate_key(secret.expose())
            .map_err(|_| KEY_REJECTED.to_owned())
            .and_then(|validated| match target {
                SecretTarget::DeepSeek => self.keys.as_ref().ok_or_else(|| KEY_NOT_SAVED.to_owned())?.set_key(&validated).map_err(key_not_saved),
                SecretTarget::Anthropic => api_store(crate::assistant::api::Engine::Anthropic).set(&validated).map_err(key_not_saved),
                SecretTarget::OpenAi => api_store(crate::assistant::api::Engine::OpenAi).set(&validated).map_err(key_not_saved),
                SecretTarget::Compat(id) => api_store(crate::assistant::api::Engine::Compat(id)).set(&validated).map_err(key_not_saved),
                SecretTarget::OpenCodeGo => opencode_go_store().set(&validated).map_err(key_not_saved),
                SecretTarget::CloudAuth => Err("El código de login de la VM no se guarda en el almacén local de claves.".into()),
            });
        let closed = memory.audit_update_status(&id, if outcome.is_ok() { "ok" } else { "error" });
        match (outcome, closed) {
            (Ok(()), Ok(())) => (format!("Clave de {label} guardada."), true),
            (Ok(()), Err(_)) => (format!("Clave de {label} guardada, pero no se pudo cerrar su registro de auditoría."), true),
            (Err(note), _) => (note, false),
        }
    }

    /// No chat: the panel shows `reason` (fixed words) and nothing is ever sent.
    pub(in crate::tui) fn unavailable(reason: &str) -> Self {
        let mut log = Log::default();
        log.push(Entry::Notice(reason.to_owned()));
        Self { recent_surface: None, last_written: None, written: None, origins: Default::default(), edits: false, selected: None, selected_folder: None, selected_folder_known: false, autonomy_badge: None, mission_cache: RefCell::default(), last_total_rows: Cell::new(None), draft_rows: Cell::new(0), last_input_origin: None, log, arrivals: Vec::new(), merges: Default::default(), orders: Default::default(), dock: Default::default(), job_lines_watcher: None, live_test: Default::default(), rendered: RefCell::default(), selection_held: Cell::new(false), host: None, live_hidden: None, engine: None, events: None, turn: None, state: STATE_IDLE, memory_state: "unavailable", note: None, note_expires: None, frame: 0, cancelling: false, asking: false, scroll: Cell::new(0), view: Cell::new(DEFAULT_VIEW), mark: 0, keys: None, _backend: None, view_cache: EngineView::empty(), requests: Vec::new(), watch: watch::Watch::default(), profile: None, last_submitted: None, last_images: Vec::new(), long_told: None, told_reader: None, exports: None, spend: None, quota: None, queue: VecDeque::new(), pending_tasks: Vec::new(), integration_progress: None, integrations: None, question: None, form: None, waiting: None, computer_tick: Cell::new(None), desktop: None, scoped_approval: None, picked: None, pending_choice: None, running: Default::default(), find: None, shell: None, shell_runner: Arc::new(crate::tui::shell::System), shell_timeout: crate::tui::shell::TIMEOUT, voice: None, voice_dir: None, voice_session: None, voice_on_desktop: false, asides: Vec::new() }
    }

    /// First run: one non-blocking note suggesting `/setup`, only while `none_ready` and never after it was shown once. The offer
    /// is taken in the database (`claim_setup_offer`), so the next start stays quiet; without a database nothing is said.
    pub(in crate::tui) fn offer_setup_if(&mut self, none_ready: impl FnOnce() -> bool) -> bool {
        let Some(memory) = self._backend.as_ref().and_then(|b| b.assistant.memory()) else { return false };
        if memory.setup_offer_shown() || !none_ready() || !memory.claim_setup_offer(crate::collector::now_ms()) { return false; }
        self.log.push(Entry::Notice(FIRST_RUN_SETUP.to_owned()));
        self.rendered.take();
        true
    }

    /// `offer_setup_if` for the real machine: no engine is ready when none of the seven can answer.
    pub(in crate::tui) fn offer_setup_once(&mut self) -> bool {
        self.offer_setup_if(|| crate::setup::provider::none_ready(&crate::setup::Env::system()))
    }

    /// `/setup` inside the TUI: the diagnosis and the exact command of every step. The interactive flow needs the plain terminal.
    fn setup_command(&mut self, arg: &str) {
        if !arg.trim().is_empty() {
            self.note = Some(commands::direct::usage_note("setup"));
            return;
        }
        self.note = None;
        self.print(("Configuración de AETHER".into(), crate::setup::guidance(&crate::setup::Env::system())));
    }

    /// For a session that has nothing to build the chat from.
    pub(in crate::tui) fn no_session() -> Self {
        Self::unavailable(NO_SESSION)
    }

    /// The user's messages of the conversation on screen, oldest first: what Up recalls after a restart (`keys` rule 12).
    pub(in crate::tui) fn sent_messages(&self) -> Vec<String> {
        self.log.sent_messages()
    }

    pub(in crate::tui) fn log(&self) -> &Log {
        &self.log
    }

    pub(in crate::tui) fn busy(&self) -> bool {
        self.turn.is_some()
    }

    /// An explicit web control must not queue behind an active turn or an unanswered local question.
    pub(in crate::tui) fn web_action_ready(&self) -> bool {
        !self.busy() && !self.question_waits()
    }

    /// Pinned rows for the active integration or an ordinary live multi-step plan.
    pub(in crate::tui) fn progress_rows(&self, figure: bool) -> usize {
        if let Some(steps) = self.integration_progress.as_ref().filter(|steps| !steps.is_empty()) {
            return 1 + steps.len().min(3);
        }
        if !(self.busy() || self.asking) { return 0; }
        // The figure already shows a live constellation for untouched tasks,
        // including queued follow-ups. Replace it only once there is activity.
        self.log.progress_plan().filter(|plan| plan.shown() && (!figure || !plan.unstarted()))
            .map_or(0, |plan| plan.steps_len().min(3).saturating_add(1))
    }

    /// Whether the box at the top right of a conversation in `body` tells the steps, so that nothing else has to. Beside the
    /// figure the steps that nobody counts are its constellation.
    pub(super) fn plan_boxed(&self, body: ratatui::layout::Rect, figure: bool) -> bool {
        self.integration_progress.as_ref().is_none_or(Vec::is_empty) && self.orders.tells_plan(body)
            && (!figure || self.log.progress_plan().is_some_and(|plan| plan.is_declared()))
    }

    /// The steps of the request in course go to that box: while Aether is at them, while it waits for the user and, if some
    /// were left, until the next message. True when it says something else.
    fn box_plan(&mut self) -> bool {
        let working = self.turn.is_some() || self.dock.holds(&self.conversation_key());
        let asking = self.turn.is_none() && (self.asking || self.form.is_some());
        self.orders.tell(self.log.progress_plan(), asking, working, crate::collector::now_ms())
    }

    pub(in crate::tui) fn progress_lines(&self, width: usize, rows: usize) -> Vec<ratatui::text::Line<'static>> {
        if let Some(steps) = self.integration_progress.as_ref().filter(|steps| !steps.is_empty()) {
            return super::constellation::progress::integration_lines(steps, width, rows);
        }
        if !(self.busy() || self.asking) { return Vec::new(); }
        self.log.progress_plan().map_or_else(Vec::new, |plan| plan.progress_lines(width, rows, &self.pending_tasks))
    }

    /// Whether something moves on screen: a live row with a spinner, of a running turn (and its tool row) or a running
    /// `!` line, or an entry that just arrived and settles.
    pub(in crate::tui) fn moving(&self) -> bool {
        self.turn.is_some() || self.shell.is_some() || !self.arrivals.is_empty()
    }

    /// `arrival` is now the newest entry of its kind. Only what the user sees arrive settles: with the view scrolled up,
    /// or held by a selection, it is simply there; and what a resumed conversation shows was there already.
    fn arrive(&mut self, arrival: super::Arrival) {
        if self.scroll.get() > 0 || self.selection_held.get() { return; }
        self.arrivals.retain(|(kind, ..)| *kind != arrival);
        self.arrivals.push((arrival, Instant::now(), 0));
    }

    /// What settles now and the frame each is at.
    pub(super) fn arriving(&self) -> impl Iterator<Item = (super::Arrival, usize)> + '_ {
        self.arrivals.iter().map(|(arrival, _, frame)| (*arrival, *frame))
    }

    /// Moves the arrivals to the frame of now and forgets the ones that ended, so the loop rests again; whether any did.
    fn animate_arrivals(&mut self) -> bool {
        let mut moved = false;
        self.arrivals.retain_mut(|(arrival, since, frame)| {
            let now = (since.elapsed().as_millis() / FRAME.as_millis()) as usize;
            moved |= std::mem::replace(frame, now) != now;
            now < arrival.frames()
        });
        moved
    }

    /// A confirmation is waiting for the user's answer.
    pub(in crate::tui) fn asking(&self) -> bool {
        self.asking
    }

    pub(in crate::tui) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Engram's state as of the last `poll` (`Aether::memory_status`: available | offline | unknown | unavailable); the
    /// telemetry bar draws it as a chip. A cached word: drawing never probes anything.
    pub(in crate::tui) fn memory_state(&self) -> &'static str {
        self.memory_state
    }

    /// What AETHER is doing: its last announced state while a turn runs or a question waits, else `reposo`.
    #[cfg(test)]
    pub(in crate::tui) fn state_word(&self) -> String {
        if self.busy() || self.asking { format!("{}…", self.state) } else { STATE_IDLE.to_owned() }
    }

    /// The running turn, as its live row shows it; `None` at rest.
    pub(in crate::tui) fn activity(&self) -> Option<Activity> {
        let turn = self.turn.as_ref()?;
        let secs = (self.frame as u64).saturating_mul(FRAME.as_millis() as u64) / 1000;
        let state = if turn.step.is_none() { self.state }
            else if self.asking { "esperando" }
            else if let Some(call) = self.running.calls.last() {
                if call.secs() >= 2 { "resultado" } else { "herramienta" }
            } else { turn.phase };
        // The running turn's own engine; the header's (the next turn's) only for a turn started with none known.
        let engine = turn.engine_label.as_deref().or(self.view_cache.label.as_deref());
        // Once the turn says its steps, a row of its own says what is in course or whom it waits for (`process::now`).
        let said = turn.step.is_some() || !self.running.is_empty();
        let progress = if said || self.cancelling || matches!(state, "hablando" | "esperando" | "peligro") { None }
        else { long_wait_progress(turn.started.elapsed(), engine) };
        Some(Activity { step: turn.step, state, frame: self.frame, secs, cancelling: self.cancelling, progress })
    }

    /// What the running turn is at; `None` at rest.
    pub(super) fn running(&self) -> Option<&running::Running> { self.turn.as_ref().map(|_| &self.running) }

    /// How the wait for the model goes; `None` while the turn is at anything else.
    pub(super) fn wait(&self) -> Option<Wait> {
        let turn = self.turn.as_ref().filter(|turn| turn.step.is_some() && matches!(turn.phase, "pensando" | "hablando"))?;
        let asked = turn.asked.filter(|_| self.running.is_empty() && !self.asking && !self.cancelling)?;
        // What it said before it was asked again is of another wait.
        let heard = turn.heard.filter(|at| *at >= asked).map(|at| at.elapsed());
        Some(Wait { model: turn.model.clone(), asked: asked.elapsed(), heard })
    }

    #[cfg(test)]
    pub(in crate::tui) fn with_model(mut self, model: &str) -> Self {
        if let Some(turn) = &mut self.turn { turn.model = Some(model.to_owned()); }
        self
    }

    pub(super) fn waiting_step(&self) -> Option<aether::EngineStep> {
        self.question?.step
    }

    /// The open question, as its live row shows it; `None` while a turn runs (its own row is the live one) and once it
    /// was answered, cancelled or expired.
    pub(in crate::tui) fn waiting(&self) -> Option<Waiting> {
        self.waiting.filter(|_| self.asking && self.turn.is_none())
    }

    /// The user's task on the desktop while it lasts (`aether::pilot`), whether or not a turn runs.
    pub(in crate::tui) fn desktop(&self) -> Option<&aether::pilot::Progress> {
        self.desktop.as_ref()
    }

    /// The same, for the preview scenes (a real panel reads it in `poll`).
    #[cfg(test)]
    pub(in crate::tui) fn with_desktop(mut self, task: aether::pilot::Progress) -> Self {
        self.desktop = Some(task);
        self
    }

    /// Reads that task and, for each one that ended, puts its line in the log. Whether the log changed and whether only
    /// what is drawn around it did.
    fn poll_desktop(&mut self) -> (bool, bool) {
        let Some(backend) = &self._backend else { return (false, false) };
        let (task, over) = (backend.aether.pilot_progress(), backend.aether.pilot_take_over());
        for task in &over { self.log.push_background(Entry::Notice(super::process::desktop_over(task))); }
        let moved = self.desktop != task;
        self.desktop = task;
        (!over.is_empty(), moved)
    }

    /// The newest tool the running turn uses and what it acts on (S14), as the engine announced them; `None` at rest and
    /// between tools.
    #[cfg(test)]
    pub(in crate::tui) fn using(&self) -> Option<(&str, &str)> {
        self.running()?.calls.last().map(|call| (call.tool.as_str(), call.hint.as_str()))
    }

    pub(super) fn dispatch_refusal(&self) -> Option<&'static str> {
        self.turn.as_ref()?.dispatch_refusal.filter(|_| !self.cancelling && !self.asking)
    }

    /// Advances the live rows and expires a temporary note. True when either needs a redraw; separate from event polling.
    pub(in crate::tui) fn animate(&mut self) -> bool {
        // A running `!` line has a live row of its own (S14), whether or not a turn runs.
        let shell = self.animate_shell() | self.animate_arrivals() | self.merges.animate();
        let mut expired = false;
        if let Some((deadline, timed_note)) = self.note_expires.as_ref() {
            // Legacy command handlers can replace the text directly. Their note has no deadline.
            if self.note.as_ref() != Some(timed_note) {
                self.note_expires = None;
            } else if Instant::now() >= *deadline {
                self.note_expires = None;
                self.note = None;
                expired = true;
            }
        }
        let Some(turn) = &self.turn else { return shell || expired };
        let frame = (turn.started.elapsed().as_millis() / FRAME.as_millis()) as usize;
        (std::mem::replace(&mut self.frame, frame) != frame) || shell || expired
    }

    /// Puts the live row at `frame` without waiting for the clock.
    #[cfg(test)]
    pub(in crate::tui) fn set_frame(&mut self, frame: usize) {
        self.frame = frame;
    }

    /// The Engram state the bar shows, for the preview scenes (a real panel reads it in `poll`).
    #[cfg(test)]
    /// A sample conversation whose answers carry what an engine reports about them: `model` and `effort` on every
    /// finished answer, and the times of `elapsed_ms` in order, oldest answer first.
    #[cfg(test)]
    pub(in crate::tui) fn answered_by(mut self, model: &str, effort: Option<&str>, elapsed_ms: &[u64]) -> Self {
        let answers: Vec<usize> = self.log.entries.iter().enumerate()
            .filter(|(_, entry)| matches!(entry, Entry::Aether { is_final: true, .. })).map(|(index, _)| index).collect();
        for (nth, index) in answers.into_iter().enumerate() {
            self.log.annotate_answer(index, Some(model.to_owned()), effort.map(str::to_owned), elapsed_ms.get(nth).copied());
        }
        self.rendered.take();
        self
    }

    pub(in crate::tui) fn with_memory_state(mut self, state: &'static str) -> Self {
        self.memory_state = state;
        self
    }

    /// Rows the view is above the newest one (0: pinned to the bottom).
    pub(in crate::tui) fn scroll_offset(&self) -> usize {
        self.scroll.get()
    }

    /// Entries that arrived while the view was scrolled up (shown as `↓ N nuevos`); 0 at the bottom.
    pub(in crate::tui) fn unseen(&self) -> usize {
        if self.scroll.get() == 0 { 0 } else { self.log.pushed().saturating_sub(self.mark) }
    }

    /// The body of the conversation in `inner`, with the rows under the transcript; nothing while another view covers it.
    fn body_area(&self, inner: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
        (!self.integrations_cover()).then(|| super::pinned_layout(self.over_form(self.live_test.areas(inner).0), self).parts.body)
    }

    /// The cells that the list of orders covers of the conversation: what is under them takes no click and is not marked.
    pub(in crate::tui) fn orders_area(&self, inner: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
        self.orders.area(self.body_area(inner)?)
    }

    /// A press at `at`; false when it is not on the list of orders.
    pub(in crate::tui) fn orders_click(&mut self, inner: ratatui::layout::Rect, at: ratatui::layout::Position) -> bool {
        self.body_area(inner).is_some_and(|body| self.orders.click(body, at))
    }

    /// Visible log rows in the last frame, not the sky, header, live status, footer or scroll thumb.
    /// Use the renderer's recorded viewport and its wrapping helper so selection follows scroll and layout.
    pub(in crate::tui) fn transcript_area(&self, inner: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
        let body = self.body_area(inner)?;
        let (width, talk) = self.view.get();
        let rows = if self.scroll.get() == 0 {
            self.cached_rendered_len()
                .map(|len| len.min(talk))
                .unwrap_or_else(|| super::visible_rows_count(&self.log, width, talk))
        } else {
            super::visible_rows_count(&self.log, width, self.scroll.get().saturating_add(talk)).saturating_sub(self.scroll.get()).min(talk)
        };
        if rows == 0 || body.width < 2 {
            return None;
        }
        Some(ratatui::layout::Rect::new(
            body.x,
            body.y + talk.saturating_sub(rows) as u16,
            body.width - 1,
            rows as u16,
        ))
    }

    pub(in crate::tui) fn has_action_target(&self) -> bool {
        self.has_picked() || self.has_hover()
    }

    pub(in crate::tui) fn has_hover(&self) -> bool {
        self.log.details.hovered.is_some()
    }

    pub(in crate::tui) fn has_picked(&self) -> bool {
        self.log.details.picked.is_some()
    }

    pub(in crate::tui) fn has_final_answer(&self) -> bool {
        self.log.entries.iter().rev().any(|entry| matches!(entry, Entry::Aether { is_final: true, .. }))
    }

    fn render_key(&self) -> RenderKey {
        (self.view.get().0, crate::tui::interface::design())
    }

    pub(super) fn cached_rendered_len(&self) -> Option<usize> {
        self.rendered.borrow().get(self.render_key()).map(|entry| entry.1.len())
    }

    pub(super) fn last_total_rows(&self, width: usize) -> Option<usize> {
        let of = (width, crate::tui::interface::design());
        self.last_total_rows.get().filter(|(drawn, _)| *drawn == of).map(|(_, total)| total)
    }

    pub(super) fn note_total_rows(&self, width: usize, total: usize) {
        self.last_total_rows.set(Some(((width, crate::tui::interface::design()), total)));
    }

    pub(super) fn note_draft_rows(&self, rows: usize) {
        self.draft_rows.set(rows);
    }

    /// Shared bounded layout for logical selection; no layout work on unchanged redraws.
    pub(in crate::tui) fn rendered_rows(&self) -> Rc<Vec<Line<'static>>> {
        let of = self.render_key();
        let mut cache = self.rendered.borrow_mut();
        let entry = cache.get_or_insert(of, |had_prior| {
            #[cfg(test)]
            super::super::perf::layout_panel_miss(had_prior);
            #[cfg(not(test))]
            let _ = had_prior;
            super::laid_out(&self.log, of.0)
        });
        self.last_total_rows.set(Some((of, entry.1.len())));
        Rc::clone(&entry.1)
    }

    /// Where the newest entries a frame paints over are in those rows.
    pub(super) fn newest(&self) -> super::Newest {
        self.rendered_rows();
        self.rendered.borrow().get(self.render_key()).map(|entry| entry.2.newest.clone()).unwrap_or_default()
    }

    /// Where each message of the user's starts in those rows, counted from the newest row, the newest first.
    pub(super) fn turns(&self) -> Vec<usize> {
        self.rendered_rows();
        self.rendered.borrow().get(self.render_key()).map(|entry| entry.2.questions.clone()).unwrap_or_default()
    }

    pub(in crate::tui) fn transcript_top(&self) -> usize {
        self.rendered_rows().len().saturating_sub(self.scroll.get()).saturating_sub(self.view.get().1)
    }

    pub(in crate::tui) fn hold_selection(&self, held: bool) {
        self.selection_held.set(held);
    }

    /// Called by the draw: the size of the text area.
    pub(in crate::tui) fn set_view(&self, width: usize, height: usize) {
        #[cfg(test)]
        super::super::perf::layout_chat_frame(width);
        self.view.set((width, height));
        if self.scroll.get() > 0 {
            if let Some(total) = self.cached_rendered_len() {
                self.scroll.set(self.scroll.get().min(total.saturating_sub(self.clear_rows())));
            } else {
                let extent = self.scroll.get().saturating_add(height);
                let laid = super::visible_rows_count(&self.log, width, extent);
                if laid < extent { self.scroll.set(self.scroll.get().min(laid.saturating_sub(self.clear_rows()))); }
            }
        }
    }

    /// Whether the conversation overflows its current viewport, without forcing a full-log layout when pinned at `scroll == 0`.
    pub(in crate::tui) fn can_scroll(&self) -> bool {
        if self.scroll.get() > 0 {
            return true;
        }
        let (width, height) = (self.view.get().0, self.clear_rows());
        if let Some(len) = self.cached_rendered_len() {
            return len > height;
        }
        super::exceeds_height(&self.log, width, height)
    }

    /// Rows of the conversation above the view when it is pinned to the bottom (0: everything fits), with the ones that the
    /// list of orders covers: the oldest can be brought below it too.
    pub(in crate::tui) fn max_scroll(&self) -> usize {
        self.rendered_rows().len().saturating_sub(self.clear_rows())
    }

    /// The rows of the view below the list of orders, which covers the first ones. A jump leaves what it looks for on the first
    /// of these, and a page turns so many: nothing goes by without having been in sight.
    pub(super) fn clear_rows(&self) -> usize {
        self.view.get().1.saturating_sub(self.orders.covered()).max(1)
    }

    /// Moves the view `lines` rows: positive towards older messages, negative towards the newest (the mouse wheel of T18b
    /// uses it too). Clamped to the log; reaching the bottom pins the view again.
    pub(in crate::tui) fn scroll_by(&mut self, lines: isize) {
        let now = self.scroll.get();
        let next = if lines >= 0 {
            let requested = now.saturating_add(lines.unsigned_abs());
            if self.cached_rendered_len().is_none() {
                // Bound layout to the visible extent plus the requested offset, avoiding a cached full-log walk on
                // ordinary wheel/page motion while still clamping very large jumps exactly.
                let height = self.view.get().1;
                let extent = requested.saturating_add(height);
                let laid = super::visible_rows_count(&self.log, self.view.get().0, extent);
                if laid < extent { requested.min(laid.saturating_sub(self.clear_rows())) } else { requested }
            } else {
                requested.min(self.max_scroll())
            }
        } else { now.saturating_sub(lines.unsigned_abs()) };
        if now == 0 && next > 0 {
            self.mark = self.log.pushed();
        }
        self.scroll.set(next);
    }

    /// A chat scroll key (`keys` rule 6).
    pub(in crate::tui) fn scroll(&mut self, key: Scroll) {
        let page = self.clear_rows().saturating_sub(1).max(1) as isize;
        match key {
            Scroll::PageUp => self.scroll_by(page),
            Scroll::PageDown => self.scroll_by(-page),
            Scroll::LineUp => self.scroll_by(LINE_STEP as isize),
            Scroll::LineDown => self.scroll_by(-(LINE_STEP as isize)),
            Scroll::PreviousQuestion | Scroll::NextQuestion => {
                self.rendered_rows();
                let now = self.scroll.get();
                let top = now + self.clear_rows() - 1;
                let target = self.rendered.borrow().get(self.render_key()).and_then(|entry| {
                    let mut starts = entry.2.questions.iter().copied();
                    if key == Scroll::PreviousQuestion {
                        starts.find(|&up| up > top)
                    } else {
                        starts.rfind(|&up| up < top)
                    }
                });
                if let Some(up) = target {
                    self.scroll_by(up as isize - top as isize);
                }
            }
            Scroll::Top => self.scroll_by(isize::MAX),
            Scroll::Bottom => self.scroll_by(isize::MIN),
        }
    }

    /// Enter on a plain line (commands never get here). Starts the background turn unless one runs.
    pub(in crate::tui) fn submit(&mut self, text: &str) -> Submit {
        self.submit_scoped(text, None)
    }

    /// `submit` with the Radar row the user has selected, so AETHER answers "esta sesión" about the right one. While a
    /// turn runs the message is queued with that row (S14) and sent by `poll` once the turns before it end.
    pub(in crate::tui) fn submit_scoped(&mut self, text: &str, session: Option<&str>) -> Submit {
        self.submit_with_origin(text, Vec::new(), session, None)
    }

    /// Plain input accepted by the key machine gets a unique receipt, even for duplicate lines.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::tui) fn submit_input(&mut self, text: &str, session: Option<&str>) -> Submit {
        self.submit_input_with_images(text, Vec::new(), session)
    }

    /// Submit with the small semantic snapshot of the selected AETHER view. The snapshot
    /// is captured by the caller at Enter and is carried with queued input unchanged.
    pub(in crate::tui) fn submit_input_with_situation(&mut self, text: &str, session: Option<&str>, situation: Option<crate::aether::visible_context::UiSituation>) -> Submit {
        self.told_over_the_line(&[]);
        let origin = Arc::new(OnceLock::new());
        let submitted = self.submit_observed(text, Vec::new(), session, Some(origin.clone()), false, situation);
        if matches!(submitted, Submit::Sent | Submit::Queued) { self.last_input_origin = Some(origin); }
        submitted
    }

    /// Do not quote the radar, a card, or a selection spanning multiple turns.
    pub(in crate::tui) fn selected_answer(&self, selection: &mut crate::tui::selection::Selection) -> Option<String> {
        let rows = self.rendered_rows();
        let count = rows.len();
        selection.refresh(rows);
        let (first, last) = selection.transcript_range()?;
        let cache = self.rendered.borrow();
        let inside = cache.get(self.render_key())?.2.answers.iter().any(|block| {
            let start = count.saturating_sub(block.up + 1);
            first >= start && last < start + block.rows
        });
        if !inside { return None; }
        selection.transcript_text(4 * (crate::tui::keys::QUOTE_LIMIT + 1))
    }

    /// Check again on Enter: a question may have arrived after the selection.
    pub(in crate::tui) fn submit_quoted(&mut self, text: &str, images: Vec<String>, session: Option<&str>) -> Submit {
        self.submit_quoted_with_situation(text, images, session, None)
    }

    pub(in crate::tui) fn submit_quoted_with_situation(&mut self, text: &str, images: Vec<String>, session: Option<&str>, situation: Option<crate::aether::visible_context::UiSituation>) -> Submit {
        if self.question_waits() {
            self.note = Some("Hay una confirmación pendiente. Alt+C quita la cita antes de responder.".to_owned());
            return Submit::Unavailable;
        }
        self.submit_input_with_images_and_situation(text, images, session, situation)
    }

    /// `submit_input` of a message with images (aether-documents-and-images S4): `images` are the paths of its `[Imagen #N]`
    /// markers, in order, sent or queued with it.
    pub(in crate::tui) fn submit_input_with_images(&mut self, text: &str, images: Vec<String>, session: Option<&str>) -> Submit {
        self.submit_input_with_images_and_situation(text, images, session, None)
    }

    pub(in crate::tui) fn submit_input_with_images_and_situation(&mut self, text: &str, images: Vec<String>, session: Option<&str>, situation: Option<crate::aether::visible_context::UiSituation>) -> Submit {
        self.told_over_the_line(&images);
        let origin = Arc::new(OnceLock::new());
        let submitted = self.submit_observed(text, images, session, Some(origin.clone()), false, situation);
        if matches!(submitted, Submit::Sent | Submit::Queued) { self.last_input_origin = Some(origin); }
        submitted
    }

    /// A successfully submitted shell line is local input, never an API submission.
    pub(in crate::tui) fn accepted_shell_input(&mut self) {
        self.last_input_origin = Some(Arc::new(OnceLock::from(true)));
    }

    fn submit_with_origin(&mut self, text: &str, images: Vec<String>, session: Option<&str>, prompt_save: Option<Arc<OnceLock<bool>>>) -> Submit {
        self.submit_as(text, images, session, prompt_save, false)
    }

    /// `submit_with_origin`, typed (`voice` false) or spoken (voz-windows D4).
    fn submit_as(&mut self, text: &str, images: Vec<String>, session: Option<&str>, prompt_save: Option<Arc<OnceLock<bool>>>, voice: bool) -> Submit {
        self.submit_observed(text, images, session, prompt_save, voice, None)
    }

    fn submit_observed(&mut self, text: &str, images: Vec<String>, session: Option<&str>, prompt_save: Option<Arc<OnceLock<bool>>>,
        voice: bool, situation: Option<crate::aether::visible_context::UiSituation>) -> Submit {
        let written = self.written.take();
        let Some(engine) = self.engine.clone() else {
            return Submit::Unavailable;
        };
        let text = text.trim();
        if text.is_empty() {
            return Submit::Empty;
        }
        use crate::voice::text::{leading_stop, typed_stop, Halt};
        let typed = !voice && images.is_empty();
        // «Cancelar» may be one of the options on screen: picked, it is the choice and stops nothing.
        let choice = self.picked_label(text);
        let halt = if typed && choice.is_none() { typed_stop(text) } else { None };
        if halt == Some(Halt::Everything) {
            if let Some(origin) = prompt_save { let _ = origin.set(false); }
            self.stop_everything(Some(text));
            return Submit::Sent;
        }
        // Only a direct keyboard line controls processes: do this before question handling and queueing,
        // but never reinterpret an attachment or spoken message as a command.
        if typed && self.control_process(text) {
            if let Some(origin) = prompt_save { let _ = origin.set(false); }
            return Submit::Sent;
        }
        if !voice && images.is_empty() && text.eq_ignore_ascii_case("cambiar modelo") {
            if let (Some(engine), Some(id)) = (self.engine.as_ref(), self.scoped_approval.as_deref()) {
                if self.asking && engine.reopen_launch_selection(id) {
                    self.asking = false;
                    self.question = None;
                    self.scoped_approval = None;
                    self.note = Some("Elige otra vez en la pantalla de inicio.".into());
                    return Submit::Sent;
                }
            }
        }
        let cuts = halt == Some(Halt::Turn) && self.turn.is_some();
        // While the desktop is open, what the user says is for it, at once and also in the middle of a turn. An image and the
        // answer to a question of the chat are still the chat's. So is the word that cuts the turn, which stops the desktop
        // too, as Ctrl+X does, unless it is the «no» to what the desktop asks.
        let desktop = self._backend.as_ref().filter(|b| images.is_empty() && !self.question_waits() && (!cuts
            || b.aether.pilot_asks() && crate::aether::protocol::parse_answer(text) == crate::aether::protocol::Answer::No));
        if desktop.is_some_and(|b| b.aether.pilot_hears(text, voice)) {
            self.show_desktop_words(text, voice);
            return Submit::Sent;
        }
        // The card of a command that ran beside the turn is answered now: what the card expects comes first.
        if typed && self.turn.is_some() && self.answer_beside(&engine, text) {
            if let Some(origin) = prompt_save { let _ = origin.set(false); }
            return Submit::Sent;
        }
        // A word that only says stop cuts the turn at once, like Ctrl+X. With no turn it answers the card that waits, or is
        // a message like any other.
        if cuts {
            if let Some(origin) = prompt_save { let _ = origin.set(false); }
            self.show_desktop_words(text, voice);
            self.escape();
            return Submit::Sent;
        }
        // Words for an order need no turn: it goes on by itself, whatever the chat is doing.
        if let Some(deed) = (typed && choice.is_none() && written.is_none()).then(|| engine.order_control(text)).flatten() {
            if let Some(origin) = prompt_save { let _ = origin.set(false); }
            self.show_desktop_words(text, false);
            self.run_aside(engine, false, move |_| { deed(); Ok(Finished::default()) });
            return Submit::Sent;
        }
        let length = text.chars().count();
        if let Some(max) = engine.message_chars().filter(|max| !voice && length > *max) {
            if self.long_told.as_deref() != Some(text) {
                self.long_told = Some(text.to_owned());
                self.note = Some(format!("Tu mensaje tiene {length} caracteres y este motor lee hasta {max}: no llegarían los últimos {}. Acórtalo o divídelo; si lo envías otra vez así, va recortado.", length - max));
                return Submit::TooLong;
            }
        }
        self.long_told = None;
        let view = if voice || self.asking { None } else { self.chat_view_with_situation(text, situation) };
        self.recent_surface = None;
        let mut message = Queued { text: text.to_owned(), choice, view, images, session: session.map(str::to_owned), prompt_save, voice, offered: None, written };
        if self.turn.is_some() || self.halting() {
            // «Para, usa la otra rama»: the turn stops now and the whole line goes next.
            if typed && self.turn.is_some() && message.choice.is_none() && leading_stop(text) { self.escape(); }
            message.offered = self.offer(&*engine, &message);
            self.queue.push_back(message);
            return Submit::Queued;
        }
        if self.send_now(engine, message) { Submit::Sent } else { Submit::Unavailable }
    }

    /// Words the desktop took: they stay in the conversation, and the voice is free to listen again.
    fn show_desktop_words(&mut self, text: &str, voice: bool) {
        let shown = if voice { format!("{VOICE_MARK}{text}") } else { text.to_owned() };
        self.log.push(Entry::User(super::Sent::at(&shown, crate::collector::now_ms())));
        self.rendered.take();
        if let Some(voice) = self.voice.as_ref().filter(|_| voice) { voice.turn_ended(); }
    }

    /// The one way a message reaches the engine, typed or queued: a turn on the background thread, the message in the
    /// log. False when the thread could not be started (said in the log).
    fn send_now(&mut self, engine: Arc<dyn Engine>, message: Queued) -> bool {
        let Queued { text, choice, mut view, images, session: scope, prompt_save, voice, offered: _, written } = message;
        let session = scope.clone();
        if let Some(snapshot) = view.as_mut().filter(|snapshot| !snapshot.is_fresh()) {
            // Queued UI evidence is bound to the frame at Enter, not to whatever the UI
            // shows when the queue drains. Expire every captured detail before the engine
            // without resetting `captured_at`, so `"La vista pudo cambiar..."` triggers.
            snapshot.error = None;
            snapshot.banner = None;
            snapshot.chat = Default::default();
            snapshot.situation = None;
            snapshot.recent_surface = None;
            snapshot.expired = true;
            snapshot.clarification_needed = true;
        }
        // It goes with the message also when there is nothing to say of the screen.
        if let Some(written) = &written { view.get_or_insert_with(Default::default).typed = Some(written.clone()); }
        let text = text.as_str();
        // Read before the turn starts: the engine takes the question as soon as it hears the words.
        let answer = crate::aether::protocol::parse_answer(text);
        // A spoken approval never reaches the engine, sent now or from the queue: only the keyboard approves.
        if voice && self.refuse_spoken_approval(text, answer) {
            return true;
        }
        let answers = self.question_waits() && answer != crate::aether::protocol::Answer::Other;
        // The button of the open selector these words choose, typed or sent by the button itself (chat-decision-selector
        // S2c, S2d): it stays lit once the selector closes. If the user typed an unambiguous ordinal («la segunda opción»),
        // forward the matched option label to the engine just as pressing its digit key does.
        let picked = choice.filter(|_| self.question.is_none());
        let meant = picked.as_deref().unwrap_or(text);
        let chosen = self.chosen_button(meant, answer);
        let resolved_label = if self.question.is_none() {
            chosen.and_then(|idx| self.log.open_options().and_then(|labels| labels.get(idx).cloned()))
        } else { None };
        let outgoing = resolved_label.as_deref().unwrap_or(meant);
        // The options it picked from are gone: the number alone would read as one of the new ones.
        let text = if chosen.is_none() { meant } else { text };
        // A message longer than the engine reads is cut there by AETHER, never silently (fix-paste-and-terminal-keys).
        let length = outgoing.chars().count();
        let cut = engine.message_chars().filter(|max| length > *max);
        let said = outgoing.to_owned();
        // A refused image is said before the turn, read from the files' first bytes; the turn tells the model the same.
        let refused = crate::aether::images::refusals(&images);
        let attached = images.clone();
        let started = if voice {
            self.start(engine, STATE_HEARD, move |engine| engine.say_voice(&said, scope.as_deref()).map(|()| Finished::default()))
        } else if let Some(view) = view.filter(|_| !answers && chosen.is_none()) {
            self.start(engine, STATE_HEARD, move |engine| engine.say_with_images_and_view(&said, &attached, scope.as_deref(), prompt_save.as_deref(), &view).map(|()| Finished::default()))
        } else if attached.is_empty() {
            self.start(engine, STATE_HEARD, move |engine| engine.say_with_origin(&said, scope.as_deref(), prompt_save.as_deref()).map(|()| Finished::default()))
        } else {
            self.start(engine, STATE_HEARD, move |engine| engine.say_with_images(&said, &attached, scope.as_deref(), prompt_save.as_deref()).map(|()| Finished::default()))
        };
        if !started {
            return false;
        }
        self.asking = false;
        // The words answer the card or move past it: it is no longer the open one. Should the engine keep the question
        // (a plain «sí» to a dangerous one), the card opens again when the turn ends (`sync_question`).
        if self.question.is_some() {
            self.log.set_card(Card::Closed);
            self.log.answer_card(chosen);
        } else if chosen.is_some() {
            self.log.close_options(chosen);
        }
        // An answer («sí», «no», the dangerous-action phrase) is no message of the user's: `/retry` never resends it.
        // Nor is a spoken one: `/retry` would send what was heard as typed text.
        if !answers && !voice {
            self.last_submitted = Some(text.to_owned());
            (self.last_images, self.last_written) = (images, written);
            if let Some(turn) = &mut self.turn { turn.resendable = true; }
        }
        if let Some(turn) = &mut self.turn { (turn.voice, turn.session) = (voice, session); }
        let shown = if voice { format!("{VOICE_MARK}{text}") } else { text.to_owned() };
        self.log.launch_echo = None;
        if !answers { self.log.plan_open = false; }
        self.log.push(Entry::User(super::Sent::at(&shown, crate::collector::now_ms())));
        self.rendered.take();
        let mut notes = refused;
        if let Some(max) = cut {
            let omitted = length.saturating_sub(max);
            notes.insert(0, format!("Tu mensaje tiene {length} caracteres; con este motor AETHER lee hasta {max}: recibió los primeros {max} (se omitieron {omitted})."));
        }
        if !notes.is_empty() {
            self.tell(notes.join(" "));
        }
        true
    }

    /// Which button of the selector that waits now `text` chooses, if any (0 is the first). For a card it is what the
    /// words mean (`answer`): «sí» in any of its forms is «Sí», «no» is «No», and for a dangerous card only its phrase
    /// is «Autorizar»: a plain yes answers nothing there. For an answer's options it is the label itself,
    /// word for word. Anything else chooses none.
    fn chosen_button(&self, text: &str, answer: crate::aether::protocol::Answer) -> Option<usize> {
        use crate::aether::protocol::Answer;
        match self.question {
            Some(asked) => match (answer, asked.danger) {
                (Answer::Yes, false) | (Answer::Phrase, _) => Some(0),
                (Answer::No, _) => Some(1),
                _ => None,
            },
            None if self.question_waits() => None,
            None => self.log.open_options().and_then(|labels| crate::aether::protocol::resolve_option_choice(text, labels)),
        }
    }

    /// The label of the open options that `text` picks, if any. None while a card waits: what is typed answers it.
    fn picked_label(&self, text: &str) -> Option<String> {
        if self.question.is_some() { return None; }
        let picked = self.chosen_button(text, crate::aether::protocol::parse_answer(text))?;
        self.log.open_options()?.get(picked).cloned()
    }

    /// The oldest queued message, sent once no turn runs and no question waits for its answer (S14): a queued line never
    /// answers a question. True when one was sent. One whose turn could not start is dropped, its error in the log (the
    /// message is still in the input's history).
    fn send_queued(&mut self) -> bool {
        if self.turn.is_some() || self.queue.is_empty() || self.question_waits() || self.form.is_some() || self.halting() {
            return false;
        }
        let (Some(engine), Some(next)) = (self.engine.clone(), self.queue.pop_front()) else { return false };
        self.send_now(engine, next);
        true
    }

    /// The queued messages, oldest first, as they will be sent (S14).
    pub(in crate::tui) fn queued(&self) -> Vec<&str> {
        self.queue.iter().map(|q| q.text.as_str()).collect()
    }

    /// Engine tasks come first, then the follow-up messages waiting to start a turn.
    pub(in crate::tui) fn pending_tasks(&self) -> Vec<String> {
        self.pending_tasks.iter().cloned().chain(self.queue.iter().map(|queued| queued.text.clone())).collect()
    }

    /// The ordinary pending list and pinned receipt describe the same plan.
    /// Queued messages and work running alongside a Git job remain independent.
    pub(in crate::tui) fn header_tasks(&self, pinned: bool) -> Vec<String> {
        let queue = self.queue.iter().map(|q| q.text.clone());
        // While AETHER is at them, a step or two are no plan: its live rows say what it does. Behind a question they are
        // what comes after the answer.
        let at_them = self.busy() && self.pending_tasks.len() < super::constellation::plan::MIN_STEPS;
        if at_them || (pinned && self.integration_progress.is_none()) { return queue.collect(); }
        self.pending_tasks.iter().map(|s| super::constellation::plan::display_task(s)).chain(queue).collect()
    }

    /// How many messages wait in the queue (S14).
    pub(in crate::tui) fn queue_len(&self) -> usize {
        self.queue.len()
    }

    pub(in crate::tui) fn process_indicator(&self) -> Option<String> {
        self.engine.as_ref().and_then(|engine| engine.process_indicator())
    }

    /// A root session declared its task done (`finished`): a card of its own at the bottom of the conversation, and the view
    /// with it. Not a message: the model never sees it and `/retry` is unaffected.
    pub(in crate::tui) fn note_done(&mut self, who: &str, project: &str) {
        self.log.push(Entry::Done { who: who.to_owned(), project: project.to_owned(), unchanged: None });
        self.arrive(super::Arrival::Done);
        self.rendered.take();
    }

    /// A root session closed its turn to wait for something (`finished`, chat-prompts-y-estado S4): one quiet row
    /// saying what (`what`: «espera 2 subagentes»), never the card of a finished task. Not a message either.
    pub(in crate::tui) fn note_paused(&mut self, who: &str, project: &str, what: &str) {
        self.log.note_paused(who, project, what);
        self.rendered.take();
    }

    /// What happened while the user was away (`tui::away`, bandeja-riel-orbita S15): one message at the bottom of the
    /// log, titled «Mientras no estabas». Never sent to the model nor stored with the conversation.
    pub(in crate::tui) fn note_away(&mut self, body: String) {
        self.print(("Mientras no estabas".to_owned(), body));
    }

    /// The queue waits for the answer to a question, not for a turn (S14).
    pub(in crate::tui) fn queue_paused(&self) -> bool {
        self.turn.is_none() && !self.queue.is_empty() && (self.question_waits() || self.form.is_some())
    }

    /// Up on an empty input (S14, `keys` rule 19): the newest queued message leaves the queue, to be edited and sent again.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::tui) fn unqueue_last(&mut self) -> Option<String> {
        self.unqueue_last_with_images().map(|(text, _)| text)
    }

    /// `unqueue_last` with the paths of the images the message carries, in the order of its `[Imagen #N]` markers.
    pub(in crate::tui) fn unqueue_last_with_images(&mut self) -> Option<(String, Vec<String>)> {
        if let (Some(id), Some(engine)) = (self.queue.back()?.offered, &self.engine) {
            if !engine.unsteer(id) {
                self.note = Some("Aether ya leyó ese mensaje.".into());
                return None;
            }
        }
        self.queue.pop_back().map(|q| (q.text, q.images))
    }

    /// What the keys of the open question may answer now (S14, `keys` rule 18): only while no turn runs and the engine
    /// still holds that question unexpired, never from what the panel remembers. Reads the engine's slot.
    pub(in crate::tui) fn question_keys(&self) -> Question {
        match self.question {
            Some(asked) if self.turn.is_none() && self.engine.as_ref().is_some_and(|e| e.question_expires().is_some()) => {
                if asked.danger { Question::Danger } else { Question::Plain }
            }
            _ => Question::None,
        }
    }

    /// What each button of the open selector does, the first one first (chat-decision-selector S2c; `keys` rule 25);
    /// empty when no selector takes a choice now.
    ///
    /// A card's buttons follow `question_keys`: only while no turn runs and the engine still holds that question.
    /// «Sí» and «No» send the words `y` and `n` send; «Otra respuesta» only focuses the input. «Autorizar» of a
    /// dangerous card sends its phrase: the engine still requires it, so nothing else authorizes one, and the press is
    /// the user's own (a card takes keys and clicks only while the engine holds its question). The options of an answer send their
    /// label, and are offered only while no turn runs and no question of Radar's waits, drawn or not: a label is the
    /// model's text, and must never be what answers a confirmation.
    fn choices(&self) -> Vec<Choice> {
        let send = |text: &str| Choice::Send(text.to_owned());
        match self.question_keys() {
            Question::Plain => return vec![send("sí"), send("no"), Choice::Focus],
            Question::Danger => return vec![send(crate::assistant::policy::MAX_PHRASE), send("no")],
            Question::None => {}
        }
        if self.turn.is_some() || self.question_waits() {
            return Vec::new();
        }
        self.log.open_options().map_or_else(Vec::new, |labels| labels.iter().map(|label| send(label)).collect())
    }

    /// The cells of the screen each button of the open selector was drawn on in the last frame (S2b), with what
    /// choosing it does (`choices`); none when the selector takes no choice now or is scrolled out of view. `inner`
    /// is the inside of AETHER's block, as that frame drew it. A button on several rows has a rectangle for each.
    /// The replies suggested under the answer (chat-suggested-replies) are buttons too, after the selector's: each copies
    /// its text into the input (`Choice::Fill`) and sends nothing. They have no digit (`choices_on_screen`).
    pub(in crate::tui) fn buttons(&self, inner: ratatui::layout::Rect) -> Vec<(ratatui::layout::Rect, Choice)> {
        let choices = self.choices();
        let owner = if self.question_keys() != Question::None { Owner::Card } else { Owner::Options };
        let mut buttons: Vec<_> = self.buttons_on_screen(inner, &choices, owner).into_iter().filter_map(|(button, cells)| Some((cells, choices.get(button)?.clone()))).collect();
        let fills: Vec<Choice> = self.suggestions().iter().map(|text| Choice::Fill(text.clone())).collect();
        buttons.extend(self.buttons_on_screen(inner, &fills, Owner::Suggestions).into_iter().filter_map(|(button, cells)| Some((cells, fills.get(button)?.clone()))));
        buttons
    }

    /// The replies suggested under the newest answer that the user may take now: none while a turn runs or a question
    /// waits, since then the input answers that (keys rule 26).
    fn suggestions(&self) -> Vec<String> {
        if self.turn.is_some() || self.question_waits() || self.question_keys() != Question::None {
            return Vec::new();
        }
        self.log.open_suggestions().map_or_else(Vec::new, <[String]>::to_vec)
    }

    /// The first suggested reply, which an empty input shows dimmed and Tab copies into it (keys rule 26).
    pub(in crate::tui) fn ghost(&self) -> Option<String> {
        self.suggestions().into_iter().next()
    }

    /// The buttons of `owner` (whose `choices` they are) that the last frame showed: which button (0 is the first) and
    /// the cells of the screen it was drawn on, one rectangle per row of it in view. What a click and a digit both go
    /// by. None when there is nothing to choose.
    fn buttons_on_screen(&self, inner: ratatui::layout::Rect, choices: &[Choice], owner: Owner) -> Vec<(usize, ratatui::layout::Rect)> {
        if choices.is_empty() { return Vec::new(); }
        let Some(area) = self.transcript_area(inner) else { return Vec::new() };
        let (total, top) = (self.rendered_rows().len(), self.transcript_top());
        let orders = self.orders_area(inner);
        let cache = self.rendered.borrow();
        let spots = cache.get(self.render_key()).map_or(&[][..], |entry| entry.2.spots.as_slice());
        // A card's buttons, an answer's options and its suggestions are never mixed up.
        spots.iter().filter(|spot| spot.owner == owner && spot.button < choices.len()).filter_map(|spot| {
            // The spot's row in the drawn conversation, then in the rows the frame showed.
            let row = total.checked_sub(spot.up + 1)?.checked_sub(top).filter(|row| *row < usize::from(area.height))?;
            let room = usize::from(area.width).checked_sub(spot.x).filter(|room| *room > 0)?;
            let cells = ratatui::layout::Rect::new(area.x + spot.x as u16, area.y + row as u16, spot.width.min(room) as u16, 1);
            Some((spot.button, super::orders::beside(cells, orders))).filter(|(_, cells)| !cells.is_empty())
        }).collect()
    }

    /// What the digit of each button of the open selector chooses now (`keys` rule 25), the first one first: `choices`,
    /// with `None` for a button the last frame did not show (scrolled out of view): a digit chooses only what a click
    /// could, a button with at least one of its cells on screen. `inner` is the inside of AETHER's block, as that
    /// frame drew it.
    pub(in crate::tui) fn choices_on_screen(&self, inner: ratatui::layout::Rect) -> Vec<Option<Choice>> {
        let choices = self.choices();
        let owner = if self.question_keys() != Question::None { Owner::Card } else { Owner::Options };
        let shown = self.buttons_on_screen(inner, &choices, owner);
        choices.into_iter().enumerate().map(|(button, choice)| shown.iter().any(|(seen, _)| *seen == button).then_some(choice)).collect()
    }

    /// What follows a launch whose agent, model and effort are settled. Chosen on the launch screen, it starts now, with no
    /// question in the chat: that choice was the confirmation (`Engine::launch_chosen`). Anything the screen did not settle
    /// (`Approval::settled_by`), or a choice typed in the chat, is asked with its card.
    fn sync_launch_approval(&mut self) -> bool {
        let approval = self.engine.as_ref().and_then(|e| e.launch_approval());
        if let Some(approval) = approval {
            // Nothing starts and no card is published until the choice worker has joined and the picker can close.
            if self.busy() || self.halting() || self.scoped_approval.as_ref() == Some(&approval.id) { return false; }
            let settled = self.picked.take().and_then(|picked| Some((picked.id, picked.accepted?)));
            if let Some((id, accepted)) = settled.filter(|(id, accepted)| approval.settled_by(id, accepted)) {
                let Some(engine) = self.engine.clone() else { return false };
                let session = self.selected.clone();
                return self.start(engine, STATE_COMMAND, move |engine| engine.launch_chosen(&id, &accepted, session.as_deref()).map(|()| Finished::default()));
            }
            if let AetherEvent::Confirm { danger, expires_at, .. } = &approval.card {
                self.scoped_approval = Some(approval.id);
                self.asking = true;
                self.question = Some(Asked { step: None, danger: !danger.is_empty(), asked_at: crate::collector::now_ms(), expires_at: *expires_at });
                return self.log.apply(&approval.card);
            }
        } else if self.picked.take().is_some() {
            // It ran out or was withdrawn before it could start: there is nothing left to start or to ask.
            return false;
        } else if self.scoped_approval.take().is_some() {
            let expired = self.question.is_some_and(|q| crate::collector::now_ms() > q.expires_at);
            let cleared_tasks = expired && !self.pending_tasks.is_empty();
            if expired { self.pending_tasks.clear(); }
            self.asking = false;
            self.question = None;
            return self.log.set_card(if expired { Card::Expired } else { Card::Closed }) || cleared_tasks;
        }
        false
    }

    /// The newest card follows the engine's question once no turn runs (S14): open while the engine holds it (and then
    /// `asking` too), expired past its time (nothing answers it, `asking` ends), closed once answered or cancelled. An
    /// engine that does not say (a fake) leaves a card nobody answered as it was. While a turn runs nothing is decided:
    /// the engine announces a question before it stores it. True when the card changed.
    fn sync_question(&mut self) -> bool {
        let Some(asked) = self.question.filter(|_| self.turn.is_none()) else { return false };
        let live = self.engine.as_ref().is_some_and(|e| e.question_expires().is_some());
        let mut cleared_tasks = false;
        let card = if live && self.launch_selection().is_some() {
            // What waits is the choice of a launch, which has a screen of its own: a yes to this card would launch.
            (self.question, self.asking) = (None, false);
            Card::Closed
        } else if live {
            self.asking = true;
            Card::Keys
        } else if crate::collector::now_ms() > asked.expires_at {
            self.asking = false;
            self.question = None;
            cleared_tasks = !self.pending_tasks.is_empty();
            self.pending_tasks.clear();
            Card::Expired
        } else if self.asking {
            Card::Ask
        } else {
            self.question = None;
            Card::Closed
        };
        let changed = self.log.set_card(card) || cleared_tasks;
        if changed {
            self.rendered.take();
        }
        changed
    }

    /// The form follows the one the engine holds for this conversation once no turn runs. What was answered so far stays
    /// while it is the same one, also when a turn that could not take the answers gave it back. True when it changed.
    fn sync_form(&mut self) -> bool {
        if self.turn.is_some() { return false; }
        let waiting = self.engine.as_ref().and_then(|engine| engine.waiting_form());
        if self.form.as_ref().map(super::ask::Ask::id) == waiting.as_ref().map(|form| form.id) { return false; }
        self.form = waiting.map(super::ask::Ask::new);
        true
    }

    /// The form, when it may be on screen: a running turn or a question of Radar's comes first.
    fn shown_form(&self) -> Option<&super::ask::Ask> {
        self.form.as_ref().filter(|_| self.turn.is_none() && !self.question_waits())
    }

    /// What `area`, the conversation's, leaves over the form.
    fn over_form(&self, area: ratatui::layout::Rect) -> ratatui::layout::Rect {
        self.shown_form().map_or(area, |form| form.split(area).0)
    }

    /// Draws the form at the foot of `area` and returns the rest, the conversation's.
    pub(super) fn render_form(&self, frame: &mut ratatui::Frame, area: ratatui::layout::Rect) -> ratatui::layout::Rect {
        let Some(form) = self.shown_form() else { self.form_unseen(); return area };
        form.render(frame, area);
        form.split(area).0
    }

    /// This frame does not show the form: it takes no key and no click until one does. Neither does the list of orders, which a
    /// frame with the conversation places after this (`render_beside`).
    pub(in crate::tui) fn form_unseen(&self) {
        if let Some(form) = &self.form { form.unseen(); }
        self.orders.unseen();
    }

    /// The mouse was pressed: a form that had the keys of a message being written gives them back, unless it is on the form.
    pub(in crate::tui) fn form_released(&self) {
        if let Some(form) = &self.form { form.released(); }
    }

    /// Whether the form takes the keys of the input now (`keys` rule 27).
    pub(in crate::tui) fn form_keys(&self) -> super::FormKeys {
        self.shown_form().map_or(super::FormKeys::None, super::ask::Ask::keys)
    }

    /// A key the input gave the form. True when the screen changed.
    pub(in crate::tui) fn form_key(&mut self, key: crossterm::event::KeyEvent, session: Option<&str>) -> bool {
        let step = self.form.as_mut().map_or(super::FormStep::Nothing, |form| form.key(key));
        self.form_step(step, session)
    }

    /// Text pasted while the form has the keys.
    pub(in crate::tui) fn form_paste(&mut self, text: &str) -> bool {
        let step = self.form.as_mut().map_or(super::FormStep::Nothing, |form| form.paste(text));
        self.form_step(step, None)
    }

    /// A click at `at`, with `inner` the inside of AETHER's block. False when it is not on the form.
    pub(in crate::tui) fn form_click(&mut self, inner: ratatui::layout::Rect, at: ratatui::layout::Position, session: Option<&str>) -> bool {
        if self.integrations_cover() || !self.shown_form().is_some_and(super::ask::Ask::drawn) { return false; }
        let area = self.live_test.areas(inner).0;
        let Some(step) = self.form.as_mut().and_then(|form| form.click(area, at)) else { return false };
        self.form_step(step, session);
        true
    }

    fn form_step(&mut self, step: super::FormStep, session: Option<&str>) -> bool {
        match step {
            super::FormStep::Nothing => false,
            super::FormStep::Redraw => true,
            super::FormStep::Send => { self.send_form(session); true }
        }
    }

    /// Sends the answers: a turn of their own, and a message of the user's in the conversation. The form stays, out of
    /// sight, until the turn ends: if the engine could not take them, it is there again as it was.
    fn send_form(&mut self, session: Option<&str>) {
        if self.turn.is_some() { return; }
        let (Some(engine), Some(form)) = (self.engine.clone(), self.form.as_ref()) else { return };
        let (id, replies) = (form.id(), form.replies());
        let Some(said) = form.form().said(&replies) else { return };
        let scope = session.map(str::to_owned);
        if !self.start(engine, STATE_HEARD, move |engine| engine.answer_form(id, &replies, scope.as_deref()).map(|()| Finished::default())) { return; }
        self.form_unseen();
        self.log.launch_echo = None;
        // Its answers go on with the same request, and so does a plan that its model counts.
        self.log.plan_open &= self.log.progress_plan().is_some_and(|plan| plan.is_declared());
        self.last_submitted = Some(said.clone());
        (self.last_images, self.last_written) = (Vec::new(), None);
        if let Some(turn) = &mut self.turn { turn.resendable = true; }
        self.log.push(Entry::User(super::Sent::at(&said, crate::collector::now_ms())));
        self.rendered.take();
    }

    /// Whether a question waits for the user's answer: one was shown and not answered, or the engine still holds one.
    fn question_waits(&self) -> bool {
        self.asking || self.engine.as_ref().is_some_and(|engine| engine.question_expires().is_some())
    }

    /// A turn runs and no Ctrl+C or Ctrl+X has cancelled it yet (`keys` rule 2). The turn of a queued message that starts
    /// after a cancelled one is a new turn: it can be cancelled too.
    pub(in crate::tui) fn uncancelled(&self) -> bool {
        self.turn.is_some() && !self.cancelling || self._backend.as_ref().is_some_and(|b| b.aether.pilot_working())
    }

    /// Explicit cancellation: cancels the turn or pending question. Kept separate from focus navigation. The queue stays
    /// (S14): its next message goes once the cancelled turn ends.
    pub(in crate::tui) fn escape(&mut self) -> bool {
        let Some(engine) = &self.engine else { return false };
        self.pending_choice = None;
        let desktop = self._backend.as_ref().is_some_and(|b| b.aether.pilot_halt());
        // The form that waits closes like a question: the engine notes that the user dropped it.
        if self.turn.is_none() && !self.asking && self.form.is_some() {
            engine.cancel();
            self.form = None;
            self.note = Some(FORM_DROPPED_NOTE.to_owned());
            return true;
        }
        if self.turn.is_none() && !self.asking {
            if desktop { self.note = Some("Deteniendo el escritorio…".into()); }
            return desktop;
        }
        let note = if self.turn.is_some() { CANCELLING_NOTE } else { QUESTION_CANCELLED_NOTE };
        self.cancelling = self.turn.is_some();
        engine.cancel();
        if self.turn.is_none() {
            // The question was cancelled: its card is closed and its keys answer nothing.
            self.question = None;
            if self.log.set_card(Card::Closed) {
                self.rendered.take();
            }
        }
        self.asking = false;
        self.note = Some(note.to_owned());
        true
    }

    /// Drains only the running turn's events and completion, even between animation frames.
    pub(in crate::tui) fn poll_turn_events(&mut self) -> bool {
        if self.turn.is_none() { return false; }
        let rows = (self.scroll.get() > 0 || self.selection_held.get()).then(|| self.rendered_rows().len());
        let (mut changed, header) = self.poll_events();
        if changed {
            #[cfg(test)]
            super::super::perf::layout_dirty_poll(self.rendered.get_mut().is_populated());
            self.rendered.take();
        }
        changed |= header;
        self.keep_scrolled_rows(rows);
        if self.turn.is_none() {
            changed |= self.sync_question();
            changed |= self.sync_form();
        }
        changed
    }

    /// Keeps the rows in view where they were when the transcript changed size during a poll. A streaming
    /// `SayDelta` appends to the existing draft, so `Log::pushed` does not change even though its rows do.
    fn keep_scrolled_rows(&self, before: Option<usize>) {
        let Some(before) = before else { return };
        let now = self.rendered_rows().len();
        let scroll = self.scroll.get();
        self.scroll.set(if now >= before {
            scroll.saturating_add(now - before)
        } else {
            scroll.saturating_sub(before - now)
        });
    }

    /// Drains the engine's events (bounded) and notices a finished turn; true when anything on screen changed. A view that
    /// is scrolled up keeps its rows still while the new ones arrive below it.
    pub(in crate::tui) fn poll(&mut self) -> bool {
        let rows = (self.scroll.get() > 0 || self.selection_held.get()).then(|| self.rendered_rows().len());
        // What the voice heard goes in first: it may start the turn whose events this tick then drains.
        let (voice_log, voice_header) = self.poll_voice();
        // Before the events: what a task on the desktop did goes over what it answers, which is told right after it ends.
        let (desktop_log, desktop_header) = self.poll_desktop();
        let (changed, header) = self.poll_events();
        let (mut changed, mut header) = (changed | voice_log | desktop_log, header | voice_header | desktop_header);
        let progress = self.engine.as_ref().and_then(|engine| engine.agent_integration_progress());
        if self.integration_progress != progress {
            self.integration_progress = progress;
            header = true;
        }
        if let Some(backend) = &self._backend {
            changed |= self.merges.watch(&backend.aether, &mut self.log);
        }
        changed |= self.sync_launch_approval();
        changed |= self.observe_watch();
        if !self.selection_held.get() {
            changed |= self.log.refresh_mission_age(crate::collector::now_ms());
        }
        // Their clocks are under the conversation, whose rows stay.
        header |= self.dock.tick() && self.dock.holds(&self.conversation_key());
        // A `!` line that ended (S14): its output, like a command's, at the bottom.
        changed |= self.poll_shell();
        changed |= self.poll_asides();
        if changed {
            #[cfg(test)]
            super::super::perf::layout_dirty_poll(self.rendered.get_mut().is_populated());
            self.rendered.take();
        }
        // Header-only changes do not invalidate the laid-out transcript.
        changed |= header;
        if self._backend.is_some() && self.view_cache.at.elapsed() >= ENGINE_VIEW_EVERY {
            changed |= self.refresh_engine_view();
        }
        // A cheap cached read also schedules a single-flight refresh after TTL expiry.
        // Only label transitions dirty the frame, never an in-flight or unchanged result.
        let memory_state = self._backend.as_ref().map(|b| b.aether.memory_status()).unwrap_or("unavailable");
        let memory_changed = memory_state != self.memory_state;
        self.memory_state = memory_state;
        changed |= memory_changed;
        self.keep_scrolled_rows(rows);
        // The open question first (S14): it decides whether the queue may go on.
        changed |= self.sync_question();
        changed |= self.sync_form();
        changed |= self.send_queued();
        // What the user wrote goes first.
        changed |= self.wake();
        // Its countdown is drawn under the conversation: the frame redraws with it, the laid out rows stay.
        let waiting = self.question.filter(|_| self.asking && self.turn.is_none()).map(|asked| Waiting::at(asked.asked_at, asked.expires_at, crate::collector::now_ms()));
        changed |= std::mem::replace(&mut self.waiting, waiting) != waiting;
        let computer = self.computer_indicator();
        changed |= self.computer_tick.replace(computer) != computer;
        // It floats over the conversation, so its rows stay too.
        changed |= self.orders.poll(crate::collector::now_ms());
        changed |= self.box_plan();
        if let Some(message) = self.live_test.poll_journal() {
            if !message.is_empty() { self.print(("Pruebas en vivo".into(), message)); }
            changed = true;
        }
        self.live_test.refresh_archive(|| self.engine.as_ref().and_then(|e| e.live_memory()));
        // What the rail shows of the run in course (bandeja-riel-orbita S13). The TUI's tests never read the process's
        // run: another test of the same process may have one going.
        let progress: fn() -> Option<crate::live_test::Progress> = if cfg!(test) { || None } else { crate::live_test::progress };
        changed |= self.live_test.track(progress);
        changed |= self.live_test.poll();
        changed
    }

    /// Drains the events of this tick: whether the transcript changed, then whether only what is drawn around it did.
    fn poll_events(&mut self) -> (bool, bool) {
        // The result first: every event of a turn is sent before its result, so the drain below then holds all of
        // them and an answer can never land after its own error.
        if let Some(turn) = self.turn.as_mut().filter(|t| t.result.is_none()) {
            turn.result = match turn.done.try_recv() {
                Ok(result) => Some(Some(result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            };
        }
        let (mut changed, mut header) = (false, false);
        let mut drained = true;
        // What these events brought into view (`arrive`); `None`: everything before it left the screen.
        let mut arrived: Vec<Option<super::Arrival>> = Vec::new();
        if self.events.is_some() {
            for taken in 0..=MAX_PER_TICK {
                if taken == MAX_PER_TICK {
                    drained = false;
                    break;
                }
                let Some(events) = &self.events else { break };
                let (event, at, argument, call, measured) = match events() {
                    Ok(PanelEvent::Plain(event)) => (event, None, None, None, None),
                    Ok(PanelEvent::Omitted(omitted)) => {
                        self.log.push(Entry::Notice(format!("se omitieron {omitted} eventos")));
                        changed = true;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Event(e))) => (e.event, Some(e.emitted_at), e.argument, e.call, e.duration_ms),
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Activity { conversation, update })) => {
                        // Even a queued receipt may arrive after a conversation switch: what goes on stays with its own.
                        let here = self.conversation_key() == conversation;
                        let left = self.dock.hear(conversation, update);
                        header |= here;
                        if let Some(row) = left.filter(|_| here) {
                            self.log.receipt(row);
                            changed = true;
                        }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::JobLines { conversation, job, lines })) => {
                        header |= self.dock.wrote(&conversation, &job, &lines) && self.conversation_key() == conversation;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::LaunchEcho { id, text })) => {
                        self.log.expect_launch_echo(&id, text);
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::BackgroundSay(text))) => {
                        // The card of a job already says how it ended.
                        if !self.log.has_receipt_of(&text) {
                            self.log.push_background_say(&text);
                            changed = true;
                        }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::MissionCard { card, launch })) => {
                        changed |= self.log.apply_mission_card(card, launch);
                        self.invalidate_mission_cache();
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Writing)) => {
                        if let Some(turn) = &mut self.turn {
                            turn.phase = "hablando";
                            header = true;
                        }
                        continue;
                    }
                    // Its row changes with the next frame of the turn's clock.
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Heard(at))) => {
                        if let Some(turn) = &mut self.turn { turn.heard = Some(at); }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::ToolReturned { tool, hint, ok, at })) => {
                        // An explicit result or question already removed the live row.
                        // Only complete an unmatched start, never count a call twice.
                        if self.turn.is_none() || !self.running.returned(&tool, &hint) { continue; }
                        let argument = Some(hint.clone()).filter(|hint| !hint.is_empty());
                        (AetherEvent::Tool { tool, ok, summary: String::new() }, Some(at), argument, Some(hint), None)
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Stage { stage, at })) => {
                        if self.turn.is_some() {
                            self.running.begin(stage, at);
                            header = true;
                        }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::EngineStep(step))) => {
                        if let Some(turn) = &mut self.turn {
                            if turn.step.is_none() || turn.asked.is_none() { turn.asked = Some(Instant::now()); }
                            header |= turn.step.replace(step) != Some(step) || turn.phase != "pensando";
                            turn.phase = "pensando";
                        }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::TurnStopped(reason))) => {
                        if let Some(turn) = &mut self.turn { turn.stop_reason = Some(reason); }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::StepAttended(label))) => {
                        if let Some(plan) = self.log.active_plan() {
                            plan.attended(&label);
                            changed = true;
                        }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Steps { steps, done })) => {
                        if self.turn.is_some() || self.log.plan_open { changed |= self.log.declare_plan(&steps, done); }
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Steered(ids))) => {
                        changed |= self.was_read(&ids);
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Context(window))) => {
                        changed |= self.log.show_window(window);
                        self.origins.partial = self.log.entries.iter().any(|entry| matches!(entry, Entry::Context(d) if d.cut));
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::ResponseOrigin { model, effort, continuity })) => {
                        self.record_origin(&model, effort.as_deref(), continuity);
                        changed = true;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Merge(update))) => {
                        self.merges.update(update);
                        header = true;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Diff(diff))) => {
                        self.log.push_diff(&diff);
                        changed = true;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::ConsolePermission(body))) => {
                        self.log.push(Entry::ConsolePermission(body));
                        self.scroll.set(0);
                        changed = true;
                        continue;
                    }
                    Ok(PanelEvent::Console(aether::ConsoleMessage::Check { header, body, truncated })) => {
                        self.log.push_check(&header, &body, truncated);
                        changed = true;
                        continue;
                    }
                    Err(_) => break,
                };
                if let AetherEvent::Integrator { id, title, body, phase } = &event {
                    use aether::merge_activity::{Phase, Update};
                    let state = match *phase {
                        "listo" | "detenido" => Phase::Done,
                        "necesita tu respuesta" => Phase::Prompt(id.clone()),
                        "falló" | "necesita tu decisión" => Phase::Failed,
                        _ => Phase::Running,
                    };
                    self.merges.update(Update {
                        project: format!("integrator:{id}"), title: format!("{title} · {phase}"),
                        detail: crate::assistant::clean(body.lines().next().unwrap_or_default(), 240), phase: state,
                    });
                    header = true;
                }
                if self.turn.is_some() || self.log.plan_open {
                    changed |= self.log.update_plan(&event);
                }
                if let Some(turn) = &mut self.turn {
                    match &event {
                        AetherEvent::State { state } => {
                            turn.phase = state;
                            if *state == "hablando" { turn.asked = None; }
                        }
                        AetherEvent::SayDelta { text } if !text.trim().is_empty() => turn.phase = "hablando",
                        AetherEvent::Tool { .. } => {
                            turn.phase = "pensando";
                            if call.is_some() { turn.asked = at; }
                        }
                        AetherEvent::ToolWaiting { .. } => turn.phase = "esperando",
                        AetherEvent::Engine { engine, fell_back_from: Some(_), .. } => {
                            turn.engine_label = Some((*engine).to_owned());
                            turn.model = Some(crate::assistant::registry::get(engine).map_or(*engine, |row| row.label).to_owned());
                        }
                        _ => {}
                    }
                }
                match event {
                    AetherEvent::Tasks { tasks } => {
                        if self.pending_tasks != tasks {
                            self.pending_tasks = tasks;
                            header = true;
                        }
                    }
                    AetherEvent::State { state } => {
                        header |= self.state != state;
                        self.state = state;
                        // A new step («pensando») or the answer («hablando») means the last tool is done, also for the
                        // tools that send no `Tool` of their own (`list_projects`, `memory_status`, …). A tool's own
                        // «investigando» keeps its row.
                        if matches!(state, "pensando" | "hablando") { header |= self.running.clear(); }
                    }
                    // The tool in use (S14): a live row while the turn runs, not an entry of the log.
                    AetherEvent::ToolStart { tool, summary } => {
                        self.running.start(tool, summary, at);
                        header = true;
                    }
                    event => {
                        self.speak_event(&event);
                        // A call that stopped at a question keeps what its live row said it acts on.
                        let acted_on = match &event {
                            AetherEvent::ToolWaiting { tool, .. } => self.running.calls.iter().rfind(|call| call.tool == *tool && !call.hint.is_empty()).map(|call| call.hint.clone()),
                            _ => None,
                        };
                        // A question, or the final answer: nothing is in course any more.
                        if matches!(event, AetherEvent::ToolWaiting { .. } | AetherEvent::Confirm { .. } | AetherEvent::Say { is_final: true, .. } | AetherEvent::Cleared) {
                            header |= self.running.clear();
                        }
                        if let AetherEvent::Confirm { danger, expires_at, .. } = &event {
                            self.scoped_approval = None;
                            self.asking = true;
                            let step = self.turn.as_ref().and_then(|turn| turn.step);
                            self.question = Some(Asked { step, danger: !danger.is_empty(), asked_at: crate::collector::now_ms(), expires_at: *expires_at });
                        } else if matches!(event, AetherEvent::Cleared) {
                            header |= !self.pending_tasks.is_empty();
                            self.pending_tasks.clear();
                            self.scoped_approval = None;
                            self.asking = false;
                            self.question = None;
                            self.draft_rows.set(0);
                            self.invalidate_mission_cache();
                        }
                        if let AetherEvent::Tool { tool, ok, summary } = &event {
                            let duration = self.running.end(tool, call.as_deref()).zip(at)
                                .and_then(|(start, end)| end.checked_duration_since(start))
                                .map(|elapsed| elapsed.as_millis());
                            let refusal = self.log.tool_result(tool, *ok, summary, argument.as_deref(), measured.or(duration));
                            if tool == "dispatch_mission" {
                                if let Some(turn) = &mut self.turn { turn.dispatch_refusal = refusal; }
                            }
                            self.invalidate_mission_cache();
                            changed = true;
                        } else if let AetherEvent::ToolWaiting { tool, summary } = &event {
                            // Not over, so no duration: the call waits for the user, it did not fail.
                            self.log.wait_tool(tool, summary, argument.as_deref().or(acted_on.as_deref()));
                            changed = true;
                        } else {
                            // Do not collapse text someone is already reading in a long live draft.
                            let key = self.render_key();
                            let draft_rows = self.rendered.get_mut().get(key).map_or_else(|| self.draft_rows.get(), |entry| entry.2.draft_rows);
                            let reading = matches!(event, AetherEvent::Say { is_final: true, .. })
                                && self.log.draft.is_some()
                                && (self.selection_held.get() || self.scroll.get() > 0 || draft_rows > self.view.get().1);
                            let replies = self.log.details.replies.len();
                            let applied = self.log.apply(&event);
                            if matches!(event, AetherEvent::Say { is_final: true, .. }) {
                                self.draft_rows.set(0);
                            }
                            if applied && matches!(event, AetherEvent::Say { is_final: true, .. })
                                && matches!(self.log.entries.back(), Some(Entry::Aether { is_final: true, .. })) {
                                let elapsed = self.turn.as_ref().map(|t| t.started.elapsed().as_millis() as u64);
                                self.mark_response(elapsed);
                            }
                            if reading && self.log.details.replies.len() > replies {
                                if let Some(last) = self.log.details.replies.back_mut() { last.keep_reading = true; }
                            }
                            #[cfg(test)]
                            if applied && matches!(&event, AetherEvent::SayDelta { .. }) {
                                super::super::perf::layout_stream_delta();
                            }
                            changed |= applied;
                            match (&event, self.log.entries.back()) {
                                (AetherEvent::Cleared, _) => arrived.push(None),
                                // Not the words that only repeat a card: they are not drawn.
                                (AetherEvent::Say { is_final: true, .. }, Some(Entry::Aether { is_final: true, .. })) if applied => arrived.push(Some(super::Arrival::Answer)),
                                (AetherEvent::Confirm { .. }, Some(Entry::Confirm { .. })) => arrived.push(Some(super::Arrival::Card)),
                                _ => {}
                            }
                            if applied && matches!(event, AetherEvent::Say { is_final: true, .. }) {
                                if let Some(decision) = self.engine.as_ref().map(|engine| engine.web_decision()).filter(|s| !s.trim().is_empty()) {
                                    self.note = Some(format!("{decision} · Buscar en internet (Alt+W en la respuesta) · /web"));
                                }
                            }
                        }
                    }
                }
            }
        }
        for arrival in arrived {
            match arrival { Some(arrival) => self.arrive(arrival), None => self.arrivals.clear() }
        }
        if drained {
            changed |= self.finish_turn();
        }
        (changed, header)
    }

    /// Joins the turn if `poll` already read its result.
    fn finish_turn(&mut self) -> bool {
        let Some(result) = self.turn.as_mut().and_then(|t| t.result.take()) else { return false };
        let elapsed = self.turn.as_ref().map(|t| t.started.elapsed().as_millis() as u64);
        let stop = self.turn.as_ref().and_then(|t| t.stop_reason.map(|reason| (reason, t.step)));
        let (mut resendable, mut spoken, mut call) = (false, false, None);
        if let Some(turn) = self.turn.take() {
            (resendable, spoken, call) = (turn.resendable, turn.voice, turn.call.take());
            if !turn.alone { (self.note, self.note_expires) = (None, None); }
            let _ = turn.handle.join();
        }
        self.cancelling = false;
        self.running.clear();
        self.log.follow_turn(false);
        if spoken { self.voice_turn_ended(call); }
        self.invalidate_mission_cache();
        self.refresh_engine_view();
        let turn_succeeded = matches!(result, Some(Ok(_))) && stop.is_none();
        // What still runs, or a question, is part of the step in course.
        if turn_succeeded && !self.asking && self.form.is_none() && !self.dock.holds(&self.conversation_key()) {
            if let Some(plan) = self.log.active_plan() { plan.answered(); }
        }
        match result {
            Some(Ok(Finished { output, request, note, effect, chosen })) => {
                if let Some(output) = output {
                    self.log.push(Entry::Output { title: output.0, body: output.1 });
                }
                let withdrawn = chosen.and_then(|(chosen, picked)| self.launch_was_chosen(chosen, picked));
                self.requests.extend(request);
                if let Some(note) = note.or(withdrawn) { self.note = Some(note); }
                match effect {
                    Some(Effect::Alternative(text, model)) => {
                        self.log.push(Entry::Notice("↻ Alternativa · solo texto · no se guardó en el historial".into()));
                        self.log.push(Entry::Aether { text, is_final: true });
                        let index = self.log.entries.len() - 1;
                        self.log.annotate_answer(index, crate::assistant::valid_model(&model).then_some(model), None, elapsed);
                        self.rendered.take();
                    }
                    Some(Effect::Watch(id)) => {
                        let list = self.host.as_ref().and_then(|h| h.latest_after(None)).map(|(_, list)| list);
                        if !self.watch.add(id.clone(), list.as_deref()) { self.note = Some(format!("Ya vigilas t-{id}.")); }
                    }
                    Some(Effect::Profile(name)) => self.profile = Some(name),
                    Some(Effect::Switched(turns)) => {
                        self.pending_choice = None;
                        self.pending_tasks.clear();
                        self.show_turns(&turns);
                        self.prewarm_active_cli();
                    }
                    Some(Effect::Compacted(turns)) => {
                        let count = self.origins.compactions.saturating_add(1);
                        self.pending_choice = None;
                        self.pending_tasks.clear();
                        self.show_turns(&turns);
                        self.origins.compactions = count;
                    }
                    Some(Effect::Undone(removed, restored)) => self.drop_exchange(&removed, &restored),
                    None => {}
                }
            }
            failed => {
                let message = match failed { Some(Err(message)) => message, _ => DIED.into() };
                if resendable { self.log.push_resendable(message) } else { self.log.push(Entry::Error(message)) }
            }
        }
        if let Some((reason, step)) = stop {
            let progress = step.map(|step| format!(" · {}", super::engine_feedback::label(step, false))).unwrap_or_default();
            self.log.push(Entry::Notice(format!("Se detuvo: {}{progress}", reason.label())));
        }
        self.withdraw_offers();
        // A queued line has no binding to a confirmation. In particular, a «sí» typed while its card was still
        // being generated must neither answer the new card nor reach the model alone once the card is closed. An option
        // picked from an answer is a message, whatever its label says.
        use crate::aether::protocol::{parse_answer, Answer};
        let log = &mut self.log;
        self.queue.retain(|queued| {
            if queued.choice.is_some() || !matches!(parse_answer(&queued.text), Answer::Yes | Answer::No) { return true; }
            let answer = crate::assistant::clean(&queued.text, 60);
            log.push(Entry::Notice(format!("Descarté tu «{answer}» en cola: las respuestas a una pregunta se envían cuando la pregunta está en pantalla.")));
            false
        });
        // The launch just chosen starts in this same step: nothing typed, spoken or queued goes in between.
        if self.picked.is_some() { self.sync_launch_approval(); }
        // If the user pressed Enter while an early-opened picker's originating turn was finishing CLI teardown,
        // dispatch that queued launch choice immediately on the same tick only when the turn finished cleanly.
        if turn_succeeded && self.turn.is_none() && self.picked.is_none() {
            if let Some(choice) = self.pending_choice.take() {
                match choice {
                    PendingChoice::Local { id, launch, accepted } => self.choose_launch(&id, launch, accepted.as_deref()),
                    PendingChoice::Cloud { id, launch, shown } => self.choose_cloud_launch(&id, launch, shown),
                }
            }
        } else if !turn_succeeded {
            self.pending_choice = None;
        }
        true
    }

    /// Cancels a running turn and waits at most `wait` for it to end. False when it did not end in time (the thread is
    /// left to the process exit); true when there was none or it ended. Safe to call again. A running `!` line (S14) is
    /// stopped first, its whole process tree with it, and waited for the same bounded time, as a «para todo» is.
    pub(in crate::tui) fn shutdown(&mut self, wait: Duration) -> bool {
        self.stop_shell(wait);
        self.finish_halting(wait);
        // MCP servers are children of this process: they end here, whatever else still holds the engine (C6 S7).
        if let Some(engine) = &self.engine {
            engine.mcp_shutdown();
            engine.shutdown_processes();
        }
        let Some(turn) = self.turn.take() else { return true };
        if let Some(engine) = &self.engine {
            engine.cancel();
        }
        match turn.done.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => false,
            Ok(_) | Err(RecvTimeoutError::Disconnected) => {
                let _ = turn.handle.join();
                true
            }
        }
    }
}

/// `/theme [nombre]` (terminal-manager S12): alone, the themes there are, the one in use marked; with a name, that theme
/// from the next frame on, saved for the next start (`theme::set_theme`), said as `Applied::sentence`. A name no theme
/// has changes nothing and its refusal lists the valid ones. Works with or without a chat: the theme is the screen's.
fn theme_note(arg: &str) -> String {
    if arg.trim().is_empty() {
        let active = theme::active_theme();
        let names: Vec<String> = theme::theme_names().iter().map(|name| if *name == active { format!("{name} (actual)") } else { (*name).to_owned() }).collect();
        return format!("Temas: {}. Cambia con /theme <nombre>.", names.join(", "));
    }
    theme::set_theme(arg).map_or_else(|refusal| refusal, |applied| applied.sentence())
}

/// `/planet [corazón|nombre]` (planet-ornaments): alone, which ornaments of the figure are on; with one, that one turned
/// on or off and saved for the next start (`universe::toggle`). Works with or without a chat: the figure is the panel's.
fn planet_note(arg: &str) -> String {
    if arg.trim().is_empty() {
        return super::universe::summary();
    }
    super::universe::toggle(arg).unwrap_or_else(|refusal| refusal)
}

/// The real credential store, with `DEEPSEEK_API_KEY` read only when it holds no key (never saved); under test it
/// refuses, so no test can reach the user's credentials by forgetting a fake.
#[cfg(not(test))]
fn default_store() -> Box<dyn KeyStore> {
    Box::new(deepseek_balance::deepseek_with_env())
}

#[cfg(not(test))]
fn api_store(engine: crate::assistant::api::Engine) -> Box<dyn KeyStore> {
    Box::new(engine.os_key_store().expect("a keyed engine"))
}

#[cfg(test)]
fn default_store() -> Box<dyn KeyStore> {
    struct Refuse;
    impl KeyStore for Refuse {
        fn get(&self) -> Result<Option<String>, String> { Ok(None) }
        fn set(&self, _: &str) -> Result<(), String> { Err("tests never use the OS credential store".into()) }
        fn clear(&self) -> Result<(), String> { Ok(()) }
    }
    Box::new(Refuse)
}

#[cfg(test)]
fn api_store(_engine: crate::assistant::api::Engine) -> Box<dyn KeyStore> {
    default_store()
}

/// Where `/key opencode-go` writes: the OS credential store (`opencode_go_usage::ACCOUNT`); the tests' refusing fake.
#[cfg(not(test))]
fn opencode_go_store() -> Box<dyn KeyStore> {
    Box::new(crate::opencode_go_usage::os_store())
}

#[cfg(test)]
fn opencode_go_store() -> Box<dyn KeyStore> {
    default_store()
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.shutdown(QUIT_WAIT);
    }
}

#[cfg(test)]
#[test]
fn rendered_cache_reuses_two_widths_without_relayout() {
    let mut cache = RenderedCache::default();
    let mut builds = 0usize;
    let k1 = (80, None);
    let k2 = (44, None);
    let _ = cache.get_or_insert(k1, |_| { builds += 1; (vec![Line::raw("row")], super::Noted::default()) });
    let _ = cache.get_or_insert(k2, |_| { builds += 1; (vec![Line::raw("row")], super::Noted::default()) });
    assert_eq!(builds, 2);
    // Toggling back and forth between the two widths hits the 2-slot cache with zero rebuilds.
    let _ = cache.get_or_insert(k1, |_| { builds += 1; (vec![Line::raw("row")], super::Noted::default()) });
    assert_eq!(cache.as_ref().map(|e| e.0), Some(k1));
    let _ = cache.get_or_insert(k2, |_| { builds += 1; (vec![Line::raw("row")], super::Noted::default()) });
    assert_eq!(cache.as_ref().map(|e| e.0), Some(k2));
    assert_eq!(builds, 2);
    // Clearing resets both slots.
    cache = RenderedCache::default();
    assert!(!cache.is_populated());
}
