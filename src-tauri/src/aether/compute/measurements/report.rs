//! Bounded, read-only presentation of local measurements.

use std::collections::HashSet;

use rusqlite::OptionalExtension;

use super::super::store::Store;

const TABLE: &str = "compute_local_measurements";
const MAX_STEPS: i64 = 10_000;
const REQUIRED: [&str; 10] = [
    "observation_id", "step_index", "kind", "observed_at_ms", "duration_ms",
    "status", "exit_code", "peak_memory_bytes", "memory_state", "memory_reason",
];
const KINDS: [(&str, &str); 3] = [("quick", "quick"), ("full", "full"), ("build", "build")];

pub(super) fn summary(db: &Store) -> Result<String, String> {
    if !table_exists(db)? {
        return Ok("Este PC: sin mediciones locales guardadas. Esta consulta no inicia ninguna tarea.".into());
    }
    if !schema_supported(db)? {
        return Ok("Mediciones de este PC: esquema antiguo o incompleto. Se dejó intacto y no se interpretó.".into());
    }
    let mut lines = vec![
        "Mediciones de este PC · todos los proyectos. Solo se muestran ejecuciones anteriores.".to_owned(),
    ];
    for (kind, label) in KINDS {
        match latest(db, kind)? {
            None => lines.push(format!("{label}: sin mediciones.")),
            Some(observation) => lines.push(render(db, kind, label, observation)?),
        }
    }
    lines.push("Estas observaciones no identifican un proyecto ni predicen el rendimiento de otra máquina.".into());
    Ok(lines.join("\n"))
}

fn table_exists(db: &Store) -> Result<bool, String> {
    db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)", [TABLE], |row| row.get(0),
    ).map_err(|_| "No se pudo leer el historial local de mediciones.".into())
}

fn schema_supported(db: &Store) -> Result<bool, String> {
    let mut stmt = db.conn.prepare("PRAGMA table_info(compute_local_measurements)")
        .map_err(|_| "No se pudo inspeccionar el historial local de mediciones.".to_owned())?;
    let columns = stmt.query_map([], |row| row.get::<_, String>(1))
        .map_err(|_| "No se pudo inspeccionar el historial local de mediciones.".to_owned())?;
    let mut names = HashSet::new();
    for column in columns {
        names.insert(column.map_err(|_| "No se pudo inspeccionar el historial local de mediciones.".to_owned())?);
    }
    Ok(REQUIRED.iter().all(|name| names.contains(*name)))
}

#[derive(Clone)]
struct Observation {
    id: String,
    at: i64,
    count: i64,
}

fn latest(db: &Store, kind: &str) -> Result<Option<Observation>, String> {
    let row: Option<(String, i64)> = db.conn.query_row(
        "SELECT CASE WHEN length(observation_id)<=128 THEN observation_id ELSE '' END, MAX(observed_at_ms)
         FROM compute_local_measurements
         WHERE kind=?1 GROUP BY observation_id ORDER BY MAX(observed_at_ms) DESC, observation_id DESC LIMIT 1",
        [kind], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(|_| "No se pudo leer el historial local de mediciones.".to_owned())?;
    let Some((id, at)) = row else { return Ok(None) };
    if id.is_empty() || id.len() > 128 || at < 0 {
        return Ok(Some(Observation { id, at, count: -1 }));
    }
    let count: i64 = db.conn.query_row(
        "SELECT COUNT(*) FROM compute_local_measurements WHERE observation_id=?1 AND kind=?2",
        rusqlite::params![id, kind], |row| row.get(0),
    ).map_err(|_| "No se pudo contar el historial local de mediciones.".to_owned())?;
    Ok(Some(Observation { id, at, count }))
}

struct Step {
    index: i64,
    at: i64,
    duration: i64,
    status: String,
    peak: Option<i64>,
    memory: String,
}

fn render(db: &Store, kind: &str, label: &str, observation: Observation) -> Result<String, String> {
    if observation.count <= 0 {
        return Ok(format!("{label}: registro incompleto o inválido; no se calculó un resumen."));
    }
    let partial = observation.count > MAX_STEPS;
    let mut stmt = db.conn.prepare(
        "SELECT step_index,observed_at_ms,duration_ms,
                CASE WHEN length(status)<=32 THEN status ELSE '' END,peak_memory_bytes,
                CASE WHEN length(memory_state)<=32 THEN memory_state ELSE '' END
         FROM compute_local_measurements WHERE observation_id=?1 AND kind=?2 ORDER BY step_index LIMIT ?3",
    ).map_err(|_| "No se pudo leer el historial local de mediciones.".to_owned())?;
    let rows = stmt.query_map(rusqlite::params![observation.id, kind, MAX_STEPS], |row| {
        Ok(Step {
            index: row.get(0)?, at: row.get(1)?, duration: row.get(2)?, status: row.get(3)?,
            peak: row.get(4)?, memory: row.get(5)?,
        })
    }).map_err(|_| "No se pudo leer el historial local de mediciones.".to_owned())?;
    let mut steps = Vec::new();
    for row in rows {
        steps.push(row.map_err(|_| "No se pudo leer el historial local de mediciones.".to_owned())?);
    }
    let mut total_ms = 0u128;
    let mut failed = 0usize;
    let mut unknown = 0usize;
    let mut unsupported = 0usize;
    let mut measured = Vec::new();
    let mut invalid = false;
    for (expected_index, step) in steps.iter().enumerate() {
        if step.index != expected_index as i64 || step.at != observation.at || step.duration < 0 {
            invalid = true;
        }
        total_ms += u128::try_from(step.duration).unwrap_or(0);
        match step.status.as_str() {
            "passed" => {},
            "failed" | "timed-out" => failed += 1,
            _ => invalid = true,
        }
        match (step.memory.as_str(), step.peak) {
            ("measured", Some(bytes)) if bytes > 0 => measured.push(bytes),
            ("unknown", None) => unknown += 1,
            ("unsupported", None) => unsupported += 1,
            _ => invalid = true,
        }
    }
    let fully_read = !partial && steps.len() as i64 == observation.count && !invalid;
    let peak = measured.iter().copied().max();
    let duration_text = if invalid {
        "no disponible (dato no válido)".to_owned()
    } else {
        format!("{}{total_ms} ms", if partial { "al menos " } else { "" })
    };
    let mut line = format!(
        "{label}: {} pasos registrados{}; duración {}.",
        observation.count,
        if partial { " (lectura parcial)" } else { "" },
        duration_text,
    );
    if failed > 0 { line.push_str(&format!(" {failed} falló o terminó por tiempo.")); }
    if unknown > 0 { line.push_str(&format!(" {unknown} desconocido(s).")); }
    if unsupported > 0 { line.push_str(&format!(" {unsupported} no compatible(s).")); }
    if invalid { line.push_str(" Hay datos no válidos; los valores derivados son incompletos."); }
    match (fully_read, peak, unknown + unsupported) {
        (true, Some(peak_bytes), 0) => line.push_str(&format!(" Pico real medido de todos los pasos: {}.", format_bytes(peak_bytes))),
        (_, Some(peak_bytes), _) => line.push_str(&format!(" Pico parcial observado: {}; no es el máximo total.", format_bytes(peak_bytes))),
        (_, None, _) => line.push_str(" Pico de memoria desconocido; no hay medida utilizable."),
    }
    Ok(line)
}

fn format_bytes(bytes: i64) -> String { format!("{bytes} B") }

#[cfg(test)]
mod tests;
