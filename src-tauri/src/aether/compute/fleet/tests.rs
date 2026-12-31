use super::*;
use crate::aether::compute::{
    machines::Role,
    remote::tests::{fixture_with_trust, Temp},
    vm::gcloud::{inventory::tests::{vm as instance, Google}, TestGcloudScope},
};
use aether_run::usage::CAPABILITY;
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};

const HOUR: u64 = 3_600_000;
const NOW: u64 = 1_000 * HOUR;

/// One VM of Google with the program that measures itself.
fn rig() -> (Temp, Watcher) {
    let (temp, store, _) = fixture_with_trust(Role::Build, "project", MachineTrust::Google);
    store.conn.execute("UPDATE compute_machines SET host='35.1.2.3'", []).unwrap();
    machines::record_caps(&store.conn, "lab", &[CAPABILITY.to_owned()]).unwrap();
    let watcher = Watcher::new(temp.0.clone());
    (temp, watcher)
}

fn node(_: &Path, machine: &Machine, body: &Value) -> Result<Value, String> {
    let result = match body["op"].as_str() {
        Some("hello") => json!({"machine":machine.id, "use":1, "min":1, "max":1, "caps":["hello", "probe", CAPABILITY],
            "state_id":"a".repeat(64), "boot_id":"b".repeat(64), "now_ms":NOW}),
        _ => json!({"machine":machine.id, "cpus":8, "cpu_percent":12, "memory_mib":32_000, "memory_free_mib":24_000, "up_ms":HOUR}),
    };
    Ok(json!({"rid":body["rid"], "ok":true, "result":result}))
}

fn silent(_: &Path, _: &Machine, _: &Value) -> Result<Value, String> { Err("no route".into()) }

fn lists(google: &Google) -> usize {
    google.asked.lock().unwrap().iter().filter(|line| line.starts_with("compute instances list")).count()
}

#[test]
fn looking_makes_no_registry_and_asks_nobody() {
    let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&temp.0).unwrap();
    let mut watcher = Watcher::new(temp.0.clone());
    assert_eq!(watcher.last(NOW), Round::default());
    assert_eq!(watcher.ask_with(true, &|| NOW, &|_, _, _| panic!("there is nobody to ask")), Round::default());
    assert!(!temp.0.join("compute").exists());

    let (_temp, watcher) = rig();
    let round = watcher.last(NOW);
    assert_eq!((round.gears.len(), round.gears[0].name.as_str(), round.gears[0].power, round.refused), (1, "lab", Power::Unknown, false));
    assert_eq!((round.gears[0].memory_mib, &round.gears[0].usage), (Some(15_900), &None), "only what the first check wrote down");
}

#[test]
fn a_round_brings_the_state_the_specification_and_the_use_of_each_machine() {
    let (temp, mut watcher) = rig();
    let google = Arc::new(Google::of(json!([instance("other", "TERMINATED", None), instance("aether-lab", "RUNNING", Some("35.1.2.3"))])));
    let _scope = TestGcloudScope::install(&temp.0, google.clone());
    let round = watcher.ask_with(true, &|| NOW, &node);
    let [lab, other] = round.gears.as_slice() else { panic!("{round:?}") };
    assert_eq!((lab.name.as_str(), lab.linked, lab.power, lab.since_ms), ("aether-lab", true, Power::On, Some(NOW - HOUR)));
    assert_eq!((lab.kind.as_deref(), lab.cpus, lab.memory_mib, lab.disk_mib), (Some("e2-standard-8"), Some(8), Some(32_768), Some(120 * 1024)));
    let (usage, at) = lab.usage.as_ref().unwrap();
    assert_eq!((usage.cpu_percent, usage.memory_free_mib, usage.disk_mib, *at, lab.unmeasured), (Some(12), Some(24_000), None, NOW, None));
    assert_eq!((other.name.as_str(), other.linked, other.power, &other.usage), ("other", false, Power::Off("apagada"), &None));
    assert!(!round.refused);

    // What was learned is kept: the next time that Aether opens it is there before anybody is asked, with its age.
    let kept = Watcher::new(temp.0.clone()).last(NOW + HOUR);
    assert_eq!((kept.gears.len(), kept.gears[0].power, kept.gears[0].since_ms), (1, Power::Unknown, Some(NOW)));
    assert_eq!(kept.gears[0].usage.as_ref().map(|(usage, at)| (usage.cpu_percent, *at)), Some((Some(12), NOW)));
}

#[test]
fn google_is_asked_now_and_then_and_sooner_when_a_machine_goes_silent() {
    let (temp, mut watcher) = rig();
    let google = Arc::new(Google::of(json!([instance("aether-lab", "RUNNING", Some("35.1.2.3"))])));
    let _scope = TestGcloudScope::install(&temp.0, google.clone());
    let mut round = |after: u64, came: bool, request: &Transport<'_>| {
        let round = watcher.ask_with(came, &|| NOW + after, request);
        (round.gears[0].power, lists(&google))
    };
    assert_eq!(round(0, true, &node), (Power::On, 1));
    assert_eq!(round(30_000, false, &node), (Power::On, 1), "what it said a moment ago is still good");
    assert_eq!(round(40_000, true, &silent), (Power::Deaf, 1), "coming and going does not ask it again and again");
    assert_eq!(round(GOOGLE_AGAIN, false, &silent), (Power::Deaf, 2), "a silent machine may have been stopped");
    assert_eq!(round(GOOGLE_AGAIN + 30_000, false, &node), (Power::On, 2));
    assert_eq!(round(GOOGLE_AGAIN + GOOGLE_EVERY - 1, false, &node), (Power::On, 2));
    assert_eq!(round(GOOGLE_AGAIN + GOOGLE_EVERY, false, &node), (Power::On, 3));
}

#[test]
fn a_stopped_a_moved_and_an_unanswered_vm_are_told_apart() {
    let (temp, _) = rig();
    let look = |google: Google, request: &Transport<'_>| {
        let _scope = TestGcloudScope::install(&temp.0, Arc::new(google));
        let round = Watcher::new(temp.0.clone()).ask_with(true, &|| NOW, request);
        (round.gears[0].power, round.refused)
    };
    let of = |status: &str, ip: Option<&str>| Google::of(json!([instance("aether-lab", status, ip)]));
    assert_eq!(look(of("RUNNING", Some("35.1.2.3")), &node), (Power::On, false));
    assert_eq!(look(of("TERMINATED", None), &silent), (Power::Off("apagada"), false));
    assert_eq!(look(of("RUNNING", Some("35.9.9.9")), &silent), (Power::Moved, false));
    assert!(matches!(look(of("STOPPING", Some("35.1.2.3")), &silent), (Power::Changing(_), false)));
    let refuses = || Google::new(vec![("compute", Err("gcloud_not_found: nada".into()))]);
    assert_eq!(look(refuses(), &silent), (Power::Unknown, true), "nobody could say it");
    assert_eq!(look(refuses(), &node), (Power::On, true), "who answers is on, whatever Google says");
}
