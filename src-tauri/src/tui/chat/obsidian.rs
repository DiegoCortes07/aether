//! Translate only the right pane. Other themes still get their normal repaint.
use super::{theme, Buffer, Color, Rect, NIGHT};

#[inline]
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
    if !theme::is_default() { return; }
    let area = area.intersection(buf.area);
    if area.is_empty() { return; }
    let stride = usize::from(buf.area.width);
    let x_off = usize::from(area.x - buf.area.x);
    let w = usize::from(area.width);
    let y0 = usize::from(area.y - buf.area.y);
    let y1 = usize::from(area.bottom() - buf.area.y);
    let mut last_fg = (Color::Reset, Color::Reset);
    let mut last_bg = (Color::Reset, Color::Reset);
    for row in y0..y1 {
        let start = row * stride + x_off;
        for cell in &mut buf.content[start..start + w] {
            if cell.fg != Color::Reset {
                if cell.fg == last_fg.0 {
                    cell.fg = last_fg.1;
                } else {
                    let mapped = ink(cell.fg);
                    last_fg = (cell.fg, mapped);
                    cell.fg = mapped;
                }
            }
            if cell.bg != Color::Reset {
                if cell.bg == last_bg.0 {
                    cell.bg = last_bg.1;
                } else {
                    let mapped = ink(cell.bg);
                    last_bg = (cell.bg, mapped);
                    cell.bg = mapped;
                }
            }
        }
    }
}
