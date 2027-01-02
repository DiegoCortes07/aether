use super::*;
use crate::model::Agent;
use crossterm::event::{KeyEventKind, KeyEventState, MouseButton};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const NOW: u64 = 10_000_000_000;

fn row(id: &str, depth: usize, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: "claude".into(), source: None, cloud_profile: None, project: Some("c:/work/rutas".into()), model: Some("claude-opus".into()),
        state, word: radar::state_word(state), age_ms: 1_000, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
    }
}

fn event(session: &str, kind: EventKind, ts: u64) -> AgentEvent {
    AgentEvent::new(Agent::Claude, session, ts, kind)
}

fn permission(session: &str, ts: u64, command: &str) -> AgentEvent {
    let mut e = event(session, EventKind::PermissionRequest, ts);
    e.tool = Some("Bash".into());
    e.detail = Some(command.into());
    e
}

fn hosted(id: &str, linked: &str, alive: bool) -> SessionInfo {
    serde_json::from_value(serde_json::json!({
        "id": id, "program": "claude", "title": "Claude", "cwd": "C:/work/rutas", "linkedSessionId": linked,
        "startedMs": NOW - 60_000, "alive": alive, "exitCode": null, "idleMs": 0, "agents": []
    }))
    .unwrap()
}

fn asked() -> Asked {
    Asked { title: "Borrar la rama".into(), what: "git branch -D feat/old".into(), danger: false, asked_at: NOW - 30_000, expires_at: NOW + 30_000 }
}

fn low(left: u8) -> Low {
    Low { agent: "codex", provider: "Codex", window: "5h".into(), left, resets_at: Some(NOW + 42 * 60_000) }
}

fn ready() -> Ready {
    Ready { base: "main".into(), ahead: 2, behind: 0, files: vec!["src/search.ts".into(), "src/search.test.ts".into()] }
}

fn note(id: &str, hosted: &str, outcome: MissionOutcome) -> MissionNote {
    MissionNote { id: id.into(), slug: "busqueda".into(), label: "Claude Code".into(), branch: "aether/busqueda-1".into(), folder: "C:/work/rutas-wt".into(), hosted: hosted.into(), settled_ms: NOW - 8 * 60_000, outcome }
}

fn sources<'a>(rows: &'a [RadarRow], events: &'a [AgentEvent], hosted: &'a [SessionInfo], missions: &'a [MissionNote], lows: &'a [Low], question: Option<Asked>) -> Sources<'a> {
    Sources { rows, events, hosted, question, missions, lows }
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn a_mission_link_opens_only_one_exact_pending_question_without_answering_it() {
    let rows = [row("s1", 0, "waiting-permission"), row("s2", 0, "waiting-answer")];
    let terminals = [hosted("a", "s1", true), hosted("b", "s2", true)];
    let list = items(&sources(&rows, &[], &terminals, &[], &[], None));
    let mut inbox = Inbox::default();
    assert!(!inbox.open_question_for(&list, "missing"));
    assert!(!inbox.is_open());
    assert!(inbox.open_question_for(&list, "b"));
    let entries = inbox.entries(list.clone());
    let selected = &entries[inbox.selected(&entries).unwrap()];
    assert_eq!(selected.item.hosted.as_deref(), Some("b"));
    assert!(entries.iter().all(|entry| entry.done.is_none()));
    inbox.close();
    let mut ambiguous = list.clone();
    ambiguous.extend(list);
    assert!(!inbox.open_question_for(&ambiguous, "b"));
    assert!(!inbox.is_open());
}

#[test]
fn the_inbox_uses_the_cloud_profile_not_the_machine_label_as_the_brand() {
    let mut remote = row("cloud-0123456789abcdef0123456789abcdef", 0, "error");
    remote.agent = "OpenCode @vm-2".into();
    remote.source = Some("cloud:OpenCode@vm-2".into());
    remote.cloud_profile = Some("opencode");
    let listed = items(&sources(&[remote], &[], &[], &[], &[], None));
    let brand = theme::identity("opencode");
    assert_eq!(who(&listed[0]), (brand.icon.to_owned(), "OpenCode @vm-2".into(), brand.color));
}

#[test]
fn what_waits_is_listed_most_urgent_first_whatever_order_it_comes_in() {
    let rows = [row("a", 0, "working"), row("err", 0, "error"), row("perm", 0, "waiting-permission")];
    let events = [event("err", EventKind::Error, NOW - 12 * 60_000), permission("perm", NOW - 3 * 60_000, "npm test")];
    let missions = [note("m1", "", MissionOutcome::Ready(ready()))];
    let lows = [low(3)];
    let listed = items(&sources(&rows, &events, &[], &missions, &lows, Some(asked())));
    assert_eq!(ids(&listed), [
        format!("perm:perm:{}", NOW - 3 * 60_000).as_str(),
        format!("fail:err:{}", NOW - 12 * 60_000).as_str(),
        format!("ask:{}", NOW - 30_000).as_str(),
        "mission:m1",
        format!("quota:codex:5h:{}", NOW + 42 * 60_000).as_str(),
    ]);
    let first = &listed[0];
    assert_eq!(first.need, Need::Permission { tool: Some("Bash".into()), detail: Some("npm test".into()) });
    assert_eq!((first.need.line(), first.need.what()), ("pide permiso".to_owned(), "npm test".to_owned()));
    assert_eq!(first.since, Some(NOW - 3 * 60_000));
    assert_eq!(first.hosted, None, "a session Aether only observes has no terminal to read or answer");
    assert_eq!(listed[4].need.what(), "queda 3 %");
    assert_eq!(listed[4].need.mark().1, theme::RUBY, "under the critical share the quota is ruby");
    assert_eq!(items(&sources(&rows, &events, &[], &[], &[low(25)], None))[2].need.mark().1, theme::AMBER);
}

#[test]
fn only_what_needs_the_user_is_listed_and_a_failed_sub_agent_is_its_parents_business() {
    let rows = [row("root", 0, "working"), row("sub", 1, "error"), row("idle", 0, "idle"), row("sub-asks", 1, "waiting-permission")];
    let items = items(&sources(&rows, &[], &[], &[], &[], None));
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(matches!(items[0].need, Need::Permission { .. }));
    assert_eq!(items[0].row.as_deref(), Some("idle"), "a sub-agent that asks opens its root's terminal");
}

#[test]
fn a_hosted_session_is_openable_and_a_new_permission_is_a_new_item() {
    let rows = [row("perm", 0, "waiting-permission")];
    let host = [hosted("h1", "perm", true)];
    let first = items(&sources(&rows, &[permission("perm", NOW - 5_000, "ls")], &host, &[], &[], None));
    assert_eq!(first[0].hosted.as_deref(), Some("h1"));
    assert_eq!(first[0].row.as_deref(), Some("perm"));
    let again = items(&sources(&rows, &[permission("perm", NOW - 1_000, "ls")], &host, &[], &[], None));
    assert_ne!(first[0].id, again[0].id, "a dismissal of the first one must not hide the second");
}

#[test]
fn a_failed_mission_says_why_once_beside_its_session_and_a_ready_one_carries_its_branch() {
    let rows = [row("s1", 0, "error")];
    let host = [hosted("h1", "s1", true)];
    let missions = [note("m1", "h1", MissionOutcome::Failed("429 · sin cuota".into())), note("m2", "", MissionOutcome::Ready(ready()))];
    let items = items(&sources(&rows, &[event("s1", EventKind::Error, NOW - 1_000)], &host, &missions, &[], None));
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0].need, Need::Failed { why: Some("429 · sin cuota".into()) });
    assert_eq!(items[0].hosted.as_deref(), Some("h1"));
    match &items[1].need {
        Need::Ready { slug, branch, ready } => assert_eq!((slug.as_str(), branch.as_str(), ready.ahead), ("busqueda", "aether/busqueda-1", 2)),
        other => panic!("{other:?}"),
    }
    assert_eq!(items[1].agent, Some(("claude".into(), None)), "its agent from its launch label when its terminal is gone");
    assert_eq!(items[1].hosted, None);
}

fn opened(items: Vec<Item>) -> (Inbox, Vec<Entry>) {
    let mut inbox = Inbox::default();
    inbox.open(items.clone());
    let entries = inbox.entries(items);
    (inbox, entries)
}

fn three() -> Vec<Item> {
    let rows = [row("a", 0, "waiting-permission"), row("b", 0, "error")];
    items(&sources(&rows, &[], &[], &[], &[low(20)], None))
}

#[test]
fn the_sheet_opens_on_the_first_item_moves_wrapping_and_selects_with_a_click() {
    let (mut inbox, entries) = opened(three());
    assert_eq!(inbox.selected(&entries), Some(0));
    assert!(inbox.apply(Tray::Move(1), &entries));
    assert_eq!(inbox.selected(&entries), Some(1));
    assert!(inbox.apply(Tray::Move(-1), &entries));
    assert!(inbox.apply(Tray::Move(-1), &entries), "up from the first wraps to the last");
    assert_eq!(inbox.selected(&entries), Some(2));
    assert!(inbox.apply(Tray::Select(0), &entries));
    assert!(!inbox.apply(Tray::Select(0), &entries), "the selected one again changes nothing");
    assert!(!inbox.apply(Tray::Select(9), &entries));
}

#[test]
fn a_dismissal_stays_in_place_until_the_sheet_closes_moves_on_and_undo_brings_it_back() {
    let (mut inbox, entries) = opened(three());
    let first = entries[0].item.id.clone();
    assert!(inbox.apply(Tray::Dismiss, &entries));
    let entries = inbox.entries(three());
    assert_eq!(entries.len(), 3, "it stays listed as done while the sheet is open");
    assert_eq!(entries[0].done.as_deref(), Some("descartado"));
    assert_eq!(inbox.selected(&entries), Some(1), "on to the next pending item");
    assert!(!inbox.apply(Tray::Select(0), &entries) || inbox.selected(&entries) == Some(0));
    assert!(inbox.apply(Tray::Undo, &entries));
    let entries = inbox.entries(three());
    assert_eq!(entries[0].done, None);
    assert_eq!(inbox.selected(&entries).map(|at| entries[at].item.id.clone()), Some(first.clone()), "the undone item is selected again");
    assert!(!inbox.apply(Tray::Undo, &entries), "nothing more to undo");
    // Dismissed, closed and opened again: it is gone.
    assert!(inbox.apply(Tray::Dismiss, &entries));
    inbox.close();
    inbox.open(three());
    let entries = inbox.entries(three());
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.item.id != first && e.done.is_none()));
    assert_eq!(inbox.selected(&entries), Some(0));
    assert!(!inbox.apply(Tray::Undo, &entries), "a new opening has nothing of its own to undo");
}

#[test]
fn a_done_item_cannot_be_dismissed_twice_and_a_closed_sheet_lists_nothing() {
    let (mut inbox, entries) = opened(three());
    inbox.apply(Tray::Dismiss, &entries);
    let entries = inbox.entries(three());
    inbox.apply(Tray::Select(0), &entries);
    assert!(!inbox.apply(Tray::Dismiss, &inbox.entries(three())));
    inbox.close();
    assert!(inbox.entries(three()).is_empty());
    assert!(!inbox.is_open());
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent { code, modifiers: KeyModifiers::NONE, kind: KeyEventKind::Press, state: KeyEventState::NONE }
}

#[test]
fn the_sheets_keys_and_nothing_else() {
    assert_eq!(key(press(KeyCode::Esc)), Some(Tray::Close));
    assert_eq!(key(press(KeyCode::Char('j'))), Some(Tray::Move(1)));
    assert_eq!(key(press(KeyCode::Down)), Some(Tray::Move(1)));
    assert_eq!(key(press(KeyCode::Char('k'))), Some(Tray::Move(-1)));
    assert_eq!(key(press(KeyCode::Up)), Some(Tray::Move(-1)));
    assert_eq!(key(press(KeyCode::Char('o'))), Some(Tray::Open));
    assert_eq!(key(press(KeyCode::Char('x'))), Some(Tray::Dismiss));
    assert_eq!(key(press(KeyCode::Char('u'))), Some(Tray::Undo));
    for (code, answer) in [(KeyCode::Enter, '\r'), (KeyCode::Char('1'), '1'), (KeyCode::Char('3'), '3'), (KeyCode::Char('s'), 's'), (KeyCode::Char('y'), 'y'), (KeyCode::Char('n'), 'n'), (KeyCode::Char('R'), 'R')] {
        assert_eq!(key(press(code)), Some(Tray::Answer(answer)), "{code:?}");
    }
    for code in [KeyCode::Char('q'), KeyCode::Char('i'), KeyCode::Char('r'), KeyCode::Char('0'), KeyCode::Char('!')] {
        assert_eq!(key(press(code)), None, "{code:?}");
    }
    assert_eq!(key(KeyEvent { modifiers: KeyModifiers::CONTROL, ..press(KeyCode::Char('o')) }), None);
}

#[test]
fn the_sheet_floats_at_the_prototypes_size_and_takes_the_whole_screen_when_it_does_not_fit() {
    assert_eq!(sheet_area(Rect::new(0, 0, 140, 44)), Rect::new(12, 4, 116, 36), "the prototype's box");
    assert_eq!(sheet_area(Rect::new(0, 0, 100, 30)), Rect::new(4, 2, 92, 26));
    assert_eq!(sheet_area(Rect::new(0, 0, 96, 30)), Rect::new(0, 0, 96, 30), "88 wide is under MIN_W");
    assert_eq!(sheet_area(Rect::new(0, 0, 140, 24)), Rect::new(0, 0, 140, 24), "20 tall is under MIN_H");
}

fn click(x: u16, y: u16) -> MouseEvent {
    MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE }
}

#[test]
fn a_click_selects_an_item_does_what_a_hint_says_and_outside_closes() {
    let (inbox, entries) = opened(three());
    let area = Rect::new(0, 0, 140, 44);
    let g = geometry(area);
    assert_eq!(mouse(&inbox, area, &entries, click(g.list.x + 8, g.list.y + 3)), Some(Tray::Select(1)));
    assert_eq!(mouse(&inbox, area, &entries, click(g.list.x + 8, g.list.y + 7)), Some(Tray::Select(2)));
    assert_eq!(mouse(&inbox, area, &entries, click(g.list.x + 8, g.list.y + 2)), None, "the row of air between items");
    assert_eq!(mouse(&inbox, area, &entries, click(2, 2)), Some(Tray::Close));
    // `j k moverte    o abrir su terminal`: the `o` hint starts after the first and its four spaces.
    let o = g.hints.x + ("j k moverte".len() as u16) + 4;
    assert_eq!(mouse(&inbox, area, &entries, click(o, g.hints.y)), Some(Tray::Open));
    let scroll = MouseEvent { kind: MouseEventKind::ScrollDown, ..click(70, 20) };
    assert_eq!(mouse(&inbox, area, &entries, scroll), Some(Tray::Move(1)));
}

#[test]
fn the_screens_tail_is_its_last_lines_that_say_something() {
    let screen = "uno\n\ndos\ntres\ncuatro\ncinco\nseis\nsiete\n\n   \n";
    assert_eq!(screen_tail(screen), ["dos", "tres", "cuatro", "cinco", "seis", "siete"]);
    assert!(screen_tail("\n \n").is_empty());
}

fn drawn(inbox: &Inbox, entries: &[Entry], screen: Option<&[String]>, w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, inbox, entries, screen, NOW)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_sheet_says_how_many_wait_and_what_the_selected_one_needs() {
    let rows = [row("perm", 0, "waiting-permission")];
    let host = [hosted("h1", "perm", true)];
    let items = items(&sources(&rows, &[permission("perm", NOW - 3 * 60_000, "npm test")], &host, &[], &[low(3)], Some(asked())));
    let (inbox, entries) = opened(items);
    let screen = ["Do you want to proceed?".to_owned(), "❯ 1. Yes".to_owned()];
    let text = drawn(&inbox, &entries, Some(&screen), 140, 44);
    for words in ["Bandeja  3 te esperan", "pide permiso · npm test", "3 min", "▌ Quiere ejecutar", " npm test   en c:/work/rutas", "Do you want to proceed?", "pregunta · git branch -D feat/old", "cuota 5h · queda 3 %", "j k moverte    o abrir su terminal    x descartar", "Esc cerrar"] {
        assert!(text.contains(words), "{words:?} in\n{text}");
    }
    assert!(!text.contains("u deshacer"), "nothing to undo yet\n{text}");
    let text = drawn(&inbox, &entries, None, 140, 44);
    assert!(text.contains("Leyendo su pantalla…"), "{text}");
}

#[test]
fn an_observed_session_says_it_cannot_be_read_here_and_a_question_says_when_it_expires() {
    let rows = [row("perm", 0, "waiting-permission")];
    let (inbox, entries) = opened(items(&sources(&rows, &[], &[], &[], &[], None)));
    assert!(drawn(&inbox, &entries, None, 140, 44).contains("Aether solo observa esta sesión"));
    let (inbox, entries) = opened(items(&sources(&[], &[], &[], &[], &[], Some(asked()))));
    let text = drawn(&inbox, &entries, None, 140, 44);
    assert!(text.contains("✦ AETHER") && text.contains("caduca en 30 s") && text.contains("Borrar la rama"), "{text}");
}

#[test]
fn nothing_waiting_is_the_planet_and_nada_te_espera() {
    let (inbox, entries) = opened(Vec::new());
    let text = drawn(&inbox, &entries, None, 140, 44);
    assert!(text.contains("Bandeja  nada te espera") && text.contains("Nada te espera."), "{text}");
    assert!(!text.contains("moverte"), "no keys to offer\n{text}");
}

#[test]
fn bandeja_card_tints_keep_its_inks_readable_in_the_default_and_light_palettes() {
    for palette in theme::theme_names() {
        for accent in [theme::AMBER, theme::RUBY] {
            let ground = theme::mix(theme::CANVAS, accent, 0.14);
            for ink in [theme::TEXT, theme::NEUTRAL, accent] {
                assert!(theme::contrast_under(palette, ink, ground) >= 4.5, "{palette}: {ink:?} on {accent:?} card");
            }
        }
    }
}

#[test]
fn on_a_narrow_screen_the_sheet_is_the_whole_screen_with_the_preview_under_the_list() {
    let (inbox, entries) = opened(three());
    let text = drawn(&inbox, &entries, None, 70, 30);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with('╭'), "the sheet starts at the top-left corner\n{text}");
    let list = lines.iter().position(|l| l.contains("pide permiso")).unwrap();
    let preview = lines.iter().position(|l| l.contains("Quiere ejecutar")).unwrap();
    assert!(preview > list, "{text}");
}

// ---------- bandeja S4–S5: the answers ----------

/// Claude Code's permission dialog as its terminal draws it, the cursor on «1. Yes».
fn claude_screen() -> Vec<String> {
    [
        "● Bash(npm test)",
        "  ⎿  Running…",
        "╭──────────────────────────────────────────────╮",
        "│ Bash command                                 │",
        "│   npm test                                   │",
        "│   Run the test suite                         │",
        "│ Do you want to proceed?                      │",
        "│ ❯ 1. Yes                                     │",
        "│   2. Yes, and don't ask again for npm test commands in C:\\work\\rutas │",
        "│   3. No, and tell Claude what to do differently (esc) │",
        "╰──────────────────────────────────────────────╯",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|l| (*l).to_owned()).collect()
}

/// A terminal host that holds one screen: it writes only while that screen is exactly the one given, as the real host's
/// `write_if_screen` does, and records every write. `outdated` answers as a host built before the operation.
#[derive(Default)]
struct FakeTerminal {
    screen: std::cell::RefCell<Vec<String>>,
    writes: std::cell::RefCell<Vec<Vec<u8>>>,
    calls: std::cell::Cell<usize>,
    outdated: bool,
}

impl FakeTerminal {
    fn showing(screen: Vec<String>) -> Self {
        Self { screen: std::cell::RefCell::new(screen), ..Self::default() }
    }
}

impl ScreenKeys for FakeTerminal {
    fn write_if_screen(&self, id: &str, data: &[u8], screen: &[String]) -> Result<(), TermError> {
        assert_eq!(id, "h1", "only the item's own terminal");
        self.calls.set(self.calls.get() + 1);
        if self.outdated {
            return Err(TermError::bad_request());
        }
        if *self.screen.borrow() != screen {
            return Err(TermError::screen_changed());
        }
        self.writes.borrow_mut().push(data.to_vec());
        Ok(())
    }
}

/// A permission of Claude Code's session `perm`, in the hosted terminal `h1` (or one Aether only observes).
fn permission_item(hosted_by_aether: bool, source: Option<&str>) -> Item {
    let mut rows = [row("perm", 0, "waiting-permission")];
    rows[0].source = source.map(str::to_owned);
    let host = [hosted("h1", "perm", true)];
    let host: &[SessionInfo] = if hosted_by_aether { &host } else { &[] };
    items(&sources(&rows, &[permission("perm", NOW - 60_000, "npm test")], host, &[], &[], None)).remove(0)
}

#[test]
fn claude_codes_dialog_is_read_only_with_the_cursor_on_yes_and_a_no_that_takes_esc() {
    assert_eq!(claude_dialog(&claude_screen()), Some(Dialog { no: '3' }));
    let two = lines(&["Do you want to make this edit to search.ts?", "❯ 1. Yes", "  2. No, and tell Claude what to do differently (esc)"]);
    assert_eq!(claude_dialog(&two), Some(Dialog { no: '2' }));
    let glued = lines(&["Doyouwanttoproceed?", "❯1.Yes", "2.Yes,anddon'taskagain", "3.No,andtellClaudewhattododifferently(esc)"]);
    assert_eq!(claude_dialog(&glued), Some(Dialog { no: '3' }), "the host sometimes drops the spaces");
    let mut moved = claude_screen();
    moved[7] = "│   1. Yes                                     │".into();
    moved[8] = "│ ❯ 2. Yes, and don't ask again for npm test commands │".into();
    assert_eq!(claude_dialog(&moved), None, "the cursor is not on «1. Yes»: Enter would not mean yes");
    let mut no_esc = claude_screen();
    no_esc[9] = "│   3. No, and tell Claude what to do differently │".into();
    assert_eq!(claude_dialog(&no_esc), None, "a «No» that does not say it takes Esc");
    for other in [
        lines(&["run_command: rm -rf dist", "  Allow once", "  Allow always", "  Deny"]),
        lines(&["Delete 3 files? [y/n]"]),
        lines(&["Quick safety check: Is this a project you created or one you trust?", "❯ 1. Yes, I trust this folder", "  2. No, exit", "Enter to confirm · Esc to cancel"]),
        Vec::new(),
    ] {
        assert_eq!(claude_dialog(&other), None, "{other:?}");
    }
    let mut answered = claude_screen();
    answered.extend((0..25).map(|n| format!("● Write(f{n}.ts)")));
    assert_eq!(claude_dialog(&answered), None, "a dialog already answered scrolls up: only the screen's end counts");
}

#[test]
fn a_permission_key_writes_exactly_its_answer_while_the_question_is_still_on_screen() {
    let item = permission_item(true, None);
    let seen = claude_screen();
    let yes = FakeTerminal::showing(seen.clone());
    assert_eq!(answer_permission(&yes, &item, Some(&seen), '1'), Sent::Answered("respondiste: sí"));
    assert_eq!(*yes.writes.borrow(), [b"\r".to_vec()], "Enter, with the cursor on «1. Yes»");
    let no = FakeTerminal::showing(seen.clone());
    assert_eq!(answer_permission(&no, &item, Some(&seen), '3'), Sent::Answered("respondiste: no"));
    assert_eq!(*no.writes.borrow(), [b"\x1b".to_vec()], "Esc, as the «No» row says");
}

#[test]
fn a_permission_key_writes_nothing_and_opens_the_terminal_when_the_screen_changed() {
    let item = permission_item(true, None);
    let seen = claude_screen();
    // The program moved on between the sheet's read and the key: the host refuses, under its lock.
    let mut now = seen.clone();
    now.push("● Bash(npm test) · respondida en su terminal".into());
    let changed = FakeTerminal::showing(now);
    assert_eq!(answer_permission(&changed, &item, Some(&seen), '1'), Sent::Open(SCREEN_CHANGED));
    assert!(changed.writes.borrow().is_empty());
    assert_eq!(changed.calls.get(), 1);
    // A host built before the check cannot promise it: nothing is written either.
    let outdated = FakeTerminal { outdated: true, ..FakeTerminal::showing(seen.clone()) };
    assert_eq!(answer_permission(&outdated, &item, Some(&seen), '1'), Sent::Open(CANNOT_CHECK));
    assert!(outdated.writes.borrow().is_empty());
}

#[test]
fn without_claude_codes_dialog_on_a_hosted_screen_the_key_opens_the_terminal_and_asks_the_host_nothing() {
    let seen = claude_screen();
    let never = |item: &Item, seen: Option<&[String]>, key: char| {
        let terminal = FakeTerminal::showing(claude_screen());
        let sent = answer_permission(&terminal, item, seen, key);
        assert_eq!(terminal.calls.get(), 0, "the host is never asked");
        sent
    };
    let claude = permission_item(true, None);
    assert_eq!(never(&claude, Some(&seen), '2'), Sent::Open(ANSWER_THERE), "«Yes, and don't ask again» is answered in its terminal");
    assert_eq!(never(&claude, Some(&seen), 's'), Sent::Open(ANSWER_THERE));
    assert_eq!(never(&claude, None, '1'), Sent::Open(ANSWER_THERE), "a screen not read yet");
    let allow = lines(&["run_command: rm -rf dist", "  Allow once", "  Deny"]);
    assert_eq!(never(&claude, Some(&allow), '1'), Sent::Open(ANSWER_THERE), "another format");
    let gentle = permission_item(true, Some("gentle-shell"));
    assert_eq!(never(&gentle, Some(&seen), '1'), Sent::Open(ANSWER_THERE), "Gentle Shell draws Claude's words but is another program");
    let observed = permission_item(false, None);
    assert_eq!(never(&observed, Some(&seen), '1'), Sent::Open(ANSWER_THERE), "a session Aether only observes is only opened");
    assert!(choices(&observed, Some(&seen)).is_empty() && choices(&gentle, Some(&seen)).is_empty());
}

#[test]
fn each_need_offers_its_answers_and_the_ones_that_act_go_through_aether() {
    let keys = |choices: Vec<Choice>| choices.into_iter().map(|c| (c.key, c.label, c.answer)).collect::<Vec<_>>();
    assert_eq!(keys(choices(&permission_item(true, None), Some(&claude_screen()))), [
        ('1', "Sí".to_owned(), Answer::Keys(b"\r")),
        ('3', "No".to_owned(), Answer::Keys(b"\x1b")),
    ]);
    let rows = [row("err", 0, "error")];
    let host = [hosted("h1", "err", false)];
    let failed = items(&sources(&rows, &[event("err", EventKind::Error, NOW - 60_000)], &host, &[], &[], None)).remove(0);
    assert_eq!(keys(choices(&failed, None)), [('R', "reiniciar donde quedó".to_owned(), Answer::Command("restart t-h1".into()))]);
    let observed = items(&sources(&rows, &[event("err", EventKind::Error, NOW - 60_000)], &[], &[], &[], None)).remove(0);
    assert!(choices(&observed, None).is_empty(), "only a terminal Aether hosts is restarted from here");
    let question = items(&sources(&[], &[], &[], &[], &[], Some(asked()))).remove(0);
    assert_eq!(keys(choices(&question, None)), [('s', "sí".to_owned(), Answer::Chat("sí")), ('n', "no".to_owned(), Answer::Chat("no"))]);
    let danger = items(&sources(&[], &[], &[], &[], &[], Some(Asked { danger: true, ..asked() }))).remove(0);
    assert_eq!(keys(choices(&danger, None)), [('n', "no".to_owned(), Answer::Chat("no"))], "the danger phrase is typed in the chat");
    let mission = items(&sources(&[], &[], &[], &[note("m1", "", MissionOutcome::Ready(ready()))], &[], None)).remove(0);
    assert_eq!(keys(choices(&mission, None)), [('\r', "integrar en main".to_owned(), Answer::Command("merge busqueda".into()))]);
    let quota = items(&sources(&[], &[], &[], &[], &[low(3)], None)).remove(0);
    assert!(choices(&quota, None).is_empty());
}

#[test]
fn an_answer_moves_on_by_itself_stays_answered_after_closing_and_u_cannot_take_it_back() {
    let (mut inbox, entries) = opened(three());
    assert!(inbox.answered(&entries, "respondiste: sí"));
    let entries = inbox.entries(three());
    assert_eq!(entries[0].done.as_deref(), Some("respondiste: sí"));
    assert_eq!(inbox.selected(&entries), Some(1), "on to the next pending one");
    assert!(!inbox.apply(Tray::Undo, &entries), "an answer has left Aether");
    assert!(!inbox.answered(&entries[..1], "otra vez"), "the selected one is pending; a done one is not answered twice");
    inbox.close();
    inbox.open(three());
    assert_eq!(inbox.entries(three()).len(), 2, "gone once the sheet closed");
}

#[test]
fn the_answers_are_drawn_under_the_preview_the_first_one_lit() {
    let item = permission_item(true, None);
    let (inbox, entries) = opened(vec![item]);
    let screen = claude_screen();
    let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
    terminal.draw(|f| render(f, &inbox, &entries, Some(&screen), NOW)).unwrap();
    let buf = terminal.backend().buffer();
    let text: Vec<String> = (0..44).map(|y| (0..140).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect();
    let yes = text.iter().position(|l| l.contains(" 1  Sí")).expect("the yes row");
    assert!(text[yes + 1].contains(" 3  No"), "{}", text.join("\n"));
    let x = text[yes].find(" 1 ").map(|at| text[yes][..at].chars().count() as u16).unwrap();
    assert_eq!(buf[(x + 1, yes as u16)].bg, theme::FOCUS, "the first answer is lit");
    assert_eq!(buf[(x + 1, yes as u16 + 1)].bg, theme::PILL_BG);
    let other = lines(&["run_command: rm -rf dist", "  Allow once", "  Deny"]);
    let text = drawn(&inbox, &entries, Some(&other), 140, 44);
    assert!(text.contains("Este formato se responde en su terminal: o la abre.") && !text.contains(" 1  Sí"), "{text}");
}

#[test]
fn quota_windows_under_the_low_share_are_the_huds_lows() {
    use crate::usage::{PlanUsage, UsageWindow};
    let window = |label: &str, used: f64, mins: u64| UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + 60_000) };
    let usage = [PlanUsage { agent: Agent::Codex, plan: Some("Plus".into()), windows: vec![window("5 hours", 97.0, 300), window("Weekly", 50.0, 10_080)], updated_ms: NOW, source: Default::default() }];
    let hud = super::super::hud::hud_model("Observador conectado", &usage, None, NOW);
    assert_eq!(hud.lows(), [Low { agent: "codex", provider: "Codex", window: "5h".into(), left: 3, resets_at: Some(NOW + 60_000) }]);
}

#[test]
fn a_session_whose_turn_ended_asking_is_listed_with_its_question() {
    let mut answer = event("q", EventKind::Message, NOW - 60_000);
    answer.asks = true;
    answer.text = Some("¿Publico la versión 2.0?".into());
    let mut question = event("t", EventKind::ToolStart, NOW - 30_000);
    question.tool = Some("AskUserQuestion".into());
    question.detail = Some("¿Qué base de datos uso?".into());
    let mut quiet = event("c", EventKind::Message, NOW - 10_000);
    quiet.asks = true;
    quiet.detail = Some("24 characters".into());
    let rows = [row("q", 0, "waiting-answer"), row("t", 0, "waiting-answer"), row("c", 0, "waiting-answer")];
    let events = [answer, question, quiet];
    let found = items(&sources(&rows, &events, &[], &[], &[], None));
    let asked: Vec<Option<&str>> = found.iter().map(|i| match &i.need { Need::Asks { what } => what.as_deref(), _ => panic!("{:?}", i.need) }).collect();
    assert_eq!(asked, vec![Some("¿Publico la versión 2.0?"), Some("¿Qué base de datos uso?"), None], "with capture off the length is not the question");
    assert!(found.iter().all(|i| i.id.starts_with("ask:") && i.need.line() == "te pregunta"));
}
