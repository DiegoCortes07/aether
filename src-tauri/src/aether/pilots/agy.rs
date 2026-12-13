use super::*;

fn agy_key() -> Key { Key { provider: "agy-fixture".into(), ..key() } }

impl Pilot {
    fn acp(&self, key: Key, cursor: Option<&str>, prompt: &str, cancel: bool) -> Result<Sample> {
        // ACP updates identify the session, not necessarily the prompt. Never
        // reuse a session on this connection. Only the transport may be warm.
        const FRESH: &str = "fresh-session-only";
        let mut x = Exchange::new();
        let fresh = cursor.is_none().then_some(FRESH);
        let mut lease = self.slot.checkout(key, fresh, x.start).ok_or(Failure::Busy)?;
        let mut peer = match lease.worker.take() {
            Some(peer) => { x.sample.warm = true; peer }
            None => {
                let mut peer = Peer::spawn(include_str!("agy.cjs"))?;
                let init = peer.rpc("initialize", json!({"protocolVersion":1,"clientCapabilities":{}}), &mut x)?;
                if init["protocolVersion"] != 1 { return Err(x.failure); }
                if cursor.is_some() && init["agentCapabilities"]["loadSession"] != true { return Err(x.failure); }
                x.sample.setup = Some(x.us());
                peer
            }
        };
        // No filesystem/terminal client capabilities, tools or carried approvals.
        let mut params = json!({"cwd":"/synthetic","mcpServers":[]});
        if let Some(expected) = cursor {
            params["sessionId"] = json!(expected);
            let sent = x.us();
            let load = peer.request("session/load", params, &x)?;
            let mut replayed = false;
            loop {
                let msg = peer.read(&mut x)?;
                if msg["method"] == "session/update" {
                    let p = &msg["params"];
                    let update = &p["update"];
                    if p["sessionId"] == expected && update["sessionUpdate"] == "agent_message_chunk"
                        && update["content"]["type"] == "text"
                        && update["content"]["text"].as_str().is_some_and(|s| !s.trim().is_empty()) {
                        replayed = true;
                    }
                } else if msg.get("method").is_none() && msg["id"] == load {
                    if !replayed || msg.get("result").is_none() || msg.get("error").is_some() { return Err(x.failure); }
                    break;
                } else if msg.get("id").is_some() { return Err(x.failure); }
            }
            x.sample.resume = Some(x.us() - sent);
            peer.session = expected.into();
        } else {
            let result = peer.rpc("session/new", params, &mut x)?;
            let id = result["sessionId"].as_str().filter(|s| !s.is_empty() && s.len() <= 128).ok_or(x.failure)?;
            if peer.used_sessions.iter().any(|old| old == id) { return Err(x.failure); }
            peer.used_sessions.push(id.to_owned());
            peer.session = id.into();
            if !x.sample.warm { x.sample.setup = Some(x.us()); }
        }
        if !lease.ticket.active() { return Err(x.failure); }
        x.dispatch();
        let request = peer.request("session/prompt", json!({
            "sessionId":peer.session, "prompt":[{"type":"text","text":prompt}]
        }), &x)?;
        if cancel {
            peer.send(json!({"method":"session/cancel","params":{"sessionId":peer.session}}), &x)?;
            return Err(x.failure);
        }
        loop {
            let msg = peer.read(&mut x)?;
            if !lease.ticket.active() { return Err(x.failure); }
            let params = &msg["params"];
            match msg["method"].as_str() {
                Some("session/request_permission") => {
                    peer.send(json!({"id":msg["id"],"result":{"outcome":{"outcome":"cancelled"}}}), &x)?;
                }
                Some("session/update") if params["sessionId"] == peer.session => {
                    let update = &params["update"];
                    if update["sessionUpdate"] == "agent_message_chunk" && update["content"]["type"] == "text" {
                        x.text(update["content"]["text"].as_str().ok_or(x.failure)?)?;
                    }
                }
                None if msg["id"] == request => {
                    if msg["result"]["stopReason"] != "end_turn" { return Err(x.failure); }
                    let usage = crate::assistant_agy::parse_usage(&msg["result"]["usage"]).unwrap_or_default();
                    x.sample.output = usage.output;
                    x.sample.cached = usage.cache_read;
                    break;
                }
                Some(_) if msg.get("id").is_some() => return Err(x.failure),
                _ => {}
            }
        }
        let sample = x.finish()?;
        if cursor.is_none() && peer.used_sessions.len() < 16 {
            lease.park(FRESH.into(), peer, Instant::now());
        }
        Ok(sample)
    }
}

#[test]
fn acp_reuses_the_connection_only_with_a_fresh_isolated_session() {
    let pilot = Pilot::default();
    let first = pilot.acp(agy_key(), None, "local handoff", false).unwrap();
    assert!(!first.warm);
    let next = pilot.acp(agy_key(), None, "local handoff", false).unwrap();
    assert!(next.warm && next.text == "current");
    assert_eq!(next.output, Some(2));
    assert!(next.input.is_none());
    let changed = Key { scope: 2, ..agy_key() };
    let after_change = pilot.acp(changed, None, "local handoff", false).unwrap();
    assert!(!after_change.warm);
}

#[test]
fn acp_requires_scoped_replay_and_never_reuses_a_loaded_session() {
    let pilot = Pilot::default();
    let exact = pilot.acp(agy_key(), Some("saved"), "local handoff", false).unwrap();
    assert!(exact.resume.is_some() && exact.text == "current");
    let fresh = pilot.acp(agy_key(), None, "local handoff", false).unwrap();
    assert!(!fresh.warm);
    for cursor in ["unknown", "missing-replay", "wrong-scope"] {
        assert_eq!(pilot.acp(agy_key(), Some(cursor), "never send", false).unwrap_err(), Failure::LocalHandoff);
    }
}

#[test]
fn acp_drops_uncertain_connections_on_cancellation_death_timeout_or_overflow() {
    for (prompt, cancel) in [("exit", false), ("stall", false), ("cancel", true), ("overflow", false)] {
        let pilot = Pilot::default();
        assert_eq!(pilot.acp(agy_key(), None, prompt, cancel).unwrap_err(), Failure::Uncertain);
        assert!(!pilot.acp(agy_key(), None, "local handoff", false).unwrap().warm);
    }
}
