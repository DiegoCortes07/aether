use super::*;

#[test]
fn named_presets_keep_the_requested_three_column_ratios() {
    assert_eq!(Preset::Conversation.ratios(), (18, 64, 18));
    assert_eq!(Preset::Focus.ratios(), (0, 100, 0));
    assert_eq!(Preset::Supervision.ratios(), (28, 44, 28));
    assert_eq!(Preset::Reading.ratios(), (0, 75, 25));
    assert_eq!(Preset::Development.ratios(), (20, 55, 25));
    assert_eq!(Preference::preset(Preset::Reading).ratios(), (0, 75, 25));
}

#[test]
fn malformed_or_unsafe_saved_ratios_are_rejected() {
    for value in [
        json!({"preset":"reading","left":0,"right":25}),
        json!({"preset":"unknown","left":18,"right":18}),
        json!({"preset":"custom","left":81,"right":0}),
        json!({"preset":"custom","left":45,"right":45}),
        json!({"preset":"focus","left":0,"right":0,"restore_left":255}),
    ] {
        let parsed = Preference::from_value(&value);
        if value["preset"] == "reading" {
            assert_eq!(parsed.unwrap().ratios(), (0, 75, 25));
        } else {
            assert!(parsed.is_none(), "unsafe saved setting accepted: {value}");
        }
    }
}

#[test]
fn collapsing_and_restoring_a_side_preserves_the_center_and_prior_width() {
    let original = Preference::preset(Preset::Supervision);
    let collapsed = toggled(original, Side::Left);
    assert_eq!(collapsed.ratios(), (0, 72, 28));
    let restored = toggled(collapsed, Side::Left);
    assert_eq!(restored.ratios(), (28, 44, 28));
}

#[test]
fn drag_state_targets_the_divider_and_clamps_to_keep_a_chat_column() {
    let panels = Panels {
        hud: Rect::default(),
        radar: Rect::new(0, 0, 28, 20),
        quota: Rect::new(90, 0, 28, 20),
        detail: Rect::default(),
        aether: Rect::new(31, 0, 58, 20),
        input: Rect::default(),
    };
    assert_eq!(divider_at(&panels, 30), Some(Side::Left));
    assert_eq!(divider_at(&panels, 89), Some(Side::Right));
    assert_eq!(divider_at(&panels, 50), None);

    let mut drag = DragState::default();
    assert!(drag.begin(&panels, 89));
    assert!(drag.move_to(Rect::new(0, 0, 100, 40), 90));
    assert_eq!(current().right, 10, "the right share is measured from the right edge");
    assert_eq!(toggled(toggled(current(), Side::Right), Side::Right).right, 10);
    assert!(drag.begin(&panels, 30));
    assert!(drag.move_to(Rect::new(0, 0, 100, 40), 99));
    assert!(
        current().ratios().1 >= 20,
        "drag must preserve at least twenty percent for chat"
    );
    assert!(
        !drag.move_to(Rect::new(0, 0, 0, 40), 0),
        "zero-width areas are ignored"
    );
}

#[test]
fn collapsed_presets_keep_the_chat_in_bounds_and_remove_the_collapsed_panel() {
    let area = Rect::new(0, 0, 240, 48);
    for preset in [Preset::Focus, Preset::Reading] {
        replace(Preference::preset(preset));
        let panels = super::super::rail(area, 1).unwrap();
        assert_eq!(panels.radar.width, 0, "left rail hidden in {preset:?}");
        assert!(super::super::is_rail(&panels), "hiding the left side must not disable Riel");
        let hidden_chat = Panels { aether: Rect::default(), ..panels };
        assert!(!super::super::is_rail(&hidden_chat), "full-screen panes do not show the chat");
        assert!(panels.aether.width > 0);
        assert!(panels.aether.right() <= area.right());
        assert_eq!(panels.quota.width > 0, preset == Preset::Reading);
    }
}

/// The rail interface for the length of a test.
struct Rail;
impl Rail {
    fn on() -> Self {
        crate::tui::interface::set(crate::tui::interface::Interface::Rail);
        Self
    }
}
impl Drop for Rail {
    fn drop(&mut self) {
        crate::tui::interface::set(crate::tui::interface::Interface::Classic);
        replace(Preference::default());
    }
}

/// The conversation is read in a centred column, never wider than `READING_MAX`, whatever the columns beside it, and the
/// composer's box stands on that very column.
#[test]
fn the_conversation_is_read_in_a_centred_column_and_the_composer_stands_on_it() {
    let _rail = Rail::on();
    for preset in Preset::ALL {
        replace(Preference::preset(preset));
        for width in 100..=320 {
            let panels = super::super::rail(Rect::new(0, 0, width, 48), 1).unwrap();
            let inner = Rect::new(panels.aether.x + 1, panels.aether.y + 1, panels.aether.width - 2, panels.aether.height - 2);
            let body = crate::tui::universe::layout(inner).body;
            let composer = super::super::input_box(panels.input);
            let name = format!("{preset:?} at {width}");
            assert_eq!((composer.x, composer.width), (body.x, body.width), "{name}");
            assert!(body.width <= super::super::READING_MAX, "{name}: {body:?}");
            assert!((body.x - inner.x).abs_diff(inner.right() - body.right()) <= 1, "{name}: centred, {body:?} in {inner:?}");
            assert!(inner.width < 108 || body.width == super::super::READING_MAX, "{name}: no column is wasted, {body:?} in {inner:?}");
        }
    }
}

#[test]
fn the_classic_interface_keeps_every_column_of_its_panel() {
    let panel = Rect::new(3, 2, 180, 30);
    assert_eq!(super::super::reading(panel), panel);
}

/// Concentration is the conversation alone, and the key that enters it gives back the columns it hid: a preset under its
/// own name, a split set by hand as it was. F7 and Alt+2 do the same.
#[test]
fn concentration_is_left_with_its_own_key_for_the_columns_it_hid() {
    let _rail = Rail::on();
    let f7 = KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE);
    let alt2 = KeyEvent::new(KeyCode::Char('2'), KeyModifiers::ALT);
    let by_hand = Preference { preset: Preset::Custom, left: 22, right: 31, restore_left: 22, restore_right: 31 };
    let half = Preference { preset: Preset::Custom, left: 0, right: 31, restore_left: 18, restore_right: 31 };
    for before in [Preference::preset(Preset::Conversation), Preference::preset(Preset::Supervision), Preference::preset(Preset::Reading), by_hand, half] {
        for (enter, leave) in [(f7, f7), (alt2, f7), (f7, alt2), (alt2, alt2)] {
            replace(before);
            assert!(is_key(enter) && handle_key(enter).is_some());
            assert!(focused(), "{before:?}");
            assert_eq!(current().ratios(), (0, 100, 0));
            // Saved and read back by the next start, it still knows the way out.
            let read = Preference::from_value(&current().to_value()).expect("a saved concentration is valid");
            assert_eq!(read, current());
            handle_key(leave);
            assert_eq!((current().preset, current().ratios()), (before.preset, before.ratios()), "back from concentration");
        }
    }
    // One saved before it remembered anything leaves for the conversation's own columns.
    replace(Preference::from_value(&json!({"preset":"focus","left":0,"right":0,"restore_left":18,"restore_right":18})).unwrap());
    handle_key(f7);
    assert_eq!(current(), Preference::default());
}

/// Concentration entered with a side already hidden remembers no width for it: opening that side gives it its usual one.
#[test]
fn a_side_hidden_before_concentration_still_opens_with_its_key() {
    replace(Preference::preset(Preset::Reading));
    let _ = toggle_focus();
    let _ = toggle(Side::Left);
    assert_eq!(current().left, DEFAULT.left);
    assert!(!focused(), "a column beside the chat is not concentration");
    replace(Preference::default());
}

/// Only its own keys are taken from the chat: a letter with Alt, or F7 with a modifier, goes where it went.
#[test]
fn the_column_keys_are_f7_and_alt_with_a_digit_or_a_bracket() {
    for key in ['1', '2', '3', '4', '5', '[', ']'] {
        assert!(is_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::ALT)), "{key}");
        assert!(!is_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)), "{key}");
    }
    assert!(!is_key(KeyEvent::new(KeyCode::Char('6'), KeyModifiers::ALT)));
    assert!(!is_key(KeyEvent::new(KeyCode::F(7), KeyModifiers::SHIFT)));
}

#[test]
fn wide_layout_width_arithmetic_handles_the_largest_terminal_dimension() {
    replace(Preference::default());
    let panels = super::super::rail(Rect::new(0, 0, u16::MAX, 48), 1).unwrap();
    assert!(panels.radar.right() <= u16::MAX);
    assert!(panels.aether.right() <= u16::MAX);
    assert!(panels.quota.right() <= u16::MAX);
    assert!(panels.aether.width > 0);
}
