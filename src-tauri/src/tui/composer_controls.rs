//! The bottom edge of the rail composer doubles as its command row: what goes with the message at the left and, beside
//! what sends it, the model and the effort that will answer.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control { Attach, Model, Effort, Mode, Context, Queue, Send }

fn items(area: Rect, panel: &Panel) -> Vec<(Rect, Control, String)> {
    let (x, y) = (area.x.saturating_add(2), area.bottom().saturating_sub(1));
    let end = area.right().saturating_sub(2);
    if area.height < 3 || end.saturating_sub(x) < 8 { return Vec::new(); }
    let width = |label: &str| Line::from(label).width() as u16;
    let send = if area.width >= 28 { " Enviar ↵ " } else { " ↵ " };
    // What each control leaves free, in the order they are worth having: one that does not fit is left out.
    let mut free = end - x - width(send);
    let mut fits = |label: &str| { let fits = width(label) <= free; if fits { free -= width(label); } fits };

    let mut left = vec![(Control::Attach, if area.width >= 50 { " + Adjuntar " } else { " + " }.to_owned())];
    if panel.queue_len() > 0 { left.push((Control::Queue, format!(" Cola {} ", panel.queue_len()))); }
    if let Some(active) = panel.computer_indicator() {
        left.insert(0, (Control::Mode, format!(" {active} ")));
    } else {
        left.push((Control::Mode, if panel.plan_mode() { " Plan " } else { " Ejecución " }.to_owned()));
    }
    left.retain(|(_, label)| fits(label));

    // From the right edge inwards: what sends the message, then the effort and the model that will answer it.
    let mut right = vec![(Control::Send, send.to_owned())];
    let label = panel.engine_label().unwrap_or_default();
    let mut fields = label.split(" · ").skip(1);
    let model = fields.next().filter(|name| !name.is_empty()).unwrap_or("Modelo");
    let model = format!(" {} ▾ ", commands::clip(model, usize::from(area.width.saturating_sub(55)).clamp(6, 26)));
    if fits(&model) {
        if !panel.effort_choices().is_empty() {
            let effort = format!(" {} ▾ ", fields.next().filter(|e| *e != "solo este chat").unwrap_or("Esfuerzo"));
            if fits(&effort) { right.push((Control::Effort, effort)); }
        }
        right.push((Control::Model, model));
    }
    let context = " Contexto ";
    if fits(context) { left.push((Control::Context, context.to_owned())); }

    let mut result = Vec::new();
    let mut at = x;
    for (kind, label) in left {
        result.push((Rect::new(at, y, width(&label), 1), kind, label));
        at = result.last().map_or(at, |(rect, _, _): &(Rect, Control, String)| rect.right());
    }
    let mut at = end;
    for (kind, label) in right {
        at -= width(&label);
        result.push((Rect::new(at, y, width(&label), 1), kind, label));
    }
    result
}

pub(super) fn draw(frame: &mut Frame, area: Rect, panel: &Panel) {
    for (rect, kind, label) in items(area, panel) {
        let color = match kind {
            Control::Send => theme::CYAN,
            Control::Queue => theme::AMBER,
            // Who will answer reads before what can be added.
            Control::Model | Control::Effort => theme::NEUTRAL,
            _ => theme::MUTED,
        };
        frame.render_widget(Paragraph::new(label).style(Style::new().fg(color).bg(universe::NIGHT)), rect);
    }
}

pub(super) fn click(area: Rect, at: Position, panel: &mut Panel, state: &mut State) -> Option<Action> {
    let (_, control, _) = items(area, panel).into_iter().find(|(rect, _, _)| rect.contains(at))?;
    if state.command_mode || state.secret.is_some() || state.modal.is_some() || state.search_view().is_some() || state.find_query().is_some() { return None; }
    let action = match control {
        Control::Attach => {
            state.focus = Focus::Input;
            state.paste(if state.input.is_empty() || state.input.ends_with(' ') { "@" } else { " @" })
        }
        Control::Model => Action::Command("model".into()),
        Control::Effort => Action::Command("effort".into()),
        Control::Mode => Action::TogglePlan,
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
                assert_eq!(rect.width as usize, Line::from(label.as_str()).width());
            }
            if width < 16 { assert!(all.is_empty()); continue; }
            let at = |control| {
                let rect = all.iter().find(|(_, kind, _)| *kind == control).unwrap().0;
                Position::new(rect.x, rect.y)
            };
            state.input.clear();
            state.cursor = 0;
            click(area, at(Control::Attach), &mut panel, &mut state);
            assert_eq!(state.input, "@");
            state.input = "hola".into();
            state.cursor = 4;
            assert_eq!(click(area, at(Control::Send), &mut panel, &mut state), Some(Action::Submit("hola".into())));
        }
    }
}
