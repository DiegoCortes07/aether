use super::*;

const FAKE: &str = include_str!("codex.cjs");

impl Pilot {
    fn codex(&self, key: Key, cursor: Option<&str>, prompt: &str, cancel: bool) -> Result<Sample> {
        let mut x = Exchange::new();
        let mut lease = self.slot.checkout(key, cursor, x.start).ok_or(Failure::Busy)?;
        let mut peer = match lease.worker.take() {
            Some(peer) => { x.sample.warm = true; peer }
            None => {
                let mut peer = Peer::spawn(FAKE)?;
                peer.rpc("initialize", json!({"clientInfo":{"name":"local_probe","version":"1"}}), &mut x)?;
                peer.send(json!({"method":"initialized"}), &x)?;
                let setup = x.us();
                let mut params = json!({"model":"fixture", "sandbox":"read-only", "approvalPolicy":"never"});
                let method = if let Some(id) = cursor {
                    params["threadId"] = json!(id);
                    "thread/resume"
                } else { "thread/start" };
                let result = peer.rpc(method, params, &mut x)?;
                let id = result["thread"]["id"].as_str().filter(|s| !s.is_empty()).ok_or(x.failure)?;
                if cursor.is_some_and(|expected| id != expected) { return Err(x.failure); }
                peer.session = id.into();
                if cursor.is_some() {
                    x.sample.setup = Some(setup);
                    x.sample.resume = Some(x.us() - setup);
                } else { x.sample.setup = Some(x.us()); }
                peer
            }
        };
        if !lease.ticket.active() { return Err(x.failure); }
        x.dispatch();
        let response = peer.rpc("turn/start", json!({
            "threadId":peer.session,"input":[{"type":"text","text":prompt}],
            "approvalPolicy":"never","sandboxPolicy":{"type":"readOnly"},"model":"fixture"
        }), &mut x)?;
        let turn = response["turn"]["id"].as_str().filter(|s| !s.is_empty()).ok_or(x.failure)?;
        if cancel {
            peer.request("turn/interrupt", json!({"threadId":peer.session,"turnId":turn}), &x)?;
            return Err(x.failure);
        }
        let mut totals = None;
        loop {
            let msg = peer.read(&mut x)?;
            let p = &msg["params"];
            if !lease.ticket.active() { return Err(x.failure); }
            if p["threadId"] != peer.session { continue; }
            let method = msg["method"].as_str().unwrap_or("");
            if method == "turn/completed" {
                if p["turn"]["id"] != turn { continue; }
                if p["turn"]["status"] != "completed" { return Err(x.failure); }
                break;
            }
            if p["turnId"] != turn { continue; }
            match method {
                "item/agentMessage/delta" => x.text(p["delta"].as_str().ok_or(x.failure)?)?,
                "thread/tokenUsage/updated" => {
                    let t = &p["tokenUsage"]["total"];
                    totals = Some(Usage { input: t["inputTokens"].as_u64(), cache_read: t["cachedInputTokens"].as_u64(), output: t["outputTokens"].as_u64(), ..Usage::default() });
                }
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                    peer.send(json!({"id":msg["id"],"result":{"decision":"decline"}}), &x)?;
                }
                _ if msg.get("id").is_some() => return Err(x.failure),
                _ => {}
            }
        }
        let before = if cursor.is_none() {
            Usage { input: Some(0), output: Some(0), cache_read: Some(0), ..Usage::default() }
        } else { peer.totals };
        peer.totals = totals.unwrap_or_default();
        let usage = crate::assistant_codex_native::metering::difference(peer.totals, before);
        x.sample.input = usage.input;
        x.sample.cached = usage.cache_read;
        x.sample.output = usage.output;
        let sample = x.finish()?;
        lease.park(peer.session.clone(), peer, Instant::now());
        Ok(sample)
    }
}

#[test]
fn codex_reuses_only_an_exact_current_thread_and_discards_stale_events() {
    let pilot = Pilot::default();
    let cold = pilot.codex(key(), None, "ok", false).unwrap();
    assert!(!cold.warm && cold.resume.is_none());
    assert_eq!((cold.input, cold.cached, cold.output), (Some(100), Some(40), Some(2)));
    let active = pilot.codex(key(), Some("exact"), "ok", false).unwrap();
    assert!(active.warm && active.setup.is_none() && active.resume.is_none());
    assert_eq!(active.text, "ok");
    assert_eq!((active.input, active.cached, active.output), (Some(100), Some(40), Some(2)));
    let changed = Key { scope: 2, ..key() };
    let resumed = pilot.codex(changed, Some("exact"), "ok", false).unwrap();
    assert!(!resumed.warm && resumed.resume.is_some());
    assert_eq!(resumed.input, None, "no trusted baseline in this process");
    assert_eq!(pilot.codex(key(), Some("missing"), "ok", false).unwrap_err(), Failure::LocalHandoff);
}

#[test]
fn codex_never_retries_a_possible_effect_after_prompt_dispatch() {
    for (prompt, cancel) in [("cancel", true), ("exit", false), ("stall", false), ("flood", false)] {
        let pilot = Pilot::default();
        assert_eq!(pilot.codex(key(), None, prompt, cancel).unwrap_err(), Failure::Uncertain);
        let next = pilot.codex(key(), Some("exact"), "ok", false).unwrap();
        assert!(!next.warm);
    }
}

#[test]
#[ignore = "local only; starts 40 synthetic App Server children"]
fn synthetic_cohorts() {
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..20 {
        let pilot = Pilot::default();
        groups[0].push(pilot.codex(key(), None, "ok", false).unwrap());
        groups[2].push(pilot.codex(key(), Some("exact"), "ok", false).unwrap());
        pilot.slot.invalidate();
        groups[1].push(pilot.codex(key(), Some("exact"), "ok", false).unwrap());
    }
    for (mode, samples) in ["cold", "resumed", "active"].into_iter().zip(groups) {
        assert!(samples.iter().all(|s| s.text == "ok" && s.warm == (mode == "active")));
        let stats = |get: fn(&Sample) -> Option<u64>| {
            let mut data: Vec<_> = samples.iter().filter_map(get).collect();
            if data.is_empty() { return None; }
            assert_eq!(data.len(), 20);
            data.sort_unstable();
            Some((data[9], data[18]))
        };
        eprintln!("{mode} n=20 us p50/p95 setup={:?} resume={:?} text={:?} total={:?} input={:?}",
            stats(|s| s.setup), stats(|s| s.resume), stats(|s| s.first), stats(|s| Some(s.total)), stats(|s| s.input));
    }
}
