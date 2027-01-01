use super::*;
use crate::model::Agent as Program;
use crate::usage::{PlanUsage, UsageWindow};
use ratatui::backend::TestBackend;

const NOW: u64 = 10_000_000;
const MIN: u64 = 60_000;
const DESIGNS: [Interface; 3] = [Interface::Orbit, Interface::Horizon, Interface::Colony];

fn row(id: &str, agent: &str, state: &'static str, name: &str) -> radar::RadarRow {
    radar::RadarRow { id: id.into(), depth: 0, agent: agent.into(), source: None, cloud_profile: None, project: Some("aether".into()), model: None, state, word: radar::state_word(state), age_ms: 4 * MIN, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: Some(name.into()), task: None }
}

/// One agent on a mission, one that waits for the user, one that finished and one that rests. To be called with the
/// design in use: the order of the tree is the rail's.
fn content() -> Content {
    let mut end = row("end", "deepseek", "idle", "sprites");
    end.done = true;
    let rows = [row("busy", "claude", "working", "paleta"), row("ask", "codex", "waiting-permission", "auditoria"), end, row("calm", "agy", "idle", "limpieza")];
    let mut content = Content {
        tree: tree::tree(&rows, &HashSet::new()),
        stages: vec![("busy".into(), roster::Stage { reached: 3, all: 5, recovered: false, completed: false })],
        observed: true,
        phase: Some(7),
        ..Content::default()
    };
    content.travel.note(["busy", "ask"]);
    content
}

/// Claude with 62% of its window left and Codex with 10% of its own.
fn quotas() -> Quota {
    let plan = |agent, label: &str, mins: u64, used: f64| PlanUsage {
        agent,
        plan: None,
        windows: vec![UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + 30 * MIN) }],
        updated_ms: NOW,
        source: "test".into(),
    };
    quota::quota_model(&[plan(Program::Claude, "5 hours", 300, 38.0), plan(Program::Codex, "Weekly", 10_080, 90.0)], None, NOW)
}

fn paint(area: Rect, state: &State, content: &Content, input_rows: u16) -> Terminal<TestBackend> {
    paint_with_quota(area, state, content, &quotas(), input_rows)
}

fn paint_with_quota(area: Rect, state: &State, content: &Content, quota: &Quota, input_rows: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    let p = panels(area, chatting(state), input_rows).unwrap();
    terminal.draw(|frame| {
        paint_canvas(frame, area);
        render(frame, &View { area, p: &p, state, content, panel: None, quota, bar: shortcuts::BAR_ENTRADA });
    }).unwrap();
    terminal
}

fn cells(terminal: &Terminal<TestBackend>, area: Rect) -> String {
    let buf = terminal.backend().buffer();
    (area.y..area.bottom()).map(|y| (area.x..area.right()).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

fn writing() -> State {
    let mut state = State::default();
    state.focus = Focus::Input;
    state
}

#[test]
fn a_design_needs_room_and_without_it_the_board_draws_an_interface_that_fits() {
    for (design, width, height) in [(Interface::Orbit, 100, 16), (Interface::Horizon, 100, HORIZON_ROWS), (Interface::Colony, 100, COLONY_ROWS)] {
        interface::set(design);
        assert_eq!(drawn(Rect::new(0, 0, width, height)), Some(design));
        for small in [Rect::new(0, 0, width - 1, height), Rect::new(0, 0, width, height - 1)] {
            assert_eq!(drawn(small), None, "{design:?} {small:?}");
            assert_eq!(panels(small, true, 1), None);
            assert!(matches!(layout::layout_with(small, true, 1, layout::Fit::default()), Screen::Panels(_)), "{design:?} {small:?}");
        }
    }
    for other in [Interface::Rail, Interface::Classic] {
        interface::set(other);
        assert_eq!(drawn(Rect::new(0, 0, 200, 60)), None);
    }
}

#[test]
fn the_panels_of_a_design_are_on_the_screen_and_only_the_list_goes_over_the_chat() {
    for design in DESIGNS {
        interface::set(design);
        for (width, height) in [(100, 30), (120, 40), (160, 50), (240, 70)] {
            for (chat, rows) in [true, false].into_iter().flat_map(|chat| (1..=layout::INPUT_MAX_ROWS).map(move |rows| (chat, rows))) {
                let area = Rect::new(0, 0, width, height);
                let p = panels(area, chat, rows).unwrap();
                let case = format!("{design:?} {width}x{height} chat {chat} rows {rows}: {p:?}");
                assert!(layout::is_rail(&p), "{case}");
                let input_box = layout::input_box(p.input);
                for rect in [p.radar, p.quota, p.aether, input_box] {
                    assert!(rect.is_empty() || area.union(rect) == area, "{rect:?} is off the screen in {case}");
                }
                assert!(!p.aether.intersects(input_box), "{case}");
                assert!(p.aether.height >= 5, "{case}");
                assert_eq!(layout::floats(&p), !chat && design != Interface::Orbit, "{case}");
            }
        }
    }
}

#[test]
fn every_design_says_who_works_and_what_is_left_in_every_theme() {
    let area = Rect::new(0, 0, 160, 50);
    for design in DESIGNS {
        interface::set(design);
        let content = content();
        for theme in theme::theme_names() {
            assert!(theme::wear(theme));
            let screen = cells(&paint(area, &writing(), &content, 1), area);
            for word in ["paleta", "auditoria", "62%", "10%", "❯"] { assert!(screen.contains(word), "{design:?} {theme}: no {word} in\n{screen}"); }
        }
    }
}

#[test]
fn orbit_shows_the_planet_and_agent_moons_without_a_dotted_track() {
    interface::set(Interface::Orbit);
    assert!(theme::wear("alba"));
    let content = content();
    for (width, height, rows) in [(160, 36, 15), (300, 90, 22)] {
        let area = Rect::new(0, 0, width, height);
        let p = panels(area, true, 1).unwrap();
        let terminal = paint(area, &writing(), &content, 1);
        let globe = cells(&terminal, Rect { height: rows, ..p.quota });
        assert!(globe.contains('▀'), "missing planet:\n{globe}");
        assert!(globe.contains('●') && globe.contains('◆'), "missing agents:\n{globe}");
        assert!(!globe.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)), "dotted track:\n{globe}");
    }
}

/// By day the planet has a sky of its own: from the seam to the edge of the screen, and nothing is read on it.
#[test]
fn only_by_day_orbit_has_a_sky_and_it_stays_round_its_planet() {
    interface::set(Interface::Orbit);
    let content = content();
    for (width, height, below) in [(160, 36, 15), (300, 90, 22)] {
        let area = Rect::new(0, 0, width, height);
        let p = panels(area, true, 1).unwrap();
        for theme in theme::theme_names() {
            assert!(theme::wear(theme));
            let tones = theme::tones();
            let terminal = paint(area, &writing(), &content, 1);
            let buf = terminal.backend().buffer();
            let bare = |x: u16, y: u16| [theme::CANVAS, tones.bg].contains(&buf[(x, y)].bg);
            let column = p.quota;
            assert_eq!(bare(column.x + column.width / 2, column.y + 2), tones.day.is_none(), "{theme} {area:?}: over the planet");
            assert!((column.y..column.bottom()).all(|y| bare(p.aether.right(), y)), "{theme} {area:?}: the seam");
            assert!([below, below + 1].iter().all(|row| (column.x..area.right()).all(|x| bare(x, column.y + row))), "{theme} {area:?}: what is said under it");
            let hits = agents_at(area, &p, &content);
            let moon = |id: &str| {
                let (at, _) = hits.iter().find(|(_, of)| of == id).unwrap_or_else(|| panic!("{theme}: no {id} in {hits:?}"));
                &buf[(at.x, at.y)]
            };
            for (id, ink) in [("busy", theme::agent_fill("claude")), ("end", tones.fills.ok), ("ask", tones.warn)] {
                assert_eq!(moon(id).fg, ink, "{theme} {area:?}: the moon of {id}");
            }
        }
    }
}

/// What a design draws of an agent and of a quota is in the tones to draw with, which only by day are not the ones to read.
#[test]
fn horizon_and_colony_draw_in_the_livelier_tones_of_the_day() {
    // Wide enough for the bars of Horizonte.
    let area = Rect::new(0, 0, 240, 50);
    let content = content();
    for theme in ["selene", "alba", "nácar", "duna", "claro", "marte"] {
        assert!(theme::wear(theme));
        let tones = theme::tones();
        let day = tones.day.is_some();
        let claude = (theme::agent_fill("claude"), theme::agent_tone("claude"));
        assert_eq!(claude.0 != claude.1, day, "{theme}");
        for design in [Interface::Horizon, Interface::Colony] {
            interface::set(design);
            let terminal = paint(area, &writing(), &content, 1);
            let buf = terminal.backend().buffer();
            let drawn = |glyph: &str| buf.content.iter().filter(|cell| cell.symbol() == glyph).map(|cell| cell.fg).collect::<HashSet<_>>();
            let (bars, moons) = (drawn("━"), drawn("●"));
            if design == Interface::Horizon {
                let calm = if day { tones.fills.accent } else { tones.soft };
                assert!(bars.contains(&calm) && bars.contains(&tones.fills.warn), "{theme}: the quotas in {bars:?}");
                assert!(moons.contains(&claude.0), "{theme}: the light of claude in {moons:?}");
            } else {
                assert!(bars.contains(&claude.0), "{theme}: the mission of claude in {bars:?}");
                // The left leg of the «A», over the sky.
                let name = tones.day.map_or(theme::mix(tones.text, tones.accent, 0.2), |day| day.logo[0]);
                assert_eq!(buf[(3, 3)].fg, name, "{theme}: the name");
            }
            let inked = bars.contains(&tones.warn) || bars.contains(&claude.1);
            assert!(!day || !inked, "{theme} {design:?}: a bar in ink: {bars:?}");
        }
    }
}

/// Órbita reports every known window, not only the one with the least remaining quota.
#[test]
fn orbit_quota_details_show_each_window_and_explain_overflow() {
    interface::set(Interface::Orbit);
    let content = content();
    let plan = |agent, name: Option<&str>, windows| PlanUsage {
        agent, plan: name.map(str::to_owned), windows, updated_ms: NOW, source: "test".into(),
    };
    let window = |label: &str, mins, used| UsageWindow {
        label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + 30 * MIN),
    };
    let usage = [
        plan(Program::Claude, None, vec![window("5 hours", 300, 38.0), window("Weekly", 10_080, 45.0)]),
        plan(Program::Codex, Some("Pro"), vec![
            window("5 hours", 300, 18.0), window("Weekly", 10_080, 88.0), window("Monthly", 43_200, 30.0),
        ]),
        plan(Program::Agy, None, vec![window("Gem Sem", 300, 38.0), window("Weekly", 10_080, 45.0)]),
    ];
    let quota = quota::quota_model(&usage, None, NOW);
    let area = Rect::new(0, 0, 160, 50);
    let screen = cells(&paint_with_quota(area, &writing(), &content, &quota, 1), area);
    assert!(screen.lines().any(|line| line.contains("Codex") && line.contains("Pro")), "subscription plan missing:\n{screen}");
    assert!(screen.lines().any(|line| line.contains("5h") && line.contains("82%")), "first window missing:\n{screen}");
    assert!(screen.lines().any(|line| line.contains("Sem") && line.contains("12%")), "second window missing:\n{screen}");
    assert!(!screen.contains("Resumen"), "summary mode must not be offered:\n{screen}");
    let short = Rect::new(0, 0, 160, 28);
    let screen = cells(&paint_with_quota(short, &writing(), &content, &quota, 1), short);
    assert!(screen.contains("líneas") && screen.contains("/usage"), "overflow needs guidance:\n{screen}");
}

/// The machines take the place of the quotas in every design and theme, each one in its own way (F8), and only Órbita has
/// a row with the names of the two.
#[test]
fn every_design_shows_the_machines_in_the_place_of_the_quotas() {
    let machines = quotas().with_machines(Some(quota::fleet::tests::sample()));
    let area = Rect::new(0, 0, 200, 50);
    for design in DESIGNS {
        interface::set(design);
        let content = content();
        for theme in theme::theme_names() {
            assert!(theme::wear(theme));
            let screen = cells(&paint_with_quota(area, &writing(), &content, &machines, 1), area);
            for word in ["paleta", "Este PC", "aether-lab", "34%", "12%"] { assert!(screen.contains(word), "{design:?} {theme}: no {word} in\n{screen}"); }
            assert!(!screen.contains("62%"), "{design:?} {theme}: a quota is still there\n{screen}");
        }
        let names = corner_names(area, &panels(area, true, 1).unwrap());
        assert_eq!(names.is_some(), design == Interface::Orbit);
        if let Some(names) = names {
            assert!(cells(&paint(area, &writing(), &content, 1), names).starts_with("CUOTAS  EQUIPOS"), "both names are over the quotas");
        }
        for (width, height) in [(100, 30), (101, 31), (133, 37), (191, 46), (300, 90)] {
            for state in [State::default(), writing()] { paint_with_quota(Rect::new(0, 0, width, height), &state, &content, &machines, 1); }
        }
    }
}

/// From the smallest screen of each to a very wide one, with a long draft and with the list open: nothing is painted out
/// of its place, which would panic.
#[test]
fn every_design_is_drawn_at_every_size_it_takes() {
    for design in DESIGNS {
        interface::set(design);
        let mut content = content();
        for (width, height) in [(100, 30), (101, 31), (133, 37), (191, 46), (300, 90)] {
            let area = Rect::new(0, 0, width, height);
            for selected in [None, Some(1), Some(content.tree.len() - 1)] {
                content.selected = selected;
                for state in [State::default(), writing()] {
                    for rows in [1, layout::INPUT_MAX_ROWS] { paint(area, &state, &content, rows); }
                }
            }
        }
        paint(Rect::new(0, 0, 160, 50), &writing(), &Content::default(), 1);
    }
}

#[test]
fn a_click_finds_each_agent_where_the_design_drew_it() {
    let area = Rect::new(0, 0, 160, 50);
    for design in DESIGNS {
        interface::set(design);
        let content = content();
        let terminal = paint(area, &writing(), &content, 1);
        let p = panels(area, true, 1).unwrap();
        let hits = agents_at(area, &p, &content);
        for (id, name, moon) in [("busy", "paleta", "●"), ("ask", "auditoria", "◆")] {
            let (rect, _) = hits.iter().find(|(_, of)| of == id).unwrap_or_else(|| panic!("{design:?}: no {id} in {hits:?}"));
            assert_eq!(area.union(*rect), area);
            let shown = cells(&terminal, *rect);
            assert!(shown.contains(if design == Interface::Orbit { moon } else { name }), "{design:?} {id}: {shown:?}");
        }
        assert_eq!(hits.iter().any(|(_, id)| id == "calm"), design == Interface::Colony, "only a colony has a hut for who rests");
        let mut later = content;
        later.phase = Some(400);
        assert_eq!(agents_at(area, &p, &later), hits, "{design:?}: chat frames cannot move click targets");
        let after = paint(area, &writing(), &later, 1);
        for (rect, id) in hits {
            assert_eq!(cells(&terminal, rect), cells(&after, rect), "{design:?}: {id} must stay put");
        }
    }
}

#[test]
fn the_list_over_the_chat_takes_the_click_and_the_wheel_before_what_is_under_it() {
    let area = Rect::new(0, 0, 160, 50);
    let picker = Picker::default();
    for design in [Interface::Horizon, Interface::Colony] {
        interface::set(design);
        let content = content();
        let view = mouse::View { area, content: Some(&content), modal: false, help: false, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false };
        let act = |kind, column, row| mouse::act(&view, event::MouseEvent { kind, column, row, modifiers: event::KeyModifiers::NONE });
        let click = MouseEventKind::Down(MouseButton::Left);
        let p = panels(area, false, 1).unwrap();
        // The row of the project's name is the first one; the first agent is under it.
        let (x, y) = (p.radar.x + 4, p.radar.y + 2);
        assert!(matches!(act(MouseEventKind::ScrollDown, x, y), Action::Move(_)), "{design:?}");
        assert!(!matches!(act(click, x, y), Action::None | Action::FocusInput), "{design:?}");
        let (x, y) = (p.aether.x + 2, p.aether.y + 2);
        assert!(matches!(act(MouseEventKind::ScrollDown, x, y), Action::ChatWheel(_)), "{design:?}");
        assert_eq!(act(click, x, y), Action::FocusInput, "{design:?}");
    }
}

/// In each design and every theme the list of orders is in the corner of the chat or, while the list of agents is over that
/// one, beside it; and nothing else of the screen changes.
#[test]
fn the_list_of_orders_hangs_in_the_corner_of_every_design() {
    let area = Rect::new(0, 0, 160, 50);
    let (quota, said) = (quotas(), (0..60).map(|n| format!("línea {n}")).collect::<Vec<_>>().join("\n"));
    for design in DESIGNS {
        interface::set(design);
        let content = content();
        for (n, name) in theme::theme_names().into_iter().enumerate() {
            assert!(theme::wear(name));
            // With the keys in the composer and in the list of agents, closed and open.
            let state = if n % 2 == 0 { writing() } else { State::default() };
            let mut panel = Panel::unavailable(&said).with_orders(&chat::orders::tests::asking());
            if n % 4 > 1 { panel.orders.toggle(); }
            let p = panels(area, chatting(&state), 1).unwrap();
            let screen = |panel: &Panel| {
                let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
                terminal.draw(|frame| {
                    paint_canvas(frame, area);
                    render(frame, &View { area, p: &p, state: &state, content: &content, panel: Some(panel), quota: &quota, bar: shortcuts::BAR_ENTRADA });
                }).unwrap();
                terminal.backend().buffer().clone()
            };
            let (bare, buf) = (screen(&Panel::unavailable(&said)), screen(&panel));
            let case = format!("{design:?} {name}, {:?}", state.focus);
            let covers = panel.orders_area(chat_inside(&p)).unwrap();
            assert_eq!(covers.right(), if layout::floats(&p) { p.radar.x } else { chat_inside(&p).right() }, "{case}");
            assert!(!covers.intersects(p.radar), "{case}: {covers:?} over the agents");
            let (left, top, right, bottom) = (covers.x + 1, covers.y, covers.right() - 1, covers.bottom() - 1);
            for (x, y, corner) in [(left, top, "╭"), (right, top, "╮"), (left, bottom, "╰"), (right, bottom, "╯")] {
                let cell = &buf[(x, y)];
                assert_eq!((cell.symbol(), cell.fg, cell.bg), (corner, theme::AMBER, theme::SURFACE), "{case}: one of them waits for the user");
            }
            // The stars of Horizonte (dots of braille) keep away from whatever is written.
            let drawn = |buf: &ratatui::buffer::Buffer, at: (u16, u16)| buf[at].symbol().replace(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c), " ");
            for at in (0..area.height).flat_map(|y| (0..area.width).map(move |x| (x, y))).filter(|at| !covers.contains((*at).into())) {
                assert_eq!(drawn(&buf, at), drawn(&bare, at), "{case}: the cell {at:?}");
            }
        }
    }
}

/// The lights of Horizonte go over the edge of its world, which a long draft covers.
#[test]
fn the_agents_at_work_are_never_drawn_over_the_chat_nor_over_what_the_user_writes() {
    let mut state = writing();
    state.input = "m".repeat(4000);
    for design in DESIGNS {
        interface::set(design);
        for (width, height) in [(100, 24), (100, 30), (133, 37), (191, 46), (300, 90)] {
            let area = Rect::new(0, 0, width, height);
            for draft in 1..=layout::INPUT_MAX_ROWS {
                let Some(p) = panels(area, true, draft) else { continue };
                for phase in [0, 7, 90, 900] {
                    let screen = |agent: &'static str| {
                        let mut content = content();
                        let rows: Vec<_> = (0..6).map(|n| row(&format!("one{n}"), "claude", agent, "paleta")).collect();
                        content.tree = tree::tree(&rows, &HashSet::new());
                        content.phase = Some(phase);
                        paint(area, &state, &content, draft)
                    };
                    let (busy, calm) = (screen("working"), screen("idle"));
                    for rect in [chat_inside(&p), layout::input_box(p.input)] {
                        assert_eq!(cells(&busy, rect), cells(&calm, rect), "{design:?} {width}x{height}, {draft} rows, phase {phase}, {rect:?}");
                    }
                    assert!(cells(&busy, p.input).contains("mmmm"));
                }
            }
        }
    }
}
