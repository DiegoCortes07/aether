use super::*;
use serde_json::json;
use crate::aether::workspace::Runner;
use std::{path::Path, sync::Mutex};

fn review(login: &str, state: &str) -> Value {
    json!({"id":123,"login":login,"association":"COLLABORATOR","state":state,"sha":"a".repeat(40)})
}

#[test]
fn review_is_independent_current_and_not_overruled() {
    let authors = ["author".to_owned(), "fixer".to_owned()].into_iter().collect();
    let sha = "a".repeat(40);
    let yes = review("peer", "APPROVED");
    let verdict = |rows: &[Value]| decide(rows, &authors, &sha).unwrap();
    assert_eq!(verdict(std::slice::from_ref(&yes)), Decision::Approve(Approval { id: 123, login: "peer".into() }));
    assert_eq!(verdict(&[review("AUTHOR", "APPROVED"), review("fixer", "APPROVED")]), Decision::Wait);
    assert_eq!(verdict(&[yes.clone(), review("peer", "DISMISSED")]), Decision::Wait);
    assert_eq!(verdict(&[yes.clone(), review("another", "CHANGES_REQUESTED")]), Decision::Changes);
    assert_eq!(verdict(&[review("peer", "CHANGES_REQUESTED"), yes.clone()]), Decision::Approve(Approval { id: 123, login: "peer".into() }));
    // A request for changes on an earlier candidate still blocks, without a new correction, until that reviewer votes again.
    let mut before = review("another", "CHANGES_REQUESTED");
    before["sha"] = json!("b".repeat(40));
    assert_eq!(verdict(&[before.clone(), yes.clone()]), Decision::Wait);
    assert_eq!(verdict(&[before.clone(), review("another", "DISMISSED"), yes.clone()]), Decision::Approve(Approval { id: 123, login: "peer".into() }));
    assert_eq!(verdict(&[before, review("another", "APPROVED")]), Decision::Approve(Approval { id: 123, login: "another".into() }));
    for (field, value) in [("sha", json!("b".repeat(40))), ("association", json!("NONE")), ("state", json!("COMMENTED"))] {
        let mut wrong = yes.clone();
        wrong[field] = value;
        assert_eq!(verdict(&[wrong]), Decision::Wait);
    }
}

struct Recorder(Mutex<Vec<Vec<String>>>);
impl Runner for Recorder {
    fn run(&self, _: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
        self.0.lock().unwrap().push(args.to_vec());
        Ok((0, "{}".into()))
    }
}

#[test]
fn promotion_requires_review_and_uses_before_and_after_without_force() {
    let fixture = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"));
    let p = super::super::Profile::parse(fixture).unwrap();
    let runner = Recorder(Mutex::default());
    let c = Client::new(&runner, Path::new("."), &p);
    let remote = Remote { login: "operator".into(), node: "node".into(), base: "b".repeat(40),
        control: "c".repeat(40), temporary: Some("d".repeat(40)) };
    let mut b = Batch::new(vec![], remote.base.clone(), remote.control.clone());
    b.stage = Stage::Verified;
    b.candidate.clone_from(&remote.temporary);
    assert!(c.update_target(&b, &remote).is_err());
    assert!(runner.0.lock().unwrap().is_empty());
    b.approval = Some(Approval { login: "peer".into(), id: 123 });
    b.pr = Some(42);
    b.run = Some(50);
    let mut stale = remote.clone();
    stale.base = "e".repeat(40);
    assert!(c.update_target(&b, &stale).is_err());
    assert!(runner.0.lock().unwrap().is_empty());
    // No server acknowledgement: even the correct request has no successful receipt.
    assert!(c.update_target(&b, &remote).is_err());
    let calls = runner.0.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].contains(&"ref=refs/heads/develop".to_owned()));
    assert!(calls[0].contains(&format!("before={}", remote.base)));
    assert!(calls[0].contains(&format!("after={}", "d".repeat(40))));
    assert!(calls[0].iter().any(|s| s.contains("beforeOid:$before") && s.contains("force:false")));
}
