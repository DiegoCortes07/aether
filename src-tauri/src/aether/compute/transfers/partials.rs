//! Linux release transfers. A retained offset is a claim about bytes already
//! checked on this controller, never a length inferred from a directory listing.
use super::*;
use crate::aether::compute::private;
use std::collections::BTreeSet;

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct ResumeHeader {
    version: u8,
    run: String,
    attempt: u32,
    epoch: u64,
    spec_sha: String,
    index: usize,
    file: String,
    total: u64,
    digest: String,
}

#[derive(Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct BlockStamp {
    offset: u64,
    bytes: u64,
    digest: String,
    block_sha: String,
}

fn part_path(dir: &Path, name: &str, offset: u64) -> PathBuf {
    dir.join(format!(".{name}.{offset}.part"))
}

fn header_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!(".resume-{index}.json"))
}

fn stamp_path(dir: &Path, index: usize, offset: u64) -> PathBuf {
    dir.join(format!(".resume-{index}-{offset}.json"))
}

#[derive(Default)]
struct Retained {
    parts: Vec<(PathBuf, u64)>,
    offset: u64,
    binding: Option<(u64, String)>,
}

fn base_header(r: &Record, index: usize, spec: &str, is_windows: bool) -> ResumeHeader {
    let names = if is_windows { &WINDOWS_FILES } else { &FILES };
    ResumeHeader {
        version: 1, run: r.id().into(), attempt: 1, epoch: r.plan.run.epoch,
        spec_sha: spec.into(), index, file: names[index].into(), total: 0, digest: String::new(),
    }
}

fn offset(text: &str) -> Option<u64> {
    let n = text.parse::<u64>().ok()?;
    (n < MAX_FILE && n % CHUNK as u64 == 0 && n.to_string() == text).then_some(n)
}

enum Piece { Header, Stamp(u64), Data(u64) }

fn piece(name: &str, index: usize, names:&[&str;5]) -> Result<Option<Piece>, String> {
    let prefix = format!(".resume-{index}");
    if name == format!("{prefix}.json") { return Ok(Some(Piece::Header)); }
    if let Some(suffix) = name.strip_prefix(&format!("{prefix}-")) {
        return suffix.strip_suffix(".json").and_then(offset).map(|n| Some(Piece::Stamp(n)))
            .ok_or_else(|| UNSAFE.into());
    }
    if name.ends_with(".part") {
        if let Some(suffix) = name.strip_prefix(&format!(".{}.", names[index])) {
            return suffix.strip_suffix(".part").and_then(offset).map(|n| Some(Piece::Data(n)))
                .ok_or_else(|| UNSAFE.into());
        }
    }
    Ok(None)
}

pub(in crate::aether::compute) fn is_part(dir: &Path, leaf: &str) -> bool {
    (0..FILES.len()).any(|i| match piece(leaf, i, &FILES) {
        Ok(Some(kind)) => {
            let limit = if matches!(kind, Piece::Data(_)) { CHUNK as u64 } else { 8192 };
            length(&dir.join(leaf)).is_ok_and(|n| n.is_some_and(|n| n > 0 && n <= limit))
        }
        _ => false,
    }) || (0..WINDOWS_FILES.len()).any(|i| match piece(leaf, i, &WINDOWS_FILES) {
        Ok(Some(kind)) => {
            let limit = if matches!(kind, Piece::Data(_)) { CHUNK as u64 } else { 8192 };
            length(&dir.join(leaf)).is_ok_and(|n| n.is_some_and(|n| n > 0 && n <= limit))
        }
        _ => false,
    })
}

fn read_stamp(path: &Path) -> Result<BlockStamp, String> {
    serde_json::from_slice(&private::read(path, 8192)?).map_err(|_| UNSAFE.into())
}

fn load(dir: &Path, mut expected: ResumeHeader) -> Result<Retained, String> {
    let index = expected.index;
    let names = if expected.file.ends_with(".exe") { &WINDOWS_FILES } else { &FILES };
    let mut files = BTreeSet::new();
    let mut stamps = BTreeSet::new();
    let mut has_header = false;
    for entry in fs::read_dir(dir).map_err(|_| UNSAFE)? {
        let leaf = entry.map_err(|_| UNSAFE)?.file_name();
        let Some(leaf) = leaf.to_str() else { continue };
        match piece(leaf, index, names)? {
            Some(Piece::Header) => has_header = true,
            Some(Piece::Data(n)) => { files.insert(n); }
            Some(Piece::Stamp(n)) => { stamps.insert(n); }
            None => {}
        }
    }
    if !has_header {
        return if files.is_empty() && stamps.is_empty() { Ok(Retained::default()) } else { Err(UNSAFE.into()) };
    }
    let raw = private::read(&header_path(dir, index), 8192)?;
    let header: ResumeHeader = serde_json::from_slice(&raw).map_err(|_| UNSAFE)?;
    expected.total = header.total;
    expected.digest = header.digest.clone();
    if header != expected || header.total == 0 || header.total > MAX_FILE || !valid_hex(&header.digest, 64) {
        return Err(UNSAFE.into());
    }
    let mut retained = Retained::default();
    for at in stamps {
        if at != retained.offset || at >= header.total { return Err(UNSAFE.into()); }
        let stamp = read_stamp(&stamp_path(dir, index, at))?;
        let bytes = (header.total - at).min(CHUNK as u64);
        if stamp.offset != at || stamp.bytes != bytes || stamp.digest != header.digest || !valid_hex(&stamp.block_sha, 64) {
            return Err(UNSAFE.into());
        }
        // A cut between the durable stamp and its bytes is resumable, but
        // only if it is the very next block, not a hole before later blocks.
        if !files.remove(&at) { continue; }
        let path = part_path(dir, &header.file, at);
        if hash_file(&path, bytes)? != stamp.block_sha { return Err(UNSAFE.into()); }
        retained.parts.push((path, bytes));
        retained.offset += bytes;
    }
    if !files.is_empty() { return Err(UNSAFE.into()); }
    retained.binding = Some((header.total, header.digest));
    Ok(retained)
}

pub(in crate::aether::compute) fn partial_bytes_for(dir: &Path, r: &Record, index: usize, is_windows: bool) -> Result<Option<(u64,u64)>, String> {
    let target = release_target(r)?;
    let retained = load(dir, base_header(r, index, &target.wire_sha, is_windows))?;
    Ok(retained.binding.map(|(total, _)| (retained.offset, total)))
}

// Called under .receive.lock only after the terminal file and its durable
// checkpoint agree. A failed or partial validation must never delete bytes.
pub(super) fn discard_staging_for(dir: &Path, r: &Record, index: usize, spec: &str, is_windows: bool, complete: &Copy) {
    let Copy::Complete { bytes, sha256 } = complete else { return };
    let file = header_path(dir, index);
    if !matches!(length(&file), Ok(Some(_))) { return; }
    let Ok(checked) = load(dir, base_header(r, index, spec, is_windows)) else { return };
    let Some((total, digest)) = checked.binding else { return };
    if total != *bytes || digest != *sha256 { return; }
    // Remove the end first. A cut between these two removals is identical
    // to a cut after writing a stamp and before publishing its bytes.
    let mut end = checked.offset;
    if end < total {
        let stamp = stamp_path(dir, index, end);
        if matches!(length(&stamp), Ok(Some(_))) && fs::remove_file(stamp).is_err() { return; }
    }
    for (path, size) in checked.parts.into_iter().rev() {
        end -= size;
        if fs::remove_file(path).is_err() || fs::remove_file(stamp_path(dir,index,end)).is_err() { return; }
    }
    let _ = fs::remove_file(file);
}

pub(super) fn receive_for(
    dir: &Path, r: &Record, index: usize, spec: &str, is_windows: bool,
    fetch: impl Fn(u64) -> Result<Result<Chunk,Copy>,String>,
    free: impl Fn() -> Option<u64>,
) -> Result<Copy,String> {
    let names = if is_windows { &WINDOWS_FILES } else { &FILES };
    let name = names[index];
    let base = base_header(r, index, spec, is_windows);
    let Ok(Retained { mut parts, mut offset, binding: bound }) = load(dir, base.clone()) else {
        return Ok(Copy::Partial);
    };
    let final_path = dir.join(name);
    if let Some(length) = length(&final_path)? {
        if length == 0 || length > MAX_FILE { return Ok(Copy::NotVerified); }
        let Ok(last) = fetch(length)? else { return Ok(Copy::NotVerified) };
        return Ok(if last.total == length && bound.as_ref().is_none_or(|(n, digest)| *n == length && *digest == last.digest)
            && hash_file(&final_path,length)? == last.digest
            && valid_artifact(&final_path,length,is_windows)? {
            Copy::Complete { bytes:length, sha256:last.digest }
        } else { Copy::NotVerified });
    }

    let mut current = match fetch(offset)? { Ok(c) => c, Err(problem) => return Ok(problem) };
    if bound.as_ref().is_some_and(|(total,digest)| *total != current.total || digest != &current.digest) {
        return Ok(Copy::Partial);
    }
    let reserve = (current.total.saturating_mul(2).saturating_sub(offset)).div_ceil(1024*1024) + MIN_FREE_MIB;
    if free().is_none_or(|n| n < reserve) { return Ok(Copy::LowDisk); }
    if bound.is_none() {
        let header_file = header_path(dir, index);
        let header = ResumeHeader { total:current.total,digest:current.digest.clone(),..base };
        let raw = serde_json::to_vec(&header).map_err(|_|UNSAFE)?;
        if publish(&header_file,|out| out.write_all(&raw).map_err(|_|UNSAFE.to_owned())).is_err() {
            return Ok(Copy::Partial);
        }
    }
    loop {
        if !current.bytes.is_empty() {
            let path = part_path(dir,name,offset);
            let block_sha = sha256(&current.bytes);
            let n = current.bytes.len() as u64;
            let stamp = BlockStamp { offset,bytes:n,digest:current.digest.clone(),block_sha };
            let stamp_file = stamp_path(dir,index,offset);
            if length(&stamp_file)?.is_some() {
                if read_stamp(&stamp_file).ok().as_ref() != Some(&stamp) { return Ok(Copy::Partial); }
            } else {
                let raw = serde_json::to_vec(&stamp).map_err(|_|UNSAFE)?;
                if publish(&stamp_file,|out| out.write_all(&raw).map_err(|_|UNSAFE.to_owned())).is_err() {
                    return Ok(Copy::Partial);
                }
            }
            // The digest stamp leads the bytes. A crash in between can be
            // reconciled against the same remote block before publishing it.
            publish(&path,|out| out.write_all(&current.bytes).map_err(|_| UNSAFE.to_owned()))?;
            parts.push((path,n));
            offset += n;
        }
        if offset == current.total { break; }
        if current.bytes.is_empty() { return Ok(Copy::Partial); }
        let next = match fetch(offset)? { Ok(c) => c, Err(problem) => return Ok(problem) };
        if next.total != current.total || next.digest != current.digest { return Ok(Copy::Partial); }
        current = next;
    }
    let assembled = publish(&final_path,|out| {
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        let mut windows_bytes = Vec::with_capacity(if is_windows { current.total as usize } else { 0 });
        for (part,n) in &parts {
            let mut data = Vec::new();
            open_read_private(part)?.take(n+1).read_to_end(&mut data).map_err(|_| UNSAFE)?;
            if data.len() as u64 != *n { return Err(UNSAFE.into()); }
            hash.update(&data);
            if is_windows { windows_bytes.extend_from_slice(&data); }
            else { out.write_all(&data).map_err(|_| UNSAFE)?; }
        }
        if hex(hash.finish().as_ref()) != current.digest { return Err("digest".into()); }
        if is_windows {
            if !aether_run::windows_release::valid_exe(&windows_bytes) { return Err("format".into()); }
            out.write_all(&windows_bytes).map_err(|_| UNSAFE)?;
        }
        Ok(())
    });
    if let Err(error) = assembled {
        return Ok(if error == "format" { Copy::NotVerified } else { Copy::Partial });
    }
    if hash_file(&final_path,current.total)? != current.digest { return Ok(Copy::NotVerified); }
    Ok(Copy::Complete { bytes:current.total,sha256:current.digest })
}
