//! What an agent said last, read from its own log once it stopped. It is text of the model or of its provider: it is cut,
//! loses its control characters and proves nothing about the work.

#[cfg(test)]
mod tests;

use super::{observed_file_limit, quota, AgentNode, SIGXFSZ_NOTE, STDERR_TAIL_BYTES};
use crate::private_state::read_tail;
use aether_run::agent::{PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE};
use serde_json::{json, Value};

const MAX_CHARS: usize = 6000;
const MAX_STDERR_CHARS: usize = 4096;

pub(super) fn read(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err("invalid agent identity".into()); }
    let (status, spec) = { let _guard = node.guard()?; node.checked(run, Some(spec_sha), false)? };
    if !matches!(status.state.as_str(), "ended" | "waiting" | "suspended") { return Err("agent has not stopped".into()); }
    let dir = node.run_dir(run, attempt);
    let is_failed = matches!(status.reason.as_deref(), Some("agent_failed" | "permit_elapsed"));
    let log_path = dir.join("agent.log");
    let err_path = dir.join(super::ERRORS);
    let stderr_raw = if is_failed { read_stderr(&err_path) } else { None };
    let tail = match quota::final_tail(&log_path) {
        Ok(tail) => tail,
        Err(())
            if is_failed
                && stderr_raw.is_some()
                && matches!(std::fs::symlink_metadata(&log_path), Err(e) if e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Vec::new()
        }
        Err(()) => return Err("agent log unavailable".into()),
    };
    let mut words = last_words(&spec.profile, &tail);
    let mut signal_name: Option<&'static str> = None;
    if is_failed {
        if observed_file_limit(&dir, &status) {
            signal_name = Some("SIGXFSZ");
            // Keep both facts on one line: the chat clips the start, the continuation keeps the last lines.
            let cause = SIGXFSZ_NOTE.trim_start();
            let message = match words {
                Some((error, true)) => format!("{cause} {}", crate::plain::plain(&error).replace('\n', " ")),
                _ => cause.to_owned(),
            };
            words = Some((message, true));
        } else if !matches!(words, Some((_, true))) {
            if let Some((err_text, _)) = &stderr_raw {
                words = Some((err_text.clone(), true));
            }
        }
    }
    let (raw_text, failed) = words.unwrap_or_default();
    let (text, cut) = if is_failed && failed {
        plain_redacted(&raw_text, MAX_CHARS)
    } else {
        plain(&raw_text)
    };
    let mut result = json!({
        "run": status.run,
        "attempt": status.attempt,
        "epoch": status.epoch,
        "spec_sha": status.spec_sha,
        "text": text,
        "failed": failed,
        "cut": cut,
    });
    if is_failed {
        let mut stderr_for_classify: Option<String> = None;
        if let Some((err_text, read_cut)) = stderr_raw {
            let (cleaned, char_cut) = plain_redacted(&err_text, MAX_STDERR_CHARS);
            if !cleaned.is_empty() && cleaned != text {
                stderr_for_classify = Some(cleaned.clone());
                result["stderr"] = json!(cleaned);
                result["stderr_cut"] = json!(read_cut || char_cut);
            }
        }
        if let Some(sig) = signal_name {
            result["signal"] = json!(sig);
        }
        if aether_run::auth::classify_auth_error(&text, stderr_for_classify.as_deref()) {
            result["error_kind"] = json!("auth");
        }
    }
    Ok(result)
}

/// The end of an error output, plus whether it was already truncated before reading.
/// Returns `None` for an older attempt with no error file or empty stderr.
fn read_stderr(path: &std::path::Path) -> Option<(String, bool)> {
    let (tail, whole) = read_tail(path, STDERR_TAIL_BYTES).ok()?;
    let (text, _) = said(&json!(String::from_utf8_lossy(&tail)), true)?;
    Some((text, !whole))
}

/// The closing message, and whether it is an error of the provider instead of an answer.
pub(super) fn last_words(profile: &str, tail: &[u8]) -> Option<(String, bool)> {
    if let Some(diagnostic) = super::programs::final_capture_diagnostic(tail) { return Some((diagnostic.into(), true)); }
    if profile == PROFILE_OPENCODE { return opencode_words(tail); }
    tail.split(|byte| *byte == b'\n').rev()
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find_map(|event| match profile {
            PROFILE_CODEX => match event["type"].as_str()? {
                "turn.failed" => said(&event["error"]["message"], true),
                "error" => said(&event["message"], true),
                "item.completed" if event["item"]["type"] == "agent_message" => said(&event["item"]["text"], false),
                _ => None,
            },
            PROFILE_CLAUDE if event["type"] == "result" => {
                let failed = event["is_error"] != false;
                said(&event["result"], failed).or_else(|| said(&event["subtype"], failed))
            }
            PROFILE_ANTIGRAVITY if event["event"] == "result" =>
                said(&event["result"]["response"], false).or_else(|| said(&event["result"]["error"], true)),
            PROFILE_GENTLE_SHELL if event["type"] == "message_end" && event["message"]["role"] == "assistant" => {
                let message = &event["message"];
                if message["stopReason"] == "error" { return said(&message["errorMessage"], true); }
                let text: Vec<_> = message["content"].as_array()?.iter()
                    .filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect();
                said(&json!(text.join("\n")), false)
            }
            _ => None,
        })
}

/// OpenCode streams answer fragments before one terminal `step_finish`. A fragment without that stop is not an answer.
fn opencode_words(tail: &[u8]) -> Option<(String, bool)> {
    let mut text = String::new();
    for line in tail.split(|byte| *byte == b'\n') {
        let Ok(event) = serde_json::from_slice::<Value>(line) else { continue };
        match event["type"].as_str()? {
            "text" if event["part"]["type"] == "text" => {
                let next = event["part"]["text"].as_str()?;
                if text.len().saturating_add(next.len()) > super::overflow::CAPACITY as usize { return None; }
                text.push_str(next);
            }
            "error" => return said(&event["error"]["message"], true),
            // Tool-use steps finish before the assistant's final answer. Only `stop` closes the response.
            "step_finish" if event["part"]["reason"] == "stop" => return said(&json!(text), false),
            "step_finish" => continue,
            _ => {}
        }
    }
    None
}

fn said(value: &Value, failed: bool) -> Option<(String, bool)> {
    value.as_str().filter(|text| !text.trim().is_empty()).map(|text| (text.to_owned(), failed))
}

fn plain(text: &str) -> (String, bool) {
    let text = crate::plain::plain(text);
    let mut kept = text.trim().chars();
    let start: String = kept.by_ref().take(MAX_CHARS).collect();
    let cut = kept.next().is_some();
    (start, cut)
}

fn plain_redacted(text: &str, max_chars: usize) -> (String, bool) {
    let text = crate::redact::redact_plain(text);
    let mut kept = text.trim().chars();
    let start: String = kept.by_ref().take(max_chars).collect();
    let cut = kept.next().is_some();
    (start, cut)
}
