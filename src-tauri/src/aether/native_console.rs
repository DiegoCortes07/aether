//! Native tools are available alongside Aether tools in a scoped interactive turn.
//! Provider permission requests stay in the chat while the original turn is running.
//! No approvals, paths, or provider cursors are restored in another conversation.
use super::refusal::{self, Because};
use super::{operation, Aether, Call, ConsoleMessage, MAX_PHRASE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const EXPIRED: &str = "Este permiso ya no es válido. No se autorizó nada.";
const DECISION_LIMIT: Duration = Duration::from_secs(180);
/// How long one approved command of the provider's terminal holds the turn's clock, counted from its approval.
pub(super) const COMMAND_LIMIT: Duration = Duration::from_secs(600);

#[derive(PartialEq, Eq)]
struct Identity {
    chat: String,
    engine: &'static str,
    model: String,
}

impl Identity {
    fn current(a: &Aether) -> Result<Self, String> {
        let chat = a.conversation_key().ok_or("Abre una conversación guardada para usar la consola.")?;
        let snapshot = a.assistant.chat_snapshot(false, a.thread.chat_models(Some(&chat)));
        let engine = snapshot.effective_engine();
        if !matches!(engine, "claude" | "openai" | "agy" | "opencode") {
            return Err("Este proveedor no tiene terminal nativa en el chat. Puede usar run_operation con tu confirmación.".into());
        }
        let model = snapshot.provider_for(engine).map_or_else(|| a.assistant.engine_model(engine), |p| p.model());
        Ok(Self { chat, engine, model })
    }
}

struct Grant {
    owner: Identity,
    folder: PathBuf,
}

impl Grant {
    fn validate(&self, chat: &Aether) -> Result<(), String> {
        if self.owner != Identity::current(chat)? { return Err(EXPIRED.into()); }
        let folder = operation::checked_folder(chat, &self.folder.to_string_lossy())?;
        if folder != self.folder { return Err(EXPIRED.into()); }
        operation::workspace_permission(chat, &folder)
    }

    // This records permission, never a claim that the provider ran the command.
    // Store no command, arguments, folder, model output, challenge or credentials.
    fn audit(&self, chat: &Aether, kind: &str, decision: Option<bool>) -> Result<(), String> {
        let memory = chat.assistant.memory().ok_or("No hay registro de permisos.")?;
        memory.audit_insert(&crate::persistence::AuditEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: crate::collector::now_ms(),
            action_kind: "aether_console_permission".into(),
            target_session: None,
            payload: serde_json::json!({"provider": self.owner.engine, "scope": kind}).to_string(),
            approved_by_user: decision == Some(true),
            execution_status: match decision { Some(true) => "granted", Some(false) => "denied", None => "automatic" }.into(),
        }).map_err(|_| "No pude registrar la decisión. No autoricé la consola.".into())
    }
}

struct Challenge {
    id: String,
    until: Instant,
    grant: Arc<Grant>,
    answer: mpsc::SyncSender<bool>,
}

impl Challenge {
    fn new(grant: Arc<Grant>, answer: mpsc::SyncSender<bool>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..8].to_owned(),
            until: Instant::now() + DECISION_LIMIT, grant, answer,
        }
    }

    fn instructions(&self) -> String {
        format!("Para autorizar este comando, escribe {MAX_PHRASE} en el chat antes de 3 minutos. Para rechazarlo, escribe no.")
    }
}

#[derive(Default)]
struct Slot {
    active: Option<Arc<Grant>>,
    pending: Option<Challenge>,
}

#[derive(Default)]
pub(super) struct State {
    permissions: Mutex<Slot>,
    last_catalog: Mutex<Option<(String, String)>>,
}

impl State {
    pub(super) fn revoke(&self) {
        // Dropping the sender also releases any provider waiting for a decision.
        *self.permissions.lock().unwrap() = Slot::default();
        self.last_catalog.lock().unwrap().take();
    }

    fn current(&self, grant: &Arc<Grant>) -> bool {
        self.permissions.lock().unwrap().active.as_ref().is_some_and(|active| Arc::ptr_eq(active, grant))
    }

    fn clear_pending(&self, id: &str) {
        let mut state = self.permissions.lock().unwrap();
        if state.pending.as_ref().is_some_and(|question| question.id == id) { state.pending = None; }
    }
}

impl Aether {
    /// Record the actual filtered catalog, not every known schema. Store only
    /// public tool names, never arguments, tool results or external credentials.
    pub(super) fn remember_chat_tools(&self, engine: &str, names: &[&str], console: bool) {
        let Some(chat) = self.conversation_key() else { return; };
        let terminal = match (console, engine) {
            (true, "claude") => "Bash y Read",
            (true, "agy") => "run_command",
            (true, "opencode") => "shell",
            (true, "openai") => "comandos de Codex (lectura)",
            _ => "sin terminal nativa conectada",
        };
        let report = format!("Último turno · {engine} · {} herramientas de Aether\nTerminal del proveedor: {terminal}\n\n{}\n\nLos permisos y el contexto de cada turno pueden cambiar esta lista. Una herramienta disponible no implica permiso para ejecutar cualquier acción.",
            names.len(), names.join(", "));
        *self.native_console.last_catalog.lock().unwrap() = Some((chat, report));
    }

    pub(super) fn console_control(&self, text: &str) -> Option<String> {
        let line = text.trim();
        let (verb, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if verb.eq_ignore_ascii_case("/tools") && args.trim().eq_ignore_ascii_case("disponibles") {
            let chat = self.conversation_key();
            let slot = self.native_console.last_catalog.lock().unwrap();
            let entry = slot.as_ref().filter(|(id, _)| Some(id) == chat.as_ref());
            return Some(entry.map(|(_, text)| text.clone()).unwrap_or_else(||
                "Envía un mensaje para ver el catálogo de herramientas que recibió el modelo en esta conversación.".into()));
        }
        // Only a direct keyboard answer while a real provider is blocked here.
        // There is no activation command, permission code or grant to persist.
        if line != MAX_PHRASE && !line.eq_ignore_ascii_case("no") { return None; }
        let question = self.native_console.permissions.lock().unwrap().pending.take()?;
        if self.read_only_host() || Instant::now() >= question.until
            || !self.native_console.current(&question.grant)
            || question.grant.validate(self).is_err() {
            return Some(EXPIRED.into());
        }
        let yes = line == MAX_PHRASE;
        Some(if question.answer.send(yes).is_err() { EXPIRED }
            else if yes { "Respuesta enviada para ese comando." }
            else { "Comando rechazado." }.into())
    }

    /// Use the same selected session/project as the rest of the turn. A directory
    /// named directly by the user can also bind an otherwise unscoped turn. Never
    /// fall back to a broad search root, the TUI's current directory or $HOME.
    pub(super) fn console_workspace(&self, user: &str, session: Option<&str>) -> Option<PathBuf> {
        let scope = self.autonomy_scope(session, |row| self.session_folder(row));
        let mut explicit = None;
        let mut candidate = |s: &str| -> Option<()> {
            let raw = s.trim_end_matches(['.', ':']);
            if !Path::new(raw).is_absolute() { return Some(()); }
            if raw.starts_with(r"\\") || raw.starts_with("//") { return None; }
            let path = operation::checked_folder(self, raw).ok()?;
            if explicit.as_ref().is_some_and(|p| p != &path) { return None; }
            explicit = Some(path);
            Some(())
        };
        for (index, segment) in user.split(['"', '«', '»', '`']).enumerate() {
            if index % 2 == 1 {
                candidate(segment)?;
            } else {
                for token in segment.split(|c: char| c.is_whitespace() || "'¿?¡!,;()[]".contains(c)) {
                    candidate(token)?;
                }
            }
        }
        match explicit {
            Some(path) if session.is_some_and(|s| !s.trim().is_empty()) => {
                let selected = operation::checked_folder(self, scope.folder()?).ok()?;
                (path == selected).then_some(path)
            }
            Some(path) => Some(path),
            None => operation::checked_folder(self, scope.folder()?).ok(),
        }
    }

    /// Read-only preflight resolving the canonical console folder for an eligible interactive turn
    /// without mutating `native_console.permissions`, so `chat_binding_for` can include the folder
    /// in its cursor scope before minting the live turn grant.
    pub(super) fn console_access_folder(&self, engine: &str, model: &str, user: &str, session: Option<&str>) -> Option<PathBuf> {
        if self.read_only_host() || !self.turn_edits_frozen() || self.web_tainted()
            || self.waits.unasked() || self.stop.load(Ordering::SeqCst)
            || self.console_events.lock().unwrap().is_none() { return None; }
        let owner = Identity::current(self).ok()?;
        if owner.engine != engine || owner.model != model { return None; }
        let folder = self.console_workspace(user, session)?;
        operation::workspace_permission(self, &folder).ok()?;
        Some(folder)
    }

    /// The provider's terminal is part of a normal interactive turn, not a
    /// permission held by the chat. Never lend it to a fallback or a wake.
    pub(super) fn console_access(&self, engine: &str, model: &str, user: &str, session: Option<&str>) -> Option<Arc<Access>> {
        if self.read_only_host() || !self.turn_edits_frozen() || self.web_tainted()
            || self.waits.unasked() || self.stop.load(Ordering::SeqCst)
            || self.console_events.lock().unwrap().is_none() { return None; }
        let owner = Identity::current(self).ok()?;
        if owner.engine != engine || owner.model != model { return None; }
        let folder = self.console_workspace(user, session)?;
        operation::workspace_permission(self, &folder).ok()?;
        let grant = Arc::new(Grant { owner, folder });
        let chat = Arc::downgrade(&self.engine()?);
        *self.native_console.permissions.lock().unwrap() = Slot { active: Some(grant.clone()), pending: None };
        Some(Arc::new(Access {
            folder: grant.folder.clone(), scope: Some((chat, grant)), used: AtomicBool::new(false), terminal: Mutex::default(),
            #[cfg(test)] fixture_answer: false,
        }))
    }
}

pub(crate) struct Access {
    folder: PathBuf,
    scope: Option<(Weak<Aether>, Arc<Grant>)>,
    used: AtomicBool,
    terminal: Mutex<Terminal>,
    #[cfg(test)] fixture_answer: bool,
}

/// What the provider does in the terminal it was lent, as its runner tells it.
#[derive(Default)]
struct Terminal {
    /// The approved commands that did not end, by the provider's own call id.
    open: HashMap<String, Instant>,
    /// The last refusal the provider has no field for: the model reads it with the next result of Aether.
    refused: Option<String>,
    /// A command ran since somebody last asked.
    ran: bool,
    /// A command ran in this turn.
    worked: bool,
}

impl Access {
    pub(crate) fn folder(&self) -> &Path { &self.folder }
    pub(crate) fn mark_used(&self) { self.used.store(true, Ordering::Release); }
    pub(crate) fn used(&self) -> bool { self.used.load(Ordering::Acquire) }

    fn terminal(&self) -> std::sync::MutexGuard<'_, Terminal> { self.terminal.lock().unwrap_or_else(|e| e.into_inner()) }

    /// The provider was told to run the command of `id`: until `closed`, its silence is the command's.
    pub(crate) fn opened(&self, id: &str) {
        let mut terminal = self.terminal();
        (terminal.ran, terminal.worked) = (true, true);
        terminal.open.insert(id.to_owned(), Instant::now());
    }

    pub(crate) fn closed(&self, id: &str) {
        let mut terminal = self.terminal();
        if terminal.open.remove(id).is_some() { terminal.ran = true; }
    }

    /// Whether an approved command is still open, and not for longer than `limit`.
    pub(super) fn running(&self, limit: Duration) -> bool { self.terminal().open.values().any(|since| since.elapsed() < limit) }

    pub(crate) fn take_refusal(&self) -> Option<String> { self.terminal().refused.take() }

    /// Whether a command ran there in this turn.
    pub(crate) fn worked(&self) -> bool { self.terminal().worked }

    /// Whether a command ran there since the last time this was asked.
    pub(super) fn take_ran(&self) -> bool { std::mem::take(&mut self.terminal().ran) }

    /// Native provider receipts are scoped to this live chat grant. The command itself is
    /// reduced to the shared allowlisted label before it reaches the activity stream.
    pub(crate) fn command_activity(&self, provider: &'static str, command: &str) -> Option<crate::aether::activity::Trace> {
        self.scoped_activity(provider, &super::activity::local_label(command, &self.folder))
    }

    pub(crate) fn read_activity(&self, path: &str) -> Option<crate::aether::activity::Trace> {
        self.scoped_activity("Claude Code · Read", &super::short_path(path))
    }

    fn scoped_activity(&self, provider: &'static str, label: &str) -> Option<crate::aether::activity::Trace> {
        let (weak, grant) = self.scope.as_ref()?;
        let chat = weak.upgrade()?;
        if !chat.native_console.current(grant) || chat.web_tainted() { return None; }
        Some(chat.activity_for(Some(grant.owner.chat.clone()), provider, label))
    }

    pub(super) fn active(&self) -> bool {
        let Some((weak, grant)) = &self.scope else { return cfg!(test); };
        weak.upgrade().is_some_and(|chat| chat.native_console.current(grant) && !chat.web_tainted())
    }

    pub(super) fn waiting(&self) -> bool {
        let Some((weak, grant)) = &self.scope else { return false; };
        weak.upgrade().is_some_and(|chat| {
            let slot = chat.native_console.permissions.lock().unwrap();
            slot.pending.as_ref().is_some_and(|q| Arc::ptr_eq(&q.grant, grant) && q.until > Instant::now())
        })
    }

    #[cfg(test)]
    pub(crate) fn fixture(folder: PathBuf, allow: bool) -> Arc<Self> {
        Arc::new(Self { folder, scope: None, used: AtomicBool::new(false), terminal: Mutex::default(), fixture_answer: allow })
    }

    /// No callback means there is nothing to approve. Accept only existing
    /// provider evidence of a recognized read in this still-active turn.
    /// This cannot authorize a command, enqueue work or replay execution.
    pub(crate) fn observed_provider_read(&self, command: &str, cancel: &AtomicBool) -> bool {
        let Some((weak, grant)) = &self.scope else { return false; };
        let Some(chat) = weak.upgrade() else { return false; };
        if !self.active() || cancel.load(Ordering::SeqCst) || chat.stop.load(Ordering::SeqCst)
            || chat.question_expires().is_some() || grant.validate(&chat).is_err() { return false; }
        let call = Call { tool: operation::TOOL.into(), args: serde_json::json!({
            "folder": self.folder, "command": command
        }) };
        operation::Plan::prepare(&chat, &call).is_ok_and(|op| op.project() == grant.folder && op.provider_read_result())
            && grant.audit(&chat, "provider_read", None).is_ok()
    }

    /// Synchronous by design: the provider retains its own call ID and resumes
    /// the same tool invocation after this answer. A busy turn must not call say().
    /// A refusal is for the model: its kind first, and it does not end the turn.
    pub(crate) fn approve(&self, tool: &str, exact_command: &str, cwd: &Path, cancel: &AtomicBool) -> Result<(), String> {
        self.mark_used();
        let answer = self.decide(tool, exact_command, cwd, cancel).map_err(|why| refusal::of_kind(Because::State, &why));
        self.terminal().refused = answer.as_ref().err().cloned();
        answer
    }

    fn decide(&self, tool: &str, exact_command: &str, cwd: &Path, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::SeqCst) || cwd != self.folder { return Err(EXPIRED.into()); }
        #[cfg(test)]
        if self.scope.is_none() { return if self.fixture_answer { Ok(()) } else { Err(EXPIRED.into()) }; }
        let (weak, grant) = self.scope.as_ref().ok_or(EXPIRED)?;
        let chat = weak.upgrade().ok_or(EXPIRED)?;
        if !self.active() || chat.stop.load(Ordering::SeqCst) || chat.question_expires().is_some() { return Err(EXPIRED.into()); }
        // Reuse the operation guard and its exact-display constraints; never
        // reconstruct a shell command from provider prose, title or output.
        let call = Call { tool: operation::TOOL.into(), args: serde_json::json!({
            "folder": cwd, "command": exact_command, "purpose": tool
        }) };
        let op = operation::Plan::prepare(&chat, &call)?;
        if op.project() != grant.folder { return Err(EXPIRED.into()); }
        // In the interactive Aether chat the user's current typed request is
        // the authorization for ordinary terminal work. Keep the existing
        // Plan and all turn/folder checks, but do not ask for a redundant
        // second confirmation. Terminal-control actions stay on their
        // dedicated Aether tools; other host types retain the supervised flow.
        if chat.direct_chat() {
            if !chat.requested_action() || operation::terminal_control(exact_command) {
                return Err(Because::Safety.says("La consola no puede eliminar ni controlar terminales. Usa las herramientas dedicadas de Aether dentro de una petición activa."));
            }
            chat.check_native_build(exact_command).map_err(|why| refusal::of_kind(Because::Safety, &why))?;
            grant.validate(&chat)?;
            if !self.active() || cancel.load(Ordering::SeqCst) || chat.stop.load(Ordering::SeqCst) {
                return Err(EXPIRED.into());
            }
            op.check(&chat, true)?;
            grant.audit(&chat, "interactive_request", None)?;
            if !self.active() || cancel.load(Ordering::SeqCst) || chat.stop.load(Ordering::SeqCst) {
                return Err(EXPIRED.into());
            }
            return Ok(());
        }
        if op.routine_diagnostic() {
            grant.validate(&chat)?;
            if !self.active() || cancel.load(Ordering::SeqCst) || chat.stop.load(Ordering::SeqCst) {
                return Err(EXPIRED.into());
            }
            return grant.audit(&chat, "diagnostic", None);
        }
        let (send, receive) = mpsc::sync_channel(1);
        let question = Challenge::new(grant.clone(), send);
        let (id, until) = (question.id.clone(), question.until);
        let body = format!("Terminal de {} · {tool}\nCarpeta: {}\nComando exacto:\n{exact_command}\n\n{}",
            grant.owner.engine, grant.folder.display(), question.instructions());
        {
            let mut slot = chat.native_console.permissions.lock().unwrap();
            if !slot.active.as_ref().is_some_and(|current| Arc::ptr_eq(current, grant))
                || slot.pending.is_some() { return Err("Hay otra solicitud o la consola se desconectó.".into()); }
            slot.pending = Some(question);
        }
        chat.emit_console_block(|| ConsoleMessage::ConsolePermission(body));
        let allowed = loop {
            if cancel.load(Ordering::SeqCst) || !self.active() || chat.stop.load(Ordering::SeqCst)
                || Instant::now() >= until { break false; }
            match receive.recv_timeout(Duration::from_millis(100)) {
                Ok(yes) => break yes,
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        chat.native_console.clear_pending(&id);
        if !allowed {
            grant.audit(&chat, "command", Some(false))?;
            return Err(Because::Permission.says("Comando rechazado, cancelado o vencido."));
        }
        if !self.active() || cancel.load(Ordering::SeqCst) || Instant::now() >= until
            || chat.question_expires().is_some() || grant.owner != Identity::current(&chat)? { return Err(EXPIRED.into()); }
        op.check(&chat, true)?;
        grant.audit(&chat, "command", Some(true))?;
        if !self.active() || cancel.load(Ordering::SeqCst) || chat.stop.load(Ordering::SeqCst) { return Err(EXPIRED.into()); }
        Ok(())
    }
}
