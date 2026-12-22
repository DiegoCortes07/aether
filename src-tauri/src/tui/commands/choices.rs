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
//! message, `/memory`'s query) keep the plain input, and so does `/login`, whose one value its usage already names. What the lists need from the running program (the agents of the
//! radar, the missions, the roots, the MCP servers…) is handed in as `Data`, read by the loop when the selector opens:
//! nothing here reads a disk or a store.

use super::super::theme;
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
        Self { line: line.into(), label: label.into(), about: about.into(), more: String::new(), note: String::new(), current: false, brand: String::new(), path: false, state: false, then }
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
        let words = [&self.label, &self.about, &self.more].into_iter().filter(|text| !text.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let current = if self.current { " (actual)" } else { "" };
        let gap = if self.then.mark().is_empty() { "" } else { " " };
        format!("{words}{current}{gap}{}", self.then.mark())
    }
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
    /// Whether AETHER's micro edits and plan mode are on (`None` without a chat).
    pub(crate) edits: Option<bool>,
    pub(crate) plan: Option<bool>,
    /// Who can read images for a model that does not see them (`/vision`).
    pub(crate) vision: Vec<crate::assistant::image_reader::Offer>,
    /// The agents of the radar: the word the agent commands take and what the row says of it.
    pub(crate) agents: Vec<(String, String)>,
    /// The agents hidden from the radar (`/unhide`).
    pub(crate) hidden: Vec<String>,
    /// The missions: the word the mission commands take and what the row says of it.
    pub(crate) missions: Vec<(String, String)>,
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
    "discard", "deliver", "stop-integrator", "integrator-prompt", "vision",
];

/// Commands whose bare form already does something (`/plan` switches plan mode, `/live` opens or closes its view,
/// `/copy` copies the last reply): alone they keep doing it, and only the preview lists their values.
pub(crate) const PREVIEW_ONLY: &[&str] = &["plan", "live", "copy"];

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
/// (no agents, no missions): the loop then answers as the bare command always did.
pub(crate) fn choices(line: &str, data: &Data) -> Option<Vec<Choice>> {
    let mut words = line.split_whitespace();
    let command = words.next()?.to_lowercase();
    let rest: Vec<&str> = words.collect();
    if !has_selector(&command) && !PREVIEW_ONLY.contains(&command.as_str()) {
        return None;
    }
    let agents = |verb: &str, then: Then, note: &str| -> Vec<Choice> {
        data.agents.iter().map(|(word, said)| Choice::new(format!("{verb} {word}"), word.clone(), said.clone(), then).note(note)).collect()
    };
    let missions = |verb: &str| -> Vec<Choice> {
        data.missions.iter().map(|(word, said)| Choice::run(format!("{verb} {word}"), word.clone(), said.clone())).collect()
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
            [("riel", super::super::interface::Interface::Rail, "Riel · Órbita"), ("clásica", super::super::interface::Interface::Classic, "la interfaz clásica")]
                .into_iter()
                .map(|(word, which, about)| Choice::run(format!("interfaz {word}"), word, about).current(which == current))
                .collect()
        }
        ("planet", []) => {
            let ornaments = super::super::universe::ornaments();
            [("corazón", ornaments.heart), ("nombre", ornaments.name)]
                .into_iter()
                .map(|(word, on)| Choice::run(format!("planet {word}"), word, if on { "encendido: lo apaga" } else { "apagado: lo enciende" }))
                .collect()
        }
        ("edits", []) => on_off("edits", data.edits, "ediciones micro de AETHER"),
        ("vision", []) => data.vision.iter().map(|offer| Choice::run(format!("vision {}", offer.word), offer.label.clone(), offer.about.clone()).current(offer.current).brand(offer.brand)).collect(),
        ("plan", []) => on_off("plan", data.plan, "modo plan: AETHER solo lee y propone"),
        ("cuotas", []) => vec![
            Choice::new("cuotas quitar", "quitar", "oculta una cuota de la pantalla", Then::Next),
            Choice::new("cuotas agregar", "agregar", "vuelve a mostrar una cuota", Then::Next),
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
        ("open", []) => agents("open", Then::Run, "Abre su terminal"),
        ("approve", []) => agents("approve", Then::Run, "Aprueba su permiso (pide confirmación)"),
        ("deny", []) => agents("deny", Then::Run, "Rechaza su permiso (pide confirmación)"),
        ("interrupt", []) => agents("interrupt", Then::Run, "Lo interrumpe (pide confirmación)"),
        ("restart", []) => agents("restart", Then::Run, "Lo reinicia (pide confirmación)"),
        ("forget", []) => agents("forget", Then::Run, "Lo olvida (pide confirmación)"),
        ("hide", []) => agents("hide", Then::Run, "Lo quita del radar"),
        ("alias", []) => agents("alias", Then::Type, "Escribe su nombre (vacío lo quita)"),
        ("unhide", []) => data.hidden.iter().map(|name| Choice::run(format!("unhide {name}"), name.clone(), "").note("Vuelve a mostrarlo")).collect(),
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
            list
        }
        ("merge", []) => missions("merge"),
        ("resolve", []) => missions("resolve"),
        ("discard", []) => missions("discard"),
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
            list.extend(data.projects.iter().map(|p| Choice::folder(format!("worktrees {p}"), p, "Worktrees de este repositorio")));
            list
        }
        ("project", []) => {
            let mut list = vec![Choice::run("project", "seleccionado", "la ficha del proyecto seleccionado en el radar")];
            list.extend(data.projects.iter().map(|p| Choice::folder(format!("project {p}"), p, "Su ficha")));
            list
        }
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
