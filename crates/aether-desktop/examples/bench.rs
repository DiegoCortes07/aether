//! The real eyes and hands against a window of its own: `cargo run --release --example bench`.
//!
//! With `focus` it only brings windows of its own to the front, and moves nothing. Without it, it MOVES THE MOUSE AND TYPES for some seconds, only on the window it opens. Do not touch the mouse meanwhile: your hand wins
//! and the run ends there. It prints how long each thing takes and whether the window really got it.
#[cfg(not(windows))]
fn main() { eprintln!("Windows only"); }

#[cfg(windows)]
fn main() {
    std::process::exit(match std::env::args().nth(1).as_deref() {
        Some("--worker") => aether_desktop::worker::entry(|_| true),
        Some("--window") => window::main("Ventana de prueba"),
        Some("--other") => window::main("Otra cosa"),
        Some("focus") => bench::focus(),
        _ => bench::main(),
    });
}

#[cfg(windows)]
mod bench {
    use aether_desktop::client::Worker;
    use aether_desktop::{Act, Button, Chord, Desk, Hud, Key, Look, Outcome, Point, Signal, Status};
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The last thing the window said of each of its controls.
    type State = Arc<Mutex<HashMap<String, String>>>;

    struct Run { hands: Worker, state: State, layout: u64, at: HashMap<String, Point>, failed: u32 }

    impl Run {
        fn value(&self, name: &str) -> String { self.state.lock().unwrap().get(name).cloned().unwrap_or_default() }
        /// The window's own word, as soon as it says what is expected, or what it last said.
        fn wait(&self, name: &str, wanted: &str) -> String {
            let until = Instant::now() + Duration::from_millis(1500);
            while self.value(name) != wanted && Instant::now() < until { std::thread::sleep(Duration::from_millis(5)); }
            self.value(name)
        }
        /// Your hand wins: it waits for you to let go and tries again.
        fn act(&self, act: &Act<Point>) -> Outcome {
            for _ in 0..12 {
                let outcome = self.approved(act, false);
                if outcome.status != Status::Human { return outcome; }
                std::thread::sleep(Duration::from_millis(700));
            }
            self.approved(act, false)
        }
        fn approved(&self, act: &Act<Point>, approved: bool) -> Outcome {
            self.hands.act(act, self.layout, approved).unwrap_or_else(|fault| { eprintln!("the hands are gone: {}", fault.0); std::process::exit(1) })
        }
        fn click(&self, name: &str) -> Outcome { self.act(&Act::Click { at: self.at[name], button: Button::Left, count: 1 }) }
        fn check(&mut self, what: &str, ok: bool, detail: impl std::fmt::Display) {
            println!("{}  {what}: {detail}", if ok { "ok  " } else { "FAIL" });
            if !ok { self.failed += 1; }
        }
    }

    fn median(mut times: Vec<u32>) -> String {
        times.sort_unstable();
        format!("median {} ms, worst {} ms, {} times", times[times.len() / 2], times[times.len() - 1], times.len())
    }

    fn state(child: &mut std::process::Child) -> State {
        let state = State::default();
        let (out, theirs) = (child.stdout.take().unwrap(), state.clone());
        std::thread::spawn(move || for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some((name, value)) = line.split_once('=') { theirs.lock().unwrap().insert(name.into(), value.into()); }
        });
        state
    }

    /// A window that comes to the front because we asked is not the user's hand.
    pub fn focus() -> i32 {
        let exe = std::env::current_exe().unwrap();
        let open = |mode: &str| Command::new(&exe).arg(mode).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let mut windows = [open("--window"), open("--other")];
        let mut command = Command::new(&exe);
        command.arg("--worker");
        let hands_seen = Arc::new(Mutex::new(0));
        let seen = hands_seen.clone();
        let hands = Worker::start(command, |_| Some(Box::new(())), move |signal| if signal == Signal::Human { *seen.lock().unwrap() += 1; }).expect("the hands");
        std::thread::sleep(Duration::from_millis(600));
        let look = hands.look(&Look { monitor: None, region: None, max_width: 160, max_height: 100, quality: 30 }).expect("a frame");
        let mut failed = 0;
        for title in ["Ventana de prueba", "Otra cosa", "Ventana de prueba", "Otra cosa"] {
            let before = *hands_seen.lock().unwrap();
            let done = hands.act(&Act::Focus { window: title.into() }, look.view.layout, false).expect("an answer");
            std::thread::sleep(Duration::from_millis(500));
            let taken = *hands_seen.lock().unwrap() - before;
            let ok = done.status == Status::Done && taken == 0;
            println!("{}  bring «{title}» forward: {:?} in {} ms, taken for your hand {taken} times", if ok { "ok  " } else { "FAIL" }, done.status, done.ms);
            failed += i32::from(!ok);
        }
        hands.end();
        for window in &mut windows { let _ = window.kill(); let _ = window.wait(); }
        failed
    }

    pub fn main() -> i32 {
        let exe = std::env::current_exe().unwrap();
        let mut fixture = Command::new(&exe).arg("--window").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let state = state(&mut fixture);
        let start = Instant::now();
        let mut command = Command::new(&exe);
        command.arg("--worker");
        // A bench has nothing to outlive: the worker leaves with the pipe.
        let hands = match Worker::start(command, |_| Some(Box::new(())), |signal| match signal {
            Signal::Human => println!("      (your hand)"),
            Signal::Halt => println!("      (you pressed Esc twice: it stops here)"),
            Signal::Kill => println!("      (you ended it, or nobody hears the keyboard any more)"),
            _ => {}
        }) {
            Ok(hands) => hands,
            Err(why) => { eprintln!("{why}"); let _ = fixture.kill(); return 1; }
        };
        println!("ok    the hands start: {} ms", start.elapsed().as_millis());
        let code = run(Run { hands, state, layout: 0, at: HashMap::new(), failed: 0 });
        let _ = fixture.kill();
        let _ = fixture.wait();
        code
    }

    fn run(mut run: Run) -> i32 {
        run.hands.hud(&Hud::Acting("prueba en su propia ventana".into()));
        std::thread::sleep(Duration::from_millis(400));
        for name in ["add", "edit", "list", "send", "secret", "title"] {
            let place = run.value(&format!("at.{name}"));
            let Some((x, y)) = place.split_once(',') else { run.check("the window opens", false, name); return 1 };
            run.at.insert(name.into(), Point { x: x.parse().unwrap(), y: y.parse().unwrap() });
        }

        let look = Look { monitor: None, region: None, max_width: 1280, max_height: 800, quality: 75 };
        let (mut times, mut size) = (Vec::new(), 0);
        for _ in 0..15 {
            let at = Instant::now();
            let frame = run.hands.look(&look).expect("a frame");
            times.push(at.elapsed().as_millis() as u32);
            (run.layout, size) = (frame.view.layout, frame.jpeg.len());
        }
        run.check("see the screen", size > 0, format!("{}, {} KB", median(times), size / 1024));

        let times: Vec<u32> = (0..10).map(|_| run.click("add").ms).collect();
        let count = run.wait("count", "10");
        run.check("click ten times", count == "10", format!("{}; the window counted {count}", median(times)));

        let text = "Hola, ¿qué tal? Ñandú 100 % · €5 {x}";
        run.click("edit");
        let typed = run.act(&Act::Type { text: text.into() });
        let got = run.wait("edit", text);
        run.check("type with accents", got == text, format!("{} ms; the window has «{got}»", typed.ms));
        // This plain box of Windows has no Ctrl+A.
        run.act(&Act::Press { chord: Chord { ctrl: false, alt: false, shift: true, win: false, key: Key::Home }, times: 1 });
        run.act(&Act::Type { text: "otra cosa".into() });
        let got = run.wait("edit", "otra cosa");
        run.check("replace it with Shift+Home", got == "otra cosa", format!("«{got}»"));
        run.act(&Act::Press { chord: Chord { ctrl: true, alt: false, shift: false, win: false, key: Key::Char('z') }, times: 1 });
        std::thread::sleep(Duration::from_millis(200));
        let got = run.value("edit");
        run.check("undo it with Ctrl+Z", got != "otra cosa", format!("«{got}»"));

        let scrolled = run.act(&Act::Scroll { at: Some(run.at["list"]), down: 5, right: 0 });
        std::thread::sleep(Duration::from_millis(200));
        let top = run.value("list");
        run.check("scroll a list", top.parse::<u32>().is_ok_and(|n| n > 0), format!("{} ms; first row {top}", scrolled.ms));

        let from = run.at["title"];
        let moved = run.act(&Act::Drag { path: vec![from, Point { x: from.x + 60, y: from.y + 40 }] });
        std::thread::sleep(Duration::from_millis(200));
        let place = run.value("at.title");
        run.check("drag the window", place == format!("{},{}", from.x + 60, from.y + 40), format!("{} ms; from {},{} to {place}", moved.ms, from.x, from.y));
        for at in run.at.values_mut() { at.x += 60; at.y += 40; }

        let sent = run.click("send");
        run.check("sending waits for the user", matches!(sent.status, Status::Review(_)) && run.value("sent").is_empty(), format!("{:?}", sent.status));
        let sent = run.approved(&Act::Click { at: run.at["send"], button: Button::Left, count: 1 }, true);
        let got = run.wait("sent", "1");
        run.check("and goes with their approval", sent.status == Status::Done && got == "1", format!("{:?}", sent.status));

        run.click("secret");
        let secret = run.act(&Act::Type { text: "no-debe-llegar".into() });
        std::thread::sleep(Duration::from_millis(200));
        let got = run.value("secret");
        run.check("a password field gets nothing", matches!(secret.status, Status::Refused(_)) && got.is_empty(), format!("{:?}; the window has «{got}»", secret.status));

        run.click("edit");
        let form = run.act(&Act::Type { text: "usuario\tno-debe-llegar\n".into() });
        let user = run.wait("edit", "usuario");
        let got = run.value("secret");
        run.check("nor through the Tab of the box before it", matches!(form.status, Status::Refused(_)) && user.contains("usuario") && got.is_empty(), format!("{:?}; «{user}», «{got}»", form.status));

        run.click("list");
        let tabs = Act::Type { text: "\t\t\n".into() };
        let asked = run.act(&tabs);
        std::thread::sleep(Duration::from_millis(200));
        run.check("a button reached with Tab waits for the user too", matches!(&asked.status, Status::Review(what) if what.contains("Enviar")) && run.value("sent") == "1", format!("{:?}", asked.status));
        let sent = run.approved(&tabs, true);
        let got = run.wait("sent", "2");
        run.check("and with their approval only what was left is done", sent.status == Status::Done && got == "2", format!("{:?}; sent {got}", sent.status));

        run.click("edit");
        run.act(&Act::Press { chord: Chord { ctrl: false, alt: false, shift: true, win: false, key: Key::Home }, times: 1 });
        let away = run.act(&Act::Type { text: format!("salta{}", "x".repeat(200)) });
        std::thread::sleep(Duration::from_millis(300));
        let got: usize = run.value("other").parse().unwrap_or(usize::MAX);
        run.check("a text stops when another window comes to the front", matches!(&away.status, Status::Failed(why) if why.contains("another window")) && got <= 3, format!("{:?}; {got} letters in the other", away.status));

        run.hands.hud(&Hud::Hidden);
        let at = Instant::now();
        run.hands.end();
        run.check("the hands leave", !run.hands.alive(), format!("{} ms", at.elapsed().as_millis()));
        println!("{}", if run.failed == 0 { "everything worked".into() } else { format!("{} failed", run.failed) });
        i32::from(run.failed > 0)
    }
}

/// A window with ordinary Windows controls that says on stdout what happens to it.
#[cfg(windows)]
mod window {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Write;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    // Not 1 nor 2: those are the Enter and the Escape of a dialog.
    const ADD: usize = 11;
    const EDIT: usize = 12;
    const LIST: usize = 13;
    const SEND: usize = 14;
    const SECRET: usize = 15;
    /// A text that starts with this brings another window to the front in the middle of it.
    const JUMP: &str = "salta";
    const NAMES: [(usize, &str); 5] = [(ADD, "add"), (EDIT, "edit"), (LIST, "list"), (SEND, "send"), (SECRET, "secret")];
    /// Rows of the list box of Windows, and its message for the first one shown.
    const TOP_ROW: u32 = 0x018E;
    const ADD_ROW: u32 = 0x0180;
    const PASSWORD: u32 = 0x20;
    const ROWS_SCROLL: u32 = 0x0020_0000;

    thread_local!(static SAID: RefCell<HashMap<String, String>> = RefCell::default());
    thread_local!(static OTHER: std::cell::Cell<HWND> = const { std::cell::Cell::new(std::ptr::null_mut()) });

    /// Another window of this program, with the keyboard in a box of its own.
    fn jump(from: HWND) {
        if !OTHER.get().is_null() || !text(unsafe { GetDlgItem(from, EDIT as i32) }).starts_with(JUMP) { return; }
        let (class, title, edit) = (wide("AetherDesktopBench"), wide("Otra ventana"), wide("EDIT"));
        // SAFETY: plain window creation on this thread; every string outlives its call.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let other = CreateWindowExW(WS_EX_TOPMOST, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 300, 300, 420, 160, std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
            let field = CreateWindowExW(0, edit.as_ptr(), std::ptr::null(), WS_CHILD | WS_VISIBLE | WS_BORDER, 20, 20, 340, 32, other, std::ptr::null_mut(), module, std::ptr::null());
            OTHER.set(field);
            SetForegroundWindow(other);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(field);
        }
    }

    /// Prints a value when it is new.
    fn say(name: &str, value: String) {
        SAID.with_borrow_mut(|said| if said.get(name) != Some(&value) {
            println!("{name}={value}");
            let _ = std::io::stdout().flush();
            said.insert(name.into(), value);
        });
    }

    fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

    fn text(hwnd: HWND) -> String {
        let mut buffer = [0u16; 512];
        // SAFETY: the buffer is as long as it is said to be.
        let n = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..n.max(0) as usize])
    }

    fn tell(hwnd: HWND) {
        // SAFETY: only this thread's own live windows, and a rectangle of this stack.
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            for (id, name) in NAMES {
                let control = GetDlgItem(hwnd, id as i32);
                GetWindowRect(control, &mut r);
                say(&format!("at.{name}"), format!("{},{}", (r.left + r.right) / 2, (r.top + r.bottom) / 2));
            }
            GetWindowRect(hwnd, &mut r);
            say("at.title", format!("{},{}", (r.left + r.right) / 2, r.top + 14));
            let shown = |id: usize| GetDlgItem(hwnd, id as i32);
            if !text(shown(EDIT)).is_empty() { say("edit", text(shown(EDIT))); }
            // Only its length: it must stay empty.
            let secret = GetWindowTextLengthW(shown(SECRET));
            if secret > 0 { say("secret", format!("{secret} characters")); }
            if !OTHER.get().is_null() { say("other", GetWindowTextLengthW(OTHER.get()).to_string()); }
            say("list", SendMessageW(shown(LIST), TOP_ROW, 0, 0).to_string());
        }
    }

    unsafe extern "system" fn told(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        thread_local!(static COUNT: RefCell<(u32, u32)> = const { RefCell::new((0, 0)) });
        match message {
            WM_COMMAND if (w >> 16) == 0 && (w & 0xffff) == ADD => COUNT.with_borrow_mut(|c| { c.0 += 1; say("count", c.0.to_string()); }),
            WM_COMMAND if (w >> 16) == 0 && (w & 0xffff) == SEND => COUNT.with_borrow_mut(|c| { c.1 += 1; say("sent", c.1.to_string()); }),
            WM_COMMAND if (w >> 16) as u32 == EN_CHANGE && (w & 0xffff) == EDIT => jump(hwnd),
            WM_TIMER => tell(hwnd),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, message, w, l),
        }
        0
    }

    pub fn main(title: &str) -> i32 {
        // SAFETY: plain window creation on this thread; every string outlives its call.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(std::ptr::null());
            let (class, title) = (wide("AetherDesktopBench"), wide(title));
            let mut wc: WNDCLASSW = std::mem::zeroed();
            (wc.lpfnWndProc, wc.hInstance, wc.lpszClassName) = (Some(told as _), module, class.as_ptr());
            (wc.hCursor, wc.hbrBackground) = (LoadCursorW(std::ptr::null_mut(), IDC_ARROW), 16 as _);
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(WS_EX_TOPMOST, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 200, 160, 620, 460,
                std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
            let control = |kind: &str, label: &str, style: u32, id: usize, (x, y, wide_, high): (i32, i32, i32, i32)| {
                let (kind, label) = (wide(kind), wide(label));
                CreateWindowExW(0, kind.as_ptr(), label.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | style, x, y, wide_, high, hwnd, id as _, module, std::ptr::null())
            };
            control("BUTTON", "Sumar", 0, ADD, (20, 20, 160, 40));
            control("BUTTON", "Enviar", 0, SEND, (200, 20, 160, 40));
            control("EDIT", "", WS_BORDER, EDIT, (20, 80, 540, 32));
            control("EDIT", "", WS_BORDER | PASSWORD, SECRET, (20, 130, 540, 32));
            let list = control("LISTBOX", "", WS_BORDER | ROWS_SCROLL, LIST, (20, 180, 540, 200));
            for n in 0..200 { SendMessageW(list, ADD_ROW, 0, wide(&format!("Fila {n}")).as_ptr() as LPARAM); }
            SetForegroundWindow(hwnd);
            SetTimer(hwnd, 1, 20, None);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                // Tab goes from one control to the next, as in any window with a form.
                if IsDialogMessageW(hwnd, &message) != 0 { continue; }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        0
    }
}
