//! The slash commands of the input bar (T21b; S10, S28): the one table every other part reads. The command preview
//! (the popup that appears when the line starts with `/`), the «Comando desconocido» note of the chat panel and the
//! `key` special case of the key machine all take their words from `COMMANDS`, so a command is added in one place.
//!
//! The table only describes. What a command does stays where it already lived: `keys::State::command` (`key`, and
//! `keys` alone, which opens the help window as `?` and F1 do), the loop (`provider`, `model` and `effort` alone open
//! their modals; every command `choices::SELECTORS` names opens its selector alone, whose rows are command lines run as
//! typed) and `chat::Panel::run_command_scoped` (the rest, `/theme` included); a test walks the table and fails
//! when a listed command is answered by none of them. The agent commands (S11: `/agents`, `/tail`, `/send`,
//! `/stop`, `/new`, `/open`, `/mission`, `/missions`, `/diff`, `/recommend`) and the work-control commands (S13:
//! `/merge`, `/discard`, `/deliver`, `/approve`, `/deny`, `/interrupt`, `/restart`, `/watch`, `/alerts`, `/worktrees`, `/project`,
//! `/memory`, `/profile`, and `/forget` of terminal-manager S8). `/prompt` (S14) is answered by the panel too
//! (`prompts` holds its files); the user's own commands, files of the data root's `commands` folder, follow every
//! built-in of this table in the preview («comando propio») and never take a built-in's name or place
//! (`Preview::for_line_full`).
//! are parsed and worded in `direct`, and run AETHER's own tools (`aether::direct`). Only `/merge` asks a
//! separate reviewer for findings before opening its confirmation card. `/alias` (S8) is
//! parsed there too (`direct::AliasCommand`) and answered by the loop, which keeps the names (`settings`). The
//! conversation commands (S12: `/reset`, `/resume`, `/rename`, …) are parsed and worded in `conversation` and act on
//! AETHER's conversations (`aether::conversation`). `docs/aether-tui-commands.md` lists them all.

use super::mention;
use super::theme;
use super::tree::CURSOR;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use ratatui::Frame;

pub(crate) mod conversation;
pub(crate) mod direct;
pub(crate) mod choices;
pub(crate) mod setup_console;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod completion_tests;

/// One command of the input bar.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Command {
    /// The word after the prefix.
    pub(crate) name: &'static str,
    /// How it is typed, prefix included.
    pub(crate) usage: &'static str,
    /// One line, in Spanish, of what it does.
    pub(crate) about: &'static str,
    /// Whether something is typed after the word (Tab then leaves a space for it).
    pub(crate) takes_args: bool,
}

/// The word of the one command that never travels as an `Action::Command` (`keys::State::command`).
pub(crate) const KEY: &str = "key";
/// The word that, alone, opens the help window in the key machine (`keys::State::command`), as `?` and F1 do.
pub(crate) const KEYS: &str = "keys";
/// The word that opens «Cambios» (`tui::changes`), as `c` on the radar does; the loop answers it.
pub(crate) const CHANGES: &str = "changes";

/// Full help and execution help; keep the popup descriptions short.
pub(crate) const PROVIDER_USAGE: &str = "/provider <motor>: auto | deepseek | agy | claude | openai | opencode | anthropic-api | openai-api | local | openrouter | groq | kimi | zai | gemini";
pub(crate) const API_HELP: &str = "anthropic-api y openai-api: facturación por clave API (no sesión CLI). Guarda tu clave con /key anthropic o /key openai y elige modelo con /model y /effort. El chat guarda el historial localmente al cambiar de proveedor. /prompt guardar no guarda mensajes de API directa. local: un servidor en tu propio PC (Ollama), sin clave ni cobro; solo si lo eliges, nunca entra en auto ni en el respaldo. Elige su modelo con /model <nombre>. openrouter: API compatible con OpenAI, facturación en tu cuenta de OpenRouter (AETHER no estima el gasto); guarda tu clave con /key openrouter y elige el modelo con /model <proveedor/modelo>; solo si lo eliges, nunca entra en auto. groq, kimi, zai y gemini funcionan igual: /key groq, /key kimi (o moonshot), /key zai o /key gemini, y /model <nombre>.";

/// `clear` stays the last row: the key machine's tests walk the table up to it.
pub(crate) const COMMANDS: [Command; 76] = [
    Command { name: "provider", usage: "/provider <motor>", about: "abre el selector de proveedor", takes_args: true },
    Command { name: KEY, usage: "/key deepseek|anthropic|openai|opencode-go", about: "guarda una API key con entrada oculta; sin motor, elige el proveedor en una lista", takes_args: true },
    Command { name: "login", usage: "/login openai", about: "inicia sesión con OpenAI (Codex)", takes_args: true },
    Command { name: "model", usage: "/model <nombre>", about: "elige la mente de AETHER: proveedor y modelo", takes_args: true },
    Command { name: "effort", usage: "/effort <nivel>", about: "elige el esfuerzo de pensamiento del modelo", takes_args: true },
    Command { name: "help", usage: "/help", about: "lista los comandos y dónde ver los atajos", takes_args: false },
    Command { name: "status", usage: "/status", about: "proveedor, modelo, terminales, misiones y preguntas pendientes", takes_args: false },
    Command { name: "agents", usage: "/agents", about: "lista los agentes del host de terminales", takes_args: false },
    Command { name: "tail", usage: "/tail <agente> [n]", about: "últimas líneas de un agente (20; máximo 60)", takes_args: true },
    Command { name: "send", usage: "/send <agente> <texto>", about: "escribe a un agente (pide confirmación)", takes_args: true },
    Command { name: "stop", usage: "/stop <agente>", about: "detiene un agente (pide confirmación)", takes_args: true },
    Command { name: "new", usage: "/new <programa> [carpeta] [tarea]", about: "inicia un agente, con su tarea o sin ella (pide confirmación)", takes_args: true },
    Command { name: "open", usage: "/open <agente>", about: "abre la terminal de un agente", takes_args: true },
    Command { name: "mission", usage: "/mission <repo> <tarea>", about: "despacha una misión en un worktree aislado (pide confirmación)", takes_args: true },
    Command { name: "missions", usage: "/missions", about: "lista las misiones de esta sesión", takes_args: false },
    Command { name: "diff", usage: "/diff <misión>", about: "muestra los cambios de una misión", takes_args: true },
    Command { name: "merge", usage: "/merge <misión>", about: "muestra una revisión independiente y pide confirmación para integrar, sin push", takes_args: true },
    Command { name: "resolve", usage: "/resolve <misión>", about: "resuelve conflictos en segundo plano (pide confirmación)", takes_args: true },
    Command { name: "discard", usage: "/discard <misión>", about: "borra el worktree y la rama de una misión (pide confirmación)", takes_args: true },
    Command { name: "recommend", usage: "/recommend <tarea>", about: "recomienda agente, modelo, esfuerzo y perfil para una tarea", takes_args: true },
    Command { name: "approve", usage: "/approve <agente>", about: "aprueba el permiso que pide un agente: pulsa Enter (pide confirmación)", takes_args: true },
    Command { name: "deny", usage: "/deny <agente>", about: "rechaza el permiso que pide un agente: pulsa Esc (pide confirmación)", takes_args: true },
    // After `deny` so `/de` keeps its existing completion.
    Command { name: "deliver", usage: "/deliver <misión>", about: "reintenta la tarea aprobada si no llegó a escribirse (pide confirmación)", takes_args: true },
    Command { name: "interrupt", usage: "/interrupt <agente>", about: "interrumpe lo que hace un agente: pulsa Esc (pide confirmación)", takes_args: true },
    Command { name: "restart", usage: "/restart <agente>", about: "reinicia un agente en su carpeta y reanuda su sesión (pide confirmación)", takes_args: true },
    Command { name: "forget", usage: "/forget <agente>", about: "olvida una terminal que ya terminó y su salida guardada (pide confirmación)", takes_args: true },
    // After `forget`, so `/f` and `/fo` still complete to `/forget`.
    Command { name: "folders", usage: "/folders [forget <carpeta>]", about: "carpetas aprobadas para arrancar agentes sin preguntar; forget revoca una", takes_args: true },
    // No old name starts with `ro`, so no earlier completion changes.
    Command { name: "roots", usage: "/roots [add|remove <ruta>]", about: "carpetas raíz de trabajo: lista, añade o quita (add y remove piden confirmación)", takes_args: true },
    // After `status`, `send` and `stop`: `/s`, `/se` and `/st` still complete to `/status`, `/send` and `/status`.
    Command { name: "setup", usage: "/setup", about: "diagnóstico del entorno y cómo configurar proveedor, claves y raíces", takes_args: false },
    Command { name: "watch", usage: "/watch [off] [agente]", about: "avisa cuando un agente termina, pide permiso o queda en reposo", takes_args: true },
    Command { name: "alerts", usage: "/alerts", about: "sesiones que te necesitan ahora: permisos y errores", takes_args: false },
    // After `alerts`, so `/al` still completes to `/alerts` as it did before `/alias` existed.
    Command { name: "alias", usage: "/alias <agente> [nombre]", about: "pone nombre a una terminal en este equipo; sin nombre, se lo quita", takes_args: true },
    Command { name: "worktrees", usage: "/worktrees [repo]", about: "worktrees de las misiones y del repositorio", takes_args: true },
    Command { name: "project", usage: "/project [carpeta]", about: "ficha del proyecto: stack, ramas, commits y cambios", takes_args: true },
    Command { name: "memory", usage: "/memory [consulta]", about: "estado de Engram y recuerdos del proyecto seleccionado", takes_args: true },
    Command { name: "profile", usage: "/profile [perfil]", about: "perfiles de Gentle Shell y el de /new gentle-shell en esta sesión", takes_args: true },
    Command { name: "reset", usage: "/reset", about: "empieza una conversación nueva; la anterior queda guardada (/resume)", takes_args: false },
    Command { name: "resume", usage: "/resume [n|id]", about: "lista las conversaciones guardadas o vuelve a una", takes_args: true },
    Command { name: "rename", usage: "/rename <título>", about: "cambia el título de la conversación actual", takes_args: true },
    Command { name: "undo", usage: "/undo", about: "borra tu último mensaje y la respuesta de AETHER de la conversación guardada", takes_args: false },
    Command { name: "compact", usage: "/compact", about: "inicia otra conversación con el resumen del modelo y los hechos fijados (Fijar: …)", takes_args: false },
    Command { name: "compare", usage: "/compare <misión> | <repo> <A> <B> <tarea>", about: "compara los modelos A y B en la misma tarea (pide confirmación al lanzar)", takes_args: true },
    Command { name: "export", usage: "/export [archivo]", about: "guarda la conversación en un archivo Markdown nuevo (carpeta exports)", takes_args: true },
    Command { name: "copy", usage: "/copy [n|código]", about: "copia la última respuesta de AETHER, la n-ésima o su último bloque de código", takes_args: true },
    Command { name: "retry", usage: "/retry", about: "vuelve a enviar tu último mensaje", takes_args: false },
    Command { name: "context", usage: "/context", about: "lo que ve el modelo: proveedor, conversación, turnos, sesión y pregunta", takes_args: false },
    Command { name: "plan", usage: "/plan [on|off]", about: "modo plan: AETHER solo lee y propone un plan (alterna; también Shift+Tab)", takes_args: true },
    // After `plan`: `/p`, `/pr` and `/pro` still complete to `/provider`, `/pl` to `/plan` (pinned in the tests).
    Command { name: "prompt", usage: "/prompt [nombre | guardar <nombre>]", about: "tus prompts y comandos propios; pone uno en la entrada o guarda tu último mensaje", takes_args: true },
    Command { name: "cost", usage: "/cost", about: "consumo: tokens, cache hit y gasto estimado por proveedor y modelo", takes_args: false },
    Command { name: "usage", usage: "/usage", about: "lo mismo que /cost", takes_args: false },
    // After `help` and `undo`/`usage`: `/h` still completes to `/help` and `/u` to `/undo` (tui-remodel S4).
    Command { name: "hide", usage: "/hide <agente>", about: "quita un agente del radar sin borrar nada (/unhide lo devuelve)", takes_args: true },
    Command { name: "unhide", usage: "/unhide <agente>", about: "vuelve a mostrar un agente oculto", takes_args: true },
    Command { name: "hidden", usage: "/hidden", about: "lista los agentes ocultos", takes_args: false },
    Command { name: "tools", usage: "/tools", about: "muestra las herramientas registradas en el turno actual (con /edits on)", takes_args: false },
    Command { name: "edits", usage: "/edits on|off", about: "activa o apaga las ediciones micro de AETHER (apagado por defecto)", takes_args: true },
    Command { name: "synthesis", usage: "/synthesis [on|off]", about: "síntesis con IA de la memoria: estado; on la activa (gasta cuota), off la apaga", takes_args: true },
    Command { name: "autonomy", usage: "/autonomy [preset|set|stop] [--project <ruta>]", about: "estado y control de la autonomía; stop la apaga al instante", takes_args: true },
    Command { name: "budget", usage: "/budget [set|clear] <ámbito> [valor]", about: "consumo hoy y semana; set/clear fijan topes (global, project, mission)", takes_args: true },
    Command { name: "computer", usage: "/computer [window|allow|status|off]", about: "Windows 11: authorize one window; Ctrl+Alt+Shift+Backspace stops", takes_args: true },
    Command { name: "mcp", usage: "/mcp [enable|disable|restart <nombre>]", about: "servidores MCP: estado y herramientas; enable, disable o restart un servidor", takes_args: true },
    Command { name: "pipelines", usage: "/pipelines", about: "pipelines de misiones: grafo y estado de cada paso (solo lectura)", takes_args: false },
    Command { name: "planet", usage: "/planet [corazón|nombre]", about: "enciende o apaga el corazón o el nombre del planeta (se guarda)", takes_args: true },
    Command { name: "prs", usage: "/prs", about: "PRs abiertos del proyecto con semáforo de CI: verde, rojo o pendiente (solo lectura)", takes_args: false },
    Command { name: "interfaz", usage: "/interfaz [riel|clásica]", about: "cambia entre la interfaz clásica y Riel · Órbita (se guarda)", takes_args: true },
    Command { name: "cuotas", usage: "/cuotas [agregar|quitar <nombre>]", about: "elige qué cuotas se muestran en pantalla (se guarda)", takes_args: true },
    Command { name: "integrador", usage: "/integrador", about: "muestra la fase y la salida enmascarada del integrador", takes_args: false },
    Command { name: "stop-integrator", usage: "/stop-integrator <misión|id>", about: "detiene el integrador (pide confirmación)", takes_args: true },
    Command { name: "integrator-prompt", usage: "/integrator-prompt <id>", about: "abre el aviso del integrador si necesita tu respuesta", takes_args: true },
    // After login so /l keeps its existing first completion.
    Command { name: "live", usage: "/live [open|close|note|history|show|terminal]", about: "ver pruebas, historial y notas", takes_args: true },
    Command { name: "theme", usage: "/theme [nombre]", about: "elige el tema en una lista con vista previa, o cambia al que nombres (se guarda)", takes_args: true },
    Command { name: KEYS, usage: "/keys", about: "abre la ayuda con todos los atajos de teclado (como ? o F1)", takes_args: false },
    Command { name: CHANGES, usage: "/changes", about: "los archivos que modificó cada agente, su diff y un editor de líneas (como c)", takes_args: false },
    Command { name: "voz", usage: "/voz [economico|avanzado|nube|off|silencio]", about: "voz en español: elige el modo o silencia, detén y prueba (F2 para hablar)", takes_args: true },
    Command { name: "tree", usage: "/tree [id]", about: "muestra las conversaciones relacionadas; vuelve con /resume <id>", takes_args: true },
    Command { name: "fork", usage: "/fork [número de mensaje]", about: "lista los mensajes numerados o abre una rama nueva hasta el mensaje elegido", takes_args: true },
    Command { name: "clone", usage: "/clone", about: "clona la conversación completa en una nueva", takes_args: false },
    Command { name: "clear", usage: "/clear", about: "limpia el chat y oculta el radar", takes_args: false },
];

/// The command named `word` (case-insensitive).
pub(crate) fn find(word: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name.eq_ignore_ascii_case(word))
}

/// The commands whose name starts with `prefix` (case-insensitive); all of them for an empty one.
pub(crate) fn matching(prefix: &str) -> Vec<&'static Command> {
    let prefix = prefix.to_lowercase();
    // Keep the old /cl shortcut for clear while /clo selects clone. The
    // unfiltered palette still ends in clear, as keyboard navigation expects.
    let mut matches: Vec<_> = COMMANDS.iter().filter(|c| c.name.starts_with(&prefix)).collect();
    if prefix == "cl" { matches.sort_by_key(|c| c.name != "clear"); }
    matches
}

/// The note for a command that does not exist: what does, built from the table.
pub(crate) fn unknown_note() -> String {
    let usages: Vec<&str> = COMMANDS.iter().map(|c| c.usage).collect();
    format!("Comando desconocido. Disponibles: {}.", usages.join(", "))
}

/// Runtime data refreshed outside rendering, using the existing project/profile helpers.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompletionContext {
    pub(crate) programs: Option<Vec<String>>,
    pub(crate) folders: Vec<String>,
    pub(crate) profiles: Vec<(String, bool)>,
}

/// A value replaces only the argument being completed, never submits the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    pub(crate) insert: String,
    pub(crate) about: String,
}

/// What the popup shows for the line typed after the command prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Preview {
    /// The first word is still being typed: the commands that match it, then the user's own commands that match it
    /// (terminal-manager S14, «comando propio»), and the chosen one (counted over both).
    List { items: Vec<&'static Command>, own: Vec<String>, cursor: usize },
    /// A complete command with no enumerable values (or no matching value): its usage and description.
    Usage(&'static Command),
    /// Contextual values; `start` is the replacement byte within the prefix-free line.
    Arguments { command: &'static Command, items: Vec<Value>, cursor: usize, start: usize },
    /// `/model ` or `/effort ` and what follows: its usage and, as the hint, the models the active provider accepts or the levels
    /// the active model accepts (one row).
    Models(&'static Command, Vec<&'static str>),
    /// An `@` word of a message (terminal-manager S14): the mentions that match it, and the chosen one. The same popup,
    /// keys and clicks as the command list (`keys::State::preview`, `complete`).
    Mentions { items: Vec<mention::Candidate>, cursor: usize },
}

impl Preview {
    /// `line` is the command line without its prefix; `choice` the suggestion the user moved to (clamped). Without the models of
    /// the active provider (the loop uses `for_line_with`).
    #[cfg(test)]
    pub(crate) fn for_line(line: &str, choice: usize) -> Option<Preview> {
        Self::for_line_with(line, choice, &[])
    }

    /// `for_line` that knows the models of the active provider (`models`, empty when unknown): after `model ` the hint row lists them.
    pub(crate) fn for_line_with(line: &str, choice: usize, models: &[&'static str]) -> Option<Preview> {
        Self::for_line_with_hints(line, choice, models, &[])
    }

    /// `for_line_with` that also knows the levels of the active model (`efforts`, empty when it has none): after `effort ` the hint row lists them.
    pub(crate) fn for_line_with_hints(line: &str, choice: usize, models: &[&'static str], efforts: &[&'static str]) -> Option<Preview> {
        Self::for_line_full(line, choice, models, efforts, &[])
    }

    /// `for_line_with_hints` that also knows the user's own commands (`own`, terminal-manager S14): while the first word
    /// is typed they follow every built-in that matches it, so no own command ever takes the place of a built-in. One
    /// named like a built-in is never listed.
    pub(crate) fn for_line_full(line: &str, choice: usize, models: &[&'static str], efforts: &[&'static str], own: &[String]) -> Option<Preview> {
        match line.find(char::is_whitespace) {
            None => {
                let items = matching(line);
                let prefix = line.to_lowercase();
                let own: Vec<String> = own.iter().filter(|name| name.starts_with(&prefix) && find(name).is_none()).cloned().collect();
                let cursor = choice.min((items.len() + own.len()).checked_sub(1)?);
                Some(Preview::List { items, own, cursor })
            }
            Some(end) => {
                let command = find(&line[..end])?;
                let hint = match command.name {
                    "model" => models,
                    "effort" => efforts,
                    _ => &[],
                };
                Some(if hint.is_empty() { Preview::Usage(command) } else { Preview::Models(command, hint.to_vec()) })
            }
        }
    }

    /// Context-aware extension of the same preview, with no disk access in the render path.
    pub(crate) fn contextual(line: &str, choice: usize, context: &CompletionContext) -> Option<Self> {
        let end = line.find(char::is_whitespace)?;
        let command = find(&line[..end])?;
        let arg = &line[end..];
        let start = line.len() - arg.trim_start().len();
        let typed = &line[start..];
        let mut values: Vec<Value> = Vec::new();
        let mut add = |insert: String, about: String| values.push(Value { insert, about });
        match command.name {
            "theme" => for name in theme::theme_names() {
                add(name.to_owned(), if name == theme::active_theme() { "tema activo" } else { "tema" }.to_owned());
            },
            "planet" => {
                let ornaments = super::universe::ornaments();
                for (word, on) in [("corazón", ornaments.heart), ("nombre", ornaments.name)] {
                    add(word.to_owned(), if on { "encendido: lo apaga" } else { "apagado: lo enciende" }.to_owned());
                }
            }
            "interfaz" => {
                let current = super::interface::current();
                for (word, which) in [("riel", super::interface::Interface::Rail), ("clásica", super::interface::Interface::Classic)] {
                    add(word.to_owned(), if which == current { "en uso" } else { "cambia a esta" }.to_owned());
                }
            }
            "cuotas" => {
                // The verb first; after it, every quota with what the verb would do to it.
                match typed.split_once(char::is_whitespace) {
                    None => {
                        add("quitar".to_owned(), "oculta una cuota".to_owned());
                        add("agregar".to_owned(), "vuelve a mostrar una cuota".to_owned());
                    }
                    Some((verb, _)) => {
                        if let Some(show) = super::quota::shown::shows(verb) {
                            for (name, _) in super::quota::shown::choices().into_iter().filter(|(_, on)| *on != show) {
                                add(format!("{verb} {name}"), if show { "oculta: la muestra" } else { "en pantalla: la oculta" }.to_owned());
                            }
                        }
                    }
                }
            }
            "profile" => for (name, active) in &context.profiles {
                add(name.clone(), if *active { "perfil activo" } else { "perfil guardado" }.to_owned());
            },
            "new" => {
                // The direct parser already accepts @folder and quoted paths; do not invent a new syntax.
                if typed.split_whitespace().count() <= 1 && !typed.ends_with(char::is_whitespace) {
                    let defaults = ["claude", "codex", "gentle-shell", "opencode", "agy"].map(str::to_owned);
                    for name in context.programs.as_deref().unwrap_or(&defaults) {
                        add(name.clone(), "programa · [@carpeta] [tarea]".to_owned());
                    }
                }
                let folder_start = typed.find(char::is_whitespace).map_or(start, |first_end| {
                    start + first_end + typed[first_end..].len() - typed[first_end..].trim_start().len()
                });
                let folder_typed = &line[folder_start..];
                if folder_start > start {
                    for folder in &context.folders {
                        let value = format!("@{}", mention::quote(folder));
                        if value.to_lowercase().starts_with(&folder_typed.to_lowercase()) {
                            add(value, "proyecto · después escribe la tarea".to_owned());
                        }
                    }
                }
                if folder_start > start {
                    let items = values;
                    return (!items.is_empty()).then(|| Self::Arguments { command, cursor: choice.min(items.len() - 1), items, start: folder_start });
                }
            }
            // Every other command with a selector suggests, after its word, what its selector lists at the level typed so
            // far (`choices`): the same words, so the popup and the selector never disagree. What only the running
            // program knows (agents, missions, roots…) is listed by the selector alone.
            _ => {
                let data = choices::Data { programs: context.programs.clone(), profiles: context.profiles.clone(), ..Default::default() };
                let done = if typed.ends_with(char::is_whitespace) { typed } else { typed.rsplit_once(char::is_whitespace).map_or("", |(done, _)| done) };
                let level = format!("{} {}", command.name, done.trim());
                let items = choices::choices(level.trim(), &data)?;
                // A value typed whole is the command as it runs: its usage, as before, not a list of one.
                if !typed.trim().is_empty() && items.iter().any(|c| c.line.get(command.name.len()..).is_some_and(|rest| rest.trim().eq_ignore_ascii_case(typed.trim()))) {
                    return None;
                }
                for choice in items {
                    let rest = choice.line.get(command.name.len()..).unwrap_or_default().trim();
                    if rest.is_empty() {
                        continue;
                    }
                    let about = if choice.then == choices::Then::Type { format!("{} (escribe el resto)", choice.about) } else { choice.about.clone() };
                    add(rest.to_owned(), about);
                }
            }
        }
        let typed = typed.to_lowercase();
        values.retain(|v| v.insert.to_lowercase().starts_with(&typed));
        if values.is_empty() { return None; }
        Some(Self::Arguments { command, cursor: choice.min(values.len() - 1), items: values, start })
    }

    pub(crate) fn rows(&self) -> usize {
        match self {
            Preview::List { items, own, .. } => items.len() + own.len(),
            Preview::Mentions { items, .. } => items.len(),
            Preview::Arguments { items, .. } => items.len(),
            Preview::Usage(_) | Preview::Models(..) => 1,
        }
    }

    fn cursor(&self) -> Option<usize> {
        match self {
            Preview::List { cursor, .. } | Preview::Mentions { cursor, .. } | Preview::Arguments { cursor, .. } => Some(*cursor),
            Preview::Usage(_) | Preview::Models(..) => None,
        }
    }

    /// A list to choose from (commands, argument values or mentions), not a usage row.
    pub(crate) fn is_list(&self) -> bool {
        self.cursor().is_some()
    }

    /// The chosen suggestion of a list.
    pub(crate) fn chosen(&self) -> Option<usize> {
        self.cursor()
    }
}

const TITLE: &str = "Comandos";
/// What the command preview says of a command the user keeps in a file (S14).
pub(crate) const OWN_ABOUT: &str = "comando propio";
/// The title of the `@` popup (S14).
const MENTIONS_TITLE: &str = "Menciones";
const KEYS_HINT: &str = " ↑↓ elige · Tab/Enter completa · Esc oculta ";

/// The rows inside the popup's border.
fn inner(area: Rect) -> Rect {
    Block::bordered().inner(area)
}

/// First suggestion drawn when only `visible` rows fit: the window follows the cursor.
fn window_start(cursor: usize, visible: usize) -> usize {
    (cursor + 1).saturating_sub(visible)
}

/// The suggestion drawn under `at` (a click), if any. A usage hint is not a suggestion.
pub(crate) fn suggestion_at(area: Rect, preview: &Preview, at: ratatui::layout::Position) -> Option<usize> {
    let inner = inner(area);
    let cursor = preview.cursor()?;
    if !inner.contains(at) {
        return None;
    }
    let index = window_start(cursor, usize::from(inner.height)) + usize::from(at.y - inner.y);
    (index < preview.rows()).then_some(index)
}

/// `text` cut to `width` characters, ending in «…» when something was dropped.
pub(super) fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    text.chars().take(width.saturating_sub(1)).chain(std::iter::once('…').filter(|_| width > 0)).collect()
}

/// One row: gutter (`❯ ` on the chosen one), the label in lavender, the rest muted. Clipped to `width`, and a chosen row
/// sits on the selection tint across the whole row (like the lists of the radar and the provider modal).
fn row_line(label: &str, rest: &str, selected: bool, width: usize) -> Line<'static> {
    let gutter = if selected { CURSOR } else { "  " };
    let text: Vec<char> = clip(&format!("{gutter}{label}{rest}"), width).chars().collect();
    let (gut, tail) = text.split_at(2.min(text.len()));
    let (name, tail) = tail.split_at(label.chars().count().min(tail.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let line = Line::from(vec![
        Span::styled(gut.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(name.iter().collect::<String>(), Style::new().fg(theme::LAVENDER).add_modifier(weight)),
        Span::styled(tail.iter().collect::<String>(), Style::new().fg(if selected { theme::NEUTRAL } else { theme::MUTED })),
        Span::raw(" ".repeat(width.saturating_sub(text.len()))),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// Draws the popup in `area` (`layout::preview_area`): a small floating list above the input bar.
pub(super) fn render(frame: &mut Frame, area: Rect, preview: &Preview) {
    let inside = inner(area);
    let width = usize::from(inside.width);
    let lines: Vec<Line> = match preview {
        Preview::List { items, own, cursor } => {
            // The built-ins, then the user's own commands (terminal-manager S14), in one column.
            let rows: Vec<(&str, &str)> = items.iter().map(|c| (c.name, c.about)).chain(own.iter().map(|name| (name.as_str(), OWN_ABOUT))).collect();
            // Long names still render whole, but must not force every other row to truncate its description.
            let pad = rows.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0).min(9);
            let start = window_start(*cursor, usize::from(inside.height));
            rows.iter()
                .enumerate()
                .skip(start)
                .take(usize::from(inside.height))
                .map(|(i, (name, about))| row_line(&format!("/{:<w$}", super::radar::clean(name, usize::MAX), w = pad), &format!("  {about}"), i == *cursor, width))
                .collect()
        }
        Preview::Arguments { items, cursor, .. } => items.iter().enumerate()
            .skip(window_start(*cursor, usize::from(inside.height)))
            .take(usize::from(inside.height))
            .map(|(i, value)| row_line(&super::radar::clean(&value.insert, usize::MAX), &format!("  {}", value.about), i == *cursor, width))
            .collect(),
        Preview::Usage(c) => vec![row_line(c.usage, &format!("  {}", c.about), false, width)],
        Preview::Models(c, names) => vec![row_line(c.usage, &format!("  {}", names.join(" · ")), false, width)],
        Preview::Mentions { items, cursor } => {
            let start = window_start(*cursor, usize::from(inside.height));
            items
                .iter()
                .enumerate()
                .skip(start)
                .take(usize::from(inside.height))
                .map(|(i, m)| row_line(&format!("@{}", m.insert), &format!("  {}", m.about), i == *cursor, width))
                .collect()
        }
    };
    let usage = match preview {
        Preview::List { items, cursor, .. } => items.get(*cursor).map(|c| c.usage),
        Preview::Arguments { command, .. } => Some(command.usage),
        _ => None,
    };
    let title = if matches!(preview, Preview::Mentions { .. }) { MENTIONS_TITLE.to_owned() }
        else { usage.map_or_else(|| TITLE.to_owned(), |usage| format!("{TITLE} · {usage}")) };
    let mut block = theme::panel(&title, theme::Halo::Lavender);
    if preview.is_list() {
        block = block.title_bottom(Span::styled(KEYS_HINT, Style::new().fg(theme::MUTED)));
    }
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}
