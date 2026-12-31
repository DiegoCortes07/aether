//! `/autonomy` (C1 T3): the table, the confirmed preset, single switches, the emergency stop and the status badge, all
//! against a real in-memory `Memory` so what is stored and audited is read back, never assumed.
use super::*;
use crate::persistence::autonomy::{Preset, Scope, FLAGS, UNKNOWN_FLAG};
use crate::persistence::{AutonomySettings, Memory};
use std::sync::mpsc::channel;
use std::sync::Mutex;

struct Mem {
    memory: Option<Arc<Memory>>,
    said: Mutex<Vec<String>>,
}

impl Engine for Mem {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.said.lock().unwrap().push(text.to_owned());
        Ok(())
    }
    fn cancel(&self) {}
    fn live_memory(&self) -> Option<Arc<Memory>> { self.memory.clone() }
    fn session_folder(&self, row: &str) -> Option<String> { (row == "s1").then(|| "C:/work/proj/sub".to_owned()) }
}

fn setup() -> (Arc<Mem>, Arc<Memory>, Panel) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let engine = Arc::new(Mem { memory: Some(memory.clone()), said: Mutex::default() });
    let (_tx, rx) = channel();
    let panel = Panel::new(engine.clone(), rx);
    (engine, memory, panel)
}

fn audits(memory: &Memory) -> usize {
    memory.audit_list(500).iter().filter(|e| e.action_kind == "autonomy_settings").count()
}

fn last_output(panel: &Panel) -> String {
    match panel.log().entries().last() {
        Some(Entry::Output { body, .. }) => body.clone(),
        other => panic!("expected an output entry, got {other:?}"),
    }
}

fn dev() -> AutonomySettings { Preset::Dev.flags() }

fn project_scope() -> Scope { Scope::Project("C:/work/proj".to_owned()) }

#[test]
fn bare_autonomy_shows_global_and_project_tables_with_limits_and_the_hard_ceiling() {
    let (_, memory, mut panel) = setup();
    panel.run_command_scoped("autonomy", None);
    let body = last_output(&panel);
    assert!(body.contains("sin proyecto seleccionado"), "{body}");
    for flag in FLAGS {
        assert!(body.contains(flag), "{flag}: {body}");
    }
    assert!(body.contains("strict"), "{body}");
    assert!(body.contains("create_project: máx. 5 cada 5 min"), "{body}");
    assert!(body.contains("acciones automáticas: máx. 6 cada 5 min (paradas: máx. 3)"), "{body}");
    assert!(body.contains("cerrar o eliminar terminales") && body.contains("reiniciar agentes activos"), "{body}");
    assert!(!body.contains("AUTORIZO PELIGRO"), "{body}");
    assert_eq!(audits(&memory), 0, "reading changes nothing");

    memory.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    memory.set_autonomy(&project_scope(), AutonomySettings { enabled: true, auto_kill: true, ..Default::default() }, "test", 2).unwrap();
    panel.run_command_scoped("autonomy", Some("s1"));
    let body = last_output(&panel);
    assert!(body.contains("C:/work/proj/sub"), "{body}");
    assert!(body.contains("dev") && body.contains("custom"), "{body}");
    let kill = body.lines().find(|l| l.starts_with("auto_kill")).unwrap();
    assert!(kill.contains("no") && kill.contains("sí"), "global off, project on: {kill}");
    let spawn = body.lines().find(|l| l.starts_with("auto_spawn")).unwrap();
    assert!(spawn.contains("sí") && spawn.contains("no"), "project override has spawn off: {spawn}");
    assert_eq!(audits(&memory), 2);
}

#[test]
fn bare_autonomy_says_inherit_when_the_project_has_no_override() {
    let (_, memory, mut panel) = setup();
    memory.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    panel.run_command_scoped("autonomy", Some("s1"));
    let body = last_output(&panel);
    assert!(body.lines().find(|l| l.starts_with("edits")).unwrap().contains("hereda"), "{body}");
}

#[test]
fn preset_waits_for_a_yes_then_applies_and_audits_before_and_after() {
    let (engine, memory, mut panel) = setup();
    panel.run_command("autonomy preset dev");
    let ask = last_output(&panel);
    assert!(ask.contains("strict") && ask.contains("dev") && ask.contains("→"), "{ask}");
    assert!(panel.note().unwrap().contains("sí"), "{:?}", panel.note());
    assert_eq!(memory.settings(), AutonomySettings::default(), "nothing before the yes");
    assert_eq!(audits(&memory), 0);

    assert_eq!(panel.submit("sí"), Submit::Sent);
    assert_eq!(memory.settings(), dev());
    assert_eq!(audits(&memory), 1);
    let row = memory.audit_list(5).into_iter().find(|e| e.action_kind == "autonomy_settings").unwrap();
    assert!(row.payload.contains("/autonomy preset dev") && row.payload.contains("before") && row.payload.contains("after"), "{}", row.payload);
    assert!(panel.note().unwrap().contains("dev"), "{:?}", panel.note());
    assert!(engine.said.lock().unwrap().is_empty(), "the answer never reached the model");

    // The answer was used up: another «sí» is an ordinary message.
    assert_eq!(panel.submit("si"), Submit::Sent);
    assert_eq!(audits(&memory), 1);
}

#[test]
fn preset_cancelled_by_anything_else_changes_nothing() {
    for answer in ["no", "quizás", "yes please"] {
        let (engine, memory, mut panel) = setup();
        panel.run_command("autonomy preset dev");
        assert_eq!(panel.submit(answer), Submit::Sent);
        assert_eq!(memory.settings(), AutonomySettings::default(), "{answer}");
        assert!(memory.autonomy_overrides().unwrap().is_empty());
        assert_eq!(audits(&memory), 0, "{answer}");
        assert!(panel.note().unwrap().contains("cancel"), "{answer}: {:?}", panel.note());
        assert!(engine.said.lock().unwrap().is_empty(), "{answer}: a cancelling line is not sent to the model");
    }
}

#[test]
fn preset_for_a_project_stores_an_override_and_yes_in_english_applies() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy preset dev --project C:\\work\\proj");
    assert!(last_output(&panel).contains("C:/work/proj"));
    assert!(memory.autonomy_overrides().unwrap().is_empty());
    panel.submit("yes");
    assert_eq!(memory.settings(), AutonomySettings::default(), "global untouched");
    let stored = memory.autonomy_override("C:/work/proj").unwrap().unwrap();
    assert_eq!(stored.flags, dev());
    assert_eq!(audits(&memory), 1);
}

#[test]
fn preset_with_unknown_name_or_custom_is_usage_and_asks_nothing() {
    for arg in ["preset", "preset custom", "preset turbo", "preset dev --project", "preset dev extra"] {
        let (_, memory, mut panel) = setup();
        panel.run_command(&format!("autonomy {arg}"));
        assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("autonomy").as_str()), "{arg}");
        panel.submit("sí");
        assert_eq!(memory.settings(), AutonomySettings::default(), "{arg}");
        assert_eq!(audits(&memory), 0, "{arg}");
    }
}

#[test]
fn preset_that_changes_nothing_says_so_and_writes_nothing() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy preset strict");
    assert!(panel.note().unwrap().contains("ya"), "{:?}", panel.note());
    panel.submit("sí");
    assert_eq!(audits(&memory), 0);
}

#[test]
fn set_flips_one_switch_immediately_and_audits() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy set auto_kill on");
    assert!(memory.settings().auto_kill);
    assert!(!memory.settings().enabled, "only the named switch moved");
    assert_eq!(audits(&memory), 1);
    assert!(panel.note().unwrap().contains("auto_kill"), "{:?}", panel.note());
    panel.run_command("autonomy set auto_kill off");
    assert!(!memory.settings().auto_kill);
    assert_eq!(audits(&memory), 2);
}

#[test]
fn set_auto_verify_is_stored_and_the_reply_says_nothing_uses_it_yet() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy set auto_verify on");
    assert!(memory.settings().auto_verify);
    assert!(panel.note().unwrap().contains("ninguna función lo usa todavía"), "{:?}", panel.note());
}

#[test]
fn set_rejects_unknown_flags_and_bad_values_without_changing_anything() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy set push_initial on");
    assert!(panel.note().unwrap().contains(UNKNOWN_FLAG), "{:?}", panel.note());
    for arg in ["set auto_kill", "set auto_kill maybe", "set"] {
        panel.run_command(&format!("autonomy {arg}"));
        assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("autonomy").as_str()), "{arg}");
    }
    assert_eq!(memory.settings(), AutonomySettings::default());
    assert!(memory.autonomy_overrides().unwrap().is_empty());
    assert_eq!(audits(&memory), 0);
}

#[test]
fn set_for_a_new_project_starts_from_the_global_switches() {
    let (_, memory, mut panel) = setup();
    memory.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    panel.run_command("autonomy set auto_kill on --project C:/work/proj");
    let stored = memory.autonomy_override("C:/work/proj").unwrap().unwrap();
    assert_eq!(stored.flags, AutonomySettings { auto_kill: true, ..dev() });
    assert_eq!(memory.settings(), dev(), "global untouched");
    assert_eq!(audits(&memory), 2);
}

#[test]
fn set_with_a_relative_project_is_refused_and_leaves_nothing() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy set auto_kill on --project relativo/ruta");
    assert!(panel.note().unwrap().contains("ruta absoluta"), "{:?}", panel.note());
    assert!(memory.autonomy_overrides().unwrap().is_empty());
    assert_eq!(audits(&memory), 0);
}

#[test]
fn stop_closes_the_master_switch_and_clears_overrides_without_asking() {
    let (_, memory, mut panel) = setup();
    memory.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    memory.set_autonomy(&project_scope(), dev(), "test", 2).unwrap();
    memory.set_autonomy(&Scope::Project("C:/other".into()), dev(), "test", 3).unwrap();
    panel.run_command("autonomy stop");
    assert!(!memory.settings().enabled);
    assert!(memory.autonomy_overrides().unwrap().is_empty());
    assert_eq!(memory.effective_autonomy_for(Some("C:/work/proj")), AutonomySettings::default());
    let note = panel.note().unwrap();
    assert!(note.contains("2 anulaciones de proyecto") && note.contains("apagada"), "{note}");
    assert_eq!(audits(&memory), 4);
}

#[test]
fn stop_cancels_a_pending_preset_confirmation() {
    let (_, memory, mut panel) = setup();
    panel.run_command("autonomy preset dev");
    panel.run_command("autonomy stop");
    assert!(panel.note().unwrap().contains("cancelada"), "{:?}", panel.note());
    panel.submit("sí");
    assert!(!memory.settings().enabled);
    assert_eq!(audits(&memory), 1, "only the stop is audited");
}

#[test]
fn without_a_memory_every_subcommand_says_so() {
    let engine = Arc::new(Mem { memory: None, said: Mutex::default() });
    let (_tx, rx) = channel();
    let mut panel = Panel::new(engine, rx);
    for arg in ["", "preset dev", "set auto_kill on", "stop"] {
        panel.run_command(&format!("autonomy {arg}"));
        assert!(panel.note().unwrap().contains("memoria"), "{arg}: {:?}", panel.note());
    }
}
