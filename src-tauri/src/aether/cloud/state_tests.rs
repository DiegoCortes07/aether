use super::*;
use crate::persistence::Memory;

fn project() -> Project {
    let root = crate::aether::workspace::real_path(&std::env::temp_dir()).unwrap();
    Project::new(root, Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap())
}

fn sample(name: &str, c: &str) -> Delivery {
    Delivery {
        branch: name.into(), sha: c.repeat(40), summary: "A local fix".into(),
        checks: vec!["git show --check".into()], pending: vec!["external tests".into()], published: false,
    }
}

#[test]
fn queue_never_upgrades_an_old_publication_or_selects_an_implicit_superset() {
    let mut p = project();
    p.enqueue(vec![sample("a", "a"), sample("b", "b")]).unwrap();
    p.queue[0].published = true;
    assert!(p.select(&[], false).is_err());
    assert!(p.select(&["a".into(), "a".into()], false).is_err());
    assert_eq!(p.select(&["a".into()], true).unwrap().len(), 1);
    p.enqueue(vec![sample("a", "c")]).unwrap();
    assert_eq!(p.queue.len(), 2);
    assert!(p.select(&["a".into()], true).is_err());
    let before = p.queue.clone();
    assert!(p.enqueue(vec![sample("d", "d"), sample("main", "e")]).is_err());
    assert!(p.enqueue(vec![sample("topic", "0")]).is_err());
    assert_eq!(p.queue, before);
}

#[test]
fn stale_writers_cannot_replace_a_durable_queue_or_a_concurrent_operation() {
    let db = Memory::open_in_memory().unwrap();
    let mut p = project();
    p.profile.local_policy = crate::aether::cloud::LocalPolicy::GitOnly;
    db.cloud_store(&mut p).unwrap();
    let mut stale = db.cloud_projects().unwrap().remove(0);
    p.enqueue(vec![sample("a", "a")]).unwrap();
    db.cloud_store(&mut p).unwrap();
    assert!(db.cloud_store(&mut stale).is_err());
    let loaded = db.cloud_projects().unwrap().remove(0);
    assert_eq!(loaded.queue, p.queue);
    assert!(db.cloud_git_only(&p.root));
    p.enabled = false;
    db.cloud_store(&mut p).unwrap();
    assert!(!db.cloud_git_only(&p.root));
}

#[test]
fn corrections_drop_previous_receipts_and_spend_the_retry_budget() {
    let mut p = project();
    p.profile.retries = 1;
    let mut d = sample("a", "a");
    d.published = true;
    let base = "1".repeat(40);
    let control = "2".repeat(40);
    let mut batch = Batch::new(vec![d], base.clone(), control.clone());
    batch.candidate = Some("3".repeat(40));
    batch.run = Some(70);
    batch.pr = Some(31);
    batch.failure("bad build".into(), p.profile.retries);
    assert_eq!(batch.stage, Stage::Fix);
    assert!(batch.advance(&base, &control, Some("3".repeat(40)), 1).is_err());
    batch.advance(&base, &control, Some("4".repeat(40)), 1).unwrap();
    assert_eq!((batch.attempt, batch.fixes), (1, 1));
    assert!(batch.run.is_none() && batch.candidate.is_none() && batch.error.is_none());
    assert!(batch.pr.is_none(), "a closed or outdated review PR must not block the new run");
    batch.failure("still broken".into(), 1);
    assert_eq!(batch.stage, Stage::Escalated);
    assert!(batch.advance(&base, &control, Some("5".repeat(40)), 1).is_err());
}

#[test]
fn changed_base_requires_fresh_platform_and_review_evidence() {
    let mut b = Batch::new(vec![sample("a", "a")], "1".repeat(40), "2".repeat(40));
    b.stage = Stage::Verified;
    b.run = Some(10);
    b.pr = Some(32);
    b.candidate = Some("3".repeat(40));
    b.approval = Some(Approval { login: "external".into(), id: 7 });
    b.stale();
    assert_eq!(b.stage, Stage::Stale);
    assert!(b.approval.is_none());
    b.advance(&"4".repeat(40), &"2".repeat(40), Some("3".repeat(40)), 3).unwrap();
    assert_eq!((b.fixes, b.attempt), (0, 1));
    assert!(b.run.is_none() && b.pr.is_none() && b.candidate.is_none() && b.platforms.is_empty());
}

#[test]
fn a_new_revision_cannot_bypass_the_correction_limit_by_moving_the_base() {
    let mut b = Batch::new(vec![sample("a", "a")], "1".repeat(40), "2".repeat(40));
    b.candidate = Some("3".repeat(40));
    b.stale();
    let mut exhausted = b.clone();
    assert!(exhausted.advance(&"4".repeat(40), &"2".repeat(40), Some("5".repeat(40)), 0).is_err());
    assert_eq!(exhausted, b);
    b.advance(&"4".repeat(40), &"2".repeat(40), Some("5".repeat(40)), 1).unwrap();
    assert_eq!(b.fixes, 1);
    assert_eq!(b.attempt, 1);
}

#[test]
fn restored_green_badges_require_coherent_bindings_and_complete_platform_records() {
    let mut p = project();
    let mut source = sample("topic", "a");
    source.published = true;
    let mut b = Batch::new(vec![source], "1".repeat(40), "2".repeat(40));
    b.stage = Stage::Verified;
    b.candidate = Some("3".repeat(40));
    b.run = Some(10);
    b.pr = Some(20);
    b.approval = Some(Approval { login:"other".into(), id:30 });
    p.batch = Some(b);
    assert!(p.validate_record().is_err());
    let receipts = p.profile.platforms.iter().enumerate().map(|(n, platform)| PlatformResult {
        id: platform.id.clone(), test: "success".into(), build: "success".into(), artifact: Some(n as u64 + 1),
    }).collect();
    p.batch.as_mut().unwrap().platforms = receipts;
    assert!(p.validate_record().is_ok());
    p.batch.as_mut().unwrap().deliveries[0].branch = "main".into();
    assert!(p.validate_record().is_err());
    p.batch.as_mut().unwrap().deliveries[0].branch = "aether/topic".into();
    p.batch.as_mut().unwrap().id = "../batch".into();
    assert!(p.validate_record().is_err());
}

#[test]
fn an_interrupted_dispatch_is_not_implicitly_retried_or_verified() {
    let mut p = project();
    let mut delivery = sample("topic", "a");
    delivery.published = true;
    p.queue = vec![delivery.clone(), sample("later", "b")];
    p.begin_batch(vec![delivery], &Remote {
        base: "1".repeat(40), control: "2".repeat(40), temporary: None, login: "me".into(), node: "repo".into()
    }).unwrap();
    let mut restored: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(restored.queue.len(), 1);
    assert_eq!(restored.queue[0].branch, "later");
    assert_eq!(restored.active_batch().unwrap().stage, Stage::Submitting);
    assert!(restored.release().is_err());
    restored.recover(123).unwrap();
    assert_eq!(restored.batch.unwrap().stage, Stage::Cancelled);
}

#[test]
fn a_run_that_never_matches_its_batch_can_be_released_locally_and_reviewed_work_cannot() {
    let mut p = project();
    let mut delivery = sample("topic", "a");
    delivery.published = true;
    p.queue = vec![delivery.clone()];
    p.begin_batch(vec![delivery], &Remote {
        base: "1".repeat(40), control: "2".repeat(40), temporary: None, login: "me".into(), node: "repo".into()
    }).unwrap();
    for stage in [Stage::Running, Stage::Cancelling] {
        let mut stuck = p.clone();
        let b = stuck.batch.as_mut().unwrap();
        b.stage = stage;
        b.run = Some(7);
        stuck.recover(123).unwrap();
        let b = stuck.batch.as_ref().unwrap();
        assert_eq!((b.stage, b.run), (Stage::Cancelled, Some(7)));
        assert!(b.error.as_deref().unwrap().contains("no remote cancellation"));
        assert!(stuck.release().is_err() && !stuck.active());
        stuck.validate_record().unwrap();
    }
    p.batch.as_mut().unwrap().stage = Stage::Fix;
    p.recover(123).unwrap();
    assert_eq!(p.batch.unwrap().stage, Stage::Fix);
}

#[test]
fn a_live_reservation_cannot_be_cleared_by_a_second_window() {
    let mut p = project();
    p.pending = Some("1000 Publish".into());
    assert!(p.recover(1001).is_err());
    assert!(p.pending.is_some());
}
