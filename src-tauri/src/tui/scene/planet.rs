//! The ringed planet of the design Órbita, and the circle its moons go round on. Half-cell pixels with soft edges: nine
//! samples each, so a planet of twelve columns is round and not a staircase.
use super::{dress, mix, noise, ramp, Sheet};
use crate::tui::theme::Tones;
use ratatui::style::Color;
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_4, TAU};
use std::rc::Rc;

/// How far the planet and its rings lean, and how flat the rings look.
const TILT: f64 = -0.36;
const SQUASH: f64 = 0.27;
/// Shades of the surface: pixel art, not a photograph.
const STEPS: f64 = 9.0;
/// The two rings: from, to (in radii of the planet) and how solid each is.
const RINGS: [(f64, f64, f64); 2] = [(1.38, 1.62, 0.95), (1.69, 1.9, 0.6)];
/// Where the light comes from: over the left shoulder. A unit vector.
const LIGHT: [f64; 3] = [-0.560_224, -0.500_2, 0.660_264];
/// Steps of a radian the surface turns in.
const TURN: f64 = 14.0;
/// Target spacing on the braille grid and angular length of a moon's fading trail in radians.
const DOT_SPACING: f64 = 2.3;
const TRAIL_ARC: f64 = 0.44;

/// One pixel: where it is from the centre, its colour and how much of it is covered.
type Pixel = (i32, i32, Color, f64);
/// The theme, radius in hundredths of a pixel, step of the turn and axes centred between pixels.
type Key = (&'static str, i64, i64, [bool; 2]);

thread_local! {
    static DRAWN: RefCell<Option<(Key, Rc<Vec<Pixel>>)>> = const { RefCell::new(None) };
}

/// The lit surface at (x, y) of a unit sphere turned `spin` radians: 0 is night and 1 the brightest noon.
fn surface(x: f64, y: f64, spin: f64) -> f64 {
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    let day = (x * LIGHT[0] + y * LIGHT[1] + z * LIGHT[2]).clamp(0.0, 1.0);
    let (lat, lon) = (y * 0.95 - x * 0.3, x.atan2(z) + spin);
    let cloud = noise(lon * 1.7 + 40.0, lat * 7.0 + 9.0) * 0.65 + noise(lon * 4.0 + 11.0, lat * 15.0) * 0.35;
    let band = (lat * 8.0 + cloud * 3.0).sin() * 0.5 + 0.5;
    let light = 0.05 + day.powf(0.85) * (0.68 + band * 0.24 + cloud * 0.12);
    ((light * STEPS).round() / STEPS).clamp(0.0, 1.0)
}

/// One point of the planet, in radii from its centre: its colour and how solid it is.
fn sample(u: f64, v: f64, spin: f64, tones: &Tones) -> Option<(Color, f64)> {
    let (sin, cos) = TILT.sin_cos();
    let (a, b) = (u * cos + v * sin, (-u * sin + v * cos) / SQUASH);
    let far = a.hypot(b);
    let inside = u * u + v * v <= 1.0;
    // The near half of a ring goes over the planet, the far one behind it.
    if let Some((_, _, solid)) = RINGS.iter().find(|(from, to, _)| (*from..=*to).contains(&far)).filter(|_| b > 0.0 || !inside) {
        let light = 0.5 - a * 0.28 + if b > 0.0 { 0.25 } else { -0.2 };
        return Some((mix(tones.ring[0], tones.ring[1], light.clamp(0.0, 1.0)), *solid));
    }
    if !inside { return None; }
    let mut light = surface(u, v, spin);
    // The shadow the rings throw on it.
    let shade = a.hypot((b * SQUASH + 0.24) / SQUASH);
    if b > 0.0 && shade > 1.4 && shade < 1.9 { light *= 0.62; }
    Some((ramp(&tones.planet, light), 1.0))
}

fn pixels(radius: f64, turn: i64, tones: &Tones, between: [bool; 2]) -> Vec<Pixel> {
    let reach = (radius * 1.95).ceil() as i32;
    let spin = turn as f64 / TURN;
    let [dx, dy] = between.map(|split| if split { 0.5 } else { 0.0 });
    let mut out = Vec::new();
    for y in -reach..=reach {
        for x in -reach..=reach {
            let (mut sum, mut solid) = ([0.0; 3], 0.0);
            for (j, i) in (-1..=1).flat_map(|j| (-1..=1).map(move |i| (j, i))) {
                let at = |cell: i32, offset: f64, step: i32| (f64::from(cell) + offset + f64::from(step) / 3.0) / radius;
                let Some((Color::Rgb(r, g, b), weight)) = sample(at(x, dx, i), at(y, dy, j), spin, tones) else { continue };
                for (sum, channel) in sum.iter_mut().zip([r, g, b]) { *sum += f64::from(channel) * weight; }
                solid += weight;
            }
            if solid > 0.2 {
                let [r, g, b] = sum.map(|channel| (channel / solid).round() as u8);
                out.push((x, y, Color::Rgb(r, g, b), solid / 9.0));
            }
        }
    }
    out
}

/// The centre is measured from the sheet's corner in half-pixel increments, just like the orbit.
pub(in crate::tui) fn draw(sheet: &mut Sheet, cx: f64, cy: f64, radius: f64, spin: f64) {
    let (theme, tones) = dress();
    let turn = (spin * TURN).floor() as i64;
    // An even column count puts the centre on a pixel boundary, not in the pixel to its right.
    let between = [cx, cy].map(|at| at.fract() == 0.0);
    let key = (theme, (radius * 100.0).round() as i64, turn, between);
    let drawn = DRAWN.with_borrow_mut(|drawn| match drawn {
        Some((of, pixels)) if *of == key => Rc::clone(pixels),
        _ => {
            let fresh = Rc::new(pixels(radius, turn, tones, between));
            *drawn = Some((key, Rc::clone(&fresh)));
            fresh
        }
    });
    let (cx, cy) = (cx.floor() as i32, cy.floor() as i32);
    for (x, y, colour, solid) in drawn.iter() { sheet.px(cx + x, cy + y, *colour, *solid); }
}

/// The angle `turn` (0 to 1) of the way round from the top, clockwise.
pub(in crate::tui) fn angle(turn: f64) -> f64 {
    (turn - 0.25) * TAU
}

/// The circle the moons go round on: its centre and its radius, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tui) struct Orbit {
    pub(in crate::tui) cx: f64,
    pub(in crate::tui) cy: f64,
    radius: f64,
    dots: i32,
}

impl Orbit {
    pub(in crate::tui) fn centered(width: u16, radius: f64) -> Self {
        let (cx, cy) = (f64::from(width) / 2.0, radius + 1.5);
        // Keep both edges on the sheet even when the large orbit just fits (40 columns).
        let radius = radius.min(cx - 0.5);
        // Sample equal octants halfway through each step so each axis falls between two dots.
        // Cross the outer grid line one step from the axis:
        // only that first pair reaches the rim, not a flat run or a lone protruding dot.
        let octant = (2.0 * radius * FRAC_PI_4 / DOT_SPACING).round().max(1.0) as i32;
        let dots = 8 * octant;
        let radius = radius / (TAU / f64::from(dots)).cos();
        Self { cx, cy, radius, dots }
    }

    /// The braille position at `angle` radians: 0 at the right, growing downwards.
    fn point(self, angle: f64) -> (i32, i32) {
        let (sin, cos) = angle.sin_cos();
        let dot = |centre: f64, direction: f64| ((centre + direction * self.radius) * 2.0).floor() as i32;
        (dot(self.cx, cos), dot(self.cy, sin))
    }

    /// The cell a moon at `angle` is in, from the sheet's corner. What draws it and what a click is tested against.
    pub(in crate::tui) fn cell(self, angle: f64) -> (i32, i32) {
        let (x, y) = self.point(angle);
        (x.div_euclid(2), y.div_euclid(4))
    }

    fn dot(self, sheet: &mut Sheet, index: i32, colour: Color) {
        let turn = (f64::from(index.rem_euclid(self.dots)) + 0.5) / f64::from(self.dots);
        let (x, y) = self.point(angle(turn));
        sheet.dot(x, y, colour);
    }

    /// The dotted line of the whole circle, the first `share` of it (from the top round to the right) in `lit`.
    pub(in crate::tui) fn draw(self, sheet: &mut Sheet, colour: Color, share: f64, lit: Color) {
        for dot in 0..self.dots {
            let at = f64::from(dot) / f64::from(self.dots);
            self.dot(sheet, dot, if at < share { lit } else { colour });
        }
    }

    /// What a moon at `angle` leaves behind it, in its `colour` and into the `ground`.
    pub(in crate::tui) fn trail(self, sheet: &mut Sheet, angle: f64, colour: Color, ground: Color) {
        // Recolour the arc behind the moon instead of drawing a second, out-of-phase dotted line.
        let head = ((angle / TAU + 0.25) * f64::from(self.dots)).floor() as i32;
        let span = (TRAIL_ARC * f64::from(self.dots) / TAU).round() as i32;
        for step in (1..span).rev() {
            self.dot(sheet, head - step, mix(colour, ground, f64::from(step) / f64::from(span)));
        }
    }
}
