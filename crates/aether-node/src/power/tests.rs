use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};

#[test]
fn the_stop_is_counted_from_the_start_of_the_machine() {
    assert_eq!(at(10_000_000, 4_000_000, 28_800), Some(34_800_000));
    assert_eq!(at(1, 2, 28_800), None);
    assert_eq!(at(10, 5, u64::MAX), None);
}

#[test]
fn only_a_protected_and_plausible_file_of_the_administrator_counts() {
    let root = std::env::temp_dir().join(format!("aether-power-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("seconds");
    let me = fs::metadata(&root).unwrap().uid();
    let write = |text: &str, mode: u32| {
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    };
    write("28800\n", 0o644);
    assert_eq!(seconds(&file, me), Some(28_800));
    assert_eq!(seconds(&file, me + 1), None, "written by someone else");
    for text in ["", "abc", "-1", "599", "604801", "28800 28800"] {
        write(text, 0o644);
        assert_eq!(seconds(&file, me), None, "{text:?}");
    }
    write("28800", 0o666);
    assert_eq!(seconds(&file, me), None, "anyone could change it");
    write("28800", 0o644);
    let link = root.join("link");
    symlink(&file, &link).unwrap();
    assert_eq!(seconds(&link, me), None);
    assert_eq!(seconds(&root.join("missing"), me), None);
    fs::remove_dir_all(root).unwrap();
}
