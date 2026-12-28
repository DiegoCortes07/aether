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

/// A live subscription can wrap the typed search in a payload-free code-mode
/// frame. A warning and preliminary commentary are not the final answer.
#[test]
fn codex_live_search_requires_a_real_search_inside_balanced_frames() {
    let frame = |phase, id| json!({"type":phase, "item":{"type":"tool_call","tool":"exec","id":id}});
    let events = vec![
        json!({"type":"thread.started"}),
        json!({"type":"item.completed","item":{"id":"w","type":"error","severity":"warning","message":"private"}}),
        json!({"type":"turn.started"}),
        frame("item.started","wrap"),
        json!({"type":"item.started","item":{"id":"s","type":"web_search","call_id":"call","query":"","action":{"type":"other"}}}),
        json!({"type":"item.completed","item":{"id":"s","type":"web_search","call_id":"call","query":"eclipse",
            "action":{"type":"search","query":"eclipse"},"results":[{"title":"NASA","url":"https://science.nasa.gov/eclipses/"}]}}),
        frame("item.completed","wrap"),
        json!({"type":"item.completed","item":{"id":"m","type":"agent_message","phase":"final_answer","text":"A total eclipse."}}),
        json!({"type":"turn.completed"}),
    ];
    let parse = |events: &[Value]| parse_stream(events.iter().map(Value::to_string).collect::<Vec<_>>().join("\n").as_bytes());
    let answer = parse(&events).unwrap();
    assert_eq!(answer.summary, "A total eclipse.");
    assert_eq!(answer.sources[0].1, "https://science.nasa.gov/eclipses/");
    for (i, key, bad) in [
        (1, "severity", json!("error")), (3, "command", json!("echo")),
        (3, "id", json!("s")), (3, "tool", json!("shell")), (4, "action", json!({"type":"open_page"})),
        (5, "action", json!({"type":"other"})), (5, "call_id", json!("another")),
        (6, "id", json!("different")), (7, "phase", json!("commentary")),
    ] {
        let mut malformed = events.clone();
        malformed[i]["item"][key] = bad;
        assert!(parse(&malformed).is_err(), "{i}/{key}");
    }
    for i in [3, 5, 6] {
        let mut malformed = events.clone();
        malformed.remove(i);
        assert!(parse(&malformed).is_err(), "without event {i}");
    }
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
fn isolated_search_supports_up_to_three_searches_merges_action_sources_and_ignores_noise() {
    let raw = [
        "non-json startup banner".to_owned(),
        line(json!({"type":"thread.started","thread_id":"t"})),
        line(json!({"type":"turn.started","turn_id":"u"})),
        line(json!({"type":"item.completed","item":{"type":"error","id":"n","message":"startup notice"}})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s1","query":"",
            "action":{"type":"search","query":"google ai ultra","sources":[
                {"title":"Local bad","url":"http://localhost/private"},
                {"title":"","url":"https://one.google.com/about/google-ai-plans/"}
            ]}}})),
        line(json!({"type":"item.completed","item":{"type":"agent_message","id":"m0","text":"stale answer before second search"}})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s2","query":"google ai ultra benefits",
            "action":{"type":"search","query":"google ai ultra benefits","sources":[{"title":"Google AI Plans","url":"https://one.google.com/about/google-ai-plans/"}]},
            "results":[{"title":"Gemini Ultra","url":"https://gemini.google/subscriptions/"}]}})),
        line(json!({"type":"item.completed","item":{"type":"agent_message","id":"m","text":"Google AI Ultra incluye acceso ampliado."}})),
        line(json!({"type":"turn.completed","usage":{"input_tokens":2,"output_tokens":3}})),
        line(json!({"type":"telemetry.after","ignored":true})),
    ].join("\n");
    let parsed = parse_stream(raw.as_bytes()).unwrap();
    assert_eq!(parsed.summary, "Google AI Ultra incluye acceso ampliado.");
    assert_eq!(parsed.sources, vec![
        ("Google AI Plans".to_owned(), "https://one.google.com/about/google-ai-plans/".to_owned()),
        ("Gemini Ultra".to_owned(), "https://gemini.google/subscriptions/".to_owned()),
    ]);

    // A stale message before a second search must not pass when no post-search answer arrives.
    let stale_only = [
        line(json!({"type":"thread.started"})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s1","query":"q1"}})),
        line(json!({"type":"item.completed","item":{"type":"agent_message","id":"m0","text":"stale"}})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s2","query":"q2"}})),
        line(json!({"type":"turn.completed"})),
    ].join("\n");
    assert_eq!(parse_stream(stale_only.as_bytes()).unwrap_err().code, "invalid_response");
}

#[test]
fn isolated_search_rejects_other_tools_excessive_searches_empty_frames_and_failed_turns() {
    let other_tool = stream_with(&[
        json!({"type":"web_search","id":"s","query":"clima de Marte"}),
        json!({"type":"command_execution","id":"x"}),
        json!({"type":"agent_message","id":"m","text":"ok"}),
    ], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&other_tool).unwrap_err().code, "tool_use");

    let four_searches = stream_with(&[
        json!({"type":"web_search","id":"s1","query":"q1"}),
        json!({"type":"web_search","id":"s2","query":"q2"}),
        json!({"type":"web_search","id":"s3","query":"q3"}),
        json!({"type":"web_search","id":"s4","query":"q4"}),
        json!({"type":"agent_message","id":"m","text":"ok"}),
    ], json!({"type":"turn.completed"}));
    assert_eq!(parse_stream(&four_searches).unwrap_err().code, "tool_use");

    let empty_frame = [
        line(json!({"type":"thread.started"})),
        line(json!({"type":"item.started","item":{"type":"tool_call","tool":"exec","id":"empty"}})),
        line(json!({"type":"item.completed","item":{"type":"tool_call","tool":"exec","id":"empty"}})),
        line(json!({"type":"item.completed","item":{"type":"web_search","id":"s","query":"q"}})),
        line(json!({"type":"item.completed","item":{"type":"agent_message","id":"m","text":"ok"}})),
        line(json!({"type":"turn.completed"})),
    ].join("\n");
    assert_eq!(parse_stream(empty_frame.as_bytes()).unwrap_err().code, "tool_use");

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

#[test]
fn exec_frame_allows_benign_metadata_and_updates_but_rejects_payload_keys_or_errors() {
    let valid = [
        line(json!({"type":"thread.started"})),
        line(json!({"type":"turn.started"})),
        line(json!({"type":"item.started","item":{"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","status":"in_progress"}})),
        line(json!({"type":"item.updated","item":{"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","status":"running"}})),
        line(json!({"type":"item.started","item":{"id":"s","type":"web_search","call_id":"sc1","query":"","action":{"type":"other"}}})),
        line(json!({"type":"item.updated","item":{"id":"s","type":"web_search","call_id":"sc1","query":"","action":{"type":"other","query":""}}})),
        line(json!({"type":"item.completed","item":{"id":"s","type":"web_search","call_id":"sc1","query":"eclipse",
            "action":{"type":"search","query":"eclipse","sources":[{"title":"NASA","url":"https://science.nasa.gov/eclipses/","snippet":"El eclipse solar total de abril de 2024 ocurrió el 8 de abril y fue visible en México, Estados Unidos y Canadá."}]}}})),
        line(json!({"type":"item.completed","item":{"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","status":"completed"}})),
        line(json!({"type":"item.completed","item":{"id":"m","type":"agent_message","phase":"final_answer","text":"Resumen breve."}})),
        line(json!({"type":"turn.completed"})),
    ];
    let parsed = parse_stream(valid.join("\n").as_bytes()).unwrap();
    assert_eq!(parsed.snippets.len(), 1);
    let evidence = web_research::native_evidence_with_snippets(&parsed.summary, &parsed.snippets, parsed.sources, None).unwrap();
    assert!(web_research::is_substantive(&evidence.summary), "{}", evidence.summary);
    assert!(evidence.summary.contains("8 de abril"));

    for bad_frame in [
        json!({"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","status":"failed"}),
        json!({"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","code":"console.log(1)"}),
        json!({"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","args":["--help"]}),
        json!({"type":"tool_call","tool":"exec","id":"wrap","call_id":"fc1","command":"ls"}),
    ] {
        let mut events = valid.clone();
        events[3] = line(json!({"type":"item.updated","item":bad_frame}));
        assert_eq!(parse_stream(events.join("\n").as_bytes()).unwrap_err().code, "tool_use");
    }

    let mut mismatched = valid.clone();
    mismatched[7] = line(json!({"type":"item.completed","item":{"type":"tool_call","tool":"exec","id":"wrap","call_id":"other","status":"completed"}}));
    assert_eq!(parse_stream(mismatched.join("\n").as_bytes()).unwrap_err().code, "tool_use");

    let mut find_in_page = valid.clone();
    find_in_page[6] = line(json!({"type":"item.completed","item":{"id":"s","type":"web_search","call_id":"sc1","query":"eclipse","action":{"type":"find_in_page"}}}));
    assert_eq!(parse_stream(find_in_page.join("\n").as_bytes()).unwrap_err().code, "tool_use");
}
