use super::*;

#[test]
fn codex_thread_totals_count_each_turn_once() {
    // Only the input sequence and final cache value are observations. Intervening
    // cache shares and output are synthetic; both are thread totals too.
    let (runner, dir) = fake(&format!(r#"
        const path = __dirname + '/step';
        const n = fs.existsSync(path) ? Number(fs.readFileSync(path, 'utf8')) : 0;
        fs.writeFileSync(path, String(n + 1));
        const input_tokens = [41877,94491,157903,232136,317210,413143,519957,637689,766359][n];
        emit({{type:'thread.started', thread_id:'{THREAD_ID}'}});
        msg('m','ok');
        const usage = {{input_tokens, cached_input_tokens:Math.floor(input_tokens * 526336 / 637689), output_tokens:6*(n+1)}};
        emit({{type:'turn.completed',usage}});
        emit({{type:'turn.completed',usage}});
    "#));
    let req = request(&config(), 2, Duration::from_secs(20));
    let mut resume = None;
    let mut turns = Vec::new();
    for _ in 0..9 {
        let session = NativeSession::new(resume);
        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
        resume = session.observed();
        assert_eq!(resume.as_deref(), Some(THREAD_ID));
        turns.push(answer.usage.unwrap());
    }
    assert_eq!(std::fs::read_to_string(dir.0.join("step")).unwrap(), "9");
    let eight = &turns[..8];
    assert_eq!(eight.iter().map(|u| u.input.unwrap()).sum::<u64>(), 637_689);
    assert_eq!(eight.iter().map(|u| u.cache_read.unwrap()).sum::<u64>(), 526_336);
    assert_eq!(eight.iter().map(|u| u.cache_miss.unwrap()).sum::<u64>(), 111_353);
    assert_eq!(eight.iter().map(|u| u.output.unwrap()).sum::<u64>(), 48);
    assert_eq!(turns[7].input, Some(117_732));
    assert_eq!(turns[8].input, Some(128_670));
}

#[test]
fn codex_exact_resume_without_a_baseline_cannot_bill_history_as_this_turn() {
    let (runner, _dir) = fake(&format!(
        "emit({{type:'thread.started', thread_id:'{THREAD_ID}'}}); msg('m','ok'); done();"
    ));
    let session = NativeSession::new(Some(THREAD_ID.to_owned()));
    let req = request(&config(), 2, Duration::from_secs(20));
    let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
    assert!(!answer.usage.unwrap_or_default().reports_tokens());
}

#[test]
fn a_stale_or_failed_resume_cannot_leave_a_usable_baseline() {
    let (runner, _dir) = fake(&format!(r#"
        emit({{type:'thread.started', thread_id:'{THREAD_ID}'}});
        if (input.trim() === 'conflict') emit({{type:'thread.started', thread_id:'{ASSISTANT_ID}'}});
        if (input.trim() === 'fail') emit({{type:'turn.failed'}});
        else {{ msg('m','ok'); done(); }}
    "#));
    let run = |scope, prompt: &str| {
        let mut session = NativeSession::new(Some(THREAD_ID.to_owned()));
        session.meter_scope = scope;
        let mut req = request(&config(), 2, Duration::from_secs(20));
        req.system = "";
        req.prompt = prompt;
        let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);
        if prompt == "conflict" {
            assert!(session.observed().is_none());
            assert!(session.timing.lock().unwrap().unwrap().resume_us.is_none());
        }
        result.map(|answer| answer.usage.unwrap_or_default().input)
    };
    assert_eq!(run(1, "first").unwrap(), None);
    assert_eq!(run(1, "same total").unwrap(), Some(0));
    assert_eq!(run(2, "different chat").unwrap(), None);
    assert!(run(2, "fail").is_err());
    assert_eq!(run(2, "after failure").unwrap(), None);
    assert_eq!(run(2, "conflict").unwrap(), None);
    assert_eq!(run(2, "after conflict").unwrap(), None);
}

#[test]
fn a_reset_gap_or_changed_scope_does_not_reassign_prior_tokens() {
    let (runner, _dir) = fake(&format!(r#"
        emit({{type:'thread.started', thread_id:'{THREAD_ID}'}});
        msg('m','ok');
        emit({{type:'turn.completed', ...JSON.parse(input)}});
    "#));
    let run = |resume: bool, model: &str, report: Value| {
        let session = NativeSession::new(resume.then(|| THREAD_ID.to_string()));
        let mut req = request(&config(), 2, Duration::from_secs(20));
        let prompt = report.to_string();
        req.system = "";
        req.prompt = &prompt;
        req.model = Some(model);
        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
        assert_eq!(answer.text, "ok");
        answer.usage.unwrap_or_default()
    };
    let initial = json!({"usage":{"input_tokens":150, "output_tokens":20, "cached_input_tokens":100}});
    assert_eq!(run(false, "m", initial.clone()).cache_miss, Some(50));
    let reset = run(true, "m", json!({"usage":{"input_tokens":10, "output_tokens":22}}));
    assert_eq!((reset.input, reset.output, reset.cache_read), (None, Some(2), None));
    let next = run(true, "m", json!({"usage":{"input_tokens":25, "output_tokens":24, "cached_input_tokens":12}}));
    assert_eq!((next.input, next.output, next.cache_read, next.cache_miss), (Some(15), Some(2), None, None));
    assert!(!run(true, "m", json!({})).reports_tokens());
    assert!(!run(true, "m", initial.clone()).reports_tokens());
    assert!(!run(true, "other", initial.clone()).reports_tokens());
    assert!(!run(true, "m", initial).reports_tokens());
    let explicit = run(true, "m", json!({
        "usage":{"input_tokens":200, "cached_input_tokens":128, "output_tokens":25},
        "turn_usage":{"input_tokens":36, "cached_input_tokens":18}
    }));
    assert_eq!((explicit.input, explicit.cache_read, explicit.cache_miss, explicit.output),
        (Some(36), Some(18), Some(18), Some(5)));
    let only_turn = run(true, "m", json!({"turn_usage":{"input_tokens":0, "output_tokens":3}}));
    assert_eq!((only_turn.input, only_turn.output, only_turn.cache_read), (Some(0), Some(3), None));
    assert!(!run(true, "m", json!({"usage":{"input_tokens":500}})).reports_tokens());
}

#[test]
fn timing_distinguishes_setup_exact_resume_visible_text_and_failure() {
    let (runner, _dir) = fake(&format!(r#"
        emit({{type:'thread.started', thread_id:'{THREAD_ID}'}});
        if (input.includes('FAIL')) emit({{type:'turn.failed', error:{{message:'private'}}}});
        else {{ msg('1',' '); msg('2','ok'); done(); }}
    "#));
    let mut req = request(&config(), 2, Duration::from_secs(20));
    for (resume, fail) in [(false, false), (true, false), (true, true)] {
        let session = NativeSession::new(resume.then(|| THREAD_ID.to_string()));
        if fail { req.prompt = "FAIL"; }
        let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);
        assert_eq!(result.is_err(), fail);
        let timing = session.timing.lock().unwrap().unwrap();
        assert_eq!((timing.resumed, timing.failed), (resume, fail));
        assert_eq!(timing.resume_us.is_some(), resume);
        assert_eq!(timing.first_text_us.is_none(), fail);
        let ready = timing.setup_us.unwrap() + timing.resume_us.unwrap_or_default();
        assert!(ready <= timing.first_text_us.unwrap_or(timing.total_us));
        assert!(timing.first_text_us.unwrap_or_default() <= timing.total_us);
        let report = serde_json::to_string(&timing).unwrap();
        for secret in [THREAD_ID, TOKEN, LABEL, req.prompt, "private", "ok"] {
            assert!(!report.contains(secret));
        }
    }
}

/// Opt-in local comparison. Each pair uses the same Node stand-in, metering
/// book and request, but a newly constructed runner, as in Aether.
#[test]
#[ignore = "synthetic stage-1 latency comparison: starts 40 local Node children"]
fn compare_cold_and_exact_resume() {
    const N: usize = 20;
    let (_runner, dir) = fake(r#"
        const resumed = argv.includes('resume');
        const thread_id = resumed ? argv[argv.indexOf('resume') + 1] : require('crypto').randomUUID();
        emit({type:'thread.started', thread_id});
        msg('m','ok');
        const n = resumed ? 2 : 1;
        const usage = {input_tokens:100*n, cached_input_tokens:40*n, output_tokens:2*n};
        emit({type:'turn.completed', usage});
    "#);
    let counters = Arc::new(Counters::default());
    let req = request(&config(), 2, Duration::from_secs(20));
    let mut cohorts = [Vec::new(), Vec::new()];
    for _ in 0..N {
        let mut resume = None;
        for samples in &mut cohorts {
            let runner = with(&dir.0, &dir.0.join("fake-codex.js").to_string_lossy())
                .with_counters(counters.clone());
            let session = NativeSession::new(resume);
            let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
            resume = Some(session.observed().unwrap());
            let usage = answer.usage.unwrap();
            assert_eq!((usage.input, usage.cache_read, usage.output), (Some(100), Some(40), Some(2)));
            let sample = session.timing.lock().unwrap().unwrap();
            assert_eq!(sample.resume_us.is_some(), sample.resumed);
            assert!(!sample.failed);
            samples.push(sample);
        }
    }
    for (name, samples) in ["cold", "resumed"].into_iter().zip(cohorts) {
        let percentiles = |mut values: Vec<u64>| {
            if values.is_empty() { return None; }
            assert_eq!(values.len(), N);
            values.sort_unstable();
            Some((values[N / 2 - 1], values[(N * 95).div_ceil(100) - 1]))
        };
        eprintln!("{name} n={N} microseconds (p50,p95) setup={:?} resume={:?} first={:?} total={:?}",
            percentiles(samples.iter().map(|s| s.setup_us.unwrap()).collect()),
            percentiles(samples.iter().filter_map(|s| s.resume_us).collect()),
            percentiles(samples.iter().map(|s| s.first_text_us.unwrap()).collect()),
            percentiles(samples.iter().map(|s| s.total_us).collect()));
    }
}
