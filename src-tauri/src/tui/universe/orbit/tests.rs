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

fn moon(doing: Doing, selected: bool) -> Moon {
    Moon { doing, colour: BRAND, selected }
}

/// The pixels with `moons` at `frame` and no live run.
fn pixels_at(moons: &[Moon], frame: Option<u64>) -> Vec<Vec<Option<Color>>> {
    pixels(moons, frame, None)
}

/// The pixel at the moon `index` of `moons` at `frame`.
fn at(moons: &[Moon], index: usize, frame: Option<u64>) -> (usize, usize) {
    let tick = frame.map_or(0.0, |frame| frame as f32 / FRAMES_PER_TICK as f32);
    point(angle(moons[index].doing, index, moons.len(), tick))
}

/// bandeja-riel-orbita S12: «Lunas de la órbita según el estado». A working moon is its brand's colour and goes round
/// in 120 ticks of 0.4 s with a trail behind it; a resting one is small, dim and drifts; one waiting is amber and beats
/// (lit for two ticks, dim for two); one that failed is ruby and stays; the selected one wears a halo. With no frame
/// (nothing works, the screen never wakes) every moon is at its place and a waiting one is lit.
#[test]
fn each_moon_says_what_its_agent_does_and_only_working_and_resting_ones_move_with_the_frames() {
    let moons = [moon(Doing::Working, false), moon(Doing::Idle, false), moon(Doing::Waiting, false), moon(Doing::Failed, true)];
    let still = pixels_at(&moons, None);
    let (wx, wy) = at(&moons, 0, None);
    assert_eq!(still[wy][wx], Some(BRAND), "working: the brand's colour");
    assert_eq!(still[wy + 1][wx + 1], Some(BRAND), "two pixels by two");
    let (ix, iy) = at(&moons, 1, None);
    assert_eq!(still[iy][ix], Some(theme::mix(BRAND, NIGHT, 0.55)), "resting: dim");
    let (ax, ay) = at(&moons, 2, None);
    assert_eq!(still[ay][ax], Some(theme::AMBER), "waiting and nothing moves: lit");
    let (fx, fy) = at(&moons, 3, None);
    assert_eq!(still[fy][fx], Some(theme::RUBY), "failed: ruby");
    assert_eq!(still[fy][fx + 2], Some(theme::mix(theme::RUBY, NIGHT, 0.62)), "selected: a halo at its right");
    // The trail: the pixel of the ellipse right behind the working moon.
    let (tx, ty) = point(angle(Doing::Working, 0, 4, 0.0) - TRAIL[0]);
    assert_eq!(still[ty][tx], Some(theme::mix(BRAND, NIGHT, 0.5)), "its trail");
    // A quarter of a turn later (30 ticks): the working moon went a quarter round, the resting one an eighth of that,
    // the waiting and the failed ones stayed; the waiting one is dim on ticks 2 and 3 of every 4.
    let frame = Some(30 * FRAMES_PER_TICK);
    assert_eq!(at(&moons, 0, frame), point(angle(Doing::Working, 0, 4, 0.0) + std::f32::consts::FRAC_PI_2));
    assert_ne!(at(&moons, 0, frame), at(&moons, 0, None));
    assert_eq!(at(&moons, 1, frame), point(angle(Doing::Idle, 1, 4, 0.0) + std::f32::consts::FRAC_PI_2 * DRIFT));
    assert_eq!((at(&moons, 2, frame), at(&moons, 3, frame)), (at(&moons, 2, None), at(&moons, 3, None)));
    let moved = pixels_at(&moons, frame);
    let (wx, wy) = at(&moons, 0, frame);
    assert_eq!(moved[wy][wx], Some(BRAND));
    assert_eq!(pixels_at(&moons, Some(2 * FRAMES_PER_TICK))[ay][ax], Some(theme::mix(theme::AMBER, NIGHT, 0.4)), "the beat: dim");
    assert_eq!(pixels_at(&moons, Some(4 * FRAMES_PER_TICK))[ay][ax], Some(theme::AMBER), "the beat: lit again");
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
