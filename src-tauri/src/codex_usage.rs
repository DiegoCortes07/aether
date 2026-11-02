//! Reads Codex plan usage by asking the user's own `codex app-server` over its documented
//! JSON-RPC (`account/rateLimits/read`, plus the `account/rateLimits/updated` notification).
//!
//! The app-server is started through the user's `codex` binary and uses the login Codex already
//! has; this program never touches Codex credentials. One child process is kept alive and asked
//! again every minute instead of spawning Codex repeatedly.

use crate::collector::now_ms;
use crate::usage::{parse_codex_snapshot, PlanUsage, UsageSink};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_secs(60);
const REPLY_TIMEOUT: Duration = Duration::from_secs(25);
const RETRY_AFTER: Duration = Duration::from_secs(30);
const RETRY_AFTER_MISSING: Duration = Duration::from_secs(10 * 60);

/// The running app-server, so it can be stopped when the app exits.
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

/// Interprets one JSON-RPC line from the app-server: a response to a rate limit read, or the
/// rate limit update notification. Everything else is ignored.
pub fn usage_from_line(line: &str, now_ms: u64) -> Option<PlanUsage> {
    let v: Value = serde_json::from_str(line).ok()?;
    if let Some(result) = v.get("result") {
        return parse_codex_snapshot(result, now_ms);
    }
    if v.get("method").and_then(Value::as_str) == Some("account/rateLimits/updated") {
        return parse_codex_snapshot(v.get("params")?, now_ms);
    }
    None
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({ "id": id, "method": method, "params": params }).to_string()
}

fn spawn_codex() -> std::io::Result<Child> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        // `codex` is an npm .cmd shim on Windows; run it through cmd without opening a console window.
        let mut c = Command::new("cmd");
        c.args(["/C", "codex", "app-server"]).creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("codex");
        c.arg("app-server");
        c
    };
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

/// Stops the app-server and anything it started (the `cmd` shim has children on Windows).
pub fn stop() {
    if let Some(mut child) = CHILD.lock().unwrap().take() {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &child.id().to_string(), "/T", "/F"])
                .creation_flags(0x0800_0000)
                .output();
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// One app-server lifetime. Returns when the process dies or stops answering.
fn run_once(sink: &UsageSink) -> Result<(), String> {
    let mut child = spawn_codex().map_err(|e| format!("cannot start codex: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    *CHILD.lock().unwrap() = Some(child);

    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let write = |stdin: &mut std::process::ChildStdin, s: String| {
        stdin.write_all(s.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush())
    };
    write(&mut stdin, request(1, "initialize", json!({"clientInfo": {"name": "agent-radar", "title": "Agent Radar", "version": "0.1.0"}})))
        .map_err(|e| e.to_string())?;
    // Wait for the initialize reply.
    loop {
        let line = rx.recv_timeout(REPLY_TIMEOUT).map_err(|e| format!("initialize: {e}"))?;
        if serde_json::from_str::<Value>(&line).ok().and_then(|v| v.get("id").and_then(Value::as_u64)) == Some(1) {
            break;
        }
    }
    write(&mut stdin, json!({"method": "initialized", "params": {}}).to_string()).map_err(|e| e.to_string())?;

    let mut next_id = 2;
    loop {
        write(&mut stdin, request(next_id, "account/rateLimits/read", Value::Null)).map_err(|e| e.to_string())?;
        next_id += 1;
        // Drain replies and update notifications until it is time to ask again.
        let deadline = std::time::Instant::now() + POLL_EVERY;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(line) => {
                    if let Some(u) = usage_from_line(&line, now_ms()) {
                        sink(u);
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Err("codex app-server exited".into()),
            }
        }
    }
}

/// Starts the background poller. Quietly retries if `codex` is missing or logged out.
pub fn spawn(sink: UsageSink) {
    std::thread::spawn(move || loop {
        let result = run_once(&sink);
        stop();
        let wait = match result {
            Err(ref e) if e.starts_with("cannot start") => RETRY_AFTER_MISSING,
            _ => RETRY_AFTER,
        };
        std::thread::sleep(wait);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Agent;

    #[test]
    fn reads_the_response_to_a_rate_limit_read() {
        let line = r#"{"id":2,"result":{"rateLimits":{"planType":"plus","primary":{"usedPercent":19,"windowDurationMins":300,"resetsAt":1793600000},"secondary":{"usedPercent":61,"windowDurationMins":10080,"resetsAt":1793800000}},"rateLimitsByLimitId":{"codex":{}}}}"#;
        let u = usage_from_line(line, 1).unwrap();
        assert_eq!(u.agent, Agent::Codex);
        assert_eq!(u.windows.len(), 2);
    }

    #[test]
    fn reads_the_update_notification() {
        let line = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"primary":{"usedPercent":22,"windowDurationMins":300,"resetsAt":1793600000}}}}"#;
        let u = usage_from_line(line, 1).unwrap();
        assert_eq!(u.windows[0].used_percent, 22.0);
    }

    #[test]
    fn ignores_everything_else() {
        for line in [
            r#"{"id":1,"result":{"userAgent":"codex"}}"#,
            r#"{"method":"thread/started","params":{}}"#,
            r#"{"id":2,"error":{"code":-32600,"message":"not logged in"}}"#,
            "not json",
            "",
        ] {
            assert!(usage_from_line(line, 1).is_none(), "{line}");
        }
    }

    #[test]
    fn requests_are_json_rpc_lines() {
        let r = request(7, "account/rateLimits/read", Value::Null);
        let v: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["id"], 7);
        assert_eq!(v["method"], "account/rateLimits/read");
        assert!(!r.contains('\n'));
    }
}
