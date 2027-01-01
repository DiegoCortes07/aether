//! Two explicit steps: read a sealed offer of an agent, then receive exactly that
//! pack. No checkout, merge, published ref, command from the reply or auto-retry.
use super::{
    continuity::{self, Query},
    private, quarantine,
    remote::{Target, Transport},
    source::Checkout,
    store::{Outcome, Record, Store},
    transfers,
};
use aether_run::{bundle::{Bundle, CHUNK_BYTES}, sha256};
use serde_json::Value;
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;
mod inventory;

const INVALID: &str = "el resultado no coincide con la oferta sellada; no se abrió ni se sustituyó ningún archivo";
const NEED_OFFER: &str = "revisa la oferta indicada en /llevar ver <id> y usa la huella de ese paquete";
const MIB: u64 = 1024 * 1024;

/// The caller may request an offer of a particular kind, but only an exact,
/// authorized terminal receipt selects the transport, cache and approval domain.
/// `Snapshot` is never chosen from a receipt: only an explicit request for a run that is still in use asks for it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind { Completed, Checkpoint, Snapshot }

impl Kind {
    fn for_record(r: &Record) -> Self {
        if r.outcome == Some(Outcome::Incomplete) { Self::Checkpoint } else { Self::Completed }
    }

    pub(super) fn target(self, db: &Store, r: &Record) -> Result<Target, String> {
        match self {
            Self::Completed => continuity::result_target(r),
            Self::Checkpoint => continuity::suspension::target(db, r),
            Self::Snapshot => continuity::live_target(r),
        }
    }

    fn folder(self) -> &'static str {
        match self { Self::Completed => "results", Self::Checkpoint => "checkpoints", Self::Snapshot => "snapshots" }
    }

    fn label(self, text: String) -> String {
        match self {
            Self::Completed | Self::Snapshot => text,
            Self::Checkpoint => format!("Suspensión por cuota · trabajo parcial sin validar. No reanuda al agente.\n{text}"),
        }
    }

    fn key(self, b: &Bundle) -> Result<String,String> {
        if self != Self::Checkpoint { return challenge(b); }
        let mut binding = b"quota-checkpoint-v1:".to_vec();
        binding.extend(encode(b)?);
        Ok(format!("parcial-{}", &sha256(&binding)[..16]))
    }
}

/// Re-derive the namespace and terminal authorization from the durable record
/// at quarantine entry, independently of what the caller requested.
pub(super) fn retained_target(db: &Store, r: &Record, path: &Path) -> Result<Target, String> {
    // A pickup of a run in use lives in a scratch store of its own, under the folder of its kind.
    let live = db.dir.join(Kind::Snapshot.folder()).join(r.id()).join("result.pack");
    let kind = if path == live.as_path() { Kind::Snapshot } else { Kind::for_record(r) };
    let expected = db.dir.join(kind.folder()).join(r.id()).join("result.pack");
    if path != expected.as_path() { return Err(INVALID.into()); }
    kind.target(db, r)
}

/// Offline inventory of retained result bytes for `/llevar archivos <id>`.
pub(super) fn inventory(db: &Store, r: &Record) -> Result<String, String> {
    let kind = Kind::for_record(r);
    Ok(kind.label(inventory::inspect(db, r, kind)?))
}

fn encode(b: &Bundle) -> Result<Vec<u8>, String> {
    serde_json::to_vec(b).map_err(|_| INVALID.into())
}

fn challenge(b: &Bundle) -> Result<String, String> {
    // Includes the immutable run, target spec, project, parent, result and size.
    let digest = sha256(&encode(b)?);
    Ok(format!("pack-{}", &digest[..16]))
}

fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    private::publish(path, |file| file.write_all(bytes).map_err(|_| private::UNSAFE.to_owned()))
}

fn offer(
    path: &Path, r: &Record, spec_sha: &str, preview: bool,
    fetch: impl FnOnce() -> Result<Value, String>,
) -> Result<Bundle, String> {
    if private::length(path)?.is_some() {
        let bytes = private::read(path, 4096)?;
        let b: Bundle = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        b.check(&r.plan.run, spec_sha).map_err(|_| INVALID)?;
        if bytes != encode(&b)? { return Err(INVALID.into()); }
        return Ok(b);
    }
    if !preview { return Err(NEED_OFFER.into()); }
    let b = Bundle::parse(&fetch()?, &r.plan.run, spec_sha).map_err(|_| INVALID)?;
    save(path, &encode(&b)?)?;
    Ok(b)
}

/// Bind an explicitly reviewed local SHA to the complete offer rather than to
/// a filename or to the agent's summary. No fetch is permitted on this path.
pub(super) fn checkpoint_for_commit(
    db: &Store, repo: &Checkout<'_>, r: &Record, commit: &str,
) -> Result<(String, String), String> {
    let target = Kind::Checkpoint.target(db, r)?;
    let dir = inventory::result_dir(db, r.id(), Kind::Checkpoint)?
        .ok_or("primero consulta la oferta parcial y recoge el paquete si hubo cambios")?;
    let _lock = private::lock(&dir.join(".receive.lock"))?;
    let b = offer(&dir.join("offer.json"), r, &target.wire_sha, false, || Err(NEED_OFFER.into()))?;
    let tree = quarantine::reviewed_tree(db, repo, &b, &dir.join("result.pack"), commit)?;
    Ok((sha256(&encode(&b)?), tree))
}

fn preview(b: &Bundle, agent: &str, machine: &str, kind: Kind) -> Result<String, String> {
    let header = format!("Resultado de {agent} · {} · {machine}\nProyecto: {}\nBase aprobada: {}",
        b.run, b.project, b.base);
    if b.files == 0 {
        return Ok(format!("{header}\nEl equipo informa: sin cambios. Esto no demuestra que se cumpliera el encargo."));
    }
    Ok(format!("{header}\nCommit ofrecido: {}\n{} rutas · {} bytes · SHA-256: {}\
        \nSolo se descargará este paquete a una cuarentena local. Aún no se comprobó su contenido.\
        \n/llevar recoger {} {}", b.commit, b.files, b.bytes, b.sha256, b.run, kind.key(b)?))
}

#[derive(Clone, Copy)]
pub(super) enum Action<'a> { Preview, Partial, Collect(&'a str), Patch(&'a str) }

pub(super) fn command(
    db: &Store, repo: &Checkout<'_>, r: &Record, action: Action<'_>,
    now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<String, String> {
    let kind = match action {
        Action::Preview => Kind::Completed,
        Action::Partial => Kind::Checkpoint,
        Action::Collect(_) | Action::Patch(_) => Kind::for_record(r),
    };
    command_as(kind, db, repo, r, action, now, request)
}

fn command_as(
    kind: Kind, db: &Store, repo: &Checkout<'_>, r: &Record, action: Action<'_>,
    now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<String, String> {
    db.writable()?;
    let target = kind.target(db, r)?;
    quarantine::ensure_project(db, repo, &r.plan.run.project, &r.plan.run.source_sha)?;
    let mut dir = db.dir.clone();
    if !private::safe_dir(&dir) { return Err(private::UNSAFE.into()); }
    for component in [kind.folder(), r.id()] {
        dir.push(component);
        super::store::private_dir(&dir)?;
        if !private::safe_dir(&dir) { return Err(private::UNSAFE.into()); }
    }
    let _lock = private::lock(&dir.join(".receive.lock"))?;
    let b = offer(&dir.join("offer.json"), r, &target.wire_sha, matches!(action, Action::Preview | Action::Partial), ||
        continuity::query(db, r, Query::Offer(kind), now, request))?;
    let key = match action {
        Action::Preview | Action::Partial => return Ok(kind.label(preview(&b, r.agent_name(), &target.machine, kind)?)),
        Action::Collect(key) | Action::Patch(key) => key,
    };
    if b.files == 0 || key != kind.key(&b)? { return Err(NEED_OFFER.into()); }

    if matches!(action, Action::Patch(_)) {
        let path = dir.join("result.pack");
        if private::length(&path)?.is_none() {
            return Err("primero recoge el paquete en este PC; no se contactó al equipo".into());
        }
        return Ok(kind.label(quarantine::export_patch(db, repo, &b, &path)?));
    }

    let started = Instant::now();
    let free = aether_worktrees::resources::sample(&dir).disk_free_mb;
    let pack = receive(&dir, &b, free, |offset| {
        if started.elapsed() > Duration::from_secs(15 * 60) {
            return Err("recogida pausada; repite la misma orden para retomar los bloques que faltan".into());
        }
        continuity::query(db, r, Query::Chunk { kind, digest: &b.sha256, offset }, now, request)
    })?;
    let report = quarantine::inspect(db, repo, &b, &pack)?;
    Ok(kind.label(format!("{report}\nCommit en cuarentena: {}\nSHA-256 del paquete: {}\
        \nExportar un parche privado sin aplicarlo: /llevar parche {} {key}", b.commit, b.sha256, r.id())))
}

/// The checked work of a run, still outside the project.
pub(super) struct Brought { pub bundle: Bundle, pub pack: PathBuf, pub patch: PathBuf, pub dir: PathBuf }

/// Every step of a result in order, for a task whose card already said that its result would be brought. `None` when
/// the agent changed nothing. What was already received is not asked for again.
pub(super) fn bring(
    db: &Store, repo: &Checkout<'_>, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<Option<Brought>, String> {
    bring_as(Kind::for_record(r), db, repo, r, now, request)
}

/// The same steps for the current workspace of a run that is still in use. `db` must be the scratch store of one
/// pickup: its offer is read from there, so an earlier copy is never taken for this one.
pub(super) fn bring_live(
    db: &Store, repo: &Checkout<'_>, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<Option<Brought>, String> {
    bring_as(Kind::Snapshot, db, repo, r, now, request)
}

fn bring_as(
    kind: Kind, db: &Store, repo: &Checkout<'_>, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<Option<Brought>, String> {
    let target = kind.target(db, r)?;
    let first = if kind == Kind::Checkpoint { Action::Partial } else { Action::Preview };
    command_as(kind, db, repo, r, first, now, request)?;
    let dir = inventory::result_dir(db, r.id(), kind)?.ok_or(INVALID)?;
    let bundle = offer(&dir.join("offer.json"), r, &target.wire_sha, false, || Err(NEED_OFFER.into()))?;
    if bundle.files == 0 { return Ok(None); }
    let key = kind.key(&bundle)?;
    command_as(kind, db, repo, r, Action::Collect(&key), now, request)?;
    command_as(kind, db, repo, r, Action::Patch(&key), now, request)?;
    Ok(Some(Brought { pack: dir.join("result.pack"), patch: quarantine::patch_path(db, &bundle.run), dir, bundle }))
}

/// Where the result of a run is kept, and whether its offer says that nothing changed. `None` before its first request.
pub(super) fn folder(db: &Store, r: &Record) -> Option<(PathBuf, bool)> {
    let (dir, bundle) = retained_offer(db, r)?;
    Some((dir, bundle.files == 0))
}

/// Also retain the exact base for a terminal visit that undoes every change.
pub(super) fn retained_offer(db: &Store, r: &Record) -> Option<(PathBuf, Bundle)> {
    let kind = Kind::for_record(r);
    let target = kind.target(db, r).ok()?;
    let dir = inventory::result_dir(db, r.id(), kind).ok()??;
    let bundle = offer(&dir.join("offer.json"), r, &target.wire_sha, false, || Err(NEED_OFFER.into())).ok()?;
    Some((dir, bundle))
}

fn decode(b: &Bundle, offset: u64, size: usize, v: Value) -> Result<Vec<u8>, String> {
    let next = offset + size as u64;
    if !v.as_object().is_some_and(|o| o.len() == 10)
        || v["run"] != b.run || v["attempt"] != b.attempt || v["epoch"] != b.epoch
        || v["spec_sha"] != b.spec_sha || v["sha256"] != b.sha256
        || v["offset"] != offset || v["next_offset"] != next || v["complete"] != (next == b.bytes) {
        return Err(INVALID.into());
    }
    let bytes = v["data"].as_str().and_then(transfers::decode64).ok_or(INVALID)?;
    if bytes.len() != size || v["chunk_sha256"] != sha256(&bytes) { return Err(INVALID.into()); }
    Ok(bytes)
}

/// Each immutable part stores its checksum and data together. A torn transfer
/// can only leave an unpublished temporary file, never an accepted prefix.
/// Both inventory and resumption use the same exact chunk envelope. Its
/// checksum detects a torn write; only the complete offer digest binds a pack.
fn retained_part(path: &Path, size: usize) -> Result<Vec<u8>, String> {
    let part = private::read(path, (64 + size) as u64)?;
    if part.len() != 64 + size || &part[..64] != sha256(&part[64..]).as_bytes() {
        return Err(INVALID.into());
    }
    Ok(part)
}

fn receive(
    dir: &Path, b: &Bundle, free_mb: Option<u64>,
    mut fetch: impl FnMut(u64) -> Result<Value, String>,
) -> Result<PathBuf, String> {
    let pack = dir.join("result.pack");
    if private::length(&pack)?.is_some() {
        let bytes = private::read(&pack, b.bytes)?;
        if bytes.len() as u64 != b.bytes || sha256(&bytes) != b.sha256 { return Err(INVALID.into()); }
        return Ok(pack);
    }
    // Parts + assembled pack + bare quarantine, with headroom for the index.
    let needed = (3 * b.bytes).div_ceil(MIB) + 512;
    if !free_mb.is_some_and(|free| free >= needed) {
        return Err(format!("se necesitan al menos {needed} MiB libres comprobables para recoger este resultado"));
    }
    let mut bytes = Vec::with_capacity(b.bytes as usize);
    while bytes.len() < b.bytes as usize {
        let offset = bytes.len() as u64;
        let size = CHUNK_BYTES.min(b.bytes as usize - bytes.len());
        let path = dir.join(format!("{offset}.part"));
        if private::length(&path)?.is_some() {
            let part = retained_part(&path, size)?;
            bytes.extend_from_slice(&part[64..]);
        } else {
            let data = decode(b, offset, size, fetch(offset)?)?;
            let mut part = sha256(&data).into_bytes();
            part.extend_from_slice(&data);
            save(&path, &part)?;
            bytes.extend_from_slice(&data);
        }
    }
    if bytes.len() as u64 != b.bytes || sha256(&bytes) != b.sha256 { return Err(INVALID.into()); }
    save(&pack, &bytes)?;
    Ok(pack)
}
