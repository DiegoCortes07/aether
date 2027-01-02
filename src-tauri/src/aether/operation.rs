//! Shared execution for any model. A recognized project query never needs a shell. In the interactive chat a command needs
//! the order of its turn and no card: it is read the way its shell will (`line`), what nobody may do is refused (`guard`),
//! and what cannot be undone and nobody asked for waits for one yes (`loss`). A supervised host shows its card.
use super::{activity::{Outcome as State, Trace}, cloud_policy, edit, protocol, questionnaire, refusal::Because, workspace::Runner, Aether, Call, ConfirmPart};
use crate::assistant::{clean, policy, run_text};
use crate::verify::exec::{self, Outcome, Spec};
use line::{Line, Shell};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod guard;
mod line;
mod loss;
#[cfg(test)]
mod tests;

pub(super) use loss::Asked;

pub(super) const TOOL: &str = "run_operation";

/// Ending a process and closing a terminal of Aether's have tools of their own. This is not a sandbox for arbitrary shell
/// code.
pub(super) fn terminal_control(command: &str) -> bool { Line::read(command, None).ends_processes() }

const MAX_COMMAND_CHARS: usize = 8_192;
const MAX_FOLDER_CHARS: usize = 4_096;
const MAX_PURPOSE_CHARS: usize = 300;
const TIMEOUT: Duration = exec::MAX_TIMEOUT;
/// Where a command without a folder works, for whoever reads it.
const PC: &str = "este PC";

#[derive(Clone)]
pub(super) struct Plan {
    /// `None`: it is about the PC, and starts in an empty folder of AETHER's own.
    folder: Option<PathBuf>,
    command: String,
    purpose: String,
    background: bool,
    conversation: String,
    /// The shell of the terminal where a provider runs it, when it is one of its own and known.
    shell: Option<Shell>,
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    folder: String,
    command: String,
    purpose: String,
    background: bool,
}

pub(super) enum Diagnostic {
    Directory,
    Git(Vec<String>),
}

impl Diagnostic {
    /// No shell, interpolation, alias expansion or second model call. The code of Git and what it read, masked.
    fn run(self, runner: &dyn Runner, folder: &Path) -> Result<(i32, String), String> {
        let (code, text) = match self {
            Self::Directory => (0, folder.display().to_string()),
            Self::Git(args) => runner.run_readonly_git_long(&args, folder)?,
        };
        Ok((code, run_text::redact_output(&text)))
    }
}

impl Request {
    /// `direct`: the interactive chat, which takes several lines and may be about the PC. A card shows one line and its
    /// folder.
    fn parse(args: &serde_json::Value, direct: bool) -> Result<Self, String> {
        let bad = |why: &str| Because::Arguments.says(why);
        let object = args.as_object().ok_or_else(|| bad("run_operation requiere un objeto de argumentos"))?;
        if object.keys().any(|key| !matches!(key.as_str(), "folder" | "command" | "purpose" | "background")) {
            return Err(bad("run_operation recibió argumentos desconocidos: solo toma command, folder, purpose y background"));
        }
        let given = |name: &str| object.get(name).filter(|value| !value.is_null());
        let text = |name: &str| given(name).map_or(Ok(""), |value| value.as_str().ok_or_else(|| bad(&format!("«{name}» debe ser texto")))).map(str::to_owned);
        let (folder, command, mut purpose) = (text("folder")?, text("command")?, text("purpose")?);
        let background = given("background").map_or(Some(false), |value| value.as_bool().or_else(|| value.as_str()?.trim().parse().ok()))
            .ok_or_else(|| bad("«background» es true o false"))?;
        if command.trim().is_empty() { return Err(bad("falta «command»: el comando")); }
        if !direct && folder.trim().is_empty() { return Err(bad("falta «folder»: la ruta absoluta de una carpeta local")); }
        if !folder.trim().is_empty() && !Path::new(&folder).is_absolute() { return Err(bad("«folder» debe ser una ruta absoluta")); }
        if direct && command.chars().count() > MAX_COMMAND_CHARS {
            return Err(Because::Limit.says(&format!("el comando pasa de {MAX_COMMAND_CHARS} caracteres: guárdalo en un archivo con write_file y ejecuta ese archivo")));
        }
        // Nobody confirms these lines on a card, but what they say is still what runs.
        let lines = if direct { command.replace(['\r', '\n', '\t'], " ") } else { command.clone() };
        if direct { purpose = clean(&purpose.replace(hides, " "), MAX_PURPOSE_CHARS); }
        for (name, value, max) in [("folder", &folder, MAX_FOLDER_CHARS), ("command", &lines, MAX_COMMAND_CHARS), ("purpose", &purpose, MAX_PURPOSE_CHARS)] {
            validate_text(value, max, name).map_err(|why| bad(&why))?;
        }
        for (name, value) in [("folder", &folder), ("command", &command), ("purpose", &purpose)] {
            if run_text::redact_command(value) != *value {
                return Err(Because::Safety.says(&format!(
                    "«{name}» lleva escrita una clave o una contraseña. Quítala: usa la sesión que el programa ya tiene abierta, o pídele al usuario que la inicie él")));
            }
        }
        // A written high-risk approval is never an override for these.
        if policy::poses_as_radar(&command) { return Err(Because::Safety.says("el comando lleva la marca de una sesión interna de Radar, que esconde a quien la tiene. Quítala")); }
        guarded(&Line::read(&command, None))?;
        Ok(Self { folder, command, purpose, background })
    }
}

/// What nobody may run, whoever asks.
fn guarded(line: &Line) -> Result<(), String> {
    if guard::runs_unseen_code(line) {
        return Err(Because::Safety.says("ejecutaría código descargado o codificado que nadie ha leído. Escríbelo a la vista, o guárdalo en un archivo, léelo y ejecútalo después en otro comando"));
    }
    if let Some(credential) = guard::credential_sent(line) {
        return Err(Because::Safety.says(&format!("mandaría «{}» fuera de este PC, y es una credencial. Quítala del comando; si el usuario quiere enviarla, que lo haga él", clean(&credential, 80))));
    }
    Ok(())
}

/// Bidi overrides, isolates, zero-width formatting and all controls can make an approval card lie.
fn hides(c: char) -> bool {
    c.is_control() || matches!(c, '\u{00ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn validate_text(value: &str, max: usize, field: &str) -> Result<(), String> {
    if value.chars().count() > max { return Err(format!("«{field}» es demasiado largo para mostrarlo completo")); }
    if value.contains(hides) { return Err(format!("«{field}» contiene caracteres ocultos, que no se pueden mostrar con seguridad; escríbelo sin ellos")); }
    Ok(())
}

impl Plan {
    /// The command as it was written and where, with what nobody may run already refused. Nothing says yet that it may run
    /// now: `check` does.
    pub(super) fn read(chat: &Aether, call: &Call) -> Result<Self, String> { Self::written_for(None, chat, call) }

    fn written_for(shell: Option<Shell>, chat: &Aether, call: &Call) -> Result<Self, String> {
        if call.tool != TOOL { return Err(Because::Arguments.says("herramienta incorrecta")); }
        let direct = chat.direct_chat();
        let request = Request::parse(&call.args, direct)?;
        if shell.is_some() { guarded(&Line::read(&request.command, shell))?; }
        let folder = if request.folder.trim().is_empty() { None } else {
            Some(checked_folder(chat, &request.folder).map_err(|why| Because::Access.says(&if direct {
                format!("{}. Para trabajar en otra carpeta usa add_root; para algo del PC, deja «folder» fuera", why.trim_end_matches('.'))
            } else { why }))?)
        };
        let conversation = chat.conversation_key().ok_or_else(|| Because::State.says("no hay una conversación guardada para autorizar esta operación"))?;
        Ok(Self { folder, command: request.command, purpose: request.purpose, background: request.background, conversation, shell })
    }

    pub(super) fn prepare(chat: &Aether, call: &Call) -> Result<Self, String> { Self::prepare_in("", chat, call) }

    /// The same for what a provider runs in a `terminal` of its own, read the way the shell of that one does.
    pub(super) fn prepare_in(terminal: &str, chat: &Aether, call: &Call) -> Result<Self, String> {
        let plan = Self::written_for(Shell::of(terminal), chat, call)?;
        plan.permitted(chat)?;
        Ok(plan)
    }

    fn line(&self) -> Line { Line::read(&self.command, self.shell) }

    /// Exact, argument-closed diagnostics: no user-defined aliases, files, hooks,
    /// command composition or data supplied by a model. An unknown command is not
    /// necessarily dangerous, but absence of a warning never authorizes a shell.
    pub(super) fn routine_diagnostic(&self) -> bool {
        let Some(folder) = self.folder.as_ref().filter(|_| matches!(policy::danger(&self.command), policy::Danger::None)) else { return false };
        match self.command.as_str() {
            "Get-Location" if cfg!(windows) => true,
            "git --version" | "git rev-parse --show-toplevel" | "git rev-parse --is-inside-work-tree"
            | "git rev-parse --verify HEAD" | "git rev-parse --abbrev-ref HEAD" => {
                // Some Windows command interpreters search the current directory first.
                ["git", "git.exe", "git.com", "git.cmd", "git.bat", "git.ps1"].iter().all(|file|
                    matches!(std::fs::symlink_metadata(folder.join(file)), Err(e) if e.kind() == std::io::ErrorKind::NotFound))
            }
            _ => false,
        }
    }

    /// A provider may report a read it handled itself, without asking its
    /// client to approve a shell invocation. This only classifies evidence:
    /// it must NOT grant future commands or sign an ACP permission response.
    pub(super) fn provider_read_result(&self) -> bool {
        self.routine_diagnostic() || self.config_read().is_some()
    }

    /// This is a file lookup, not permission to run a shell or inspect the
    /// user's Git configuration. Follow no includes, even for local files.
    fn config_read(&self) -> Option<Vec<String>> {
        let folder = self.folder.as_ref()?;
        if !matches!(policy::danger(&self.command), policy::Danger::None) { return None; }
        let words = self.command.split(' ').collect::<Vec<_>>();
        let ["git", "config", "--file", file, "--get", key] = words.as_slice() else { return None; };
        // A single ordinary file in the current project, one literal key,
        // no options, includes, shell punctuation, traversal or indirection.
        let literal = |s: &str| s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !s.contains("..") && !s.ends_with('.') && !crate::assistant::lookups::secretish(s);
        if !literal(file) || !literal(key) || !key.contains('.') { return None; }
        let path = folder.join(file);
        (!crate::assistant::lookups::denied_anywhere(&path)
            && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024)
            && super::workspace::real_path(&path).is_ok_and(|real| real == path))
            .then(|| ["config", "--no-includes", "--file", *file, "--get", *key].map(str::to_owned).to_vec())
    }

    /// The host can handle more reads than a provider's permission callback:
    /// it can replace an entire, simple request with the existing isolated Git
    /// reader. Never approve an equivalent-looking arbitrary command string.
    /// `direct`: the interactive chat, where the words of Git may have quotes; a
    /// supervised host shows a card for anything that is not plain words.
    pub(super) fn diagnostic(&self, direct: bool) -> Option<Diagnostic> {
        self.folder.as_ref()?;
        if self.command == "pwd" || (cfg!(windows) && self.command == "Get-Location") {
            return Some(Diagnostic::Directory);
        }
        if self.command == "git --version" { return Some(Diagnostic::Git(vec!["--version".into()])); }
        if let Some(args) = self.config_read() { return Some(Diagnostic::Git(args)); }
        if !direct && !(self.command.starts_with("git ") && matches!(policy::danger(&self.command), policy::Danger::None)
            && self.command.bytes().all(|b| b.is_ascii_alphanumeric() || b" ._-/=:^".contains(&b))) {
            return None;
        }
        let (sub, args) = self.line().git_alone()?;
        super::git_tools::read_only_args(&sub, &args).ok().map(Diagnostic::Git)
    }

    /// Re-check the current turn, exact folder and user's scoped permission.
    pub(super) fn check(&self, chat: &Aether, approved: bool) -> Result<(), String> {
        let now = |why: &str| Because::State.says(why);
        if !chat.direct_chat() && !approved && self.diagnostic(false).is_none() {
            return Err(Because::Permission.says("la operación necesita una petición directa"));
        }
        if chat.read_only_host() || chat.stop.load(Ordering::SeqCst) { return Err(now("la operación se detuvo o el servicio es de solo lectura")); }
        // The typed confirmation has its own user row. The pending card, not a row id shared
        // between two different turns, binds the immutable command to this conversation.
        if chat.conversation_key().as_ref() != Some(&self.conversation) {
            return Err(now("cambió la conversación; vuelve a proponer la operación"));
        }
        if let Some(folder) = &self.folder {
            if checked_folder(chat, &folder.to_string_lossy()).map_err(|why| Because::Access.says(&why))? != *folder {
                return Err(now("cambió la carpeta aprobada; vuelve a proponer la operación"));
            }
        }
        self.permitted(chat)
    }

    fn permitted(&self, chat: &Aether) -> Result<(), String> {
        if chat.direct_chat() { self.allowed(chat) } else { check_permission(chat, self.project()) }
    }

    /// What the interactive chat asks of a command. One that only looks passes anywhere; the rest follows the user's
    /// switches, the rules of each project it reaches and the agents at work there.
    fn allowed(&self, chat: &Aether) -> Result<(), String> {
        // AETHER's own closed questions to Git need no order.
        if self.diagnostic(true).is_some() { return Ok(()); }
        if !chat.requested_action() {
            return Err(Because::Permission.says("Nadie ha pedido esto en el chat, o lo que lo pedía ya se cerró. Cuéntale qué harías y pregúntaselo en una frase: con su «sí» se hace."));
        }
        let line = self.line();
        if line.ends_processes() {
            return Err(Because::Safety.says("Usa stop_agent para cerrar terminales y stop_process para detener un trabajo del chat (id) o un programa del PC (pid y name)."));
        }
        if line.only_looks() { return Ok(()); }
        // Where it works with its project, and the projects of what else it names, also from there.
        let reached = |changed: bool| self.folder.iter().cloned().chain(self.folder.as_deref().and_then(project_of))
            .chain(line.places(changed, self.project()).iter().filter_map(|place| project_of(&line::plain(Path::new(place))))).collect::<BTreeSet<_>>();
        let changed = reached(true);
        if !chat.turn_edits_frozen() || !chat.edits_enabled() || !changed.iter().all(|folder| chat.project_edits_enabled(folder)) {
            return Err(Because::Permission.says(&format!("{}. Mientras, pasan los comandos que solo leen.", edit::Reason::SwitchOff.message())));
        }
        if !line.builds_nothing_here() && reached(false).iter().any(|folder| chat.cloud_git_only(folder)) {
            return Err(Because::Permission.says(&format!(
                "El proyecto es Git-only y este comando podría compilar, probar o levantar algo en este PC. Pasan las lecturas, Git, gh, mover y borrar archivos, y lo que corre en otra máquina. {}", cloud_policy::CLOUD_ALTERNATIVE)));
        }
        if !changed.is_empty() && !line.spares_the_folder() {
            let pass = "Pasan las lecturas y el Git que no toca sus archivos: fetch, push, branch, tag y worktree add.";
            let sessions = chat.assistant.terminals().and_then(|terminals| terminals.list_observed().ok())
                .filter(|(_, connected)| *connected != Some(false)).map(|(sessions, _)| sessions)
                .ok_or_else(|| Because::Access.says(&format!("El host de terminales no responde y no se sabe si hay un agente trabajando ahí. {pass}")))?;
            let events = chat.assistant.events_arc();
            let agents = changed.iter().flat_map(|folder| edit::agents_in_project(folder, &sessions, &events)).collect::<Vec<_>>();
            let blockers = agents.into_iter().filter(|(_, activity, _)| *activity != edit::AgentActivity::Idle).collect::<Vec<_>>();
            if blockers.len() == 1 && blockers[0].1 == edit::AgentActivity::Busy {
                let (terminal, _, session) = &blockers[0];
                if let Some(session) = session {
                    chat.waits.allow_refusal_wait(&chat.origin(), terminal, session);
                    let target = format!("t-{terminal}");
                    return Err(Because::State.says(&format!("Hay un agente trabajando en esa carpeta («{target}»). Puedes esperarlo con wait_for usando exactamente «{target}», o trabajar en otra. {pass}")));
                }
            }
            if !blockers.is_empty() {
                return Err(Because::State.says(&format!("Hay un agente o una sesión sin estado verificable en esa carpeta. No puedo autorizar una espera automática; consulta terminal_agents y espera o trabaja en otra. {pass}")));
            }
        }
        self.agreed_to_lose(chat, &line)
    }

    /// What cannot be undone runs when the user's own words asked for it, or after one yes to its question.
    fn agreed_to_lose(&self, chat: &Aether, line: &Line) -> Result<(), String> {
        let from = |path: &Path| Some(line::plain(&self.project().join(path))).filter(|path| path.is_absolute());
        let project = |at: &Path| from(at).map(|at| project_of(&at).unwrap_or(at)).map(|at| super::workspace::real_path(&at).unwrap_or(at)).map_or_else(String::new, |at| at.to_string_lossy().into_owned());
        let losses = loss::of(line, &|path| from(path).is_some_and(|path| path.exists()), &project);
        if losses.is_empty() { return Ok(()); }
        // What they pasted or quoted asks for nothing of this.
        let order = chat.orders.only_typed(&chat.requested_words().unwrap_or_default());
        let (own, decided) = (questionnaire::asked_for(&order), questionnaire::decided(&order));
        let left = losses.into_iter().filter(|loss| !loss.asked(unpasted(own))
            && !decided.iter().any(|(question, answer)| loss.asked(answer) || loss.named_in(question) && loss.agreed(answer))).collect::<Vec<_>>();
        if let Some(hidden) = left.iter().find_map(|loss| loss.hidden()) {
            let shown = if hidden.is_empty() { String::new() } else { format!(" («{}»)", clean(hidden, 80)) };
            return Err(Because::Arguments.says(&format!("el comando borra algo que no nombra{shown}: escribe ahí su nombre o su ruta, sin variables ni listas, para poder preguntárselo al usuario")));
        }
        let chat_id = chat.waits.chat_id(chat.conversation_key().as_ref());
        let (open, elsewhere) = chat.processes.asked(|asked| { let open = asked.open(chat_id, own, left); let elsewhere = asked.elsewhere(&open); (open, elsewhere) });
        if open.is_empty() { return Ok(()); }
        Err(Because::Permission.says(&format!("No tiene vuelta atrás y el encargo no lo pide. Pregúntaselo al usuario con estas palabras: {} Con su «sí», repite el mismo comando.", loss::questions(&open, elsewhere))))
    }

    pub(super) fn summary(&self) -> String {
        let purpose = if self.purpose.is_empty() { String::new() } else { format!(" ({})", self.purpose) };
        format!("ejecutar con {} en {}{purpose}:\n«{}»", interpreter(self.folder.as_deref()).1, self.place(), self.command)
    }

    /// Short non-sensitive audit identity; never includes command text or a user-supplied purpose.
    pub(super) fn target(&self) -> String {
        let Some(folder) = &self.folder else { return PC.to_owned() };
        format!("carpeta local: {}", clean(folder.file_name().and_then(|n| n.to_str()).unwrap_or("carpeta local"), 80))
    }

    /// Empty when it is about the PC.
    pub(super) fn project(&self) -> &Path { self.folder.as_deref().unwrap_or(Path::new("")) }

    pub(super) fn place(&self) -> String { self.folder.as_ref().map_or_else(|| PC.to_owned(), |folder| folder.to_string_lossy().into_owned()) }

    /// Its call does not wait for the end.
    pub(super) fn background(&self) -> bool { self.background }

    pub(super) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(format!("ejecutar una operación local confirmada en {}", self.place())),
            ConfirmPart::data("Intérprete", format!("{} (no interactivo)", interpreter(self.folder.as_deref()).1)),
            ConfirmPart::data("Carpeta de trabajo", self.place()),
            ConfirmPart::data("Comando exacto", self.command.clone())];
        if !self.purpose.is_empty() { parts.push(ConfirmPart::data("Motivo", self.purpose.clone())); }
        parts
    }

    pub(super) fn execute(&self, stop: &AtomicBool, mut trace: Trace, host: &str) -> exec::Run {
        let spec = shell_spec(self.folder.as_deref(), &self.command);
        let ready = std::fs::create_dir(&spec.scratch).and_then(|()| if self.folder.is_none() { std::fs::create_dir(&spec.cwd) } else { Ok(()) });
        if ready.is_err() {
            let run = exec::not_run("no pude crear su carpeta temporal");
            leave(&mut trace, &run);
            trace.finish(State::Failed, "PC · No se inició");
            return run;
        }
        let mut detail = host.to_owned();
        let result = exec::run_observed(&spec, exec::user_env(&spec), &exec::job_containment, stop, |pid| {
            detail = format!("{host} · PID {pid}");
            trace.running(&detail);
        });
        let state = match &result.outcome {
            Outcome::Exited(code) => {
                detail.push_str(&format!(" · salida {code}"));
                if *code == 0 { State::Succeeded } else { State::Failed }
            }
            Outcome::Stopped => State::Cancelled,
            Outcome::TimedOut => { detail.push_str(" · tiempo agotado"); State::Failed }
            Outcome::NotRun(_) => { detail.push_str(" · no se inició"); State::Failed }
            Outcome::Failed(_) => State::Failed,
        };
        leave(&mut trace, &result);
        trace.finish(state, &detail);
        crate::verify::snapshot::remove_tree(&spec.scratch);
        result
    }

    /// A diagnostic, told as the run of any other command.
    pub(super) fn look(&self, diagnostic: Diagnostic, runner: &dyn Runner, mut trace: Trace) -> exec::Run {
        let began = Instant::now();
        let mut run = exec::not_run("");
        match diagnostic.run(runner, self.project()) {
            Ok((code, text)) => {
                exec::tell_follower(&text);
                (run.outcome, run.total_bytes, run.output) = (Outcome::Exited(code), text.len() as u64, text);
            }
            Err(why) => run.outcome = Outcome::Failed(why),
        }
        run.duration_ms = began.elapsed().as_millis() as u64;
        leave(&mut trace, &run);
        trace.finish(if went_well(&run) { State::Succeeded } else { State::Failed }, "PC · Diagnóstico");
        run
    }

    pub(super) fn activity_label(&self) -> String {
        super::activity::local_label(&self.command, self.project())
    }

    pub(super) fn activity(&self, chat: &Aether) -> Trace {
        let mut trace = chat.activity_for(Some(self.conversation.clone()), TOOL, &self.activity_label());
        trace.at("PC", "");
        trace
    }
}

/// What the user can see of a run once it ended: its output is masked already.
fn leave(trace: &mut Trace, run: &exec::Run) {
    let (code, why) = match &run.outcome {
        Outcome::Exited(code) => (Some(*code), ""),
        Outcome::TimedOut => (None, "Llegó a su límite de tiempo y se cortó."),
        Outcome::NotRun(why) | Outcome::Failed(why) => (None, why.as_str()),
        Outcome::Stopped => (None, ""),
    };
    trace.left(code, why, &run.output);
}

impl Aether {
    /// What the user typed or chose may be the answer to a question about something that cannot be undone. `request` is
    /// what the turn acts for, and `turns` what was said before it.
    pub(super) fn hear_about_losses(&self, text: &str, request: &str, options: Option<&[String]>, turns: &[(u64, String, String)]) {
        let said = options.and_then(|options| protocol::resolve_option_choice(text, options).map(|at| options[at].as_str())).unwrap_or(text);
        // What came by itself after the question did not answer it.
        let since = || turns.iter().rev().take_while(|(_, role, _)| role == "aether").map(|(_, _, text)| text.as_str());
        let asked = since().find(|text| text.contains('?')).or_else(|| since().next()).unwrap_or_default();
        // The host appends an audit footer that can quote a proposed question.
        // That quote is not a question the model actually asked.
        let asked = asked.split_once(&format!("\n\n{}", super::UNRUN_PREFIX)).map_or(asked, |(reply, _)| reply);
        let plain = matches!(protocol::parse_answer(said), protocol::Answer::Yes);
        let decided = questionnaire::decided(request);
        self.processes.asked(|losses| losses.answered(questionnaire::asked_for(request), |loss| loss.asked(unpasted(said))
            || loss.named_in(asked) && (plain || loss.agreed(said))
            || decided.iter().any(|(question, answer)| loss.asked(answer) || loss.named_in(question) && loss.agreed(answer))));
    }
}

/// What the user says in `text`, without what they pasted with it: an error of Git names the command that loses the work.
fn unpasted(text: &str) -> &str { super::backlog::instruction(text).unwrap_or_default() }

/// The checkout that holds `place`; without one, `place` itself when it is a folder.
fn project_of(place: &Path) -> Option<PathBuf> {
    let near = place.ancestors().find(|folder| folder.is_dir())?;
    super::dispatch::worktree::git_ancestor(near).or_else(|| (near == place).then(|| near.to_owned()))
}

pub(super) fn checked_folder(chat: &Aether, raw: &str) -> Result<PathBuf, String> {
    validate_text(raw, MAX_FOLDER_CHARS, "folder")?;
    if run_text::redact_command(raw) != raw { return Err("La ruta parece contener un secreto.".into()); }
    let path = Path::new(raw);
    if !path.is_absolute() { return Err("«folder» debe ser una carpeta local absoluta existente".into()); }
    let allowed = chat.git_folder_allowed(raw)?;
    if !path.is_dir() { return Err("«folder» debe ser una carpeta local absoluta existente".into()); }
    let real = crate::aether::workspace::real_path(path)?;
    if real != allowed { return Err("No pude comprobar la ruta local exacta de la carpeta.".into()); }
    if crate::verify::exec::real_location_problem(&real).is_some() { return Err("No se permiten carpetas de red o dispositivos.".into()); }
    Ok(real)
}

fn check_permission(chat: &Aether, folder: &Path) -> Result<(), String> {
    if !chat.turn_edits_frozen() || !chat.edits_enabled() { return Err("Las operaciones locales necesitan la autorización activa de ediciones de este turno.".into()); }
    workspace_permission(chat, folder)
}

/// A native provider and the shared local execution tool obey the same project checks.
pub(super) fn workspace_permission(chat: &Aether, folder: &Path) -> Result<(), String> {
    workspace_permission_inner(chat, folder, true)
}

/// Workspace safety checks for explicit local Git merge actions already exempted from Git-only
/// by `processes::launch::Plan::prepare` (still enforces edits enabled, connected terminal host,
/// and no active non-idle agent in `folder`).
pub(super) fn git_workspace_permission(chat: &Aether, folder: &Path) -> Result<(), String> {
    workspace_permission_inner(chat, folder, false)
}

fn workspace_permission_inner(chat: &Aether, folder: &Path, enforce_git_only: bool) -> Result<(), String> {
    if !chat.edits_enabled() { return Err("Las operaciones locales están desactivadas en esta sesión.".into()); }
    if !chat.project_edits_enabled(folder) { return Err("Las operaciones locales están desactivadas para esta carpeta.".into()); }
    if enforce_git_only {
        if let Some(why) = cloud_policy::local_execution_refusal(chat, folder, "ejecutar comandos") { return Err(why); }
    }
    let terminals = chat.assistant.terminals().ok_or("No se puede comprobar si hay agentes activos en esta carpeta.")?;
    let (sessions, connected) = terminals.list_observed().map_err(|_| "No se pudo comprobar el host de terminales; no se ejecutó nada".to_owned())?;
    if connected == Some(false) { return Err("El host de terminales no está conectado; no se puede comprobar si hay agentes activos.".into()); }
    let events = chat.assistant.events_arc();
    if edit::agents_in_project(folder, &sessions, &events).iter().any(|(_, activity, _)| *activity != edit::AgentActivity::Idle) {
        return Err("Hay un agente activo o una sesión sin estado verificable en esta carpeta; no se ejecutó nada.".into());
    }
    Ok(())
}

/// The shell of a command, and its name. PowerShell 7 when it is installed: it knows `&&`. Never one that `folder` brings.
#[cfg(windows)]
fn interpreter(folder: Option<&Path>) -> (PathBuf, &'static str) {
    let under = |variable: &str, usual: &str| std::env::var_os(variable).map_or_else(|| PathBuf::from(usual), PathBuf::from);
    Some(under("ProgramFiles", r"C:\Program Files").join(r"PowerShell\7\pwsh.exe")).filter(|file| file.is_file())
        .or_else(|| exec::resolve_in_path(&["pwsh.exe"], &std::env::var("PATH").unwrap_or_default(), &folder.into_iter().collect::<Vec<_>>()))
        .map_or_else(|| (under("SystemRoot", r"C:\Windows").join(r"System32\WindowsPowerShell\v1.0\powershell.exe"), "Windows PowerShell"), |file| (file, "PowerShell 7"))
}

#[cfg(unix)]
fn interpreter(_: Option<&Path>) -> (PathBuf, &'static str) { (PathBuf::from("/bin/sh"), "/bin/sh") }

fn shell_spec(folder: Option<&Path>, command: &str) -> Spec {
    // What it prints reaches the chat as UTF-8, whatever the code page of the PC.
    #[cfg(windows)]
    let args = vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), format!("{}{command}", crate::tui::shell::UTF8_PREFIX)];
    #[cfg(unix)]
    let args = vec!["-c".into(), command.to_owned()];
    let scratch = std::env::temp_dir().join(format!("aether-operation-{}", uuid::Uuid::new_v4()));
    Spec {
        program: interpreter(folder).0, args,
        cwd: folder.map_or_else(|| scratch.join("vacia"), Path::to_owned),
        scratch,
        target_dir: None,
        host_env: std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).collect(),
        timeout: TIMEOUT,
        forbidden: folder.into_iter().map(Path::to_owned).collect(),
    }
}

pub(super) fn went_well(run: &exec::Run) -> bool { matches!(run.outcome, Outcome::Exited(0)) }

/// How a command ended, in the few words of a line of news.
pub(super) fn how(run: &exec::Run) -> String {
    let time = super::background::elapsed(run.duration_ms);
    match &run.outcome {
        Outcome::Exited(0) => format!("terminó bien en {time}"),
        Outcome::Exited(code) => format!("terminó con código {code} en {time}"),
        Outcome::TimedOut => format!("lo detuve a los {time}, que es el máximo"),
        Outcome::Stopped => format!("se detuvo a los {time}"),
        Outcome::NotRun(why) => format!("no se inició: {}", clean(why, 200)),
        Outcome::Failed(why) => format!("falló la ejecución: {}", clean(why, 200)),
    }
}

/// One line of the runner's own, which is all the user reads of a command.
pub(super) fn receipt(result: &exec::Run) -> String {
    let status = match &result.outcome {
        Outcome::Exited(code) => format!("código {code}"),
        Outcome::TimedOut => "tiempo agotado".to_owned(),
        Outcome::Stopped => "detenida".to_owned(),
        Outcome::NotRun(_) => "no se inició".to_owned(),
        Outcome::Failed(_) => "falló la ejecución".to_owned(),
    };
    let why = if let Outcome::NotRun(why) | Outcome::Failed(why) = &result.outcome { format!(" {}", clean(why, 400)) } else { String::new() };
    format!("Operación local: {status}; duración {} ms; salida {} bytes{}.{why}",
        result.duration_ms, result.total_bytes, if result.truncated { " (truncada)" } else { "" })
}

pub(super) fn outcome_text(result: &exec::Run) -> Result<String, String> {
    let mut text = receipt(result);
    if !result.output.is_empty() { text.push('\n'); text.push_str(&result.output); }
    if went_well(result) { Ok(text) } else { Err(text) }
}

/// Why a command did not start, for its call.
pub(super) fn not_started(result: &exec::Run) -> Option<String> {
    let Outcome::NotRun(why) = &result.outcome else { return None };
    Some(Because::State.says(&format!("el comando no se inició: {}", clean(why, 300))))
}
