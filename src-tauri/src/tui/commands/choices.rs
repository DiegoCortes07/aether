//! The choices of a bare command (command selectors): what `/theme`, `/key`, `/roots`, `/cuotas`, `/mcp`, `/budget`…
//! open when they are typed without arguments, the modal `/model` and `/effort` already open (`provider::Picker`).
//!
//! A choice is a command line, never an action of its own: Enter on a `Then::Run` row runs that line through the very
//! path the typed line takes (`keys::State::command` without the selector, then the loop and the panel), so the
//! selector and the text form cannot drift apart. A `Then::Next` row opens the choices of its line one level deeper (a
//! verb, then what it acts on); a `Then::Type` row puts its line in the input, for the part that cannot be listed (a
//! path, a number, a message). The first row of a command whose bare form shows something («estado», «lista») runs that
//! bare form, so nothing the bare command did is lost.
//!
//! Only commands whose values can be listed have a selector (`SELECTORS`); free-text commands (`/rename`, `/send`'s
//! message, `/memory`'s query) keep the plain input. What the lists need from the running program (the agents of the
//! radar and the hidden ones, the missions, the roots, the MCP servers…) is handed in as `Data`, read by the loop when
//! the selector opens: nothing here reads a disk or a store. With nothing to choose, `nothing` says why and what to do.

use super::super::{mention, theme};
use crate::assistant::actions::launch;
use crate::assistant::registry;

/// What Enter does with a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// Runs the line, as typed.
    Run,
    /// Opens the choices of the line.
    Next,
    /// Puts the line in the input, a space after it, to be finished by hand.
    Type,
}

/// One row of a selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// The command line the row stands for, without the slash (`theme claro`, `roots add`).
    pub(crate) line: String,
    /// What the row says first (`claro`, `add`).
    pub(crate) label: String,
    /// A few words on it, the same kind of fact on every row.
    pub(crate) about: String,
    /// A second fact, in a column of its own.
    pub(crate) more: String,
    /// The short reference it is typed with, when the label is not it: the last column, the first a narrow list drops.
    pub(crate) code: String,
    /// What Enter does with it, when every row would say the same: told once, under the list.
    pub(crate) note: String,
    /// The value in use.
    pub(crate) current: bool,
    /// The engine or the program it stands for (`theme::identity`'s key), to wear its icon; empty for none.
    pub(crate) brand: String,
    /// Its label is a folder: its last part names it.
    pub(crate) path: bool,
    /// `about` is the state of an engine, as the provider picker says it.
    pub(crate) state: bool,
    pub(crate) then: Then,
}

impl Then {
    /// The mark of a row Enter does not run: one that opens more choices, one that is finished in the input.
    pub(crate) fn mark(self) -> &'static str {
        match self {
            Then::Run => "",
            Then::Next => "›",
            Then::Type => "…",
        }
    }
}

impl Choice {
    fn new(line: impl Into<String>, label: impl Into<String>, about: impl Into<String>, then: Then) -> Self {
        Self { line: line.into(), label: label.into(), about: about.into(), more: String::new(), code: String::new(), note: String::new(), current: false, brand: String::new(), path: false, state: false, then }
    }

    fn run(line: impl Into<String>, label: impl Into<String>, about: impl Into<String>) -> Self {
        Self::new(line, label, about, Then::Run)
    }

    fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    fn brand(mut self, brand: impl Into<String>) -> Self {
        self.brand = brand.into();
        self
    }

    /// A row named by a folder, and what Enter does with it.
    fn folder(line: String, folder: &str, note: &str) -> Self {
        Self { path: true, ..Self::run(line, folder, "").note(note) }
    }

    /// Its row as plain words: its label and what is said of it, the value in use and its mark after them.
    #[cfg(test)]
    pub(crate) fn said(&self) -> String {
        let words = [&self.label, &self.about, &self.more, &self.code].into_iter().filter(|text| !text.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let current = if self.current { " (actual)" } else { "" };
        let gap = if self.then.mark().is_empty() { "" } else { " " };
        format!("{words}{current}{gap}{}", self.then.mark())
    }
}

/// An agent as every agent command lists it: the one the user sees on the radar, or one they hid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentRow {
    /// The word the commands take: `t-1a2b`, or the session id of a hidden agent without a terminal.
    pub(crate) word: String,
    /// Its program (`codex`, `gentle-shell`…); empty when nothing says it.
    pub(crate) program: String,
    /// The name this computer gave it (`/alias`); empty for none.
    pub(crate) name: String,
    /// The last folder of its project.
    pub(crate) project: String,
    /// The title of its terminal.
    pub(crate) title: String,
    /// What it is doing, in the words of the radar.
    pub(crate) state: String,
    /// Its terminal still runs.
    pub(crate) alive: bool,
    /// It waits for a permission.
    pub(crate) waiting: bool,
    /// The user hid it from the radar.
    pub(crate) hidden: bool,
    /// The user deleted it (`/unhide` alone lists it).
    pub(crate) deleted: bool,
    /// The host has a terminal of it.
    pub(crate) hosted: bool,
}

impl AgentRow {
    /// How the user knows it: the name they gave it, else its program.
    fn label(&self) -> String {
        match (self.name.as_str(), self.program.as_str()) {
            ("", "") => "Agente sin datos".to_owned(),
            ("", program) => launch::label(program).to_owned(),
            (name, _) => name.to_owned(),
        }
    }

    /// Where it works, and the title of its terminal when it says something else.
    fn about(&self) -> String {
        let said = [&self.program, &self.name, &self.project];
        let title = Some(super::clip(&self.title, 32)).filter(|t| !t.is_empty() && !said.iter().any(|s| s.eq_ignore_ascii_case(&self.title)) && *t != launch::label(&self.program));
        [Some(self.project.clone()).filter(|p| !p.is_empty()), title].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }

    fn choice(&self, verb: &str, then: Then, note: &str) -> Choice {
        Choice {
            more: self.state.clone(), code: super::clip(&self.word, 12),
            ..Choice::new(format!("{verb} {}", self.word), self.label(), self.about(), then).note(note).brand(self.program.clone())
        }
    }
}

/// The agents a command can act on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    /// The ones on the radar.
    Shown,
    /// Those and the hidden ones the host still has.
    All,
    /// Of all, the ones that run.
    Running,
    /// Of all, the ones that ended.
    Ended,
}

/// The commands that act on an agent, and on which.
const AGENTS: [(&str, Who); 12] = [
    ("tail", Who::All), ("send", Who::Running), ("stop", Who::Running), ("open", Who::All), ("approve", Who::Running), ("deny", Who::Running),
    ("interrupt", Who::Running), ("restart", Who::All), ("forget", Who::Ended), ("hide", Who::Shown), ("alias", Who::Shown), ("watch", Who::Shown),
];

/// The commands that act on a mission and list nothing else.
const MISSIONS: [&str; 7] = ["diff", "merge", "resolve", "discard", "deliver", "stop-integrator", "integrator-prompt"];

/// Whether `command` lists the agents (`Data::agents`).
pub(crate) fn takes_agent(command: &str) -> bool {
    AGENTS.iter().any(|(name, _)| *name == command)
}

/// The agents `command` lists: the visible ones first, then the ones that run, each group as it came. For a permission,
/// the ones that wait for it go before.
fn agents_for<'a>(command: &str, data: &'a Data) -> Vec<&'a AgentRow> {
    let who = AGENTS.iter().find(|(name, _)| *name == command).map_or(Who::All, |(_, who)| *who);
    let mut rows: Vec<&AgentRow> = data.agents.iter().filter(|a| match who {
        Who::Shown => !a.hidden,
        Who::All => true,
        Who::Running => a.alive,
        Who::Ended => !a.alive,
    }).collect();
    let asks = matches!(command, "approve" | "deny");
    rows.sort_by_key(|a| (asks && !a.waiting, a.hidden, !a.alive));
    rows
}

/// Why the selector of `command` has nothing to list, and what to do about it. `None` when the bare command says it better.
pub(crate) fn nothing(command: &str, data: &Data) -> Option<String> {
    let hidden = if data.hidden.iter().any(|a| !a.deleted) { " /unhide muestra los que ocultaste." } else { "" };
    if let Some((_, who)) = AGENTS.iter().find(|(name, _)| *name == command) {
        return Some(match who {
            Who::Ended => "No hay agentes terminados que olvidar; uno activo se detiene antes con /stop.".to_owned(),
            Who::Running => format!("No hay agentes activos. /new inicia uno.{hidden}"),
            Who::Shown => format!("No hay agentes en el radar. /new inicia uno.{hidden}"),
            Who::All => format!("No hay agentes abiertos. /new inicia uno.{hidden}"),
        });
    }
    if MISSIONS.contains(&command) {
        return Some("No hay misiones. /mission despacha una.".to_owned());
    }
    (command == "unhide").then(|| "No hay ningún agente oculto. d en el radar o /hide oculta uno.".to_owned())
}

/// A saved conversation as `/resume` lists it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Conversation {
    /// The reference `/resume` takes.
    pub(crate) id: String,
    pub(crate) title: String,
    /// How long ago it was last used, in milliseconds.
    pub(crate) idle_ms: u64,
    pub(crate) turns: usize,
    pub(crate) current: bool,
}

/// How long ago something happened, in one unit: «ahora», «hace 4 min», «hace 3 h», «hace 1 día», «hace 9 días», «hace 2 meses».
pub(crate) fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (hours, days) = (minutes / 60, minutes / (60 * 24));
    match (minutes, hours, days) {
        (0, ..) => "ahora".to_owned(),
        (_, 0, _) => format!("hace {minutes} min"),
        (.., 0) => format!("hace {hours} h"),
        (.., 1) => "hace 1 día".to_owned(),
        (.., 2..=59) => format!("hace {days} días"),
        (.., 60..=729) => format!("hace {} meses", days / 30),
        _ => format!("hace {} años", days / 365),
    }
}

/// What the lists need from the running program, read by the loop as the selector opens.
#[derive(Clone, Debug, Default)]
pub(crate) struct Data {
    /// The engines a key can be saved for and what the provider picker says of each (`Disponible`, «Sin clave.»…), by
    /// engine id; an engine missing here is said without a state.
    pub(crate) key_states: Vec<(&'static str, String)>,
    /// Whether AETHER's micro edits are on (`None` without a chat).
    pub(crate) edits: Option<bool>,
    /// Who can read images for a model that does not see them (`/vision`).
    pub(crate) vision: Vec<crate::assistant::image_reader::Offer>,
    /// The agents of the radar, and the hidden ones the host still has a terminal of.
    pub(crate) agents: Vec<AgentRow>,
    /// Every agent the user hid or deleted (`/unhide`).
    pub(crate) hidden: Vec<AgentRow>,
    /// The comparisons of two missions: the id `/compare` takes, the task and the two models.
    pub(crate) comparisons: Vec<(String, String, String)>,
    /// The messages of this conversation, oldest first: who wrote each one and how it starts (`/fork`).
    pub(crate) messages: Vec<(String, String)>,
    /// Whether the memory is summed up by a model (`None` without a chat).
    pub(crate) synthesis: Option<bool>,
    /// The mode of the voice, whether it is muted and whether it goes on listening after each reply.
    pub(crate) voice: Option<(crate::voice::Mode, bool, bool)>,
    /// The model chosen to look at the screen (`/computer motor`); `None` for the automatic one.
    pub(crate) motor: Option<String>,
    /// The missions: the word the mission commands take and what the row says of it.
    pub(crate) missions: Vec<(String, String)>,
    /// Night workbench tracks (`"<id>:<track>"`, `"<estado> · <título>"`) surfaced in `/diff`, `/merge`, `/discard`.
    pub(crate) night_tracks: Vec<(String, String)>,
    /// The work roots (`/roots remove`).
    pub(crate) roots: Vec<String>,
    /// The MCP servers and whether each is enabled.
    pub(crate) mcp: Vec<(String, bool)>,
    /// Gentle Shell's profiles and whether each is the session's.
    pub(crate) profiles: Vec<(String, bool)>,
    /// The programs `/new` starts (`None`: the default list).
    pub(crate) programs: Option<Vec<String>>,
    /// The saved conversations, the most recent first.
    pub(crate) conversations: Vec<Conversation>,
    /// The agents `/watch` watches: the ref `/watch off` takes (one word) and the label its row shows.
    pub(crate) watched: Vec<(String, String)>,
    /// The user's own prompts and commands, by name.
    pub(crate) prompts: Vec<String>,
    /// The folders approved to start agents without asking (`/folders forget`).
    pub(crate) folders: Vec<String>,
    /// The project folders known to the radar (`/project`, `/worktrees`).
    pub(crate) projects: Vec<String>,
}

/// The commands a bare word opens a selector for. `provider`, `model` and `effort` open their own modals (the loop).
pub(crate) const SELECTORS: &[&str] = &[
    "theme", "key", "roots", "cuotas", "mcp", "budget", "autonomy", "edits", "interfaz", "planet", "watch", "worktrees", "project", "profile", "resume", "prompt", "folders", "new", "tail", "send", "stop",
    "open", "approve", "deny", "interrupt", "restart", "forget", "hide", "unhide", "alias", "diff", "merge", "resolve",
    "discard", "deliver", "stop-integrator", "integrator-prompt", "vision", "login", "mission", "compare", "tree", "fork",
    "synthesis", "voz", "computer",
];

/// Commands whose bare form already does something (`/live` opens or closes its view,
/// `/copy` copies the last reply, `/benchmarks` compares the models): alone they keep doing it, and only the preview
/// lists their values.
pub(crate) const PREVIEW_ONLY: &[&str] = &["live", "copy", "benchmarks"];

/// Whether `word` alone opens a selector.
pub(crate) fn has_selector(word: &str) -> bool {
    SELECTORS.iter().any(|s| s.eq_ignore_ascii_case(word))
}

/// The title of the selector of `line`: the command as typed so far (`/cuotas quitar`).
pub(crate) fn title(line: &str) -> String {
    format!("/{}", line.trim())
}

/// The words `/theme` says of each palette.
fn theme_about(name: &str) -> &'static str {
    match name {
        "constelación" => "oscuro, el predeterminado",
        "alto-contraste" => "máximo contraste para leer mejor",
        "claro" => "fondo claro",
        "nebulosa" => "berenjena y lavanda, el de órbita",
        "medianoche" => "azul de noche y luz cálida, el de horizonte",
        "eclipse" => "casi negro y oro",
        "aurora" => "verde polar sobre agua profunda",
        "marte" => "tierra roja y luz azul, el de colonia",
        "cobalto" => "azul pleno y amarillo",
        "selene" => "claro, gris frío y ultramar",
        "alba" => "claro y cálido, rosa y ciruela",
        "nácar" => "claro, vidrio marino y mora",
        "duna" => "claro, marfil cálido, índigo y óxido",
        "manglar" => "oscuro, verde de manglar, nectarina y menta",
        "prisma" => "oscuro, ciruela, coral e hielo",
        _ => "tema",
    }
}

/// The engines `/key` takes, each with the word it is typed with: DeepSeek, the direct APIs, every keyed compatible
/// engine, in the registry's order, and OpenCode Go (its key only reads its quota).
pub(crate) fn key_engines() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut engines: Vec<(&'static str, &'static str, &'static str)> = registry::ENGINES
        .iter()
        .filter_map(|e| { let word = *e.key_aliases.first()?; super::super::keys::SecretTarget::from_arg(word).map(|target| (word, target.label(), e.id)) })
        .collect();
    engines.push(("opencode-go", "OpenCode Go", "opencode-go"));
    engines
}

/// The choices of `line` (a bare command, or a command and the words a `Then::Next` row added), or `None` when the
/// command has no selector or the line is past what can be listed. An empty list means there is nothing to choose now
/// (no agents, no missions): the loop then says why (`nothing`) or answers as the bare command always did.
pub(crate) fn choices(line: &str, data: &Data) -> Option<Vec<Choice>> {
    let mut words = line.split_whitespace();
    let command = words.next()?.to_lowercase();
    let rest: Vec<&str> = words.collect();
    if !has_selector(&command) && !PREVIEW_ONLY.contains(&command.as_str()) {
        return None;
    }
    let agents = |verb: &str, then: Then, note: &str| -> Vec<Choice> {
        agents_for(verb, data).into_iter().map(|agent| agent.choice(verb, then, note)).collect()
    };
    let missions = |verb: &str| -> Vec<Choice> {
        data.missions.iter().map(|(word, said)| Choice::run(format!("{verb} {word}"), word.clone(), said.clone())).collect()
    };
    let night_tracks = |verb: &str| -> Vec<Choice> {
        data.night_tracks.iter().map(|(ref_id, summary)| Choice::run(format!("{verb} {ref_id}"), ref_id.clone(), summary.clone())).collect()
    };
    let list = match (command.as_str(), rest.as_slice()) {
        ("theme", []) => theme::theme_names()
            .iter()
            .map(|name| Choice::run(format!("theme {name}"), *name, theme_about(name)).current(*name == theme::active_theme()))
            .collect(),
        ("key", []) => key_engines()
            .into_iter()
            .map(|(word, label, id)| {
                let state = data.key_states.iter().find(|(engine, _)| *engine == id).map(|(_, said)| said.clone());
                let (about, known) = match (id, state) {
                    ("opencode-go", _) => ("solo para ver su cuota".to_owned(), false),
                    (_, Some(state)) => (state, true),
                    (_, None) => ("API key".to_owned(), false),
                };
                Choice { state: known, ..Choice::run(format!("key {word}"), label, about).brand(id) }
            })
            .collect(),
        ("interfaz", []) => {
            let current = super::super::interface::current();
            super::super::interface::Interface::ALL
                .into_iter()
                .map(|which| Choice::run(format!("interfaz {}", which.name()), which.name(), which.about()).current(which == current))
                .collect()
        }
        ("planet", []) => {
            let ornaments = super::super::universe::ornaments();
            [("corazón", ornaments.heart), ("nombre", ornaments.name)]
                .into_iter()
                .map(|(word, on)| Choice::run(format!("planet {word}"), word, if on { "encendido: lo apaga" } else { "apagado: lo enciende" }))
                .collect()
        }
        ("edits", []) => on_off("edits", data.edits, "ediciones y comandos locales del chat"),
        ("vision", []) => data.vision.iter().map(|offer| Choice::run(format!("vision {}", offer.word), offer.label.clone(), offer.about.clone()).current(offer.current).brand(offer.brand)).collect(),
        ("cuotas", []) => vec![
            Choice::new("cuotas quitar", "quitar", "oculta una cuota de la pantalla", Then::Next),
            Choice::new("cuotas agregar", "agregar", "vuelve a mostrar una cuota", Then::Next),
            Choice::run("cuotas equipos", "equipos", "muestra tus equipos en su lugar: este PC y tus máquinas (F8)"),
            Choice::run("cuotas ver", "ver", "vuelve a las cuotas"),
        ],
        ("cuotas", [verb]) => {
            let show = super::super::quota::shown::shows(verb)?;
            super::super::quota::shown::choices()
                .into_iter()
                .filter(|(_, on)| *on != show)
                .map(|(name, _)| Choice::run(format!("cuotas {verb} {name}"), name, if show { "oculta: la muestra" } else { "en pantalla: la oculta" }))
                .collect()
        }
        ("copy", []) => vec![
            Choice::run("copy", "última respuesta", "copia la última respuesta de AETHER"),
            Choice::run("copy código", "código", "copia su último bloque de código"),
            Choice::new("copy", "n-ésima", "escribe el número de la respuesta", Then::Type),
        ],
        ("roots", []) => {
            let mut list = vec![Choice::run("roots", "lista", "las carpetas raíz de trabajo"), Choice::new("roots add", "add", "añade una carpeta raíz (escribe su ruta)", Then::Type)];
            if !data.roots.is_empty() {
                list.push(Choice::new("roots remove", "remove", "quita una carpeta raíz", Then::Next));
            }
            list
        }
        ("roots", ["remove"]) => data.roots.iter().map(|root| Choice::folder(format!("roots remove {root}"), root, "La quita (pide confirmación)")).collect(),
        ("mcp", []) => {
            let mut list = vec![Choice::run("mcp", "estado", "servidores MCP y sus herramientas")];
            if !data.mcp.is_empty() {
                list.extend([
                    Choice::new("mcp enable", "enable", "activa un servidor", Then::Next),
                    Choice::new("mcp disable", "disable", "desactiva un servidor", Then::Next),
                    Choice::new("mcp restart", "restart", "reinicia un servidor", Then::Next),
                ]);
            }
            list
        }
        ("mcp", [verb @ ("enable" | "disable" | "restart")]) => data
            .mcp
            .iter()
            .filter(|(_, on)| match *verb { "enable" => !on, "disable" | "restart" => *on, _ => true })
            .map(|(name, on)| Choice::run(format!("mcp {verb} {name}"), name.clone(), if *on { "activo" } else { "desactivado" }))
            .collect(),
        ("budget", []) => vec![
            Choice::run("budget", "consumo", "consumo de hoy y de la semana, y los topes"),
            Choice::new("budget set", "set", "fija un tope", Then::Next),
            Choice::new("budget clear", "clear", "quita un tope", Then::Next),
        ],
        ("budget", [verb @ ("set" | "clear")]) => BUDGET_SCOPES
            .iter()
            .map(|(scope, about)| {
                let then = if *verb == "set" { Then::Type } else { Then::Run };
                Choice::new(format!("budget {verb} {scope}"), *scope, *about, then)
            })
            .collect(),
        ("profile", []) => data.profiles.iter().map(|(name, active)| Choice::run(format!("profile {name}"), name.clone(), "perfil de Gentle Shell").current(*active)).collect(),
        ("new", []) => {
            let defaults = ["claude", "codex", "gentle-shell", "opencode", "agy"].map(str::to_owned);
            data.programs.as_deref().unwrap_or(&defaults).iter().map(|p| Choice::new(format!("new {p}"), p.clone(), "", Then::Type).brand(p.clone()).note("Después, [@carpeta] y [tarea]")).collect()
        }
        ("tail", []) => agents("tail", Then::Run, "Muestra sus últimas líneas"),
        ("send", []) => agents("send", Then::Type, "Escribe el mensaje"),
        ("stop", []) => agents("stop", Then::Run, "Lo detiene (pide confirmación)"),
        ("open", []) => {
            let mut list: Vec<Choice> = agents_for("open", data).into_iter()
                .map(|a| a.choice("open", Then::Run, if a.hidden { "Lo devuelve al radar y abre su terminal" } else { "Abre su terminal" })).collect();
            // One without a terminal cannot be opened, only shown again.
            if data.hidden.iter().any(|a| !a.hosted && !a.deleted) {
                list.push(Choice::new("unhide", "más ocultos", "", Then::Next).note("No tienen terminal que abrir: solo vuelven al radar"));
            }
            list
        }
        ("approve", []) => agents("approve", Then::Run, "Aprueba su permiso (pide confirmación)"),
        ("deny", []) => agents("deny", Then::Run, "Rechaza su permiso (pide confirmación)"),
        ("interrupt", []) => agents("interrupt", Then::Run, "Lo interrumpe (pide confirmación)"),
        ("restart", []) => agents("restart", Then::Run, "Lo reinicia (pide confirmación)"),
        ("forget", []) => agents("forget", Then::Run, "Lo olvida (pide confirmación)"),
        ("hide", []) => agents("hide", Then::Run, "Lo quita del radar"),
        ("alias", []) => agents("alias", Then::Type, "Escribe su nombre (vacío lo quita)"),
        ("unhide", []) => data.hidden.iter()
            .map(|a| a.choice("unhide", Then::Run, if a.deleted { "Vuelve a mostrarlo; lo que se borró no se recupera" } else { "Vuelve a mostrarlo" })).collect(),
        ("watch", []) => {
            let mut list = vec![Choice::run("watch", "lista", "los agentes que vigilas")];
            if !data.watched.is_empty() {
                list.push(Choice::new("watch off", "off", "deja de vigilar uno", Then::Next));
            }
            list.extend(agents("watch", Then::Run, "Avisa cuando termine o pida permiso"));
            list
        }
        ("watch", ["off"]) => data.watched.iter().map(|(id, label)| Choice::run(format!("watch off {id}"), label.clone(), "").note("Deja de vigilarlo")).collect(),
        ("diff", []) => {
            // With edits on, the bare form shows AETHER's own pending changes.
            let mut list = if data.edits == Some(true) { vec![Choice::run("diff", "pendientes", "los cambios pendientes de AETHER")] } else { Vec::new() };
            list.extend(missions("diff"));
            list.extend(night_tracks("diff"));
            list
        }
        ("merge", []) => {
            let mut list = missions("merge");
            list.extend(night_tracks("merge"));
            list
        }
        ("resolve", []) => missions("resolve"),
        ("discard", []) => {
            let mut list = missions("discard");
            list.extend(night_tracks("discard"));
            list
        }
        ("deliver", []) => missions("deliver"),
        ("stop-integrator", []) => missions("stop-integrator"),
        ("integrator-prompt", []) => missions("integrator-prompt"),
        ("resume", []) => data.conversations.iter().map(|c| {
            let turns = if c.turns == 1 { "1 turno".to_owned() } else { format!("{} turnos", c.turns) };
            Choice { more: turns, ..Choice::run(format!("resume {}", c.id), c.title.clone(), ago(c.idle_ms)).current(c.current) }
        }).collect(),
        ("prompt", []) => {
            let mut list: Vec<Choice> = data.prompts.iter().map(|name| Choice::run(format!("prompt {name}"), name.clone(), "lo pone en la entrada")).collect();
            list.push(Choice::new("prompt guardar", "guardar", "guarda tu último mensaje (escribe su nombre)", Then::Type));
            list
        }
        ("folders", []) => {
            let mut list = vec![Choice::run("folders", "lista", "las carpetas aprobadas")];
            if !data.folders.is_empty() {
                list.push(Choice::new("folders forget", "forget", "revoca una carpeta", Then::Next));
            }
            list
        }
        ("folders", ["forget"]) => data.folders.iter().map(|f| Choice::folder(format!("folders forget {f}"), f, "La revoca")).collect(),
        ("worktrees", []) => {
            let mut list = vec![Choice::run("worktrees", "todos", "worktrees de las misiones")];
            list.extend(data.projects.iter().map(|p| Choice::folder(format!("worktrees {}", mention::quote(p)), p, "Worktrees de este repositorio")));
            list
        }
        ("project", []) => {
            let mut list = vec![Choice::run("project", "seleccionado", "la ficha del proyecto seleccionado en el radar")];
            list.extend(data.projects.iter().map(|p| Choice::folder(format!("project {}", mention::quote(p)), p, "Su ficha")));
            list
        }
        ("login", []) => vec![Choice::run("login openai", "OpenAI", "inicia sesión con tu cuenta (Codex)").brand("openai")],
        ("mission", []) => {
            let mut list: Vec<Choice> = data.projects.iter()
                .map(|p| Choice { then: Then::Type, ..Choice::folder(format!("mission {}", mention::quote(p)), p, "Escribe la tarea (pide confirmación)") }).collect();
            list.push(Choice::new("mission", "otra carpeta", "escribe su ruta y la tarea", Then::Type));
            list
        }
        ("compare", []) => {
            let mut list: Vec<Choice> = data.comparisons.iter()
                .map(|(id, task, models)| Choice { more: models.clone(), ..Choice::run(format!("compare {id}"), task.clone(), "").note("Muestra las dos respuestas") }).collect();
            list.push(Choice::new("compare", "nueva", "escribe <repo> <modelo A> <modelo B> <tarea>", Then::Type));
            list
        }
        ("tree", []) => {
            let mut list = vec![Choice::run("tree", "esta conversación", "sus ramas y de dónde sale")];
            list.extend(data.conversations.iter().filter(|c| !c.current).map(|c| Choice::run(format!("tree {}", c.id), c.title.clone(), ago(c.idle_ms)).note("Muestra sus ramas")));
            list
        }
        // The newest first: the numbers are the ones `/fork` takes.
        ("fork", []) => data.messages.iter().enumerate().rev().map(|(at, (who, text))| Choice {
            code: format!("n.º {}", at + 1),
            ..Choice::run(format!("fork {}", at + 1), super::clip(text, 60), if who == "user" { "tú" } else { "AETHER" }).note("Abre una rama nueva hasta este mensaje")
        }).collect(),
        ("synthesis", []) => {
            let mut list = vec![Choice::run("synthesis", "estado", "cuándo se usa y qué gasta")];
            list.extend(on_off("synthesis", data.synthesis, "resume la memoria con IA (gasta cuota)"));
            list
        }
        ("voz", []) => {
            let (mode, muted, talks) = data.voice.map_or((None, false, false), |(mode, muted, talks)| (Some(mode), muted, talks));
            let mut list = vec![Choice::run("voz", "estado", "el modo y lo que falta")];
            list.extend([("economico", "la voz de Windows"), ("avanzado", "Whisper y Piper, en este PC"), ("nube", "Gemini: tu audio sale de este PC"), ("off", "apaga la voz")]
                .into_iter().map(|(word, about)| Choice::run(format!("voz {word}"), word, about).current(mode.is_some() && mode == crate::voice::Mode::parse(word))));
            list.extend([
                Choice::run("voz silencio", "silencio", if muted { "en silencio: devuelve el sonido" } else { "calla las respuestas" }),
                Choice::new("voz conversar", "conversar", if talks { "encendido: te escucha tras cada respuesta" } else { "apagado: escucharte tras cada respuesta" }, Then::Next),
                Choice::new("voz activacion", "activacion", "empezar a escuchar al llamarlo", Then::Next),
                Choice::run("voz detener", "detener", "corta lo que está diciendo"),
                Choice::run("voz probar", "probar", "dice una frase de prueba"),
            ]);
            list
        }
        ("voz", [verb @ ("conversar" | "activacion")]) => {
            let on = data.voice.map(|(_, _, talks)| talks).filter(|_| *verb == "conversar");
            vec![Choice::run(format!("voz {verb} si"), "si", "lo enciende").current(on == Some(true)), Choice::run(format!("voz {verb} no"), "no", "lo apaga").current(on == Some(false))]
        }
        ("computer", []) => vec![
            Choice::run("computer", "estado", "si está usando el computador y con qué modelo"),
            Choice::new("computer", "pedir", "escribe lo que quieres que haga", Then::Type),
            Choice::run("computer on", "on", "le deja usarlo un rato (pide confirmación)"),
            Choice::run("computer off", "off", "lo cierra"),
            Choice::run("computer pausa", "pausa", "lo deja quieto"),
            Choice::run("computer sigue", "sigue", "continúa donde estaba"),
            Choice::run("computer para", "para", "detiene la tarea"),
            Choice::new("computer motor", "motor", "el modelo que mira la pantalla", Then::Next),
            Choice::new("computer connect", "connect", "le da el control a otro agente", Then::Next),
            Choice::new("computer window", "window", "una sola ventana, confirmando cada acción", Then::Type),
        ],
        ("computer", ["motor"]) => {
            let mut list = vec![Choice::run("computer motor auto", "auto", "el primero que esté listo").current(data.motor.as_deref().is_none_or(|m| m == "auto"))];
            list.extend(crate::aether::pilot::motors().map(|(alias, engine, model, about)| Choice {
                more: model.to_owned(), ..Choice::run(format!("computer motor {alias}"), alias, about).brand(engine)
                    .current(data.motor.as_deref().is_some_and(|m| m == alias || m.split_once('/') == Some((engine, model))))
            }));
            list
        }
        ("computer", ["connect"]) => ["claude", "codex", "opencode", "agy"].into_iter()
            .map(|p| Choice::run(format!("computer connect {p}"), launch::label(p), "").brand(p).note("Le da las herramientas del escritorio")).collect(),
        ("benchmarks", []) => [("modelos", "compara los modelos"), ("agentes", "compara los agentes"), ("proveedores", "compara los proveedores")].into_iter().chain(WINDOWS)
            .map(|(word, about)| Choice::run(format!("benchmarks {word}"), word, about)).collect(),
        ("benchmarks", [view @ ("modelos" | "agentes" | "proveedores")]) => WINDOWS.into_iter()
            .map(|(word, about)| Choice::run(format!("benchmarks {view} {word}"), word, about)).collect(),
        ("live", []) => LIVE.iter().map(|(word, about, then)| Choice::new(format!("live {word}").trim().to_owned(), *word, *about, *then)).collect(),
        ("autonomy", []) => vec![
            Choice::run("autonomy", "estado", "la autonomía y sus límites"),
            Choice::run("autonomy stop", "stop", "la apaga al instante"),
            Choice::new("autonomy preset", "preset", "aplica un preset", Then::Next),
            Choice::new("autonomy set", "set", "enciende o apaga un permiso", Then::Next),
        ],
        ("autonomy", ["preset"]) => [("strict", "solo lo seguro"), ("dev", "permisos de desarrollo")]
            .into_iter()
            .map(|(preset, about)| Choice::run(format!("autonomy preset {preset}"), preset, about))
            .collect(),
        ("autonomy", ["set"]) => crate::persistence::autonomy::FLAGS.iter().map(|flag| Choice::new(format!("autonomy set {flag}"), *flag, "", Then::Next)).collect(),
        ("autonomy", ["set", flag]) if crate::persistence::autonomy::FLAGS.contains(flag) => on_off(&format!("autonomy set {flag}"), None, flag),
        _ => return None,
    };
    Some(list)
}

/// How far back `/benchmarks` looks.
const WINDOWS: [(&str, &str); 4] = [("24h", "el último día"), ("7d", "la última semana"), ("30d", "el último mes"), ("todo", "todo lo medido")];

/// The scopes `/budget set|clear` takes.
const BUDGET_SCOPES: [(&str, &str); 4] = [("global", "todo el gasto"), ("project", "el proyecto seleccionado"), ("mission", "por misión"), ("mission-tokens", "tokens por misión")];

/// The subcommands of `/live` and whether they run alone or need words after them.
const LIVE: [(&str, &str, Then); 6] = [
    ("open", "abre la vista de pruebas", Then::Run),
    ("close", "la cierra", Then::Run),
    ("history", "el historial de pruebas", Then::Run),
    ("show", "muestra la prueba", Then::Run),
    ("note", "añade una nota (escríbela)", Then::Type),
    ("terminal", "observa una terminal (escribe su t-ID)", Then::Type),
];

/// `on` and `off` for `command`, the one in use marked when it is known.
fn on_off(command: &str, on: Option<bool>, what: &str) -> Vec<Choice> {
    vec![
        Choice::run(format!("{command} on"), "on", format!("enciende: {what}")).current(on == Some(true)),
        Choice::run(format!("{command} off"), "off", "apaga").current(on == Some(false)),
    ]
}

#[cfg(test)]
#[path = "choices/tests.rs"]
mod tests;
