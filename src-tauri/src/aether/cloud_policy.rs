//! Project-scoped local execution limits for opted-in Git-only projects.

use std::path::Path;

use crate::persistence::Memory;
use super::Aether;

pub(super) const CLOUD_ALTERNATIVE: &str = "Usa la validación externa configurada para este proyecto; AETHER no ejecutará comprobaciones ni integrará ramas localmente.";
pub(super) const MISSION_INSTRUCTION: &str = "Git-only project policy: work only on the assigned branch. Commit all task changes and report the exact commit SHA, a concise summary, and each check actually run with its observed result; explicitly list checks not run or still pending. Do not integrate branches, publish, push, open a pull request, or use credentials. Do not run builds, tests, or verification on AETHER's local PC; if your assigned environment is authorized for checks, report exactly what you ran and observed. The project owner will arrange external validation and any publication.";

/// Policy is stored per repository by `Memory`; the storage layer also resolves linked worktrees.
pub(super) fn git_only(memory: Option<&Memory>, folder: &Path) -> bool {
    memory.is_some_and(|memory| memory.cloud_git_only(folder))
}

pub(super) fn local_execution_refusal(aether: &Aether, folder: &Path, action: &str) -> Option<String> {
    let memory = aether.assistant.memory();
    git_only(memory.as_deref(), folder).then(|| format!("No puedo {action} en este proyecto Git-only. {CLOUD_ALTERNATIVE}"))
}

/// Only read-only Git inspection stays available through this execution entry point.
pub(super) fn blocks_command(command: &str) -> bool {
    let words = command.split_whitespace().collect::<Vec<_>>();
    if words.first().is_none_or(|word| !word.eq_ignore_ascii_case("git")) { return true; }
    let Some(subcommand) = words.get(1).map(|word| word.to_ascii_lowercase()) else { return true; };
    match subcommand.as_str() {
        "status" | "diff" | "log" | "show" => false,
        "branch" => !matches!(words.get(2).copied(), Some("--list" | "-l")),
        "rev-parse" => !matches!(words.get(2).copied(), Some("--show-toplevel" | "--show-prefix")),
        "worktree" => words.get(2).copied() != Some("list"),
        _ => true,
    }
}
