//! Strictly read-only Compute idle-VM and spend cutoff warnings.
//!
//! Opens `<live_data_dir>/compute/runs.db` ONLY if the file already exists on disk
//! (never creating the file or directory), using `persistence::read_without_waiting`.
//! Never runs SSH, never touches network/cloud APIs, and never stops VMs automatically.
use crate::aether::attention::proactivity::Tier;
use crate::aether::purpose::followup::NON_ACTION_LINE;
use crate::assistant::clean;
use crate::persistence::{read_without_waiting, Memory};
use rusqlite::Connection;
use std::path::Path;

const THIRTY_MIN_MS: u64 = 30 * 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct ComputeAlert {
    pub claim_key: String,
    pub tier: Tier,
    pub event_ts: u64,
    pub title: String,
    pub what: String,
    pub why: String,
    pub changed: String,
    pub next_step: String,
    pub summary: String,
}

/// Scans `<live_data_dir>/compute/runs.db` read-only if and only if it already exists.
pub(in crate::aether) fn scan(memory: &Memory, now: u64) -> Vec<ComputeAlert> {
    let Some(dir) = memory.live_data_dir() else { return Vec::new(); };
    let path = dir.join("compute").join("runs.db");
    scan_db(&path, now)
}

pub(in crate::aether) fn scan_db(path: &Path, now: u64) -> Vec<ComputeAlert> {
    if !path.is_file() {
        return Vec::new();
    }
    read_without_waiting(path, |conn| query_alerts(conn, now)).unwrap_or_default()
}

fn query_alerts(conn: &Connection, now: u64) -> Vec<ComputeAlert> {
    let mut out = Vec::new();
    query_manual_google(conn, now, &mut out);
    query_overdue_rentals(conn, now, &mut out);
    out
}

fn query_manual_google(conn: &Connection, now: u64, out: &mut Vec<ComputeAlert>) {
    let Ok(mut stmt) = conn.prepare(
        "SELECT alias, revision, cutoff_ms, vm_state, changed_ms
         FROM compute_spend_manual_google
         WHERE closed = 0",
    ) else { return };
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?.max(0) as u64,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?.max(0) as u64,
        ))
    });
    let Ok(rows) = rows else { return };

    for row in rows.flatten() {
        let (alias, revision, cutoff_ms, vm_state, changed_ms) = row;
        let safe_alias = clean(&alias, 40);
        if vm_state != "stopped" {
            if cutoff_ms <= now {
                let overdue_min = now.saturating_sub(cutoff_ms) / 60_000;
                out.push(ComputeAlert {
                    claim_key: format!("compute:google_cutoff_overdue:{alias}:{revision}"),
                    tier: Tier::Critical,
                    event_ts: cutoff_ms,
                    title: format!("VM Google «{safe_alias}»"),
                    what: format!("La VM manual «{safe_alias}» superó su hora de corte hace {overdue_min} min y figura en estado «{vm_state}» (no detenida)."),
                    why: "Mantener una VM encendida fuera de la ventana declarada puede generar cobros no deseados.".into(),
                    changed: "Se alcanzó y superó el límite `cutoff_ms` declarado sin registrar `vm_state = stopped`.".into(),
                    next_step: "Comprueba el estado real de la VM en Google Cloud / SSH y apágala si ya no la usas, luego registra `/gasto manual`.".into(),
                    summary: clean(&format!("VM «{safe_alias}» superó su hora de corte ({vm_state})"), 180),
                });
                continue;
            }
            let remaining = cutoff_ms.saturating_sub(now);
            if remaining <= THIRTY_MIN_MS {
                let mins = (remaining / 60_000).max(1);
                out.push(ComputeAlert {
                    claim_key: format!("compute:google_cutoff_soon:{alias}:{revision}"),
                    tier: Tier::Blocking,
                    event_ts: now,
                    title: format!("VM Google «{safe_alias}»"),
                    what: format!("La VM manual «{safe_alias}» llega a su hora de corte en ~{mins} min y figura «{vm_state}»."),
                    why: "Queda menos de 30 min antes del corte declarado para guardar resultados o apagar la VM a tiempo.".into(),
                    changed: "Entró en la ventana previa de 30 min antes de `cutoff_ms`.".into(),
                    next_step: "Verifica si queda trabajo activo y prepara el cierre manual de la VM antes del corte.".into(),
                    summary: clean(&format!("VM «{safe_alias}» llega al corte en ~{mins} min ({vm_state})"), 180),
                });
            }
        }

        if vm_state == "running" {
            check_idle_running_vm(conn, &alias, &safe_alias, revision, changed_ms, now, out);
        }
    }
}

fn check_idle_running_vm(
    conn: &Connection,
    alias: &str,
    safe_alias: &str,
    revision: i64,
    manual_changed_ms: u64,
    now: u64,
    out: &mut Vec<ComputeAlert>,
) {
    let Ok(mut link_stmt) = conn.prepare(
        "SELECT machine_id, created_ms
         FROM compute_spend_manual_google_links
         WHERE alias = ?1 AND manual_revision = ?2",
    ) else { return };
    let Ok(links) = link_stmt.query_map(rusqlite::params![alias, revision], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
    }) else { return };

    for link in links.flatten() {
        let (machine_id, link_created_ms) = link;
        let active_runs: i64 = conn.query_row(
            "SELECT COUNT(*) FROM runs
             WHERE destination = ?1 AND state IN ('offered', 'active', 'uncertain')",
            [&machine_id],
            |r| r.get(0),
        ).unwrap_or(-1);
        if active_runs != 0 {
            continue;
        }
        let last_run_ms: u64 = conn.query_row(
            "SELECT COALESCE(MAX(changed_ms), 0) FROM runs WHERE destination = ?1",
            [&machine_id],
            |r| r.get::<_, i64>(0),
        ).unwrap_or(0).max(0) as u64;
        let last_activity = last_run_ms.max(link_created_ms).max(manual_changed_ms);
        if now.saturating_sub(last_activity) < THIRTY_MIN_MS {
            continue;
        }
        let idle_min = now.saturating_sub(last_activity) / 60_000;
        let safe_machine = clean(&machine_id, 48);
        out.push(ComputeAlert {
            claim_key: format!("compute:google_idle:{alias}:{revision}:{machine_id}:{last_activity}"),
            tier: Tier::Relevant,
            event_ts: now,
            title: format!("VM Google «{safe_alias}» inactiva"),
            what: format!("La VM «{safe_alias}» (equipo `{safe_machine}`) figura `running` sin ejecuciones activas/ofrecidas/inciertas desde hace ~{idle_min} min."),
            why: "Evita mantener encendida y facturando una VM que lleva más de 30 min sin corridas en Compute.".into(),
            changed: "Se cumplen >= 30 min sin actividad registrada en `runs` para ese equipo vinculado.".into(),
            next_step: "Si ya no la necesitas, apágala manualmente en Google Cloud y actualiza `/gasto manual`.".into(),
            summary: clean(&format!("VM «{safe_alias}» ({safe_machine}) lleva ~{idle_min} min inactiva"), 180),
        });
    }
}

fn query_overdue_rentals(conn: &Connection, now: u64, out: &mut Vec<ComputeAlert>) {
    let Ok(mut stmt) = conn.prepare(
        "SELECT token, provider, offer, deadline_ms, state
         FROM compute_spend_rentals
         WHERE gone_ms IS NULL AND state IN ('active', 'uncertain') AND deadline_ms <= ?1",
    ) else { return };
    let Ok(rows) = stmt.query_map([now as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?.max(0) as u64,
            r.get::<_, String>(4)?,
        ))
    }) else { return };

    for row in rows.flatten() {
        let (token, provider, offer, deadline_ms, state) = row;
        let safe_token = clean(&token, 48);
        let safe_provider = clean(&provider, 32);
        let safe_offer = clean(&offer, 32);
        let overdue_min = now.saturating_sub(deadline_ms) / 60_000;
        out.push(ComputeAlert {
            claim_key: format!("compute:rental_overdue:{token}:{deadline_ms}"),
            tier: Tier::Critical,
            event_ts: deadline_ms,
            title: format!("Alquiler Compute «{safe_token}»"),
            what: format!("El alquiler «{safe_token}» ({safe_provider}/{safe_offer}) superó su límite hace {overdue_min} min y sigue en estado «{state}» sin cierre confirmado."),
            why: "Un recurso vencido sin confirmación de baja puede seguir acumulando gasto o requerir reconciliación.".into(),
            changed: "Se rebasó `deadline_ms` con `gone_ms IS NULL`.".into(),
            next_step: "Revisa `/gasto recovery` y confirma el estado o detención del recurso manualmente.".into(),
            summary: clean(&format!("Alquiler «{safe_token}» vencido ({state})"), 180),
        });
    }
}

impl ComputeAlert {
    pub(in crate::aether) fn notice_text(&self) -> String {
        format!(
            "Seguimiento · «{}»: {}\nPor qué importa: {}\nQué cambió: {}\nSiguiente paso sugerido: {}\n{}",
            self.title, self.what, self.why, self.changed, self.next_step, NON_ACTION_LINE
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_compute_db(path: &Path) -> Connection {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(include_str!("../compute/store/schema.sql")).unwrap();
        conn.execute_batch(include_str!("../compute/spending/schema.sql")).unwrap();
        conn
    }

    #[test]
    fn missing_runs_db_returns_empty_and_never_creates_file_or_dir() {
        let dir = std::env::temp_dir().join(format!("aether-cw-missing-{}", uuid::Uuid::new_v4()));
        let path = dir.join("compute").join("runs.db");
        assert!(scan_db(&path, 1_000_000).is_empty());
        assert!(!path.exists(), "compute_watch must NEVER create runs.db");
        assert!(!dir.exists(), "compute_watch must NEVER create parent directories");
    }

    #[test]
    fn google_vm_cutoff_and_idle_detection_and_overdue_rentals_match_all_tiers() {
        let dir = std::env::temp_dir().join(format!("aether-cw-{}", uuid::Uuid::new_v4()));
        let path = dir.join("compute").join("runs.db");
        let conn = create_compute_db(&path);
        let now = 10_000_000u64;
        let sha64 = "a".repeat(64);

        // 1. Overdue running Google VM -> Critical.
        conn.execute(
            "INSERT INTO compute_spend_manual_google
             (alias, revision, cutoff_ms, vm_state, disks_state, ip_state, billing_state, reviewed_ms, closed, changed_ms)
             VALUES ('vm-overdue', 1, ?1, 'running', 'active', 'reserved', 'open', ?2, 0, ?2)",
            rusqlite::params![(now - 600_000) as i64, (now - 3_600_000) as i64],
        ).unwrap();

        // 2. Approaching cutoff (<= 30m) Google VM -> Blocking.
        conn.execute(
            "INSERT INTO compute_spend_manual_google
             (alias, revision, cutoff_ms, vm_state, disks_state, ip_state, billing_state, reviewed_ms, closed, changed_ms)
             VALUES ('vm-soon', 1, ?1, 'running', 'active', 'reserved', 'open', ?2, 0, ?2)",
            rusqlite::params![(now + 15 * 60_000) as i64, (now - 10 * 60_000) as i64],
        ).unwrap();

        // 3. Running Google VM linked to machine_id with 0 active runs for >= 30m -> Relevant.
        conn.execute(
            "INSERT INTO compute_spend_manual_google
             (alias, revision, cutoff_ms, vm_state, disks_state, ip_state, billing_state, reviewed_ms, closed, changed_ms)
             VALUES ('vm-idle', 2, ?1, 'running', 'active', 'reserved', 'open', ?2, 0, ?2)",
            rusqlite::params![(now + 2 * 3_600_000) as i64, (now - 45 * 60_000) as i64],
        ).unwrap();
        conn.execute(
            "INSERT INTO compute_spend_manual_google_links
             (alias, manual_revision, machine_id, machine_revision, host, username, port, fingerprint, cutoff_ms, confirmation_sha, created_ms)
             VALUES ('vm-idle', 2, 'gcp-box-1', 1, '1.2.3.4', 'u', 22, 'fp', ?1, ?2, ?3)",
            rusqlite::params![(now + 2 * 3_600_000) as i64, &sha64, (now - 45 * 60_000) as i64],
        ).unwrap();

        // 4. Running Google VM WITH an active run -> NO idle warning!
        conn.execute(
            "INSERT INTO compute_spend_manual_google
             (alias, revision, cutoff_ms, vm_state, disks_state, ip_state, billing_state, reviewed_ms, closed, changed_ms)
             VALUES ('vm-busy', 1, ?1, 'running', 'active', 'reserved', 'open', ?2, 0, ?2)",
            rusqlite::params![(now + 2 * 3_600_000) as i64, (now - 45 * 60_000) as i64],
        ).unwrap();
        conn.execute(
            "INSERT INTO compute_spend_manual_google_links
             (alias, manual_revision, machine_id, machine_revision, host, username, port, fingerprint, cutoff_ms, confirmation_sha, created_ms)
             VALUES ('vm-busy', 1, 'gcp-busy', 1, '1.2.3.5', 'u', 22, 'fp2', ?1, ?2, ?3)",
            rusqlite::params![(now + 2 * 3_600_000) as i64, &sha64, (now - 45 * 60_000) as i64],
        ).unwrap();
        conn.execute("INSERT INTO compute_projects(project_id, location_key) VALUES ('p1', 'k1')", []).unwrap();
        conn.execute("INSERT INTO run_specs(spec_sha, body, expires_ms) VALUES ('s1', '{}', ?1)", [now as i64 + 1000]).unwrap();
        conn.execute(
            "INSERT INTO runs(run_id, project_id, spec_sha, destination, commit_sha, recipe, state, desired, outcome, created_ms, changed_ms, revision)
             VALUES ('r1', 'p1', 's1', 'gcp-busy', 'abc', 'full', 'active', 'run', NULL, ?1, ?1, 1)",
            [(now - 40 * 60_000) as i64],
        ).unwrap();

        // 5. Stopped VM past cutoff -> NO alert!
        conn.execute(
            "INSERT INTO compute_spend_manual_google
             (alias, revision, cutoff_ms, vm_state, disks_state, ip_state, billing_state, reviewed_ms, closed, changed_ms)
             VALUES ('vm-stopped', 1, ?1, 'stopped', 'none', 'released', 'checked', ?2, 0, ?2)",
            rusqlite::params![(now - 600_000) as i64, (now - 900_000) as i64],
        ).unwrap();

        // 6. Overdue active rental -> Critical.
        conn.execute(
            "INSERT INTO compute_spend_rentals
             (token, provider, offer, hours, price_micro_per_hour, fixed_micro, currency, max_micro, est_micro, billed_micro, deadline_ms, state, created_ms, changed_ms, gone_ms)
             VALUES ('rent-1', 'fake', 'l4', 2, 1000000, 0, 'USD', 2000000, 0, 0, ?1, 'active', ?2, ?2, NULL)",
            rusqlite::params![(now - 300_000) as i64, (now - 3_600_000) as i64],
        ).unwrap();
        drop(conn);

        let alerts = scan_db(&path, now);
        assert!(alerts.iter().any(|a| a.claim_key.contains("google_cutoff_overdue:vm-overdue") && a.tier == Tier::Critical), "{alerts:?}");
        assert!(alerts.iter().any(|a| a.claim_key.contains("google_cutoff_soon:vm-soon") && a.tier == Tier::Blocking), "{alerts:?}");
        assert!(alerts.iter().any(|a| a.claim_key.contains("google_idle:vm-idle") && a.tier == Tier::Relevant), "{alerts:?}");
        assert!(alerts.iter().any(|a| a.claim_key.contains("rental_overdue:rent-1") && a.tier == Tier::Critical), "{alerts:?}");
        assert!(!alerts.iter().any(|a| a.claim_key.contains("vm-busy")), "active run must suppress idle warning: {alerts:?}");
        assert!(!alerts.iter().any(|a| a.claim_key.contains("vm-stopped")), "stopped VM must not warn: {alerts:?}");
        assert!(alerts.iter().all(|a| a.notice_text().contains(NON_ACTION_LINE)));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
