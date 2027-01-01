use super::patch::{count_changed_lines_between, plan_edit, shown, whole_diff, write_atomic, EditReplacement, MAX_SHOWN_DIFF_CHARS};
use super::Reason;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "aether_patch_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn plan_edit_single_unique_match_and_diff_card() {
    let orig = b"fn a() {}\nfn b() {\n    let x = 1;\n}\nfn c() {}\n";
    let edits = [EditReplacement {
        old: "    let x = 1;".to_owned(),
        new: "    let x = 2;\n    let y = 3;".to_owned(),
    }];
    let planned = plan_edit(Path::new("src/lib.rs"), orig, &edits).unwrap();
    assert_eq!(
        String::from_utf8(planned.new_bytes).unwrap(),
        "fn a() {}\nfn b() {\n    let x = 2;\n    let y = 3;\n}\nfn c() {}\n"
    );
    assert_eq!(planned.changed_lines, 3); // 1 removed + 2 added
    assert!(planned.diff.contains("--- a/src/lib.rs"));
    assert!(planned.diff.contains("+++ b/src/lib.rs"));
    assert!(planned.diff.contains("-    let x = 1;"));
    assert!(planned.diff.contains("+    let x = 2;"));
    assert!(planned.diff.contains("+    let y = 3;"));
}

#[test]
fn plan_edit_errors_no_match_ambiguous_overlap_no_change_binary() {
    let orig = b"alpha\nbeta\nalpha\n";
    assert_eq!(
        plan_edit(
            Path::new("a.rs"),
            orig,
            &[EditReplacement {
                old: "gamma".into(),
                new: "delta".into(),
            }]
        ),
        Err(Reason::NoMatch)
    );
    assert_eq!(
        plan_edit(
            Path::new("a.rs"),
            orig,
            &[EditReplacement {
                old: "".into(),
                new: "x".into(),
            }]
        ),
        Err(Reason::NoMatch)
    );
    assert_eq!(
        plan_edit(
            Path::new("a.rs"),
            orig,
            &[EditReplacement {
                old: "alpha".into(),
                new: "ALPHA".into(),
            }]
        ),
        Err(Reason::AmbiguousMatch)
    );
    // Overlapping replacements: "alpha\nbeta" and "beta\nalpha"
    assert_eq!(
        plan_edit(
            Path::new("a.rs"),
            b"alpha\nbeta\ngamma\n",
            &[
                EditReplacement {
                    old: "alpha\nbeta".into(),
                    new: "x".into(),
                },
                EditReplacement {
                    old: "beta\ngamma".into(),
                    new: "y".into(),
                },
            ]
        ),
        Err(Reason::AmbiguousMatch)
    );
    // Empty edits or identical replacement -> NoChange
    assert_eq!(plan_edit(Path::new("a.rs"), orig, &[]), Err(Reason::NoChange));
    assert_eq!(
        plan_edit(
            Path::new("a.rs"),
            orig,
            &[EditReplacement {
                old: "beta".into(),
                new: "beta".into(),
            }]
        ),
        Err(Reason::NoChange)
    );
    // Binary
    assert_eq!(
        plan_edit(
            Path::new("a.bin"),
            b"abc\0def",
            &[EditReplacement {
                old: "abc".into(),
                new: "xyz".into(),
            }]
        ),
        Err(Reason::Binary)
    );
}

#[test]
fn plan_edit_multi_replace_atomic_preserves_bom_crlf_and_no_trailing_newline() {
    // BOM + CRLF + no trailing newline
    let mut orig = vec![0xEF, 0xBB, 0xBF];
    orig.extend_from_slice(b"line1\r\nline2\r\nline3\r\nline4");

    let edits = [
        EditReplacement {
            old: "line4".into(),
            new: "LINE4".into(),
        },
        EditReplacement {
            old: "line1\nline2".into(),
            new: "LINE1\nline2".into(),
        },
    ];
    let planned = plan_edit(Path::new("src/win.rs"), &orig, &edits).unwrap();
    assert!(planned.new_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    let text = std::str::from_utf8(&planned.new_bytes[3..]).unwrap();
    assert_eq!(text, "LINE1\r\nline2\r\nline3\r\nLINE4");
    assert!(!text.ends_with('\n'));
    // line1 -> LINE1 (1+1=2) and line4 -> LINE4 (1+1=2); line2 matched in prefix/suffix trimmed!
    assert_eq!(planned.changed_lines, 4);
}

#[test]
fn count_changed_lines_trims_matching_prefix_and_suffix() {
    let before = "a\nb\nc\nd\ne\n";
    let after = "a\nb\nX\nY\nd\ne\n";
    assert_eq!(count_changed_lines_between(before, after), 3); // 1 removed (c) + 2 added (X, Y)
    assert_eq!(count_changed_lines_between(before, before), 0);
}

#[test]
fn a_long_change_is_planned_whole_and_only_what_is_printed_is_cut() {
    let orig = "line\n".repeat(9_000);
    let new = "other\n".repeat(9_000);
    let planned = plan_edit(Path::new("src/big.rs"), orig.as_bytes(), &[EditReplacement { old: orig.clone(), new: new.clone() }]).unwrap();
    assert_eq!(planned.new_bytes, new.as_bytes());
    assert_eq!(planned.diff.lines().filter(|line| line.starts_with("+other")).count(), 9_000);
    let printed = shown(&planned.diff);
    assert!(printed.chars().count() <= MAX_SHOWN_DIFF_CHARS + 40, "{}", printed.len());
    let left = planned.diff.lines().count() - (printed.lines().count() - 1);
    assert!(printed.ends_with(&format!("\n… +{left} líneas más\n")), "{}", &printed[printed.len() - 60..]);
    assert_eq!(shown("-a\n+b\n"), "-a\n+b\n");
}

#[test]
fn a_whole_diff_says_what_appears_and_what_goes() {
    let rel = Path::new("src").join("x.rs");
    assert_eq!(whole_diff(&rel, None, Some("a\nb\n")), ("--- /dev/null\n+++ b/src/x.rs\n@@ -1,0 +1,2 @@\n+a\n+b\n".to_owned(), 2));
    assert_eq!(whole_diff(&rel, Some("a\n"), None), ("--- a/src/x.rs\n+++ /dev/null\n@@ -1,1 +1,0 @@\n-a\n".to_owned(), 1));
    assert_eq!(whole_diff(&rel, Some("a\nb\nc\n"), Some("a\nX\nc\n")), ("--- a/src/x.rs\n+++ b/src/x.rs\n@@ -2,1 +2,1 @@\n-b\n+X\n".to_owned(), 2));
}

#[cfg(unix)]
#[test]
fn a_replaced_script_stays_executable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let target = dir.join("run.sh");
    std::fs::write(&target, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    write_atomic(&target, b"#!/bin/sh\necho\n").unwrap();
    assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn write_atomic_succeeds_and_leaves_no_temp_files_on_success_or_lock_failure() {
    let dir = temp_dir("atomic");
    let target = dir.join("file.txt");
    std::fs::write(&target, b"original").unwrap();

    write_atomic(&target, b"updated").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"updated");
    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(entries.len(), 1);

    // On Windows, holding an exclusive handle (no FILE_SHARE_DELETE) blocks MoveFileExW replace.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open without FILE_SHARE_WRITE | FILE_SHARE_DELETE (share_mode = 1 = FILE_SHARE_READ only).
        let _lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&target)
            .unwrap();
        let err = write_atomic(&target, b"should_fail").unwrap_err();
        assert!(!err.is_empty());
        drop(_lock);
        assert_eq!(std::fs::read(&target).unwrap(), b"updated");
        let entries_after: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries_after.len(), 1, "temp file must be cleaned up on error");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_edit_same_line_multi_replace_blank_line_and_crlf_diff_hygiene() {
    // 1. Same-line multi-replace: 1 removed + 1 added = 2 changed lines, one clean + line
    let same_line = plan_edit(
        Path::new("src/add.rs"),
        b"fn add(a: i32, b: i32) {}\n",
        &[
            EditReplacement {
                old: "a: i32".into(),
                new: "x: i32".into(),
            },
            EditReplacement {
                old: "b: i32".into(),
                new: "y: i32".into(),
            },
        ],
    )
    .unwrap();
    assert_eq!(same_line.changed_lines, 2);
    assert!(
        same_line.diff.contains("+fn add(x: i32, y: i32) {}"),
        "diff was:\n{}",
        same_line.diff
    );

    // 2. Empty-line replacement: line2 -> "" preserves blank line and counts 1 removed + 1 added = 2
    let blank_line = plan_edit(
        Path::new("src/lines.txt"),
        b"line1\nline2\nline3\n",
        &[EditReplacement {
            old: "line2".into(),
            new: String::new(),
        }],
    )
    .unwrap();
    assert_eq!(blank_line.new_bytes, b"line1\n\nline3\n");
    assert_eq!(blank_line.changed_lines, 2);
    assert!(
        blank_line.diff.contains("-line2\n+\n"),
        "diff was:\n{}",
        blank_line.diff
    );

    // 3. CRLF diff hygiene: no bare '\r' characters in diff
    let crlf = plan_edit(
        Path::new("win.txt"),
        b"uno\r\ndos\r\ntres\r\n",
        &[EditReplacement {
            old: "dos".into(),
            new: "DOS".into(),
        }],
    )
    .unwrap();
    assert!(
        !crlf.diff.contains('\r'),
        "diff must not contain bare CR: {:?}",
        crlf.diff
    );
}
