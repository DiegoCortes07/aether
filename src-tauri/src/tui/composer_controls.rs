//! The bottom edge of the rail composer doubles as its command row.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control { Attach, Model, Effort, Mode, Context, Queue, Send }

fn items(area: Rect, panel: &Panel) -> Vec<(Rect, Control, String)> {
    let mut result = Vec::new();
    let mut x = area.x.saturating_add(2);
    let y = area.bottom().saturating_sub(1);
    let end = area.right().saturating_sub(2);
    if area.height < 3 || end.saturating_sub(x) < 8 { return result; }
    let send = if area.width >= 28 { " Enviar ↵ " } else { " ↵ " };
    let send_width = Line::from(send).width() as u16;
    let right = end - send_width;
    result.push((Rect::new(right, y, send_width, 1), Control::Send, send.into()));
    let mut add = |kind, label: &str| {
        let width = Line::from(label).width() as u16;
        if x.saturating_add(width) <= right {
            result.push((Rect::new(x, y, width, 1), kind, label.into()));
            x += width;
        }
    };
    add(Control::Attach, if area.width >= 50 { " + Adjuntar " } else { " + " });
    if panel.queue_len() > 0 { add(Control::Queue, &format!(" Cola {} ", panel.queue_len())); }
    add(Control::Mode, if panel.plan_mode() { " Plan " } else { " Ejecución " });
    let label = panel.engine_label().unwrap_or_default();
    let mut fields = label.split(" · ").skip(1);
    let model = fields.next().filter(|name| !name.is_empty()).unwrap_or("Modelo");
    add(Control::Model, &format!(" {} ▾ ", commands::clip(model, usize::from(area.width.saturating_sub(55)).clamp(6, 26))));
    if !panel.effort_choices().is_empty() {
        let effort = fields.next().filter(|e| *e != "solo este chat").unwrap_or("Esfuerzo");
        add(Control::Effort, &format!(" {effort} ▾ "));
    }
    add(Control::Context, " Contexto ");
    result
}

pub(super) fn draw(frame: &mut Frame, area: Rect, panel: &Panel) {
    for (rect, kind, label) in items(area, panel) {
        let color = match kind {
            Control::Send => theme::CYAN,
            Control::Queue => theme::AMBER,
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
