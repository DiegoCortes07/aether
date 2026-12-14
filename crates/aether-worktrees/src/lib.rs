//! Generic git worktree status and project verification.
//!
//! Works on any git repository: no branch name, branch prefix, language or build tool is
//! assumed. The pieces are public so other crates can build on them:
//!
//! - [`git`]: shell-free `git` invocations, the top level of a checkout, the worktree list.
//! - [`config`]: the optional per-repository file `.aether/project.json`.
//! - [`detect`]: default verification and build steps from project marker files.
//! - [`base`]: which branch everything is compared against, and why.
//! - [`status`]: every worktree and branch classified against the base.
//! - [`semaphore`]: machine-wide cross-process build/verify semaphore.
//! - [`shim`]: transparent PATH wrappers for common build tools.
//! - [`verify`]: running the quick, full, or build steps of a checkout.
//! - [`ignored`]: what removing a worktree would delete without git mentioning it.
//! - [`integrate`]: planning and applying the integration of branches into the base.
//! - [`cli`]: the `aether-worktrees` command line.
pub mod base;
pub mod cli;
pub mod config;
pub mod detect;
pub mod git;
pub mod ignored;
pub mod integrate;
pub mod resources;
pub mod semaphore;
pub mod shim;
mod test_threads;
pub mod status;
pub mod verify;
