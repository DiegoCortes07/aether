//! The read-only calls a turn runs before its first model step (odd/tasks/aether-haiku-latency-live-detection.md S6).
//!
//! Every model step is a whole model call; a step spent only asking for the file the user named, or for the git state
//! every agent question needs, costs the user seconds for what Radar can tell from the question itself. These seeds go
//! through the same dispatch as the model's own calls (guards, masking, audit, sources), only inside a resolved code
//! target, and their results reach the first step as if the model had asked for them. They are a head start, never the
//! limit: the model still asks for whatever else it needs.
use super::{Call, CodeTarget, TurnTarget, Via};
use crate::model::{Agent, AgentEvent};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Files read for a question that names them; searches for one that names distinctive things but no file.
const MAX_FILES: usize = 3;
const MAX_SEARCHES: usize = 2;
/// Hard wall-clock budget for speculative pre-turn prefetch so it never adds >350 ms to TTFT.
pub(super) const PREFETCH_BUDGET_MS: u64 = 350;
/// Cap total prefetched `<tool_results>` bytes so speculative reads never bloat step-1 prompts.
pub(super) const PREFETCH_MAX_BYTES: usize = 16 * 1024;
const PREFETCH_CAP_NOTE: &str = "\n…[prefetch cap]\n";
/// File kinds a question names when it means a file of the project.
const EXTENSIONS: [&str; 33] = ["rs", "toml", "md", "json", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "yml", "yaml", "lock", "txt", "css",
    "scss", "html", "sh", "ps1", "vue", "svelte", "java", "kt", "c", "h", "cpp", "cs", "rb", "php", "swift", "sql"];

/// The words of `user` with the punctuation around a name taken off (`src-tauri/Cargo.toml?` → `src-tauri/Cargo.toml`).
fn words(user: &str) -> impl Iterator<Item = &str> {
    user.split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | '«' | '»' | '(' | ')' | ',' | ';' | '¿' | '?' | '¡' | '!'))
        .map(|w| w.trim_matches(|c: char| matches!(c, '.' | ':' | '[' | ']' | '{' | '}')))
        .filter(|w| !w.is_empty())
}

/// A relative file path the question names, as written (`/` or `\`, a known extension, no way out of the folder).
fn file_word(word: &str) -> Option<String> {
    let path = word.replace('\\', "/");
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    let relative = !path.starts_with('/') && !path.contains(':') && !path.split('/').any(|part| part == "..");
    (EXTENSIONS.contains(&ext.as_str()) && relative && path.len() <= 200).then_some(path)
}

fn names_local_file_or_worktree(user: &str) -> bool {
    words(user).any(|word| file_word(word).is_some() || word.eq_ignore_ascii_case("worktree"))
}

fn explicit_git_source(user: &str) -> bool {
    let lower = super::investigation_intent::fold(user);
    words(&lower).any(|w| matches!(
        w,
        "worktree" | "worktrees" | "rama" | "ramas" | "commit" | "commits" | "git" | "diff" | "branch" | "branches" | "unpushed"
    )) || [
        "cambios locales", "cambios sin subir", "cambios sin commitear", "sin commitear",
        "sin confirmar", "sin fusionar", "estado del repo", "estado del repositorio",
    ].iter().any(|p| lower.contains(p))
}

/// Pure PC performance/resource/heavy-process query on this local machine (never cloud VMs or Engram memory).
pub(super) fn asks_about_pc(user: &str) -> bool {
    if super::compute::auto::guide::named(user) { return false; }
    let folded = super::investigation_intent::fold(user);
    let tokens: Vec<&str> = words(&folded).collect();
    if tokens.iter().any(|w| matches!(*w, "engram" | "memory_search" | "memory_context" | "memory_status")) {
        return false;
    }
    const STRONG: [&str; 44] = [
        "rendimiento de mi pc", "rendimiento del pc", "rendimiento de la pc", "rendimiento de este pc",
        "rendimiento de la computadora", "rendimiento del equipo", "rendimiento del ordenador",
        "rendimiento del sistema", "rendimiento pc",
        "uso de mi pc", "uso del pc", "uso de la pc", "uso de este pc",
        "uso de cpu", "uso del cpu", "uso de la cpu", "uso de procesador", "uso del procesador",
        "uso de ram", "uso de la ram", "uso de memoria", "uso de disco", "uso del disco",
        "como va mi pc", "como esta mi pc", "estado de mi pc", "estado del pc", "estado de este pc",
        "mi pc esta lent", "mi pc va lent", "va lento mi pc", "pc lento", "pc lenta",
        "computadora lenta", "equipo lento",
        "procesos pesados", "procesos del pc", "procesos en mi pc", "procesos de mi pc",
        "pc performance", "system performance", "cpu usage", "ram usage", "memory usage",
    ];
    if STRONG.iter().any(|p| folded.contains(p)) { return true; }
    if ["disk usage", "how is my pc", "is my pc slow", "mas memoria", "mas cpu", "mas ram", "mas procesador",
        "gastando memoria", "gastando cpu", "gastando ram", "consume mucha ram", "consume mucha memoria",
        "consume mucho cpu", "consume mucho procesador"].iter().any(|p| folded.contains(p)) {
        return !asks_how(user);
    }
    let has_metric = tokens.iter().any(|w| matches!(*w,
        "cpu" | "ram" | "procesador" | "rendimiento" | "disco" | "discos" | "memoria" | "performance"));
    if !has_metric { return false; }
    let names_host = tokens.iter().any(|w| matches!(*w, "pc" | "computador" | "computadora" | "ordenador" | "equipo"));
    if names_host { return true; }
    if asks_how(user) || names_local_file_or_worktree(user) || explicit_git_source(user) { return false; }
    if tokens.iter().any(|w| matches!(*w, "proyecto" | "project" | "repo" | "repositorio" | "codigo" | "funcion" | "algoritmo")) {
        return false;
    }
    tokens.iter().any(|w| matches!(*w,
        "procesos" | "lento" | "lenta" | "trabado" | "trabada" | "saturado" | "saturada"
        | "consume" | "consumiendo" | "consumo" | "gasta" | "gastando"
        | "espacio" | "libre" | "libres" | "lleno" | "llena" | "cuanta" | "cuanto" | "porcentaje"))
}

fn has_distinctive_anchor(user: &str) -> bool {
    words(user).any(|w| name_word(w).is_some())
        || user.split('`').skip(1).step_by(2).any(|piece| is_anchor_token(piece.trim()))
}

/// Distinctive natural-language topic words in a how-it-works question (e.g. "carrito", "autenticacion", "router"),
/// excluding generic question words like "este proyecto" or "repositorio".
fn how_topics(user: &str) -> Vec<String> {
    const EXTRA_GENERIC: [&str; 36] = [
        "que", "los", "las", "del", "por", "con", "una", "uno", "sus", "para", "este", "esta", "esto",
        "ese", "esa", "eso", "mas", "sin", "hay", "son", "ser", "fue", "ver", "uso", "usa", "the", "and", "for",
        "cosa", "cosas", "repositorio", "repo", "codigo", "archivo", "carpeta", "aplicacion",
    ];
    let folded = super::investigation_intent::fold(user);
    let mut topics: Vec<String> = words(&folded)
        .filter(|w| w.chars().count() >= 4
            && !NOT_TOPICS.contains(w)
            && !EXTRA_GENERIC.contains(w)
            && !w.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .collect();
    topics.sort_unstable();
    topics.dedup();
    topics
}

fn has_how_topic(user: &str) -> bool { !how_topics(user).is_empty() }

/// A source the user named explicitly, not a guess from words like “project” or “agent”.
/// Explicit web searches mentioning a CLI product («busca en internet qué trae Claude») skip
/// agent prefetch so automatic local reads do not taint outgoing web calls.
pub(super) fn explicit_source(user: &str) -> bool {
    if names_local_file_or_worktree(user) { return true; }
    if super::research::is_explicit_web_turn(user) { return false; }
    asks_about_pc(user)
        || (asks_about_an_agent(user) && named_harness(user).is_some())
        || explicit_git_source(user)
        || (asks_how(user) && (has_distinctive_anchor(user) || has_how_topic(user)))
}

/// Identifies `(source, session_id)` for a `session_read` prefetch seed so the caller can
/// short-circuit duplicate `session_read` calls for the same session after a miss.
#[allow(dead_code)]
pub(super) fn session_read_key(call: &Call) -> Option<(&str, &str)> {
    if call.tool != "session_read" { return None; }
    let id = call.args["sessionId"].as_str().filter(|s| !s.is_empty())?;
    let source = call.args["source"].as_str().filter(|s| !s.is_empty()).unwrap_or("pi");
    Some((source, id))
}

/// Detects a missing-session response from `session_read` so repeated speculative reads for
/// the same unpersisted/synthetic session are skipped in the current turn.
#[allow(dead_code)]
pub(super) fn is_session_miss(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("session not found")
        || lower.contains("transcript not found")
        || lower.contains("no se encontró la sesión")
        || lower.contains("no se encontro la sesion")
        || lower.contains("sesión no encontrada")
        || lower.contains("sesion no encontrada")
        || (lower.contains("\"error\"") && lower.contains("not found"))
}

/// Head-preserving UTF-8-safe byte cap for prefetched `[0.n]` envelopes.
/// Preserving the head keeps multi-page continuations (e.g. paged README reads) intact within the 16 KiB budget.
#[allow(dead_code)]
pub(super) fn clip_prefetch_envelope(envelope: &str, remaining: usize) -> (String, bool) {
    if envelope.len() <= remaining {
        return (envelope.to_owned(), false);
    }
    if remaining == 0 {
        return (String::new(), true);
    }
    if remaining <= PREFETCH_CAP_NOTE.len() {
        let cut = envelope.floor_char_boundary(remaining);
        return (envelope[..cut].to_owned(), true);
    }
    let keep = envelope.floor_char_boundary(remaining - PREFETCH_CAP_NOTE.len());
    (format!("{}{PREFETCH_CAP_NOTE}", &envelope[..keep]), true)
}

/// Compact RAM-backed git summary line when `ProjectState` already has a fresh observation for `folder`,
/// allowing pure git status prefetch to avoid spawning a `git` subprocess.
#[allow(dead_code)]
pub(super) fn ram_git_status_summary(
    project_state: &super::project_state::ProjectState,
    folder: &Path,
    saved_roots: &[String],
) -> Option<String> {
    let key = folder.to_string_lossy();
    let git = project_state.cached_git_summary(&key, saved_roots).filter(|g| !g.stale)?;
    let limited = if git.status_limited { " (status_limited=true)" } else { "" };
    Some(format!(
        "branch: {} · last commit: {} · observed_change_entries: {}{limited} [fresh RAM cache, non-live]",
        crate::assistant::clean(&git.branch, 64),
        crate::assistant::clean(&git.commit, 120),
        git.observed_change_entries,
    ))
}

/// A name worth searching for: an identifier, a binary or a flag (`aether-observer`, `--terminal-host`, `crate-type`),
/// never a plain word.
fn name_word(word: &str) -> Option<&str> {
    let name = word.trim_start_matches('-');
    let distinctive = name.contains(['-', '_']) && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    (distinctive && (6..=60).contains(&name.chars().count()) && file_word(word).is_none()).then_some(word)
}

/// Searches a how-it-works question gets from the README's own names for it.
const MAX_ANCHORS: usize = 4;
/// Words of such a question that name no topic of the project.
const NOT_TOPICS: [&str; 60] = [
    "funciona", "funcionan", "funcionar", "implementado", "implementada", "implementa", "explícame", "explicame", "explica", "detalle",
    "asistente", "acciones", "proyecto", "aether", "están", "estan", "cómo", "como", "sistema",
    "respuesta", "respuestas", "construye", "aplica", "ejecuta", "internamente", "intenta", "herramientas",
    "nativas", "sobre", "puede", "pueden", "puedes", "podrias", "podrías", "dime", "decirme",
    "donde", "dónde", "entre", "desde", "hasta", "cuál", "cuáles",
    "cuales", "quién", "quien", "todos", "todas", "hacer", "tiene", "tienen", "motor",
    "cuéntame", "cuentame", "mantiene", "guarda", "usamos", "ahora", "mismo", "aqui",
];

/// Blocks of `readme` that match at least one topic stem of `user`, ordered by distinct matching stems (most relevant first).
fn ranked_readme_blocks<'a>(user: &str, readme: &'a str) -> Vec<(usize, Vec<&'a str>)> {
    let lower = user.to_lowercase();
    let mut stems: Vec<String> = words(&lower).filter(|w| w.chars().count() >= 5 && !NOT_TOPICS.contains(w)).map(|w| w.chars().take(5).collect()).collect();
    stems.sort();
    stems.dedup();
    if stems.is_empty() { return Vec::new(); }
    let lines: Vec<&str> = readme.lines().collect();
    let mut blocks: Vec<(usize, usize, Vec<&str>)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].to_lowercase();
        let hits = stems.iter().filter(|s| line.contains(s.as_str())).count();
        if hits == 0 { i += 1; continue; }
        // The line and the bullets nested under it.
        let indent = lines[i].len() - lines[i].trim_start().len();
        let mut end = i + 1;
        while end < lines.len() && !lines[end].trim().is_empty() && lines[end].len() - lines[end].trim_start().len() > indent { end += 1; }
        let block = lines[i..end].to_vec();
        let block_lower = block.join("\n").to_lowercase();
        let score = stems.iter().filter(|s| block_lower.contains(s.as_str())).count();
        blocks.push((score, i, block));
        i = end.max(i + 1);
    }
    blocks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    blocks.into_iter().map(|(score, _, block)| (score, block)).collect()
}

/// A backtick token worth searching as a code anchor (constants like `AUTORIZO PELIGRO`, identifiers like
/// `action_audit_log`, dotfiles like `.env`), excluding shell commands (`npm install -g`, `aether --help`) and HTTP codes (`E404`).
fn is_anchor_token(name: &str) -> bool {
    let len = name.chars().count();
    if name.contains('%') || name.contains(['\\', '/']) { return false; }
    if name.starts_with('.') && len >= 4 && !name.contains(' ') { return true; }
    if !(4..=60).contains(&len) { return false; }
    if name.len() == 4 && name.starts_with('E') && name[1..].bytes().all(|b| b.is_ascii_digit()) { return false; }
    if name.contains(' ') {
        // Multi-word anchors must be ALL-CAPS phrases (e.g. `AUTORIZO PELIGRO`), never CLI commands like `npm install -g`.
        return name.split_whitespace().all(|w| w.chars().all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_'));
    }
    true
}

/// The names the README gives, in backticks, in the blocks about what `user` asks (a line that names one of its topics and
/// the bullet lines under it): `AUTORIZO PELIGRO`, `action_audit_log`, `.git-credentials` for «frenos, permisos y
/// auditoría». Topics match by their first five letters, so «auditoría» finds «auditoría» and «audit».
pub(super) fn anchors(user: &str, readme: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, block) in ranked_readme_blocks(user, readme) {
        for line in block {
            for (k, piece) in line.split('`').enumerate() {
                let name = piece.trim();
                if k % 2 == 1 && is_anchor_token(name) && !out.iter().any(|o| o == name) {
                    out.push(name.to_owned());
                }
            }
        }
    }
    out
}

/// Existing relative project files named in backticks inside the top matching README blocks (e.g. `scripts/verify.mjs`).
fn anchor_files(user: &str, readme: &str, folder: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, block) in ranked_readme_blocks(user, readme) {
        for line in block {
            for (k, piece) in line.split('`').enumerate() {
                if k % 2 != 1 { continue; }
                let token = piece.trim();
                if let Some(rel) = file_word(token).filter(|p| folder.join(p).is_file()) {
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(&rel)) {
                        out.push(rel);
                        if out.len() >= 2 { return out; }
                    }
                }
            }
        }
    }
    out
}

/// Implementation code files whose filename stem tokens match a distinctive topic word in a how-it-works question
/// (for example `assistant_agy.rs` when the question asks how `agy` is invoked). Skips test files and generic stems.
fn topic_code_files(user: &str, folder: &Path) -> Vec<String> {
    const FILLER: [&str; 31] = [
        "que", "qué", "los", "las", "del", "por", "con", "una", "uno", "sus", "para", "este", "esta", "esto",
        "ese", "esa", "eso", "más", "mas", "sin", "hay", "son", "ser", "fue", "ver", "uso", "usa", "pie",
        "the", "and", "for",
    ];
    const GENERIC_STEM: [&str; 16] = [
        "lib", "main", "mod", "index", "app", "src", "util", "utils", "common", "types", "error", "errors",
        "config", "state", "data", "test",
    ];
    let lower = user.to_lowercase();
    let mut topics: Vec<&str> = words(&lower)
        .filter(|w| w.chars().count() >= 3 && !NOT_TOPICS.contains(w) && !FILLER.contains(w) && !GENERIC_STEM.contains(w))
        .collect();
    topics.sort_unstable();
    topics.dedup();
    if topics.is_empty() { return Vec::new(); }
    let mut hits: Vec<(usize, usize, u64, String)> = Vec::new();
    walk_source_entries(folder, |entry| {
        if !is_code(entry.rel) { return; }
        let low_rel = entry.rel.to_ascii_lowercase();
        let low_name = entry.file_name.to_ascii_lowercase();
        let stem = low_name.rsplit_once('.').map_or(low_name.as_str(), |(s, _)| s);
        if stem == "tests" || stem.ends_with("_tests") || stem.ends_with("_test") || stem.ends_with(".test")
            || low_rel.contains("/tests/") || low_rel.starts_with("tests/")
        {
            return;
        }
        let tokens: Vec<&str> = stem.split(['_', '-']).filter(|t| t.len() >= 3 && !GENERIC_STEM.contains(t)).collect();
        let score = topics.iter().filter(|t| {
            tokens.iter().any(|tok| *tok == **t || (tok.len() >= 5 && t.starts_with(tok)))
        }).count();
        if score > 0 {
            let Some(modified) = (entry.resolve)() else { return };
            let depth = entry.rel.matches('/').count();
            hits.push((score, depth, modified, entry.rel.to_owned()));
        }
    });
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)).then_with(|| b.2.cmp(&a.2)).then_with(|| a.3.cmp(&b.3)));
    hits.into_iter().take(2).map(|(_, _, _, rel)| rel).collect()
}

/// Among `candidates`, the one folder where AETHER's terminal host runs a live agent, for a question about an agent;
/// none when no candidate or more than one has one (S10).
pub(super) fn hosted_choice(user: &str, candidates: &[std::path::PathBuf], sessions: &[crate::terminal::protocol::SessionInfo]) -> Option<std::path::PathBuf> {
    if !asks_about_an_agent(user) { return None; }
    let live: Vec<String> = sessions.iter().filter(|s| s.alive && s.program != crate::terminal::console::PROGRAM_SHELL).map(|s| crate::claude_origin::project_key(&s.cwd)).collect();
    let mut hosting = candidates.iter().filter(|c| live.contains(&crate::claude_origin::project_key(&c.to_string_lossy())));
    let one = hosting.next()?;
    hosting.next().is_none().then(|| one.clone())
}

/// For a question about an agent, the screen of the live agent AETHER's terminal host runs in the question's folder
/// (S9): what it shows now, and whether it waits on the user (a permission prompt that no event reports).
pub(super) fn terminal_seed(user: &str, target: &TurnTarget, sessions: &[crate::terminal::protocol::SessionInfo]) -> Option<Call> {
    terminal_seeds(user, target, sessions, true).into_iter().next()
}

/// `terminal_seed`, and when the turn found no session of that agent to read (`have_session` false: an Antigravity
/// conversation names its folder only once agy writes its history, S10), the files of the folder changed since the
/// terminal started, ranked as an agent's own (task list, code, the rest): what it wrote, known from the host instead.
pub(super) fn terminal_seeds(user: &str, target: &TurnTarget, sessions: &[crate::terminal::protocol::SessionInfo], have_session: bool) -> Vec<Call> {
    let CodeTarget::Resolved { target: folder, .. } = &target.target else { return Vec::new() };
    if !asks_about_an_agent(user) { return Vec::new(); }
    let key = crate::claude_origin::project_key(&folder.to_string_lossy());
    let Some(hosted) = sessions.iter().filter(|s| s.alive && s.program != crate::terminal::console::PROGRAM_SHELL && crate::claude_origin::project_key(&s.cwd) == key)
        .max_by_key(|s| s.started_ms) else { return Vec::new() };
    let mut out = vec![Call { tool: "terminal_agents".into(), args: json!({"target": format!("t-{}", hosted.id), "lines": 30}) }];
    if !have_session {
        let root = folder.to_string_lossy().into_owned();
        let named: Vec<String> = words(user).filter_map(file_word).collect();
        out.extend(ranked(folder, changed_since(folder, hosted.started_ms)).into_iter().filter(|p| !named.iter().any(|n| n.eq_ignore_ascii_case(p))).take(MAX_TOUCHED)
            .map(|path| Call { tool: "read_file".into(), args: json!({"folder": root, "path": path}) }));
    }
    out
}

/// Paths still there, a task list first, then code, then the rest, the newest first within each.
fn ranked(folder: &Path, mut seen: Vec<(String, u64)>) -> Vec<String> {
    seen.retain(|(p, _)| folder.join(p).is_file());
    seen.sort_by_key(|(p, ts)| (!is_task_list(p), !is_code(p), std::cmp::Reverse(*ts)));
    seen.into_iter().map(|(p, _)| p).collect()
}

/// A question about how something works or is built, or an explicit request for depth.
pub(super) fn asks_how(user: &str) -> bool {
    let lower = user.to_lowercase();
    [
        "cómo funciona", "como funciona", "cómo está implementad", "como esta implementad",
        "cómo se implementa", "cómo se hace", "cómo invoca", "como invoca",
        "cómo construye", "como construye", "cómo maneja", "como maneja",
        "cómo mantiene", "como mantiene", "cómo guarda", "como guarda", "cómo persiste", "como persiste",
        "qué base de datos", "que base de datos", "qué db", "que db",
        "qué tecnología", "que tecnologia", "qué stack", "que stack",
        "cuéntame qué base", "cuentame que base", "cuéntame cómo", "cuentame como",
        "internamente", "explícame", "explicame", "en detalle", "a fondo",
    ].iter().any(|p| lower.contains(p))
}

/// Too short to be a question about the project (a greeting, a thanks, a yes).
fn greeting(user: &str) -> bool { words(user).count() < 4 }

fn asks_why(user: &str) -> bool {
    let lower = user.to_lowercase();
    lower.contains("por qué") || lower.contains("por que") || lower.contains("porqué") || lower.contains(" why")
}

/// About worktrees, branches or pending integration across fronts.
fn asks_about_worktrees(user: &str) -> bool {
    let lower = user.to_lowercase();
    let hit = words(&lower).any(|w| matches!(w, "worktree" | "worktrees" | "ramas" | "integrar" | "pendiente" | "pendientes"));
    hit
}

/// Directly asks about Git branch, local changes or recent commits (e.g. «¿En qué rama estamos y cuáles fueron los últimos commits?»).
fn asks_about_git(user: &str) -> bool {
    asks_about_worktrees(user) || explicit_git_source(user)
}

/// Harness explicitly named in `user`, when exactly one harness is named (e.g. «gentle shell» -> `"pi"`).
fn named_harness(user: &str) -> Option<&'static str> {
    let lower = user.to_lowercase();
    let tokens: Vec<&str> = words(&lower).collect();
    let mut found: Option<&'static str> = None;
    for source in ["pi", "claude", "codex", "agy", "opencode"] {
        let hit = super::thread::harness_words(source).iter().any(|name| {
            if name.contains(' ') { lower.contains(name) } else { tokens.contains(name) }
        });
        if hit {
            if found.is_some() { return None; }
            found = Some(source);
        }
    }
    found
}

/// About an agent's work: what it does, why, how, how much is left.
/// Accepts Spanish forms with or without accents and explicit harness names («gentle shell», «claude», etc.),
/// while keeping how-it-works code questions («¿Cómo invoca AETHER al motor agy internamente...?») out of agent mode.
pub(super) fn asks_about_an_agent(user: &str) -> bool {
    let lower = user.to_lowercase();
    let names_agent = words(&lower).any(|w| matches!(w, "agente" | "agentes" | "agent" | "agents"));
    let live_activity = [
        "está haciendo", "esta haciendo", "lo está ejecutando", "lo esta ejecutando",
        "le falta", "está trabajando", "esta trabajando", "en qué está", "en que esta",
        "cómo va", "como va",
    ];
    let other_agent = ["qué hizo", "que hizo", "qué hace", "que hace"];
    let has_live = live_activity.iter().any(|p| lower.contains(p));
    // PC performance queries like «¿cómo va el uso de mi PC?» contain «como va» but are never about agents.
    if asks_about_pc(user) && !names_agent && named_harness(user).is_none() { return false; }
    if asks_how(user) && !names_agent && !has_live { return false; }
    names_agent
        || named_harness(user).is_some()
        || has_live
        || other_agent.iter().chain(TOUCHES.iter()).any(|p| lower.contains(p))
}

/// What a question says when it asks which files an agent changes: «¿qué archivo está tocando?», «¿qué modificó?».
const TOUCHES: [&str; 8] = ["está tocando", "esta tocando", "modificó", "modifico el", "editó", "edito", "cambió el agente", "cambio el agente"];

/// Histories of named files an agent question reads (S8).
const MAX_HISTORIES: usize = 2;

/// Files an answer about an agent's work reads of those its agents wrote: the task list and three more, code first.
const MAX_TOUCHED: usize = 4;

/// A task list an agent keeps (`PLAN.md`, `TODO.md`, `tasks.md`): what is done and what is left, read before the code.
fn is_task_list(path: &str) -> bool {
    let name = crate::assistant::base_name(path).to_ascii_lowercase();
    name.ends_with(".md") && ["plan", "todo", "task", "tarea", "progress", "progreso"].iter().any(|k| name.contains(k))
}

/// Code that runs (`game.js`, `src/main.rs`), as against markup, styles, data and notes: where most of a task is done or
/// not, so it is read before them (S7: the logic of a Tetris went unread behind its HTML and CSS, written last).
fn is_code(path: &str) -> bool {
    const CODE: [&str; 20] = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "py", "rs", "go", "java", "kt", "c", "h", "cpp", "cs", "rb", "php", "swift", "vue", "svelte"];
    path.rsplit_once('.').is_some_and(|(_, ext)| CODE.contains(&ext.to_ascii_lowercase().as_str()))
}

/// `detail` (the path a file tool was given, absolute or relative) as a path relative to `folder`, never one out of it.
fn inside(folder: &Path, detail: &str) -> Option<String> {
    // The adapter adds what the edit changed: `C:/p/game.js (+52 -3)`.
    let detail = detail.trim();
    let detail = match detail.rfind(" (") { Some(at) if detail.ends_with(')') => &detail[..at], _ => detail };
    let path = detail.replace('\\', "/");
    let root = folder.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    let rel = match path.get(..root.len()) {
        Some(head) if head.eq_ignore_ascii_case(root) && path[root.len()..].starts_with('/') => path[root.len() + 1..].to_owned(),
        _ => path,
    };
    file_word(&rel)
}

/// The files the agents observed in `folder` wrote or edited (each agent's own files), relative to it and still there:
/// a task list first, then code, then the rest, the newest written first within each. What an answer about their work
/// reads to say what changed, why and how much is left, as anyone would open the files before answering.
pub(super) fn touched_files(events: &[AgentEvent], folder: &Path) -> Vec<String> {
    let key = crate::claude_origin::project_key(&folder.to_string_lossy());
    let here: Vec<&AgentEvent> = events.iter().filter(|e| e.project.as_deref().map(crate::claude_origin::project_key).as_deref() == Some(key.as_str())).collect();
    let Some(newest) = here.iter().max_by_key(|e| e.ts) else { return Vec::new() };
    // Since the newest session there was first seen, and never more than a working session back.
    let first = here.iter().filter(|e| e.session_id == newest.session_id).map(|e| e.ts).min().unwrap_or(newest.ts);
    let since = first.max(newest.ts.saturating_sub(CHANGED_WINDOW_MS));
    let mut seen: Vec<(String, u64)> = Vec::new();
    let mut note = |rel: String, ts: u64| match seen.iter_mut().find(|(p, _)| p.eq_ignore_ascii_case(&rel)) {
        Some(known) => known.1 = known.1.max(ts),
        None => seen.push((rel, ts)),
    };
    for e in &here {
        if e.tool.as_deref().and_then(crate::assistant::classify_file_tool) != Some("modified") { continue; }
        if let Some(rel) = e.detail.as_deref().and_then(|d| inside(folder, d)) { note(rel, e.ts); }
    }
    // What the events cannot say (text capture off keeps no path; a file written by a command): the files of the
    // folder changed since its agents were first seen there.
    for (rel, ts) in changed_since(folder, since) { note(rel, ts); }
    ranked(folder, seen)
}

/// How far back a file changed in the folder still counts as one its agents changed: six hours.
const CHANGED_WINDOW_MS: u64 = 6 * 3_600_000;

/// Folders a search for a file by its name never enters: dependencies, build output, version control.
const NOT_SOURCE: [&str; 9] = ["node_modules", "target", "dist", "build", "out", "vendor", "__pycache__", "coverage", "bin"];
/// Entries a search for a file by its name looks at, at most: a large tree is cut rather than walked whole.
const MAX_WALK: usize = 20_000;
/// Short wall-clock cap for the `git ls-files` fast-path before seamlessly falling back to the directory walk.
const GIT_LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1_500);
/// Raw stdout byte cap for `git ls-files -z` (comfortably fits `MAX_WALK` paths while bounding memory).
const GIT_LIST_MAX_BYTES: usize = 4 * 1024 * 1024;

struct SourceEntry<'a> {
    file_name: &'a str,
    rel: &'a str,
    /// Confirms regularity/confinement on disk and returns the file's modified timestamp (epoch ms).
    resolve: &'a mut dyn FnMut() -> Option<u64>,
}

/// Fast ancestor probe for `.git` (directory or linked worktree file) to avoid spawning `git` on non-Git folders.
fn inside_git_repo(folder: &Path) -> bool {
    let mut cur = Some(folder);
    for _ in 0..32 {
        let Some(dir) = cur else { break };
        if std::fs::symlink_metadata(dir.join(".git")).is_ok() {
            return true;
        }
        cur = dir.parent();
    }
    false
}

/// Pure-string safety filter for a relative path under `folder`: enforces relative confinement, skips hidden and
/// [`NOT_SOURCE`] directories, and excludes secret directories/filenames matching `assistant::lookups`.
fn is_safe_source_rel(folder: &Path, rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with(['/', '\\']) || rel.chars().any(char::is_control) {
        return false;
    }
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') || part.contains('\\') {
            return false;
        }
        let is_leaf = parts.peek().is_none();
        if !is_leaf {
            if part.starts_with('.')
                || NOT_SOURCE.contains(&part.to_ascii_lowercase().as_str())
                || crate::assistant::lookups::secret_dir(part)
                || crate::assistant::lookups::secretish(part)
            {
                return false;
            }
        } else if crate::assistant::lookups::secret_dir(part)
            || crate::assistant::lookups::secretish_component(part, || true)
        {
            return false;
        }
    }
    !crate::assistant::lookups::agent_data_path(&folder.join(rel))
}

const GIT_PATHS_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(15);
const MAX_GIT_PATHS_CACHE: usize = 32;

struct GitPathsCacheEntry {
    index_mtime: Option<std::time::SystemTime>,
    cached_at: std::time::Instant,
    paths: std::sync::Arc<Vec<String>>,
}

static GIT_PATHS_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, GitPathsCacheEntry>>> =
    std::sync::OnceLock::new();

fn git_index_mtime(folder: &Path) -> Option<Option<std::time::SystemTime>> {
    let mut cur = Some(folder);
    for _ in 0..32 {
        let Some(dir) = cur else { break };
        let dot_git = dir.join(".git");
        let Ok(meta) = std::fs::symlink_metadata(&dot_git) else {
            cur = dir.parent();
            continue;
        };
        let git_dir = if meta.is_dir() {
            dot_git
        } else if meta.is_file() {
            let raw = std::fs::read_to_string(&dot_git).ok()?;
            let rest = raw.trim().strip_prefix("gitdir:")?.trim();
            if rest.is_empty() { return None; }
            let path = PathBuf::from(rest);
            if path.is_absolute() { path } else { dir.join(path) }
        } else {
            return None;
        };
        let mtime = std::fs::metadata(git_dir.join("index")).ok().and_then(|m| m.modified().ok());
        return Some(mtime);
    }
    None
}

fn git_source_paths_cached(folder: &Path) -> Option<std::sync::Arc<Vec<String>>> {
    let index_mtime = git_index_mtime(folder)?;
    let cache_key = folder.canonicalize().ok()?;
    let cache = GIT_PATHS_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(&cache_key) {
            if entry.index_mtime == index_mtime && entry.cached_at.elapsed() <= GIT_PATHS_CACHE_TTL {
                return Some(std::sync::Arc::clone(&entry.paths));
            }
        }
    }
    let paths = std::sync::Arc::new(git_source_paths_bounded(folder, MAX_WALK, GIT_LIST_TIMEOUT)?);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    guard.retain(|_, v| now.saturating_duration_since(v.cached_at) <= GIT_PATHS_CACHE_TTL);
    if guard.len() >= MAX_GIT_PATHS_CACHE && !guard.contains_key(&cache_key) {
        if let Some(oldest) = guard.iter().min_by_key(|(_, v)| v.cached_at).map(|(k, _)| k.clone()) {
            guard.remove(&oldest);
        }
    }
    guard.insert(cache_key, GitPathsCacheEntry {
        index_mtime,
        cached_at: now,
        paths: std::sync::Arc::clone(&paths),
    });
    Some(paths)
}

/// Bounded `git -C <folder> ls-files --cached --others --exclude-standard -z` fast-path with a 15s
/// `(repo_root, .git/index mtime)` TTL cache so repeated queries avoid respawning `git`.
/// Returns `None` if `folder` is not inside a Git repo, if `git` is unavailable/errors/times out, or if cancelled.
fn git_source_paths(folder: &Path) -> Option<Vec<String>> {
    git_source_paths_cached(folder).map(|p| (*p).clone())
}

fn git_source_paths_bounded(folder: &Path, max_entries: usize, timeout: std::time::Duration) -> Option<Vec<String>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Instant;

    if max_entries == 0 { return Some(Vec::new()); }
    if !inside_git_repo(folder) || crate::tool_time::cancelled() { return None; }
    let remaining_budget = crate::tool_time::remaining(timeout);
    if remaining_budget.is_zero() { return None; }

    let mut cmd = Command::new("git");
    super::workspace::pin_git_env(&mut cmd);
    cmd.env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "--no-optional-locks",
            "--no-replace-objects",
            "-c", "core.quotepath=false",
            "-c", "core.fsmonitor=false",
            "-C",
        ])
        .arg(folder)
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "-z"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;

    let root_owned = folder.to_path_buf();
    let state = Arc::new((Mutex::new((Vec::<String>::new(), false, false, false)), Condvar::new()));
    let reader_state = Arc::clone(&state);
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut cur = Vec::<u8>::new();
        let mut oversized = false;
        let mut total_bytes = 0usize;
        let mut seen = std::collections::HashSet::<String>::new();
        let mut entries = Vec::<String>::new();
        let mut capped = false;
        let mut failed = false;
        loop {
            match stdout.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    total_bytes = total_bytes.saturating_add(n);
                    for &b in &buf[..n] {
                        if b == 0 {
                            if !cur.is_empty() && !oversized {
                                if let Ok(path) = std::str::from_utf8(&cur) {
                                    let clean = path.trim_start_matches("./");
                                    if is_safe_source_rel(&root_owned, clean) && seen.insert(clean.to_owned()) {
                                        entries.push(clean.to_owned());
                                        if entries.len() >= max_entries {
                                            capped = true;
                                            break;
                                        }
                                    }
                                }
                            }
                            cur.clear();
                            oversized = false;
                        } else if !oversized {
                            if cur.len() < 4096 {
                                cur.push(b);
                            } else {
                                oversized = true;
                            }
                        }
                    }
                    if capped || total_bytes >= GIT_LIST_MAX_BYTES {
                        capped = true;
                        break;
                    }
                }
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        drop(stdout);
        let (lock, cv) = &*reader_state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.0 = entries;
        guard.1 = capped;
        guard.2 = failed;
        guard.3 = true;
        cv.notify_all();
    });

    let deadline = Instant::now() + remaining_budget;
    let mut killed_early = false;
    let status = loop {
        let (capped, reader_done) = {
            let guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
            (guard.1, guard.3)
        };
        if capped && !killed_early {
            super::workspace::kill_tree(&mut child);
            killed_early = true;
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline || crate::tool_time::cancelled() {
                    super::workspace::kill_tree(&mut child);
                    let _ = reader.join();
                    return None;
                }
                let left = deadline.saturating_duration_since(now);
                let (lock, cv) = &*state;
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !guard.3 {
                    let _ = cv.wait_timeout(guard, left.min(std::time::Duration::from_millis(20)));
                } else if reader_done {
                    drop(guard);
                    std::thread::sleep(left.min(std::time::Duration::from_millis(2)));
                }
            }
            Err(_) => {
                super::workspace::kill_tree(&mut child);
                let _ = reader.join();
                return None;
            }
        }
    };
    if reader.join().is_err() {
        return None;
    }
    let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
    if guard.2 {
        return None;
    }
    if killed_early || guard.1 {
        return (!guard.0.is_empty()).then(|| std::mem::take(&mut guard.0));
    }
    status.filter(|s| s.success()).map(|_| std::mem::take(&mut guard.0))
}

fn verify_safe_dir(
    folder: &Path,
    folder_canon: &Path,
    parent_rel: &Path,
    dir_cache: &mut std::collections::HashMap<PathBuf, bool>,
) -> bool {
    if let Some(&ok) = dir_cache.get(parent_rel) {
        return ok;
    }
    if let Some(grand) = parent_rel.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !verify_safe_dir(folder, folder_canon, grand, dir_cache) {
            dir_cache.insert(parent_rel.to_path_buf(), false);
            return false;
        }
    }
    let full_dir = folder.join(parent_rel);
    let ok = std::fs::symlink_metadata(&full_dir)
        .ok()
        .is_some_and(|m| m.is_dir() && crate::pi_transcript::meta_is_regular(&m))
        && full_dir.canonicalize().ok().is_some_and(|real| real.starts_with(folder_canon));
    dir_cache.insert(parent_rel.to_path_buf(), ok);
    ok
}

fn verify_safe_file(
    folder: &Path,
    folder_canon: &Path,
    rel: &str,
    dir_cache: &mut std::collections::HashMap<PathBuf, bool>,
) -> Option<u64> {
    let full = folder.join(rel);
    let leaf_meta = std::fs::symlink_metadata(&full).ok()?;
    if !leaf_meta.is_file() || !crate::pi_transcript::meta_is_regular(&leaf_meta) {
        return None;
    }
    if let Some(parent_rel) = Path::new(rel).parent().filter(|p| !p.as_os_str().is_empty()) {
        if !verify_safe_dir(folder, folder_canon, parent_rel, dir_cache) {
            return None;
        }
    }
    Some(crate::pi_transcript::modified_ms(&leaf_meta))
}

/// Walks source entries of `folder` (skipping hidden, [`NOT_SOURCE`], secret, and symlink/reparse paths, capped at
/// [`MAX_WALK`]) without calling `metadata()` on non-matching files unless the caller asks for it.
/// Uses a bounded `git ls-files` fast-path inside Git repositories and falls back seamlessly to a directory walk.
fn walk_source_entries(folder: &Path, mut each: impl FnMut(&mut SourceEntry<'_>)) {
    if let Some(paths) = git_source_paths_cached(folder) {
        if let Ok(folder_canon) = folder.canonicalize() {
            let mut dir_cache = std::collections::HashMap::<PathBuf, bool>::new();
            for rel in paths.iter() {
                let file_name = rel.rsplit('/').next().unwrap_or(rel.as_str());
                let mut resolve = || verify_safe_file(folder, &folder_canon, rel, &mut dir_cache);
                let mut entry = SourceEntry { file_name, rel: rel.as_str(), resolve: &mut resolve };
                each(&mut entry);
            }
            return;
        }
    }
    walk_source_entries_fs(folder, each);
}

fn walk_source_entries_fs(folder: &Path, mut each: impl FnMut(&mut SourceEntry<'_>)) {
    let Ok(folder_canon) = folder.canonicalize() else { return };
    let mut stack = vec![folder.to_path_buf()];
    let mut walked = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            walked += 1;
            if walked > MAX_WALK { return; }
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if crate::pi_transcript::entry_is_link(&kind) { continue; }
            if kind.is_dir() {
                if file_name.starts_with('.')
                    || NOT_SOURCE.contains(&file_name.to_ascii_lowercase().as_str())
                    || crate::assistant::lookups::secret_dir(&file_name)
                    || crate::assistant::lookups::secretish(&file_name)
                {
                    continue;
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if !entry.metadata().is_ok_and(|m| m.file_attributes() & 0x400 == 0) { continue; }
                }
                let path = entry.path();
                if crate::assistant::lookups::agent_data_path(&path) { continue; }
                stack.push(path);
            } else if kind.is_file() {
                let Some(rel) = entry_rel(folder, &entry) else { continue };
                if !is_safe_source_rel(folder, &rel) { continue; }
                let full = entry.path();
                let mut resolve = || {
                    let meta = std::fs::symlink_metadata(&full).ok()?;
                    if !meta.is_file() || !crate::pi_transcript::meta_is_regular(&meta) { return None; }
                    let real = full.canonicalize().ok()?;
                    real.starts_with(&folder_canon).then(|| crate::pi_transcript::modified_ms(&meta))
                };
                let mut item = SourceEntry { file_name: &file_name, rel: &rel, resolve: &mut resolve };
                each(&mut item);
            }
        }
    }
}

fn entry_rel(folder: &Path, entry: &std::fs::DirEntry) -> Option<String> {
    entry.path().strip_prefix(folder).ok().map(|r| r.to_string_lossy().replace('\\', "/"))
}

/// Resolves one or more bare filenames in a single pass, calling `metadata()` only on matching filenames.
fn find_by_names(folder: &Path, names: &[String]) -> Vec<Option<String>> {
    if names.is_empty() { return Vec::new(); }
    let mut best: Vec<Option<(u64, String)>> = vec![None; names.len()];
    walk_source_entries(folder, |entry| {
        let mut modified_cached: Option<Option<u64>> = None;
        for (idx, target) in names.iter().enumerate() {
            if entry.file_name.eq_ignore_ascii_case(target) {
                let Some(modified) = *modified_cached.get_or_insert_with(|| (entry.resolve)()) else { return };
                if best[idx].as_ref().is_none_or(|(at, _)| modified > *at) {
                    best[idx] = Some((modified, entry.rel.to_owned()));
                }
            }
        }
    });
    best.into_iter().map(|slot| slot.map(|(_, p)| p)).collect()
}

/// A file the question names without its folder (`prefetch.rs`, `game.js`), found in the project: the one changed last
/// when several share the name.
pub(super) fn find_by_name(folder: &Path, name: &str) -> Option<String> {
    find_by_names(folder, &[name.to_owned()]).into_iter().next().flatten()
}

/// The files of the project, by a name a question could give, changed at or after `since` (epoch milliseconds).
fn changed_since(folder: &Path, since: u64) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    walk_source_entries(folder, |entry| {
        if file_word(entry.rel).is_none() { return; }
        let Some(modified) = (entry.resolve)() else { return };
        if modified >= since { out.push((entry.rel.to_owned(), modified)); }
    });
    out
}

/// `seeds_for` with the folders the question names worked out here (the tests' entry; a turn computes them once).
#[cfg(test)]
pub(super) fn seeds(user: &str, target: &TurnTarget, events: &[AgentEvent]) -> Vec<Call> {
    seeds_for(user, target, events, &named_apart(user, target, events))
}

/// The seeds of a turn: PC performance snapshot when asked about this PC, project/file/git seeds when the code target
/// is resolved to one folder, plus session & tree seeds for agent questions — including multi-session harness questions
/// («que esta haciendo gentle shell ahora mismo») even when several sessions span multiple worktrees.
pub(super) fn seeds_for(user: &str, target: &TurnTarget, events: &[AgentEvent], named: &[Named]) -> Vec<Call> {
    let pc_asked = asks_about_pc(user);
    if pc_asked && !asks_about_an_agent(user) && !names_local_file_or_worktree(user) && !explicit_git_source(user) && !asks_how(user) {
        return vec![Call { tool: "pc_status".into(), args: json!({}) }];
    }
    let mut prefix: Vec<Call> = if pc_asked {
        vec![Call { tool: "pc_status".into(), args: json!({}) }]
    } else {
        Vec::new()
    };
    let harness = asks_about_an_agent(user).then(|| named_harness(user)).flatten();
    // A worktree or project the question names that the turn did not resolve to a folder from the user's words (the only
    // recognized folder is a guess, not a name): its own sessions, never the newest of any.
    if !named.is_empty() {
        prefix.extend(named.iter().flat_map(|n| named_seeds(n, harness, events)));
        return prefix;
    }
    if let Some(h) = harness {
        let hs = harness_seeds(events, Some(h));
        if !hs.is_empty() {
            if let CodeTarget::Resolved { target: folder, .. } = &target.target {
                if folder.is_dir() && agent_session(events, folder).is_some_and(|s| s.args["source"] == h) {
                    prefix.extend(seeds_in(user, folder));
                }
            }
            prefix.extend(hs);
            return prefix;
        }
        // Harness explicitly named but no in-memory events yet (cold observer): list that store directly + agent_tree
        // instead of falling through to an unrelated harness/folder's files.
        let mut list_args = json!({"limit": 10});
        if h != "pi" { list_args["source"] = json!(h); }
        prefix.push(Call { tool: "session_list".into(), args: list_args });
        prefix.push(Call { tool: "agent_tree".into(), args: json!({"limit": 6}) });
        return prefix;
    }
    let Some(folder) = (match &target.target {
        CodeTarget::Resolved { target, .. } => Some(target),
        _ => None,
    }) else {
        if asks_about_an_agent(user) { prefix.extend(harness_seeds(events, None)); }
        return prefix;
    };
    let mut out = prefix;
    out.extend(seeds_in(user, folder));
    if asks_about_an_agent(user) && folder.is_dir() {
        if let Some(index) = agent_session(events, folder).filter(|i| i.args["source"] == "agy") {
            // An Antigravity session has no timeline (no index, tail or file view, S10): its one paged read, and its
            // tree. A seed it would refuse only sent the model looking for the same again.
            let tree = Call { tool: "agent_tree".into(), args: json!({"sessionId": index.args["sessionId"], "limit": 6}) };
            out.push(Call { tool: "session_read".into(), args: json!({"source": "agy", "sessionId": index.args["sessionId"]}) });
            out.push(tree);
        } else if let Some(index) = agent_session(events, folder) {
            // Its index (prompts, tools, reports) and the end of its text: what the agent is doing now.
            let mut tail = index.clone();
            tail.args["view"] = json!("text");
            tail.args["tail"] = json!(true);
            tail.args["pageChars"] = json!(6000);
            // And its tree (orchestrator, sub-agents, goal, state): how it runs is the next thing every such answer asks.
            let tree = Call { tool: "agent_tree".into(), args: json!({"sessionId": index.args["sessionId"], "limit": 6}) };
            // The history of each file the question names, from the same session (S8): every edit with what it changed and
            // the words before it, which no reading of the folder has; the file says the result, this says how and why.
            let histories: Vec<Call> = out.iter().filter(|c| c.tool == "read_file").filter_map(|c| c.args["path"].as_str()).take(MAX_HISTORIES)
                .map(|path| Call { tool: "session_read".into(), args: json!({"source": index.args["source"], "sessionId": index.args["sessionId"], "file": path, "pageChars": 8000}) })
                .collect();
            out.push(index);
            out.push(tail);
            out.push(tree);
            out.extend(histories);
        }
        // The files its agents wrote, last: only for file-review / touched-file / change / task-progress questions.
        // Pure status questions skip touched-file reads to avoid bloating step-1 prompts and scanning the worktree.
        if !asks_about_worktrees(user) && wants_touched_files(user) {
            let root = folder.to_string_lossy().into_owned();
            let named: Vec<String> = out.iter().filter(|c| c.tool == "read_file").filter_map(|c| c.args["path"].as_str().map(str::to_owned)).collect();
            let mut touched = touched_files(events, folder);
            // An Antigravity session names its folder late or never (S10: its events carry no project until its history
            // catches up): the folder's files changed within a working session, so its review reads more than the one file named.
            if touched.is_empty() && agent_session(events, folder).is_some_and(|i| i.args["source"] == "agy") {
                touched = ranked(folder, changed_since(folder, crate::collector::now_ms().saturating_sub(CHANGED_WINDOW_MS)));
            }
            for path in touched.into_iter().filter(|p| !named.iter().any(|n| n.eq_ignore_ascii_case(p))).take(MAX_TOUCHED) {
                out.push(Call { tool: "read_file".into(), args: json!({"folder": root, "path": path}) });
            }
        }
    }
    out
}

/// Whether an agent question asks about edited/changed files, code review, or task progress/remaining work,
/// rather than a pure high-level status check.
fn wants_touched_files(user: &str) -> bool {
    let lower = user.to_lowercase();
    TOUCHES.iter().any(|p| lower.contains(p))
        || [
            "qué archivos", "que archivos", "qué archivo", "que archivo",
            "qué cambió", "que cambio", "qué cambiaron", "que cambiaron",
            "qué escribió", "que escribio", "qué creó", "que creo",
            "le falta", "tareas", "progreso", "plan", "todo", "revisa", "review",
            "diff", "bug", "bugs", "fallo", "error", "errores", "defect",
            "what files", "which files", "what changed", "how much is left",
            "progress", "tasks",
        ].iter().any(|p| lower.contains(p))
}

/// A question whose seeds already cover the requested snapshot (PC metrics, pure local Git status, or agent state):
/// everything the answer needs is already in front of the model, nudging a fast 1-round answer without removing tools.
pub(super) fn answers_from_seeds(user: &str, seeds: &[Call]) -> bool {
    let has = |tool: &str| seeds.iter().any(|c| c.tool == tool);
    if asks_how(user) { return false; }
    if asks_about_pc(user) && has("pc_status") && !asks_about_an_agent(user) { return true; }
    if asks_about_git(user) && !asks_about_an_agent(user) && has("git_status") { return true; }
    // Its session and tree, or (a hosted agent whose session names no folder yet, S10) its live screen.
    asks_agent_state(user) && ((has("session_read") && has("agent_tree")) || has("terminal_agents"))
}

/// Tailored 1-round synthesis hint injected into Turn-1 prefetch evidence when the prefetched snapshot
/// already covers the question (PC metrics, pure local Git status, grounded code explanation, or agent state).
/// Never removes tools: the model may still inspect concrete gaps if needed.
#[allow(dead_code)]
pub(super) fn synthesis_hint(user: &str, seeds: &[Call]) -> Option<&'static str> {
    let has = |tool: &str| seeds.iter().any(|c| c.tool == tool);
    if asks_about_pc(user) && has("pc_status") && !asks_about_an_agent(user) && !asks_how(user) {
        return Some("[0] Current live pc_status metrics (CPU, RAM, disks, heaviest processes) are already loaded above. Answer naturally and concretely from this data without calling pc_status or run_operation again unless the user asked for extra details.\n");
    }
    if asks_about_git(user) && !asks_about_an_agent(user) && !asks_how(user) && has("git_status") {
        return Some("[0] Current local git_status (branch, dirty files, ahead/behind, recent commits, unmerged branches, remotes) is already loaded above. Answer directly from this data without calling git_status, git, or search again unless PRs or a specific file diff were asked.\n");
    }
    if asks_how(user) && !asks_about_an_agent(user) {
        let has_code_file = seeds.iter().any(|c| {
            c.tool == "read_file"
                && c.args["path"].as_str().is_some_and(is_code)
        });
        if has_code_file {
            return Some("[0] Relevant README and implementation source file(s) are already loaded above. If they already define the behavior asked about, explain it clearly and directly with exact symbols, files and lines without running extra list_dir or search calls.\n");
        }
        return None;
    }
    if answers_from_seeds(user, seeds) {
        return Some("[0] Session evidence is available. Answer directly if sufficient; inspect missing details with your tools.\n");
    }
    None
}

/// «¿Qué está haciendo…?», «¿Por qué está…?», «¿De qué manera lo está ejecutando?», «¿Cuánto le falta…?»: a question
/// about what an agent is doing, never a request to act on it (stop, send, launch, delete…).
fn asks_agent_state(user: &str) -> bool {
    const STATE: [&str; 15] = ["está haciendo", "esta haciendo", "lo está ejecutando", "le falta", "está trabajando", "qué hizo", "qué hace", "por qué está", "en qué archivos",
        "está tocando", "esta tocando", "modificó", "modifico el", "editó", "qué archivo"];
    // Roots of the verbs that act on an agent, matched at the start of a word (any person or tense). Erring towards
    // «acts» only gives the turn the steps it would have had.
    const ACTS: [&str; 27] = ["deten", "detén", "pára", "paral", "pausa", "lanz", "envi", "enví", "dile", "decirl", "mata", "cierr", "cerra", "borr", "elimin", "crea", "inici", "arranc", "integr", "public", "mand", "mensaje", "escrib", "stop", "kill", "send", "launch"];
    let lower = user.to_lowercase();
    let acts = words(&lower).any(|w| ACTS.iter().any(|root| w.starts_with(root)));
    lower.contains('?') && STATE.iter().any(|p| lower.contains(p)) && !acts
}

fn event_source_key(e: &AgentEvent) -> Option<&'static str> {
    match (e.source.as_deref(), e.agent) {
        (Some("gentle-shell" | "pi"), _) => Some("pi"),
        (Some("claude"), _) => Some("claude"),
        (Some("codex"), _) => Some("codex"),
        (Some("agy"), _) => Some("agy"),
        (Some("opencode"), _) => Some("opencode"),
        (_, Agent::Claude) => Some("claude"),
        (_, Agent::Codex) => Some("codex"),
        (_, Agent::Agy) => Some("agy"),
        (_, Agent::Opencode) => Some("opencode"),
        _ => None,
    }
}

/// `session_read` calls for one harness session (index + direct tail for `pi`, index + text tail for `claude`/`codex`,
/// paged read for `agy`/`opencode`). Using direct `tail: true` without `view` on `pi` seeks to the end of large (>16 MiB)
/// Gentle Shell transcripts instead of hitting the full-timeline cap.
fn session_read_calls(source: &str, id: &str) -> Vec<Call> {
    if matches!(source, "agy" | "opencode") {
        vec![Call { tool: "session_read".into(), args: json!({"source": source, "sessionId": id}) }]
    } else if source == "pi" {
        vec![
            Call { tool: "session_read".into(), args: json!({"source": "pi", "sessionId": id, "view": "index"}) },
            Call { tool: "session_read".into(), args: json!({"source": "pi", "sessionId": id, "tail": true, "pageChars": 6000}) },
        ]
    } else {
        vec![
            Call { tool: "session_read".into(), args: json!({"source": source, "sessionId": id, "view": "index"}) },
            Call { tool: "session_read".into(), args: json!({"source": source, "sessionId": id, "view": "text", "tail": true, "pageChars": 6000}) },
        ]
    }
}

/// An identified follow-up needs that session's evidence, not the most recent sessions in the folder.
pub(super) fn status_seeds(focus: &super::thread::Focus) -> Vec<Call> {
    let mut calls = session_read_calls(&focus.source, &focus.session_id);
    if let Some(actor) = &focus.actor {
        for call in &mut calls { call.args["actorId"] = json!(actor); }
    } else {
        calls.push(Call { tool: "agent_tree".into(), args: json!({"sessionId": focus.session_id, "limit": 6}) });
    }
    calls
}

/// Tree + up to 2 newest sessions matching `harness` (or newest observed sessions when `harness` is `None`),
/// so multi-worktree harness questions («que esta haciendo gentle shell ahora mismo») start with live evidence on step 0.
pub(super) fn harness_seeds(events: &[AgentEvent], harness: Option<&str>) -> Vec<Call> {
    let mut newest: Vec<(u64, &'static str, &str)> = Vec::new();
    for e in events {
        let Some(src) = event_source_key(e) else { continue };
        if harness.is_some_and(|h| h != src) { continue; }
        match newest.iter_mut().find(|(_, s, id)| *s == src && *id == e.session_id) {
            Some(row) => row.0 = row.0.max(e.ts),
            None => newest.push((e.ts, src, e.session_id.as_str())),
        }
    }
    if newest.is_empty() { return Vec::new(); }
    newest.sort_by(|a, b| b.0.cmp(&a.0));
    // Use the full bounded inventory before spending calls on individual timelines.
    let mut out = vec![Call { tool: "agent_tree".into(), args: json!({"limit": super::agents::MAX_LIMIT}) }];
    for (_, src, id) in newest.into_iter().take(2) {
        out.extend(session_read_calls(src, id));
    }
    out
}


/// A worktree or project folder a question names: `written` is what `session_list` gets as `folder` (the folder's own path
/// when the name resolved to a directory that exists, so the filter matches by path and not loosely by a bare name).
pub(super) struct Named { written: String, dir: PathBuf }

/// Words that, right before a name, say it is a folder: «del worktree X», «el proyecto docs».
const FOLDER_WORDS: [&str; 8] = ["worktree", "worktrees", "proyecto", "project", "carpeta", "folder", "repo", "repositorio"];

fn is_absolute(token: &str) -> bool {
    let b = token.as_bytes();
    token.starts_with('/') || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'))
}

/// Linked worktrees of a repository, as git records them (`.git/worktrees/<name>/gitdir` holds `<worktree>/.git`).
fn linked_worktrees(repo: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(repo.join(".git").join("worktrees")).into_iter().flatten().flatten().take(MAX_LINKED)
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("gitdir")).ok())
        .filter_map(|text| Path::new(text.trim()).parent().map(Path::to_path_buf))
        .collect()
}

/// Where a worktree's name is looked for, bounded: the recognized projects, the folders of the observed events, the folders
/// beside the recognized ones (where `git worktree add` puts siblings) and, on the first question when nothing is recognized
/// yet, the working roots, their direct children and the linked worktrees of those repositories. The `bool` says the folder
/// must exist (a listed entry may be a file); a name is compared before the disk is asked.
fn candidates(target: &TurnTarget, events: &[AgentEvent]) -> Vec<(PathBuf, bool)> {
    let mut known: Vec<(PathBuf, bool)> = target.recognized.iter().cloned().map(|p| (p, false)).collect();
    known.extend(events.iter().filter_map(|e| e.project.as_deref()).map(|p| (PathBuf::from(p), false)));
    let mut parents: Vec<PathBuf> = Vec::new();
    for dir in &target.recognized {
        if let Some(parent) = dir.parent().filter(|p| !parents.contains(&p.to_path_buf())) { parents.push(parent.to_path_buf()); }
    }
    for parent in parents.iter().take(MAX_SIBLING_PARENTS) {
        known.extend(std::fs::read_dir(parent).into_iter().flatten().flatten().take(MAX_SIBLINGS).map(|e| (e.path(), true)));
    }
    for root in target.roots.iter().take(MAX_SIBLING_PARENTS) {
        known.push((root.clone(), true));
        for child in std::fs::read_dir(root).into_iter().flatten().flatten().take(MAX_SIBLINGS).map(|e| e.path()) {
            known.extend(linked_worktrees(&child).into_iter().map(|p| (p, true)));
            known.push((child, true));
        }
    }
    known
}

/// The worktrees or projects the question names (at most `limit`), when it names any (T20, S11). Conservative: only a folder
/// that exists, either by its path (a git folder, or one inside a recognized project) or by its name. A name is the folder's
/// own name, whole, written hyphenated or underscored («arreglar-la-cadena») or right after «worktree», «proyecto»,
/// «carpeta»…; a plain word that happens to be a folder's name is not one.
fn named_folders(user: &str, target: &TurnTarget, events: &[AgentEvent], limit: usize) -> Vec<Named> {
    let tokens: Vec<&str> = user.split(|c: char| c.is_whitespace() || "«»\"'`¿?¡!,;()[]".contains(c)).map(|t| t.trim_end_matches(['.', ':'])).filter(|t| !t.is_empty()).collect();
    let mut found: Vec<Named> = Vec::new();
    let recognized: Vec<String> = target.recognized.iter().map(|p| crate::claude_origin::project_key(&p.to_string_lossy())).collect();
    for token in tokens.iter().filter(|t| is_absolute(t)) {
        let dir = PathBuf::from(token);
        let key = crate::claude_origin::project_key(token);
        if dir.is_dir() && (dir.join(".git").exists() || recognized.iter().any(|r| within(&key, r))) && !found.iter().any(|n| n.dir == dir) {
            found.push(Named { written: (*token).to_owned(), dir });
            if found.len() >= limit { return found; }
        }
    }
    let shaped = |at: usize, token: &str| !token.contains(['/', '\\'])
        && (token.contains(['-', '_']) || at.checked_sub(1).is_some_and(|before| FOLDER_WORDS.contains(&tokens[before].to_lowercase().as_str())));
    if !tokens.iter().enumerate().any(|(at, token)| shaped(at, token)) { return found; }
    let known = candidates(target, events);
    for token in tokens.iter().enumerate().filter(|(at, token)| shaped(*at, token)).map(|(_, token)| token) {
        let hit = known.iter().find(|(dir, must_exist)| {
            dir.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(token)) && (!must_exist || dir.is_dir())
        });
        let Some((dir, _)) = hit else { continue };
        if found.iter().any(|n| &n.dir == dir) { continue; }
        let written = if dir.is_dir() { dir.to_string_lossy().replace('\\', "/") } else { (*token).to_owned() };
        found.push(Named { written, dir: dir.clone() });
        if found.len() >= limit { break; }
    }
    found
}

/// The worktrees or projects an agent question names that the turn did not resolve to a folder from the user's words (the
/// only recognized folder is a guess, and a thread's kept focus is where the conversation was, not what this question names).
/// Computed once per turn. Two named recognized folders (`multiple_matches`) are each seeded, at most two: skipping them would
/// hand the turn the newest sessions of any project, the thing this path removes.
pub(super) fn named_apart(user: &str, target: &TurnTarget, events: &[AgentEvent]) -> Vec<Named> {
    if matches!(target.target, CodeTarget::Resolved { via: Via::User | Via::Actor, .. }) || !asks_about_an_agent(user) { return Vec::new(); }
    let limit = if matches!(target.target, CodeTarget::Ambiguous { reason: "multiple_matches", .. }) { MAX_NAMED } else { 1 };
    named_folders(user, target, events, limit)
}

/// Folders searched for a worktree's name beside the recognized ones: how many parents and how many entries of each; the
/// linked worktrees read per repository; the folders a question may name at once.
const MAX_SIBLING_PARENTS: usize = 8;
const MAX_SIBLINGS: usize = 512;
const MAX_LINKED: usize = 64;
const MAX_NAMED: usize = 2;

/// `inner` is `outer` or inside it (both as `project_key`s).
fn within(inner: &str, outer: &str) -> bool {
    inner == outer || inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'))
}

/// Sessions an agent question about a named worktree starts from. A live session whose cwd is in it: that one, as for a
/// resolved folder. None: the sessions of that folder (`session_list` with `folder`), never another project's (S11: the
/// newest sessions of ANY project answered s4, and the turn kept no tools to find the right one). With a harness named,
/// only that harness is looked at.
fn named_seeds(named: &Named, harness: Option<&str>, events: &[AgentEvent]) -> Vec<Call> {
    let key = crate::claude_origin::project_key(&named.dir.to_string_lossy());
    let live = events.iter()
        .filter(|e| e.project.as_deref().map(crate::claude_origin::project_key).is_some_and(|p| within(&p, &key)))
        .filter_map(|e| Some((e, event_source_key(e)?)))
        .filter(|(_, source)| harness.is_none_or(|h| h == *source))
        .max_by_key(|(e, _)| e.ts);
    if let Some((event, source)) = live {
        let mut out = vec![Call { tool: "agent_tree".into(), args: json!({"sessionId": event.session_id, "limit": 6}) }];
        out.extend(session_read_calls(source, &event.session_id));
        return out;
    }
    ["pi", "claude"].into_iter().filter(|source| harness.is_none_or(|h| h == *source)).map(|source| {
        let mut args = json!({"folder": named.written, "limit": NAMED_LIST_LIMIT});
        if source != "pi" { args["source"] = json!(source); }
        Call { tool: "session_list".into(), args }
    }).collect()
}

/// Sessions listed for a named worktree: its newest, a handful.
const NAMED_LIST_LIMIT: u64 = 5;
/// Follow-up `session_read` calls derived from a cold-observer `session_list` prefetch result: picks up to 2 newest
/// top-level sessions (falling back to any sessions if all have a parent) so step 1 starts with live transcript evidence.
pub(super) fn session_list_followups(call: &Call, text: &str) -> Vec<Call> {
    if call.tool != "session_list" { return Vec::new(); }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    let Some(rows) = val["sessions"].as_array() else { return Vec::new() };
    let source = call.args["source"].as_str().unwrap_or("pi");
    // The list of a named folder (T20) already holds that worktree's sessions: its newest is the one the question means.
    let wanted = if call.args["folder"].is_string() { 1 } else { 2 };
    let mut picked: Vec<&str> = Vec::new();
    for pass in [true, false] {
        for row in rows {
            if row["readable"].as_bool() == Some(false) || row["missing"].as_bool() == Some(true) {
                continue;
            }
            if row["path"].as_str().is_some_and(|p| !p.is_empty() && !Path::new(p).is_file()) {
                continue;
            }
            let Some(id) = row["id"].as_str().filter(|s| !s.is_empty()) else { continue };
            let is_root = row["parentSessionId"].is_null();
            if pass && !is_root { continue; }
            if !picked.contains(&id) {
                picked.push(id);
                if picked.len() >= wanted { break; }
            }
        }
        if picked.len() >= wanted { break; }
    }
    picked.into_iter().flat_map(|id| session_read_calls(source, id)).collect()
}

fn harness_label(source: Option<&str>) -> &'static str {
    match source {
        Some("pi" | "gentle-shell") => "Gentle Shell",
        Some("claude") => "Claude",
        Some("codex") => "Codex",
        Some("agy") => "Antigravity",
        Some("opencode") => "OpenCode",
        _ => "agent's",
    }
}

/// `session_read` of the index of the session whose event in `folder` is the newest, from the store that keeps it.
pub(super) fn agent_session(events: &[AgentEvent], folder: &Path) -> Option<Call> {
    let key = crate::claude_origin::project_key(&folder.to_string_lossy());
    let last = events.iter().filter(|e| e.project.as_deref().map(crate::claude_origin::project_key).as_deref() == Some(key.as_str())).max_by_key(|e| e.ts)?;
    let source = event_source_key(last)?;
    Some(Call { tool: "session_read".into(), args: json!({"source": source, "sessionId": last.session_id, "view": "index"}) })
}

/// Pages of one seeded read: the README of a project fits in a few.
pub(super) const MAX_PAGES: usize = 3;
const READMES: [&str; 3] = ["README.md", "Readme.md", "readme.md"];

/// What a seed read, for the line that introduces its result (never its content): `README.md`, `git log -n 5 --stat`.
pub(super) fn describe(call: &Call) -> String {
    let text = |key: &str| call.args[key].as_str().unwrap_or_default().to_owned();
    let what = match call.tool.as_str() {
        "read_file" => match call.args["offset"].as_u64() { Some(at) => format!("{} from character {at}", text("path")), None => text("path") },
        "pc_status" => "current PC performance (CPU, RAM, disks, heaviest processes)".to_owned(),
        "git_status" => "local git status (branch, dirty files, ahead/behind, recent commits, unmerged branches)".to_owned(),
        "git" => format!("git {}", call.args["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).collect::<Vec<_>>().join(" ")),
        "search" => format!("search for «{}»", text("pattern")),
        "session_read" if call.args["file"].is_string() => format!("the agent's edits of {}, each with the words it wrote before it", text("file")),
        "session_read" => format!("the {} of the agent's session", if call.args["tail"] == true { "latest text" } else { "index" }),
        "session_list" if call.args["folder"].is_string() => format!("the {} sessions of {}", harness_label(call.args["source"].as_str().or(Some("pi"))), text("folder").trim_end_matches('/').rsplit('/').next().unwrap_or_default()),
        "session_list" => format!("the index of recent {} sessions", harness_label(call.args["source"].as_str().or(Some("pi")))),
        "agent_tree" => "the agent tree".to_owned(),
        "terminal_agents" => format!("the screen of the agent's terminal {}, and whether it waits on the user", text("target")),
        other => other.to_owned(),
    };
    crate::assistant::clean(&what, 120)
}

/// The next page of a seeded `read_file` whose result was cut (`…[recortado] … "offset": N`), as the model would ask.
pub(super) fn next_page(call: &Call, text: &str) -> Option<Call> {
    if call.tool != "read_file" { return None; }
    let rest = &text[text.rfind("[recortado]")?..];
    let after = &rest[rest.find("offset")? + "offset".len()..];
    let digits: String = after.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    let offset: u64 = digits.parse().ok().filter(|n| *n > 0)?;
    let mut args = call.args.clone();
    args["offset"] = json!(offset);
    Some(Call { tool: call.tool.clone(), args })
}

/// A question that reviews a code file it names: «¿Qué hace game.js ahora mismo y qué le falta?», «¿qué bugs tiene
/// app.js?». Such a turn thinks one effort level deeper (S7, user decision L36); a question naming no code file never.
pub(crate) fn reviews_a_file(user: &str) -> bool {
    let lower = user.to_lowercase();
    lower.contains('?') && words(user).filter_map(file_word).any(|w| is_code(&w))
        && ["qué hace", "que hace", "falta", "defect", "bug", "error", "revis", "problema", "fallo", "mal "].iter().any(|p| lower.contains(p))
}

pub(super) fn seeds_in(user: &str, folder: &Path) -> Vec<Call> {
    if !folder.is_dir() { return Vec::new(); }
    let call = |tool: &str, args: serde_json::Value| Call { tool: tool.into(), args };
    let root = folder.to_string_lossy().into_owned();
    let mut files: Vec<String> = Vec::new();
    let candidates: Vec<String> = words(user).filter_map(file_word).collect();
    // Resolve direct paths immediately and batch all bare filenames into one single directory walk.
    let mut direct: Vec<Option<String>> = Vec::with_capacity(candidates.len());
    let mut bare_names: Vec<String> = Vec::new();
    let mut bare_slots: Vec<usize> = Vec::new();
    for (idx, word) in candidates.iter().enumerate() {
        if folder.join(word).is_file() {
            direct.push(Some(word.clone()));
        } else if word.contains('/') {
            direct.push(None);
        } else {
            direct.push(None);
            bare_slots.push(idx);
            bare_names.push(word.clone());
        }
    }
    if !bare_names.is_empty() {
        for (slot, found) in bare_slots.into_iter().zip(find_by_names(folder, &bare_names)) {
            direct[slot] = found;
        }
    }
    for path in direct.into_iter().flatten() {
        if files.len() < MAX_FILES && !files.contains(&path) { files.push(path); }
    }
    let mut out: Vec<Call> = files.iter().map(|path| call("read_file", json!({"folder": root, "path": path}))).collect();
    // A question about the project (not purely about an agent's work or Git status) starts from the project's overview.
    let git_only = asks_about_git(user) && !asks_how(user) && files.is_empty();
    if !asks_about_an_agent(user) && !git_only && !greeting(user) {
        if let Some(readme) = READMES.iter().find(|name| folder.join(name).is_file() && !files.iter().any(|f| f.eq_ignore_ascii_case(name))) {
            out.push(call("read_file", json!({"folder": root, "path": readme})));
        }
    }
    if asks_why(user) && !files.is_empty() {
        // With each message's body: the reason a change was made is usually written there.
        let mut args = vec!["log".to_owned(), "-n".into(), "8".into(), "--format=%h %ad %s%n%b".into(), "--date=short".into(), "--".into()];
        args.extend(files.iter().cloned());
        out.push(call("git", json!({"folder": root, "args": args})));
    }
    let folder_name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if files.is_empty() && !git_only {
        let mut names: Vec<&str> = Vec::new();
        for name in words(user).filter_map(name_word) {
            // Never waste a full-tree search looking for the target repository's own hyphenated folder name.
            if !folder_name.is_empty() && name.eq_ignore_ascii_case(&folder_name) { continue; }
            if names.len() < MAX_SEARCHES && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) { names.push(name); }
        }
        out.extend(names.into_iter().map(|name| call("search", json!({"folder": root, "pattern": name}))));
    }
    if asks_how(user) {
        // How it works: the code where each thing the README names for this question lives, found on the first step.
        let readme = READMES.iter().map(|name| folder.join(name)).find(|p| p.is_file());
        let text = readme.and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b[..b.len().min(256 * 1024)]).into_owned());
        let mut seeded_files = 0usize;
        if let Some(ref readme_text) = text {
            for rel in anchor_files(user, readme_text, folder) {
                if !out.iter().any(|c| c.tool == "read_file" && c.args["path"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&rel))) {
                    out.push(call("read_file", json!({"folder": root, "path": rel})));
                    seeded_files += 1;
                }
            }
        }
        if files.is_empty() && seeded_files == 0 {
            for rel in topic_code_files(user, folder) {
                if !out.iter().any(|c| c.tool == "read_file" && c.args["path"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&rel))) {
                    out.push(call("read_file", json!({"folder": root, "path": rel})));
                }
            }
        }
        let searched: Vec<String> = out.iter().filter(|c| c.tool == "search").map(|c| c.args["pattern"].as_str().unwrap_or_default().to_owned()).collect();
        for anchor in text.map(|t| anchors(user, &t)).unwrap_or_default().into_iter().filter(|a| !searched.contains(a)).take(MAX_ANCHORS) {
            out.push(call("search", json!({"folder": root, "pattern": anchor})));
        }
        // For natural-language how-it-works questions with no explicit file or README anchors, run up to 2 bounded
        // topic searches when the project actually contains source code files so Turn 1 starts grounded.
        if files.is_empty() && !out.iter().any(|c| c.tool == "search") {
            let mut has_code = false;
            walk_source_entries(folder, |entry| {
                if !has_code && is_code(entry.rel) { has_code = true; }
            });
            if has_code {
                let folded_folder = super::investigation_intent::fold(&folder_name);
                let mut folder_words: Vec<String> = folded_folder
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned)
                    .collect();
                if !folded_folder.is_empty() { folder_words.push(folded_folder); }
                for topic in how_topics(user).into_iter()
                    .filter(|t| !folder_words.iter().any(|fw| fw == t))
                    .take(MAX_SEARCHES)
                {
                    let pattern = if topic.chars().count() >= 9 {
                        topic.chars().take(6).collect::<String>()
                    } else {
                        topic
                    };
                    if pattern.chars().count() >= 3
                        && !out.iter().any(|c| c.tool == "search" && c.args["pattern"].as_str() == Some(pattern.as_str()))
                    {
                        out.push(call("search", json!({"folder": root, "pattern": pattern})));
                    }
                }
            }
        }
    }
    if asks_about_an_agent(user) {
        // `status --short --branch`, not the git_status tool: the same branch and dirty files in a tenth of the time
        // (and substituted from RAM ProjectState when fresh).
        out.push(call("git", json!({"folder": root, "args": ["status", "--short", "--branch"]})));
        out.push(call("git", json!({"folder": root, "args": ["log", "-n", "5", "--stat"]})));
        out.push(call("git", json!({"folder": root, "args": ["diff", "--stat"]})));
        if asks_about_worktrees(user) {
            out.push(call("git", json!({"folder": root, "args": ["worktree", "list"]})));
            out.push(call("git", json!({"folder": root, "args": ["branch", "-vv"]})));
        }
    } else if asks_about_git(user) {
        // Pure Git status query: one fast local `git_status` (includePrs:false, 5s StatusCache) gives branch, dirty
        // files, ahead/behind, recent 5 commits, unpushed commits, unmerged branches, and remotes without `gh`.
        out.push(call("git_status", json!({"folder": root, "fetch": false, "includePrs": false})));
        if asks_about_worktrees(user) {
            out.push(call("git", json!({"folder": root, "args": ["worktree", "list"]})));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("aether-prefetch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src-tauri")).unwrap();
        std::fs::write(dir.join("src-tauri").join("Cargo.toml"), "[package]\n").unwrap();
        dir
    }
    fn shape(calls: &[Call]) -> Vec<String> {
        calls.iter().map(|c| format!("{} {}", c.tool, c.args.get("path").or(c.args.get("pattern")).or(c.args.get("args")).map(|v| v.to_string()).unwrap_or_default())).collect()
    }

    #[test]
    fn a_file_the_question_names_is_read_and_a_why_question_gets_its_history() {
        let dir = repo();
        let calls = seeds_in("¿Por qué [profile.dev] en src-tauri/Cargo.toml usa debug = \"line-tables-only\"?", &dir);
        assert_eq!(shape(&calls), [
            r#"read_file "src-tauri/Cargo.toml""#.to_owned(),
            r#"git ["log","-n","8","--format=%h %ad %s%n%b","--date=short","--","src-tauri/Cargo.toml"]"#.to_owned(),
        ]);
        assert!(calls.iter().all(|c| c.args["folder"] == dir.to_string_lossy().as_ref()));
        let what = seeds_in("¿Cuáles son los binarios definidos en src-tauri/Cargo.toml?", &dir);
        assert_eq!(shape(&what), [r#"read_file "src-tauri/Cargo.toml""#]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_is_not_there_or_points_outside_is_never_read() {
        let dir = repo();
        for user in ["lee docs/nada.md", "lee ../secreto.toml", "lee C:/Users/x/.ssh/config.toml", "lee /etc/conf.toml"] {
            assert!(seeds_in(user, &dir).iter().all(|c| c.tool != "read_file"), "{user}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn distinctive_names_are_searched_when_no_file_is_named_and_plain_words_never() {
        let dir = repo();
        let calls = seeds_in("¿Por qué el observador (aether-observer) y el host de terminales (--terminal-host) corren separados del cliente aether-tui?", &dir);
        assert_eq!(shape(&calls), [r#"search "aether-observer""#, r#"search "--terminal-host""#], "at most two");
        assert!(seeds_in("¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?", &dir).is_empty());
        assert!(seeds_in("hola", &dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_project_question_starts_from_the_readme_and_an_agent_question_or_a_greeting_does_not() {
        let dir = repo();
        std::fs::write(dir.join("README.md"), "# App\n").unwrap();
        let calls = seeds_in("¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?", &dir);
        assert_eq!(shape(&calls), [r#"read_file "README.md""#]);
        let both = seeds_in("¿Cuáles son los binarios definidos en src-tauri/Cargo.toml?", &dir);
        assert_eq!(shape(&both), [r#"read_file "src-tauri/Cargo.toml""#, r#"read_file "README.md""#], "the named file first");
        assert!(seeds_in("lee README.md por favor ahora", &dir).iter().filter(|c| c.args["path"] == "README.md").count() == 1, "never twice");
        assert!(seeds_in("hola, ¿qué tal?", &dir).is_empty());
        assert!(shape(&seeds_in("¿Qué está haciendo ahora mismo el agente activo?", &dir)).iter().all(|s| !s.contains("README")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_question_about_an_agent_s_state_with_its_session_read_answers_on_its_first_step() {
        let read = |tool: &str| Call { tool: tool.into(), args: json!({}) };
        let seeded = [read("git"), read("session_read"), read("session_read"), read("agent_tree")];
        for q in ["¿Qué está haciendo ahora mismo el agente activo y en qué archivos está trabajando?", "¿Por qué está haciendo esos cambios o eligiendo ese enfoque?",
                  "¿De qué manera lo está ejecutando (herramientas, comandos, subagentes o worktree)?", "¿Cuánto le falta para terminar según sus tareas o progreso observado?"] {
            assert!(answers_from_seeds(q, &seeded), "{q}");
        }
        for q in ["¿Puedes detener el agente que está haciendo eso?", "¿le mandas un mensaje al agente que está trabajando?", "dime qué está haciendo el agente",
                  "¿Cómo funcionan los frenos?"] {
            assert!(!answers_from_seeds(q, &seeded), "{q}");
        }
        assert!(!answers_from_seeds("¿Qué está haciendo el agente?", &seeded[..1]), "its session was not read: the steps it needs");
    }

    #[test]
    fn a_how_question_searches_the_names_the_readme_gives_for_its_topics() {
        let readme = "# App\n- **Frenos de seguridad en Rust:**\n  - Interruptor maestro.\n  - Exigen escribir `AUTORIZO PELIGRO` (el botón `1`).\n  - Bloqueo sobre rutas de credenciales (`.env`, `.git-credentials`).\n  - Registro de auditoría en SQLite (`action_audit_log`).\n- **Datos:** todo en `%APPDATA%\\radar_memory.db`.\n- **Motores:** `deepseek`.\n";
        let names = anchors("¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?", readme);
        assert_eq!(names, ["AUTORIZO PELIGRO", ".env", ".git-credentials", "action_audit_log"], "the block of the topic, no path with a variable, no one-character name");
        assert!(anchors("¿Cómo funciona?", readme).is_empty(), "no topic, no anchor");
        let dir = repo();
        std::fs::write(dir.join("README.md"), readme).unwrap();
        let calls = seeds_in("¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?", &dir);
        assert_eq!(shape(&calls), [r#"read_file "README.md""#, r#"search "AUTORIZO PELIGRO""#, r#"search ".env""#, r#"search ".git-credentials""#, r#"search "action_audit_log""#]);
        assert_eq!(shape(&seeds_in("¿Cuáles son los frenos de seguridad?", &dir)), [r#"read_file "README.md""#], "not a how question: no anchors");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cut_read_goes_on_to_the_offset_it_names_and_a_whole_one_stops() {
        let read = Call { tool: "read_file".into(), args: json!({"folder": "C:/p", "path": "README.md"}) };
        let cut = "[líneas 1–40 de 181 · caracteres 0–4075 de 12000]\ntexto\n…[recortado] Quedan 7925 caracteres: llama otra vez a read_file con \"offset\": 4075 para seguir leyendo.";
        let next = next_page(&read, cut).unwrap();
        assert_eq!(next.args, json!({"folder": "C:/p", "path": "README.md", "offset": 4075}));
        // Inside a JSON envelope the quotes are escaped; the offset is still found.
        assert_eq!(next_page(&read, &serde_json::to_string(cut).unwrap()).unwrap().args["offset"], 4075);
        assert!(next_page(&read, "# App\n").is_none());
        assert!(next_page(&Call { tool: "search".into(), args: json!({}) }, cut).is_none());
    }

    #[test]
    fn an_agent_question_gets_the_git_state_every_agent_answer_triangulates_with() {
        let dir = repo();
        let calls = seeds_in("¿Qué está haciendo ahora mismo el agente activo y en qué archivos está trabajando?", &dir);
        assert_eq!(shape(&calls), [
            r#"git ["status","--short","--branch"]"#.to_owned(), r#"git ["log","-n","5","--stat"]"#.to_owned(), r#"git ["diff","--stat"]"#.to_owned(),
        ]);
        assert!(seeds_in("¿qué hace el agente?", &dir.join("missing")).is_empty(), "no folder, no seeds");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_session_read_first_is_the_newest_observed_in_the_folder_from_its_own_store() {
        let event = |agent: Agent, source: Option<&str>, id: &str, project: &str, ts: u64| {
            let mut e = AgentEvent::new(agent, id, ts, crate::model::Kind::Message);
            e.project = Some(project.into());
            e.source = source.map(str::to_owned);
            e
        };
        // Seen after every file of the project was written: none of them is one its agents changed.
        const T0: u64 = 4_000_000_000_000;
        // The same folder spelled two ways: Windows ignores the case and takes either slash; elsewhere only a trailing slash differs.
        let (named, same, again) = if cfg!(windows) { (r"C:\Users\u\Aether", "C:/Users/u/Aether", r"c:\users\u\aether\") } else { ("/home/u/Aether", "/home/u/Aether", "/home/u/Aether/") };
        let folder = Path::new(named);
        let events = vec![
            event(Agent::Claude, None, "old", same, T0 + 1),
            event(Agent::Claude, Some("gentle-shell"), "gentle", again, T0 + 5),
            event(Agent::Codex, None, "elsewhere", "C:/other", T0 + 9),
        ];
        let read = agent_session(&events, folder).unwrap();
        assert_eq!(read.args, json!({"source": "pi", "sessionId": "gentle", "view": "index"}), "the same folder, written another way");
        let claude = agent_session(&events[..1], folder).unwrap();
        assert_eq!(claude.args["source"], "claude");
        assert!(agent_session(&events[2..], folder).is_none(), "nothing observed in the folder");
        // Through `seeds`: the index, the end of the text and the tree of that session, after the git state.
        let dir = repo();
        let mut here = events[0].clone();
        here.project = Some(dir.to_string_lossy().into_owned());
        let turn = TurnTarget { target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let calls = seeds("¿Qué está haciendo ahora mismo el agente activo?", &turn, &[here]);
        let tools: Vec<&str> = calls.iter().map(|c| c.tool.as_str()).collect();
        assert_eq!(tools, ["git", "git", "git", "session_read", "session_read", "agent_tree"]);
        assert_eq!((calls[4].args["view"].as_str(), calls[4].args["tail"].as_bool()), (Some("text"), Some(true)));
        assert_eq!(calls[5].args, json!({"sessionId": "old", "limit": 6}));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tool_event(session: &str, project: &Path, ts: u64, tool: &str, detail: &str) -> AgentEvent {
        let mut e = AgentEvent::new(Agent::Claude, session, ts, crate::model::Kind::ToolStart);
        e.project = Some(project.to_string_lossy().into_owned());
        e.tool = Some(tool.into());
        e.detail = Some(detail.into());
        e
    }

    #[test]
    fn an_agent_question_reads_the_files_its_agents_wrote_the_task_list_first_then_the_newest() {
        let dir = repo();
        for (name, text) in [("PLAN.md", "- [x] tablero\n- [ ] piezas\n"), ("game.js", "const W = 10;\n"), ("index.html", "<canvas>"), ("styles.css", "body{}"), ("data.json", "{}"), ("notes.txt", "x")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let abs = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let other = std::env::temp_dir().join("aether-prefetch-elsewhere");
        // Every file above was written before the agents were first seen: only their events name them.
        let t0 = crate::collector::now_ms() + 60_000;
        let events = vec![
            tool_event("live", &dir, t0, "Write", &abs("data.json")),
            tool_event("live", &dir, t0 + 1, "Write", &abs("PLAN.md")),
            tool_event("live", &dir, t0 + 2, "Write", &abs("index.html")),
            tool_event("live", &dir, t0 + 3, "Write", &format!("{} (+1)", abs("styles.css"))),
            // Another agent in the same folder, with a path relative to it and forward slashes.
            tool_event("second", &dir, t0 + 4, "Edit", "game.js"),
            tool_event("live", &dir, t0 + 5, "Edit", &abs("index.html")),
            tool_event("live", &dir, t0 + 6, "Bash", "node --test"),
            tool_event("live", &dir, t0 + 7, "Read", &abs("notes.txt")),
            tool_event("live", &dir, t0 + 8, "Write", &abs("deleted.js")),
            tool_event("live", &dir, t0 + 9, "Write", "../outside.js"),
            tool_event("elsewhere", &other, t0 + 10, "Write", "game.js"),
        ];
        assert_eq!(touched_files(&events, &dir), ["PLAN.md", "game.js", "index.html", "styles.css", "data.json"], "a task list, then code, then the newest written; never a read, a command, a missing file or one outside");
        let turn = TurnTarget { target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let calls = seeds("¿Cuánto le falta para terminar según sus tareas o progreso observado?", &turn, &events);
        let read: Vec<&str> = calls.iter().filter(|c| c.tool == "read_file").map(|c| c.args["path"].as_str().unwrap()).collect();
        assert_eq!(read, ["PLAN.md", "game.js", "index.html", "styles.css"], "at most four, after the session reads: {:?}", shape(&calls));
        assert_eq!(calls.last().unwrap().tool, "read_file");
        assert!(calls.iter().any(|c| c.tool == "session_read") && answers_from_seeds("¿Cuánto le falta para terminar según sus tareas o progreso observado?", &calls));
        // A file the question names is read once, not again as one the agent wrote.
        let named = seeds("¿Qué cambió el agente en game.js?", &turn, &events);
        assert_eq!(named.iter().filter(|c| c.args["path"] == "game.js").count(), 1, "{:?}", shape(&named));
        // S8: and its history in the agent's session, every edit with the words before it.
        let history = named.iter().find(|c| c.tool == "session_read" && c.args["file"] == "game.js").expect("the history of the named file");
        assert_eq!(history.args, json!({"source": "claude", "sessionId": "live", "file": "game.js", "pageChars": 8000}));
        assert_eq!(describe(history), "the agent's edits of game.js, each with the words it wrote before it");
        assert!(calls.iter().all(|c| c.args.get("file").is_none()), "a question that names no file reads no history");
        // A question that is not about an agent's work reads none of them.
        assert!(seeds("¿Cuáles son los binarios del proyecto?", &turn, &events).iter().all(|c| c.args["path"] != "PLAN.md"));
        // With text capture off the events keep no path: the files changed since the agents were first seen stand in.
        let blind: Vec<AgentEvent> = events.iter().cloned().map(|mut e| { e.detail = None; e }).collect();
        assert!(touched_files(&blind, &dir).is_empty(), "nothing changed since: {:?}", touched_files(&blind, &dir));
        std::fs::write(dir.join("board.js"), "// written by a command").unwrap();
        let later = std::time::UNIX_EPOCH + std::time::Duration::from_millis(t0 + 20);
        std::fs::File::options().write(true).open(dir.join("board.js")).unwrap().set_modified(later).unwrap();
        assert_eq!(touched_files(&blind, &dir), ["board.js"]);
        assert_eq!(touched_files(&events, &dir)[..2], ["PLAN.md", "board.js"], "next to the ones the events name, by when each changed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_named_without_its_folder_is_found_in_the_project_the_newest_when_several_share_the_name() {
        let dir = repo();
        std::fs::create_dir_all(dir.join("src").join("aether")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules").join("x")).unwrap();
        std::fs::write(dir.join("src").join("aether").join("prefetch.rs"), "fn seeds() {}").unwrap();
        std::fs::write(dir.join("node_modules").join("x").join("prefetch.rs"), "vendored").unwrap();
        let calls = seeds_in("¿Qué hace prefetch.rs?", &dir);
        assert_eq!(shape(&calls)[0], r#"read_file "src/aether/prefetch.rs""#, "never from node_modules");
        // Two of the same name: the one changed last.
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::write(dir.join("old").join("Cargo.toml"), "[package]\n").unwrap();
        let newest = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(dir.join("old").join("Cargo.toml")).unwrap().set_modified(newest).unwrap();
        assert_eq!(shape(&seeds_in("explícame Cargo.toml", &dir))[0], r#"read_file "old/Cargo.toml""#);
        // With its folder it is that one or nothing.
        assert!(seeds_in("lee docs/prefetch.rs", &dir).iter().all(|c| c.tool != "read_file"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_agent_question_reads_the_screen_of_the_live_hosted_agent_in_its_folder_and_no_other() {
        let dir = repo();
        let turn = TurnTarget { target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let session = |id: &str, program: &str, cwd: &str, started: u64, alive: bool| crate::terminal::protocol::SessionInfo {
            id: id.into(), program: program.into(), title: "t".into(), cwd: cwd.into(), linked_session_id: None, started_ms: started, alive, exit_code: None, idle_ms: None, agents: vec![] };
        let here = dir.to_string_lossy().replace('\\', "/");
        let sessions = [session("old", "claude", &here, 1, true), session("new", "claude", &here, 5, true), session("ended", "claude", &here, 9, false),
                        session("console", "shell", &here, 9, true), session("away", "claude", "C:/other", 9, true)];
        let seed = terminal_seed("¿Qué está haciendo ahora mismo el agente activo?", &turn, &sessions).expect("a screen to read");
        assert_eq!(seed.args, json!({"target": "t-new", "lines": 30}), "the newest live agent here, never a console, an ended one or another folder's");
        assert!(describe(&seed).contains("whether it waits on the user"));
        assert!(terminal_seed("¿Cuáles son los binarios del proyecto?", &turn, &sessions).is_none(), "not a question about an agent");
        assert!(terminal_seed("¿Qué está haciendo el agente?", &turn, &sessions[2..]).is_none(), "an ended one, a console and another folder's: none to read");
        // S10: with no session of it to read (an agy conversation names no folder yet), the files changed since its
        // terminal started are read too, a task list first; the screen alone answers the state question.
        for (name, text) in [("PLAN.md", "- [ ] tablero"), ("game.js", "let a;"), ("index.html", "<canvas>")] { std::fs::write(dir.join(name), text).unwrap(); }
        let blind = terminal_seeds("¿Qué está haciendo ahora mismo el agente activo?", &turn, &sessions, false);
        let read: Vec<&str> = blind.iter().filter(|c| c.tool == "read_file").filter_map(|c| c.args["path"].as_str()).collect();
        assert_eq!(read[..2], ["PLAN.md", "game.js"], "{read:?}");
        assert_eq!(terminal_seeds("¿Qué está haciendo ahora mismo el agente activo?", &turn, &sessions, true).len(), 1, "with its session, the screen only");
        assert!(answers_from_seeds("¿Qué está haciendo ahora mismo el agente activo?", &blind), "the screen and the files answer it on the first step");
        // A question reviewing a code file it names thinks deeper; one about the agent or a document does not.
        assert!(reviews_a_file("¿Qué hace game.js ahora mismo y qué le falta?") && reviews_a_file("¿qué bugs tiene src/app.js?"));
        assert!(!reviews_a_file("¿Qué está haciendo el agente?") && !reviews_a_file("¿Qué falta en PLAN.md?") && !reviews_a_file("Revisa game.js"));
        // Among several folders, the one the host runs a live agent in; none when two or none do.
        let other = std::path::PathBuf::from("C:/elsewhere");
        assert_eq!(hosted_choice("¿Qué hace el agente activo?", &[other.clone(), dir.clone()], &sessions), Some(dir.clone()));
        assert_eq!(hosted_choice("¿Cuáles son los binarios?", &[other.clone(), dir.clone()], &sessions), None, "not about an agent");
        assert_eq!(hosted_choice("¿Qué hace el agente activo?", &[other.clone(), dir.clone()], &sessions[2..4]), None, "an ended one and a console host no agent");
        assert_eq!(hosted_choice("¿Qué hace el agente activo?", &[std::path::PathBuf::from("C:/other"), dir.clone()], &sessions), None, "two candidates each with a live agent: still the user's choice");
        // An Antigravity session: its plain paged read and its tree, never an index, tail or file view it refuses.
        let mut agy = AgentEvent::new(Agent::Agy, "agy:c1", crate::collector::now_ms(), crate::model::Kind::Message);
        agy.project = Some(dir.to_string_lossy().into_owned());
        let calls = seeds("¿Qué hace game.js ahora mismo y qué le falta?", &turn, &[agy]);
        let reads: Vec<&Call> = calls.iter().filter(|c| c.tool == "session_read").collect();
        assert_eq!(reads.len(), 1, "{:?}", shape(&calls));
        assert_eq!(reads[0].args, json!({"source": "agy", "sessionId": "agy:c1"}));
        assert!(calls.iter().any(|c| c.tool == "agent_tree") && answers_from_seeds("¿Qué hace el agente ahora mismo?", &calls));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn asking_what_an_agent_touches_or_modified_is_a_question_about_its_state() {
        let read = |tool: &str| Call { tool: tool.into(), args: json!({}) };
        let seeded = [read("session_read"), read("agent_tree")];
        for q in ["¿Qué archivo está tocando ahora?", "¿Qué modificó el agente en el último cambio?", "¿Qué archivos editó?"] {
            assert!(asks_about_an_agent(q), "{q}");
            assert!(answers_from_seeds(q, &seeded), "{q}");
        }
    }

    #[test]
    fn anchors_rank_topic_blocks_skip_cli_noise_and_read_referenced_files() {
        let dir = repo();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("scripts").join("verify.mjs"), "// verify\n").unwrap();
        let readme = "# App\n- Si npm devuelve `E404`, usa `npm install -g` o `aether --help` para ver la respuesta.\n- **Verificación rápida y completa:** corre `scripts/verify.mjs` con `sccache`.\n";
        std::fs::write(dir.join("README.md"), readme).unwrap();
        let names = anchors("¿Cómo funciona la verificación rápida y completa en este proyecto y qué comandos ejecuta?", readme);
        assert_eq!(names, ["sccache"], "skips E404, npm install -g and aether --help");
        let calls = seeds_in("¿Cómo funciona la verificación rápida y completa en este proyecto y qué comandos ejecuta?", &dir);
        let shaped = shape(&calls);
        assert!(shaped.contains(&r#"read_file "scripts/verify.mjs""#.to_owned()), "{shaped:?}");
        assert!(shaped.contains(&r#"search "sccache""#.to_owned()), "{shaped:?}");
        assert!(!shaped.iter().any(|s| s.contains("E404") || s.contains("npm install") || s.contains("--help")), "{shaped:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn git_and_worktree_questions_seed_git_state_and_skip_unrelated_touched_files() {
        let dir = repo();
        std::fs::write(dir.join("README.md"), "# App\n").unwrap();
        std::fs::write(dir.join("theme.rs"), "pub const X: u8 = 1;\n").unwrap();
        let git_q = seeds_in("¿En qué rama estamos en este proyecto, qué cambios locales hay y cuáles fueron los últimos commits?", &dir);
        assert_eq!(git_q.len(), 1, "pure git status question seeds one fast local git_status: {:?}", shape(&git_q));
        assert_eq!(git_q[0].tool, "git_status");
        assert_eq!(git_q[0].args["fetch"], false);
        assert_eq!(git_q[0].args["includePrs"], false);
        assert!(answers_from_seeds("¿Cómo está este proyecto en git?", &git_q));
        let t0 = crate::collector::now_ms() + 60_000;
        let events = vec![tool_event("live", &dir, t0, "Edit", "theme.rs")];
        let turn = TurnTarget { target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let wt_q = seeds("¿Qué hizo el último agente que trabajó en este repositorio o en sus worktrees y qué falta por integrar?", &turn, &events);
        let wt_shape = shape(&wt_q);
        assert!(wt_shape.contains(&r#"git ["worktree","list"]"#.to_owned()), "{wt_shape:?}");
        assert!(wt_shape.contains(&r#"git ["branch","-vv"]"#.to_owned()), "{wt_shape:?}");
        assert!(wt_q.iter().all(|c| c.tool != "read_file"), "worktree/integration question does not flood prompt with unrelated touched files: {wt_shape:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn how_it_works_question_containing_que_hace_is_not_treated_as_single_step_agent_state() {
        let q = "¿Cómo invoca AETHER al motor agy internamente y qué hace si intenta usar herramientas nativas?";
        let read = |tool: &str| Call { tool: tool.into(), args: json!({}) };
        let seeded = [read("git"), read("session_read"), read("agent_tree")];
        assert!(asks_how(q));
        assert!(!asks_about_an_agent(q));
        assert!(!answers_from_seeds(q, &seeded), "must keep tool steps to read implementation files");
        let dir = repo();
        std::fs::create_dir_all(dir.join("src-tauri").join("src")).unwrap();
        std::fs::write(dir.join("src-tauri").join("src").join("assistant_agy.rs"), "pub struct AgyProvider;\n").unwrap();
        std::fs::write(dir.join("src-tauri").join("src").join("assistant_agy_tests.rs"), "// tests\n").unwrap();
        let calls = seeds_in(q, &dir);
        let shaped = shape(&calls);
        assert!(shaped.contains(&r#"read_file "src-tauri/src/assistant_agy.rs""#.to_owned()), "{shaped:?}");
        assert!(!shaped.iter().any(|s| s.contains("assistant_agy_tests.rs")), "skips test files: {shaped:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn broad_codex_status_seeds_a_tree_with_all_seven_observed_sessions() {
        use crate::aether::{agents, context, parse_tree_args};
        use crate::model::Kind;

        let question = "¿Cómo van los 7 agentes de Codex?";
        let ids = ["cx-1", "cx-2", "cx-3", "cx-4", "cx-5", "cx-6", "cx-7"];
        let events: Vec<_> = ids.iter().enumerate().map(|(i, &id)| {
            AgentEvent::new(Agent::Codex, id, 100 + i as u64, Kind::Prompt)
        }).collect();
        let target = TurnTarget { target: CodeTarget::Unresolved, recognized: vec![], roots: vec![], pointed: Default::default(), said: question.into() };
        assert!(explicit_source(question));
        let calls = seeds(question, &target, &events);
        let tools: Vec<_> = calls.iter().map(|call| call.tool.as_str()).collect();
        assert_eq!(tools, ["agent_tree", "session_read", "session_read", "session_read", "session_read"]);
        let details: Vec<_> = calls[1..].iter().map(|call| {
            (call.args["source"].as_str(), call.args["sessionId"].as_str(), call.args["view"].as_str())
        }).collect();
        assert_eq!(details, [
            (Some("codex"), Some("cx-7"), Some("index")),
            (Some("codex"), Some("cx-7"), Some("text")),
            (Some("codex"), Some("cx-6"), Some("index")),
            (Some("codex"), Some("cx-6"), Some("text")),
        ]);

        // Project the actual seeded tree with the stage-zero budget, without opening transcript stores.
        let (session, limit) = parse_tree_args(&calls[0].args).unwrap();
        let tree = agents::tree(&events, &|_| Vec::new(), 200, &agents::Query {
            session, limit, budget: context::TOOL_RESULT_BYTES - 128 - 64, missions: &[],
        });
        let mut observed: Vec<_> = tree["orchestrators"].as_array().unwrap().iter()
            .map(|row| row["sessionId"].as_str().unwrap()).collect();
        observed.sort_unstable();
        assert_eq!(observed, ids, "the seeded tree must include the oldest Codex session too");
        assert_eq!(tree["truncated"], false);
    }

    #[test]
    fn unaccented_harness_question_seeds_tree_and_harness_sessions_without_readme() {
        let q = "que esta haciendo gentle shell ahora mismo, con que objetivo";
        assert!(asks_about_an_agent(q));
        assert_eq!(named_harness(q), Some("pi"));
        let dir = repo();
        std::fs::write(dir.join("README.md"), "# App\n").unwrap();
        assert!(shape(&seeds_in(q, &dir)).iter().all(|s| !s.contains("README")), "never reads README for a live harness question");
        let mut gs1 = AgentEvent::new(Agent::Claude, "gs-1", 100, crate::model::Kind::Message);
        gs1.source = Some("gentle-shell".into());
        gs1.project = Some("C:/wt/one".into());
        let mut gs2 = AgentEvent::new(Agent::Agy, "gs-2", 200, crate::model::Kind::Message);
        gs2.source = Some("gentle-shell".into());
        gs2.project = Some("C:/wt/two".into());
        let mut other = AgentEvent::new(Agent::Codex, "cx-1", 300, crate::model::Kind::Message);
        other.project = Some("C:/wt/three".into());
        let ambig = TurnTarget { target: CodeTarget::Ambiguous { candidates: vec![dir.clone()], reason: "multiple_actors" }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let calls = seeds(q, &ambig, &[gs1, gs2, other]);
        assert_eq!(calls[0].tool, "agent_tree");
        let read_ids: Vec<&str> = calls.iter().filter(|c| c.tool == "session_read").filter_map(|c| c.args["sessionId"].as_str()).collect();
        assert_eq!(read_ids, ["gs-2", "gs-2", "gs-1", "gs-1"], "reads index + tail of the 2 newest Gentle Shell sessions, ignoring codex");
        // Cold observer (only agy events in memory when asking about Gentle Shell): seeds session_list + agent_tree, never agy or unrelated files.
        let mut agy = AgentEvent::new(Agent::Agy, "agy:self", 400, crate::model::Kind::Message);
        agy.project = Some(dir.to_string_lossy().into_owned());
        let resolved = TurnTarget { target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None }, recognized: vec![dir.clone()], roots: vec![], pointed: Default::default(), said: String::new() };
        let cold = seeds(q, &resolved, &[agy]);
        let cold_tools: Vec<&str> = cold.iter().map(|c| c.tool.as_str()).collect();
        assert_eq!(cold_tools, ["session_list", "agent_tree"], "never reads unrelated agy session or files: {:?}", shape(&cold));
        // Cold-observer follow-ups read the top 2 root sessions directly (index + direct tail without view for pi).
        let list_payload = r#"{"sessions":[{"id":"child-1","parentSessionId":"root-1"},{"id":"root-1","parentSessionId":null},{"id":"root-2","parentSessionId":null},{"id":"root-3","parentSessionId":null}]}"#;
        let follow = session_list_followups(&cold[0], list_payload);
        let follow_ids: Vec<&str> = follow.iter().filter_map(|c| c.args["sessionId"].as_str()).collect();
        assert_eq!(follow_ids, ["root-1", "root-1", "root-2", "root-2"], "{follow:?}");
        assert_eq!(follow[0].args["view"], "index");
        assert!(follow[1].args["tail"] == true && follow[1].args.get("view").is_none(), "pi tail uses direct read_tail: {:?}", follow[1]);
        assert!(describe(&cold[0]).contains("Gentle Shell"), "{}", describe(&cold[0]));
        // Everyday informal phrasings: plural filename token matching and keeping live-agent questions in agent mode.
        assert!(asks_how("como mantiene aether los terminales abiertos cuando cierro la app"));
        assert!(asks_how("cuentame que base de datos usamos en este proyecto"));
        assert!(asks_about_an_agent("cuentame como va gentle shell"));
        assert!(asks_about_an_agent("explicame que esta haciendo gentle shell"));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src").join("terminal_host.rs"), "pub fn run() {}\n").unwrap();
        let term_seeds = shape(&seeds_in("como mantiene aether los terminales abiertos cuando cierro la app", &dir));
        assert!(term_seeds.contains(&r#"read_file "src/terminal_host.rs""#.to_owned()), "{term_seeds:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn git_repo_fast_path_respects_gitignore_secret_paths_and_symlinks_and_falls_back_for_non_git() {
        let dir = std::env::temp_dir().join(format!("aether-prefetch-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("ignored_dir")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules").join("pkg")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();

        let run_git = |args: &[&str]| {
            let status = std::process::Command::new("git").current_dir(&dir).args(args).status().unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&["init", "-q", "-b", "main"]);
        run_git(&["config", "user.name", "Test"]);
        run_git(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(dir.join(".gitignore"), "ignored_dir/\nignored.rs\n").unwrap();
        std::fs::write(dir.join("src").join("alpha.rs"), "pub fn alpha() {}\n").unwrap();
        std::fs::write(dir.join("src").join("deleted.rs"), "pub fn gone() {}\n").unwrap();
        std::fs::write(dir.join("ignored.rs"), "pub fn ignored() {}\n").unwrap();
        std::fs::write(dir.join("ignored_dir").join("skip.rs"), "pub fn skip() {}\n").unwrap();
        std::fs::write(dir.join(".env"), "API_KEY=secret\n").unwrap();
        std::fs::write(dir.join("secrets.json"), "{}\n").unwrap();
        std::fs::write(dir.join("auth.json"), "{}\n").unwrap();
        std::fs::write(dir.join("node_modules").join("pkg").join("vendored.rs"), "// v\n").unwrap();
        std::fs::write(dir.join(".hidden").join("hid.rs"), "// h\n").unwrap();
        run_git(&["add", "-f", ".gitignore", "src/alpha.rs", "src/deleted.rs", ".env", "secrets.json", "auth.json", "node_modules/pkg/vendored.rs", ".hidden/hid.rs"]);
        run_git(&["commit", "-q", "-m", "init"]);
        // Untracked non-ignored file + deleted-from-worktree tracked file.
        std::fs::write(dir.join("src").join("beta.rs"), "pub fn beta() {}\n").unwrap();
        std::fs::remove_file(dir.join("src").join("deleted.rs")).unwrap();

        // Create an outside directory and link it inside `src/linked_out` via a symlink/junction to verify confinement.
        let outside = std::env::temp_dir().join(format!("aether-prefetch-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("outside_leak.rs"), "pub fn leak() {}\n").unwrap();
        let linked_dir = dir.join("src").join("linked_out");
        #[cfg(windows)]
        let linked_ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&linked_dir)
            .arg(&outside)
            .status()
            .is_ok_and(|s| s.success());
        #[cfg(unix)]
        let linked_ok = std::os::unix::fs::symlink(&outside, &linked_dir).is_ok();

        // Confirm the Git fast-path itself succeeds and respects the entry cap.
        let fast_paths = git_source_paths(&dir).expect("Git fast-path must activate inside a Git repo");
        assert!(fast_paths.iter().any(|p| p == "src/alpha.rs"), "{fast_paths:?}");
        assert!(fast_paths.iter().any(|p| p == "src/beta.rs"), "{fast_paths:?}");
        assert!(!fast_paths.iter().any(|p| p == "ignored.rs" || p == ".env" || p == "secrets.json"), "{fast_paths:?}");
        let capped = git_source_paths_bounded(&dir, 1, GIT_LIST_TIMEOUT).expect("bounded fast-path");
        assert_eq!(capped.len(), 1, "entry cap must bound git ls-files output");

        assert_eq!(find_by_name(&dir, "alpha.rs").as_deref(), Some("src/alpha.rs"));
        assert_eq!(find_by_name(&dir, "beta.rs").as_deref(), Some("src/beta.rs"));
        assert_eq!(find_by_name(&dir, "deleted.rs"), None, "tracked-but-deleted file must not resolve");
        assert_eq!(find_by_name(&dir, "ignored.rs"), None, "gitignored file must be excluded");
        assert_eq!(find_by_name(&dir, "skip.rs"), None, "gitignored dir must be excluded");
        assert_eq!(find_by_name(&dir, ".env"), None, "secret file .env must be excluded");
        assert_eq!(find_by_name(&dir, "secrets.json"), None, "secret file secrets.json must be excluded");
        assert_eq!(find_by_name(&dir, "auth.json"), None, "secret file auth.json must be excluded");
        assert_eq!(find_by_name(&dir, "vendored.rs"), None, "NOT_SOURCE dir must be excluded even when tracked");
        assert_eq!(find_by_name(&dir, "hid.rs"), None, "hidden dir must be excluded even when tracked");
        if linked_ok {
            let dir_canon = dir.canonicalize().unwrap();
            let mut dir_cache = std::collections::HashMap::new();
            assert_eq!(
                verify_safe_file(&dir, &dir_canon, "src/linked_out/outside_leak.rs", &mut dir_cache),
                None,
                "verify_safe_file must reject files reached through a symlink/junction"
            );
            assert_eq!(find_by_name(&dir, "outside_leak.rs"), None, "symlink/junction target outside repo must be excluded");
            let recent = changed_since(&dir, 0);
            assert!(!recent.iter().any(|(p, _)| p.contains("outside_leak.rs")), "{recent:?}");
        }

        // topic_code_files & changed_since work cleanly via the Git fast-path.
        let topics = topic_code_files("como funciona alpha en este proyecto", &dir);
        assert_eq!(topics, ["src/alpha.rs"]);
        let recent = changed_since(&dir, 0);
        assert!(recent.iter().any(|(p, _)| p == "src/alpha.rs") && recent.iter().any(|(p, _)| p == "src/beta.rs"), "{recent:?}");
        assert!(!recent.iter().any(|(p, _)| p == ".env" || p == "secrets.json" || p == "ignored.rs" || p == "src/deleted.rs"), "{recent:?}");

        // Non-Git folder falls back cleanly to directory walk while enforcing the same secret & symlink rules.
        let non_git = std::env::temp_dir().join(format!("aether-prefetch-nongit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(non_git.join("src")).unwrap();
        std::fs::write(non_git.join("src").join("plain.rs"), "pub fn plain() {}\n").unwrap();
        std::fs::write(non_git.join(".env"), "TOKEN=x\n").unwrap();
        std::fs::write(non_git.join("secrets.json"), "{}\n").unwrap();
        assert!(git_source_paths(&non_git).is_none(), "non-Git folder must skip git fast-path");
        assert_eq!(find_by_name(&non_git, "plain.rs").as_deref(), Some("src/plain.rs"));
        assert_eq!(find_by_name(&non_git, ".env"), None, "FS fallback must also exclude .env");
        assert_eq!(find_by_name(&non_git, "secrets.json"), None, "FS fallback must also exclude secrets.json");

        // Corrupt/invalid `.git` pointer causes git ls-files to fail and seamlessly fall back to directory walk.
        std::fs::write(non_git.join(".git"), "gitdir: /nonexistent/corrupt/path\n").unwrap();
        assert!(git_source_paths(&non_git).is_none(), "corrupt .git must trigger fallback");
        assert_eq!(find_by_name(&non_git, "plain.rs").as_deref(), Some("src/plain.rs"), "fallback must still find plain.rs");

        if linked_ok {
            #[cfg(windows)]
            let _ = std::fs::remove_dir(&linked_dir);
            #[cfg(unix)]
            let _ = std::fs::remove_file(&linked_dir);
        }
        let _ = std::fs::remove_dir_all(outside);
        let _ = std::fs::remove_dir_all(non_git);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prefetch_budget_cap_and_session_miss_guards_enforce_bounds() {
        assert_eq!(PREFETCH_BUDGET_MS, 350);
        assert_eq!(PREFETCH_MAX_BYTES, 16 * 1024);

        let big = format!("cabecera-línea-1\n{}", "línea de texto con acentos\n".repeat(900));
        assert!(big.len() > PREFETCH_MAX_BYTES);
        let (clipped, was_clipped) = clip_prefetch_envelope(&big, PREFETCH_MAX_BYTES);
        assert!(was_clipped);
        assert!(clipped.len() <= PREFETCH_MAX_BYTES, "clipped len {}", clipped.len());
        assert!(clipped.starts_with("cabecera-línea-1\n"), "must preserve head");
        assert!(clipped.ends_with(PREFETCH_CAP_NOTE));
        assert_eq!(clip_prefetch_envelope("short", 100), ("short".to_owned(), false));
        assert_eq!(clip_prefetch_envelope("anything", 0), (String::new(), true));

        let read_call = Call { tool: "session_read".into(), args: json!({"source": "claude", "sessionId": "sess-ctrl", "view": "index"}) };
        assert_eq!(session_read_key(&read_call), Some(("claude", "sess-ctrl")));
        assert_eq!(session_read_key(&Call { tool: "git".into(), args: json!({}) }), None);
        assert!(is_session_miss(r#"{"error":"session not found: sess-ctrl"}"#));
        assert!(is_session_miss("Sesión no encontrada en el almacén."));
        assert!(!is_session_miss("{\"messages\":[{\"role\":\"user\"}]}"));

        // session_list_followups skips unreadable/missing rows and stays bounded to <= 2 targets.
        let list_call = Call { tool: "session_list".into(), args: json!({"source": "claude", "limit": 10}) };
        let payload = r#"{"sessions":[
            {"id":"missing-1","parentSessionId":null,"readable":false},
            {"id":"ghost-2","parentSessionId":null,"path":"C:/nonexistent/aether-missing-transcript.jsonl"},
            {"id":"ok-1","parentSessionId":null},
            {"id":"ok-2","parentSessionId":null},
            {"id":"ok-3","parentSessionId":null}
        ]}"#;
        let follow = session_list_followups(&list_call, payload);
        let ids: Vec<&str> = follow.iter().filter_map(|c| c.args["sessionId"].as_str()).collect();
        assert_eq!(ids, ["ok-1", "ok-1", "ok-2", "ok-2"]);
    }

    #[test]
    fn explicit_source_enables_git_and_anchored_how_without_breaking_generic_questions() {
        assert!(explicit_source("¿En qué rama estamos y cuáles fueron los últimos commits?"));
        assert!(explicit_source("¿Qué cambios locales hay en el proyecto?"));
        assert!(explicit_source("¿Cómo funciona aether-observer internamente?"));
        assert!(explicit_source("¿Cómo funciona `status_brief` internamente?"));
        // Generic questions & web queries must NOT trigger automatic prefetch.
        assert!(!explicit_source("¿Qué hace este repositorio?"));
        assert!(!explicit_source("¿Quién es Inés Lagos?"));
        assert!(!explicit_source("¿Cómo funciona este proyecto?"));
        assert!(!explicit_source("¿Qué tareas pendientes tengo?"));
        assert!(!explicit_source("Busca en internet cómo funciona `aether-observer`"));
    }

    #[test]
    fn pure_status_questions_omit_touched_files_while_file_review_keeps_them() {
        let dir = repo();
        std::fs::write(dir.join("README.md"), "# Control\n").unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src").join("config.rs"), "pub const X: u8 = 1;\n").unwrap();
        let t0 = crate::collector::now_ms() + 60_000;
        let events = vec![tool_event("live", &dir, t0, "Edit", "README.md")];
        let turn = TurnTarget {
            target: CodeTarget::Resolved { target: dir.clone(), via: super::super::Via::Unique, actor: None },
            recognized: vec![dir.clone()],
            roots: vec![],
            pointed: Default::default(),
            said: String::new(),
        };

        let status_calls = seeds("¿Qué está haciendo el agente activo con src/config.rs ahora mismo?", &turn, &events);
        let status_files: Vec<&str> = status_calls.iter()
            .filter(|c| c.tool == "read_file")
            .filter_map(|c| c.args["path"].as_str())
            .collect();
        assert_eq!(status_files, ["src/config.rs"], "pure status keeps named file but omits unrelated touched README.md");

        let review_calls = seeds("¿Qué archivos tocó el agente y qué cambió?", &turn, &events);
        assert!(review_calls.iter().any(|c| c.tool == "read_file" && c.args["path"] == "README.md"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn git_source_paths_cache_hits_and_invalidates_on_index_mtime_change() {
        let dir = std::env::temp_dir().join(format!("aether-prefetch-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let run_git = |args: &[&str]| {
            let status = std::process::Command::new("git").current_dir(&dir).args(args).status().unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&["init", "-q", "-b", "main"]);
        run_git(&["config", "user.name", "Test"]);
        run_git(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(dir.join("src").join("one.rs"), "pub fn one() {}\n").unwrap();
        run_git(&["add", "src/one.rs"]);
        run_git(&["commit", "-q", "-m", "init"]);

        let first = git_source_paths(&dir).expect("initial git_source_paths");
        assert!(first.iter().any(|p| p == "src/one.rs"));
        let second = git_source_paths(&dir).expect("cached git_source_paths");
        assert_eq!(first, second);

        // Stage a new file and advance `.git/index` mtime so invalidation is deterministic even on coarse filesystems.
        std::fs::write(dir.join("src").join("two.rs"), "pub fn two() {}\n").unwrap();
        run_git(&["add", "src/two.rs"]);
        let idx = dir.join(".git").join("index");
        let bumped = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&idx).unwrap().set_modified(bumped).unwrap();

        let third = git_source_paths(&dir).expect("refreshed git_source_paths");
        assert!(third.iter().any(|p| p == "src/two.rs"), "index mtime change must invalidate cache: {third:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pc_performance_queries_prefetch_pc_status_without_agent_hijack_and_skip_cloud_vm() {
        let unresolved = TurnTarget { target: CodeTarget::Unresolved, recognized: vec![], roots: vec![], pointed: Default::default(), said: String::new() };
        for q in [
            "¿Podrías decirme el rendimiento de mi PC?",
            "podrias decirme el rendimiento de mi pc",
            "como va el uso de mi pc, esta muy mal de rendimiento?",
            "¿cuánta RAM libre tengo?",
            "¿qué está gastando tanta memoria?",
        ] {
            assert!(asks_about_pc(q), "{q}");
            assert!(explicit_source(q), "{q}");
            assert!(!asks_about_an_agent(q), "must never hijack PC query as agent query: {q}");
            let calls = seeds(q, &unresolved, &[]);
            assert_eq!(calls.len(), 1, "{q}: {calls:?}");
            assert_eq!(calls[0].tool, "pc_status");
            assert!(answers_from_seeds(q, &calls), "{q}");
        }
        for not_pc in [
            "¿Cómo está la CPU de la VM en la nube?",
            "¿Cómo funciona la memoria en Engram?",
            "¿Cómo funciona el rendimiento de este proyecto?",
            "¿Cómo está este proyecto en git?",
        ] {
            assert!(!asks_about_pc(not_pc), "must not misclassify as local PC query: {not_pc}");
        }
    }

    #[test]
    fn natural_spanish_how_questions_enable_prefetch_with_topic_code_and_search() {
        assert!(explicit_source("¿Cómo funciona el carrito de compras?"));
        assert!(explicit_source("como funciona la autenticacion"));
        assert!(!explicit_source("¿Cómo funciona este proyecto?"));

        let dir = repo();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src").join("carrito.ts"), "export function addItem() {}\n").unwrap();
        let calls = seeds_in("¿Cómo funciona el carrito?", &dir);
        let shaped = shape(&calls);
        assert!(shaped.contains(&r#"read_file "src/carrito.ts""#.to_owned()), "{shaped:?}");
        assert!(shaped.contains(&r#"search "carrito""#.to_owned()), "{shaped:?}");
        assert!(synthesis_hint("¿Cómo funciona el carrito?", &calls).is_some_and(|h| h.contains("without running extra list_dir or search")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hyphenated_project_name_never_triggers_search_on_git_status_or_how_works_and_emits_tailored_hints() {
        let base = std::env::temp_dir().join(format!("aether-prefetch-named-{}", uuid::Uuid::new_v4()));
        let git_dir = base.join("alpha-git-123456");
        std::fs::create_dir_all(&git_dir).unwrap();
        let git_q = "¿Cómo está el proyecto alpha-git-123456 en git?";
        let git_calls = seeds_in(git_q, &git_dir);
        assert_eq!(git_calls.len(), 1, "pure git status must seed ONLY git_status, never search: {:?}", shape(&git_calls));
        assert_eq!(git_calls[0].tool, "git_status");
        assert_eq!(git_calls[0].args["fetch"], false);
        assert_eq!(git_calls[0].args["includePrs"], false);
        assert!(synthesis_hint(git_q, &git_calls).is_some_and(|h| h.contains("git_status") && h.contains("without calling")));

        let how_dir = base.join("nova-router-123456");
        std::fs::create_dir_all(how_dir.join("src")).unwrap();
        std::fs::write(how_dir.join("README.md"), "# nova-router-123456\nDispatcher in `src/dispatcher.rs`.\n").unwrap();
        std::fs::write(how_dir.join("src/dispatcher.rs"), "pub fn dispatch() {}\n").unwrap();
        let how_q = "¿Cómo funciona el dispatcher del proyecto nova-router-123456?";
        let how_calls = seeds_in(how_q, &how_dir);
        assert!(!how_calls.iter().any(|c| c.tool == "search" && c.args["pattern"] == "nova-router-123456"), "must skip searching own repo folder name: {:?}", shape(&how_calls));
        assert!(how_calls.iter().any(|c| c.tool == "read_file" && c.args["path"] == "src/dispatcher.rs"), "{:?}", shape(&how_calls));
        assert!(synthesis_hint(how_q, &how_calls).is_some_and(|h| h.contains("without running extra list_dir or search")));

        let pc_q = "¿Podrías decirme el rendimiento de mi PC?";
        let unresolved = TurnTarget { target: CodeTarget::Unresolved, recognized: vec![], roots: vec![], pointed: Default::default(), said: String::new() };
        let pc_calls = seeds(pc_q, &unresolved, &[]);
        assert_eq!(pc_calls.len(), 1);
        assert_eq!(pc_calls[0].tool, "pc_status");
        assert!(synthesis_hint(pc_q, &pc_calls).is_some_and(|h| h.contains("pc_status") && h.contains("without calling")));

        let _ = std::fs::remove_dir_all(base);
    }
}
