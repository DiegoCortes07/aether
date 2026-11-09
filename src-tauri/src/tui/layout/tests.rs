use super::*;

fn area(w: u16, h: u16) -> Rect {
    Rect::new(0, 0, w, h)
}

fn panels(w: u16, h: u16) -> Panels {
    match layout(area(w, h)) {
        Screen::Panels(p) => p,
        other => panic!("{w}x{h}: {other:?}"),
    }
}

#[test]
fn wide_120x40_is_a_radar_band_over_detail_45_and_aether_55() {
    let p = panels(120, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 120, 2));
    assert_eq!(p.radar, Rect::new(0, 2, 120, 16));
    assert_eq!(p.detail, Rect::new(0, 18, 54, 21));
    assert_eq!(p.aether, Rect::new(54, 18, 66, 21));
    assert_eq!(p.input, Rect::new(0, 39, 120, 1));
}

#[test]
fn stacked_80x40_is_three_rows_with_the_remainder_in_the_detail() {
    let p = panels(80, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 80, 2));
    assert_eq!(p.radar, Rect::new(0, 2, 80, 12));
    assert_eq!(p.detail, Rect::new(0, 14, 80, 13));
    assert_eq!(p.aether, Rect::new(0, 27, 80, 12));
    assert_eq!(p.input, Rect::new(0, 39, 80, 1));
}

#[test]
fn breakpoint_is_99_stacked_100_side_by_side() {
    let (a, b) = (panels(99, 30), panels(100, 30));
    assert_eq!((a.radar.x, a.detail.x, a.aether.x), (0, 0, 0), "stacked share the left edge");
    assert!(a.radar.y < a.detail.y && a.detail.y < a.aether.y);
    assert_eq!(b.radar.y, 2, "the radar band is on top");
    assert_eq!((b.detail.y, b.aether.y), (14, 14), "detail and aether share the row under the band");
    assert!(b.detail.x == 0 && b.detail.x < b.aether.x && b.aether.x == 45);
    assert_eq!((b.radar.width, b.detail.width, b.aether.width), (100, 45, 55));
}

#[test]
fn tiny_sizes_use_a_single_notice_area() {
    for (w, h) in [(0, 0), (1, 1), (19, 40), (120, 5), (19, 5), (MIN_WIDTH - 1, 100)] {
        assert_eq!(layout(area(w, h)), Screen::TooSmall(area(w, h)), "{w}x{h}");
    }
    assert!(matches!(layout(area(MIN_WIDTH, MIN_HEIGHT)), Screen::Panels(_)));
}

#[test]
fn a_shifted_origin_is_respected() {
    let origin = Rect::new(7, 3, 120, 40);
    let Screen::Panels(p) = layout(origin) else { panic!() };
    assert_eq!(p.hud, Rect::new(7, 3, 120, 2));
    assert_eq!(p.input, Rect::new(7, 42, 120, 1));
    assert_eq!(p.radar.x, 7);
    assert_eq!(p.aether.x + p.aether.width, 127);
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

#[test]
fn every_size_up_to_300x100_stays_inside_without_overlap_or_empty_rects() {
    for w in 1..=300u16 {
        for h in 1..=100u16 {
            let a = area(w, h);
            match layout(a) {
                Screen::TooSmall(r) => {
                    assert_eq!(r, a);
                    assert!(w < MIN_WIDTH || h < MIN_HEIGHT, "{w}x{h}");
                }
                Screen::Panels(p) => {
                    assert!(w >= MIN_WIDTH && h >= MIN_HEIGHT, "{w}x{h}");
                    let all = [p.hud, p.radar, p.detail, p.aether, p.input];
                    for (i, r) in all.iter().enumerate() {
                        assert!(r.width > 0 && r.height > 0, "{w}x{h} empty {r:?}");
                        assert!(r.x + r.width <= w && r.y + r.height <= h, "{w}x{h} outside {r:?}");
                        for o in &all[i + 1..] {
                            assert!(!overlap(*r, *o), "{w}x{h}: {r:?} overlaps {o:?}");
                        }
                    }
                    // The panels plus HUD and input tile the area exactly.
                    let cells: u32 = all.iter().map(|r| u32::from(r.width) * u32::from(r.height)).sum();
                    assert_eq!(cells, u32::from(w) * u32::from(h), "{w}x{h} leaves gaps");
                }
            }
        }
    }
}
