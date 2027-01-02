//! Local, project-scoped registry for manually paired Linux compute accounts.
//!
//! This module records trust and placement facts only. It never contacts a host,
//! reads an identity file, starts a process, or grants a project during pairing.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::path::Path;

const MAX_HOST: usize = 253;
const MAX_USER: usize = 64;
const MAX_TOOLS: usize = 128;
const MAX_TOOL_LEN: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Role { Build, Agent }
impl Role {
    fn as_str(self) -> &'static str { match self { Self::Build => "build", Self::Agent => "agent" } }
    fn parse(value: &str) -> Option<Self> { match value { "build" => Some(Self::Build), "agent" => Some(Self::Agent), _ => None } }
}

/// Explicit classification of manually paired accounts; neither value triggers cloud actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MachineTrust { Own, Google }
impl MachineTrust {
    fn as_str(self) -> &'static str { match self { Self::Own => "own", Self::Google => "google" } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Machine {
    pub id: String,
    pub host: String,
    pub user: String,
    pub port: u16,
    /// A local path reference for a future SSH adapter; this module never opens it.
    pub identity_file: Option<String>,
    pub trust: MachineTrust,
    pub pinned_host_key: String,
    pub fingerprint: String,
    pub observed_fingerprint: Option<String>,
    pub state: String,
    pub linux: Option<bool>,
    pub x64: Option<bool>,
    pub systemd_persistent: Option<bool>,
    pub memory_mib: Option<u64>,
    pub tools: Vec<String>,
    pub revision: u64,
    pub created_ms: u64,
    pub seen_ms: Option<u64>,
    pub state_id: Option<String>,
    pub boot_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Probe {
    pub host_key: String,
    pub role: Option<Role>,
    pub projects: Vec<String>,
    pub linux: bool,
    pub x64: bool,
    pub systemd_persistent: bool,
    pub memory_mib: u64,
    pub tools: Vec<String>,
    pub state_id: String,
    pub boot_id: String,
    /// When the machine stops by itself, if it has that timer on.
    pub stops_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectGrant { pub build: bool, pub agent: bool, pub revision: u64 }

fn fail(message: impl Into<String>) -> String { message.into() }
fn sql(error: rusqlite::Error) -> String { format!("compute machine registry: {error}") }
fn db_integer(value: u64) -> Result<i64, String> { i64::try_from(value).map_err(|_| fail("integer exceeds SQLite range")) }
fn from_db_integer(value: i64) -> rusqlite::Result<u64> {
    u64::try_from(value).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Integer, Box::new(e)))
}

/// Additive schema initialization. Existing Aether tables and data are untouched.
pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE IF NOT EXISTS compute_machines (
           machine_id TEXT PRIMARY KEY,
           host TEXT NOT NULL,
           username TEXT NOT NULL,
           port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
           identity_file_ref TEXT,
           trust TEXT NOT NULL CHECK(trust IN ('own','google')),
           pinned_host_key TEXT NOT NULL,
           fingerprint TEXT NOT NULL,
           observed_fingerprint TEXT,
           state TEXT NOT NULL CHECK(state IN ('pairing','active','paused','blocked','removing','removed')),
           linux INTEGER,
           x64 INTEGER,
           systemd_persistent INTEGER,
           memory_mib INTEGER,
           tools_json TEXT NOT NULL DEFAULT '[]',
           revision INTEGER NOT NULL DEFAULT 1 CHECK(revision > 0),
           created_ms INTEGER NOT NULL,
           seen_ms INTEGER
         ) STRICT;
         CREATE UNIQUE INDEX IF NOT EXISTS compute_machines_endpoint
           ON compute_machines(host, username, port);
         CREATE TABLE IF NOT EXISTS compute_machine_grants (
           machine_id TEXT NOT NULL REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           project_key TEXT NOT NULL,
           build INTEGER NOT NULL DEFAULT 0 CHECK(build IN (0,1)),
           agent INTEGER NOT NULL DEFAULT 0 CHECK(agent IN (0,1)),
           revision INTEGER NOT NULL DEFAULT 1 CHECK(revision > 0),
           changed_ms INTEGER NOT NULL,
           PRIMARY KEY(machine_id, project_key)
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_role_history (
           username TEXT NOT NULL,
           fingerprint TEXT NOT NULL,
           role TEXT NOT NULL CHECK(role IN ('build','agent')),
           first_granted_ms INTEGER NOT NULL,
           PRIMARY KEY(username,fingerprint,role)
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_roles (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines,
           role TEXT NOT NULL CHECK(role IN ('build','agent'))
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_agent_profiles (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines,
           session_alias TEXT NOT NULL, model TEXT NOT NULL, codex_version TEXT NOT NULL
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_agents (
           machine_id TEXT NOT NULL REFERENCES compute_machines ON DELETE RESTRICT,
           profile TEXT NOT NULL, session_alias TEXT NOT NULL, model TEXT NOT NULL, version TEXT NOT NULL,
           available INTEGER NOT NULL CHECK(available IN (0,1)),
           PRIMARY KEY(machine_id,profile)
         ) STRICT;
         -- The first registry knew only Codex. Its row stays there for an older Aether.
         INSERT OR IGNORE INTO compute_machine_agents(machine_id,profile,session_alias,model,version,available)
           SELECT machine_id,'codex',session_alias,model,codex_version,1 FROM compute_machine_agent_profiles;
         CREATE TABLE IF NOT EXISTS compute_machine_projects (
           machine_id TEXT NOT NULL REFERENCES compute_machines ON DELETE RESTRICT,
           project_key TEXT NOT NULL CHECK(length(project_key)=64),
           PRIMARY KEY(machine_id,project_key)
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_observations (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           state_id TEXT NOT NULL CHECK(length(state_id)=64),
           boot_id TEXT NOT NULL CHECK(length(boot_id)=64)
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_power (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           boot_id TEXT NOT NULL CHECK(length(boot_id)=64),
           stops_ms INTEGER NOT NULL CHECK(stops_ms > 0)
         ) STRICT;
         CREATE TABLE IF NOT EXISTS compute_machine_caps (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           caps_json TEXT NOT NULL DEFAULT '[]'
         ) STRICT;
         -- The last that was known of a machine, for when it cannot be asked.
         CREATE TABLE IF NOT EXISTS compute_machine_vitals (
           machine_id TEXT PRIMARY KEY REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           rented_json TEXT, usage_json TEXT, usage_ms INTEGER, contact_ms INTEGER
         ) STRICT;
         -- Last verified per-provider authentication status (non-secret labels/details only).
         CREATE TABLE IF NOT EXISTS compute_machine_auth (
           machine_id TEXT NOT NULL REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
           profile TEXT NOT NULL,
           state TEXT NOT NULL,
           reason_code TEXT NOT NULL,
           detail TEXT,
           checked_ms INTEGER NOT NULL,
           PRIMARY KEY(machine_id, profile)
         ) STRICT;"
    ).map_err(sql)
}

pub(super) fn alias_ok(id: &str) -> bool {
    !matches!(id, "github" | "local" | "pc" | "auto") && (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
}

pub(super) fn endpoint_ok(host: &str, user: &str, port: u16) -> bool {
    !host.is_empty() && !host.starts_with('-') && host.len() <= MAX_HOST && host.is_ascii()
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
        && !user.is_empty() && !user.eq_ignore_ascii_case("root") && !user.starts_with('-') && user.len() <= MAX_USER
        && user.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && port > 0
}

pub(super) fn project_ok(project: &str) -> bool {
    project.len() == 64 && project.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn tool_ok(tool: &str) -> bool {
    (1..=MAX_TOOL_LEN).contains(&tool.len())
        && tool.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
}

/// Decode and validate an OpenSSH `ssh-ed25519` public host key, then return its
/// canonical public text and OpenSSH-style SHA-256 fingerprint. No private key is accepted.
pub(super) fn parse_pin(text: &str) -> Result<(String, String), String> {
    let mut fields = text.split_ascii_whitespace();
    let kind = fields.next().ok_or_else(|| fail("expected an ssh-ed25519 public host key"))?;
    let encoded = fields.next().ok_or_else(|| fail("expected an ssh-ed25519 public host key"))?;
    if kind != "ssh-ed25519" || fields.next().is_some() {
        return Err(fail("only a single ssh-ed25519 public host key is accepted"));
    }
    if encoded.len() != 68 { return Err(fail("invalid ssh-ed25519 public key length")); }
    let blob = b64_decode(encoded).ok_or_else(|| fail("invalid host public key encoding"))?;
    const KIND: &[u8] = b"ssh-ed25519";
    if blob.len() != 4 + KIND.len() + 4 + 32
        || u32::from_be_bytes(blob[..4].try_into().unwrap()) as usize != KIND.len()
        || &blob[4..4 + KIND.len()] != KIND
        || u32::from_be_bytes(blob[4 + KIND.len()..8 + KIND.len()].try_into().unwrap()) != 32
    {
        return Err(fail("invalid ssh-ed25519 public key blob"));
    }
    if b64_encode(&blob) != encoded { return Err(fail("non-canonical host public key encoding")); }
    let digest = ring::digest::digest(&ring::digest::SHA256, &blob);
    Ok((format!("ssh-ed25519 {encoded}"), format!("SHA256:{}", b64_encode(digest.as_ref()))))
}

/// OpenSSH omits the single padding character for a SHA-256 digest.
pub(super) fn valid_fingerprint(value: &str) -> bool {
    let Some(digest) = value.strip_prefix("SHA256:") else { return false; };
    digest.len() == 43 && b64_decode(&format!("{digest}="))
        .is_some_and(|bytes| bytes.len() == 32 && b64_encode(&bytes) == digest)
}

fn b64_value(byte: u8) -> Option<u8> {
    Some(match byte {
        b'A'..=b'Z' => byte - b'A', b'a'..=b'z' => byte - b'a' + 26, b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62, b'/' => 63, _ => return None,
    })
}

pub(super) fn b64_decode(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || text.len() % 4 != 0 { return None; }
    let bytes = text.as_bytes();
    let padding = bytes.iter().rev().take_while(|b| **b == b'=').count();
    if padding > 2 || bytes[..bytes.len() - padding].contains(&b'=') { return None; }
    let mut out = Vec::with_capacity(text.len() / 4 * 3 - padding);
    for chunk in bytes.chunks_exact(4) {
        let vals = [b64_value(chunk[0])?, b64_value(chunk[1])?,
            if chunk[2] == b'=' { 0 } else { b64_value(chunk[2])? },
            if chunk[3] == b'=' { 0 } else { b64_value(chunk[3])? }];
        if chunk[2] == b'=' && chunk[3] != b'=' { return None; }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if chunk[2] != b'=' { out.push((vals[1] << 4) | (vals[2] >> 2)); }
        if chunk[3] != b'=' { out.push((vals[2] << 6) | vals[3]); }
    }
    (out.len() == text.len() / 4 * 3 - padding).then_some(out)
}

pub(super) fn b64_encode(bytes: &[u8]) -> String {
    const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0]; let b = *chunk.get(1).unwrap_or(&0); let c = *chunk.get(2).unwrap_or(&0);
        out.push(CHARS[(a >> 2) as usize] as char);
        out.push(CHARS[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        if chunk.len() > 1 { out.push(CHARS[(((b & 15) << 2) | (c >> 6)) as usize] as char); }
        if chunk.len() > 2 { out.push(CHARS[(c & 63) as usize] as char); }
    }
    out
}

fn valid_tools(tools: &[String]) -> Result<(), String> {
    if tools.len() > MAX_TOOLS || tools.iter().any(|tool| !tool_ok(tool)) {
        return Err(fail("invalid tool availability list"));
    }
    let mut sorted = tools.to_vec(); sorted.sort(); sorted.dedup();
    if sorted.len() != tools.len() { return Err(fail("tool availability list contains duplicates")); }
    Ok(())
}

fn valid_projects(projects: &[String]) -> Result<(), String> {
    if projects.len() > 128 || projects.iter().any(|project| !project_ok(project)) {
        return Err(fail("invalid project allowlist from host probe"));
    }
    let mut sorted = projects.to_vec(); sorted.sort(); sorted.dedup();
    if sorted.len() != projects.len() { return Err(fail("host project allowlist contains duplicates")); }
    Ok(())
}

pub(super) fn valid_state_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn identity_ok(value: &str) -> bool {
    Path::new(value).is_absolute() && value.len() <= 1024 && !value.starts_with('\\')
        && !value.starts_with("//") && !value.contains(['*', '?', '[', ']', '%', '$', '"'])
        && !value.chars().any(char::is_control)
        && !value.split(['/', '\\']).any(|part| part == "..")
}

/// Start manual pairing with an explicitly supplied public host-key pin. The SSH identity path
/// is only a reference; we never open it. A first persistent pairing also
/// creates a non-credential controller tag outside the database backup.
pub(crate) fn begin_pairing(db: &Connection, id: &str, host: &str, user: &str, port: u16,
    trust: MachineTrust, pinned_host_key: &str, identity_file_ref: Option<&str>, now_ms: u64) -> Result<Machine, String> {
    if !alias_ok(id) { return Err(fail("machine id must be 1-32 lowercase ASCII letters, digits, or internal hyphens")); }
    if !endpoint_ok(host, user, port) { return Err(fail("invalid SSH host, user, or port")); }
    if identity_file_ref.is_some_and(|p| !identity_ok(p)) {
        return Err(fail("identity file reference must be an absolute local path without wildcard syntax"));
    }
    let (key, fingerprint) = parse_pin(pinned_host_key)?;
    let now_ms = db_integer(now_ms)?;
    let tx = db.unchecked_transaction().map_err(sql)?;
    tx.execute("INSERT INTO compute_machines(machine_id,host,username,port,identity_file_ref,trust,pinned_host_key,fingerprint,state,created_ms)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'pairing',?9)",
        params![id, host, user, port, identity_file_ref, trust.as_str(), key, fingerprint, now_ms]).map_err(sql)?;
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("new machine entry disappeared"))?;
    super::controller::enroll(&tx)?;
    tx.commit().map_err(sql)?;
    Ok(machine)
}

/// An account prepared by an installer, reached with a key that this PC made for it.
pub(super) struct Account<'a> {
    pub id: &'a str,
    pub host: &'a str,
    pub user: &'a str,
    pub port: u16,
    pub trust: MachineTrust,
    pub pin: &'a str,
    pub identity: &'a str,
}

/// Register the account, or follow it to its new address. The same server key and user are the same account:
/// it keeps its permissions and its history. With another one it starts again, without any permission.
pub(super) fn adopt(db: &Connection, account: &Account<'_>, now_ms: u64) -> Result<Machine, String> {
    let Account { id, host, user, port, trust, pin, identity } = *account;
    let (key, fingerprint) = parse_pin(pin)?;
    if !alias_ok(id) || !endpoint_ok(host, user, port) || !identity_ok(identity) {
        return Err(fail("El instalador describió una cuenta que Aether no admite."));
    }
    let now = db_integer(now_ms)?;
    let tx = db.unchecked_transaction().map_err(sql)?;
    let holder: Option<String> = tx.query_row(
        "SELECT machine_id FROM compute_machines WHERE host=?1 AND username=?2 AND port=?3 AND machine_id!=?4",
        params![host, user, port, id], |r| r.get(0)).optional().map_err(sql)?;
    if let Some(old) = holder {
        // Another entry had this address. It can no longer be reached there, so it only keeps its history.
        no_open_runs(&tx, &old)?;
        forget_authorizations(&tx, &old, now)?;
        tx.execute("UPDATE compute_machines SET state='removed',host=machine_id||'.removed.invalid',revision=revision+1
            WHERE machine_id=?1", [&old]).map_err(sql)?;
    }
    match get_tx(&tx, id)? {
        None => {
            tx.execute("INSERT INTO compute_machines(machine_id,host,username,port,identity_file_ref,trust,pinned_host_key,fingerprint,state,created_ms)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'pairing',?9)",
                params![id, host, user, port, identity, trust.as_str(), key, fingerprint, now]).map_err(sql)?;
        }
        Some(current) => {
            let same = current.fingerprint == fingerprint && current.user == user;
            // The approval of an open run names the key it is followed with.
            if !same || current.identity_file.as_deref() != Some(identity) { no_open_runs(&tx, id)?; }
            if !same { forget_authorizations(&tx, id, now)?; }
            tx.execute("UPDATE compute_machines SET host=?2,username=?3,port=?4,identity_file_ref=?5,trust=?6,
                pinned_host_key=?7,fingerprint=?8,revision=revision+1,
                state=CASE WHEN ?9 AND state IN ('active','paused') THEN 'active' ELSE 'pairing' END WHERE machine_id=?1",
                params![id, host, user, port, identity, trust.as_str(), key, fingerprint, same]).map_err(sql)?;
        }
    }
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("machine entry disappeared"))?;
    tx.commit().map_err(sql)?;
    Ok(machine)
}

/// After a verified power cycle only the address may change. Unlike an installation,
/// this cannot replace an existing account, adopt a new key, or drop any authorizations.
pub(super) fn relocate(db: &Connection, aliases: &[(&str, u64)], fingerprint: &str, old: &str, new: &str) -> Result<(), String> {
    if aliases.is_empty() || new.parse::<std::net::IpAddr>().is_err() || !valid_fingerprint(fingerprint) {
        return Err(fail("no pude validar la nueva dirección de la VM"));
    }
    let tx = db.unchecked_transaction().map_err(sql)?;
    let occupied: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM compute_machines WHERE host=?1 AND state!='removed')",
        [new], |r| r.get(0)).map_err(sql)?;
    if occupied { return Err(fail("la IP nueva ya pertenece a otra cuenta registrada; no se cambiaron las cuentas")); }
    for &(id, revision) in aliases {
        let changed = tx.execute("UPDATE compute_machines SET host=?1,revision=revision+1
            WHERE machine_id=?2 AND revision=?3 AND fingerprint=?4 AND host=?5 AND state='active' AND trust='google'",
            params![new,id,revision,fingerprint,old]).map_err(sql)?;
        if changed != 1 { return Err(fail("cambió una cuenta desde la confirmación; no se cambió ninguna dirección")); }
    }
    tx.commit().map_err(sql)
}

fn no_open_runs(tx: &Transaction<'_>, id: &str) -> Result<(), String> {
    let open: Option<String> = tx.query_row(
        "SELECT run_id FROM runs WHERE destination=?1 AND state IN ('offered','active','uncertain') LIMIT 1",
        [id], |r| r.get(0)).optional().map_err(sql)?;
    open.map_or(Ok(()), |run| Err(format!(
        "«{id}» tiene un trabajo sin cerrar. Espera a que termine; si esa máquina ya no existe, ciérralo con /equipos perdida {id} {run}")))
}

/// Everything someone allowed or a probe reported about the account that was there before.
fn forget_authorizations(tx: &Transaction<'_>, id: &str, now: i64) -> Result<(), String> {
    for table in ["compute_machine_agent_profiles", "compute_machine_agents", "compute_machine_roles",
        "compute_machine_projects", "compute_machine_observations", "compute_machine_power", "compute_machine_caps",
        "compute_machine_vitals"] {
        tx.execute(&format!("DELETE FROM {table} WHERE machine_id=?1"), [id]).map_err(sql)?;
    }
    delete_auth_rows(tx, id)?;
    tx.execute("UPDATE compute_machine_grants SET build=0,agent=0,revision=revision+1,changed_ms=?2 WHERE machine_id=?1",
        params![id, now]).map_err(sql)?;
    tx.execute("UPDATE compute_machines SET observed_fingerprint=NULL,linux=NULL,x64=NULL,systemd_persistent=NULL,
        memory_mib=NULL,tools_json='[]' WHERE machine_id=?1", [id]).map_err(sql)?;
    Ok(())
}

fn delete_auth_rows(tx: &Transaction<'_>, id: &str) -> Result<(), String> {
    let known: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_auth')",
        [], |r| r.get(0),
    ).map_err(sql)?;
    if known {
        tx.execute("DELETE FROM compute_machine_auth WHERE machine_id=?1", [id]).map_err(sql)?;
    }
    Ok(())
}

fn read_machine(row: &rusqlite::Row<'_>) -> rusqlite::Result<Machine> {
    let tools_json: String = row.get(14)?;
    let trust: String = row.get(5)?;
    let trust = match trust.as_str() {
        "own" => MachineTrust::Own,
        "google" => MachineTrust::Google,
        _ => return Err(rusqlite::Error::InvalidColumnType(5, "trust".into(), rusqlite::types::Type::Text)),
    };
    let tools = serde_json::from_str::<Vec<String>>(&tools_json).unwrap_or_default();
    Ok(Machine {
        id: row.get(0)?, host: row.get(1)?, user: row.get(2)?, port: row.get(3)?, identity_file: row.get(4)?, trust,
        pinned_host_key: row.get(6)?, fingerprint: row.get(7)?, observed_fingerprint: row.get(8)?, state: row.get(9)?,
        linux: row.get::<_, Option<i64>>(10)?.map(|v| v != 0), x64: row.get::<_, Option<i64>>(11)?.map(|v| v != 0),
        systemd_persistent: row.get::<_, Option<i64>>(12)?.map(|v| v != 0),
        memory_mib: row.get::<_, Option<i64>>(13)?.map(from_db_integer).transpose()?, tools,
        revision: from_db_integer(row.get(15)?)?, created_ms: from_db_integer(row.get(16)?)?,
        seen_ms: row.get::<_, Option<i64>>(17)?.map(from_db_integer).transpose()?,
        state_id: row.get(18)?,
        boot_id: row.get(19)?,
    })
}

const SELECT_MACHINE: &str = "SELECT m.machine_id,m.host,m.username,m.port,m.identity_file_ref,m.trust,m.pinned_host_key,m.fingerprint,
    m.observed_fingerprint,m.state,m.linux,m.x64,m.systemd_persistent,m.memory_mib,m.tools_json,m.revision,m.created_ms,m.seen_ms";

fn select_machine(db: &Connection) -> Result<String, String> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='compute_machine_observations' AND type='table')",
        [], |row| row.get(0),
    ).map_err(sql)?;
    if exists {
        Ok(format!("{SELECT_MACHINE},o.state_id,o.boot_id FROM compute_machines m
            LEFT JOIN compute_machine_observations o USING(machine_id)"))
    } else {
        Ok(format!("{SELECT_MACHINE},NULL,NULL FROM compute_machines m"))
    }
}

fn get_tx(tx: &Transaction<'_>, id: &str) -> Result<Option<Machine>, String> {
    tx.query_row(&format!("{} WHERE m.machine_id=?1", select_machine(tx)?), [id], read_machine).optional().map_err(sql)
}

pub(crate) fn get(db: &Connection, id: &str) -> Result<Option<Machine>, String> {
    db.query_row(&format!("{} WHERE m.machine_id=?1", select_machine(db)?), [id], read_machine).optional().map_err(sql)
}

pub(crate) fn list(db: &Connection) -> Result<Vec<Machine>, String> {
    let mut stmt = db.prepare(&format!("{} ORDER BY m.machine_id", select_machine(db)?)).map_err(sql)?;
    let rows = stmt.query_map([], read_machine).map_err(sql)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sql)
}

/// When the machine stops by itself, as its last probe said.
pub(super) fn stops_ms(db: &Connection, id: &str) -> Result<Option<u64>, String> {
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_power')", [], |r| r.get(0),
    ).map_err(sql)?;
    if !known { return Ok(None); }
    let at: Option<i64> = db.query_row("SELECT stops_ms FROM compute_machine_power WHERE machine_id=?1", [id], |r| r.get(0))
        .optional().map_err(sql)?;
    at.map(from_db_integer).transpose().map_err(sql)
}

/// Capabilities advertised by the node's last authenticated `hello`. Missing table/row fails closed to empty.
pub(super) fn caps(db: &Connection, id: &str) -> Result<Vec<String>, String> {
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_caps')", [], |r| r.get(0),
    ).map_err(sql)?;
    if !known { return Ok(Vec::new()); }
    let raw: Option<String> = db.query_row("SELECT caps_json FROM compute_machine_caps WHERE machine_id=?1", [id], |r| r.get(0))
        .optional().map_err(sql)?;
    Ok(raw.and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok()).unwrap_or_default())
}

pub(super) fn has_cap(db: &Connection, id: &str, cap: &str) -> Result<bool, String> {
    Ok(caps(db, id)?.iter().any(|item| item == cap))
}

pub(super) fn record_caps(db: &Connection, id: &str, list: &[String]) -> Result<(), String> {
    if list.len() > 64 || list.iter().any(|cap| cap.is_empty() || cap.len() > 64 || !cap.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))) {
        return Err(fail("invalid remote capability list"));
    }
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_caps')", [], |r| r.get(0),
    ).map_err(sql)?;
    if !known {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS compute_machine_caps (
               machine_id TEXT PRIMARY KEY REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
               caps_json TEXT NOT NULL DEFAULT '[]'
             ) STRICT;",
        ).map_err(sql)?;
    }
    let mut normalized = list.to_vec();
    normalized.sort();
    normalized.dedup();
    let encoded = serde_json::to_string(&normalized).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO compute_machine_caps(machine_id,caps_json) VALUES(?1,?2)
         ON CONFLICT(machine_id) DO UPDATE SET caps_json=excluded.caps_json",
        params![id, encoded],
    ).map_err(sql)?;
    Ok(())
}

/// Last observed non-secret authentication state for one agent profile on a paired VM account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct CachedAuth {
    pub profile: String,
    pub state: aether_run::auth::AuthState,
    pub reason_code: String,
    #[allow(dead_code)]
    pub detail: Option<String>,
    #[allow(dead_code)]
    pub checked_ms: u64,
}

fn auth_state_str(state: aether_run::auth::AuthState) -> &'static str {
    use aether_run::auth::AuthState;
    match state {
        AuthState::Ready => "ready",
        AuthState::NeedsLogin => "needs_login",
        AuthState::Expired => "expired",
        AuthState::Unconfigured => "unconfigured",
        AuthState::MissingBinary => "missing_binary",
        AuthState::VersionMismatch => "version_mismatch",
        AuthState::HeadlessEnvBlocked => "headless_env_blocked",
        AuthState::ProbeTimeout => "probe_timeout",
        AuthState::Error => "error",
        AuthState::Unknown => "unknown",
    }
}

fn parse_auth_state(raw: &str) -> aether_run::auth::AuthState {
    use aether_run::auth::AuthState;
    match raw {
        "ready" => AuthState::Ready,
        "needs_login" => AuthState::NeedsLogin,
        "expired" => AuthState::Expired,
        "unconfigured" => AuthState::Unconfigured,
        "missing_binary" => AuthState::MissingBinary,
        "version_mismatch" => AuthState::VersionMismatch,
        "headless_env_blocked" => AuthState::HeadlessEnvBlocked,
        "probe_timeout" => AuthState::ProbeTimeout,
        "error" => AuthState::Error,
        _ => AuthState::Unknown,
    }
}

/// Persist verified per-provider authentication states for `machine_id`. Stores only sanitized,
/// redacted status labels and bounded details — never tokens or credentials.
pub(super) fn record_auth_status(
    db: &Connection,
    machine_id: &str,
    providers: &[aether_run::auth::AuthProviderStatus],
) -> Result<(), String> {
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_auth')",
        [], |r| r.get(0),
    ).map_err(sql)?;
    if !known {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS compute_machine_auth (
               machine_id TEXT NOT NULL REFERENCES compute_machines(machine_id) ON DELETE RESTRICT,
               profile TEXT NOT NULL,
               state TEXT NOT NULL,
               reason_code TEXT NOT NULL,
               detail TEXT,
               checked_ms INTEGER NOT NULL,
               PRIMARY KEY(machine_id, profile)
             ) STRICT;",
        ).map_err(sql)?;
    }
    let tx = db.unchecked_transaction().map_err(sql)?;
    for p in providers {
        if !aether_run::agent::profiles().any(|id| id == p.profile.as_str()) {
            return Err(fail("invalid remote agent profile in auth status"));
        }
        let reason = crate::assistant::clean(&p.reason_code, 64);
        let detail = p
            .detail
            .as_deref()
            .map(|d| crate::assistant::clean(d, 300))
            .filter(|d| !d.is_empty());
        let checked_ms = db_integer(p.checked_at_ms)?;
        tx.execute(
            "INSERT INTO compute_machine_auth(machine_id,profile,state,reason_code,detail,checked_ms)
             VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(machine_id,profile) DO UPDATE SET
               state=excluded.state,reason_code=excluded.reason_code,
               detail=excluded.detail,checked_ms=excluded.checked_ms",
            params![machine_id, p.profile, auth_state_str(p.state), reason, detail, checked_ms],
        ).map_err(sql)?;
    }
    tx.commit().map_err(sql)?;
    Ok(())
}

/// Cached per-provider authentication statuses for `machine_id`, ordered by profile.
/// Fails closed to an empty list on legacy registries without `compute_machine_auth`.
pub(super) fn auth_status(db: &Connection, machine_id: &str) -> Result<Vec<CachedAuth>, String> {
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_auth')",
        [], |r| r.get(0),
    ).map_err(sql)?;
    if !known { return Ok(Vec::new()); }
    let mut stmt = db.prepare(
        "SELECT profile,state,reason_code,detail,checked_ms FROM compute_machine_auth
         WHERE machine_id=?1 ORDER BY profile",
    ).map_err(sql)?;
    let rows = stmt.query_map([machine_id], |r| {
        let state_raw: String = r.get(1)?;
        let checked: i64 = r.get(4)?;
        Ok(CachedAuth {
            profile: r.get(0)?,
            state: parse_auth_state(&state_raw),
            reason_code: r.get(2)?,
            detail: r.get(3)?,
            checked_ms: from_db_integer(checked)?,
        })
    }).map_err(sql)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sql)
}

/// Project ids the authenticated host last reported in its pinned probe.
pub(crate) fn projects(db: &Connection, id: &str) -> Result<Vec<String>, String> {
    if get(db,id)?.is_none() { return Err(fail("selected machine does not exist")); }
    let mut stmt=db.prepare("SELECT project_key FROM compute_machine_projects WHERE machine_id=?1 ORDER BY project_key").map_err(sql)?;
    let rows = stmt.query_map([id],|row|row.get(0)).map_err(sql)?;
    rows.collect::<Result<Vec<_>,_>>().map_err(sql)
}

/// Role reported by the last authenticated probe; `None` is deliberately not guessed as build.
pub(crate) fn role(db: &Connection, id: &str) -> Result<Option<Role>, String> {
    if get(db,id)?.is_none() { return Err(fail("selected machine does not exist")); }
    let raw: Option<String> = db.query_row("SELECT role FROM compute_machine_roles WHERE machine_id=?1",[id],|r|r.get(0)).optional().map_err(sql)?;
    Ok(raw.as_deref().and_then(Role::parse))
}

/// Public operator labels only. No tokens, credentials, or session file locations.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AgentProfile {
    pub session_alias: String,
    pub codex_version: String,
    pub model: String,
}

impl AgentProfile {
    pub fn describe(&self, profile: &str) -> String {
        format!("{} · sesión {} · modelo {} · versión {} · red del modelo habilitada",
            aether_run::agent::profile_name(profile).unwrap_or(profile),self.session_alias,self.model,self.codex_version)
    }

    /// The account and model someone authorized. Programs update themselves, so
    /// only a start compares the exact version.
    pub fn same_session(&self, other: &Self) -> bool {
        self.session_alias == other.session_alias && self.model == other.model
    }
}

/// The agents of one account, by the id Aether gives each program.
pub(super) type Agents = std::collections::BTreeMap<String, AgentProfile>;

/// The agents that answered the last probe.
pub(super) fn agents(db: &Connection, id: &str) -> Result<Agents, String> { known_agents(db, id, true) }

/// Also those that answered an earlier probe, so an open run is not lost while its program updates.
pub(super) fn known_agents(db: &Connection, id: &str, only_available: bool) -> Result<Agents, String> {
    let current: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_machine_agents')", [], |r| r.get(0),
    ).map_err(sql)?;
    let query = if current {
        "SELECT profile,session_alias,version,model FROM compute_machine_agents WHERE machine_id=?1 AND available>=?2"
    } else {
        "SELECT 'codex',session_alias,codex_version,model FROM compute_machine_agent_profiles WHERE machine_id=?1 AND ?2>=0"
    };
    let mut stmt = db.prepare(query).map_err(sql)?;
    let rows = stmt.query_map(params![id, only_available], |r| Ok((r.get(0)?,
        AgentProfile { session_alias:r.get(1)?, codex_version:r.get(2)?, model:r.get(3)? }))).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// Record a host-key-authenticated probe. A mismatch is persisted as `blocked` before an error is returned.
pub(crate) fn record_probe(db: &Connection, id: &str, probe: &Probe, now_ms: u64) -> Result<Machine, String> {
    record_verified_probe(db,id,probe,&Agents::new(),None,now_ms)
}

pub(super) fn record_verified_probe(
    db: &Connection, id: &str, probe: &Probe, agents: &Agents,
    expected_revision: Option<u64>, now_ms: u64,
) -> Result<Machine, String> {
    if !agents.is_empty() && probe.role != Some(Role::Agent) { return Err(fail("unexpected agent profile")); }
    valid_tools(&probe.tools)?;
    valid_projects(&probe.projects)?;
    if !valid_state_id(&probe.state_id) || !valid_state_id(&probe.boot_id) {
        return Err(fail("invalid remote state identity"));
    }
    if probe.memory_mib == 0 { return Err(fail("reported memory must be positive")); }
    let memory_mib = db_integer(probe.memory_mib)?;
    let now_ms = db_integer(now_ms)?;
    let (_, observed) = parse_pin(&probe.host_key)?;
    let tx = db.unchecked_transaction().map_err(sql)?;
    let current = get_tx(&tx, id)?.ok_or_else(|| fail("selected machine does not exist"))?;
    if expected_revision.is_some_and(|v| v != current.revision) { return Err(fail("stale probe; review the current machine and probe again")); }
    if current.state == "removed" || current.state == "removing" { return Err(fail("machine is not pairable in its current state")); }
    if observed != current.fingerprint {
        tx.execute("UPDATE compute_machines SET observed_fingerprint=?2,state='blocked',seen_ms=?3,revision=revision+1 WHERE machine_id=?1",
            params![id, observed, now_ms]).map_err(sql)?;
        let machine = get_tx(&tx, id)?.ok_or_else(|| fail("machine entry disappeared"))?;
        tx.commit().map_err(sql)?;
        return Err(format!("host key mismatch; machine {} is blocked at {}", machine.id, observed));
    }
    if current.state == "blocked" { return Err(fail("blocked machine requires explicit pin confirmation")); }
    if current.state_id.as_deref().is_some_and(|id| id != probe.state_id) {
        return Err(fail("denied/state_changed: persistent remote state differs from the pinned machine record"));
    }
    let current_role_raw: Option<String> = tx.query_row("SELECT role FROM compute_machine_roles WHERE machine_id=?1",[id],|r|r.get(0)).optional().map_err(sql)?;
    let current_role = current_role_raw.as_deref().and_then(Role::parse);
    if current_role.is_some() && probe.role.is_some() && current_role != probe.role {
        return Err(fail("machine role changed for this pinned account; use a separate Linux account"));
    }
    if let Some(role) = probe.role {
        let other_role: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM compute_machines m JOIN compute_machine_roles r USING(machine_id)
             WHERE m.username=?1 AND m.fingerprint=?2 AND m.machine_id!=?3 AND r.role!=?4)",
            params![current.user,current.fingerprint,id,role.as_str()], |r| r.get(0)).map_err(sql)?;
        if other_role { return Err(fail("the same pinned SSH account is already paired for the other machine role")); }
    }
    // Never silently carry an authorization to another account/model. The
    // confirmation card uses the machine revision captured before SSH.
    // An added agent or a new version keeps it: every start is confirmed with both.
    let known = known_agents(&tx, id, false)?;
    if agents.iter().any(|(profile, info)| known.get(profile).is_some_and(|old| !old.same_session(info))) {
        tx.execute("UPDATE compute_machine_grants SET agent=0,revision=revision+1,changed_ms=?2
            WHERE machine_id=?1 AND agent=1",params![id,now_ms]).map_err(sql)?;
    }
    tx.execute("UPDATE compute_machine_agents SET available=0 WHERE machine_id=?1", [id]).map_err(sql)?;
    for (profile, info) in agents {
        tx.execute("INSERT INTO compute_machine_agents(machine_id,profile,session_alias,model,version,available)
            VALUES(?1,?2,?3,?4,?5,1) ON CONFLICT(machine_id,profile) DO UPDATE SET session_alias=excluded.session_alias,
            model=excluded.model,version=excluded.version,available=1",
            params![id,profile,info.session_alias,info.model,info.codex_version]).map_err(sql)?;
    }
    let tools = serde_json::to_string(&probe.tools).map_err(|e| e.to_string())?;
    tx.execute("UPDATE compute_machines SET observed_fingerprint=?2,linux=?3,x64=?4,systemd_persistent=?5,
        memory_mib=?6,tools_json=?7,seen_ms=?8,
        state=CASE WHEN state='pairing' AND ?3=1 AND ?4=1 AND ?5=1 THEN 'active' ELSE state END,
        revision=revision+1 WHERE machine_id=?1",
        params![id, observed, probe.linux, probe.x64, probe.systemd_persistent, memory_mib, tools, now_ms]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_roles WHERE machine_id=?1", [id]).map_err(sql)?;
    if let Some(role) = probe.role {
        tx.execute("INSERT INTO compute_machine_roles(machine_id,role) VALUES(?1,?2)", params![id,role.as_str()]).map_err(sql)?;
    }
    tx.execute("DELETE FROM compute_machine_projects WHERE machine_id=?1", [id]).map_err(sql)?;
    for project in &probe.projects {
        tx.execute("INSERT INTO compute_machine_projects(machine_id,project_key) VALUES(?1,?2)", params![id,project]).map_err(sql)?;
    }
    tx.execute("INSERT INTO compute_machine_observations(machine_id,state_id,boot_id) VALUES(?1,?2,?3)
        ON CONFLICT(machine_id) DO UPDATE SET boot_id=excluded.boot_id
        WHERE state_id=excluded.state_id", params![id,probe.state_id,probe.boot_id]).map_err(sql)?;
    // Every answer works it out again from the clock, so the first one of each start stays while they agree:
    // a proposal is bound to it.
    match probe.stops_ms {
        Some(at) => tx.execute("INSERT INTO compute_machine_power(machine_id,boot_id,stops_ms) VALUES(?1,?2,?3)
            ON CONFLICT(machine_id) DO UPDATE SET boot_id=excluded.boot_id,stops_ms=excluded.stops_ms
            WHERE boot_id!=excluded.boot_id OR abs(stops_ms-excluded.stops_ms)>60000",
            params![id, probe.boot_id, db_integer(at)?]),
        None => tx.execute("DELETE FROM compute_machine_power WHERE machine_id=?1", [id]),
    }.map_err(sql)?;
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("machine entry disappeared"))?;
    tx.commit().map_err(sql)?;
    Ok(machine)
}

/// Explicitly replace a blocked host-key pin; the machine returns to pairing and needs a fresh probe.
pub(crate) fn confirm_new_pin(db: &Connection, id: &str, expected_revision: u64,
    new_host_key: &str, now_ms: u64) -> Result<Machine, String> {
    let (key, fingerprint) = parse_pin(new_host_key)?;
    let expected_revision = db_integer(expected_revision)?;
    let now_ms = db_integer(now_ms)?;
    let tx = db.unchecked_transaction().map_err(sql)?;
    let current = get_tx(&tx, id)?.ok_or_else(|| fail("selected machine does not exist"))?;
    if current.revision != expected_revision as u64 { return Err(fail("stale machine revision")); }
    if current.state != "blocked" { return Err(fail("only a blocked machine can receive a replacement pin")); }
    // A changed host identity invalidates every old authorization for this machine.
    tx.execute("DELETE FROM compute_machine_agent_profiles WHERE machine_id=?1", [id]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_agents WHERE machine_id=?1", [id]).map_err(sql)?;
    tx.execute("UPDATE compute_machine_grants SET build=0,agent=0,revision=revision+1,changed_ms=?2 WHERE machine_id=?1",
        params![id, now_ms]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_roles WHERE machine_id=?1", [id]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_projects WHERE machine_id=?1", [id]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_caps WHERE machine_id=?1", [id]).map_err(sql)?;
    tx.execute("DELETE FROM compute_machine_vitals WHERE machine_id=?1", [id]).map_err(sql)?;
    delete_auth_rows(&tx, id)?;
    tx.execute("UPDATE compute_machines SET pinned_host_key=?2,fingerprint=?3,observed_fingerprint=NULL,state='pairing',
        linux=NULL,x64=NULL,systemd_persistent=NULL,memory_mib=NULL,tools_json='[]',seen_ms=?4,revision=revision+1 WHERE machine_id=?1",
        params![id, key, fingerprint, now_ms]).map_err(sql)?;
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("machine entry disappeared"))?;
    tx.commit().map_err(sql)?;
    Ok(machine)
}

fn transition(db: &Connection, id: &str, expected_revision: u64, from: &[&str], to: &str, now_ms: u64) -> Result<Machine, String> {
    let expected_revision = db_integer(expected_revision)?;
    let now_ms = db_integer(now_ms)?;
    let tx = db.unchecked_transaction().map_err(sql)?;
    let current = get_tx(&tx, id)?.ok_or_else(|| fail("selected machine does not exist"))?;
    if current.revision != expected_revision as u64 { return Err(fail("stale machine revision")); }
    if !from.contains(&current.state.as_str()) { return Err(fail(format!("invalid machine state transition: {} -> {to}", current.state))); }
    if matches!(to, "removing" | "removed") {
        let has_runs: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='runs')", [], |r| r.get(0)).map_err(sql)?;
        if has_runs && tx.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE destination=?1 AND state IN ('offered','active','uncertain'))",
            [id], |r| r.get::<_, bool>(0)).map_err(sql)? {
            return Err(fail("esta máquina aún tiene trabajo pendiente de conciliar"));
        }
    }
    if matches!(to, "removing" | "blocked") {
        tx.execute("UPDATE compute_machine_grants SET build=0,agent=0,revision=revision+1,changed_ms=?2 WHERE machine_id=?1",
            params![id,now_ms]).map_err(sql)?;
    }
    tx.execute("UPDATE compute_machines SET state=?2,revision=revision+1 WHERE machine_id=?1", params![id,to]).map_err(sql)?;
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("machine entry disappeared"))?;
    tx.commit().map_err(sql)?;
    Ok(machine)
}

pub(super) fn block_pin(db: &Connection, id: &str, revision: u64, now_ms: u64) -> Result<Machine, String> {
    transition(db, id, revision, &["pairing", "active", "paused"], "blocked", now_ms)
}

pub(crate) fn pause(db: &Connection, id: &str, revision: u64, now_ms: u64) -> Result<Machine, String> {
    transition(db, id, revision, &["active"], "paused", now_ms)
}
pub(crate) fn resume(db: &Connection, id: &str, revision: u64, now_ms: u64) -> Result<Machine, String> {
    transition(db, id, revision, &["paused"], "active", now_ms)
}
pub(crate) fn begin_removal(db: &Connection, id: &str, revision: u64, now_ms: u64) -> Result<Machine, String> {
    transition(db, id, revision, &["pairing", "active", "paused", "blocked"], "removing", now_ms)
}
pub(crate) fn finish_removal(db: &Connection, id: &str, revision: u64, now_ms: u64) -> Result<Machine, String> {
    transition(db, id, revision, &["removing"], "removed", now_ms)
}

/// Explicit per-project role grant/revoke with optimistic revision protection. Absence means denied.
/// New permission rows require expected_revision=0; revocations remain as audit-bearing false rows.
pub(crate) fn set_grant(db: &Connection, id: &str, project: &str, role: Role, allowed: bool,
    expected_revision: u64, now_ms: u64) -> Result<u64, String> {
    update_grant(db, id, project, role, allowed, expected_revision, None, now_ms)
}

pub(super) fn update_grant(db: &Connection, id: &str, project: &str, role: Role, allowed: bool,
    expected_revision: u64, machine_revision: Option<u64>, now_ms: u64) -> Result<u64, String> {
    let expected_revision_i64 = db_integer(expected_revision)?;
    let now_ms = db_integer(now_ms)?;
    if !project_ok(project) { return Err(fail("project key must be 64 lowercase hexadecimal characters")); }
    let tx = db.unchecked_transaction().map_err(sql)?;
    let machine = get_tx(&tx, id)?.ok_or_else(|| fail("selected machine does not exist"))?;
    if machine_revision.is_some_and(|rev| rev != machine.revision) { return Err(fail("stale machine revision")); }
    let current: Option<(i64, i64, i64)> = tx.query_row(
        "SELECT build,agent,revision FROM compute_machine_grants WHERE machine_id=?1 AND project_key=?2",
        params![id, project], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(sql)?;
    let actual_revision = current.as_ref().map_or(0, |row| row.2);
    if actual_revision != expected_revision_i64 { return Err(fail("stale project permission revision")); }
    if allowed && machine.state != "active" { return Err(fail("project access can be granted only to an active machine")); }
    let machine_role: Option<String> = tx.query_row("SELECT role FROM compute_machine_roles WHERE machine_id=?1",[id],|r|r.get(0)).optional().map_err(sql)?;
    if allowed && machine_role.as_deref().and_then(Role::parse) != Some(role) { return Err(fail("machine role is unknown or does not match the requested project role")); }
    if allowed {
        let host_allows_project: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM compute_machine_projects WHERE machine_id=?1 AND project_key=?2)",
            params![id,project], |r| r.get(0)).map_err(sql)?;
        if !host_allows_project { return Err(fail("host probe has not confirmed this project id; configure it manually and probe again")); }
    }
    let (build, agent) = current.map_or((false,false), |(b,a,_)| (b != 0,a != 0));
    let (build, agent) = match role { Role::Build => (allowed, agent), Role::Agent => (build, allowed) };
    if allowed {
        // The same pinned SSH account may ever hold one role globally, not one per alias or project.
        let opposite = match role { Role::Build => "agent", Role::Agent => "build" };
        let opposite_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM compute_machine_role_history h
             WHERE h.username=?1 AND h.fingerprint=?2 AND h.role=?3)
                 OR EXISTS(SELECT 1 FROM compute_machine_roles WHERE machine_id=?4 AND role=?3)",
            params![machine.user, machine.fingerprint, opposite, id], |r| r.get(0)).map_err(sql)?;
        if opposite_exists { return Err(fail("the same pinned SSH account cannot receive both Build and Agent roles")); }
        let role_name = role.as_str();
        tx.execute("INSERT INTO compute_machine_role_history(username,fingerprint,role,first_granted_ms) VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING",
            params![machine.user,machine.fingerprint,role_name,now_ms]).map_err(sql)?;
    }
    let next = expected_revision_i64.checked_add(1).ok_or_else(|| fail("project permission revision exhausted"))?.max(1);
    tx.execute("INSERT INTO compute_machine_grants(machine_id,project_key,build,agent,revision,changed_ms)
        VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(machine_id,project_key) DO UPDATE SET
        build=excluded.build,agent=excluded.agent,revision=excluded.revision,changed_ms=excluded.changed_ms",
        params![id,project,build,agent,next,now_ms]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    u64::try_from(next).map_err(|_| fail("invalid project permission revision"))
}

pub(crate) fn get_grant(db: &Connection, id: &str, project: &str) -> Result<ProjectGrant, String> {
    if !project_ok(project) { return Err(fail("project key must be 64 lowercase hexadecimal characters")); }
    if get(db, id)?.is_none() { return Err(fail("selected machine does not exist")); }
    let value: Option<(i64, i64, i64)> = db.query_row(
        "SELECT build,agent,revision FROM compute_machine_grants WHERE machine_id=?1 AND project_key=?2",
        params![id,project], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(sql)?;
    match value {
        Some((build,agent,revision)) => Ok(ProjectGrant { build: build != 0, agent: agent != 0, revision: from_db_integer(revision).map_err(sql)? }),
        None => Ok(ProjectGrant::default()),
    }
}

/// Every local project ACL, including revoked audit rows, for a machine detail view.
pub(crate) fn grants(db: &Connection, id: &str) -> Result<Vec<(String,ProjectGrant)>, String> {
    if get(db,id)?.is_none() { return Err(fail("selected machine does not exist")); }
    let mut stmt=db.prepare("SELECT project_key,build,agent,revision FROM compute_machine_grants WHERE machine_id=?1 ORDER BY project_key").map_err(sql)?;
    let rows = stmt.query_map([id],|row| {
        let project: String=row.get(0)?;
        let build: i64=row.get(1)?;
        let agent: i64=row.get(2)?;
        let revision: i64=row.get(3)?;
        Ok((project,ProjectGrant { build:build!=0,agent:agent!=0,revision:from_db_integer(revision)? }))
    }).map_err(sql)?;
    rows.collect::<Result<Vec<_>,_>>().map_err(sql)
}

/// Eligible machines only; there is deliberately no local-PC fallback. Unknown or missing facts fail closed.
pub(crate) fn eligible(db: &Connection, project: &str, role: Role, min_memory_mib: u64,
    required_tool: &str) -> Result<Vec<Machine>, String> {
    let min_memory_mib = db_integer(min_memory_mib)?;
    if !project_ok(project) || !tool_ok(required_tool) { return Err(fail("invalid placement requirement")); }
    let role_column = match role { Role::Build => "build", Role::Agent => "agent" };
    let select = select_machine(db)?;
    let mut stmt = db.prepare(&format!("{select} JOIN compute_machine_grants g USING(machine_id)
        JOIN compute_machine_roles mr USING(machine_id)
        JOIN compute_machine_projects p ON p.machine_id=m.machine_id AND p.project_key=g.project_key
        WHERE m.state='active' AND g.project_key=?1 AND g.{role_column}=1 AND mr.role=?3 AND m.linux=1 AND m.x64=1
          AND m.systemd_persistent=1 AND m.memory_mib>=?2 ORDER BY m.machine_id" )).map_err(sql)?;
    let rows = stmt.query_map(params![project,min_memory_mib,role.as_str()], read_machine).map_err(sql)?;
    let mut machines = Vec::new();
    for machine in rows {
        let machine = machine.map_err(sql)?;
        if machine.state_id.as_deref().is_some_and(valid_state_id)
            && machine.tools.iter().any(|tool| tool == required_tool) {
            machines.push(machine);
        }
    }
    Ok(machines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection { let db = Connection::open_in_memory().unwrap(); initialize(&db).unwrap(); db }
    fn key(fill: u8) -> String {
        let mut blob = Vec::new();
        blob.extend_from_slice(&(b"ssh-ed25519".len() as u32).to_be_bytes());
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32u32.to_be_bytes());
        blob.extend(std::iter::repeat(fill).take(32));
        format!("ssh-ed25519 {}", b64_encode(&blob))
    }
    fn probe(host_key: String) -> Probe {
        Probe { host_key, role: Some(Role::Build), projects: (b'a'..=b'f').map(|c| (c as char).to_string().repeat(64)).collect(),
            linux: true, x64: true, systemd_persistent: true, memory_mib: 16384, tools: vec!["cargo".into(), "rustc".into()],
            state_id: "a".repeat(64), boot_id: "b".repeat(64), stops_ms: None }
    }
    fn paired(db: &Connection) -> Machine {
        let key_file = if cfg!(windows) { "C:/lab/compute" } else { "/home/user/.ssh/compute" };
        begin_pairing(db, "lab-1", "linux.example", "builder", 22, MachineTrust::Own, &key(7), Some(key_file), 10).unwrap()
    }

    #[test]
    fn pin_is_a_validated_ed25519_public_key_and_fingerprint_is_sha256() {
        let (canonical, fingerprint) = parse_pin(&key(7)).unwrap();
        assert!(canonical.starts_with("ssh-ed25519 "));
        assert!(fingerprint.starts_with("SHA256:"));
        assert!(!fingerprint.ends_with('='));
        assert!(valid_fingerprint(&fingerprint));
        assert!(!valid_fingerprint(&format!("{fingerprint}=")));
        assert!(!valid_fingerprint(&format!("SHA256:{}B", "A".repeat(42))));
        assert!(parse_pin("ssh-rsa AAAA").is_err());
        assert!(parse_pin("ssh-ed25519 not-base64").is_err());
    }

    #[test]
    fn pairing_rejects_root_and_option_shaped_endpoints() {
        let db = db();
        for name in ["github", "auto", "pc", "local"] {
            assert!(begin_pairing(&db, name, "host.example", "builder", 22, MachineTrust::Own, &key(1), None, 1).is_err());
        }
        assert!(begin_pairing(&db, "rooted", "host.example", "root", 22, MachineTrust::Own, &key(1), None, 1).is_err());
        assert!(begin_pairing(&db, "root-case", "host.example", "Root", 22, MachineTrust::Own, &key(1), None, 1).is_err());
        assert!(begin_pairing(&db, "dash-user", "host.example", "-oProxyCommand=evil", 22, MachineTrust::Own, &key(1), None, 1).is_err());
        assert!(begin_pairing(&db, "dash-host", "-oProxyCommand=evil", "builder", 22, MachineTrust::Own, &key(1), None, 1).is_err());
        assert!(begin_pairing(&db, "wild", "host.example", "builder", 22, MachineTrust::Own, &key(1), Some("/home/user/*.pem"), 1).is_err());
    }

    #[test]
    fn pairing_does_not_grant_projects_and_eligibility_fails_closed_until_explicit_grant() {
        let db = db();
        let machine = paired(&db);
        assert_eq!(machine.state, "pairing");
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 4096, "cargo").unwrap().is_empty());
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        assert_eq!(active.state, "active");
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 4096, "cargo").unwrap().is_empty());
        let revision = set_grant(&db, &active.id, &"a".repeat(64), Role::Build, true, 0, 12).unwrap();
        assert_eq!(eligible(&db, &"a".repeat(64), Role::Build, 8192, "cargo").unwrap().len(), 1);
        assert!(eligible(&db, &"a".repeat(64), Role::Agent, 8192, "cargo").unwrap().is_empty());
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 20000, "cargo").unwrap().is_empty());
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 8192, "codex").unwrap().is_empty());
        assert_eq!(revision, 1);
        assert_eq!(get_grant(&db, &active.id, &"a".repeat(64)).unwrap(), ProjectGrant { build: true, agent: false, revision: 1 });
    }

    #[test]
    fn persistent_state_is_pinned_but_boot_changes_are_observed_without_resetting_acl() {
        let db = db();
        let machine = paired(&db);
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        let project = "a".repeat(64);
        set_grant(&db, &active.id, &project, Role::Build, true, 0, 12).unwrap();

        let mut changed_state = probe(key(7));
        changed_state.state_id = "c".repeat(64);
        assert!(record_probe(&db, &active.id, &changed_state, 13)
            .unwrap_err()
            .contains("denied/state_changed"));
        let pinned = get(&db, &active.id).unwrap().unwrap();
        assert_eq!(pinned.state_id, Some("a".repeat(64)));
        assert_eq!(get_grant(&db, &active.id, &project).unwrap().build, true);

        let mut rebooted = probe(key(7));
        rebooted.boot_id = "d".repeat(64);
        let checked = record_probe(&db, &active.id, &rebooted, 14).unwrap();
        assert_eq!(checked.state_id, Some("a".repeat(64)));
        assert_eq!(checked.boot_id, Some("d".repeat(64)));
        assert_eq!(get_grant(&db, &active.id, &project).unwrap().build, true);
    }

    #[test]
    fn read_only_legacy_machine_schema_without_observations_remains_readable() {
        let db = db();
        let machine = paired(&db);
        let project = "a".repeat(64);
        record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        set_grant(&db, &machine.id, &project, Role::Build, true, 0, 12).unwrap();
        let choices = eligible(&db, &project, Role::Build, 1, "cargo").unwrap();
        assert_eq!(choices[0].state_id, Some("a".repeat(64)));
        db.execute("DROP TABLE compute_machine_observations", []).unwrap();
        assert!(eligible(&db, &project, Role::Build, 1, "cargo").unwrap().is_empty());
        let loaded = get(&db, &machine.id).unwrap().unwrap();
        assert_eq!(loaded.state_id, None);
        assert_eq!(loaded.boot_id, None);
        assert_eq!(list(&db).unwrap().len(), 1);
    }

    #[test]
    fn missing_probe_role_stays_unavailable_and_cannot_be_granted_as_build() {
        let db=db();
        let machine=paired(&db);
        let mut reported=probe(key(7)); reported.role=None;
        let active=record_probe(&db,&machine.id,&reported,11).unwrap();
        assert_eq!(role(&db,&active.id).unwrap(),None);
        assert!(set_grant(&db,&active.id,&"a".repeat(64),Role::Build,true,0,12).unwrap_err().contains("role is unknown"));
        assert!(eligible(&db,&"a".repeat(64),Role::Build,1,"cargo").unwrap().is_empty());
    }

    #[test]
    fn probe_allowlist_is_stored_and_a_project_not_enabled_on_the_host_cannot_be_granted() {
        let db=db();
        let machine=paired(&db);
        let mut reported=probe(key(7)); reported.projects=vec!["a".repeat(64)];
        let active=record_probe(&db,&machine.id,&reported,11).unwrap();
        assert_eq!(projects(&db,&active.id).unwrap(),vec!["a".repeat(64)]);
        assert!(set_grant(&db,&active.id,&"b".repeat(64),Role::Build,true,0,12).unwrap_err().contains("not confirmed"));
        assert!(set_grant(&db,&active.id,&"a".repeat(64),Role::Build,true,0,13).is_ok());
        reported.projects = vec!["b".repeat(64)];
        record_probe(&db, &active.id, &reported, 14).unwrap();
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 1, "cargo").unwrap().is_empty());
    }

    #[test]
    fn authenticated_probe_role_is_pinned_and_same_account_alias_cannot_claim_agent() {
        let db=db();
        let first=paired(&db);
        let active=record_probe(&db,&first.id,&probe(key(7)),11).unwrap();
        assert_eq!(role(&db,&active.id).unwrap(),Some(Role::Build));
        let mut changed=probe(key(7)); changed.role=Some(Role::Agent);
        assert!(record_probe(&db,&active.id,&changed,12).unwrap_err().contains("role changed"));
        let alias=begin_pairing(&db,"lab-2","other.example","builder",2222,MachineTrust::Own,&key(7),None,13).unwrap();
        assert!(record_probe(&db,&alias.id,&changed,14).unwrap_err().contains("already paired for the other"));
        assert_eq!(role(&db,&alias.id).unwrap(),None);
    }

    #[test]
    fn project_placement_excludes_non_linux_and_non_x64_accounts() {
        for (linux, x64) in [(false, true), (true, false)] {
            let db = db();
            let machine = paired(&db);
            let mut reported = probe(key(7));
            reported.linux = linux;
            reported.x64 = x64;
            let active = record_probe(&db, &machine.id, &reported, 11).unwrap();
            assert_eq!(active.state, "pairing");
            assert!(set_grant(&db, &active.id, &"c".repeat(64), Role::Build, true, 0, 12).is_err());
            assert!(eligible(&db, &"c".repeat(64), Role::Build, 1, "cargo").unwrap().is_empty());
        }
    }

    #[test]
    fn missing_systemd_persistence_keeps_pairing_and_records_the_negative_fact() {
        let db = db();
        let machine = paired(&db);
        let mut reported = probe(key(7));
        reported.systemd_persistent = false;
        let checked = record_probe(&db, &machine.id, &reported, 11).unwrap();
        assert_eq!(checked.state, "pairing");
        assert_eq!(checked.systemd_persistent, Some(false));
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 1, "cargo").unwrap().is_empty());
    }

    #[test]
    fn changed_host_key_blocks_and_requires_explicit_new_pin_then_reprobe() {
        let db = db();
        let machine = paired(&db);
        let mismatch = record_probe(&db, &machine.id, &probe(key(8)), 11).unwrap_err();
        assert!(mismatch.contains("blocked"));
        let blocked = get(&db, &machine.id).unwrap().unwrap();
        assert_eq!(blocked.state, "blocked");
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 1, "cargo").unwrap().is_empty());
        let pairing = confirm_new_pin(&db, &machine.id, blocked.revision, &key(8), 12).unwrap();
        assert_eq!(pairing.state, "pairing");
        assert_eq!(record_probe(&db, &machine.id, &probe(key(8)), 13).unwrap().state, "active");
    }

    #[test]
    fn changing_pin_revokes_old_permissions_and_bumps_the_acl_revision() {
        let db = db();
        let machine = paired(&db);
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        let project = "d".repeat(64);
        set_grant(&db, &active.id, &project, Role::Build, true, 0, 12).unwrap();
        let mismatch = record_probe(&db, &machine.id, &probe(key(8)), 13).unwrap_err();
        assert!(mismatch.contains("blocked"));
        let blocked = get(&db, &machine.id).unwrap().unwrap();
        confirm_new_pin(&db, &machine.id, blocked.revision, &key(8), 14).unwrap();
        assert_eq!(get_grant(&db, &machine.id, &project).unwrap(), ProjectGrant { build: false, agent: false, revision: 2 });
        record_probe(&db, &machine.id, &probe(key(8)), 15).unwrap();
        assert!(set_grant(&db, &machine.id, &project, Role::Agent, true, 2, 16).is_err());
        assert!(set_grant(&db, &machine.id, &project, Role::Build, true, 1, 15).unwrap_err().contains("stale"));
    }

    #[test]
    fn aliases_and_projects_cannot_split_build_and_agent_roles_for_one_account() {
        let db = db();
        let first = paired(&db);
        let active = record_probe(&db, &first.id, &probe(key(7)), 11).unwrap();
        let p1 = "e".repeat(64);
        let p2 = "f".repeat(64);
        let rev = set_grant(&db, &active.id, &p1, Role::Build, true, 0, 12).unwrap();
        set_grant(&db, &active.id, &p1, Role::Build, false, rev, 13).unwrap();
        let alias = begin_pairing(&db, "lab-2", "other.example", "builder", 2222, MachineTrust::Own, &key(7), None, 14).unwrap();
        let alias = record_probe(&db, &alias.id, &probe(key(7)), 15).unwrap();
        assert!(set_grant(&db, &alias.id, &p2, Role::Agent, true, 0, 16).unwrap_err().contains("role is unknown"));
        assert_eq!(get_grant(&db, &alias.id, &p2).unwrap(), ProjectGrant::default());
        // A role change on this pinned account is not a legitimate way around prior grants.
        db.execute("UPDATE compute_machine_roles SET role='agent' WHERE machine_id=?1", [&alias.id]).unwrap();
        assert!(set_grant(&db, &alias.id, &p2, Role::Agent, true, 0, 17).unwrap_err().contains("cannot receive both"));
    }

    #[test]
    fn stale_grants_cannot_overwrite_and_revocation_keeps_a_deny_record() {
        let db = db();
        let machine = paired(&db);
        let mut reported=probe(key(7)); reported.role=Some(Role::Agent);
        let active = record_probe(&db, &machine.id, &reported, 11).unwrap();
        let project = "b".repeat(64);
        assert_eq!(set_grant(&db, &active.id, &project, Role::Agent, true, 0, 12).unwrap(), 1);
        assert!(set_grant(&db, &active.id, &project, Role::Build, true, 0, 13).unwrap_err().contains("stale"));
        assert_eq!(set_grant(&db, &active.id, &project, Role::Agent, false, 1, 14).unwrap(), 2);
        assert!(eligible(&db, &project, Role::Agent, 1, "cargo").unwrap().is_empty());
        let rows: i64 = db.query_row("SELECT COUNT(*) FROM compute_machine_grants", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn pause_and_removal_are_explicit_state_changes_and_keep_records() {
        let db = db();
        let machine = paired(&db);
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        let paused = pause(&db, &machine.id, active.revision, 12).unwrap();
        assert!(eligible(&db, &"a".repeat(64), Role::Build, 1, "cargo").unwrap().is_empty());
        let active = resume(&db, &machine.id, paused.revision, 13).unwrap();
        let removing = begin_removal(&db, &machine.id, active.revision, 14).unwrap();
        let removed = finish_removal(&db, &machine.id, removing.revision, 15).unwrap();
        assert_eq!(removed.state, "removed");
        assert!(get(&db, &machine.id).unwrap().is_some());
    }

    #[test]
    fn machine_caps_persist_dedup_and_clear_on_pin_replacement() {
        let db = db();
        let machine = paired(&db);
        assert!(!has_cap(&db, &machine.id, aether_run::BUILD_QUEUE_CAPABILITY).unwrap());
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();
        record_caps(&db, &active.id, &["hello".into(), aether_run::BUILD_QUEUE_CAPABILITY.into(), "hello".into()]).unwrap();
        assert!(has_cap(&db, &active.id, aether_run::BUILD_QUEUE_CAPABILITY).unwrap());
        assert_eq!(caps(&db, &active.id).unwrap(), vec!["build_queue", "hello"]);
        let blocked = block_pin(&db, &active.id, active.revision, 12).unwrap();
        confirm_new_pin(&db, &active.id, blocked.revision, &key(8), 13).unwrap();
        assert!(!has_cap(&db, &active.id, aether_run::BUILD_QUEUE_CAPABILITY).unwrap());
    }

    #[test]
    fn machine_auth_status_persists_redacts_updates_and_clears_on_pin_replacement() {
        use aether_run::auth::{AuthProviderStatus, AuthState};
        let db = db();
        let machine = paired(&db);
        assert!(auth_status(&db, &machine.id).unwrap().is_empty());
        let active = record_probe(&db, &machine.id, &probe(key(7)), 11).unwrap();

        let status = vec![
            AuthProviderStatus {
                profile: "agy".into(),
                configured: true,
                installed: true,
                version: Some("1.0".into()),
                model: Some("gemini-4-neon-high".into()),
                session_alias: Some("vm".into()),
                contained: true,
                state: AuthState::NeedsLogin,
                reason_code: "not_logged_in".into(),
                detail: Some(concat!("failed with ya29.", "a0AfH6SMC9x8y7z6w5v4u3t2s1r0q").into()),
                supports_guided_login: true,
                checked_at_ms: 100,
            },
            AuthProviderStatus {
                profile: "claude".into(),
                configured: true,
                installed: true,
                version: Some("2.0".into()),
                model: Some("opus".into()),
                session_alias: Some("vm".into()),
                contained: false,
                state: AuthState::Ready,
                reason_code: "ok".into(),
                detail: None,
                supports_guided_login: true,
                checked_at_ms: 100,
            },
        ];
        record_auth_status(&db, &active.id, &status).unwrap();
        let rows = auth_status(&db, &active.id).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].profile, "agy");
        assert_eq!(rows[0].state, AuthState::NeedsLogin);
        assert!(rows[0].detail.as_deref().unwrap().contains("[redacted]"));
        assert!(!rows[0].detail.as_deref().unwrap().contains("AfH6SMC"));
        assert_eq!(rows[1].profile, "claude");
        assert_eq!(rows[1].state, AuthState::Ready);

        // Updating one provider keeps the other and bumps its cached state.
        let updated = vec![AuthProviderStatus {
            state: AuthState::Ready,
            reason_code: "verified".into(),
            detail: None,
            checked_at_ms: 200,
            ..status[0].clone()
        }];
        record_auth_status(&db, &active.id, &updated).unwrap();
        let rows = auth_status(&db, &active.id).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].state, AuthState::Ready);
        assert_eq!(rows[0].checked_ms, 200);

        // Unknown profile is rejected.
        let bad = vec![AuthProviderStatus { profile: "evil".into(), ..status[0].clone() }];
        assert!(record_auth_status(&db, &active.id, &bad).is_err());

        // Pin replacement wipes cached auth rows.
        let blocked = block_pin(&db, &active.id, active.revision, 12).unwrap();
        confirm_new_pin(&db, &active.id, blocked.revision, &key(8), 13).unwrap();
        assert!(auth_status(&db, &active.id).unwrap().is_empty());

        // Legacy DB without table fails closed to empty.
        db.execute("DROP TABLE compute_machine_auth", []).unwrap();
        assert!(auth_status(&db, &active.id).unwrap().is_empty());
    }
}
