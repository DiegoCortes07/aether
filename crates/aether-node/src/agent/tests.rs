use super::*;
use std::os::unix::fs::PermissionsExt;

fn policy() -> AgentPolicy {
    AgentPolicy {
        version: VERSION,
        machine: "codex-lab".into(),
        session_alias: "operator-session".into(),
        codex_version: "codex 0.1.2".into(),
        codex_path: PathBuf::from("/usr/local/bin/codex"),
        codex_home: Some(PathBuf::from("/home/agent/.codex")),
        model: "gpt-6-sol".into(),
        agents: BTreeMap::new(),
        terminal: false,
        network: true,
        spending: false,
        projects: BTreeMap::from([("a".repeat(64), ProjectPolicy { source_bare: PathBuf::from("/srv/repos/project.git"), allow_import: false })]),
    }
}

#[test]
fn policy_requires_codex_alias_model_network_and_no_spending() {
    assert!(policy().validate().is_ok());
    let mut invalid = policy(); invalid.network = false; assert!(invalid.validate().is_err());
    let mut invalid = policy(); invalid.spending = true; assert!(invalid.validate().is_err());
    let mut invalid = policy(); invalid.session_alias = "../session".into(); assert!(invalid.validate().is_err());
    let mut invalid = policy(); invalid.codex_path = PathBuf::from("codex"); assert!(invalid.validate().is_err());
}

#[test]
fn protocol_is_strict_and_only_agent_operations_are_accepted() {
    let hello = br#"{"op":"hello","v":1,"rid":7}"#;
    assert!(matches!(serde_json::from_slice::<Request>(hello), Ok(Request::Hello { rid: 7, .. })));
    let suspend = br#"{"op":"agent_suspend","v":1,"rid":8,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","exit_code":7}"#;
    assert!(matches!(serde_json::from_slice::<Request>(suspend), Ok(Request::Suspend { exit_code: 7, .. })));
    let checkpoint = br#"{"op":"agent_checkpoint","v":1,"rid":9,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#;
    assert!(matches!(serde_json::from_slice::<Request>(checkpoint), Ok(Request::CheckpointOffer { .. })));
    let checkpoint_recv = br#"{"op":"agent_checkpoint_recv","v":1,"rid":10,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","offset":0}"#;
    assert!(matches!(serde_json::from_slice::<Request>(checkpoint_recv), Ok(Request::CheckpointChunk { .. })));
    let unknown = br#"{"op":"agent_start","v":1,"rid":7,"run":"x","attempt":1,"epoch":1,"spec_sha":"x","spec":"x","approval":{},"session_alias":"operator-session","codex_version":"codex 0.1.2","model":"gpt-6-sol","argv":["codex","exec"]}"#;
    assert!(serde_json::from_slice::<Request>(unknown).is_err());
    let build_start = br#"{"op":"start","v":1,"rid":7}"#;
    assert!(serde_json::from_slice::<Request>(build_start).is_err());
}

#[test]
fn quota_checkpoint_is_terminal_to_cancel_and_does_not_report_success() {
    let f = Fixture::new("checkpoint-terminal");
    let (sha, start) = f.prepare();
    f.seed_wait(&start);
    let dir = f.0.run_dir(RUN, 1);
    let mut status = crate::read_json::<StatusRecord>(&dir.join("status.json")).unwrap();
    status.state = "suspended".into();
    status.reason = Some("quota_checkpoint".into());
    write_status(&dir, &status).unwrap();
    assert_eq!(f.0.handle(start)["result"]["state"], "suspended", "an exact start replay must not launch a replacement");
    assert_eq!(f.request("agent_status", &sha)["result"]["state"], "suspended");
    let response = f.request("agent_cancel", &sha);
    assert_eq!(response["result"]["state"], "suspended");
    assert_eq!(response["result"]["reason"], "quota_checkpoint");
    assert_eq!(response["result"]["exit_code"], 1);
}

#[test]
fn status_and_cancel_bind_the_exact_attempt_identity() {
    let status = br#"{"op":"agent_status","v":1,"rid":7,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":3,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#;
    let cancel = br#"{"op":"agent_cancel","v":1,"rid":7,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":3,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#;
    assert!(matches!(serde_json::from_slice::<Request>(status), Ok(Request::Status { .. })));
    assert!(matches!(serde_json::from_slice::<Request>(cancel), Ok(Request::Cancel { .. })));
    let missing_digest = br#"{"op":"agent_status","v":1,"rid":7,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":3}"#;
    let extra_field = br#"{"op":"agent_cancel","v":1,"rid":7,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":3,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","resume":true}"#;
    assert!(serde_json::from_slice::<Request>(missing_digest).is_err());
    assert!(serde_json::from_slice::<Request>(extra_field).is_err());
}

#[test]
fn agent_events_request_requires_full_frozen_identity_and_cursor() {
    let request = br#"{"op":"agent_events","v":1,"rid":8,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","after":0}"#;
    assert!(matches!(serde_json::from_slice::<Request>(request), Ok(Request::Events { after: 0, .. })));
    let missing_cursor = br#"{"op":"agent_events","v":1,"rid":8,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#;
    let extra = br#"{"op":"agent_events","v":1,"rid":8,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","after":0,"session":"leak"}"#;
    assert!(serde_json::from_slice::<Request>(missing_cursor).is_err());
    assert!(serde_json::from_slice::<Request>(extra).is_err());
}

#[test]
fn the_use_of_the_machine_is_measured_without_asking_the_agents() {
    let f = Fixture::new("usage");
    let hello = f.0.handle(Request::Hello { v: 1, rid: 1 });
    assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == aether_run::usage::CAPABILITY));
    let ask = |v: u8| f.0.handle(serde_json::from_value(json!({"op":aether_run::usage::CAPABILITY,"v":v,"rid":2})).unwrap());
    let answer = ask(1);
    assert_eq!((&answer["ok"], &answer["result"]["machine"]), (&json!(true), &hello["result"]["machine"]));
    assert!(answer["result"]["memory_mib"].as_u64().is_some_and(|mib| mib > 0), "{answer}");
    assert_eq!(ask(2)["error"]["reason"], "unsupported_version");
}

#[test]
fn preflight_needs_the_version_two_gate_and_never_reserves_an_attempt() {
    let f = Fixture::new("preflight-gate");
    let hello = f.0.handle(Request::Hello { v: 1, rid: 11 });
    for op in ["agent_preflight", "agent_events", "agent_start"] {
        assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|v| v == op));
    }
    let request: Request = serde_json::from_value(serde_json::json!({
        "op":"agent_preflight","v":1,"rid":12,"run":RUN,"attempt":1,"epoch":1,
        "project":"a".repeat(64),"source_sha":"b".repeat(40),"session_alias":"operator-session",
        "codex_version":"codex 0.1.2","model":"gpt-6-sol"
    })).unwrap();
    let result = f.0.handle(request);
    assert_eq!(result["ok"],false);
    assert_eq!(result["error"]["reason"],"gate_required");
    assert!(!f.0.run_dir(RUN,1).exists());
}

#[test]
fn explicit_cancel_ends_quota_wait_without_reporting_success() {
    let mut status = StatusRecord {
        version: 1,
        run: "0123456789abcdef0123456789abcdef".into(),
        attempt: 1,
        epoch: 2,
        spec_sha: "a".repeat(64),
        visit: 0, state: "waiting".into(),
        reason: Some("quota".into()),
        quota_until_ms: None,
        exit_code: Some(1),
    };
    stop_waiting_quota(&mut status);
    assert_eq!(status.state, "ended");
    assert_eq!(status.reason.as_deref(), Some("quota_stopped_by_user"));
    assert_eq!(status.exit_code, Some(1));
}

pub(super) const RUN: &str = "0123456789abcdef0123456789abcdef";

pub(super) struct Fixture(pub(super) AgentNode);
impl Fixture {
    pub(super) fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aether-agent-{name}-{}-{}", std::process::id(), now_ms()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        ensure_private_dir(&root.join("runs")).unwrap();
        ensure_private_dir(&root.join("cancelled")).unwrap();
        Self(AgentNode::fixture(policy(), root))
    }

    pub(super) fn prepare(&self) -> (String, Request) {
        let spec = AgentSpec::new(RUN, &"a".repeat(64), &"b".repeat(40),
            "codex-lab", "codex", "Fix parser", now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        (digest.clone(), Request::Start {
            v: 1, rid: 1, run: RUN.into(), attempt: 1, epoch: 1, spec_sha: digest, spec: wire, approval,
            session_alias: self.0.policy.session_alias.clone(),
            codex_version: self.0.policy.codex_version.clone(), model: self.0.policy.model.clone(),
        })
    }

    pub(super) fn seed_running(&self, start: &Request) -> StatusRecord {
        let Request::Start { spec, approval, .. } = start else { panic!("expected start") };
        let parsed = AgentSpec::parse(spec.as_bytes()).unwrap();
        let mut status = self.0.publish(&parsed, spec, approval).unwrap();
        let dir = self.0.run_dir(RUN, 1);
        status.state = "running".into();
        write_status(&dir, &status).unwrap();
        status
    }

    fn seed_wait(&self, start: &Request) {
        let mut status = self.seed_running(start);
        status.state = "waiting".into();
        status.reason = Some("quota".into());
        status.exit_code = Some(1);
        write_status(&self.0.run_dir(RUN, 1), &status).unwrap();
    }

    fn request(&self, op: &str, digest: &str) -> Value {
        let wire = json!({"v":1,"op":op,"rid":3,"run":RUN,"attempt":1,"epoch":1,"spec_sha":digest});
        self.0.handle(serde_json::from_value(wire).unwrap())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0.root);
    }
}

#[test]
fn exact_duplicate_and_quota_pause_are_durable_until_explicit_cancel() {
    let f = Fixture::new("quota");
    let (sha, start) = f.prepare();
    f.seed_wait(&start);
    assert_eq!(f.0.handle(start)["result"]["state"], "waiting");
    assert_eq!(f.request("agent_status", &sha)["result"]["reason"], "quota");
    assert!(f.0.unresolved_exists());
    assert_eq!(f.request("agent_cancel", &"0".repeat(64))["ok"], false);
    for op in ["agent_cancel", "agent_status", "agent_cancel"] {
        let result = f.request(op, &sha);
        assert_eq!(result["result"]["state"], "ended");
        assert_eq!(result["result"]["reason"], "quota_stopped_by_user");
        assert_eq!(result["result"]["exit_code"], 1);
    }
    assert!(!f.0.unresolved_exists());
}

#[test]
fn early_cancel_is_a_durable_fence_even_when_start_arrives_late() {
    let f = Fixture::new("early");
    let (sha, start) = f.prepare();
    assert_eq!(f.request("agent_status", &sha)["result"], json!({
        "run":RUN, "attempt":1, "epoch":1, "spec_sha":sha, "state":"not_found",
        "reason":null, "exit_code":null, "quota_until_ms":null
    }));
    assert_eq!(f.request("agent_cancel", &sha)["result"]["reason"], "cancelled");
    assert_eq!(f.0.handle(start)["result"]["reason"], "cancelled");
    assert_eq!(f.request("agent_status", &sha)["result"]["state"], "ended");
    assert_eq!(f.request("agent_status", &"0".repeat(64))["ok"], false);
    assert!(!f.0.run_dir(RUN, 1).exists());
}

#[test]
fn activity_pages_are_ordered_identity_bound_and_exclusive() {
    let f = Fixture::new("events");
    let (sha, start) = f.prepare();
    f.seed_wait(&start);
    let request = |after| serde_json::from_value::<Request>(json!({
        "op":"agent_events", "v":1, "rid":11, "run":RUN, "attempt":1,
        "epoch":1, "spec_sha":sha, "after":after
    })).unwrap();
    let page = f.0.handle(request(0));
    assert_eq!(page["ok"], true);
    assert_eq!(page["result"]["run"], RUN);
    assert_eq!(page["result"]["attempt"], 1);
    assert_eq!(page["result"]["epoch"], 1);
    assert_eq!(page["result"]["spec_sha"], sha);
    assert_eq!(page["result"]["after"], 0);
    let events = page["result"]["events"].as_array().unwrap();
    assert_eq!(events.iter().map(|event| event["seq"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(events.iter().map(|event| event["state"].as_str().unwrap()).collect::<Vec<_>>(), ["accepted", "running", "waiting"]);
    assert!(events.iter().all(|event| event["at_ms"].as_u64().unwrap() > 0));
    assert_eq!(events[2]["reason"], "quota");
    assert_eq!(events[2]["exit_code"], 1);
    assert_eq!(page["result"]["complete"], true);
    let next = f.0.handle(request(1));
    assert_eq!(next["result"]["events"].as_array().unwrap().len(), 2);
    assert_eq!(next["result"]["events"][0]["seq"], 2);
    assert_eq!(f.0.handle(request(4))["ok"], false);
}

#[test]
fn event_persistence_failure_never_breaks_status_or_fabricates_history() {
    let f = Fixture::new("events-failure");
    let (sha, start) = f.prepare();
    let Request::Start { spec, approval, .. } = &start else { panic!("expected start") };
    let parsed = AgentSpec::parse(spec.as_bytes()).unwrap();
    let accepted = f.0.publish(&parsed, spec, approval).unwrap();
    let dir = f.0.run_dir(RUN, 1);
    fs::remove_file(dir.join(events::EVENTS_FILE)).unwrap();
    fs::create_dir(dir.join("events.json")).unwrap();
    let mut running = accepted;
    running.state = "running".into();
    assert!(write_status(&dir, &running).is_ok());
    assert_eq!(super::status_response(1, running.clone())["result"]["state"], "running");
    let page = f.0.handle(serde_json::from_value(json!({"op":"agent_events","v":1,"rid":1,
        "run":RUN,"attempt":1,"epoch":1,"spec_sha":sha,"after":0})).unwrap());
    assert_eq!(page["ok"], true);
    assert_eq!(page["result"]["complete"], false);
    assert_eq!(page["result"]["events"].as_array().unwrap().len(), 0);
}

#[test]
fn damaged_owner_spec_status_or_changed_profile_cannot_authorize_a_transition() {
    for name in ["owner.json", "spec.json", "status.json", "profile"] {
        let mut f = Fixture::new(name);
        let (sha, start) = f.prepare();
        f.seed_wait(&start);
        let dir = f.0.run_dir(RUN, 1);
        if name == "profile" {
            f.0.policy.model = "changed".into();
        } else {
            let mut value: Value = super::super::read_json(&dir.join(name)).unwrap();
            value["run"] = json!("e".repeat(32));
            super::super::replace_json_atomic(&dir, name, &value).unwrap();
        }
        assert_eq!(f.0.handle(start)["ok"], false);
        // Another profile starts nothing, but the run approved before it can still be followed and closed.
        let readable = name == "profile";
        assert_eq!(f.request("agent_status", &sha)["ok"], readable, "{name}");
        assert_eq!(f.request("agent_cancel", &sha)["ok"], readable, "{name}");
    }
}

#[test]
fn a_second_request_in_the_same_ssh_frame_is_never_dispatched() {
    let f = Fixture::new("framing");
    let mut out = Vec::new();
    let line = "{\"v\":1,\"rid\":1,\"op\":\"hello\"}\n";
    assert_eq!(serve(&f.0, line.as_bytes(), &mut out), 0);
    assert_eq!(serde_json::from_slice::<Value>(&out).unwrap()["ok"], true);
    out.clear();
    serve(&f.0, line.repeat(2).as_bytes(), &mut out);
    assert_eq!(serde_json::from_slice::<Value>(&out).unwrap()["ok"], false);
}

#[test]
fn no_agent_hello_when_the_kernel_boot_identity_is_missing_or_invalid() {
    let mut f = Fixture::new("boot-missing");
    f.0.read_boot = || Err("kernel identity unavailable".into());
    assert_eq!(f.0.handle(Request::Hello { v: 1, rid: 7 })["ok"], false);
    f.0.read_boot = || Ok("X".repeat(32));
    assert_eq!(f.0.handle(Request::Hello { v: 1, rid: 8 })["ok"], false);
}

#[test]
fn quota_is_a_typed_provider_error_never_a_log_or_model_message() {
    let f = Fixture::new("errors");
    let path = f.0.root.join("output");
    for (event, expected) in [
        (json!({"type":"turn.failed","error":{"code":"usage_limit_reached"}}),true),
        (json!({"type":"error","message":"You've hit your usage limit. Try again later."}),true),
        (json!({"type":"turn.failed","error":{"message":"Usage limit reached"}}),true),
        (json!({"type":"item.completed","message":"You've hit your usage limit."}),false),
        (json!({"type":"turn.failed","error":{"message":"The test mentions usage limit"}}),false),
        (json!({"type":"turn.failed","error":{"code":"other"}}),false),
    ] {
        fs::write(&path,serde_json::to_vec(&event).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(quota::is_quota_exit(Some(1), &path), expected);
    }
}

#[test]
fn imports_require_an_agent_project_grant_and_do_not_grant_large_agent_commands() {
    let fixture = Fixture::new("put");
    let legacy: ProjectPolicy = serde_json::from_str(r#"{"sourceBare":"/srv/source.git"}"#).unwrap();
    assert!(!legacy.allow_import);
    assert!(serde_json::to_value(&legacy).unwrap().get("allowImport").is_none(),
        "adding a disabled option must not change existing policy hashes");
    let payload = json!({
        "op":"put", "v":1, "rid":3,
        "upload":{"machine":"codex-lab","role":"agent","project":"a".repeat(64),"commit":"b".repeat(40),
            "run":RUN,"sha256":"f".repeat(64),"bytes":12,"offset":0,"expires_ms":1,
            "data":"A".repeat(MAX_AGENT_BYTES), "chunk_sha256":sha256(&[])}
    });
    let mut result = Vec::new();
    assert_eq!(serve(&fixture.0, payload.to_string().as_bytes(), &mut result), 0);
    assert_eq!(serde_json::from_slice::<Value>(&result).unwrap(), failure(3, "denied", "import_not_allowed"));
    assert!(!fixture.0.root.join("incoming").exists());
    result.clear();
    let padded = format!("{}{}", json!({"op":"hello", "v":1, "rid":7}), " ".repeat(MAX_AGENT_BYTES));
    assert_eq!(serve(&fixture.0, padded.as_bytes(), &mut result), 0);
    assert_eq!(serde_json::from_slice::<Value>(&result).unwrap(), failure(0, "error", "request_too_large"));
}

#[test]
fn a_start_with_the_longest_handoff_is_read_kept_and_bound_to_its_exact_text() {
    let f = Fixture::new("handoff");
    let brief = format!("# Handoff\n{}", "\"".repeat(aether_run::agent::MAX_HANDOFF_BYTES - 10));
    let spec = AgentSpec::new(RUN, &"a".repeat(64), &"b".repeat(40), "codex-lab", "codex", "Fix parser", now_ms() + 60_000).unwrap()
        .with_handoff(&brief).unwrap();
    let wire = serde_json::to_string(&spec).unwrap();
    let digest = sha256(wire.as_bytes());
    let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
    f.0.publish(&spec, &wire, &approval).unwrap();
    let (_, saved) = f.0.checked(RUN, Some(&digest), false).unwrap();
    assert_eq!(saved.handoff.as_deref(), Some(brief.as_str()));

    // The same message through the door of the node: it is recognized as the run it already has.
    let message = |spec: &str| json!({"op":"agent_start","v":1,"rid":9,"run":RUN,"attempt":1,"epoch":1,"spec_sha":digest,"spec":spec,
        "approval":approval,"session_alias":f.0.policy.session_alias,"codex_version":f.0.policy.codex_version,"model":f.0.policy.model}).to_string();
    let start = message(&wire);
    assert!(start.len() > MAX_AGENT_BYTES && start.len() <= crate::MAX_REQUEST_BYTES, "{}", start.len());
    let mut reply = Vec::new();
    assert_eq!(serve(&f.0, start.as_bytes(), &mut reply), 0);
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!((&reply["ok"], &reply["result"]["state"]), (&json!(true), &json!("accepted")), "{reply}");
    // Another text under the same hash is not that task.
    let mut other = Vec::new();
    assert_eq!(serve(&f.0, message(&wire.replacen("Handoff", "Handofa", 1)).as_bytes(), &mut other), 0);
    assert_eq!(serde_json::from_slice::<Value>(&other).unwrap()["error"]["reason"], "invalid_identity_or_digest");
}

#[test]
fn the_answer_is_read_only_after_the_agent_stopped_and_for_its_exact_run() {
    let f = Fixture::new("answer");
    let (digest, start) = f.prepare();
    let hello = f.0.handle(Request::Hello { v: 1, rid: 4 });
    for op in ["agent_answer", "agent_steps", "agent_snapshot", "agent_snapshot_recv", "sources", "agent_handoff", "agent_launch_options", "agent_launch_mode", "agent_concurrency", "agent_repair"] { assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|v| v == op)); }
    let Request::Start { spec, approval, .. } = &start else { panic!("expected start") };
    let mut status = f.0.publish(&AgentSpec::parse(spec.as_bytes()).unwrap(), spec, approval).unwrap();
    let dir = f.0.run_dir(RUN, 1);
    let log = dir.join("agent.log");
    fs::write(&log, "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"Ready\"}}\n").unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    assert_eq!(f.request("agent_answer", &digest)["error"]["reason"], "agent_answer_unavailable");
    let steps = |sha: &str, after: u64| f.0.handle(serde_json::from_value(json!({
        "op":"agent_steps","v":1,"rid":5,"run":RUN,"attempt":1,"epoch":1,"spec_sha":sha,"after":after
    })).unwrap());
    let end = log.metadata().unwrap().len();
    assert_eq!(steps(&digest, 0), json!({"rid":5,"ok":true,"result":{
        "steps":[{"kind":"says","text":"Ready"}],"next":end,"more":false}}));
    assert_eq!(steps(&digest, end)["result"], json!({"steps":[],"next":end,"more":false}));
    assert_eq!(steps(&"0".repeat(64), 0)["error"]["reason"], "agent_steps_unavailable");
    assert_eq!(steps(&digest, end + 1)["ok"], false);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(steps(&digest, 0)["ok"], false);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    status.state = "ended".into();
    status.reason = Some("completed".into());
    status.exit_code = Some(0);
    write_status(&dir, &status).unwrap();
    assert_eq!(f.request("agent_answer", &digest)["result"], json!({"run":RUN,"attempt":1,"epoch":1,"spec_sha":digest,
        "text":"Ready","failed":false,"cut":false}));
    assert_eq!(f.request("agent_answer", &"0".repeat(64))["ok"], false);
    fs::remove_file(&log).unwrap();
    assert_eq!(f.request("agent_answer", &digest)["error"]["reason"], "agent_answer_unavailable");
}

#[test]
fn a_failed_agent_gives_back_what_it_left_in_its_error_output() {
    let f = Fixture::new("errors");
    let (digest, start) = f.prepare();
    let Request::Start { spec, approval, .. } = &start else { panic!("expected start") };
    let mut status = f.0.publish(&AgentSpec::parse(spec.as_bytes()).unwrap(), spec, approval).unwrap();
    let dir = f.0.run_dir(RUN, 1);
    let keep = |name: &str, text: &str| {
        fs::write(dir.join(name), text).unwrap();
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    };
    let told = || {
        let reply = f.request("agent_answer", &digest);
        (reply["result"]["text"].clone(), reply["result"]["failed"].clone())
    };
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    status.state = "ended".into();
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(2);
    write_status(&dir, &status).unwrap();
    keep("agent.log", "");
    // An older node kept no error output.
    assert_eq!(told(), (json!(""), json!(false)));
    let reason = (json!("Error: unexpected argument '--json'"), json!(true));
    keep(ERRORS, "\u{1b}[31mError: unexpected argument '--json'\u{1b}[0m\n");
    assert_eq!(told(), reason);
    keep("agent.log", "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"I look\"}}\n");
    assert_eq!(told(), reason, "what it said before is not why it failed");
    keep("agent.log", "{\"type\":\"turn.failed\",\"error\":{\"message\":\"Usage limit reached\"}}\n");
    assert_eq!(told(), (json!("Usage limit reached"), json!(true)), "the provider said it better");
}

#[test]
fn sources_are_told_only_for_an_allowed_project() {
    let f = Fixture::new("sources");
    let ask = |project: String| f.0.handle(serde_json::from_value(json!({"op":"sources","v":1,"rid":3,"project":project,"commits":["b".repeat(40)]})).unwrap());
    assert_eq!(ask("e".repeat(64))["error"]["reason"], "project_not_allowed");
    assert_eq!(ask("a".repeat(64))["error"]["reason"], "source_unavailable", "the mirror of this policy does not exist");
}

#[test]
fn result_operations_are_versioned_and_never_export_a_quota_wait() {
    let f = Fixture::new("result-denied");
    let (digest, start) = f.prepare();
    f.seed_wait(&start);
    let hello = f.0.handle(Request::Hello { v: 1, rid: 4 });
    for op in ["agent_result", "agent_recv"] {
        assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|v| v == op));
        let mut request = json!({"v":1,"op":op,"rid":7,"run":RUN,"attempt":1,"epoch":1,"spec_sha":digest});
        if op == "agent_recv" {
            request["sha256"] = json!("a".repeat(64));
            request["offset"] = json!(0);
        }
        let invoke = |value: &Value| f.0.handle(serde_json::from_value(value.clone()).unwrap());
        assert_eq!(invoke(&request), failure(7,"denied","agent_result_unavailable"));
        request["epoch"] = json!(2);
        assert_eq!(invoke(&request), failure(7,"denied","agent_result_unavailable"));
        request["v"] = json!(0);
        assert_eq!(invoke(&request), failure(7,"denied","unsupported_version"));
        request["path"] = json!("not-a-path-API");
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    let dir = f.0.run_dir(RUN, 1);
    assert!(!dir.join("result").exists() && !dir.join("result.pending").exists());
    assert_eq!(f.request("agent_status", &digest)["result"]["state"], "waiting");
}

#[test]
fn only_one_exact_bounded_version_line_can_match_the_agent_profile() {
    let version = "codex 0.1.2";
    assert!(programs::version_matches(b"codex 0.1.2\n", version));
    assert!(programs::version_matches(b"codex 0.1.2\r\n", version));
    assert!(!programs::version_matches(b"codex 0.1.3", version));
    assert!(!programs::version_matches(b"codex 0.1.2\n\n", version));
    assert!(!programs::version_matches(b"codex 0.1.2\nmore", version));
    assert!(!programs::version_matches(b"codex \xff", "codex \u{fffd}"));
    assert!(!programs::version_matches(&[b'a'; 129], &"a".repeat(129)));
}

#[test]
fn mismatched_unit_names_and_epochs_are_rejected_before_any_external_operation() {
    let run = "a".repeat(32);
    let bin = Path::new("/nonexistent/aether-node");
    assert_eq!(unit_launch_args("other.service", 20, bin, &run, 1, 1).unwrap_err(), "invalid agent unit identity");
    assert_eq!(unit_launch_args(&unit_name(&run, 1), 20, bin, &run, 1, 2).unwrap_err(), "invalid agent unit identity");
    let args = unit_launch_args(&unit_name(&run, 1), 20, bin, &run, 1, 1).unwrap();
    assert!(args.iter().any(|v| v == "--property=RuntimeMaxSec=20s"));
    assert!(args.iter().any(|v| v == "--property=KillMode=control-group"));
    assert!(args.iter().any(|v| v == "--property=Restart=no"));
    assert!(args.iter().any(|v| v == &format!("--property=LimitFSIZE={MAX_LOG_BYTES}")));
}

#[test]
fn only_the_terminal_worker_gets_a_fresh_devpts_inside_private_devices() {
    let bin = Path::new("/usr/local/bin/aether-node");
    let run = "a".repeat(32);
    let digest = "a".repeat(64);
    let terminal = unit_args(&terminal::unit(&run), 120, bin, "agent-terminal", &[&run, &digest, "1"]).unwrap();
    let automatic = unit_launch_args(&unit_name(&run, 1), 120, bin, &run, 1, 1).unwrap();
    for args in [&terminal, &automatic] {
        assert!(args.iter().any(|a| a == "--property=PrivateDevices=yes"));
        assert!(args.iter().any(|a| a == "--property=NoNewPrivileges=yes"));
    }
    let expected = ["/usr/bin/bwrap", "--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--",
        "/usr/local/bin/aether-node", "agent-terminal", &run, &digest, "1"];
    assert_eq!(&terminal[terminal.len() - expected.len()..], expected);
    assert!(!automatic.iter().any(|a| a == "/usr/bin/bwrap"));
}

#[test]
fn a_changed_policy_stops_new_work_but_never_loses_a_run_that_was_already_there() {
    let mut f = Fixture::new("policy-change");
    let (sha, start) = f.prepare();
    f.seed_wait(&start);
    // The operator adds another agent while this run is open.
    f.0.policy.agents.insert("claude".into(), AgentProgram {
        path: "/usr/local/bin/claude".into(), home: None, version: None, model: "opus".into(), session_alias: "work".into(),
    });
    assert_eq!(f.request("agent_status", &sha)["result"]["state"], "waiting");
    assert!(f.0.checked(RUN, Some(&sha), true).is_err(), "an approval never covers another policy");
    assert_eq!(f.request("agent_cancel", &sha)["result"]["reason"], "quota_stopped_by_user");
    // Without the project, or as another machine, it is not this node's run any more.
    f.0.policy.machine = "other".into();
    assert_eq!(f.request("agent_status", &sha)["ok"], false);
}

#[test]
fn terminal_is_opt_in_and_visits_keep_the_old_status_shape() {
    let mut f = Fixture::new("visit");
    let mut legacy = json!(f.0.policy);
    legacy.as_object_mut().unwrap().remove("terminal");
    assert!(!serde_json::from_value::<AgentPolicy>(legacy).unwrap().terminal);
    let hello = || Request::Hello { v: 1, rid: 1 };
    let supports = |reply: Value| reply["result"]["caps"].as_array().unwrap().iter().any(|v| v == "attach");
    assert!(!supports(f.0.handle(hello())));
    f.0.policy.terminal = true;
    assert!(supports(f.0.handle(hello())));
    let (digest, start) = f.prepare();
    let Request::Start { spec, approval, .. } = start else { panic!() };
    let spec_obj = AgentSpec::parse(spec.as_bytes()).unwrap();
    let mut saved = f.0.publish(&spec_obj, &spec, &approval).unwrap();
    let dir = f.0.run_dir(RUN, 1);
    saved.state = "running".into();
    write_status(&dir, &saved).unwrap();
    saved.state = "attended".into();
    saved.visit = 1;
    write_status(&dir, &saved).unwrap();
    assert!(!f.0.unresolved_exists());
    let wire = status_response(3, saved.clone());
    assert_eq!(wire["result"], json!({"run":RUN,"attempt":1,"epoch":1,"spec_sha":digest,
        "state":"running","reason":null,"exit_code":null,"quota_until_ms":null}));
    assert_eq!(f.request("agent_visit", &"e".repeat(64))["ok"], false);
    assert_eq!(f.request("agent_visit", &digest)["result"], json!({"visit":1,"state":"running"}));
    saved.state = "stopping".into();
    write_status(&dir, &saved).unwrap();
    terminal::finish(&f.0, RUN, &digest, 1, Some(0)).unwrap();
    assert_eq!(f.0.checked(RUN, Some(&digest), false).unwrap().0.state, "stopping");
}

#[test]
fn concurrent_agent_runs_isolate_state_events_and_cancel_across_projects() {
    let mut f = Fixture::new("concurrent-agents");
    let project_a = "a".repeat(64);
    let project_b = "d".repeat(64);
    f.0.policy.projects.insert(project_b.clone(), ProjectPolicy {
        source_bare: PathBuf::from("/srv/repos/project-b.git"),
        allow_import: false,
    });
    let run_1 = "11111111111111111111111111111111";
    let run_2 = "22222222222222222222222222222222";
    let run_3 = "33333333333333333333333333333333";
    let seed = |run_id: &str, project: &str, summary: &str| -> String {
        let spec = AgentSpec::new(run_id, project, &"b".repeat(40), "codex-lab", "codex", summary, now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        let mut status = f.0.publish(&spec, &wire, &approval).unwrap();
        let dir = f.0.run_dir(run_id, 1);
        status.state = "running".into();
        write_status(&dir, &status).unwrap();
        status.state = "waiting".into();
        status.reason = Some("quota".into());
        status.exit_code = Some(1);
        write_status(&dir, &status).unwrap();
        digest
    };
    let sha_1 = seed(run_1, &project_a, "First task on project A");
    let sha_2 = seed(run_2, &project_a, "Second task on project A");
    let sha_3 = seed(run_3, &project_b, "Task on project B");

    let ask = |op: &str, run_id: &str, sha: &str| {
        f.0.handle(serde_json::from_value(json!({
            "v":1, "op":op, "rid":7, "run":run_id, "attempt":1, "epoch":1, "spec_sha":sha
        })).unwrap())
    };
    assert_eq!(ask("agent_status", run_1, &sha_1)["result"]["state"], "waiting");
    assert_eq!(ask("agent_status", run_2, &sha_2)["result"]["state"], "waiting");
    assert_eq!(ask("agent_status", run_3, &sha_3)["result"]["state"], "waiting");

    // Preflight must not mark the node busy when other concurrent agents are active.
    let preflight_query = preflight::Query {
        run: "44444444444444444444444444444444".into(),
        attempt: 1,
        epoch: 1,
        project: project_a.clone(),
        source_sha: "b".repeat(40),
        session_alias: f.0.policy.session_alias.clone(),
        codex_version: f.0.policy.codex_version.clone(),
        model: f.0.policy.model.clone(),
        profile: "codex".into(),
    };
    let preflight_out = preflight::inspect(&f.0, &preflight_query).unwrap();
    assert_eq!(preflight_out["busy"], false);
    assert_eq!(preflight_out.as_object().unwrap().len(), 13);

    // Cancelling run_1 leaves run_2 (same project) and run_3 (other project) untouched.
    assert_eq!(ask("agent_cancel", run_1, &sha_1)["result"]["state"], "ended");
    assert_eq!(ask("agent_status", run_2, &sha_2)["result"]["state"], "waiting");
    assert_eq!(ask("agent_status", run_3, &sha_3)["result"]["state"], "waiting");
}

#[test]
fn hello_advertises_auth_and_diagnostics_capabilities_and_strict_auth_requests() {
    let f = Fixture::new("auth-caps");
    let hello = f.0.handle(Request::Hello { v: 1, rid: 21 });
    let caps = hello["result"]["caps"].as_array().unwrap();
    for cap in [
        aether_run::auth::AUTH_STATUS_CAPABILITY,
        aether_run::auth::AUTH_LOGIN_CAPABILITY,
        aether_run::auth::ANSWER_DIAGNOSTICS_CAPABILITY,
    ] {
        assert!(caps.iter().any(|v| v == cap), "missing capability {cap}");
    }

    let sid = "0123456789abcdef0123456789abcdef";
    for valid in [
        json!({"op":"agent_auth_status","v":1,"rid":1}),
        json!({"op":"agent_auth_status","v":1,"rid":2,"profile":"agy"}),
        json!({"op":"agent_auth_start","v":1,"rid":3,"profile":"codex","session_id":sid}),
        json!({"op":"agent_auth_start","v":1,"rid":4,"profile":"opencode","session_id":sid,"provider":"openai","ttl_s":180}),
        json!({"op":"agent_auth_poll","v":1,"rid":5,"session_id":sid,"after":0}),
        json!({"op":"agent_auth_input","v":1,"rid":6,"session_id":sid,"input":"ABCD-1234"}),
        json!({"op":"agent_auth_cancel","v":1,"rid":7,"session_id":sid}),
    ] {
        assert!(serde_json::from_value::<Request>(valid.clone()).is_ok(), "{valid}");
    }
    let unknown_field = json!({"op":"agent_auth_start","v":1,"rid":8,"profile":"codex","session_id":sid,"argv":["sh"]});
    assert!(serde_json::from_value::<Request>(unknown_field).is_err());

    let auth_unit = unit_args(&auth::unit(sid), 330, Path::new("/usr/local/bin/aether-node"), "agent-auth-login", &[sid]).unwrap();
    assert!(auth_unit.iter().any(|a| a == "/usr/bin/bwrap"));
    assert_eq!(auth_unit.last().map(String::as_str), Some(sid));
}

#[cfg(target_os = "linux")]
#[test]
fn expired_inactive_running_or_attended_run_reconciles_to_permit_elapsed_without_reboot_false_positive() {
    let seed = |name: &str, expired: bool, attended: bool| -> (Fixture, String) {
        let mut f = Fixture::new(name);
        f.0.policy.terminal = true;
        let (_, start) = f.prepare();
        let Request::Start { spec, .. } = start else { panic!("expected start") };
        let mut spec = AgentSpec::parse(spec.as_bytes()).unwrap();
        let now = now_ms();
        if expired { spec.run.permit.deadline_ms = now - 1; }
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now - 1000).unwrap();
        let origin = serde_json::from_value(json!({
            "wall_ms": now - 2000, "boot_ms": crate::budget::boot_ms().unwrap()
        })).unwrap();
        let boot = (f.0.read_boot)().unwrap();
        let budget = Budget::issue(Some(origin), &spec.run, 1, &digest, &boot).unwrap();
        let mut status = f.0.publish_with_budget(&spec, 1, &wire, &approval, &budget).unwrap();
        let dir = f.0.run_dir(RUN, 1);
        status.state = "running".into();
        write_status(&dir, &status).unwrap();
        if attended {
            status.state = "attended".into();
            status.visit = 1;
            write_status(&dir, &status).unwrap();
        }
        f.0.unit_state = |_| Ok(crate::UnitState::Inactive);
        (f, digest)
    };

    // 1. Inactive running worker after 4h expiry reconciles to ended/permit_elapsed.
    let (f, digest) = seed("reconcile-running", true, false);
    let reply = f.request("agent_status", &digest);
    assert_eq!(reply["result"]["state"], "ended");
    assert_eq!(reply["result"]["reason"], "permit_elapsed");
    assert_eq!(reply["result"]["exit_code"], Value::Null);

    // 2. Inactive attended terminal after 4h expiry reconciles on agent_visit and agent_status.
    let (f, digest) = seed("reconcile-attended", true, true);
    assert_eq!(f.request("agent_visit", &digest)["result"], json!({"visit":1,"state":"unavailable"}));
    let reply = f.request("agent_status", &digest);
    assert_eq!(reply["result"]["state"], "ended");
    assert_eq!(reply["result"]["reason"], "permit_elapsed");
    assert_eq!(reply["result"]["exit_code"], Value::Null);

    // 3. Inactive unit BEFORE expiry stays uncertain (crash is not permit_elapsed).
    let (f, digest) = seed("crash-before-expiry", false, true);
    assert_eq!(f.request("agent_visit", &digest)["result"], json!({"visit":1,"state":"unavailable"}));
    let reply = f.request("agent_status", &digest);
    assert_eq!(reply["result"]["state"], "uncertain");
    assert_eq!(reply["result"]["reason"], "worker_status_unavailable");

    // 4. Rebooted VM (different boot identity) fails closed to uncertain even after deadline.
    let (mut f, digest) = seed("reboot-fail-closed", true, false);
    f.0.read_boot = || Ok("e".repeat(32));
    let reply = f.request("agent_status", &digest);
    assert_eq!(reply["result"]["state"], "uncertain");
    assert_eq!(reply["result"]["reason"], "worker_status_unavailable");
}
