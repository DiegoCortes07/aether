//! `resume_agent`: continues a session an agent CLI keeps in its own store (the ones the radar shows), with its
//! conversation, in a terminal of AETHER's host, instead of starting a new agent.
//!
//! The model names the session and nothing else that matters: the folder, the permission mode and whether something still
//! has it open are read here from the session's own record (`saved_session`), shown on the card, and looked at again when
//! the user says yes (`actions::Plan::Resume`). It always asks. A model can ask for fewer permissions than the session
//! had, never for more.
use super::protocol::Call;
use super::{consequences, edit, read_progress, Aether, AetherEvent, ConfirmPart, Followup, Pending, ToolOutcome};
use crate::assistant::actions::{launch, resume_refusal, ResumeRequest};
use crate::assistant::{clean, is_assistant_workspace, norm};
use crate::collector::now_ms;
use crate::native_transcript::NativeSource;
use crate::saved_session::{self, Lock, Open};

pub(super) const TOOL: &str = "resume_agent";

/// The tool's schema, added to a turn's prompt only when it is about continuing something (the rules sit at their size budget).
const GUIDE: &str = "
Continue a saved agent session:
{\"tool\":\"resume_agent\",\"args\":{\"session\":\"id of the session, copied whole from World or session_list\",\"task\":\"optional: what to tell it once it is back, in the user's words\",\"permissions\":\"same (default: the ones it ran with) | ask (only when the user wants it to ask before acting)\",\"folder\":\"only when Radar answers that it does not know the session's folder\"}}   (opens the SAME session, with its conversation, in an AETHER terminal; Radar finds its folder and its permissions and asks the user)
- When the user wants to continue, resume, reopen or pick up agents or sessions that were closed (the computer went off, a window was closed), call resume_agent, one call per session, in the same reply when there are several. Never start_agent or dispatch_mission, which begin without that conversation, and never tell the user to type `claude --continue` themselves. Find the ids in World, agent_tree or session_list; never invent one, and ask which one only when several fit. A session that is still open is not resumed: if it is a live t- terminal, use message_agent. «Resume» said in Spanish means summarize: then read the session instead.
";

/// Starts of words that say the turn is about continuing something, in what the user wrote or in AETHER's last reply
/// (a plain «sí» accepts what it offered there). Compared without accents.
const STEMS: [&str; 12] = ["reanud", "retom", "resum", "continu", "reabr", "reactiv", "recuper", "prosig", "sesion", "session", "resucit", "reviv"];
const WORDS: [&str; 10] = ["sigue", "sigan", "seguir", "seguian", "apague", "apago", "apagado", "reinicie", "cerre", "reopen"];

/// How long after its last write a session that nothing can tell closed is taken as still in use.
const QUIET_MS: u64 = 2 * 60 * 1000;
const OPENCODE_PAGES: usize = 6;

fn speaks_of_continuing(text: &str) -> bool {
    let plain: String = text.to_lowercase().chars().map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' => 'u', c => c }).collect();
    plain.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|w| w == TOOL || WORDS.contains(&w) || STEMS.iter().any(|s| w.starts_with(s)))
}

/// A saved session as its own store describes it.
struct Saved {
    program: &'static str,
    /// As Radar's events name it (`agy:<id>`), which is also how the host links the terminal to it.
    id: String,
    title: Option<String>,
    updated_ms: u64,
    place: Option<saved_session::Place>,
    /// Every folder it is known to have worked in.
    seen: Vec<String>,
    permissions: Permissions,
    lock: Lock,
}

/// What is known of the permissions it ran with.
enum Permissions {
    Mode(String),
    /// Its record does not say, or names a mode its program cannot be started with.
    Unsaid(Option<String>),
    /// The program takes them from its own configuration, not from the session.
    OwnConfig,
}

/// The mode that asks before acting, never wider than `mode`: one that already did less than that stays as it was.
fn asking(program: &str, mode: Option<&str>) -> String {
    match program {
        "codex" => format!("on-request/{}", if mode.is_some_and(|m| m.ends_with("/read-only")) { "read-only" } else { "workspace-write" }),
        _ => mode.filter(|m| matches!(*m, "plan" | "dontAsk")).unwrap_or("manual").to_owned(),
    }
}

/// A permission mode in the user's words, with the program's own name for it.
fn mode_text(mode: &str) -> String {
    if let Some((approval, sandbox)) = mode.split_once('/') {
        let asks = if approval == "never" { "sin pedir permiso" } else { "pidiendo permiso cuando lo necesite" };
        let reach = match sandbox { "danger-full-access" => "con acceso a todo el equipo", "read-only" => "solo lectura", _ => "escribiendo solo en su carpeta" };
        return format!("{asks}, {reach} ({approval}, {sandbox})");
    }
    let said = match mode {
        "bypassPermissions" => "sin pedir permiso para nada",
        "acceptEdits" => "edita sin preguntar y pide permiso para lo demás",
        "auto" => "decide solo qué necesita tu permiso",
        "dontAsk" => "no pregunta: rechaza lo que no esté ya permitido",
        "plan" => "solo planifica, no cambia nada",
        _ => "pide permiso antes de actuar",
    };
    format!("{said} ({mode})")
}

/// The mode a session goes on with (None: its program's own configuration) and how the card says it.
fn permissions_of(saved: &Saved, ask_first: bool) -> Result<(Option<String>, String), String> {
    let name = launch::label(saved.program);
    let same = |had: &str| format!("los mismos con que corría: {}", mode_text(had));
    Ok(match (&saved.permissions, ask_first) {
        (Permissions::OwnConfig, true) => return Err(format!("{name} toma los permisos de su propia configuración: no puedo cambiarlos al reanudar")),
        (Permissions::OwnConfig, false) => (None, format!("los de la configuración de {name}; la sesión no guarda otros")),
        (Permissions::Mode(had), true) => { let mode = asking(saved.program, Some(had)); let text = if mode == *had { same(had) } else { format!("{}; antes corría {}", mode_text(&mode), mode_text(had)) }; (Some(mode), text) }
        (Permissions::Mode(had), false) => (Some(had.clone()), same(had)),
        // Not known: never wider than asking, whatever the user's settings say for a new session.
        (Permissions::Unsaid(named), _) => {
            let mode = asking(saved.program, named.as_deref());
            let why = named.as_ref().map_or_else(|| "la sesión no dice con cuáles corría".to_owned(), |n| format!("corría con un modo que no puedo repetir («{}»)", clean(n, 40)));
            let text = format!("{}; {why}", mode_text(&mode));
            (Some(mode), text)
        }
    })
}

fn ago(ms: u64) -> String {
    match ms / 60_000 {
        0 => "hace menos de un minuto".into(),
        m if m < 60 => format!("hace {m} min"),
        m if m < 48 * 60 => format!("hace {} h", m / 60),
        m => format!("hace {} días", m / (24 * 60)),
    }
}

/// Enough of an id to tell it from the others.
fn short(id: &str) -> String {
    let bare = read_progress::bare_session_id(id);
    match bare.strip_prefix("ses_") { Some(rest) => format!("ses_{}", rest.chars().take(8).collect::<String>()), None => bare.chars().take(8).collect() }
}

impl Aether {
    /// The tool's schema for this turn: when the user speaks of continuing something, or answers AETHER's own offer to.
    pub(super) fn resume_prompt(&self, user: &str) -> &'static str {
        let offered = || self.history().iter().rev().find(|t| t.role == "aether").is_some_and(|t| {
            let text = t.text.to_lowercase();
            ["reanud", "retom", "--continue", "--resume"].iter().any(|w| text.contains(w))
        });
        if speaks_of_continuing(user) || offered() { GUIDE } else { "" }
    }

    pub(super) fn resume_agent(&self, call: &Call) -> ToolOutcome {
        self.state("investigando");
        self.resume_checked(call).unwrap_or_else(|why| self.refuse(TOOL, &why))
    }

    fn resume_checked(&self, call: &Call) -> Result<ToolOutcome, String> {
        let typed = call.text("session");
        let wanted = self.session_of_terminal(typed.trim())?;
        let ask_first = match call.text("permissions").trim() {
            "" | "same" => false,
            "ask" => true,
            _ => return Err("permissions solo admite same (los que tenía) o ask (que pida permiso antes de actuar)".into()),
        };
        if self.hidden_session_ids().contains(read_progress::bare_session_id(&wanted)) {
            return Err(HIDDEN.into());
        }
        // The task is checked first: a refusal there must not cost reading the whole session.
        let task = call.text("task");
        let (task, danger) = if task.trim().is_empty() { (None, Vec::new()) } else {
            match self.first_task(TOOL, &task) { Ok((task, danger, _)) => (Some(task), danger), Err(refused) => return Ok(refused) }
        };
        let saved = self.saved_session(&wanted)?;
        // Again with its whole id: a short one names it too.
        if self.hidden_session_ids().contains(read_progress::bare_session_id(&saved.id)) { return Err(HIDDEN.into()); }
        if let Some(why) = self.order_with_session(&saved.id) { return Err(why); }
        let now = now_ms();
        let name = launch::label(saved.program).to_owned();
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        if let Some(why) = resume_refusal(&list, &saved.id, &saved.lock) { return Err(why); }
        let quiet = now.saturating_sub(saved.updated_ms);
        let unknown = saved.lock.open() == Open::Unknown;
        if unknown && quiet < QUIET_MS {
            return Err(format!("esa sesión de {name} escribió {} y no puedo comprobar si sigue abierta en otra ventana; dos procesos a la vez dañarían la conversación. Ciérrala allí y vuelve a pedirlo en un par de minutos", ago(quiet)));
        }
        let (folder, moved) = self.folder_of(&saved, call.text("folder").trim())?;
        if is_assistant_workspace(&folder) || self.assistant.internal_folder(&folder) {
            return Err("esa sesión es del propio AETHER, no de un agente tuyo".into());
        }
        let (mode, permissions) = permissions_of(&saved, ask_first)?;
        // An incompatibility is said before the confirmation card: a mode the open host would ignore is refused here,
        // never after asking the user to confirm a resume that could come back with wider permissions.
        self.can_go_on(saved.program, mode.as_ref())?;
        let title = saved.title.as_deref().map(|t| clean(t, 80)).filter(|t| !t.trim().is_empty());
        let tag = short(&saved.id);
        let which = title.as_ref().map_or_else(|| tag.clone(), |t| format!("«{t}» ({tag})"));
        let mut lines = vec![
            format!("Reanudar una sesión de {name} que ya existe, con su conversación. No se inicia un agente nuevo."),
            format!("Sesión: {which}"),
            format!("Última actividad: {}", ago(quiet)),
            format!("Carpeta: {}{}", clean(&folder, 200), moved.as_ref().map_or_else(String::new, |m| format!(" ({m})"))),
            format!("Permisos: {permissions}"),
        ];
        if unknown { lines.push(format!("Ojo: no puedo comprobar si sigue abierta en otra ventana de {name}. Confirma solo si la cerraste.")); }
        let budget = self.budget_gate(std::path::Path::new(&folder), false);
        let note = [budget.exceeded, budget.notes].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let sentence = format!("reanudar la sesión {which} de {name} que ya existe, con su conversación y sin iniciar un agente nuevo, en {}{}. Permisos: {permissions}",
            clean(&folder, 200), moved.map_or_else(String::new, |m| format!(" ({m})")));
        let request = ResumeRequest {
            program: saved.program.into(), session: saved.id, folder, title: title.unwrap_or_else(|| format!("{name} · {tag}")),
            permissions: mode, lock: saved.lock, sentence,
        };
        let issued = self.assistant.propose_resume(&request)?;
        let then = task.map(|task| Followup { task: edit::handoff::with_task_done_instruction(task), automatic: false, images: Vec::new() });
        // Replace any older question; only one is open at a time.
        self.drop_own_question();
        if self.direct_chat() {
            if unknown {
                self.assistant.withdraw_unshown_action(&issued.token);
                return Err("No puedo comprobar si la sesión sigue abierta; no inicié otra.".into());
            }
            return Ok(self.run_requested(Pending::Action { token: issued.token, proposal: issued.proposal, danger, expires_at: issued.expires_at, then }));
        }
        let mut what = issued.target_label.clone();
        if let Some(then) = &then { what.push_str(&format!(", y pasarle esta tarea: «{}»", clean(&then.task, super::FIRST_TASK_CHARS))); }
        if unknown { what.push_str(". No puedo comprobar si sigue abierta en otra ventana: confirma solo si la cerraste"); }
        let question = self.ask_text(&what, &danger);
        let mut parts = vec![ConfirmPart::action(lines.join("\n"))];
        if let Some(then) = &then { parts.push(ConfirmPart::prompt("Mensaje al reanudar", clean(&then.task, super::PROMPT_CHARS))); }
        let parts = consequences::add(parts, &what, consequences::of_action(&issued.proposal, false), (!note.is_empty()).then_some(note.as_str()));
        self.waiting_row(super::WAITING_CONFIRMATION);
        self.emit(AetherEvent::Confirm { title: clean(&issued.proposal.title, 120), what, danger: danger.clone(), parts, question: question.clone(), expires_at: issued.expires_at });
        self.state(if danger.is_empty() { "esperando" } else { "peligro" });
        *self.pending.lock().unwrap() = Some(Pending::Action { token: issued.token, proposal: issued.proposal, danger, expires_at: issued.expires_at, then });
        Ok(ToolOutcome::Ask(question))
    }

    /// Whether the open host starts `program` with exactly that mode.
    fn can_go_on(&self, program: &str, mode: Option<&String>) -> Result<(), String> {
        let check = crate::terminal::protocol::LaunchOptions { permissions: mode.cloned(), shared_cargo_target: true, ..Default::default() };
        self.assistant.terminals().map_or(Ok(()), |term| term.preflight_launch(program, &check).map_err(|err| launch::resume_error(program, &err)))
    }

    /// Opens again the session of an agent of AETHER whose terminal is not there any more: in the folder it was given and
    /// with the permissions it had. Whoever asks did see that terminal close, so nothing is asked; one that is open
    /// somewhere else is refused like any other. The new terminal.
    pub(super) fn resume_own(&self, session: &str, folder: &str) -> Result<String, String> {
        let saved = self.saved_session(session)?;
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        if let Some(why) = resume_refusal(&list, &saved.id, &saved.lock) { return Err(why); }
        let (place, _) = self.folder_of(&saved, folder)?;
        let (own, place_in) = (norm(folder), norm(&place));
        if place_in != own && !place_in.starts_with(&format!("{own}/")) { return Err("esa sesión terminó trabajando en otra carpeta".into()); }
        let (permissions, _) = permissions_of(&saved, false)?;
        self.can_go_on(saved.program, permissions.as_ref())?;
        let title = saved.title.as_deref().map(|t| clean(t, 80)).filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| format!("{} · {}", launch::label(saved.program), short(&saved.id)));
        let request = ResumeRequest {
            program: saved.program.into(), session: saved.id, folder: place, title, permissions, lock: saved.lock,
            sentence: "reanudar la sesión de un agente de un encargo".into(),
        };
        let issued = self.assistant.propose_resume(&request)?;
        let opened = self.assistant.execute_chat_request(&issued.token, &issued.proposal).map_err(|e| e.message)?;
        opened.spawned.ok_or_else(|| "el host no devolvió la terminal nueva".to_owned())
    }

    /// The session `typed` names. A terminal of the host (`t-…`) stands for the session it was linked to.
    fn session_of_terminal(&self, typed: &str) -> Result<String, String> {
        if typed.is_empty() { return Err("falta session: el id de la sesión, como sale en World o en session_list".into()); }
        let Some(hosted) = typed.strip_prefix("t-") else { return Ok(typed.to_owned()) };
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let Some(s) = list.iter().find(|s| s.id == hosted) else { return Err(format!("no hay ninguna terminal {}", clean(typed, 40))) };
        if s.alive { return Err(format!("{} sigue viva: su sesión ya está abierta ahí; usa message_agent para seguir con ella", clean(typed, 40))); }
        s.linked_session_id.clone().ok_or_else(|| format!("{} terminó sin una sesión enlazada que se pueda continuar", clean(typed, 40)))
    }

    /// The one session `wanted` names (whole, or by its unique end) in the stores of the programs that can continue one.
    fn saved_session(&self, wanted: &str) -> Result<Saved, String> {
        let id = read_progress::bare_session_id(wanted);
        let mut found = self.native_session("claude", NativeSource::Claude, id)?;
        if found.is_none() { found = self.native_session("codex", NativeSource::Codex, id)?; }
        if found.is_none() { found = self.gentle_session(id)?; }
        if found.is_none() { found = self.native_session("agy", NativeSource::Agy, id)?; }
        if found.is_none() { found = self.opencode_session(id)?; }
        found.ok_or_else(|| "no encuentro esa sesión en lo que guardan Claude Code, Codex, Gentle Shell, Antigravity ni OpenCode: copia el id completo de World o de session_list".into())
    }

    fn native_session(&self, program: &'static str, source: NativeSource, id: &str) -> Result<Option<Saved>, String> {
        let (id, path, updated_ms) = match self.native_source_store().locate(source, id) {
            Ok(found) => found,
            Err(e) if e == "session not found" => return Ok(None),
            Err(_) => return Err(AMBIGUOUS.into()),
        };
        if source == NativeSource::Agy {
            let id = format!("agy:{id}");
            let place = self.seen_folder(&id)?.map(|folder| saved_session::Place { folder, gone: None });
            return Ok(Some(Saved { program, title: None, updated_ms, seen: place.iter().map(|p| p.folder.clone()).collect(), place, permissions: Permissions::OwnConfig, lock: Lock::Nothing, id }));
        }
        let facts = saved_session::read_facts(program, &path).map_err(|_| "no pude leer esa sesión")?;
        if facts.subagent { return Err(SUBAGENT.into()); }
        if !facts.has_messages { return Err("esa sesión no tiene ningún mensaje: no hay conversación que continuar".into()); }
        let lock = match (source, path.parent().and_then(|p| p.parent()).and_then(|p| p.parent())) {
            (NativeSource::Claude, Some(home)) => Lock::ClaudeRegistry { registry: home.join("sessions"), id: id.clone() },
            (NativeSource::Codex, _) => Lock::Rollout(path),
            _ => Lock::Nothing,
        };
        Ok(Some(Saved {
            program, id, updated_ms, lock, title: facts.title,
            place: saved_session::place(facts.opened.as_deref(), facts.last.as_deref()),
            seen: [facts.opened, facts.last].into_iter().flatten().collect(),
            permissions: facts.permissions.map_or(Permissions::Unsaid(facts.unknown_mode), Permissions::Mode),
        }))
    }

    /// A Gentle Shell session. It is always continued in the folder of its header: elsewhere Gentle Shell does not find
    /// it and begins an empty one with the same id, which is also what it would do with a sub-agent's.
    fn gentle_session(&self, id: &str) -> Result<Option<Saved>, String> {
        let (session, path) = match self.transcript_store().locate(id) {
            Ok(found) => found,
            Err(e) if e.contains("ambiguous") || e.contains("duplicate") => return Err(AMBIGUOUS.into()),
            Err(_) => return Ok(None),
        };
        if session.parent_session_id.is_some() || path.components().any(|c| c.as_os_str() == "gentle-agents") { return Err(SUBAGENT.into()); }
        Ok(Some(Saved {
            program: "gentle-shell", id: session.id, title: session.label, updated_ms: session.updated_ms,
            place: session.cwd.clone().map(|folder| saved_session::Place { folder, gone: None }), seen: session.cwd.into_iter().collect(),
            permissions: Permissions::OwnConfig, lock: Lock::Nothing,
        }))
    }

    fn opencode_session(&self, id: &str) -> Result<Option<Saved>, String> {
        let store = self.opencode_source_store();
        let (mut cursor, mut rows) = (None, Vec::new());
        for _ in 0..OPENCODE_PAGES {
            let Ok(page) = store.list(cursor.take(), 50) else { break };
            rows.extend(page["sessions"].as_array().cloned().unwrap_or_default());
            cursor = Some(page["next"].clone()).filter(|c| !c.is_null());
            if cursor.is_none() || rows.iter().any(|r| r["id"] == id) { break; }
        }
        let row = match crate::pi_transcript::resolve_session(rows.into_iter().filter_map(|r| Some((r["id"].as_str()?.to_owned(), r))), id) {
            Ok(row) => row,
            Err(e) if e == "session not found" => return Ok(None),
            Err(_) => return Err(AMBIGUOUS.into()),
        };
        if row["parentSessionId"].is_string() { return Err(SUBAGENT.into()); }
        let text = |key: &str| row[key].as_str().map(str::to_owned);
        Ok(Some(Saved {
            program: "opencode", id: text("id").unwrap_or_default(), title: text("title"), updated_ms: row["updatedMs"].as_u64().unwrap_or(0),
            place: text("cwd").map(|folder| saved_session::Place { folder, gone: None }), seen: text("cwd").into_iter().collect(),
            permissions: Permissions::OwnConfig, lock: Lock::Nothing,
        }))
    }

    /// The last folder Radar saw a session work in, for a store that does not keep it.
    fn seen_folder(&self, id: &str) -> Result<Option<String>, String> {
        let events = self.assistant.events();
        let mine = || events.iter().filter(|e| e.session_id == id);
        if mine().any(|e| e.parent_session_id.is_some()) { return Err(SUBAGENT.into()); }
        Ok(mine().filter(|e| e.project.is_some()).max_by_key(|e| e.ts).and_then(|e| e.project.clone()))
    }

    /// The folder it continues in, and what the card says when that is not where it was opened. `typed` only fills a gap:
    /// a folder the session never worked in is refused, not used.
    fn folder_of(&self, saved: &Saved, typed: &str) -> Result<(String, Option<String>), String> {
        let Some(place) = &saved.place else {
            if typed.is_empty() { return Err(format!("no sé en qué carpeta trabajaba esa sesión de {}: pregúntasela al usuario y vuelve a llamar con folder", launch::label(saved.program))); }
            return Ok((typed.to_owned(), Some("la que me diste; la sesión no la guarda".into())));
        };
        if !typed.is_empty() && norm(typed) != norm(&place.folder) && !saved.seen.iter().any(|f| norm(f) == norm(typed)) {
            return Err(format!("esa sesión trabajó en {}, no en {}: se reanuda donde trabajó; llama otra vez sin folder", clean(&place.folder, 200), clean(typed, 200)));
        }
        let opened = saved.seen.first();
        let moved = match (&place.gone, opened) {
            (Some(gone), _) => Some(format!("donde se abrió; su última carpeta de trabajo, {}, ya no existe", clean(gone, 200))),
            (None, Some(opened)) if norm(opened) != norm(&place.folder) => Some(format!("donde trabajaba de verdad; se abrió en {}", clean(opened, 200))),
            _ => None,
        };
        Ok((place.folder.clone(), moved))
    }
}

const HIDDEN: &str = "esa sesión está oculta: si el usuario quiere continuarla, muéstrala antes con unhide_agent";
const AMBIGUOUS: &str = "ese id corto vale para varias sesiones: copia el id completo de World o de session_list";
const SUBAGENT: &str = "esa sesión es de un subagente: se continúa desde la sesión principal que lo lanzó, no por separado";
