//! Explicit, resumable downloads from a pinned build account. Never
//! append to a pre-existing file or execute, replace or auto-open a result.
use super::{auto::delivery, machines, node, remote, ssh, store::{Outcome, Phase, Record, Store}};
use super::private::{length, open_read_private, publish, safe_dir, UNSAFE};
use aether_run::sha256;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64,Ordering},
};

#[cfg(test)]
mod tests;
mod partials;
pub(super) use partials::{is_part, partial_bytes_for};

pub(super) use super::evidence::BINARIES as FILES;
pub(super) const WINDOWS_FILES: [&str;5] = aether_run::windows_release::FILES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArtifactPlatform {
    Linux,
    Windows,
}

impl ArtifactPlatform {
    pub(super) fn as_str(self) -> &'static str {
        match self { Self::Linux => "linux", Self::Windows => "windows" }
    }
    pub(super) fn is_windows(self) -> bool {
        matches!(self, Self::Windows)
    }
    pub(super) fn files(self) -> &'static [&'static str; 5] {
        match self { Self::Linux => &FILES, Self::Windows => &WINDOWS_FILES }
    }
}

fn files(r:&Record) -> &'static [&'static str;5] {
    if r.plan.run.recipe.name == aether_run::windows_release::RECIPE { &WINDOWS_FILES } else { &FILES }
}
fn windows(r:&Record) -> bool { r.plan.run.recipe.name == aether_run::windows_release::RECIPE }
fn is_deliver(r:&Record) -> bool { r.plan.run.recipe.name == delivery::RECIPE }
const CHUNK: usize = 640 * 1024;
pub(super) const MAX_FILE: u64 = 128 * 1024 * 1024;
const MIN_FREE_MIB: u64 = 512;
const INVALID: &str = "solo se recoge un release Linux confirmado y terminado con éxito, con su huella exacta";
static RID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Copy {
    Complete { bytes: u64, sha256: String },
    Partial,
    Missing,
    TooLarge,
    NotVerified,
    LowDisk,
}

fn render(dir: &Path, copies: &[Copy], reused: &[bool;5], names:&[&str;5], windows:bool) -> String {
    use std::fmt::Write as _;
    let n = copies.iter().filter(|c| matches!(c,Copy::Complete { .. })).count();
    let platform = if windows { "Windows" } else { "Linux" };
    let mut msg = format!("Última recogida {platform}: {n}/5 copias comprobadas · sin firmar, no ejecutadas\n{}",dir.display());
    for (index,(name,copy)) in names.iter().zip(copies).enumerate() {
        let state = match copy {
            Copy::Complete { bytes,sha256 } => format!("{bytes} bytes · SHA-256 {sha256}{}",if reused[index] { " · copia local reutilizada" } else { "" }),
            Copy::Partial => "incompleta o sin enlace verificable; revisa /compilar archivos <id> y consulta antes de mover los restos".into(),
            Copy::Missing => "sin copia disponible en el nodo".into(),
            Copy::TooLarge => "supera 128 MiB; se quedó en el nodo".into(),
            Copy::NotVerified => "copia existente sin verificar; no se reemplazó".into(),
            Copy::LowDisk => "espacio insuficiente o desconocido; se reservan 512 MiB".into(),
        };
        let _ = write!(msg,"\n{name} · {state}");
    }
    msg
}

pub(super) fn directory(db:&Store, r:&Record) -> Result<PathBuf,String> {
    directory_for(db, r, if windows(r) { ArtifactPlatform::Windows } else { ArtifactPlatform::Linux })
}

pub(super) fn directory_for(db:&Store, r:&Record, platform: ArtifactPlatform) -> Result<PathBuf,String> {
    let target = node::target(r)?;
    Ok(db.dir.join(platform.as_str()).join(r.id()).join("1").join(target.wire_sha))
}

pub(super) fn saved(db:&Store, r:&Record) -> Result<Option<String>,String> {
    if is_deliver(r) {
        let linux = saved_platform_copies(db, r, ArtifactPlatform::Linux)?;
        let win = saved_platform_copies(db, r, ArtifactPlatform::Windows)?;
        if linux.is_none() && win.is_none() { return Ok(None); }
        let mut parts = vec![format!("Registro histórico · usa /compilar archivos {} para comprobar las copias actuales.", r.id())];
        if let Some(copies) = linux {
            parts.push(render(&directory_for(db, r, ArtifactPlatform::Linux)?, &copies, &[false; 5], &FILES, false));
        }
        if let Some(copies) = win {
            parts.push(render(&directory_for(db, r, ArtifactPlatform::Windows)?, &copies, &[false; 5], &WINDOWS_FILES, true));
        }
        return Ok(Some(parts.join("\n")));
    }
    let Some(copies) = saved_copies(db,r)? else { return Ok(None); };
    Ok(Some(format!("Registro histórico · usa /compilar archivos {} para comprobar las copias actuales.\n{}",
        r.id(),render(&directory(db,r)?,&copies,&[false;5],files(r),windows(r)))))
}

pub(super) fn saved_platform_copies(db:&Store, r:&Record, platform: ArtifactPlatform) -> Result<Option<[Copy;5]>,String> {
    if !is_deliver(r) {
        if windows(r) != platform.is_windows() { return Ok(None); }
        return saved_copies(db, r);
    }
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='compute_delivery_copies' AND type='table')", [],
        |row| row.get(0)).map_err(|_| UNSAFE)?;
    if !exists { return Ok(None); }
    let row: Option<(String,String)> = db.conn.query_row(
        "SELECT digest,CASE WHEN length(CAST(summary AS BLOB))<8192 THEN summary END
         FROM compute_delivery_copies WHERE run_id=?1 AND platform=?2",
        params![r.id(), platform.as_str()], |row| Ok((row.get(0)?,row.get(1)?))).optional().map_err(|_| UNSAFE)?;
    let Some((digest,body)) = row else { return Ok(None) };
    if digest != r.digest { return Err(INVALID.into()); }
    release_target(r)?;
    let copies: [Copy;5] = serde_json::from_str(&body).map_err(|_| INVALID)?;
    if copies.iter().any(|c| matches!(c,Copy::Complete { bytes,sha256 } if *bytes == 0 || *bytes > MAX_FILE || !valid_hex(sha256,64))) {
        return Err(INVALID.into());
    }
    Ok(Some(copies))
}

pub(super) fn saved_copies(db:&Store, r:&Record) -> Result<Option<[Copy;5]>,String> {
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='compute_linux_copies' AND type='table')",[],
        |row| row.get(0)).map_err(|_| UNSAFE)?;
    if !exists { return Ok(None); }
    let row: Option<(String,String)> = db.conn.query_row(
        "SELECT digest,CASE WHEN length(CAST(summary AS BLOB))<8192 THEN summary END
         FROM compute_linux_copies WHERE run_id=?1",
        [r.id()], |row| Ok((row.get(0)?,row.get(1)?))).optional().map_err(|_| UNSAFE)?;
    let Some((digest,body)) = row else { return Ok(None) };
    if digest != r.digest { return Err(INVALID.into()); }
    // The immutable plan digest covers the route. Validate the target account
    // and terminal receipt before using any previously recorded file hash.
    release_target(r)?;
    let copies: [Copy;5] = serde_json::from_str(&body).map_err(|_| INVALID)?;
    if copies.iter().any(|c| matches!(c,Copy::Complete { bytes,sha256 } if *bytes == 0 || *bytes > MAX_FILE || !valid_hex(sha256,64))) {
        return Err(INVALID.into());
    }
    Ok(Some(copies))
}

pub(super) fn collect(db:&Store, record:&Record, key:&str, now:u64) -> Result<String,String> {
    collect_with(db,record,key,now,&ssh::request,|dir| aether_worktrees::resources::sample(dir).disk_free_mb)
}

fn release_target(r:&Record) -> Result<remote::Target,String> {
    let run = &r.plan.run;
    let target = node::target(r)?;
    let receipt = r.receipt.as_ref().ok_or(INVALID)?;
    let route = sha256(remote::encode(&target)?.as_bytes());
    let recipe = run.recipe.name.as_str();
    if !matches!(recipe, "release" | aether_run::windows_release::RECIPE | delivery::RECIPE) {
        return Err(INVALID.into());
    }
    if r.phase != Phase::Ended || r.outcome != Some(Outcome::Passed)
        || r.handle.as_deref() != Some(r.id()) || r.account.as_ref() != Some(&route)
        || receipt["state"] != "ended" || receipt["platform"] != "linux-x64"
        || receipt["outcome"] != "ok" || receipt["exit_code"] != 0
        || receipt["run"] != r.id() || receipt["epoch"] != run.epoch || receipt["attempt"] != 1
        || receipt["spec_sha"] != target.wire_sha || receipt["recipe"] != recipe {
        return Err(INVALID.into());
    }
    Ok(target)
}

pub(super) fn collect_with(
    db:&Store, old:&Record, key:&str, now:u64, transport:&remote::Transport<'_>,
    available: impl Fn(&Path) -> Option<u64>,
) -> Result<String,String> {
    if is_deliver(old) {
        let linux = collect_platform_with(db, old, key, ArtifactPlatform::Linux, now, transport, &available)?;
        let win = collect_platform_with(db, old, key, ArtifactPlatform::Windows, now, transport, &available)?;
        return Ok(format!("{linux}\n{win}"));
    }
    let platform = if windows(old) { ArtifactPlatform::Windows } else { ArtifactPlatform::Linux };
    collect_platform_with(db, old, key, platform, now, transport, available)
}

pub(super) fn collect_platform_with(
    db:&Store, old:&Record, key:&str, platform: ArtifactPlatform, now:u64, transport:&remote::Transport<'_>,
    available: impl Fn(&Path) -> Option<u64>,
) -> Result<String,String> {
    db.writable()?;
    let r = db.lookup(&old.plan.run.project,old.id())?;
    if r.challenge() != key || r.revision != old.revision || r.digest != old.digest { return Err(INVALID.into()); }
    if !is_deliver(&r) && windows(&r) != platform.is_windows() { return Err(INVALID.into()); }
    let run = &r.plan.run;
    let target = release_target(&r)?;
    target.current(&db.conn,run)?;
    if !safe_dir(&db.dir) { return Err(UNSAFE.into()); }
    let mut dir = db.dir.clone();
    for part in [platform.as_str(),r.id(),"1",target.wire_sha.as_str()] {
        dir.push(part);
        super::store::private_dir(&dir)?;
        if !safe_dir(&dir) { return Err(UNSAFE.into()); }
    }
    // File locks also cover other Aether processes and disappear on crash.
    let _lock = super::private::lock(&dir.join(".receive.lock"))?;
    let mut checkpoint = saved_platform_copies(db,&r,platform)?.unwrap_or_else(|| std::array::from_fn(|_| Copy::Partial));
    let mut copies = checkpoint.clone();
    let mut reused = [false;5];
    let names = platform.files();
    let is_win = platform.is_windows();
    for (index,name) in names.iter().copied().enumerate() {
        let expected = if let Copy::Complete { bytes,sha256 } = &checkpoint[index] {
            let path = dir.join(name);
            if let Some(len) = length(&path)? {
                if len == *bytes && hash_file(&path,len)? == *sha256 && valid_artifact(&path,len,is_win)? {
                    reused[index] = true;
                    partials::discard_staging_for(&dir, &r, index, &target.wire_sha, is_win, &checkpoint[index]);
                } else {
                    copies[index] = Copy::NotVerified;
                }
                // No remote reply can authorize replacing or re-certifying a changed final.
                continue;
            }
            Some((*bytes,sha256.as_str()))
        } else { None };
        let fetch = |offset:u64| {
            let machine = target.current(&db.conn,run)?;
            let rid = RID.fetch_add(1,Ordering::Relaxed);
            let request = json!({"op":"recv","v":1,"rid":rid,"run":run.id,"attempt":1,
                "epoch":run.epoch,"spec_sha":target.wire_sha,"file":name,"offset":offset});
            match transport(&db.dir,&machine,&request) {
                Err(e) if e.starts_with("host_key_rejected:") => {
                    machines::block_pin(&db.conn,&machine.id,machine.revision,now)?;
                    Err("SSH rechazó la clave del servidor. Se bloqueó el equipo y se detuvo la descarga.".into())
                }
                Err(_) => Ok(Err(Copy::Partial)),
                Ok(response) => {
                    if let Some((_, hint)) = super::controller::denial(&response).filter(|_| response["rid"] == rid) {
                        return Err(hint.into());
                    }
                    Ok(chunk(&request,&response).and_then(|part| {
                        if expected.is_some_and(|(size,hash)| part.total != size || part.digest != hash) {
                            return Err(Copy::NotVerified);
                        }
                        Ok(part)
                    }))
                }
            }
        };
        copies[index] = partials::receive_for(&dir, &r, index, &target.wire_sha, is_win, fetch, || available(&dir))?;
        // Keep the last successful binding even if a new download is interrupted.
        if expected.is_none() {
            checkpoint[index] = copies[index].clone();
            save_platform_copies(db,&r,platform,&checkpoint,now)?;
        }
        partials::discard_staging_for(&dir, &r, index, &target.wire_sha, is_win, &copies[index]);
    }
    Ok(render(&dir,&copies,&reused,names,is_win))
}

fn save_platform_copies(db:&Store, r:&Record, platform: ArtifactPlatform, copies:&[Copy;5], now:u64) -> Result<(),String> {
    if !is_deliver(r) {
        return save_copies(db, r, copies, now);
    }
    db.conn.execute_batch("CREATE TABLE IF NOT EXISTS compute_delivery_copies(
        run_id TEXT NOT NULL REFERENCES runs(run_id),
        platform TEXT NOT NULL CHECK(platform IN ('linux','windows')),
        digest TEXT NOT NULL, summary TEXT NOT NULL, updated_ms INTEGER NOT NULL,
        PRIMARY KEY(run_id, platform)) STRICT;").map_err(|_| UNSAFE)?;
    let body = remote::encode(copies)?;
    let changed = db.conn.execute("INSERT INTO compute_delivery_copies VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(run_id, platform) DO UPDATE SET summary=excluded.summary,updated_ms=excluded.updated_ms
        WHERE digest=excluded.digest",params![r.id(),platform.as_str(),r.digest,body,now])
        .map_err(|_| "las copias están en disco, pero no pude guardar el resumen")?;
    if changed != 1 { return Err(INVALID.into()); }
    Ok(())
}

fn save_copies(db:&Store, r:&Record, copies:&[Copy;5], now:u64) -> Result<(),String> {
    // Never replace the immutable execution receipt with a download status.
    db.conn.execute_batch("CREATE TABLE IF NOT EXISTS compute_linux_copies(
        run_id TEXT PRIMARY KEY REFERENCES runs(run_id), digest TEXT NOT NULL,
        summary TEXT NOT NULL, updated_ms INTEGER NOT NULL) STRICT;").map_err(|_| UNSAFE)?;
    let body = remote::encode(copies)?;
    let changed = db.conn.execute("INSERT INTO compute_linux_copies VALUES(?1,?2,?3,?4)
        ON CONFLICT(run_id) DO UPDATE SET summary=excluded.summary,updated_ms=excluded.updated_ms
        WHERE digest=excluded.digest",params![r.id(),r.digest,body,now])
        .map_err(|_| "las copias están en disco, pero no pude guardar el resumen")?;
    if changed != 1 { return Err(INVALID.into()); }
    Ok(())
}

struct Chunk { total:u64, digest:String, bytes:Vec<u8> }

fn chunk(request:&Value, response:&Value) -> Result<Chunk,Copy> {
    if response["rid"] != request["rid"] { return Err(Copy::Partial); }
    if response["ok"] != true {
        return Err(match response["error"]["reason"].as_str() {
            Some("artifact_over_cap") => Copy::TooLarge,
            Some("artifact_unavailable" | "artifact_manifest_missing") => Copy::Missing,
            _ => Copy::Partial,
        });
    }
    let r = &response["result"];
    if ["run","attempt","epoch","spec_sha","file","offset"].iter().any(|k| r[*k] != request[*k]) {
        return Err(Copy::Partial);
    }
    let total = r["total_bytes"].as_u64().ok_or(Copy::Partial)?;
    let offset = request["offset"].as_u64().ok_or(Copy::Partial)?;
    let digest = r["sha256"].as_str().ok_or(Copy::Partial)?;
    if total > MAX_FILE { return Err(Copy::TooLarge); }
    if total == 0 || offset > total || !valid_hex(digest,64) { return Err(Copy::Partial); }
    let expected = (total-offset).min(CHUNK as u64);
    if r["chunk_bytes"] != expected { return Err(Copy::Partial); }
    let bytes = r["data_b64"].as_str().and_then(decode64).ok_or(Copy::Partial)?;
    if bytes.len() as u64 != expected || r["chunk_sha256"] != sha256(&bytes) { return Err(Copy::Partial); }
    Ok(Chunk { total,digest:digest.to_owned(),bytes })
}

pub(super) fn hash_file(path:&Path, length:u64)->Result<String,String> {
    if length > MAX_FILE { return Err(UNSAFE.into()); }
    let mut file = open_read_private(path)?.take(length+1);
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8;64*1024];
    loop {
        let size = file.read(&mut buf).map_err(|_| UNSAFE)?;
        if size == 0 { break; }
        ctx.update(&buf[..size]);
    }
    if file.limit() != 1 || !super::private::same_file(path, file.get_ref()) { return Err(UNSAFE.into()); }
    Ok(hex(ctx.finish().as_ref()))
}

pub(super) fn valid_artifact(path:&Path, length:u64, is_windows:bool)->Result<bool,String> {
    if !is_windows { return Ok(true); }
    if length > MAX_FILE { return Ok(false); }
    let mut file = open_read_private(path)?.take(length);
    let mut bytes = Vec::with_capacity(length as usize);
    file.read_to_end(&mut bytes).map_err(|_| UNSAFE)?;
    if bytes.len() as u64 != length { return Ok(false); }
    Ok(aether_run::windows_release::valid_exe(&bytes))
}

pub(super) fn verified_windows_count(db:&Store, r:&Record) -> Result<usize,String> {
    if !windows(r) && !is_deliver(r) { return Err(INVALID.into()); }
    verified_platform_count(db, r, ArtifactPlatform::Windows)
}

pub(super) fn verified_platform_count(db:&Store, r:&Record, platform: ArtifactPlatform) -> Result<usize,String> {
    if !is_deliver(r) && windows(r) != platform.is_windows() { return Err(INVALID.into()); }
    let target = release_target(r)?;
    target.current(&db.conn,&r.plan.run)?;
    let Some(copies) = saved_platform_copies(db,r,platform)? else { return Ok(0); };
    let dir = directory_for(db,r,platform)?;
    let mut cursor = db.dir.clone();
    if !safe_dir(&cursor) { return Err(UNSAFE.into()); }
    for component in dir.strip_prefix(&db.dir).map_err(|_| UNSAFE)?.components() {
        let std::path::Component::Normal(part) = component else { return Err(UNSAFE.into()); };
        cursor.push(part);
        if fs::symlink_metadata(&cursor).is_err_and(|e| e.kind()==std::io::ErrorKind::NotFound) { return Ok(0); }
        if !safe_dir(&cursor) { return Err(UNSAFE.into()); }
    }
    let names = platform.files();
    let is_win = platform.is_windows();
    let mut count = 0;
    for (name,copy) in names.iter().copied().zip(copies) {
        if let Copy::Complete { bytes,sha256 } = copy {
            let path = dir.join(name);
            if length(&path)? == Some(bytes) && hash_file(&path,bytes)? == sha256 && valid_artifact(&path,bytes,is_win)? { count += 1; }
        }
    }
    for entry in fs::read_dir(&dir).map_err(|_| UNSAFE)? {
        let path = entry.map_err(|_| UNSAFE)?.path();
        let leaf = path.file_name().and_then(|n| n.to_str()).ok_or(UNSAFE)?;
        let lock = leaf == ".receive.lock" && length(&path)? == Some(0);
        if !names.contains(&leaf) && !lock && !partials::is_part(&dir,leaf) { return Ok(0); }
    }
    Ok(count)
}

fn valid_hex(s:&str,n:usize)->bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hex(bytes:&[u8])->String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len()*2);
    for b in bytes { let _ = write!(s,"{b:02x}"); }
    s
}

pub(super) fn decode64(text:&str) -> Option<Vec<u8>> {
    if text.is_empty() { return Some(Vec::new()); }
    if text.len() > CHUNK.div_ceil(3)*4 { return None; }
    let bytes = machines::b64_decode(text)?;
    // SSH display fingerprints omit padding; v1 recv uses padded base64.
    (machines::b64_encode(&bytes) == text.trim_end_matches('=')).then_some(bytes)
}
