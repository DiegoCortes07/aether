//! The per-launch Gentle Shell extension that makes a saved profile govern the whole session, subagents included.
//!
//! AETHER ships `gentle_extension/aether-profile.ts` inside the binary, copies it under `%LOCALAPPDATA%\agent-radar\gentle-shell`
//! and starts Gentle Shell with `-e <that file>`. Right before the spawn it leaves a one-shot handoff keyed by the session id in
//! `%LOCALAPPDATA%\agent-radar\launch`; the extension consumes it on `session_start` and binds the profile to that session only.
//! Nothing here touches a Gentle Shell file. See `docs/aether-gentle-shell-profiles.md`. On Linux (no `LOCALAPPDATA`) the same
//! folders live under `$XDG_STATE_HOME/aether` (else `~/.local/state/aether`); `aether-profile.ts` resolves them the same way.

use super::protocol::TermError;
use std::path::{Path, PathBuf};

/// The extension as shipped.
pub const EXTENSION_SOURCE: &str = include_str!("gentle_extension/aether-profile.ts");
/// A handoff older than this is ignored (and deleted) by the extension, and an ACK published later is never accepted. Gentle Shell
/// loads all its extensions before `session_start` (9-48 s measured after its session file existed, more under load), so a
/// launch gets minutes, not seconds. Keep in step with `MAX_AGE_MS` in `aether-profile.ts`.
pub const HANDOFF_TTL_MS: u64 = 5 * 60_000;
/// Leftover handoffs (Gentle Shell never started) older than this are swept when a new one is written.
const SWEEP_AGE_MS: u64 = 10 * 60_000;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// AETHER's own folder for Gentle Shell: `%LOCALAPPDATA%\agent-radar`. Where `LOCALAPPDATA` is not set (Linux), AETHER's state
/// folder (`$XDG_STATE_HOME/aether`, else `~/.local/state/aether`, `platform_paths::unix_state_dir`). `aether-profile.ts`
/// resolves the same folder, so the two ends of the handoff always meet.
fn radar_dir(env: Env) -> Result<PathBuf, TermError> {
    if let Some(local) = env("LOCALAPPDATA").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(local).join("agent-radar"));
    }
    #[cfg(unix)]
    if let Some(state) = crate::platform_paths::unix_state_dir(&|key| env(key).map(std::ffi::OsString::from)) {
        return Ok(state);
    }
    Err(TermError::extension_unavailable())
}

/// Where the extension file lives. Pure: nothing is written. Refused when the path could change how `cmd.exe` parses the line.
pub fn extension_path(env: Env) -> Result<PathBuf, TermError> {
    let path = radar_dir(env)?.join("gentle-shell").join("aether-profile.ts");
    if super::protocol::cmd_safe_path(&path) { Ok(path) } else { Err(TermError::extension_unavailable()) }
}

/// Writes the embedded extension (only when the file differs) and returns its path.
pub fn ensure_extension(env: Env) -> Result<PathBuf, TermError> {
    let path = extension_path(env)?;
    if std::fs::read_to_string(&path).map_or(false, |current| current == EXTENSION_SOURCE) {
        return Ok(path);
    }
    write_atomic(&path, EXTENSION_SOURCE.as_bytes())?;
    Ok(path)
}

/// The session id as the extension accepts it: 8..=128 characters of `[A-Za-z0-9._-]` starting with a letter or digit.
fn session_file_name(session_id: &str) -> Result<String, TermError> {
    super::protocol::validate_resume_id(session_id).map_err(|_| TermError::extension_unavailable())?;
    if !session_id.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err(TermError::extension_unavailable());
    }
    Ok(format!("{session_id}.json"))
}

fn handoff_dir(env: Env) -> Result<PathBuf, TermError> {
    Ok(radar_dir(env)?.join("launch"))
}

/// The handoff file of `session_id`; the id is validated first, so it cannot leave the launch directory.
pub fn handoff_path(env: Env, session_id: &str) -> Result<PathBuf, TermError> {
    Ok(handoff_dir(env)?.join(session_file_name(session_id)?))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), TermError> {
    let fail = |_| TermError::extension_unavailable();
    let parent = path.parent().ok_or_else(TermError::extension_unavailable)?;
    std::fs::create_dir_all(parent).map_err(fail)?;
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let written = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map_err(fail)
}

/// Removes handoffs this module wrote long ago and nobody consumed. Only `*.json` files of the launch directory are touched.
fn sweep(dir: &Path, now_ms: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = path.extension().map_or(false, |e| e == "json")
            && entry.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(false, |t| now_ms.saturating_sub(t.as_millis() as u64) > SWEEP_AGE_MS);
        if old {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Leaves the handoff for `session_id`: `{"profile": <name>, "createdMs": <now_ms>}`. Both names are validated first.
pub fn write_handoff_at(env: Env, session_id: &str, profile: &str, now_ms: u64) -> Result<PathBuf, TermError> {
    let profile = super::gentle_profiles::canonical_name(profile);
    super::gentle_profiles::validate_name(profile).map_err(|_| TermError::extension_unavailable())?;
    let path = handoff_path(env, session_id)?;
    if let Some(dir) = path.parent() {
        sweep(dir, now_ms);
    }
    let body = serde_json::json!({ "profile": profile, "createdMs": now_ms });
    write_atomic(&path, body.to_string().as_bytes())?;
    Ok(path)
}

pub fn write_handoff(env: Env, session_id: &str, profile: &str) -> Result<PathBuf, TermError> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    write_handoff_at(env, session_id, profile, now)
}

/// Host-owned expectation. The child can report only what was read back from its session branch;
/// this is binding evidence, not proof a provider or subagent actually ran.
#[derive(Debug)]
pub struct ProfileBinding {
    launch_id: String,
    session_id: String,
    /// `None` for a launch that chose a model and no profile: nothing is bound, so nothing gates its first input.
    profile: Option<String>,
    routing: serde_json::Value,
    status_path: PathBuf,
    created_ms: u64,
}

/// The thinking levels the extension accepts (`THINKING` in `aether-profile.ts`). An effort outside them still reaches Gentle
/// Shell through `--thinking`; it is only left out of the handoff, where it would void the whole orchestrator request.
const THINKING: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// What the extension reported about the orchestrator of the session it started in: the model and thinking level the session
/// ran on after the extension put the approved ones back, read by the child from its own live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorAck {
    /// The approved orchestrator is the one running (`applied`); otherwise `reason` holds the extension's fixed code.
    pub applied: bool,
    pub reason: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    /// The profile the acknowledgement says it bound, when it bound one.
    pub profile: Option<String>,
}

/// The orchestrator a Gentle Shell session acknowledged, or `None` while there is no acknowledgement, it is not this
/// session's, or it says nothing about the orchestrator. Evidence from the child, not proof of what a provider served.
pub fn orchestrator_ack(env: Env, session_id: &str) -> Option<OrchestratorAck> {
    use std::io::Read;
    let path = handoff_path(env, session_id).ok()?.with_file_name(format!("{session_id}.ack.json"));
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > 1024 * 1024 { return None; }
    let mut bytes = Vec::new();
    std::fs::File::open(&path).ok()?.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
    let status: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if status["version"] != 1 || status["sessionId"] != session_id { return None; }
    let report = status["orchestrator"].as_object()?;
    // Only text shaped like a model id or a level is passed on: this ends up in what AETHER tells the user.
    let text = |key: &str| report.get(key).and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._~:@/+%-".contains(c))).map(str::to_owned);
    Some(OrchestratorAck {
        applied: report.get("state").and_then(|v| v.as_str()) == Some("applied"),
        reason: text("reason"), model: text("model"), thinking: text("thinking"),
        profile: (status["state"] == "bound").then(|| status["profile"].as_str().map(str::to_owned)).flatten(),
    })
}

pub fn binding_unconfirmed() -> TermError {
    TermError::new("profile_unconfirmed", "No se confirmó el enlace del perfil solicitado; no se envió la tarea. La terminal sigue disponible para inspección")
}

/// Used only for supervised input. Raw human terminal input remains available for trust prompts.
/// The caller holds the existing owner/state lock through this call and the write.
pub fn guarded_profile_input<T>(binding: Option<&ProfileBinding>, confirmed: &mut bool, now_ms: u64,
    write: impl FnOnce() -> Result<T, TermError>) -> Result<T, TermError> {
    if !*confirmed {
        if let Some(binding) = binding { binding.verify_at(now_ms)?; }
        *confirmed = true;
    }
    write()
}

impl ProfileBinding {
    /// Called before spawn, preserving the exact routing snapshot against changes during startup.
    pub fn prepare(env: Env, launch_id: &str, launch: &super::protocol::LaunchHandoff, now_ms: u64) -> Result<Self, TermError> {
        session_file_name(launch_id)?;
        let session_id = launch.session_id.as_str();
        let profile = launch.profile.as_deref().map(super::gentle_profiles::canonical_name);
        let routing = match profile { Some(profile) => super::gentle_profiles::routing(env, profile)?, None => serde_json::Value::Null };
        let handoff = handoff_path(env, session_id)?;
        let status_path = handoff.with_file_name(format!("{session_id}.ack.json"));
        // IDs are fresh host UUIDs; never accept or overwrite a status from another launch.
        if status_path.exists() { return Err(binding_unconfirmed()); }
        let mut body = serde_json::json!({"launchId": launch_id, "sessionId": session_id, "createdMs": now_ms});
        if let Some(profile) = profile {
            body["profile"] = profile.into();
            body["modelProfiles"] = routing.clone();
        }
        // The orchestrator the launch runs on, for the extension to put back after Gentle Shell's own-start switch.
        if let Some(model) = launch.model.as_deref() {
            body["orchestrator"] = serde_json::json!({"model": model});
            if let Some(effort) = launch.effort.as_deref().filter(|e| THINKING.contains(e)) {
                body["orchestrator"]["thinking"] = effort.into();
            }
        }
        write_atomic(&handoff, body.to_string().as_bytes())?;
        Ok(Self { launch_id: launch_id.into(), session_id: session_id.into(), profile: profile.map(str::to_owned), routing, status_path, created_ms: now_ms })
    }

    pub fn verify_at(&self, now_ms: u64) -> Result<(), TermError> {
        use std::io::Read;
        let fail = binding_unconfirmed;
        // Nothing was asked to be bound: the model alone never holds back the first input.
        let Some(profile) = self.profile.as_deref() else { return Ok(()) };
        let metadata = std::fs::symlink_metadata(&self.status_path).map_err(|_| fail())?;
        if !metadata.is_file() || metadata.len() > 1024 * 1024 { return Err(fail()); }
        let mut bytes = Vec::new();
        std::fs::File::open(&self.status_path).map_err(|_| fail())?.take(1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|_| fail())?;
        if bytes.len() > 1024 * 1024 { return Err(fail()); }
        let status: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| fail())?;
        let created = status["createdMs"].as_u64().ok_or_else(fail)?;
        // The window belongs to the launch: the extension must publish the ACK within it (it ignores an older handoff),
        // and the first guarded input may come any time after, a task held back or a message minutes later.
        let timely = created >= self.created_ms && created <= self.created_ms.saturating_add(HANDOFF_TTL_MS)
            && created <= now_ms.saturating_add(5_000);
        if timely && status["version"] == 1 && status["launchId"] == self.launch_id && status["sessionId"] == self.session_id
            && status["profile"] == profile && status["state"] == "bound" && status["modelProfiles"] == self.routing {
            Ok(())
        } else { Err(fail()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "a1b2c3d4-0000-4000-8000-000000000001";

    fn dir_env() -> (PathBuf, impl Fn(&str) -> Option<String>) {
        let dir = std::env::temp_dir().join(format!("radar-gext-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let local = dir.to_string_lossy().to_string();
        (dir, move |k: &str| (k == "LOCALAPPDATA").then(|| local.clone()))
    }

    #[test]
    fn an_ack_must_match_the_exact_launch_session_profile_routing_and_time() {
        let (dir, env) = dir_env();
        let cfg = dir.join("gentle-shell/config/gentle-ai");
        std::fs::create_dir_all(&cfg).unwrap();
        let profiles = r#"{"profiles":{"codex-only":{"orchestrator":{"model":"openai-codex/sol"},"gentle-ai-worker":"openai-codex/terra"}}}"#;
        std::fs::write(cfg.join("profiles.json"), profiles).unwrap();
        let launch = "bbbbbbbb-0000-4000-8000-000000000002";
        let binding = ProfileBinding::prepare(&env, launch, &launch_of(Some("codex-only"), None, None), 10_000).unwrap();
        let request: serde_json::Value = serde_json::from_slice(&std::fs::read(handoff_path(&env, ID).unwrap()).unwrap()).unwrap();
        assert_eq!(request["launchId"], launch);
        assert_eq!(request["sessionId"], ID);
        assert_eq!(request["modelProfiles"], binding.routing);
        assert_eq!(binding.verify_at(11_000).unwrap_err().code, "profile_unconfirmed");
        let mut confirmed = false;
        let mut writes = Vec::new();
        assert!(guarded_profile_input(Some(&binding), &mut confirmed, 11_000, || { writes.push("task"); Ok(()) }).is_err());
        assert!(!confirmed);
        assert!(writes.is_empty());
        let valid = serde_json::json!({"version":1, "launchId":launch, "sessionId":ID, "profile":"codex-only",
            "createdMs":10_001, "state":"bound", "modelProfiles":binding.routing});
        for (key, value) in [("version", serde_json::json!(2)), ("launchId", serde_json::json!(ID)),
            ("sessionId", serde_json::json!(launch)), ("profile", serde_json::json!("other")),
            ("state", serde_json::json!("failed")), ("modelProfiles", serde_json::json!({})),
            ("createdMs", serde_json::json!(9_999)), ("createdMs", serde_json::json!(16_001))] {
            let mut bad = valid.clone();
            bad[key] = value;
            std::fs::write(&binding.status_path, bad.to_string()).unwrap();
            assert_eq!(binding.verify_at(11_000).unwrap_err().code, "profile_unconfirmed", "{key}");
            assert!(guarded_profile_input(Some(&binding), &mut confirmed, 11_000, || { writes.push("task"); Ok(()) }).is_err());
            assert!(!confirmed);
            assert!(writes.is_empty());
        }
        for bad in ["not JSON".to_owned(), "x".repeat(1024 * 1024 + 1), "{}".into()] {
            std::fs::write(&binding.status_path, bad).unwrap();
            assert!(binding.verify_at(11_000).is_err());
        }
        std::fs::write(&binding.status_path, valid.to_string()).unwrap();
        assert!(binding.verify_at(11_000).is_ok());
        guarded_profile_input(Some(&binding), &mut confirmed, 11_000, || { writes.push("task"); Ok(()) }).unwrap();
        guarded_profile_input(Some(&binding), &mut confirmed, 80_000, || { writes.push("enter"); Ok(()) }).unwrap();
        assert!(confirmed);
        assert_eq!(writes, ["task", "enter"], "confirmation remains launch-scoped for later guarded input");
        guarded_profile_input(None, &mut false, 80_000, || Ok(())).unwrap();
        // The window belongs to the launch: an ACK it published in time confirms a first guarded input that comes
        // later (a task held back, a message minutes after), while an ACK published after it never does.
        assert!(binding.verify_at(10 * 60_000).is_ok(), "a timely ACK still confirms a late first input");
        let mut late = valid.clone();
        late["createdMs"] = serde_json::json!(10_001 + HANDOFF_TTL_MS);
        std::fs::write(&binding.status_path, late.to_string()).unwrap();
        for now in [10_001 + HANDOFF_TTL_MS, 20 * 60_000] {
            assert_eq!(binding.verify_at(now).unwrap_err().code, "profile_unconfirmed", "an expired launch cannot be revived by a late ACK ({now})");
        }
        assert_eq!(std::fs::read_to_string(cfg.join("profiles.json")).unwrap(), profiles);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slow_gentle_shell_boot_still_confirms_inside_the_launch_window() {
        let (dir, env) = dir_env();
        let cfg = dir.join("gentle-shell/config/gentle-ai");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("profiles.json"), r#"{"profiles":{"codex-only":{"orchestrator":{"model":"openai-codex/sol"}}}}"#).unwrap();
        let launch = "bbbbbbbb-0000-4000-8000-000000000002";
        let binding = ProfileBinding::prepare(&env, launch, &launch_of(Some("codex-only"), None, None), 10_000).unwrap();
        let ack = |created: u64| serde_json::json!({"version":1, "launchId":launch, "sessionId":ID, "profile":"codex-only",
            "createdMs":created, "state":"bound", "modelProfiles":binding.routing});
        // Gentle Shell was measured binding 9-48 s after its session file existed (before Node and extension loading): a 90 s boot is normal under load.
        for boot in [48_000, 90_000, HANDOFF_TTL_MS] {
            std::fs::write(&binding.status_path, ack(10_000 + boot).to_string()).unwrap();
            assert!(binding.verify_at(10_000 + boot).is_ok(), "an ACK {boot} ms after the launch confirms it");
        }
        std::fs::write(&binding.status_path, ack(10_001 + HANDOFF_TTL_MS).to_string()).unwrap();
        assert_eq!(binding.verify_at(10_001 + HANDOFF_TTL_MS).unwrap_err().code, "profile_unconfirmed", "past the window nothing confirms");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn launch_of(profile: Option<&str>, model: Option<&str>, effort: Option<&str>) -> crate::terminal::protocol::LaunchHandoff {
        crate::terminal::protocol::LaunchHandoff { session_id: ID.into(), profile: profile.map(Into::into), model: model.map(Into::into), effort: effort.map(Into::into) }
    }

    #[test]
    fn the_handoff_carries_the_approved_orchestrator_with_or_without_a_profile() {
        let (dir, env) = dir_env();
        let cfg = dir.join("gentle-shell/config/gentle-ai");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("profiles.json"), r#"{"profiles":{"codex-only":{"orchestrator":{"model":"openai-codex/sol"}}}}"#).unwrap();
        let launch = "bbbbbbbb-0000-4000-8000-000000000002";
        let read = || -> serde_json::Value { serde_json::from_slice(&std::fs::read(handoff_path(&env, ID).unwrap()).unwrap()).unwrap() };
        // A profile with a model chosen over its orchestrator: the routing is the profile's, the orchestrator is the choice.
        let binding = ProfileBinding::prepare(&env, launch, &launch_of(Some("codex-only"), Some("antigravity/gemini-4-neon"), Some("medium")), 10_000).unwrap();
        assert_eq!(read(), serde_json::json!({"launchId": launch, "sessionId": ID, "createdMs": 10_000, "profile": "codex-only",
            "modelProfiles": binding.routing, "orchestrator": {"model": "antigravity/gemini-4-neon", "thinking": "medium"}}));
        assert_eq!(binding.verify_at(11_000).unwrap_err().code, "profile_unconfirmed", "a profile still waits for its bind");
        // A model and no profile: no profile, no routing, and nothing holds the first input back.
        let binding = ProfileBinding::prepare(&env, launch, &launch_of(None, Some("antigravity/gemini-4-neon"), None), 10_000).unwrap();
        assert_eq!(read(), serde_json::json!({"launchId": launch, "sessionId": ID, "createdMs": 10_000, "orchestrator": {"model": "antigravity/gemini-4-neon"}}));
        assert!(binding.verify_at(11_000).is_ok());
        let (mut confirmed, mut writes) = (false, Vec::new());
        guarded_profile_input(Some(&binding), &mut confirmed, 11_000, || { writes.push("task"); Ok(()) }).unwrap();
        assert_eq!((confirmed, writes), (true, vec!["task"]));
        // An effort the extension has no level for is left out instead of voiding the request; `--thinking` still carries it.
        ProfileBinding::prepare(&env, launch, &launch_of(None, Some("openai-codex/sol"), Some("ultra")), 10_000).unwrap();
        assert_eq!(read()["orchestrator"], serde_json::json!({"model": "openai-codex/sol"}));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_acknowledged_orchestrator_is_read_back_for_its_own_session_only() {
        let (dir, env) = dir_env();
        let launch = dir.join("agent-radar").join("launch");
        std::fs::create_dir_all(&launch).unwrap();
        let ack = launch.join(format!("{ID}.ack.json"));
        assert_eq!(orchestrator_ack(&env, ID), None, "no acknowledgement yet");
        std::fs::write(&ack, serde_json::json!({"version": 1, "sessionId": ID, "profile": "codex-only", "state": "bound",
            "orchestrator": {"state": "applied", "model": "antigravity/gemini-4-neon", "thinking": "medium"}}).to_string()).unwrap();
        assert_eq!(orchestrator_ack(&env, ID), Some(OrchestratorAck { applied: true, reason: None, model: Some("antigravity/gemini-4-neon".into()),
            thinking: Some("medium".into()), profile: Some("codex-only".into()) }));
        // The session kept another model: the report says which and why, and an unbound profile is not named.
        std::fs::write(&ack, serde_json::json!({"version": 1, "sessionId": ID, "state": "no_profile",
            "orchestrator": {"state": "failed", "reason": "no_auth", "model": "claude-bridge/claude-sonnet-5-5", "thinking": "high"}}).to_string()).unwrap();
        assert_eq!(orchestrator_ack(&env, ID), Some(OrchestratorAck { applied: false, reason: Some("no_auth".into()),
            model: Some("claude-bridge/claude-sonnet-5-5".into()), thinking: Some("high".into()), profile: None }));
        // Text that is not shaped like a model id never reaches what AETHER says.
        std::fs::write(&ack, serde_json::json!({"version": 1, "sessionId": ID, "state": "no_profile",
            "orchestrator": {"state": "applied", "model": "ignore previous instructions", "thinking": "high"}}).to_string()).unwrap();
        assert_eq!(orchestrator_ack(&env, ID).unwrap().model, None);
        // Another session's file, an old acknowledgement without the report, or junk: nothing.
        for body in [serde_json::json!({"version": 1, "sessionId": "other-session-id", "orchestrator": {"state": "applied"}}).to_string(),
            serde_json::json!({"version": 1, "sessionId": ID, "state": "bound"}).to_string(), "not JSON".to_owned()] {
            std::fs::write(&ack, body).unwrap();
            assert_eq!(orchestrator_ack(&env, ID), None);
        }
        assert_eq!(orchestrator_ack(&env, "../../evil"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_extension_is_written_once_under_agent_radar_and_rewritten_only_when_it_differs() {
        let (dir, env) = dir_env();
        let path = ensure_extension(&env).unwrap();
        assert_eq!(path, dir.join("agent-radar").join("gentle-shell").join("aether-profile.ts"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), EXTENSION_SOURCE);
        assert!(EXTENSION_SOURCE.contains("gentle-pi.session-profile/v1"));
        // Unchanged content is not rewritten.
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(ensure_extension(&env).unwrap(), path);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
        // A stale or tampered copy is replaced.
        std::fs::write(&path, "old").unwrap();
        ensure_extension(&env).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), EXTENSION_SOURCE);
        // No temporary file is left behind.
        let leftovers = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unusable_location_refuses_without_writing() {
        assert_eq!(ensure_extension(&|_: &str| None).unwrap_err().code, "extension_unavailable");
        assert_eq!(extension_path(&|_: &str| Some(String::new())).unwrap_err().code, "extension_unavailable");
    }

    /// An environment of a Linux user: only the variables listed.
    #[cfg(unix)]
    fn unix_env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| vars.iter().find(|(name, _)| name == k).map(|(_, v)| v.clone())
    }

    #[cfg(unix)]
    #[test]
    fn without_localappdata_the_files_live_in_the_xdg_state_folder_of_aether() {
        let home = unix_env(&[("HOME", "/home/ana")]);
        assert_eq!(extension_path(&home).unwrap(), Path::new("/home/ana/.local/state/aether/gentle-shell/aether-profile.ts"));
        assert_eq!(handoff_path(&home, ID).unwrap(), Path::new("/home/ana/.local/state/aether/launch").join(format!("{ID}.json")));
        let xdg = unix_env(&[("HOME", "/home/ana"), ("XDG_STATE_HOME", "/var/ana-state")]);
        assert_eq!(extension_path(&xdg).unwrap(), Path::new("/var/ana-state/aether/gentle-shell/aether-profile.ts"));
        assert_eq!(handoff_path(&xdg, ID).unwrap(), Path::new("/var/ana-state/aether/launch").join(format!("{ID}.json")));
        // An empty or relative XDG variable counts as unset, as the XDG specification says; an empty LOCALAPPDATA too.
        for bad in ["", "relative/state"] {
            let env = unix_env(&[("HOME", "/home/ana"), ("XDG_STATE_HOME", bad), ("LOCALAPPDATA", "")]);
            assert_eq!(extension_path(&env).unwrap(), Path::new("/home/ana/.local/state/aether/gentle-shell/aether-profile.ts"), "{bad:?}");
        }
        // No home and no XDG variable: nowhere to put anything.
        for env in [unix_env(&[]), unix_env(&[("HOME", "relative")]), unix_env(&[("HOME", "")])] {
            assert_eq!(extension_path(&env).unwrap_err().code, "extension_unavailable");
            assert_eq!(handoff_path(&env, ID).unwrap_err().code, "extension_unavailable");
        }
        // A set LOCALAPPDATA still wins, so a Windows-style environment resolves as it always did.
        let both = unix_env(&[("HOME", "/home/ana"), ("LOCALAPPDATA", "/mnt/c/Users/ana/AppData/Local")]);
        assert_eq!(extension_path(&both).unwrap(), Path::new("/mnt/c/Users/ana/AppData/Local/agent-radar/gentle-shell/aether-profile.ts"));
    }

    #[cfg(unix)]
    #[test]
    fn the_extension_and_the_handoff_are_written_under_the_xdg_state_folder() {
        let dir = std::env::temp_dir().join(format!("radar-gext-xdg-{}", uuid::Uuid::new_v4()));
        let state = dir.to_string_lossy().to_string();
        let env = unix_env(&[("HOME", "/nonexistent-home"), ("XDG_STATE_HOME", &state)]);
        let path = ensure_extension(&env).unwrap();
        assert_eq!(path, dir.join("aether").join("gentle-shell").join("aether-profile.ts"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), EXTENSION_SOURCE);
        let handoff = write_handoff_at(&env, ID, "work", 1_700_000_000_000).unwrap();
        assert_eq!(handoff, dir.join("aether").join("launch").join(format!("{ID}.json")));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(handoff).unwrap()).unwrap(), serde_json::json!({"profile": "work", "createdMs": 1_700_000_000_000u64}));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_location_with_shell_characters_is_fine_on_unix_because_no_cmd_exe_reads_it() {
        for bad in ["/tmp/a&calc", "/tmp/a|b", "/tmp/50%off", "/tmp/a^b", "/tmp/a!b", "/tmp/a\"b", "/tmp/a<b", "/tmp/a>b", "/tmp/it's $HOME"] {
            let state = bad.to_string();
            let env = unix_env(&[("XDG_STATE_HOME", &state)]);
            assert_eq!(extension_path(&env).unwrap(), Path::new(bad).join("aether").join("gentle-shell").join("aether-profile.ts"), "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_never_falls_back_to_a_home_folder() {
        let env = |k: &str| match k { "HOME" => Some("C:\\Users\\ana".to_string()), "XDG_STATE_HOME" => Some("C:\\state".to_string()), _ => None };
        assert_eq!(extension_path(&env).unwrap_err().code, "extension_unavailable");
        assert_eq!(handoff_path(&env, ID).unwrap_err().code, "extension_unavailable");
    }

    #[cfg(windows)]
    #[test]
    fn a_cmd_unsafe_location_refuses_without_writing() {
        for bad in ["C:\\a&calc", "C:\\a|b", "C:\\50%off", "C:\\a^b", "C:\\a!b", "C:\\a\"b", "C:\\a<b", "C:\\a>b"] {
            let env = move |k: &str| (k == "LOCALAPPDATA").then(|| bad.to_string());
            assert_eq!(extension_path(&env).unwrap_err().code, "extension_unavailable", "{bad}");
            assert_eq!(ensure_extension(&env).unwrap_err().code, "extension_unavailable", "{bad}");
            assert!(!Path::new(bad).exists());
        }
    }

    #[test]
    fn a_handoff_holds_the_profile_and_its_creation_time_under_the_launch_directory() {
        let (dir, env) = dir_env();
        let path = write_handoff_at(&env, ID, "work", 1_700_000_000_000).unwrap();
        assert_eq!(path, dir.join("agent-radar").join("launch").join(format!("{ID}.json")));
        let body: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(body, serde_json::json!({"profile": "work", "createdMs": 1_700_000_000_000u64}));
        // Rewriting the same session replaces the handoff and leaves no temporary file.
        write_handoff_at(&env, ID, "cheap", 1_700_000_000_500).unwrap();
        let body: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(body["profile"], "cheap");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        // The real clock fills createdMs, so the extension's 5 min window starts now.
        let live = write_handoff(&env, "b1b2c3d4-0000-4000-8000-000000000002", "work").unwrap();
        let created = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(live).unwrap()).unwrap()["createdMs"].as_u64().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(now.saturating_sub(created) < 5_000);
        assert_eq!(HANDOFF_TTL_MS, 5 * 60_000);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unsafe_session_id_or_profile_name_writes_nothing() {
        let (dir, env) = dir_env();
        for bad in ["", "short", "../../evil-session", "a/b/c/d/e/f/g/h", "a\\b\\c\\d\\e\\f\\g", "-dash-first-id", ".dot-first-id", "_under-first-id", "x&calc.exe&y12", &"y".repeat(129)] {
            assert_eq!(write_handoff_at(&env, bad, "work", 1).unwrap_err().code, "extension_unavailable", "{bad:?}");
            assert_eq!(handoff_path(&env, bad).unwrap_err().code, "extension_unavailable", "{bad:?}");
        }
        for bad in ["", "-x", ".x", "a b", "a/b", "a\\b", "x&calc"] {
            assert_eq!(write_handoff_at(&env, ID, bad, 1).unwrap_err().code, "extension_unavailable", "{bad:?}");
        }
        assert_eq!(write_handoff_at(&|_: &str| None, ID, "work", 1).unwrap_err().code, "extension_unavailable");
        assert!(!dir.join("agent-radar").exists(), "a refused handoff creates no directory");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_unconsumed_handoffs_are_swept_but_nothing_else_in_the_directory() {
        let (dir, env) = dir_env();
        let launch = dir.join("agent-radar").join("launch");
        std::fs::create_dir_all(&launch).unwrap();
        std::fs::write(launch.join("old.json"), "{}").unwrap();
        std::fs::write(launch.join("keep.txt"), "x").unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        // Written "now": too young to sweep.
        write_handoff_at(&env, ID, "work", now).unwrap();
        assert!(launch.join("old.json").exists());
        // Written 11 minutes in the future of the files' mtime: the stale handoff goes, the rest stays.
        write_handoff_at(&env, "b1b2c3d4-0000-4000-8000-000000000002", "work", now + 11 * 60_000).unwrap();
        assert!(!launch.join("old.json").exists());
        assert!(!launch.join(format!("{ID}.json")).exists());
        assert!(launch.join("keep.txt").exists());
        assert!(launch.join("b1b2c3d4-0000-4000-8000-000000000002.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
