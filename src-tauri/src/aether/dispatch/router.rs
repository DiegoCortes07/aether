//! Which agent fits a task. Pure: the task text and the programs the host reports go in, a suggestion comes out.
//! The user always has the last word (ADR-02: "el usuario elige y Aether sugiere").
//!
//! The chains are the ones decided on 2026-11-23 (docs/aether-agent-routing-decisions.md): Gentle Shell and Claude
//! Code always come first (which of the two depends on the kind of work), Antigravity (agy) is third, Codex is fourth
//! and OpenCode is last. Only programs the host can actually start are suggested; when the ideal one is missing the
//! next one in that kind's chain is used, and the reason says so.
//!
//! "Available" here means the program can be started (`spawnable`), not that its subscription is active; whether the
//! router should also look at the remaining quota is an open question (see docs/aether-dispatch.md).
use crate::assistant::actions::spawnable;
use crate::terminal::protocol::ProgramInfo;

/// What kind of work a task is, as far as its words tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Frontend, Backend, Refactor, Docs, Search, Review, General }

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
    "database", "unitarias", "integracion",
];
const REFACTOR: &[&str] = &["refactor", "refactoriza", "refactorizar", "refactorizacion", "refactorizaciones"];
const REVIEW: &[&str] = &["revisa", "revisar", "revision", "review", "diff", "juzga", "juzgar", "audita", "auditar", "auditoria"];
const DOCS: &[&str] = &[
    "doc", "docs", "documenta", "documentar", "documentacion", "readme", "resume", "resumen", "explica", "explicar",
    "markdown", "document", "documentation", "summarize", "presentacion", "presentaciones", "slides", "deck", "pptx",
];
const SEARCH: &[&str] = &[
    "busca", "buscar", "busqueda", "encuentra", "investiga", "investigar", "search", "find", "research", "donde",
];
/// Words that name the interface outright count twice: "una TUI en Rust con tests" is still TUI work.
const FRONTEND_STRONG: &[&str] = &["ui", "tui", "frontend", "interfaz", "interface"];
/// Words that ask for a review count twice too: "revisa los tests del backend" is a review, not backend work.
const REVIEW_STRONG: &[&str] = &["revisa", "revisar", "revision", "review", "diff", "juzga", "juzgar"];
/// Phrases of more than one word.
const BACKEND_PHRASES: &[&str] = &["base de datos"];

/// The chain of each kind, best first (docs/aether-agent-routing-decisions.md, "Agent chains per task"). Gentle Shell
/// and Claude Code come first, Codex fourth and OpenCode last; the chains of documentation, quick search and review
/// stop where the decision stops (a program outside the chain is only used when nothing in it can start).
fn order(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Frontend => &["claude", "gentle-shell", "agy", "codex", "opencode"],
        Kind::Backend | Kind::Refactor => &["gentle-shell", "claude", "agy", "codex", "opencode"],
        Kind::Docs => &["claude", "gentle-shell", "agy", "codex"],
        Kind::Search => &["claude", "agy"],
        Kind::Review => &["gentle-shell", "claude", "agy", "codex"],
        // Not in the decision table: the same rules (Claude first, Gentle Shell second, Codex fourth, OpenCode last).
        Kind::General => &["claude", "gentle-shell", "agy", "codex", "opencode"],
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

/// The kind with the most matching words. Ties go to the interface first (a TUI in Rust is still a TUI), then to a
/// review, a refactor and the backend (rigor over speed); documentation and search win only on their own.
pub fn classify(task: &str) -> Kind {
    let text = fold(task);
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(w)).count();
    let back = count(BACKEND) + BACKEND_PHRASES.iter().filter(|p| text.contains(*p)).count();
    // Declaration order is the tie-break order. `max_by_key` keeps the last maximum, so it scans the list reversed.
    let scores = [
        (Kind::Frontend, count(FRONTEND) + count(FRONTEND_STRONG)),
        (Kind::Review, count(REVIEW) + count(REVIEW_STRONG)),
        (Kind::Refactor, count(REFACTOR)),
        (Kind::Backend, back),
        (Kind::Docs, count(DOCS)),
        (Kind::Search, count(SEARCH)),
    ];
    match scores.iter().rev().max_by_key(|(_, n)| *n) {
        Some((kind, n)) if *n > 0 => *kind,
        _ => Kind::General,
    }
}

fn why(kind: Kind) -> &'static str {
    match kind {
        Kind::Frontend => "el encargo es de interfaz (UI, TUI o frontend)",
        Kind::Backend => "el encargo es de backend riguroso (TDD, Rust, API o pruebas)",
        Kind::Refactor => "el encargo es un refactor grande",
        Kind::Docs => "el encargo es de documentación o presentaciones",
        Kind::Search => "el encargo es una búsqueda rápida",
        Kind::Review => "el encargo es revisar un diff",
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
