use aether_run::{decide, sha256, Approval, ApprovalBinding, Decision, DecisionInput, Effects,
    FailureClass, Limits, Permit, Recipe, RetryBudget, Run, RunState, Attempt, AttemptState};

const RECIPE: &str = r#"{
  "recipe":1,"name":"release-linux","title":"Build Aether","kind":"task",
  "source":"project","steps":[{"run":["cargo","build","--release"],"cwd":"src-tauri"}],
  "limits":{"timeSecs":5400,"idleSecs":600,"logMb":64},
  "retry":{"infrastructure":2,"code":0},"effects":"none"
}"#;

fn run() -> Run {
    Run {
        id: "0123456789abcdef0123456789abcdef".into(),
        project: "aether".into(),
        source_sha: "a".repeat(40),
        destination: "machine-exact".into(),
        state: RunState::Waiting,
        desired: aether_run::Desired::Run,
        owner: "owner-a".into(),
        epoch: 1,
        recipe: Recipe::parse(RECIPE).unwrap(),
        permit: Permit {
            version: 1,
            run: "0123456789abcdef0123456789abcdef".into(),
            limits: Limits { time_secs: 5400, idle_secs: Some(600), log_mb: 64, recheck_secs: None },
            retries: RetryBudget { infrastructure: 2, code: 0 },
            effects: Effects::None,
            deadline_ms: 100_000,
        },
        attempts: vec![],
    }
}

#[test]
fn recipe_uses_argv_and_rejects_unknown_keys_and_external_recheck() {
    let recipe = Recipe::parse(RECIPE).unwrap();
    assert_eq!(recipe.steps[0].run, ["cargo", "build", "--release"]);
    assert!(Recipe::parse(&RECIPE.replace("\"effects\":\"none\"", "\"effects\":\"none\",\"surprise\":true")).is_err());
    let external_recheck = RECIPE.replace("\"effects\":\"none\"", "\"effects\":\"external\",\"recheck\":{\"clean\":true}");
    assert!(Recipe::parse(&external_recheck).is_err());
    assert!(Recipe::parse(&RECIPE.replace("\"timeSecs\":5400", "\"timeSecs\":0")).is_err());
}

#[test]
fn permit_denies_unknown_fields_and_zero_limits() {
    let mut permit = run().permit;
    permit.limits.time_secs = 0;
    assert!(permit.validate().is_err());
    let text = serde_json::to_string(&run().permit).unwrap();
    assert!(serde_json::from_str::<Permit>(&text.replace("\"version\":1", "\"version\":1,\"extra\":0")).is_err());
}

#[test]
fn new_run_starts_at_epoch_one_and_rejects_short_identity() {
    let template = run();
    let fresh = Run::new(template.id.clone(), template.project.clone(), template.source_sha.clone(),
        template.destination.clone(), template.owner.clone(), template.recipe.clone(), template.permit.clone()).unwrap();
    assert_eq!(fresh.epoch, 1);
    assert!(Run::new("short", template.project, template.source_sha, template.destination,
        template.owner, template.recipe, template.permit).is_err());
}

#[test]
fn approval_binds_exact_bytes_and_every_binding_field_until_expiry() {
    let binding = ApprovalBinding { project: "aether".into(), source_sha: "b".repeat(40),
        destination: "machine-exact".into(), recipe_sha: "c".repeat(64),
        limits: run().permit.limits };
    let approval = Approval::bind(b"frozen bytes\n", binding.clone(), 500).unwrap();
    assert!(approval.matches(b"frozen bytes\n", &binding, 499));
    assert!(!approval.matches(b"frozen bytes", &binding, 499));
    assert!(!approval.matches(b"frozen bytes\n", &ApprovalBinding { destination: "other".into(), ..binding.clone() }, 499));
    assert!(!approval.matches(b"frozen bytes\n", &binding, 500));
    assert_eq!(sha256(b"frozen bytes\n").len(), 64);
    assert!(sha256(b"frozen bytes\n").bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

#[test]
fn decision_never_dispatches_uncertain_or_external_retries_and_bounds_retries() {
    let mut value = run();
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 10, failure: None }), Decision::StartAttempt { attempt: 1 });
    value.state = RunState::Uncertain;
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 10, failure: None }), Decision::Hold);
    // An expired permit stops further scheduling; it is not a remote receipt.
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 100_000, failure: None }), Decision::Hold);
    value.state = RunState::Active;
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 100_000, failure: None }), Decision::Stop);

    value.state = RunState::Waiting;
    value.attempts.push(Attempt { number: 1, state: AttemptState::Failed,
        failure: Some(FailureClass::Infrastructure), effects: Effects::None, active_secs: 10 });
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 10, failure: Some(FailureClass::Infrastructure) }), Decision::StartAttempt { attempt: 2 });

    value.recipe.effects = Effects::External;
    assert!(value.validate().is_err(), "a recipe cannot widen its permit");
    value.permit.effects = Effects::External;
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 10, failure: Some(FailureClass::Infrastructure) }), Decision::RequireUser);
}

#[test]
fn another_attempt_cannot_cover_an_unresolved_one_or_renew_elapsed_time() {
    let mut value = run();
    let failed = Attempt { number: 2, state: AttemptState::Failed, failure: Some(FailureClass::Infrastructure),
        effects: Effects::None, active_secs: 1800 };
    value.attempts = vec![Attempt { number: 1, state: AttemptState::Offered, failure: None,
        effects: Effects::None, active_secs: 3600 }, failed];
    assert!(value.validate().is_err());
    value.attempts[0].state = AttemptState::Failed;
    value.attempts[0].failure = Some(FailureClass::Infrastructure);
    assert_eq!(decide(&DecisionInput { run: &value, now_ms: 10, failure: Some(FailureClass::Infrastructure) }), Decision::RequireUser);
}
