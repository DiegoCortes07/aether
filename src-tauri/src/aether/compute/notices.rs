use super::store::{Phase, Record, Store};
use aether_run::agent::{profile_name, recipe_profile};
use rusqlite::{params, Connection, OptionalExtension};

const PAGE_SIZE: i64 = 20;
const NOTICE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS compute_notices (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL CHECK(length(project_id)=64),
    run_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision>0),
    recipe TEXT NOT NULL CHECK(recipe IN ('full','release','codex-agent','source-pack')),
    kind TEXT NOT NULL CHECK(kind IN ('uncertain','quota','passed','failed','cancelled','refused','incomplete')),
    at_ms INTEGER NOT NULL CHECK(at_ms>=0),
    UNIQUE(project_id,run_id,revision)
) STRICT;
CREATE INDEX IF NOT EXISTS compute_notices_project_seq ON compute_notices(project_id,seq);
CREATE TABLE IF NOT EXISTS compute_notice_cursors (
    scope TEXT PRIMARY KEY,
    seen_seq INTEGER NOT NULL CHECK(seen_seq>=0)
) STRICT;
";

fn sql(_: rusqlite::Error) -> String {
    "no se pudo acceder a los avisos de Compute".into()
}

fn db_integer(value: u64) -> Result<i64, String> {
    i64::try_from(value).map_err(|_| "valor de aviso fuera del rango del registro".into())
}

use super::machines::project_ok;

fn recipe_key(recipe: &str) -> Option<&'static str> {
    match recipe {
        "full" => Some("full"),
        "release" | aether_run::windows_release::RECIPE => Some("release"),
        "source-pack" => Some("source-pack"),
        // The table of an earlier Aether only accepts this name, so it means any agent here.
        // The list reads the exact one from the run.
        _ if recipe_profile(recipe).is_some() => Some("codex-agent"),
        _ => None,
    }
}

fn notice_kind(old_phase: &str, phase: &str, outcome: Option<&str>) -> Option<&'static str> {
    match (old_phase, phase, outcome) {
        ("uncertain", "uncertain", _) => None,
        (_, "uncertain", _) => Some("uncertain"),
        (_, "ended", Some("passed")) => Some("passed"),
        (_, "ended", Some("failed")) => Some("failed"),
        (_, "ended", Some("cancelled")) => Some("cancelled"),
        (_, "ended", Some("refused")) => Some("refused"),
        (_, "ended", Some("incomplete")) => Some("incomplete"),
        // Quota-held and unknown outcomes are not presented as completed work.
        _ => None,
    }
}

fn quota_receipt(receipt: &serde_json::Value) -> bool {
    receipt.get("state").and_then(serde_json::Value::as_str) == Some("waiting")
        && receipt.get("reason").and_then(serde_json::Value::as_str) == Some("quota")
}

fn quota_transition(recipe: &str, old_phase: &str, phase: &str,
    old_receipt: Option<&serde_json::Value>, receipt: Option<&str>) -> bool {
    if recipe_profile(recipe).is_none() || phase != "active" { return false; }
    let Some(receipt) = receipt.and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok()) else {
        return false;
    };
    quota_receipt(&receipt)
        && !(old_phase == "active" && old_receipt.is_some_and(quota_receipt))
}

fn record_typed(db: &Connection, project: &str, run_id: &str, revision: u64,
    recipe: &str, old_phase: &str, phase: &str, outcome: Option<&str>,
    old_receipt: Option<&serde_json::Value>, receipt: Option<&str>, at: u64) -> Result<(), String> {
    let kind = if quota_transition(recipe, old_phase, phase, old_receipt, receipt) {
        Some("quota")
    } else {
        notice_kind(old_phase, phase, outcome)
    };
    let Some(kind) = kind else { return Ok(()); };
    if !project_ok(project) || run_id.is_empty() || run_id.len() > 64
        || !run_id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-') {
        return Err("identidad de aviso inválida".into());
    }
    let Some(recipe) = recipe_key(recipe) else { return Ok(()) };
    let revision = db_integer(revision)?;
    let at = db_integer(at)?;
    db.execute_batch(NOTICE_SCHEMA).map_err(sql)?;
    db.execute(
        "INSERT INTO compute_notices(project_id,run_id,revision,recipe,kind,at_ms)
         SELECT ?1,?2,?3,?4,?5,?6 WHERE NOT EXISTS (
             SELECT 1 FROM compute_notices WHERE project_id=?1 AND run_id=?2 AND revision=?3
         )",
        params![project, run_id, revision, recipe, kind, at],
    ).map_err(sql)?;
    Ok(())
}

/// Persist only a small allowlisted fact in the same IMMEDIATE transaction as its run transition.
pub(super) fn record(tx: &Connection, old: &Record, phase: &str, outcome: Option<&str>,
    receipt: Option<&str>, now: u64) -> Result<(), String> {
    let old_phase = match old.phase {
        Phase::Proposed => "proposed",
        Phase::Offered => "offered",
        Phase::Active => "active",
        Phase::Uncertain => "uncertain",
        Phase::Ended => "ended",
    };
    let recipe = old.plan.run.recipe.name.as_str();
    let run = &old.plan.run;
    // Compute revisions are u64; the observation being recorded is the next revision.
    let revision = old.revision.checked_add(1).ok_or("revisión de aviso fuera de rango")?;
    record_typed(tx, &run.project, &run.id, revision, recipe, old_phase, phase,
        outcome,
        old.receipt.as_ref(), receipt, now)
}

fn table_exists(db: &Connection) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_notices')",
        [],
        |row| row.get(0),
    ).map_err(sql)
}

fn cursor(db: &Connection, scope: &str) -> Result<i64, String> {
    db.query_row("SELECT seen_seq FROM compute_notice_cursors WHERE scope=?1", [scope], |row| row.get(0))
        .optional().map_err(sql).map(|value| value.unwrap_or(0))
}

fn lower_bound(db: &Connection, project: Option<&str>) -> Result<i64, String> {
    let global = cursor(db, "*")?;
    match project {
        Some(project) => Ok(global.max(cursor(db, project)?)),
        None => Ok(global),
    }
}

pub(super) fn unread(db: &Store, project: Option<&str>) -> Result<u64, String> {
    let Some(project) = project else {
        if !table_exists(&db.conn)? { return Ok(0); }
        let global = cursor(&db.conn, "*")?;
        let count: i64 = db.conn.query_row(
            "SELECT count(*) FROM compute_notices n
             WHERE n.seq>?1 AND n.seq>COALESCE((SELECT c.seen_seq FROM compute_notice_cursors c
               WHERE c.scope=n.project_id),0)",
            [global], |row| row.get(0),
        ).map_err(sql)?;
        return u64::try_from(count).map_err(|_| "recuento de avisos fuera de rango".into());
    };
    if !project_ok(project) { return Err("proyecto de avisos inválido".into()); }
    if !table_exists(&db.conn)? { return Ok(0); }
    let bound = lower_bound(&db.conn, Some(project))?;
    let count: i64 = db.conn.query_row(
        "SELECT count(*) FROM compute_notices WHERE project_id=?1 AND seq>?2",
        params![project, bound], |row| row.get(0),
    ).map_err(sql)?;
    u64::try_from(count).map_err(|_| "recuento de avisos fuera de rango".into())
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "uncertain" => "no se sabe si sigue en curso; consulta el mismo identificador",
        "quota" => "espera por cuota; el trabajo no ha terminado",
        "passed" => "terminó correctamente",
        "failed" => "terminó con un fallo",
        "cancelled" => "se canceló",
        "refused" => "se rechazó de forma segura",
        "incomplete" => "seguimiento cerrado sin resultado validado",
        _ => "hecho de Compute",
    }
}

fn recipe_label(recipe: &str) -> String {
    match recipe {
        "full" => "compilación completa".into(),
        "release" => "binarios de distribución".into(),
        aether_run::windows_release::RECIPE => "ejecutables de Windows x64".into(),
        "source-pack" => "paquete de código".into(),
        _ => recipe_profile(recipe).and_then(profile_name)
            .map_or_else(|| "trabajo de Compute".into(), |name| format!("agente {name}")),
    }
}

struct Notice {
    seq: i64,
    recipe: String,
    kind: String,
    project: String,
    run: String,
}

fn page(db: &Connection, project: Option<&str>) -> Result<Vec<Notice>, String> {
    let bound = lower_bound(db, project)?;
    let mut stmt = db.prepare(
        "SELECT n.seq,COALESCE(r.recipe,n.recipe),n.kind,n.project_id,n.run_id FROM compute_notices n
         LEFT JOIN runs r ON r.run_id=n.run_id
         WHERE (?1 IS NULL OR n.project_id=?1) AND n.seq>?2
           AND n.seq>COALESCE((SELECT c.seen_seq FROM compute_notice_cursors c
             WHERE c.scope=n.project_id),0)
         ORDER BY n.seq LIMIT ?3",
    ).map_err(sql)?;
    let mut rows = stmt.query(params![project, bound, PAGE_SIZE]).map_err(sql)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(sql)? {
        let notice = Notice {
            seq: row.get(0).map_err(sql)?, recipe: row.get(1).map_err(sql)?, kind: row.get(2).map_err(sql)?,
            project: row.get(3).map_err(sql)?, run: row.get(4).map_err(sql)?,
        };
        if !project_ok(&notice.project) || !notice.run.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err("identidad de aviso inválida".into());
        }
        result.push(notice);
    }
    Ok(result)
}

fn mark_seen(db: &mut Store, project: Option<&str>, requested: &str) -> Result<String, String> {
    db.writable()?;
    let sequence = requested.parse::<i64>().ok().filter(|value| *value > 0)
        .ok_or("usa visto seguido del número de un aviso visible")?;
    if !table_exists(&db.conn)? { return Err("no hay avisos visibles para marcar".into()); }
    let tx = db.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
    let visible = page(&tx, project)?;
    if !visible.iter().any(|n| n.seq == sequence) {
        return Err("ese aviso no está en la página visible; vuelve a consultar avisos".into());
    }
    let scope = project.unwrap_or("*");
    tx.execute(
        "INSERT INTO compute_notice_cursors(scope,seen_seq) VALUES(?1,?2)
         ON CONFLICT(scope) DO UPDATE SET seen_seq=MAX(seen_seq,excluded.seen_seq)",
        params![scope, sequence],
    ).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(format!("Avisos vistos hasta #{sequence}."))
}

/// Show an ordered local inbox; only an explicit `visto <sequence>` advances its cursor.
pub(super) fn command(db: &mut Store, project: Option<&str>, args: &str) -> Result<String, String> {
    if project.is_some_and(|value| !project_ok(value)) { return Err("proyecto de avisos inválido".into()); }
    let args = args.trim();
    if let Some(sequence) = args.strip_prefix("visto ") {
        if sequence.trim().contains(char::is_whitespace) { return Err("uso: visto <número visible>".into()); }
        return mark_seen(db, project, sequence.trim());
    }
    if !args.is_empty() { return Err("uso: /ausencia avisos [visto <número visible>]".into()); }
    if !table_exists(&db.conn)? { return Ok("No hay avisos pendientes.".into()); }
    let rows = page(&db.conn, project)?;
    if rows.is_empty() { return Ok("No hay avisos pendientes.".into()); }
    let mut output = format!("Avisos locales sin leer ({}):\n", rows.len());
    for notice in &rows {
        let verb = match notice.recipe.as_str() {
            "source-pack" => "/equipos enviar",
            recipe if recipe_profile(recipe).is_some() => "/llevar",
            _ => "/compilar",
        };
        output.push_str(&format!("- #{} · proyecto {:.12} · {}: {} · {verb} ver {:.12}\n",
            notice.seq, notice.project, recipe_label(&notice.recipe), kind_label(&notice.kind), notice.run));
    }
    let last = rows.last().map(|row| row.seq).unwrap_or_default();
    output.push_str(&format!("Marca solo lo mostrado con: /ausencia avisos visto {last}"));
    if unread(db, project)? > rows.len() as u64 {
        output.push_str(" · después vuelve a consultar para la siguiente página");
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
