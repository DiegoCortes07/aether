//! The version the HUD shows at its top right (`VERSION`): `v<major>.<minor>.<patch>`.
//!
//! Major and minor are `Cargo.toml`'s, raised by hand on purpose. The patch counts the commits made after the one that
//! started the counter (`label::BASE_COMMITS`): `build.rs` asks git for `git rev-list --count HEAD` and exports the
//! result as `AETHER_VERSION`, so every new commit raises it by one and nobody edits it. Cargo reruns the build script
//! when HEAD moves (`rerun-if-changed` on git's `HEAD` and its reflog). Without git or its history the build falls
//! back to `Cargo.toml`'s own version. Raising major or minor resets the patch: set `BASE_COMMITS` to the count of
//! that commit.
pub const VERSION: &str = concat!("v", env!("AETHER_VERSION"));

#[cfg(test)]
mod label;
#[cfg(test)]
mod tests;
