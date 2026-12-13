//! One bounded view for the watch, typed chat and the explicit /compare command.
use ratatui::text::Line;
use serde_json::Value;

const COLUMN_CELLS: usize = 20;
const MAX_PATCH_LINES: usize = 40;
const MAX_TEXT_CHARS: usize = 600;

/// A fixed-width pair of patch columns, with each operation still named as an independent confirmation.
pub(crate) fn present(value: &Value, requested: &str) -> Result<(String, String), String> {
    let candidates = value.get("candidates").and_then(Value::as_array).ok_or_else(|| refusal(requested))?;
    if candidates.len() != 2 {
        return Err(refusal(requested));
    }
    let group = field(value, "group", 80);
    let objective = field(value, "objective", MAX_TEXT_CHARS);
    let criteria = field(value, "acceptance", MAX_TEXT_CHARS);
    let verdict = field(value, "verdict", MAX_TEXT_CHARS);
    let left = &candidates[0];
    let right = &candidates[1];
    let id_a = field(left, "id", 80);
    let id_b = field(right, "id", 80);
    if id_a.is_empty() || id_b.is_empty() || left.get("active").and_then(Value::as_bool).is_none() || right.get("active").and_then(Value::as_bool).is_none() {
        return Err(refusal(requested));
    }

    let mut body = vec![
        format!("Misma tarea {group}"),
        format!("Tarea: {}", if objective.is_empty() { "no registrada" } else { &objective }),
        format!("Criterios: {}", if criteria.is_empty() { "no registrados" } else { &criteria }),
        format!("Veredicto: {verdict}"),
        format!("A · {} ({}) · {}", field(left, "model", 100), field(left, "slug", 100), activity(left)),
        format!("Evidencia A: {}", field(left, "evidence", MAX_TEXT_CHARS)),
        format!("B · {} ({}) · {}", field(right, "model", 100), field(right, "slug", 100), activity(right)),
        format!("Evidencia B: {}", field(right, "evidence", MAX_TEXT_CHARS)),
        String::new(),
    ];

    if let Some(preview) = value.get("preview").and_then(Value::as_str) {
        body.push(preview.to_owned());
        body.push("Las capturas son orientativas. El veredicto no puntúa el diseño visual.".into());
    }
    let rows = patch_rows(left, right);
    // Chat treats any leading triple backtick as a fence, regardless of Markdown's declared fence length.
    body.push("```".into());
    body.extend(rows);
    body.push("```".into());
    body.push(String::new());
    let available_a = left.get("available").and_then(Value::as_bool) == Some(true);
    let available_b = right.get("available").and_then(Value::as_bool) == Some(true);
    match (available_a, available_b) {
        (true, true) => {
            if [left, right].iter().all(|row| row["active"] == false) {
                body.push("Por chat: «Elegir A» · «Elegir B» · «Pedir mejoras». La integración requiere tu confirmación.".into());
            }
            body.push(format!("Si eliges A: /merge {id_a}; después, si decides descartar B: /discard {id_b}. Cada comando pide su propia confirmación."));
            body.push(format!("Si eliges B: /merge {id_b}; después, si decides descartar A: /discard {id_a}. Cada comando pide su propia confirmación."));
        }
        (true, false) => body.push(format!("A está disponible: /merge {id_a} o /discard {id_a}; cada comando pide su propia confirmación. B no está disponible en esta sesión.")),
        (false, true) => body.push(format!("B está disponible: /merge {id_b} o /discard {id_b}; cada comando pide su propia confirmación. A no está disponible en esta sesión.")),
        (false, false) => body.push("Las misiones no están disponibles en esta sesión para integrar o descartar desde aquí.".into()),
    }
    body.push("La comparación no integra ni descarta nada.".into());
    Ok((format!("Comparación · misma tarea {group}"), body.join("\n")))
}

fn refusal(requested: &str) -> String {
    format!("No hay una comparación completa para «{}»; revisa /missions. Uso: /compare <misión> | <repo> <modelo-A> <modelo-B> <tarea> [| <criterios>]", clean(requested, 80))
}

fn field(value: &Value, key: &str, limit: usize) -> String {
    value.get(key).and_then(Value::as_str).map(|s| clean(s, limit)).unwrap_or_default()
}

fn clean(value: &str, limit: usize) -> String {
    value.chars().filter(|c| !c.is_control()).take(limit).collect()
}

fn activity(candidate: &Value) -> String {
    let state = candidate.get("state").and_then(Value::as_str).map(|s| clean(s, 120)).unwrap_or_default();
    if !state.is_empty() { return state; }
    if candidate.get("active").and_then(Value::as_bool).unwrap_or(false) { "activa".into() } else { "estado no indicado".into() }
}

/// Wrap each source line independently, keeping the two sides aligned at the next line.
/// Cutting at the column width can hide the only difference between two implementations.
fn patch_rows(left: &Value, right: &Value) -> Vec<String> {
    let patch = |candidate: &Value| field_patch(candidate).lines().map(|line| clean(line, 2_000))
        .take(MAX_PATCH_LINES + 1).collect::<Vec<_>>();
    let (a, b) = (patch(left), patch(right));
    let mut rows = vec![format!("{:<COLUMN_CELLS$} │ B", "A")];
    for i in 0..a.len().max(b.len()) {
        let left = cells(a.get(i).map_or("", String::as_str));
        let right = cells(b.get(i).map_or("", String::as_str));
        for j in 0..left.len().max(right.len()) {
            if rows.len() > MAX_PATCH_LINES {
                rows.push("… diff recortado a 40 filas".into());
                return rows;
            }
            let blank = " ".repeat(COLUMN_CELLS);
            let l = left.get(j).unwrap_or(&blank);
            let r = right.get(j).unwrap_or(&blank);
            let mut row = format!("{l} │ {r}");
            // Even a continuation row must not be able to close the chat's code block.
            let start = row.len() - row.trim_start().len();
            if row[start..].starts_with("```") { row.replace_range(start..start + 1, "ˋ"); }
            rows.push(row);
        }
    }
    rows
}

fn field_patch(candidate: &Value) -> &str {
    candidate.get("patch").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("(sin diff)")
}

fn cells(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut part = String::new();
    let mut used = 0;
    for ch in value.chars() {
        let width = Line::from(ch.to_string()).width();
        if used + width > COLUMN_CELLS {
            part.push_str(&" ".repeat(COLUMN_CELLS - used));
            out.push(std::mem::take(&mut part));
            used = 0;
        }
        part.push(ch);
        used += width;
    }
    part.push_str(&" ".repeat(COLUMN_CELLS - used));
    out.push(part);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn comparison_view_columns_are_bounded_and_cell_aligned_with_unicode_and_untrusted_fences() {
        let comparison = json!({
            "group": "g", "objective":"arregla login", "acceptance": "aceptación", "verdict": "insuficiente",
            "candidates": [
                {"id":"a", "slug":"uno", "model":"opus", "evidence":"未 verificado", "patch":"+界\n```\n" , "active":true,"state":"terminó", "available":true},
                {"id":"b", "slug":"dos", "model":"sonnet", "evidence":"tests ausentes", "patch":"-old\n+1234567890123456789NEW", "active":false,"state":"histórica", "available":true}
            ]
        });
        let (_, rendered) = present(&comparison, "a").unwrap();
        let rows: Vec<&str> = rendered.lines().filter(|line| line.contains("│")).collect();
        assert!(rows.len() >= 2, "{rendered}");
        assert!(rows.iter().all(|line| Line::from(*line).width() <= 43), "{rows:?}");
        assert!(rows.iter().any(|row| row.trim_end().ends_with("NEW")), "the change after column 20 must remain visible: {rows:?}");
        assert!(rendered.contains("ˋ``"), "the user patch's leading backticks are made visible without closing the code block: {rendered}");
        assert_eq!(rendered.lines().filter(|line| *line == "```").count(), 2, "only the renderer owns code fences: {rendered}");
        assert!(rendered.contains("/merge a") && rendered.contains("/discard b"));
    }
}
