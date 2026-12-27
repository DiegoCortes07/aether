//! What can be done with a message of the conversation, on the row over the composer: with the passage dragged over an
//! answer, or with the message chosen whole (`chat::panel::pick`). The same cell geometry draws it and hit-tests it.
use super::*;
use crossterm::event::{KeyCode, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice { Copy, Quote, Regenerate, WebSearch, WebRetry, WebSwitch, Code, Details, Expand, Edit }

/// What a passage dragged over an answer offers: the three that make sense of part of one.
const PASSAGE: [Choice; 3] = [Choice::Copy, Choice::Quote, Choice::Regenerate];

impl Choice {
    /// Its glyph and its words, with what it does not do when there is room to say it.
    fn words(self, full: bool) -> (&'static str, &'static str) {
        match self {
            Choice::Copy => ("⧉", "Copiar"),
            Choice::Quote => ("❝", "Citar"),
            Choice::Regenerate if full => ("↻", "Regenerar · solo texto"),
            Choice::Regenerate => ("↻", "Regenerar"),
            Choice::WebSearch => ("◎", "Buscar en internet"),
            Choice::WebRetry => ("⟳", "Reintentar búsqueda"),
            Choice::WebSwitch => ("⇄", "Cambiar de proveedor"),
            Choice::Code => ("≡", "Código"),
            Choice::Details => ("▸", "Fuentes y detalles"),
            Choice::Expand => ("↕", "Ampliar"),
            Choice::Edit => ("✎", "Editar y reenviar"),
        }
    }
}

/// The row of the actions on a screen: the last one of the conversation's block, on the column the composer under it
/// stands on.
pub(super) fn row(p: &layout::Panels) -> Rect {
    if !layout::is_rail(p) { return p.aether; }
    let composer = layout::input_box(p.input);
    Rect { x: composer.x + 2, width: composer.width.saturating_sub(4), ..p.aether }
}

/// The cells of each action in `area`, its words and whether they are only the glyph: the longest words that all fit.
fn actions(area: Rect, offered: &[Choice]) -> Vec<(Rect, String, Choice)> {
    let labels = |full: bool, words: bool| -> Vec<(String, Choice)> {
        offered.iter().map(|choice| {
            let (glyph, said) = choice.words(full);
            (if words { format!(" {glyph} {said} ") } else { format!(" {glyph} ") }, *choice)
        }).collect()
    };
    let wide = |labels: &[(String, Choice)]| labels.iter().map(|(label, _)| Line::from(label.as_str()).width()).sum::<usize>() <= usize::from(area.width);
    let labels = [labels(true, true), labels(false, true)].into_iter().find(|labels| wide(labels)).unwrap_or_else(|| {
        let mut compact = labels(false, false);
        if !offered.contains(&Choice::WebSearch) { return compact; }
        // Reserve every hit target first. A common 120-column window gives
        // chat only 70 cells; adding web actions must not hide every label.
        let used: usize = compact.iter().map(|(s, _)| Line::from(s.as_str()).width()).sum();
        let mut spare = usize::from(area.width).saturating_sub(used);
        for priority in [Choice::WebSearch, Choice::WebRetry, Choice::WebSwitch, Choice::Details,
            Choice::Copy, Choice::Quote, Choice::Regenerate, Choice::Code, Choice::Expand]
        {
            let Some((label, _)) = compact.iter_mut().find(|(_, choice)| *choice == priority) else { continue };
            let (_, title) = priority.words(false);
            let options: &[&str] = match priority {
                Choice::WebSearch => &[title, "Web"],
                Choice::WebRetry => &["Reintentar"],
                Choice::WebSwitch => &["Cambiar"],
                Choice::Details => &[title, "Fuentes"],
                _ => &[title],
            };
            for &text in options {
                let cost = Line::from(text).width() + 1;
                if cost <= spare {
                    label.push_str(text);
                    label.push(' ');
                    spare -= cost;
                    break;
                }
            }
        }
        compact
    });
    let mut x = area.x;
    labels.into_iter().filter_map(|(label, choice)| {
        let width = Line::from(label.as_str()).width() as u16;
        let button = Rect::new(x, area.bottom().saturating_sub(1), width, 1);
        x = x.saturating_add(width);
        (area.height != 0 && x <= area.right()).then_some((button, label, choice))
    }).collect()
}

pub(super) fn render(frame: &mut Frame, area: Rect, offered: &[Choice]) {
    let plain = Style::new().fg(theme::TEXT).bg(theme::SURFACE);
    for (button, label, _) in actions(area, offered) {
        // The glyph is what the eye looks for; the words only say it.
        let (glyph, words) = label.split_at(label.char_indices().nth(2).map_or(label.len(), |(at, _)| at));
        let line = Line::from(vec![Span::styled(glyph.to_owned(), plain.fg(theme::LAVENDER)), Span::styled(words.to_owned(), plain)]);
        frame.render_widget(Paragraph::new(line).style(plain), button);
    }
}

pub(super) fn hit(area: Rect, offered: &[Choice], at: Position) -> Option<Choice> {
    actions(area, offered).into_iter().find(|(button, _, _)| button.contains(at)).map(|(_, _, choice)| choice)
}

/// A pointer action uses the same handlers as an explicit pick without pinning its reply.
pub(super) fn click(area: Rect, at: Position, mut passage: Option<&mut selection::Selection>, panel: &mut Panel, state: &mut State) -> bool {
    if !free(state) { return false; }
    let choices = offered(passage.as_deref_mut(), panel);
    let Some(choice) = hit(area, &choices, at) else { return false };
    let temporary = passage.is_none() && panel.choose_hovered();
    let handled = apply(choice, passage, panel, state);
    if temporary { panel.unpick(); }
    handled
}

/// What is offered now: for the passage dragged over an answer, else for the message chosen.
pub(super) fn offered(selected: Option<&mut selection::Selection>, panel: &Panel) -> Vec<Choice> {
    if selected.is_some_and(|selected| panel.selected_response(selected).is_some()) { return PASSAGE.to_vec(); }
    panel.action_target().map(|picked| picked.offers()).unwrap_or_default()
}

/// Whether the screen is the conversation's: nothing over it and no other use of the input.
pub(super) fn free(state: &State) -> bool {
    state.secret.is_none() && state.modal.is_none() && !state.command_mode && state.search_view().is_none() && state.find_query().is_none()
}

pub(super) fn key(key: crossterm::event::KeyEvent) -> Option<Choice> {
    if key.kind != KeyEventKind::Press { return None; }
    match (key.code, key.modifiers) {
        (KeyCode::Char('y' | 'Y'), KeyModifiers::ALT) => Some(Choice::Copy),
        (KeyCode::Char('c' | 'C'), KeyModifiers::ALT) => Some(Choice::Quote),
        (KeyCode::Char('r' | 'R'), KeyModifiers::ALT) => Some(Choice::Regenerate),
        // Explicit web decisions are only actions on a chosen answer, never passive key side effects.
        (KeyCode::Char('w' | 'W'), KeyModifiers::ALT) => Some(Choice::WebSearch),
        (KeyCode::Char('r' | 'R'), modifiers) if modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT => Some(Choice::WebRetry),
        (KeyCode::Char('p' | 'P'), modifiers) if modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT => Some(Choice::WebSwitch),
        (KeyCode::Char('o' | 'O'), KeyModifiers::ALT) => Some(Choice::Details),
        (KeyCode::Char('e' | 'E'), KeyModifiers::ALT) => Some(Choice::Edit),
        (KeyCode::Char('y' | 'Y'), modifiers) if modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT => Some(Choice::Code),
        _ => None,
    }
}

/// Does `action` with the passage selected, else with the message chosen; false when neither offers it.
pub(super) fn apply(action: Choice, selected: Option<&mut selection::Selection>, panel: &mut Panel, state: &mut State) -> bool {
    if !free(state) { return false; }
    if matches!(action, Choice::WebSearch | Choice::WebRetry | Choice::WebSwitch) {
        // A dragged passage is not a query. Resolve the question immediately before this exact answer,
        // rather than letting an older answer borrow the conversation's newest user message.
        if selected.is_some() { return false; }
        let Some(picked) = panel.picked() else { return false };
        if !picked.offers().contains(&action) { return false; }
        let Some((question, is_latest)) = panel.picked_web_question() else { return false };
        if action == Choice::WebSearch && !is_latest {
            if !state.text().trim().is_empty() {
                panel.tell_transient("Vacía el borrador antes de preparar una búsqueda.".into());
                return true;
            }
            state.fill(&format!("Buscar en internet: {question}"));
            panel.unpick();
            return true;
        }
        if !panel.web_action_ready() {
            panel.tell_transient("Espera a que termine el turno y responde cualquier pregunta pendiente antes de usar una acción web.".into());
            return true;
        }
        if !is_latest { return false; }
        let request = match action {
            Choice::WebSearch => "Buscar en internet",
            Choice::WebRetry => "Reintentar búsqueda",
            Choice::WebSwitch => "Cambiar de proveedor",
            _ => unreachable!(),
        };
        match panel.submit(request) {
            Submit::Sent | Submit::Queued => { panel.unpick(); }
            Submit::Empty => panel.tell_transient("No hay una consulta web reciente que pueda buscar.".into()),
            Submit::TooLong => panel.tell_transient("No pude preparar la acción web; vuelve a intentarlo desde la respuesta.".into()),
            Submit::Unavailable => panel.tell_transient("Abre una sesión de Aether para usar las acciones web.".into()),
        }
        return true;
    }
    let passage = selected.and_then(|selected| Some((panel.selected_response(selected)?, panel.selected_answer(selected))));
    let (text, quote) = match passage {
        Some((response, passage)) if PASSAGE.contains(&action) => (response, passage),
        Some(_) => return false,
        None => match panel.picked() {
            Some(picked) if picked.offers().contains(&action) => (picked.text.clone(), Some(picked.text)),
            _ => return false,
        },
    };
    match action {
        Choice::Copy => tell_copy(panel, copy_text(&text, COPY_EMPTY)),
        Choice::Code => tell_copy(panel, copy_text(&commands::conversation::last_code_block(&text).unwrap_or_default(), COPY_EMPTY)),
        Choice::WebSearch | Choice::WebRetry | Choice::WebSwitch => unreachable!("web actions use the normal submit path above"),
        Choice::Quote => {
            if let Some(quote) = quote {
                state.set_quote(&quote);
                if let Some(quote) = &state.quote { panel.remember_quote(quote, &text); }
                state.focus = Focus::Input;
                panel.unpick();
            }
        }
        Choice::Regenerate => {
            panel.unpick();
            panel.alternative(text);
        }
        Choice::Details => panel.toggle_picked(),
        Choice::Expand => panel.expand_picked(),
        // A draft is never written over, nor mixed with another message.
        Choice::Edit if !state.text().trim().is_empty() => panel.tell_transient("Vacía el borrador antes de editar un mensaje anterior.".into()),
        Choice::Edit => {
            state.fill(&text);
            panel.unpick();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_actions_fit_and_only_visible_cells_are_interactive() {
        let all = [Choice::Copy, Choice::Quote, Choice::Regenerate, Choice::Code, Choice::Details];
        for offered in [&all[..], &PASSAGE[..], &[Choice::Copy, Choice::Edit][..], &[]] {
            for width in [0, 3, 16, 34, 50, 100] {
                let area = Rect::new(7, 4, width, 10);
                let drawn = actions(area, offered);
                assert_eq!(drawn.len(), offered.len().min(usize::from(width / 3)), "{offered:?} {width}");
                for (rect, label, action) in drawn {
                    assert_eq!(usize::from(rect.width), Line::from(label.as_str()).width());
                    assert!(rect.right() <= area.right());
                    for x in rect.x..rect.right() {
                        assert_eq!(hit(area, offered, Position::new(x, rect.y)), Some(action));
                        assert_eq!(hit(area, offered, Position::new(x, rect.y - 1)), None);
                    }
                }
            }
        }
    }

    #[test]
    fn the_words_shorten_before_any_action_is_left_out() {
        let said = |width| actions(Rect::new(0, 0, width, 1), &PASSAGE).into_iter().map(|(_, label, _)| label).collect::<String>();
        assert_eq!(said(60), " ⧉ Copiar  ❝ Citar  ↻ Regenerar · solo texto ");
        assert_eq!(said(40), " ⧉ Copiar  ❝ Citar  ↻ Regenerar ");
        assert_eq!(said(20), " ⧉  ❝  ↻ ");
    }

    #[test]
    fn web_labels_survive_the_chat_column_and_keep_their_click_targets() {
        let choices = [Choice::WebSearch, Choice::WebRetry, Choice::WebSwitch, Choice::Copy,
            Choice::Quote, Choice::Regenerate, Choice::Code, Choice::Expand, Choice::Details];
        // Classic 120-column layout leaves 70 columns for the chat.
        for width in [70, 50, 34] {
            let area = Rect::new(4, 2, width, 1);
            let drawn = actions(area, &choices);
            assert_eq!(drawn.len(), choices.len());
            assert!(drawn[0].1.contains(if width >= 50 { "Buscar en internet" } else { "Web" }));
            if width >= 70 {
                assert!(drawn[1].1.contains("Reintentar") && drawn[2].1.contains("Cambiar"));
            }
            assert_ne!(drawn[1].1.trim(), drawn[5].1.trim(), "retry is not regenerate");
            for (rect, _, choice) in drawn {
                assert_eq!(hit(area, &choices, Position::new(rect.right() - 1, rect.y)), Some(choice));
            }
        }
    }

    #[test]
    fn web_controls_are_visible_hit_tested_and_have_distinct_explicit_shortcuts() {
        let choices = [Choice::WebSearch, Choice::WebRetry, Choice::WebSwitch];
        let area = Rect::new(0, 0, 100, 1);
        let drawn = actions(area, &choices);
        assert_eq!(drawn.iter().map(|(_, _, choice)| *choice).collect::<Vec<_>>(), choices.to_vec());
        for (rect, label, choice) in drawn {
            assert!(label.contains(match choice {
                Choice::WebSearch => "Buscar en internet",
                Choice::WebRetry => "Reintentar búsqueda",
                Choice::WebSwitch => "Cambiar de proveedor",
                _ => unreachable!(),
            }));
            assert_eq!(hit(area, &choices, Position::new(rect.x, rect.y)), Some(choice));
        }

        let key_event = |ch, modifiers| crossterm::event::KeyEvent::new_with_kind(KeyCode::Char(ch), modifiers, crossterm::event::KeyEventKind::Press);
        assert_eq!(key(key_event('w', KeyModifiers::ALT)), Some(Choice::WebSearch));
        assert_eq!(key(key_event('r', KeyModifiers::ALT | KeyModifiers::SHIFT)), Some(Choice::WebRetry));
        assert_eq!(key(key_event('p', KeyModifiers::ALT | KeyModifiers::SHIFT)), Some(Choice::WebSwitch));
        assert_eq!(key(key_event('r', KeyModifiers::ALT)), Some(Choice::Regenerate));
        assert_eq!(key(key_event('w', KeyModifiers::CONTROL)), None);
    }
}
