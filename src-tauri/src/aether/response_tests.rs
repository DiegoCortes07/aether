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