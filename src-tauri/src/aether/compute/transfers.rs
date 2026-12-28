//! Explicit, resumable downloads from a pinned Linux build account. Never
//! append to a pre-existing file or execute, replace or auto-open a result.
use super::{machines, node, remote, ssh, store::{Outcome, Phase, Record, Store}};
use aether_run::sha256;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64,Ordering},
};

#[cfg(test)]
mod tests;

const FILES: [&str;5] = ["aether-tui","aether-observer","agent-radar-history","aether-agy-statusline","aether-worktrees"];
const CHUNK: usize = 640 * 1024;
const MAX_FILE: u64 = 128 * 1024 * 1024;
const MIN_FREE_MIB: u64 = 512;
const INVALID: &str = "solo se recoge un release Linux confirmado y terminado con éxito, con su huella exacta";
const UNSAFE: &str = "la carpeta de resultados no es segura o no se puede escribir";
static RID: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize,Deserialize)]
#[serde(rename_all = "snake_case")]
enum Copy {
    Complete { bytes: u64, sha256: String },
    Partial,
    Missing,
    TooLarge,
    NotVerified,
    LowDisk,
}

fn render(dir: &Path, copies: &[Copy]) -> String {
    use std::fmt::Write as _;
    let n = copies.iter().filter(|c| matches!(c,Copy::Complete { .. })).count();
    let mut msg = format!("Última recogida Linux: {n}/5 copias comprobadas · sin firmar, no ejecutadas\n{}",dir.display());
    for (name,copy) in FILES.iter().zip(copies) {
        let state = match copy {
            Copy::Complete { bytes,sha256 } => format!("{bytes} bytes · SHA-256 {sha256}"),
            Copy::Partial => "incompleta; repite la recogida para continuar".into(),
            Copy::Missing => "sin copia disponible en el nodo".into(),
            Copy::TooLarge => "supera 128 MiB; se quedó en el nodo".into(),
            Copy::NotVerified => "copia existente sin verificar; no se reemplazó".into(),
            Copy::LowDisk => "espacio insuficiente o desconocido; se reservan 512 MiB".into(),
        };
        let _ = write!(msg,"\n{name} · {state}");
    }
    msg
}

fn directory(db:&Store, r:&Record) -> Result<PathBuf,String> {
    let target = node::target(r)?;
    Ok(db.dir.join("linux").join(r.id()).join("1").join(target.wire_sha))
}

pub(super) fn saved(db:&Store, r:&Record) -> Result<Option<String>,String> {
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='compute_linux_copies' AND type='table')",[],
        |row| row.get(0)).map_err(|_| UNSAFE)?;
    if !exists { return Ok(None); }
    let body: Option<String> = db.conn.query_row(
        "SELECT summary FROM compute_linux_copies WHERE run_id=?1 AND digest=?2 AND length(summary)<8192",
        params![r.id(),r.digest], |row| row.get(0)).optional().map_err(|_| UNSAFE)?;
    let Some(body) = body else { return Ok(None) };
    let copies: [Copy;5] = serde_json::from_str(&body).map_err(|_| INVALID)?;
    if copies.iter().any(|c| matches!(c,Copy::Complete { bytes,sha256 } if *bytes > MAX_FILE || !valid_hex(sha256,64))) {
        return Err(INVALID.into());
    }
    Ok(Some(render(&directory(db,r)?,&copies)))
}

pub(super) fn collect(db:&Store, record:&Record, key:&str, now:u64) -> Result<String,String> {
    collect_with(db,record,key,now,&ssh::request,|dir| aether_worktrees::resources::sample(dir).disk_free_mb)
}

fn collect_with(
    db:&Store, old:&Record, key:&str, now:u64, transport:&remote::Transport<'_>,
    available: impl Fn(&Path) -> Option<u64>,
) -> Result<String,String> {
    db.writable()?;
    let r = db.lookup(&old.plan.run.project,old.id())?;
    let run = &r.plan.run;
    let target = node::target(&r)?;
    let receipt = r.receipt.as_ref().ok_or(INVALID)?;
    let route = sha256(remote::encode(&target)?.as_bytes());
    if r.challenge() != key || r.revision != old.revision || r.digest != old.digest
        || r.phase != Phase::Ended || r.outcome != Some(Outcome::Passed)
        || r.handle.as_deref() != Some(r.id()) || r.account.as_ref() != Some(&route)
        || run.recipe.name != "release" || receipt["outcome"] != "ok" || receipt["exit_code"] != 0
        || receipt["run"] != r.id() || receipt["epoch"] != run.epoch || receipt["attempt"] != 1
        || receipt["spec_sha"] != target.wire_sha || receipt["recipe"] != "release" {
        return Err(INVALID.into());
    }
    target.current(&db.conn,run)?;
    let mut dir = db.dir.clone();
    for part in ["linux",r.id(),"1",target.wire_sha.as_str()] {
        dir.push(part);
        super::store::private_dir(&dir)?;
        if !safe_dir(&dir) { return Err(UNSAFE.into()); }
    }
    // File locks also cover other Aether processes and disappear on crash.
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join(".receive.lock")).map_err(|_| UNSAFE)?;
    lock.try_lock().map_err(|_| "otra ventana está recogiendo esta ejecución")?;
    let mut copies = Vec::new();
    for name in FILES {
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
                Ok(response) => Ok(chunk(&request,&response)),
            }
        };
        copies.push(receive(&dir,name,fetch,|| available(&dir))?);
    }
    let msg = render(&dir,&copies);
    // Never replace the immutable execution receipt with a download status.
    db.conn.execute_batch("CREATE TABLE IF NOT EXISTS compute_linux_copies(
        run_id TEXT PRIMARY KEY REFERENCES runs(run_id), digest TEXT NOT NULL,
        summary TEXT NOT NULL, updated_ms INTEGER NOT NULL) STRICT;").map_err(|_| UNSAFE)?;
    db.conn.execute("INSERT INTO compute_linux_copies VALUES(?1,?2,?3,?4)
        ON CONFLICT(run_id) DO UPDATE SET summary=excluded.summary,updated_ms=excluded.updated_ms
        WHERE digest=excluded.digest",params![r.id(),r.digest,remote::encode(&copies)?,now])
        .map_err(|_| "las copias están en disco, pero no pude guardar el resumen")?;
    Ok(msg)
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

fn receive(
    dir:&Path, name:&str, fetch:impl Fn(u64)->Result<Result<Chunk,Copy>,String>,
    free:impl Fn()->Option<u64>,
) -> Result<Copy,String> {
    let final_path = dir.join(name);
    if let Some(length) = length(&final_path)? {
        if length == 0 || length > MAX_FILE { return Ok(Copy::NotVerified); }
        let Ok(last) = fetch(length)? else { return Ok(Copy::NotVerified) };
        return Ok(if last.total == length && hash_file(&final_path,length)? == last.digest {
            Copy::Complete { bytes:length,sha256:last.digest }
        } else { Copy::NotVerified });
    }

    // Chunks are immutable. A crash can leave an incomplete temporary file,
    // never a half-written chunk that could shift the next offset.
    let mut parts = Vec::new();
    let mut offset = 0;
    while offset < MAX_FILE {
        let path = dir.join(format!(".{name}.{offset}.part"));
        let Some(n) = length(&path)? else { break };
        if n == 0 || n > CHUNK as u64 || offset+n > MAX_FILE { return Ok(Copy::Partial); }
        parts.push((path,n));
        offset += n;
        if n < CHUNK as u64 { break; }
    }
    let mut current = match fetch(offset)? { Ok(c) => c, Err(problem) => return Ok(problem) };
    let reserve = (current.total * 2 - offset).div_ceil(1024*1024) + MIN_FREE_MIB;
    if free().is_none_or(|n| n < reserve) { return Ok(Copy::LowDisk); }
    loop {
        if !current.bytes.is_empty() {
            let path = dir.join(format!(".{name}.{offset}.part"));
            publish(&path,|out| out.write_all(&current.bytes).map_err(|_| UNSAFE.to_owned()))?;
            let n = current.bytes.len() as u64;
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
        for (part,n) in &parts {
            let mut data = Vec::new();
            open_read_private(part)?.take(n+1).read_to_end(&mut data).map_err(|_| UNSAFE)?;
            if data.len() as u64 != *n { return Err(UNSAFE.into()); }
            hash.update(&data);
            out.write_all(&data).map_err(|_| UNSAFE)?;
        }
        if hex(hash.finish().as_ref()) != current.digest { return Err("digest".into()); }
        Ok(())
    });
    // Only discard this collector's staged names, never the final artifact.
    if assembled.is_ok() || assembled.as_ref().err().map(String::as_str) == Some("digest") {
        for (path,_) in parts { let _ = fs::remove_file(path); }
    }
    if assembled.is_err() { return Ok(Copy::Partial); }
    if hash_file(&final_path,current.total)? != current.digest { return Ok(Copy::NotVerified); }
    Ok(Copy::Complete { bytes:current.total,sha256:current.digest })
}

fn publish(path:&Path, write:impl FnOnce(&mut File) -> Result<(),String>) -> Result<(),String> {
    let temp = path.with_file_name(format!(".{}.new",uuid::Uuid::new_v4().simple()));
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; opts.mode(0o600); }
    let mut out = opts.write(true).create_new(true).open(&temp).map_err(|_| UNSAFE)?;
    let result = write(&mut out).and_then(|_| out.sync_all().map_err(|_| UNSAFE.to_owned()));
    drop(out);
    let result = result.and_then(|_| fs::hard_link(&temp,path).map_err(|_| UNSAFE.to_owned()));
    let _ = fs::remove_file(&temp);
    result
}

fn safe_dir(dir:&Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && regular(&m))
}

fn regular(m:&fs::Metadata) -> bool {
    if m.file_type().is_symlink() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.uid() == unsafe {libc::geteuid()} && (m.is_dir() || m.nlink()==1)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 == 0
    }
    #[cfg(not(any(unix,windows)))]
    { false }
}

fn length(path:&Path) -> Result<Option<u64>,String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && regular(&meta) => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(UNSAFE.into()),
    }
}

fn open_read_private(path:&Path) -> Result<File,String> {
    let original = fs::symlink_metadata(path).map_err(|_| UNSAFE)?;
    if !original.is_file() || !regular(&original) { return Err(UNSAFE.into()); }
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; opts.custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK); }
    #[cfg(windows)]
    { use std::os::windows::fs::OpenOptionsExt; opts.custom_flags(0x0020_0000); }
    let file = opts.read(true).open(path).map_err(|_| UNSAFE)?;
    let actual = file.metadata().map_err(|_| UNSAFE)?;
    if !actual.is_file() || !regular(&actual) || actual.len() != original.len() { return Err(UNSAFE.into()); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if actual.dev()!=original.dev() || actual.ino()!=original.ino() { return Err(UNSAFE.into()); }
    }
    Ok(file)
}

fn hash_file(path:&Path, length:u64)->Result<String,String> {
    let mut file = open_read_private(path)?.take(length+1);
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8;64*1024];
    loop {
        let size = file.read(&mut buf).map_err(|_| UNSAFE)?;
        if size == 0 { break; }
        ctx.update(&buf[..size]);
    }
    if file.limit() != 1 { return Err(UNSAFE.into()); }
    Ok(hex(ctx.finish().as_ref()))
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

fn decode64(text:&str) -> Option<Vec<u8>> {
    if text.is_empty() { return Some(Vec::new()); }
    if text.len() > CHUNK.div_ceil(3)*4 { return None; }
    let bytes = machines::b64_decode(text)?;
    // SSH display fingerprints omit padding; v1 recv uses padded base64.
    (machines::b64_encode(&bytes) == text.trim_end_matches('=')).then_some(bytes)
}
