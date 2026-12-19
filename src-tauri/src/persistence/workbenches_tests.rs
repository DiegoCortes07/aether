use super::workbenches::{KEEP_FINAL, MAX_ENTRIES, NOT_FOUND};
use super::*;
use crate::aether::workbench::{Area, EntryKind, Kind, Limits, Status, Workbench, MAX_ENTRY_CHARS};

const NOW: u64 = 1_794_744_000_000;
const SECRET: &str = "sk-syntheticCredential987654321";

fn sample(id: &str, created: u64) -> Workbench {
    Workbench::new(id, Some("conv-1".into()), "C:/repos/app", "main", "mejora la app durante la noche", Kind::Improve, Limits::default(), &["medir".into(), "optimizar".into()], created).unwrap()
}

fn audits(m: &Memory) -> usize { m.audit_list(1000).len() }

fn count(m: &Memory, table: &str) -> i64 { m.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap() }

fn kinds(m: &Memory) -> Vec<String> { m.audit_list(1000).into_iter().map(|a| a.action_kind).collect() }

fn running_with(m: &Memory, id: &str, created: u64, mission: &str) -> Workbench {
    let mut w = sample(id, created);
    m.workbench_create(&w, "test", NOW).unwrap();
    w.approve(NOW).unwrap();
    w.launched(mission).unwrap();
    m.workbench_update(&w, "test", NOW).unwrap();
    w
}

#[test]
fn a_saved_workbench_loads_equal_and_the_create_is_audited() {
    let m = Memory::open_in_memory().unwrap();
    let w = sample("w1", NOW);
    m.workbench_create(&w, "test", NOW).unwrap();
    assert_eq!(m.workbench_load("w1").unwrap(), Some(w));
    assert_eq!(count(&m, "workbenches"), 1);
    assert_eq!(kinds(&m), ["workbench_create"]);
    assert_eq!(m.workbench_load("nope").unwrap(), None);
}

#[test]
fn a_duplicate_or_badly_named_workbench_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    let w = sample("w1", NOW);
    m.workbench_create(&w, "test", NOW).unwrap();
    let mut other = w.clone();
    other.objective = "otro objetivo".into();
    assert_eq!(m.workbench_create(&other, "test", NOW).unwrap_err(), "ya existe un encargo con ese id");
    assert_eq!((count(&m, "workbenches"), audits(&m)), (1, 1));
    assert_eq!(m.workbench_load("w1").unwrap(), Some(w));
    for bad in ["", "con\nsalto", &"x".repeat(65)] {
        assert_eq!(m.workbench_create(&sample(bad, NOW), "test", NOW).unwrap_err(), "el id del encargo no es válido");
    }
    assert_eq!((count(&m, "workbenches"), audits(&m)), (1, 1));
}

#[test]
fn update_persists_the_state_with_an_audit_and_refuses_an_unknown_id() {
    let m = Memory::open_in_memory().unwrap();
    let mut w = sample("w1", NOW);
    assert_eq!(m.workbench_update(&w, "test", NOW).unwrap_err(), NOT_FOUND);
    assert_eq!((count(&m, "workbenches"), audits(&m)), (0, 0));
    m.workbench_create(&w, "test", NOW).unwrap();
    w.approve(NOW + 1).unwrap();
    w.launched("mission-1").unwrap();
    m.workbench_update(&w, "test", NOW + 5).unwrap();
    let back = m.workbench_load("w1").unwrap().unwrap();
    assert_eq!(back, w);
    assert_eq!((back.status, back.iterations, back.in_flight.as_deref()), (Status::Running, 1, Some("mission-1")));
    assert_eq!(kinds(&m), ["workbench_update", "workbench_create"]);
}

#[test]
fn a_final_workbench_is_never_updated_again() {
    let m = Memory::open_in_memory().unwrap();
    let mut w = sample("w1", NOW);
    m.workbench_create(&w, "test", NOW).unwrap();
    w.cancel().unwrap();
    m.workbench_update(&w, "test", NOW).unwrap();
    let stored = m.workbench_load("w1").unwrap();
    let mut again = w.clone();
    again.status = Status::Running;
    again.iterations = 9;
    assert_eq!(m.workbench_update(&again, "test", NOW).unwrap_err(), "el encargo ya terminó");
    assert_eq!((m.workbench_load("w1").unwrap(), audits(&m)), (stored, 2));
    assert_eq!(m.workbench_load("w1").unwrap().unwrap().status, Status::Cancelled);
}

#[test]
fn active_lists_oldest_first_without_final_ones_and_recent_lists_newest_first() {
    let m = Memory::open_in_memory().unwrap();
    for (id, at) in [("b", NOW + 20), ("a", NOW + 10), ("c", NOW + 30)] { m.workbench_create(&sample(id, at), "test", NOW).unwrap(); }
    let mut a = m.workbench_load("a").unwrap().unwrap();
    a.finish("listo").unwrap();
    m.workbench_update(&a, "test", NOW).unwrap();
    let ids = |v: Vec<Workbench>| v.into_iter().map(|w| w.id).collect::<Vec<_>>();
    assert_eq!(ids(m.workbenches_active().unwrap()), ["b", "c"]);
    assert_eq!(ids(m.workbenches_recent(10).unwrap()), ["c", "b", "a"]);
    assert_eq!(ids(m.workbenches_recent(2).unwrap()), ["c", "b"]);
}

#[test]
fn entries_get_increasing_seq_and_the_tail_keeps_oldest_first_order() {
    let m = Memory::open_in_memory().unwrap();
    m.workbench_create(&sample("w1", NOW), "test", NOW).unwrap();
    m.workbench_create(&sample("w2", NOW), "test", NOW).unwrap();
    let first = m.workbench_add_entry("w1", EntryKind::Launch, Some(Area::Rendimiento), Some("m-1"), "lancé  la\nprimera misión", NOW + 1).unwrap();
    assert_eq!((first.seq, first.kind, first.area, first.mission_id.as_deref(), first.text.as_str(), first.at_ms), (1, EntryKind::Launch, Some(Area::Rendimiento), Some("m-1"), "lancé la primera misión", NOW + 1));
    for i in 2..=5 { assert_eq!(m.workbench_add_entry("w1", EntryKind::Note, None, None, &format!("nota {i}"), NOW + i as u64).unwrap().seq, i); }
    assert_eq!(m.workbench_add_entry("w2", EntryKind::Note, None, None, "otra", NOW).unwrap().seq, 1, "each encargo counts its own journal");
    let all = m.workbench_entries("w1").unwrap();
    assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    assert_eq!(all[0], first);
    assert_eq!(m.workbench_entries_tail("w1", 2).unwrap().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["nota 4", "nota 5"]);
    assert_eq!(m.workbench_entries_tail("w1", 99).unwrap(), all);
    assert_eq!(m.workbench_entries("nope").unwrap(), []);
}

#[test]
fn an_entry_for_an_unknown_encargo_or_with_no_text_is_refused_and_stores_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.workbench_create(&sample("w1", NOW), "test", NOW).unwrap();
    assert_eq!(m.workbench_add_entry("nope", EntryKind::Note, None, None, "hola", NOW).unwrap_err(), NOT_FOUND);
    assert_eq!(m.workbench_add_entry("w1", EntryKind::Note, None, None, "  \n ", NOW).unwrap_err(), "la entrada del registro está vacía");
    assert_eq!(count(&m, "workbench_entries"), 0);
}

#[test]
fn entry_text_is_redacted_and_bounded() {
    let m = Memory::open_in_memory().unwrap();
    m.workbench_create(&sample("w1", NOW), "test", NOW).unwrap();
    let e = m.workbench_add_entry("w1", EntryKind::Note, None, None, &format!("la clave es {SECRET} y sigue"), NOW).unwrap();
    assert!(!e.text.contains("syntheticCredential") && e.text.contains("[redacted]"), "{}", e.text);
    let stored = m.workbench_entries("w1").unwrap();
    assert_eq!(stored, [e]);
    assert!(!stored[0].text.contains(SECRET));
    let long = m.workbench_add_entry("w1", EntryKind::Note, None, None, &"palabra ".repeat(1000), NOW).unwrap();
    assert_eq!(long.text.chars().count(), MAX_ENTRY_CHARS);
    assert!(long.text.ends_with('…'));
}

#[test]
fn a_journal_holds_at_most_the_entry_cap() {
    let m = Memory::open_in_memory().unwrap();
    m.workbench_create(&sample("w1", NOW), "test", NOW).unwrap();
    for i in 0..MAX_ENTRIES { m.workbench_add_entry("w1", EntryKind::Note, None, None, &format!("n{i}"), NOW).unwrap(); }
    assert_eq!(m.workbench_add_entry("w1", EntryKind::Note, None, None, "una más", NOW).unwrap_err(), "el registro del encargo admite hasta 2000 entradas");
    assert_eq!(count(&m, "workbench_entries"), MAX_ENTRIES as i64);
    assert_eq!(m.workbench_entries_tail("w1", 1).unwrap()[0].seq, MAX_ENTRIES as u32);
}

#[test]
fn recover_pauses_only_running_encargos_with_a_mission_in_flight() {
    let m = Memory::open_in_memory().unwrap();
    let flying = running_with(&m, "flying", NOW, "m-7");
    let mut idle = sample("idle", NOW + 1);
    m.workbench_create(&idle, "test", NOW).unwrap();
    idle.approve(NOW).unwrap();
    m.workbench_update(&idle, "test", NOW).unwrap();
    let pending = sample("pending", NOW + 2);
    m.workbench_create(&pending, "test", NOW).unwrap();
    let mut paused = running_with(&m, "paused", NOW + 3, "m-9");
    paused.pause("a mano").unwrap();
    m.workbench_update(&paused, "test", NOW).unwrap();
    let audits_before = audits(&m);

    let after = m.workbenches_recover_after_restart("restart", NOW + 100).unwrap();
    assert_eq!(after.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["flying", "idle", "pending", "paused"]);
    let reason = "AETHER se reinició con la misión m-7 en curso; revisa su estado y reanuda el encargo";
    let got = m.workbench_load("flying").unwrap().unwrap();
    assert_eq!((got.status, got.pause_reason.as_deref(), got.in_flight.as_deref(), got.iterations), (Status::Paused, Some(reason), Some("m-7"), flying.iterations));
    assert_eq!(after[0], got);
    assert_eq!(m.workbench_load("idle").unwrap().unwrap().status, Status::Running);
    assert_eq!(m.workbench_load("pending").unwrap(), Some(pending));
    assert_eq!(m.workbench_load("paused").unwrap().unwrap().pause_reason.as_deref(), Some("a mano"));
    assert_eq!(audits(&m), audits_before + 1);
    assert_eq!(kinds(&m)[0], "workbench_update");
    assert_eq!(m.workbenches_recover_after_restart("restart", NOW + 200).unwrap().len(), 4);
    assert_eq!(audits(&m), audits_before + 1, "a second recovery has nothing left to pause");
}

#[test]
fn only_the_newest_final_encargos_are_kept_and_active_ones_never_pruned() {
    let m = Memory::open_in_memory().unwrap();
    m.workbench_create(&sample("active", NOW), "test", NOW).unwrap();
    m.workbench_add_entry("active", EntryKind::Note, None, None, "sigue", NOW).unwrap();
    let total = KEEP_FINAL as u64 + 3;
    for i in 0..total {
        let id = format!("f{i:03}");
        let mut w = sample(&id, NOW + 1 + i);
        m.workbench_create(&w, "test", NOW).unwrap();
        m.workbench_add_entry(&id, EntryKind::Note, None, None, "linea", NOW).unwrap();
        w.finish("hecho").unwrap();
        m.workbench_update(&w, "test", NOW).unwrap();
    }
    let finals = m.workbenches_recent(1000).unwrap().into_iter().filter(|w| w.status.is_final()).count();
    assert_eq!(finals, KEEP_FINAL);
    assert_eq!(m.workbench_load("f000").unwrap(), None);
    assert_eq!(m.workbench_load("f002").unwrap(), None);
    assert!(m.workbench_load("f003").unwrap().is_some());
    assert!(m.workbench_load(&format!("f{:03}", total - 1)).unwrap().is_some());
    assert_eq!(m.workbench_entries("f000").unwrap(), []);
    assert_eq!(count(&m, "workbench_entries"), KEEP_FINAL as i64 + 1);
    assert!(m.workbench_load("active").unwrap().is_some());
}
