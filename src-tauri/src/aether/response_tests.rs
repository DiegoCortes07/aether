use super::*;
fn call(tool: &str) -> Call { Call { tool: tool.into(), args: serde_json::json!({"project":"proj-a","sessionId":"s1"}) } }

#[test]
fn terminal_only_and_context_tools_have_different_evidence_for_the_same_answer() {
    let answer = "La rama observada difiere del recuerdo.";
    let mut terminal = Sources::default(); terminal.local("terminal_tail", true);
    let a = terminal.finish(answer, false, false);
    let mut context = Sources::default();
    context.record(&call("memory_search"), r#"{"state":"partial","rows":[{"id":9}],"truncated":true}"#);
    context.record(&call("agent_status"), r#"{"state":"derived_evidence","rows":[]}"#);
    context.record(&call("session_read"), r#"{"source":"claude","content":"same fixture","next":{}}"#);
    context.record(&call("project_card"), r#"{"state":"available","card":"same fixture"}"#);
    let b = context.finish(answer, false, false);
    assert!(a.starts_with(answer) && b.starts_with(answer));
    assert!(a.contains("Terminal alojada (disponible)") && !a.contains("Engram") && !a.contains("Ficha de proyecto"));
    for expected in [
        "Memoria Engram · búsqueda en proyecto `proj-a` (parcial)",
        "Actividad registrada de agentes (disponible): evidencia derivada local",
        "Historial de sesión (Claude, parcial)",
        "Ficha de proyecto (disponible): metadatos; no lectura",
    ] { assert!(b.contains(expected), "{expected}: {b}"); }
    for forbidden in ["#world", "Aether · World", "terminal_tail", "memory_search", "agent_status", "session_read", "project_card", "IDs 9", "sesión `s1`", "same fixture"] {
        assert!(!a.contains(forbidden) && !b.contains(forbidden), "unexpected internal token `{forbidden}`:\na={a}\nb={b}");
    }
}

#[test]
fn provenance_is_bounded_sanitized_and_distinguishes_discovery_from_content() {
    let mut sources = Sources::default();
    let mut c = call("memory_observation"); c.args["project"] = serde_json::json!("C:/private/token");
    sources.record(&c, r#"{"state":"unavailable"}"#);
    sources.record(&call("memory_projects"), r#"{"state":"available"}"#);
    sources.record(&call("memory_status"), r#"{"state":"offline"}"#);
    sources.record(&call("project_card"), r#"{"state":"available","truncated":true}"#);
    for _ in 0..100 { sources.local("read_file", false); }
    let result = sources.finish("Resultado", true, false);
    assert!(!result.contains("C:/private") && result.contains("referencia omitida"));
    assert!(result.contains("descubrimiento/conexión; no recuerdos leídos"));
    assert!(result.contains("Ficha de proyecto (parcial)") && result.contains("Memoria Engram · estado (no disponible)"));
    assert_eq!(result.matches("Lectura de archivos").count(), 1);
    assert!(result.contains("fuera del contexto del modelo"));
    assert_eq!(Sources::default().finish("Hola.", false, false), "Hola.");
}

#[test]
fn source_rows_have_a_hard_turn_bound_and_ignore_unknown_tools() {
    let mut sources = Sources::default();
    for id in 1..=(super::super::MAX_STEPS * 3 + 20) {
        let mut c = call("memory_search");
        c.args["project"] = serde_json::json!(format!("proj-{id}"));
        sources.record(&c, &serde_json::json!({"state":"available","rows":[{"id":id}]}).to_string());
    }
    assert_eq!(sources.rows.len(), super::super::MAX_STEPS * 3);
    let mut empty = Sources::default();
    empty.record(&call("invented_tool"), r#"{"state":"available","project":"secret"}"#);
    assert_eq!(empty.finish("No consulté archivos.", false, false), "No consulté archivos.");
}

#[test]
fn u1_local_outcome_distinguishes_partial_available_unavailable_and_refused() {
    let rows = |tool: &str, ok: bool, text: &str| { let mut s = Sources::default(); s.local_outcome(tool, ok, text); s.finish("R", false, false) };
    let cut = rows("read_file", true, "### lookup 1 (read_file x)\nabc\n…[recortado]");
    assert!(cut.contains("Lectura de archivos (parcial): contenido leído parcialmente (límite de lectura)"), "{cut}");
    assert!(rows("read_file", true, "### lookup 1 (read_file x)\nabc").contains("Lectura de archivos (disponible): contenido leído (acotado)"));
    let listed = rows("list_dir", true, "a\nb\n…[enumeración acotada]");
    assert!(listed.contains("Listado de carpeta (parcial): entradas enumeradas parcialmente; no contenido de archivos"), "{listed}");
    assert!(rows("list_dir", true, "a\nb").contains("Listado de carpeta (disponible): entradas enumeradas; no contenido de archivos"));
    assert!(rows("search", true, "a.rs:1: x").contains("Búsqueda en archivos (parcial): búsqueda acotada; no proyecto completo"));
    let failed = rows("read_file", false, "refused: lectura local no disponible o ruta no permitida");
    assert!(failed.contains("Lectura de archivos (no disponible): sin contenido consultado") && !failed.contains("lectura local"), "{failed}");
    let mut guard = Sources::default();
    let call = Call { tool: "read_file".into(), args: serde_json::json!({"path":"notes.md","startLine":1,"endLine":2}) };
    guard.record(&call, r#"{"state":"refused","reason":"access_denied"}"#);
    let refused = guard.finish("R", false, false);
    assert!(refused.contains("Lectura de archivos (rechazada): sin contenido consultado"), "{refused}");
}

#[test]
fn u1_legacy_local_rows_and_zero_tool_answers_are_unchanged() {
    let mut s = Sources::default(); s.local("read_file", true); s.local("terminal_tail", false);
    let text = s.finish("R", false, false);
    assert!(text.contains("Lectura de archivos (disponible): contenido leído (acotado)") && text.contains("Terminal alojada (no disponible): sin contenido consultado"), "{text}");
    assert_eq!(Sources::default().finish("Hola.", false, false), "Hola.");
}

#[test]
fn u2_ranged_read_rows_follow_the_json_state_without_paths_text_or_arguments() {
    let row = |json: &str| { let mut s = Sources::default(); s.record(&call("read_file"), json); s.finish("R", false, false) };
    let page = |extra: &str| format!(r#"{{"state":"ok","requested":{{"startLine":1,"endLine":9}},"covered":{{"startLine":3,"endLine":5,"startsMidLine":false,"endsMidLine":false}},"text":"SECRET_BODY C:/private","eof":false,{extra}}}"#);
    let complete = row(&page(r#""next":null,"coverage":"complete","reason":null"#));
    assert!(complete.contains("Lectura de archivos (disponible): líneas 3-5 del rango; no el archivo completo"), "{complete}");
    let paged = row(&page(r#""next":"c-0","coverage":"partial","reason":"page_budget""#));
    assert!(paged.contains("Lectura de archivos (parcial): líneas 3-5; falta parte del rango (límite de página)"), "{paged}");
    let scan = row(r#"{"state":"ok","requested":{"startLine":900,"endLine":901},"covered":null,"text":"","eof":false,"next":"c-0","coverage":"partial","reason":"scan_budget"}"#);
    assert!(scan.contains("Lectura de archivos (parcial): sin texto en esta página; el inicio del rango aún no se alcanzó"), "{scan}");
    assert!(row(&page(r#""next":null,"coverage":"partial","reason":"redacted""#)).contains("parcial): líneas 3-5; texto enmascarado u omitido"));
    let past = row(r#"{"state":"ok","requested":{"startLine":9,"endLine":9},"covered":null,"text":"","eof":true,"next":null,"coverage":"complete","reason":null}"#);
    assert!(past.contains("Lectura de archivos (disponible): sin texto en esta página del rango"), "{past}");
    for refused in [r#"{"state":"refused","reason":"invalid_range"}"#, r#"{"state":"refused","reason":"stale_cursor"}"#, r#"{"state":"refused","reason":"access_denied"}"#, r#"{"state":"refused","reason":"not_text"}"#] {
        let text = row(refused);
        assert!(text.contains("Lectura de archivos (rechazada): sin contenido consultado") && !text.contains("disponible"), "{text}");
    }
    let io = row(r#"{"state":"unavailable","reason":"io_error"}"#);
    assert!(io.contains("Lectura de archivos (no disponible): sin contenido consultado"), "{io}");
    for text in [&complete, &paged, &scan] { assert!(!text.contains("SECRET_BODY") && !text.contains("C:/private") && !text.contains("c-0") && !text.contains("read_file"), "{text}"); }
    let mut legacy = Sources::default();
    legacy.local_outcome("read_file", true, "### lookup 1 (read_file x)\nabc");
    legacy.record(&call("read_file"), "### lookup 1 (read_file x)\nabc");
    assert_eq!(legacy.finish("R", false, false).matches("Lectura de archivos").count(), 1, "legacy text keeps its single row");
}

#[test]
fn u4_session_read_rows_tell_capability_actor_empty_search_and_unread_pages_apart() {
    let mut sources = Sources::default();
    let mut read = call("session_read"); read.args["actorId"] = serde_json::json!("child1"); read.args["sessionId"] = serde_json::json!("native-root");
    sources.record(&read, r#"{"source":"claude","view":"search","rows":[],"matches":0,"next":null,"eof":true}"#);
    let mut paged = call("session_read"); paged.args["sessionId"] = serde_json::json!("s2");
    sources.record(&paged, r#"{"source":"claude","view":"search","rows":["entry 1"],"next":7,"eof":false}"#);
    let mut cut = call("session_read"); cut.args["sessionId"] = serde_json::json!("s3");
    sources.record(&cut, r#"{"source":"agy","state":"refused","reason":"unsupported_capability"}"#);
    let mut gone = call("session_read"); gone.args["sessionId"] = serde_json::json!("s4");
    sources.record(&gone, r#"{"error":"session not found"}"#);
    let mut unsafe_actor = call("session_read"); unsafe_actor.args["actorId"] = serde_json::json!("C:/private/token");
    sources.record(&unsafe_actor, r#"{"source":"claude","content":"x","eof":true}"#);
    let text = sources.finish("R", false, false);
    for expected in [
        "Historial de sesión (Claude · subagente, disponible): búsqueda en la sesión; sin coincidencias en lo consultado, no prueba que no exista",
        "Historial de sesión (Claude, parcial): búsqueda en la sesión; solo las entradas que coinciden; quedan páginas sin leer",
        "Historial de sesión (Antigravity, rechazada): capacidad no soportada en esta fuente (sin timeline)",
        "Historial de sesión (Gentle Shell, no disponible): sin página consultada",
        "Historial de sesión (Claude · subagente, disponible): página original acotada; no sesión completa",
    ] { assert!(text.contains(expected), "{expected}: {text}"); }
    for forbidden in ["session_read", "native-root", "child1", "s2", "s3", "s4", "private", "token"] {
        assert!(!text.contains(forbidden), "unexpected internal id `{forbidden}`: {text}");
    }
}

#[test]
fn u5_the_footer_names_each_context_limit_apart_from_a_partial_tool_read() {
    let mut sources = Sources::default();
    sources.record(&call("read_file"), r#"{"state":"ok","covered":{"startLine":1,"endLine":60},"coverage":"partial","reason":"page_budget","eof":false,"next":"c-00000000000000000000000000000000"}"#);
    let plain = sources.finish("R", false, false);
    assert!(plain.contains("Lectura de archivos (parcial): líneas 1-60; falta parte del rango (límite de página)") && !plain.contains("Límite:"), "{plain}");
    sources.clipped();
    let clipped = sources.finish("R", false, false);
    assert!(clipped.contains("Límite: un resultado de herramienta se recortó en su parte central para caber en el contexto del modelo"), "{clipped}");
    assert!(!clipped.contains("fuera del contexto") && !clipped.contains("se acortaron"), "{clipped}");
    let all = sources.finish("R", true, true);
    for limit in ["quedó fuera del contexto del modelo", "se acortaron para caber en el contexto del modelo", "se recortó en su parte central"] { assert!(all.contains(limit), "{limit}: {all}"); }
    assert!(all.contains("Lectura de archivos (parcial)"), "the tool-level row stays");
}

#[test]
fn u5_a_partial_stop_names_its_limit_and_keeps_the_real_rows() {
    let mut sources = Sources::default();
    assert!(sources.is_empty());
    assert_eq!(sources.finish("x", false, false), "x");
    sources.record(&call("read_file"), r#"{"state":"ok","covered":{"startLine":1,"endLine":9},"coverage":"partial","reason":"page_budget","next":"c-1"}"#);
    assert!(!sources.is_empty());
}

#[test]
fn u6_footer_reports_receipts_omitted_for_space() {
    let mut sources = Sources::default();
    sources.record(&call("verification_status"), r#"{"state":"verification_receipts","rows":[],"truncated":true,"linkage":{"applicable":0,"historical":0,"rows":[]}}"#);
    let reply = sources.finish("R", false, false);
    assert!(reply.contains("recibos locales omitidos por espacio; sin prueba aplicable al estado consultado"), "{reply}");
    assert!(!reply.contains("sin recibos locales"), "{reply}");
}

#[test]
fn u6_verification_status_rows_distinguish_applicable_historical_and_empty_receipts() {
    let row = |json: &str| { let mut s = Sources::default(); s.record(&call("verification_status"), json); s.finish("R", false, false) };
    let empty = row(r#"{"state":"verification_receipts","rows":[],"truncated":false,"linkage":{"applicable":0,"historical":0,"rows":[]}}"#);
    assert!(empty.contains("Recibos de verificación (disponible): sin recibos locales; sin prueba aplicable al estado consultado"), "{empty}");
    let one = row(r#"{"state":"verification_receipts","rows":[{"id":1,"verdict":"passed","excerpt":"SECRET_EXCERPT"}],"truncated":false,"linkage":{"applicable":1,"historical":0,"rows":[{"id":1,"status":"applicable","reason":"snapshot_match"}]}}"#);
    assert!(one.contains("Recibos de verificación (disponible): recibos locales (1 aplicable al estado consultado; solo su veredicto y comando respaldan resultados)"), "{one}");
    assert!(!one.contains("SECRET_EXCERPT") && !one.contains("verification_status"), "{one}");
    let mixed = row(r#"{"state":"verification_receipts","rows":[{"id":1},{"id":2}],"truncated":false,"linkage":{"applicable":1,"historical":2,"rows":[{"id":1,"status":"applicable","reason":"snapshot_match"}]}}"#);
    assert!(mixed.contains("1 aplicable(s) al estado consultado, 2 solo histórico(s)"), "{mixed}");
    let hist = row(r#"{"state":"verification_receipts","rows":[{"id":1}],"truncated":false,"linkage":{"applicable":0,"historical":2,"rows":[{"id":1,"status":"stale","reason":"head_mismatch"}]}}"#);
    assert!(hist.contains("Recibos de verificación (disponible): recibos locales (solo históricos; ninguno aplicable al estado consultado)"), "{hist}");
    let legacy = row(r#"{"state":"verification_receipts","rows":[{"id":1}],"truncated":false}"#);
    assert!(legacy.contains("Recibos de verificación (disponible): recibos locales; solo sus veredictos respaldan resultados"), "{legacy}");
    assert!(row(r#"{"state":"unavailable"}"#).contains("Recibos de verificación (no disponible): sin contenido consultado"));
    assert!(row(r#"{"state":"refused","reason":"bad"}"#).contains("Recibos de verificación (rechazada): sin contenido consultado"));
}

#[test]
fn finish_strips_stray_world_tags_and_duplicate_footers_without_touching_code_fences_or_urls() {
    let mut sources = Sources::default();
    sources.record(&call("git_status"), r#"{"state":"available","fetched":false}"#);
    let raw = "El agente trabaja en la rama principal (#world).\n#World\n\n### Fuentes consultadas (este turno)\n- Aether · World\n- git_status";
    let finished = sources.finish(raw, false, false);
    assert!(finished.starts_with("El agente trabaja en la rama principal.\n\n### Fuentes consultadas (este turno)\n- Estado de Git (disponible):"), "{finished}");
    assert!(!finished.to_ascii_lowercase().contains("#world"), "{finished}");
    assert!(!finished.contains("Aether · World") && !finished.contains("git_status"), "{finished}");
    assert_eq!(finished.matches("### Fuentes consultadas (este turno)").count(), 1, "{finished}");

    let with_url_and_code = "Revisa https://example.com/docs#world y el ejemplo:\n```md\n#world\n```";
    assert_eq!(Sources::default().finish(with_url_and_code, false, false), with_url_and_code);
    let quoted = "Limpia etiquetas como «#world» o `#world` sin dejar comillas vacías.";
    let cleaned = Sources::default().finish(quoted, false, false);
    assert!(!cleaned.contains("#world") && !cleaned.contains("«»") && !cleaned.contains("``"), "{cleaned}");
}

#[test]
fn purpose_read_and_pagination_cursors_record_provenance_and_partial_state() {
    let mut avail = Sources::default();
    assert!(avail.is_empty());
    avail.record(&call("purpose_read"), r#"{"untrusted":true,"items":[{"id":1,"detail":"x"}],"nextBefore":null,"nextCursor":null}"#);
    assert!(!avail.is_empty(), "purpose_read must populate Sources so native_turn sees non-empty provenance");
    let out = avail.finish("Resumen.", false, false);
    assert!(out.contains("Propósitos y decisiones guardadas (disponible):"), "{out}");

    for payload in [
        r#"{"untrusted":true,"items":[{"id":1}],"nextBefore":1,"nextCursor":null}"#,
        r#"{"untrusted":true,"items":[{"id":1}],"nextBefore":null,"nextCursor":"100:1"}"#,
        r#"{"untrusted":true,"id":1,"detail":"abc","nextOffset":3}"#,
    ] {
        let mut s = Sources::default();
        s.record(&call("purpose_read"), payload);
        let text = s.finish("Resumen.", false, false);
        assert!(text.contains("Propósitos y decisiones guardadas (parcial):"), "{payload} -> {text}");
    }

    let mut hist = Sources::default();
    hist.record(&call("chat_history"), r#"{"state":"ok","turns":[],"nextBefore":42}"#);
    assert!(hist.finish("R", false, false).contains("Historial de este chat (parcial):"));
}

#[test]
fn history_search_receipts_describe_only_the_source_read_and_do_not_echo_the_query() {
    let query = Call { tool: "chat_history".into(), args: serde_json::json!({"query":"private-needle"}) };
    let mut sources = Sources::default();
    sources.record(&query, r#"{"state":"partial","scanned":120,"turns":[],"nextBefore":17}"#);
    let text = sources.finish("R", false, false);
    assert!(text.contains("Historial de este chat (parcial): búsqueda en mensajes guardados"), "{text}");
    assert!(!text.contains("private-needle") && !text.contains("fallos del motor"), "{text}");
    sources.record(&call("chat_history"), r#"{"state":"ok","turns":[],"engineFailures":[]}"#);
    assert!(sources.finish("R", false, false).contains("turnos guardados y fallos del motor registrados"));
}

#[test]
fn conversation_recall_records_provenance_and_distinguishes_complete_paged_incomplete_and_unavailable() {
    let mut complete = Sources::default();
    assert!(complete.is_empty());
    complete.record(&call("conversation_recall"), r#"{"state":"historical_excerpt","untrusted":true,"incomplete":false,"offset":0,"nextOffset":null,"text":"SECRET_ORIGINAL_TEXT"}"#);
    assert!(!complete.is_empty(), "recall-only turns must populate Sources");
    let out = complete.finish("Respuesta.", false, false);
    assert!(out.contains("### Fuentes consultadas (este turno)"), "{out}");
    assert!(out.contains("Originales recordados (disponible):"), "{out}");
    assert!(!out.contains("SECRET_ORIGINAL_TEXT") && !out.contains("conversation_recall"), "{out}");

    let mut paged = Sources::default();
    paged.record(&call("conversation_recall"), r#"{"state":"historical_excerpt","untrusted":true,"incomplete":false,"offset":0,"nextOffset":1200,"text":"SECRET_PAGE"}"#);
    let paged_out = paged.finish("Respuesta.", false, false);
    assert!(paged_out.contains("Originales recordados (parcial):") && paged_out.contains("quedan páginas sin leer"), "{paged_out}");
    assert!(!paged_out.contains("SECRET_PAGE") && !paged_out.contains("1200"), "{paged_out}");

    let mut incomplete = Sources::default();
    incomplete.record(&call("conversation_recall"), r#"{"state":"historical_excerpt","untrusted":true,"incomplete":true,"offset":0,"nextOffset":null,"text":"REDACTED"}"#);
    let inc_out = incomplete.finish("Respuesta.", false, false);
    assert!(inc_out.contains("Originales recordados (parcial):") && inc_out.contains("incompleto"), "{inc_out}");

    let mut inc_paged = Sources::default();
    inc_paged.record(&call("conversation_recall"), r#"{"state":"historical_excerpt","untrusted":true,"incomplete":true,"offset":0,"nextOffset":500,"text":"REDACTED"}"#);
    let inc_paged_out = inc_paged.finish("Respuesta.", false, false);
    assert!(inc_paged_out.contains("Originales recordados (parcial):") && inc_paged_out.contains("incompleto") && inc_paged_out.contains("quedan páginas sin leer"), "{inc_paged_out}");

    let mut unavail = Sources::default();
    unavail.record(&call("conversation_recall"), r#"{"state":"unavailable"}"#);
    assert!(unavail.finish("R", false, false).contains("Originales recordados (no disponible): sin contenido consultado"));

    let mut refused = Sources::default();
    refused.record(&call("conversation_recall"), r#"{"state":"refused"}"#);
    assert!(refused.finish("R", false, false).contains("Originales recordados (rechazada): sin contenido consultado"));
}
