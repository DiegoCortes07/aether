//! The clock of the TUI's few small animations: the spinners of the chat's live rows (a running turn, its tool row, a
//! running `!` line), the star of the pending task in course, which twinkles on the frames of that same running turn
//! (`chat::constellation`), the turning dot of a working session on the radar, and, with «Riel · Órbita», the moons of
//! the orbit (`universe::orbit`, bandeja-riel-orbita S12): a working agent's goes round in about 45 s, every other one
//! stays still. They move only at these frames, which run only while some session works (the radar's `moving`; with
//! the rail, running a tool is working too): with all resting or waiting the orbit asks for no frame, and the screen at
//! rest never wakes for it. Nothing else
//! animates (the sky of `universe.rs` stays still).
//!
//! The cap. One frame lasts `FRAME` (100 ms): the animations run at 10 fps at most, never above the 15 fps maximum
//! (`MAX_FPS`) the TUI allows them. A frame's phase is a pure function of the time since the clock started
//! (`phase`), so a frame is drawn only when the phase changed, and the loop (`run_loop_hosted`) waits at most until the
//! next phase starts (`until_next`) — and only while something that animates is on screen; at rest it wakes exactly
//! as it would without this clock.
//!
//! An animation frame redraws nothing by itself: it is an ordinary draw of the state the loop already holds (no mirror
//! read, no fit, no board rebuild), and ratatui writes to the console only the cells that differ from the last frame,
//! which between two phases are the animated glyphs alone.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// One animation frame in milliseconds: 10 fps.
pub(super) const FRAME_MS: u64 = 100;
/// One animation frame.
pub(super) const FRAME: Duration = Duration::from_millis(FRAME_MS);
/// The most frames a second any animation may take; `FRAME` keeps under it (checked when the TUI is compiled).
pub(super) const MAX_FPS: u64 = 15;
const _: () = assert!(1000 / FRAME_MS <= MAX_FPS, "the animations would run above their fps cap");

/// The glyphs of a spinner, one cell wide, a quarter turn each: the chat's live rows and a working session's dot.
pub(super) const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

/// The spinner glyph of `phase`.
pub(super) fn spinner(phase: u64) -> &'static str {
    SPINNER[(phase % SPINNER.len() as u64) as usize]
}

/// The frame `elapsed` falls in.
pub(super) fn phase(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis() / u128::from(FRAME_MS)).unwrap_or(u64::MAX)
}

/// How long after `elapsed` the next frame starts: more than nothing, `FRAME` at most.
pub(super) fn until_next(elapsed: Duration) -> Duration {
    let into = elapsed.as_nanos() % FRAME.as_nanos();
    FRAME - Duration::from_nanos(u64::try_from(into).unwrap_or(0))
}

/// Where the animations take their time from.
#[derive(Clone, Debug, Default)]
pub(super) enum Clock {
    /// Nothing moves: the glyphs are drawn still and the loop never wakes for a frame. The loop tests that do not
    /// look at the animations run with it, so their frames and waits stay what they were.
    #[default]
    Still,
    /// The monotonic time since the clock started.
    Live(Instant),
    /// The time a test sets, in milliseconds.
    #[cfg_attr(not(test), allow(dead_code))]
    Fake(Arc<AtomicU64>),
}

impl Clock {
    pub(super) fn live() -> Self {
        Self::Live(Instant::now())
    }

    /// A clock at 0 ms and the handle a test moves it with.
    #[cfg(test)]
    pub(super) fn fake() -> (Self, Arc<AtomicU64>) {
        let at = Arc::new(AtomicU64::new(0));
        (Self::Fake(Arc::clone(&at)), at)
    }

    fn elapsed(&self) -> Option<Duration> {
        match self {
            Self::Still => None,
            Self::Live(start) => Some(start.elapsed()),
            Self::Fake(at) => Some(Duration::from_millis(at.load(Ordering::SeqCst))),
        }
    }

    /// The frame now; `None` for a still clock.
    pub(super) fn phase(&self) -> Option<u64> {
        self.elapsed().map(phase)
    }

    /// How long until the next frame starts; `None` for a still clock.
    pub(super) fn until_next(&self) -> Option<Duration> {
        self.elapsed().map(until_next)
    }
}
