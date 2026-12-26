use super::*;
use serde_json::json;

fn line(value: Value) -> String { value.to_string() }

fn search_stream(search: Value, summary: &str) -> Vec<u8> {
    [
        line(json!({"type":"thread.started","thread_id":"t"})),
        line(json!({"type":"turn.started","turn_id":"u"})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s","query":"web search query","results":search}})),
        line(json!({"type":"item.completed","item":{"type":"agent_message","id":"m","text":summary}})),
        line(json!({"type":"turn.completed","usage":{"input_tokens":2,"output_tokens":3}})),
    ].join("\n").into_bytes()
}

fn stream_with(items: &[Value], tail: Value) -> Vec<u8> {
    let mut events = vec![line(json!({"type":"thread.started","thread_id":"t"})), line(json!({"type":"turn.started","turn_id":"u"}))];
    events.extend(items.iter().cloned().map(|item| line(json!({"type":"item.completed","item":item}))));
    events.push(line(tail));
    events.join("\n").into_bytes()
}

#[test]
fn search_actions_cannot_be_page_reads_failed_searches_or_an_answer_from_before_the_search() {
    let search = json!({"type":"web_search","id":"s","query":"Marte","action":{"type":"search"}});
    let message = json!({"type":"agent_message","id":"m","text":"OK"});
    for items in [
        vec![json!({"type":"web_search","id":"s","query":"Marte","action":{"type":"open_page"}}), message.clone()],
        vec![json!({"type":"web_search","id":"s","query":"Marte","status":"failed"}), message.clone()],
        vec![message.clone(), search.clone()],
        vec![search.clone(), search.clone(), message.clone()],
    ] {
        assert!(parse_stream(&stream_with(&items, json!({"type":"turn.completed"}))).is_err());
    }
}

#[test]
fn completed_web_search_accepts_structured_result_metadata_only() {
    let parsed = parse_stream(&search_stream(json!([
        {"title":"NASA Mars","url":"https://science.nasa.gov/mars/","snippet":"red planet"}
    ]), "Marte tiene una atmósfera tenue. Visita https://invented.example/")).unwrap();
    assert_eq!(parsed.summary, "Marte tiene una atmósfera tenue. Visita https://invented.example/");
    assert_eq!(parsed.sources, vec![("NASA Mars".to_owned(), "https://science.nasa.gov/mars/".to_owned())]);
    let evidence = web_research::native_evidence(&parsed.summary, parsed.sources, None).unwrap();
    assert_eq!(evidence.sources[0].url, "https://science.nasa.gov/mars/");
    assert!(!evidence.summary.contains("invented.example"));
}

#[test]
fn old_web_search_without_structured_results_keeps_safe_prose_without_sources() {
    let parsed = parse_stream(&search_stream(Value::Null, "La respuesta vieja sigue siendo útil.")).unwrap();
    assert_eq!(parsed.summary, "La respuesta vieja sigue siendo útil.");
    assert!(parsed.sources.is_empty());
}

#[test]
fn isolated_search_rejects_other_tools_multiple_searches_and_failed_turns() {
    let other_tool = stream_with(&[
        json!({"type":"web_search","id":"s","query":"clima de Marte"}),
        json!({"type":"command_execution","id":"x"}),
        json!({"type":"agent_message","id":"m","text":"ok"}),
    ], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&other_tool).unwrap_err().code, "tool_use");

    let two_searches = stream_with(&[
        json!({"type":"web_search","id":"s1","query":"clima de Marte"}),
        json!({"type":"web_search","id":"s2","query":"temperatura de Marte"}),
        json!({"type":"agent_message","id":"m","text":"ok"}),
    ], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&two_searches).unwrap_err().code, "tool_use");

    let failed = [
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s","query":"clima"}})),
        line(json!({"type":"turn.failed","error":{"message":"private account detail"}})),
    ].join("\n");
    let error = parse_stream(failed.as_bytes()).unwrap_err();
    assert_eq!(error.code, "provider");
    assert!(!error.message.contains("private account detail"));
}

#[test]
fn isolated_search_requires_a_search_and_a_completed_nonempty_message() {
    let missing_search = stream_with(&[json!({"type":"agent_message","id":"m","text":"answer"})], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&missing_search).unwrap_err().code, "provider");
    let no_message = stream_with(&[json!({"type":"web_search","id":"s","query":"topic"})], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&no_message).unwrap_err().code, "invalid_response", "a completed turn also needs a message");
    let no_answer = stream_with(&[json!({"type":"web_search","id":"s","query":"topic"}), json!({"type":"agent_message","id":"m","text":"   "})], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&no_answer).unwrap_err().code, "invalid_response");
}
