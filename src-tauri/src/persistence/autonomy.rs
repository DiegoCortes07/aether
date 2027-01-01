//! Granular autonomy (C1): named presets, per-project overrides beneath the global master switch, and the emergency
//! stop. Every effective change is audited in the same transaction as the write: no log, no change.
//!
//! Only the switches below can be automated. Actions that need «AUTORIZO PELIGRO» (pushes, publishing, public repos,
//! deleting agents, adding roots, irreversible deletes) are not switches at all, so no preset or flag can reach them.
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{AutonomySettings, Memory};

pub const INVALID_PROJECT: &str = "la carpeta del proyecto debe ser una ruta absoluta local (sin rutas de red ni «..»)";
pub const UNKNOWN_FLAG: &str = "bandera desconocida: usa enabled, auto_spawn, auto_kill, auto_create, edits o auto_verify";
pub const TOO_MANY: &str = "ya hay demasiados proyectos con autonomía propia; usa /autonomy stop para empezar de cero";
const UNAVAILABLE: &str = "la memoria de Aether no está disponible para guardar la autonomía";
/// Projects with their own autonomy at once; changing an existing one is always allowed.
pub const MAX_OVERRIDES: usize = 200;
const MAX_PROJECT_CHARS: usize = 512;

/// The switches `/autonomy set` may move, in the order they are shown.
pub const FLAGS: [&str; 6] = ["enabled", "auto_spawn", "auto_kill", "auto_create", "edits", "auto_verify"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset { Strict, Dev, Custom }

impl Preset {
    /// A preset the user can apply; `custom` is what individual switches make, never applied by name.
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_lowercase().as_str() { "strict" => Some(Self::Strict), "dev" => Some(Self::Dev), _ => None }
    }

    pub fn name(self) -> &'static str {
        match self { Self::Strict => "strict", Self::Dev => "dev", Self::Custom => "custom" }
    }

    /// The switches of a preset. `custom` has none of its own and reads as strict.
    pub fn flags(self) -> AutonomySettings {
        match self {
            Self::Dev => AutonomySettings { enabled: true, auto_create: true, auto_spawn: true, edits: true, ..Default::default() },
            Self::Strict | Self::Custom => AutonomySettings::default(),
        }
    }

    /// Which preset a set of switches is: strict when nothing is effectively on, dev when exactly dev's, else custom.
    pub fn of(s: AutonomySettings) -> Self {
        let s = s.effective();
        if s == AutonomySettings::default() { Self::Strict } else if s == Self::Dev.flags() { Self::Dev } else { Self::Custom }
    }
}

/// Moves one named switch. Unknown words (including dangerous actions, which are never switches) change nothing.
pub fn set_flag(s: &mut AutonomySettings, flag: &str, on: bool) -> Result<(), String> {
    let slot = match flag.trim().to_lowercase().as_str() {
        "enabled" => &mut s.enabled,
        "auto_spawn" => &mut s.auto_spawn,
        "auto_kill" => &mut s.auto_kill,
        "auto_create" => &mut s.auto_create,
        "edits" => &mut s.edits,
        "auto_verify" => &mut s.auto_verify,
        _ => return Err(UNKNOWN_FLAG.to_owned()),
    };
    *slot = on;
    Ok(())
}

/// One project's own autonomy as stored; `project` is the `norm`-alized folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAutonomy {
    pub project: String,
    pub profile: Preset,
    pub flags: AutonomySettings,
    pub updated_ms: u64,
}

/// Where a change applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope { Global, Project(String) }

/// What is really allowed for a project: nothing while the global master switch is off, whatever the project says;
/// otherwise the project's own switches when it has them, else the global ones.
pub fn effective_autonomy_for(global: AutonomySettings, project: Option<&ProjectAutonomy>) -> AutonomySettings {
    if !global.enabled { return AutonomySettings::default(); }
    match project { Some(p) => p.flags.effective(), None => global }
}

/// Absolute drive or rooted path, bounded and single-line; UNC, device, `..` and bare roots are refused.
fn project_key(project: &str) -> Result<String, String> {
    let slashed = project.trim().replace('\\', "/");
    let b = slashed.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let absolute = if slashed.starts_with("//") { false } else if slashed.starts_with('/') { true } else { drive && b.get(2) == Some(&b'/') };
    let rest = if drive { &slashed[2..] } else { &slashed[..] };
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    if !absolute || segments.is_empty() || segments.iter().any(|s| *s == "." || *s == "..")
        || project.chars().count() > MAX_PROJECT_CHARS || project.chars().any(|c| c.is_control()) {
        return Err(INVALID_PROJECT.to_owned());
    }
    // Doubled slashes collapse, so `C:\work\\proj` and `C:\work\proj` are one project.
    let prefix = if drive { &slashed[..2] } else { "" };
    Ok(crate::assistant::norm(&format!("{prefix}/{}", segments.join("/"))))
}

/// A queried folder spelled the way keys are: slashes collapsed and `.`/`..` resolved lexically, so
/// `C:\work\proj\..\other` is not beneath `C:\work\proj`. `None` when `..` climbs above the root.
fn folder_spelling(folder: &str) -> Option<String> {
    let slashed = folder.trim().replace('\\', "/");
    let b = slashed.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let (prefix, rest) = if drive { slashed.split_at(2) } else { ("", &slashed[..]) };
    let mut parts: Vec<&str> = Vec::new();
    for segment in rest.split('/') {
        match segment {
            "" | "." => {}
            ".." => { parts.pop()?; }
            s => parts.push(s),
        }
    }
    Some(crate::assistant::norm(&format!("{prefix}/{}", parts.join("/"))))
}

/// Whether `folder` is `key` or lies beneath it (both `norm`-alized).
fn covers(key: &str, folder: &str) -> bool {
    folder == key || folder.strip_prefix(key).is_some_and(|rest| rest.starts_with('/'))
}

fn row_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectAutonomy> {
    let flags_json: String = r.get(2)?;
    // A damaged value fails closed: the project reads as strict, never as whatever survived.
    let (profile, flags) = match serde_json::from_str::<AutonomySettings>(&flags_json) {
        Ok(flags) => (Preset::of(flags), flags),
        Err(_) => (Preset::Strict, AutonomySettings::default()),
    };
    Ok(ProjectAutonomy { project: r.get(0)?, profile, flags, updated_ms: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0) })
}

const COLUMNS: &str = "project_key, profile, flags_json, updated_ms";
const SELECT_OVERRIDES: &str =
    "SELECT project_key, profile, flags_json, updated_ms FROM project_autonomy_overrides ORDER BY project_key LIMIT ?1";

#[derive(Default)]
pub(super) struct AutonomyCache {
    generation: Option<(i64, i64)>,
    global: Option<AutonomySettings>,
    overrides: Option<Vec<ProjectAutonomy>>,
    #[cfg(test)]
    db_loads: u64,
}

impl AutonomyCache {
    fn sync_generation(&mut self, generation: (i64, i64)) {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.global = None;
            self.overrides = None;
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.generation = None;
        self.global = None;
        self.overrides = None;
    }
}

/// The global switches as `Memory::settings` reads them, inside an open transaction or connection.
fn global_in(conn: &Connection) -> AutonomySettings {
    conn.prepare_cached("SELECT value FROM jarvis_settings WHERE key = 'autonomy'")
        .ok()
        .and_then(|mut stmt| stmt.query_row([], |r| r.get::<_, String>(0)).optional().ok().flatten())
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

/// What the chat goes by: the saved switches or, while none was ever saved, its first-use default. An unreadable row is
/// a saved one.
fn of_the_chat(conn: &Connection, global: AutonomySettings) -> AutonomySettings {
    let missing = !global.enabled && conn.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM jarvis_settings WHERE key = 'autonomy')", [], |row| row.get::<_, bool>(0)
    ).unwrap_or(false);
    if missing { AutonomySettings { enabled: true, edits: true, ..Default::default() } } else { global }
}

impl Memory {
    pub(super) fn autonomy_cache_invalidate(&self) {
        self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner()).invalidate();
    }

    #[cfg(test)]
    pub(super) fn autonomy_db_loads(&self) -> u64 {
        self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner()).db_loads
    }

    pub(super) fn global_autonomy_in(&self, conn: &Connection) -> Result<AutonomySettings, String> {
        let generation = super::db_generation(conn).map_err(|_| UNAVAILABLE.to_owned())?;
        self.global_autonomy_at(conn, generation)
    }

    fn global_autonomy_at(&self, conn: &Connection, generation: (i64, i64)) -> Result<AutonomySettings, String> {
        {
            let mut cache = self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.sync_generation(generation);
            if let Some(global) = cache.global {
                return Ok(global);
            }
        }
        let global = global_in(conn);
        let mut cache = self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.sync_generation(generation);
        cache.global = Some(global);
        #[cfg(test)]
        { cache.db_loads += 1; }
        Ok(global)
    }

    fn with_overrides_at<T>(&self, conn: &Connection, generation: (i64, i64), f: impl FnOnce(&[ProjectAutonomy]) -> T) -> Result<T, String> {
        {
            let mut cache = self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.sync_generation(generation);
            if let Some(overrides) = cache.overrides.as_deref() {
                return Ok(f(overrides));
            }
        }
        let loaded = {
            let mut stmt = conn.prepare_cached(SELECT_OVERRIDES).map_err(|_| UNAVAILABLE.to_owned())?;
            let rows = stmt.query_map(params![MAX_OVERRIDES as i64], row_from).map_err(|_| UNAVAILABLE.to_owned())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())?
        };
        let result = f(&loaded);
        let mut cache = self.autonomy_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.sync_generation(generation);
        cache.overrides = Some(loaded);
        #[cfg(test)]
        { cache.db_loads += 1; }
        Ok(result)
    }

    /// The project's own autonomy, by exact folder (spelling-insensitive).
    pub fn autonomy_override(&self, project: &str) -> Result<Option<ProjectAutonomy>, String> {
        let key = crate::assistant::norm(project.trim());
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let generation = super::db_generation(&conn).map_err(|_| UNAVAILABLE.to_owned())?;
        let (hit, at_cap) = self.with_overrides_at(&conn, generation, |overrides| {
            (overrides.iter().find(|p| p.project == key).cloned(), overrides.len() >= MAX_OVERRIDES)
        })?;
        if hit.is_some() || !at_cap {
            return Ok(hit);
        }
        conn.query_row(&format!("SELECT {COLUMNS} FROM project_autonomy_overrides WHERE project_key = ?1"), params![key], row_from)
            .optional().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The override that governs `folder`: the one of the folder itself or of its closest ancestor.
    pub fn autonomy_override_for(&self, folder: &str) -> Result<Option<ProjectAutonomy>, String> {
        let folder = folder_spelling(folder).ok_or_else(|| INVALID_PROJECT.to_owned())?;
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let generation = super::db_generation(&conn).map_err(|_| UNAVAILABLE.to_owned())?;
        self.with_overrides_at(&conn, generation, |overrides| {
            overrides.iter().filter(|p| covers(&p.project, &folder)).max_by_key(|p| p.project.len()).cloned()
        })
    }

    /// Every project with its own autonomy, sorted by folder.
    pub fn autonomy_overrides(&self) -> Result<Vec<ProjectAutonomy>, String> {
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let generation = super::db_generation(&conn).map_err(|_| UNAVAILABLE.to_owned())?;
        self.with_overrides_at(&conn, generation, |overrides| overrides.to_vec())
    }

    /// Keep interactive file/terminal access independent from unattended
    /// automation. Only a *missing* preference gets the first-run default.
    /// A saved "off", an unreadable row, and an unavailable DB all stay off.
    pub(crate) fn local_chat_edits(&self, folder: Option<&str>) -> bool {
        self.chat_autonomy(folder).edits
    }

    /// `effective_autonomy_for` as the local chat reads it, with its first-use default.
    pub(crate) fn chat_autonomy(&self, folder: Option<&str>) -> AutonomySettings {
        self.autonomy_for(folder, true)
    }

    /// The global switches the local chat starts from: what a change of one of them keeps of the others.
    pub(crate) fn chat_settings(&self) -> AutonomySettings {
        let Ok(conn) = self.conn.lock() else { return AutonomySettings::default() };
        let Ok(generation) = super::db_generation(&conn) else { return AutonomySettings::default() };
        self.global_autonomy_at(&conn, generation).map(|global| of_the_chat(&conn, global)).unwrap_or_default()
    }

    /// What is really allowed in `folder` (global when `None`). Fails closed: an unreadable override means all off.
    pub fn effective_autonomy_for(&self, folder: Option<&str>) -> AutonomySettings {
        self.autonomy_for(folder, false)
    }

    fn autonomy_for(&self, folder: Option<&str>, interactive: bool) -> AutonomySettings {
        let Ok(conn) = self.conn.lock() else { return AutonomySettings::default() };
        let Ok(generation) = super::db_generation(&conn) else { return AutonomySettings::default() };
        let Ok(mut global) = self.global_autonomy_at(&conn, generation) else { return AutonomySettings::default() };
        if interactive { global = of_the_chat(&conn, global); }
        if !global.enabled { return AutonomySettings::default(); }
        match folder {
            None => effective_autonomy_for(global, None),
            Some(folder) => {
                let Some(folder) = folder_spelling(folder) else { return AutonomySettings::default() };
                self.with_overrides_at(&conn, generation, |overrides| {
                    let project = overrides.iter().filter(|p| covers(&p.project, &folder)).max_by_key(|p| p.project.len());
                    effective_autonomy_for(global, project)
                }).unwrap_or_default()
            }
        }
    }

    /// Saves the switches of `scope`, auditing where it came from and what it was before and after, in one step.
    pub fn set_autonomy(&self, scope: &Scope, after: AutonomySettings, origin: &str, now: u64) -> Result<(), String> {
        let key = match scope { Scope::Global => None, Scope::Project(p) => Some(project_key(p)?) };
        let unavailable = |_| UNAVAILABLE.to_owned();
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(unavailable)?;
        let global_before = global_in(&tx);
        let after_json = serde_json::to_string(&after).map_err(|e| e.to_string())?;
        let payload = match &key {
            None => serde_json::json!({ "scope": "global", "origin": origin, "before": global_before, "after": after }),
            Some(key) => {
                let before = tx.query_row(&format!("SELECT {COLUMNS} FROM project_autonomy_overrides WHERE project_key = ?1"), params![key], row_from)
                    .optional().map_err(unavailable)?;
                if before.is_none() {
                    let count: i64 = tx.query_row("SELECT COUNT(*) FROM project_autonomy_overrides", [], |r| r.get(0)).map_err(unavailable)?;
                    if usize::try_from(count).map_or(true, |n| n >= MAX_OVERRIDES) { return Err(TOO_MANY.to_owned()); }
                }
                serde_json::json!({ "scope": "project", "project": key, "origin": origin, "before": before.map(|b| b.flags), "after": after })
            }
        };
        // Audit first: if the log cannot be written the transaction is dropped and nothing changes.
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'autonomy_settings',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, payload.to_string()],
        ).map_err(unavailable)?;
        match &key {
            None => tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('autonomy', ?1)", [&after_json]).map_err(unavailable)?,
            Some(key) => tx.execute(
                "INSERT INTO project_autonomy_overrides (project_key, profile, flags_json, updated_ms) VALUES (?1,?2,?3,?4) \
                 ON CONFLICT(project_key) DO UPDATE SET profile=excluded.profile, flags_json=excluded.flags_json, updated_ms=excluded.updated_ms",
                params![key, Preset::of(after).name(), after_json, now as i64],
            ).map_err(unavailable)?,
        };
        tx.commit().map_err(unavailable)?;
        self.autonomy_cache_invalidate();
        Ok(())
    }

    /// The emergency brake: closes the global master switch and drops every project override, in one audited step,
    /// with no confirmation. The other global switches are kept so turning the master back on restores them. Returns
    /// how many overrides were cleared.
    pub fn autonomy_emergency_stop(&self, now: u64) -> Result<usize, String> {
        let unavailable = |_| UNAVAILABLE.to_owned();
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(unavailable)?;
        // Read inside the transaction, so a concurrent change is neither lost nor misreported as the before.
        let before = global_in(&tx);
        let after = AutonomySettings { enabled: false, ..before };
        let after_json = serde_json::to_string(&after).map_err(|e| e.to_string())?;
        let cleared: i64 = tx.query_row("SELECT COUNT(*) FROM project_autonomy_overrides", [], |r| r.get(0)).map_err(unavailable)?;
        let payload = serde_json::json!({ "scope": "stop", "origin": "/autonomy stop", "before": before, "after": after, "overridesCleared": cleared });
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'autonomy_settings',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, payload.to_string()],
        ).map_err(unavailable)?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('autonomy', ?1)", [&after_json]).map_err(unavailable)?;
        tx.execute("DELETE FROM project_autonomy_overrides", []).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        self.autonomy_cache_invalidate();
        Ok(usize::try_from(cleared).unwrap_or(0))
    }
}
