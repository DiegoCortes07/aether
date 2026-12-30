use super::*;
use aether_run::{Effects, Permit, Recipe, RetryBudget};
use serde_json::json;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-compute-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn open(&self) -> Store { Store::open(&self.0).unwrap() }
}

impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn proposal(store: &mut Store) -> Record {
    let project = store.project("repo-one").unwrap();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let recipe = Recipe::parse(r#"{"recipe":1,"kind":"task","name":"full","title":"Windows + Linux","effects":"none",
        "steps":[{"run":["node","scripts/verify.mjs","full"],"cwd":".","tests":true}],
        "limits":{"timeSecs":9000,"logMb":64}}"#).unwrap();
    let permit = Permit {
        version: 1, run: id.clone(), limits: recipe.limits.clone(), retries: RetryBudget::default(),
        effects: Effects::None, deadline_ms: 10_000,
    };
    let run = Run::new(id, project, "a".repeat(40), "github", "pc", recipe, permit).unwrap();
    store.propose(run, json!({"repository":"sample/repo"}), 10, 500).unwrap()
}

#[test]
fn an_offer_is_committed_before_network_and_can_never_be_claimed_twice() {
    let dir = Fixture::new();
    let mut a = dir.open();
    let mut b = dir.open();
    let preview = proposal(&mut a);
    let project = b.project("repo-one").unwrap();
    assert_eq!(project, preview.plan.run.project);
    assert_ne!(project, b.project("repo-two").unwrap());
    let other = b.lookup(&project, &preview.id()[..12]).unwrap();
    assert!(a.claim(&preview, "wrong", "test", 100).is_err());
    assert!(a.claim(&preview, preview.challenge(), "test", 500).is_err());
    let offered = a.claim(&preview, preview.challenge(), "test", 100).unwrap();
    assert!(b.claim(&other, other.challenge(), "test", 101).is_err());
    drop(a);
    let mut reopened = dir.open();
    let row = reopened.lookup(&project, preview.id()).unwrap();
    assert_eq!(row.phase, Phase::Offered);
    assert_eq!(row.revision, offered.revision);
    assert_eq!(row.account.as_deref(), Some("test"));
    assert!(reopened.claim(&row, row.challenge(), "test", 102).is_err());
    assert!(reopened.lookup("other", row.id()).is_err());
    assert_eq!(reopened.list(Some(&project)).unwrap().len(), 1);
}

#[test]
fn declining_a_late_permission_check_rolls_back_the_offer_and_approval() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let preview = proposal(&mut db);
    let check = db.claim_checked(&preview, preview.challenge(), "test", 100, |conn| {
        assert!(!conn.is_autocommit());
        Err("access revoked".into())
    });
    assert_eq!(check.unwrap_err(), "access revoked");
    assert_eq!(db.lookup(&preview.plan.run.project, preview.id()).unwrap().phase, Phase::Proposed);
    assert_eq!(db.conn.query_row("SELECT count(*) FROM attempts", [], |r| r.get::<_, u64>(0)).unwrap(), 0);
    assert!(db.claim(&preview, preview.challenge(), "test", 110).is_ok());
}

#[test]
fn receipt_and_handle_cannot_be_replaced_by_a_stale_or_different_observation() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let p = proposal(&mut db);
    let offered = db.claim(&p, p.challenge(), "test", 100).unwrap();
    let lost = db.observe(&offered, Observation::Unknown, 110).unwrap();
    assert_eq!(lost.phase, Phase::Uncertain);
    let live = db.observe(&lost, Observation::Active("123"), 120).unwrap();
    assert!(db.observe(&lost, Observation::Unknown, 130).is_err());
    assert!(db.observe(&live, Observation::Active("124"), 140).is_err());
    let cancel = db.request_stop(&live, 150).unwrap();
    assert!(cancel.stop_requested);
    assert_eq!(cancel.phase, Phase::Active, "cancel requested does not mean cancelled");
    let receipt = json!({"platforms": ["windows-x64", "linux-x64"]});
    let done = db.observe(&cancel, Observation::Finished(Outcome::Passed, &receipt), 160).unwrap();
    assert!(db.observe(&done, Observation::Unknown, 180).is_err());
    let row = dir.open().lookup(&p.plan.run.project, p.id()).unwrap();
    assert_eq!(row.outcome, Some(Outcome::Passed));
    assert_eq!(row.receipt.as_ref(), Some(&receipt));
    assert_eq!(row.handle.as_deref(), Some("123"));
    let mut reopened = dir.open();
    let inbox = crate::aether::compute::notices::command(&mut reopened, Some(&p.plan.run.project), "").unwrap();
    assert!(inbox.contains("no se sabe") && inbox.contains("terminó correctamente"));
    assert_eq!(inbox.matches(&p.id()[..12]).count(), 2, "only the two committed transitions notify");
}

#[test]
fn tampered_bytes_cannot_be_authorized_and_drafts_cancel_without_an_attempt() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let p = proposal(&mut db);
    let ended = db.request_stop(&p, 200).unwrap();
    assert_eq!(ended.outcome, Some(Outcome::Cancelled));
    assert!(db.claim(&p, p.challenge(), "test", 250).is_err());
    let next = proposal(&mut db);
    db.conn.execute("UPDATE run_specs SET body = body || ' ' WHERE spec_sha=?1", [&next.digest]).unwrap();
    assert!(db.lookup(&next.plan.run.project, next.id()).is_err());
    assert!(db.claim(&next, next.challenge(), "test", 300).is_err());
}

#[test]
fn format_steps_only_advance_and_a_foreign_database_is_never_adopted() {
    let dir = Fixture::new();
    let mut db = dir.open();
    proposal(&mut db);
    db.conn.execute_batch("PRAGMA user_version=150").unwrap();
    drop(db);
    let mut newer = dir.open();
    assert_eq!(newer.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 150);
    let id = newer.project("repo-two").unwrap();
    newer.conn.execute_batch("PRAGMA user_version=200").unwrap();
    drop(newer);
    let mut future = dir.open();
    assert!(future.list(Some(&id)).unwrap().is_empty());
    assert!(future.project("not-known").is_err());
    drop(future);
    let f = Fixture::new();
    let foreign = f.open();
    foreign.conn.execute_batch("PRAGMA application_id=42").unwrap();
    drop(foreign);
    assert!(Store::open(&f.0).is_err());
}

#[test]
fn daily_snapshots_are_readable_and_retain_seven_distinct_generations() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let p = proposal(&mut db);
    for day in 1..=9 { db.snapshot(day * DAY_MS).unwrap(); }
    let entries = fs::read_dir(db.dir.join("snapshots")).unwrap().flatten().collect::<Vec<_>>();
    assert_eq!(entries.len(), 7);
    for entry in entries {
        let copy = Connection::open(entry.path()).unwrap();
        let stored: String = copy.query_row("SELECT run_id FROM runs", [], |r| r.get(0)).unwrap();
        assert_eq!(p.id(), stored);
    }
}

#[test]
fn partial_receipts_survive_a_disconnect_but_cannot_move_to_another_attempt() {
    let temp = Fixture::new();
    let mut db = temp.open();
    let draft = proposal(&mut db);
    let offer = db.claim(&draft, draft.challenge(), "alice", 12).unwrap();
    let part = json!({"windows-x64":{"suite":"failed"}});
    let r = db.observe(&offer, Observation::Progress("85", &part), 13).unwrap();
    assert_eq!(r.handle.as_deref(), Some("85"));
    assert_eq!(r.phase, Phase::Active);
    assert!(db.observe(&r, Observation::Progress("86", &part), 14).is_err());
    let lost = db.observe(&r, Observation::Unknown, 15).unwrap();
    drop(db);
    let mut db = temp.open();
    let r = db.observe(&lost, Observation::Active("85"), 16).unwrap();
    assert_eq!(r.receipt.as_ref(), Some(&part));
    assert!(r.outcome.is_none());
}

#[test]
fn the_history_of_agents_covers_every_agent_of_the_contract() {
    for profile in aether_run::agent::profiles() {
        let recipe = aether_run::agent::recipe_name(profile).unwrap();
        assert!(AGENT_FILTER.contains(&format!("'{recipe}'")), "{profile}");
    }
    assert_eq!(AGENT_FILTER.matches('\'').count(), 2 * aether_run::agent::profiles().count());
}

#[test]
fn other_work_does_not_displace_compilation_history_or_fake_its_route() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let first = proposal(&mut db);
    db.request_stop(&first, 100).unwrap();
    let project = &first.plan.run.project;
    for i in 0..51 {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let spec = aether_run::agent::AgentSpec::new(&id,project,&"b".repeat(40),"lab",
            "codex","Review code",10_000).unwrap();
        let task = db.propose(spec.run,json!({}),101+i,500).unwrap();
        db.request_stop(&task,102+i).unwrap();
    }
    let active = proposal(&mut db);
    assert_eq!(db.history(Some(project),History::Agent).unwrap().len(),50);
    let builds = db.history(Some(project),History::Build).unwrap();
    assert_eq!(builds.len(),2);
    assert_eq!(builds[0].id(),active.id());
    assert_eq!(builds[1].id(),first.id());
    assert!(db.history(Some(project),History::Transfer).unwrap().is_empty());
    assert_eq!(db.list(Some(project)).unwrap().len(),51);
    db.conn.execute("UPDATE runs SET destination='other' WHERE run_id=?1",[first.id()]).unwrap();
    assert!(db.lookup(project,first.id()).is_err());
}

#[test]
fn absence_can_distinguish_an_unregistered_scope_without_registering_or_broadening_it() {
    let temp = Fixture::new();
    let mut db = temp.open();
    let project = db.project("known").unwrap();
    assert_eq!(db.find_project("known").unwrap().as_deref(), Some(project.as_str()));
    assert!(db.find_project("not-yet-seen").unwrap().is_none());
    assert!(db.find_project("").is_err());
    assert_eq!(db.conn.query_row("SELECT count(*) FROM compute_projects", [], |row| row.get::<_,i64>(0)).unwrap(), 1);
}

#[test]
fn concurrent_agent_proposals_same_commit_require_agent_concurrency_cap() {
    use crate::aether::compute::machines;
    let temp = Fixture::new();
    let mut db = temp.open();
    machines::initialize(&db.conn).unwrap();
    let project = db.project("concurrent-store").unwrap();
    let mut blob = 11u32.to_be_bytes().to_vec();
    blob.extend(b"ssh-ed25519");
    blob.extend(32u32.to_be_bytes());
    blob.extend([7; 32]);
    let pin = format!("ssh-ed25519 {}", machines::b64_encode(&blob));
    machines::begin_pairing(&db.conn, "lab", "lab.invalid", "agent", 22, machines::MachineTrust::Own, &pin, None, 1).unwrap();
    let make_agent = |summary: &str| {
        let id = uuid::Uuid::new_v4().simple().to_string();
        aether_run::agent::AgentSpec::new(&id, &project, &"b".repeat(40), "lab", "codex", summary, 10_000).unwrap().run
    };
    db.propose(make_agent("First"), json!({}), 10, 500).unwrap();
    // Without agent_concurrency cap, a second proposal on the same commit/profile/destination is blocked.
    assert!(db.propose(make_agent("Second"), json!({}), 11, 500).is_err());
    // Recording agent_concurrency allows concurrent distinct agent proposals on the same commit.
    machines::record_caps(&db.conn, "lab", &[aether_run::agent::CONCURRENCY_CAPABILITY.into()]).unwrap();
    db.propose(make_agent("Second"), json!({}), 12, 500).unwrap();
    assert_eq!(db.history(Some(&project), History::Agent).unwrap().len(), 2);
}
