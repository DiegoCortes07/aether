use super::*;
use crate::aether::compute::machines::{self, MachineTrust, Probe, Role};
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("compute-placement-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn pin(fill: u8) -> String {
    let mut blob = (b"ssh-ed25519".len() as u32).to_be_bytes().to_vec();
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&32u32.to_be_bytes());
    blob.extend(std::iter::repeat(fill).take(32));
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

fn fixture() -> (Temp, Store, String) {
    let temp = Temp::new();
    let mut store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    let project = store.project("placement-fixture").unwrap();
    let path = if cfg!(windows) { "C:/keys/build" } else { "/home/builder/.ssh/build" };
    machines::begin_pairing(&store.conn, "linux-a", "linux.invalid", "builder", 22,
        MachineTrust::Own, &pin(7), Some(path), 1).unwrap();
    machines::record_probe(&store.conn, "linux-a", &Probe {
        state_id: "c".repeat(64), boot_id: "d".repeat(64), stops_ms: None,
        host_key: pin(7), role: Some(Role::Build), projects: vec![project.clone()], linux: true,
        x64: true, systemd_persistent: true, memory_mib: 16_384,
        tools: ["node", "npm", "git", "cargo", "rustc", "aether-node"].into_iter().map(String::from).collect(),
    }, 2).unwrap();
    machines::set_grant(&store.conn, "linux-a", &project, Role::Build, true, 0, 3).unwrap();
    (temp, store, project)
}

fn complete_build(store: &mut Store, project: &str, level: &str, active_secs: u64) -> super::super::store::Record {
    let draft = crate::aether::compute::node::propose(
        store, project, &"b".repeat(40), level, "linux-a", 4,
    ).unwrap();
    let wire = crate::aether::compute::remote::encode(&draft.plan.run).unwrap();
    let spec_sha = aether_run::sha256(wire.as_bytes());
    let request = |_: &std::path::Path, _: &Machine, body: &serde_json::Value| {
        Ok(serde_json::json!({
            "rid": body["rid"],
            "ok": true,
            "result": {
                "run": draft.id(), "attempt": 1, "epoch": draft.plan.run.epoch,
                "spec_sha": spec_sha, "state": "ended", "outcome": "ok",
                "exit_code": 0, "active_secs": active_secs,
            }
        }))
    };
    crate::aether::compute::node::execute(
        store, &draft, super::super::remote::Action::Start(draft.challenge()), || 5, request,
    ).unwrap()
}

#[test]
fn destination_preview_is_read_only_private_and_never_picks_a_machine() {
    let (_temp, store, project) = fixture();
    assert!(store.list(None).unwrap().is_empty());
    let text = summary(&store, &project, "full", 10).unwrap();
    assert!(text.contains("linux-a"));
    assert!(text.contains("/compilar full <SHA completo> en <alias>"));
    assert!(text.contains("GitHub Actions"));
    assert!(text.contains("sin historial"));
    assert!(!text.contains("builder"));
    assert!(!text.contains("linux.invalid"));
    assert!(!text.contains("/home/builder"));
    assert!(store.list(None).unwrap().is_empty());
}

#[test]
fn release_preview_has_no_github_alternative_and_invalid_inputs_fail_closed() {
    let (_temp, store, project) = fixture();
    let text = summary(&store, &project, "release", 10).unwrap();
    assert!(text.contains("/compilar release <SHA completo> en <alias>"));
    assert!(!text.contains("GitHub Actions"));
    assert!(summary(&store, &project, "quick", 10).is_err());
    assert!(summary(&store, "not-a-project", "full", 10).is_err());
}

#[test]
fn only_a_bound_success_receipt_can_supply_a_comparable_duration() {
    let (_temp, mut store, project) = fixture();
    let completed = complete_build(&mut store, &project, "full", 31);
    let text = summary(&store, &project, "full", 6).unwrap();
    assert!(text.contains("último éxito comparable: 31 s"));

    for invalid_secs in [0, 9001] {
        let mut changed = store.lookup(&project, completed.id()).unwrap();
        let target = crate::aether::compute::node::target(&changed).unwrap();
        changed.receipt.as_mut().unwrap()["active_secs"] = invalid_secs.into();
        assert_eq!(validated_active_seconds(&changed, &target, "full"), None);
    }
    for (field, value) in [
        ("run", serde_json::json!("00000000000000000000000000000000")),
        ("epoch", serde_json::json!(2)),
        ("attempt", serde_json::json!(2)),
        ("spec_sha", serde_json::json!("0".repeat(64))),
    ] {
        let mut changed = store.lookup(&project, completed.id()).unwrap();
        let target = crate::aether::compute::node::target(&changed).unwrap();
        changed.receipt.as_mut().unwrap()[field] = value;
        assert_eq!(validated_active_seconds(&changed, &target, "full"), None);
    }
}

#[test]
fn an_uncertain_remote_build_is_excluded_without_retrying_it() {
    let (_temp, mut store, project) = fixture();
    let draft = crate::aether::compute::node::propose(
        &mut store, &project, &"b".repeat(40), "full", "linux-a", 4,
    ).unwrap();
    let refused_transport = |_: &std::path::Path, _: &Machine, _: &serde_json::Value| {
        Err("local test transport does not connect".to_owned())
    };
    let _ = crate::aether::compute::node::execute(
        &mut store, &draft, super::super::remote::Action::Start(draft.challenge()), || 5, refused_transport,
    );
    assert_eq!(store.lookup(&project, draft.id()).unwrap().phase, Phase::Uncertain);
    // More than a page of later proposals must not hide an older reservation.
    for instant in 6..60 {
        crate::aether::compute::node::propose(
            &mut store, &project, &format!("{instant:040x}"), "release", "linux-a", instant,
        ).unwrap();
    }
    let text = summary(&store, &project, "full", 60).unwrap();
    assert!(text.contains(&format!("linux-a: ocupado por el trabajo {}", draft.id())));
    assert!(text.lines().any(|line| line == format!("/compilar actualizar {}", draft.id())));
    assert!(!text.contains("Orden consultivo (medición comparable más rápida; luego alias):\n1. linux-a"));
}

#[test]
fn same_project_busy_preview_names_only_the_saved_blocker_and_stays_read_only() {
    let (_temp, mut store, project) = fixture();
    let blocker = crate::aether::compute::node::propose(
        &mut store, &project, &"b".repeat(40), "full", "linux-a", 4,
    ).unwrap();
    let lost = |_: &std::path::Path, _: &Machine, _: &serde_json::Value| Err("offline".into());
    crate::aether::compute::node::execute(
        &mut store, &blocker, super::super::remote::Action::Start(blocker.challenge()), || 7, lost,
    ).unwrap();
    let before = store.history(Some(&project), super::super::store::History::All).unwrap()
        .into_iter().map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();

    let text = summary(&store, &project, "release", 10).unwrap();

    assert!(text.contains(&format!("/compilar actualizar {}", blocker.id())));
    assert!(text.contains("confirma solo si la propuesta sigue vigente"));
    assert!(!text.contains("builder") && !text.contains("linux.invalid"));
    let after = store.history(Some(&project), super::super::store::History::All).unwrap()
        .into_iter().map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();
    assert_eq!(after, before);
}

#[test]
fn other_project_busy_preview_is_generic_and_never_exposes_its_id() {
    let (_temp, mut store, project) = fixture();
    let other = store.project("another-placement-project").unwrap();
    machines::record_probe(&store.conn, "linux-a", &Probe {
        state_id: "c".repeat(64), boot_id: "d".repeat(64), stops_ms: None, host_key: pin(7), role: Some(Role::Build),
        projects: vec![project.clone(), other.clone()], linux: true, x64: true, systemd_persistent: true,
        memory_mib: 16_384,
        tools: ["node", "npm", "git", "cargo", "rustc", "aether-node"].into_iter().map(String::from).collect(),
    }, 4).unwrap();
    machines::set_grant(&store.conn, "linux-a", &other, Role::Build, true, 0, 5).unwrap();
    let blocker = crate::aether::compute::node::propose(
        &mut store, &other, &"d".repeat(40), "full", "linux-a", 6,
    ).unwrap();
    let lost = |_: &std::path::Path, _: &Machine, _: &serde_json::Value| Err("offline".into());
    crate::aether::compute::node::execute(
        &mut store, &blocker, super::super::remote::Action::Start(blocker.challenge()), || 7, lost,
    ).unwrap();
    let before = store.history(Some(&project), super::super::store::History::All).unwrap()
        .into_iter().map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();

    let text = summary(&store, &project, "release", 10).unwrap();

    assert!(text.contains("ocupado por un trabajo remoto pendiente o de resultado incierto"));
    assert!(!text.contains(blocker.id()));
    assert!(!text.contains(&other));
    assert!(!text.contains("builder") && !text.contains("linux.invalid"));
    let after = store.history(Some(&project), super::super::store::History::All).unwrap()
        .into_iter().map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();
    assert_eq!(after, before);
}

#[test]
fn ranking_prefers_known_same_executor_duration_then_uses_alias_not_insertion_order() {
    let rows = vec![
        Ranked { alias: "z-fast".into(), trust: "propio", duration_secs: Some(60), queue_capacity: None },
        Ranked { alias: "a-slow".into(), trust: "google", duration_secs: Some(120), queue_capacity: None },
        Ranked { alias: "a-tie".into(), trust: "propio", duration_secs: Some(60), queue_capacity: None },
        Ranked { alias: "b-unknown".into(), trust: "propio", duration_secs: None, queue_capacity: None },
    ];
    let mut ranked = rows;
    rank(&mut ranked);
    assert_eq!(
        ranked.iter().map(|row| row.alias.as_str()).collect::<Vec<_>>(),
        vec!["a-tie", "z-fast", "a-slow", "b-unknown"],
    );
}

#[test]
fn build_queue_machine_stays_ranked_with_slot_usage_while_two_builds_are_open() {
    let (_temp, mut store, project) = fixture();
    machines::record_caps(&store.conn, "linux-a", &[aether_run::BUILD_QUEUE_CAPABILITY.into()]).unwrap();
    for (i, fill) in [(10u64, "b"), (12u64, "c")] {
        let draft = crate::aether::compute::node::propose(
            &mut store, &project, &fill.repeat(40), "full", "linux-a", i,
        ).unwrap();
        let active = |_: &std::path::Path, _: &Machine, body: &serde_json::Value| {
            Ok(serde_json::json!({
                "rid": body["rid"], "ok": true,
                "result": {"state": "accepted", "attempt": 1, "run": draft.id(), "duplicate": false}
            }))
        };
        crate::aether::compute::node::execute(
            &mut store, &draft, super::super::remote::Action::Start(draft.challenge()), || i + 1, active,
        ).unwrap();
    }

    let text = summary(&store, &project, "full", 20).unwrap();
    assert!(text.contains("1. linux-a"), "{text}");
    assert!(text.contains("cupos: 2/2 en curso (entrará en cola FIFO)"), "{text}");
    assert!(!text.contains("Excluidos:\n- linux-a"), "{text}");
}
