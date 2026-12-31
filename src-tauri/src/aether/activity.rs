//! A console-only receipt follows the lifetime of an observed action, not a
//! model turn. Only the owner of the execution can advance it.
use super::{clean, console_queue, Aether, ConsoleMessage};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome { Succeeded, Failed, Cancelled, Unknown }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase { Preparing, Waiting, Running, Ended(Outcome) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update {
    pub id: u64,
    pub tool: &'static str,
    pub label: String,
    pub detail: String,
    pub actions: Vec<String>,
    pub phase: Phase,
    pub since: Instant,
    pub duration: Option<Duration>,
}

/// Own just the original queue, never the engine or a reference to its current
/// chat. A receiver that goes away closes the queue, even during a long job.
pub(crate) struct Trace {
    sender: Option<console_queue::Sender>,
    conversation: Option<String>,
    update: Update,
}

impl Aether {
    pub(crate) fn activity(&self, tool: &'static str, label: &str) -> Trace {
        self.activity_for(self.conversation_key(), tool, label)
    }

    pub(super) fn activity_for(&self, conversation: Option<String>, tool: &'static str, label: &str) -> Trace {
        let sender = self.console_events.lock().unwrap().clone();
        Trace::new(sender, conversation, tool, label)
    }
}

impl Trace {
    fn new(sender: Option<console_queue::Sender>, conversation: Option<String>, tool: &'static str, label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let update = Update {
            id: NEXT.fetch_add(1, Ordering::Relaxed), tool, label: clean(label, 144), detail: String::new(),
            phase: Phase::Preparing, since: Instant::now(), duration: None, actions: Vec::new(),
        };
        let trace = Self { sender, conversation, update };
        trace.publish();
        trace
    }

    fn publish(&self) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(ConsoleMessage::Activity {
                conversation: self.conversation.clone(), update: self.update.clone(),
            });
        }
    }

    pub(crate) fn running(&mut self, detail: &str) {
        if self.update.phase == Phase::Running && self.update.detail == detail { return; }
        if self.update.phase != Phase::Running { self.update.since = Instant::now(); }
        self.update.phase = Phase::Running;
        self.progress(detail);
    }

    pub(super) fn waiting(&mut self, detail: &str) {
        if self.update.phase == Phase::Waiting && self.update.detail == detail { return; }
        self.update.phase = Phase::Waiting;
        self.progress(detail);
    }

    pub(super) fn actions(&mut self, recent: &[String]) {
        if self.update.actions != recent {
            self.update.actions = recent.to_vec();
            self.publish();
        }
    }

    pub(crate) fn progress(&mut self, detail: &str) {
        if !detail.is_empty() { self.update.detail = clean(detail, 128); }
        self.publish();
    }

    pub(crate) fn finish(mut self, outcome: Outcome, detail: &str) {
        self.end(outcome, detail);
    }

    fn end(&mut self, outcome: Outcome, detail: &str) {
        self.update.phase = Phase::Ended(outcome);
        self.update.duration = Some(self.update.since.elapsed());
        self.progress(detail);
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        if self.update.duration.is_none() { self.end(Outcome::Unknown, ""); }
    }
}

/// Only called after the adapter has validated the session, id and transition.
pub(crate) fn acp_update(traces: &mut std::collections::HashMap<String, Trace>, id: &str, status: &str) {
    let outcome = match status {
        "in_progress" => {
            if let Some(trace) = traces.get_mut(id) { trace.running("PC"); }
            return;
        }
        "completed" => Outcome::Succeeded,
        "failed" | "error" => Outcome::Failed,
        "cancelled" => Outcome::Cancelled,
        _ => return,
    };
    if let Some(trace) = traces.remove(id) { trace.finish(outcome, "PC"); }
}

pub(super) fn local_label(command: &str, folder: &std::path::Path) -> String {
    let label = command_label(command);
    match folder.file_name().and_then(|s| s.to_str()) {
        Some(name) => format!("{label} · {}", clean(name, 48)),
        None => label,
    }
}

/// A command is not a free-form display string. Keep recognizable programs,
/// verbs and switches, not arbitrary shell arguments, inline code or values.
/// This is a preview, never used to construct or authorize a command.
pub(crate) fn command_label(command: &str) -> String {
    let mut words = command.split_whitespace();
    let first = words.next().unwrap_or_default();
    let program = |word: &str| {
        let name = word.trim_matches(['"', '\'']).rsplit(['\\', '/']).next().unwrap_or_default().to_ascii_lowercase();
        name.strip_suffix(".exe").unwrap_or(&name).to_owned()
    };
    let mut name = program(first);
    if matches!(name.as_str(), "bash" | "sh" | "zsh" | "pwsh" | "powershell" | "cmd") {
        let inline = words.by_ref().take(6).any(|word|
            matches!(word.to_ascii_lowercase().as_str(), "-command" | "-c" | "-lc" | "/c"));
        if !inline { return format!("{name} …"); }
        name = program(words.next().unwrap_or_default());
    }
    if !matches!(name.as_str(),
        "git" | "gh" | "cargo" | "rustc" | "rustup" | "rg" | "grep" | "find" | "fd" | "ls" | "dir" |
        "cat" | "head" | "tail" | "pwd" | "cd" | "mkdir" | "cp" | "mv" | "rm" | "sed" | "awk" | "wc" |
        "python" | "python3" | "pip" | "node" | "npm" | "npx" | "bun" | "pnpm" | "yarn" | "deno" |
        "java" | "go" | "make" | "cmake" | "dotnet" | "mvn" | "gradle" | "docker" | "kubectl" |
        "curl" | "wget" | "ssh" | "gcloud" | "code" | "bash" | "sh" | "zsh" | "cmd" | "powershell" |
        "pwsh" | "get-content" | "get-childitem" | "get-location" | "select-string" | "get-process" |
        "echo" | "printf" | "sleep" | "pytest" | "rustfmt" | "tsc" | "vite" | "vitest" | "codex" | "claude"
    ) { return "Comando · argumentos ocultos".into(); }
    for (n, word) in words.enumerate() {
        let word = word.trim_end_matches(['"', '\'']);
        if n >= 6 || !matches!(word,
            "status" | "diff" | "log" | "branch" | "show" | "switch" | "checkout" | "merge" | "add" |
            "commit" | "pull" | "push" | "fetch" | "worktree" | "rev-parse" | "list" | "build" | "test" |
            "run" | "check" | "fmt" | "clippy" | "install" | "update" | "start" | "dev" | "lint" |
            "typecheck" | "version" | "ps" | "compose" | "up" | "down" | "exec" | "logs" | "ci" |
            "--short" | "--branch" | "--stat" | "--cached" | "--check" | "--version" | "--no-edit" |
            "--porcelain" | "--oneline" | "--release" | "--lib" | "--workspace" | "--files" | "-n" | "-la" |
            "--ff-only" | "server.js" | "index.js" | "app.js" | "server.ts" | "main.py" | "app.py"
        ) {
            name.push_str(" …");
            break;
        }
        name.push(' ');
        name.push_str(word);
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_not_a_start_and_losing_the_observer_is_not_success() {
        let (sender, events) = console_queue::channel();
        let mut trace = Trace::new(Some(sender), Some("home".into()), "cloud_machine", "Codex · lab");
        trace.running("VM · run-17");
        drop(trace);
        let updates: Vec<_> = events.try_iter().filter_map(|message| match message {
            ConsoleMessage::Activity { conversation, update } => {
                assert_eq!(conversation.as_deref(), Some("home"));
                Some(update)
            }
            _ => None,
        }).collect();
        assert_eq!(updates.len(), 3);
        assert_eq!(updates[0].phase, Phase::Preparing);
        assert_eq!(updates[1].phase, Phase::Running);
        assert_eq!(updates[2].phase, Phase::Ended(Outcome::Unknown));
        assert!(updates.iter().all(|u| u.id == updates[0].id));
        assert_eq!(updates[2].detail, "VM · run-17");
        assert!(updates[2].duration.is_some());
    }

    #[test]
    fn acp_updates_only_advance_registered_commands_and_end_once() {
        let (sender, events) = console_queue::channel();
        let mut traces = std::collections::HashMap::new();
        for provider in ["AGY · shell", "OpenCode · shell"] {
            let trace = Trace::new(Some(sender.clone()), None, provider, "git status");
            traces.insert(provider.to_owned(), trace);
            acp_update(&mut traces, "not registered", "completed");
            acp_update(&mut traces, provider, "in_progress");
            acp_update(&mut traces, provider, "failed");
            acp_update(&mut traces, provider, "completed");
            let phases: Vec<_> = events.try_iter().filter_map(|message| match message {
                ConsoleMessage::Activity { update, .. } => Some(update.phase),
                _ => None,
            }).collect();
            assert_eq!(phases, [Phase::Preparing, Phase::Running, Phase::Ended(Outcome::Failed)]);
        }
    }

    #[test]
    fn command_previews_name_the_action_not_arbitrary_shell_data() {
        assert_eq!(command_label("git status --short --branch"), "git status --short --branch");
        assert_eq!(command_label("sh private.sh"), "sh …");
        assert_eq!(command_label(r#"C:\bin\pwsh.exe -Command "cargo test -p private""#), "cargo test …");
        for command in ["curl --user alice:secret https://private", "git push https://private",
                        "bash -lc 'echo private'", "key=secret npm test", "cat private", "git status;secret"] {
            let label = command_label(command);
            assert!(!label.contains("secret") && !label.contains("private"), "{label}");
        }
    }
}
