//! Which agent fits a task. Pure: the task text and the programs the host reports go in, a suggestion comes out.
//! The user always has the last word (ADR-02: "el usuario elige y Aether sugiere").
//!
//! The rule of thumb (odd/tasks/aether-dispatch.md, S1): Claude Code for interface work (UI, TUI, frontend),
//! Gentle Shell and then Codex for rigorous backend work (TDD, Rust, APIs), Antigravity (agy) for documentation and
//! quick searches. Only programs the host can actually start are suggested; when the ideal one is missing the next
//! one in that kind's order is used, and the reason says so.
use crate::assistant::actions::spawnable;
use crate::terminal::protocol::ProgramInfo;

/// What kind of work a task is, as far as its words tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Frontend, Backend, Docs, General }

/// A suggested program and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommendation {
    pub program: String,
    pub label: String,
    pub kind: Kind,
    pub reason: String,
    /// The ideal agent for this kind of work is not available, so the next one was picked.
    pub fallback: bool,
    /// The user named the program; nothing was recommended.
    pub chosen: bool,
}

const FRONTEND: &[&str] = &[
    "ui", "ux", "tui", "frontend", "front", "css", "html", "scss", "tailwind", "react", "vue", "svelte", "jsx", "tsx",
    "interfaz", "pantalla", "pantallas", "componente", "componentes", "diseno", "estilo", "estilos", "boton", "botones",
    "layout", "vista", "vistas", "ventana", "animacion", "animaciones", "visual", "web", "pagina", "menu", "tema",
    "interface", "screen", "component", "design", "style", "button", "page", "ratatui",
];
const BACKEND: &[&str] = &[
    "tdd", "test", "tests", "prueba", "pruebas", "rust", "cargo", "crate", "backend", "back", "api", "servidor",
    "server", "endpoint", "sql", "sqlite", "migracion", "concurrencia", "riguroso", "rigurosa", "parser", "tauri",
    "database", "refactor", "refactoriza", "unitarias", "integracion",
];
const DOCS: &[&str] = &[
    "doc", "docs", "documenta", "documentar", "documentacion", "readme", "busca", "buscar", "busqueda", "encuentra",
    "investiga", "investigar", "resume", "resumen", "explica", "explicar", "markdown", "search", "find", "research",
    "document", "documentation", "summarize", "donde",
];
/// Words that name the interface outright count twice: "una TUI en Rust con tests" is still TUI work.
const FRONTEND_STRONG: &[&str] = &["ui", "tui", "frontend", "interfaz", "interface"];
/// Phrases of more than one word.
const BACKEND_PHRASES: &[&str] = &["base de datos"];

fn order(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Frontend => &["claude", "opencode", "codex", "gentle-shell", "agy"],
        Kind::Backend => &["gentle-shell", "codex", "claude", "opencode", "agy"],
        Kind::Docs => &["agy", "claude", "opencode", "codex", "gentle-shell"],
        Kind::General => &["claude", "codex", "gentle-shell", "opencode", "agy"],
    }
}

fn ideal_label(id: &str) -> &'static str {
    match id {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "agy" => "Antigravity CLI",
        "gentle-shell" => "Gentle Shell",
        _ => "el agente ideal",
    }
}

/// Lower case with the Spanish accents folded, so "Diseño" and "diseno" are the same word.
pub(crate) fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).map(|c| match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        other => other,
    }).collect()
}

/// The kind with the most matching words. Ties go to the interface first (a TUI in Rust is still a TUI), then to
/// the backend (rigor over speed); documentation wins only on its own.
pub fn classify(task: &str) -> Kind {
    let text = fold(task);
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(w)).count();
    let front = count(FRONTEND) + count(FRONTEND_STRONG);
    let back = count(BACKEND) + BACKEND_PHRASES.iter().filter(|p| text.contains(*p)).count();
    let docs = count(DOCS);
    if front == 0 && back == 0 && docs == 0 { return Kind::General; }
    if front >= back && front >= docs { Kind::Frontend } else if back >= docs { Kind::Backend } else { Kind::Docs }
}

fn why(kind: Kind) -> &'static str {
    match kind {
        Kind::Frontend => "el encargo es de interfaz (UI, TUI o frontend)",
        Kind::Backend => "el encargo es de backend riguroso (TDD, Rust, API o pruebas)",
        Kind::Docs => "el encargo es de documentación o búsqueda rápida",
        Kind::General => "el encargo es general y no indica un tipo de trabajo concreto",
    }
}

/// The best program the host can start for this task, or `None` when it can start none.
pub fn recommend(task: &str, programs: &[ProgramInfo]) -> Option<Recommendation> {
    let kind = classify(task);
    let wanted = order(kind);
    let startable = |id: &str| programs.iter().find(|p| p.id == id && spawnable(p));
    let (position, program) = wanted.iter().enumerate().find_map(|(i, id)| startable(id).map(|p| (i, p)))
        // A program outside the known list (a new harness) is still better than nothing.
        .or_else(|| programs.iter().find(|p| spawnable(p)).map(|p| (wanted.len(), p)))?;
    let fallback = position > 0;
    let mut reason = format!("{}: {}", program.label, why(kind));
    if fallback { reason.push_str(&format!(" (el ideal, {}, no está disponible)", ideal_label(wanted[0]))); }
    Some(Recommendation { program: program.id.clone(), label: program.label.clone(), kind, reason, fallback, chosen: false })
}

/// Characters of a task named beside its recommendation: enough to tell two requests made at once apart.
pub const TITLE_CHARS: usize = 60;
/// Characters of the summary of the prompt a launch would send to the agent.
pub const SUMMARY_CHARS: usize = 200;

/// `task` on one line, at most `max` characters: a longer one is cut at the end of a word and closed with `…`.
pub fn brief(task: &str, max: usize) -> String {
    let line = task.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max { return line; }
    let kept = max.saturating_sub(1);
    let head: String = line.chars().take(kept).collect();
    // The cut fell inside a word: go back to the last whole one (one endless word is cut where it must).
    let inside_a_word = line.chars().nth(kept).is_some_and(|c| c != ' ');
    let whole = match head.rfind(' ') { Some(space) if inside_a_word => &head[..space], _ => head.as_str() };
    format!("{}…", whole.trim_end())
}

/// The user's program when they named one (it must be startable), otherwise the recommendation.
pub fn choose(explicit: &str, task: &str, programs: &[ProgramInfo]) -> Result<Recommendation, String> {
    let explicit = explicit.trim();
    if explicit.is_empty() {
        return recommend(task, programs).ok_or_else(|| crate::assistant::actions::launch::refuse_program("", programs));
    }
    let program = programs.iter().find(|p| p.id == explicit && spawnable(p))
        .ok_or_else(|| crate::assistant::actions::launch::refuse_program(explicit, programs))?;
    Ok(Recommendation {
        program: program.id.clone(), label: program.label.clone(), kind: classify(task),
        reason: format!("{}: lo elegiste tú", program.label), fallback: false, chosen: true,
    })
}
