//! Pure-Rust opt-in Ratatui `Buffer` -> in-memory PNG capture for `ui_read(mode: "visual")`.
//!
//! Zero external window access, zero new crate dependencies (uses existing `png = "0.18"`),
//! zero PNG work during `draw()`, and zero disk/SQLite persistence of pixel buffers.
//! Every sensitive pane (`MaskRect`) is overwritten with `theme::SURFACE` + centered label,
//! and every text row is passed through `assistant::redact` BEFORE rasterization.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use std::time::Instant;

use crate::aether::mcp_rpc::ToolImage;
use crate::aether::visible_context::{CapturedCell, CapturedFrame, MaskRect};
use crate::tui::theme;

/// Maximum cell grid rasterized at 8x16 px/cell (`160 * 8 = 1280`, `45 * 16 = 720`).
pub(crate) const MAX_COLS: u16 = 160;
pub(crate) const MAX_ROWS: u16 = 45;
const CELL_W: usize = 8;
const CELL_H: usize = 16;

#[derive(Debug, Clone)]
pub(crate) struct RenderedPng {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub cols: u16,
    pub rows: u16,
    pub masked_regions: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiffRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameDiff {
    pub changed_cells: usize,
    pub changed_rect: Option<DiffRect>,
}

/// Resolve any Ratatui `Color` to exact 24-bit RGB.
pub(crate) fn color_rgb(color: Color, default: (u8, u8, u8)) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Reset => default,
        Color::Black => (0x0b, 0x0d, 0x12),
        Color::Red => (0xe0, 0x5c, 0x5c),
        Color::Green => (0x70, 0xd6, 0xa4),
        Color::Yellow => (0xe9, 0xb8, 0x72),
        Color::Blue => (0x5c, 0x9c, 0xf5),
        Color::Magenta => (0xa8, 0x9b, 0xff),
        Color::Cyan => (0x56, 0xd4, 0xdd),
        Color::Gray => (0xb0, 0xb8, 0xd2),
        Color::DarkGray => (0x64, 0x6c, 0x82),
        Color::LightRed => (0xf0, 0x80, 0x80),
        Color::LightGreen => (0x8c, 0xe8, 0xb8),
        Color::LightYellow => (0xff, 0xd6, 0x78),
        Color::LightBlue => (0x84, 0xb8, 0xff),
        Color::LightMagenta => (0xbc, 0x96, 0xff),
        Color::LightCyan => (0x80, 0xe8, 0xf0),
        Color::White => (0xe8, 0xea, 0xf0),
        Color::Indexed(idx) => indexed_rgb(idx),
    }
}

fn indexed_rgb(idx: u8) -> (u8, u8, u8) {
    const ANSI: [(u8, u8, u8); 16] = [
        (0, 0, 0), (170, 0, 0), (0, 170, 0), (170, 85, 0),
        (0, 0, 170), (170, 0, 170), (0, 170, 170), (170, 170, 170),
        (85, 85, 85), (255, 85, 85), (85, 255, 85), (255, 255, 85),
        (85, 85, 255), (255, 85, 255), (85, 255, 255), (255, 255, 255),
    ];
    if idx < 16 {
        return ANSI[usize::from(idx)];
    }
    if idx >= 232 {
        let g = 8u8.saturating_add((idx - 232).saturating_mul(10));
        return (g, g, g);
    }
    let n = idx - 16;
    let conv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
    (conv(n / 36), conv((n / 6) % 6), conv(n % 6))
}

fn surface_rgb() -> (u8, u8, u8) { color_rgb(theme::SURFACE, (0x14, 0x17, 0x20)) }
fn canvas_rgb() -> (u8, u8, u8) { color_rgb(theme::CANVAS, (0x0b, 0x0d, 0x12)) }
fn text_rgb() -> (u8, u8, u8) { color_rgb(theme::TEXT, (0xe8, 0xea, 0xf0)) }
fn muted_rgb() -> (u8, u8, u8) { color_rgb(theme::MUTED, (0x92, 0x9b, 0xad)) }

/// Lightweight snapshot of the already-painted Ratatui `Buffer`. Called inside `draw()` ONLY when
/// opt-in visual capture is enabled. Performs ZERO PNG encoding.
pub(crate) fn snapshot_buffer(
    buf: &Buffer,
    area: Rect,
    conversation: Option<String>,
    secret_active: bool,
    mask_rects: Vec<MaskRect>,
) -> CapturedFrame {
    let cols = area.width.min(MAX_COLS);
    let rows = area.height.min(MAX_ROWS);
    let def_fg = text_rgb();
    let def_bg = canvas_rgb();
    let mut cells = Vec::with_capacity(usize::from(cols) * usize::from(rows));
    for dy in 0..rows {
        let y = area.y.saturating_add(dy);
        for dx in 0..cols {
            let x = area.x.saturating_add(dx);
            if let Some(cell) = buf.cell((x, y)) {
                let mut fg = color_rgb(cell.fg, def_fg);
                let mut bg = color_rgb(cell.bg, def_bg);
                if cell.modifier.contains(Modifier::REVERSED) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let dim = cell.modifier.contains(Modifier::DIM);
                if dim {
                    fg = blend(fg, bg, 145);
                }
                cells.push(CapturedCell {
                    symbol: cell.symbol().to_owned(),
                    fg,
                    bg,
                    bold: cell.modifier.contains(Modifier::BOLD),
                    dim,
                });
            } else {
                cells.push(CapturedCell {
                    symbol: " ".into(),
                    fg: def_fg,
                    bg: def_bg,
                    bold: false,
                    dim: false,
                });
            }
        }
    }
    let normalized_masks: Vec<MaskRect> = mask_rects
        .into_iter()
        .filter_map(|m| {
            let x0 = m.x.max(area.x);
            let y0 = m.y.max(area.y);
            let x1 = m.x.saturating_add(m.width).min(area.x.saturating_add(cols));
            let y1 = m.y.saturating_add(m.height).min(area.y.saturating_add(rows));
            (x1 > x0 && y1 > y0).then_some(MaskRect {
                x: x0 - area.x,
                y: y0 - area.y,
                width: x1 - x0,
                height: y1 - y0,
                label: m.label,
            })
        })
        .collect();
    CapturedFrame {
        conversation,
        cols,
        rows,
        secret_active,
        captured_at: Instant::now(),
        cells,
        mask_rects: normalized_masks,
    }
}

fn blend(a: (u8, u8, u8), b: (u8, u8, u8), alpha: u16) -> (u8, u8, u8) {
    let inv = 255 - alpha;
    (
        ((u16::from(a.0) * alpha + u16::from(b.0) * inv) / 255) as u8,
        ((u16::from(a.1) * alpha + u16::from(b.1) * inv) / 255) as u8,
        ((u16::from(a.2) * alpha + u16::from(b.2) * inv) / 255) as u8,
    )
}

/// Apply all `MaskRect` overlays and row-level `assistant::redact` BEFORE any pixel rasterization or diffing.
fn prepare_cells(frame: &CapturedFrame) -> (u16, u16, Vec<CapturedCell>, Vec<&'static str>) {
    let cols = frame.cols.min(MAX_COLS);
    let rows = frame.rows.min(MAX_ROWS);
    let total = usize::from(cols) * usize::from(rows);
    let mut cells = frame.cells.clone();
    cells.resize(total, CapturedCell {
        symbol: " ".into(),
        fg: text_rgb(),
        bg: canvas_rgb(),
        bold: false,
        dim: false,
    });
    let mut masked_regions = Vec::new();
    let mask_bg = surface_rgb();
    let mask_fg = muted_rgb();
    for rect in &frame.mask_rects {
        if rect.width == 0 || rect.height == 0 {
            continue;
        }
        let x0 = rect.x.min(cols);
        let y0 = rect.y.min(rows);
        let x1 = rect.x.saturating_add(rect.width).min(cols);
        let y1 = rect.y.saturating_add(rect.height).min(rows);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        if !masked_regions.contains(&rect.label) {
            masked_regions.push(rect.label);
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = usize::from(y) * usize::from(cols) + usize::from(x);
                cells[idx] = CapturedCell {
                    symbol: " ".into(),
                    fg: mask_fg,
                    bg: mask_bg,
                    bold: false,
                    dim: false,
                };
            }
        }
        let label_chars: Vec<char> = rect.label.chars().collect();
        let rw = usize::from(x1 - x0);
        let mid_y = y0 + (y1 - y0) / 2;
        let shown = label_chars.len().min(rw);
        let start_x = usize::from(x0) + (rw.saturating_sub(shown)) / 2;
        for (i, ch) in label_chars.into_iter().take(shown).enumerate() {
            let idx = usize::from(mid_y) * usize::from(cols) + start_x + i;
            if let Some(cell) = cells.get_mut(idx) {
                cell.symbol = ch.to_string();
                cell.fg = mask_fg;
                cell.bg = mask_bg;
                cell.bold = true;
            }
        }
    }
    // Row-level credential redaction: ensures no secret token in any unmasked cell enters pixels.
    let stride = usize::from(cols);
    for y in 0..usize::from(rows) {
        let row_slice = &mut cells[y * stride..(y + 1) * stride];
        let mut line = String::with_capacity(stride);
        for c in row_slice.iter() {
            let ch = c.symbol.chars().next().unwrap_or(' ');
            line.push(if ch.is_control() { ' ' } else { ch });
        }
        let redacted = crate::assistant::redact(&line);
        if redacted != line {
            let red_chars: Vec<char> = redacted.chars().collect();
            for (x, cell) in row_slice.iter_mut().enumerate() {
                let ch = red_chars.get(x).copied().unwrap_or(' ');
                cell.symbol = ch.to_string();
            }
        }
    }
    (cols, rows, cells, masked_regions)
}

/// Compare two captured frames AFTER masking and redaction so hidden panes never leak diffs.
pub(crate) fn diff_frames(prev: &CapturedFrame, curr: &CapturedFrame) -> FrameDiff {
    let (pc, pr, pcells, _) = prepare_cells(prev);
    let (cc, cr, ccells, _) = prepare_cells(curr);
    let max_c = pc.max(cc);
    let max_r = pr.max(cr);
    let mut changed = 0usize;
    let mut min_x = u16::MAX;
    let mut min_y = u16::MAX;
    let mut max_x = 0u16;
    let mut max_y = 0u16;
    for y in 0..max_r {
        for x in 0..max_c {
            let a = (x < pc && y < pr).then(|| &pcells[usize::from(y) * usize::from(pc) + usize::from(x)]);
            let b = (x < cc && y < cr).then(|| &ccells[usize::from(y) * usize::from(cc) + usize::from(x)]);
            if a != b {
                changed += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    let changed_rect = (changed > 0).then(|| DiffRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x + 1,
        height: max_y - min_y + 1,
    });
    FrameDiff { changed_cells: changed, changed_rect }
}

/// Rasterize a masked, redacted `CapturedFrame` into an in-memory RGB PNG (`<= ToolImage::MAX_BYTES`).
pub(crate) fn render_png(frame: &CapturedFrame) -> Result<RenderedPng, String> {
    let (cols, rows, cells, masked_regions) = prepare_cells(frame);
    if cols == 0 || rows == 0 {
        return Err("empty terminal frame".into());
    }
    let width = usize::from(cols) * CELL_W;
    let height = usize::from(rows) * CELL_H;
    let mut rgb = vec![0u8; width * height * 3];
    for cy in 0..usize::from(rows) {
        for cx in 0..usize::from(cols) {
            let cell = &cells[cy * usize::from(cols) + cx];
            draw_cell(&mut rgb, width, cx * CELL_W, cy * CELL_H, cell);
        }
    }
    let mut bytes = encode_rgb_png(&rgb, width as u32, height as u32)?;
    let (mut out_w, mut out_h) = (width as u32, height as u32);
    if bytes.len() > ToolImage::MAX_BYTES {
        // Rare worst-case fallback: 2x downsample so PNG strictly respects `ToolImage::MAX_BYTES`.
        let (hw, hh) = ((width / 2).max(1), (height / 2).max(1));
        let mut small = vec![0u8; hw * hh * 3];
        for y in 0..hh {
            for x in 0..hw {
                let s = ((y * 2) * width + (x * 2)) * 3;
                let d = (y * hw + x) * 3;
                small[d..d + 3].copy_from_slice(&rgb[s..s + 3]);
            }
        }
        bytes = encode_rgb_png(&small, hw as u32, hh as u32)?;
        out_w = hw as u32;
        out_h = hh as u32;
    }
    if bytes.len() > ToolImage::MAX_BYTES {
        return Err(format!("PNG exceeds {} bytes ({})", ToolImage::MAX_BYTES, bytes.len()));
    }
    Ok(RenderedPng { bytes, width: out_w, height: out_h, cols, rows, masked_regions })
}

fn encode_rgb_png(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((rgb.len() / 8).max(4096));
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgb).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

#[inline]
fn put_px(rgb: &mut [u8], stride: usize, x: usize, y: usize, color: (u8, u8, u8)) {
    let i = (y * stride + x) * 3;
    if i + 2 < rgb.len() {
        rgb[i] = color.0;
        rgb[i + 1] = color.1;
        rgb[i + 2] = color.2;
    }
}

fn fill_rect(rgb: &mut [u8], stride: usize, x0: usize, y0: usize, w: usize, h: usize, color: (u8, u8, u8)) {
    for dy in 0..h {
        let row = (y0 + dy) * stride;
        for dx in 0..w {
            let i = (row + x0 + dx) * 3;
            rgb[i] = color.0;
            rgb[i + 1] = color.1;
            rgb[i + 2] = color.2;
        }
    }
}

fn draw_cell(rgb: &mut [u8], stride: usize, ox: usize, oy: usize, cell: &CapturedCell) {
    fill_rect(rgb, stride, ox, oy, CELL_W, CELL_H, cell.bg);
    let Some(ch) = cell.symbol.chars().next() else { return };
    if ch == ' ' || ch == '\0' {
        return;
    }
    let fg = cell.fg;
    // 1. Braille Patterns U+2800..=U+28FF (exact 2x4 dot matrix for mascots & planets).
    if ('\u{2800}'..='\u{28FF}').contains(&ch) {
        let bits = (ch as u32) - 0x2800;
        // Standard Braille bit layout: col 0 -> bits 0,1,2,6; col 1 -> bits 3,4,5,7.
        const MAP: [(u32, usize, usize); 8] = [
            (0, 1, 1), (1, 1, 5), (2, 1, 9), (6, 1, 13),
            (3, 5, 1), (4, 5, 5), (5, 5, 9), (7, 5, 13),
        ];
        for (bit, dx, dy) in MAP {
            if (bits & (1 << bit)) != 0 {
                fill_rect(rgb, stride, ox + dx, oy + dy, 2, 3, fg);
            }
        }
        return;
    }
    // 2. Block, half-block, shade, and quadrant characters.
    if draw_block_or_shade(rgb, stride, ox, oy, ch, fg) {
        return;
    }
    // 3. Box-drawing lines & corners.
    if draw_box(rgb, stride, ox, oy, ch, fg) {
        return;
    }
    // 4. Embedded 8x8 -> 8x16 Latin-1 & Aether symbol bitmap font.
    let rows8 = glyph_8x8(ch);
    for (r, &bits) in rows8.iter().enumerate() {
        if bits == 0 {
            continue;
        }
        let bits = if cell.bold { bits | (bits >> 1) } else { bits };
        let y_top = oy + r * 2;
        for c in 0..8 {
            if (bits & (0x80 >> c)) != 0 {
                put_px(rgb, stride, ox + c, y_top, fg);
                put_px(rgb, stride, ox + c, y_top + 1, fg);
            }
        }
    }
}

fn draw_block_or_shade(rgb: &mut [u8], stride: usize, ox: usize, oy: usize, ch: char, fg: (u8, u8, u8)) -> bool {
    match ch {
        '█' => fill_rect(rgb, stride, ox, oy, 8, 16, fg),
        '▀' => fill_rect(rgb, stride, ox, oy, 8, 8, fg),
        '▄' => fill_rect(rgb, stride, ox, oy + 8, 8, 8, fg),
        '▌' => fill_rect(rgb, stride, ox, oy, 4, 16, fg),
        '▐' => fill_rect(rgb, stride, ox + 4, oy, 4, 16, fg),
        '▁'..='▇' => {
            let h = ((ch as usize - '▁' as usize) + 1) * 2;
            fill_rect(rgb, stride, ox, oy + (16 - h), 8, h, fg);
        }
        '▉'..='▏' => {
            let w = 7usize.saturating_sub(ch as usize - '▉' as usize).clamp(1, 7);
            fill_rect(rgb, stride, ox, oy, w, 16, fg);
        }
        '░' => {
            for y in 0..16 {
                for x in 0..8 {
                    if (x + y * 2) % 4 == 0 { put_px(rgb, stride, ox + x, oy + y, fg); }
                }
            }
        }
        '▒' => {
            for y in 0..16 {
                for x in 0..8 {
                    if (x + y) % 2 == 0 { put_px(rgb, stride, ox + x, oy + y, fg); }
                }
            }
        }
        '▓' => {
            for y in 0..16 {
                for x in 0..8 {
                    if (x + y * 2) % 4 != 0 { put_px(rgb, stride, ox + x, oy + y, fg); }
                }
            }
        }
        '▖' => fill_rect(rgb, stride, ox, oy + 8, 4, 8, fg),
        '▗' => fill_rect(rgb, stride, ox + 4, oy + 8, 4, 8, fg),
        '▘' => fill_rect(rgb, stride, ox, oy, 4, 8, fg),
        '▝' => fill_rect(rgb, stride, ox + 4, oy, 4, 8, fg),
        '▙' => { fill_rect(rgb, stride, ox, oy, 4, 16, fg); fill_rect(rgb, stride, ox + 4, oy + 8, 4, 8, fg); }
        '▚' => { fill_rect(rgb, stride, ox, oy, 4, 8, fg); fill_rect(rgb, stride, ox + 4, oy + 8, 4, 8, fg); }
        '▛' => { fill_rect(rgb, stride, ox, oy, 8, 8, fg); fill_rect(rgb, stride, ox, oy + 8, 4, 8, fg); }
        '▜' => { fill_rect(rgb, stride, ox, oy, 8, 8, fg); fill_rect(rgb, stride, ox + 4, oy + 8, 4, 8, fg); }
        '▞' => { fill_rect(rgb, stride, ox + 4, oy, 4, 8, fg); fill_rect(rgb, stride, ox, oy + 8, 4, 8, fg); }
        '▟' => { fill_rect(rgb, stride, ox + 4, oy, 4, 16, fg); fill_rect(rgb, stride, ox, oy + 8, 4, 8, fg); }
        _ => return false,
    }
    true
}

fn draw_box(rgb: &mut [u8], stride: usize, ox: usize, oy: usize, ch: char, fg: (u8, u8, u8)) -> bool {
    // Bitmask: 1=left, 2=right, 4=up, 8=down, 16=heavy
    let mask: u8 = match ch {
        '─' | '┄' | '┈' => 1 | 2,
        '━' => 1 | 2 | 16,
        '│' | '┆' | '┊' => 4 | 8,
        '┃' => 4 | 8 | 16,
        '┌' | '╭' | '╔' => 2 | 8,
        '┐' | '╮' | '╗' => 1 | 8,
        '└' | '╰' | '╚' => 2 | 4,
        '┘' | '╯' | '╝' => 1 | 4,
        '├' | '╠' => 2 | 4 | 8,
        '┤' | '╣' => 1 | 4 | 8,
        '┬' | '╦' => 1 | 2 | 8,
        '┴' | '╩' => 1 | 2 | 4,
        '┼' | '╬' => 1 | 2 | 4 | 8,
        '═' => 1 | 2 | 16,
        '║' => 4 | 8 | 16,
        _ => return false,
    };
    let thick = if (mask & 16) != 0 { 2 } else { 1 };
    if (mask & 1) != 0 { fill_rect(rgb, stride, ox, oy + 7, 4 + thick, thick, fg); }
    if (mask & 2) != 0 { fill_rect(rgb, stride, ox + 3, oy + 7, 5, thick, fg); }
    if (mask & 4) != 0 { fill_rect(rgb, stride, ox + 3, oy, thick, 8 + thick, fg); }
    if (mask & 8) != 0 { fill_rect(rgb, stride, ox + 3, oy + 7, thick, 9, fg); }
    true
}

/// Compact embedded 8x8 bitmap font (ASCII printable + Spanish Latin-1 + Aether UI icons).
fn glyph_8x8(ch: char) -> [u8; 8] {
    match ch {
        '!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        '"' => [0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00],
        '#' => [0x24, 0x7e, 0x24, 0x24, 0x7e, 0x24, 0x00, 0x00],
        '$' => [0x18, 0x3e, 0x60, 0x3c, 0x06, 0x7c, 0x18, 0x00],
        '%' => [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00],
        '&' => [0x38, 0x44, 0x38, 0x4c, 0x48, 0x36, 0x00, 0x00],
        '\'' => [0x18, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00],
        '(' => [0x0c, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0c, 0x00],
        ')' => [0x30, 0x18, 0x0c, 0x0c, 0x0c, 0x18, 0x30, 0x00],
        '*' => [0x00, 0x66, 0x3c, 0xff, 0x3c, 0x66, 0x00, 0x00],
        '+' => [0x00, 0x18, 0x18, 0x7e, 0x18, 0x18, 0x00, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30],
        '-' => [0x00, 0x00, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        '/' => [0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00],
        '0' => [0x3c, 0x66, 0x6e, 0x76, 0x66, 0x66, 0x3c, 0x00],
        '1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00],
        '2' => [0x3c, 0x66, 0x06, 0x1c, 0x30, 0x60, 0x7e, 0x00],
        '3' => [0x3c, 0x66, 0x06, 0x1c, 0x06, 0x66, 0x3c, 0x00],
        '4' => [0x0c, 0x1c, 0x3c, 0x6c, 0x7e, 0x0c, 0x0c, 0x00],
        '5' => [0x7e, 0x60, 0x7c, 0x06, 0x06, 0x66, 0x3c, 0x00],
        '6' => [0x3c, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x3c, 0x00],
        '7' => [0x7e, 0x06, 0x0c, 0x18, 0x18, 0x18, 0x18, 0x00],
        '8' => [0x3c, 0x66, 0x66, 0x3c, 0x66, 0x66, 0x3c, 0x00],
        '9' => [0x3c, 0x66, 0x66, 0x3e, 0x06, 0x0c, 0x38, 0x00],
        ':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        ';' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00],
        '<' => [0x06, 0x0c, 0x18, 0x30, 0x18, 0x0c, 0x06, 0x00],
        '=' => [0x00, 0x00, 0x7e, 0x00, 0x7e, 0x00, 0x00, 0x00],
        '>' => [0x60, 0x30, 0x18, 0x0c, 0x18, 0x30, 0x60, 0x00],
        '?' => [0x3c, 0x66, 0x06, 0x1c, 0x18, 0x00, 0x18, 0x00],
        '@' => [0x3c, 0x66, 0x6e, 0x6e, 0x60, 0x62, 0x3c, 0x00],
        'A' | 'Á' => [0x18, 0x3c, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x00],
        'B' => [0x7c, 0x66, 0x66, 0x7c, 0x66, 0x66, 0x7c, 0x00],
        'C' => [0x3c, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3c, 0x00],
        'D' => [0x78, 0x6c, 0x66, 0x66, 0x66, 0x6c, 0x78, 0x00],
        'E' | 'É' => [0x7e, 0x60, 0x60, 0x78, 0x60, 0x60, 0x7e, 0x00],
        'F' => [0x7e, 0x60, 0x60, 0x78, 0x60, 0x60, 0x60, 0x00],
        'G' => [0x3c, 0x66, 0x60, 0x6e, 0x66, 0x66, 0x3e, 0x00],
        'H' => [0x66, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x66, 0x00],
        'I' | 'Í' => [0x3c, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00],
        'J' => [0x1e, 0x0c, 0x0c, 0x0c, 0x6c, 0x6c, 0x38, 0x00],
        'K' => [0x66, 0x6c, 0x78, 0x70, 0x78, 0x6c, 0x66, 0x00],
        'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7e, 0x00],
        'M' => [0x63, 0x77, 0x7f, 0x6b, 0x63, 0x63, 0x63, 0x00],
        'N' => [0x66, 0x76, 0x7e, 0x7e, 0x6e, 0x66, 0x66, 0x00],
        'Ñ' => [0x3c, 0x00, 0x66, 0x76, 0x7e, 0x6e, 0x66, 0x00],
        'O' | 'Ó' => [0x3c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00],
        'P' => [0x7c, 0x66, 0x66, 0x7c, 0x60, 0x60, 0x60, 0x00],
        'Q' => [0x3c, 0x66, 0x66, 0x66, 0x6a, 0x6c, 0x36, 0x00],
        'R' => [0x7c, 0x66, 0x66, 0x7c, 0x6c, 0x66, 0x66, 0x00],
        'S' => [0x3c, 0x66, 0x60, 0x3c, 0x06, 0x66, 0x3c, 0x00],
        'T' => [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        'U' | 'Ú' | 'Ü' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00],
        'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x18, 0x00],
        'W' => [0x63, 0x63, 0x63, 0x6b, 0x7f, 0x77, 0x63, 0x00],
        'X' => [0x66, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x66, 0x00],
        'Y' => [0x66, 0x66, 0x66, 0x3c, 0x18, 0x18, 0x18, 0x00],
        'Z' => [0x7e, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x7e, 0x00],
        '[' => [0x3c, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3c, 0x00],
        '\\' => [0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x00, 0x00],
        ']' => [0x3c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x3c, 0x00],
        '^' => [0x18, 0x3c, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x00],
        '`' => [0x30, 0x18, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00],
        'a' => [0x00, 0x00, 0x3c, 0x06, 0x3e, 0x66, 0x3e, 0x00],
        'á' => [0x0c, 0x18, 0x3c, 0x06, 0x3e, 0x66, 0x3e, 0x00],
        'b' => [0x60, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x7c, 0x00],
        'c' => [0x00, 0x00, 0x3c, 0x60, 0x60, 0x66, 0x3c, 0x00],
        'd' => [0x06, 0x06, 0x3e, 0x66, 0x66, 0x66, 0x3e, 0x00],
        'e' => [0x00, 0x00, 0x3c, 0x66, 0x7e, 0x60, 0x3c, 0x00],
        'é' => [0x0c, 0x18, 0x3c, 0x66, 0x7e, 0x60, 0x3c, 0x00],
        'f' => [0x1c, 0x30, 0x7c, 0x30, 0x30, 0x30, 0x30, 0x00],
        'g' => [0x00, 0x00, 0x3e, 0x66, 0x66, 0x3e, 0x06, 0x3c],
        'h' => [0x60, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x00],
        'i' => [0x18, 0x00, 0x38, 0x18, 0x18, 0x18, 0x3c, 0x00],
        'í' => [0x0c, 0x18, 0x38, 0x18, 0x18, 0x18, 0x3c, 0x00],
        'j' => [0x0c, 0x00, 0x1c, 0x0c, 0x0c, 0x0c, 0x6c, 0x38],
        'k' => [0x60, 0x60, 0x66, 0x6c, 0x78, 0x6c, 0x66, 0x00],
        'l' => [0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00],
        'm' => [0x00, 0x00, 0x76, 0x7f, 0x6b, 0x63, 0x63, 0x00],
        'n' => [0x00, 0x00, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x00],
        'ñ' => [0x3c, 0x00, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x00],
        'o' => [0x00, 0x00, 0x3c, 0x66, 0x66, 0x66, 0x3c, 0x00],
        'ó' => [0x0c, 0x18, 0x3c, 0x66, 0x66, 0x66, 0x3c, 0x00],
        'p' => [0x00, 0x00, 0x7c, 0x66, 0x66, 0x7c, 0x60, 0x60],
        'q' => [0x00, 0x00, 0x3e, 0x66, 0x66, 0x3e, 0x06, 0x06],
        'r' => [0x00, 0x00, 0x7c, 0x66, 0x60, 0x60, 0x60, 0x00],
        's' => [0x00, 0x00, 0x3e, 0x60, 0x3c, 0x06, 0x7c, 0x00],
        't' => [0x30, 0x30, 0x7c, 0x30, 0x30, 0x36, 0x1c, 0x00],
        'u' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x00],
        'ú' => [0x0c, 0x18, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x00],
        'ü' => [0x24, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x00],
        'v' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3c, 0x18, 0x00],
        'w' => [0x00, 0x00, 0x63, 0x6b, 0x7f, 0x77, 0x63, 0x00],
        'x' => [0x00, 0x00, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x00],
        'y' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3e, 0x06, 0x3c],
        'z' => [0x00, 0x00, 0x7e, 0x0c, 0x18, 0x30, 0x7e, 0x00],
        '{' => [0x0e, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0e, 0x00],
        '|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        '}' => [0x70, 0x18, 0x18, 0x0e, 0x18, 0x18, 0x70, 0x00],
        '~' => [0x00, 0x32, 0x4c, 0x00, 0x00, 0x00, 0x00, 0x00],
        '¿' => [0x18, 0x00, 0x18, 0x38, 0x60, 0x66, 0x3c, 0x00],
        '¡' => [0x18, 0x00, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        '«' => [0x00, 0x12, 0x24, 0x48, 0x24, 0x12, 0x00, 0x00],
        '»' => [0x00, 0x48, 0x24, 0x12, 0x24, 0x48, 0x00, 0x00],
        '·' | '•' => [0x00, 0x00, 0x18, 0x3c, 0x18, 0x00, 0x00, 0x00],
        '…' => [0x00, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x00, 0x00],
        '●' => [0x00, 0x3c, 0x7e, 0x7e, 0x7e, 0x3c, 0x00, 0x00],
        '○' | '◌' => [0x00, 0x3c, 0x42, 0x42, 0x42, 0x3c, 0x00, 0x00],
        '◐' | '◔' => [0x00, 0x3c, 0x72, 0x72, 0x72, 0x3c, 0x00, 0x00],
        '◆' => [0x18, 0x3c, 0x7e, 0xff, 0x7e, 0x3c, 0x18, 0x00],
        '◇' | '◈' => [0x18, 0x24, 0x42, 0x99, 0x42, 0x24, 0x18, 0x00],
        '✻' | '✦' | '✧' => [0x18, 0x5a, 0x3c, 0xff, 0x3c, 0x5a, 0x18, 0x00],
        '⬡' => [0x3c, 0x66, 0xc3, 0xc3, 0xc3, 0x66, 0x3c, 0x00],
        '❀' => [0x24, 0x7e, 0x5a, 0x7e, 0x5a, 0x7e, 0x24, 0x00],
        'ϟ' => [0x1c, 0x30, 0x7c, 0x18, 0x30, 0x60, 0x00, 0x00],
        '✕' | '×' => [0x00, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x00, 0x00],
        '✓' => [0x02, 0x06, 0x0c, 0x58, 0x70, 0x20, 0x00, 0x00],
        '❯' | '›' => [0x30, 0x18, 0x0c, 0x18, 0x30, 0x00, 0x00, 0x00],
        '→' => [0x00, 0x08, 0x04, 0x7e, 0x04, 0x08, 0x00, 0x00],
        '←' => [0x00, 0x10, 0x20, 0x7e, 0x20, 0x10, 0x00, 0x00],
        '↑' => [0x18, 0x3c, 0x7e, 0x18, 0x18, 0x18, 0x00, 0x00],
        '↓' => [0x18, 0x18, 0x18, 0x7e, 0x3c, 0x18, 0x00, 0x00],
        '↗' => [0x3e, 0x06, 0x0a, 0x12, 0x20, 0x40, 0x00, 0x00],
        '±' => [0x18, 0x18, 0x7e, 0x18, 0x18, 0x00, 0x7e, 0x00],
        _ => [0x7e, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7e, 0x00],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    fn decode_rgb(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = dec.read_info().expect("valid PNG");
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut out).expect("PNG frame");
        out.truncate(info.buffer_size());
        (info.width, info.height, out)
    }

    #[test]
    fn renders_valid_png_with_rgb_braille_halfblocks_box_and_size_bound() {
        let area = Rect::new(0, 0, 40, 12);
        let mut buf = Buffer::empty(area);
        buf.set_string(0, 0, "┌─ Aether ✻ ⣿ ▀▄░▒▓ ─┐", Style::new().fg(Color::Rgb(0x56, 0xd4, 0xdd)).bg(Color::Rgb(0x0b, 0x0d, 0x12)));
        buf.set_string(2, 3, "⠁⢀", Style::new().fg(Color::Rgb(0xff, 0xd6, 0x78)).bg(Color::Rgb(0x0b, 0x0d, 0x12)));

        let frame = snapshot_buffer(&buf, area, Some("chat-1".into()), false, vec![]);
        let rendered = render_png(&frame).expect("PNG renders");
        assert!(rendered.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(rendered.bytes.len() <= ToolImage::MAX_BYTES, "PNG size {}", rendered.bytes.len());
        assert_eq!((rendered.width, rendered.height), (320, 192));
        let (w, h, rgb) = decode_rgb(&rendered.bytes);
        assert_eq!((w, h), (320, 192));

        // Verify Braille dot 1 (`⠁` at cell (2,3)) lit top-left pixel in gold RGB (255,214,120).
        let px_idx = ((3 * 16 + 1) * 320 + (2 * 8 + 1)) * 3;
        assert_eq!(&rgb[px_idx..px_idx + 3], &[0xff, 0xd6, 0x78]);
        // Verify Braille dot 8 (`⢀` at cell (3,3)) lit bottom-right pixel in gold RGB, top-left stays canvas.
        let px_top = ((3 * 16 + 1) * 320 + (3 * 8 + 1)) * 3;
        let px_bot = ((3 * 16 + 13) * 320 + (3 * 8 + 5)) * 3;
        assert_eq!(&rgb[px_top..px_top + 3], &[0x0b, 0x0d, 0x12]);
        assert_eq!(&rgb[px_bot..px_bot + 3], &[0xff, 0xd6, 0x78]);
    }

    #[test]
    fn masks_sensitive_panes_and_redacts_secrets_before_rasterization_and_diffing() {
        let area = Rect::new(0, 0, 50, 8);
        let mut buf1 = Buffer::empty(area);
        buf1.set_string(0, 0, "Header ok", Style::new().fg(theme::TEXT).bg(theme::CANVAS));
        buf1.set_string(0, 2, "SECRET_TERM_LINE_1", Style::new().fg(Color::Rgb(0xff, 0x00, 0x00)).bg(Color::Rgb(0x20, 0x00, 0x00)));
        buf1.set_string(0, 6, "token=sk-live-secret-999999", Style::new().fg(theme::TEXT).bg(theme::CANVAS));

        let mut buf2 = buf1.clone();
        // Mutate ONLY inside the masked terminal region.
        buf2.set_string(0, 2, "DIFFERENT_SECRET_2", Style::new().fg(Color::Rgb(0x00, 0xff, 0x00)).bg(Color::Rgb(0x00, 0x20, 0x00)));

        let mask = MaskRect { x: 0, y: 1, width: 50, height: 4, label: "[Terminal oculta]" };
        let f1 = snapshot_buffer(&buf1, area, Some("c1".into()), false, vec![mask]);
        let f2 = snapshot_buffer(&buf2, area, Some("c1".into()), false, vec![mask]);

        // Diff inside a masked region MUST report 0 changed cells!
        let diff = diff_frames(&f1, &f2);
        assert_eq!(diff.changed_cells, 0);
        assert!(diff.changed_rect.is_none());

        // Masked cells replaced with SURFACE background & centered label, red/green terminal pixels gone!
        let (_, _, cells, regions) = prepare_cells(&f1);
        assert_eq!(regions, vec!["[Terminal oculta]"]);
        let row6: String = cells[6 * 50..7 * 50].iter().map(|c| c.symbol.as_str()).collect();
        assert!(!row6.contains("sk-live-secret-999999"), "row redaction must strip secrets: {row6}");

        let rendered = render_png(&f1).unwrap();
        let (_, _, rgb) = decode_rgb(&rendered.bytes);
        let masked_px = ((2 * 16) * (50 * 8)) * 3;
        assert_eq!(&rgb[masked_px..masked_px + 3], &[0x14, 0x17, 0x20], "masked region uses theme::SURFACE");

        // Unmasked change IS detected with exact bounding rect.
        let mut buf3 = buf1.clone();
        buf3.set_string(0, 0, "Header XX", Style::new().fg(theme::TEXT).bg(theme::CANVAS));
        let f3 = snapshot_buffer(&buf3, area, Some("c1".into()), false, vec![mask]);
        let diff2 = diff_frames(&f1, &f3);
        assert_eq!(diff2.changed_cells, 2);
        assert_eq!(diff2.changed_rect, Some(DiffRect { x: 7, y: 0, width: 2, height: 1 }));
    }

    #[test]
    fn dimensions_are_capped_at_1280x720() {
        let area = Rect::new(0, 0, 220, 70);
        let buf = Buffer::empty(area);
        let frame = snapshot_buffer(&buf, area, Some("c1".into()), false, vec![]);
        let rendered = render_png(&frame).unwrap();
        assert!(rendered.width <= 1280 && rendered.height <= 720, "{}x{}", rendered.width, rendered.height);
        assert!(rendered.bytes.len() <= ToolImage::MAX_BYTES);
    }

    #[test]
    fn non_zero_origin_viewport_aligns_mask_rects_with_frame_cells() {
        let area = Rect::new(5, 3, 40, 8);
        let mut buf = Buffer::empty(area);
        buf.set_string(5, 3, "Visible top row", Style::new().fg(theme::TEXT).bg(theme::CANVAS));
        buf.set_string(5, 5, "SECRET_OFFSET_TERMINAL", Style::new().fg(Color::Rgb(0xff, 0x00, 0x00)).bg(theme::CANVAS));
        let mask = MaskRect { x: 5, y: 5, width: 40, height: 3, label: "[Terminal oculta]" };
        let frame = snapshot_buffer(&buf, area, Some("c1".into()), false, vec![mask]);
        assert_eq!(frame.mask_rects, vec![MaskRect { x: 0, y: 2, width: 40, height: 3, label: "[Terminal oculta]" }]);
        let (_, _, cells, regions) = prepare_cells(&frame);
        assert_eq!(regions, vec!["[Terminal oculta]"]);
        let row0: String = cells[0..40].iter().map(|c| c.symbol.as_str()).collect();
        let row2: String = cells[2 * 40..3 * 40].iter().map(|c| c.symbol.as_str()).collect();
        assert!(row0.contains("Visible top row"), "{row0}");
        assert!(!row2.contains("SECRET_OFFSET_TERMINAL"), "offset mask must redact row 2: {row2}");
    }
}
