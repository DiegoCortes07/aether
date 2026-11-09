//! Build identity (S22): which build of the library a process runs.
//!
//! `build.rs` hashes every file under `src/` (`digest::of_tree`) and exports the result as
//! `AETHER_BUILD_ID`. Cargo runs the build script once per package, so the desktop executable and
//! `aether-tui` linked from one cargo build carry the same id, and it changes whenever any source file
//! changes (`rerun-if-changed=src`). The observer reports it in `Status`; a client compares it with its
//! own to notice an observer left running from another build.
pub const BUILD_ID: &str = env!("AETHER_BUILD_ID");

#[cfg(test)]
mod digest;
#[cfg(test)]
mod tests;
