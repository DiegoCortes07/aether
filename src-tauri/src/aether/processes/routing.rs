//! A routing hint and a backstop against opening a coding agent for a simple operation.
//! This never authorizes, rewrites, or executes a command. The chosen tool still has all its own gates.
use crate::aether::investigation_intent;
use super::command::Recipe;

pub(in crate::aether) const NUDGE: &str = "[AETHER: Do not offer or start an agent for this routine request. Use this chat's guarded tools now: read_file/search or git for local inspection, project_process for a server, build, switch, pull, add, commit or manual local merge, publish_branches for pushing. Ask only for a genuinely missing fact.]\n";

/// Narrow on purpose: leave explicit delegation and mixed development tasks on the normal route.
pub(in crate::aether) fn direct_tool(request: &str) -> Option<&'static str> {
    routine(request, None)
}

/// A build question is not an invitation to delegate, even when it has no direct local route.
pub(in crate::aether) fn routine_hint(request: &str) -> Option<&'static str> {
    routine(request, Some("project_process solo para el PC o cloud_machine para la VM; pregunta primero si falta el destino"))
}

fn routine(request: &str, build: Option<&'static str>) -> Option<&'static str> {
    if request.len() > 640 || request.contains(['\r', '\n']) { return None; }
    // Compiling in a machine of the user is not a process of this PC.
    if crate::aether::compute::auto::guide::named(request) { return None; }
    let text = investigation_intent::fold(request);
    let words = text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let has = |set: &[&str]| words.iter().any(|word| set.contains(word));
    if has(&["agente", "agentes", "agent", "agents", "codex", "claude", "mision", "mission",
        "delega", "delegate", "worktree", "pipeline", "workbench", "implementa", "implement",
        "desarrolla", "refactoriza", "refactor", "corrige", "fix", "arregla", "modifica", "rewrite",
        "agrega", "añade", "add", "escribe", "write"]) { return None; }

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
        _ if super::is_build_command(request.trim()) => return build,
        _ if Recipe::parse(request.trim()).is_ok() => super::TOOL,
        _ => return None,
    };
    Some(tool)
}
