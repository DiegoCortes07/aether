//! Which agent fits a task. Pure: the task text and what the machine has (`ranking::Means`) go in, a suggestion comes out.
//! The user always has the last word (ADR-02: "el usuario elige y Aether sugiere").
//!
//! The words of the task say what kind of work it is; the agents are then compared by the public results of the model each
//! would use for it and by the quota they have left (`ranking`). The chains decided on 2026-11-23
//! (docs/aether-agent-routing-decisions.md) are the user's order of agents and settle what the results leave nearly even.
//! Only programs the host can actually start are suggested; when the best one is missing the next one is used, and the
//! reason says so.
use super::models;
use super::ranking::{self, Means, Pick};
use crate::assistant::actions::spawnable;
use crate::terminal::protocol::ProgramInfo;

/// What kind of work a task is, as far as its words tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Frontend, Backend, Refactor, Docs, Search, Review, General }

/// A suggested program and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    pub program: String,
    pub label: String,
    pub kind: Kind,
    pub reason: String,
    /// The ideal agent for this kind of work is not available, so the next one was picked.
    pub fallback: bool,
    /// The user named the program; nothing was recommended.
    pub chosen: bool,
    /// The best answers to the task, at most `ranking::TOP`: across every agent or, when the user named the program, the
    /// best of that one.
    pub top: Vec<Pick>,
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

/// The user's order of agents for each kind of work (docs/aether-agent-routing-decisions.md, «Orden de desempate»): what
/// settles a near tie in the ranking. Gentle Shell and Claude Code come first, Codex fourth and OpenCode last.
pub(super) fn order(kind: Kind) -> &'static [&'static str] {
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

/// The best agent of every one AETHER knows, whether this machine can start it or not.
fn ideal(kind: Kind, role: models::Role, means: &Means) -> Option<Pick> {
    let missing = order(kind).iter().filter(|id| !means.programs.iter().any(|p| p.id == **id))
        .map(|id| ProgramInfo { id: (*id).to_owned(), label: ideal_label(id).to_owned(), available: false, can_resume: false });
    let known: Vec<ProgramInfo> = means.programs.iter().cloned().chain(missing).filter(|p| spawnable(&ProgramInfo { available: true, ..p.clone() })).collect();
    ranking::rank(kind, role, known.iter(), means).into_iter().next()
}

/// The best agents the host can start for this task, the first one ahead, or `None` when it can start none.
pub fn recommend(task: &str, means: &Means) -> Option<Recommendation> {
    let kind = classify(task);
    let role = models::role(task, kind);
    let ranked = ranking::rank(kind, role, means.programs.iter().filter(|p| spawnable(p)), means);
    let best = ranked.first()?;
    let missing = ideal(kind, role, means).filter(|ideal| ideal.program != best.program);
    let name = if best.name.is_empty() { String::new() } else { format!("{}, ", best.name) };
    let mut reason = format!("{}: {}; {name}{}", best.label, why(kind), best.why);
    if let Some(ideal) = &missing { reason.push_str(&format!(" (el ideal, {}, no está disponible)", ideal_label(&ideal.program))); }
    Some(Recommendation { program: best.program.clone(), label: best.label.clone(), kind, reason, fallback: missing.is_some(), chosen: false, top: ranking::top(&ranked) })
}

/// One agent the launch choice offers for a task: its program, its label, what it is and why it stands where it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub program: String,
    pub label: String,
    pub description: &'static str,
    pub why: String,
}

/// What each agent is, in one line.
pub fn describe(program: &str) -> &'static str {
    match program {
        "claude" => "agente de terminal de Anthropic",
        "gentle-shell" => "arnés con subagentes por perfil y TDD",
        "agy" => "agente de Google con Gemini",
        "codex" => "agente de OpenAI",
        "opencode" => "agente abierto de varios proveedores",
        _ => "un agente que el host de terminales puede iniciar",
    }
}

/// Every agent the host can start for `task`, best first, each with its best model for it. The first one is what
/// `recommend` picks; each says why it stands there.
pub fn ranked(task: &str, means: &Means) -> Vec<Ranked> {
    let kind = classify(task);
    let mut out: Vec<Ranked> = Vec::new();
    for pick in ranking::rank(kind, models::role(task, kind), means.programs.iter().filter(|p| spawnable(p)), means) {
        if out.iter().any(|r| r.program == pick.program) { continue; }
        let place = if out.is_empty() { why(kind).to_owned() } else { format!("opción {} para este encargo", out.len() + 1) };
        let name = if pick.name.is_empty() { String::new() } else { format!("{}, ", pick.name) };
        out.push(Ranked { description: describe(&pick.program), why: format!("{place}; {name}{}", pick.why), program: pick.program, label: pick.label });
    }
    out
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

/// Maps user/model aliases and labels («Claude Code», «claude-code», «Gentle Shell», «Antigravity CLI») to canonical program ids.
fn canonical_program_alias(raw: &str) -> &str {
    match raw {
        "claude" | "claude code" | "claude-code" | "claude_code" | "claudecode" => "claude",
        "gentle-shell" | "gentle shell" | "gentle_shell" | "gentleshell" | "pi" => "gentle-shell",
        "agy" | "antigravity" | "antigravity cli" | "antigravity-cli" | "antigravity_cli" => "agy",
        "codex" | "codex cli" | "codex-cli" | "codex_cli" => "codex",
        "opencode" | "open code" | "open-code" | "open_code" => "opencode",
        other => other,
    }
}

/// The user's program when they named one (it must be startable), otherwise the recommendation.
pub fn choose(explicit: &str, task: &str, means: &Means) -> Result<Recommendation, String> {
    let explicit = explicit.trim();
    let programs = &means.programs;
    if explicit.is_empty() {
        return recommend(task, means).ok_or_else(|| crate::assistant::actions::launch::refuse_program("", programs));
    }
    let lowered = explicit.to_lowercase();
    let canonical = canonical_program_alias(&lowered);
    let program = programs.iter()
        .find(|p| (p.id == canonical || p.id.eq_ignore_ascii_case(explicit) || p.label.eq_ignore_ascii_case(explicit)) && spawnable(p))
        .ok_or_else(|| crate::assistant::actions::launch::refuse_program(canonical, programs))?;
    let kind = classify(task);
    Ok(Recommendation {
        program: program.id.clone(), label: program.label.clone(), kind,
        reason: format!("{}: lo elegiste tú", program.label), fallback: false, chosen: true,
        top: ranking::top_of(program, models::role(task, kind), means),
    })
}
