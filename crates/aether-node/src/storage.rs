//! Read-only inventory for one sealed Linux build attempt.

use super::{
    checkout::{OutputStamp, MAX_OUTPUT, RELEASE_OUTPUTS},
    private_state::{private_regular, safe_directory_chain},
    receipt_matches, owner_matches_policy, read_json, lock, Backend, Identity, Node, Receipt,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
};

pub(super) fn inspect<B: Backend>(
    node: &Node<B>, rid: u64, run: &str, attempt: u32, epoch: u64, spec_sha: &str,
) -> Value {
    let fail = |reason: &str| json!({"rid":rid,"ok":false,"error":{"code":"denied","reason":reason}});
    if !super::valid_run_id(run) || attempt == 0 || epoch == 0 || !super::lower_hex(spec_sha, 64) {
        return fail("invalid_storage_identity");
    }
    let _guard = match lock(&node.state_dir.join("serve.lock")) {
        Ok(guard) => guard,
        Err(_) => return fail("state_busy"),
    };
    let dir = node.state_dir.join("runs").join(run).join(attempt.to_string());
    if !safe_directory_chain(&node.state_dir, &dir) { return fail("attempt_unavailable"); }
    let owner: Identity = match read_json(&dir.join("owner.json")) {
        Ok(value) => value,
        Err(_) => return fail("attempt_unavailable"),
    };
    if owner.run != run || owner.attempt != attempt || owner.epoch != epoch || owner.spec_sha != spec_sha
        || owner.destination != node.config.machine || !owner_matches_policy(&dir, &owner, &node.config) {
        return fail("attempt_identity_mismatch");
    }
    let receipt: Receipt = match read_json(&dir.join("receipt.json")) {
        Ok(value) => value,
        Err(_) => return fail("attempt_not_terminal"),
    };
    if !receipt_matches(&receipt, &owner) { return fail("receipt_identity_mismatch"); }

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
    if owner.recipe == "release" {
        result["release_files"] = release_inventory(&node.state_dir, &dir);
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

fn release_inventory(root: &Path, dir: &Path) -> Value {
    let evidence = dir.join("evidence");
    if !safe_directory_chain(root, &evidence) { return json!({"state":"unknown"}); }
    let stamps: BTreeMap<String, OutputStamp> = match read_json(&evidence.join("outputs.json")) {
        Ok(value) => value,
        Err(_) => return json!({"state":"unknown"}),
    };
    if stamps.len() != RELEASE_OUTPUTS.len() || stamps.keys().any(|name| !RELEASE_OUTPUTS.contains(&name.as_str())) {
        return json!({"state":"unknown"});
    }
    let mut files = serde_json::Map::new();
    for name in RELEASE_OUTPUTS {
        let Some(stamp) = stamps.get(name) else { return json!({"state":"unknown"}); };
        let valid = match &stamp.sha256 {
            Some(digest) => (1..=MAX_OUTPUT).contains(&stamp.bytes) && super::lower_hex(digest, 64),
            None => stamp.bytes > MAX_OUTPUT,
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
        let result = release_inventory(&root, &root);
        assert_eq!(result["state"], "observed");
        assert_eq!(result["files"][first]["copy"], "retained_unverified");
        assert_eq!(result["files"][large]["bytes"], MAX_OUTPUT + 1);
        assert_eq!(result["files"][large]["digest_recorded"], false);
        assert_eq!(result["files"][large]["copy"], "not_retained");
        assert_eq!(fs::read(evidence.join(first)).unwrap(), b"x");
        assert!(!evidence.join(large).exists());
        fs::remove_dir_all(root).unwrap();
    }
}
