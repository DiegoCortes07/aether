use super::handoff::*;
use crate::persistence::{autonomy_tools::ToolMetadata, Memory};
use std::{fs, path::{Path, PathBuf}};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string())
}

fn brief(text: &str) -> HandoffBrief {
    HandoffBrief { objective: text.into(), context: text.into(), constraints: text.into(), format: text.into(), plan: text.into(), acceptance: text.into() }
}

fn memory() -> (Memory, i64) {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("test", "user", "start", 1).unwrap();
    let id = m.conversation_last_user_turn_id("test").unwrap().unwrap();
    (m, id)
}

#[test]
fn autonomy_slice_handoff_has_bounded_rust_fields() {
    let project = fixture();
    fs::create_dir_all(&project).unwrap();
    let path = Path::new("lib.rs");
    fs::write(project.join(path), "FILE_CONTENT_NOT_METADATA").unwrap();
    let (m, id) = memory();
    let read = || ToolMetadata::Read { project: &project, path };
    m.record_turn_tool(id, 1, true, read()).unwrap();
    m.record_turn_tool(id, 2, true, read()).unwrap();
    let failed = Path::new("failed.rs");
    fs::write(project.join(failed), "synthetic").unwrap();
    m.record_turn_tool(id, 3, false, ToolMetadata::Read { project: &project, path: failed }).unwrap();
    let long = "á ".repeat(5000);
    let diff = format!("+{}", "ñ ".repeat(2500));
    let handoff = Handoff::build(brief(&long), &m, id, &project, Some((path, &diff))).unwrap();
    let md = handoff.markdown();
    for name in ["objective", "context", "constraints", "format", "plan", "acceptance", "files_read", "partial_diff"] {
        assert!(md.contains(&format!("## {name}\n")), "missing {name}");
    }
    assert_eq!(md.matches("- lib.rs\n").count(), 1);
    assert!(!md.contains("FILE_CONTENT_NOT_METADATA"));
    assert!(!md.contains("failed.rs"));
    assert!(md.len() <= 8192);
    let partial = md.split_once("## partial_diff\n\n").unwrap().1.trim_end_matches('\n');
    assert!(partial.len() <= 4096 && partial.contains("[truncado]"));
    assert!(Handoff::build(brief("ok"), &m, id, &project, Some((Path::new(".env"), "secret"))).is_err());
    assert!(serde_json::from_str::<HandoffBrief>(r#"{"objective":"a","context":"b","constraints":"c","format":"d","plan":"e","acceptance":"f","files_read":"spoof"}"#).is_err());
    let parsed = serde_json::from_str::<HandoffBrief>(r#"{"objective":"a","context":"b","constraints":"c","format":"d","plan":"line 1\nline 2","acceptance":"f"}"#).unwrap();
    assert_eq!(parsed.plan, "line 1\nline 2");
}

#[test]
fn autonomy_slice_store_refuses_invalid_ids_in_tree_and_overwrites() {
    let root = fixture();
    let project = root.join("repo");
    let base = root.join("agent-radar");
    fs::create_dir_all(&project).unwrap();
    let (m, id) = memory();
    let handoff = Handoff::build(brief("goal"), &m, id, &project, None).unwrap();
    let store = HandoffStore::new(base.clone());
    for invalid in ["../x", "con", "ABC123", "123456.md", ""] {
        assert!(store.write(&project, invalid, &handoff).is_err());
        assert!(!base.exists());
    }
    assert!(HandoffStore::new(project.clone()).write(&project, "abc123", &handoff).is_err());
    assert!(!project.join("aether").exists());
    let path = store.write(&project, "abc123", &handoff).unwrap();
    assert_eq!(path, base.join("aether/handoffs/abc123.md"));
    assert!(store.write(&project, "abc123", &handoff).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), handoff.markdown());
}
