//! The git reads of one turn that failed for a reason another try will not change (odd/tasks/deep-session-audit.md S3).
//!
//! A model that gets "not a repository" for a folder tends to ask again, with the same command or another one: every
//! try costs a whole model step and answers the same. The turn remembers those failures, until something acts in that
//! folder, and does not run the call again; `think` tells the model why, and ends the tool steps when a reply holds nothing else.
use super::Call;
use serde_json::Value;
use std::collections::HashMap;

/// Distinct failed git calls allowed in one folder during a single turn before pausing git there.
const MAX_FOLDER_GIT_FAILURES: usize = 3;

#[derive(Default)]
pub(super) struct FailedGit {
    blocked: Vec<(String, String)>,
    folder_failures: HashMap<String, usize>,
}

fn is_git(call: &Call) -> bool { matches!(call.tool.as_str(), "git" | "git_status") }

/// The folder as one spelling: slashes, case and a trailing separator do not make it another folder.
fn folder(call: &Call) -> String { spelled(&call.text("folder")) }
fn spelled(folder: &str) -> String { folder.trim().replace('\\', "/").trim_end_matches('/').to_lowercase() }
/// Every git read of this folder.
fn whole(folder: &str) -> String { format!("{folder}|*") }
/// This one question about this folder.
fn exact(call: &Call) -> String { format!("{}|{}|{}", folder(call), call.tool, call.args.get("args").map(Value::to_string).unwrap_or_default()) }

impl FailedGit {
    /// Why `call` is not run: it, or any git read of its folder, already failed this turn.
    pub(super) fn blocked(&self, call: &Call) -> Option<&str> {
        if !is_git(call) { return None; }
        let (whole, exact) = (whole(&folder(call)), exact(call));
        self.blocked.iter().find(|(key, _)| *key == whole || *key == exact).map(|(_, why)| why.as_str())
    }

    /// Something acted in `folder`, or nobody knows where: what failed there, above it or under it may work now.
    pub(super) fn acted(&mut self, folder: &str) {
        let acted = spelled(folder);
        if acted.is_empty() {
            self.blocked.clear();
            self.folder_failures.clear();
            return;
        }
        let within = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        self.blocked.retain(|(key, _)| {
            let failed = key.split('|').next().unwrap_or_default();
            !within(failed, &acted) && !within(&acted, failed)
        });
        self.folder_failures.retain(|failed, _| !within(failed, &acted) && !within(&acted, failed));
    }

    /// The same for a call that is no read.
    pub(super) fn acted_by(&mut self, call: &Call) {
        let folder = ["folder", "repo", "project"].iter().map(|key| call.text(key)).find(|folder| !folder.trim().is_empty());
        self.acted(folder.as_deref().unwrap_or_default());
    }

    /// Remembers a failure a retry cannot change: a folder that is no repository or is not allowed stops every git read
    /// of it; a command git itself refused stops that command there, and repeated distinct failures in the same folder
    /// stop git fan-out loops on that folder for the rest of the turn.
    pub(super) fn record(&mut self, call: &Call, text: &str) {
        if !is_git(call) { return; }
        let dir = folder(call);
        let entry = if let Some(why) = text.strip_prefix("refused: ") {
            let key = if why.starts_with("carpeta no permitida") { whole(&dir) } else { exact(call) };
            Some((key, crate::assistant::clean(why, 120)))
        } else {
            match serde_json::from_str::<Value>(text) {
                Ok(v) if v["reason"] == "not_a_repository" => Some((whole(&dir), "la carpeta no es un repositorio git ni un worktree".to_owned())),
                Ok(v) if v["state"] == "unavailable" => Some((exact(call), "git no respondió en esa carpeta".to_owned())),
                Ok(v) if v["exitCode"].as_i64().is_some_and(|code| code != 0) => {
                    let line = v["output"].as_str().and_then(|out| out.lines().find(|l| !l.trim().is_empty())).unwrap_or("git terminó con error");
                    Some((exact(call), crate::assistant::clean(line, 120)))
                }
                _ => None,
            }
        };
        if let Some(entry) = entry {
            let is_new = !self.blocked.contains(&entry);
            if is_new { self.blocked.push(entry); }
            if is_new && !dir.is_empty() {
                let count = self.folder_failures.entry(dir.clone()).or_insert(0);
                *count += 1;
                if *count >= MAX_FOLDER_GIT_FAILURES {
                    let cap_key = whole(&dir);
                    if !self.blocked.iter().any(|(k, _)| k == &cap_key) {
                        self.blocked.push((cap_key, "demasiados fallos seguidos de git en esta carpeta; responde con lo que ya tienes".to_owned()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_acted_in_a_folder_lets_git_be_read_there_again() {
        let read = |folder: &str| Call { tool: "git_status".into(), args: json!({"folder": folder}) };
        let failed = || {
            let mut git = FailedGit::default();
            for folder in ["C:\\obra\\web", "C:/obra/api"] { git.record(&read(folder), r#"{"reason":"not_a_repository"}"#); }
            assert!(git.blocked(&read("C:/obra/web")).is_some() && git.blocked(&read("C:/obra/api")).is_some());
            git
        };
        for (acted, web, api) in [("c:/Obra/web/", false, true), ("C:/obra/web/src", false, true), ("C:/obra", false, false), ("C:/obra/webs", true, true), ("", false, false)] {
            let mut git = failed();
            git.acted(acted);
            assert_eq!((git.blocked(&read("C:/obra/web")).is_some(), git.blocked(&read("C:/obra/api")).is_some()), (web, api), "{acted:?}");
        }
        let mut git = failed();
        git.acted_by(&Call { tool: "project_process".into(), args: json!({"folder": "C:/obra/web", "command": "git init"}) });
        assert!(git.blocked(&read("C:/obra/web")).is_none() && git.blocked(&read("C:/obra/api")).is_some());
    }

    #[test]
    fn repeated_distinct_git_failures_in_one_folder_brake_further_git_retries_until_an_action() {
        let mut git = FailedGit::default();
        let make = |args: Value| Call { tool: "git".into(), args: json!({"folder": "C:/obra/web", "args": args}) };
        for i in 0..MAX_FOLDER_GIT_FAILURES {
            let call = make(json!(["show", format!("bad-{i}")]));
            assert!(git.blocked(&call).is_none());
            git.record(&call, r#"{"exitCode":128,"output":"fatal: bad object"}"#);
        }
        let fresh = make(json!(["status"]));
        assert!(git.blocked(&fresh).is_some_and(|why| why.contains("demasiados fallos")));
        git.acted("C:/obra/web");
        assert!(git.blocked(&fresh).is_none());
    }
}
