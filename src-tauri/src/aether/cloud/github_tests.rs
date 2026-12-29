use super::*;
use std::sync::Mutex;
use serde_json::json;

struct Calls(Mutex<Vec<Vec<String>>>, &'static str);
impl Runner for Calls {
    fn run(&self, cmd: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
        assert_eq!(cmd, "gh");
        self.0.lock().unwrap().push(args.to_vec());
        Ok((0, self.1.to_owned()))
    }
}

fn fixture() -> Profile { Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap() }

fn batch() -> Batch {
    let d = Delivery {
        branch: "aether/one".into(), sha: "a".repeat(40), summary: "not sent".into(),
        checks: vec![], pending: vec![], published: true,
    };
    Batch::new(vec![d], "b".repeat(40), "c".repeat(40))
}

#[test]
fn dispatch_sends_only_fixed_fields_and_requires_a_real_run_id() {
    let p = fixture();
    let b = batch();
    let runner = Calls(Mutex::default(), r#"{"workflow_run_id":112}"#);
    let client = Client::new(&runner, Path::new("."), &p);
    assert_eq!(client.dispatch(&b).unwrap(), 112);
    let calls = runner.0.lock().unwrap();
    let args = &calls[0];
    assert!(args.iter().any(|a| a == "repos/DiegoCortes07/aether/actions/workflows/aether-cloud.yml/dispatches"));
    assert!(args.iter().any(|a| a == "inputs[attempt]=0"));
    assert!(args.contains(&format!("inputs[control]={}", b.control)));
    let sources = args.iter().find_map(|a| a.strip_prefix("inputs[sources]=")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(sources).unwrap(), json!([{"branch":"aether/one","sha":"a".repeat(40)}]));
    for reply in ["{}", "", r#"{"workflow_run_id":0}"#] {
        let runner = Calls(Mutex::default(), reply);
        assert!(Client::new(&runner, Path::new("."), &p).dispatch(&b).is_err());
    }
}

#[test]
fn a_ref_prefix_or_missing_field_is_not_proof_of_publication() {
    let p = fixture();
    let runner = Calls(Mutex::default(), r#"[{"ref":"refs/heads/topic-two","object":{"type":"commit","sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}]"#);
    let client = Client::new(&runner, Path::new("."), &p);
    assert_eq!(client.reference("topic").unwrap(), None);
    assert_eq!(client.reference("topic-two").unwrap(), Some("a".repeat(40)));
    assert!(client.reference("../outside").is_err());
    assert_eq!(runner.0.lock().unwrap().len(), 2);
}

#[test]
fn snapshots_do_not_silently_change_destination_or_identity() {
    let original = Remote { login: "one".into(), node: "N1".into(), base: "a".repeat(40), control: "b".repeat(40), temporary: None };
    let mut fresh = original.clone();
    fresh.login = "two".into();
    assert!(same_account(Some(&original), &fresh).is_err());
    fresh.login = "one".into();
    fresh.node = "N2".into();
    assert!(same_account(Some(&original), &fresh).is_err());
    assert!(same_account(None, &fresh).is_ok());
}
