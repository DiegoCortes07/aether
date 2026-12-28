//! Durable, user-directed purposes. These are context, never grants of authority.
mod language;
mod evidence;
mod select;
mod describe;

use super::Aether;
use super::context::work_state::fold;
use crate::model::AgentEvent;
use crate::persistence::purposes::{Book, Purpose, Scope};
use evidence::{Link, Probe, Resolution};

/// A bare product name never overrides an ambiguous session, even when
/// the user happens to have one of them selected in Radar.
pub(super) fn named_session(aether: &Aether, events: &[AgentEvent], text: &str, now: u64) -> Option<String> {
    match Probe::new(aether, events, now).resolve(text, None) {
        Resolution::Bound(Link::Session { id, .. }) => Some(id),
        _ => None,
    }
}
