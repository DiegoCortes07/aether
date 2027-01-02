//! The process of a running turn, in words: what AETHER already did for this message and what it is at now, one row per
//! call. A row says only what the engine announced: the tool that ran (`AetherEvent::ToolStart`, `Tool`), what it acted
//! on (its hint, already short and masked) and how long it took. A long action also says its parts, as each one begins
//! (`aether::stages`), and between two calls the row says whom the turn waits for. The live engine adds a quiet column
//! for the tool, never its output or the model's thoughts. When the answer arrives the rows fold into the
//! one line of the turn (`Run`), and Ctrl+O opens the trail with the names and the details.
//!
//! A task on the user's desktop is not a turn and goes on after the one that started it: its rows are apart (`desktop`).
use super::panel::Wait;
use super::{acted_on, base, cells, elapsed, margin, spent, spinner, theme, tool_cell_clip, tool_line, tool_ui_text, Activity, Panel, ARGUMENT, HINT_MIN, INDENT, MARGIN, MUTED, TEXT, TRAIL_END, TRAIL_ON};
use crate::aether::pilot::{Mark, Over, Progress, Step};
use crate::aether::stages::Stage;
use crate::aether::turn_progress::{IDLE_TIMEOUT, TOOL_TIMEOUT};
use crate::assistant::actions::launch;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::time::{Duration, Instant};

/// The newest calls of the running turn that have a row of their own, of the ones that ended and of the ones that run at
/// the same time; the line over them counts the ones before.
pub(super) const ROWS: usize = 5;
/// Seconds a call runs, or the model is quiet, before the row also says how long that may take.
const LONG: u64 = 15;
/// A call shorter than this (ms) was over at once: its time tells nobody anything.
const AT_ONCE: u128 = 100;

/// A verb: while the call runs, once it is done, and after «No pude».
type Verb = [&'static str; 3];

const READ: Verb = ["Leyendo", "Leí", "leer"];
const LOOK: Verb = ["Mirando", "Miré", "mirar"];
const CHECK: Verb = ["Revisando", "Revisé", "revisar"];
const CONSULT: Verb = ["Consultando", "Consulté", "consultar"];
const FIND: Verb = ["Buscando", "Busqué", "buscar"];
const PREPARE: Verb = ["Preparando", "Preparé", "preparar"];
const LAUNCH: Verb = ["Lanzando", "Lancé", "lanzar"];
const OPEN: Verb = ["Abriendo", "Abrí", "abrir"];
const START: Verb = ["Iniciando", "Inicié", "iniciar"];
const RESUME: Verb = ["Retomando", "Retomé", "retomar"];
const STOP: Verb = ["Deteniendo", "Detuve", "detener"];
const CANCEL: Verb = ["Cancelando", "Cancelé", "cancelar"];
const WRITE: Verb = ["Escribiendo", "Escribí", "escribir"];
const CREATE: Verb = ["Creando", "Creé", "crear"];
const SAVE: Verb = ["Guardando", "Guardé", "guardar"];
const REMOVE: Verb = ["Quitando", "Quité", "quitar"];
const DELETE: Verb = ["Borrando", "Borré", "borrar"];
const INTEGRATE: Verb = ["Integrando", "Integré", "integrar"];
const USE: Verb = ["Usando", "Usé", "usar"];

/// When a call is said.
#[derive(Clone, Copy, Debug)]
enum Tense {
    Now,
    Done,
    Failed,
}

impl Tense {
    fn of(self, verb: Verb) -> String {
        match self {
            Tense::Now => verb[0].to_owned(),
            Tense::Done => verb[1].to_owned(),
            Tense::Failed => format!("No pude {}", verb[2]),
        }
    }
}

/// What the hint of a call is (`aether::call_hint`), and so how a person names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Names {
    /// A path: its last part.
    Path,
    /// Words said as they come: an agent, a mission, what is looked for.
    Words,
    /// How a session is read, which starts with the program it is of and the tag of the session.
    Session,
    /// Nothing a person would recognize: it is left out.
    Nothing,
}

/// How a tool is said.
struct Said {
    verb: Verb,
    /// What it is about when nothing names it: «un archivo».
    about: &'static str,
    /// What it is about once named: «la carpeta {}».
    named: &'static str,
    /// Several different ones, after their count: «archivos». Empty for what is not counted.
    many: &'static str,
    names: Names,
}

const fn said(verb: Verb, about: &'static str, named: &'static str, many: &'static str, names: Names) -> Said {
    Said { verb, about, named, many, names }
}

const fn plain(verb: Verb, about: &'static str) -> Said {
    said(verb, about, "", "", Names::Nothing)
}

/// How `tool` is said; `None` for one this does not know. A call that proposes something the user still has to approve
/// is prepared («Preparé el lanzamiento…»): what was approved reports itself with a name of its own (`Op::kind`, the
/// `term_*` actions), and only that one says it was done.
fn words(tool: &str) -> Option<Said> {
    use Names::{Path, Session, Words};
    Some(match tool {
        // Files, projects and git.
        "read_file" => said(READ, "un archivo", "{}", "archivos", Path),
        "list_dir" => said(LOOK, "una carpeta", "la carpeta {}", "carpetas", Path),
        "search" => said(FIND, "en los archivos", "{}", "textos en los archivos", Words),
        "edit_file" => said(PREPARE, "un cambio", "un cambio en {}", "cambios", Path),
        "write_file" => said(PREPARE, "un archivo nuevo", "un archivo nuevo en {}", "archivos nuevos", Path),
        "aether_edit" => said(["Editando", "Edité", "editar"], "un archivo", "{}", "archivos", Path),
        "aether_undo" => plain(["Deshaciendo", "Deshice", "deshacer"], "el último cambio"),
        "aether_edits_on" => plain(["Activando", "Activé", "activar"], "la edición de archivos"),
        "project_process" => plain(PREPARE, "una tarea del proyecto"),
        "aether_project_process" => plain(START, "una tarea del proyecto"),
        "pc_status" => plain(CHECK, "cómo está tu PC"),
        "stop_process" => plain(PREPARE, "la detención de un proceso"),
        "aether_stop_process" => plain(["Solicitando", "Solicité", "solicitar"], "la detención del proceso"),
        "run_operation" => plain(["Revisando", "Revisé", "revisar"], "una operación local"),
        "aether_operation" => plain(["Ejecutando", "Ejecuté", "ejecutar"], "un comando local"),
        "background_status" => plain(CHECK, "lo que quedó en marcha"),
        "wait_for" => plain(["Dejando", "Dejé", "dejar"], "una espera en marcha"),
        "run_command" => said(PREPARE, "un comando", "un comando en {}", "", Path),
        "aether_run" => said(["Ejecutando", "Ejecuté", "ejecutar"], "un comando", "{}", "", Words),
        "git_status" => said(CHECK, "el estado de git", "el estado de git en {}", "", Path),
        "git" => said(CONSULT, "git", "git {}", "", Words),
        "aether_worktree_git_read" => plain(CONSULT, "git"),
        "publish_branches" => said(PREPARE, "la publicación de las ramas", "la publicación de las ramas de {}", "", Path),
        "aether_git_publish" => plain(["Publicando", "Publiqué", "publicar"], "las ramas"),
        "pr_status" => said(CHECK, "los pull requests", "los pull requests de {}", "", Path),
        "ci_failure_log" => said(READ, "el fallo de la CI", "el fallo de la CI de {}", "", Path),
        "project_card" => said(CHECK, "un proyecto", "el proyecto {}", "proyectos", Path),
        "list_projects" => plain(CHECK, "tus proyectos"),
        "scan_projects" => said(FIND, "proyectos en tus carpetas", "proyectos en {}", "", Path),
        "list_workspaces" | "list_roots" => plain(CHECK, "tus carpetas de trabajo"),
        "add_root" => plain(PREPARE, "una carpeta de trabajo"),
        "aether_root_add" => plain(["Añadiendo", "Añadí", "añadir"], "una carpeta de trabajo"),
        "remove_root" | "aether_root_remove" => plain(REMOVE, "una carpeta de trabajo"),
        "launch_folders" => plain(CHECK, "las carpetas autorizadas"),
        "forget_launch_folder" => plain(REMOVE, "una carpeta de las autorizadas"),
        "create_project" => plain(PREPARE, "un proyecto nuevo"),
        "aether_create_project" => plain(CREATE, "el proyecto"),
        "create_github_repo" => plain(PREPARE, "el repositorio de GitHub"),
        "aether_github_repo" => plain(CREATE, "el repositorio de GitHub"),
        "push_initial" => plain(PREPARE, "la primera subida a GitHub"),
        "aether_git_push" => plain(["Subiendo", "Subí", "subir"], "el proyecto a GitHub"),
        "look_at_image" => plain(LOOK, "una imagen"),
        // Agents.
        "agent_tree" | "agent_status" => plain(CHECK, "qué hacen tus agentes"),
        "hidden_agents" => plain(CHECK, "los agentes ocultos"),
        "terminal_agents" => said(LOOK, "las terminales de tus agentes", "la terminal {}", "terminales", Words),
        "terminal_tail" => said(READ, "la terminal de un agente", "la terminal {}", "terminales", Words),
        "last_failure" => plain(FIND, "el último fallo de tus agentes"),
        "verification_status" => plain(CHECK, "las verificaciones guardadas"),
        "work_alerts" => plain(CHECK, "los avisos de tus agentes"),
        "gentle_profiles" => plain(CHECK, "los perfiles de Gentle Shell"),
        "recommend_agent" => plain(["Comparando", "Comparé", "comparar"], "qué agente conviene"),
        "batch_actions" => plain(PREPARE, "las acciones del lote"),
        "start_agent" | "dispatch_mission" => said(PREPARE, "el lanzamiento de un agente", "el lanzamiento de un agente en {}", "", Path),
        "aether_dispatch_mission" => plain(LAUNCH, "el agente"),
        "compare_missions" => plain(PREPARE, "la comparación de dos agentes"),
        "aether_compare_missions" => plain(LAUNCH, "los dos agentes de la comparación"),
        "mission_comparison" => plain(CHECK, "la comparación de los dos agentes"),
        "term_spawn" => said(OPEN, "el agente en su terminal", "{} en su terminal", "", Words),
        "resume_agent" => plain(FIND, "la sesión que vas a retomar"),
        "term_resume" => plain(RESUME, "la sesión del agente"),
        "restart_agent" => plain(PREPARE, "el reinicio de un agente"),
        "term_restart" => plain(["Reiniciando", "Reinicié", "reiniciar"], "un agente"),
        "stop_agent" => said(PREPARE, "el cierre de un agente", "el cierre de {}", "", Words),
        "term_kill" => said(STOP, "un agente", "a {}", "", Words),
        "aether_stop_agents" => plain(STOP, "tus agentes"),
        "message_agent" => said(PREPARE, "un mensaje para un agente", "un mensaje para {}", "", Words),
        "term_write" => said(WRITE, "a un agente", "a {}", "", Words),
        "aether_message_agents" => plain(WRITE, "a tus agentes"),
        "agent_key" | "term_key" => plain(["Pulsando", "Pulsé", "pulsar"], "una tecla en la terminal de un agente"),
        "ask_mission_agent" => said(["Preguntando", "Pregunté", "preguntar"], "a un agente", "al agente de {}", "", Words),
        "hide_agent" | "aether_hide_agent" => plain(["Ocultando", "Oculté", "ocultar"], "un agente"),
        "unhide_agent" | "aether_unhide_agent" => plain(["Mostrando", "Volví a mostrar", "mostrar"], "un agente"),
        "delete_agent" | "aether_delete_agent" => plain(DELETE, "un agente"),
        "forget_terminal" | "term_forget" => plain(REMOVE, "una terminal"),
        // Conversations, this chat and memory.
        "session_list" => said(LOOK, "las conversaciones de tus agentes", "las conversaciones de {}", "", Session),
        "session_read" => said(READ, "la conversación de un agente", "una conversación de {}", "conversaciones de tus agentes", Session),
        "source_coverage" => plain(CHECK, "qué conversaciones puedo leer"),
        "conversation_recall" | "chat_history" => plain(READ, "lo que hablamos antes"),
        "purpose_read" => plain(CHECK, "tus objetivos y decisiones guardadas"),
        "purpose_record" => plain(SAVE, "un objetivo o decisión"),
        "ui_read" => plain(LOOK, "el estado visible de Aether"),
        "memory" | "work_memory" => said(READ, "lo que recuerdo del proyecto", "lo que recuerdo de {}", "", Path),
        "memory_status" => plain(CHECK, "el estado de la memoria"),
        "memory_projects" => plain(CHECK, "los proyectos de la memoria"),
        "memory_search" => said(FIND, "en la memoria", "en la memoria de {}", "", Words),
        "memory_context" => said(READ, "la memoria reciente", "la memoria reciente de {}", "", Words),
        "memory_observation" => plain(READ, "un recuerdo"),
        "memory_save" => plain(PREPARE, "un recuerdo"),
        "aether_memory_save" => plain(SAVE, "un recuerdo"),
        "audit" => plain(CHECK, "el registro de acciones"),
        // Missions, chains of missions and long assignments.
        "mission_status" => said(CHECK, "tus misiones", "la misión {}", "misiones", Words),
        "mission_handoff" => plain(READ, "el encargo de una misión"),
        "mission_followups" => said(READ, "las respuestas de un agente", "las respuestas del agente de {}", "", Words),
        "aether_merge_mission" => plain(INTEGRATE, "la misión"),
        "discard_mission" => plain(PREPARE, "el descarte de una misión"),
        "aether_discard_mission" => plain(["Descartando", "Descarté", "descartar"], "la misión"),
        "deliver_mission" => plain(PREPARE, "la entrega de una misión"),
        "aether_deliver_mission" => plain(["Entregando", "Entregué", "entregar"], "la misión"),
        "dispatch_pipeline" | "pipeline_create" => plain(PREPARE, "una cadena de misiones"),
        "aether_pipeline" => plain(START, "la cadena de misiones"),
        "pipeline_status" => plain(CHECK, "tus cadenas de misiones"),
        "pipeline_resume" | "aether_pipeline_resume" => plain(RESUME, "la cadena de misiones"),
        "pipeline_cancel" | "aether_pipeline_cancel" => plain(CANCEL, "la cadena de misiones"),
        "start_order" => plain(START, "el encargo"),
        "order_tell" => plain(["Pasando", "Pasé", "pasar"], "lo que dijiste al encargo"),
        "orders_status" => plain(CHECK, "tus encargos"),
        "workbench_status" => plain(CHECK, "tus encargos"),
        "workbench_report" => plain(READ, "el informe del encargo"),
        "workbench_start" => plain(PREPARE, "un encargo"),
        "aether_workbench" => plain(START, "el encargo"),
        "workbench_resume" | "aether_workbench_resume" => plain(RESUME, "el encargo"),
        "workbench_pause" => plain(["Pausando", "Pausé", "pausar"], "el encargo"),
        "workbench_cancel" => plain(CANCEL, "el encargo"),
        "workbench_return" => plain(["Cerrando", "Cerré", "cerrar"], "la ausencia del encargo"),
        "workbench_limits" | "aether_workbench_limits" => plain(["Ajustando", "Ajusté", "ajustar"], "los límites del encargo"),
        // Worktrees and integrations.
        "worktrees_status" | "work_worktrees" => said(CHECK, "tus ramas y worktrees", "las ramas y worktrees de {}", "", Path),
        "worktrees_integrate_plan" => said(PREPARE, "el plan para integrar las ramas", "el plan para integrar las ramas de {}", "", Path),
        "worktrees_integrate_apply" => said(PREPARE, "la integración de las ramas", "la integración de las ramas de {}", "", Path),
        "aether_worktrees_integrate" => plain(INTEGRATE, "las ramas"),
        "resolve_worktree_conflicts" => plain(PREPARE, "un agente para resolver los conflictos"),
        "aether_resolve_conflicts" => plain(LAUNCH, "un agente para resolver los conflictos"),
        "resolve_mission" | "merge_mission" => plain(PREPARE, "la integración de una misión"),
        "aether_resolve_mission" => plain(START, "la integración de la misión"),
        "stop_integrator" | "aether_resolve_stop" | "aether_resolve_end" => plain(STOP, "al agente integrador"),
        "integrator_status" | "integrator_prompt" => plain(CHECK, "qué hace el agente integrador"),
        "integrate_agent_projects" => plain(PREPARE, "la integración de tus proyectos"),
        "aether_agent_integration" => plain(INTEGRATE, "tus proyectos"),
        "agent_integration_status" => plain(CHECK, "cómo va la integración"),
        "schedule_worktree_integration" => plain(PREPARE, "una integración programada"),
        "aether_schedule_integration" => plain(["Programando", "Programé", "programar"], "la integración"),
        "list_scheduled_integrations" => plain(CHECK, "las integraciones programadas"),
        "cancel_scheduled_integration" => plain(CANCEL, "una integración programada"),
        "cloud_integration" => plain(PREPARE, "la integración en la nube"),
        "aether_cloud_integration" => plain(START, "la integración en la nube"),
        "cloud_machine" => plain(CHECK, "tu máquina en la nube"),
        "aether_cloud_machine" => plain(START, "el trabajo en tu máquina"),
        "aether_cloud_delivery" => plain(START, "la entrega en la nube"),
        "aether_cloud_vm" => plain(START, "la preparación de la VM en la nube"),
        "aether_cloud_auth" => plain(START, "el inicio de sesión en tu máquina"),
        // The web, the desktop, live tests and tools of other servers.
        "web_search" => said(FIND, "en la web", "«{}» en la web", "", Words),
        "web_fetch" => said(READ, "una página web", "{}", "", Words),
        "web_research_intent" => plain(PREPARE, "una búsqueda en la web"),
        "computer_task" => plain(PREPARE, "la tarea en tu escritorio"),
        "computer_live" => plain(START, "la tarea en tu escritorio"),
        "computer_observe" | "computer_look" => plain(LOOK, "tu pantalla"),
        "computer_act" | "computer_live_act" => plain(PREPARE, "una acción en tu escritorio"),
        "computer_use" | "computer_do" => plain(["Actuando", "Actué", "actuar"], "en tu escritorio"),
        "live_test_plan" => plain(PREPARE, "la prueba en vivo"),
        "aether_live_test" => plain(START, "la prueba en vivo"),
        "live_test_status" => plain(CHECK, "la prueba en vivo"),
        "live_test_note" => plain(SAVE, "una nota de la prueba en vivo"),
        "mcp_list" => plain(CHECK, "tus herramientas conectadas"),
        "mcp_describe_tool" => plain(READ, "cómo se usa una herramienta conectada"),
        "mcp_call" => plain(USE, "una herramienta conectada"),
        "mcp_bridge" => plain(["Registrando", "Registré", "registrar"], "la sesión del motor"),
        _ => return None,
    })
}

/// The last `parts` names of a path.
fn end_of(path: &str, parts: usize) -> String {
    let names: Vec<&str> = path.split(['/', '\\']).filter(|name| !name.is_empty()).collect();
    names[names.len().saturating_sub(parts)..].join("/")
}

/// The program, the machine and the tag of the session a hint is of, without how it is read: «claude #a1b2c3 index» is
/// «claude #a1b2c3».
fn session(hint: &str) -> &str {
    let mut parts = hint.split(' ');
    let program = parts.next().unwrap_or_default().len();
    &hint[..program + parts.take_while(|part| part.starts_with(['@', '#'])).map(|part| part.len() + 1).sum::<usize>()]
}

/// The name of the program a session is of; nothing when the call did not say a known one.
fn program(session: &str) -> &str {
    // Outside this PC, the machine says more than the program.
    match session.split(' ').find_map(|part| part.strip_prefix('@')) {
        Some("cloud-") => return "un trabajo en la nube",
        Some(machine) => return machine,
        None => {}
    }
    match session.split(' ').next().unwrap_or_default() {
        "?" => "",
        "pi" => launch::label("gentle-shell"),
        id => launch::label(id),
    }
}

/// Whether `hint` is a name for a person: not an id the engine masked, this same folder nor, for a place, a program.
fn names_it(names: Names, hint: &str) -> bool {
    let own = if names == Names::Path { end_of(hint, 1) } else { hint.to_owned() };
    let place = names != Names::Path || launch::label(hint) == hint;
    names != Names::Nothing && place && !["", ".", ".."].contains(&own.as_str()) && !own.contains("[redacted]")
}

/// How many different things `hints` are, and what a person calls them, each once and in the order they came. Two files
/// with the same name also say the folder they are in. When one of them has no name none is said: the sentence would
/// count more calls than the ones it is about.
fn named(names: Names, hints: &[&str]) -> (usize, Vec<String>) {
    if !hints.iter().all(|hint| names_it(names, hint.trim())) { return (0, Vec::new()); }
    let mut each: Vec<&str> = Vec::new();
    for hint in hints {
        let hint = if names == Names::Session { session(hint.trim()) } else { hint.trim() };
        if !each.contains(&hint) { each.push(hint); }
    }
    let mut shown: Vec<String> = Vec::new();
    for hint in &each {
        let name = match names {
            Names::Path => {
                let own = end_of(hint, 1);
                if each.iter().filter(|other| end_of(other, 1) == own).count() > 1 { end_of(hint, 2) } else { own }
            }
            Names::Session => program(hint).to_owned(),
            Names::Words if *hint == "all" => "todos tus agentes".to_owned(),
            Names::Words | Names::Nothing => (*hint).to_owned(),
        };
        if !name.is_empty() && !shown.contains(&name) { shown.push(name); }
    }
    (each.len(), shown)
}

/// What `times` calls of `tool` are, in one sentence, and the names of what they acted on when it is more than one thing.
fn sentence(tool: &str, tense: Tense, hints: &[&str], times: u32) -> (String, String) {
    let again = if times > 1 { format!(" {times} veces") } else { String::new() };
    let Some(said) = words(tool) else {
        // A tool of somebody else, or a new one: its name is all that is known of it.
        return (format!("{}{again} {tool}", tense.of(USE)), String::new());
    };
    let verb = tense.of(said.verb);
    let (count, shown) = named(said.names, hints);
    match shown.first() {
        Some(_) if count > 1 && !said.many.is_empty() => (format!("{verb} {count} {}", said.many), shown.join(" · ")),
        Some(name) if count == 1 && !said.named.is_empty() => (format!("{verb}{again} {}", said.named.replace("{}", name)), String::new()),
        _ => (format!("{verb}{again} {}", said.about), if count > 1 { shown.join(" · ") } else { String::new() }),
    }
}

/// One row, in `width` cells after its mark: what is said, the names of what several calls acted on and the time. What
/// does not fit goes in this order: the names, the time and only then the end of the words.
fn row(mark: Span<'static>, words: &str, style: Style, names: &str, time: &str, width: usize) -> Line<'static> {
    let words = tool_cell_clip(words, width);
    let mut room = width.saturating_sub(cells(&words));
    let time = if time.is_empty() || cells(time) + 2 > room { String::new() } else { format!("  {time}") };
    room -= cells(&time);
    let mut spans = vec![margin(), mark, Span::styled(words, style)];
    if !names.is_empty() && room >= 3 + HINT_MIN.min(cells(names)) {
        spans.extend([Span::styled(" · ", base().fg(theme::FAINT)), Span::styled(tool_cell_clip(names, room - 3), base().fg(MUTED))]);
    }
    if !time.is_empty() { spans.push(Span::styled(time, base().fg(MUTED))); }
    Line::from(spans)
}

/// The row of `times` calls of `tool` that already ended. One that failed is said quietly: whether the turn got over it
/// is for the answer to say.
pub(super) fn ended(tool: &str, ok: bool, detail: &str, times: u32, ms: Option<u128>, width: usize) -> Line<'static> {
    // The argument of a single call is kept whole; that of several is a list (`Log::complete_tool`).
    let mut hints = if times > 1 { acted_on(detail) } else { vec![detail.strip_prefix(ARGUMENT).unwrap_or(detail)] };
    // Not one for each call: some of them named nothing, or one has the mark of the list inside. Then none is said.
    if hints.len() != times as usize { hints.clear(); }
    let (words, names) = sentence(tool, if ok { Tense::Done } else { Tense::Failed }, &hints, times);
    over(ok, &words, &names, ms, width)
}

fn over(ok: bool, words: &str, names: &str, ms: Option<u128>, width: usize) -> Line<'static> {
    let (glyph, colour) = if ok { ("✓ ", theme::EMERALD) } else { ("✕ ", theme::NEUTRAL) };
    let time = ms.filter(|ms| *ms >= AT_ONCE).map(spent).unwrap_or_default();
    row(Span::styled(glyph, base().fg(colour)), words, base().fg(theme::NEUTRAL), names, &time, width)
}

/// The row of the call the turn is at, `secs` after it started. Its words are cleaned like every text of the log.
pub(super) fn running(tool: &str, hint: &str, frame: usize, secs: u64, width: usize) -> Line<'static> {
    let (tool, hint) = (tool_ui_text(tool, 40), tool_ui_text(hint, 80));
    let (words, _) = sentence(&tool, Tense::Now, &[hint.as_str()], 1);
    in_course(&words, secs, &limit(secs, TOOL_TIMEOUT), frame, width)
}

/// Put the technical name in a separate, aligned column. Never displace
/// what the tool acts on, its clock or a timeout to make room for it.
pub(super) fn identify(row: &mut Line<'static>, tool: &str, width: usize) {
    if words(tool).is_none() { return; } // The fallback sentence already names it.
    let label = tool_ui_text(tool, 40);
    let end = width.saturating_sub(MARGIN).min(100);
    let padding = end.saturating_sub(row.width() + cells(&label) + 2);
    if padding < 3 || label.is_empty() { return; }
    row.spans.push(Span::styled(" ".repeat(padding), base()));
    row.spans.push(Span::styled(format!(" {label} "), base().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
}

/// How long what already took `secs` may take, once that is long.
fn limit(secs: u64, most: Duration) -> String {
    if secs < LONG { String::new() } else { format!(" · límite {} s", most.as_secs()) }
}

/// What goes on now, with a spinner that turns with the live row's clock.
fn in_course(words: &str, secs: u64, limit: &str, frame: usize, width: usize) -> Line<'static> {
    let time = if secs == 0 { String::new() } else { format!("{}{limit}", elapsed(secs)) };
    row(Span::styled(format!("{} ", spinner(frame + 1)), base().fg(theme::CYAN)), words, base().fg(TEXT), "", &time, width)
}

/// A part of a long action, in words.
fn part(stage: &Stage, tense: Tense) -> String {
    let now = matches!(tense, Tense::Now);
    match stage {
        Stage::Action { tool, acts_on } => sentence(tool, tense, &[acts_on.as_str()], 1).0,
        Stage::Brief => format!("{} el encargo del agente", tense.of(WRITE)),
        Stage::Worktree(name) => format!("{} el worktree «{name}»", tense.of(CREATE)),
        Stage::Terminal(program) => format!("{} {program} en su terminal", tense.of(OPEN)),
        Stage::Agent { label, stops, nth, of } => format!("{} a {label} · {nth} de {of}", tense.of(if *stops { STOP } else { WRITE })),
        // These are the work of another model: it is the one that is said to do it.
        Stage::Review { mission, engine } => format!("{engine} {} los cambios de «{mission}»", if now { "revisa" } else { "revisó" }),
        Stage::Web { query, provider } => format!("{} «{query}» en la web con {provider}", tense.of(FIND)),
        Stage::Results { provider, count } => {
            format!("{provider} {} {count} {}", if now { "resume" } else { "resumió" }, if *count == 1 { "resultado" } else { "resultados" })
        }
    }
}

/// Keep the operation over its children: the time on the parent is for the
/// whole action; each child has a separate clock.
pub(super) fn parts(stages: &[(Stage, Instant)], frame: usize, width: usize) -> Vec<Line<'static>> {
    let words = |stage, tense| tool_ui_text(&part(stage, tense), 200);
    let nested = matches!(stages.first(), Some((Stage::Action { .. }, _))) && stages.len() > 1 && width >= 24;
    stages.iter().enumerate().filter_map(|(i, (stage, began))| {
        let next = stages.get(i + 1);
        if let Stage::Action { tool, .. } = stage {
            if next.is_some() && !nested { return None; }
            let mut line = in_course(&words(stage, Tense::Now), began.elapsed().as_secs(), "", frame, width);
            if nested { identify(&mut line, tool, width + 2 * MARGIN + INDENT); }
            return Some(line);
        }
        let room = width.saturating_sub(if nested { 3 } else { 0 });
        let mut line = match next {
            Some((_, next)) => over(true, &words(stage, Tense::Done), "", next.checked_duration_since(*began).map(|took| took.as_millis()), room),
            None => in_course(&words(stage, Tense::Now), began.elapsed().as_secs(), "", frame, room),
        };
        if nested {
            let guide = if next.is_some() { "├─ " } else { "╰─ " };
            line.spans.insert(1, Span::styled(guide, base().fg(theme::FAINT)));
        }
        Some(line)
    }).collect()
}

/// The row of the wait for the model: who it is, whether it gave a sign since it was asked and, once it is quiet for
/// long, when the turn would end. After a refused launch (`refused`) that is another time, which only its words put off
/// (`turn_progress::DispatchWait`) and this row does not know. What it thinks is never said. While it writes its words are
/// on the screen, so only a silence has a row.
fn waiting(wait: &Wait, writes: bool, refused: bool, frame: usize, width: usize) -> Option<Line<'static>> {
    let quiet = wait.heard.unwrap_or(wait.asked).as_secs();
    // Some names end with a level, which is not who it is: «Gemini 4 Neon (High)».
    let model = wait.model.as_deref().map(|name| tool_ui_text(name.split(" (").next().unwrap_or(name), 40));
    let who = model.as_deref().unwrap_or("El modelo");
    let (words, secs) = match wait.heard {
        Some(_) if quiet >= LONG => (format!("{who} no da señales"), quiet),
        _ if writes => return None,
        Some(_) => (format!("{who} prepara el siguiente paso"), wait.asked.as_secs()),
        None => (model.as_deref().map_or_else(|| "Esperando al modelo".to_owned(), |model| format!("Esperando a {model}")), quiet),
    };
    let limit = if refused { String::new() } else { limit(quiet, IDLE_TIMEOUT) };
    Some(in_course(&words, secs, &limit, frame, width))
}

/// What the running turn is at, for the rows right above its live one: the parts of a long action or, without them, the
/// calls that have not ended or the wait for the model. With the trail open the calls are its last rows, by the names it
/// gives them.
pub(super) fn now(panel: &Panel, activity: &Activity, width: usize) -> Vec<Line<'static>> {
    let Some(running) = panel.running() else { return Vec::new() };
    let room = width.saturating_sub(2 * MARGIN + INDENT);
    if !running.stages.is_empty() { return parts(&running.stages, activity.frame, room); }
    if running.calls.is_empty() {
        return panel.wait().and_then(|wait| waiting(&wait, activity.state == "hablando", panel.dispatch_refusal().is_some(), activity.frame, room)).into_iter().collect();
    }
    let calls = &running.calls[running.calls.len().saturating_sub(ROWS)..];
    let open = panel.log().trail_open();
    calls.iter().enumerate().map(|(i, call)| {
        if !open {
            let mut row = self::running(&call.tool, &call.hint, activity.frame, call.secs(), room);
            if activity.step.is_some() { identify(&mut row, &call.tool, width); }
            return row;
        }
        let guide = if i + 1 < calls.len() { TRAIL_ON } else { TRAIL_END };
        tool_line(&call.tool, &call.hint, guide, activity.frame, width, activity.step.map(|_| call.secs()))
    }).collect()
}

/// How the hands say an act on the desktop (`aether_desktop::grammar::describe`), by its first words: what it is once done,
/// what it is after «No pude», and whether the program it landed on says something more.
const GESTURES: [(&str, &str, &str, bool); 12] = [
    ("clic", "Hice clic", "hacer clic", true),
    ("doble clic", "Hice doble clic", "hacer doble clic", true),
    ("triple clic", "Hice triple clic", "hacer triple clic", true),
    ("mueve", "Moví", "mover", true),
    ("arrastra", "Arrastré con el ratón", "arrastrar con el ratón", true),
    ("baja", "Me desplacé hacia abajo", "desplazarme hacia abajo", true),
    ("sube", "Me desplacé hacia arriba", "desplazarme hacia arriba", true),
    ("desplaza", "Me desplacé", "desplazarme", true),
    ("escribe", "Escribí", "escribir", true),
    ("pulsa", "Pulsé", "pulsar", true),
    ("abre", "Abrí", "abrir", false),
    ("pasa", "Pasé", "pasar", false),
];

/// Acts of a task on the desktop that were the same: «Hice clic en Spotify · 3 veces».
fn gesture(step: &Step) -> String {
    let said = GESTURES.iter().find_map(|(now, done, undone, lands)| {
        let rest = step.what.strip_prefix(now).filter(|rest| rest.is_empty() || rest.starts_with(' '))?;
        Some((if step.done { format!("{done}{rest}") } else { format!("No pude {undone}{rest}") }, *lands))
    });
    // One this does not know is said as the hands do.
    let (words, lands) = said.unwrap_or_else(|| (step.what.clone(), true));
    let at = if lands && !step.app.is_empty() { format!(" en {}", step.app) } else { String::new() };
    let times = if step.times > 1 { format!(" · {} veces", step.times) } else { String::new() };
    format!("{words}{at}{times}")
}

fn gestures(acts: u32) -> String {
    format!("{acts} acciones en tu computador")
}

/// The user's task on the desktop while it lasts: its newest acts and what it is at. Nothing in it moves by itself: this
/// terminal may be on the screen the hands look at, and a spinner or a clock there would pass for something an act did
/// (`aether::pilot`). The act of the moment is on the bar the hands keep over the desktop.
pub(super) fn desktop(task: &Progress, width: usize) -> Vec<Line<'static>> {
    let room = width.saturating_sub(2 * MARGIN + INDENT);
    let trail = &task.trail;
    let shown: u32 = trail.steps.iter().map(|step| step.times).sum();
    let mut rows = Vec::new();
    if trail.acts > shown {
        rows.push(row(Span::styled("· ", base().fg(MUTED)), &gestures(trail.acts), base().fg(MUTED), "", "", room));
    }
    rows.extend(trail.steps.iter().map(|step| over(step.done, &tool_ui_text(&gesture(step), 200), "", None, room)));
    let (glyph, colour, words) = match task.state {
        Mark::Asking => ("◆ ", theme::AMBER, "Esperando tu respuesta para seguir en tu computador"),
        Mark::Held if task.paused => ("◆ ", theme::AMBER, "En pausa: escribe «sigue» y continúo"),
        Mark::Held => ("◆ ", theme::AMBER, "Tienes tú el ratón o el teclado: sigo cuando los sueltes"),
        Mark::Ready | Mark::Acting => ("● ", theme::CYAN, "Mirando tu pantalla y dando el siguiente paso"),
    };
    rows.push(row(Span::styled(glyph, base().fg(colour)), words, base().fg(TEXT), "", "", room));
    rows
}

/// The one line a task on the desktop leaves once it ended: the act it was, or how many, and how long it took.
pub(super) fn desktop_over(task: &Over) -> String {
    let (acts, undone) = (task.trail.acts, task.trail.undone);
    let what = match task.trail.steps.back() {
        Some(step) if acts == 1 => gesture(step),
        _ => gestures(acts),
    };
    let missed = match undone {
        0 => String::new(),
        _ if acts == 1 => String::new(),
        1 => " · 1 no se hizo".to_owned(),
        undone => format!(" · {undone} no se hicieron"),
    };
    format!("{what}{missed} · {}", spent(task.took.as_millis()))
}

#[cfg(test)]
mod tests;
