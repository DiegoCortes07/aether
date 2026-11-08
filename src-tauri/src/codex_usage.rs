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
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_secs(60);
const REPLY_TIMEOUT: Duration = Duration::from_secs(25);
const RETRY_AFTER: Duration = Duration::from_secs(30);
const RETRY_AFTER_MISSING: Duration = Duration::from_secs(10 * 60);

// Compatibility stop targets live quota owners, never observed agent processes.
static OWNERS: Mutex<Vec<Weak<Control>>> = Mutex::new(Vec::new());

#[derive(Default)]
struct State {
    stopped: bool,
    child: Option<Child>,
}

#[derive(Default)]
struct Control {
    state: Mutex<State>,
    wake: Condvar,
}

impl Control {
    fn stop(&self) {
        self.state.lock().unwrap().stopped = true;
        self.wake.notify_all();
    }

    fn stopped(&self) -> bool {
        self.state.lock().unwrap().stopped
    }

    fn wait(&self, duration: Duration) -> bool {
        let state = self.state.lock().unwrap();
        self.wake.wait_timeout_while(state, duration, |s| !s.stopped)
            .unwrap().0.stopped
    }

    fn launch(
        &self,
        spawn: impl FnOnce() -> std::io::Result<Child>,
    ) -> Result<(std::process::ChildStdin, std::process::ChildStdout), String> {
        // Serialize the stop check, launch and registration. Never wait or call a sink here.
        let mut state = self.state.lock().unwrap();
        if state.stopped { return Err("codex usage stopped".into()); }
        state.child = Some(spawn().map_err(|e| format!("cannot start codex: {e}"))?);
        let child = state.child.as_mut().unwrap();
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        Ok((stdin, stdout))
    }

    fn reap(&self) {
        let child = self.state.lock().unwrap().child.take();
        if let Some(mut child) = child {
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
}

/// Owns one quota retry loop and its process canceller. Stop/Drop only signal;
/// consuming join waits for both threads and any active sink to finish.
pub struct Worker {
    control: Arc<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    canceller: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn stop(&self) { self.control.stop(); }

    pub fn join(mut self) -> std::thread::Result<()> {
        self.stop();
        let result = self.thread.take().unwrap().join();
        let cancelled = self.canceller.take().unwrap().join();
        result.and(cancelled)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.thread.is_some() { self.stop(); }
    }
}

fn spawn_loop(mut poll: impl FnMut(&Arc<Control>) -> Result<(), String> + Send + 'static) -> Worker {
    let control = Arc::new(Control::default());
    let mut owners = OWNERS.lock().unwrap();
    owners.retain(|owner| owner.strong_count() > 0);
    owners.push(Arc::downgrade(&control));
    drop(owners);
    let cancel = control.clone();
    let canceller = std::thread::spawn(move || {
        let state = cancel.state.lock().unwrap();
        drop(cancel.wake.wait_while(state, |s| !s.stopped).unwrap());
        cancel.reap();
    });
    let run = control.clone();
    let thread = std::thread::spawn(move || {
        while !run.stopped() {
            let result = poll(&run);
            run.reap();
            let wait = match result {
                Err(ref e) if e.starts_with("cannot start") => RETRY_AFTER_MISSING,
                _ => RETRY_AFTER,
            };
            if run.wait(wait) { break; }
        }
    });
    Worker { control, thread: Some(thread), canceller: Some(canceller) }
}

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

/// Signals all currently live quota pollers, including legacy detached starts.
/// Unlike the old child-only stop, retries also stop; later owners are unaffected.
/// Owned app-server trees are killed asynchronously, never external agent sessions.
pub fn stop() {
    let owners: Vec<_> = OWNERS.lock().unwrap().iter().filter_map(Weak::upgrade).collect();
    for owner in owners { owner.stop(); }
}

struct Session<'a> {
    control: &'a Control,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.control.reap();
        if let Some(reader) = self.reader.take() { let _ = reader.join(); }
    }
}

/// One app-server lifetime. Returns when the process dies or stops answering.
fn run_once(sink: &UsageSink, control: &Control) -> Result<(), String> {
    let mut session = Session { control, reader: None };
    let (mut stdin, stdout) = control.launch(spawn_codex)?;

    let (tx, rx) = mpsc::channel::<String>();
    session.reader = Some(std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    }));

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
    while !control.stopped() {
        write(&mut stdin, request(next_id, "account/rateLimits/read", Value::Null)).map_err(|e| e.to_string())?;
        next_id += 1;
        // Drain replies and update notifications until it is time to ask again.
        let deadline = std::time::Instant::now() + POLL_EVERY;
        while !control.stopped() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(line) => {
                    if control.stopped() { return Ok(()); }
                    if let Some(u) = usage_from_line(&line, now_ms()) {
                        sink(u);
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Err("codex app-server exited".into()),
            }
        }
    }
    Ok(())
}

/// Starts one owned poller with the existing quota protocol and retry cadence.
pub fn spawn_owned(sink: UsageSink) -> Worker {
    spawn_loop(move |control| run_once(&sink, control))
}

/// Compatibility wrapper: deliberately detaches until the public `stop()` signal.
pub fn spawn(sink: UsageSink) {
    detach(spawn_owned(sink));
}

fn detach(mut worker: Worker) {
    worker.thread.take();
    worker.canceller.take();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Agent;

    // The compatibility-stop test must not cancel another test's registered owner.
    static TEST_OWNERS: Mutex<()> = Mutex::new(());

    #[test]
    fn owned_stop_wakes_retry_and_releases_callback() {
        let _owners = TEST_OWNERS.lock().unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = spawn_loop(move |_| {
            tx.send(()).unwrap();
            Err("cannot start fake".into())
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.stop();
        worker.stop();
        worker.join().unwrap();
        assert!(rx.recv().is_err());
        let _: fn(UsageSink) = spawn;
        let _: fn(UsageSink) -> Worker = spawn_owned;
    }

    #[test]
    fn stop_during_callback_has_no_next_poll_and_is_owner_local() {
        let _owners = TEST_OWNERS.lock().unwrap();
        let (entered, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let worker = spawn_loop(move |_| {
            entered.send(()).unwrap();
            wait.recv().unwrap();
            Ok(())
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| worker.stop());
            s.spawn(|| worker.stop());
        });
        let (next, next_rx) = mpsc::channel();
        let future = spawn_loop(move |_| {
            next.send(()).unwrap();
            Ok(())
        });
        worker.stop();
        next_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        future.join().unwrap();
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(rx.recv().is_err());
    }

    #[test]
    fn drop_signals_without_waiting_for_callback() {
        let _owners = TEST_OWNERS.lock().unwrap();
        let (entered, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let worker = spawn_loop(move |_| {
            entered.send(()).unwrap();
            wait.recv().unwrap();
            done.send(()).unwrap();
            Ok(())
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(worker);
        release.send(()).unwrap();
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn idle_wait_and_detached_compatibility_are_stoppable() {
        let _owners = TEST_OWNERS.lock().unwrap();
        let control = Arc::new(Control::default());
        let waiting = control.clone();
        let (ready, rx) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let state = waiting.state.lock().unwrap();
            ready.send(()).unwrap();
            let stopped = waiting.wake.wait_timeout_while(state, RETRY_AFTER_MISSING, |s| !s.stopped).unwrap().0.stopped;
            assert!(stopped);
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        control.stop();
        waiter.join().unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = spawn_loop(move |_| {
            tx.send(()).unwrap();
            Ok(())
        });
        let control = worker.control.clone();
        detach(worker);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        stop();
        assert!(control.stopped());
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    #[ignore = "child-process fixture, invoked only by registration test"]
    fn child_fixture() {
        use std::io::Read;
        std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
    }

    fn fixture_child() -> std::io::Result<Child> {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "codex_usage::tests::child_fixture", "--ignored", "--nocapture"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
    }

    #[test]
    fn stop_serializes_with_process_registration_and_reaps_only_owned_child() {
        use std::io::Read;
        let mut unrelated = fixture_child().unwrap();
        let control = Arc::new(Control::default());
        let launch = control.clone();
        let (entered, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let starter = std::thread::spawn(move || launch.launch(|| {
            entered.send(()).unwrap();
            wait.recv().unwrap();
            fixture_child()
        }).unwrap());
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let stopping = control.clone();
        let stopper = std::thread::spawn(move || { stopping.stop(); stopping.reap(); });
        release.send(()).unwrap();
        let (_stdin, mut stdout) = starter.join().unwrap();
        stopper.join().unwrap();
        assert!(control.launch(|| panic!("must not launch after stop")).is_err());
        let (done, rx) = mpsc::channel();
        std::thread::spawn(move || {
            stdout.read_to_end(&mut Vec::new()).unwrap();
            done.send(()).unwrap();
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(control.state.lock().unwrap().child.is_none());
        let unrelated_status = unrelated.try_wait().unwrap();
        unrelated.kill().unwrap();
        unrelated.wait().unwrap();
        assert!(unrelated_status.is_none(), "another CLI session must remain alive");
    }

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
