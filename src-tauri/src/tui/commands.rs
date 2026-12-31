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
use super::select::{self, Columns, Item};
use super::theme;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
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
/// The word that attaches images to the message being written (`tui::attachments`), as «+ Adjuntar» does; the loop answers it.
pub(crate) const ATTACH: &str = "adjuntar";

/// Full help and execution help; keep the popup descriptions short.
pub(crate) const PROVIDER_USAGE: &str = "/provider <motor>: auto | deepseek | agy | claude | openai | opencode | anthropic-api | openai-api | local | openrouter | groq | kimi | zai | gemini";
pub(crate) const API_HELP: &str = "anthropic-api y openai-api: facturación por clave API (no sesión CLI). Guarda tu clave con /key anthropic o /key openai y elige modelo con /model y /effort. El chat guarda el historial localmente al cambiar de proveedor. /prompt guardar no guarda mensajes de API directa. local: un servidor en tu propio PC (Ollama), sin clave ni cobro; solo si lo eliges, nunca entra en auto ni en el respaldo. Elige su modelo con /model <nombre>. openrouter: API compatible con OpenAI, facturación en tu cuenta de OpenRouter (AETHER no estima el gasto); guarda tu clave con /key openrouter y elige el modelo con /model <proveedor/modelo>; solo si lo eliges, nunca entra en auto. groq, kimi, zai y gemini funcionan igual: /key groq, /key kimi (o moonshot), /key zai o /key gemini, y /model <nombre>.";

/// `clear` stays the last row: the key machine's tests walk the table up to it.
pub(crate) const COMMANDS: [Command; 90] = [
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
    Command { name: "missions", usage: "/missions", about: "lista misiones, envíos y verificaciones", takes_args: false },
    Command { name: "diff", usage: "/diff <misión>", about: "cambios, verificación o historial; admite encargo:F1@SHA", takes_args: true },
    Command { name: "merge", usage: "/merge <misión>", about: "muestra la revisión y pide confirmación para integrar sin push; admite encargo:F1,F3", takes_args: true },
    Command { name: "resolve", usage: "/resolve <misión>", about: "resuelve conflictos en segundo plano (pide confirmación)", takes_args: true },
    Command { name: "discard", usage: "/discard <misión>[,<misión>…]", about: "borra worktrees y ramas (pide confirmación conjunta); admite encargo:F1,F2", takes_args: true },
    Command { name: "recommend", usage: "/recommend <tarea>", about: "recomienda agente, modelo, esfuerzo y perfil para una tarea", takes_args: true },
    Command { name: "approve", usage: "/approve <agente>", about: "aprueba el permiso que pide un agente: pulsa Enter (pide confirmación)", takes_args: true },
    Command { name: "deny", usage: "/deny <agente>", about: "rechaza el permiso que pide un agente: pulsa Esc (pide confirmación)", takes_args: true },
    // After `deny` so `/de` keeps its existing completion.
    Command { name: "deliver", usage: "/deliver <misión>", about: "reintenta la tarea aprobada no escrita en su terminal activa (pide confirmación)", takes_args: true },
    Command { name: "interrupt", usage: "/interrupt <agente>", about: "interrumpe lo que hace un agente: pulsa Esc (pide confirmación)", takes_args: true },
    Command { name: "restart", usage: "/restart <agente>", about: "reinicia un agente en su carpeta y reanuda su sesión (pide confirmación)", takes_args: true },
    Command { name: "forget", usage: "/forget <agente>", about: "olvida una terminal que ya terminó y su salida guardada (pide confirmación)", takes_args: true },
    // After `forget`, so `/f` and `/fo` still complete to `/forget`.
    Command { name: "folders", usage: "/folders [forget <carpeta>]", about: "carpetas aprobadas para arrancar agentes sin preguntar; forget revoca una", takes_args: true },
    // No old name starts with `ro`, so no earlier completion changes.
    Command { name: "roots", usage: "/roots [add|remove <ruta>]", about: "carpetas raíz de trabajo: lista, añade o quita (add y remove piden confirmación)", takes_args: true },
    // After `status`, `send` and `stop`: `/s`, `/se` and `/st` still complete to `/status`, `/send` and `/status`.
    Command { name: "setup", usage: "/setup", about: "diagnóstico del entorno y cómo configurar proveedor, claves y raíces", takes_args: false },
    Command { name: "watch", usage: "/watch [off] [agente]", about: "avisa al terminar, pedir permiso o reposo; en chat: «avísame cuando termine #etiqueta»", takes_args: true },
    Command { name: "web", usage: "/web [modo|proveedor|clave-archivo|sin-clave|probar]", about: "búsqueda web: modo auto, preguntar, siempre o local; proveedor auto, exa o tavily", takes_args: true },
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
    Command { name: "prompt", usage: "/prompt [nombre | guardar <nombre>]", about: "tus prompts y comandos propios; pone uno en la entrada o guarda tu último mensaje", takes_args: true },
    Command { name: "cost", usage: "/cost", about: "consumo: tokens, cache hit y gasto estimado por proveedor y modelo", takes_args: false },
    Command { name: "usage", usage: "/usage", about: "lo mismo que /cost", takes_args: false },
    // After `help` and `undo`/`usage`: `/h` still completes to `/help` and `/u` to `/undo` (tui-remodel S4).
    Command { name: "hide", usage: "/hide <agente>", about: "quita un agente del radar sin borrar nada (/unhide lo devuelve)", takes_args: true },
    Command { name: "unhide", usage: "/unhide <agente>", about: "vuelve a mostrar un agente oculto", takes_args: true },
    Command { name: "hidden", usage: "/hidden", about: "lista los agentes ocultos", takes_args: false },
    Command { name: "tools", usage: "/tools [disponibles]", about: "uso del turno con ediciones activas; /tools disponibles muestra el catálogo", takes_args: true },
    Command { name: "edits", usage: "/edits on|off", about: "crear, editar y ejecutar; ediciones activadas por defecto en chat local sin ajustes", takes_args: true },
    Command { name: "synthesis", usage: "/synthesis [on|off]", about: "síntesis con IA de la memoria: estado; on la activa (gasta cuota), off la apaga", takes_args: true },
    Command { name: "autonomy", usage: "/autonomy [preset|set|stop] [--project <ruta>]", about: "estado y control de la autonomía; stop la apaga al instante", takes_args: true },
    Command { name: "budget", usage: "/budget [set|clear] <ámbito> [valor]", about: "consumo hoy y semana; set/clear fijan topes (global, project, mission)", takes_args: true },
    // After `budget`, so `/b` still completes to `/budget`.
    Command { name: "benchmarks", usage: "/benchmarks [agentes|…] [7d] [filtro]", about: "compara rapidez, coste, tokens y detalle de las respuestas (24h, 7d, 30d o todo)", takes_args: true },
    Command { name: "computer", usage: "/computer [<tarea>|on|off|pausa|motor|…]", about: "usa tu computador por ti: pídele algo; Esc dos veces lo detiene y /computer off lo cierra", takes_args: true },
    Command { name: "compilar", usage: "/compilar [full|release|destinos|buscar|ver|comprobar|confirmar|actualizar|recoger|archivos|espacio|entrega|…]", about: "pruebas y binarios fuera del PC; pide confirmación para enviar o descargar", takes_args: true },
    Command { name: "equipos", usage: "/equipos [instalador|conectar|proyecto|preparar|instantanea|enviar|ver|permiso|perdida|baja|ayuda …]", about: "máquinas y permisos; instalador prepara tu VM; pide confirmación para autorizar", takes_args: true },
    Command { name: "gasto", usage: "/gasto [status|manual|recovery|google-plan|help …]", about: "topes y créditos; pide confirmación para cambios locales; sin gasto real", takes_args: true },
    Command { name: "ausencia", usage: "/ausencia [@carpeta] [informe | avisos [visto <número>]]", about: "actividad local y avisos; pide confirmación para marcarlos; sin contactar equipos", takes_args: true },
    Command { name: "llevar", usage: "/llevar <equipo> <agente> [commit] -- <resumen> | ver|comprobar|confirmar|continuar|resultado|recoger|parche|…", about: "sesión remota y cambios en cuarentena; pide confirmación para actuar", takes_args: true },
    Command { name: "nube", usage: "/nube [carpeta]", about: "tus máquinas virtuales: si están encendidas, CPU, memoria, disco y sus trabajos", takes_args: true },
    Command { name: "mcp", usage: "/mcp [enable|disable|restart <nombre>]", about: "servidores MCP: estado y herramientas; enable, disable o restart un servidor", takes_args: true },
    Command { name: "pipelines", usage: "/pipelines", about: "pipelines de misiones: grafo y estado de cada paso (solo lectura)", takes_args: false },
    Command { name: "planet", usage: "/planet [corazón|nombre]", about: "enciende o apaga el corazón o el nombre del planeta (se guarda)", takes_args: true },
    Command { name: "prs", usage: "/prs", about: "PRs abiertos del proyecto con semáforo de CI: verde, rojo o pendiente (solo lectura)", takes_args: false },
    Command { name: "integrations", usage: "/integrations [show <ruta>|refresh <ruta>|cancel <ruta>]", about: "panel local de integraciones; refresh y cancel piden confirmación", takes_args: true },
    Command { name: "interfaz", usage: "/interfaz [riel|órbita|horizonte|colonia|clásica]", about: "cambia el diseño de la pantalla (se guarda)", takes_args: true },
    Command { name: "cuotas", usage: "/cuotas [equipos|ver|agregar|quitar <nombre>]", about: "cambia entre las cuotas y tus equipos (F8), y elige qué cuotas se muestran", takes_args: true },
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
    // Last of their letters: `/a` and `/v` keep the completions they had.
    Command { name: ATTACH, usage: "/adjuntar [ruta]", about: "adjunta imágenes al mensaje: elige los archivos, o di la ruta de uno", takes_args: true },
    Command { name: "vision", usage: "/vision [auto|texto|off|ui on|ui off|<motor> [modelo]]", about: "quién lee imágenes e inspección visual opt-in de la UI (se guarda)", takes_args: true },
    Command { name: "processes", usage: "/processes [id]", about: "procesos y salida; /procesos o «mata el servidor»", takes_args: true },
    Command { name: "kill", usage: "/kill <id>", about: "detiene el proceso y sus hijos (/processes para ver sus ids)", takes_args: true },
    Command { name: "triage", usage: "/triage [off|auto|<motor> [modelo]]", about: "triaje auxiliar de seguimiento (solo APIs directas o local; off por defecto)", takes_args: true },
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

/// The note for a command that does not exist: the one `word` looks like, when there is one, and where they all are.
/// What was typed is not repeated.
pub(crate) fn unknown_note(word: &str) -> String {
    match closest(word) {
        Some(c) => format!("Comando desconocido. ¿Querías /{}? Escribe / para verlos todos.", c.name),
        None => "Comando desconocido. Escribe / para ver los que hay.".to_owned(),
    }
}

/// The command `word` was most likely meant to be: the only one it begins, else the nearest at one or two letters.
fn closest(word: &str) -> Option<&'static Command> {
    let word = word.trim().trim_start_matches('/').to_lowercase();
    let letters = word.chars().count();
    if letters < 3 { return None; }
    // The Spanish word for a command that has an English name.
    const SAID: [(&str, &str); 18] = [("estado", "status"), ("ayuda", "help"), ("modelo", "model"), ("agentes", "agents"), ("misiones", "missions"),
        ("coste", "cost"), ("costo", "cost"), ("deshacer", "undo"), ("nuevo", "new"), ("memoria", "memory"), ("alertas", "alerts"),
        ("proyecto", "project"), ("carpetas", "folders"), ("maquina", "nube"), ("maquinas", "nube"), ("máquina", "nube"),
        ("máquinas", "nube"), ("vms", "nube")];
    if let Some((_, name)) = SAID.iter().find(|(said, _)| *said == word) { return COMMANDS.iter().find(|c| c.name == *name); }
    if let [only] = COMMANDS.iter().filter(|c| c.name.starts_with(&word)).collect::<Vec<_>>()[..] { return Some(only); }
    let near = COMMANDS.iter().map(|c| (apart(&word, c.name), c)).min_by_key(|(apart, _)| *apart)?;
    (near.0 <= if letters > 4 { 2 } else { 1 }).then_some(near.1)
}

/// How many letters are added, dropped, changed or swapped with the next one between `a` and `b`.
fn apart(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut least = (rows[i - 1][j] + 1).min(row[j - 1] + 1).min(rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { least = least.min(rows[i - 2][j - 2] + 1); }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// Runtime data refreshed outside rendering, using the existing project/profile helpers.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompletionContext {
    pub(crate) programs: Option<Vec<String>>,
    pub(crate) folders: Vec<String>,
    pub(crate) profiles: Vec<(String, bool)>,
    /// What the selector of the command being typed lists from the running program (agents, missions, folders…).
    pub(crate) data: choices::Data,
}

/// A value replaces only the argument being completed, never submits the line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Value {
    pub(crate) insert: String,
    pub(crate) about: String,
    /// What the row is called when it is not what it inserts: an agent by its name, a conversation by its title.
    pub(crate) label: String,
    /// Only the running program knows it: Enter runs what was typed until the user moves to a row.
    pub(crate) live: bool,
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
        let mut add = |insert: String, about: String| values.push(Value { insert, about, ..Value::default() });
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
                for which in super::interface::Interface::ALL {
                    add(which.name().to_owned(), if which == current { "en uso" } else { "cambia a esta" }.to_owned());
                }
            }
            "cuotas" => {
                // The verb first; after it, every quota with what the verb would do to it.
                match typed.split_once(char::is_whitespace) {
                    None => {
                        add("quitar".to_owned(), "oculta una cuota".to_owned());
                        add("agregar".to_owned(), "vuelve a mostrar una cuota".to_owned());
                        add("equipos".to_owned(), "muestra tus equipos en su lugar".to_owned());
                        add("ver".to_owned(), "vuelve a las cuotas".to_owned());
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
            // far (`choices`): the same rows, so the popup and the selector never disagree. What only the running
            // program knows (agents, missions, roots…) comes in `context.data`, and is found by its name too.
            _ => {
                let own = choices::Data { programs: context.programs.clone(), profiles: context.profiles.clone(), ..Default::default() };
                let data = choices::Data { programs: own.programs.clone(), profiles: own.profiles.clone(), ..context.data.clone() };
                let done = if typed.ends_with(char::is_whitespace) { typed } else { typed.rsplit_once(char::is_whitespace).map_or("", |(done, _)| done) };
                let level = format!("{} {}", command.name, done.trim());
                let items = choices::choices(level.trim(), &data)?;
                // A value typed whole is the command as it runs: its usage, as before, not a list of one.
                if !typed.trim().is_empty() && items.iter().any(|c| c.line.get(command.name.len()..).is_some_and(|rest| rest.trim().eq_ignore_ascii_case(typed.trim()))) {
                    return None;
                }
                let always: Vec<String> = choices::choices(level.trim(), &own).unwrap_or_default().into_iter().map(|c| c.line).collect();
                let last = super::radar::fold(typed[done.len()..].trim());
                for choice in items {
                    // A row of another command («más ocultos» of `/open`) is the selector's alone.
                    let Some(rest) = choice.line.strip_prefix(command.name).map(str::trim).filter(|rest| !rest.is_empty()) else { continue };
                    let live = !always.contains(&choice.line);
                    let label = if rest.contains(&choice.label) || !live { String::new() } else { choice.label.clone() };
                    let facts = [&choice.about, &choice.more, &choice.code].into_iter().filter(|fact| !fact.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                    let named = live && (last.is_empty() || super::radar::fold(&format!("{} {facts}", choice.label)).split_whitespace().any(|word| word.starts_with(&last)));
                    if !named && !rest.to_lowercase().starts_with(&typed.to_lowercase()) {
                        continue;
                    }
                    let about = if facts.is_empty() || !live && choice.about.is_empty() { choice.note.clone() } else if live { facts } else { choice.about.clone() };
                    let about = if choice.then == choices::Then::Type { format!("{about} (escribe el resto)") } else { about };
                    values.push(Value { insert: rest.to_owned(), about, label, live });
                }
                if values.is_empty() { return None; }
                return Some(Self::Arguments { command, cursor: choice.min(values.len() - 1), items: values, start });
            }
        }
        let typed = typed.to_lowercase();
        values.retain(|v| v.insert.to_lowercase().starts_with(&typed));
        if values.is_empty() { return None; }
        Some(Self::Arguments { command, cursor: choice.min(values.len() - 1), items: values, start })
    }

    /// Long usage hints may use more of the composer width than the compact suggestion list.
    pub(super) fn popup_width(&self) -> u16 {
        let usage = match self {
            Preview::Usage(c) | Preview::Models(c, _) => c.usage,
            _ => return 64,
        };
        u16::try_from(ratatui::text::Span::raw(usage).width().saturating_add(8)).unwrap_or(u16::MAX).max(64)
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
const KEYS_HINT: &str = "↑↓ elige · Tab/Enter completa · Esc oculta";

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

/// The widest the column of names gets in a popup: a longer one is drawn whole and pushes only its own row.
const NAMES: usize = 10;

pub(super) use super::select::clip;

/// The rows of the popup, in the look every selection list has (`select`).
fn items(preview: &Preview) -> Vec<Item> {
    let clean = |text: &str| super::radar::clean(text, usize::MAX);
    match preview {
        // The built-ins, then the user's own commands (terminal-manager S14).
        Preview::List { items, own, .. } => items.iter().map(|c| Item::new(format!("/{}", c.name)).cell(c.about))
            .chain(own.iter().map(|name| Item::new(format!("/{}", clean(name))).cell(OWN_ABOUT))).collect(),
        Preview::Arguments { items, .. } => items.iter()
            .map(|value| Item::new(clean(if value.label.is_empty() { &value.insert } else { &value.label })).cell(clean(&value.about))).collect(),
        Preview::Mentions { items, .. } => items.iter().map(|m| Item::new(format!("@{}", m.insert)).cell(m.about.as_str())).collect(),
        Preview::Usage(c) => vec![Item::new(c.usage).cell(c.about)],
        Preview::Models(c, names) => vec![Item::new(c.usage).cell(names.join(" · "))],
    }
}

/// Draws the popup in `area` (`layout::preview_area`): a small floating list above the input bar.
pub(super) fn render(frame: &mut Frame, area: Rect, preview: &Preview) {
    let inside = inner(area);
    let (width, room) = (usize::from(inside.width), usize::from(inside.height));
    let items = items(preview);
    let columns = Columns::of(&items).popup(NAMES).fit(width);
    let cursor = preview.cursor();
    let top = cursor.map_or(0, |cursor| window_start(cursor, room));
    let lines: Vec<Line> = items.iter().enumerate().skip(top).take(room).map(|(i, item)| select::line(item, &columns, (cursor == Some(i)).then_some(theme::CYAN), width)).collect();
    let shown = lines.len();
    let usage = match preview {
        Preview::List { items, cursor, .. } => items.get(*cursor).map(|c| c.usage),
        Preview::Arguments { command, .. } => Some(command.usage),
        _ => None,
    };
    let title = if matches!(preview, Preview::Mentions { .. }) { MENTIONS_TITLE.to_owned() }
        else { usage.map_or_else(|| TITLE.to_owned(), |usage| format!("{TITLE} · {usage}")) };
    let place = cursor.filter(|_| shown < items.len()).map(|cursor| (cursor + 1, items.len()));
    let block = select::frame(&title, if preview.is_list() { KEYS_HINT } else { "" }, place, area.width, None);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
    select::thumb(frame.buffer_mut(), area, inside.y, top, shown, items.len());
}
