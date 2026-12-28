//! Read-only, fixed-name result transfer for approved release attempts.
use super::{Backend, Node, Receipt, Identity, owner_matches_policy, receipt_matches, read_json, lock, valid_run_id, lower_hex};
use serde::Serialize;
use super::checkout::{MAX_OUTPUT as MAX_FILE, OutputStamp, RELEASE_OUTPUTS as FILES};
use std::collections::BTreeMap;
use serde_json::{json, Value};
use std::{fs::{self, OpenOptions}, io::{Read, Seek, SeekFrom}, os::unix::fs::{MetadataExt, OpenOptionsExt}, path::Path};

const CHUNK: usize = 640 * 1024;
#[derive(Serialize)]
struct ChunkReply<'a> { run: &'a str, attempt: u32, epoch: u64, spec_sha: &'a str, file: &'a str, offset: u64, total_bytes: u64, sha256: String, chunk_bytes: usize, chunk_sha256: String, data_b64: String }

pub(super) fn receive<B: Backend>(node: &Node<B>, rid: u64, run: &str, attempt: u32, epoch: u64, spec_sha: &str, file: &str, offset: u64) -> Value {
    let fail = |reason: &str| json!({"rid":rid,"ok":false,"error":{"code":"denied","reason":reason}});
    if !valid_run_id(run) || attempt == 0 || epoch == 0 || !lower_hex(spec_sha, 64) || !FILES.contains(&file) { return fail("invalid_artifact_identity"); }
    let _guard = match lock(&node.state_dir.join("serve.lock")) { Ok(guard) => guard, Err(_) => return fail("state_busy") };
    let dir = node.state_dir.join("runs").join(run).join(attempt.to_string());
    if !safe_directory_chain(&node.state_dir, &dir) { return fail("attempt_unavailable"); }
    let owner: Identity = match read_json(&dir.join("owner.json")) { Ok(v) => v, Err(_) => return fail("attempt_unavailable") };
    if owner.run != run || owner.attempt != attempt || owner.epoch != epoch || owner.spec_sha != spec_sha || owner.recipe != "release" || !owner_matches_policy(&dir, &owner, &node.config) { return fail("attempt_identity_mismatch"); }
    let receipt: Receipt = match read_json(&dir.join("receipt.json")) { Ok(v) => v, Err(_) => return fail("release_not_finished") };
    if !receipt_matches(&receipt, &owner) || receipt.outcome != "ok" || receipt.exit_code != Some(0) { return fail("release_not_approved"); }
    let root = dir.join("evidence");
    if !safe_directory_chain(&node.state_dir, &root) { return fail("artifact_unavailable"); }
    let Ok(stamps) = read_json::<BTreeMap<String,OutputStamp>>(&root.join("outputs.json")) else {
        return fail("artifact_manifest_missing");
    };
    let Some(stamp) = stamps.get(file) else { return fail("artifact_unavailable") };
    if stamp.bytes > MAX_FILE { return fail("artifact_over_cap"); }
    let Some(whole_sha) = stamp.sha256.as_ref().filter(|s| lower_hex(s,64)) else {
        return fail("artifact_manifest_invalid");
    };
    let path = root.join(file);
    if !safe_regular_chain(&node.state_dir, &path) { return fail("artifact_unavailable"); }
    let mut input = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path) { Ok(f) => f, Err(_) => return fail("artifact_unavailable") };
    let before = match input.metadata() { Ok(m) if m.is_file() && m.nlink() == 1 && m.uid() == unsafe { libc::geteuid() } && m.len() > 0 && m.len() == stamp.bytes && m.mode() & 0o077 == 0 => m, _ => return fail("artifact_rejected") };
    let linked = match fs::symlink_metadata(&path) { Ok(m) if m.is_file() && !m.file_type().is_symlink() && m.dev() == before.dev() && m.ino() == before.ino() => true, _ => false };
    if !linked || !safe_directory_chain(&node.state_dir, &root) { return fail("artifact_changed"); }
    if offset > before.len() { return fail("invalid_offset"); }
    let take = (before.len() - offset).min(CHUNK as u64) as usize;
    if input.seek(SeekFrom::Start(offset)).is_err() { return fail("artifact_unavailable"); }
    let mut data = vec![0; take];
    if input.read_exact(&mut data).is_err() || input.metadata().map(|m| m.len()).ok() != Some(before.len()) { return fail("artifact_changed"); }
    let chunk_sha = aether_run::sha256(&data);
    let reply = ChunkReply { run, attempt, epoch, spec_sha, file, offset, total_bytes: before.len(), sha256: whole_sha.clone(),
        chunk_bytes: data.len(), chunk_sha256: chunk_sha, data_b64: b64(&data) };
    let result = serde_json::to_value(reply).unwrap_or(Value::Null);
    if result.to_string().len() > super::MAX_REQUEST_BYTES { return fail("chunk_too_large"); }
    json!({"rid":rid,"ok":true,"result":result})
}

fn safe_regular_chain(root: &Path, target: &Path) -> bool {
    let Ok(root_meta) = fs::symlink_metadata(root) else { return false };
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() { return false; }
    let Ok(meta) = fs::symlink_metadata(target) else { return false };
    meta.is_file() && !meta.file_type().is_symlink() && meta.nlink() == 1
}
fn safe_directory_chain(root: &Path, target: &Path) -> bool {
    if !target.starts_with(root) { return false; }
    let mut current = root.to_path_buf();
    let Ok(base) = fs::symlink_metadata(&current) else { return false };
    if !base.is_dir() || base.file_type().is_symlink() || base.uid()!=unsafe{libc::geteuid()} || base.mode()&0o077!=0 { return false; }
    let Some(relative) = target.strip_prefix(root).ok() else { return false };
    for part in relative.components() {
        current.push(part);
        let Ok(meta) = fs::symlink_metadata(&current) else { return false };
        if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid()!=unsafe{libc::geteuid()} || meta.mode()&0o077!=0 { return false; }
    }
    true
}
fn b64(bytes: &[u8]) -> String { const A: &[u8;64]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"; let mut s=String::with_capacity(bytes.len().div_ceil(3)*4); for c in bytes.chunks(3) { let a=c[0]; let b=*c.get(1).unwrap_or(&0); let d=*c.get(2).unwrap_or(&0); s.push(A[(a>>2) as usize] as char); s.push(A[(((a&3)<<4)|(b>>4)) as usize] as char); s.push(if c.len()>1 {A[(((b&15)<<2)|(d>>6)) as usize] as char} else {'='}); s.push(if c.len()>2 {A[(d&63) as usize] as char} else {'='}); } s }

#[cfg(test)]
mod tests {
    #[test] fn fixed_allowlist_rejects_aliases() { assert!(!super::FILES.contains(&"../aether-tui")); assert!(!super::FILES.contains(&"aether-tui.exe")); }
    #[test] fn chunk_is_bounded_below_protocol_limit() { assert!(super::CHUNK < 700 * 1024); }
}
