use super::*;
use serde_json::json;

fn example() -> (Profile, Batch, Value, Value, Value) {
    let p = Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap();
    let mut b = Batch::new(vec![], "a".repeat(40), "b".repeat(40));
    b.run = Some(7);
    let run = json!({
        "id":7, "run_attempt":1, "head_branch":"main", "head_sha":b.control,
        "event":"workflow_dispatch", "display_title":b.title(), "path":".github/workflows/aether-cloud.yml",
        "status":"completed", "conclusion":"success", "repository":{"full_name":p.repository}
    });
    let mut jobs = vec![json!({"name":"Prepare","run_id":7,"conclusion":"success"})];
    let mut artifacts = vec![];
    let candidate = "c".repeat(40);
    for (n, platform) in p.platforms.iter().enumerate() {
        jobs.push(json!({"name":format!("Check {} @ {candidate}", platform.id),"run_id":7,
            "conclusion":"success","steps":[{"name":"Test","conclusion":"success"},
            {"name":"Build","conclusion":"success"},{"name":"Verify configured artifacts","conclusion":"success"},
            {"name":"Upload configured artifacts","conclusion":"success"}]}));
        artifacts.push(json!({"name":format!("aether-{}-{candidate}",platform.id),"id":n+1,"expired":false,
            "workflow_run":{"id":7}}));
    }
    (p, b, run, json!({"total_count":jobs.len(),"jobs":jobs}), json!({"artifacts":artifacts}))
}

#[test]
fn a_green_badge_is_not_a_proof() {
    let (p, b, run, jobs, artifacts) = example();
    bound(&p, &b, &run).unwrap();
    let (sha, evidence) = checks(&p, &b, &jobs, Some(&artifacts)).unwrap();
    assert_eq!(sha.as_deref(), Some("c".repeat(40).as_str()));
    assert_eq!(evidence[1].artifact, Some(2));
    for (field, value) in [
        ("head_branch", json!("topic")), ("head_sha", json!("d".repeat(40))), ("event", json!("push")),
        ("path", json!(".github/workflows/ci.yml")), ("display_title", json!("other")),
        ("id", json!(8)), ("run_attempt", json!(2)),
    ] {
        let mut wrong = run.clone();
        wrong[field] = value;
        assert!(bound(&p, &b, &wrong).is_err(), "{field}");
    }
    let mut incomplete = jobs.clone();
    incomplete["jobs"][1]["steps"][2]["conclusion"] = json!("skipped");
    assert!(checks(&p, &b, &incomplete, Some(&artifacts)).is_err());
    incomplete = jobs.clone();
    incomplete["jobs"][1]["steps"][0]["conclusion"] = json!("skipped");
    assert!(checks(&p, &b, &incomplete, Some(&artifacts)).is_err());
    incomplete["jobs"][1] = jobs["jobs"][2].clone();
    assert!(checks(&p, &b, &incomplete, Some(&artifacts)).is_err());
    incomplete["jobs"][1]["name"] = json!(format!("Check windows @ {}", "d".repeat(40)));
    assert!(checks(&p, &b, &incomplete, Some(&artifacts)).is_err());
    let mut expired = artifacts.clone();
    expired["artifacts"][0]["expired"] = json!(true);
    assert!(checks(&p, &b, &jobs, Some(&expired)).is_err());
    expired["artifacts"][0]["expired"] = json!(false);
    expired["artifacts"][0]["workflow_run"]["id"] = json!(99);
    assert!(checks(&p, &b, &jobs, Some(&expired)).is_err());
}

#[test]
fn a_download_needs_every_expected_file_and_no_unlisted_payload() {
    let paths = vec!["dist/one".to_owned(), "dist/two".to_owned()];
    let temp = std::env::temp_dir().join(format!("aether-verified-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&temp).unwrap();
    let dist = temp.join("dist");
    std::fs::create_dir(&dist).unwrap();
    std::fs::write(dist.join("one"), b"fixture").unwrap();
    assert!(verify_download(&temp, &paths).is_err());
    std::fs::write(dist.join("two"), b"").unwrap();
    assert!(verify_download(&temp, &paths).is_err());
    std::fs::write(dist.join("two"), b"other fixture").unwrap();
    verify_download(&temp, &paths).unwrap();
    std::fs::write(dist.join("extra"), b"extra").unwrap();
    assert!(verify_download(&temp, &paths).is_err());
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn an_unfinished_matrix_is_visible_but_cannot_satisfy_a_completed_run() {
    let (p, b, _, mut jobs, artifacts) = example();
    jobs["jobs"].as_array_mut().unwrap().pop();
    jobs["total_count"] = json!(2);
    let (_, progress) = checks(&p, &b, &jobs, None).unwrap();
    assert_eq!(progress[0].build, "success");
    assert_eq!(progress[1].build, "pending");
    assert!(checks(&p, &b, &jobs, Some(&artifacts)).is_err());
}
