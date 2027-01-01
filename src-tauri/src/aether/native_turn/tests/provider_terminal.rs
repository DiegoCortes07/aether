//! What the host makes of the provider's own terminal: its clock, its refusals and what it may have changed.
use super::*;
use crate::aether::native_console::{Access, COMMAND_LIMIT};
use crate::aether::native_turn::{NativeOutcome, NativeSession};

type Script = Box<dyn Fn(&mut Mcp, &Access, &AtomicBool) -> Result<NativeAnswer, AssistantError> + Send + Sync>;
struct Terminal(Script);
impl NativeRunner for Terminal {
    fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        panic!("the chat is bound");
    }
    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        let mut mcp = Mcp::open(&req.mcp_config);
        (self.0)(&mut mcp, session.console.as_ref().expect("the terminal was lent"), cancel)
    }
}

/// One turn with a terminal that says `allow` to every command of its folder.
fn turn(r: &Rig, allow: bool, idle: Duration, script: impl Fn(&mut Mcp, &Access, &AtomicBool) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> String {
    r.aether.bind_conversation("tui");
    let id = r.memory.insert_chat_turn("tui", "user", "compila", 10).unwrap();
    *r.aether.current_turn_id.lock().unwrap() = Some(id);
    let caps = native_tools::RuleCapabilities::all();
    let mut chat = r.aether.chat_binding_for("claude", "claude-test", None, caps, Some(r.folder.as_path()), Some(1), 0).expect("a chat that can be bound");
    Arc::get_mut(&mut chat.session).unwrap().console = Some(Access::fixture(r.folder.clone(), allow));
    match r.aether.native_turn_with_origin(&input("compila", ""), &Terminal(Box::new(script)), idle, None, Some(&mut chat), false, false, false) {
        NativeOutcome::Done(Ok(text)) => text,
        NativeOutcome::Done(Err(e)) => panic!("{} {}", e.code, e.message),
        _ => panic!("the turn ends by itself"),
    }
}

#[test]
fn the_clock_waits_for_an_approved_command_and_not_for_a_silent_provider() {
    const IDLE: Duration = Duration::from_millis(600);
    let r = rig(true);
    let text = turn(&r, true, IDLE, |_, access, cancel| {
        access.approve("Bash", "cargo check", access.folder(), cancel).unwrap();
        access.opened("call-1");
        std::thread::sleep(IDLE * 3);
        assert!(!cancel.load(Ordering::SeqCst), "the silence is the command's");
        access.closed("call-1");
        answer("Terminó bien.")
    });
    assert_eq!(text, "Terminó bien.");

    let r = rig(true);
    let text = turn(&r, true, IDLE, |_, access, cancel| {
        access.approve("Bash", "cargo check", access.folder(), cancel).unwrap();
        access.opened("call-1");
        access.closed("call-1");
        Err(wait_for_cancel(cancel))
    });
    assert!(text.contains("se agotó el tiempo"), "{text}");
}

#[test]
fn one_command_holds_the_clock_for_ten_minutes_at_the_most() {
    assert_eq!(COMMAND_LIMIT, Duration::from_secs(600));
    let access = Access::fixture(std::env::temp_dir(), true);
    assert!(!access.running(COMMAND_LIMIT));
    access.opened("call-1");
    assert!(access.running(COMMAND_LIMIT));
    std::thread::sleep(Duration::from_millis(30));
    assert!(!access.running(Duration::from_millis(10)), "past its limit it holds nothing");
    access.opened("call-2");
    assert!(access.running(Duration::from_millis(10)), "each one has its own");
    access.closed("call-2");
    access.closed("call-1");
    assert!(!access.running(COMMAND_LIMIT));
}

#[test]
fn a_refused_command_says_why_with_the_next_result_and_only_once() {
    let r = rig(true);
    let text = turn(&r, false, Duration::from_secs(20), |mcp, access, cancel| {
        assert!(access.approve("run_command", "echo no", access.folder(), cancel).is_err());
        let (text, failed) = mcp.call("list_workspaces", json!({}));
        assert!(!failed && text.contains("your last terminal command did not run. refused: [state] "), "{text}");
        let (text, _) = mcp.call("list_projects", json!({}));
        assert!(!text.contains("your last terminal command"), "{text}");
        answer("Sigo sin ese comando.")
    });
    assert!(text.starts_with("Sigo sin ese comando.") && !text.contains("refused"), "{text}");
}

#[test]
fn git_is_read_again_where_the_provider_terminal_ran_something() {
    let r = rig(true);
    let folder = r.folder();
    turn(&r, true, Duration::from_secs(20), move |mcp, access, cancel| {
        let mut git = || mcp.call("git", json!({"folder": folder, "args": ["no-such-subcommand"]})).0;
        assert!(!git().contains("not run"));
        assert!(git().contains("not run: git already failed in this folder this turn"));
        access.approve("Bash", "git init", access.folder(), cancel).unwrap();
        access.opened("call-1");
        access.closed("call-1");
        assert!(!git().contains("not run"), "the command may have changed it");
        answer("listo")
    });
    assert_eq!(tool_starts(&r), 2);
}
