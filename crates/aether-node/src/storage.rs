//! Read-only inventory for one sealed Linux build attempt.

use super::{
    checkout::{OutputStamp, MAX_OUTPUT, release_outputs},
    private_state::{private_regular, read_tail, safe_directory_chain},
    receipt_matches, owner_matches_policy, read_json, worker_lock, Backend, Identity, Node, Receipt,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
};

/// Enough for the summary of the project's checks and the errors before it.
const LOG_BYTES: usize = 256 * 1024;

/// An attempt that ended, for whoever knows its whole identity. The lock lasts as long as what is read from it.
struct Sealed { dir: PathBuf, owner: Identity, _guard: File }

fn sealed<B: Backend>(
    node: &Node<B>, run: &str, attempt: u32, epoch: u64, spec_sha: &str,
) -> Result<Sealed, &'static str> {
    if !super::valid_run_id(run) || attempt == 0 || epoch == 0 || !super::lower_hex(spec_sha, 64) {
        return Err("invalid_storage_identity");
    }
    let guard = worker_lock(&node.state_dir.join("serve.lock")).map_err(|_| "state_busy")?;
    let dir = node.state_dir.join("runs").join(run).join(attempt.to_string());
    if !safe_directory_chain(&node.state_dir, &dir) { return Err("attempt_unavailable"); }
    let owner: Identity = read_json(&dir.join("owner.json")).map_err(|_| "attempt_unavailable")?;
    if owner.run != run || owner.attempt != attempt || owner.epoch != epoch || owner.spec_sha != spec_sha
        || owner.destination != node.config.machine || !owner_matches_policy(&dir, &owner, &node.config) {
        return Err("attempt_identity_mismatch");
    }
    let receipt: Receipt = read_json(&dir.join("receipt.json")).map_err(|_| "attempt_not_terminal")?;
    if !receipt_matches(&receipt, &owner) { return Err("receipt_identity_mismatch"); }
    Ok(Sealed { dir, owner, _guard: guard })
}

fn denied(rid: u64, reason: &str) -> Value {
    json!({"rid":rid,"ok":false,"error":{"code":"denied","reason":reason}})
}

/// The end of what the build printed: text of the project and of its tools, without control characters.
pub(super) fn log<B: Backend>(
    node: &Node<B>, rid: u64, run: &str, attempt: u32, epoch: u64, spec_sha: &str,
) -> Value {
    let sealed = match sealed(node, run, attempt, epoch, spec_sha) {
        Ok(sealed) => sealed,
        Err(reason) => return denied(rid, reason),
    };
    let Ok((bytes, whole)) = read_tail(&sealed.dir.join("output.log"), LOG_BYTES) else { return denied(rid, "log_unavailable"); };
    let (text, cut) = display_tail(&bytes);
    json!({"rid":rid,"ok":true,"result":{
        "run":run, "attempt":attempt, "epoch":epoch, "spec_sha":spec_sha, "text":text, "cut":!whole || cut,
    }})
}

fn display_tail(bytes: &[u8]) -> (String, bool) {
    let mut text = crate::plain::plain(&String::from_utf8_lossy(bytes));
    let mut start = text.len().saturating_sub(LOG_BYTES);
    while !text.is_char_boundary(start) { start += 1; }
    text.drain(..start);
    (text, start != 0)
}

pub(super) fn inspect<B: Backend>(
    node: &Node<B>, rid: u64, run: &str, attempt: u32, epoch: u64, spec_sha: &str,
) -> Value {
    let Sealed { dir, owner, _guard } = match sealed(node, run, attempt, epoch, spec_sha) {
        Ok(sealed) => sealed,
        Err(reason) => return denied(rid, reason),
    };

    let checkout = directory_state(&node.state_dir, &dir.join("checkout"));
    let log_bytes = private_size(&node.state_dir, &dir.join("output.log"));
    let mut result = json!({
        "run":run,
        "attempt":attempt,
        "epoch":epoch,
        "spec_sha":spec_sha,
        "machine":node.config.machine,
        "recipe":owner.recipe,
        "disk_floor":if node.backend.validate_target_space(&dir).is_ok() { "met" } else { "not_confirmed" },
        "checkout":checkout,
        "log_bytes":log_bytes,
        "release_files":Value::Null
    });
    if release_outputs(&owner.recipe).is_some() {
        result["release_files"] = release_inventory(&node.state_dir, &dir, &owner.recipe);
    }
    json!({"rid":rid,"ok":true,"result":result})
}

fn directory_state(root: &Path, path: &Path) -> &'static str {
    if !path.parent().is_some_and(|parent| safe_directory_chain(root, parent)) { return "unknown"; }
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "absent",
        Err(_) => "unknown",
        Ok(meta) if meta.is_dir() && safe_directory_chain(root, path) => "present",
        Ok(_) => "unknown",
    }
}

fn private_size(root: &Path, path: &Path) -> Option<u64> {
    if !path.parent().is_some_and(|parent| safe_directory_chain(root, parent)) { return None; }
    let meta = fs::symlink_metadata(path).ok()?;
    private_regular(&meta).then_some(meta.len())
}

fn release_inventory(root: &Path, dir: &Path, recipe: &str) -> Value {
    let Some(files_expected) = release_outputs(recipe) else { return json!({"state":"unknown"}); };
    let evidence = dir.join("evidence");
    if !safe_directory_chain(root, &evidence) { return json!({"state":"unknown"}); }
    let stamps: BTreeMap<String, OutputStamp> = match read_json(&evidence.join("outputs.json")) {
        Ok(value) => value,
        Err(_) => return json!({"state":"unknown"}),
    };
    if stamps.len() != files_expected.len() || stamps.keys().any(|name| !files_expected.contains(&name.as_str())) {
        return json!({"state":"unknown"});
    }
    let mut files = serde_json::Map::new();
    for &name in files_expected {
        let Some(stamp) = stamps.get(name) else { return json!({"state":"unknown"}); };
        let valid = match &stamp.sha256 {
            Some(digest) => (1..=MAX_OUTPUT).contains(&stamp.bytes) && super::lower_hex(digest, 64),
            None => recipe == "release" && stamp.bytes > MAX_OUTPUT,
        };
        if !valid { return json!({"state":"unknown"}); }
        let copy = match fs::symlink_metadata(evidence.join(name)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "not_retained",
            Ok(meta) if stamp.sha256.is_some() && private_regular(&meta) && meta.len() == stamp.bytes => "retained_unverified",
            _ => "unknown",
        };
        files.insert(name.to_owned(), json!({
            "bytes":stamp.bytes,
            "digest_recorded":stamp.sha256.is_some(),
            "copy":copy
        }));
    }
    json!({"state":"observed","files":files})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkout::RELEASE_OUTPUTS;

    #[test]
    fn build_log_keeps_plain_lines_and_bounds_expanded_tabs() {
        assert_eq!(display_tail(b"one\n\x1b[31mtwo\x1b[0m"), ("one\ntwo".into(), false));
        let (text, cut) = display_tail(format!("{}end", "\t".repeat(LOG_BYTES / 4)).as_bytes());
        assert!(cut && text.ends_with("end"));
        assert_eq!(text.len(), LOG_BYTES);
    }

    #[test]
    fn inventory_distinguishes_an_oversize_stamp_from_an_observed_copy() {
        use super::super::{ensure_private_dir, write_bytes_atomic, write_json_atomic};
        let root = std::env::temp_dir().join(format!("aether-storage-{}-{}", std::process::id(), super::super::now_ms()));
        let evidence = root.join("evidence");
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        ensure_private_dir(&evidence).unwrap();
        let first = RELEASE_OUTPUTS[0];
        let large = RELEASE_OUTPUTS[1];
        let mut stamps = BTreeMap::new();
        for name in RELEASE_OUTPUTS {
            let stamp = if name == large {
                OutputStamp { bytes: MAX_OUTPUT + 1, sha256: None }
            } else {
                OutputStamp { bytes: 1, sha256: Some("c".repeat(64)) }
            };
            stamps.insert(name, stamp);
        }
        write_json_atomic(&evidence, "outputs.json", &stamps).unwrap();
        write_bytes_atomic(&evidence, first, b"x").unwrap();
        let result = release_inventory(&root, &root, "release");
        assert_eq!(result["state"], "observed");
        assert_eq!(result["files"][first]["copy"], "retained_unverified");
        assert_eq!(result["files"][large]["bytes"], MAX_OUTPUT + 1);
        assert_eq!(result["files"][large]["digest_recorded"], false);
        assert_eq!(result["files"][large]["copy"], "not_retained");
        assert_eq!(fs::read(evidence.join(first)).unwrap(), b"x");
        assert!(!evidence.join(large).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deliver_inventory_tracks_all_ten_binaries_and_rejects_missing_digests() {
        use super::super::{ensure_private_dir, write_bytes_atomic, write_json_atomic};
        let root = std::env::temp_dir().join(format!("aether-storage-deliver-{}-{}", std::process::id(), super::super::now_ms()));
        let evidence = root.join("evidence");
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        ensure_private_dir(&evidence).unwrap();
        let mut stamps = BTreeMap::new();
        for name in aether_run::deliver::ALL_FILES {
            stamps.insert(name, OutputStamp { bytes: 2, sha256: Some("d".repeat(64)) });
            write_bytes_atomic(&evidence, name, b"ok").unwrap();
        }
        write_json_atomic(&evidence, "outputs.json", &stamps).unwrap();
        let result = release_inventory(&root, &root, aether_run::deliver::RECIPE);
        assert_eq!(result["state"], "observed");
        assert_eq!(result["files"].as_object().unwrap().len(), 10);
        for name in aether_run::deliver::ALL_FILES {
            assert_eq!(result["files"][name]["copy"], "retained_unverified", "{name}");
            assert_eq!(result["files"][name]["digest_recorded"], true, "{name}");
        }
        // Oversized unhashed entry is not valid for deliver.
        stamps.insert(aether_run::deliver::ALL_FILES[0], OutputStamp { bytes: MAX_OUTPUT + 1, sha256: None });
        fs::remove_file(evidence.join("outputs.json")).unwrap();
        write_json_atomic(&evidence, "outputs.json", &stamps).unwrap();
        assert_eq!(release_inventory(&root, &root, aether_run::deliver::RECIPE)["state"], "unknown");
        fs::remove_dir_all(root).unwrap();
    }
}
