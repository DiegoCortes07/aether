use super::*;

/// A frame of the night, ready for a scene.
fn night(width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    theme::begin_frame(area);
    let mut buf = Buffer::empty(area);
    buf.set_style(area, Style::new().bg(NIGHT));
    buf
}

#[test]
fn the_noise_is_the_prototypes_own() {
    for ((x, y), expected) in [((0, 0), 0.0), ((1, 0), 0.5081244609318674), ((3, 5), 0.09490608680061996), ((-4, 7), 0.2891092523932457), ((1234, -99), 0.5833867401815951)] {
        assert!((hash(x, y) - expected).abs() < 1e-12, "hash({x}, {y}) = {}", hash(x, y));
    }
    assert!((noise(3.0, 5.0) - hash(3, 5)).abs() < 1e-12, "at a point of the grid it is the hash");
    assert!((0..200).all(|n| (0.0..=1.0).contains(&noise(f64::from(n) * 0.37, 4.2))));
}

#[test]
fn time_goes_on_with_the_frames_and_never_jumps_after_a_rest() {
    let frame = motion::FRAME_MS as f64 / 1000.0;
    let start = time(Some(100));
    assert_eq!(time(Some(100)), start, "a click on the frame drawn sees the same instant");
    assert!((time(Some(101)) - start - frame).abs() < 1e-9);
    assert!((time(None) - start - frame).abs() < 1e-9, "with nothing moving it stays where it was");
    assert!((time(Some(9_000)) - start - frame * (LEAP + 1) as f64).abs() < 1e-9);
}

#[test]
fn a_cell_is_two_pixels_and_a_word_over_them_sits_on_their_mean() {
    let mut buf = night(4, 1);
    let (red, blue) = (Color::Rgb(200, 0, 0), Color::Rgb(0, 0, 200));
    let mut sheet = Sheet::new(&mut buf, Rect::new(0, 0, 4, 1));
    sheet.px(0, 0, red, 1.0);
    sheet.px(0, 1, blue, 1.0);
    sheet.px(1, 0, red, 1.0);
    sheet.px(1, 1, blue, 1.0);
    sheet.mark(1, 0, "a", WHITE, false);
    // Out of the sheet nothing is drawn, and nothing fails.
    for (x, y) in [(-1, 0), (0, -1), (9, 0), (0, 9)] { sheet.px(x, y, red, 1.0); sheet.mark(x, y, "x", red, true); }
    assert_eq!((buf[(0, 0)].symbol(), buf[(0, 0)].fg, buf[(0, 0)].bg), (HALF, red, blue));
    assert_eq!((buf[(1, 0)].symbol(), buf[(1, 0)].bg), ("a", mix(red, blue, 0.5)));
    assert_eq!((buf[(2, 0)].symbol(), buf[(2, 0)].bg), (" ", NIGHT));
}

#[test]
fn a_picture_goes_under_the_words_and_under_nothing_with_a_ground_of_its_own() {
    let mut buf = night(3, 1);
    buf[(1, 0)].set_symbol("w");
    buf[(2, 0)].set_symbol("c").set_bg(theme::SURFACE);
    let (red, blue) = (Color::Rgb(200, 0, 0), Color::Rgb(0, 0, 200));
    let picture = Picture::of(3, 0..1, Color::Rgb(0, 0, 0), |_, py| Some(if py == 0 { red } else { blue }));
    Sheet::new(&mut buf, Rect::new(0, 0, 3, 1)).under(&picture);
    assert_eq!((buf[(0, 0)].symbol(), buf[(0, 0)].fg, buf[(0, 0)].bg), (HALF, red, blue));
    assert_eq!((buf[(1, 0)].symbol(), buf[(1, 0)].bg), ("w", mix(red, blue, 0.5)));
    assert_eq!((buf[(2, 0)].symbol(), buf[(2, 0)].bg), ("c", theme::SURFACE));
}

/// What a scene painted is in final colours: dressing the frame in the theme leaves it as it is.
#[test]
fn a_theme_never_recolours_what_a_scene_painted() {
    assert!(theme::wear("marte"));
    let area = Rect::new(0, 0, 120, 13);
    let mut buf = night(area.width, area.height);
    let mut sheet = Sheet::new(&mut buf, area);
    sheet.lay(&colony::backdrop(area.width, area.height));
    colony::dome(&mut sheet, 40, colony::ground(area.height), colony::DOME, theme::agent_tone("claude"), true);
    let painted = buf.clone();
    theme::repaint(&mut buf, Rect::default());
    assert_eq!(buf, painted);
}

#[test]
fn stars_keep_away_from_the_words_and_from_a_light_theme() {
    let area = Rect::new(0, 0, 120, 20);
    let stars = |theme: &str| {
        assert!(theme::wear(theme));
        let mut buf = night(area.width, area.height);
        buf.set_string(40, 10, "palabras del chat", Style::new().fg(theme::TEXT).bg(NIGHT));
        Sheet::new(&mut buf, area).stars(0..20, 6.0, 1.0);
        let lit = |x: u16, y: u16| buf[(x, y)].symbol().chars().next().is_some_and(|c| (0x2800..0x2900).contains(&u32::from(c)));
        assert!((37..60).all(|x| !lit(x, 10)), "{theme}");
        (0..20).flat_map(|y| (0..120).map(move |x| (x, y))).filter(|(x, y)| lit(*x, *y)).count()
    };
    assert!(stars("medianoche") > 50);
    assert_eq!(stars("alba"), 0);
}

#[test]
fn the_planet_stays_inside_its_radius_and_the_moon_on_its_orbit() {
    let area = Rect::new(0, 0, 44, 24);
    let mut buf = night(area.width, area.height);
    let mut sheet = Sheet::new(&mut buf, area);
    planet::draw(&mut sheet, 22.0, 22.0, 6.2, 0.4);
    assert_ne!(buf[(22, 11)].bg, NIGHT, "its middle is painted");
    for (x, y) in [(22, 2), (22, 20), (2, 11), (42, 11)] { assert_eq!((buf[(x, y)].symbol(), buf[(x, y)].bg), (" ", NIGHT), "{x},{y}"); }
    let orbit = planet::Orbit::centered(area.width, 13.0);
    let (top, right) = (orbit.cell(planet::angle(0.0)), orbit.cell(planet::angle(0.25)));
    assert_eq!(top, (22, 0), "a turn starts at the top");
    assert_eq!(right, (35, 7), "and goes clockwise");
    assert_eq!(orbit.cell(planet::angle(0.75)), (8, 7), "the left moon keeps its original cell");
}

#[test]
fn the_sky_of_the_planet_goes_out_into_the_background_the_same_way_all_round() {
    let area = Rect::new(0, 0, 30, 15);
    let painted = |name: &str| {
        assert!(theme::wear(name));
        let mut buf = night(area.width, area.height);
        planet::sky(&mut Sheet::new(&mut buf, area), 15.0, 14.5, 6.2, 14.6);
        buf
    };
    for name in ["medianoche", "claro"] { assert_eq!(painted(name), night(area.width, area.height), "{name} has none"); }
    for name in ["selene", "alba", "nácar", "duna"] {
        let buf = painted(name);
        let tones = theme::tones();
        let halo = tones.day.unwrap().halo;
        // Two pixels of the same row, at the same distance on each side of the centre.
        for (x, y) in [(3, 7), (8, 3), (14, 7)] { assert_eq!((buf[(x, y)].fg, buf[(x, y)].bg), (buf[(29 - x, y)].fg, buf[(29 - x, y)].bg), "{name} {x},{y}"); }
        assert_eq!(buf[(14, 7)].bg, halo[0], "{name}: against the planet it is its first tone");
        assert_eq!(buf[(0, 0)].bg, NIGHT, "{name}: out of its reach nothing is painted");
        let far = |colour: Color| match (colour, tones.bg) {
            (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => [(r, x), (g, y), (b, z)].iter().map(|(a, b)| i32::from(a.abs_diff(*b))).sum::<i32>(),
            other => panic!("{other:?}"),
        };
        let steps: Vec<i32> = (0..=9).map(|x| far(buf[(x, 7)].bg)).collect();
        assert!(steps[0] <= 6 && steps[9] > 20, "{name}: {steps:?}");
    }
}

#[test]
fn the_planet_stays_centred_at_both_sizes_and_across_column_widths() {
    for (width, radius, size) in [(28, 13, 6.2), (29, 13, 6.2), (40, 20, 9.7), (41, 20, 9.7), (42, 20, 9.7)] {
        let area = Rect::new(0, 0, width, 24);
        let mut buf = night(width, area.height);
        let orbit = planet::Orbit::centered(width, f64::from(radius));
        let mut sheet = Sheet::new(&mut buf, area);
        planet::draw(&mut sheet, orbit.cx, orbit.cy, size, 0.0);
        // Changing width by one must centre the planet again, even at the same cached spin.
        let mut columns = (0..width).filter(|&x| (0..area.height).any(|y| {
            let cell = &buf[(x, y)];
            cell.symbol() == HALF || (cell.symbol() == " " && cell.bg != NIGHT)
        }));
        assert_eq!(columns.next().unwrap() + columns.next_back().unwrap(), width - 1, "width {width}");
    }
}

#[test]
fn a_tank_shows_what_is_left_and_a_flag_never_leaves_a_low_sky() {
    let area = Rect::new(0, 0, 30, 10);
    let ground = colony::ground(area.height);
    let tone = Color::Rgb(250, 10, 10);
    let red = |left: Option<f64>| {
        let mut buf = night(area.width, area.height);
        colony::tank(&mut Sheet::new(&mut buf, area), 4, ground, left, tone);
        let warm = |colour: Color| matches!(colour, Color::Rgb(r, g, _) if u16::from(r) > u16::from(g) + 90);
        (0..area.height).map(|y| usize::from(warm(buf[(7, y)].fg)) + usize::from(warm(buf[(7, y)].bg))).sum::<usize>()
    };
    let (full, half, empty) = (red(Some(1.0)), red(Some(0.4)), red(None));
    assert!(full > half && half > empty, "{full} {half} {empty}");
    let mut buf = night(area.width, area.height);
    colony::flag(&mut Sheet::new(&mut buf, area), 12, ground, tone);
    let flown = (0..area.height).any(|y| (13..19).any(|x| buf[(x, y)].fg == tone || buf[(x, y)].bg == tone));
    assert!(flown, "the cloth is on the screen even over a strip of ten rows");
}

/// In a strip of 120 by 13 the sun stands at the pixel 10 of the column 53, and in the column 90 the far hills start at
/// the pixel 13, the near ones at the 18 and the ground at the 21.
#[test]
fn by_day_the_colony_has_a_sun_of_light_and_hills_that_go_pale_with_the_distance() {
    let bright = |colour: Color| match colour {
        Color::Rgb(r, g, b) => u16::from(r) + u16::from(g) + u16::from(b),
        other => panic!("{other:?}"),
    };
    for name in ["selene", "alba", "nácar", "duna"] {
        assert!(theme::wear(name));
        let tones = theme::tones();
        let strip = colony::backdrop(120, 13);
        let pixel = |x: u16, py: u16| {
            let cell = strip.cells.iter().find(|cell| (cell.0, cell.1) == (x, py / 2)).unwrap();
            if py % 2 == 0 { cell.2 } else { cell.3 }
        };
        let [sun, far, near] = [(53, 10), (90, 14), (90, 19)].map(|(x, py)| bright(pixel(x, py)));
        let sky = bright(tones.bg);
        assert!(sun > sky && sky > far && far > near, "{name}: sun {sun}, sky {sky}, hills {far} and {near}");
        assert!(near > bright(mix(tones.planet[1], tones.sunk, 0.25)), "{name}: there is air before the near ones too");
    }
}

/// The antennae of Codex, its body and the shadow of Antigravity.
#[test]
fn a_mascot_has_the_lights_of_a_dark_theme_or_of_a_light_one() {
    for (name, pale) in [("medianoche", false), ("claro", true), ("selene", true), ("duna", true)] {
        assert!(theme::wear(name));
        for (agent, (x, y), part) in [("codex", (3_u16, 0_u16), Some(0)), ("codex", (2, 2), None), ("agy", (5, 3), Some(1))] {
            let mut buf = night(12, 4);
            let area = buf.area;
            let tone = theme::agent_tone(agent);
            mascot(&mut Sheet::new(&mut buf, area), 0, 0, sprite::kind_of(agent, None).sprite(), tone, false);
            assert_eq!(buf[(x, y)].fg, part.map_or(tone, |part: usize| sprite::shades(tone, pale)[part]), "{name}: {agent} at {x},{y}");
        }
    }
}

/// In front of a sun, where dots alone would be lost: they stand on a shade that is deeper the fuller the cell is, and
/// the cells around the creature are left as they were.
#[test]
fn a_mascot_is_told_from_whatever_it_stands_in_front_of() {
    for name in ["medianoche", "claro", "selene"] {
        assert!(theme::wear(name));
        let tones = theme::tones();
        let sun = if tones.light { Color::Rgb(0x6d, 0x86, 0xff) } else { Color::Rgb(0xff, 0xfa, 0xf0) };
        let mut buf = night(14, 4);
        let area = buf.area;
        let mut sheet = Sheet::new(&mut buf, area);
        for x in 0..14 { for py in 0..8 { sheet.px(x, py, sun, 1.0); } }
        let tone = theme::agent_tone("claude");
        mascot(&mut sheet, 1, 0, sprite::Kind::Claude.sprite(), tone, false);
        let shade = if tones.light { mix(tones.bg, tone, 0.12) } else { mix(tone, tones.sunk, 0.78) };
        assert_eq!((buf[(4, 1)].symbol(), buf[(4, 1)].fg, buf[(4, 1)].bg), ("⣿", tone, mix(sun, shade, 0.9)), "{name}: a full cell");
        assert_eq!((buf[(3, 0)].symbol(), buf[(3, 0)].bg), ("⣠", mix(sun, shade, 0.9 * 0.375)), "{name}: a corner");
        for x in [0, 1, 13] { assert_eq!((buf[(x, 1)].symbol(), buf[(x, 1)].bg), (" ", sun), "{name}: beside it"); }
    }
}

#[test]
fn a_mascot_asleep_has_its_eyes_closed() {
    for (asleep, eye) in [(false, ["⠛", "⣤"]), (true, ["⣿", "⣭"])] {
        let mut buf = night(12, 4);
        let area = buf.area;
        mascot(&mut Sheet::new(&mut buf, area), 0, 0, sprite::Kind::Claude.sprite(), theme::agent_tone("claude"), asleep);
        assert_eq!([buf[(4, 1)].symbol(), buf[(4, 2)].symbol()], eye, "asleep: {asleep}");
    }
}

#[test]
fn the_name_is_as_wide_as_it_says() {
    let mut buf = night(40, 4);
    let area = buf.area;
    bright_logo(&mut Sheet::new(&mut buf, area), 0, 1);
    let last = (0..40).rfind(|x| (0..4).any(|y| buf[(*x, y)].symbol() != " " || buf[(*x, y)].bg != NIGHT)).unwrap();
    assert!(i32::from(last) < LOGO_COLS, "{last}");
}

/// The first and the last column of the name, in the colours the theme says it goes between.
#[test]
fn the_name_has_the_two_accents_of_its_theme_and_by_day_the_three_colours_of_its_planet() {
    for name in ["medianoche", "claro", "selene", "alba", "nácar", "duna"] {
        assert!(theme::wear(name));
        let tones = theme::tones();
        let mut buf = night(40, 4);
        let area = buf.area;
        bright_logo(&mut Sheet::new(&mut buf, area), 0, 0);
        let stops = tones.day.map_or(vec![tones.accent, tones.accent2], |day| day.logo.to_vec());
        // «A» has its left leg in the first column, «H» in the thirteenth: half way.
        for (x, along) in [(0, 0.0), (13, 0.5)] {
            assert_eq!(buf[(x, 1)].fg, ramp(&stops, along), "{name}: column {x}");
        }
    }
}
