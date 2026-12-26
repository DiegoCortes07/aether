//! Translate only the right pane. Other themes still get their normal repaint.
use super::{theme, Buffer, Color, Rect, NIGHT};

pub(in crate::tui) fn ink(colour: Color) -> Color {
    match colour {
        NIGHT => Color::Rgb(0x0d, 0x0f, 0x14),
        theme::SURFACE | theme::USER_BG | theme::PILL_BG => Color::Rgb(0x15, 0x18, 0x20),
        theme::TEXT => Color::Rgb(0xe6, 0xe8, 0xef),
        theme::MUTED => Color::Rgb(0x85, 0x8b, 0x9c),
        theme::LAVENDER | theme::FOCUS => Color::Rgb(0xb4, 0xa0, 0xff),
        theme::EMERALD => Color::Rgb(0x75, 0xc9, 0xa3),
        theme::AMBER => Color::Rgb(0xe5, 0xb5, 0x67),
        // RUBY is already #F08080.
        other => other,
    }
}

pub(in crate::tui) fn finish_chat(buf: &mut Buffer, area: Rect) {
    if theme::active_theme() != theme::theme_names()[0] { return; }
    let area = area.intersection(buf.area);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let cell = &mut buf[(x, y)];
            cell.fg = ink(cell.fg);
            cell.bg = ink(cell.bg);
        }
    }
}
