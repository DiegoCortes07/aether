#[test]
fn acp_rejects_native_attempts_but_preserves_aether_envelopes() {
    let envelope = r#"{"say":"","calls":[{"tool":"session_read","args":{"sessionId":"fixture"}}]}"#;
    let (p, dir) = fake_acp(r#"
      const chunk = (sessionId, value) => send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update: { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: value } } } });
      if (text === 'unknown-native') {
        send({ jsonrpc: '2.0', method: 'nonexistent/run', id: 97, params: {} });
      } else if (text === 'tool-update') {
        send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: sid, update: { sessionUpdate: 'tool_call_update', toolCallId: 'absent' } } });
      }
      chunk('another-session', 'not part of this reply');
      chunk(sid, text);
      const stopReason = text === 'native-finish' ? 'tool_calls' : text === 'missing-finish' ? undefined : 'end_turn';
      send({ jsonrpc: '2.0', id: msg.id, result: { stopReason } });
    "#);
    let stop = AtomicBool::new(false);
    for prompt in ["unknown-native", "tool-update", "native-finish"] {
        assert_eq!(p.run(prompt, &stop, &limits()).unwrap_err().code, "tool_use", "{prompt}");
    }
    assert_eq!(p.run("missing-finish", &stop, &limits()).unwrap_err().code, "invalid_response");
    let mut streamed = String::new();
    let result = p.run_streaming(envelope, &stop, &limits(), &mut |s| streamed.push_str(s)).unwrap();
    assert_eq!(result.response, envelope);
    assert_eq!(streamed, envelope);
    drop(p);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn acp_accepts_a_long_complete_stream_but_not_a_truncated_finish() {
    let (p, dir) = fake_acp(r#"
      const chunk = (value) => send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: sid, update: { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: value } } } });
      if (text === 'long') {
        for (let i = 0; i < 7000; i++) chunk('a'.repeat(32));
        chunk(' final sentence.');
      } else {
        chunk('{"say":"partial","calls":[]}');
      }
      send({ jsonrpc: '2.0', id: msg.id, result: { stopReason: text === 'long' ? 'end_turn' : text } });
    "#);
    let stop = AtomicBool::new(false);
    for reason in ["max_tokens", "max_turn_requests"] {
        assert_eq!(p.run(reason, &stop, &limits()).unwrap_err().code, "truncated");
    }
    let old_cap = Limits { output_bytes: 1024 * 1024, ..Limits::default() };
    assert_eq!(p.run("long", &stop, &old_cap).unwrap_err().code, "oversize");
    let mut streamed = String::new();
    let reply = p.run_streaming("long", &stop, &Limits::default(), &mut |s| streamed.push_str(s)).unwrap();
    assert_eq!(reply.response, format!("{} final sentence.", "a".repeat(7000 * 32)));
    assert_eq!(streamed, reply.response);
    drop(p);
    std::fs::remove_dir_all(dir).unwrap();
}

/// docs/aether-images.md: the images of a question go before its text, as blocks of the same prompt.
#[test]
fn images_go_as_acp_blocks_before_the_text() {
    let (p, dir) = fake_acp("emitChunk(JSON.stringify(msg.params.prompt)); complete();");
    let _cleanup = Cleanup(dir);
    let images = [crate::aether::images::ImageInput { media_type: "image/png", bytes: b"abc".to_vec() }];
    let reply = p.run_streaming_with_images("¿qué ves?", &images, &AtomicBool::new(false), &limits(), &mut |_| {}).unwrap();
    let seen: serde_json::Value = serde_json::from_str(&reply.response).unwrap();
    assert_eq!(seen, serde_json::json!([{"type": "image", "mimeType": "image/png", "data": "YWJj"}, {"type": "text", "text": "¿qué ves?"}]));
}

/// An agent that does not announce images is not asked about one: the answer would describe a picture it never got.
#[test]
fn images_are_refused_and_not_dropped_when_the_agent_does_not_take_them() {
    let (p, dir) = fake_acp("emitChunk('visto'); complete();");
    let script = dir.join("fake-acp.js");
    let _cleanup = Cleanup(dir);
    let source = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, source.replace("image: true", "image: false")).unwrap();
    let images = [crate::aether::images::ImageInput { media_type: "image/png", bytes: b"abc".to_vec() }];
    let ask = |images: &[crate::aether::images::ImageInput]| p.run_streaming_with_images("¿qué ves?", images, &AtomicBool::new(false), &limits(), &mut |_| {});
    assert_eq!(ask(&images).unwrap_err().code, crate::aether::images::NOT_TAKEN);
    assert_eq!(ask(&[]).unwrap().response, "visto", "words still go");
}
