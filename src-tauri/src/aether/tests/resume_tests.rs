//! `resume_agent` through the engine: continuing a saved session asks with what AETHER read of it, opens that session and
//! no other, and refuses one that is still open.
use super::*;
use crate::terminal::{console::AgentRun, protocol::LaunchOptions};
use serde_json::json;

const CLAUDE: &str = "50a58829-dd6d-4452-a2bd-000000000001";
const CODEX: &str = "01a2908b-bffd-75c1-9b5b-000000000002";
const PI: &str = "01a2908b-aaaa-75c1-9b5b-000000000003";

/// A host that can continue sessions and records with what it was asked to.
#[derive(Default)]
struct Saver { log: Mutex<Vec<String>>, sessions: Mutex<Vec<SessionInfo>>, refuse: Mutex<Option<TermError>> }
impl Terminals for Saver {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.sessions.lock().unwrap().clone()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(["claude", "codex", "gentle-shell", "agy", "opencode"].map(|id| ProgramInfo { id: id.into(), label: launch::label(id).into(), available: true, can_resume: true }).into())
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes))); Ok(()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { panic!("nothing is stopped") }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
    fn spawn(&self, program: &str, _: &str, _: &str) -> Result<String, TermError> { panic!("a resume never starts a new {program}") }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, resume: &str, options: &LaunchOptions) -> Result<String, TermError> {
        if let Some(e) = self.refuse.lock().unwrap().clone() { return Err(e); }
        let mut sessions = self.sessions.lock().unwrap();
        let id = format!("r{}", sessions.len() + 1);
        self.log.lock().unwrap().push(format!("resume {program} {resume} {} @ {cwd} «{title}»", options.permissions.as_deref().unwrap_or("-")));
        sessions.push(terminal(&id, program, cwd, Some(resume), true));
        Ok(id)
    }
    fn resumes(&self) -> bool { true }
}

fn terminal(id: &str, program: &str, cwd: &str, linked: Option<&str>, alive: bool) -> SessionInfo {
    SessionInfo { id: id.into(), program: program.into(), title: "t".into(), cwd: cwd.into(), linked_session_id: linked.map(str::to_owned), started_ms: 1, alive, exit_code: None, idle_ms: None, agents: vec![] }
}

struct World { r: Rig, host: Arc<Saver> }

fn world() -> World { world_with(&[]) }
fn world_with(replies: &[&str]) -> World {
    let r = rig(replies, none());
    let host = Arc::new(Saver::default());
    r.aether.assistant.set_terminals(host.clone());
    World { r, host }
}

impl World {
    fn dir(&self, path: &str) -> String {
        let dir = path.split('/').fold(self.r.folder.clone(), |p, part| p.join(part));
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().into_owned()
    }
    /// A file last written an hour ago, unless `now`.
    fn file(&self, path: &str, lines: &[serde_json::Value], now: bool) -> std::path::PathBuf {
        let (dir, name) = path.rsplit_once('/').unwrap();
        let path = std::path::PathBuf::from(self.dir(dir)).join(name);
        std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        if !now {
            let file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3 * 3600)).unwrap();
        }
        path
    }
    fn claude(&self, id: &str, opened: &str, last: &str, mode: &str) {
        self.file(&format!("native-claude/p/{id}.jsonl"), &[
            json!({"type": "permission-mode", "permissionMode": mode, "sessionId": id}),
            json!({"type": "user", "cwd": opened, "sessionId": id, "message": {"role": "user", "content": "hola"}}),
            json!({"type": "ai-title", "aiTitle": "Arregla el login"}),
            json!({"type": "assistant", "cwd": last, "sessionId": id, "message": {"role": "assistant", "content": "ok"}}),
        ], false);
    }
    fn codex(&self, cwd: &str, approval: &str, sandbox: &str) -> std::path::PathBuf {
        self.file(&format!("native-codex/2026/12/01/rollout-2026-12-01T10-00-00-{CODEX}.jsonl"), &[
            json!({"type": "session_meta", "payload": {"id": CODEX, "cwd": cwd, "source": "cli"}}),
            json!({"type": "turn_context", "payload": {"cwd": cwd, "approval_policy": approval, "sandbox_policy": {"type": sandbox}}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": []}}),
        ], false)
    }
    fn pi(&self, dir: &str, cwd: &str, now: bool) { self.file(&format!("{dir}/2026_{PI}.jsonl"), &[json!({"type": "session", "version": 3, "id": PI, "timestamp": "2026-12-01T10:00:00Z", "cwd": cwd})], now); }
    fn call(&self, args: serde_json::Value) -> ToolOutcome { self.r.aether.run_tool(&Call { tool: "resume_agent".into(), args }, 12_000) }
    fn asked(&self, args: serde_json::Value) -> String { match self.call(args) { ToolOutcome::Ask(q) => q, ToolOutcome::Result(t) => panic!("must ask, got: {t}") } }
    fn refused(&self, args: serde_json::Value) -> String {
        match self.call(args) { ToolOutcome::Result(t) => { assert!(t.starts_with("refused: "), "{t}"); t } ToolOutcome::Ask(q) => panic!("must not ask: {q}") }
    }
    fn yes(&self) -> String { self.r.aether.say("sí").unwrap().reply }
    fn log(&self) -> Vec<String> { self.host.log.lock().unwrap().clone() }
    /// Every part of the last card, in one text.
    fn card(&self) -> String {
        self.r.events().into_iter().rev().find_map(|e| if let AetherEvent::Confirm { parts, .. } = e { Some(parts.iter().map(|p| p.text.clone()).collect::<Vec<_>>().join("\n")) } else { None }).expect("a card")
    }
}

#[test]
fn attention_resume_draft_uses_the_saved_session_and_waits_for_confirmation() {
    let w = world();
    let dir = w.dir("app");
    w.claude(CLAUDE, &dir, &dir, "default");
    let reply = w.r.aether.say(&format!("Reanuda la sesión {CLAUDE}")).unwrap().reply;
    assert!(reply.contains("ya existe") && w.card().contains("50a58829"), "{reply}");
    assert!(w.log().is_empty() && w.r.prompts().is_empty());
    assert!(w.r.aether.say("no").unwrap().reply.contains("Cancelado"));
    assert!(w.log().is_empty());
    let short = crate::assistant::short_session(CLAUDE);
    let reply = w.r.aether.say(&format!("Reanuda la sesión {short}")).unwrap().reply;
    assert!(reply.contains("ya existe") && w.card().contains("50a58829"), "{reply}");
    assert!(w.log().is_empty() && w.r.prompts().is_empty());
}

#[test]
fn a_saved_claude_session_is_continued_after_the_yes_with_its_folder_and_its_permissions() {
    let w = world();
    let (repo, web) = (w.dir("app"), w.dir("app/web"));
    w.dir("app/.git");
    w.claude(CLAUDE, &repo, &web, "bypassPermissions");
    let question = w.asked(json!({"session": CLAUDE}));
    assert!(question.contains("ya existe") && question.contains("sin iniciar un agente nuevo") && question.contains("bypassPermissions"), "{question}");
    let card = w.card();
    for said in ["Reanudar una sesión de Claude Code que ya existe, con su conversación. No se inicia un agente nuevo.", "Sesión: «Arregla el login» (50a58829)", "hace 3 h", &format!("Carpeta: {repo}\n"), "los mismos con que corría: sin pedir permiso para nada (bypassPermissions)"] {
        assert!(card.contains(said), "{said}\n---\n{card}");
    }
    assert!(w.log().is_empty(), "nothing runs before the yes");
    let reply = w.yes();
    assert!(reply.contains("Sesión reanudada en la terminal t-r1"), "{reply}");
    assert_eq!(w.log(), [format!("resume claude {CLAUDE} bypassPermissions @ {repo} «Arregla el login»")]);
    let audit = w.r.memory.audit_list(5);
    let row = audit.iter().find(|a| a.action_kind == "term_resume").expect("audited");
    let target = row.target_session.as_deref().unwrap();
    assert!(row.approved_by_user && row.execution_status == "ok" && target.contains(CLAUDE) && target.contains("permissions=bypassPermissions"), "{row:?}");
    // Asked again, it is already open in that terminal.
    assert!(w.refused(json!({"session": CLAUDE})).contains("t-r1"));
}

#[test]
fn a_session_that_moved_to_a_worktree_is_continued_there_and_the_card_says_where_it_was_opened() {
    let w = world();
    let repo = w.dir("app");
    w.dir("app/.git");
    let (tree, deep) = (w.dir("trees/fix"), w.dir("trees/fix/src"));
    std::fs::write(std::path::Path::new(&tree).join(".git"), "gitdir: x").unwrap();
    w.claude(CLAUDE, &repo, &deep, "acceptEdits");
    w.asked(json!({"session": CLAUDE, "folder": repo}));
    assert!(w.card().contains(&format!("Carpeta: {tree} (donde trabajaba de verdad; se abrió en {repo})")), "{}", w.card());
    w.yes();
    assert_eq!(w.log(), [format!("resume claude {CLAUDE} acceptEdits @ {tree} «Arregla el login»")]);
}

#[test]
fn a_folder_the_session_never_worked_in_is_refused_and_a_removed_worktree_falls_back_saying_so() {
    let w = world();
    let (repo, other) = (w.dir("app"), w.dir("other"));
    w.dir("app/.git");
    let gone = std::path::Path::new(&repo).parent().unwrap().join("gone").to_string_lossy().into_owned();
    w.claude(CLAUDE, &repo, &gone, "default");
    assert!(w.refused(json!({"session": CLAUDE, "folder": other})).contains("se reanuda donde trabajó"));
    w.asked(json!({"session": CLAUDE}));
    assert!(w.card().contains("ya no existe") && w.card().contains("pide permiso antes de actuar (manual)"), "{}", w.card());
    std::fs::remove_dir_all(&repo).unwrap();
    assert!(w.refused(json!({"session": CLAUDE})).contains("no existe"));
}

#[test]
fn the_permissions_may_be_lowered_but_never_raised() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "bypassPermissions");
    w.codex(&repo, "never", "danger-full-access");
    for wider in ["bypass", "bypassPermissions", "never"] { assert!(w.refused(json!({"session": CLAUDE, "permissions": wider})).contains("same")); }
    w.asked(json!({"session": CLAUDE, "permissions": "ask"}));
    assert!(w.card().contains("pide permiso antes de actuar (manual); antes corría sin pedir permiso para nada"), "{}", w.card());
    w.yes();
    w.asked(json!({"session": CODEX, "permissions": "ask"}));
    w.yes();
    assert_eq!(w.log(), [format!("resume claude {CLAUDE} manual @ {repo} «Arregla el login»"), format!("resume codex {CODEX} on-request/workspace-write @ {repo} «Codex · 01a2908b»")]);
}

#[test]
fn asking_for_permission_never_widens_a_session_that_did_less() {
    let w = world();
    let repo = w.dir("app");
    for mode in ["plan", "dontAsk"] {
        w.claude(CLAUDE, &repo, &repo, mode);
        w.asked(json!({"session": CLAUDE, "permissions": "ask"}));
        assert!(w.card().contains("los mismos con que corría") && w.card().contains(&format!("({mode})")), "{}", w.card());
        w.yes();
        assert!(w.log().last().unwrap().contains(&format!(" {mode} @ ")), "{:?}", w.log());
        w.host.sessions.lock().unwrap().clear();
    }
    // An older policy Codex no longer takes: asking, and still read-only.
    w.codex(&repo, "untrusted", "read-only");
    w.asked(json!({"session": CODEX}));
    assert!(w.card().contains("no puedo repetir («untrusted/read-only»)"), "{}", w.card());
    w.yes();
    assert!(w.log().last().unwrap().contains(" on-request/read-only @ "), "{:?}", w.log());
}

#[test]
fn a_hidden_session_is_refused_by_its_whole_id_and_by_a_short_one() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "plan");
    assert!(w.asked(json!({"session": "000000000001"})).contains("50a58829"), "the end of its id is enough");
    crate::aether::visibility::hide_all(&w.r.memory, &[CLAUDE.to_owned()], 1);
    for id in [CLAUDE, "000000000001"] { assert!(w.refused(json!({"session": id})).contains("unhide_agent"), "{id}"); }
}

#[test]
fn a_session_that_does_not_say_its_mode_is_continued_asking_for_permission() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "somethingNew");
    w.asked(json!({"session": CLAUDE}));
    assert!(w.card().contains("pide permiso antes de actuar (manual); corría con un modo que no puedo repetir («somethingNew»)"), "{}", w.card());
    w.yes();
    assert!(w.log()[0].contains(" manual @ "), "{:?}", w.log());
}

#[test]
fn a_session_open_in_a_terminal_is_never_opened_twice_even_if_it_opened_after_the_question() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "plan");
    // A console the user ran `claude` in.
    let mut console = terminal("c1", "shell", &repo, None, true);
    console.agents = vec![AgentRun { session_id: Some(CLAUDE.into()), ..crate::terminal::protocol::native_launch_run("c1", "claude", &repo, 1).unwrap() }];
    w.host.sessions.lock().unwrap().push(console);
    assert!(w.refused(json!({"session": CLAUDE})).contains("t-c1"));
    w.host.sessions.lock().unwrap().clear();
    w.asked(json!({"session": CLAUDE}));
    w.host.sessions.lock().unwrap().push(terminal("x9", "claude", &repo, Some(CLAUDE), true));
    let reply = w.yes();
    assert!(reply.contains("No pude hacerlo") && reply.contains("t-x9"), "{reply}");
    assert!(w.log().is_empty());
    // Its ended terminal stands for it; a live one does not.
    assert!(w.refused(json!({"session": "t-x9"})).contains("sigue viva"));
    w.host.sessions.lock().unwrap()[0].alive = false;
    assert!(w.asked(json!({"session": "t-x9"})).contains("50a58829"));
}

#[cfg(windows)]
#[test]
fn a_session_open_outside_aether_is_refused_by_what_its_own_program_leaves() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "plan");
    w.file("sessions/1.json", &[json!({"pid": std::process::id(), "sessionId": CLAUDE})], true);
    assert!(w.refused(json!({"session": CLAUDE})).contains("sigue abierta fuera de AETHER"));
    // The file a power cut left: the process that has that number now is another one.
    w.file("sessions/1.json", &[json!({"pid": std::process::id(), "sessionId": CLAUDE, "procStart": "1"})], true);
    w.asked(json!({"session": CLAUDE}));
    assert!(!w.card().contains("Ojo"), "{}", w.card());
    // One that is still being written may name it: the card warns.
    std::fs::write(std::path::Path::new(&w.dir("sessions")).join("2.json"), "{\"pid\":").unwrap();
    w.asked(json!({"session": CLAUDE}));
    assert!(w.card().contains("Ojo: no puedo comprobar"), "{}", w.card());
    let rollout = w.codex(&repo, "on-request", "read-only");
    let writer = std::fs::OpenOptions::new().append(true).open(&rollout).unwrap();
    assert!(w.refused(json!({"session": CODEX})).contains("Codex"));
    drop(writer);
    w.asked(json!({"session": CODEX}));
    assert!(w.card().contains("solo lectura"), "{}", w.card());
}

#[test]
fn a_gentle_shell_session_goes_back_to_its_own_folder_and_a_sub_agents_is_refused() {
    let w = world();
    let repo = w.dir("app");
    w.pi("sessions-pi/app", &repo, true);
    assert!(w.refused(json!({"session": PI})).contains("no puedo comprobar si sigue abierta"), "written just now and nothing says it is closed");
    w.pi("sessions-pi/app", &repo, false);
    assert!(w.refused(json!({"session": PI, "permissions": "ask"})).contains("su propia configuración"));
    let question = w.asked(json!({"session": PI}));
    assert!(question.contains("confirma solo si la cerraste") && w.card().contains("Ojo: no puedo comprobar"), "{question}");
    w.yes();
    assert_eq!(w.log(), [format!("resume gentle-shell {PI} - @ {repo} «Gentle Shell · 01a2908b»")]);
    let w = world();
    w.pi("gentle-agents/sessions", &repo, false);
    assert!(w.refused(json!({"session": PI})).contains("subagente"));
}

#[test]
fn what_cannot_be_continued_is_said_and_nothing_is_asked() {
    let w = world();
    let repo = w.dir("app");
    assert!(w.refused(json!({})).contains("falta session"));
    assert!(w.refused(json!({"session": "0000-no-such-session"})).contains("no encuentro"));
    w.file(&format!("native-claude/p/{CLAUDE}.jsonl"), &[json!({"type": "permission-mode", "permissionMode": "plan", "cwd": repo})], false);
    assert!(w.refused(json!({"session": CLAUDE})).contains("ningún mensaje"));
    // Antigravity keeps no folder: the one Radar saw it in, or the user's.
    w.claude(CLAUDE, &repo, &repo, "plan");
    assert!(w.refused(json!({"session": CLAUDE, "task": "!rm -rf x"})).contains("comando de shell"));
    *w.host.refuse.lock().unwrap() = Some(TermError::host_stale());
    w.asked(json!({"session": CLAUDE}));
    let reply = w.yes();
    assert!(reply.contains("otros permisos que los de la tarjeta"), "never continued with other permissions: {reply}");
}

#[test]
fn several_sessions_in_one_turn_are_asked_one_by_one() {
    let second = "50a58829-dd6d-4452-a2bd-00000000000b";
    let call = |id: &str| json!({"tool": "resume_agent", "args": {"session": id}});
    let w = world_with(&[&json!({"say": "Las retomo.", "calls": [call(CLAUDE), call(second)]}).to_string(), r#"{"say":"Listo."}"#]);
    let (a, b) = (w.dir("a"), w.dir("b"));
    w.claude(CLAUDE, &a, &a, "bypassPermissions");
    w.claude(second, &b, &b, "bypassPermissions");
    let first = w.r.aether.say("retoma las dos sesiones").unwrap().reply;
    assert!(first.contains("50a58829") && w.log().is_empty(), "{first}");
    let next = w.yes();
    assert_eq!(w.log().len(), 1, "one yes continues one session: {next}");
    assert!(next.contains("¿Lo hago?"), "{next}");
    w.yes();
    let log = w.log();
    assert!(log.len() == 2 && log[0].contains(CLAUDE) && log[1].contains(second), "{log:?}");
}

#[test]
fn a_message_for_the_resumed_agent_is_on_the_card() {
    let w = world();
    let repo = w.dir("app");
    w.claude(CLAUDE, &repo, &repo, "plan");
    let question = w.asked(json!({"session": CLAUDE, "task": "sigue con el paso 3"}));
    assert!(question.contains("sigue con el paso 3") && w.card().contains("sigue con el paso 3"), "{question}");
}

/// Two that go on with one conversation would each write half of it.
#[test]
fn a_session_that_an_order_is_using_is_not_opened_beside_it() {
    let w = world();
    let dir = w.dir("app");
    w.claude(CLAUDE, &dir, &dir, "default");
    let grant = orders::Grant { words: "lanza un agente".into(), later: vec![], land: orders::Land::Apart, build: false, place: None, unchecked: false, strays: false, holds: vec![], then: String::new() };
    let order = orders::Order::new(&"0123".repeat(8), None, "Tienda", &dir, vec![orders::Hire { title: "Buscador".into(), task: "Hazlo.".into(), ..Default::default() }], grant, 1);
    let mut stored = serde_json::to_value(&order).unwrap();
    stored["steps"][0]["state"] = json!("working");
    stored["steps"][0]["runs"] = json!([{ "mission": "a1b2c3", "errand": { "kind": "task" }, "program": "claude", "phase": "working", "sinceMs": 1, "session": CLAUDE,
        "tree": { "branch": "aether/buscador-a1b2c3", "path": dir, "base": "0000000" } }]);
    w.r.memory.order_create(&serde_json::from_value(stored).unwrap(), 1).unwrap();
    let why = w.refused(json!({"session": CLAUDE}));
    assert!(why.contains("«Buscador»") && why.contains("encargo «Tienda»") && why.contains("order_tell"), "{why}");
    // Once the order is over, its session is like any other.
    let (mut order, _) = w.r.memory.order_with_commands(&order.id).unwrap().unwrap();
    order.status = orders::Status::Cancelled;
    w.r.memory.order_save(&mut order, &[], 2).unwrap();
    w.asked(json!({"session": CLAUDE}));
}

#[test]
fn the_tool_is_offered_when_the_turn_is_about_continuing_and_refused_in_read_only_host() {
    let w = world();
    let offers = |words: &str| w.r.aether.resume_prompt(words).contains("resume_agent");
    for words in ["reanuda los tres agentes", "¿puedes continuar las sesiones?", "se me apagó el pc", "retómalos", "continúa la de cloud9", "reabre cloud9"] { assert!(offers(words), "{words}"); }
    for words in ["¿qué hora es?", "hola", "sí"] { assert!(!offers(words), "{words}"); }
    crate::aether::record_turn(&w.r.memory, w.r.aether.conversation_key().as_ref(), "aether", "Puedo reanudar las tres. ¿Quieres?", 1).unwrap();
    assert!(offers("sí, dale"), "a yes to its own offer");
    assert!(!READ_ONLY_TOOLS.contains(&"resume_agent"));
    let tools = serde_json::to_string(&native_tools::tools_for(false, w.r.aether.resume_prompt("reanuda"))).unwrap();
    assert!(tools.contains("resume_agent") && !serde_json::to_string(&native_tools::tools_for(true, w.r.aether.resume_prompt("reanuda"))).unwrap().contains("resume_agent"));
}
