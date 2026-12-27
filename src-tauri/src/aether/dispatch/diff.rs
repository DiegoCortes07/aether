//! What a mission changed, read only inside its worktree: the commits on top of `commit_base` plus whatever is
//! still uncommitted or untracked. It goes through `verify::git` (pinned git, bounded in time and bytes), so the
//! user's own tree and terminal are never touched.
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::verify::baseline::parse_status;
use crate::verify::integrity::{parse_name_status, Change, Kind};
use crate::verify::GitReader;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MissionDiff {
    /// The worktree's commit now.
    pub head: Option<String>,
    /// Files changed by the commits since `commit_base`.
    pub committed: Vec<Change>,
    /// `(path, status)` of what is not committed yet (`?` = untracked).
    pub uncommitted: Vec<(String, String)>,
    pub truncated: bool,
}

impl MissionDiff {
    pub fn is_empty(&self) -> bool { self.committed.is_empty() && self.uncommitted.is_empty() }

    /// Distinct paths touched, committed or not.
    pub fn file_count(&self) -> usize {
        let mut paths: Vec<&str> = self.committed.iter().map(|c| c.path.as_str()).chain(self.uncommitted.iter().map(|(p, _)| p.as_str())).collect();
        paths.sort_unstable();
        paths.dedup();
        paths.len()
    }
}

/// Reads the mission's changes. `worktree` is the mission's own folder (the top level of its work tree).
pub fn read(git: &dyn GitReader, worktree: &Path, commit_base: &str, stop: &AtomicBool) -> Result<MissionDiff, String> {
    let head = git.head(worktree, stop)?;
    let mut diff = MissionDiff { head: head.clone(), ..MissionDiff::default() };
    let (changed, status) = match head.as_deref().filter(|h| *h != commit_base) {
        Some(head_ref) => std::thread::scope(|scope| {
            let h_changed = scope.spawn(|| git.changed_between(worktree, commit_base, head_ref, stop));
            let h_status = scope.spawn(|| git.status(worktree, stop));
            (
                Some(h_changed.join().unwrap_or_else(|_| Err("no se pudo leer el diff".into()))),
                h_status.join().unwrap_or_else(|_| Err("no se pudo leer el estado de git".into())),
            )
        }),
        None => (None, git.status(worktree, stop)),
    };
    if let Some(out) = changed {
        let out = out?;
        diff.truncated |= out.truncated;
        diff.committed = parse_name_status(&out.bytes);
    }
    let status = status?;
    diff.truncated |= status.truncated;
    diff.uncommitted = parse_status(&status.bytes);
    Ok(diff)
}

fn short(id: &str) -> &str { &id[..id.len().min(7)] }

fn committed_word(kind: &Kind) -> &'static str {
    match kind { Kind::Added => "añadido", Kind::Modified => "modificado", Kind::Deleted => "borrado", Kind::Renamed { .. } => "renombrado" }
}

fn status_word(status: &str) -> &'static str {
    if status == "?" { "nuevo" } else if status.contains('D') { "borrado" } else if status.contains('A') { "añadido" } else { "modificado" }
}

/// One sentence for the user, at most `max_files` paths named.
pub fn summary(diff: &MissionDiff, commit_base: &str, max_files: usize) -> String {
    if diff.is_empty() { return format!("La misión está sin cambios respecto a {}.", short(commit_base)); }
    let items: Vec<String> = diff.committed.iter().map(|c| format!("{} {}", c.path, committed_word(&c.kind)))
        .chain(diff.uncommitted.iter().map(|(p, s)| format!("{p} {} sin commitear", status_word(s))))
        .collect();
    let total = diff.file_count();
    let shown: Vec<&str> = items.iter().take(max_files).map(String::as_str).collect();
    let mut text = format!("La misión cambió {total} {} respecto a {}", if total == 1 { "archivo" } else { "archivos" }, short(commit_base));
    let moved = diff.head.as_deref().is_some_and(|h| h != commit_base);
    if moved { text.push_str(&format!(" (commit actual {})", short(diff.head.as_deref().unwrap_or_default()))); }
    text.push_str(": ");
    text.push_str(&shown.join(", "));
    if items.len() > shown.len() { text.push_str(&format!(" y {} más", items.len() - shown.len())); }
    if diff.truncated { text.push_str(" (lista recortada)"); }
    text.push('.');
    text
}
