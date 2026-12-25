//! The open session, for agents that bring their own loop: Claude Code, Codex, OpenCode or any MCP client (`shim`).
//!
//! The pipe exists only while the user has a session open, so without one there is nothing to connect to and nothing to steal:
//! no token in an argument, a variable or a file. Only processes of the same user reach it (`observer::windows_pipe`), and each
//! one needs the user's own key the first time it calls. The process, as the kernel names it, is what was approved; what it says
//! it is called is only shown.
use super::session::Session;
use crate::observer::ipc::{self, IpcStream, LocalIpcEndpoint};
use crate::observer::protocol;
use aether_desktop::control::Stop;
use aether_desktop::tools::Tools;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const LABEL: &str = "aether-computer";
/// How often the server looks at whether the session ended.
const POLL: Duration = Duration::from_millis(250);
/// A client that stops halfway through a message does not keep the pipe.
const MESSAGE: Duration = Duration::from_secs(5);
/// Under the 60 s after which the clients give a tool up.
const APPROVAL: Duration = Duration::from_secs(45);
/// An approval, and then the acts of the call.
const ANSWER: Duration = Duration::from_secs(150);
/// Another agent may take over once the one before has been quiet this long.
const TURN: Duration = Duration::from_secs(30);
const NAME: usize = 40;
/// After a no, the same process does not ask again for this long.
const NO: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize)]
pub(super) struct Ask {
    /// What the MCP client calls itself.
    pub(super) client: String,
    pub(super) tool: String,
    pub(super) arguments: Value,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(super) struct Answer {
    pub(super) text: String,
    /// JPEG in base64.
    pub(super) image: Option<String>,
    pub(super) is_error: bool,
}

impl Answer {
    fn refused(text: impl Into<String>) -> Self { Self { text: text.into(), image: None, is_error: true } }
}

/// One process the user let in.
struct Guest {
    pid: u32,
    /// Keeps the number from being given to another process while it is trusted.
    _process: Option<OwnedHandle>,
    name: String,
    tools: Tools,
    last: Instant,
    /// The stops of the user there had been when it came in.
    stops: u64,
}

/// Who may come in, and who was just told not to.
#[derive(Default)]
struct Door { guests: Vec<Guest>, refused: Option<(u32, Instant)> }

pub(super) struct Share { stop: Arc<AtomicBool> }

impl Share {
    /// `None` when another Aether already offers its own desktop: this session still works, only without other agents.
    pub(super) fn open(session: &Arc<Session>) -> Option<Self> { Self::at(LABEL, session) }

    fn at(label: &str, session: &Arc<Session>) -> Option<Self> {
        let endpoint = ipc::bind(label, None).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, session) = (stop.clone(), session.clone());
        std::thread::Builder::new().name("aether-desktop-share".into()).spawn(move || serve(endpoint, &session, &flag)).ok()?;
        Some(Self { stop })
    }
}

impl Drop for Share {
    fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); }
}

fn serve(mut endpoint: LocalIpcEndpoint, session: &Session, stop: &AtomicBool) {
    let mut door = Door::default();
    while !stop.load(Ordering::SeqCst) && session.live() {
        match endpoint.accept(POLL) {
            // Any failure ends only that connection.
            Ok(stream) => { let _ = converse(stream, session, &mut door); }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
            Err(_) => std::thread::sleep(POLL),
        }
        if endpoint.reset().is_err() { return; }
    }
}

/// One call: a question and its answer.
fn converse(mut stream: IpcStream, session: &Session, door: &mut Door) -> io::Result<()> {
    stream.set_timeout(MESSAGE);
    let pid = stream.peer_pid()?;
    let mut wire = protocol::Session::accept(stream, |s: &IpcStream| s.verify_peer_user())?;
    let ask: Ask = wire.read()?;
    wire.write(&answer(session, door, pid, &ask))
}

fn answer(session: &Session, door: &mut Door, pid: u32, ask: &Ask) -> Answer {
    let answer = answer_with(session, door, pid, ask);
    // Said while the question was on screen, by someone who did not want to answer it: it is for Aether, not for that agent.
    if session.sees() && !session.working() {
        let words = session.control().take_words();
        if !words.is_empty() { session.hear(&words.join("\n"), false); }
    }
    answer
}

fn answer_with(session: &Session, door: &mut Door, pid: u32, ask: &Ask) -> Answer {
    let Door { guests, refused } = door;
    if !Tools::list().iter().any(|tool| tool["name"] == ask.tool.as_str()) { return Answer::refused("unknown tool"); }
    let name = Some(super::short(&ask.client, NAME)).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "un agente".into());
    if let Some(other) = guests.iter().find(|g| g.pid != pid && g.last.elapsed() < TURN) {
        return Answer::refused(format!("{} is using the desktop. Try again when it has finished.", other.name));
    }
    if refused.is_some_and(|(who, when)| who == pid && when.elapsed() < NO) { return Answer::refused("The user has just said no. Ask them in your own chat before you try again."); }
    let _lent = match session.lend(&name) { Ok(lent) => lent, Err(why) => return Answer::refused(why) };
    // The user stopped something since: whoever wants to go on has to be let in again.
    let stops = session.stops();
    guests.retain(|g| g.stops == stops);
    if session.control().stopped() == Some(Stop::Halted) { session.rearm(); }
    if !guests.iter().any(|g| g.pid == pid) {
        let allowed = session.admit(&format!("Dejar que «{name}» (proceso {pid}) use tu ratón, tu teclado y vea tu pantalla"), APPROVAL);
        session.audit_agent(&name, allowed);
        if !allowed {
            *refused = Some((pid, Instant::now()));
            return Answer::refused("The user did not let you use the desktop. Ask them in your own chat before you try again.");
        }
        guests.push(Guest { pid, _process: hold(pid), name: name.clone(), tools: Tools::new(limits(session)), last: Instant::now(), stops });
    }
    // One that came while the last one was being forgotten.
    if session.stops() != stops { return Answer::refused("The user stopped you. Do not go on until they ask you to."); }
    let Some(guest) = guests.iter_mut().find(|g| g.pid == pid) else { return Answer::refused("not allowed") };
    guest.tools.until(session.until());
    let done = guest.tools.call(&ask.tool, &ask.arguments, session.desk(), session.control(), &|event| session.note(&event));
    guest.last = Instant::now();
    let mut text = done.text;
    // What the user typed in Aether while this agent had the hands is for it.
    for words in session.control().take_words() { text.push_str(&format!("\nuser: {words}")); }
    Answer { text, image: done.image.map(|jpeg| crate::terminal::base64::encode(&jpeg)), is_error: done.is_error }
}

/// The same as for Aether's own tasks, for as long as the session lasts.
fn limits(session: &Session) -> aether_desktop::driver::Limits { session.limits(session.left()) }

fn hold(pid: u32) -> Option<OwnedHandle> {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle, when there is one, is new and owned from here on.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) }).filter(|h| !h.as_raw_handle().is_null())
}

/// The client side: one call to the session that is open now.
pub(super) fn ask(ask: &Ask) -> io::Result<Answer> { ask_at(LABEL, ask) }

fn ask_at(label: &str, ask: &Ask) -> io::Result<Answer> {
    let stream = Patient { inner: IpcStream::connect(label, MESSAGE)?, until: Instant::now() + ANSWER };
    let mut wire = protocol::Session::connect(stream, |s: &Patient| s.inner.verify_peer_user())?;
    wire.write(ask)?;
    wire.read()
}

/// The answer comes when the user has decided and the acts are done, long after a message is late. A read that timed out took
/// nothing, so it is simply tried again.
struct Patient { inner: IpcStream, until: Instant }
impl Read for Patient {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.inner.read(out) {
                Err(e) if e.kind() == io::ErrorKind::TimedOut && Instant::now() < self.until => {}
                other => return other,
            }
        }
    }
}
impl Write for Patient {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> { self.inner.write(data) }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::pilot::tests::{open_fake, Fake};
    use serde_json::json;

    fn label() -> String { format!("aether-computer-test-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]) }
    fn look() -> Ask { Ask { client: "codex".into(), tool: "computer_look".into(), arguments: json!({}) } }

    #[test]
    fn an_agent_gets_the_hands_only_after_the_users_key_and_then_keeps_them() {
        let (session, _said) = open_fake(Fake::default());
        let label = label();
        let share = Share::at(&label, &session).unwrap();
        let approver = { let session = session.clone(); std::thread::spawn(move || {
            while !session.control().reviewing() { std::thread::sleep(Duration::from_millis(10)); }
            std::thread::sleep(Duration::from_millis(400));
            session.control().decide(true);
        }) };
        let first = ask_at(&label, &look()).unwrap();
        approver.join().unwrap();
        assert!(!first.is_error && first.image.is_some(), "{first:?}");
        // The same process again: no question.
        assert!(!ask_at(&label, &look()).unwrap().is_error);
        assert!(!session.control().reviewing());
        drop(share);
    }

    #[test]
    fn a_no_an_unknown_tool_and_a_busy_desktop_get_nothing() {
        let (session, _said) = open_fake(Fake::default());
        let mut door = Door::default();
        assert!(answer(&session, &mut door, 7, &Ask { tool: "format_disk".into(), ..look() }).is_error);
        let denier = { let session = session.clone(); std::thread::spawn(move || {
            while !session.control().reviewing() { std::thread::sleep(Duration::from_millis(10)); }
            session.control().decide(false);
        }) };
        let refused = answer(&session, &mut door, 7, &look());
        denier.join().unwrap();
        assert!(refused.is_error && refused.image.is_none() && door.guests.is_empty());
        assert!(answer(&session, &mut door, 7, &look()).text.contains("just said no") && !session.control().reviewing(), "it does not insist");
        let _lent = session.lend("otro").ok().unwrap();
        assert!(answer(&session, &mut door, 8, &look()).text.contains("otro"));
    }

    /// Lets in whoever asks next.
    fn allow(session: &Arc<Session>) -> std::thread::JoinHandle<()> {
        let session = session.clone();
        std::thread::spawn(move || {
            while !session.control().reviewing() { std::thread::sleep(Duration::from_millis(10)); }
            std::thread::sleep(Duration::from_millis(400));
            session.control().decide(true);
        })
    }

    #[test]
    fn any_stop_puts_an_agent_out_even_while_its_model_only_thinks() {
        let stops: [(&str, fn(&Session)); 4] = [
            ("the command", |s| assert!(s.halt(), "there was somebody to stop")),
            ("a pause, and then the command", |s| { s.pause(); assert!(s.halt() && !s.control().paused()); }),
            ("the keys", |s| s.bell().hear(aether_desktop::Signal::Halt)),
            ("the keys, and then a task of the user's own", |s| { s.bell().hear(aether_desktop::Signal::Halt); s.rearm(); }),
        ];
        for (name, stop) in stops {
            let (session, _said) = open_fake(Fake::default());
            let mut door = Door::default();
            let key = allow(&session);
            assert!(!answer(&session, &mut door, 7, &look()).is_error, "{name}");
            key.join().unwrap();
            assert!(session.has_guest() && !session.working(), "{name}: between two calls");
            stop(&session);
            assert!(!session.has_guest(), "{name}");
            assert!(!session.halt(), "{name}: nobody is left to stop");
            let key = allow(&session);
            assert!(!answer(&session, &mut door, 7, &look()).is_error, "{name}");
            assert!(key.is_finished() || { key.join().unwrap(); true }, "{name}: it was asked again");
        }
    }

    #[test]
    fn without_a_session_there_is_nobody_to_ask() {
        assert_eq!(ask_at(&label(), &look()).err().unwrap().kind(), io::ErrorKind::NotFound);
    }
}
