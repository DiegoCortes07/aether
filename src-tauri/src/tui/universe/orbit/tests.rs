use super::*;

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// bandeja-riel-orbita S10: «el planeta en su órbita»: 28 cells by 13 rows, the planet whole in the middle of an
/// ellipse that clears it, without its sparkles, then the row of the ornaments.
#[test]
fn the_planet_sits_whole_inside_its_orbit_without_sparkles_and_the_ornaments_row_follows() {
    let px = pixels(&[], None);
    assert_eq!((px.len(), px[0].len()), (26, 28));
    let lit: usize = px.iter().flatten().filter(|p| p.is_some_and(|c| c != TRACK)).count();
    let planet: usize = figure::MEDIUM.iter().flat_map(|row| row.chars()).filter(|ch| !matches!(ch, '.' | 'y' | '*') && figure::colour(*ch).is_some()).count();
    assert_eq!(lit, planet, "every pixel of the planet, and only those, in its colours");
    // The ellipse goes all the way round: its top and its bottom, its left and its right are on the track.
    for angle in [0.0, 0.25, 0.5, 0.75] {
        let (x, y) = point(angle * std::f32::consts::TAU);
        assert!(px[y][x].is_some(), "{angle}");
    }
    let rows = lines(Ornaments { heart: false, name: false }, &[], None);
    assert_eq!(rows.len(), 14);
    assert!(rows.iter().all(|row| text(row).chars().count() == 28));
    assert_eq!(text(&rows[13]).trim(), "", "both ornaments off by default: a blank row");
    assert_eq!(text(&lines(Ornaments { heart: true, name: true }, &[], None)[13]).trim(), "Nikolsita ♥");
}

const BRAND: Color = Color::Rgb(217, 119, 87);

/// Whether two pixels touch, by a side or by a corner.
fn touch(a: (usize, usize), b: (usize, usize)) -> bool {
    a != b && a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1
}

/// The orbit a moon goes along is one thin closed line: every pixel once, each touching the next (the last one the
/// first), none the inside of a corner (the one before it and the one after it never touch), and it is the line that
/// is drawn, pixel for pixel. So a moon that takes them in order never jumps, never stalls on a corner and never
/// leaves the orbit.
#[test]
fn the_orbit_is_one_thin_closed_line_and_the_way_the_moons_go_is_the_line_that_is_drawn() {
    let path = path();
    let len = path.len();
    assert!((60..=80).contains(&len), "about the ellipse's perimeter: {len}");
    for (n, &at) in path.iter().enumerate() {
        assert_eq!(path.iter().filter(|&&other| other == at).count(), 1, "{at:?} is on the way once");
        assert!(touch(at, path[(n + 1) % len]), "{at:?} touches the next, {:?}", path[(n + 1) % len]);
        assert!(!touch(path[(n + len - 1) % len], path[(n + 1) % len]), "{at:?} is not the inside of a corner");
    }
    assert_eq!(path[0], point(-std::f32::consts::FRAC_PI_2), "it starts at the top");
    assert!(path[len / 4].0 > path[0].0 && path[len / 4].1 > path[0].1, "and goes clockwise: {:?}", path[len / 4]);
    // The line drawn is that way and nothing else; the planet's ring covers a few of its pixels where they meet.
    let px = pixels(&[], None);
    let track: Vec<(usize, usize)> = (0..26).flat_map(|y| (0..28).map(move |x| (x, y))).filter(|&(x, y)| px[y][x] == Some(TRACK)).collect();
    assert!(track.iter().all(|at| path.contains(at)), "{track:?}");
    assert!(len - track.len() <= 4, "{} of {len}", track.len());
}

#[test]
fn a_satellite_position_is_the_half_block_pixel_used_by_the_orbit_path() {
    let ring = path();
    for home in [0, 1, ring.len() / 2, ring.len() - 1] {
        let leg = Leg { home };
        assert_eq!(leg.position(), ring[home], "satellite at {home}");
    }
}

fn moon(doing: Doing, selected: bool, home: usize) -> Moon {
    Moon { doing, colour: BRAND, selected, leg: Leg { home } }
}

/// The pixels of the box that are exactly `colour`.
fn lit(px: &[Vec<Option<Color>>], colour: Color) -> Vec<(usize, usize)> {
    (0..px.len()).flat_map(|y| (0..px[y].len()).map(move |x| (x, y))).filter(|&(x, y)| px[y][x] == Some(colour)).collect()
}

/// Each steady mark distinguishes the agent state, with a halo for waiting or selection.
#[test]
fn each_moon_says_what_its_agent_does_centred_on_its_pixel_of_the_orbit() {
    let path = path();
    let (w, i, a, f) = (0, path.len() / 4, path.len() / 2, 3 * path.len() / 4);
    let moons = [
        moon(Doing::Working, false, w), moon(Doing::Idle, false, i),
        moon(Doing::Waiting, false, a), moon(Doing::Failed, true, f),
    ];
    let px = pixels(&moons, None);
    // Working: its static pixel of the orbit in its brand's colour and, dimmer, the four round it.
    let rim = |colour: Color| theme::mix(colour, NIGHT, RIM);
    let (x, y) = path[w];
    let mut round = vec![(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
    round.sort_by_key(|&(x, y)| (y, x));
    assert_eq!((lit(&px, BRAND), lit(&px, rim(BRAND))), (vec![(x, y)], round.clone()), "working: the brand's colour, centred on the orbit");
    let bare = pixels(&[], None);
    for &(x, y) in &path[path.len() - 6..] {
        if x.abs_diff(path[w].0) + y.abs_diff(path[w].1) > 1 {
            assert_eq!(px[y][x], bare[y][x], "no trail behind the working moon");
        }
    }
    assert_eq!(lit(&px, theme::mix(BRAND, NIGHT, 0.55)), [path[i]], "resting: one dim pixel on the orbit");
    let (x, y) = path[a];
    assert_eq!((px[y][x], px[y][x + 1], px[y - 1][x]), (Some(theme::AMBER), Some(rim(theme::AMBER)), Some(rim(theme::AMBER))), "waiting: amber");
    assert_eq!((px[y][x + 2], px[y + 1][x + 1]), (Some(theme::mix(theme::AMBER, NIGHT, 0.62)), Some(theme::mix(theme::AMBER, NIGHT, 0.62))), "with its halo");
    let (x, y) = path[f];
    assert_eq!((px[y][x], px[y + 1][x]), (Some(theme::RUBY), Some(rim(theme::RUBY))), "failed: ruby");
    assert_eq!(px[y][x + 2], Some(theme::mix(theme::RUBY, NIGHT, 0.62)), "selected: a halo round it");
}

#[test]
fn reordering_and_newcomers_preserve_existing_moon_positions() {
    let len = path().len();
    let apart = |a: usize, b: usize| a.abs_diff(b).min(len - a.abs_diff(b));
    let mut travel = Travel::default();
    travel.note(["a"]);
    let a = travel.leg("a").place();
    assert_eq!(a, (FIRST_HOME * len as f32) as usize);
    travel.note(["b", "a"]);
    let b = travel.leg("b").place();
    assert_eq!(apart(a, b), len / 2);
    travel.note(["c", "a", "b"]);
    assert_eq!((travel.leg("a").place(), travel.leg("b").place()), (a, b));
    let c = travel.leg("c").place();
    assert!(apart(c, a) >= len / 4 - 1 && apart(c, b) >= len / 4 - 1);
    travel.note(["a", "c"]);
    assert_eq!(travel.leg("b"), Travel::default().leg("b"), "departed sessions are forgotten");
}

/// bandeja-riel-orbita S13: «el arco cian muestra los pasos hechos». While a live run goes on, the stretch of the orbit
/// of its finished steps is cyan, from the top round to the right; the rest is the track.
#[test]
fn the_steps_a_live_run_finished_light_the_orbit_in_cyan_from_the_top() {
    assert_eq!(ARC, theme::mix(theme::CYAN, NIGHT, 0.5));
    let count = |px: &[Vec<Option<Color>>], colour: Color| px.iter().flatten().filter(|p| **p == Some(colour)).count();
    let track = count(&pixels(&[], None), TRACK);
    assert_eq!(count(&pixels(&[], Some((0, 7))), ARC), 0, "nothing done yet");
    let half = pixels(&[], Some((1, 2)));
    let (top, right, bottom) = (point(-std::f32::consts::FRAC_PI_2), point(0.0), point(std::f32::consts::FRAC_PI_2 + 0.1));
    assert_eq!((half[top.1][top.0], half[right.1][right.0], half[bottom.1][bottom.0]), (Some(ARC), Some(ARC), Some(TRACK)), "half: from the top round the right side");
    let lit = count(&half, ARC);
    assert!(lit.abs_diff(track / 2) <= 3, "{lit} of {track}");
    assert_eq!(count(&pixels(&[], Some((7, 7))), TRACK), 0, "all done: the whole orbit");
}
