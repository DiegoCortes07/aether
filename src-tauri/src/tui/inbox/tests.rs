use super::*;
use crate::model::Agent;
use crossterm::event::{KeyEventKind, KeyEventState, MouseButton};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const NOW: u64 = 10_000_000_000;

fn row(id: &str, depth: usize, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: "claude".into(), source: None, project: Some("c:/work/rutas".into()), model: Some("claude-opus".into()),
        state, word: radar::state_word(state), age_ms: 1_000, open_tools: 0, role: None, unread: false, alias: None, done: false,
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
    for code in [KeyCode::Char('q'), KeyCode::Char('i'), KeyCode::Enter, KeyCode::Char('!')] {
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
    for words in ["Bandeja  3 te esperan", "pide permiso · npm test", "3 min", "Quiere ejecutar", " npm test   en c:/work/rutas", "Do you want to proceed?", "pregunta · git branch -D feat/old", "cuota 5h · queda 3 %", "j k moverte    o abrir su terminal    x descartar", "Esc cerrar"] {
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
fn on_a_narrow_screen_the_sheet_is_the_whole_screen_with_the_preview_under_the_list() {
    let (inbox, entries) = opened(three());
    let text = drawn(&inbox, &entries, None, 70, 30);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with('╭'), "the sheet starts at the top-left corner\n{text}");
    let list = lines.iter().position(|l| l.contains("pide permiso")).unwrap();
    let preview = lines.iter().position(|l| l.contains("Quiere ejecutar")).unwrap();
    assert!(preview > list, "{text}");
}

#[test]
fn quota_windows_under_the_low_share_are_the_huds_lows() {
    use crate::usage::{PlanUsage, UsageWindow};
    let window = |label: &str, used: f64, mins: u64| UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + 60_000) };
    let usage = [PlanUsage { agent: Agent::Codex, plan: Some("Plus".into()), windows: vec![window("5 hours", 97.0, 300), window("Weekly", 50.0, 10_080)], updated_ms: NOW, source: Default::default() }];
    let hud = super::super::hud::hud_model("Observador conectado", &usage, None, NOW);
    assert_eq!(hud.lows(), [Low { agent: "codex", provider: "Codex", window: "5h".into(), left: 3, resets_at: Some(NOW + 60_000) }]);
}
