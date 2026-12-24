//! What UI Automation says of one control, quickly or not at all.
//!
//! Every question crosses into the application under the pointer, and one that hangs would take whoever asks with it. So the
//! questions are asked from a thread of their own, and the hands wait for it only a moment. The COM interfaces are declared by
//! hand: the slots are those of `UIAutomationClient.h` in the Windows SDK 10.0.26100, counted from `QueryInterface`.
use crate::{Element, Point};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::core::{BSTR, GUID};
use windows_sys::Win32::Foundation::{SysFreeString, SysStringLen, POINT};
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT, COINIT_MULTITHREADED};
use windows_sys::Win32::UI::Accessibility::{CUIAutomation8, UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId};

/// How long the hands wait for an answer.
const PATIENCE: Duration = Duration::from_millis(120);
/// After this long the control itself is answer enough: no more questions about what holds it.
const CLIMB: Duration = Duration::from_millis(70);
/// How long UI Automation waits for an application. Its own default is 20 s, and a thread left behind would live that long.
const PROVIDER_MS: u32 = 500;
/// Threads at the same time, the ones stuck in a hung application included.
const THREADS: usize = 4;
const NAME: usize = 200;

const IID_AUTOMATION2: GUID = GUID::from_u128(0x34723aff_0c9d_49d0_9896_7ab52df8cd8a);

/// An owned COM reference. It never leaves the thread that got it.
pub(super) struct Com(*mut c_void);

impl Com {
    /// What a call left in its out parameter. Nothing when it failed.
    pub(super) fn from(hr: i32, raw: *mut c_void) -> Option<Self> { if hr >= 0 && !raw.is_null() { Some(Self(raw)) } else { None } }
    pub(super) fn raw(&self) -> *mut c_void { self.0 }
    /// The same object through another of its interfaces.
    pub(super) fn cast(&self, interface: &GUID) -> Option<Self> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            let query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = self.method(0);
            Self::from(query(self.0, interface, &mut raw), raw)
        }
    }
    /// The method in that slot. `F` has to be its exact signature, `this` included.
    pub(super) unsafe fn method<F: Copy>(&self, slot: usize) -> F {
        let table = *(self.0 as *const *const *const c_void);
        std::mem::transmute_copy(&*table.add(slot))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

/// COM on this thread, for as long as it lives: whatever was got from COM has to be dropped before.
pub(super) struct Apartment(());

impl Apartment {
    pub(super) fn enter(kind: COINIT) -> Option<Self> { if unsafe { CoInitializeEx(std::ptr::null(), kind as u32) } >= 0 { Some(Self(())) } else { None } }
}

impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() } }
}

/// One line of readable text. Applications write these names, and the user approves acts by reading them: nothing in them may
/// break the line, hide a letter or turn the reading order around.
pub(super) fn plain(text: &str, max: usize) -> String {
    let invisible = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let line: String = text.chars().filter_map(|c| if c.is_whitespace() { Some(' ') } else { (!invisible(c)).then_some(c) }).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(max).collect::<String>().trim_end().to_owned()
}

/// `UIA_ButtonControlTypeId` is 50000 and the rest follow without gaps.
const KINDS: [&str; 41] = [
    "button", "calendar", "check box", "combo box", "edit", "link", "image", "list item", "list", "menu", "menu bar", "menu item", "progress bar",
    "radio button", "scroll bar", "slider", "spinner", "status bar", "tab", "tab item", "text", "tool bar", "tool tip", "tree", "tree item", "custom",
    "group", "thumb", "data grid", "data item", "document", "split button", "window", "pane", "header", "header item", "table", "title bar", "separator",
    "semantic zoom", "app bar",
];

fn kind(id: i32) -> &'static str { usize::try_from(id - 50000).ok().and_then(|i| KINDS.get(i)).copied().unwrap_or("") }

/// What a click on something inside them activates.
const HOLDERS: [&str; 9] = ["button", "split button", "link", "menu item", "tab item", "list item", "tree item", "check box", "radio button"];

/// The point often falls on the icon or the words inside a button. What matters is the button, so this looks for it a few
/// levels up; `up` gives the next one. A control that can be used by itself is never exchanged for what holds it.
fn holder(leaf: Element, mut up: impl FnMut() -> Option<Element>) -> Element {
    let inside = matches!(leaf.kind.as_str(), "text" | "image") || leaf.name.is_empty() && matches!(leaf.kind.as_str(), "" | "custom" | "group" | "pane");
    if !inside { return leaf; }
    for _ in 0..3 {
        let Some(mut above) = up() else { break };
        if !above.name.is_empty() && HOLDERS.contains(&above.kind.as_str()) {
            above.password |= leaf.password;
            return above;
        }
    }
    leaf
}

/// The automation client of one thread. The apartment is the last field because it has to be the last one dropped.
struct Client { automation: Com, walker: Com, cache: Com, _apartment: Apartment }

type Found = *mut *mut c_void;

impl Client {
    fn new() -> Option<Self> {
        // The documentation asks for a thread without windows in the multithreaded apartment.
        let apartment = Apartment::enter(COINIT_MULTITHREADED)?;
        let mut raw = std::ptr::null_mut();
        let hr = unsafe { CoCreateInstance(&CUIAutomation8, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_AUTOMATION2, &mut raw) };
        let automation = Com::from(hr, raw)?;
        unsafe {
            // put_ConnectionTimeout and put_TransactionTimeout. If they are refused, a stuck thread only takes longer to end.
            for slot in [61, 63] {
                let limit: unsafe extern "system" fn(*mut c_void, u32) -> i32 = automation.method(slot);
                limit(automation.raw(), PROVIDER_MS);
            }
            let make: unsafe extern "system" fn(*mut c_void, Found) -> i32 = automation.method(20); // CreateCacheRequest
            let mut raw = std::ptr::null_mut();
            let cache = Com::from(make(automation.raw(), &mut raw), raw)?;
            // With these in the request, finding the control and reading it is a single trip to the application.
            for property in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_AutomationIdPropertyId, UIA_IsPasswordPropertyId] {
                let add: unsafe extern "system" fn(*mut c_void, i32) -> i32 = cache.method(3); // AddProperty
                if add(cache.raw(), property) < 0 { return None; }
            }
            let walker: unsafe extern "system" fn(*mut c_void, Found) -> i32 = automation.method(14); // get_ControlViewWalker
            let mut raw = std::ptr::null_mut();
            let walker = Com::from(walker(automation.raw(), &mut raw), raw)?;
            Some(Self { automation, walker, cache, _apartment: apartment })
        }
    }

    fn at(&self, at: Point) -> Option<Com> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            let find: unsafe extern "system" fn(*mut c_void, POINT, *mut c_void, Found) -> i32 = self.automation.method(11); // ElementFromPointBuildCache
            Com::from(find(self.automation.raw(), POINT { x: at.x, y: at.y }, self.cache.raw(), &mut raw), raw)
        }
    }

    fn focused(&self) -> Option<Com> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            let find: unsafe extern "system" fn(*mut c_void, *mut c_void, Found) -> i32 = self.automation.method(12); // GetFocusedElementBuildCache
            Com::from(find(self.automation.raw(), self.cache.raw(), &mut raw), raw)
        }
    }

    fn above(&self, element: &Com) -> Option<Com> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            let parent: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, Found) -> i32 = self.walker.method(9); // GetParentElementBuildCache
            Com::from(parent(self.walker.raw(), element.raw(), self.cache.raw(), &mut raw), raw)
        }
    }

    fn answer(&self, ask: &Ask) -> Option<Element> {
        let Some(at) = ask.at else { return self.focused().map(|element| read(&element)) };
        let mut element = self.at(at)?;
        let leaf = read(&element);
        Some(holder(leaf, || {
            if ask.asked.elapsed() >= CLIMB { return None; }
            element = self.above(&element)?;
            Some(read(&element))
        }))
    }
}

/// From the cache that came with the element: none of these calls leaves this process.
fn read(element: &Com) -> Element {
    let text = |slot| unsafe {
        let mut value: BSTR = std::ptr::null();
        let get: unsafe extern "system" fn(*mut c_void, *mut BSTR) -> i32 = element.method(slot);
        if get(element.raw(), &mut value) < 0 || value.is_null() { return String::new(); }
        // A document can have its whole text for a name.
        let length = (SysStringLen(value) as usize).min(4 * NAME);
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(value, length));
        SysFreeString(value);
        plain(&text, NAME)
    };
    let number = |slot| unsafe {
        let mut value = 0i32;
        let get: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 = element.method(slot);
        (get(element.raw(), &mut value) >= 0).then_some(value)
    };
    Element {
        name: text(55),                                      // get_CachedName
        kind: number(53).map_or("", kind).to_owned(),        // get_CachedControlType
        automation_id: text(61),                             // get_CachedAutomationId
        password: number(67).is_some_and(|value| value != 0), // get_CachedIsPassword
    }
}

/// The control at a point, or the one with the keyboard when there is no point.
struct Ask { at: Option<Point>, asked: Instant, answer: SyncSender<Option<Element>> }

type Answers = Box<dyn FnMut(&Ask) -> Option<Element>>;
/// Makes, on the thread that will use it, what answers the questions.
type Start = Arc<dyn Fn() -> Option<Answers> + Send + Sync>;

struct Lane { asks: Option<Sender<Ask>>, alive: Arc<AtomicUsize>, start: Start }

impl Lane {
    /// Starts a thread in place of the current one, which ends by itself when it finds nobody left to ask it anything.
    fn renew(&mut self) -> Option<Receiver<()>> {
        self.asks = None;
        if self.alive.load(Ordering::SeqCst) >= THREADS { return None; }
        let (asks, inbox) = channel::<Ask>();
        let (ready, is_ready) = channel();
        let start = self.start.clone();
        self.alive.fetch_add(1, Ordering::SeqCst);
        let alive = Alive(self.alive.clone());
        std::thread::Builder::new().name("aether-uia".into()).spawn(move || {
            let _alive = alive;
            let Some(mut answers) = start() else { return };
            let _ = ready.send(());
            while let Ok(ask) = inbox.recv() {
                let answer = answers(&ask);
                // Whoever asked may have gone; the next question says whether anybody is left.
                let _ = ask.answer.send(answer);
            }
        }).ok()?;
        self.asks = Some(asks);
        Some(is_ready)
    }
}

struct Alive(Arc<AtomicUsize>);
impl Drop for Alive {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); }
}

/// Owns the automation client of one thread.
pub struct Probe { lane: Mutex<Lane> }

impl Probe {
    /// Nothing when this system has no UI Automation to ask.
    pub fn new() -> Option<Self> {
        Self::with(Arc::new(|| {
            let client = Client::new()?;
            Some(Box::new(move |ask: &Ask| client.answer(ask)) as Answers)
        }))
    }

    fn with(start: Start) -> Option<Self> {
        let mut lane = Lane { asks: None, alive: Arc::default(), start };
        // Loading UI Automation for the first time takes far longer than a question.
        lane.renew()?.recv_timeout(Duration::from_secs(3)).ok()?;
        Some(Self { lane: Mutex::new(lane) })
    }

    pub fn at(&self, at: Point) -> Option<Element> { self.ask(Some(at)) }
    pub fn focused(&self) -> Option<Element> { self.ask(None) }

    fn ask(&self, at: Option<Point>) -> Option<Element> {
        let mut lane = self.lane.lock().unwrap_or_else(|e| e.into_inner());
        if lane.asks.is_none() { lane.renew(); }
        let (answer, heard) = sync_channel(1);
        // To a thread that died this fails, and then nobody holds the other end of `heard`: it says so at once.
        let _ = lane.asks.as_ref()?.send(Ask { at, asked: Instant::now(), answer });
        match heard.recv_timeout(PATIENCE) {
            Ok(element) => element,
            // Stuck or dead. The next question gets a thread that is already warm.
            Err(_) => { lane.renew(); None }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(kind: &str, name: &str) -> Element { Element { name: name.into(), kind: kind.into(), ..Element::default() } }

    fn climb(leaf: Element, above: &[Element]) -> (Element, usize) {
        let mut asked = 0;
        let found = holder(leaf, || { asked += 1; above.get(asked - 1).cloned() });
        (found, asked)
    }

    #[test]
    fn the_kinds_follow_the_order_of_the_control_type_ids() {
        use windows_sys::Win32::UI::Accessibility::*;
        let known = [
            (UIA_ButtonControlTypeId, "button"), (UIA_CheckBoxControlTypeId, "check box"), (UIA_EditControlTypeId, "edit"), (UIA_HyperlinkControlTypeId, "link"),
            (UIA_ImageControlTypeId, "image"), (UIA_ListItemControlTypeId, "list item"), (UIA_MenuItemControlTypeId, "menu item"), (UIA_TabItemControlTypeId, "tab item"),
            (UIA_TextControlTypeId, "text"), (UIA_TreeItemControlTypeId, "tree item"), (UIA_CustomControlTypeId, "custom"), (UIA_DocumentControlTypeId, "document"),
            (UIA_SplitButtonControlTypeId, "split button"), (UIA_PaneControlTypeId, "pane"), (UIA_SeparatorControlTypeId, "separator"), (UIA_AppBarControlTypeId, "app bar"),
        ];
        for (id, name) in known { assert_eq!(kind(id), name); }
        assert_eq!((kind(0), kind(49999), kind(50041)), ("", "", ""));
    }

    #[test]
    fn a_name_is_one_line_with_nothing_hidden_in_it() {
        assert_eq!(plain("  Guardar\r\n como\t… ", NAME), "Guardar como …");
        assert_eq!(plain("En\u{200b}vi\u{202e}ar\u{0}", NAME), "Enviar");
        assert_eq!(plain("\u{feff} \n", NAME), "");
        assert_eq!(plain(&"ñ".repeat(500), NAME).chars().count(), NAME);
    }

    #[test]
    fn the_icon_or_the_words_of_a_button_are_the_button() {
        let button = element("button", "Enviar");
        assert_eq!(climb(element("image", ""), &[element("group", ""), button.clone()]), (button.clone(), 2));
        assert_eq!(climb(element("text", "Enviar ahora"), std::slice::from_ref(&button)), (button.clone(), 1));
    }

    #[test]
    fn a_control_that_can_be_used_by_itself_is_never_exchanged() {
        let row = [element("list item", "Fila 1")];
        for leaf in [element("edit", ""), element("button", ""), element("check box", "Leído"), element("custom", "Lienzo")] {
            assert_eq!(climb(leaf.clone(), &row), (leaf, 0));
        }
    }

    #[test]
    fn without_a_named_holder_near_the_control_stays_as_it_was() {
        let text = element("text", "Un párrafo");
        assert_eq!(climb(text.clone(), &[element("group", ""), element("button", ""), element("pane", "Página"), element("link", "Lejos")]), (text.clone(), 3));
        assert_eq!(climb(text.clone(), &[]), (text, 1));
    }

    #[test]
    fn a_password_is_never_forgotten_on_the_way_up() {
        let leaf = Element { password: true, ..element("text", "") };
        assert!(climb(leaf, &[element("list item", "Clave")]).0.password);
    }

    /// Answers with the place it was asked about; a negative one hangs until the test lets go.
    fn fake(free: &Arc<Mutex<()>>) -> Probe {
        let free = free.clone();
        Probe::with(Arc::new(move || {
            let free = free.clone();
            Some(Box::new(move |ask: &Ask| {
                let x = ask.at.map_or(0, |at| at.x);
                if x < 0 { drop(free.lock()); }
                Some(element("button", &x.to_string()))
            }) as Answers)
        })).unwrap()
    }

    #[test]
    fn a_hung_application_costs_a_moment_and_the_next_question_is_answered() {
        let free = Arc::new(Mutex::new(()));
        let hang = free.lock().unwrap();
        let probe = fake(&free);
        let asked = Instant::now();
        assert_eq!(probe.at(Point { x: -1, y: 0 }), None);
        assert!(asked.elapsed() >= PATIENCE && asked.elapsed() < PATIENCE * 10);
        assert_eq!(probe.at(Point { x: 7, y: 0 }).unwrap().name, "7", "and it is the answer to this question, not to the one before");
        assert_eq!(probe.focused().unwrap().name, "0");
        drop(hang);
    }

    #[test]
    fn stuck_threads_are_counted_and_the_probe_comes_back_when_they_end() {
        let free = Arc::new(Mutex::new(()));
        let hang = free.lock().unwrap();
        let probe = fake(&free);
        for _ in 0..THREADS + 2 { assert_eq!(probe.at(Point { x: -1, y: 0 }), None); }
        let alive = probe.lane.lock().unwrap().alive.clone();
        assert_eq!(alive.load(Ordering::SeqCst), THREADS);
        assert_eq!(probe.at(Point { x: 7, y: 0 }), None, "no thread is left to ask");
        drop(hang);
        let end = Instant::now() + Duration::from_secs(10);
        while probe.at(Point { x: 7, y: 0 }).is_none() { assert!(Instant::now() < end); }
    }

    #[test]
    fn a_probe_that_is_dropped_leaves_no_thread_behind() {
        let probe = fake(&Arc::default());
        let alive = probe.lane.lock().unwrap().alive.clone();
        drop(probe);
        let end = Instant::now() + Duration::from_secs(10);
        while alive.load(Ordering::SeqCst) > 0 { assert!(Instant::now() < end); std::thread::yield_now(); }
    }

    /// Only the taskbar is asked: a browser that is asked once keeps its accessibility tree, and runs slower, until it is closed.
    #[test]
    fn the_real_automation_answers_or_gives_up_in_time() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
        let class: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
        let mut bar = RECT::default();
        if unsafe { GetWindowRect(FindWindowW(class.as_ptr(), std::ptr::null()), &mut bar) } == 0 { return; }
        let Some(probe) = Probe::new() else { return };
        for _ in 0..3 {
            let asked = Instant::now();
            let _ = probe.at(Point { x: (bar.left + bar.right) / 2, y: (bar.top + bar.bottom) / 2 });
            assert!(asked.elapsed() < PATIENCE * 10);
        }
    }
}
