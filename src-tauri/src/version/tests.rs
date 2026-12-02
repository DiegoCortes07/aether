use super::label::{label, parse_count, BASE_COMMITS};
use super::VERSION;

/// 2026-12-02: «la versión mostrada arriba a la derecha debe ser v1.0.0 y, con cada commit nuevo a partir de ahora,
/// ese contador debe incrementarse». The commit that started the counter reads 1.0.0 and every commit after it adds one.
#[test]
fn the_commit_that_starts_the_counter_reads_1_0_0_and_every_later_commit_adds_one() {
    assert_eq!(label("1", "0", BASE_COMMITS), "1.0.0");
    assert_eq!(label("1", "0", BASE_COMMITS + 1), "1.0.1");
    assert_eq!(label("1", "0", BASE_COMMITS + 37), "1.0.37");
    // Major and minor are Cargo.toml's own.
    assert_eq!(label("2", "3", BASE_COMMITS + 4), "2.3.4");
    // A history shorter than the base (an older checkout, a shallow clone) never goes below .0.
    assert_eq!(label("1", "0", BASE_COMMITS - 5), "1.0.0");
    assert_eq!(label("1", "0", 0), "1.0.0");
}

#[test]
fn the_count_is_read_from_git_output_and_anything_else_is_no_count() {
    assert_eq!(parse_count("1071\n"), Some(1071));
    assert_eq!(parse_count("  12\r\n"), Some(12));
    assert_eq!(parse_count(""), None);
    assert_eq!(parse_count("fatal: not a git repository"), None);
}

#[test]
fn the_version_shown_is_v_and_major_minor_patch() {
    let rest = VERSION.strip_prefix('v').unwrap_or_else(|| panic!("{VERSION}"));
    let parts: Vec<&str> = rest.split('.').collect();
    assert_eq!(parts.len(), 3, "{VERSION}");
    assert!(parts.iter().all(|p| p.parse::<u64>().is_ok()), "{VERSION}");
    assert_eq!((parts[0], parts[1]), (env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR")), "{VERSION}");
}
