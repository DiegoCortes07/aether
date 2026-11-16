//! Dispatch: AETHER suggests which agent fits a task (`router`) and sends it to work in a worktree of its own
//! next to the repository, never in the user's tree (`worktree`), then watches until it settles and reports
//! what changed (`watch`). See docs/aether-dispatch.md and odd/tasks/aether-dispatch.md.
pub(crate) mod router;

#[cfg(test)]
mod router_tests;
