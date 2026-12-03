//! Engine-owned, bounded provenance for this turn only; never parse the model's source claims.
use super::Call;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Sources { rows: Vec<String>, clipped: bool }
impl Sources {
    /// Whether no tool result of this turn left a row: nothing was consulted yet.
    pub(super) fn is_empty(&self) -> bool { self.rows.is_empty() }
    /// A single tool result was cut in its middle (`context::tool_text`) before it reached the model.
    pub(super) fn clipped(&mut self) { self.clipped = true; }
    /// The rows of calls run apart (the turn's reads before its first step, `prefetch`), in their order, as if run here.
    pub(super) fn absorb(&mut self, other: Sources) {
        for row in other.rows { self.push(row); }
        self.clipped |= other.clipped;
    }
    fn push(&mut self, row: String) {
        if self.rows.len() < super::MAX_STEPS * 3 && !self.rows.contains(&row) { self.rows.push(row); }
    }
    /// `ok` is the existing read gate's result, NOT a string found in the file or terminal.
    pub(super) fn local(&mut self, tool: &str, ok: bool) {
        let detail = match tool {
            "read_file" => "contenido leído (acotado)",
            "list_dir" => "entradas enumeradas; no contenido de archivos",
            "search" => "búsqueda acotada; no proyecto completo",
            "terminal_tail" => "cola de terminal alojada; no historial completo",
            "memory" => "registro local de Aether; no Engram",
            "audit" => "auditoría local",
            _ => return,
        };
        self.push(format!("Aether · {tool} · {}: {}", if ok { "available" } else { "unavailable" },
            if ok { detail } else { "sin contenido consultado" }));
    }
    /// Like `local`, but a bounded read, listing or search that succeeded says it is `partial`: `text` is only inspected for the
    /// markers the reader itself appends when it cut the result, never for what the file says.
    pub(super) fn local_outcome(&mut self, tool: &str, ok: bool, text: &str) {
        let last = text.trim_end().lines().last().unwrap_or("");
        let cut_read = last.starts_with("…[recortado]") || last.starts_with("…[fin de lo que se puede leer]");
        let cut_list = last.starts_with("…[enumeración acotada]")
            || last.contains("para ver las siguientes llama otra vez a list_dir")
            || last.starts_with("…[la carpeta tiene más de ");
        let detail = match tool {
            "read_file" if ok && cut_read => "contenido leído parcialmente (límite de lectura)",
            "list_dir" if ok && cut_list => "entradas enumeradas parcialmente; no contenido de archivos",
            "search" if ok => "búsqueda acotada; no proyecto completo",
            _ => return self.local(tool, ok),
        };
        self.push(format!("Aether · {tool} · partial: {detail}"));
    }
    /// A read the engine refused before touching the disk (the turn's destination guard): nothing was consulted.
    pub(super) fn local_refused(&mut self, tool: &str) {
        if matches!(tool, "read_file" | "list_dir" | "search") { self.push(format!("Aether · {tool} · refused: sin contenido consultado")); }
    }
    pub(super) fn record(&mut self, call: &Call, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let state = state(&v);
        let unavailable = matches!(state, "unavailable" | "refused");
        let tool = call.tool.as_str();
        if tool == "read_file" {
            // Only the ranged/cursor JSON reaches here; the legacy text is described by `local_outcome`. No path, text or argument is repeated.
            let (state, detail) = ranged(&v);
            return self.push(format!("Aether · read_file · {state}: {detail}"));
        }
        let (label, detail) = match tool {
            "memory_search" | "memory_context" | "memory_observation" => {
                let project = reference(&call.text("project"));
                let ids = v["rows"].as_array().into_iter().flatten().filter_map(|r|r["id"].as_u64())
                    .take(10).map(|n|n.to_string()).collect::<Vec<_>>();
                let ids = if ids.is_empty() { String::new() } else { format!(" · IDs {}", ids.join(", ")) };
                self.push(format!("Engram · {tool} · proyecto `{project}`{ids} · {state}: {}",
                    if unavailable || state == "partial" { "cobertura incompleta, no ausencia de recuerdos" }
                    else { "recuerdos, no hechos actuales" }));
                return;
            },
            "memory_projects" | "memory_status" => ("Engram", "descubrimiento/conexión; no recuerdos leídos"),
            "project_card" => ("Proyecto", if v["card"].as_str().is_some_and(|s|!s.is_empty()) { "metadatos; no lectura del código" } else { "sin ficha consultada" }),
            "list_projects" | "scan_projects" => ("Proyecto", "inventario acotado; no contenido de archivos"),
            "git_status" => ("Proyecto", if v["fetched"] == true { "estado git leído ahora, con fetch de los remotos" } else { "estado git leído ahora; refs remotas sin refrescar" }),
            "git" => ("Proyecto", "comando git de solo lectura ejecutado ahora"),
            "agent_status" | "last_failure" => ("Aether", "evidencia derivada local; no transcripción original ni terminal viva"),
            "agent_tree" => ("Aether", "árbol observado/derivado; no historial completo"),
            "mission_handoff" => ("Aether", if state == "partial" { "handoff incompleto (límite de lectura)" } else { "handoff de misión redactado; no prueba de ejecución" }),
            "verification_status" => {
                let detail = if unavailable { "sin contenido consultado".to_owned() }
                    else if v["truncated"] == true && v["rows"].as_array().is_some_and(Vec::is_empty) {
                        // An empty truncated page had rows before the result budget was applied.
                        "recibos locales omitidos por espacio; sin prueba aplicable al estado consultado".to_owned()
                    } else if let Some(link) = v.get("linkage").filter(|x| x.is_object()) {
                        let app = link["applicable"].as_u64().unwrap_or(0);
                        let hist = link["historical"].as_u64().unwrap_or(0);
                        match (app, hist) {
                            (0, 0) => "sin recibos locales; sin prueba aplicable al estado consultado".to_owned(),
                            (1, 0) => "recibos locales (1 aplicable al estado consultado; solo su veredicto y comando respaldan resultados)".to_owned(),
                            (n, 0) => format!("recibos locales ({n} aplicables al estado consultado; solo sus veredictos y comandos respaldan resultados)"),
                            (n, h) if n > 0 => format!("recibos locales ({n} aplicable(s) al estado consultado, {h} solo histórico(s); solo el veredicto aplicable respalda el código actual)"),
                            _ => "recibos locales (solo históricos; ninguno aplicable al estado consultado)".to_owned(),
                        }
                    } else { "recibos locales; solo sus veredictos respaldan resultados".to_owned() };
                self.push(format!("Aether · verification_status · {state}: {detail}"));
                return;
            },
            "session_list" => ("Aether", "índice de sesiones; no páginas leídas"),
            "source_coverage" => ("Aether", "capacidades/cobertura; no actividad nueva consultada"),
            super::live_test_tools::STATUS_TOOL => ("Aether", if v["state"] == "idle" { "sin prueba registrada" } else { "plan y resultados registrados; sin pantalla ni evidencia del navegador" }),
            "session_read" => {
                let source = v["foundIn"].as_str().or(v["source"].as_str()).unwrap_or("pi");
                let source = if matches!(source,"pi"|"claude"|"codex"|"agy"|"opencode") { source } else { "sin identificar" };
                let session = reference(&call.text("sessionId"));
                let actor = call.args.get("actorId").and_then(Value::as_str).map(|a| format!(" · actor `{}`", reference(a))).unwrap_or_default();
                let detail = if v["reason"] == "unsupported_capability" { "capacidad no soportada en esta fuente (sin timeline)".to_owned() }
                    else if unavailable { "sin página consultada".to_owned() }
                    else {
                        let base = match v["view"].as_str() {
                            Some("index") => "índice de hitos de la sesión; no su contenido completo",
                            Some("search") => "búsqueda en la sesión; solo las entradas que coinciden",
                            Some("text") => "entradas de la sesión, acotadas; no sesión completa",
                            _ => "página original acotada; no sesión completa",
                        };
                        // An empty page says only that this page held no match; unread pages are named, never assumed empty.
                        if v["view"] == "search" && v["rows"].as_array().is_some_and(Vec::is_empty) {
                            if state == "partial" { "búsqueda en la sesión; sin coincidencias en lo consultado, quedan páginas sin leer".to_owned() }
                            else { "búsqueda en la sesión; sin coincidencias en lo consultado, no prueba que no exista".to_owned() }
                        } else if state == "partial" && v["view"].is_string() { format!("{base}; quedan páginas sin leer") } else { base.to_owned() }
                    };
                self.push(format!("Aether · session_read · {source} · sesión `{session}`{actor} · {state}: {detail}"));
                return;
            },
            _ => return,
        };
        self.push(format!("{label} · {tool} · {state}: {}", if unavailable { "sin contenido consultado" } else { detail }));
    }
    /// `omitted`: a result was dropped whole for lack of room; `shortened`: older ones only kept their start.
    pub(super) fn finish(&self, answer: &str, omitted: bool, shortened: bool) -> String {
        if self.rows.is_empty() { return answer.to_owned(); }
        let mut text = format!("{answer}\n\n### Fuentes consultadas (este turno)\n- Aether · World: observaciones acotadas; no historial completo.");
        for row in &self.rows { text.push_str("\n- "); text.push_str(row); }
        if omitted { text.push_str("\n- Límite: parte de los resultados quedó fuera del contexto del modelo."); }
        if shortened { text.push_str("\n- Límite: los resultados más antiguos de este turno se acortaron para caber en el contexto del modelo."); }
        if self.clipped { text.push_str("\n- Límite: un resultado de herramienta se recortó en su parte central para caber en el contexto del modelo."); }
        text
    }
}

fn state(v: &Value) -> &'static str {
    if !v.is_object() || v.get("error").is_some() { return "unavailable"; }
    match v["state"].as_str() {
        Some("refused") => "refused",
        Some("unavailable" | "offline" | "unknown") => "unavailable",
        Some("partial" | "limited") => "partial",
        _ if v["truncated"] == true || v["metadataOmitted"] == true || v["eof"] == false
            || v["skippedChars"].as_u64().unwrap_or(0) > 0
            || ["next", "nextSkip"].iter().any(|key|v.get(key).is_some_and(|x| !x.is_null())) => "partial",
        _ => "available",
    }
}
/// What a ranged `read_file` result says about itself: its state and, for text, the lines of THIS page only.
fn ranged(v: &Value) -> (&'static str, String) {
    let none = || ("unavailable", "sin contenido consultado".to_owned());
    match v["state"].as_str() {
        Some("refused") => ("refused", "sin contenido consultado".into()),
        Some("ok") if v.is_object() => {
            let span = match (v["covered"]["startLine"].as_u64(), v["covered"]["endLine"].as_u64()) {
                (Some(a), Some(b)) => format!("líneas {a}-{b}"),
                _ => "sin texto en esta página".into(),
            };
            match (v["coverage"].as_str(), v["reason"].as_str()) {
                (Some("complete"), None) => ("available", format!("{span} del rango; no el archivo completo")),
                (_, Some("page_budget")) => ("partial", format!("{span}; falta parte del rango (límite de página)")),
                (_, Some("scan_budget")) => ("partial", format!("{span}; el inicio del rango aún no se alcanzó (límite de búsqueda)")),
                (_, Some("redacted")) => ("partial", format!("{span}; texto enmascarado u omitido")),
                (_, Some("timeout")) => ("partial", format!("{span}; lectura interrumpida por tiempo")),
                _ => ("partial", format!("{span}; cobertura incompleta")),
            }
        }
        _ => none(),
    }
}
/// Never echo raw paths, payloads, Markdown, credentials or arbitrary IDs in provenance.
fn reference(value: &str) -> String {
    let value = crate::assistant::redact(value);
    if !value.is_empty() && value.len() <= 80 && value.chars().all(|c|c.is_alphanumeric() || "-_.".contains(c)) {
        value
    } else { "referencia omitida".into() }
}

#[cfg(test)]
#[path = "response_tests.rs"]
mod tests;
