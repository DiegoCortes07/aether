//! Five-tier proactivity classifier and delivery policy for autonomous follow-up.
//!
//! Tiers (lowest -> highest):
//! - `Silent`: persist internal state only; never interrupt or show in check-in inbox.
//! - `Informative`: store in deferred inbox (`aether_followup_claims` state `'deferred'`),
//!   surfaced naturally on check-in / `<purpose_index>`.
//! - `Relevant`: deliver on idle tick when topic matches or focus is not deep on another
//!   unrelated goal; respects `NotifySettings.per_hour` routine cap (defers when over cap
//!   or during unrelated deep focus).
//! - `Blocking`: breaks through unrelated focus using reserved emergency slots
//!   (`NeedsInput`, `Permission`, `VerificationFailed`, `Collision`,
//!   `DecisionInvalidatesWork`, `Stalled`, verified unblock of a `block`-marked goal).
//! - `Critical`: delivers immediately on idle tick (overdue VM spend cutoff, active
//!   execution failure loop, security/data-loss risk).
use crate::aether::purpose::evidence::SignalKind;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::aether) enum Tier {
    Silent = 0,
    Informative = 1,
    Relevant = 2,
    Blocking = 3,
    Critical = 4,
}

impl Tier {
    pub(in crate::aether) fn as_str(self) -> &'static str {
        match self {
            Self::Silent => "silent",
            Self::Informative => "informative",
            Self::Relevant => "relevant",
            Self::Blocking => "blocking",
            Self::Critical => "critical",
        }
    }

    pub(in crate::aether) fn label(self) -> &'static str {
        match self {
            Self::Silent => "silencioso",
            Self::Informative => "informativo",
            Self::Relevant => "relevante",
            Self::Blocking => "bloqueante",
            Self::Critical => "crítico",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::aether) enum FocusState {
    /// No competing active goal in the current chat, or topic/project aligns with this goal.
    AlignedOrIdle,
    /// User is actively focused on a different goal or unrelated topic.
    UnrelatedFocus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::aether) struct Budget {
    pub notify_enabled: bool,
    pub per_hour: u32,
    pub routine_delivered_last_hour: u32,
    pub emergency_delivered_last_hour: u32,
}

impl Budget {
    /// Routine hourly cap derived from `NotifySettings.per_hour`, leaving reserved slots
    /// for `Blocking` events so routine updates never starve urgent breakthroughs.
    pub(in crate::aether) fn routine_cap(self) -> u32 {
        let total = self.per_hour.clamp(1, 60);
        if total <= 2 {
            1
        } else {
            total.saturating_sub(self.emergency_reserve()).max(1)
        }
    }

    /// Reserved emergency slots per hour for `Blocking` breakthroughs.
    pub(in crate::aether) fn emergency_reserve(self) -> u32 {
        let total = self.per_hour.clamp(1, 60);
        (total / 3).max(2)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::aether) enum DeliveryAction {
    /// Persist only (`Silent`): never deliver or surface in deferred inbox.
    PersistOnly,
    /// Store as `'deferred'` in `aether_followup_claims` for check-in / `<purpose_index>`.
    Defer,
    /// Deliver immediately on this idle tick.
    DeliverNow,
    /// Suppress without notifying (e.g. muted purpose).
    Suppress,
}

/// Deterministic classification of an observed evidence `SignalKind` into a proactivity `Tier`.
pub(in crate::aether) fn classify_signal(kind: SignalKind, goal_is_blocked: bool, explicit_wait: bool) -> Tier {
    match kind {
        SignalKind::Reopened => Tier::Silent,
        SignalKind::Reported => {
            if explicit_wait {
                Tier::Relevant
            } else {
                Tier::Informative
            }
        }
        SignalKind::VerificationPassed | SignalKind::Integrated => {
            if goal_is_blocked {
                Tier::Blocking
            } else {
                Tier::Relevant
            }
        }
        SignalKind::NeedsInput
        | SignalKind::Permission
        | SignalKind::VerificationFailed
        | SignalKind::Collision
        | SignalKind::Stalled => Tier::Blocking,
        SignalKind::RepeatedFailure => Tier::Critical,
    }
}

/// Decides whether a candidate at `tier` should deliver now, defer to check-in inbox,
/// persist silently, or be suppressed.
pub(in crate::aether) fn decide(
    tier: Tier,
    focus: FocusState,
    budget: Budget,
    muted: bool,
) -> DeliveryAction {
    if muted {
        return DeliveryAction::Suppress;
    }
    match tier {
        Tier::Silent => DeliveryAction::PersistOnly,
        Tier::Informative => DeliveryAction::Defer,
        Tier::Relevant => {
            if !budget.notify_enabled
                || focus == FocusState::UnrelatedFocus
                || budget.routine_delivered_last_hour >= budget.routine_cap()
            {
                DeliveryAction::Defer
            } else {
                DeliveryAction::DeliverNow
            }
        }
        Tier::Blocking => {
            if budget.emergency_delivered_last_hour >= budget.emergency_reserve() {
                DeliveryAction::Defer
            } else {
                DeliveryAction::DeliverNow
            }
        }
        Tier::Critical => DeliveryAction::DeliverNow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_budget(per_hour: u32) -> Budget {
        Budget {
            notify_enabled: true,
            per_hour,
            routine_delivered_last_hour: 0,
            emergency_delivered_last_hour: 0,
        }
    }

    #[test]
    fn five_tiers_classify_and_route_distinctly() {
        assert_eq!(classify_signal(SignalKind::Reopened, false, true), Tier::Silent);
        assert_eq!(classify_signal(SignalKind::Reported, false, false), Tier::Informative);
        assert_eq!(classify_signal(SignalKind::Reported, true, true), Tier::Relevant);
        assert_eq!(classify_signal(SignalKind::VerificationPassed, false, true), Tier::Relevant);
        assert_eq!(classify_signal(SignalKind::VerificationPassed, true, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::Integrated, true, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::NeedsInput, false, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::Permission, false, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::VerificationFailed, false, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::Collision, false, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::Stalled, false, true), Tier::Blocking);
        assert_eq!(classify_signal(SignalKind::RepeatedFailure, false, true), Tier::Critical);

        let b = fresh_budget(6);
        assert_eq!(decide(Tier::Silent, FocusState::AlignedOrIdle, b, false), DeliveryAction::PersistOnly);
        assert_eq!(decide(Tier::Informative, FocusState::AlignedOrIdle, b, false), DeliveryAction::Defer);
        assert_eq!(decide(Tier::Relevant, FocusState::AlignedOrIdle, b, false), DeliveryAction::DeliverNow);
        assert_eq!(decide(Tier::Relevant, FocusState::UnrelatedFocus, b, false), DeliveryAction::Defer);
        assert_eq!(decide(Tier::Blocking, FocusState::UnrelatedFocus, b, false), DeliveryAction::DeliverNow);
        assert_eq!(decide(Tier::Critical, FocusState::UnrelatedFocus, b, false), DeliveryAction::DeliverNow);
    }

    #[test]
    fn routine_cap_defers_relevant_while_reserved_emergency_slots_still_allow_blocking_and_critical() {
        let mut b = fresh_budget(6);
        assert_eq!(b.routine_cap(), 4);
        assert_eq!(b.emergency_reserve(), 2);
        b.routine_delivered_last_hour = b.routine_cap();
        assert_eq!(decide(Tier::Relevant, FocusState::AlignedOrIdle, b, false), DeliveryAction::Defer);
        assert_eq!(decide(Tier::Blocking, FocusState::UnrelatedFocus, b, false), DeliveryAction::DeliverNow);
        b.emergency_delivered_last_hour = b.emergency_reserve();
        assert_eq!(decide(Tier::Blocking, FocusState::UnrelatedFocus, b, false), DeliveryAction::Defer);
        assert_eq!(decide(Tier::Critical, FocusState::UnrelatedFocus, b, false), DeliveryAction::DeliverNow);
    }

    #[test]
    fn muted_purpose_suppresses_every_tier_and_disabled_notify_defers_relevant() {
        let b = Budget { notify_enabled: false, ..fresh_budget(6) };
        assert_eq!(decide(Tier::Relevant, FocusState::AlignedOrIdle, b, false), DeliveryAction::Defer);
        assert_eq!(decide(Tier::Blocking, FocusState::UnrelatedFocus, b, false), DeliveryAction::DeliverNow);
        for tier in [Tier::Silent, Tier::Informative, Tier::Relevant, Tier::Blocking, Tier::Critical] {
            assert_eq!(decide(tier, FocusState::AlignedOrIdle, fresh_budget(6), true), DeliveryAction::Suppress);
        }
    }
}
