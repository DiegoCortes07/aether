use super::*;
use serde_json::json;

fn build(kind: &str, mode: &str, n: u32) -> Result<Night, String> {
    let args = json!({"kind":kind, "mode":mode, "objective":"literal\ncon segunda línea",
        "plan":["mapa", "gráfica"],"count":n,
        "executors":[{"program":"codex"},{"program":"gentle-shell","profile":"revisor"}],
        "checks":[["cargo","test"]]});
    Night::new(
        &args,
        &"a".repeat(40),
        &super::super::Limits::default(),
        1000,
        false,
    )
}

#[test]
fn grant_refuses_direct_publication_integration_and_inline_shells() {
    for cmd in [
        json!(["git", "push", "origin", "main"]),
        json!(["git", "merge", "other"]),
        json!(["git", "-c", "alias.foo=push", "foo"]),
        json!(["cmd", "/c", "echo"]),
        json!(["node", "-e", "process.exit()"]),
        json!(["cargo", "publish"]),
    ] {
        for field in ["checks", "benchmark", "visual"] {
            let mut args = json!({"kind":"objetivo","objective":"mejorar notas","executors":[{"program":"codex"}],"checks":[["cargo","test"]]});
            args[field] = if field == "checks" {
                json!([cmd])
            } else {
                cmd.clone()
            };
            assert!(
                Night::new(&args, &"a".repeat(40), &Default::default(), 1000, false).is_err(),
                "{args}"
            );
        }
    }
}

#[test]
fn older_workbenches_roundtrip_without_an_implicit_grant() {
    use super::super::{Kind, Limits, Workbench};
    let w = Workbench::new(
        "w1",
        None,
        "C:/repo",
        "main",
        "texto",
        Kind::Goal,
        Limits::default(),
        &[],
        10,
    )
    .unwrap();
    let json = serde_json::to_value(&w).unwrap();
    assert!(json.get("night").is_none());
    assert_eq!(serde_json::from_value::<Workbench>(json).unwrap(), w);
}

#[test]
fn four_contracts_pin_prompt_and_topology() {
    let goal = build("objetivo", "encadenado", 1).unwrap();
    assert_eq!(goal.tracks.len(), 1);
    assert_eq!(goal.tracks[0].criteria, ["mapa", "gráfica"]);
    assert_eq!(goal.grant.original, "literal\ncon segunda línea");
    assert_eq!(goal.grant.deadline, 1000 + 36_000_000);
    let chain = build("mejora", "encadenado", 3).unwrap();
    assert_eq!(chain.tracks[0].budget, 3);
    let variants = build("mejora", "variantes", 3).unwrap();
    assert_eq!(variants.tracks.len(), 3);
    assert!(variants
        .tracks
        .iter()
        .all(|t| t.budget == 1 && t.last.is_none()));
    assert_eq!(
        build("pistas", "independiente", 2).unwrap().tracks[1].id,
        "F2"
    );
    assert!(build("descubrimiento", "independiente", 2)
        .unwrap()
        .tracks
        .is_empty());
    assert!(build("objetivo", "variantes", 3).is_err());
    assert!(build("mejora", "variantes", 6).is_err());
}

#[test]
fn morning_report_never_promotes_a_failed_candidate() {
    use super::super::{Kind, Limits, Workbench};
    let mut w = Workbench::new(
        "w1",
        None,
        "C:/repo",
        "main",
        "texto",
        Kind::Goal,
        Limits::default(),
        &[],
        10,
    )
    .unwrap();
    let mut n = build("pistas", "independiente", 2).unwrap();
    n.tracks[0].status = "no_gain".into();
    n.tracks[1].status = "blocked".into();
    n.base_moved = true;
    n.candidates.push(Candidate {
        id: "bad".into(),
        track: "F1".into(),
        sha: "c".repeat(40),
        stage: "no_gain".into(),
        before: json!(20),
        after: json!(22),
        ..Default::default()
    });
    w.night = Some(n);
    let report = super::super::render_report(&w, &[]);
    for text in [
        "F1",
        "F2",
        "Experimento sin mejora",
        "Bloqueado",
        "base_moved",
        "20",
        "22",
    ] {
        assert!(report.contains(text), "{text}: {report}");
    }
    assert!(!report.contains("/merge w1:F1"));
}

#[test]
fn grant_is_explicit_bounded_and_not_a_shell_escape() {
    let mut args = json!({"kind":"objetivo","objective":"hola","checks":[["cargo","test"]],"executors":[{"program":"claude"}]});
    let make = |v: &serde_json::Value, local_only| {
        Night::new(
            v,
            &"b".repeat(40),
            &super::super::Limits::default(),
            1000,
            local_only,
        )
    };
    assert!(make(&args, true).is_err());
    let night = make(&args, false).unwrap();
    let card = night.card();
    for key in [
        "cargo",
        "test",
        "claude",
        "hola",
        "bbbbbbbb",
        "UTC",
        "sin promoción",
    ] {
        assert!(card.contains(key), "{key}: {card}");
    }
    for (k, v) in [
        ("executors", json!([{"program":"bash"}])),
        ("checks", json!([])),
        ("attempt_timeout", json!(0)),
        ("max_fixes", json!(3)),
        ("cloud", json!("yes")),
    ] {
        let mut bad = args.clone();
        bad[k] = v;
        assert!(make(&bad, false).is_err(), "{k}");
    }
    let mut cloud = args.clone();
    cloud["cloud"] = json!(true);
    let grant = make(&cloud, false).unwrap().card();
    assert!(grant.contains("aether/night-") && grant.contains("aether-cloud/<batch>"));
    args["checks"] = json!([["cargo", "build"]]);
    assert_ne!(make(&args, false).unwrap().card(), card);
}

#[test]
fn explicit_benchmark_is_mandatory_even_without_discovery() {
    let n=super::Night::new(&serde_json::json!({"kind":"objetivo","objective":"bajar la latencia","checks":[["cargo","test"]],"benchmark":["node","bench.js"],"executors":[{"program":"codex"}]}),&"a".repeat(40),&Default::default(),1,false).unwrap();
    assert_eq!(n.tracks[0].category, "performance");
}

#[test]
fn until_return_horizon_refuses_fixed_deadline_and_renders_allocation_and_approval() {
    let limits = super::super::Limits {
        until_return: true,
        max_hours: None,
        ..super::super::Limits::default()
    };
    let args = json!({
        "kind": "pistas",
        "objective": "Tres mejoras",
        "plan": ["uno", "dos"],
        "max_ideas": 3,
        "executors": [{"program": "codex", "model": "gpt-5"}, {"program": "claude"}],
        "checks": [["cargo", "test"]]
    });
    let mut n = Night::new(&args, &"a".repeat(40), &limits, 1000, false).unwrap();
    assert_eq!(n.grant.horizon, Horizon::UntilReturn);
    assert_eq!(n.grant.deadline, 0);
    assert_eq!(n.grant.max_ideas, 3);
    assert_eq!(n.grant.allocation.len(), 3);
    assert_eq!(n.grant.allocation[0].track, "F1");
    assert_eq!(n.grant.allocation[1].track, "F2");
    assert_eq!(n.grant.allocation[2].track, "X1");
    assert_eq!(n.round, 1);
    assert_eq!(n.tracks[0].origin, "user");

    let sha1 = n.grant.compute_approval_sha("C:/repo", "main", &limits);
    n.grant.approval_sha = Some(sha1.clone());
    let sha2 = n.grant.compute_approval_sha("C:/repo", "main", &limits);
    assert_eq!(sha1, sha2, "approval_sha must be idempotent");
    let sha_other = n.grant.compute_approval_sha("C:/repo", "develop", &limits);
    assert_ne!(sha1, sha_other);

    let card = n.card();
    let approval_line = format!("Aprobación: {}", &sha1[..12]);
    for expected in [
        "Horizonte: hasta que vuelvas",
        "Ideas máximas: 3 · Iteraciones máximas: 5 · Destino: local",
        approval_line.as_str(),
        "Reparto de ideas entre agentes:",
        "|Pista|Agente|Crítico previsto|",
        "|F1|codex (gpt-5)|claude|",
        "|F2|claude|codex (gpt-5)|",
        "|X1|codex (gpt-5)|claude|",
    ] {
        assert!(card.contains(expected), "{expected} not found in:\n{card}");
    }

    // Refuses explicit deadline_ms under until_return.
    let mut with_deadline = args.clone();
    with_deadline["deadline_ms"] = json!(50_000_000u64);
    assert!(Night::new(&with_deadline, &"a".repeat(40), &limits, 1000, false).is_err());

    // Refuses unknown horizon string.
    let mut bad_horizon = args;
    bad_horizon["horizon"] = json!("forever");
    assert!(Night::new(&bad_horizon, &"a".repeat(40), &Default::default(), 1000, false).is_err());
}

#[test]
fn execution_target_remote_node_fails_closed_in_grant_and_local_driver() {
    use super::execution::{LocalStepDriver, StepDriver, StepRequest};
    use std::path::Path;

    let remote_args = json!({
        "kind": "objetivo",
        "objective": "probar remoto",
        "executors": [{"program": "claude"}],
        "checks": [["cargo", "test"]],
        "execution_target": {"kind": "remote_node", "node_id": "mac-mini", "endpoint_ref": "ssh://mac"}
    });
    let err = Night::new(&remote_args, &"a".repeat(40), &Default::default(), 1000, false).unwrap_err();
    assert!(err.contains("Compute 3.1"), "{err}");

    let mut local_str = remote_args.clone();
    local_str["execution_target"] = json!("local");
    let ok = Night::new(&local_str, &"a".repeat(40), &Default::default(), 1000, false).unwrap();
    assert_eq!(ok.grant.target, ExecutionTarget::Local);
    assert_eq!(ok.grant.target.label(), "local");

    let remote = ExecutionTarget::RemoteNode {
        node_id: "mac-mini".into(),
        endpoint_ref: "ssh://mac".into(),
    };
    assert!(!remote.is_local());
    assert_eq!(remote.label(), "remoto:mac-mini");

    fn ok_turn(
        _: &Executor,
        _: &Path,
        _: &str,
        _: Option<&str>,
        _: Option<&[String; 2]>,
        _: bool,
        _: u64,
        _: &dyn Fn() -> bool,
        _: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<String, String> {
        Ok("ok".into())
    }
    let driver = LocalStepDriver { turn: ok_turn };
    let exec = Executor {
        program: "claude".into(),
        model: None,
        profile: None,
    };
    let mut noop_id = |_: &str, _: &str| Ok(());
    let fail = driver
        .execute(
            &StepRequest {
                approval_sha: "abc",
                owner: "local",
                epoch: 1,
                target: &remote,
                executor: &exec,
                cwd: Path::new("."),
                brief: "hi",
                resume: None,
                images: None,
                read_only: true,
                deadline_ms: 9999,
            },
            &|| false,
            &mut noop_id,
        )
        .unwrap_err();
    assert_eq!(fail.class, FailureClass::ProviderUnavailable);
    assert!(!fail.global_executor_fault);
    assert!(fail.detail.contains("Compute 3.1"));

    let receipt = driver
        .execute(
            &StepRequest {
                approval_sha: "abc",
                owner: "local",
                epoch: 1,
                target: &ExecutionTarget::Local,
                executor: &exec,
                cwd: Path::new("."),
                brief: "hi",
                resume: None,
                images: None,
                read_only: true,
                deadline_ms: 9999,
            },
            &|| false,
            &mut noop_id,
        )
        .unwrap();
    assert_eq!(receipt.reply, "ok");
    assert_eq!(receipt.target, ExecutionTarget::Local);
    assert_eq!(receipt.failure_class, None);
}

#[test]
fn allocation_validates_explicit_assignments_fills_proactive_slots_and_supports_idea_count() {
    let discover = json!({
        "kind": "descubrimiento",
        "objective": "idear mejoras",
        "idea_count": 3,
        "executors": [{"program": "codex"}, {"program": "claude"}],
        "checks": [["cargo", "test"]]
    });
    let n = Night::new(&discover, &"a".repeat(40), &Default::default(), 1000, false).unwrap();
    assert_eq!((n.grant.count, n.grant.max_ideas), (3, 3));
    assert_eq!(
        n.grant
            .allocation
            .iter()
            .map(|a| a.track.as_str())
            .collect::<Vec<_>>(),
        vec!["P1", "P2", "P3"]
    );

    // Explicit allocation for user tracks + auto-filled proactive slot X1.
    let pistas = json!({
        "kind": "pistas",
        "objective": "dos ideas",
        "plan": ["uno", "dos"],
        "max_ideas": 3,
        "executors": [{"program": "codex"}, {"program": "agy"}, {"program": "claude"}],
        "allocation": [
            {"track": "F1", "executor": 1, "critic": 0},
            {"track": "F2", "executor": 2, "critic": 0}
        ],
        "checks": [["cargo", "test"]]
    });
    let n = Night::new(&pistas, &"a".repeat(40), &Default::default(), 1000, false).unwrap();
    assert_eq!(n.grant.allocation.len(), 3);
    assert_eq!((n.grant.allocation[0].executor, n.grant.allocation[0].critic), (1, Some(0)));
    assert_eq!((n.grant.allocation[1].executor, n.grant.allocation[1].critic), (2, Some(0)));
    assert_eq!(n.grant.allocation[2].track, "X1");

    // Unauthorized critic (agy = index 1), out-of-range executor, missing track, duplicate track.
    for bad in [
        json!([{"track": "F1", "executor": 0, "critic": 1}, {"track": "F2", "executor": 2}]),
        json!([{"track": "F1", "executor": 9}, {"track": "F2", "executor": 0}]),
        json!([{"track": "F1", "executor": 0}]),
        json!([{"track": "F1", "executor": 0}, {"track": "F1", "executor": 2}, {"track": "F2", "executor": 0}]),
        json!([]),
    ] {
        let mut args = pistas.clone();
        args["allocation"] = bad;
        assert!(Night::new(&args, &"a".repeat(40), &Default::default(), 1000, false).is_err());
    }
}

#[test]
fn failure_class_separates_timeouts_infra_quota_auth_and_code() {
    assert_eq!(
        FailureClass::classify_error("rate limit 429", true, false),
        (FailureClass::TaskTimeout, false),
        "timeout must never be treated as a global executor fault"
    );
    assert_eq!(
        FailureClass::classify_error("HTTP 429 rate limit", false, false),
        (FailureClass::QuotaExhausted, true)
    );
    assert!(FailureClass::QuotaExhausted.is_global_executor_fault());
    assert_eq!(
        FailureClass::classify_error("proveedor no disponible", false, false),
        (FailureClass::ProviderUnavailable, true)
    );
    assert!(FailureClass::ProviderUnavailable.is_global_executor_fault());
    assert_eq!(
        FailureClass::classify_error("connection reset by peer", false, false),
        (FailureClass::TransientInfra, false)
    );
    assert!(!FailureClass::TransientInfra.is_global_executor_fault());
    assert_eq!(
        FailureClass::classify_error("login requerido", false, false),
        (FailureClass::AuthOrPermission, true)
    );
    assert_eq!(
        FailureClass::classify_error("permiso denegado", false, false),
        (FailureClass::AuthOrPermission, false)
    );
    assert_eq!(
        FailureClass::classify_error("429 en check", false, true),
        (FailureClass::CodeOrCheckFailure, false)
    );
    assert_eq!(
        FailureClass::classify_error("cargo test failed", false, false),
        (FailureClass::CodeOrCheckFailure, false)
    );
}

#[test]
fn legacy_night_snapshot_deserializes_with_defaults() {
    let legacy = json!({
        "revision": 1,
        "grant": {
            "kind": "objetivo",
            "mode": "encadenado",
            "original": "hola",
            "plan": [],
            "base_sha": "a".repeat(40),
            "executors": [{"program": "claude"}],
            "checks": [["cargo", "test"]],
            "benchmark": null,
            "visual": null,
            "noise_pct": 5.0,
            "cloud": false,
            "count": 1,
            "max_iterations": 5,
            "deadline": 100000,
            "reserve_ms": 900000,
            "timeout_ms": 1800000,
            "max_fixes": 2
        },
        "tracks": [{
            "id": "G1",
            "category": "goal",
            "title": "hola",
            "criteria": ["hola"],
            "spec": null,
            "last": null,
            "budget": 1,
            "passes": 0,
            "fixes": 0,
            "status": "pending",
            "reason": "",
            "started_ms": 0,
            "ended_ms": 0
        }],
        "attempts": [],
        "candidates": [],
        "findings": [],
        "base_moved": false,
        "incidents": [],
        "unavailable": []
    });
    let n: Night = serde_json::from_value(legacy).unwrap();
    assert_eq!(n.grant.horizon, Horizon::Fixed);
    assert_eq!(n.grant.target, ExecutionTarget::Local);
    assert_eq!(n.grant.idea_cap(), 1);
    assert_eq!(n.tracks[0].goal_state, GoalState::Pending);
    assert_eq!(n.tracks[0].verification_state, VerificationState::Unverified);
    assert_eq!(n.current_round(), 1);
}
