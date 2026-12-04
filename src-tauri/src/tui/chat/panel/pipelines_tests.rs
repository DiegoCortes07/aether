//! `/pipelines` (C4 T3 S5): the active pipelines and the last finished ones, each with its graph and the status of every
//! step, read from a real in-memory `Memory`. It only reads: nothing is stored, audited or launched.
use super::*;
use crate::aether::pipeline as pl;
use crate::persistence::Memory;
use serde_json::json;
use std::sync::mpsc::channel;

struct Mem { memory: Option<Arc<Memory>> }

impl Engine for Mem {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
    fn live_memory(&self) -> Option<Arc<Memory>> { self.memory.clone() }
}

fn setup() -> (Arc<Memory>, Panel) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let (_tx, rx) = channel();
    (memory.clone(), Panel::new(Arc::new(Mem { memory: Some(memory) }), rx))
}

fn last_output(panel: &Panel) -> (String, String) {
    match panel.log().entries().last() {
        Some(Entry::Output { title, body }) => (title.clone(), body.clone()),
        other => panic!("expected an output entry, got {other:?}"),
    }
}

fn store(memory: &Memory, id: &str, created: u64) -> pl::MissionPipeline {
    let step = |id: &str, deps: &[&str], gate: &str| json!({ "step_id": id, "depends_on": deps, "program": "claude", "model": "opus", "objective": format!("Objetivo de {id}"), "gate": gate });
    let args = json!({ "repo": "C:/work/proj", "base_branch": "main", "steps": [step("a", &[], "on_clean_commit"), step("b", &["a"], "require_user_approval")] });
    let mut p = pl::parse_pipeline(&args, id, created).unwrap();
    pl::approve(&mut p).unwrap();
    memory.pipeline_create(&p, "test", created).unwrap();
    p
}

fn pipeline_audits(memory: &Memory) -> usize { memory.audit_list(500).iter().filter(|e| e.action_kind.starts_with("pipeline")).count() }

#[test]
fn pipelines_lists_every_active_pipeline_with_its_graph_and_the_status_of_each_step() {
    let (memory, mut panel) = setup();
    let mut p = store(&memory, "p1", 10);
    pl::mark_running(&mut p, "a", "m1").unwrap();
    pl::mark_waiting_gate(&mut p, "a").unwrap();
    memory.pipeline_update(&p, "test", 11).unwrap();
    let audits = pipeline_audits(&memory);
    panel.run_command("pipelines");
    let (title, body) = last_output(&panel);
    assert_eq!(title, "Pipelines");
    for needle in ["p1", "running", "C:/work/proj", "[waiting_gate]", "[pending]", "a · claude (opus)", "b · claude (opus)", "gate require_user_approval", "tras a", "Objetivo de b"] {
        assert!(body.contains(needle), "«{needle}» missing:\n{body}");
    }
    assert_eq!(pipeline_audits(&memory), audits, "reading changes nothing");
    assert_eq!(memory.pipeline_load("p1").unwrap().unwrap(), p, "and stores nothing");
}

#[test]
fn a_paused_pipeline_says_why_and_the_last_finished_ones_follow_the_active_ones() {
    let (memory, mut panel) = setup();
    store(&memory, "old", 5);
    memory.pipeline_cancel("old", "test", 6).unwrap();
    let mut p = store(&memory, "p2", 10);
    pl::mark_running(&mut p, "a", "m2").unwrap();
    pl::mark_failed(&mut p, "a", "terminó con cambios sin commitear").unwrap();
    memory.pipeline_update(&p, "test", 12).unwrap();
    panel.run_command("pipelines");
    let (_, body) = last_output(&panel);
    assert!(body.contains("paused") && body.contains("terminó con cambios sin commitear") && body.contains("[failed]"), "{body}");
    let (active, finished) = (body.find("p2").expect("active"), body.find("old").expect("finished"));
    assert!(active < finished && body.contains("Terminados") && body.contains("cancelled"), "{body}");
}

#[test]
fn pipelines_with_none_says_so_and_an_argument_or_no_memory_is_refused_in_words() {
    let (_memory, mut panel) = setup();
    panel.run_command("pipelines");
    assert!(last_output(&panel).1.contains("No hay pipelines"), "{:?}", last_output(&panel));
    panel.run_command("pipelines algo");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("pipelines").as_str()));
    let (_tx, rx) = channel();
    let mut bare = Panel::new(Arc::new(Mem { memory: None }), rx);
    bare.run_command("pipelines");
    assert!(bare.note().unwrap().contains("memoria"), "{:?}", bare.note());
}
