use super::*;
use crate::assistant::{session_rows, LIVE_WINDOW_MS};
use crate::model::{Agent, AgentEvent, Kind};
use crate::tui::keys::{Action, Dir, State};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

const NOW: u64 = 10_000_000_000;

fn ev(session: &str, kind: Kind, ts: u64) -> AgentEvent {
    AgentEvent::new(Agent::Claude, session, ts, kind)
}
fn with_project(mut e: AgentEvent, project: &str) -> AgentEvent {
    e.project = Some(project.to_string());
    e
}
fn child(mut e: AgentEvent, parent: &str) -> AgentEvent {
    e.parent_session_id = Some(parent.to_string());
    e
}
fn tool(session: &str, kind: Kind, ts: u64, call: &str) -> AgentEvent {
    let mut e = ev(session, kind, ts);
    e.tool = Some("Bash".into());
    e.call_id = Some(call.into());
    e
}
fn lines(r: &Radar) -> Vec<String> {
    r.rows.iter().map(RadarRow::line).collect()
}

// ---------- radar ----------

#[test]
fn leaving_a_cloud_view_does_not_end_the_remote_agent() {
    let id = "cloud-0123456789abcdef0123456789abcdef";
    let mut remote = ev(id, Kind::Message, NOW);
    remote.source = Some("cloud:Claude@nube".into());
    let mut board = radar(&[remote], NOW, Coverage::Live);
    let before = board.rows[0].state;
    let mut host = crate::terminal::protocol::SessionInfo {
        id: "host".into(), program: "cloud".into(), title: "Claude @nube".into(), cwd: "/app".into(),
        linked_session_id: Some(id.into()), started_ms: NOW, alive: false,
        exit_code: Some(255), idle_ms: None, agents: Vec::new(),
    };
    reconcile_hosted(&mut board, &[host.clone()], NOW);
    assert_eq!(board.rows[0].state, before);
    let mut empty = radar(&[], NOW, Coverage::Live);
    host.alive = true;
    reconcile_hosted(&mut empty, &[host], NOW);
    assert_eq!(empty.rows[0].agent, "Claude @nube");
    assert_eq!(empty.rows[0].cloud_profile, Some("claude"));
}

#[test]
fn only_cloud_runs_show_the_machine_and_keep_their_link_id() {
    let id = "cloud-0123456789abcdef0123456789abcdef";
    let mut remote = ev(id, Kind::Message, NOW);
    remote.source = Some("cloud:Claude@nube".into());
    let mut local = remote.clone();
    local.session_id = "local".into();
    let board = radar(&[remote, local], NOW, Coverage::Live);
    let row = board.rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(row.agent, "Claude @nube");
    assert_eq!(row.cloud_profile, Some("claude"));
    let local = board.rows.iter().find(|r| r.id == "local").unwrap();
    assert_eq!(local.agent, "claude");
    assert_eq!(local.cloud_profile, None);
}

#[test]
fn cloud_portraits_follow_the_run_profile_not_the_underlying_provider() {
    let id = "cloud-0123456789abcdef0123456789abcdef";
    for profile in aether_run::agent::profiles() {
        let name = aether_run::agent::profile_name(profile).unwrap();
        let mut event = AgentEvent::new(Agent::Codex, id, NOW, Kind::Message);
        event.source = Some(format!("cloud:{name}@vm-2"));
        let board = radar(&[event], NOW, Coverage::Live);
        assert_eq!(board.rows[0].cloud_profile, Some(profile));
        assert_eq!(board.rows[0].agent, format!("{name} @vm-2"));
    }
    for source in ["cloud:Claude@bad host", "cloud:Unknown@vm", "gentle-shell"] {
        let mut event = ev(id, Kind::Message, NOW);
        event.source = Some(source.into());
        assert_eq!(radar(&[event], NOW, Coverage::Live).rows[0].cloud_profile, None);
    }
}

#[test]
fn only_a_canonical_cloud_row_identifies_a_remote_terminal() {
    let run = "0123456789abcdef0123456789abcdef";
    let id = format!("cloud-{run}");
    for agent in ["Codex", "Claude", "Antigravity", "OpenCode", "Gentle Shell"] {
        let source = format!("cloud:{agent}@nube-2");
        assert_eq!(cloud_identity(&id, &source), Some((run, agent, "nube-2")));
    }
    for source in ["OpenCode@nube-2", "cloud:Other@nube-2", "cloud:OpenCode@", "cloud:OpenCode@nube/2"] {
        assert!(cloud_identity(&id, source).is_none());
    }
    for other in ["local", "cloud-01234567", "cloud-0123456789ABCDEF0123456789ABCDEF"] {
        assert!(cloud_identity(other, "cloud:OpenCode@nube-2").is_none());
    }
}

#[test]
fn a_session_is_one_exact_line_with_agent_project_word_age_and_open_tools() {
    let events = vec![
        with_project(ev("s1", Kind::Prompt, NOW - 200_000), "C:\\work\\agent-radar"),
        tool("s1", Kind::ToolStart, NOW - 125_000, "c1"),
        tool("s1", Kind::ToolStart, NOW - 120_000, "c2"),
    ];
    let r = radar(&events, NOW, Coverage::Live);
    assert!(!r.incomplete);
    assert_eq!(lines(&r), vec!["claude · agent-radar · ejecutando herramienta · 2 min · 2 herramientas abiertas".to_string()]);
}

#[test]
fn one_open_tool_is_singular_and_none_prints_no_count() {
    let one = vec![with_project(ev("s1", Kind::Prompt, NOW - 5_000), "p"), tool("s1", Kind::ToolStart, NOW - 4_000, "c")];
    assert_eq!(lines(&radar(&one, NOW, Coverage::Live)), vec!["claude · p · ejecutando herramienta · <1 min · 1 herramienta abierta".to_string()]);
    let none = vec![with_project(ev("s1", Kind::Prompt, NOW - 5_000), "p")];
    assert_eq!(lines(&radar(&none, NOW, Coverage::Live)), vec!["claude · p · trabajando · <1 min".to_string()]);
}

#[test]
fn a_session_without_a_project_says_so_and_ages_read_hours() {
    let events = vec![ev("s1", Kind::Prompt, NOW - (65 * 60_000))];
    assert_eq!(lines(&radar(&events, NOW, Coverage::Live)), vec!["claude · sin proyecto · trabajando · 1 h 05 min".to_string()]);
}

#[test]
fn every_session_rows_state_has_its_fixed_spanish_word() {
    // Source of the wording: aether.rs:213 (private closure for a sentence), shortened for a column.
    for (state, word) in [
        ("working", "trabajando"),
        ("running-tool", "ejecutando herramienta"),
        ("waiting-permission", "esperando permiso"),
        ("idle", "en reposo"),
        ("error", "con error"),
        ("ended", "terminada"),
    ] {
        assert_eq!(state_word(state), word, "{state}");
    }
    for unknown in ["", "paused", "WORKING", "__proto__"] {
        assert_eq!(state_word(unknown), "estado desconocido", "{unknown}");
    }
}

#[test]
fn each_event_sequence_reaches_the_state_word_of_its_session_rows_state() {
    let cases: Vec<(&str, Vec<AgentEvent>)> = vec![
        ("working", vec![ev("s", Kind::Prompt, NOW - 1000)]),
        ("running-tool", vec![tool("s", Kind::ToolStart, NOW - 1000, "c")]),
        ("waiting-permission", vec![ev("s", Kind::PermissionRequest, NOW - 1000)]),
        ("idle", vec![ev("s", Kind::Prompt, NOW - 2000), ev("s", Kind::TurnEnd, NOW - 1000)]),
        ("error", vec![ev("s", Kind::Error, NOW - 1000)]),
    ];
    for (state, events) in cases {
        let rows = session_rows(&events);
        assert_eq!(rows[0].state, state);
        assert_eq!(radar(&events, NOW, Coverage::Live).rows[0].word, state_word(state), "{state}");
    }
}

#[test]
fn a_session_outside_the_live_window_or_ended_is_not_listed_exactly_like_the_callers() {
    // Callers (assistant.rs global_overview/live_digest): `!ended && now - last_ts <= LIVE_WINDOW_MS`.
    let edge = vec![ev("in", Kind::Prompt, NOW - LIVE_WINDOW_MS)];
    assert_eq!(radar(&edge, NOW, Coverage::Live).rows.len(), 1, "exactly at the window is live");
    let past = vec![ev("out", Kind::Prompt, NOW - LIVE_WINDOW_MS - 1)];
    assert!(radar(&past, NOW, Coverage::Live).rows.is_empty(), "one ms past the window is not");
    let ended = vec![ev("e", Kind::Prompt, NOW - 2000), ev("e", Kind::SessionEnd, NOW - 1000)];
    assert!(radar(&ended, NOW, Coverage::Live).rows.is_empty());
    let future = vec![ev("f", Kind::Prompt, NOW + 5_000)];
    assert_eq!(radar(&future, NOW, Coverage::Live).rows.len(), 1, "clock skew saturates to age 0");
}

#[test]
fn rows_come_newest_first_as_session_rows_orders_them() {
    let events = vec![ev("old", Kind::Prompt, NOW - 9000), ev("new", Kind::Prompt, NOW - 1000), ev("mid", Kind::Prompt, NOW - 5000)];
    let ids: Vec<_> = radar(&events, NOW, Coverage::Live).rows.into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["new", "mid", "old"]);
}

#[test]
fn subagents_sit_indented_under_their_parent_even_when_newer() {
    let events = vec![
        ev("main", Kind::Prompt, NOW - 9000),
        ev("other", Kind::Prompt, NOW - 5000),
        child(ev("sub", Kind::Prompt, NOW - 1000), "main"),
        child(ev("subsub", Kind::Prompt, NOW - 500), "sub"),
    ];
    let r = radar(&events, NOW, Coverage::Live);
    let order: Vec<_> = r.rows.iter().map(|x| (x.id.as_str(), x.depth)).collect();
    assert_eq!(order, [("other", 0), ("main", 0), ("sub", 1), ("subsub", 2)]);
    assert!(r.rows[2].line().starts_with("  claude"));
    assert!(r.rows[3].line().starts_with("    claude"));
}

#[test]
fn a_subagent_whose_parent_is_not_listed_is_top_level_and_cycles_do_not_hide_rows() {
    let orphan = vec![child(ev("sub", Kind::Prompt, NOW - 1000), "gone")];
    assert_eq!(radar(&orphan, NOW, Coverage::Live).rows[0].depth, 0);
    let cycle = vec![child(ev("a", Kind::Prompt, NOW - 2000), "b"), child(ev("b", Kind::Prompt, NOW - 1000), "a"), child(ev("c", Kind::Prompt, NOW - 3000), "c")];
    let r = radar(&cycle, NOW, Coverage::Live);
    let mut ids: Vec<_> = r.rows.iter().map(|x| x.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["a", "b", "c"], "every session stays visible");
}

#[test]
fn empty_reads_sin_lectura_and_a_non_live_mirror_says_data_may_be_incomplete() {
    let r = radar(&[], NOW, Coverage::Live);
    assert!(r.rows.is_empty() && !r.incomplete);
    assert_eq!(r.header(), None);
    let r = radar(&[], NOW, Coverage::Incomplete);
    assert!(r.rows.is_empty() && r.incomplete);
    assert_eq!(r.header().as_deref(), Some("datos posiblemente incompletos: el observador no está en vivo"));
    let r = radar(&[ev("s", Kind::Prompt, NOW)], NOW, Coverage::Incomplete);
    assert_eq!(r.header().as_deref(), Some("datos posiblemente incompletos: el observador no está en vivo"));
    assert_eq!(r.rows.len(), 1);
}

#[test]
fn text_from_the_mirror_cannot_inject_control_characters_into_a_line() {
    let events = vec![with_project(ev("s", Kind::Prompt, NOW), "C:\\x\\evil\u{1b}[2J\nname")];
    let line = radar(&events, NOW, Coverage::Live).rows[0].line();
    assert!(!line.chars().any(char::is_control), "{line:?}");
}

#[test]
fn random_sequences_never_disagree_with_session_rows() {
    // No second interpretation: for every listed session the word is the table entry of session_rows' own state.
    let kinds = [
        Kind::SessionStart, Kind::Prompt, Kind::ModelCall, Kind::Message, Kind::Observation, Kind::ToolStart, Kind::ToolEnd,
        Kind::SubagentStart, Kind::SubagentEnd, Kind::PermissionRequest, Kind::TurnEnd, Kind::Error, Kind::SessionEnd, Kind::Reasoning,
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..300 {
        let count = next(40);
        let events: Vec<AgentEvent> = (0..count)
            .map(|i| {
                let mut e = ev(&format!("s{}", next(4)), kinds[next(kinds.len())], NOW - 100_000 + i as u64 * 10);
                e.call_id = Some(format!("c{}", next(3)));
                e
            })
            .collect();
        // The radar lists the sub-agents inside a session as rows of their own (`session_rows_with_actors`).
        let rows = crate::assistant::session_rows_with_actors(&events);
        let listed = radar(&events, NOW, Coverage::Live);
        for r in &listed.rows {
            let source = rows.iter().find(|x| x.id == r.id).unwrap();
            assert_eq!(r.state, source.state);
            assert_eq!(r.word, state_word(source.state));
            assert_eq!(r.open_tools, source.open_tools.len());
        }
        let expected = rows.iter().filter(|x| !x.ended && NOW.saturating_sub(x.last_ts) <= LIVE_WINDOW_MS).count();
        assert_eq!(listed.rows.len(), expected);
    }
}

#[test]
fn t2_lineage_renders_child_under_idle_parent_after_pi_shutdown() {
    use crate::tui::{render_board_chat, Board, Mirror};
    use ratatui::{backend::TestBackend, Terminal};

    let project = "C:/fixture/lineage-project";
    let mut kid = child(AgentEvent::new(Agent::Agy, "gem-child", NOW - 1_000, Kind::Prompt), "pi-parent");
    kid.source = Some("gentle-shell".into());
    kid.actor = Some("gem-worker".into());
    let mut events = vec![
        with_project(ev("pi-parent", Kind::Prompt, NOW - 180_000), project),
        ev("pi-parent", Kind::TurnEnd, NOW - 120_000),
        kid,
    ];
    let render = |events: &[AgentEvent]| {
        let mut board = Board::default();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events.to_vec()) }), NOW);
        let mut term = Terminal::new(TestBackend::new(200, 42)).unwrap();
        term.draw(|f| render_board_chat(f, &State::default(), None, board.content(), &Default::default(), None)).unwrap();
        let buf = term.backend().buffer();
        (0..42).map(|y| (0..200).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
    };
    let live = render(&events);
    assert!(live.contains("lineage-project") && live.contains("gem-worker") && live.contains("en reposo"), "{live}");

    // The observer shutdown frame need not repeat the parent link carried by the tailed session.
    let frame = crate::pi_live::parse(&serde_json::json!({
        "schema":"aether.pi-live/v1", "observerId":"fixture", "sessionId":"gem-child", "cwd":project,
        "streamId":"session", "sequence":1, "kind":"session", "phase":"shutdown", "text":"", "truncated":false
    }).to_string()).unwrap();
    let shutdown = crate::pi_live::to_event(&frame, Agent::Agy, NOW).unwrap();
    assert_eq!(shutdown.kind, Kind::SessionEnd);
    assert!(shutdown.parent_session_id.is_none() && shutdown.status.is_none());
    events.push(shutdown);
    let ended = render(&events);
    assert!(ended.contains("lineage-project") && ended.contains("gem-worker") && ended.contains("sin resultado"), "{ended}");
    let rows = radar(&events, NOW, Coverage::Live);
    assert!(!rows.rows.iter().any(|row| row.id == "gem-child"), "the ended child is no longer a live radar row");
}

// ---------- selection ----------

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_first_row_is_selected_once_there_are_rows() {
    let mut s = Selection::default();
    s.reconcile(&ids(&[]));
    assert_eq!(s.selected(), None);
    s.reconcile(&ids(&["a", "b"]));
    assert_eq!(s.selected(), Some("a"));
}

#[test]
fn moves_are_clamped_at_both_ends() {
    let rows = ids(&["a", "b", "c"]);
    let mut s = Selection::default();
    s.reconcile(&rows);
    s.step(Dir::Up, &rows);
    assert_eq!(s.selected(), Some("a"));
    for _ in 0..5 {
        s.step(Dir::Down, &rows);
    }
    assert_eq!(s.selected(), Some("c"));
    s.step(Dir::Up, &rows);
    assert_eq!(s.selected(), Some("b"));
}

#[test]
fn the_selection_follows_its_session_id_when_rows_reorder() {
    let mut s = Selection::default();
    s.reconcile(&ids(&["a", "b", "c"]));
    s.step(Dir::Down, &ids(&["a", "b", "c"]));
    s.reconcile(&ids(&["c", "x", "b", "a"]));
    assert_eq!(s.selected(), Some("b"));
    s.step(Dir::Down, &ids(&["c", "x", "b", "a"]));
    assert_eq!(s.selected(), Some("a"));
}

#[test]
fn a_vanished_selection_falls_to_the_row_at_its_old_position_clamped() {
    let mut s = Selection::default();
    let all = ids(&["a", "b", "c", "d"]);
    s.reconcile(&all);
    s.step(Dir::Down, &all);
    s.step(Dir::Down, &all); // c, index 2
    s.reconcile(&ids(&["a", "b", "d"]));
    assert_eq!(s.selected(), Some("d"), "the neighbour that took its place");
    s.reconcile(&ids(&["a"]));
    assert_eq!(s.selected(), Some("a"), "clamped to the last row");
    s.reconcile(&ids(&[]));
    assert_eq!(s.selected(), None);
    s.reconcile(&ids(&["z"]));
    assert_eq!(s.selected(), Some("z"));
}

#[test]
fn enter_on_a_session_changes_nothing_and_the_selection_keeps_following_the_moves() {
    let rows = ids(&["a", "b"]);
    let mut s = Selection::default();
    s.reconcile(&rows);
    s.step(Dir::Down, &rows);
    assert_eq!(s.selected(), Some("b"));
    assert!(s.apply(&Action::Select, &rows), "Enter is still a selection action (the caller redraws)");
    assert_eq!((s.selected(), s.index()), (Some("b"), Some(1)), "Enter selects nothing new");
    s.step(Dir::Up, &rows);
    assert_eq!(s.selected(), Some("a"), "no pin: the selection moves on");
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Press)
}

#[test]
fn navigation_keys_move_but_typing_j_and_k_in_the_input_never_does() {
    let rows = ids(&["a", "b", "c"]);
    let mut keys = State::default();
    let mut s = Selection::default();
    s.reconcile(&rows);
    let apply = |s: &mut Selection, action: &Action| s.apply(action, &rows);
    assert!(apply(&mut s, &keys.handle(press(KeyCode::Char('j')))));
    assert_eq!(s.selected(), Some("b"));
    assert!(apply(&mut s, &keys.handle(press(KeyCode::Down))));
    assert_eq!(s.selected(), Some("c"));
    assert!(apply(&mut s, &keys.handle(press(KeyCode::Char('k')))));
    assert_eq!(s.selected(), Some("b"));
    assert!(apply(&mut s, &keys.handle(press(KeyCode::Enter))));
    // Focus the input: every key is text, never a selection change.
    keys.handle(press(KeyCode::Char('i')));
    for code in [KeyCode::Char('j'), KeyCode::Char('k'), KeyCode::Down, KeyCode::Up, KeyCode::Enter, KeyCode::Char('j')] {
        let action = keys.handle(press(code));
        assert!(!apply(&mut s, &action), "{code:?} -> {action:?}");
    }
    assert_eq!(s.selected(), Some("b"));
}

// ---------- detail ----------

fn detail_of(events: &[AgentEvent], id: &str, coverage: Coverage) -> Vec<String> {
    let rows = session_rows(events);
    detail(&rows, id, NOW, coverage, 0).expect("row exists")
}

#[test]
fn detail_lists_the_facts_of_the_selected_session() {
    let mut start = with_project(ev("s", Kind::Prompt, NOW - 3_600_000), "C:\\work\\agent-radar");
    start.model = Some("claude-opus".into());
    start.effort = Some("high".into());
    let events = vec![start, tool("s", Kind::ToolStart, NOW - 60_000, "c")];
    let d = detail_of(&events, "s", Coverage::Live);
    let text = d.join("\n");
    for expected in [
        "agente: claude",
        "proyecto: agent-radar",
        "modelo: claude-opus · esfuerzo high",
        "inicio: 1970-04-26 16:46:40",
        "última actividad: 1970-04-26 17:45:40 (hace 1 min)",
        "estado: ejecutando herramienta",
        "terminada: no",
        "herramientas abiertas: 1 — Bash",
        "observación: en vivo",
        "motivo: en curso",
    ] {
        assert!(d.iter().any(|l| l == expected), "missing {expected:?} in\n{text}");
    }
}

#[test]
fn detail_without_data_says_sin_lectura_never_an_invented_value() {
    let d = detail_of(&[ev("s", Kind::Prompt, NOW)], "s", Coverage::Live);
    assert!(d.contains(&"modelo: sin lectura".to_string()), "{d:?}");
    assert!(d.contains(&"proyecto: sin proyecto".to_string()));
    assert!(d.contains(&"herramientas abiertas: 0".to_string()));
    assert!(detail(&session_rows(&[]), "nope", NOW, Coverage::Live, 0).is_none());
}

#[test]
fn an_ended_session_is_reported_as_observed_ended_not_as_success_or_loss() {
    let events = vec![ev("s", Kind::Prompt, NOW - 2000), ev("s", Kind::SessionEnd, NOW - 1000)];
    let d = detail_of(&events, "s", Coverage::Live);
    assert!(d.contains(&"estado: terminada".to_string()));
    assert!(d.contains(&"terminada: sí".to_string()));
    assert!(d.contains(&"motivo: terminó: fin de sesión observado".to_string()), "{d:?}");
}

#[test]
fn an_error_is_reported_as_a_failure() {
    let d = detail_of(&[ev("s", Kind::Error, NOW - 1000)], "s", Coverage::Live);
    assert!(d.contains(&"motivo: falló: error observado".to_string()), "{d:?}");
}

#[test]
fn a_finished_turn_is_reported_as_completed_and_observed() {
    let events = vec![ev("s", Kind::Prompt, NOW - 2000), ev("s", Kind::TurnEnd, NOW - 1000)];
    let d = detail_of(&events, "s", Coverage::Live);
    assert!(d.contains(&"motivo: turno completado (observado)".to_string()), "{d:?}");
}

#[test]
fn a_lost_observation_is_its_own_reason_and_never_an_ending() {
    let d = detail_of(&[ev("s", Kind::Prompt, NOW - 1000)], "s", Coverage::Incomplete);
    assert!(d.contains(&"observación: no en vivo, datos posiblemente incompletos".to_string()), "{d:?}");
    assert!(d.contains(&"motivo: observación perdida: no se puede confirmar si sigue activa".to_string()), "{d:?}");
    assert!(!d.iter().any(|l| l.contains("terminó")));
    // What was observed before the loss stays what it was.
    let ended = detail_of(&[ev("s", Kind::SessionEnd, NOW - 1000)], "s", Coverage::Incomplete);
    assert!(ended.contains(&"motivo: terminó: fin de sesión observado".to_string()));
    assert!(ended.contains(&"observación: no en vivo, datos posiblemente incompletos".to_string()));
}

#[test]
fn a_working_session_silent_past_the_window_is_not_called_running() {
    let events = vec![ev("s", Kind::Prompt, NOW - LIVE_WINDOW_MS - 1)];
    let d = detail_of(&events, "s", Coverage::Live);
    assert!(d.contains(&"motivo: sin actividad reciente: no se sabe si terminó".to_string()), "{d:?}");
}

#[test]
fn local_clock_applies_the_utc_offset() {
    assert_eq!(local(0, 0), "1970-01-01 00:00:00");
    assert_eq!(local(0, -180), "1970-01-01 00:00:00", "never below the epoch");
    assert_eq!(local(86_400_000, -180), "1970-01-01 21:00:00");
    assert_eq!(local(0, 120), "1970-01-01 02:00:00");
}

// ---------- styled row (S19; the text of `line()` is untouched) ----------

fn plain(line: &ratatui::text::Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn the_styled_row_is_the_line_with_icon_and_state_glyph_added() {
    let mut child_ev = child(ev("kid", Kind::Prompt, NOW - 10_000), "s1");
    child_ev.project = Some("C:\\work\\agent-radar".into());
    let events = vec![
        with_project(ev("s1", Kind::Prompt, NOW - 200_000), "C:\\work\\agent-radar"),
        tool("s1", Kind::ToolStart, NOW - 125_000, "c1"),
        child_ev,
    ];
    let r = radar(&events, NOW, Coverage::Live);
    let top = &r.rows[0];
    assert_eq!(top.line(), "claude · agent-radar · ejecutando herramienta · 2 min · 1 herramienta abierta");
    assert_eq!(plain(&top.spans(false)), "  ✻ claude · agent-radar · ⚙ ejecutando herramienta · 2 min · 1 herramienta abierta");
    assert_eq!(plain(&top.spans(true)), "> ✻ claude · agent-radar · ⚙ ejecutando herramienta · 2 min · 1 herramienta abierta");
    let sub = &r.rows[1];
    assert_eq!(sub.line(), "  claude · agent-radar · trabajando · <1 min");
    assert_eq!(plain(&sub.spans(false)), "    ✻ claude · agent-radar · ● trabajando · <1 min");
}

#[test]
fn a_gentle_shell_session_wears_the_rose_and_its_source_name() {
    let mut e = ev("g", Kind::Prompt, NOW - 1_000);
    e.source = Some("gentle-shell".into());
    let r = radar(&[e], NOW, Coverage::Live);
    assert_eq!(r.rows[0].line(), "claude · sin proyecto · trabajando · <1 min");
    assert_eq!(plain(&r.rows[0].spans(false)), "  ❀ gentle-shell · sin proyecto · ● trabajando · <1 min");
}

// ---------- selection over the tree (S20): headers are lines too ----------

mod tree_selection {
    use super::*;
    use crate::tui::tree::header_id;

    fn ids() -> Vec<String> {
        vec![header_id(Some("one")), "a".into(), "b".into(), header_id(Some("two")), "c".into()]
    }

    #[test]
    fn the_first_selection_is_the_first_session_not_the_header_above_it() {
        let mut s = Selection::default();
        s.reconcile(&ids());
        assert_eq!((s.selected(), s.index()), (Some("a"), Some(1)));
    }

    #[test]
    fn j_and_k_visit_the_headers_and_the_sessions_in_display_order() {
        let ids = ids();
        let mut s = Selection::default();
        s.reconcile(&ids);
        let mut seen = vec![];
        for _ in 0..4 {
            s.step(Dir::Down, &ids);
            seen.push(s.selected().unwrap().to_string());
        }
        assert_eq!(seen, vec!["b".to_string(), header_id(Some("two")), "c".into(), "c".into()], "clamped at the end");
        s.step(Dir::Up, &ids);
        assert_eq!(s.selected(), Some(header_id(Some("two")).as_str()));
    }

    #[test]
    fn the_selection_is_stable_by_id_when_headers_appear_and_a_vanished_id_falls_to_its_neighbour() {
        let mut s = Selection::default();
        s.reconcile(&ids());
        s.step(Dir::Down, &ids()); // b at 2
        let shifted: Vec<String> = [vec![header_id(Some("zero")), "z".into()], ids()].concat();
        s.reconcile(&shifted);
        assert_eq!((s.selected(), s.index()), (Some("b"), Some(4)));
        s.reconcile(&["z".to_string(), "c".to_string()]);
        assert_eq!((s.selected(), s.index()), (Some("c"), Some(1)), "b left: the row now at its old position, clamped");
    }

    #[test]
    fn select_id_moves_the_selection_to_a_given_line() {
        let ids = ids();
        let mut s = Selection::default();
        s.reconcile(&ids);
        s.select_id(&header_id(Some("one")), &ids);
        assert_eq!((s.selected(), s.index()), (Some(header_id(Some("one")).as_str()), Some(0)));
        s.select_id("nope", &ids);
        assert_eq!(s.selected(), Some(header_id(Some("one")).as_str()), "an id that is not displayed changes nothing");
    }
}

// ---------- T20d (S27): a sub-agent that finished and rested leaves the radar by itself ----------

const REST: u64 = SUBAGENT_REST_MS;

fn listed(events: &[AgentEvent]) -> Vec<String> {
    let mut ids: Vec<String> = radar(events, NOW, Coverage::Live).rows.into_iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_subagent_that_finished_and_rested_leaves_and_a_root_session_never_does() {
    let events = vec![
        ev("main", Kind::Prompt, NOW - 1_000),
        child(ev("done", Kind::Prompt, NOW - REST - 60_000), "main"),
        child(ev("done", Kind::TurnEnd, NOW - REST - 1), "main"),
        // Idle for exactly the limit: still there. One millisecond more and it goes.
        child(ev("fresh", Kind::TurnEnd, NOW - REST), "main"),
        // A root session that rested just as long is the user's own session: it stays.
        ev("root", Kind::TurnEnd, NOW - REST - 60_000),
    ];
    assert_eq!(listed(&events), ["fresh", "main", "root"]);
    // The classification is untouched: `session_rows` still has the four sessions, so AETHER sees them all.
    assert_eq!(crate::assistant::session_rows(&events).len(), 4);
}

#[test]
fn a_subagent_that_is_doing_or_needs_something_stays_however_old() {
    let old = NOW - REST - 60_000;
    let events = vec![
        ev("main", Kind::Prompt, NOW - 1_000),
        child(ev("working", Kind::Prompt, old), "main"),
        child(ev("asking", Kind::PermissionRequest, old), "main"),
        child(ev("failed", Kind::Error, old), "main"),
    ];
    assert_eq!(listed(&events), ["asking", "failed", "main", "working"]);
}

#[test]
fn a_rested_subagent_stays_while_something_under_it_is_listed_and_a_rested_branch_leaves_whole() {
    let old = NOW - REST - 60_000;
    let branch = |leaf: Kind, leaf_ts: u64| {
        vec![
            ev("main", Kind::Prompt, NOW - 1_000),
            child(ev("mid", Kind::TurnEnd, old), "main"),
            child(ev("leaf", leaf, leaf_ts), "mid"),
        ]
    };
    // The leaf still works: its parent stays above it, at its depth, however long it rested.
    let alive = radar(&branch(Kind::Prompt, NOW - 500), NOW, Coverage::Live);
    assert_eq!(alive.rows.iter().map(|r| (r.id.as_str(), r.depth)).collect::<Vec<_>>(), [("main", 0), ("mid", 1), ("leaf", 2)]);
    // Both rested: the leaf goes, then its parent, and nothing is left without its parent.
    assert_eq!(listed(&branch(Kind::TurnEnd, old)), ["main"]);
}

#[test]
fn new_activity_brings_a_subagent_back() {
    let mut events = vec![ev("main", Kind::Prompt, NOW - 1_000), child(ev("sub", Kind::TurnEnd, NOW - REST - 60_000), "main")];
    assert_eq!(listed(&events), ["main"]);
    events.push(child(ev("sub", Kind::Prompt, NOW - 100), "main"));
    assert_eq!(listed(&events), ["main", "sub"]);
}

// ---------- hidden agents: one filter in the store, so every row builder above it agrees ----------

#[test]
fn a_hidden_agent_is_in_neither_the_radar_rows_nor_the_shared_session_rows_and_comes_back_when_shown() {
    let store = crate::store::EventStore::new(10);
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    memory.attach_hidden(&store.hidden());
    for e in [ev("a", Kind::Prompt, NOW - 3000), ev("b", Kind::Prompt, NOW - 2000), child(ev("a-sub", Kind::Prompt, NOW - 1000), "a")] { store.push(e); }
    memory.hide_agent("a", NOW).unwrap();
    let events = store.snapshot();
    let radar_ids: Vec<_> = radar(&events, NOW, Coverage::Live).rows.into_iter().map(|r| r.id).collect();
    assert_eq!(radar_ids, ["b"], "the hidden parent and its sub-agent leave the rows; the others stay");
    assert_eq!(session_rows(&events).into_iter().map(|r| r.id).collect::<Vec<_>>(), ["b"]);
    store.push(ev("a", Kind::ToolStart, NOW - 500));
    assert_eq!(radar(&store.snapshot(), NOW, Coverage::Live).rows.len(), 1, "a later event does not resurrect it");
    memory.unhide_agent("a").unwrap();
    assert_eq!(radar(&store.snapshot(), NOW, Coverage::Live).rows.len(), 3);
}

// ---------- terminal-manager S8: the radar filter ----------

fn filter_row(id: &str, depth: usize, agent: &str, project: &str, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: agent.into(), source: None, cloud_profile: None, project: Some(format!(r"C:\work\{project}")), model: None,
        state, word: state_word(state), age_ms: 0, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
    }
}

#[test]
fn the_filter_folds_case_and_spanish_accents() {
    assert_eq!(fold("Sesión ÁÉÍÓÚ Ü ñ CLAUDE"), "sesion aeiou u ñ claude");
}

#[test]
fn a_row_matches_by_agent_shown_name_model_project_state_role_or_terminal_title() {
    let mut row = filter_row("s", 0, "claude", "agent-radar", "waiting-permission");
    row.source = Some("gentle-shell".into());
    row.model = Some("claude-opus-5-5".into());
    for needle in ["claude", "gentle", "opus", "radar", "esperando", "permiso"] {
        assert!(matches(&row, needle, &[]), "{needle}");
    }
    assert!(!matches(&row, "work", &[]), "the folder name only, never the whole path");
    assert!(!matches(&row, "codex", &[]));
    assert!(matches(&row, "servidor", &["Mi servidor", "pwsh"]), "the host's title of its terminal");
    assert!(matches(&row, "pwsh", &["Mi servidor", "pwsh"]), "and its program");
    let mut sub = filter_row("k", 1, "claude", "x", "working");
    sub.role = Some("Explore".into());
    assert!(matches(&sub, "explore", &[]), "a sub-agent by its role");
    assert!(matches(&filter_row("i", 0, "codex", "x", "idle"), "reposo", &[]), "the state word");
}

#[test]
fn the_filter_keeps_whole_families_so_no_sub_agent_loses_its_star() {
    let rows = vec![
        filter_row("a", 0, "claude", "one", "working"),
        filter_row("a1", 1, "codex", "one", "working"),
        filter_row("a2", 2, "claude", "one", "idle"),
        filter_row("b", 0, "codex", "two", "idle"),
        filter_row("c", 0, "agy", "three", "error"),
        filter_row("c1", 1, "agy", "three", "working"),
    ];
    let ids = |rows: Vec<RadarRow>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(filtered(&rows, |r| matches(r, "codex", &[]))), ["a", "a1", "a2", "b"], "a sub-agent that matches keeps its star and its siblings");
    assert_eq!(ids(filtered(&rows, |r| matches(r, "three", &[]))), ["c", "c1"]);
    assert_eq!(ids(filtered(&rows, |r| matches(r, "nada", &[]))), Vec::<String>::new());
    assert_eq!(ids(filtered(&rows, |_| true)), ["a", "a1", "a2", "b", "c", "c1"], "in the radar's order");
}

// ---------- what keeps a project on the radar (tui-remodel S5) ----------

#[test]
fn a_session_keeps_its_project_while_it_is_open_or_rested_less_than_thirty_minutes() {
    // S5: «Activa = trabajando, ejecutando una herramienta, esperando tu permiso, con error sin atender, terminal alojada
    // viva, o en reposo desde hace menos de 30 min.»
    let row = |state: &'static str, age_ms: u64| RadarRow {
        id: "s".into(), depth: 0, agent: "claude".into(), source: None, cloud_profile: None, project: None, model: None, state, word: state_word(state),
        age_ms, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
    };
    let long = 5 * 60 * 60_000;
    for state in ["working", "running-tool", "waiting-permission", "error", "host-alive"] {
        assert!(keeps_project(&row(state, long)), "{state} is active whatever its age");
    }
    assert!(keeps_project(&row("idle", 0)));
    assert!(keeps_project(&row("idle", RECENT_REST_MS - 1)));
    assert!(!keeps_project(&row("idle", RECENT_REST_MS)), "thirty minutes of rest is no longer recent");
    assert_eq!(RECENT_REST_MS, 30 * 60_000);
    // A closed terminal and one the host no longer vouches for keep nothing.
    assert!(!keeps_project(&row("host-exited", 0)));
    assert!(!keeps_project(&row("host-stale", 0)));
}

// ---------- sub-agents of every harness and the new states (odd/tasks/subagents-and-attention-states.md) ----------

#[test]
fn a_claude_sub_agent_inside_its_parents_session_sits_under_it_and_leaves_when_rested() {
    let mut start = ev("s1", Kind::SubagentStart, NOW - 5_000);
    start.call_id = Some("agent-a1".into());
    let mut read = tool("s1", Kind::ToolStart, NOW - 4_000, "r1");
    read.actor_id = Some("a1".into());
    read.actor = Some("Explore".into());
    let events = vec![with_project(ev("s1", Kind::Prompt, NOW - 6_000), "/work/blog"), start.clone(), read];
    let r = radar(&events, NOW, Coverage::Live);
    let shape: Vec<(String, usize, &str)> = r.rows.iter().map(|row| (row.id.clone(), row.depth, row.state)).collect();
    assert_eq!(shape, vec![("s1".to_string(), 0, "working"), ("s1/agent-a1".to_string(), 1, "running-tool")]);
    // Its end mark rests it; ten minutes later it leaves the radar like any rested sub-agent.
    let mut end = ev("s1", Kind::SubagentEnd, NOW - SUBAGENT_REST_MS - 2_000);
    end.call_id = Some("a1".into());
    let mut old = events.clone();
    for e in &mut old { e.ts -= SUBAGENT_REST_MS; }
    old.push(end);
    assert_eq!(radar(&old, NOW, Coverage::Live).rows.len(), 1);
}

#[test]
fn a_session_asking_or_interrupted_says_so_in_words() {
    for (state, word) in [("waiting-answer", "esperando tu respuesta"), ("interrupted", "interrumpida")] {
        assert_eq!(state_word(state), word);
    }
    let mut asks = ev("s", Kind::Message, NOW - 2_000);
    asks.asks = true;
    let events = vec![ev("s", Kind::Prompt, NOW - 3_000), asks, ev("s", Kind::TurnEnd, NOW - 1_000)];
    let r = radar(&events, NOW, Coverage::Live);
    assert_eq!(r.rows[0].word, "esperando tu respuesta");
    assert!(crate::tui::tree::needs_user(&r.rows[0]), "a question needs the user");
    let facts = detail(&session_rows(&events), "s", NOW, Coverage::Live, 0).unwrap();
    assert!(facts.contains(&"motivo: el turno terminó con una pregunta para ti (observado)".to_string()), "{facts:?}");
}

#[test]
fn a_row_carries_the_name_of_its_last_open_tool_and_no_nickname_yet() {
    let tool_at = |kind: Kind, ts: u64, name: &str, call: &str| {
        let mut e = tool("s", kind, ts, call);
        e.tool = Some(name.into());
        e
    };
    let rows = |events: &[AgentEvent]| radar_rows(&session_rows(events), NOW, Coverage::Live).rows;
    let both = [tool_at(Kind::ToolStart, NOW - 3, "Read", "a"), tool_at(Kind::ToolStart, NOW - 2, "Edit", "b")];
    assert_eq!(rows(&both)[0].tool.as_deref(), Some("Edit"), "the last one opened");
    assert_eq!(rows(&both)[0].nick, None, "the board fixes nicknames, not radar_rows");
    let after = [both[0].clone(), both[1].clone(), tool_at(Kind::ToolEnd, NOW - 1, "Edit", "b")];
    assert_eq!(rows(&after)[0].tool.as_deref(), Some("Read"));
    let none = [ev("s", Kind::Prompt, NOW - 1)];
    assert_eq!(rows(&none)[0].tool, None);
}

/// cuotas-configurables-opencode-go S3: a session Gentle Agents started for a task is a sub-agent. Without its parent
/// on the radar (its task record does not name it yet) it is not drawn as an agent of its own, with no terminal; once
/// linked it nests under the original. Gentle Shell's own sessions and any other agent stay as they were.
#[test]
fn a_gentle_shell_sub_agent_without_its_parent_on_the_radar_is_not_an_agent_of_its_own() {
    let gentle = |session: &str, kind: Kind, ts: u64, actor: Option<&str>| {
        let mut e = AgentEvent::new(Agent::Codex, session, ts, kind);
        e.source = Some(crate::pi_session::SOURCE.into());
        e.actor = actor.map(str::to_owned);
        e
    };
    let ids = |events: &[AgentEvent]| radar_rows(&session_rows(events), NOW, Coverage::Live).rows.into_iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>();
    let main = gentle("main", Kind::Prompt, NOW - 3, None);
    let orphan = gentle("worker", Kind::Prompt, NOW - 2, Some("subagent"));
    let other = ev("claude-solo", Kind::Prompt, NOW - 1);
    let mut roots = ids(&[main.clone(), orphan.clone(), other.clone()]);
    roots.sort();
    assert_eq!(roots, [("claude-solo".to_owned(), 0), ("main".to_owned(), 0)], "the worker is not a root");
    let linked = child(gentle("worker", Kind::ToolStart, NOW - 1, Some("explore")), "main");
    assert_eq!(ids(&[main.clone(), orphan.clone(), linked.clone()]), [("main".to_owned(), 0), ("worker".to_owned(), 1)]);
    // Its parent gone from the radar, it does not take the parent's place either; nor does a grandchild under it.
    let grandchild = child(gentle("deeper", Kind::Prompt, NOW - 1, Some("explore")), "worker");
    assert_eq!(ids(&[orphan, linked, grandchild]), Vec::<(String, usize)>::new());
    // A Claude sub-agent that is a session of its own keeps the old rule: an unlisted parent makes it a root.
    assert_eq!(ids(&[child(ev("claude-child", Kind::Prompt, NOW - 1), "nobody")]), [("claude-child".to_owned(), 0)]);
}
