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
    assert!(a.contains("terminal_tail") && !a.contains("Engram") && !a.contains("project_card"));
    for expected in ["memory_search", "IDs 9 · partial", "evidencia derivada", "sesión `s1` · partial", "metadatos; no lectura"] { assert!(b.contains(expected), "{expected}: {b}"); }
    assert!(!b.contains("same fixture"), "no raw payloads in provenance");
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
    assert!(result.contains("project_card · partial") && result.contains("memory_status · unavailable"));
    assert_eq!(result.matches("read_file").count(), 1);
    assert!(result.contains("fuera del contexto del modelo"));
    assert_eq!(Sources::default().finish("Hola.", false, false), "Hola.");
}

#[test]
fn source_rows_have_a_hard_turn_bound_and_ignore_unknown_tools() {
    let mut sources = Sources::default();
    for id in 1..100 {
        sources.record(&call("memory_search"), &serde_json::json!({"state":"available","rows":[{"id":id}]}).to_string());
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
    assert!(cut.contains("Aether · read_file · partial: contenido leído parcialmente (límite de lectura)"), "{cut}");
    assert!(rows("read_file", true, "### lookup 1 (read_file x)\nabc").contains("Aether · read_file · available: contenido leído (acotado)"));
    let listed = rows("list_dir", true, "a\nb\n…[enumeración acotada]");
    assert!(listed.contains("list_dir · partial: entradas enumeradas parcialmente; no contenido de archivos"), "{listed}");
    assert!(rows("list_dir", true, "a\nb").contains("list_dir · available: entradas enumeradas; no contenido de archivos"));
    assert!(rows("search", true, "a.rs:1: x").contains("search · partial: búsqueda acotada; no proyecto completo"));
    let failed = rows("read_file", false, "refused: lectura local no disponible o ruta no permitida");
    assert!(failed.contains("read_file · unavailable: sin contenido consultado") && !failed.contains("lectura local"), "{failed}");
    let mut guard = Sources::default(); guard.local_refused("read_file");
    let refused = guard.finish("R", false, false);
    assert!(refused.contains("Aether · read_file · refused: sin contenido consultado"), "{refused}");
}

#[test]
fn u1_legacy_local_rows_and_zero_tool_answers_are_unchanged() {
    let mut s = Sources::default(); s.local("read_file", true); s.local("terminal_tail", false);
    let text = s.finish("R", false, false);
    assert!(text.contains("read_file · available: contenido leído (acotado)") && text.contains("terminal_tail · unavailable: sin contenido consultado"), "{text}");
    assert_eq!(Sources::default().finish("Hola.", false, false), "Hola.");
}

#[test]
fn u2_ranged_read_rows_follow_the_json_state_without_paths_text_or_arguments() {
    let row = |json: &str| { let mut s = Sources::default(); s.record(&call("read_file"), json); s.finish("R", false, false) };
    let page = |extra: &str| format!(r#"{{"state":"ok","requested":{{"startLine":1,"endLine":9}},"covered":{{"startLine":3,"endLine":5,"startsMidLine":false,"endsMidLine":false}},"text":"SECRET_BODY C:/private","eof":false,{extra}}}"#);
    let complete = row(&page(r#""next":null,"coverage":"complete","reason":null"#));
    assert!(complete.contains("Aether · read_file · available: líneas 3-5 del rango; no el archivo completo"), "{complete}");
    let paged = row(&page(r#""next":"c-0","coverage":"partial","reason":"page_budget""#));
    assert!(paged.contains("read_file · partial: líneas 3-5; falta parte del rango (límite de página)"), "{paged}");
    let scan = row(r#"{"state":"ok","requested":{"startLine":900,"endLine":901},"covered":null,"text":"","eof":false,"next":"c-0","coverage":"partial","reason":"scan_budget"}"#);
    assert!(scan.contains("read_file · partial: sin texto en esta página; el inicio del rango aún no se alcanzó"), "{scan}");
    assert!(row(&page(r#""next":null,"coverage":"partial","reason":"redacted""#)).contains("partial: líneas 3-5; texto enmascarado u omitido"));
    let past = row(r#"{"state":"ok","requested":{"startLine":9,"endLine":9},"covered":null,"text":"","eof":true,"next":null,"coverage":"complete","reason":null}"#);
    assert!(past.contains("read_file · available: sin texto en esta página del rango"), "{past}");
    for refused in [r#"{"state":"refused","reason":"invalid_range"}"#, r#"{"state":"refused","reason":"stale_cursor"}"#, r#"{"state":"refused","reason":"access_denied"}"#, r#"{"state":"refused","reason":"not_text"}"#] {
        let text = row(refused);
        assert!(text.contains("Aether · read_file · refused: sin contenido consultado") && !text.contains("available"), "{text}");
    }
    let io = row(r#"{"state":"unavailable","reason":"io_error"}"#);
    assert!(io.contains("Aether · read_file · unavailable: sin contenido consultado"), "{io}");
    for text in [&complete, &paged, &scan] { assert!(!text.contains("SECRET_BODY") && !text.contains("C:/private") && !text.contains("c-0"), "{text}"); }
    let mut legacy = Sources::default();
    legacy.local_outcome("read_file", true, "### lookup 1 (read_file x)\nabc");
    legacy.record(&call("read_file"), "### lookup 1 (read_file x)\nabc");
    assert_eq!(legacy.finish("R", false, false).matches("read_file").count(), 1, "legacy text keeps its single row");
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
        "claude · sesión `native-root` · actor `child1` · available: búsqueda en la sesión; sin coincidencias en lo consultado, no prueba que no exista",
        "sesión `s2` · partial: búsqueda en la sesión; solo las entradas que coinciden; quedan páginas sin leer",
        "agy · sesión `s3` · refused: capacidad no soportada en esta fuente (sin timeline)",
        "sesión `s4` · unavailable: sin página consultada",
        "actor `referencia omitida`",
    ] { assert!(text.contains(expected), "{expected}: {text}"); }
    assert!(!text.contains("private") && !text.contains("token"));
}

#[test]
fn u5_the_footer_names_each_context_limit_apart_from_a_partial_tool_read() {
    let mut sources = Sources::default();
    sources.record(&call("read_file"), r#"{"state":"ok","covered":{"startLine":1,"endLine":60},"coverage":"partial","reason":"page_budget","eof":false,"next":"c-00000000000000000000000000000000"}"#);
    let plain = sources.finish("R", false, false);
    assert!(plain.contains("read_file · partial: líneas 1-60; falta parte del rango (límite de página)") && !plain.contains("Límite:"), "{plain}");
    sources.clipped();
    let clipped = sources.finish("R", false, false);
    assert!(clipped.contains("Límite: un resultado de herramienta se recortó en su parte central para caber en el contexto del modelo"), "{clipped}");
    assert!(!clipped.contains("fuera del contexto") && !clipped.contains("se acortaron"), "{clipped}");
    let all = sources.finish("R", true, true);
    for limit in ["quedó fuera del contexto del modelo", "se acortaron para caber en el contexto del modelo", "se recortó en su parte central"] { assert!(all.contains(limit), "{limit}: {all}"); }
    assert!(all.contains("read_file · partial"), "the tool-level row stays");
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
    assert!(empty.contains("verification_status · available: sin recibos locales; sin prueba aplicable al estado consultado"), "{empty}");
    let one = row(r#"{"state":"verification_receipts","rows":[{"id":1,"verdict":"passed","excerpt":"SECRET_EXCERPT"}],"truncated":false,"linkage":{"applicable":1,"historical":0,"rows":[{"id":1,"status":"applicable","reason":"snapshot_match"}]}}"#);
    assert!(one.contains("verification_status · available: recibos locales (1 aplicable al estado consultado; solo su veredicto y comando respaldan resultados)"), "{one}");
    assert!(!one.contains("SECRET_EXCERPT"), "{one}");
    let mixed = row(r#"{"state":"verification_receipts","rows":[{"id":1},{"id":2}],"truncated":false,"linkage":{"applicable":1,"historical":2,"rows":[{"id":1,"status":"applicable","reason":"snapshot_match"}]}}"#);
    assert!(mixed.contains("1 aplicable(s) al estado consultado, 2 solo histórico(s)"), "{mixed}");
    let hist = row(r#"{"state":"verification_receipts","rows":[{"id":1}],"truncated":false,"linkage":{"applicable":0,"historical":2,"rows":[{"id":1,"status":"stale","reason":"head_mismatch"}]}}"#);
    assert!(hist.contains("verification_status · available: recibos locales (solo históricos; ninguno aplicable al estado consultado)"), "{hist}");
    let legacy = row(r#"{"state":"verification_receipts","rows":[{"id":1}],"truncated":false}"#);
    assert!(legacy.contains("verification_status · available: recibos locales; solo sus veredictos respaldan resultados"), "{legacy}");
    assert!(row(r#"{"state":"unavailable"}"#).contains("verification_status · unavailable: sin contenido consultado"));
    assert!(row(r#"{"state":"refused","reason":"bad"}"#).contains("verification_status · refused: sin contenido consultado"));
}
