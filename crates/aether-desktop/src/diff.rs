//! Whether the screen changed, and whether it has stopped changing. Works on a small grey picture of the screen.
use std::time::{Duration, Instant};

pub const COLS: usize = 96;
pub const ROWS: usize = 54;

/// Pixels read on each side of a cell. Six see the strokes of a line of small text, and cost the same on any monitor.
const SAMPLES: usize = 6;
/// A smaller difference in a cell is a gradient or a rounding, not something drawn.
const DRAWN: u8 = 3;
/// A caret one to three pixels wide darkens one column of samples of its cell: never more than this.
const CARET: u8 = 48;
/// A video needs this long to be told from a window that opens with an animation.
const RESTLESS_AFTER: Duration = Duration::from_millis(300);
/// More of the screen than this is what the act moved (a page that scrolls), not something that plays in a part of it.
const MOST_RESTLESS: usize = COLS * ROWS / 2;

/// Mean brightness of each cell.
#[derive(Clone, PartialEq, Eq)]
pub struct Thumb(pub Vec<u8>);

/// From 32-bit BGRX rows of `stride` bytes. Reads a sample of each cell, not every pixel.
pub fn thumb(bgrx: &[u8], width: usize, height: usize, stride: usize) -> Thumb {
    // The middle of each sample's share of the picture, also when a cell is smaller than a pixel.
    let place = |n: usize, side: usize, cells: usize| (2 * n + 1) * side / (2 * cells * SAMPLES);
    let columns: Vec<usize> = (0..COLS * SAMPLES).map(|n| place(n, width, COLS) * 4).collect();
    let mut cells = Vec::with_capacity(COLS * ROWS);
    for row in 0..ROWS {
        let mut sums = [0u32; COLS];
        for n in row * SAMPLES..(row + 1) * SAMPLES {
            let start = place(n, height, ROWS) * stride;
            let line = bgrx.get(start..).unwrap_or_default();
            for (sum, columns) in sums.iter_mut().zip(columns.as_chunks::<SAMPLES>().0) {
                for &x in columns {
                    if let Some(&[b, g, r]) = line.get(x..x + 3) { *sum += (u32::from(b) + 5 * u32::from(g) + 2 * u32::from(r)) / 8; }
                }
            }
        }
        cells.extend(sums.iter().map(|sum| (sum / (SAMPLES * SAMPLES) as u32) as u8));
    }
    Thumb(cells)
}

/// Whether a person would notice these cells, each with how much it differs. A caret is a thin mark in one place.
fn noticeable(cells: impl Iterator<Item = (usize, u8)>) -> bool {
    let (mut top, mut bottom, mut left, mut right, mut strongest) = (ROWS, 0, COLS, 0, 0);
    for (cell, difference) in cells.filter(|(_, difference)| *difference >= DRAWN) {
        let (row, col) = (cell / COLS, cell % COLS);
        (top, bottom, left, right) = (top.min(row), bottom.max(row), left.min(col), right.max(col));
        strongest = strongest.max(difference);
    }
    if strongest == 0 { return false; }
    let (rows, cols) = (bottom - top + 1, right - left + 1);
    strongest > CARET || !((cols == 1 && rows <= 5) || (cols == 2 && rows <= 3))
}

/// Whether a person would see a difference: a caret that blinks is not one.
pub fn changed(before: &Thumb, after: &Thumb) -> bool {
    before.0.len() != after.0.len() || noticeable(before.0.iter().zip(&after.0).map(|(a, b)| a.abs_diff(*b)).enumerate())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Waiting, Settled, TimedOut }

/// How long to wait after an act.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// No change by then: the act had no visible effect.
    pub first: Duration,
    /// Quiet for this long after a change: settled.
    pub quiet: Duration,
    pub cap: Duration,
}

/// One cell while it moves without ever being still for as long as `Patience::quiet`.
#[derive(Clone, Copy)]
struct Run { since: Instant, last: Instant, brighter: bool, turns: u8, strongest: u8 }

/// Follows the screen after an act. Cells that never stop moving (a video, a spinner) do not hold it back.
pub struct Settle {
    before: Thumb,
    now: Thumb,
    /// Each cell when it last moved: a slow fade adds up against it instead of passing below notice.
    mark: Thumb,
    runs: Vec<Option<Run>>,
    restless: Vec<bool>,
    start: Instant,
    patience: Patience,
}

impl Settle {
    pub fn new(before: Thumb, start: Instant, patience: Patience) -> Self {
        let cells = before.0.len();
        Self { now: before.clone(), mark: before.clone(), before, runs: vec![None; cells], restless: vec![false; cells], start, patience }
    }

    pub fn push(&mut self, now: Instant, thumb: &Thumb) -> Phase {
        let elapsed = now.saturating_duration_since(self.start);
        if thumb.0.len() == self.before.0.len() { self.follow(now, thumb); }
        // Before the cap: a quiet screen is settled however late its picture came.
        if !self.moving() && (self.changed() || elapsed >= self.patience.first) { return Phase::Settled; }
        if elapsed >= self.patience.cap { Phase::TimedOut } else { Phase::Waiting }
    }

    /// Whether anything changed since the act.
    pub fn changed(&self) -> bool {
        noticeable(self.steady().map(|cell| (cell, self.before.0[cell].abs_diff(self.now.0[cell]))))
    }

    fn follow(&mut self, now: Instant, thumb: &Thumb) {
        self.now.clone_from(thumb);
        for ((run, mark), value) in self.runs.iter_mut().zip(&mut self.mark.0).zip(&thumb.0) {
            let difference = mark.abs_diff(*value);
            if difference >= DRAWN {
                let brighter = value > mark;
                let run = run.get_or_insert(Run { since: now, last: now, brighter, turns: 0, strongest: 0 });
                run.turns = run.turns.saturating_add(u8::from(run.brighter != brighter));
                (run.last, run.brighter, run.strongest) = (now, brighter, run.strongest.max(difference));
                *mark = *value;
            } else if run.is_some_and(|run| now.saturating_duration_since(run.last) >= self.patience.quiet) {
                *run = None;
            }
        }
        self.find_restless();
    }

    /// Marks the cells of a video or a spinner. They go up and down again and again, while a window that opens or a menu that
    /// fades in goes from one picture to another. Their neighbours are marked too, since not all of a video moves all the time.
    fn find_restless(&mut self) {
        let long = RESTLESS_AFTER.min(self.patience.cap / 2);
        self.restless.fill(false);
        for (cell, run) in self.runs.iter().enumerate() {
            if !run.is_some_and(|run| run.turns >= 2 && run.last.saturating_duration_since(run.since) >= long) { continue; }
            let (row, col) = (cell / COLS, cell % COLS);
            for row in row.saturating_sub(1)..(row + 2).min(ROWS) {
                let near = row * COLS + col.saturating_sub(1)..row * COLS + (col + 2).min(COLS);
                if let Some(cells) = self.restless.get_mut(near) { cells.fill(true); }
            }
        }
        if self.restless.iter().filter(|restless| **restless).count() > MOST_RESTLESS { self.restless.fill(false); }
    }

    fn steady(&self) -> impl Iterator<Item = usize> + '_ {
        self.restless.iter().enumerate().filter(|(_, restless)| !**restless).map(|(cell, _)| cell)
    }

    /// Whether something that matters has moved within the last `quiet`.
    fn moving(&self) -> bool {
        noticeable(self.steady().filter_map(|cell| self.runs[cell].map(|run| (cell, run.strongest))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen to draw on.
    #[derive(Clone)]
    struct Screen { width: usize, height: usize, bgrx: Vec<u8> }
    impl Screen {
        fn new(width: usize, height: usize, grey: u8) -> Self { Self { width, height, bgrx: vec![grey; width * height * 4] } }
        fn desktop() -> Self { Self::new(1920, 1080, 250) }
        fn fill(mut self, x: usize, y: usize, w: usize, h: usize, grey: u8) -> Self {
            for row in y..(y + h).min(self.height) { self.bgrx[(row * self.width + x) * 4..(row * self.width + (x + w).min(self.width)) * 4].fill(grey); }
            self
        }
        /// Strokes one pixel wide every six, twelve high: what a line of small text leaves.
        fn text(mut self, x: usize, y: usize, w: usize) -> Self {
            for stroke in (x..x + w).step_by(6) { self = self.fill(stroke, y, 1, 12, 30); }
            self
        }
        fn thumb(&self) -> Thumb { thumb(&self.bgrx, self.width, self.height, self.width * 4) }
    }

    const PATIENCE: Patience = Patience { first: Duration::from_millis(250), quiet: Duration::from_millis(100), cap: Duration::from_millis(1500) };
    const FRAME: u64 = 30;

    /// Shows the thumb of each moment every 30 ms until it is no longer waiting. Returns when that was, how it ended and whether anything changed.
    fn follow(before: &Thumb, patience: Patience, at: impl Fn(u64) -> Thumb) -> (u64, Phase, bool) {
        let start = Instant::now();
        let mut settle = Settle::new(before.clone(), start, patience);
        for n in 1.. {
            let ms = n * FRAME;
            let phase = settle.push(start + Duration::from_millis(ms), &at(ms));
            if phase != Phase::Waiting { return (ms, phase, settle.changed()); }
            assert!(ms < 10_000, "it never ended");
        }
        unreachable!()
    }

    /// Fills a block of cells with something that is different in every frame.
    fn noise(mut thumb: Thumb, seed: u64, rows: std::ops::Range<usize>, cols: std::ops::Range<usize>) -> Thumb {
        for row in rows {
            for col in cols.clone() {
                let mut x = (seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ ((row * COLS + col) as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                x ^= x >> 31;
                thumb.0[row * COLS + col] = (x.wrapping_mul(0x94d0_49bb_1331_11eb) >> 56) as u8;
            }
        }
        thumb
    }
    fn block(mut thumb: Thumb, rows: std::ops::Range<usize>, cols: std::ops::Range<usize>, grey: u8) -> Thumb {
        for row in rows { thumb.0[row * COLS + cols.start..row * COLS + cols.end].fill(grey); }
        thumb
    }

    #[test]
    fn a_thumb_is_the_brightness_of_each_part_of_the_picture() {
        let t = Screen::new(1920, 1080, 0).fill(960, 0, 960, 1080, 200).thumb();
        assert_eq!(t.0.len(), COLS * ROWS);
        for row in 0..ROWS { assert_eq!((t.0[row * COLS + 47], t.0[row * COLS + 48]), (0, 200)); }
        let green = thumb(&[0, 255, 0, 0].repeat(96 * 54), 96, 54, 96 * 4);
        let blue = thumb(&[255, 0, 0, 0].repeat(96 * 54), 96, 54, 96 * 4);
        assert!(green.0[0] > blue.0[0], "the eye sees green brighter than blue");
        assert!(thumb(&[9, 9, 9, 255].repeat(96 * 54), 96, 54, 96 * 4).0.iter().all(|v| *v == 9), "the fourth byte is not part of the picture");
    }

    #[test]
    fn any_size_and_any_stride_gives_a_thumb() {
        let padded: Vec<u8> = (0..60).flat_map(|_| [vec![100; 200 * 4], vec![255; 32]].concat()).collect();
        assert!(thumb(&padded, 200, 60, 200 * 4 + 32).0.iter().all(|v| *v == 100), "the end of the row is not part of the picture");
        for (w, h) in [(1, 1), (10, 7), (97, 55), (1366, 768), (1080, 1920)] { assert!(Screen::new(w, h, 77).thumb().0.iter().all(|v| *v == 77), "{w}x{h}"); }
        assert_eq!(thumb(&[], 100, 100, 400).0.len(), COLS * ROWS);
        assert_eq!(thumb(&[1; 50], 100, 100, 400).0.len(), COLS * ROWS);
        assert_eq!(thumb(&[], 0, 0, 0).0.len(), COLS * ROWS);
    }

    #[test]
    fn a_blinking_caret_is_not_a_change() {
        for (screen, height) in [(Screen::desktop(), 20), (Screen::desktop(), 48), (Screen::new(1366, 768, 250), 18), (Screen::new(3840, 2160, 250), 40)] {
            let before = screen.thumb();
            for step in 0..60 {
                let caret = screen.clone().fill(300 + step, 200 + step, 1 + step % 2, height, 0).thumb();
                assert!(!changed(&before, &caret), "{}x{} at {step}", screen.width, screen.height);
            }
        }
        let same = Screen::desktop().thumb();
        assert!(!changed(&same, &same));
    }

    #[test]
    fn what_a_person_would_see_is_a_change() {
        let screen = Screen::desktop().fill(400, 300, 110, 32, 225);
        let before = screen.thumb();
        assert!(changed(&before, &screen.clone().fill(400, 300, 110, 32, 215).thumb()), "a button under the pointer");
        assert!(changed(&before, &screen.clone().fill(400, 300, 110, 32, 90).thumb()), "a button that is pressed");
        assert!(changed(&before, &screen.clone().fill(700, 100, 220, 300, 240).thumb()), "a menu almost as white as the page");
        assert!(changed(&before, &screen.clone().text(200, 700, 260).thumb()), "a line of small text");
        assert!(changed(&before, &screen.clone().fill(1000, 600, 30, 30, 20).thumb()), "an icon");
        let large = Screen::new(3840, 2160, 250);
        assert!(changed(&large.thumb(), &large.clone().text(200, 700, 400).thumb()), "the same line on a larger monitor");
    }

    #[test]
    fn a_screen_that_does_not_answer_settles_at_the_first_limit() {
        let still = Screen::desktop().thumb();
        assert_eq!(follow(&still, PATIENCE, |_| still.clone()), (270, Phase::Settled, false));
        let caret = Screen::desktop().fill(300, 200, 2, 20, 0).thumb();
        let blinking = |ms: u64| if (ms / 90).is_multiple_of(2) { still.clone() } else { caret.clone() };
        assert_eq!(follow(&still, PATIENCE, blinking), (270, Phase::Settled, false), "a caret is not an answer");
    }

    #[test]
    fn a_menu_that_opens_settles_as_soon_as_it_is_quiet() {
        let before = Screen::desktop().thumb();
        let menu = block(before.clone(), 10..25, 20..35, 200);
        let at_once = |ms: u64| if ms < 60 { before.clone() } else { menu.clone() };
        assert_eq!(follow(&before, PATIENCE, at_once), (180, Phase::Settled, true));
        // It fades in over 150 ms, a few levels at a time.
        let fading = |ms: u64| block(before.clone(), 10..25, 20..35, 250 - (ms.min(150) / 3) as u8);
        assert_eq!(follow(&before, PATIENCE, fading), (270, Phase::Settled, true));
    }

    #[test]
    fn a_change_that_comes_late_is_still_waited_for() {
        let before = Screen::desktop().thumb();
        let late = |ms: u64| if ms < 240 { before.clone() } else { block(before.clone(), 0..54, 0..96, 120) };
        assert_eq!(follow(&before, PATIENCE, late), (360, Phase::Settled, true));
        let slow = |ms: u64| block(before.clone(), 5..50, 5..90, 250 - (ms.min(600) / 12) as u8);
        let (ms, phase, moved) = follow(&before, PATIENCE, slow);
        assert_eq!((phase, moved), (Phase::Settled, true));
        assert!(ms >= 690, "a fade of two levels a frame was taken for quiet at {ms} ms");
    }

    #[test]
    fn a_video_in_a_corner_does_not_hold_back_a_dialog() {
        let desktop = Screen::desktop().thumb();
        let video = |thumb: Thumb, ms: u64| noise(thumb, ms, 35..52, 60..92);
        let before = video(desktop.clone(), 0);
        let dialog = |ms: u64| { let t = video(desktop.clone(), ms); if ms < 90 { t } else { block(t, 8..24, 10..45, 210) } };
        let (ms, phase, moved) = follow(&before, PATIENCE, dialog);
        assert_eq!((phase, moved), (Phase::Settled, true));
        assert!(ms <= 450, "it took {ms} ms");
        let (ms, phase, moved) = follow(&before, PATIENCE, |ms| video(desktop.clone(), ms));
        assert_eq!((phase, moved), (Phase::Settled, false), "the video alone is not an answer to the act");
        assert!(ms <= 450, "it took {ms} ms");
        let covered = |ms: u64| { let t = video(desktop.clone(), ms); if ms < 90 { t } else { block(t, 30..54, 50..96, 210) } };
        let (ms, phase, moved) = follow(&before, PATIENCE, covered);
        assert_eq!((ms, phase, moved), (210, Phase::Settled, true), "a dialog over the video stops it");
    }

    #[test]
    fn a_video_of_few_frames_and_a_spinner_are_ignored_too() {
        let desktop = Screen::desktop().thumb();
        let film = |ms: u64| noise(noise(desktop.clone(), ms / 60, 10..30, 10..50), ms, 45..48, 80..84);
        let (ms, phase, moved) = follow(&film(0), PATIENCE, film);
        assert_eq!((phase, moved), (Phase::Settled, false));
        assert!(ms <= 600, "it took {ms} ms");
    }

    #[test]
    fn a_page_that_never_stops_scrolling_runs_out_of_time() {
        let page = |ms: u64| noise(Screen::desktop().thumb(), ms, 5..54, 0..96);
        assert_eq!(follow(&page(0), PATIENCE, page), (1500, Phase::TimedOut, true));
        let stops = |ms: u64| page(ms.min(600));
        assert_eq!(follow(&page(0), PATIENCE, stops), (720, Phase::Settled, true));
    }

    #[test]
    fn what_goes_back_to_how_it_was_did_not_change() {
        let before = Screen::desktop().thumb();
        let flash = |ms: u64| if (60..150).contains(&ms) { block(before.clone(), 10..12, 10..20, 100) } else { before.clone() };
        assert_eq!(follow(&before, PATIENCE, flash), (270, Phase::Settled, false));
    }

    #[test]
    fn a_picture_that_comes_after_the_cap_can_still_settle_it() {
        let (before, start) = (Screen::desktop().thumb(), Instant::now());
        let mut settle = Settle::new(before.clone(), start, PATIENCE);
        assert_eq!(settle.push(start + Duration::from_secs(9), &before), Phase::Settled);
        let mut settle = Settle::new(before.clone(), start, PATIENCE);
        assert_eq!(settle.push(start + Duration::from_secs(9), &block(before, 0..9, 0..9, 0)), Phase::TimedOut);
        assert!(settle.changed());
    }
}
