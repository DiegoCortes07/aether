use super::{enough_space, ensure_target_space, volume, MIN_FREE_BYTES};
use std::path::Path;

#[test]
fn disk_floor_accepts_exactly_the_configured_reserve() {
    assert!(enough_space(Some(MIN_FREE_BYTES), MIN_FREE_BYTES).is_ok());
}

#[test]
fn unknown_or_below_floor_disk_capacity_fails_closed() {
    assert!(enough_space(None, MIN_FREE_BYTES).is_err());
    assert!(enough_space(Some(MIN_FREE_BYTES - 1), MIN_FREE_BYTES).is_err());
}

#[test]
fn zero_reserve_is_not_used_to_turn_unknown_capacity_into_a_pass() {
    assert!(enough_space(None, 0).is_err());
}

#[test]
fn filesystem_query_rejects_paths_that_cannot_be_passed_to_statvfs() {
    assert!(ensure_target_space(Path::new("bad\0path")).is_err());
    assert_eq!(volume(Path::new("bad\0path")), None);
}

#[test]
fn a_volume_never_has_more_room_than_its_size() {
    let (size, available) = volume(&std::env::temp_dir()).unwrap();
    assert!(size > 0 && available <= size, "{available} of {size}");
}
