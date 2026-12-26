//! The light of the design Horizonte: the limb of a world as wide as the screen, with a sun behind it. Where the sun is
//! says how far the work in course has gone, and how strong it is, whether there is any.
use super::{dress, mix, ramp, Picture};
use std::cell::RefCell;
use std::rc::Rc;

/// The world of one frame. Pixels count from the top of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tui) struct Horizon {
    pub(in crate::tui) width: u16,
    pub(in crate::tui) height: u16,
    /// The row of pixels its glow starts at, faint.
    pub(in crate::tui) from: i32,
    /// The highest row of pixels of the limb, and how much lower it is at the edges of the screen.
    pub(in crate::tui) peak: i32,
    pub(in crate::tui) sag: f64,
    /// Where the sun is, from 0 (the left edge) to 1.
    pub(in crate::tui) sun: f64,
    pub(in crate::tui) power: f64,
}

/// Steps the power of the light moves in: its breath changes the picture about once a second, not ten times.
const POWER: f64 = 50.0;
/// The darkest light that is painted at all.
const FAINTEST: f64 = 0.012;

/// The theme, the measures, the column of the sun and the step of its power.
type Key = (&'static str, [i64; 6]);

thread_local! {
    static DRAWN: RefCell<Option<(Key, Rc<Picture>)>> = const { RefCell::new(None) };
}

impl Horizon {
    /// The circle the limb is a stretch of: its radius and its centre.
    fn circle(&self) -> (f64, f64, f64) {
        let width = f64::from(self.width);
        let radius = (width * width / 4.0 + self.sag * self.sag) / (2.0 * self.sag);
        (radius, width / 2.0, f64::from(self.peak) + radius)
    }

    /// The row of pixels of the limb at a column.
    pub(in crate::tui) fn limb(&self, x: f64) -> f64 {
        let (radius, cx, cy) = self.circle();
        cy - (radius * radius - (x - cx) * (x - cx)).max(0.0).sqrt()
    }

    /// The light over the whole width, from `from` to the bottom of the screen; kept while nothing of it changes.
    pub(in crate::tui) fn picture(&self) -> Rc<Picture> {
        let (theme, _) = dress();
        let (column, power) = ((self.sun * f64::from(self.width)).round(), (self.power * POWER).round());
        let key = (theme, [i64::from(self.width), i64::from(self.height), i64::from(self.from), i64::from(self.peak), column as i64, power as i64]);
        DRAWN.with_borrow_mut(|drawn| match drawn {
            Some((of, picture)) if *of == key => Rc::clone(picture),
            _ => {
                let fresh = Rc::new(self.paint(column, power / POWER));
                *drawn = Some((key, Rc::clone(&fresh)));
                fresh
            }
        })
    }

    fn paint(&self, sun: f64, power: f64) -> Picture {
        let (_, tones) = dress();
        let (radius, cx, cy) = self.circle();
        let width = f64::from(self.width);
        let first = (self.from.max(0) / 2) as u16;
        Picture::of(self.width, first..self.height, tones.bg, |x, py| {
            let (x, y) = (f64::from(x) + 0.5, f64::from(py) + 0.5);
            let from_limb = (x - cx).hypot(y - cy) - radius;
            let off = (x - sun).abs() / width;
            let (near, wide) = ((-off * off * 60.0).exp(), (-off * off * 5.0).exp());
            let fade = (f64::from(py - self.from) / 16.0).clamp(0.0, 1.0);
            let out = from_limb.max(0.0);
            let glow = ((-out / 1.3).exp() * (0.3 + 0.75 * near) + (-out / 6.0).exp() * (0.1 + 0.42 * wide) + (-out / 16.0).exp() * 0.2 * wide) * power * fade;
            // The step where the limb changes row is softened.
            let side = (from_limb + 0.5).clamp(0.0, 1.0);
            if side < 1.0 {
                let lit = (from_limb.min(0.0) / 1.1).exp() * (0.2 + 0.7 * near) * power * 0.4;
                let land = mix(tones.sunk, ramp(&tones.sky, 0.62), lit.clamp(0.0, 1.0));
                return Some(mix(land, ramp(&tones.sky, glow.min(0.97)), side));
            }
            (glow > FAINTEST).then(|| ramp(&tones.sky, glow.min(0.97)))
        })
    }
}
