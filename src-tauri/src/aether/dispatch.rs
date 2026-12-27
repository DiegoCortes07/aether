//! Dispatch: AETHER suggests which agents and models fit a task (`router`, `ranking`) and sends it to work in a worktree of its own
//! next to the repository, never in the user's tree (`worktree`), then watches until it settles (`watch`) and
//! reports what changed (`diff`). The user's typed `/merge` and `/discard` act on a mission's work (`integrate`); AETHER
//! never does on its own. See docs/aether-dispatch.md and odd/tasks/aether-dispatch.md.
pub(crate) mod comparison_verdict;
pub(crate) mod control;
pub(crate) mod diff;
pub(crate) mod effective;
pub(crate) mod global;
pub(crate) mod integrate;
mod intent;
pub(crate) mod models;
pub(crate) mod ranking;
mod related;
pub(crate) mod router;
pub(crate) mod tools;
pub(crate) mod watch;
pub(crate) mod worktree;

#[cfg(test)]
mod models_tests;
#[cfg(test)]
mod router_tests;
#[cfg(test)]
mod watch_tests;
#[cfg(test)]
pub(crate) mod worktree_tests;
#[cfg(test)]
mod tools_tests;
#[cfg(test)]
mod global_tests;
