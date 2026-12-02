//! `/setup` and the first-run offer through the panel (aether-install-setup S4): the panel only shows the diagnosis and the
//! exact commands (the interactive flow is `aether setup`), never reaches the model, never writes, and says its piece once.
use super::*;

fn notices(r: &Rig) -> Vec<String> {
    r.entries().into_iter().filter_map(|e| match e { Entry::Notice(t) if t.contains("/setup") => Some(t), _ => None }).collect()
}

#[test]
fn setup_prints_the_diagnosis_and_the_exact_commands_and_writes_nothing() {
    let mut r = rig_with(false);
    let before = Memory::open(&r.db).unwrap().audit_list(50).len();
    r.run("setup");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Configuración de AETHER");
    for needle in ["Herramienta", "Engram", "/provider", "/key deepseek", "Paso 2 · Proveedor", "aether setup"] { assert!(body.contains(needle), "{needle}\n{body}"); }
    assert_eq!(r.calls(), 0, "no model call");
    assert!(r.writes().is_empty());
    assert_eq!(Memory::open(&r.db).unwrap().audit_list(50).len(), before, "no audit row, nothing saved");
}

#[test]
fn setup_with_arguments_says_how_it_is_typed() {
    let mut r = rig();
    r.run("setup ahora");
    assert_eq!(r.panel.note(), Some(crate::tui::commands::direct::usage_note("setup").as_str()));
}

#[test]
fn the_first_run_note_is_shown_once_only_when_no_engine_is_ready_and_stays_taken() {
    let mut r = rig_with(false);
    assert!(!r.panel.offer_setup_if(|| false), "an engine is ready: no note, and the offer is not spent");
    assert!(notices(&r).is_empty() && !Memory::open(&r.db).unwrap().setup_offer_shown());
    assert!(r.panel.offer_setup_if(|| true));
    let shown = notices(&r);
    assert_eq!(shown.len(), 1);
    assert!(shown[0].contains("/setup") && shown[0].contains("aether setup"), "{shown:?}");
    assert!(!r.panel.offer_setup_if(|| true), "never a second time");
    assert_eq!(notices(&r).len(), 1);
    assert!(Memory::open(&r.db).unwrap().setup_offer_shown(), "the flag is stored: the next start stays quiet");
    assert!(!r.panel.busy() && r.calls() == 0, "a note blocks nothing and reaches no model");
}

#[test]
fn without_a_database_the_first_run_note_is_simply_skipped() {
    let mut panel = Panel::no_session();
    assert!(!panel.offer_setup_if(|| true));
}
