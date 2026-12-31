//! A routing hint and a backstop against opening a coding agent for a simple operation.
//! This never authorizes, rewrites, or executes a command. The chosen tool still has all its own gates.
use crate::aether::investigation_intent;
use super::command::Recipe;

pub(in crate::aether) const NUDGE: &str = "[AETHER: Do not offer or start an agent for this routine request. Use this chat's guarded tools now: read_file/search or git for local inspection, run_operation for one general command, project_process for a server or local build, cloud_machine for a VM build, and publish_branches for pushing. Ask only for a genuinely missing fact.]\n";

/// Narrow on purpose: leave explicit delegation and mixed development tasks on the normal route.
pub(in crate::aether) fn direct_tool(request: &str) -> Option<&'static str> {
    routine(request, None)
}

/// A build question is not an invitation to delegate, even when it has no direct local route.
pub(in crate::aether) fn routine_hint(request: &str) -> Option<&'static str> {
    routine(request, Some("project_process solo para el PC o cloud_machine para la VM; pregunta primero si falta el destino"))
}

/// A conditional agent request is not authorization to skip the check.
pub(in crate::aether) fn delegate_on_failure(request: &str) -> bool {
    let folded = investigation_intent::fold(request);
    ["si falla ", "si vuelve a fallar ", "if it fails ", "on failure "].iter()
        .any(|prefix| folded.split_once(prefix).is_some_and(|(_, next)| requires_agent(next)))
}

/// Positive, unambiguous user direction to create/use an agent or mission, or
/// to hand off clearly extensive development. Questions and mentions are not directions.
pub(in crate::aether) fn requires_agent(request: &str) -> bool {
    // Only inspect a direction at the start. Its payload can be long, quoted or contain
    // negatives ("crea un agente para ver por qué no funciona") without negating the verb.
    let lead = request.trim_start();
    if lead.starts_with(['"', '\'', '`', '«', '“']) { return false; }
    let text = investigation_intent::fold(lead);
    let words = text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>();
    if words.is_empty() { return false; }
    let joined = words.join(" ");
    let mut task = words.as_slice();
    loop {
        task = match task {
            ["por", "favor", rest @ ..] | ["please", rest @ ..] => rest,
            ["quiero" | "necesito", "que", rest @ ..] | ["quiero" | "necesito", rest @ ..]
                | ["i", "want", "you", "to", rest @ ..] | ["i", "want", "to", rest @ ..]
                | ["i", "need", "to", rest @ ..] => rest,
            ["can" | "could" | "would", "you", rest @ ..] => rest,
            ["me" | "puedes" | "podrias", rest @ ..] => rest,
            _ => break,
        };
    }
    if task.len() == words.len() && (lead.starts_with('¿') || lead.ends_with('?')) { return false; }
    let asks_for_agent = task.first().is_some_and(|word| matches!(*word,
        "crea" | "crear" | "creame" | "crees" | "inicia" | "iniciar" | "inicies" | "lanza" | "lanzar" | "lances"
        | "despacha" | "despachar" | "despaches" | "delega" | "delegar" | "delegues" | "usa" | "usar" | "uses"
        | "abre" | "open" | "create" | "start" | "launch" | "dispatch" | "delegate" | "spawn"))
        && task[1..].iter().find(|word| !matches!(**word,
            "a" | "an" | "un" | "una" | "el" | "la" | "otro" | "otra" | "nuevo" | "nueva" | "new" | "another" | "the" | "al"
            | "en" | "con" | "with" | "to" | "este" | "esto" | "this"))
            .is_some_and(|word| matches!(*word,
                "agente" | "agentes" | "agent" | "agents" | "mision" | "misiones" | "mission" | "missions"));
    if asks_for_agent { return true; }
    // A named addressee ("pídele a Codex que…") or an explicitly requested
    // agent acting on the work is not the same as mentioning one in a log.
    if matches!(task,
        ["pidele" | "pide" | "encarga" | "encargale" | "dile", "a", "codex" | "claude" | "opencode" | "agy", ..]
        | ["ask" | "tell", "codex" | "claude" | "opencode" | "agy", ..]) {
        return true;
    }
    if matches!(task.first().copied(), Some(
        "compila" | "compilar" | "instala" | "instalar" | "ejecuta" | "revisa" | "arregla"
        | "corrige" | "haz" | "prueba" | "configura" | "implementa" | "desarrolla"
        | "build" | "compile" | "install" | "run" | "check" | "fix" | "test" | "review" | "implement"))
        && task.windows(3).any(|clause| matches!(clause, ["con", "un", "agente"] | ["with", "an", "agent"])) {
        return true;
    }

    // A deterministic guard only catches obviously broad development. Smaller or unclear
    // work remains the model's decision rather than growing a keyword-based classifier.
    let development = task.first().is_some_and(|word| matches!(*word,
        "implementa" | "implementar" | "desarrolla" | "desarrollar" | "construye" | "construir"
        | "refactoriza" | "refactorizar" | "reescribe" | "reescribir" | "migrate" | "migrar"
        | "implement" | "develop" | "build" | "refactor" | "rewrite" | "create"));
    let extensive = [
        "todo el proyecto", "todo el repositorio", "proyecto completo", "aplicacion completa",
        "sistema completo", "en toda la base de codigo", "multiples modulos",
        "entire project", "entire repository", "whole codebase", "complete application",
        "complete system", "multiple modules", "large scale",
    ].iter().any(|cue| joined.contains(cue))
        || ((joined.contains("desde cero") || joined.contains("from scratch"))
            && task.iter().any(|word| matches!(*word, "proyecto" | "sistema" | "aplicacion" | "app" | "project" | "system" | "application")));
    // "Build the entire project" normally means compile, not implement.
    if task.first() == Some(&"build") && !joined.contains("from scratch") && !joined.contains("complete application") && !joined.contains("complete system") {
        return false;
    }
    development && extensive
}

fn routine(request: &str, build: Option<&'static str>) -> Option<&'static str> {
    if request.len() > 640 || request.contains(['\r', '\n']) { return None; }
    // Compiling in a machine of the user is not a process of this PC.
    if crate::aether::compute::auto::guide::named(request) { return None; }
    if requires_agent(request) || delegate_on_failure(request) { return None; }
    let text = investigation_intent::fold(request);
    let words = text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let has = |set: &[&str]| words.iter().any(|word| set.contains(word));
    // A routine first step does not make the rest of a mixed request routine.
    // Leave development scope to the model unless an agent is explicitly required.
    for (i, word) in words.iter().enumerate() {
        if !matches!(*word, "y" | "luego" | "despues" | "and" | "then") { continue; }
        let rest = &words[i + 1..];
        if requires_agent(&rest.join(" ")) || matches!(rest.first().copied(),
            Some("corrige" | "arregla" | "modifica" | "implementa" | "desarrolla" | "agrega" | "anade" |
                "escribe" | "refactoriza" | "fix" | "implement" | "rewrite" | "write" | "refactor")) {
            return None;
        }
    }
    let mut task = words.as_slice();
    loop {
        task = match task {
            ["por", "favor", rest @ ..] | ["quiero" | "necesito", "que", rest @ ..] => rest,
            ["me" | "puedes" | "podrias" | "please" | "can" | "you" | "haz" | "ejecuta", rest @ ..] => rest,
            _ => break,
        };
    }

    let tool = match task {
        ["git", "push", ..] | ["push", ..] => "publish_branches",
        ["sube" | "subir" | "publica" | "publicar", ..] if has(&["git", "origin", "github", "rama", "ramas"]) => "publish_branches",
        ["git", "switch" | "pull" | "add" | "commit" | "merge", ..] | ["pull" | "commit" | "commitea" | "comitea", ..] => super::TOOL,
        ["fusiona" | "fusionar" | "mergea" | "merge" | "integra", ..]
            if has(&["rama", "ramas", "branch", "branches", "main"]) && !has(&["cloud", "develop", "worktrees", "misiones"]) => super::TOOL,
        ["un" | "el", "commit", ..] | ["crea" | "crear", "un" | "el", "commit", ..] => super::TOOL,
        ["prepara" | "stage", ..] if has(&["commit", "archivos", "files"]) => super::TOOL,
        ["trae" | "traer" | "actualiza", ..] if has(&["git", "cambios", "origin", "github"]) => super::TOOL,
        ["cambia" | "cambiar" | "cambiate" | "switch", ..] if has(&["rama", "branch"]) => super::TOOL,
        ["levanta" | "levantar" | "levantes" | "arranca" | "inicia" | "iniciar" | "start" | "run", ..]
            if has(&["servidor", "server", "dev", "serve", "preview"]) => super::TOOL,
        // Never route an unspecified build to this PC or mistake a branch named "build" for one.
        ["compila" | "compilar" | "compiles" | "recompila" | "build" | "compile", ..] => return build,
        ["lee" | "leer" | "leeme" | "read" | "muestrame" | "abre", ..]
            if has(&["archivo", "fichero", "file", "readme", "repo", "repositorio", "repository"])
                || matches!(investigation_intent::request(request), Some(investigation_intent::Request::File { .. })) => "read_file o search",
        ["git", "status" | "log" | "diff" | "show", ..] => "git_status o git",
        _ if operation_request(task) || operation_request(&words) => "run_operation",
        _ if super::is_build_command(request.trim()) => return build,
        _ if Recipe::parse(request.trim()).is_ok() => super::TOOL,
        _ => return None,
    };
    Some(tool)
}

fn operation_request(words: &[&str]) -> bool {
    let Some(first) = words.first().copied() else { return false; };
    if matches!(first, "instala" | "instalar" | "instalame" | "instalalo" | "install" | "installing"
        | "configura" | "configurar" | "configurame" | "configure" | "setup"
        | "ejecuta" | "ejecutar" | "run" | "execute" | "retry" | "reintenta" | "reintentar") {
        return true;
    }
    // A parser or application failure might require code changes. Only steer
    // repairs to a command when the request identifies an operational target.
    let repair = matches!(first, "corrige" | "corregir" | "arregla" | "arreglar" | "fix" | "repair" | "repara" | "reparar");
    repair && words.iter().any(|word| matches!(*word,
        "comando" | "command" | "cli" | "shell" | "terminal" | "instalacion" | "installation"
        | "entorno" | "environment" | "configuracion" | "configuration"))
}

#[cfg(test)]
mod tests;
