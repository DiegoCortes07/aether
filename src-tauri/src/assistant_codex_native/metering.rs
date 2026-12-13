//! `exec --json` reports thread totals. Keep their baselines separate from the
//! usage log (which only knows per-turn numbers) and out of persistent state.
use crate::aether::latency::NativeTiming;
use crate::assistant::usage::Usage;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

const CAPACITY: usize = 64;

struct Snapshot {
    thread: String,
    scope: u64,
    model: String,
    totals: Usage,
}

#[derive(Default)]
pub(crate) struct Counters(Mutex<VecDeque<Snapshot>>);

impl Counters {
    /// Consume before dispatch. A failed, cancelled or unreported turn leaves
    /// a gap: a later difference could include work from two separate prompts.
    pub(super) fn take(&self, thread: &str, scope: u64, model: &str) -> Option<Usage> {
        let mut rows = self.0.lock().unwrap();
        let pos = rows.iter().position(|row| row.thread == thread)?;
        let old = rows.remove(pos)?;
        (old.scope == scope && old.model == model).then_some(old.totals)
    }

    pub(super) fn remember(&self, thread: String, scope: u64, model: &str, totals: Usage) {
        let mut rows = self.0.lock().unwrap();
        rows.retain(|row| row.thread != thread);
        if rows.len() >= CAPACITY { rows.pop_front(); }
        rows.push_back(Snapshot { thread, scope, model: model.into(), totals });
    }
}

/// A cached count is a subset, not additional input. Do not seed the next
/// baseline with an impossible reading or carry a miss across normalization.
pub(super) fn checked(mut value: Usage) -> Usage {
    if matches!((value.input, value.cache_read), (Some(n), Some(c)) if c > n) {
        value.cache_read = None;
    }
    value.cache_miss = None;
    value.with_derived_miss()
}

pub(super) fn prefer_turn(turn: Option<Usage>, inferred: Option<Usage>) -> Option<Usage> {
    let Some(mut direct) = turn else { return inferred };
    if let Some(fallback) = inferred {
        direct.input = direct.input.or(fallback.input);
        direct.cache_read = direct.cache_read.or(fallback.cache_read);
        direct.output = direct.output.or(fallback.output);
    }
    Some(checked(direct))
}

/// Each counter has its own epoch. A decrease starts a new baseline, never a
/// negative charge or a silent zero. A missing sample breaks only that series.
pub(crate) fn difference(now: Usage, previous: Usage) -> Usage {
    let delta = |value: Option<u64>, before: Option<u64>| value?.checked_sub(before?);
    checked(Usage {
        input: delta(now.input, previous.input),
        output: delta(now.output, previous.output),
        cache_read: delta(now.cache_read, previous.cache_read),
        ..Usage::default()
    })
}

pub(super) struct Clock {
    start: Instant,
    sample: NativeTiming,
}

impl Clock {
    pub(super) fn start(resumed: bool) -> Self {
        Self { start: Instant::now(), sample: NativeTiming { resumed, ..NativeTiming::default() } }
    }

    fn elapsed(&self) -> u64 { self.start.elapsed().as_micros() as u64 }

    pub(super) fn sent(&mut self) { self.sample.setup_us = Some(self.elapsed()); }

    pub(super) fn acknowledged(&mut self) {
        if self.sample.resume_us.is_none() {
            self.sample.resume_us = self.sample.setup_us.map(|sent| self.elapsed() - sent);
        }
    }

    pub(super) fn text(&mut self, text: &str) {
        if self.sample.first_text_us.is_none() && !text.trim().is_empty() {
            self.sample.first_text_us = Some(self.elapsed());
        }
    }

    pub(super) fn finish(mut self, failed: bool) -> NativeTiming {
        self.sample.failed = failed;
        self.sample.total_us = self.elapsed();
        self.sample
    }
}
