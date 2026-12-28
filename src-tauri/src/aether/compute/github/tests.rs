use super::*;
use serde_json::json;
use std::{collections::VecDeque, fs, path::PathBuf, sync::Mutex};

pub(super) struct Api {
    replies: Mutex<VecDeque<String>>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Api {
    pub(super) fn with(replies: Vec<String>) -> Self {
        Self { replies: Mutex::new(replies.into()), calls: Mutex::default() }
    }
    pub(super) fn writes(&self) -> usize {
        self.calls.lock().unwrap().iter().filter(|args| args.iter().any(|s| s == "POST")).count()
    }
}

impl Runner for Api {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
        panic!("not an authorized GitHub operation")
    }

    fn run_gh(&self, args: &[String], _: &Path, keep_tail: bool) -> Result<(i32, String), String> {
        assert!(!keep_tail);
        assert_eq!(&args[..4], ["api", "--hostname", "github.com", "--method"]);
        self.calls.lock().unwrap().push(args.to_vec());
        let response = self.replies.lock().unwrap().pop_front().expect("unexpected request");
        if response == "LOST" { return Err("raw-secret".into()); }
        Ok((0, response))
    }
}

pub(super) struct Temp(pub(super) PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

pub(super) fn fixture() -> (Temp, Store, Record) {
    let temp = Temp(std::env::temp_dir().join(format!("compute-actions-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&temp.0).unwrap();
    let mut store = Store::open(&temp.0).unwrap();
    let project = store.project("test").unwrap();
    let src = GithubSource {
        slug: "team/project".into(), default: "main".into(), control: "b".repeat(40),
        branch: "topic".into(), tip: "a".repeat(40), base: None,
    };
    let draft = propose(&mut store, &project, &src.tip, &src, 100).unwrap();
    (temp, store, draft)
}

pub(super) fn user() -> String { json!({"login":"alice","id":31}).to_string() }
pub(super) fn repository() -> String {
    json!({"id":42,"full_name":"team/project","default_branch":"main","archived":false,"disabled":false,"private":true,"visibility":"private"}).to_string()
}
pub(super) fn ready(reply: &str) -> Vec<String> {
    let mut result = vec![user(), repository(),
        json!({"id":99,"path":WORKFLOW_PATH,"state":"active"}).to_string(),
        json!({"name":"main","protected":true,"sha":"b".repeat(40)}).to_string(),
        json!({"name":"topic","sha":"a".repeat(40)}).to_string()];
    result.extend(CONTROL_FILES.iter().map(|(_, bytes)| bytes.to_string()));
    result.push(user());
    result.push(reply.to_string());
    result
}

#[test]
fn no_login_or_budget_confirmation_means_no_account_access() {
    let (_tmp, mut store, p) = fixture();
    let api = Api::with(vec![]);
    for (login, gate) in [("", "sin-pago"), ("alice", ""), ("alice", "tengo-saldo"), ("@alice", "bloqueo-cero")] {
        assert!(launch(&api, &mut store, &p, p.challenge(), login, gate, || 200).is_err());
    }
    assert!(launch(&api, &mut store, &p, "bad", "alice", "sin-pago", || 200).is_err());
    assert!(launch(&api, &mut store, &p, p.challenge(), "alice", "sin-pago", || p.plan.expires_ms).is_err());
    assert!(api.calls.lock().unwrap().is_empty());
}

#[test]
fn live_preflight_is_read_only_and_leaves_the_current_proposal_unclaimed() {
    let (_tmp, store, draft) = fixture();
    let api = Api::with(ready("LOST"));
    let before = store.lookup(&draft.plan.run.project, draft.id()).unwrap();
    let text = preflight_check(
        &api, &store, &draft, draft.challenge(), "alice", "sin-pago", || 200,
    ).unwrap();
    assert!(text.contains("team/project") && text.contains("alice"));
    assert!(text.contains(&draft.plan.run.source_sha));
    assert!(text.contains("topic") && text.contains(&"a".repeat(40)));
    assert!(text.contains("main") && text.contains(&"b".repeat(40)));
    assert!(text.contains("privado") && text.contains("No se verificó la facturación"));
    assert!(api.calls.lock().unwrap().iter().all(|args| args[4] == "GET"));
    assert_eq!(api.replies.lock().unwrap().len(), 1);
    assert_eq!(api.writes(), 0);
    let after = store.lookup(&draft.plan.run.project, draft.id()).unwrap();
    assert_eq!(after.phase, before.phase);
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.account, before.account);
}

#[test]
fn live_preflight_rejects_bad_local_gate_before_api_and_bad_live_control_without_claim() {
    let (_tmp, store, draft) = fixture();
    let no_calls = Api::with(vec![]);
    assert!(preflight_check(
        &no_calls, &store, &draft, "stale", "alice", "sin-pago", || 200,
    ).is_err());
    assert!(preflight_check(
        &no_calls, &store, &draft, draft.challenge(), "alice", "tengo-saldo", || 200,
    ).is_err());
    assert!(no_calls.calls.lock().unwrap().is_empty());

    let mut replies = ready("unused");
    replies[3] = json!({"name":"main","protected":false,"sha":"b".repeat(40)}).to_string();
    let api = Api::with(replies);
    assert!(preflight_check(
        &api, &store, &draft, draft.challenge(), "alice", "bloqueo-cero", || 200,
    ).is_err());
    assert_eq!(api.writes(), 0);
    let retained = store.lookup(&draft.plan.run.project, draft.id()).unwrap();
    assert_eq!(retained.phase, Phase::Proposed);
    assert_eq!(retained.revision, draft.revision);
    assert!(retained.account.is_none());
}

#[test]
fn live_preflight_rechecks_expiry_after_provider_observations_without_claiming() {
    let (_tmp, store, draft) = fixture();
    let api = Api::with(ready("unused"));
    let checks = std::cell::Cell::new(0);
    let result = preflight_check(
        &api, &store, &draft, draft.challenge(), "alice", "sin-pago", || {
            checks.set(checks.get() + 1);
            if checks.get() == 1 { 200 } else { draft.plan.expires_ms }
        },
    );
    assert!(result.is_err(), "expiry during GETs invalidates the displayed check");
    assert_eq!(checks.get(), 2);
    assert_eq!(api.writes(), 0);
    assert_eq!(store.lookup(&draft.plan.run.project, draft.id()).unwrap().phase, Phase::Proposed);
}

#[test]
fn only_confirmed_private_repositories_can_issue_a_new_dispatch() {
    let (_tmp, mut store, draft) = fixture();
    for (flag, visibility) in [
        (json!(false), json!("public")), (json!(true), json!("internal")),
        (json!(true), Value::Null), (Value::Null, json!("private")),
        (json!("true"), json!("private")),
    ] {
        let mut repo: Value = serde_json::from_str(&repository()).unwrap();
        repo["private"] = flag;
        repo["visibility"] = visibility;
        let api = Api::with(vec![user(), repo.to_string()]);
        let error = launch(&api, &mut store, &draft, draft.challenge(), "alice", "sin-pago", || 200)
            .err().expect("a paid-use declaration is not consent to public logs or artifacts");
        assert!(error.contains("privado"));
        assert_eq!(api.writes(), 0);
        let retained = store.lookup(&draft.plan.run.project, draft.id()).unwrap();
        assert_eq!(retained.phase, Phase::Proposed);
        assert_eq!(retained.revision, draft.revision);
        assert!(retained.account.is_none());
    }
}

#[test]
fn unprotected_moved_or_modified_control_and_wrong_account_cannot_dispatch() {
    let (_tmp, mut store, p) = fixture();
    for (i, replacement) in [
        (0, json!({"login":"bob","id":32}).to_string()),
        (1, json!({"id":42,"full_name":"other/project","default_branch":"main","archived":false}).to_string()),
        (2, json!({"id":99,"path":WORKFLOW_PATH,"state":"disabled_manually"}).to_string()),
        (3, json!({"name":"main","protected":false,"sha":"b".repeat(40)}).to_string()),
        (4, json!({"name":"topic","sha":"e".repeat(40)}).to_string()),
        (5, "different workflow".into()),
        (6, "different control code".into()),
        (7, "different runner tests".into()),
        (8, "different ABI parser".into()),
    ] {
        let mut replies = ready("LOST");
        replies[i] = replacement;
        let api = Api::with(replies);
        assert!(launch(&api, &mut store, &p, p.challenge(), "alice", "sin-pago", || 200).is_err());
        assert_eq!(api.writes(), 0);
        assert_eq!(store.lookup(&p.plan.run.project, p.id()).unwrap().phase, Phase::Proposed);
    }
}

#[test]
fn only_closed_fields_are_dispatched_and_a_lost_response_is_never_replayed() {
    let (_tmp, mut store, p) = fixture();
    let api = Api::with(ready("LOST"));
    let lost = launch(&api, &mut store, &p, p.challenge(), "alice", "bloqueo-cero", || 200).unwrap();
    assert_eq!(lost.phase, Phase::Uncertain);
    assert!(lost.handle.is_none());
    let empty = Api::with(vec![]);
    let repo = crate::aether::compute::source::Checkout::new(&empty, Path::new("."));
    let card = crate::aether::compute::compile::command(
        &mut store, &repo, &p.plan.run.project, &format!("ver {}", p.id()), || 205,
    ).unwrap();
    assert!(card.contains(&format!("Aether Compute {}.1 {}", p.id(), p.plan.run.source_sha)));
    assert!(card.contains(&format!("/compilar actualizar {}", p.id())));
    assert!(!card.contains("/compilar cerrar") && !card.contains("/compilar confirmar"));
    assert!(empty.calls.lock().unwrap().is_empty());
    assert!(launch(&api, &mut store, &lost, p.challenge(), "alice", "bloqueo-cero", || 210).is_err());
    assert!(launch(&api, &mut store, &p, p.challenge(), "alice", "bloqueo-cero", || 210).is_err());
    assert_eq!(api.writes(), 1);
    let calls = api.calls.lock().unwrap();
    let post = calls.last().unwrap();
    assert!(post.iter().any(|s| s == "repos/team/project/actions/workflows/aether-compute.yml/dispatches"));
    assert!(post.contains(&format!("inputs[run]={}", p.id())));
    assert!(post.contains(&format!("inputs[commit]={}", p.plan.run.source_sha)));
    assert!(post.contains(&format!("inputs[control]={}", "b".repeat(40))));
    assert!(post.contains(&format!("inputs[spec_sha]={}", p.digest)));
    assert!(post.iter().any(|s| s == "ref=main"));
    assert_eq!(post.iter().filter(|s| s.starts_with("inputs[")).count(), 5);
}

#[test]
fn an_explicit_provider_reference_is_saved_for_recovery() {
    let (_tmp, mut store, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":56789123456}"#));
    let record = launch(&api, &mut store, &p, p.challenge(), "alice", "sin-pago", || 200).unwrap();
    assert_eq!(record.handle.as_deref(), Some("56789123456"));
    assert_eq!(record.phase, Phase::Active);
    let saved = store.lookup(&p.plan.run.project, p.id()).unwrap();
    let account = Account::parse(saved.account.as_deref().unwrap()).unwrap();
    assert_eq!((account.user, account.repo, account.workflow), (31, 42, 99));
    assert_eq!(api.writes(), 1);
}

pub(super) fn provider_run(p: &Record) -> Value {
    json!({"id":101,"path":WORKFLOW_PATH,"workflow_id":99,"repo":42,"actor":31,
        "head_branch":"main","head_sha":"b".repeat(40),"event":"workflow_dispatch",
        "run_attempt":1, "display_title":format!("Aether Compute {}.1 {}", p.id(),p.plan.run.source_sha),
        "status":"in_progress","conclusion":null})
}

fn lost_offer() -> (Temp, Store, Record) {
    let (tmp, mut db, p) = fixture();
    let offer = launch(&Api::with(ready("LOST")), &mut db, &p, p.challenge(), "alice", "sin-pago", || 101).unwrap();
    (tmp, db, offer)
}

#[test]
fn reconcile_lost_requires_unique_display_identity_and_pins_the_handle() {
    let (_tmp, mut db, old) = lost_offer();
    let run = provider_run(&old);
    for invalid in [json!({"total":0,"count":0,"rows":[]}),
                    json!({"total":2,"count":2,"rows":[run,run]}),
                    json!({"total":2,"count":1,"rows":[run]})] {
        let api = Api::with(vec![user(),repository(),invalid.to_string()]);
        assert!(resolve(&api, &mut db, &old, 102).is_err());
        assert_eq!(api.writes(), 0);
    }
    let api = Api::with(vec![user(),repository(),json!({"total":1,"count":1,"rows":[run]}).to_string()]);
    let (bound, state) = resolve(&api, &mut db, &old, 105).unwrap();
    assert_eq!(state, Remote::Running);
    assert_eq!(bound.handle.as_deref(), Some("101"));
    assert_eq!(api.writes(), 0);
    for (key, wrong) in [("head_sha",json!("a".repeat(40))), ("repo",json!(99)), ("actor",json!(1)),
        ("run_attempt",json!(2)), ("workflow_id",json!(1)), ("id",json!(102)), ("head_branch",json!("test")),
        ("event",json!("push")), ("path",json!("other")), ("display_title",json!("wrong"))] {
        let mut bad = run.clone();
        bad[key] = wrong;
        let api = Api::with(vec![user(), repository(), bad.to_string()]);
        assert!(resolve(&api,&mut db,&bound,106).is_err());
        assert_eq!(api.writes(), 0);
    }
}

#[test]
fn cancel_binds_identity_before_calling_and_lost_reply_is_not_proof_of_stop() {
    let (_tmp, mut db, old) = lost_offer();
    let api = Api::with(vec![user(),repository(),
        json!({"total":1,"count":1,"rows":[provider_run(&old)]}).to_string(),user(),"LOST".into()]);
    assert!(cancel(&api, &mut db, &old, "wrong", || 103).is_err());
    assert!(api.calls.lock().unwrap().is_empty());
    let stopped = cancel(&api,&mut db,&old,old.challenge(),|| 104).unwrap();
    assert!(stopped.stop_requested);
    assert_eq!(stopped.phase, Phase::Uncertain);
    assert_eq!(stopped.handle.as_deref(), Some("101"));
    assert!(stopped.outcome.is_none());
    assert_eq!(api.writes(), 1);
    assert!(api.calls.lock().unwrap().last().unwrap().iter().any(|a| a.ends_with("actions/runs/101/cancel")));
}

#[test]
fn a_selected_containing_branch_needs_both_the_exact_live_tip_and_an_ancestor_witness() {
    let temp = Temp(std::env::temp_dir().join(format!("compute-branch-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&temp.0).unwrap();
    let mut db = Store::open(&temp.0).unwrap();
    let project = db.project("project").unwrap();
    let candidate = "a".repeat(40);
    let src = GithubSource {
        slug: "team/project".into(), default: "main".into(), control: "b".repeat(40),
        branch: "stable/next".into(), tip: "c".repeat(40), base: None,
    };
    let draft = propose(&mut db, &project, &candidate, &src, 100).unwrap();
    for (tip, base, permitted) in [
        (&src.control, &candidate, false), (&src.tip, &src.control, false), (&src.tip, &candidate, true),
    ] {
        let mut responses = ready("unused");
        responses[4] = json!({"name":src.branch, "sha":tip}).to_string();
        responses.insert(5, json!({"status":"ahead", "base":base}).to_string());
        let api = Api::with(responses);
        let observed = preflight_check(&api, &db, &draft, draft.challenge(), "alice", "sin-pago", || 200);
        assert_eq!(observed.is_ok(), permitted);
        assert_eq!(api.writes(), 0);
        assert!(api.calls.lock().unwrap().iter().flatten().any(|s| s.ends_with("/branches/stable/next")));
        if let Ok(card) = observed {
            assert!(card.contains(&candidate) && card.contains(&src.tip) && card.contains("stable/next"));
        }
    }
}
