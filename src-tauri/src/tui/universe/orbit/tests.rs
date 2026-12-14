use super::*;

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// bandeja-riel-orbita S10: «el planeta en su órbita»: 28 cells by 13 rows, the planet whole in the middle of an
/// ellipse that clears it, without its sparkles, then the row of the ornaments.
#[test]
fn the_planet_sits_whole_inside_its_orbit_without_sparkles_and_the_ornaments_row_follows() {
    let px = pixels(&[], None, None);
    assert_eq!((px.len(), px[0].len()), (26, 28));
    let lit: usize = px.iter().flatten().filter(|p| p.is_some_and(|c| c != TRACK)).count();
    let planet: usize = figure::MEDIUM.iter().flat_map(|row| row.chars()).filter(|ch| !matches!(ch, '.' | 'y' | '*') && figure::colour(*ch).is_some()).count();
    assert_eq!(lit, planet, "every pixel of the planet, and only those, in its colours");
    // The ellipse goes all the way round: its top and its bottom, its left and its right are on the track.
    for angle in [0.0, 0.25, 0.5, 0.75] {
        let (x, y) = point(angle * std::f32::consts::TAU);
        assert!(px[y][x].is_some(), "{angle}");
    }
    let rows = lines(Ornaments { heart: false, name: false }, &[], None, None);
    assert_eq!(rows.len(), 14);
    assert!(rows.iter().all(|row| text(row).chars().count() == 28));
    assert_eq!(text(&rows[13]).trim(), "", "both ornaments off by default: a blank row");
    assert_eq!(text(&lines(Ornaments { heart: true, name: true }, &[], None, None)[13]).trim(), "Nikolsita ♥");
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
    let px = pixels(&[], None, None);
    let track: Vec<(usize, usize)> = (0..26).flat_map(|y| (0..28).map(move |x| (x, y))).filter(|&(x, y)| px[y][x] == Some(TRACK)).collect();
    assert!(track.iter().all(|at| path.contains(at)), "{track:?}");
    assert!(len - track.len() <= 4, "{} of {len}", track.len());
}

#[test]
fn a_satellite_position_is_the_half_block_pixel_used_by_the_orbit_path() {
    let ring = path();
    for home in [0, 1, ring.len() / 2, ring.len() - 1] {
        let leg = Leg { home, ..Leg::default() };
        assert_eq!(leg.position(None), ring[home], "resting satellite at {home}");
        let moving = Leg { since: Some(0), ..leg };
        let frame = 21;
        let place = moving.place(Some(frame));
        assert_eq!(moving.position(Some(frame)), ring[place], "moving satellite at {place}");
    }
}

/// A moon at work since `since`, resting until then at the pixel `home` of the way.
fn working(home: usize, since: u64) -> Moon {
    let mut travel = Travel::default();
    travel.note([("s", false)], None);
    travel.note([("s", true)], Some(since));
    Moon { doing: Doing::Working, colour: BRAND, selected: false, leg: Leg { home, ..travel.leg("s") } }
}

fn still(doing: Doing, selected: bool, home: usize) -> Moon {
    Moon { doing, colour: BRAND, selected, leg: Leg::resting(home) }
}

/// The pixels of the box that are exactly `colour`.
fn lit(px: &[Vec<Option<Color>>], colour: Color) -> Vec<(usize, usize)> {
    (0..px.len()).flat_map(|y| (0..px[y].len()).map(move |x| (x, y))).filter(|&(x, y)| px[y][x] == Some(colour)).collect()
}

/// bandeja-riel-orbita S12: «Lunas de la órbita según el estado». A working moon is its brand's colour with a trail
/// behind it; «la que descansa es un píxel apagado y quieto»; «la que me espera es ámbar con halo, quieta»; «la que
/// falló es rubí, quieta»; the selected one wears a halo. Every one is centred on its pixel of the orbit.
#[test]
fn each_moon_says_what_its_agent_does_centred_on_its_pixel_of_the_orbit() {
    let path = path();
    let (w, i, a, f) = (0, path.len() / 4, path.len() / 2, 3 * path.len() / 4);
    let moons = [working(w, 0), still(Doing::Idle, false, i), still(Doing::Waiting, false, a), still(Doing::Failed, true, f)];
    let px = pixels(&moons, Some(0), None);
    // Working: its pixel of the orbit in its brand's colour and, dimmer, the four round it.
    let rim = |colour: Color| theme::mix(colour, NIGHT, RIM);
    let (x, y) = path[w];
    let mut round = vec![(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
    round.sort_by_key(|&(x, y)| (y, x));
    assert_eq!((lit(&px, BRAND), lit(&px, rim(BRAND))), (vec![(x, y)], round.clone()), "working: the brand's colour, centred on the orbit");
    // Its trail: the pixels of the orbit it just left that its body does not cover, fading into the night.
    for back in 1..=TRAIL {
        let (tx, ty) = path[(w + path.len() - back) % path.len()];
        let expected = if round.contains(&(tx, ty)) { rim(BRAND) } else { theme::mix(BRAND, NIGHT, 0.4 + back as f32 * 0.1) };
        assert_eq!(px[ty][tx], Some(expected), "the trail, {back} behind");
    }
    assert_eq!(lit(&px, theme::mix(BRAND, NIGHT, 0.55)), [path[i]], "resting: one dim pixel on the orbit");
    let (x, y) = path[a];
    assert_eq!((px[y][x], px[y][x + 1], px[y - 1][x]), (Some(theme::AMBER), Some(rim(theme::AMBER)), Some(rim(theme::AMBER))), "waiting: amber");
    assert_eq!((px[y][x + 2], px[y + 1][x + 1]), (Some(theme::mix(theme::AMBER, NIGHT, 0.62)), Some(theme::mix(theme::AMBER, NIGHT, 0.62))), "with its halo");
    let (x, y) = path[f];
    assert_eq!((px[y][x], px[y + 1][x]), (Some(theme::RUBY), Some(rim(theme::RUBY))), "failed: ruby");
    assert_eq!(px[y][x + 2], Some(theme::mix(theme::RUBY, NIGHT, 0.62)), "selected: a halo round it");
}

/// The bug of the moon that «se reinicia» and did not follow the orbit: a working moon takes the pixels of the orbit
/// one by one, one every `FRAMES_PER_STEP` frames, so between two frames it is either where it was or on the next
/// pixel, all the way round and on to the next round; the moons that do not work never move.
#[test]
fn a_working_moon_goes_round_one_pixel_of_the_orbit_at_a_time_and_only_it_moves() {
    let path = path();
    let moons = [working(0, 0), still(Doing::Idle, false, path.len() / 4), still(Doing::Waiting, false, path.len() / 2), still(Doing::Failed, true, 3 * path.len() / 4)];
    let frames = 2 * path.len() as u64 * FRAMES_PER_STEP;
    let mut steps = 0;
    for frame in 0..frames {
        let (here, next) = (moons[0].leg.place(Some(frame)), moons[0].leg.place(Some(frame + 1)));
        assert_eq!(here, (frame / FRAMES_PER_STEP) as usize % path.len(), "frame {frame}");
        assert!(next == here || next == (here + 1) % path.len(), "frame {frame}: from {here} to {next}");
        steps += usize::from(next != here);
        for moon in &moons[1..] {
            assert_eq!(moon.leg.place(Some(frame)), moon.leg.place(None), "a moon that does not work is still");
        }
    }
    assert_eq!(steps, 2 * path.len(), "two whole rounds, pixel by pixel");
    // On screen: the body is centred on that pixel at every frame.
    for frame in [0, 3 * FRAMES_PER_STEP, 20 * FRAMES_PER_STEP + 4, frames - 1] {
        let (x, y) = path[moons[0].leg.place(Some(frame))];
        let px = pixels(&moons[..1], Some(frame), None);
        assert_eq!(px[y][x], Some(BRAND), "frame {frame}");
        assert!([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)].iter().all(|&(x, y)| px[y][x] == Some(theme::mix(BRAND, NIGHT, RIM))), "frame {frame}");
    }
    // The clock still (no frame): nothing goes round.
    assert_eq!(moons[0].leg.place(None), 0);
}

/// Where a moon is depends only on how long its agent has worked: it sets off from where it rests, rests where it
/// stopped, goes on from there the next time, and nothing takes it back to a starting place. A session that comes
/// takes the place farthest from the others, and nobody else moves for it; one that leaves is forgotten.
#[test]
fn a_moon_sets_off_from_where_it_rests_and_rests_where_it_stopped() {
    let len = path().len();
    let step = FRAMES_PER_STEP;
    let mut travel = Travel::default();
    travel.note([("a", false)], Some(1_000));
    let home = travel.leg("a").place(Some(1_000));
    assert_eq!(home, (FIRST_HOME * len as f32) as usize, "the first moon rests at the lower right");
    assert_eq!(travel.leg("a").place(Some(9_000)), home, "resting: time does not move it");
    // It starts at frame 9000, whatever the clock says by then: it sets off from its place.
    travel.note([("a", true)], Some(9_000));
    assert_eq!(travel.leg("a").place(Some(9_000)), home);
    assert_eq!(travel.leg("a").place(Some(9_000 + 10 * step)), (home + 10) % len);
    // Noted again while it works (it starts a tool, another session moves): it goes on.
    travel.note([("a", true)], Some(9_000 + 4 * step));
    assert_eq!(travel.leg("a").place(Some(9_000 + 10 * step)), (home + 10) % len);
    // It stops after 10 pixels and 3 frames: it rests there.
    let stopped = 9_000 + 10 * step + 3;
    travel.note([("a", false)], Some(stopped));
    assert_eq!((travel.leg("a").place(Some(stopped)), travel.leg("a").place(Some(stopped + 50_000))), ((home + 10) % len, (home + 10) % len));
    // It works again much later: from there, the 3 frames it had gone into the next pixel counted.
    travel.note([("a", true)], Some(80_000));
    assert_eq!(travel.leg("a").place(Some(80_000 + step - 4)), (home + 10) % len);
    assert_eq!(travel.leg("a").place(Some(80_000 + step - 3)), (home + 11) % len);
    // Another session comes: opposite the first, which does not move for it; a third, a quarter away from both.
    let now = Some(80_000);
    let at = |travel: &Travel, id: &str| travel.leg(id).place(now);
    let apart = |a: usize, b: usize| a.abs_diff(b).min(len - a.abs_diff(b));
    let a = at(&travel, "a");
    travel.note([("a", true), ("b", false)], now);
    assert_eq!((at(&travel, "a"), apart(at(&travel, "a"), at(&travel, "b"))), (a, len / 2));
    let b = at(&travel, "b");
    travel.note([("a", true), ("b", false), ("c", false)], now);
    assert_eq!((at(&travel, "a"), at(&travel, "b")), (a, b), "nobody moves for the newcomer");
    assert!(apart(at(&travel, "c"), a) >= len / 4 - 1 && apart(at(&travel, "c"), b) >= len / 4 - 1);
    // One that leaves the rail is forgotten: back, it is a newcomer.
    travel.note([("b", false), ("c", false)], now);
    assert_eq!(travel.leg("a"), Travel::default().leg("a"));
}

/// bandeja-riel-orbita S13: «el arco cian muestra los pasos hechos». While a live run goes on, the stretch of the orbit
/// of its finished steps is cyan, from the top round to the right; the rest is the track.
#[test]
fn the_steps_a_live_run_finished_light_the_orbit_in_cyan_from_the_top() {
    assert_eq!(ARC, theme::mix(theme::CYAN, NIGHT, 0.5));
    let count = |px: &[Vec<Option<Color>>], colour: Color| px.iter().flatten().filter(|p| **p == Some(colour)).count();
    let track = count(&pixels(&[], None, None), TRACK);
    assert_eq!(count(&pixels(&[], None, Some((0, 7))), ARC), 0, "nothing done yet");
    let half = pixels(&[], None, Some((1, 2)));
    let (top, right, bottom) = (point(-std::f32::consts::FRAC_PI_2), point(0.0), point(std::f32::consts::FRAC_PI_2 + 0.1));
    assert_eq!((half[top.1][top.0], half[right.1][right.0], half[bottom.1][bottom.0]), (Some(ARC), Some(ARC), Some(TRACK)), "half: from the top round the right side");
    let lit = count(&half, ARC);
    assert!(lit.abs_diff(track / 2) <= 3, "{lit} of {track}");
    assert_eq!(count(&pixels(&[], None, Some((7, 7))), TRACK), 0, "all done: the whole orbit");
}
