//! What an agent said last, read from its own log once it stopped. It is text of the model or of its provider: it is cut,
//! loses its control characters and proves nothing about the work.

#[cfg(test)]
mod tests;

use super::{quota, AgentNode};
use crate::private_state::read_tail;
use aether_run::agent::{PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE};
use serde_json::{json, Value};

const MAX_CHARS: usize = 6000;
/// Of what a failed agent wrote to its error output: the end, where the reason is.
const ERROR_BYTES: usize = 4096;

pub(super) fn read(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err("invalid agent identity".into()); }
    let (status, spec) = { let _guard = node.guard()?; node.checked(run, Some(spec_sha), false)? };
    if !matches!(status.state.as_str(), "ended" | "waiting" | "suspended") { return Err("agent has not stopped".into()); }
    let dir = node.run_dir(run, attempt);
    let tail = quota::final_tail(&dir.join("agent.log")).map_err(|()| "agent log unavailable")?;
    let mut words = last_words(&spec.profile, &tail);
    // What it said before it fell is no reason: one that no event tells is in its error output.
    if status.reason.as_deref() == Some("agent_failed") && !matches!(words, Some((_, true))) {
        words = complaint(&dir.join(super::ERRORS)).or(words);
    }
    let (text, failed) = words.unwrap_or_default();
    let (text, cut) = plain(&text);
    Ok(json!({"run": status.run, "attempt": status.attempt, "epoch": status.epoch, "spec_sha": status.spec_sha,
        "text": text, "failed": failed, "cut": cut}))
}

/// The end of an error output. None of an attempt that an older node ran, which kept none.
fn complaint(path: &std::path::Path) -> Option<(String, bool)> {
    let (tail, _) = read_tail(path, ERROR_BYTES).ok()?;
    said(&json!(String::from_utf8_lossy(&tail)), true)
}

/// The closing message, and whether it is an error of the provider instead of an answer.
fn last_words(profile: &str, tail: &[u8]) -> Option<(String, bool)> {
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
                if text.len().saturating_add(next.len()) > 256 * 1024 { return None; }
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
