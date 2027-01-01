use super::*;

fn listed(keys: &str, context: &str) -> bool {
    SHORTCUTS.iter().any(|s| s.keys == keys && s.context == context)
}

#[test]
fn every_key_of_the_input_editor_is_in_the_table_under_entrada() {
    // terminal-manager S2 (line breaks) and S6 (readline editing, undo, history search, clear).
    for keys in [
        "Shift+Enter", "Alt+Enter", "Ctrl+J", "\\ + Enter", "↑ / ↓", "Home / End", "Ctrl+A / Ctrl+E", "Ctrl+W", "Alt+Backspace", "Ctrl+U",
        "Ctrl+K", "Ctrl+← / Ctrl+→", "Alt+← / Alt+→", "Alt+B / Alt+F", "Ctrl+Z", "Ctrl+R", "Ctrl+L", "Ctrl+V", "Enter", "Esc", "Tab",
        // terminal-manager S3: the image paste.
        "Alt+V", "clic derecho",
    ] {
        assert!(listed(keys, ENTRADA), "{keys} is missing from «{ENTRADA}»");
    }
}

#[test]
fn ctrl_c_and_ctrl_d_are_in_the_table_with_their_double_press() {
    // terminal-manager S7.
    for keys in ["Ctrl+C", "Ctrl+D"] {
        let row = SHORTCUTS.iter().find(|s| s.keys == keys && s.context == RADAR_Y_ENTRADA).unwrap_or_else(|| panic!("{keys}"));
        assert!(row.about.contains("dos veces para salir"), "{row:?}");
    }
    assert!(listed("Ctrl+C", SELECTOR));
}

#[test]
fn the_keys_that_already_existed_are_in_the_table_too() {
    for keys in ["q", "o", "i", "/", ":", "!", "?", "m", "0", "1 – 4", "Espacio / Tab", "j / k", "Enter"] {
        assert!(listed(keys, RADAR), "{keys} is missing from «{RADAR}»");
    }
    for keys in ["PageUp / PageDown", "Ctrl+↑ / Ctrl+↓", "Ctrl+Home / Ctrl+End", "Ctrl+X", "Ctrl+T"] {
        assert!(listed(keys, RADAR_Y_ENTRADA), "{keys} is missing from «{RADAR_Y_ENTRADA}»");
    }
    assert!(listed("Esc", VENTANA) && listed("Esc / q", SELECTOR) && listed("Ctrl+]", TERMINAL));
}

#[test]
fn the_attached_terminal_keys_are_in_the_table_under_terminal() {
    // terminal-manager S9: the pane (`o`), its raw fallback (`O`) and the keys that stay the child's.
    assert!(listed("o", RADAR) && listed("O", RADAR));
    for keys in ["Ctrl+]", "Ctrl+C", "Ctrl+B c / Ctrl+B Tab", "Ctrl+B / Esc", "Ctrl+B n / Ctrl+B p", "Ctrl+B %", "Ctrl+B o / Ctrl+B flechas",
        "Ctrl+B x", "Ctrl+B z", "Ctrl+B d", "Ctrl+B ?", "Ctrl+B Ctrl+B", "Ctrl+B [", "Ctrl+B y", "rueda", "arrastrar", "clic derecho"] {
        assert!(listed(keys, TERMINAL), "{keys} is missing from «{TERMINAL}»");
    }
    for keys in ["PageUp / PageDown", "↑ / ↓", "Home / End", "/", "n", "q / Esc"] {
        assert!(listed(keys, HISTORIAL), "{keys} is missing from «{HISTORIAL}»");
    }
}

#[test]
fn the_copy_keys_are_in_the_table() {
    // terminal-manager S5: copy without the mouse.
    assert!(listed("y", RADAR) && listed("Y", RADAR) && listed("Ctrl+B y", TERMINAL));
}

#[test]
fn ctrl_close_bracket_works_from_the_chat_and_ctrl_c_leaves_the_history_mode() {
    // terminal-manager S9, T3f A2 and A3.
    let about = |keys, context| SHORTCUTS.iter().find(|s| s.keys == keys && s.context == context).map(|s| s.about);
    assert!(about("Ctrl+]", TERMINAL).is_some_and(|about| about.contains("también desde el chat")), "{:?}", about("Ctrl+]", TERMINAL));
    assert!(about("Ctrl+C", HISTORIAL).is_some_and(|about| about.contains("pantalla en vivo") && about.contains("programa")), "{:?}", about("Ctrl+C", HISTORIAL));
}

#[test]
fn the_help_keys_are_in_the_table() {
    // terminal-manager S10: F1 anywhere, `?` in navigation, and the keys of the window itself.
    assert!(listed("F1", GLOBAL));
    assert!(SHORTCUTS.iter().any(|s| s.keys == "?" && s.context == RADAR && s.about.contains("ayuda")));
    for keys in ["↑ / ↓", "j / k", "PageUp / PageDown", "Home / End", "rueda", "Esc / q / ?", "clic fuera"] {
        assert!(listed(keys, AYUDA), "{keys} is missing from «{AYUDA}»");
    }
    for keys in ["↑ / ↓", "Tab", "Enter", "Esc"] {
        assert!(listed(keys, COMANDO), "{keys} is missing from «{COMANDO}»");
    }
    for keys in ["Ctrl+R", "Enter / →", "Esc"] {
        assert!(listed(keys, BUSQUEDA), "{keys} is missing from «{BUSQUEDA}»");
    }
}

#[test]
fn every_hint_of_every_key_bar_is_a_row_of_the_table() {
    // terminal-manager S10: the key bar draws from this table, so it never offers a key the help does not describe.
    for bar in BARS {
        assert!(!bar.is_empty());
        for hint in *bar {
            assert!(listed(hint.keys, hint.context), "{hint:?} names no row of the table");
            assert!(!hint.cap.is_empty() && !hint.word.is_empty() && !hint.word.contains(' '), "{hint:?}: one word after the cap");
        }
    }
    // The two bars a user sees most are short (tui-remodel S3); every other key is a row of the table, in the help window.
    let words = |bar: &[Hint]| bar.iter().map(|h| format!("{} {}", h.cap, h.word)).collect::<Vec<_>>();
    assert_eq!(words(BAR_ENTRADA), ["Enter envía", "Esc radar", "F1 ayuda"]);
    assert_eq!(words(BAR_RADAR), ["i escribir", "o abrir", "n nueva", "d quitar", "f filtrar", "? ayuda", "q salir"]);
    // «Riel · Órbita»: Enter is the terminal of the selected agent and `o` its detail.
    assert_eq!(words(BAR_RIEL), ["i escribir", "Enter terminal", "o detalle", "n nueva", "d quitar", "f filtrar", "? ayuda", "q salir"]);
    // Just out of the input: what the arrows and `j`/`k` move.
    assert_eq!(words(BAR_LECTURA), ["i escribir", "↑ ↓ chat", "j k radar", "? ayuda", "q salir"]);
    assert!(words(BAR_TERMINAL).contains(&"Ctrl+] volver".to_owned()));
}

#[test]
fn no_row_is_repeated_and_every_row_says_something() {
    for (i, a) in SHORTCUTS.iter().enumerate() {
        assert!(!a.keys.is_empty() && !a.about.is_empty(), "{a:?}");
        assert!(SHORTCUTS[i + 1..].iter().all(|b| (b.keys, b.context) != (a.keys, a.context)), "{a:?} is listed twice");
    }
}

#[test]
fn the_radar_filter_and_the_quick_jumps_are_in_the_table() {
    // terminal-manager S8.
    assert!(listed("f", RADAR) && listed("Esc", RADAR) && listed("> / <", RADAR) && listed("Ctrl+1 – 9", GLOBAL));
    for keys in ["letras", "Backspace", "↑ / ↓", "Enter", "Esc / Ctrl+C"] {
        assert!(listed(keys, FILTRO), "{keys} is missing from «{FILTRO}»");
    }
    let words = |bar: &[Hint]| bar.iter().map(|h| format!("{} {}", h.cap, h.word)).collect::<Vec<_>>();
    assert!(words(BAR_TERMINAL).contains(&"Ctrl+1–9 saltar".to_owned()));
    assert_eq!(words(BAR_FILTRO), ["Enter mantener", "Esc borrar", "↑ ↓ mover"]);
    assert_eq!(words(BAR_FILTRADO)[..2], ["Esc quitar", "f filtro"]);
}

#[test]
fn the_queue_and_question_keys_are_in_the_table_under_entrada() {
    // terminal-manager S14: the queue and the keys of AETHER's cards.
    for keys in ["↑", "y", "n"] {
        assert!(listed(keys, ENTRADA), "{keys} is missing from «{ENTRADA}»");
    }
    let about = |keys: &str, context: &str| SHORTCUTS.iter().find(|s| s.keys == keys && s.context == context).map(|s| s.about).unwrap_or_default();
    assert!(about("Enter", ENTRADA).contains("en cola"), "{}", about("Enter", ENTRADA));
    assert!(about("Ctrl+X", RADAR_Y_ENTRADA).contains("en cola"), "{}", about("Ctrl+X", RADAR_Y_ENTRADA));
    assert!(about("y", ENTRADA).contains("peligrosa"));
}

#[test]
fn the_digits_and_the_click_of_the_chats_selector_are_in_the_table() {
    // chat-decision-selector S2a, S2b: the digits choose from the empty input, a click from anywhere.
    assert!(listed("1 / 2 / 3", ENTRADA) && listed("clic", RADAR_Y_ENTRADA));
    let about = |keys: &str, context: &str| SHORTCUTS.iter().find(|s| s.keys == keys && s.context == context).map(|s| s.about).unwrap_or_default();
    let digits = about("1 / 2 / 3", ENTRADA);
    assert!(digits.contains("entrada vacía") && digits.contains("selector") && digits.contains("peligrosa"), "{digits}");
    assert!(about("clic", RADAR_Y_ENTRADA).contains("botón del selector"));
    // From the radar the same digits choose, instead of opening a detail window.
    let radar = about("1 / 2 / 3", RADAR);
    assert!(radar.contains("selector") && radar.contains("en vez de abrir la ventana"), "{radar}");
    // The card's own keys are still listed (keys rule 18).
    assert!(listed("y", ENTRADA) && listed("n", ENTRADA));
}

#[test]
fn the_key_that_shows_the_machines_in_the_place_of_the_quotas_is_in_the_table() {
    let row = SHORTCUTS.iter().find(|s| s.keys == "F8").expect("F8 is missing");
    assert!(row.context == RADAR_Y_ENTRADA && row.about.contains("equipos") && row.about.contains("cuotas"), "{row:?}");
}

#[test]
fn shift_tab_is_not_advertised_as_a_chat_mode_switch() {
    assert!(!listed("Shift+Tab", ENTRADA));
}

#[test]
fn the_keys_that_manage_terminals_are_in_the_radar_group_and_say_aether_asks_first() {
    // terminal-manager S8: `n`, `x`, `R`, `d`, each with the command it runs; `r` names a terminal and asks nothing.
    for (keys, command) in [("n", "/new"), ("x", "/stop"), ("R", "/restart"), ("d", "/forget")] {
        let row = SHORTCUTS.iter().find(|s| s.keys == keys && s.context == RADAR).unwrap_or_else(|| panic!("{keys} is missing from «{RADAR}»"));
        assert!(row.about.contains(command) && row.about.contains("«sí»"), "{row:?}");
    }
    let rename = SHORTCUTS.iter().find(|s| s.keys == "r" && s.context == RADAR).expect("r is missing from «radar»");
    assert!(rename.about.contains("/alias") && !rename.about.contains("«sí»"), "{rename:?}");
    // `D` clears the whole radar with the reversible flag: nothing asked.
    let clear = SHORTCUTS.iter().find(|s| s.keys == "D" && s.context == RADAR).expect("D is missing from «radar»");
    assert!(clear.about.contains("/clear") && clear.about.contains("/unhide") && !clear.about.contains("«sí»"), "{clear:?}");
}

#[test]
fn the_chat_search_keys_are_in_the_table() {
    // terminal-manager S14: «Búsqueda en la conversación (`Ctrl+F`)».
    assert!(listed("Ctrl+F", RADAR_Y_ENTRADA));
    for keys in ["letras", "Enter / ↑", "Shift+Enter / ↓", "Esc / Ctrl+C"] {
        assert!(listed(keys, BUSCAR_CHAT), "{keys} is missing from «{BUSCAR_CHAT}»");
    }
}

#[test]
fn the_mention_keys_are_in_the_table() {
    // terminal-manager S14: «Mención con `@` y autocompletado».
    assert!(listed("@", ENTRADA));
    for keys in ["↑ / ↓", "Tab / Enter", "Esc"] {
        assert!(listed(keys, MENCION), "{keys} is missing from «{MENCION}»");
    }
}

#[test]
fn the_bang_prefix_and_its_ctrl_c_are_in_the_table() {
    // terminal-manager S14: «Prefijo `!comando`».
    assert!(listed("!", ENTRADA) && listed("!", RADAR), "typed first in the input it runs a line; in the radar it opens the Bandeja");
    assert!(SHORTCUTS.iter().any(|s| s.keys == "Ctrl+C" && s.context == ENTRADA && s.about.contains("comando «!»")));
}

#[test]
fn the_keys_of_aethers_questions_are_in_the_table() {
    for keys in ["↑ / ↓", "1 – 4", "Espacio", "Enter", "← / →", "letras", "clic", "Esc", "Ctrl+X"] {
        assert!(listed(keys, CUESTIONARIO), "{keys} is missing from «{CUESTIONARIO}»");
    }
}
