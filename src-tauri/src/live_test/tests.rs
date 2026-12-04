use super::*;
use serde_json::json;

fn tui(steps: serde_json::Value) -> Plan {
    serde_json::from_value(json!({"target": "tui", "steps": steps})).unwrap()
}

#[test]
fn browser_plan_limits_actions_to_one_approved_origin_and_freezes_fill_selector() {
    let plan = |action: &str, value: &str, selector: Option<&str>| {
        let mut step = json!({"label":"Revisar formulario", "action":action, "value":value});
        if let Some(s) = selector {
            step["selector"] = s.into();
        }
        serde_json::from_value::<Plan>(
            json!({"target":"browser","url":"http://localhost:5173/app","steps":[step]}),
        )
        .unwrap()
    };
    let fill = plan("fill", "Ana", Some("#nombre"));
    assert!(fill.validate().is_ok());
    assert!(fill.description().contains("#nombre") && fill.description().contains("Ana"));
    assert!(plan("goto", "/perfil", None).validate().is_ok());
    assert!(plan("goto", "http://127.0.0.1:5173/perfil", None)
        .validate()
        .is_err());
    assert!(plan("fill", "Ana", None).validate().is_err());
    assert!(plan("click", "text=Guardar", Some("#otro"))
        .validate()
        .is_err());
    assert!(plan("screenshot", "../../outside", None)
        .validate()
        .is_err());
    assert!(plan("html_contains", "Guardar", None).validate().is_err());
}

#[test]
fn approval_shows_exact_order_and_values_but_status_does_not_echo_values() {
    let plan = tui(json!([
        {"label":"Observe base", "action":"expect", "value":"exact secret-free text"},
        {"label":"Navigate", "action":"press", "value":"tab"},
    ]));
    plan.validate().unwrap();
    let description = plan.description();
    assert!(description.starts_with("Isolated Aether TUI (tui)"));
    assert!(description.contains("1. \"Observe base\" — expect \"exact secret-free text\""));
    assert!(description.contains("2. \"Navigate\" — press \"tab\""));
    let mut run = Run::new(plan);
    run.states[0] = Outcome::Failed("not visible".into());
    run.states[1] = Outcome::Running;
    let summary = run.summary();
    assert!(summary.contains("Current: 2/2"));
    assert!(summary.contains("1. [Failed: not visible] Observe base — expect"));
    assert!(summary.contains("2. [Running] Navigate — press"));
    assert!(!summary.contains("exact secret-free text"));
    run.states[1] = Outcome::KeySent;
    run.running = false;
    assert!(run
        .summary()
        .contains("Finished: 0 passed, 1 keys sent, 1 failed"));
}

#[test]
fn document_plan_is_typed_and_serialization_does_not_mint_open_authority() {
    let raw = json!({"target":"document","path":"not-an-approved-root/informe.pdf","objective":"Revisar informe",
        "steps":[{"label":"Disponible","action":"review","value":"local"}]});
    let mut plan: Plan = serde_json::from_value(raw.clone()).unwrap();
    assert!(plan.description().contains("informe.pdf"));
    assert!(plan.bind_document(&[]).is_err());
    assert!(plan.recheck_document(&[]).is_err());
    let mut conflicting = raw.clone();
    conflicting["url"] = "http://127.0.0.1:4100".into();
    assert!(serde_json::from_value::<Plan>(conflicting)
        .unwrap()
        .validate()
        .is_err());
    let mut forged = raw;
    forged["document"] = json!({"approved":true});
    assert!(serde_json::from_value::<Plan>(forged).is_err());
}

#[test]
fn rejects_non_plan_payloads_and_steps_outside_the_target_allowlist() {
    for raw in [
        json!({"target":"shell","steps":[]}),
        json!({"target":"tui","steps":[],"command":"echo ignored"}),
        json!({"target":"tui","url":null,"steps":[]}),
        json!({"target":"tui","steps":[{"label":"Read", "action":"expect", "value":"a", "extra":true}]}),
        json!({"target":"tui","steps":[{"label":"Read", "action":"expect", "value":0}]}),
    ] {
        assert!(serde_json::from_value::<Plan>(raw).is_err());
    }
    let step = |action: &str, value: &str| json!({"label":"Step", "action":action, "value":value});
    for candidate in [
        step("press", "enter"),
        step("press", "a"),
        step("html_contains", "x"),
        step("expect", ""),
        step("expect", "\u{202e}x"),
        step("expect", "before\nafter"),
    ] {
        assert!(tui(json!([candidate])).validate().is_err());
    }
    assert!(tui(json!(Vec::<serde_json::Value>::new()))
        .validate()
        .is_err());
    assert!(tui(json!(vec![step("expect", "valid"); 21]))
        .validate()
        .is_err());
    assert!(tui(json!(vec![step("expect", "valid"); 20]))
        .validate()
        .is_ok());
    assert!(tui(json!([step("expect", &"a".repeat(257))]))
        .validate()
        .is_err());

    let web_plan = |url: &str, action: &str| {
        serde_json::from_value::<Plan>(json!({
            "target":"web", "url":url, "steps":[step(action, "ready")]
        }))
        .unwrap()
    };
    let local = web_plan("http://127.0.0.1:8123/status", "html_contains");
    assert!(local.validate().is_ok());
    assert!(local.description().contains("http://127.0.0.1:8123/status"));
    assert!(!Run::new(local).summary().contains("http://"));
    assert!(web_plan("http://127.0.0.1:8123/status", "expect")
        .validate()
        .is_err());
    assert!(web_plan("http://example.org/", "html_contains")
        .validate()
        .is_err());
}

/// bandeja-riel-orbita S13: the rail counts the steps a running run finished, whatever their outcome; a run that
/// stopped, or has no step, is no progress.
#[test]
fn progress_counts_the_finished_steps_of_a_running_run_only() {
    let states = [Outcome::Passed, Outcome::Failed("x".into()), Outcome::KeySent, Outcome::Running, Outcome::Pending];
    assert_eq!(Progress::of(&states, true), Some(Progress { done: 3, total: 5 }));
    assert_eq!(Progress::of(&states, false), None);
    assert_eq!(Progress::of(&[], true), None);
}
