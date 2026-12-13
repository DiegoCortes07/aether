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

const TRACK_CAP: usize = 128;
const RESPONSE_CAP: usize = 2 * 1024 * 1024;
struct Followed {
    parser: Session,
    baseline: bool,
    parent: Option<String>,
    /// The folder the session works in (its `directory`), so every event says which project it belongs to.
    project: Option<String>,
    /// Deferred `SessionStart` timestamp until the first context check confirms this is not Radar's own inference.
    pending_start: Option<u64>,
}

/// A usable directory from the session list: one line of text, not empty and not absurdly long.
fn clean_directory(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    (!s.trim().is_empty() && s.chars().count() <= 1024 && !s.chars().any(|c| c.is_control())).then(|| s.to_string())
}
#[derive(Default)]
struct State {
    sessions: HashMap<String, Followed>,
    connected: bool,
    offset: usize,
    cursor: Option<String>,
    cursors: std::collections::HashSet<String>,
    scan_ids: Vec<String>,
    inventory: Vec<String>,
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
        let route = state.cursor.as_ref().map(|c| format!("/api/session?cursor={c}")).unwrap_or_else(|| "/api/session".into());
        let list = fetch(&route);
        let Some(data) = list.as_ref().ok().and_then(|v| v["data"].as_array()) else {
            state.connected = false;
            state.cursor = None; state.cursors.clear(); state.scan_ids.clear();
            for s in state.sessions.values_mut() { s.baseline = true; }
            return;
        };
        let reconnect = !state.connected;
        state.connected = true;
        let mut ids = Vec::new();
        for v in data.iter().take(TRACK_CAP) {
            if self.stop.load(Ordering::SeqCst) { return; }
            let Some(id) = v["id"].as_str().filter(|s| valid_id(s)) else { continue; };
            let parent = v["parentID"].as_str().filter(|p| valid_id(p)).map(|p| format!("opencode:{p}"));
            // v2.4.2 nests the working directory under location; retain support for older listings.
            let project = clean_directory(&v["location"]["directory"]).or_else(|| clean_directory(&v["directory"]));
            if project.as_deref().is_some_and(crate::assistant::is_assistant_workspace) {
                continue;
            }
            if !state.sessions.contains_key(id) && state.sessions.len() < TRACK_CAP {
                let created = v["time"]["created"].as_u64();
                let baseline = reconnect || !created.is_some_and(|t| t >= self.started);
                state.sessions.insert(id.into(), Followed {
                    parser: Session::default(),
                    baseline,
                    parent: parent.clone(),
                    project: project.clone(),
                    pending_start: (!baseline).then(|| created.unwrap_or(self.started)),
                });
            }
            if let Some(s) = state.sessions.get_mut(id) {
                s.parent = parent;
                if project.is_some() { s.project = project; }
            }
            if state.sessions.contains_key(id) && !ids.iter().any(|i| i == id) { ids.push(id.to_owned()); }
        }
        for id in &ids { if !state.scan_ids.contains(id) { state.scan_ids.push(id.clone()); } }
        let next = list.as_ref().ok().and_then(|v| v["cursor"]["next"].as_str()).filter(|c| valid_cursor(c)).map(str::to_owned);
        if let Some(next) = next.filter(|c| state.cursors.len() < TRACK_CAP && state.cursors.insert(c.clone())) {
            state.cursor = Some(next);
            for id in &state.inventory { if !ids.contains(id) { ids.push(id.clone()); } }
            for id in &state.scan_ids { if !ids.contains(id) { ids.push(id.clone()); } }
        } else {
            state.cursor = None; state.cursors.clear();
            state.inventory = std::mem::take(&mut state.scan_ids);
            ids = state.inventory.clone();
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
            if s.parser.is_own_inference() {
                s.pending_start = None;
                continue;
            }
            if let Some(ts) = s.pending_start.take() {
                let mut event = AgentEvent::new(
                    Agent::Opencode, format!("opencode:{id}"), ts, Kind::SessionStart,
                );
                event.id = format!("opencode:{id}:start");
                event.source = Some("OpenCode CLI".into());
                event.parent_session_id = s.parent.clone();
                event.project = s.project.clone();
                if !self.stop.load(Ordering::SeqCst) { (self.sink)(event); }
            }
            for mut e in events {
                if self.stop.load(Ordering::SeqCst) { return; }
                if !self.capture.load(Ordering::SeqCst) { e.text = None; }
                e.parent_session_id = s.parent.clone();
                if e.project.is_none() { e.project = s.project.clone(); }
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
fn valid_cursor(s: &str) -> bool {
    !s.is_empty() && s.len() <= 4096 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}
// Only fixed GET routes and strictly validated URL-safe cursor tokens reach the shim.
fn api_command(path: &str) -> Result<Command, Failure> {
    let valid = path == "/api/session" || path.strip_prefix("/api/session?cursor=").is_some_and(valid_cursor) || path.strip_prefix("/api/session/")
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
    fn valid_cursor_route_is_accepted() {
        assert!(api_command("/api/session?cursor=safe_123-AB").is_ok());
    }
    #[test]
    fn parent_is_attached_to_child_events() {
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new())); let copy = events.clone();
        let w = OpenCodeWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { listing(&[]) } else { unreachable!() }));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { json!({"data":[{"id":"child","parentID":"parent","time":{"created":u64::MAX}}]}) } else { context(&["m"]) }));
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.parent_session_id.as_deref() == Some("opencode:parent")));
    }
    #[test]
    fn cursor_pages_and_parent_ids() {
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new())); let copy = events.clone();
        let w = OpenCodeWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)));
        let mut paths = Vec::new();
        for _ in 0..3 {
            w.poll_with(&mut |path| {
                paths.push(path.to_owned());
                Ok(if path == "/api/session" { json!({"data":[{"id":"a","time":{"created":1}}],"cursor":{"next":"safe_123"}}) }
                else if path == "/api/session?cursor=safe_123" { json!({"data":[{"id":"child","parentID":"a","time":{"created":u64::MAX}}],"cursor":{"next":null}}) }
                else { context(&["m1"]) })
            });
        }
        assert!(paths.contains(&"/api/session?cursor=safe_123".to_owned()));
        let e = events.lock().unwrap();
        let child: Vec<_> = e.iter().filter(|e| e.session_id == "opencode:child").collect();
        assert_eq!(child.len(), 2);
        assert!(child.iter().all(|e| e.parent_session_id.as_deref() == Some("opencode:a")));
        assert!(api_command("/api/session?cursor=safe_123-AB").is_ok());
        for token in ["", "a/b", "a+b", "a=b", "a%20", "a b", "a&b", "a;b", "a$b", "a`b", "a\"b", "a'b"] {
            assert!(api_command(&format!("/api/session?cursor={token}")).is_err(), "{token}");
        }
        assert!(api_command("/api/session?limit=2").is_err());
        assert!(api_command(&format!("/api/session?cursor={}", "a".repeat(4097))).is_err());
    }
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
        assert_eq!(contexts, 48); // Eight per cycle, rotating across all returned sessions.
        assert_eq!(requested.len(), 40);
        assert!(requested.contains("/api/session/s32/context"));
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

#[cfg(test)]
mod independent_security {
    use super::*;
    use crate::model::{Kind, Status};
    use serde_json::json;
    use std::sync::atomic::Ordering;
    fn setup() -> (Arc<OpenCodeWatcher>, Arc<Mutex<Vec<AgentEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        (
            OpenCodeWatcher::new(
                Arc::new(move |e| copy.lock().unwrap().push(e)),
                Arc::new(AtomicBool::new(true)),
            ),
            seen,
        )
    }
    #[test]
    fn route_boundary_before_spawn() {
        for n in [1, 4096] {
            assert!(api_command(&format!("/api/session?cursor={}", "a".repeat(n))).is_ok());
        }
        for n in [0, 4097] {
            assert!(api_command(&format!("/api/session?cursor={}", "a".repeat(n))).is_err());
        }
        for b in 0u8..=127 {
            let token = format!("a{}b", char::from(b));
            assert_eq!(
                api_command(&format!("/api/session?cursor={token}")).is_ok(),
                b.is_ascii_alphanumeric() || b == b'_' || b == b'-',
                "byte {b}"
            );
        }
        for p in [
            "/api/session?cursor=a&limit=2",
            "/api/session?limit=2",
            "/api/session/x/context?cursor=a",
            "/api/session/../context",
            "/api/session/x%2f/context",
            "/api/session/é/context",
            "/api/session?cursor=é",
        ] {
            assert!(api_command(p).is_err());
        }
        assert!(api_command(&format!("/api/session/{}/context", "a".repeat(128))).is_ok());
        assert!(api_command(&format!("/api/session/{}/context", "a".repeat(129))).is_err());
        #[cfg(windows)]
        {
            let c = api_command("/api/session?cursor=SAFE_123-ab").unwrap();
            assert_eq!(c.get_program(), "cmd.exe");
            assert_eq!(
                c.get_args()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
                vec![
                    "/d",
                    "/s",
                    "/c",
                    "\"opencode.cmd api GET /api/session?cursor=SAFE_123-ab\""
                ]
            );
        }
    }
    #[test]
    fn capture_toggle_and_terminal_privacy() {
        for trigger in [Kind::SessionStart, Kind::ToolStart] {
            let gate = Arc::new(AtomicBool::new(true));
            let toggle = gate.clone();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let copy = seen.clone();
            let w = OpenCodeWatcher::new(
                Arc::new(move |e: AgentEvent| {
                    if e.kind == trigger {
                        toggle.store(false, Ordering::SeqCst);
                    }
                    copy.lock().unwrap().push(e);
                }),
                gate,
            );
            w.poll_with(&mut |_| Ok(json!({"data":[]})));
            let rec = json!({"id":"m","type":"assistant","content":[{"type":"reasoning","text":"HIDDEN_REASON"},{"type":"tool","id":"t","name":"read","state":{"status":"error","input":{"path":"PRIVATE_PATH"},"content":[{"type":"text","text":"PRIVATE_RESULT"},{"type":"image","text":"HIDDEN_IMAGE"}]}}]});
            for _ in 0..2 {
                w.poll_with(&mut |p|Ok(if p=="/api/session"{json!({"data":[{"id":"child","parentID":"parent","time":{"created":u64::MAX}}]})}else{json!({"data":[rec]})}));
            }
            let e = seen.lock().unwrap();
            assert_eq!(e.len(), 3);
            assert_eq!(e[1].status, Some(Status::Pending));
            assert_eq!(e[2].status, Some(Status::Error));
            assert!(e
                .iter()
                .all(|e| e.parent_session_id.as_deref() == Some("opencode:parent")));
            if trigger == Kind::SessionStart {
                assert!(e.iter().all(|e| e.text.is_none()));
            } else {
                assert_eq!(e[1].text.as_deref(), Some("PRIVATE_PATH"));
            }
            assert!(e[2].text.is_none());
            assert!(e.iter().all(|e| e.detail.is_none()));
            let text = serde_json::to_string(&*e).unwrap();
            for s in ["PRIVATE_RESULT", "HIDDEN_REASON", "HIDDEN_IMAGE"] {
                assert!(!text.contains(s));
            }
        }
    }
    #[test]
    fn opencode_v2_location_supplies_the_project_for_session_linking() {
        let (w, seen) = setup();
        w.poll_with(&mut |_| Ok(json!({"data":[]})));
        w.poll_with(&mut |path| Ok(if path == "/api/session" {
            json!({"data":[{"id":"ses_new", "time":{"created":u64::MAX}, "location":{"directory":"C:/test/work"}}]})
        } else { json!({"data":[{"id":"m1", "type":"user", "text":"Hola!"}]}) }));
        let events = seen.lock().unwrap();
        assert!(events.iter().any(|e| e.kind == Kind::SessionStart));
        assert!(events.iter().all(|e| e.project.as_deref() == Some("C:/test/work")));
    }

    #[test]
    fn parent_ids_and_session_context_limits() {
        for (parent, expected) in [
            ("valid-parent", Some("opencode:valid-parent")),
            ("bad/path", None),
            ("x&calc", None),
            ("", None),
        ] {
            let (w, seen) = setup();
            w.poll_with(&mut |_| Ok(json!({"data":[]})));
            w.poll_with(&mut |p| {
                Ok(if p == "/api/session" {
                    json!({"data":[{"id":"child","parentID":parent,"time":{"created":u64::MAX}}]})
                } else {
                    json!({"data":[{"id":"m","type":"user","text":"hello"}]})
                })
            });
            assert!(seen
                .lock()
                .unwrap()
                .iter()
                .all(|e| e.parent_session_id.as_deref() == expected));
        }
        let (w, _) = setup();
        let mut contexts = 0;
        w.poll_with(&mut |p|Ok(if p=="/api/session"{json!({"data":(0..130).map(|i|json!({"id":format!("s{i}"),"time":{"created":1}})).collect::<Vec<_>>()})}else{contexts+=1;json!({"data":[]})}));
        assert_eq!(contexts, 8);
        assert_eq!(w.state.lock().unwrap().sessions.len(), 128);
    }
    #[test]
    fn cursors_bound_repeat_and_fair_reconnect() {
        let (w, _) = setup();
        let mut root_calls = 0;
        for i in 0..130 {
            w.poll_with(&mut |p| {
                if p == "/api/session" {
                    root_calls += 1;
                }
                Ok(json!({"data":[],"cursor":{"next":format!("c{i}")}}))
            });
            assert!(w.state.lock().unwrap().cursors.len() <= 128);
        }
        assert_eq!(root_calls, 2);
        let (w, _) = setup();
        for _ in 0..2 {
            w.poll_with(&mut |_| Ok(json!({"data":[],"cursor":{"next":"same"}})));
        }
        assert!(w.state.lock().unwrap().cursor.is_none());
        let (w, seen) = setup();
        let mut fetched = std::collections::HashSet::new();
        for reconnect in [false, true] {
            if reconnect {
                w.poll_with(&mut |_| Err(Failure::Exit));
            }
            for _ in 0..12 {
                let mut count = 0;
                w.poll_with(&mut |p|Ok(if p.starts_with("/api/session?")||p=="/api/session" {
                    let start=if p=="/api/session"{0}else{20};
                    json!({"data":(start..start+20).map(|i|json!({"id":format!("s{i}"),"time":{"created":1}})).collect::<Vec<_>>(),"cursor":{"next":if start==0{Some("next")}else{None}}})
                }else{count+=1;fetched.insert(p.to_owned());json!({"data":[{"id":if reconnect{"missed"}else{"old"},"type":"user","text":"must baseline"}]})}));
                assert!(count <= 8);
            }
        }
        assert_eq!(fetched.len(), 40);
        assert!(seen.lock().unwrap().is_empty());
    }
    #[test]
    fn tool_states_and_unicode() {
        for (state, status) in [
            ("pending", None),
            ("running", None),
            ("unknown", None),
            ("completed", Some(Status::Ok)),
            ("error", Some(Status::Error)),
        ] {
            let mut s = Session::default();
            let r = json!({"id":"m","type":"assistant","content":[{"type":"tool","id":"t","name":"read","state":{"status":state,"input":{"path":"漢".repeat(4200)},"content":[{"type":"text","text":"é".repeat(4200)},{"type":"image","text":"HIDDEN"}]}}]});
            let events = s.apply("s", &[r.clone()], false, true, 1);
            assert_eq!(events.len(), if status.is_some() { 2 } else { 1 });
            assert_eq!(events[0].status, Some(Status::Pending));
            assert_eq!(events[0].text.as_ref().unwrap().chars().count(), 4000);
            if let Some(status) = status {
                assert_eq!(events[1].status, Some(status));
                assert_eq!(events[1].text.as_ref().unwrap().chars().count(), 4000);
            }
            assert!(s.apply("s", &[r], false, true, 2).is_empty());
        }
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use serde_json::json;
    use std::sync::{Mutex, atomic::Ordering};

    fn watcher() -> (Arc<OpenCodeWatcher>, Arc<Mutex<Vec<AgentEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        (OpenCodeWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true))), events)
    }
    fn session(directory: Value) -> Value {
        json!({"data":[{"id":"ses_a","directory":directory,"time":{"created":u64::MAX}}]})
    }
    fn context(records: Value) -> Value { json!({"data": records}) }
    fn turn() -> Value {
        context(json!([
            {"id":"m1","type":"user","text":"edit it","time":{"created":1000}},
            {"id":"m2","type":"idle","time":{"created":2000}},
        ]))
    }
    fn run(directory: Value) -> Vec<AgentEvent> {
        let (w, events) = watcher();
        w.poll_with(&mut |path| Ok(if path == "/api/session" { json!({"data":[]}) } else { unreachable!() }));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { session(directory.clone()) } else { turn() }));
        let got = events.lock().unwrap().clone();
        got
    }

    #[test]
    fn every_event_of_a_session_carries_its_directory_as_the_project_the_turn_end_included() {
        let got = run(json!("C:/work/proj"));
        let kinds: Vec<Kind> = got.iter().map(|e| e.kind).collect();
        assert!(kinds.contains(&Kind::SessionStart) && kinds.contains(&Kind::Prompt) && kinds.contains(&Kind::TurnEnd), "{kinds:?}");
        assert!(got.iter().all(|e| e.project.as_deref() == Some("C:/work/proj")), "{:?}", got.iter().map(|e| (e.kind, e.project.clone())).collect::<Vec<_>>());
    }

    #[test]
    fn a_missing_or_unusable_directory_leaves_the_project_empty_instead_of_inventing_one() {
        for directory in [json!(null), json!(7), json!(""), json!("   "), json!("C:/a\nb"), json!("x".repeat(1025)), json!(["C:/x"])] {
            let got = run(directory.clone());
            assert!(!got.is_empty());
            assert!(got.iter().all(|e| e.project.is_none()), "{directory}: {:?}", got.iter().map(|e| e.project.clone()).collect::<Vec<_>>());
        }
        let longest = "x".repeat(1024);
        assert!(run(json!(longest.clone())).iter().all(|e| e.project.as_deref() == Some(longest.as_str())), "exactly the limit is fine");
    }

    #[test]
    fn a_session_that_moves_to_another_directory_is_followed() {
        let (w, events) = watcher();
        w.poll_with(&mut |path| Ok(if path == "/api/session" { json!({"data":[]}) } else { unreachable!() }));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { session(json!("C:/first")) } else { context(json!([{"id":"m1","type":"user","text":"a","time":{"created":1000}}])) }));
        w.poll_with(&mut |path| Ok(if path == "/api/session" { session(json!("C:/second")) } else { context(json!([{"id":"m1","type":"user","text":"a","time":{"created":1000}},{"id":"m2","type":"idle","time":{"created":2000}}])) }));
        let got = events.lock().unwrap();
        let end = got.iter().find(|e| e.kind == Kind::TurnEnd).expect("a turn end");
        assert_eq!(end.project.as_deref(), Some("C:/second"));
        assert!(!w.stop.load(Ordering::SeqCst));
    }

    #[test]
    fn own_engine_opencode_sessions_emit_nothing_including_no_ghost_session_start() {
        let (w, events) = watcher();
        w.poll_with(&mut |path| Ok(if path == "/api/session" { json!({"data":[]}) } else { unreachable!() }));

        let ws = crate::platform_paths::local_state_dir_or_temp().join("assistant-opencode").to_string_lossy().into_owned();
        let mark = crate::assistant::INFERENCE_MARKER;
        let mut fetched_contexts = Vec::new();
        w.poll_with(&mut |path| {
            if path == "/api/session" {
                Ok(json!({"data":[
                    {"id":"ses_ws","directory":ws,"time":{"created":u64::MAX}},
                    {"id":"ses_mark","directory":"C:/work/proj","time":{"created":u64::MAX}},
                    {"id":"ses_real","directory":"C:/work/proj","time":{"created":u64::MAX}},
                ]}))
            } else {
                fetched_contexts.push(path.to_owned());
                if path.contains("ses_mark") {
                    Ok(context(json!([{"id":"m1","type":"user","text":format!("{mark}\nsummarise"),"time":{"created":1000}}])))
                } else {
                    Ok(turn())
                }
            }
        });
        assert!(!fetched_contexts.iter().any(|p| p.contains("ses_ws")), "assistant-opencode session should be skipped before context fetch");
        let got = events.lock().unwrap();
        assert!(!got.iter().any(|e| e.session_id == "opencode:ses_ws" || e.session_id == "opencode:ses_mark"), "{got:?}");
        assert!(got.iter().any(|e| e.session_id == "opencode:ses_real" && e.kind == Kind::SessionStart));
        assert!(got.iter().any(|e| e.session_id == "opencode:ses_real" && e.kind == Kind::Prompt));
    }
}
