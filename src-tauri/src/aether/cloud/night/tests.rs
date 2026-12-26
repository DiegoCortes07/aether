use super::*;
use crate::aether::workspace::Runner;
use std::path::Path;

fn profile() -> Profile {
    Profile::parse(r#"{"provider":"github-actions","repository":"org/repo","control":"main","target":"develop","localPolicy":"standard","main":"manual","fixer":"one","reviewer":"two","retries":2,"platforms":[{"id":"linux","runner":"ubuntu-latest","test":[["test"]],"build":[["build"]]}]}"#).unwrap()
}

#[test]
fn grant_is_not_manual_cloud_authority() {
    let mut p = profile();
    let mut grant = Grant {
        base_sha: "b".repeat(40),
        ..Default::default()
    };
    let branch = format!("aether/night-{}-111111", "1".repeat(32));
    let mut a = Attempt {
        key: "1".repeat(32),
        head: Some("a".repeat(40)),
        branch: branch.clone(),
        ..Default::default()
    };
    assert!(delivery(&grant, &p, "develop", &a).is_err());
    grant.cloud = true;
    assert!(delivery(&grant, &p, "develop", &a).is_ok());
    for name in ["main", "develop", "topic", "aether-cloud/one"] {
        a.branch = name.into();
        assert!(delivery(&grant, &p, "develop", &a).is_err());
    }
    a.branch = branch;
    p.local_policy = LocalPolicy::GitOnly;
    assert!(delivery(&grant, &p, "develop", &a).is_err());
}

struct Github {
    title: String,
    missing: bool,
    divergent: bool,
    failed: bool,
}
impl Runner for Github {
    fn run(&self, program: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
        assert_eq!(program, "gh");
        assert_eq!(args[4], "GET");
        let route = &args[7];
        let merged = "c".repeat(40);
        let body = if route.ends_with("actions/runs/7") {
            json!({"id":7,"run_attempt":1,"event":"workflow_dispatch","head_sha":"d".repeat(40),"head_branch":"main","display_title":self.title,"path":".github/workflows/aether-cloud.yml","repository":{"full_name":"org/repo"},"status":"completed","conclusion":if self.failed {"failure"} else {"success"}})
        } else if route.ends_with("jobs?per_page=100") {
            let mut jobs = vec![json!({"name":"Prepare","run_id":7,"conclusion":"success"})];
            if !self.missing {
                jobs.push(json!({"name":format!("Check linux @ {merged}"),"run_id":7,"conclusion":"success","steps":[{"name":"Test","conclusion":"success"},{"name":"Build","conclusion":"success"}]}));
            }
            json!({"total_count":jobs.len(),"jobs":jobs})
        } else if route.contains("/compare/") {
            json!({"status":"ahead","base":route.split('/').last().unwrap().split('.').next().unwrap()})
        } else if route.contains("/git/commits/") {
            json!({"sha":route.split('/').last().unwrap(),"tree":{"sha":if self.divergent && route.ends_with(&merged) {"f"} else {"e"}.repeat(40)}})
        } else {
            panic!("unexpected route: {route}")
        };
        Ok((0, body.to_string()))
    }
}

#[test]
fn receipt_requires_bound_run_complete_platforms_and_exact_sha() {
    let p = profile();
    let remote = Remote {
        base: "b".repeat(40),
        control: "d".repeat(40),
        temporary: Some("c".repeat(40)),
        login: "owner".into(),
        node: "repo".into(),
    };
    let row = Delivery {
        branch: "aether/night/one".into(),
        sha: "a".repeat(40),
        summary: String::new(),
        checks: vec![],
        pending: vec![],
        published: true,
    };
    let mut b = Batch::new(vec![row], remote.base.clone(), remote.control.clone());
    b.run = Some(7);
    b.stage = Stage::Running;
    let api = Github {
        title: b.title(),
        missing: false,
        divergent: false,
        failed: false,
    };
    let client = Client::new(&api, Path::new("."), &p);
    let changed = Remote {
        temporary: Some("f".repeat(40)),
        ..remote.clone()
    };
    let mut retry = b.clone();
    assert!(refresh(&client, &mut retry, &changed, 0).is_err());
    assert_eq!(retry.attempt, 0);
    assert!(refresh(&client, &mut retry, &changed, 1).unwrap().is_none());
    assert_eq!(retry.stage, Stage::Submitting);
    assert_eq!(retry.revision, changed.temporary);
    assert_eq!(retry.fixes, 1);
    assert_eq!(retry.run, None);
    assert!(retry.platforms.is_empty());
    for case in [
        "wrong run",
        "missing platform",
        "different tree",
        "same tree different SHA",
        "success",
    ] {
        let api = Github {
            title: if case == "wrong run" {
                "wrong".into()
            } else {
                b.title()
            },
            missing: case == "missing platform",
            divergent: case == "different tree",
            failed: false,
        };
        let client = Client::new(&api, Path::new("."), &p);
        let mut candidate = b.clone();
        if case == "success" {
            candidate.deliveries[0].sha = "c".repeat(40);
        }
        let result = refresh(&client, &mut candidate, &remote, 2);
        if case == "success" {
            let Some(value) = result.unwrap() else {
                panic!()
            };
            assert_eq!(value["sha"], value["checked_sha"]);
            assert_eq!(value["checked_sha"], "c".repeat(40));
            assert_eq!(value["platforms"][0]["test"], "success");
            assert_eq!(value["review_batch"], json!(candidate));
        } else {
            assert!(result.is_err(), "{case}");
        }
    }
}

#[test]
fn handoff_rejects_incomplete_or_rebound_receipts_and_leases_both_heads() {
    let p = profile();
    let key = "1".repeat(32);
    let a = Attempt {
        key: key.clone(),
        branch: format!("aether/night-{key}-111111"),
        head: Some("c".repeat(40)),
        ..Default::default()
    };
    let g = Grant {
        cloud: true,
        base_sha: "b".repeat(40),
        scope: json!({"control":"d".repeat(40)}),
        ..Default::default()
    };
    let mut row = delivery(&g, &p, "develop", &a).unwrap();
    row.published = true;
    let mut b = Batch::new(vec![row], g.base_sha.clone(), "d".repeat(40));
    b.id = key.clone();
    b.stage = Stage::Running;
    b.run = Some(7);
    let remote = Remote {
        base: b.base.clone(),
        control: b.control.clone(),
        temporary: a.head.clone(),
        login: "owner".into(),
        node: "repo".into(),
    };
    let api = Github {
        title: b.title(),
        missing: false,
        divergent: false,
        failed: false,
    };
    let client = Client::new(&api, Path::new("."), &p);
    let value = refresh(&client, &mut b, &remote, 0).unwrap().unwrap();
    assert_eq!(handoff::bound(&g, &p, &a, &value).unwrap(), b);
    for field in ["review_batch", "checked_sha", "platforms", "batch", "run"] {
        let mut bad = value.clone();
        bad[field] = Value::Null;
        assert!(handoff::bound(&g, &p, &a, &bad).is_err());
    }
    for field in ["pr", "approval", "id", "stage"] {
        let mut bad = value.clone();
        bad["review_batch"][field] = json!(42);
        assert!(handoff::bound(&g, &p, &a, &bad).is_err());
    }
    let args = handoff::leases(&[b]);
    assert!(args.contains(&"--atomic".to_owned()));
    for name in [a.branch, format!("aether-cloud/{key}")] {
        assert!(args.contains(&format!(
            "--force-with-lease=refs/heads/{name}:{}",
            "c".repeat(40)
        )));
        assert!(args.contains(&format!(":refs/heads/{name}")));
    }
    assert_eq!(args.iter().filter(|s| s.starts_with(':')).count(), 2);
}

#[test]
fn failed_run_can_only_be_discarded_with_exact_owned_heads_alongside_repair() {
    let p = profile();
    let g = Grant {
        cloud: true,
        base_sha: "b".repeat(40),
        scope: json!({"control":"d".repeat(40)}),
        ..Default::default()
    };
    let make = |digit: &str| {
        let key = digit.repeat(32);
        let a = Attempt {
            branch: format!("aether/night-{key}-{}", &key[..6]),
            key: key.clone(),
            head: Some("c".repeat(40)),
            ..Default::default()
        };
        let mut row = delivery(&g, &p, "develop", &a).unwrap();
        row.published = true;
        let mut b = Batch::new(vec![row], g.base_sha.clone(), "d".repeat(40));
        b.id = key;
        (a, b)
    };
    let (a, mut failed) = make("1");
    let (repair, mut fixed) = make("2");
    let mut remote = Remote {
        base: failed.base.clone(),
        control: failed.control.clone(),
        temporary: a.head.clone(),
        login: "owner".into(),
        node: "repo".into(),
    };
    let api = Github {
        title: failed.title(),
        missing: false,
        divergent: false,
        failed: true,
    };
    let client = Client::new(&api, Path::new("."), &p);
    let source_only = cleanup_receipt(&p, &failed);
    let mut published = handoff::cleanup_bound(&g, &p, &a, &source_only).unwrap();
    let mut uncertain = source_only.clone();
    uncertain["dispatch_unknown"] = json!(true);
    assert!(handoff::cleanup_bound(&g, &p, &a, &uncertain).is_err());
    assert!(handoff::confirm_cleanup(&client, &mut published, &remote).is_err());
    remote.temporary = None;
    handoff::confirm_cleanup(&client, &mut published, &remote).unwrap();
    assert_eq!(
        handoff::leases(&[published])
            .iter()
            .filter(|s| s.starts_with(':'))
            .count(),
        1
    );
    remote.temporary = a.head.clone();
    failed.run = Some(7);
    failed.stage = Stage::Running;
    let saved = cleanup_receipt(&p, &failed);
    assert!(refresh(&client, &mut failed, &remote, 0).is_err());
    assert!(handoff::bound(&g, &p, &a, &saved).is_err());
    assert!(handoff::cleanup_bound(&g, &p, &repair, &saved).is_err());
    let mut restored = handoff::cleanup_bound(&g, &p, &a, &saved).unwrap();
    remote.temporary = Some("f".repeat(40));
    assert!(handoff::confirm_cleanup(&client, &mut restored, &remote).is_err());
    remote.temporary = a.head.clone();
    let missing = Github {
        title: failed.title(),
        missing: true,
        ..api
    };
    let no_jobs = Client::new(&missing, Path::new("."), &p);
    assert!(handoff::confirm_cleanup(&no_jobs, &mut restored, &remote).is_err());
    handoff::confirm_cleanup(&client, &mut restored, &remote).unwrap();
    assert_eq!(restored, failed);
    fixed.stage = Stage::Running;
    fixed.run = Some(7);
    let success = Github {
        title: fixed.title(),
        failed: false,
        ..api
    };
    let value = refresh(
        &Client::new(&success, Path::new("."), &p),
        &mut fixed,
        &remote,
        0,
    )
    .unwrap()
    .unwrap();
    let reviewed = handoff::bound(&g, &p, &repair, &value).unwrap();
    let args = handoff::leases(&[restored, reviewed]);
    assert_eq!(args.iter().filter(|s| s.starts_with(':')).count(), 4);
    assert!(!args.iter().any(|s| s.contains("develop")));
}

#[test]
fn cloud_scope_requires_a_known_remote_no_manual_wait_and_enrolled_external_host() {
    let mut p = super::super::Project::new(Path::new("build").into(), profile());
    let base = "b".repeat(40);
    assert!(scope(&p, "develop", &base, None).is_err());
    p.remote = Some(Remote {
        base: base.clone(),
        control: "d".repeat(40),
        temporary: None,
        login: "owner".into(),
        node: "repo".into(),
    });
    let normal = scope(&p, "develop", &base, None).unwrap();
    p.waiting.push("manual".into());
    assert!(scope(&p, "develop", &base, None).is_err());
    p.waiting.clear();
    p.remote.as_mut().unwrap().control = "a".repeat(40);
    assert_ne!(normal, scope(&p, "develop", &base, None).unwrap());
    p.profile.local_policy = LocalPolicy::GitOnly;
    assert!(scope(&p, "develop", &base, None).is_err());
    assert!(scope(&p, "develop", &base, Some("different")).is_err());
    let trusted = scope(&p, "develop", &base, Some(&p.profile.repository)).unwrap();
    assert_eq!(trusted["external"], true);
    assert!(scope(&p, "main", &base, Some(&p.profile.repository)).is_err());
}
