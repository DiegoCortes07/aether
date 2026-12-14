//! Contextual controls use the same cell geometry for drawing and hit testing.
use super::*;
use crossterm::event::{KeyCode, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice { Copy, Quote, Regenerate }

fn actions(area: Rect) -> impl Iterator<Item = (Rect, &'static str, Choice)> {
    let labels = if area.width >= 48 {
        [" ⧉ Copiar ", " ❝ Citar ", " ↻ Regenerar · solo texto "]
    } else if area.width >= 32 {
        [" ⧉ Copiar ", " ❝ Citar ", " ↻ Regenerar "]
    } else {
        [" ⧉ ", " ❝ ", " ↻ "]
    };
    let mut x = area.x;
    labels.into_iter().zip([Choice::Copy, Choice::Quote, Choice::Regenerate]).filter_map(move |(label, choice)| {
        let width = Line::from(label).width() as u16;
        let button = Rect::new(x, area.bottom().saturating_sub(1), width, 1);
        x = x.saturating_add(width);
        (area.height != 0 && x <= area.right()).then_some((button, label, choice))
    })
}

pub(super) fn render(frame: &mut Frame, area: Rect) {
    for (button, text, _) in actions(area) {
        let style = Style::new().fg(theme::CYAN).bg(theme::USER_BG).add_modifier(Modifier::BOLD);
        frame.render_widget(Paragraph::new(text).style(style), button);
    }
}

pub(super) fn hit(area: Rect, at: Position) -> Option<Choice> {
    actions(area).find(|(button, _, _)| button.contains(at)).map(|(_, _, choice)| choice)
}

pub(super) fn key(key: crossterm::event::KeyEvent) -> Option<Choice> {
    if key.kind != KeyEventKind::Press || key.modifiers != KeyModifiers::ALT { return None; }
    match key.code {
        KeyCode::Char('y' | 'Y') => Some(Choice::Copy),
        KeyCode::Char('c' | 'C') => Some(Choice::Quote),
        KeyCode::Char('r' | 'R') => Some(Choice::Regenerate),
        _ => None,
    }
}

pub(super) fn apply(action: Choice, selected: &mut selection::Selection, panel: &mut Panel, state: &mut State) -> bool {
    if state.secret.is_some() || state.modal.is_some() || state.command_mode || state.search_view().is_some() || state.find_query().is_some() { return false; }
    let Some(response) = panel.selected_response(selected) else { return false };
    match action {
        Choice::Copy => tell_copy(panel, copy_text(&response, COPY_EMPTY)),
        Choice::Quote => {
            if let Some(text) = panel.selected_answer(selected) {
                state.set_quote(&text);
                if let Some(quote) = &state.quote { panel.remember_quote(quote, &response); }
                state.focus = Focus::Input;
            }
        }
        Choice::Regenerate => panel.alternative(response),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_actions_fit_and_only_visible_cells_are_interactive() {
        for width in [0, 3, 16, 34, 50, 100] {
            let area = Rect::new(7, 4, width, 10);
            assert_eq!(actions(area).count(), if width >= 9 { 3 } else { (width / 3) as usize });
            for (rect, label, action) in actions(area) {
                assert_eq!(usize::from(rect.width), Line::from(label).width());
                assert!(rect.right() <= area.right());
                for x in rect.x..rect.right() {
                    assert_eq!(hit(area, Position::new(x, rect.y)), Some(action));
                    assert_eq!(hit(area, Position::new(x, rect.y - 1)), None);
                }
            }
        }
    }
}
