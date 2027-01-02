use super::*;

#[test]
fn latency_buffered_turn_preserves_response_history_and_rejected_turn_snapshot() {
    let answer = "Private answer 🦀".repeat(400);
    let wire = serde_json::json!({"say": answer}).to_string();
    let r = rig(&[&wire], none());
    assert!(r.aether.latency().is_none());
    assert_eq!(r.aether.say("Private request").unwrap().reply, answer);
    let timing = r.aether.latency().expect("completed turn observation");
    assert!(!timing.in_progress);
    assert_eq!(timing.first_chunk_ms, None);
    assert!(timing.first_visible_event_ms.is_some_and(|v| v <= timing.elapsed_ms));
    assert_eq!(timing.call_chains.len(), 1);
    let chain = &timing.call_chains[0];
    assert_eq!((chain.step, chain.retry, chain.engine), (1, false, "agy"));
    assert_eq!(chain.prompt_bytes, r.prompts()[0].len());
    assert_eq!(chain.first_chunk_ms, None);
    assert_eq!(chain.provider_error, None);
    assert_eq!(r.says(), vec![answer.clone()]);
    assert_eq!(r.aether.history().last().unwrap().text, answer);
    let serialized = serde_json::to_value(&timing).unwrap();
    assert_eq!(serialized["firstChunkMs"], serde_json::Value::Null);
    assert!(!serialized.to_string().contains("Private"));
    assert_eq!(r.aether.say("  ").unwrap_err().code, "no_context");
    assert_eq!(r.aether.latency().unwrap(), timing);
    r.aether.say("Next request").unwrap();
    assert_eq!(r.aether.latency().unwrap().call_chains.len(), 1, "one turn, not a growing history");
    assert!(r.host.log.lock().unwrap().is_empty());
}

struct Streaming { target: Arc<Mutex<std::sync::Weak<Aether>>> }
impl Provider for Streaming {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "fixture".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { unreachable!() }
    fn run_streaming(&self, _: &str, _: &AtomicBool, _: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        let aether = self.target.lock().unwrap().upgrade().unwrap();
        let before = aether.latency().expect("turn starts before provider");
        assert!(before.in_progress);
        assert!(before.first_chunk_ms.is_none());
        let other = aether.clone();
        std::thread::spawn(move || other.publish_say("background notification".into(), false)).join().unwrap();
        assert!(aether.latency().unwrap().first_visible_event_ms.is_none(), "background speech is not this turn");
        delta("");
        assert!(aether.latency().unwrap().first_chunk_ms.is_none());
        delta(r#"{"say":"#);
        let after_chunk = aether.latency().unwrap();
        assert!(after_chunk.first_chunk_ms.is_some());
        assert!(after_chunk.first_visible_event_ms.is_none());
        assert_eq!(aether.say("busy request").unwrap_err().code, "busy");
        assert!(aether.latency().unwrap().first_chunk_ms.is_some());
        delta(r#""visible reply"}"#);
        Ok(ProviderReply { response: r#"{"say":"visible reply"}"#.into(), model: "fixture".into(), usage: None })
    }
}

#[test]
fn latency_stream_distinguishes_chunks_and_visible_events_with_reentrant_reads() {
    let target = Arc::new(Mutex::new(std::sync::Weak::new()));
    let provider = Arc::new(Streaming { target: target.clone() });
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let mut r = rig_with(provider, seq, none());
    let events = r.events.clone();
    let link = target.clone();
    Arc::get_mut(&mut r.aether).unwrap().sink = Arc::new(move |event| {
        if matches!(event, AetherEvent::SayDelta { .. }) {
            let aether = link.lock().unwrap().upgrade().unwrap();
            // Reading from another thread inside the sink must not wait on an emitter-held mutex.
            let snapshot = std::thread::spawn(move || aether.latency().unwrap()).join().unwrap();
            assert!(snapshot.in_progress);
            assert!(snapshot.first_visible_event_ms.is_some());
        }
        events.lock().unwrap().push(event.clone());
    });
    *target.lock().unwrap() = Arc::downgrade(&r.aether);
    assert_eq!(r.aether.say("stream").unwrap().reply, "visible reply");
    let timing = r.aether.latency().unwrap();
    assert!(!timing.in_progress);
    assert!(timing.first_chunk_ms.unwrap() <= timing.first_visible_event_ms.unwrap());
    assert!(timing.first_visible_event_ms.unwrap() <= timing.elapsed_ms);
    assert!(timing.call_chains[0].first_chunk_ms.is_some());
    let deltas: String = r.events.lock().unwrap().iter().filter_map(|e| match e {
        AetherEvent::SayDelta { text } => Some(text.clone()), _ => None,
    }).collect();
    assert_eq!(deltas, "visible reply");
    assert_eq!(r.says(), vec!["background notification", "visible reply"]);
}

#[test]
fn a_streamed_answer_gives_signs_and_an_empty_piece_is_none() {
    struct Pieces;
    impl Provider for Pieces {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "fixture".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { unreachable!() }
        fn run_streaming(&self, prompt: &str, _: &AtomicBool, _: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
            delta("");
            // The pieces of one moment say the same.
            if prompt.contains("in pieces") { for piece in [r#"{"say":"#, r#""visible reply""#, "}"] { delta(piece); } }
            Ok(ProviderReply { response: r#"{"say":"visible reply"}"#.into(), model: "fixture".into(), usage: None })
        }
    }
    for (question, signs) in [("stream in pieces", 1), ("stream", 0)] {
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
        let r = rig_with(Arc::new(Pieces), seq, none());
        let events = r.aether.console_events();
        r.aether.say(question).unwrap();
        assert_eq!(events.try_iter().filter(|m| matches!(m, ConsoleMessage::Heard(_))).count(), signs, "{question}");
    }
}

#[test]
fn latency_fallback_labels_the_whole_chain_without_fabricating_chunks() {
    let p = Flaky::new(1, "network");
    let (r, _) = with_deepseek(&p, &[r#"{"say":"fallback answer"}"#], "deepseek");
    assert_eq!(r.aether.say("hello").unwrap().reply, "fallback answer");
    let timing = r.aether.latency().unwrap();
    assert_eq!(timing.call_chains.len(), 1);
    let chain = &timing.call_chains[0];
    assert_eq!((chain.engine, chain.fell_back_from), ("agy", Some("deepseek")));
    assert_eq!(chain.first_chunk_ms, None);
    assert_eq!(chain.provider_error, None);
}

struct Retrying { calls: std::sync::atomic::AtomicUsize }
impl Provider for Retrying {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "fixture".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n % 2 == 0 {
            Err(AssistantError::new("tool_use", "not stored"))
        } else {
            Ok(ProviderReply { response: format!(r#"{{"calls":[{{"tool":"unknown_fixture_tool_{n}","args":{{}}}}]}}"#), model: "fixture".into(), usage: None })
        }
    }
}

#[test]
fn latency_records_native_retry_and_all_twenty_bounded_call_chains() {
    let p = Arc::new(Retrying { calls: std::sync::atomic::AtomicUsize::new(0) });
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let r = rig_with(p.clone(), seq, none());
    let reply = r.aether.say("check").unwrap().reply;
    let timing = r.aether.latency().unwrap();
    assert_eq!(timing.call_chains.len(), MAX_STEPS * 2);
    assert_eq!(p.calls.load(Ordering::SeqCst), MAX_STEPS * 2);
    for (i, pair) in timing.call_chains.chunks_exact(2).enumerate() {
        assert_eq!((pair[0].step, pair[1].step), (i + 1, i + 1));
        assert!(!pair[0].retry && pair[1].retry);
        assert_eq!(pair[0].provider_error, Some("tool_use"));
        assert_eq!(pair[1].provider_error, None);
    }
    assert!(!serde_json::to_string(&timing).unwrap().contains("not stored"));
    assert_eq!(r.says().last(), Some(&reply));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn latency_cancel_errors_and_local_rejection_keep_existing_effects() {
    for code in ["cancelled", "network"] {
        let p = Flaky::new(5, code);
        let r = flaky_rig(&p);
        let reply = r.aether.say("hello").unwrap().reply;
        let timing = r.aether.latency().unwrap();
        assert!(!timing.in_progress);
        assert_eq!(timing.call_chains[0].provider_error, Some(code));
        assert_eq!(r.says().last(), Some(&reply));
        if code == "cancelled" { assert_eq!(reply, "Me detuve."); }
    }
    let r = rig(&[r#"{"say":"must not run"}"#], none());
    r.aether.ask_op(Op::AddRoot { path: r.folder.to_string_lossy().into_owned() }, vec![]);
    let before = r.aether.roots();
    let reply = r.aether.say("no").unwrap().reply;
    assert_eq!(reply, "Cancelado. No hice nada.");
    let timing = r.aether.latency().unwrap();
    assert!(timing.call_chains.is_empty());
    assert_eq!(timing.first_chunk_ms, None);
    assert!(timing.first_visible_event_ms.is_some());
    assert_eq!(r.aether.roots(), before);
    assert!(r.prompts().is_empty());
}

mod aether_core_ergonomics;
mod grounded_followups;
mod mind_latency_bench;
mod quick_answers;
