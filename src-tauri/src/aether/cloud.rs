//! Opt-in coordination only. Neither loading a profile nor opening the dashboard authorizes work.
mod profile;
pub(crate) use profile::{LocalPolicy, Profile};
