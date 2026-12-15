//! How full the model's input budget is decides how much work memory may do: nothing extra while small, local
//! preparation first, a cached synthesis next, and no new inference at all when the window is nearly gone.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// Under 70% of the budget.
    Normal,
    /// 70% to under 85%: compute the cut locally.
    Prepare,
    /// 85% to under 95%: reuse or update a synthesis.
    Refresh,
    /// 95% or more (or no budget at all): local path only.
    Critical,
}

pub(crate) fn level(estimated_tokens: usize, budget_tokens: usize) -> Level {
    if budget_tokens == 0 { return Level::Critical; }
    let used = estimated_tokens as u128 * 100;
    let budget = budget_tokens as u128;
    if used >= budget * 95 { Level::Critical }
    else if used >= budget * 85 { Level::Refresh }
    else if used >= budget * 70 { Level::Prepare }
    else { Level::Normal }
}

impl Level {
    /// A new synthesis needs enough new material since the last one: a covered interval is never summarized again.
    #[cfg_attr(not(test), allow(dead_code))] // wired by T4 (synthesis)
    pub(crate) fn allows_new_synthesis(self, new_rows: usize, new_bytes: usize, min_rows: usize, min_bytes: usize) -> bool {
        let factor = match self {
            Level::Normal | Level::Critical => return false,
            Level::Prepare => 2,
            Level::Refresh => 1,
        };
        new_rows >= min_rows.saturating_mul(factor) && new_bytes >= min_bytes.saturating_mul(factor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_switch_exactly_at_the_documented_percentages() {
        for (used, expected) in [(0, Level::Normal), (69, Level::Normal), (70, Level::Prepare), (84, Level::Prepare),
            (85, Level::Refresh), (94, Level::Refresh), (95, Level::Critical), (250, Level::Critical)] {
            assert_eq!(level(used, 100), expected, "{used}%");
        }
    }

    #[test]
    fn zero_budget_is_critical_and_huge_values_do_not_overflow() {
        assert_eq!(level(0, 0), Level::Critical);
        assert_eq!(level(10, 0), Level::Critical);
        assert_eq!(level(usize::MAX, usize::MAX), Level::Critical);
        assert_eq!(level(usize::MAX / 2, usize::MAX), Level::Normal);
    }

    #[test]
    fn synthesis_gate_requires_new_material_by_level() {
        assert!(!Level::Normal.allows_new_synthesis(1000, 1_000_000, 8, 6000));
        assert!(!Level::Critical.allows_new_synthesis(1000, 1_000_000, 8, 6000));
        assert!(Level::Refresh.allows_new_synthesis(8, 6000, 8, 6000));
        assert!(!Level::Refresh.allows_new_synthesis(7, 6000, 8, 6000));
        assert!(!Level::Refresh.allows_new_synthesis(8, 5999, 8, 6000));
        assert!(!Level::Prepare.allows_new_synthesis(15, 12_000, 8, 6000));
        assert!(!Level::Prepare.allows_new_synthesis(16, 11_999, 8, 6000));
        assert!(Level::Prepare.allows_new_synthesis(16, 12_000, 8, 6000));
    }
}
