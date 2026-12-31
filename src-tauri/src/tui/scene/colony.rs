//! The strip of the design Colonia: a sky with the sun low over two ranges of hills, the ground, a dome for each agent
//! and a tank for each quota.
use super::{dress, mix, noise, ramp, Picture, Sheet, WHITE};
use crate::tui::theme::Tones;
use ratatui::style::Color;
use std::cell::RefCell;
use std::rc::Rc;

/// Rows of pixels from the ground to the bottom of the strip.
const SOIL: i32 = 5;
/// The radius of the dome of an agent at work, and of one that rests.
pub(in crate::tui) const DOME: i32 = 8;
pub(in crate::tui) const HUT: i32 = 2;
/// Columns and rows of pixels of a tank.
pub(in crate::tui) const TANK_COLS: i32 = 7;
const TANK_PIXELS: i32 = 14;

type Key = (&'static str, u16, u16);

thread_local! {
    static DRAWN: RefCell<Option<(Key, Rc<Picture>)>> = const { RefCell::new(None) };
}

/// The first row of pixels of the ground in a strip `rows` cells tall.
pub(in crate::tui) fn ground(rows: u16) -> i32 {
    i32::from(rows) * 2 - SOIL
}

/// The metal of the colony: its domes and its tanks.
fn metal(tones: &Tones) -> Color {
    mix(tones.planet[4], tones.sunk, 0.42)
}

/// The sky, the hills and the ground of a strip `width` by `rows` cells: still, so kept while neither changes.
pub(in crate::tui) fn backdrop(width: u16, rows: u16) -> Rc<Picture> {
    let (theme, tones) = dress();
    let key = (theme, width, rows);
    DRAWN.with_borrow_mut(|drawn| match drawn {
        Some((of, picture)) if *of == key => Rc::clone(picture),
        _ => {
            let fresh = Rc::new(paint(width, rows, tones));
            *drawn = Some((key, Rc::clone(&fresh)));
            fresh
        }
    })
}

fn paint(width: u16, rows: u16, tones: &Tones) -> Picture {
    let bottom = i32::from(rows) * 2;
    let ground = ground(rows);
    let (wide, level) = (f64::from(width), f64::from(ground));
    let sun = (wide * if width > 190 { 0.47 } else { 0.445 }, level - 11.0);
    // The hills leave a valley where the sun is.
    let valley = |x: f64| 1.0 - 0.8 * (-((x - sun.0) / (wide * 0.13)).powi(2)).exp();
    let far = |x: f64| level - 3.0 - (noise(x * 0.045 + 3.0, 0.0) * 11.0 + noise(x * 0.16, 0.0) * 3.0) * valley(x);
    let near = |x: f64| level + 1.0 - noise(x * 0.07 + 60.0, 0.0) * 6.0 - noise(x * 0.3 + 9.0, 0.0) * 1.4;
    let ridges: Vec<(f64, f64)> = (0..width).map(|x| (far(f64::from(x)), near(f64::from(x)))).collect();
    // By day there is air in between: the hills go pale, the far ones more.
    let through = |colour: Color, air: f64| if tones.day.is_some() { mix(colour, tones.sky[1], air) } else { colour };
    let soil = through(tones.planet[1], 0.22);
    let hill = through(mix(tones.planet[1], tones.sky[2], 0.5), 0.38);
    Picture::of(width, 0..rows, tones.bg, |column, row| {
        let (x, y) = (f64::from(column), f64::from(row));
        let from_sun = (x - sun.0).hypot(y - sun.1);
        let halo = (-from_sun / 22.0).exp() * 0.46 + (-from_sun / 9.0).exp() * 0.42;
        let mut colour = ramp(&tones.sky, (0.02 + (y / level).max(0.0).powf(2.2) * 0.42 + halo).min(0.96));
        if from_sun < 3.6 { colour = mix(colour, tones.sky[5], (3.6 - from_sun).clamp(0.0, 1.0)); }
        let (far, near) = ridges[column as usize];
        if y > far { colour = mix(hill, ramp(&tones.sky, 0.45), 0.25 + ((far + 3.0 - y) / 6.0).clamp(0.0, 1.0) * 0.4); }
        if y > near { colour = mix(soil, tones.sunk, 0.25); }
        if row >= ground {
            let depth = 0.12 + f64::from(row - ground) * 0.14 + (noise(x * 0.5, y) - 0.5) * 0.16;
            colour = mix(ramp(&tones.planet, 0.36), tones.sunk, depth.clamp(0.0, 1.0));
        }
        // The last two rows of pixels go down into the background.
        if row >= bottom - 2 { colour = mix(colour, tones.bg, f64::from(row - bottom + 3) * 0.45); }
        Some(colour)
    })
}

/// A dome `radius` pixels round, standing on the `ground` at the column `cx`: `lit` with the colour of its agent, or dark.
pub(in crate::tui) fn dome(sheet: &mut Sheet, cx: i32, ground: i32, radius: i32, tone: Color, lit: bool) {
    let (_, tones) = dress();
    let (metal, size) = (metal(tones), f64::from(radius));
    for y in 0..=radius {
        for x in -radius..=radius {
            let from_centre = f64::from(x).hypot(f64::from(y) * 1.12);
            if from_centre > size + 0.2 { continue; }
            let shell = from_centre > size - 1.1;
            let light = (0.55 - f64::from(x + y) / (2.6 * size)).clamp(0.0, 1.0);
            let rib = f64::from(x.abs()) == (size / 2.4).round() || f64::from(y) == (size / 2.0).round();
            let inner = if lit {
                mix(mix(tone, tones.sunk, 0.35), mix(tone, WHITE, 0.45), light * light)
            } else {
                mix(tones.sunk, tone, 0.16 + light * 0.12)
            };
            let colour = match (shell, rib) {
                (true, _) => mix(metal, WHITE, if lit { light * 0.5 } else { 0.0 }),
                (false, true) => mix(inner, metal, 0.45),
                (false, false) => inner,
            };
            sheet.px(cx + x, ground - 1 - y, colour, if shell && !lit { 0.7 } else { 1.0 });
        }
    }
    for x in -radius - 1..=radius + 1 { sheet.px(cx + x, ground, mix(metal, tones.sunk, 0.35), 1.0); }
}

/// The flag over the dome of an agent that finished.
pub(in crate::tui) fn flag(sheet: &mut Sheet, cx: i32, ground: i32, colour: Color) {
    let (_, tones) = dress();
    let top = ground - DOME - 1;
    // Under a low sky the pole is shorter, so the flag is still on the screen.
    let tall = (top + 1).clamp(3, 9);
    for y in 0..tall { sheet.px(cx, top - y, metal(tones), 1.0); }
    for (x, y) in (0..6).flat_map(|x| (0..3).map(move |y| (x, y))) { sheet.px(cx + 1 + x, top - tall + 1 + y, colour, 1.0); }
}

/// The rack of a machine, whose left wall is at the column `x`: its processor, its memory and its disk are three columns
/// of light, each as high as the share of it in use, and `lamp` is the light of its state over them. A column that
/// nobody measured stays dark.
pub(in crate::tui) fn rack(sheet: &mut Sheet, x: i32, ground: i32, columns: [Option<(f64, Color)>; 3], lamp: Color) {
    let (_, tones) = dress();
    let metal = metal(tones);
    let tall = TANK_PIXELS.min(ground - 2).max(4);
    let top = ground - tall;
    for py in top..ground {
        for col in 0..TANK_COLS {
            let wall = col == 0 || col == TANK_COLS - 1 || py == top || py == ground - 1;
            let colour = if wall {
                mix(metal, WHITE, if col < 2 { 0.25 } else { 0.0 })
            } else {
                // The columns are at 1, 3 and 5, with the dark between them.
                let column = columns[(col / 2).min(2) as usize].filter(|_| col % 2 == 1);
                let lit = column.filter(|(share, _)| {
                    let height = (f64::from(tall - 2) * share.clamp(0.0, 1.0)).round() as i32;
                    ground - 1 - py <= height.max(i32::from(*share > 0.0))
                });
                match lit {
                    Some((_, tone)) => mix(tone, WHITE, 0.1),
                    None => mix(tones.sunk, metal, if col % 2 == 1 { 0.3 } else { 0.12 }),
                }
            };
            sheet.px(x + col, py, colour, 1.0);
        }
    }
    for col in 2..TANK_COLS - 2 { sheet.px(x + col, top, lamp, 1.0); }
}

/// A tank whose left wall is at the column `x`, `left` (0 to 1) full of `tone`; empty when nobody could read it.
pub(in crate::tui) fn tank(sheet: &mut Sheet, x: i32, ground: i32, left: Option<f64>, tone: Color) {
    let (_, tones) = dress();
    let metal = metal(tones);
    // On a low strip the tank is as tall as the sky lets it.
    let tall = TANK_PIXELS.min(ground - 2).max(4);
    let top = ground - tall;
    let level = left.map_or(ground, |left| ground - (f64::from(tall - 2) * left.clamp(0.0, 1.0)).round() as i32 - 1);
    for py in top..ground {
        for col in 0..TANK_COLS {
            let side = col == 0 || col == TANK_COLS - 1;
            if side && py == top { continue; }
            let colour = if side || py == top || py == ground - 1 {
                mix(metal, WHITE, if col < 2 { 0.25 } else { 0.0 })
            } else if py >= level {
                match col {
                    1 => mix(tone, WHITE, 0.35),
                    2 | 3 => mix(tone, WHITE, 0.05),
                    _ => mix(tone, tones.sunk, 0.22),
                }
            } else {
                mix(tones.sunk, metal, 0.22)
            };
            sheet.px(x + col, py, colour, 1.0);
        }
    }
}
