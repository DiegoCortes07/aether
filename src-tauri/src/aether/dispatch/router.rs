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

/// Read an explicit instruction before falling back to keyword scoring. For implementation, only the direct
/// deliverable can make it interface work: mentions later in the brief do not change the task type.
fn explicit_kind(mut words: &[&str]) -> Option<Kind> {
    if let Some(rest) = words.strip_prefix(&["por", "favor"]) { words = rest; }
    if let Some(rest) = words.strip_prefix(&["please"]) { words = rest; }
    if let Some(rest) = words.strip_prefix(&["quiero", "que"]) { words = rest; }
    let (&verb, rest) = words.split_first()?;
    match verb {
        "implementa" | "implementar" | "implement" => {
            let rest = rest.strip_prefix(&["con", "tdd"]).or_else(|| rest.strip_prefix(&["with", "tdd"])).unwrap_or(rest);
            let object = rest.iter().copied().find(|w| !matches!(*w,
                "el" | "la" | "los" | "las" | "un" | "una" | "unos" | "unas" | "nuevo" | "nueva"
                | "nuevos" | "nuevas" | "a" | "an" | "the" | "new"));
            Some(if object.is_some_and(|w| FRONTEND.contains(&w)) { Kind::Frontend } else { Kind::Backend })
        }
        "refactoriza" | "refactorizar" | "refactor" => Some(Kind::Refactor),
        "documenta" | "documentar" | "document" | "resume" | "resumir" | "summarize" | "explica" | "explicar" | "explain" => Some(Kind::Docs),
        "revisa" | "revisar" | "review" | "juzga" | "juzgar" | "audita" | "auditar" | "audit" => Some(Kind::Review),
        "investiga" | "investigar" | "research" | "busca" | "buscar" | "search" | "find" | "encuentra" => {
            // A compound request that explicitly asks for a summary has that deliverable, not just a search.
            Some(if matches!(rest, ["y", "resume" | "documenta", ..] | ["and", "summarize" | "document", ..]) { Kind::Docs } else { Kind::Search })
        }
        _ => None,
    }
}

/// Explicit deliverables win. With no recognized instruction, score the words; ties go to interface, review,
/// refactor and backend before documentation or search.
pub fn classify(task: &str) -> Kind {
    let text = fold(task);
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if let Some(kind) = explicit_kind(&words) { return kind; }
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

/// One agent the launch choice offers for a task: its program, its label, what it is and why it stands where it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub program: String,
    pub label: String,
    pub description: &'static str,
    pub why: String,
}

/// What each agent is, in one line (docs/aether-agent-routing-decisions.md, "Agent chains per task").
pub fn describe(program: &str) -> &'static str {
    match program {
        "claude" => "agente de terminal de Anthropic; el primero en interfaz, documentación y búsquedas",
        "gentle-shell" => "arnés con subagentes por perfil y TDD; el primero en backend, refactors y revisión de diffs",
        "agy" => "agente de Google con Gemini; la tercera opción de todas las cadenas",
        "codex" => "agente de OpenAI (GPT-6); la cuarta opción",
        "opencode" => "agente abierto de varios proveedores; la última opción",
        _ => "un agente que el host de terminales puede iniciar",
    }
}

/// Every agent the host can start for `task`, best first: its kind's chain, then whatever else can start (a program the
/// user may still name). The first one is what `recommend` picks; each says why it stands there.
pub fn ranked(task: &str, programs: &[ProgramInfo]) -> Vec<Ranked> {
    let kind = classify(task);
    let wanted = order(kind);
    let agents: Vec<&ProgramInfo> = programs.iter().filter(|p| spawnable(p)).collect();
    let in_chain = wanted.iter().filter_map(|id| agents.iter().find(|p| p.id == *id).copied());
    let outside = agents.iter().filter(|p| !wanted.contains(&p.id.as_str())).copied();
    let mut first: Option<String> = None;
    in_chain.chain(outside).enumerate().map(|(i, p)| {
        let why = match (i, wanted.iter().position(|id| *id == p.id)) {
            (0, Some(0)) => why(kind).to_owned(),
            (0, _) => format!("{} (el ideal, {}, no está disponible)", why(kind), ideal_label(wanted[0])),
            (n, Some(_)) => format!("opción {} para este encargo: {} va antes porque {}", n + 1, first.as_deref().unwrap_or_default(), why(kind)),
            (_, None) => "no está en la cadena de este tipo de encargo; se ofrece por si prefieres usarlo".to_owned(),
        };
        if i == 0 { first = Some(p.label.clone()); }
        Ranked { program: p.id.clone(), label: p.label.clone(), description: describe(&p.id), why }
    }).collect()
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
