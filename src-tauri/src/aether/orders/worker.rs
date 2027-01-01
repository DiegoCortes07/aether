//! The process that carries the orders, with every window closed too. It is this same program three times: `--orders` makes
//! sure that it lives, which is what a window does and what runs when the user's session starts; `--orders-keep` starts it
//! again when it falls; and `--orders-work` has the engine of the chat and carries them. It ends by itself once no order goes
//! on without the user.
use super::carry::Carrier;
use super::logon;
use super::world::Real;
use crate::aether::dispatch::watch;
use crate::aether::Aether;
use crate::collector::now_ms;
use crate::observer::exe_copy::ensure_orders_copy;
use crate::observer::ownership::Guard;
use crate::observer::startup::start_apart;
use crate::persistence::Memory;
use crate::platform_paths::{app_exe, data_root, stand_in_for};
use std::any::Any;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub(crate) const FLAG: &str = "--orders";
const KEEP: &str = "--orders-keep";
const WORK: &str = "--orders-work";
/// The program of the user. All of this runs from a copy of it: otherwise it could not be replaced while an order goes on.
const APP_ENV: &str = "AETHER_ORDERS_APP";
/// Whoever holds it carries the orders.
const LOCK: &str = "orders.lock";
/// The newest program that somebody opened while an older one was carrying them.
const NEWEST: &str = "orders.app";

/// How the one that works ends, besides 0: another one already does it, or something to do came while it was leaving.
pub(super) const TAKEN: i32 = 3;
const AGAIN: i32 = 4;

/// Without anything that goes on without the user for this long, it ends.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });
/// A launch takes a moment to hold the lock: nobody launches another one meanwhile.
const LAUNCHING: Duration = Duration::from_secs(20);
/// Whoever looks at whether the lock is free holds it for an instant.
const LOCK_TRIES: usize = 30;
/// What is heard of the agents and of the quotas takes a moment to arrive.
const SETTLE: Duration = Duration::from_secs(6);
/// Between two starts of whoever reads what the agents do.
const OBSERVE_AGAIN: Duration = Duration::from_secs(60);
/// One that lived this long fell for something new.
const STEADY: Duration = Duration::from_secs(600);
const PAUSES: [Duration; 5] = [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(60), Duration::from_secs(300), Duration::from_secs(300)];
/// After about two hours of falling at once it is left alone. The next window, or the next session, tries again.
const MOST_FALLS: usize = 25;

/// The engine that carries them, made by whoever can (`tui::orders_worker`).
pub(crate) struct Hands {
    pub aether: Arc<Aether>,
    /// Whether the quotas are known already.
    pub ready: Box<dyn Fn() -> bool>,
    /// Starts whoever reads what the agents do.
    pub observe: Box<dyn Fn()>,
    /// What has to stay alive meanwhile.
    pub held: Box<dyn Any>,
}

/// The parts of this program that take care of the orders. `args` goes without the name of the program.
pub(crate) fn dispatch(args: &[OsString]) -> Option<i32> {
    let [flag] = args else { return None };
    if flag == FLAG { return Some(at_logon()); }
    if flag == KEEP { return Some(keep(work, std::thread::sleep)); }
    (flag == WORK).then(crate::tui::orders_worker)
}

// ---- making sure that it lives -------------------------------------------------------------------------------------------

/// Makes sure that somebody carries the orders. For whoever saw that one goes on without the user; never on the thread that
/// draws, because it may have to copy the program.
pub(crate) fn ensure(root: &Path) -> Result<(), String> {
    static LAST: Mutex<Option<Launch>> = Mutex::new(None);
    once_in_a_while(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), || app_exe().and_then(|app| ensure_with(root, &app, &start)))
}

/// When somebody was started, and how it went.
type Launch = (Instant, Result<(), String>);

/// Whoever has the list of orders on screen asks about every second. A launch just made answers for a while, also the one that
/// failed: trying at once again fails the same way, and the reason stays the same meanwhile.
fn once_in_a_while(last: &mut Option<Launch>, launch: impl FnOnce() -> io::Result<bool>) -> Result<(), String> {
    if let Some((_, went)) = last.as_ref().filter(|(at, _)| at.elapsed() < LAUNCHING) { return went.clone(); }
    let launched = launch().map_err(|why| format!("No pude arrancar el proceso que lleva los encargos: {why}"));
    let went = launched.as_ref().map(|_| ()).map_err(String::clone);
    *last = (launched != Ok(false)).then(|| (Instant::now(), went.clone()));
    went
}

/// Whether it had to start one.
fn ensure_with(root: &Path, app: &Path, start: &dyn Fn(&Path, &Path) -> io::Result<()>) -> io::Result<bool> {
    let Some(free) = Guard::take(&root.join(LOCK))? else { offer(root, app); return Ok(false) };
    drop(free);
    start(root, app).map(|()| true)
}

fn start(root: &Path, app: &Path) -> io::Result<()> {
    let copy = ensure_orders_copy(app, root)?;
    start_apart(&copy, &[OsStr::new(KEEP)], (APP_ENV, app.to_str().ok_or(io::ErrorKind::InvalidInput)?), root)
}

fn at_logon() -> i32 {
    let Some(root) = data_root() else { return 1 };
    let db = root.join(crate::persistence::DB_FILE);
    if !db.is_file() { logon::take_away(); return 0; }
    match Memory::open(&db).and_then(|memory| memory.orders_to_run()) {
        Ok(orders) if orders.is_empty() => { logon::take_away(); 0 }
        // One that could not look leaves it to the one that works, which tries for longer.
        _ => i32::from(ensure(&root).is_err()),
    }
}

// ---- a newer program takes over ------------------------------------------------------------------------------------------

/// When a program was made, to tell which of two is the newer one.
fn made(app: &Path) -> Option<u128> { Some(std::fs::metadata(app).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos()) }

/// Says that `app` can carry them, unless a newer one already said so.
fn offer(root: &Path, app: &Path) {
    let (Some(new), Some(path)) = (made(app), app.to_str()) else { return };
    if offered(root).is_some_and(|(_, old)| old >= new) { return; }
    let _ = std::fs::write(root.join(NEWEST), format!("{new}\n{path}"));
}

/// The program that was offered, while it is still the one that was offered.
fn offered(root: &Path) -> Option<(PathBuf, u128)> {
    let text = std::fs::read_to_string(root.join(NEWEST)).ok()?;
    let (when, path) = text.split_once('\n')?;
    let (when, path) = (when.parse().ok()?, PathBuf::from(path));
    (path.is_absolute() && made(&path) == Some(when)).then_some((path, when))
}

// ---- starting it again ---------------------------------------------------------------------------------------------------

/// Runs `work` again each time it falls, until it ends by itself. It gives how it ended and how long it lived.
pub(super) fn keep(mut work: impl FnMut() -> (Option<i32>, Duration), wait: impl Fn(Duration)) -> i32 {
    let mut falls = 0;
    while falls < MOST_FALLS {
        let (code, lived) = work();
        match code {
            Some(0 | TAKEN) => return 0,
            Some(AGAIN) => { falls = 0; wait(PAUSES[0]); continue; }
            _ => falls = if lived >= STEADY { 1 } else { falls + 1 },
        }
        wait(PAUSES[falls.min(PAUSES.len()) - 1]);
    }
    1
}

fn work() -> (Option<i32>, Duration) {
    let started = Instant::now();
    let ended = std::env::current_exe().and_then(|exe| hidden(&exe).arg(WORK).status());
    (ended.ok().and_then(|status| status.code()), started.elapsed())
}

/// A program of ours without a window. On Windows all that it starts later shares its hidden console, so nothing flashes.
pub(super) fn hidden(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command
}

// ---- carrying them -------------------------------------------------------------------------------------------------------

/// Carries the orders of `root` until none goes on without the user, or a newer program takes them. `hands` makes the engine.
pub(crate) fn carry(root: &Path, hands: impl FnOnce(&Arc<Memory>) -> Hands) -> i32 {
    if let Some(app) = std::env::var_os(APP_ENV).map(PathBuf::from).filter(|app| app.is_absolute() && app.is_file()) { stand_in_for(app); }
    let Some(lock) = take(root) else { return TAKEN };
    let db = root.join(crate::persistence::DB_FILE);
    if !db.is_file() { return 0; }
    let Ok(memory) = Memory::open(&db).map(Arc::new) else { return 1 };
    if memory.orders_durable().is_err() { return 1; }
    let app = app_exe().ok();
    if let Some(app) = &app { logon::put(app); }
    let Hands { aether, ready, observe, held } = hands(&memory);
    let (engine, store) = (aether.clone(), memory.clone());
    let carrier = Carrier {
        memory: memory.clone(), world: Box::new(move |order| Box::new(Real::new(engine.clone(), store.clone(), order))),
        now: Box::new(now_ms), wait: Box::new(std::thread::sleep),
    };
    let sees = || watch::current(aether.assistant.mirror_progress(), now_ms()) && aether.assistant.mirror_progress().is_some();
    let started = Instant::now();
    while started.elapsed() < SETTLE && !(sees() && ready()) { std::thread::sleep(Duration::from_millis(200)); }
    let (mut observed, mut newer) = (Instant::now(), None);
    let fine = Arc::new(carrier).run(IDLE, || {
        if !sees() && observed.elapsed() >= OBSERVE_AGAIN { observe(); observed = Instant::now(); }
        let mine = app.as_deref().and_then(made);
        newer = offered(root).filter(|(path, when)| Some(path) != app.as_ref() && mine.is_none_or(|mine| *when > mine)).map(|(path, _)| path);
        newer.is_none()
    });
    // Nothing of this one goes on once another may begin.
    drop(held);
    if let Some(newer) = newer {
        drop(lock);
        // It makes sure that somebody carries them, and now nobody does. If it cannot start, this one goes on.
        return if hidden(&newer).arg(FLAG).status().is_ok_and(|status| status.success()) { 0 } else { AGAIN };
    }
    if !fine { return 1; }
    logon::take_away();
    drop(lock);
    // The user may have written something while it was leaving, when nobody starts another one.
    if memory.orders_to_run().is_ok_and(|orders| orders.is_empty()) { 0 } else { AGAIN }
}

fn take(root: &Path) -> Option<Guard> {
    for _ in 0..LOCK_TRIES {
        if let Ok(Some(lock)) = Guard::take(&root.join(LOCK)) { return Some(lock); }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("aether-orders-worker-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        /// A program made that many seconds ago.
        fn program(&self, name: &str, ago: u64) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, name).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(ago)).unwrap();
            path
        }
    }
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn one_is_started_only_while_nobody_carries_them() {
        let folder = Folder::new();
        let (app, starts) = (folder.program("aether", 10), Cell::new(0));
        let start = |_: &Path, _: &Path| { starts.set(starts.get() + 1); Ok(()) };
        assert!(ensure_with(&folder.0, &app, &start).unwrap());
        let lock = take(&folder.0).unwrap();
        assert!(!ensure_with(&folder.0, &app, &start).unwrap());
        assert_eq!(starts.get(), 1);
        drop(lock);
        assert!(ensure_with(&folder.0, &app, &start).unwrap());
        assert!(ensure_with(&folder.0, &app, &|_, _| Err(io::ErrorKind::PermissionDenied.into())).is_err());
    }

    #[test]
    fn a_launch_answers_for_a_while_also_the_one_that_failed() {
        let (mut last, tries) = (None, Cell::new(0));
        let mut ask = |went: fn() -> io::Result<bool>| once_in_a_while(&mut last, || { tries.set(tries.get() + 1); went() });
        // Somebody carries them: it is looked at again the next time.
        assert_eq!((ask(|| Ok(false)), ask(|| Ok(false))), (Ok(()), Ok(())));
        assert_eq!(tries.get(), 2);
        let failed = ask(|| Err(io::ErrorKind::PermissionDenied.into()));
        assert!(failed.as_ref().is_err_and(|why| why.starts_with("No pude arrancar el proceso que lleva los encargos: ")), "{failed:?}");
        assert_eq!(ask(|| Ok(true)), failed, "the same reason, so that it is told once");
        assert_eq!(tries.get(), 3);
    }

    #[test]
    fn only_a_newer_program_is_offered() {
        let folder = Folder::new();
        let (old, new) = (folder.program("viejo", 100), folder.program("nuevo", 10));
        assert!(offered(&folder.0).is_none());
        offer(&folder.0, &old);
        assert_eq!(offered(&folder.0).unwrap().0, old);
        offer(&folder.0, &new);
        offer(&folder.0, &old);
        assert_eq!(offered(&folder.0).unwrap().0, new);
        // It was made again, or it is gone: that one was never offered.
        folder.program("nuevo", 5);
        assert!(offered(&folder.0).is_none());
        std::fs::remove_file(&new).unwrap();
        assert!(offered(&folder.0).is_none());
        offer(&folder.0, &old);
        assert_eq!(offered(&folder.0).unwrap().0, old);
    }

    #[test]
    fn it_is_started_again_each_time_later_and_not_for_ever() {
        let run = |ends: &[(Option<i32>, u64)]| {
            let (waits, mut ends) = (RefCell::new(Vec::new()), ends.iter().copied());
            let code = keep(|| ends.next().map(|(code, lived)| (code, Duration::from_secs(lived))).unwrap_or((Some(1), Duration::ZERO)), |time| waits.borrow_mut().push(time.as_secs()));
            (code, waits.into_inner())
        };
        assert_eq!(run(&[(Some(1), 0), (None, 5), (Some(-1), 1), (Some(0), 90)]), (0, vec![2, 10, 60]));
        // Another one carries them: this one has nothing to keep.
        assert_eq!(run(&[(Some(TAKEN), 3)]), (0, vec![]));
        // Long after a fall, the next one is the first again.
        assert_eq!(run(&[(Some(1), 0), (Some(1), 0), (Some(1), 5_000), (Some(AGAIN), 60), (Some(1), 0), (Some(0), 0)]), (0, vec![2, 10, 2, 2, 2]));
        let (code, waits) = run(&[]);
        assert_eq!((code, waits.len()), (1, MOST_FALLS));
    }

    #[test]
    fn its_flags_take_no_arguments() {
        for args in [&["--orders", "x"][..], &["--order"], &[]] { assert_eq!(dispatch(&args.iter().map(OsString::from).collect::<Vec<_>>()), None); }
    }
}
