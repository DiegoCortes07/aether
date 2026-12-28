//! A collection after terminal closure is new local evidence of bytes only.
//! It can neither reopen the attempt nor change its recorded verdict or tests.
use super::{collection::{Artifact, Part}, positive, Account};
use super::super::{
    evidence::{Platform, ValidatedEvidence, MAX_ARCHIVE_BYTES},
    store::{Phase, Record, Store},
};
use aether_run::sha256;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const INVALID: &str = "no se pudo vincular la copia posterior al cierre con el intento y archivo originales";
const MAX_ROW: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Collection {
    spec: String,
    provider_run: String,
    actor_sha256: String,
    archive: Artifact,
    evidence: ValidatedEvidence,
}

/// Never follow a path from a receipt. Only a generated direct child of the
/// current data directory for this exact run prefix and OS can match.
pub(in crate::aether::compute) fn folder(
    db: &Store, r: &Record, os: Platform, binding: &str,
) -> Result<PathBuf, String> {
    let name = Path::new(binding).file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
    let prefix = format!("{}-{}-", r.id().get(..12).ok_or(INVALID)?, os.id());
    let suffix = name.strip_prefix(&prefix).ok_or(INVALID)?;
    let path = db.dir.join(name);
    if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || path.to_str() != Some(binding) { return Err(INVALID.into()); }
    Ok(path)
}

impl Collection {
    fn check(&self, db: &Store, r: &Record, part: &Part) -> Result<(), String> {
        let e = &self.evidence;
        let a = &self.archive;
        if r.phase != Phase::Ended || r.digest != self.spec || r.handle.as_ref() != Some(&self.provider_run)
            || e.run != r.id() || e.attempt != "1" || e.platform != part.platform || e.commit != r.plan.run.source_sha
            || a.id == 0 || a.bytes == 0 || a.bytes > MAX_ARCHIVE_BYTES || a.expired
            || !a.digest.strip_prefix("sha256:").is_some_and(|s| s.len() == 64
                && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
            || part.artifact.as_ref().is_some_and(|original|
                original.id != a.id || original.digest != a.digest || original.bytes != a.bytes)
        { return Err(INVALID.into()); }
        positive(&self.provider_run)?;
        let account = r.account.as_deref().ok_or(INVALID)?;
        Account::parse(account)?;
        if self.actor_sha256 != sha256(account.as_bytes()) { return Err(INVALID.into()); }
        super::source(r)?;
        folder(db, r, part.platform, e.destination.as_deref().ok_or(INVALID)?)?;
        if let Some(original) = &part.evidence {
            let mut expected = original.clone();
            expected.destination = e.destination.clone();
            if &expected != e { return Err(INVALID.into()); }
        }
        Ok(())
    }
}

pub(in crate::aether::compute) fn latest(
    db: &Store, r: &Record, part: &Part,
) -> Result<Option<ValidatedEvidence>, String> {
    Ok(load(db, r, part)?.map(|stored| stored.collection.evidence))
}

struct Stored {
    collection: Collection,
    body: String,
    seal: String,
    spec: String,
    archive_id: String,
    archive_sha: String,
    archive_size: u64,
}

fn load(db: &Store, r: &Record, part: &Part) -> Result<Option<Stored>, String> {
    if r.phase != Phase::Ended { return Ok(None); }
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='compute_actions_copies')",
        [], |row| row.get(0)).map_err(|_| INVALID)?;
    if !exists { return Ok(None); }
    let row: Option<(String,String,String,String,String,u64)> = db.conn.query_row(
        "SELECT body,seal,spec,archive_id,archive_sha,archive_size FROM compute_actions_copies WHERE run_id=?1 AND platform=?2",
        params![r.id(),part.platform.id()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?)),
    ).optional().map_err(|_| INVALID)?;
    let Some((body, seal, spec, archive_id, archive_sha, archive_size)) = row else { return Ok(None); };
    if body.len() > MAX_ROW || sha256(body.as_bytes()) != seal { return Err(INVALID.into()); }
    let collection: Collection = serde_json::from_str(&body).map_err(|_| INVALID)?;
    collection.check(db, r, part)?;
    if spec != collection.spec || spec != r.digest
        || archive_id != collection.archive.id.to_string()
        || archive_sha != collection.archive.digest || archive_size != collection.archive.bytes
    {
        return Err(INVALID.into());
    }
    Ok(Some(Stored { collection, body, seal, spec, archive_id, archive_sha, archive_size }))
}

pub(super) fn remember(
    db: &Store, r: &Record, part: &Part, evidence: &ValidatedEvidence,
) -> Result<(), String> {
    db.writable()?;
    let saved = Collection {
        spec: r.digest.clone(),
        provider_run: r.handle.clone().ok_or(INVALID)?,
        actor_sha256: sha256(r.account.as_deref().ok_or(INVALID)?.as_bytes()),
        archive: part.artifact.clone().ok_or(INVALID)?,
        evidence: evidence.clone(),
    };
    saved.check(db,r,part)?;
    let body = serde_json::to_string(&saved).map_err(|_| INVALID)?;
    if body.len() > MAX_ROW { return Err(INVALID.into()); }
    // A competing window may have stored the first late download since the
    // preflight. Bind the archive in the upsert, not just in the earlier read.
    db.conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS compute_actions_copies(
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            platform TEXT NOT NULL, spec TEXT NOT NULL, archive_id TEXT NOT NULL,
            archive_sha TEXT NOT NULL, archive_size INTEGER NOT NULL,
            body TEXT NOT NULL CHECK(length(body)<=524288), seal TEXT NOT NULL,
            PRIMARY KEY(run_id,platform)
        ) STRICT;"
    ).map_err(|_| INVALID)?;
    let changed = if let Some(previous) = load(db, r, part)? {
        if previous.spec != saved.spec || previous.archive_id != saved.archive.id.to_string()
            || previous.archive_sha != saved.archive.digest || previous.archive_size != saved.archive.bytes
        {
            return Err(INVALID.into());
        }
        let mut old_evidence = previous.collection.evidence;
        old_evidence.destination = saved.evidence.destination.clone();
        if old_evidence != saved.evidence { return Err(INVALID.into()); }
        // Only a validated destination change for the same immutable archive is
        // replaceable. The exact previously read bytes/seal guard this update
        // against a concurrent writer or corruption after validation.
        db.conn.execute(
            "UPDATE compute_actions_copies SET body=?1,seal=?2
             WHERE run_id=?3 AND platform=?4 AND spec=?5 AND archive_id=?6 AND archive_sha=?7
               AND archive_size=?8 AND body=?9 AND seal=?10",
            params![body,sha256(body.as_bytes()),r.id(),part.platform.id(),previous.spec,
                previous.archive_id,previous.archive_sha,previous.archive_size,previous.body,previous.seal],
        ).map_err(|_| INVALID)?
    } else {
        // Never turn a row created after the check into an implicit repair.
        db.conn.execute(
            "INSERT INTO compute_actions_copies(run_id,platform,spec,archive_id,archive_sha,archive_size,body,seal)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(run_id,platform) DO NOTHING",
            params![r.id(),part.platform.id(),saved.spec,saved.archive.id.to_string(),saved.archive.digest,
                saved.archive.bytes,body,sha256(body.as_bytes())],
        ).map_err(|_| INVALID)?
    };
    if changed != 1 { return Err(INVALID.into()); }
    Ok(())
}
