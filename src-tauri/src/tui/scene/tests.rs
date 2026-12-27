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
    let picture = Picture::of(3, 0..1, BLACK, |_, py| Some(if py == 0 { red } else { blue }));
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
}

/// Read back individual dots still visible after painting, including those sharing a cell.
fn braille_dots(buf: &Buffer) -> Vec<(i32, i32)> {
    let mut dots = Vec::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let glyph = buf[(x, y)].symbol().chars().next().unwrap() as u32;
            if !(BRAILLE..BRAILLE + 256).contains(&glyph) { continue; }
            for (dy, row) in DOTS.iter().enumerate() {
                for (dx, &bit) in row.iter().enumerate() {
                    if (glyph - BRAILLE) & bit != 0 {
                        dots.push((2 * i32::from(x) + dx as i32, 4 * i32::from(y) + dy as i32));
                    }
                }
            }
        }
    }
    dots
}

#[test]
fn the_orbit_has_mirrored_arcs_and_even_gaps_at_both_sizes() {
    for (width, radius, size) in [(28, 13, 6.2), (29, 13, 6.2), (40, 20, 9.7), (41, 20, 9.7), (42, 20, 9.7)] {
        let area = Rect::new(0, 0, width, 24);
        let mut buf = night(width, area.height);
        let orbit = planet::Orbit::centered(width, f64::from(radius));
        let mut sheet = Sheet::new(&mut buf, area);
        orbit.draw(&mut sheet, WHITE, 0.0, WHITE);
        planet::draw(&mut sheet, orbit.cx, orbit.cy, size, 0.0);
        // Changing width by one must centre the planet again, even at the same cached spin.
        let mut columns = (0..width).filter(|&x| (0..area.height).any(|y| {
            let cell = &buf[(x, y)];
            cell.symbol() == HALF || (cell.symbol() == " " && cell.bg != NIGHT)
        }));
        assert_eq!(columns.next().unwrap() + columns.next_back().unwrap(), width - 1, "width {width}");

        let mut dots = braille_dots(&buf);
        // Twice the centre, in dot indices. A dot is centred half a grid step into its slot.
        let (cx, cy) = (2 * i32::from(width) - 1, 4 * radius + 5);
        let right = dots.iter().map(|&(x, _)| x).max().unwrap();
        let top = dots.iter().map(|&(_, y)| y).min().unwrap();
        assert_eq!(dots.iter().filter(|&&(x, _)| x == right).count(), 2, "width {width}");
        assert_eq!(dots.iter().filter(|&&(_, y)| y == top).count(), 2, "width {width}");
        for &(x, y) in &dots {
            assert!(dots.contains(&(cx - x, y)) && dots.contains(&(x, cy - y)), "width {width}: {x},{y}");
        }
        let angle = |&(x, y): &(i32, i32)| f64::from(2 * y - cy).atan2(f64::from(2 * x - cx));
        dots.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        for (&(x, y), &(u, v)) in dots.iter().zip(dots.iter().cycle().skip(1)) {
            let gap = (x - u).pow(2) + (y - v).pow(2);
            assert!((4..=10).contains(&gap), "width {width}: ({x},{y}) to ({u},{v})");
        }
    }
}

#[test]
fn the_moon_trail_lights_existing_dots_across_the_top_of_the_orbit() {
    let area = Rect::new(0, 0, 28, 16);
    let mut buf = night(area.width, area.height);
    let orbit = planet::Orbit::centered(area.width, 13.0);
    orbit.draw(&mut Sheet::new(&mut buf, area), WHITE, 0.25, BLACK);
    assert_eq!(buf[(14, 0)].fg, BLACK, "progress starts clockwise");
    assert_eq!(buf[(13, 0)].fg, WHITE);
    let before = braille_dots(&buf);
    orbit.trail(&mut Sheet::new(&mut buf, area), planet::angle(0.01), WHITE, NIGHT);
    assert_eq!(braille_dots(&buf), before);
    assert_ne!(buf[(13, 0)].fg, WHITE, "the dot before twelve o'clock fades");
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

#[test]
fn the_name_is_as_wide_as_it_says() {
    let mut buf = night(40, 4);
    let area = buf.area;
    bright_logo(&mut Sheet::new(&mut buf, area), 0, 1);
    let last = (0..40).rfind(|x| (0..4).any(|y| buf[(*x, y)].symbol() != " " || buf[(*x, y)].bg != NIGHT)).unwrap();
    assert!(i32::from(last) < LOGO_COLS, "{last}");
}
