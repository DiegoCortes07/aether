//! The bottom edge of the rail composer doubles as its command row: what goes with the message at the left and, beside
//! what sends it, the model and the effort that will answer.
//!
//! Each control wears the theme's own pieces (chat-mejoras S1): a key cap for what is a key (`+`, `↵`), a quiet pill
//! for a state that is chosen here (the mode, the context, the model), a lavender pill for the effort and the amber
//! badge of the HUD while plan mode is on. A control's cells are its whole run, the blank cells that set it apart from
//! its neighbours included, so two pills never touch and a click between them still lands on one.
use super::*;
use crate::aether::computer::{Indicator, STOP_KEY};
use crate::aether::pilot::Mark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control { Attach, Model, Effort, Mode, Computer, Context, Queue, Send }

/// A blank cell of the edge, between two controls.
fn gap() -> Span<'static> {
    Span::styled(" ", Style::new().bg(universe::NIGHT))
}

/// In the designs (`designs`) the controls are bare words: the model and the effort stand out, and the rest is there
/// when it is looked for. The cells of each are its whole run too, so they are clicked the same way.
fn word(text: &str, ink: ratatui::style::Color) -> Vec<Span<'static>> {
    vec![gap(), Span::styled(text.to_owned(), Style::new().fg(ink).bg(universe::NIGHT)), gap()]
}

/// Quiet words on the neutral pill colour: a state the user sets here.
fn quiet_pill(text: &str) -> Span<'static> {
    Span::styled(format!(" {text} "), Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG))
}

/// What adds a file: its key and, where there is room, its name.
fn attach(wide: bool) -> Vec<Span<'static>> {
    let mut spans = vec![gap(), theme::key("+")];
    if wide { spans.push(Span::styled(" Adjuntar", Style::new().fg(theme::MUTED).bg(universe::NIGHT))); }
    spans.push(gap());
    spans
}

/// The mode in force: the HUD's own amber badge while AETHER may only read, a quiet pill while it may act.
fn mode(plan: bool) -> Vec<Span<'static>> {
    vec![gap(), if plan { theme::badge("PLAN", theme::AMBER) } else { quiet_pill("Ejecución") }, gap()]
}

/// What sends the message: the word and its key, or the key alone on a narrow edge.
fn send(wide: bool) -> Vec<Span<'static>> {
    if !wide { return vec![theme::key("↵")]; }
    vec![gap(), Span::styled("Enviar ", Style::new().fg(theme::CYAN).bg(universe::NIGHT)), theme::key("↵"), gap()]
}

fn wide(spans: &[Span<'static>]) -> u16 {
    spans.iter().map(Span::width).sum::<usize>() as u16
}

/// A live permission takes priority over optional controls. Never suggest an
/// action budget when this window was authorized only for observation.
fn badge(i: Indicator, room: u16) -> Vec<Span<'static>> {
    let acting = i.actions.is_some() || matches!(i.pilot, Some(Mark::Acting | Mark::Held));
    let accent = if i.seconds <= 15 || i.pilot == Some(Mark::Asking) { theme::RUBY } else if acting { theme::AMBER } else { theme::CYAN };
    let clock = format!("{}:{:02}", i.seconds / 60, i.seconds % 60);
    let mut spans = vec![theme::badge("CU", accent)];
    for label in [format!("{clock} · {}", i.counter()), clock] {
        let pill = theme::pill(label, accent);
        if wide(&spans) + pill.width() as u16 <= room {
            spans.push(pill);
            break;
        }
    }
    spans
}

/// Reuse the classic chat's bottom border and the rail's key row, so neither
/// the countdown nor the emergency shortcut consumes a conversation row.
pub(super) fn stop_hint(room: u16) -> Vec<Span<'static>> {
    let mut stop = vec![theme::key(STOP_KEY), Span::styled(" Detener  ", Style::new().fg(theme::NEUTRAL))];
    if wide(&stop) > room { stop.pop(); }
    if wide(&stop) > room { stop = vec![theme::key("/computer off")]; }
    if wide(&stop) > room { stop.clear(); }
    stop
}

pub(super) fn classic_status(i: Indicator, room: u16) -> Line<'static> {
    let stop = stop_hint(room.saturating_sub(4));
    let mut spans = badge(i, room.saturating_sub(wide(&stop)));
    spans.extend(stop);
    Line::from(spans)
}

fn items(area: Rect, panel: &Panel) -> Vec<(Rect, Control, Vec<Span<'static>>)> {
    let active = panel.computer_indicator();
    panel.computer_tick.set(active);
    controls(area, panel, active)
}

fn controls(area: Rect, panel: &Panel, active: Option<Indicator>) -> Vec<(Rect, Control, Vec<Span<'static>>)> {
    let (x, y) = (area.x.saturating_add(2), area.bottom().saturating_sub(1));
    let end = area.right().saturating_sub(2);
    if area.height < 3 || end.saturating_sub(x) < 8 { return Vec::new(); }
    let bare = interface::designed();
    let send = if bare { word("↵", theme::MUTED) } else { send(area.width >= 28) };
    // What each control leaves free, in the order they are worth having: one that does not fit is left out.
    let mut free = end - x - wide(&send);
    let badge_room = free;
    let mut fits = |look: &[Span<'static>]| { let fits = wide(look) <= free; if fits { free -= wide(look); } fits };

    let show_name = area.width >= if active.is_some() { 90 } else { 58 };
    let mut left = vec![(Control::Attach, if bare { word(if show_name { "+ Adjuntar" } else { "+" }, theme::MUTED) } else { attach(show_name) })];
    if panel.queue_len() > 0 {
        let queue = format!("Cola {}", panel.queue_len());
        left.push((Control::Queue, if bare { word(&queue, theme::AMBER) } else { vec![gap(), theme::pill(queue, theme::AMBER), gap()] }));
    }
    if let Some(indicator) = active {
        left.insert(0, (Control::Computer, badge(indicator, badge_room)));
    } else {
        left.push((Control::Mode, if bare && !panel.plan_mode() { word("Ejecución", theme::MUTED) } else { mode(panel.plan_mode()) }));
    }
    left.retain(|(_, look)| fits(look));

    // From the right edge inwards: what sends the message, then the effort and the model that will answer it, two
    // halves of one chip.
    let mut right = vec![(Control::Send, send)];
    let label = panel.engine_label().unwrap_or_default();
    let mut fields = label.split(" · ").skip(1);
    let model = fields.next().filter(|name| !name.is_empty()).unwrap_or("Modelo");
    let model = commands::clip(model, usize::from(area.width.saturating_sub(55)).clamp(6, 26));
    let model = if bare { word(&model, theme::NEUTRAL) } else { vec![gap(), quiet_pill(&format!("{model} ▾"))] };
    if fits(&model) {
        if !panel.effort_choices().is_empty() {
            let effort = fields.next().filter(|e| *e != "solo este chat").map_or("Esfuerzo", chat::effort_words);
            let effort = if bare {
                vec![Span::styled(format!("{effort} "), Style::new().fg(theme::CYAN).bg(universe::NIGHT).add_modifier(Modifier::BOLD))]
            } else {
                vec![theme::pill(format!("{effort} ▾"), theme::LAVENDER)]
            };
            if fits(&effort) { right.push((Control::Effort, effort)); }
        }
        right.push((Control::Model, model));
    }
    let context = if bare { word("Contexto", theme::MUTED) } else { vec![gap(), quiet_pill("Contexto"), gap()] };
    if fits(&context) { left.push((Control::Context, context)); }

    let mut result = Vec::new();
    let mut at = x;
    for (kind, look) in left {
        result.push((Rect::new(at, y, wide(&look), 1), kind, look));
        at = result.last().map_or(at, |(rect, _, _): &(Rect, Control, Vec<Span<'static>>)| rect.right());
    }
    let mut at = end;
    for (kind, look) in right {
        at -= wide(&look);
        result.push((Rect::new(at, y, wide(&look), 1), kind, look));
    }
    result
}

pub(super) fn draw(frame: &mut Frame, area: Rect, panel: &Panel) {
    for (rect, _, look) in items(area, panel) {
        frame.render_widget(Paragraph::new(Line::from(look)).style(Style::new().bg(universe::NIGHT)), rect);
    }
}

pub(super) fn click(area: Rect, at: Position, panel: &mut Panel, state: &mut State) -> Option<Action> {
    // Hit test the painted lease, even if it expired since the last frame.
    let (_, control, _) = controls(area, panel, panel.computer_tick.get()).into_iter().find(|(rect, _, _)| rect.contains(at))?;
    if state.command_mode || state.secret.is_some() || state.modal.is_some() || state.search_view().is_some() || state.find_query().is_some() { return None; }
    let action = match control {
        Control::Attach => {
            state.focus = Focus::Input;
            Action::Command(commands::ATTACH.into())
        }
        Control::Model => Action::Command("model".into()),
        Control::Effort => Action::Command("effort".into()),
        Control::Mode => Action::TogglePlan,
        Control::Computer => Action::Command("computer status".into()),
        Control::Context => Action::Command("context".into()),
        Control::Queue if state.input.is_empty() => Action::Unqueue,
        Control::Queue => {
            panel.tell_transient("Vacía el borrador y pulsa ↑ para recuperar el último mensaje en cola.".into());
            Action::Redraw
        }
        Control::Send => {
            if state.input.is_empty() { return Some(Action::FocusInput); }
            if panel.open_question().is_some() {
                panel.tell_transient("Confirma con los controles de la pregunta o escribe la respuesta y pulsa Enter.".into());
                return Some(Action::Redraw);
            }
            state.focus = Focus::Input;
            state.handle(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE))
        }
    };
    Some(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the designs every control is still there, in words with nothing round them.
    #[test]
    fn the_designs_keep_every_control_and_draw_it_as_a_word() {
        let panel = Panel::no_session();
        let kinds = |items: &[(Rect, Control, Vec<Span<'static>>)]| items.iter().map(|(_, kind, _)| *kind).collect::<Vec<_>>();
        // Where the pills all fit: words take less room, so on a narrower row more of them are left.
        for width in [120, 160] {
            let area = Rect::new(0, 0, width, 3);
            let pills = controls(area, &panel, None);
            interface::set(interface::Interface::Orbit);
            let words = controls(area, &panel, None);
            interface::set(interface::Interface::Classic);
            assert_eq!(kinds(&words), kinds(&pills), "{width}");
            assert!(words.iter().flat_map(|(_, _, look)| look).all(|span| span.style.bg == Some(universe::NIGHT)), "{width}");
            for (n, (rect, _, _)) in words.iter().enumerate() {
                assert!(words[n + 1..].iter().all(|(other, _, _)| !rect.intersects(*other)), "{width}: {words:?}");
            }
        }
    }

    /// What answers is beside what sends: from 50 cells on the model is drawn, and nothing ever overlaps.
    #[test]
    fn the_model_is_beside_the_send_control_and_what_goes_with_the_message_at_the_left() {
        let panel = Panel::no_session();
        for width in 12..140 {
            let mut all = items(Rect::new(0, 0, width, 3), &panel);
            all.sort_by_key(|(rect, ..)| rect.x);
            assert!(all.windows(2).all(|pair| pair[0].0.right() <= pair[1].0.x), "{width}: {all:?}");
            assert_eq!(all.last().map(|(_, kind, _)| *kind), Some(Control::Send), "{width}");
            if width < 50 { continue; }
            let kinds: Vec<_> = all.iter().map(|(_, kind, _)| *kind).collect();
            assert_eq!(kinds[..2], [Control::Attach, Control::Mode], "{width}");
            assert_eq!(kinds[kinds.len() - 2..], [Control::Model, Control::Send], "{width}");
            assert_eq!(all[all.len() - 2].0.right(), all[all.len() - 1].0.x, "{width}: side by side");
        }
    }

    #[test]
    fn composer_controls_use_only_the_bottom_edge_and_send_through_enter() {
        let mut panel = Panel::no_session();
        let mut state = State::default();
        for width in [4, 16, 28, 50, 90] {
            let area = Rect::new(3, 4, width, 4);
            let all = items(area, &panel);
            for (rect, _, label) in &all {
                assert_eq!(rect.bottom(), area.bottom());
                assert!(rect.right() < area.right());
                assert_eq!(rect.width, wide(label));
            }
            if width < 16 { assert!(all.is_empty()); continue; }
            let at = |control| {
                let rect = all.iter().find(|(_, kind, _)| *kind == control).unwrap().0;
                Position::new(rect.x, rect.y)
            };
            assert_eq!(click(area, at(Control::Attach), &mut panel, &mut state), Some(Action::Command("adjuntar".into())));
            state.input = "hola".into();
            state.cursor = 4;
            assert_eq!(click(area, at(Control::Send), &mut panel, &mut state), Some(Action::Submit("hola".into())));
        }
    }
    /// chat-mejoras S1: the controls wear the theme's pieces, and two pills never share an edge.
    #[test]
    fn the_controls_wear_key_caps_pills_and_the_plan_badge() {
        let cap = theme::key("+").style;
        assert_eq!(attach(true).iter().map(|span| span.content.as_ref()).collect::<String>(), "  +  Adjuntar ");
        assert_eq!(attach(true)[1].style, cap);
        assert_eq!(attach(false).iter().map(|span| span.content.as_ref()).collect::<String>(), "  +  ");
        let acting = mode(false);
        assert_eq!((acting[1].content.as_ref(), acting[1].style.bg, acting[1].style.fg), (" Ejecución ", Some(theme::PILL_BG), Some(theme::NEUTRAL)));
        let planning = mode(true);
        assert_eq!((planning[1].content.as_ref(), planning[1].style.bg), (" PLAN ", Some(theme::AMBER)));
        let sending = send(true);
        assert_eq!(sending.iter().map(|span| span.content.as_ref()).collect::<String>(), " Enviar  ↵  ");
        assert_eq!((sending[1].style.fg, sending[2].style), (Some(theme::CYAN), theme::key("↵").style));
        assert_eq!(send(false), vec![theme::key("↵")]);
        // On the edge itself: every control starts and ends on the night, but the two halves of who answers.
        let panel = Panel::no_session();
        for (_, kind, look) in items(Rect::new(0, 0, 120, 3), &panel) {
            assert_eq!(look.first().and_then(|span| span.style.bg), Some(universe::NIGHT), "{kind:?}");
            if kind != Control::Model { assert_eq!(look.last().and_then(|span| span.style.bg), Some(universe::NIGHT), "{kind:?}"); }
        }
    }
}
