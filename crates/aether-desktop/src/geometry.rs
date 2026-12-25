//! From the point a model named to the pixel of the desktop, and back to nothing else.
use crate::{Act, Grid, Point, Rect, Spot, View};

/// A smaller region shows a model nothing it could use.
const SMALLEST: i32 = 16;

/// The size an image of `width` x `height` is sent at: never enlarged, same proportions, at least one pixel.
pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let [w, h, mw, mh] = [width, height, max_width, max_height].map(|side| u64::from(side.max(1)));
    if w <= mw && h <= mh { return (w as u32, h as u32); }
    // The side furthest over its limit decides. The other follows to the nearest pixel, and cannot pass its own limit.
    let follow = |side: u64, limit: u64, decider: u64| ((side * limit + decider / 2) / decider).max(1) as u32;
    if w * mh >= h * mw { (mw as u32, follow(h, mw, w)) } else { (follow(w, mh, h), mh as u32) }
}

/// One coordinate: `value` on an axis of `image` pixels that shows `length` physical ones from `start` on.
fn axis(name: &str, value: f64, grid: Grid, image: u32, start: i32, length: i32) -> Result<i32, String> {
    // A pixel is named by its corner but means its middle. On the thousand grid the numbers are already positions.
    let (limit, middle) = match grid { Grid::Pixels => (f64::from(image), 0.5), Grid::Thousand => (1000.0, 0.0) };
    if limit <= 0.0 || length <= 0 { return Err("there is no image to point at yet: look at the screen first".into()); }
    if !(0.0..=limit).contains(&value) { return Err(format!("{name} {value} is outside the image: {name} goes from 0 to {limit}")); }
    let offset = ((value + middle) * f64::from(length) / limit) as i32;
    // The far edge is where models aim for what touches the border, so it is the last pixel and not a mistake.
    Ok(start + offset.min(length - 1))
}

/// The physical pixel under `spot`. Refuses a point outside the image instead of moving it to the edge.
pub fn point(spot: Spot, grid: Grid, view: &View) -> Result<Point, String> {
    let source = view.source;
    Ok(Point {
        x: axis("x", spot.x, grid, view.width, source.left, source.width())?,
        y: axis("y", spot.y, grid, view.height, source.top, source.height())?,
    })
}

/// Grows a span around its middle until it is worth looking at, without leaving the limits.
fn widen(start: i32, end: i32, low: i32, high: i32) -> (i32, i32) {
    let length = (end - start).max(SMALLEST).min(high - low);
    let start = (start - (length - (end - start)) / 2).clamp(low, high - length);
    (start, start + length)
}

/// The region between two corners given in any order, at least 16 pixels on each side and inside the view.
pub fn region(from: Spot, to: Spot, grid: Grid, view: &View) -> Result<Rect, String> {
    let (a, b, source) = (point(from, grid, view)?, point(to, grid, view)?, view.source);
    let (left, right) = widen(a.x.min(b.x), a.x.max(b.x) + 1, source.left, source.right);
    let (top, bottom) = widen(a.y.min(b.y), a.y.max(b.y) + 1, source.top, source.bottom);
    Ok(Rect { left, top, right, bottom })
}

/// The same act with every point resolved.
pub fn act(act: &Act<Spot>, grid: Grid, view: &View) -> Result<Act<Point>, String> {
    let at = |spot: &Spot| point(*spot, grid, view);
    Ok(match act {
        Act::Click { at: spot, button, count } => Act::Click { at: at(spot)?, button: *button, count: *count },
        Act::Move { at: spot } => Act::Move { at: at(spot)? },
        Act::Drag { path } => Act::Drag { path: path.iter().map(at).collect::<Result<_, _>>()? },
        Act::Scroll { at: spot, down, right } => Act::Scroll { at: spot.as_ref().map(at).transpose()?, down: *down, right: *right },
        Act::Type { text } => Act::Type { text: text.clone() },
        Act::Press { chord, times } => Act::Press { chord: *chord, times: *times },
        Act::Open { app } => Act::Open { app: app.clone() },
        Act::Focus { window } => Act::Focus { window: window.clone() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, Chord, Key};

    fn view(source: (i32, i32, i32, i32), width: u32, height: u32) -> View {
        let source = Rect { left: source.0, top: source.1, right: source.2, bottom: source.3 };
        View { id: 1, monitor: 0, source, width, height, layout: 7 }
    }
    fn spot(x: f64, y: f64) -> Spot { Spot { x, y } }

    #[test]
    fn an_image_is_reduced_to_fit_and_never_enlarged() {
        assert_eq!(fit(1920, 1080, 1280, 1280), (1280, 720));
        assert_eq!(fit(3840, 2160, 1280, 720), (1280, 720));
        assert_eq!(fit(1080, 1920, 1280, 720), (405, 720));
        assert_eq!(fit(800, 600, 1280, 720), (800, 600));
        assert_eq!(fit(1366, 768, 1280, 1280), (1280, 720), "the other side goes to the nearest pixel");
        assert_eq!(fit(5000, 2, 1000, 1000), (1000, 1), "a side never disappears");
        assert_eq!(fit(0, 0, 0, 0), (1, 1));
        assert_eq!(fit(u32::MAX, u32::MAX, u32::MAX, 1), (1, 1));
    }

    #[test]
    fn neither_side_ever_passes_its_limit() {
        for w in (1..4000).step_by(37) {
            for h in (1..3000).step_by(41) {
                let (a, b) = fit(w, h, 1280, 720);
                assert!((1..=1280).contains(&a) && (1..=720).contains(&b) && a <= w && b <= h, "{w}x{h} became {a}x{b}");
            }
        }
    }

    #[test]
    fn a_pixel_of_the_image_is_the_middle_of_what_it_covers() {
        let v = view((0, 0, 3840, 2160), 1280, 720);
        assert_eq!(point(spot(0.0, 0.0), Grid::Pixels, &v), Ok(Point { x: 1, y: 1 }));
        assert_eq!(point(spot(640.0, 360.0), Grid::Pixels, &v), Ok(Point { x: 1921, y: 1081 }));
        let same = view((0, 0, 1280, 720), 1280, 720);
        assert_eq!(point(spot(512.0, 340.0), Grid::Pixels, &same), Ok(Point { x: 512, y: 340 }), "an image at full size is exact");
    }

    #[test]
    fn the_thousand_grid_ignores_the_size_of_the_image() {
        let v = view((0, 0, 1920, 1080), 1280, 720);
        assert_eq!(point(spot(500.0, 500.0), Grid::Thousand, &v), Ok(Point { x: 960, y: 540 }));
        assert_eq!(point(spot(0.0, 999.0), Grid::Thousand, &v), Ok(Point { x: 0, y: 1078 }));
    }

    #[test]
    fn a_monitor_left_of_the_primary_has_negative_points() {
        let v = view((-1920, -200, 0, 880), 1280, 720);
        assert_eq!(point(spot(0.0, 0.0), Grid::Pixels, &v), Ok(Point { x: -1920, y: -200 }));
        assert_eq!(point(spot(1280.0, 720.0), Grid::Pixels, &v), Ok(Point { x: -1, y: 879 }));
        assert_eq!(point(spot(1000.0, 0.0), Grid::Thousand, &v), Ok(Point { x: -1, y: -200 }));
    }

    #[test]
    fn the_far_edge_is_the_last_pixel_and_beyond_it_is_refused_with_the_range() {
        let v = view((0, 0, 1920, 1080), 1280, 720);
        assert_eq!(point(spot(1280.0, 720.0), Grid::Pixels, &v), Ok(Point { x: 1919, y: 1079 }));
        assert_eq!(point(spot(1000.0, 1000.0), Grid::Thousand, &v), Ok(Point { x: 1919, y: 1079 }));
        assert_eq!(point(spot(1281.0, 5.0), Grid::Pixels, &v).unwrap_err(), "x 1281 is outside the image: x goes from 0 to 1280");
        assert_eq!(point(spot(5.0, 1001.0), Grid::Thousand, &v).unwrap_err(), "y 1001 is outside the image: y goes from 0 to 1000");
        assert!(point(spot(-1.0, 5.0), Grid::Pixels, &v).is_err());
        assert!(point(spot(f64::NAN, 5.0), Grid::Pixels, &v).is_err());
        assert!(point(spot(5.0, f64::INFINITY), Grid::Pixels, &v).is_err());
    }

    #[test]
    fn every_point_of_the_image_lands_inside_the_view() {
        for (source, width, height) in [((-1366, 13, 0, 781), 1280, 720), ((100, 100, 117, 109), 1280, 720), ((0, 0, 7680, 4320), 997, 561)] {
            let v = view(source, width, height);
            for (grid, w, h) in [(Grid::Pixels, width, height), (Grid::Thousand, 1000, 1000)] {
                for n in 0..=w.max(h) {
                    let s = spot(f64::from(n.min(w)), f64::from(n.min(h)));
                    assert!(v.source.contains(point(s, grid, &v).unwrap()), "{s:?} in {source:?}");
                }
            }
        }
    }

    #[test]
    fn a_view_with_nothing_in_it_has_no_points() {
        assert!(point(spot(0.0, 0.0), Grid::Pixels, &view((0, 0, 0, 0), 0, 0)).is_err());
        assert!(region(spot(0.0, 0.0), spot(1.0, 1.0), Grid::Thousand, &view((5, 5, 5, 5), 10, 10)).is_err());
    }

    #[test]
    fn a_region_takes_its_corners_in_any_order() {
        let v = view((0, 0, 1280, 720), 1280, 720);
        let r = Rect { left: 100, top: 50, right: 301, bottom: 251 };
        assert_eq!(region(spot(100.0, 50.0), spot(300.0, 250.0), Grid::Pixels, &v), Ok(r));
        assert_eq!(region(spot(300.0, 50.0), spot(100.0, 250.0), Grid::Pixels, &v), Ok(r));
        assert_eq!(region(spot(0.0, 0.0), spot(1280.0, 720.0), Grid::Pixels, &v), Ok(v.source), "the whole image is the whole view");
    }

    #[test]
    fn a_small_region_grows_around_its_middle_and_stays_inside() {
        let v = view((-50, 0, 1230, 720), 1280, 720);
        let r = region(spot(200.0, 200.0), spot(200.0, 200.0), Grid::Pixels, &v).unwrap();
        assert_eq!((r.width(), r.height()), (16, 16));
        assert!(r.contains(Point { x: 150, y: 200 }));
        let corner = region(spot(0.0, 0.0), spot(1.0, 1.0), Grid::Pixels, &v).unwrap();
        assert_eq!(corner, Rect { left: -50, top: 0, right: -34, bottom: 16 });
        let far = region(spot(1280.0, 720.0), spot(1279.0, 719.0), Grid::Pixels, &v).unwrap();
        assert_eq!((far.right, far.bottom), (1230, 720));
        let tiny = view((0, 0, 9, 9), 9, 9);
        assert_eq!(region(spot(1.0, 1.0), spot(2.0, 2.0), Grid::Pixels, &tiny), Ok(tiny.source), "a view smaller than that is shown whole");
    }

    #[test]
    fn every_kind_of_act_keeps_all_but_its_points() {
        let v = view((1000, 0, 2000, 1000), 500, 500);
        let r = |a: Act<Spot>| act(&a, Grid::Pixels, &v).unwrap();
        let (s, p) = (spot(100.0, 50.0), Point { x: 1201, y: 101 });
        assert_eq!(r(Act::Click { at: s, button: Button::Right, count: 2 }), Act::Click { at: p, button: Button::Right, count: 2 });
        assert_eq!(r(Act::Move { at: s }), Act::Move { at: p });
        assert_eq!(r(Act::Drag { path: vec![s, s, s] }), Act::Drag { path: vec![p, p, p] });
        assert_eq!(r(Act::Scroll { at: Some(s), down: -3, right: 1 }), Act::Scroll { at: Some(p), down: -3, right: 1 });
        assert_eq!(r(Act::Scroll { at: None, down: 2, right: 0 }), Act::Scroll { at: None, down: 2, right: 0 });
        assert_eq!(r(Act::Type { text: "a".into() }), Act::Type { text: "a".into() });
        let chord = Chord { ctrl: true, alt: false, shift: false, win: false, key: Key::Char('l') };
        assert_eq!(r(Act::Press { chord, times: 4 }), Act::Press { chord, times: 4 });
        assert_eq!(r(Act::Open { app: "a".into() }), Act::Open { app: "a".into() });
        assert_eq!(r(Act::Focus { window: "a".into() }), Act::Focus { window: "a".into() });
        assert!(act(&Act::Drag { path: vec![s, spot(501.0, 1.0)] }, Grid::Pixels, &v).is_err(), "one point outside voids the act");
    }
}
