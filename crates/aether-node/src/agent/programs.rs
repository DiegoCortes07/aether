//! The four agents a policy can allow: how each one is described, started without a screen, contained and judged.
//! Every flag is fixed here. Nothing in this file comes from the client except the summary sent through standard input.

#[cfg(test)]
mod tests;

use super::{quota, AgentPolicy};
use aether_run::agent::{PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const BWRAP: &str = "/usr/bin/bwrap";
/// Room kept in the log for the closing events once ordinary ones no longer fit.
const RESERVED_LOG: u64 = 8 * 1024 * 1024;
const MAX_LINE: u64 = 4 * 1024 * 1024;

/// Claude must confine its own commands or refuse to start: writes stay in the checkout and commands have no network.
const CLAUDE_SETTINGS: &str = r#"{"sandbox":{"enabled":true,"failIfUnavailable":true,"autoAllowBashIfSandboxed":true,"allowUnsandboxedCommands":false}}"#;

/// Folders of the account that Antigravity and Gentle Shell keep using; the rest of the home is read-only to them.
const WRITABLE_HOME: [&str; 7] = [".gemini", ".gentle-shell", ".pi", ".claude", ".codex", ".cache", ".local/share/gentle-shell"];

/// One agent of the policy.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentProgram {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// Exact version text approved by the operator. Without it the installed version is reported, and each start must
    /// name the version that is installed at that moment: these programs update themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub model: String,
    /// An operator-chosen display label only; it is not a session id.
    pub session_alias: String,
}

impl AgentProgram {
    pub(super) fn validate(&self, profile: &str) -> Result<(), String> {
        if aether_run::agent::profile_name(profile).is_none() { return Err("unknown agent in the policy".into()); }
        if !super::label(&self.session_alias) { return Err("sessionAlias must be an operator label, not a session path or id".into()); }
        if self.version.as_ref().is_some_and(|v| v.is_empty() || !super::safe_text(v, 128)) { return Err("version must be exact nonempty version text".into()); }
        if !self.path.is_absolute() { return Err("agent path must be absolute".into()); }
        if self.home.as_ref().is_some_and(|p| !p.is_absolute() || profile == PROFILE_ANTIGRAVITY) { return Err("agent home is not supported or not absolute".into()); }
        if self.model.is_empty() || self.model.starts_with('-') || !super::safe_text(&self.model, 128) { return Err("model must be explicit".into()); }
        Ok(())
    }
}

impl AgentPolicy {
    fn names_codex(&self) -> bool {
        !self.session_alias.is_empty() || !self.codex_version.is_empty() || !self.model.is_empty()
            || !self.codex_path.as_os_str().is_empty() || self.codex_home.is_some()
    }

    pub(super) fn validate_programs(&self) -> Result<(), String> {
        if self.names_codex() {
            if self.agents.contains_key(PROFILE_CODEX) { return Err("codex is described twice in the policy".into()); }
            if self.codex_version.is_empty() { return Err("codex_version must be exact nonempty version text".into()); }
        } else if self.agents.is_empty() {
            return Err("agent policy must allow at least one agent".into());
        }
        self.programs().try_for_each(|(profile, program)| program.validate(profile))
    }

    /// The first policy format describes only Codex, in fields of its own.
    pub(super) fn program(&self, profile: &str) -> Option<AgentProgram> {
        if profile == PROFILE_CODEX && self.names_codex() {
            return Some(AgentProgram {
                path: self.codex_path.clone(), home: self.codex_home.clone(), version: Some(self.codex_version.clone()),
                model: self.model.clone(), session_alias: self.session_alias.clone(),
            });
        }
        self.agents.get(profile).cloned()
    }

    pub(super) fn programs(&self) -> impl Iterator<Item = (&'static str, AgentProgram)> + '_ {
        aether_run::agent::profiles().filter_map(|profile| Some((profile, self.program(profile)?)))
    }
}

/// The version of the installed program, or `None` when it does not answer or is not the approved one.
pub(super) fn installed_version(profile: &str, program: &AgentProgram) -> Option<String> {
    let gentle = profile == PROFILE_GENTLE_SHELL;
    let args: &[&str] = if gentle { &["--version", "--json"] } else { &["--version"] };
    let (seconds, bytes) = if gentle { (20, 1024) } else { (5, 130) };
    let output = crate::control::run(&program.path, args,
        &[("PATH", &search_path(profile)), ("HOME", &super::home())], Duration::from_secs(seconds), bytes).ok()?;
    if !output.status.success() { return None; }
    let version = if gentle { gentle_version(&output.stdout)? } else { version_line(&output.stdout)? };
    program.version.as_ref().map_or(true, |approved| *approved == version).then_some(version)
}

#[cfg(test)]
pub(super) fn version_matches(bytes: &[u8], expected: &str) -> bool { version_line(bytes).as_deref() == Some(expected) }

fn version_line(bytes: &[u8]) -> Option<String> {
    let line = bytes.strip_suffix(b"\r\n").or_else(|| bytes.strip_suffix(b"\n")).unwrap_or(bytes);
    std::str::from_utf8(line).ok().filter(|v| !v.is_empty() && super::safe_text(v, 128)).map(str::to_owned)
}

/// Gentle Shell reports its folder too; only its version and the one of Pi, which runs the model, are kept.
fn gentle_version(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    if value["schema"] != "gentle-shell.version/v1" { return None; }
    version_line(format!("gentle-shell {} pi {}", value["gentleShell"].as_str()?, value["pi"].as_str()?).as_bytes())
}

fn search_path(profile: &str) -> String {
    // Gentle Shell looks for the programs of its providers, which each account installs for itself.
    if profile == PROFILE_GENTLE_SHELL { format!("/usr/bin:/bin:{}/.local/bin", super::home()) } else { "/usr/bin:/bin".into() }
}

fn arguments(profile: &str, program: &AgentProgram) -> Result<Vec<String>, String> {
    let model = program.model.as_str();
    let args: Vec<&str> = match profile {
        PROFILE_CODEX => vec!["exec", "--json", "--sandbox", "workspace-write", "--model", model, "-"],
        PROFILE_CLAUDE => vec!["--print", "--verbose", "--input-format", "text", "--output-format", "stream-json",
            "--permission-mode", "acceptEdits", "--permission-prompts", "none", "--strict-mcp-config",
            "--no-session-persistence", "--settings", CLAUDE_SETTINGS, "--model", model],
        PROFILE_ANTIGRAVITY => vec!["--input-format", "stream-json", "--output-format", "stream-json",
            "--mode", "accept-edits", "--sandbox", "--no-server", "--disable-slash-commands", "--model", model],
        PROFILE_GENTLE_SHELL => {
            let mut args = match &program.home {
                Some(home) => vec!["--home", home.to_str().ok_or("agent home is not text")?],
                None => vec!["--isolated"],
            };
            args.extend(["--", "--print", "--mode", "json", "--no-session", "--no-mcp", "--model", model]);
            args
        }
        _ => return Err("unknown agent".into()),
    };
    Ok(args.into_iter().map(str::to_owned).collect())
}

/// What the agent reads from its standard input: the approved summary, in the shape each program expects.
pub(super) fn input(profile: &str, summary: &str) -> Vec<u8> {
    if profile != PROFILE_ANTIGRAVITY { return summary.as_bytes().to_vec(); }
    let mut line = json!({"event":"user","message":{"role":"user","content":summary}}).to_string().into_bytes();
    line.push(b'\n');
    line
}

/// Gentle Shell has no confinement of its own and the one of Antigravity is not documented, so the node adds one: the
/// system and the account are read-only, and its policy, the other runs, the SSH access and the session bus (which could
/// start processes outside this unit) are not there.
fn contained(home: &Path, state: &Path, checkout: &Path, runtime: &Path, exists: &dyn Fn(&Path) -> bool) -> Vec<String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut args: Vec<String> = ["--die-with-parent", "--new-session", "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev", "--bind", "/tmp", "/tmp"]
        .map(str::to_owned).to_vec();
    for folder in WRITABLE_HOME.iter().map(|name| home.join(name)).filter(|folder| exists(folder)) {
        args.extend(["--bind".into(), text(&folder), text(&folder)]);
    }
    for hidden in [state.to_path_buf(), home.join(".config/aether-node-agent"), home.join(".ssh"), runtime.to_path_buf()] {
        if exists(&hidden) { args.extend(["--tmpfs".into(), text(&hidden)]); }
    }
    args.extend(["--bind".into(), text(checkout), text(checkout), "--chdir".into(), text(checkout), "--".into()]);
    args
}

/// The process of one attempt, still without input or output. No shell, resumed session, key or variable of the client.
pub(super) fn command(profile: &str, program: &AgentProgram, state: &Path, checkout: &Path) -> Result<Command, String> {
    let home = super::home();
    let mut command = if matches!(profile, PROFILE_ANTIGRAVITY | PROFILE_GENTLE_SHELL) {
        if !Path::new(BWRAP).is_file() { return Err("bubblewrap is required to contain this agent".into()); }
        let mut command = Command::new(BWRAP);
        command.args(contained(Path::new(&home), state, checkout, Path::new(&super::runtime_dir()), &|path| path.is_dir()))
            .arg(&program.path);
        command
    } else { Command::new(&program.path) };
    command.args(arguments(profile, program)?).current_dir(checkout).env_clear()
        .env("PATH", search_path(profile)).env("HOME", &home).env("LANG", "C.UTF-8");
    match (profile, &program.home) {
        (PROFILE_CODEX, Some(folder)) => { command.env("CODEX_HOME", folder); }
        (PROFILE_CLAUDE, Some(folder)) => { command.env("CLAUDE_CONFIG_DIR", folder); }
        _ => {}
    }
    if profile == PROFILE_CLAUDE { command.env("DISABLE_AUTOUPDATER", "1"); }
    Ok(command)
}

/// Codex writes its own log. The others go through [`record`], which leaves out what they repeat.
pub(super) fn writes_directly(profile: &str) -> bool { profile == PROFILE_CODEX }

/// Copies the events of an agent to its log. Repeated partial events are left out, and a very long session loses
/// ordinary events instead of dying at the size limit of the unit; its closing events always fit.
pub(super) fn record(output: impl Read, mut log: impl Write, limit: u64) -> std::io::Result<()> {
    let ordinary = limit.saturating_sub(RESERVED_LOG.min(limit / 2));
    let mut reader = BufReader::new(output);
    let mut written = 0u64;
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)? == 0 { return log.flush(); }
        if line.last() != Some(&b'\n') && line.len() as u64 == MAX_LINE {
            // Not an event anybody can read back: skip it whole.
            while line.last() != Some(&b'\n') {
                line.clear();
                if (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)? == 0 { return log.flush(); }
            }
            continue;
        }
        let kind = serde_json::from_slice::<Value>(&line).ok()
            .and_then(|event| event["type"].as_str().or_else(|| event["event"].as_str()).map(str::to_owned)).unwrap_or_default();
        if matches!(kind.as_str(), "message_update" | "message_start" | "tool_execution_update" | "turn_end" | "agent_end") { continue; }
        let closing = matches!(kind.as_str(), "result" | "message_end" | "agent_settled");
        let room = if closing { limit } else { ordinary };
        if written + line.len() as u64 > room { continue; }
        log.write_all(&line)?;
        written += line.len() as u64;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict { Completed, Quota, Failed }

/// What the attempt achieved. Codex is judged by its exit code; the others may leave with zero after an error, so they
/// also have to say in their last event that the turn finished.
pub(super) fn verdict(profile: &str, code: Option<i32>, log: &Path) -> Verdict {
    if profile == PROFILE_CODEX {
        return if code == Some(0) { Verdict::Completed } else if quota::is_quota_exit(code, log) { Verdict::Quota } else { Verdict::Failed };
    }
    let Ok(tail) = quota::final_tail(log) else { return Verdict::Failed };
    match (code, closing_event(profile, &tail)) {
        (Some(0), Closing::Done) => Verdict::Completed,
        (Some(1..=255), Closing::Quota) => Verdict::Quota,
        _ => Verdict::Failed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing { Done, Quota, Other }

fn closing_event(profile: &str, tail: &[u8]) -> Closing {
    let mut events = tail.split(|byte| *byte == b'\n').rev()
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .map(|line| serde_json::from_slice::<Value>(line).unwrap_or(Value::Null));
    let Some(last) = events.next() else { return Closing::Other };
    match profile {
        PROFILE_CLAUDE if last["type"] == "result" => match last["is_error"].as_bool() {
            Some(false) if last["subtype"] == "success" => Closing::Done,
            Some(true) if last["api_error_status"] == 429 || quota_text(&last["result"]) => Closing::Quota,
            _ => Closing::Other,
        },
        PROFILE_ANTIGRAVITY if last["event"] == "result" => match last["result"]["status"].as_str() {
            Some("SUCCESS") => Closing::Done,
            Some("ERROR") if quota_text(&last["result"]["error"]) => Closing::Quota,
            _ => Closing::Other,
        },
        PROFILE_GENTLE_SHELL if last["type"] == "agent_settled" && last["aborted"] == false => {
            let answer = events.find(|event| event["type"] == "message_end" && event["message"]["role"] == "assistant");
            match answer.as_ref().and_then(|event| event["message"]["stopReason"].as_str()) {
                None | Some("aborted") => Closing::Other,
                Some("error") if answer.as_ref().is_some_and(|event| quota_text(&event["message"]["errorMessage"])) => Closing::Quota,
                Some("error") => Closing::Other,
                Some(_) => Closing::Done,
            }
        }
        _ => Closing::Other,
    }
}

/// Only used on the error field of a closing event, never on what the agent or a tool wrote.
fn quota_text(value: &Value) -> bool {
    let text = value.as_str().unwrap_or("").to_ascii_lowercase().replace('\u{2019}', "'");
    ["hit your limit", "hit your usage limit", "hit your session limit", "hit your weekly limit", "usage limit",
        "rate limit", "rate_limit", "quota", "resource_exhausted", "insufficient_quota"].iter().any(|needle| text.contains(needle))
}
