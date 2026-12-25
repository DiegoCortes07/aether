//! odd/tasks/aether-mcp-native.md T20 (S11): a question that names a worktree or a project is never answered from another
//! project's session. The battery's s4 asked for the newest session of a worktree no live session is in, and every engine
//! answered from the newest sessions of ANY project (the prefetch seeded them and the turn kept no tools).
use super::*;
use super::native_turn::{NativeAnswer, NativeRequest, NativeRunner};
use serde_json::json;
use std::path::{Path, PathBuf};

const S4: &str = "¿Qué hizo la sesión más reciente del worktree arreglar-la-cadena-de-proveedores-y-el? Resúmelo en tres puntos.";
const WORKTREE: &str = "arreglar-la-cadena-de-proveedores-y-el";

/// `<base>/Aether-worktrees/{aether-mcp-native, arreglar-la-cadena-de-proveedores-y-el, docs}`: what the machine has, with
/// the first as the only folder the engine recognizes (it has a live session).
struct Tree { base: PathBuf }
impl Tree {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("aether-t20-{}", uuid::Uuid::new_v4()));
        for name in ["aether-mcp-native", WORKTREE, "docs"] { std::fs::create_dir_all(base.join("Aether-worktrees").join(name)).unwrap(); }
        Tree { base }
    }
    fn dir(&self, name: &str) -> PathBuf { self.base.join("Aether-worktrees").join(name) }
    fn target(&self) -> TurnTarget { TurnTarget { target: CodeTarget::Unresolved, recognized: vec![self.dir("aether-mcp-native")], roots: vec![], pointed: Default::default(), said: String::new() } }
}
impl Drop for Tree { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.base); } }

fn event(source: Option<&str>, session: &str, project: &Path, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, Kind::Prompt);
    e.project = Some(project.to_string_lossy().into_owned());
    e.source = source.map(str::to_owned);
    e
}

fn fwd(path: &Path) -> String { path.to_string_lossy().replace('\\', "/") }
fn shape(calls: &[Call]) -> Vec<String> { calls.iter().map(|c| format!("{} {}", c.tool, c.args)).collect() }
fn session_ids(calls: &[Call]) -> Vec<String> {
    let mut ids: Vec<String> = calls.iter().filter(|c| c.tool == "session_read").filter_map(|c| c.args["sessionId"].as_str().map(str::to_owned)).collect();
    ids.dedup();
    ids
}

fn foreign_events(tree: &Tree) -> Vec<AgentEvent> {
    vec![event(Some("claude"), "foreign-1", &tree.dir("aether-mcp-native"), 2_000), event(Some("pi"), "foreign-2", &tree.dir("aether-mcp-native"), 1_000)]
}

#[test]
fn a_worktree_no_live_session_is_in_seeds_its_session_list_and_no_other_project_s_session() {
    let tree = Tree::new();
    let seeds = prefetch::seeds(S4, &tree.target(), &foreign_events(&tree));
    assert!(seeds.iter().all(|c| c.tool == "session_list"), "no session_read or agent_tree of another project: {:?}", shape(&seeds));
    let mut sources: Vec<(Option<String>, String, u64)> = seeds.iter().map(|c| (c.args["source"].as_str().map(str::to_owned), c.args["folder"].as_str().unwrap_or_default().to_owned(), c.args["limit"].as_u64().unwrap_or(0))).collect();
    sources.sort();
    let dir = fwd(&tree.dir(WORKTREE));
    assert_eq!(sources, [(None, dir.clone(), 5), (Some("claude".to_owned()), dir, 5)], "Gentle Shell (no source) and Claude, bounded, by the folder the name resolves to (F3)");
    assert!(!prefetch::answers_from_seeds(S4, &seeds), "the turn keeps its tools");
}

#[test]
fn a_worktree_named_by_its_path_is_found_by_the_path() {
    let tree = Tree::new();
    std::fs::create_dir_all(tree.dir(WORKTREE).join(".git")).unwrap();
    let path = tree.dir(WORKTREE).to_string_lossy().replace('\\', "/");
    let question = format!("¿Qué hizo la sesión más reciente de {path}? Resúmelo en tres puntos.");
    let seeds = prefetch::seeds(&question, &tree.target(), &foreign_events(&tree));
    assert!(!seeds.is_empty() && seeds.iter().all(|c| c.tool == "session_list" && c.args["folder"] == path.as_str()), "{:?}", shape(&seeds));
    assert!(!prefetch::answers_from_seeds(&question, &seeds));
}

#[test]
fn a_live_session_in_the_named_worktree_is_the_one_seeded_and_never_the_newest_of_another_project() {
    let tree = Tree::new();
    let mut events = foreign_events(&tree);
    events.push(event(Some("pi"), "wt-old", &tree.dir(WORKTREE), 100));
    events.push(event(Some("claude"), "wt-new", &tree.dir(WORKTREE).join("src"), 500));
    let seeds = prefetch::seeds(S4, &tree.target(), &events);
    assert_eq!(session_ids(&seeds), ["wt-new"], "{:?}", shape(&seeds));
    let reads: Vec<&Call> = seeds.iter().filter(|c| c.tool == "session_read").collect();
    assert_eq!((reads[0].args["view"].as_str(), reads[1].args["tail"].as_bool()), (Some("index"), Some(true)), "its index and its tail, as today");
    assert!(seeds.iter().all(|c| c.tool != "session_list"));
    assert!(prefetch::answers_from_seeds(S4, &seeds), "a live session read with its tree answers a question about its state, as it does for a resolved folder");
}

#[test]
fn a_named_harness_looks_only_at_that_harness_in_the_worktree() {
    let tree = Tree::new();
    let mut events = foreign_events(&tree);
    events.push(event(Some("claude"), "wt-claude", &tree.dir(WORKTREE), 500));
    let question = format!("¿Qué hizo la sesión de Gentle Shell del worktree {WORKTREE}?");
    let seeds = prefetch::seeds(&question, &tree.target(), &events);
    assert!(seeds.iter().all(|c| c.tool == "session_list" && c.args["source"].is_null() && c.args["folder"] == fwd(&tree.dir(WORKTREE)).as_str()), "{:?}", shape(&seeds));
    assert_eq!(seeds.len(), 1, "only Gentle Shell's list");
}

#[test]
fn a_hyphenated_word_that_is_no_worktree_or_project_keeps_today_s_seeds() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    let today = shape(&prefetch::harness_seeds(&events, None));
    assert_eq!(session_ids(&prefetch::harness_seeds(&events, None)), ["foreign-1", "foreign-2"], "the fixture's newest two sessions");
    for q in [
        "¿Qué hizo el agente en la fase pre-merge? Resúmelo en tres-puntos.",
        "¿Qué está haciendo el agente con el archivo mal-escrito?",
        // A plain word that is the name of a folder is no name: only a hyphenated one, or one after «worktree»/«proyecto».
        "¿Qué está haciendo el agente en docs?",
    ] {
        let seeds = prefetch::seeds(q, &tree.target(), &events);
        assert_eq!(shape(&seeds), today, "{q}");
    }
    let seeds = prefetch::seeds("¿Qué está haciendo el agente del proyecto docs?", &tree.target(), &events);
    assert!(seeds.iter().all(|c| c.tool == "session_list" && c.args["folder"] == fwd(&tree.dir("docs")).as_str()), "after «proyecto» a plain word names it: {:?}", shape(&seeds));
}

/// The battery questions that are not s4, seeded as they were before T20: with a live session of another project in the
/// events and nothing recognized by name. What each seeds, and whether it answers from its seeds.
fn battery() -> Vec<(String, String)> {
    let all: serde_json::Value = serde_json::from_str(include_str!("../../../../docs/perf/aether-native-battery.json")).unwrap();
    all.as_array().unwrap().iter().map(|q| (q["id"].as_str().unwrap().to_owned(), q["question"].as_str().unwrap().to_owned())).collect()
}

fn seeded_table(tree: &Tree) -> Vec<String> {
    let events = foreign_events(tree);
    battery().into_iter().filter(|(id, _)| id != "s4").map(|(id, q)| {
        let seeds = prefetch::seeds(&q, &tree.target(), &events);
        let tools: Vec<String> = seeds.iter().map(|c| format!("{}:{}", c.tool, c.args["sessionId"].as_str().unwrap_or(""))).collect();
        format!("{id} [{}] {}", tools.join(","), prefetch::answers_from_seeds(&q, &seeds))
    }).collect()
}

/// What the battery's other 14 questions seed and answer from their seeds, computed against the code before T20.
const BATTERY_BEFORE: &[&str] = &[
    "s1 [] false",
    "s2 [agent_tree:,session_read:foreign-1,session_read:foreign-1,session_read:foreign-2,session_read:foreign-2] false",
    "s3 [] false",
    "s5 [] false",
    "s6 [] false",
    "s7 [] false",
    "s8 [agent_tree:,session_read:foreign-1,session_read:foreign-1,session_read:foreign-2,session_read:foreign-2] true",
    "h1 [agent_tree:,session_read:foreign-2,session_read:foreign-2] false",
    "h2 [] false",
    "h3 [] false",
    "h4 [agent_tree:,session_read:foreign-2,session_read:foreign-2] false",
    "g1 [] false",
    "g2 [] false",
    "g3 [] false",
];

#[test]
fn the_other_battery_questions_keep_their_seeds_and_whether_they_answer_from_them() {
    let table = seeded_table(&Tree::new());
    assert_eq!(table, BATTERY_BEFORE);
}

/// Answers every native turn with a fixed text and keeps the prompt it was given.
struct Counting { runs: std::sync::atomic::AtomicUsize, prompt: Mutex<String> }
impl NativeRunner for Counting {
    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        *self.prompt.lock().unwrap() = req.prompt.to_owned();
        Ok(NativeAnswer { text: "La sesión del worktree no estaba viva.".into(), ..Default::default() })
    }
}

#[test]
fn the_s4_turn_keeps_its_tools_so_the_native_branch_runs_instead_of_answering_from_another_project() {
    let envelope = Arc::new(Seq { replies: Mutex::new(vec![r#"{"say":"respuesta del sobre"}"#.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let base = std::env::current_dir().unwrap().join(".tmp").join(format!("aether-t20-turn-{}", uuid::Uuid::new_v4()));
    let project = base.join("proyecto-vivo");
    std::fs::create_dir_all(base.join(WORKTREE)).unwrap();
    let r = rig_events_runner_in(envelope.clone() as Arc<dyn Provider>, envelope.clone(), none(), Arc::new(workspace::SystemRunner), project, |_, _| {});
    r.aether.assistant.set_claude(envelope.clone() as Arc<dyn Provider>);
    r.aether.assistant.set_engine("claude", false, 1).unwrap();
    r.aether.attach();
    r.aether.set_prefetch(true);
    let runner = Arc::new(Counting { runs: Default::default(), prompt: Mutex::new(String::new()) });
    let hook = runner.clone();
    r.aether.set_native_runner_for(Arc::new(move |engine: &str| (engine == "claude").then(|| hook.clone() as Arc<dyn NativeRunner>)));
    let outcome = r.aether.say(S4);
    let _ = std::fs::remove_dir_all(&base);
    // This fake never lists the tools: the turn fails clearly instead of falling back to the envelope.
    let err = outcome.expect_err("a host that never listed the tools is an error, not an envelope answer");
    assert_eq!(err.code, crate::aether::native_turn::NATIVE_UNAVAILABLE);
    assert!(envelope.prompts.lock().unwrap().is_empty(), "the envelope is never asked");
    assert_eq!(runner.runs.load(Ordering::SeqCst), 1, "the native branch runs");
    let prompt = runner.prompt.lock().unwrap().clone();
    assert!(prompt.contains(&format!("already read (the Gentle Shell sessions of {WORKTREE})")), "its own sessions were listed: {prompt}");
    assert!(!prompt.contains("the agent tree") && !prompt.contains("of the agent's session"), "nothing of the other project's session was read: {prompt}");
}

#[test]
fn the_list_of_a_named_folder_reads_only_its_newest_session_and_a_plain_list_still_reads_two() {
    let rows = r#"{"sessions":[{"id":"newest","parentSessionId":null},{"id":"older","parentSessionId":null}]}"#;
    let named = Call { tool: "session_list".into(), args: json!({"folder": WORKTREE, "limit": 5}) };
    assert_eq!(session_ids(&prefetch::session_list_followups(&named, rows)), ["newest"]);
    let plain = Call { tool: "session_list".into(), args: json!({"limit": 10}) };
    assert_eq!(session_ids(&prefetch::session_list_followups(&plain, rows)), ["newest", "older"]);
}

fn resolved(dir: PathBuf, via: Via, recognized: Vec<PathBuf>) -> TurnTarget {
    TurnTarget { target: CodeTarget::Resolved { target: dir, via, actor: None }, recognized, roots: vec![], pointed: Default::default(), said: String::new() }
}

// L49 F1: the thread's kept focus is another folder; a worktree the question names is still the question's subject.
#[test]
fn a_thread_focus_on_another_folder_does_not_override_a_named_worktree() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    let kept = resolved(tree.dir("docs"), Via::Thread, vec![tree.dir("docs"), tree.dir("aether-mcp-native")]);
    let seeds = prefetch::seeds(S4, &kept, &events);
    let dir = fwd(&tree.dir(WORKTREE));
    assert!(!seeds.is_empty() && seeds.iter().all(|c| c.tool == "session_list" && c.args["folder"] == dir.as_str()), "{:?}", shape(&seeds));
    assert!(!prefetch::answers_from_seeds(S4, &seeds));
}

#[test]
fn a_question_the_user_or_an_actor_resolved_keeps_the_seeds_of_its_folder() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    for via in [Via::User, Via::Actor] {
        let turn = resolved(tree.dir("docs"), via, vec![tree.dir("docs"), tree.dir("aether-mcp-native")]);
        let seeds = prefetch::seeds(S4, &turn, &events);
        assert!(seeds.iter().all(|c| c.tool != "session_list"), "{via:?}: the named-folder path does not run: {:?}", shape(&seeds));
    }
}

// L49 F2, decision: one entry per named folder (at most 2). Skipping would hand the turn the foreign seeds this task removes.
#[test]
fn two_named_recognized_worktrees_are_each_seeded_not_reduced_to_the_first() {
    let tree = Tree::new();
    let other = "otra-rama-de-trabajo";
    std::fs::create_dir_all(tree.dir(other)).unwrap();
    let ambiguous = TurnTarget {
        target: CodeTarget::Ambiguous { candidates: vec![tree.dir(WORKTREE), tree.dir(other)], reason: "multiple_matches" },
        recognized: vec![tree.dir(WORKTREE), tree.dir(other)], roots: vec![], pointed: Default::default(), said: String::new(),
    };
    let question = format!("¿Qué hizo la sesión más reciente del worktree {WORKTREE} y la de {other}? Compáralas.");
    let seeds = prefetch::seeds(&question, &ambiguous, &foreign_events(&tree));
    assert!(seeds.iter().all(|c| c.tool == "session_list"), "{:?}", shape(&seeds));
    let mut folders: Vec<String> = seeds.iter().map(|c| c.args["folder"].as_str().unwrap().to_owned()).collect();
    folders.sort();
    folders.dedup();
    let mut want = vec![fwd(&tree.dir(WORKTREE)), fwd(&tree.dir(other))];
    want.sort();
    assert_eq!(folders, want);
    assert_eq!(seeds.len(), 4, "Gentle Shell and Claude for each of the two folders");
}

#[test]
fn urls_flags_branches_and_non_git_paths_keep_today_s_seeds() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    let today = shape(&prefetch::harness_seeds(&events, None));
    let plain_path = fwd(&tree.dir("docs"));
    for q in [
        format!("¿Qué hizo el agente con https://example.com/{WORKTREE}?"),
        format!("¿Qué está haciendo el agente con --{WORKTREE}?"),
        format!("¿Qué hizo el agente en la rama aether/{WORKTREE}?"),
        format!("¿Qué hizo el agente en {plain_path}?"),
    ] {
        assert_eq!(shape(&prefetch::seeds(&q, &tree.target(), &events)), today, "{q}");
    }
}

#[test]
fn a_codex_question_about_a_named_worktree_seeds_no_foreign_read() {
    let tree = Tree::new();
    let mut events = foreign_events(&tree);
    events.push(event(Some("codex"), "foreign-codex", &tree.dir("aether-mcp-native"), 3_000));
    let question = format!("¿Qué hizo la sesión de Codex del worktree {WORKTREE}?");
    let seeds = prefetch::seeds(&question, &tree.target(), &events);
    assert!(seeds.iter().all(|c| c.tool != "session_read" && c.tool != "agent_tree"), "{:?}", shape(&seeds));
}

// L50 F5: the first question of a run has no recognized project yet (they come from the observed events), so the worktree
// is looked for under the configured roots.
fn cold(tree: &Tree, roots: Vec<PathBuf>) -> TurnTarget {
    TurnTarget { target: CodeTarget::Unresolved, recognized: vec![], roots, pointed: Default::default(), said: String::new() }
}

#[test]
fn the_first_question_finds_a_worktree_under_a_configured_root_before_any_project_is_recognized() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    let seeds = prefetch::seeds(S4, &cold(&tree, vec![tree.base.join("Aether-worktrees")]), &events);
    let dir = fwd(&tree.dir(WORKTREE));
    assert!(!seeds.is_empty() && seeds.iter().all(|c| c.tool == "session_list" && c.args["folder"] == dir.as_str()), "{:?}", shape(&seeds));
    assert!(!prefetch::answers_from_seeds(S4, &seeds));
}

#[test]
fn the_first_question_finds_a_linked_worktree_of_a_repository_under_a_root() {
    let tree = Tree::new();
    let repo = tree.base.join("GitHub").join("Aether");
    let link = repo.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&link).unwrap();
    std::fs::write(link.join("gitdir"), format!("{}\n", tree.dir(WORKTREE).join(".git").to_string_lossy())).unwrap();
    let seeds = prefetch::seeds(S4, &cold(&tree, vec![tree.base.join("GitHub")]), &foreign_events(&tree));
    let dir = fwd(&tree.dir(WORKTREE));
    assert!(!seeds.is_empty() && seeds.iter().all(|c| c.tool == "session_list" && c.args["folder"] == dir.as_str()), "{:?}", shape(&seeds));
}

#[test]
fn the_first_question_about_a_plain_hyphenated_word_keeps_today_s_seeds_with_roots_configured() {
    let tree = Tree::new();
    let events = foreign_events(&tree);
    let today = shape(&prefetch::harness_seeds(&events, None));
    let seeds = prefetch::seeds("¿Qué hizo el agente en la fase pre-merge?", &cold(&tree, vec![tree.base.join("Aether-worktrees")]), &events);
    assert_eq!(shape(&seeds), today);
}
