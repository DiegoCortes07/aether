use super::*;
use serde_json::json;
use std::{collections::VecDeque, fs, path::PathBuf, sync::Mutex};

struct Api {
    replies: Mutex<VecDeque<String>>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Api {
    fn with(replies: Vec<String>) -> Self {
        Self { replies: Mutex::new(replies.into()), calls: Mutex::default() }
    }
    fn writes(&self) -> usize {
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

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn fixture() -> (Temp, Store, Record) {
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

fn user() -> String { json!({"login":"alice","id":31}).to_string() }
fn repository() -> String {
    json!({"id":42,"full_name":"team/project","default_branch":"main","archived":false,"disabled":false,"private":true}).to_string()
}
fn ready(reply: &str) -> Vec<String> {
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
