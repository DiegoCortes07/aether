//! Dispatch: AETHER suggests which agent fits a task (`router`) and sends it to work in a worktree of its own
//! next to the repository, never in the user's tree (`worktree`), then watches until it settles (`watch`) and
//! reports what changed (`diff`). See docs/aether-dispatch.md and odd/tasks/aether-dispatch.md.
pub(crate) mod control;
pub(crate) mod diff;
pub(crate) mod models;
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
