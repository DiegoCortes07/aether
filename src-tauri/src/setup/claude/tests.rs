//! The pure merge of `settings.json`: it adds, it never removes, and a second run changes nothing.
use super::*;
use serde_json::json;

fn template() -> Value { serde_json::from_str(include_str!("../../../../docs/claude-code-hooks.json")).unwrap() }

fn events() -> Vec<String> { template()["hooks"].as_object().unwrap().keys().cloned().collect() }

fn script() -> Value { status_line_value(Path::new("C:\\aether\\scripts\\claude-statusline.mjs")) }

fn ours() -> Value { json!({ "type": "http", "url": HOOK_URL, "timeout": 2 }) }

#[test]
fn an_empty_or_blank_file_is_an_empty_object() {
    assert_eq!(parse_settings("").unwrap(), json!({}));
    assert_eq!(parse_settings(" \r\n\t ").unwrap(), json!({}));
}

#[test]
fn invalid_json_or_a_non_object_is_refused_with_a_reason() {
    for bad in ["{ \"a\": ", "not json", "[1, 2]", "42", "null"] {
        let why = parse_settings(bad).unwrap_err();
        assert!(!why.is_empty(), "{bad:?} must say why");
        assert!(!why.contains(bad.trim()) || bad.len() < 3, "the file text is not echoed back: {why}");
    }
}

#[test]
fn the_status_line_runs_node_on_the_absolute_script() {
    let want = if cfg!(windows) { "node \"C:\\aether\\scripts\\claude-statusline.mjs\"" } else { "node 'C:\\aether\\scripts\\claude-statusline.mjs'" };
    assert_eq!(script(), json!({ "type": "command", "command": want }));
}

#[test]
fn a_missing_file_gets_every_hook_and_the_status_line() {
    let p = plan(&json!({}), &template(), Some(&script()), false).unwrap();
    assert_eq!(p.hooks_added, events().len());
    assert_eq!(p.status_line, StatusLineChange::Added);
    assert!(p.changes_anything());
    for event in events() {
        assert_eq!(p.merged["hooks"][&event], json!([{ "hooks": [ours()] }]), "{event}");
        assert_eq!(p.additions["hooks"][&event], p.merged["hooks"][&event]);
    }
    assert_eq!(p.merged["statusLine"], script());
    assert_eq!(p.additions["statusLine"], script());
}

#[test]
fn unrelated_keys_survive_untouched() {
    let current = json!({ "model": "opus", "permissions": { "allow": ["Bash(ls)"], "deny": [] }, "env": { "A": "1" }, "n": 7, "flag": true, "list": [1, "x", null] });
    let p = plan(&current, &template(), Some(&script()), false).unwrap();
    for (key, value) in current.as_object().unwrap() {
        assert_eq!(&p.merged[key], value, "{key}");
    }
    assert!(p.additions.get("model").is_none(), "the block to show holds only what is added");
}

#[test]
fn other_hooks_stay_first_and_ours_are_appended_to_the_event() {
    let other = json!({ "matcher": "Bash", "hooks": [{ "type": "command", "command": "echo mine" }] });
    let current = json!({ "hooks": { "PreToolUse": [other.clone()], "Notification": [{ "hooks": [{ "type": "command", "command": "beep" }] }] } });
    let p = plan(&current, &template(), None, false).unwrap();
    assert_eq!(p.merged["hooks"]["PreToolUse"], json!([other, { "hooks": [ours()] }]));
    assert_eq!(p.merged["hooks"]["Notification"], current["hooks"]["Notification"], "an event outside the template is left alone");
    assert_eq!(p.hooks_added, events().len());
}

#[test]
fn a_second_run_changes_nothing() {
    let first = plan(&json!({ "model": "x" }), &template(), Some(&script()), false).unwrap();
    let second = plan(&first.merged, &template(), Some(&script()), false).unwrap();
    assert_eq!(second.merged, first.merged);
    assert_eq!(second.hooks_added, 0);
    assert_eq!(second.status_line, StatusLineChange::AlreadySet);
    assert!(!second.changes_anything());
    assert_eq!(second.additions, json!({}));
}

#[test]
fn a_hook_already_there_is_never_duplicated_even_beside_the_users_own() {
    let current = json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "mine" }, ours()] }] } });
    let p = plan(&current, &template(), None, false).unwrap();
    assert_eq!(p.merged["hooks"]["Stop"], current["hooks"]["Stop"]);
    assert_eq!(p.hooks_added, events().len() - 1);
    assert!(p.additions["hooks"].get("Stop").is_none());
}

#[test]
fn a_foreign_status_line_is_kept_unless_replacing_is_asked() {
    let foreign = json!({ "type": "command", "command": "my-line.sh" });
    let current = json!({ "statusLine": foreign.clone() });
    let kept = plan(&current, &template(), Some(&script()), false).unwrap();
    assert_eq!(kept.status_line, StatusLineChange::ForeignKept);
    assert_eq!(kept.merged["statusLine"], foreign);
    assert!(kept.additions.get("statusLine").is_none());
    let replaced = plan(&current, &template(), Some(&script()), true).unwrap();
    assert_eq!(replaced.status_line, StatusLineChange::Replaced);
    assert_eq!(replaced.merged["statusLine"], script());
    assert_eq!(replaced.additions["statusLine"], script());
}

#[test]
fn without_a_script_the_status_line_is_skipped_and_a_foreign_one_stays() {
    let none = plan(&json!({}), &template(), None, false).unwrap();
    assert_eq!(none.status_line, StatusLineChange::Skipped);
    assert!(none.merged.get("statusLine").is_none());
    let foreign = json!({ "statusLine": { "type": "command", "command": "mine" } });
    let kept = plan(&foreign, &template(), None, true).unwrap();
    assert_eq!(kept.merged["statusLine"], foreign["statusLine"]);
}

#[test]
fn a_hooks_value_of_the_wrong_shape_is_refused_not_overwritten() {
    for bad in [json!({ "hooks": [] }), json!({ "hooks": "x" }), json!({ "hooks": { "Stop": "x" } }), json!({ "hooks": { "Stop": {} } })] {
        assert!(plan(&bad, &template(), None, false).is_err(), "{bad}");
    }
}

#[test]
fn inspect_counts_the_hooks_and_the_status_line() {
    let total = events().len();
    assert_eq!(inspect(&json!({}), &template()), (0, total, false, false));
    let merged = plan(&json!({}), &template(), Some(&script()), false).unwrap().merged;
    assert_eq!(inspect(&merged, &template()), (total, total, true, true));
    let some = json!({ "hooks": { "Stop": [{ "hooks": [ours()] }] }, "statusLine": { "type": "command", "command": "x" } });
    assert_eq!(inspect(&some, &template()), (1, total, true, false));
}

#[test]
fn the_backup_name_carries_the_utc_time() {
    assert_eq!(backup_name(1_796_221_805_000), "settings.json.aether-backup-20261202-143005");
    assert_eq!(backup_name(0), "settings.json.aether-backup-19700101-000000");
}

#[test]
fn the_settings_path_follows_claude_config_dir_then_the_profile() {
    let home = Path::new("C:\\Users\\u");
    assert_eq!(settings_path(Some("D:\\cfg"), Some(home)), Some(PathBuf::from("D:\\cfg").join("settings.json")));
    assert_eq!(settings_path(Some(""), Some(home)), Some(home.join(".claude").join("settings.json")));
    assert_eq!(settings_path(None, Some(home)), Some(home.join(".claude").join("settings.json")));
    assert_eq!(settings_path(None, None), None);
}

#[test]
fn the_windows_status_line_command_double_quotes_the_path() {
    assert_eq!(status_line_command(Path::new(r"C:\Program Files\a b\claude-statusline.mjs"), false), r#"node "C:\Program Files\a b\claude-statusline.mjs""#);
}

#[test]
fn the_posix_status_line_command_single_quotes_the_path() {
    assert_eq!(status_line_command(Path::new("/opt/aether/claude-statusline.mjs"), true), "node '/opt/aether/claude-statusline.mjs'");
    assert_eq!(status_line_command(Path::new("/opt/a b/claude-statusline.mjs"), true), "node '/opt/a b/claude-statusline.mjs'");
    // `$`, a backtick, a double quote and a single quote stay literal for the shell.
    assert_eq!(status_line_command(Path::new("/o/$HOME`x`\"q\"'s/claude-statusline.mjs"), true), r#"node '/o/$HOME`x`"q"'\''s/claude-statusline.mjs'"#);
}

#[cfg(unix)]
#[test]
fn a_posix_shell_reads_the_quoted_command_back_as_the_same_one_path() {
    for path in ["/tmp/with space/claude-statusline.mjs", "/tmp/it's $HOME/`x`/claude-statusline.mjs"] {
        let command = status_line_command(Path::new(path), true);
        let rest = command.strip_prefix("node ").expect("node first");
        let out = std::process::Command::new("sh").arg("-c").arg(format!("printf '%s\\n' {rest}")).output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{path}\n"), "one argument, byte for byte");
    }
}
