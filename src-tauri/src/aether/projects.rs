//! Explicit, bounded project queries. No periodic worker or persistent discovery index.
use super::{Aether, Call, ToolOutcome, project_card, workspace::Runner};
use crate::assistant::lookups::{self, LookupEnv};
use serde_json::{Value, json};
use std::{collections::{BTreeSet, VecDeque}, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}, time::{Duration, Instant, SystemTime}};
const LIMIT: Duration = Duration::from_secs(2);
const MAX_IN_FLIGHT: usize = 4;
const FILES: &[&str] = &["package.json", "Cargo.toml", "pyproject.toml", "go.mod", "README.md"];
#[derive(Default)]
pub(super) struct State { in_flight: AtomicUsize, cache: Mutex<VecDeque<Entry>> }
struct InFlightGuard(Arc<State>);
impl Drop for InFlightGuard {
    fn drop(&mut self) { self.0.in_flight.fetch_sub(1, Ordering::SeqCst); }
}
struct Entry { path: PathBuf, head: String, stamps: Vec<Option<(u64,SystemTime)>>, card: project_card::ProjectCard }

/// Folder names, titles and spoken clues use different separators (e.g. "same-call" vs "Same Call").
pub(super) fn clue(text: &str) -> String {
    super::investigation_intent::fold(text).split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

impl State {
    fn try_acquire(self: &Arc<Self>) -> Option<InFlightGuard> {
        let mut current = self.in_flight.load(Ordering::SeqCst);
        loop {
            if current >= MAX_IN_FLIGHT { return None; }
            match self.in_flight.compare_exchange(current, current + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(InFlightGuard(Arc::clone(self))),
                Err(actual) => current = actual,
            }
        }
    }

    pub(super) fn title_hints(&self, query: &str) -> BTreeSet<String> {
        let mut titles = BTreeSet::new();
        if query.is_empty() { return titles; }
        if let Ok(cache) = self.cache.lock() {
            for entry in cache.iter() {
                let Some(heading) = project_card::readme_title(&entry.card.readme) else { continue };
                if clue(heading).contains(query) {
                    titles.insert(crate::assistant::norm(&super::strip_verbatim(entry.path.clone()).to_string_lossy()));
                }
            }
        }
        titles
    }

    /// Filter the existing inventory *before* either output limit. A previously seen README heading is only
    /// a hint: it can neither add a path to the inventory nor authorize a read. Never open files to list projects.
    fn inventory(&self, known: &[String], args: &Value) -> Value {
        let query = match args {
            Value::Null => String::new(),
            Value::Object(fields) if fields.is_empty() => String::new(),
            Value::Object(fields) if fields.len() == 1 => {
                let Some(raw) = fields.get("query").and_then(Value::as_str) else {
                    return invalid_args("list_projects solo admite el parámetro opcional «query» como texto (o ningún argumento)");
                };
                if raw.chars().count() > 80 || raw.chars().any(char::is_control) {
                    return invalid_args("«query» en list_projects debe ser texto visible de 1 a 80 caracteres");
                }
                let query = clue(raw);
                if query.is_empty() {
                    return invalid_args("«query» en list_projects no puede estar vacío; omítelo para listar todos los proyectos");
                }
                query
            }
            _ => return invalid_args("list_projects solo admite el parámetro opcional «query» (o ningún argumento)"),
        };
        let titles = self.title_hints(&query);
        let mut matches = known.iter().filter(|path| query.is_empty()
            || clue(&crate::assistant::redact(crate::assistant::base_name(path))).contains(&query)
            || titles.contains(&crate::assistant::norm(path)));
        let projects = matches.by_ref().take(64).map(|p| crate::assistant::redact(p)).collect::<Vec<_>>();
        json!({"origin":"local:project","state":"available","projects":projects,"truncated":matches.next().is_some()})
    }
}

fn missing(state: &str) -> Value { json!({"origin":"local:project","state":state,"note":"sin datos: consulta incompleta o no disponible"}) }
fn invalid_args(note: &str) -> Value { json!({"origin":"local:project","state":"refused","note":note}) }
fn expired(deadline: Instant, stop: &AtomicBool) -> bool { Instant::now() >= deadline || stop.load(Ordering::SeqCst) }
struct DeadlineRunner { runner: Arc<dyn Runner>, deadline: Instant, stop: Arc<AtomicBool> }
impl Runner for DeadlineRunner {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32,String),String> {
        if expired(self.deadline,&self.stop) { return Err("project query stopped".into()); }
        self.runner.run(program,args,cwd)
    }
}
impl Aether {
    /// In-memory sources only; do not canonicalize, stat, or discover directories here.
    pub(super) fn known_projects(&self) -> Vec<String> {
        let mut paths: BTreeSet<String> = self.roots().into_iter().collect();
        paths.extend(self.assistant.events().into_iter().filter_map(|e|e.project));
        if let Some(memory)=self.assistant.memory() { paths.extend(memory.top_projects(64).into_iter().map(|p|p.project_key)); }
        paths.into_iter().filter(|p|!p.trim().is_empty()).collect()
    }
    pub(super) fn project_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        let known=self.known_projects();
        let roots=self.roots();
        let value=if call.tool=="list_projects" {
            self.projects.inventory(&known, &call.args)
        } else {
            let is_card = call.tool == "project_card";
            let key = if is_card { "path" } else { "base" };
            let parsed = match call.args.as_object() {
                Some(args) if args.len() == 1 => {
                    // Accept unambiguous `folder` alias on `project_card` so models using the repo-wide
                    // `folder` convention succeed instead of hitting an opaque refusal.
                    let val = args.get(key)
                        .or_else(|| is_card.then(|| args.get("folder")).flatten())
                        .and_then(Value::as_str);
                    match val {
                        Some(path) if !path.trim().is_empty() => Ok(path),
                        Some(_) => Err(format!("«{key}» no puede estar vacío; usa list_projects para ver las rutas conocidas")),
                        None => {
                            let bad = args.keys().next().map(|k| crate::assistant::clean(k, 32)).unwrap_or_default();
                            Err(format!("parámetro no admitido «{bad}» en {}; usa {{\"{key}\": \"<ruta absoluta>\"}} (o list_projects para ver rutas conocidas)", call.tool))
                        }
                    }
                }
                _ => Err(format!("{} requiere exactamente el parámetro «{key}» con una ruta absoluta (usa list_projects para ver rutas conocidas)", call.tool)),
            };
            match parsed {
                Ok(path) => {
                    let result = self.project_job(path.to_owned(), !is_card, Access{roots,seen:known});
                    if is_card && result["state"] == "available" {
                        self.queue_profile_offer(path, false);
                    }
                    result
                }
                Err(note) => invalid_args(&note),
            }
        };
        let mut value=value;
        loop {
            let text=value.to_string();
            if super::block(&text,"tool_results").len()<=budget { return ToolOutcome::Result(text); }
            if let Some(rows)=value.get_mut("projects").and_then(Value::as_array_mut).filter(|rows|!rows.is_empty()) {
                rows.pop();value["truncated"]=json!(true);continue;
            }
            if let Some(card)=value.get_mut("card").filter(|v|v.as_str().is_some_and(|s|!s.is_empty())) {
                let text=card.as_str().unwrap();*card=json!(text.chars().take(text.chars().count()/2).collect::<String>());
                value["truncated"]=json!(true);continue;
            }
            return ToolOutcome::Result(missing("partial").to_string());
        }
    }
    fn project_job(&self, requested: String, scan: bool, access: Access) -> Value {
        if self.stop.load(Ordering::SeqCst) { return missing("partial"); }
        let Some(guard) = self.projects.try_acquire() else { return missing("partial"); };
        let state = self.projects.clone();
        let runner = self.runner.clone();
        let stop = self.stop.clone();
        let deadline = Instant::now() + LIMIT;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let started = std::thread::Builder::new().name("aether-project-query".into()).spawn(move || {
            let guard = guard;
            let value = match guarded(&requested, &access, scan) {
                Ok(path) if !expired(deadline, &stop) => {
                    if scan { scan_once(&path, deadline, &stop) }
                    else { card(&state, &path, DeadlineRunner { runner, deadline, stop: stop.clone() }) }
                },
                Ok(_) => missing("partial"),
                Err(Refusal::SeenOnly) => json!({"origin":"local:project","state":"refused","note":SEEN_ONLY_NOTE}),
                Err(Refusal::Denied) => missing("refused"),
            };
            drop(guard);
            let _ = sender.send(value);
        });
        if started.is_err() { return missing("partial"); }
        receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap_or_else(|_| missing("partial"))
    }
}
fn plain(path: &Path) -> bool {
    let Ok(metadata)=std::fs::symlink_metadata(path) else {return false;};
    if metadata.file_type().is_symlink() {return false;}
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {return false;}
    }
    true
}
/// What a project path may be checked against: saved working roots (scan and card) and every project already seen (card only).
pub(super) struct Access { pub roots: Vec<String>, pub seen: Vec<String> }
pub(super) enum Refusal { Denied, SeenOnly }
const SEEN_ONLY_NOTE: &str = "scan_projects solo recorre dentro de las raíces de trabajo guardadas";
/// The canonical form of `entry` when it is a real folder that passes the strict deny-list (root or seen project alike).
fn usable(entry: &str) -> Option<PathBuf> {
    let real=Path::new(entry).canonicalize().ok().filter(|p|p.is_dir())?;
    (!lookups::denied_anywhere(&real)).then_some(real)
}
pub(super) fn guarded(requested: &str, access: &Access, scan: bool) -> Result<PathBuf,Refusal> {
    let path=Path::new(requested);
    if !path.is_absolute() || requested.replace('\\',"/").starts_with("//") || requested.chars().any(char::is_control) {return Err(Refusal::Denied);}
    // A denied path is refused before any disk access.
    if lookups::denied_anywhere(path) {return Err(Refusal::Denied);}
    #[cfg(windows)] {
        let bytes=requested.as_bytes();
        if bytes.get(1)==Some(&b':') && crate::terminal::sys::is_remote_drive(bytes[0] as char) {return Err(Refusal::Denied);}
    }
    #[cfg(unix)]
    if crate::terminal::sys::is_remote_path(path) {return Err(Refusal::Denied);}
    let mut prefix=PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        match component {
            std::path::Component::ParentDir => return Err(Refusal::Denied),
            std::path::Component::Normal(_) if !plain(&prefix) => return Err(Refusal::Denied),
            _=>(),
        }
    }
    // The resolved path (every component of the project and of its root) must pass the deny-list too.
    let real=path.canonicalize().ok().filter(|p|p.is_dir()).ok_or(Refusal::Denied)?;
    if lookups::denied_anywhere(&real) {return Err(Refusal::Denied);}
    // A seen project that is itself too broad (home, a drive) only vouches for itself, never for what lies below it.
    let under=|entries:&[String],strict:bool|entries.iter().filter_map(|e|usable(e)).find(|entry|
        real.starts_with(entry) && (!strict || *entry==real || !lookups::too_broad(entry)));
    let _anchor=match under(&access.roots,false) {
        Some(root)=>root,
        None if scan => return Err(if under(&access.seen,true).is_some() {Refusal::SeenOnly} else {Refusal::Denied}),
        None => under(&access.seen,true).ok_or(Refusal::Denied)?,
    };
    // The anchor is already authorized and checked; `resolve` adds the network and too-broad guards without a substring check of folder names below it.
    let env=LookupEnv{folders:vec![requested.to_owned()],roots:vec![],terminals:None,memory:None};
    lookups::resolve(&env,requested,"").map(|(_,path)|path).map_err(|_|Refusal::Denied)
}
pub(super) fn display_path(path: &Path) -> String {
    let raw=path.to_string_lossy();
    let text=raw.strip_prefix("\\\\?\\").filter(|rest|rest.as_bytes().get(1)==Some(&b':')).unwrap_or(&raw);
    crate::assistant::redact(text)
}
fn card(state: &State, path: &Path, runner: DeadlineRunner) -> Value {
    let head=runner.run("git",&["rev-parse".into(),"--verify".into(),"HEAD".into()],path)
        .ok().filter(|(code,_)|*code==0).map(|(_,text)|text).unwrap_or_default();
    if expired(runner.deadline,&runner.stop) {return missing("partial");}
    // Manifests, the folder itself (top-level entries) and the git files that move with staging and branches.
    let stamps:Vec<_>=FILES.iter().copied().chain([".",".git/index",".git/packed-refs",".git/refs/heads",".git/HEAD"]).map(|name|std::fs::symlink_metadata(path.join(name)).ok()
        .and_then(|m|Some((m.len(),m.modified().ok()?)))).collect();
    if expired(runner.deadline,&runner.stop) {return missing("partial");}
    if let Ok(cache)=state.cache.lock() {
        if let Some(entry)=cache.iter().find(|e|e.path==path && e.head==head && e.stamps==stamps) {
            return json!({"origin":"local:project","state":"available","cached":true,"card":project_card::card_text(&entry.card,6000)});
        }
    }
    let Ok(mut card)=project_card::build_card(&runner,path) else {return missing("partial");};
    card.path=display_path(path);
    if expired(runner.deadline,&runner.stop) {return missing("partial");}
    let value=json!({"origin":"local:project","state":"available","cached":false,"card":project_card::card_text(&card,6000)});
    if let Ok(mut cache)=state.cache.lock() {
        cache.retain(|e|e.path!=path);cache.push_back(Entry{path:path.into(),head,stamps,card});
        while cache.len()>16 {cache.pop_front();}
    }
    value
}
fn scan_once(base: &Path, deadline: Instant, stop: &AtomicBool) -> Value {
    let mut pending=vec![(base.to_path_buf(),0)];let mut projects=Vec::new();let mut entries=0;let mut partial=false;
    'scan: while let Some((dir,depth))=pending.pop() {
        if expired(deadline,stop) {partial=true;break;}
        if ["package.json","Cargo.toml","pyproject.toml","go.mod",".git"].iter().any(|name|plain(&dir.join(name))) {
            projects.push(display_path(&dir));
            if projects.len()>=64 {partial=true;break;}
        }
        let Ok(children)=std::fs::read_dir(&dir) else {partial=true;continue;};
        for child in children {
            entries+=1;if entries>2000 || expired(deadline,stop) {partial=true;break 'scan;}
            let Ok(child)=child else {partial=true;continue;};
            let path=child.path();let name=child.file_name().to_string_lossy().into_owned();
            if lookups::secretish(&name) || lookups::secret_dir(&name) || lookups::agent_data_path(&path)
                || lookups::skip_dir(&name) || !plain(&path) {continue;}
            if child.file_type().is_ok_and(|kind|kind.is_dir()) {
                if depth<4 {pending.push((path,depth+1));} else {partial=true;}
            }
        }
    }
    projects.sort();json!({"origin":"local:project","state":if partial {"partial"} else {"available"},"projects":projects,
        "truncated":partial,"note":if partial {"sin datos: recorrido limitado o cancelado"} else {"una pasada explícita; no es un inventario completo"}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
    use crate::monitor::Monitor;
    use crate::store::EventStore;
    use std::sync::Barrier;

    struct DummyProvider;
    impl Provider for DummyProvider {
        fn name(&self) -> &'static str { "test" }
        fn model(&self) -> String { "test".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            Ok(ProviderReply { response: r#"{"say":"ok"}"#.into(), model: "test".into(), usage: None })
        }
    }

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new() -> Self {
            let root = std::env::current_dir().unwrap().join(".tmp").join(format!("aether-projects-conc-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn test_aether(runner: Arc<dyn Runner>) -> Arc<Aether> {
        let store = Arc::new(EventStore::new(10));
        let assistant = Arc::new(Assistant::new(store, Arc::new(DummyProvider), None, Limits::default()));
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        Aether::with(assistant, monitor, Arc::new(|_| {}), runner, Duration::from_secs(5))
    }

    #[test]
    fn state_allows_up_to_max_in_flight_acquisitions_and_releases_on_drop() {
        let state = Arc::new(State::default());
        let mut guards = Vec::new();
        for expected in 1..=MAX_IN_FLIGHT {
            guards.push(state.try_acquire().expect("slot below MAX_IN_FLIGHT must be acquired"));
            assert_eq!(state.in_flight.load(Ordering::SeqCst), expected);
        }
        assert!(state.try_acquire().is_none(), "exceeding MAX_IN_FLIGHT must be rejected");
        assert_eq!(state.in_flight.load(Ordering::SeqCst), MAX_IN_FLIGHT);

        drop(guards.pop());
        assert_eq!(state.in_flight.load(Ordering::SeqCst), MAX_IN_FLIGHT - 1);
        let replacement = state.try_acquire().expect("slot freed on drop must be reusable");
        assert_eq!(state.in_flight.load(Ordering::SeqCst), MAX_IN_FLIGHT);

        drop(replacement);
        drop(guards);
        assert_eq!(state.in_flight.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn project_job_runs_up_to_max_in_flight_cards_concurrently_and_bounds_excess() {
        struct BarrierRunner(Arc<Barrier>);
        impl Runner for BarrierRunner {
            fn run(&self, _: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
                if args.first().map(String::as_str) == Some("rev-parse") {
                    self.0.wait();
                }
                Ok((128, "fatal: not a git repository".into()))
            }
        }

        let root = TempRoot::new();
        let root_str = root.0.to_string_lossy().into_owned();
        let mut dirs = Vec::new();
        for i in 0..MAX_IN_FLIGHT {
            let dir = root.0.join(format!("proj-{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Cargo.toml"), format!("[package]\nname = \"proj-{i}\"\n")).unwrap();
            dirs.push(dir.to_string_lossy().into_owned());
        }

        let aether = test_aether(Arc::new(BarrierRunner(Arc::new(Barrier::new(MAX_IN_FLIGHT)))));
        // All MAX_IN_FLIGHT calls must enter the barrier simultaneously and complete as available.
        let results: Vec<Value> = std::thread::scope(|scope| {
            let handles: Vec<_> = dirs.iter().map(|dir| {
                let aether = &aether;
                let root_str = &root_str;
                scope.spawn(move || {
                    aether.project_job(dir.clone(), false, Access { roots: vec![root_str.clone()], seen: vec![] })
                })
            }).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (i, value) in results.iter().enumerate() {
            assert_eq!(value["state"], "available", "slot {i} returned unexpected result: {value}");
        }
        assert_eq!(aether.projects.in_flight.load(Ordering::SeqCst), 0);

        // Saturating all MAX_IN_FLIGHT slots bounds any additional call cleanly with partial.
        let held: Vec<_> = (0..MAX_IN_FLIGHT).map(|_| aether.projects.try_acquire().unwrap()).collect();
        let bounded = aether.project_job(dirs[0].clone(), false, Access { roots: vec![root_str.clone()], seen: vec![] });
        assert_eq!(bounded["state"], "partial");
        assert_eq!(aether.projects.in_flight.load(Ordering::SeqCst), MAX_IN_FLIGHT);
        drop(held);
        assert_eq!(aether.projects.in_flight.load(Ordering::SeqCst), 0);

        // Cancellation flag still short-circuits without consuming a slot.
        aether.stop.store(true, Ordering::SeqCst);
        let stopped = aether.project_job(dirs[0].clone(), false, Access { roots: vec![root_str], seen: vec![] });
        assert_eq!(stopped["state"], "partial");
        assert_eq!(aether.projects.in_flight.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn project_card_accepts_folder_alias_and_gives_actionable_arg_refusals() {
        struct NoGitRunner;
        impl Runner for NoGitRunner {
            fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
                Ok((128, "fatal: not a git repository".into()))
            }
        }
        let root = TempRoot::new();
        let proj = root.0.join("demo");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        let memory = crate::persistence::Memory::open_in_memory().unwrap();
        memory.aether_add_root(&root.0.to_string_lossy(), 1).unwrap();
        let store = Arc::new(EventStore::new(10));
        let assistant = Arc::new(Assistant::new(store, Arc::new(DummyProvider), None, Limits::default()));
        assistant.set_memory(Arc::new(memory));
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let aether_with_root = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(NoGitRunner), Duration::from_secs(5));

        let via_folder = aether_with_root.project_tool(
            &Call { tool: "project_card".into(), args: json!({"folder": proj.to_string_lossy()}) },
            8_000,
        );
        let ToolOutcome::Result(text) = via_folder else { panic!("expected Result") };
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["state"], "available", "{text}");

        let bad_key = aether_with_root.project_tool(
            &Call { tool: "scan_projects".into(), args: json!({"folder": root.0.to_string_lossy()}) },
            8_000,
        );
        let ToolOutcome::Result(bad_text) = bad_key else { panic!("expected Result") };
        let bad_val: Value = serde_json::from_str(&bad_text).unwrap();
        assert_eq!(bad_val["state"], "refused");
        assert!(bad_val["note"].as_str().unwrap().contains("base") && bad_val["note"].as_str().unwrap().contains("folder"), "{bad_text}");

        let extra = aether_with_root.project_tool(
            &Call { tool: "project_card".into(), args: json!({"path": proj.to_string_lossy(), "extra": true}) },
            8_000,
        );
        let ToolOutcome::Result(extra_text) = extra else { panic!("expected Result") };
        let extra_val: Value = serde_json::from_str(&extra_text).unwrap();
        assert_eq!(extra_val["state"], "refused");
    }
}
