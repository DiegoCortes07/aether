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
