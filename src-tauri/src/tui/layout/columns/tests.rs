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

#[test]
fn wide_layout_width_arithmetic_handles_the_largest_terminal_dimension() {
    replace(Preference::default());
    let panels = super::super::rail(Rect::new(0, 0, u16::MAX, 48), 1).unwrap();
    assert!(panels.radar.right() <= u16::MAX);
    assert!(panels.aether.right() <= u16::MAX);
    assert!(panels.quota.right() <= u16::MAX);
    assert!(panels.aether.width > 0);
}
