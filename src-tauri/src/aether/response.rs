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
    pub(super) fn push(&mut self, row: String) {
        if self.rows.len() < super::MAX_STEPS * 3 && !self.rows.contains(&row) { self.rows.push(row); }
    }
    /// `ok` is the existing read gate's result, NOT a string found in the file or terminal.
    pub(super) fn local(&mut self, tool: &str, ok: bool) {
        let (label, detail) = match tool {
            "read_file" => ("Lectura de archivos", "contenido leído (acotado)"),
            "list_dir" => ("Listado de carpeta", "entradas enumeradas; no contenido de archivos"),
            "search" => ("Búsqueda en archivos", "búsqueda acotada; no proyecto completo"),
            "terminal_tail" => ("Terminal alojada", "cola de terminal alojada; no historial completo"),
            "memory" => ("Registro local", "registro local de Aether; no Engram"),
            "audit" => ("Auditoría local", "auditoría local"),
            _ => return,
        };
        self.push(format!("{label} ({}): {}", if ok { "disponible" } else { "no disponible" },
            if ok { detail } else { "sin contenido consultado" }));
    }
    /// Like `local`, but a bounded read, listing or search that succeeded says it is `parcial`: `text` is only inspected for the
    /// markers the reader itself appends when it cut the result, never for what the file says.
    pub(super) fn local_outcome(&mut self, tool: &str, ok: bool, text: &str) {
        let last = text.trim_end().lines().last().unwrap_or("");
        let cut_read = last.starts_with("…[recortado]") || last.starts_with("…[fin de lo que se puede leer]");
        let cut_list = last.starts_with("…[enumeración acotada]")
            || last.contains("para ver las siguientes llama otra vez a list_dir")
            || last.starts_with("…[la carpeta tiene más de ");
        let (label, detail) = match tool {
            "read_file" if ok && cut_read => ("Lectura de archivos", "contenido leído parcialmente (límite de lectura)"),
            "list_dir" if ok && cut_list => ("Listado de carpeta", "entradas enumeradas parcialmente; no contenido de archivos"),
            "search" if ok => ("Búsqueda en archivos", "búsqueda acotada; no proyecto completo"),
            _ => return self.local(tool, ok),
        };
        self.push(format!("{label} (parcial): {detail}"));
    }
    pub(super) fn record(&mut self, call: &Call, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let state = state(&v);
        let unavailable = matches!(state, "unavailable" | "refused");
        let tool = call.tool.as_str();
        if tool == "read_file" {
            // Only the ranged/cursor JSON reaches here; the legacy text is described by `local_outcome`. No path, text or argument is repeated.
            let (st, detail) = ranged(&v);
            return self.push(format!("Lectura de archivos ({}): {detail}", state_label(st)));
        }
        let (label, detail) = match tool {
            "memory_search" | "memory_context" | "memory_observation" => {
                let project = reference(&call.text("project"));
                let kind = match tool {
                    "memory_search" => "búsqueda",
                    "memory_context" => "contexto",
                    _ => "observación",
                };
                self.push(format!(
                    "Memoria Engram · {kind} en proyecto `{project}` ({}): {}",
                    state_label(state),
                    if unavailable || state == "partial" { "cobertura incompleta, no ausencia de recuerdos" }
                    else { "recuerdos, no hechos actuales" }
                ));
                return;
            },
            "memory_projects" => ("Memoria Engram · proyectos", "descubrimiento/conexión; no recuerdos leídos"),
            "memory_status" => ("Memoria Engram · estado", "descubrimiento/conexión; no recuerdos leídos"),
            "project_card" => ("Ficha de proyecto", if v["card"].as_str().is_some_and(|s|!s.is_empty()) { "metadatos; no lectura del código" } else { "sin ficha consultada" }),
            "list_projects" | "scan_projects" => ("Inventario de proyectos", "inventario acotado; no contenido de archivos"),
            "git_status" => ("Estado de Git", if v["fetched"] == true { "estado git leído ahora, con fetch de los remotos" } else { "estado git leído ahora; refs remotas sin refrescar" }),
            "git" => ("Historial y diffs de Git", "comando git de solo lectura ejecutado ahora"),
            "agent_status" => ("Actividad registrada de agentes", "evidencia derivada local; no transcripción original ni terminal viva"),
            "last_failure" => ("Fallos registrados de agentes", "evidencia derivada local; no transcripción original ni terminal viva"),
            "agent_tree" => ("Árbol de agentes", "árbol observado/derivado; no historial completo"),
            "mission_handoff" => ("Handoff de misión", if state == "partial" { "handoff incompleto (límite de lectura)" } else { "handoff de misión redactado; no prueba de ejecución" }),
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
                self.push(format!("Recibos de verificación ({}): {detail}", state_label(state)));
                return;
            },
            super::chat_history::TOOL => ("Historial de este chat", if call.args["query"].is_string() {
                "búsqueda en mensajes guardados"
            } else if v["engineFailures"].is_array() {
                "turnos guardados y fallos del motor registrados"
            } else { "mensajes guardados" }),
            "conversation_recall" => {
                let incomplete = v["incomplete"] == true;
                let effective = if !unavailable && incomplete { "partial" } else { state };
                let detail = if unavailable {
                    "sin contenido consultado"
                } else if incomplete && state == "partial" {
                    "extracto original incompleto; quedan páginas sin leer"
                } else if incomplete {
                    "extracto original incompleto (recortado o con datos protegidos)"
                } else if state == "partial" {
                    "extracto original solicitado; quedan páginas sin leer"
                } else {
                    "extracto original solicitado de este chat"
                };
                self.push(format!("Originales recordados ({}): {detail}", state_label(effective)));
                return;
            },
            super::purpose::TOOL => ("Propósitos y decisiones guardadas", "objetivos y decisiones del usuario, no prueba actual ni autorización"),
            // Local operational memory write: not a consulted evidence source (mirrors memory_save).
            super::purpose::RECORD_TOOL => return,
            super::visible_context::TOOL => ("Estado visible de Aether", if v["state"] == "sin datos" { "sin datos frescos o vista ambigua" } else { "superficie visible actual de Aether; no autorización ni selección de objetivo" }),
            "session_list" if v["machine"].is_string() => ("Sesiones de tu máquina", "índice de sesiones; no páginas leídas"),
            "session_list" => ("Índice de sesiones", "índice de sesiones; no páginas leídas"),
            "source_coverage" => ("Cobertura de fuentes", "capacidades/cobertura; no actividad nueva consultada"),
            super::live_test_tools::STATUS_TOOL => ("Bitácora de prueba en vivo", if v["state"] == "idle" { "sin prueba registrada" } else { "bitácora de pasos y notas; no incluye pantallas ni contenido bruto" }),
            "session_read" => {
                let source = source_label(v["foundIn"].as_str().or(v["source"].as_str()).unwrap_or("pi"));
                let scope = if let Some(machine) = v["machine"].as_str() {
                    format!("{source} · {machine}")
                } else if call.text("sessionId").starts_with("cloud-") {
                    "trabajo en la nube".to_owned()
                } else if call.args.get("actorId").and_then(Value::as_str).is_some() {
                    format!("{source} · subagente")
                } else {
                    source.to_owned()
                };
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
                self.push(format!("Historial de sesión ({scope}, {}): {detail}", state_label(state)));
                return;
            },
            _ => return,
        };
        self.push(format!("{label} ({}): {}", state_label(state), if unavailable { "sin contenido consultado" } else { detail }));
    }
    /// `omitted`: a result was dropped whole for lack of room; `shortened`: older ones only kept their start.
    pub(super) fn finish(&self, answer: &str, omitted: bool, shortened: bool) -> String {
        let clean = sanitize_answer(answer);
        if self.rows.is_empty() { return clean; }
        let mut text = format!("{clean}\n\n### Fuentes consultadas (este turno)");
        for row in &self.rows { text.push_str("\n- "); text.push_str(row); }
        if omitted { text.push_str("\n- Límite: parte de los resultados quedó fuera del contexto del modelo."); }
        if shortened { text.push_str("\n- Límite: los resultados más antiguos de este turno se acortaron para caber en el contexto del modelo."); }
        if self.clipped { text.push_str("\n- Límite: un resultado de herramienta se recortó en su parte central para caber en el contexto del modelo."); }
        text
    }
}

fn state_label(state: &str) -> &'static str {
    match state {
        "available" => "disponible",
        "partial" => "parcial",
        "refused" => "rechazada",
        _ => "no disponible",
    }
}

fn source_label(source: &str) -> &'static str {
    match source {
        "pi" | "gentle-shell" => "Gentle Shell",
        "claude" => "Claude",
        "codex" => "Codex",
        "agy" => "Antigravity",
        "opencode" => "OpenCode",
        _ => "fuente sin identificar",
    }
}

/// Removes stray internal `#world` tags or model-duplicated `Fuentes consultadas` footers outside fenced code blocks,
/// leaving ordinary answers untouched byte-for-byte.
pub(super) fn sanitize_answer(answer: &str) -> String {
    let lower = answer.to_ascii_lowercase();
    if !lower.contains("#world") && !lower.contains("fuentes consultadas") {
        return answer.to_owned();
    }
    let mut kept = Vec::new();
    let mut in_fence = false;
    for line in answer.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            kept.push(line.to_owned());
            continue;
        }
        if !in_fence {
            let low = trimmed.to_ascii_lowercase();
            let heading = low.trim_start_matches('#').trim_start();
            if heading.starts_with("fuentes consultadas") {
                break;
            }
            if low.contains("#world") {
                let cleaned = strip_world_tag(line);
                let after = cleaned.trim();
                if after.is_empty() || matches!(after, "-" | "•" | "*" | "—" | "–" | "·" | "()" | "[]") {
                    continue;
                }
                kept.push(cleaned);
                continue;
            }
        }
        kept.push(line.to_owned());
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

/// Strips standalone `#world` markers (including `(#world)` / `[#world]`) from one prose line without touching URLs.
fn strip_world_tag(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && i + 6 <= bytes.len() && bytes[i..i + 6].eq_ignore_ascii_case(b"#world") {
            let prev = i.checked_sub(1).map(|p| bytes[p]);
            let next = bytes.get(i + 6).copied();
            let boundary_before = prev.is_none_or(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'_' | b'-' | b'/' | b':'));
            let boundary_after = next.is_none_or(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'_' | b'-'));
            if boundary_before && boundary_after {
                // Also drop enclosing brackets/quotes/backticks when they only wrapped `#world`.
                if (prev == Some(b'(') && next == Some(b')'))
                    || (prev == Some(b'[') && next == Some(b']'))
                    || (prev == Some(b'`') && next == Some(b'`'))
                    || (prev == Some(b'"') && next == Some(b'"'))
                    || (prev == Some(b'\'') && next == Some(b'\''))
                {
                    out.pop();
                    i += 7;
                } else if out.ends_with('«') && line[i + 6..].starts_with('»') {
                    out.pop();
                    i += 6 + '»'.len_utf8();
                } else {
                    i += 6;
                }
                // Drop a redundant space before closing punctuation or another space.
                if out.ends_with(' ') && bytes.get(i).is_none_or(|b| matches!(b, b' ' | b'.' | b',' | b';' | b':' | b'!' | b'?' | b')' | b']')) {
                    out.pop();
                }
                while out.ends_with(' ') && bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    let trimmed = out.trim_end();
    let trimmed = trimmed
        .strip_suffix(" —")
        .or_else(|| trimmed.strip_suffix(" –"))
        .or_else(|| trimmed.strip_suffix(" ·"))
        .or_else(|| trimmed.strip_suffix(" -"))
        .unwrap_or(trimmed);
    trimmed.trim_end().to_owned()
}

fn state(v: &Value) -> &'static str {
    if !v.is_object() || v.get("error").is_some() { return "unavailable"; }
    match v["state"].as_str() {
        Some("refused") => "refused",
        Some("unavailable" | "offline" | "unknown") => "unavailable",
        Some("partial" | "limited") => "partial",
        _ if v["truncated"] == true || v["metadataOmitted"] == true || v["eof"] == false
            || v["skippedChars"].as_u64().unwrap_or(0) > 0
            || ["next", "nextSkip", "nextBefore", "nextOffset", "nextCursor"].iter().any(|key|v.get(key).is_some_and(|x| !x.is_null())) => "partial",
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
