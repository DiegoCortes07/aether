use super::*;

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// bandeja-riel-orbita S10: «el planeta en su órbita»: 28 cells by 13 rows, the planet whole in the middle of an
/// ellipse that clears it, without its sparkles, then the row of the ornaments.
#[test]
fn the_planet_sits_whole_inside_its_orbit_without_sparkles_and_the_ornaments_row_follows() {
    let px = pixels();
    assert_eq!((px.len(), px[0].len()), (26, 28));
    let lit: usize = px.iter().flatten().filter(|p| p.is_some_and(|c| c != TRACK)).count();
    let planet: usize = figure::MEDIUM.iter().flat_map(|row| row.chars()).filter(|ch| !matches!(ch, '.' | 'y' | '*') && figure::colour(*ch).is_some()).count();
    assert_eq!(lit, planet, "every pixel of the planet, and only those, in its colours");
    // The ellipse goes all the way round: its top and its bottom, its left and its right are on the track.
    for angle in [0.0, 0.25, 0.5, 0.75] {
        let (x, y) = point(angle * std::f32::consts::TAU);
        assert!(px[y][x].is_some(), "{angle}");
    }
    let rows = lines(Ornaments { heart: false, name: false });
    assert_eq!(rows.len(), 14);
    assert!(rows.iter().all(|row| text(row).chars().count() == 28));
    assert_eq!(text(&rows[13]).trim(), "", "both ornaments off by default: a blank row");
    assert_eq!(text(&lines(Ornaments { heart: true, name: true })[13]).trim(), "Nikolsita ♥");
}
