//! Native CLI activity polling, independent of aggregate usage statistics.
use crate::{
    collector::{now_ms, Sink},
    model::{Agent, AgentEvent, Kind},
    opencode_process::{self, Failure},
    opencode_session::{valid_id, Session},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    process::Command,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

const LIST_CAP: usize = 32;
const TRACK_CAP: usize = 128;
const RESPONSE_CAP: usize = 2 * 1024 * 1024;
struct Followed {
    parser: Session,
    baseline: bool,
}
#[derive(Default)]
struct State {
    sessions: HashMap<String, Followed>,
    connected: bool,
    offset: usize,
}
pub struct OpenCodeWatcher {
    sink: Sink,
    capture: Arc<AtomicBool>,
    stop: AtomicBool,
    state: Mutex<State>,
    started: u64,
}
impl OpenCodeWatcher {
    pub fn new(sink: Sink, capture: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            sink, capture,
            stop: AtomicBool::new(false),
            state: Mutex::new(State::default()),
            started: now_ms(),
        })
    }
    pub fn poll_with(&self, fetch: &mut dyn FnMut(&str) -> Result<Value, Failure>) {
        if self.stop.load(Ordering::SeqCst) { return; }
        let mut state = self.state.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let list = fetch("/api/session");
        let Some(data) = list.as_ref().ok().and_then(|v| v["data"].as_array()) else {
            state.connected = false;
            for s in state.sessions.values_mut() { s.baseline = true; }
            return;
        };
        let reconnect = !state.connected;
        state.connected = true;
        let mut ids = Vec::new();
        for v in data.iter().take(LIST_CAP) {
            if self.stop.load(Ordering::SeqCst) { return; }
            let Some(id) = v["id"].as_str().filter(|s| valid_id(s)) else { continue; };
            if !state.sessions.contains_key(id) && state.sessions.len() < TRACK_CAP {
                let created = v["time"]["created"].as_u64();
                let baseline = reconnect || !created.is_some_and(|t| t >= self.started);
                state.sessions.insert(id.into(), Followed {
                    parser: Session::default(), baseline,
                });
                if !baseline {
                    let mut event = AgentEvent::new(
                        Agent::Opencode, format!("opencode:{id}"),
                        created.unwrap_or(self.started), Kind::SessionStart,
                    );
                    event.id = format!("opencode:{id}:start");
                    event.source = Some("OpenCode CLI".into());
                    if !self.stop.load(Ordering::SeqCst) { (self.sink)(event); }
                }
            }
            if state.sessions.contains_key(id) && !ids.iter().any(|i| i == id) { ids.push(id.to_owned()); }
        }
        // Rotate the starting point so large/slow contexts cannot starve later sessions.
        if !ids.is_empty() {
            let offset = state.offset % ids.len();
            ids.rotate_left(offset);
        }
        for id in ids.iter().take(8) {
            if self.stop.load(Ordering::SeqCst) || Instant::now() >= deadline { break; }
            state.offset = state.offset.wrapping_add(1);
            let s = state.sessions.get_mut(id).unwrap();
            let context = fetch(&format!("/api/session/{id}/context"));
            let Some(data) = context.as_ref().ok().and_then(|v| v["data"].as_array()) else {
                s.baseline = true;
                continue;
            };
            let events = s.parser.apply(
                id, data, s.baseline, self.capture.load(Ordering::SeqCst), now_ms(),
            );
            s.baseline = false;
            for mut e in events {
                if self.stop.load(Ordering::SeqCst) { return; }
                if !self.capture.load(Ordering::SeqCst) { e.text = None; }
                (self.sink)(e);
            }
        }
    }
    pub fn poll(&self) {
        self.poll_with(&mut |path| {
            let bytes = opencode_process::run(
                api_command(path)?, &self.stop, Duration::from_secs(1), RESPONSE_CAP,
            )?;
            serde_json::from_slice(&bytes).map_err(|_| Failure::Io)
        });
    }
    pub fn spawn(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let me = self.clone();
        std::thread::spawn(move || {
            while !me.stop.load(Ordering::SeqCst) {
                me.poll();
                for _ in 0..20 {
                    if me.stop.load(Ordering::SeqCst) { break; }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
    }
    pub fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }
}
// Accept only the two verified GET routes; no payload is ever a shell argument.
fn api_command(path: &str) -> Result<Command, Failure> {
    let valid = path == "/api/session" || path.strip_prefix("/api/session/")
        .and_then(|s| s.strip_suffix("/context")).is_some_and(valid_id);
    if !valid { return Err(Failure::Io); }
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd.exe");
        // npm installs a .cmd shim. raw_arg preserves cmd's required /s /c quoting.
        c.args(["/d", "/s", "/c"]).raw_arg(format!("\"opencode.cmd api GET {path}\""));
        Ok(c)
    }
    #[cfg(not(windows))] {
        let mut c = Command::new("opencode");
        c.args(["api", "GET", path]);
        Ok(c)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use serde_json::json;
    use std::sync::{Mutex, atomic::Ordering};
    fn listing(ids: &[(&str, u64)]) -> Value { json!({"data":ids.iter().map(|(id,t)| json!({"id":id,"time":{"created":t}})).collect::<Vec<_>>()}) }
    fn context(ids: &[&str]) -> Value { json!({"data":ids.iter().map(|id| json!({"id":id,"type":"user","text":"synthetic prompt"})).collect::<Vec<_>>()}) }
    #[test]
    fn watcher_baselines_reconnects_and_emits_new_sessions_without_replay() {
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new())); let copy = events.clone();
        let w = OpenCodeWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("old",1)]) } else { context(&["m1"]) }));
        assert!(events.lock().unwrap().is_empty());
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("old",1),("new",u64::MAX)]) } else if path.contains("/old/") { context(&["m1","m2"]) } else { context(&["m1"]) }));
        assert_eq!(events.lock().unwrap().len(), 3);
        assert_eq!(events.lock().unwrap().iter().filter(|e| e.kind == Kind::SessionStart).count(), 1);
        w.poll_with(&mut |_| Err(Failure::Exit));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("old",1),("new",u64::MAX)]) } else { context(&["m1","m2","m3"]) }));
        assert_eq!(events.lock().unwrap().len(), 3, "reconnect must baseline missed history");
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("new",u64::MAX)]) } else { context(&["m1","m2","m3","m4"]) }));
        assert_eq!(events.lock().unwrap().len(), 4);
    }
    #[cfg(windows)]
    #[test]
    fn shim_passes_get_routes_without_shell_path_conversion() {
        let dir = std::env::temp_dir().join(format!("shim-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("opencode.cmd"), "@echo off\r\necho %1 %2 %3\r\n").unwrap();
        let mut c = api_command("/api/session/ses_example/context").unwrap();
        c.env("PATH", &dir).current_dir(&dir);
        let out = opencode_process::run(c, &AtomicBool::new(false), Duration::from_secs(2), 100).unwrap();
        assert_eq!(String::from_utf8(out).unwrap().trim(), "api GET /api/session/ses_example/context");
        assert!(api_command("/api/session/x&whoami/context").is_err());
        assert!(api_command("/api/session/../config/context").is_err());
    }
    #[test]
    fn watcher_caps_list_and_baselines_context_failure() {
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new())); let copy = events.clone();
        let w = OpenCodeWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)));
        w.poll_with(&mut |path| if path == "/api/session" { Ok(listing(&[("old", 1)])) } else { Err(Failure::Io) });
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("old", 1)]) } else { context(&["m1"]) }));
        assert!(events.lock().unwrap().is_empty());
        let many = json!({"data": (0..40).map(|i| json!({"id":format!("s{i}"),"time":{"created":1}})).chain([json!({"id":"bad/path"})]).collect::<Vec<_>>()});
        let mut contexts = 0;
        let mut requested = std::collections::HashSet::new();
        for _ in 0..6 {
            w.poll_with(&mut |path| {
                if path == "/api/session" { Ok(many.clone()) }
                else {
                    contexts += 1;
                    requested.insert(path.to_owned());
                    Ok(context(&["m1"]))
                }
            });
        }
        assert_eq!(contexts, 48); // Eight per cycle; only the first 32 are queried.
        assert_eq!(requested.len(), 32);
        assert!(!requested.contains("/api/session/s32/context"));
        assert!(events.lock().unwrap().is_empty());
        w.stop(); w.spawn().join().unwrap();
    }
    #[test]
    fn watcher_rechecks_capture_on_every_emission_and_stops_without_fetch() {
        let capture = Arc::new(AtomicBool::new(true)); let gate = capture.clone();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new())); let copy = events.clone();
        let w = OpenCodeWatcher::new(Arc::new(move |e| { if e.kind == Kind::ModelCall { gate.store(false, Ordering::SeqCst); } copy.lock().unwrap().push(e); }), capture);
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[]) } else { unreachable!() }));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[("new",u64::MAX)]) } else { json!({"data":[{"id":"m","type":"assistant","time":{"completed":4},"content":[{"type":"text","text":"private"}]}]}) }));
        let e = events.lock().unwrap(); assert_eq!(e.len(), 3); assert!(e.iter().all(|e| e.text.is_none())); drop(e);
        w.stop(); w.poll_with(&mut |_| panic!("must not fetch after stop"));
    }
}
