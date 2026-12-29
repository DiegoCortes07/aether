use super::*;

#[test]
fn ambiguous_build_turn_is_saved_before_the_picker_and_a_choice_does_not_reopen_it() {
    let r = rig(&[r#"{"say":"No se ejecutó ningún build."}"#], none());
    let outcome = r.aether.say("Compila el proyecto").unwrap();
    assert_eq!(outcome.reply, crate::aether::build_location::QUESTION);
    assert_eq!(offered(&r), vec![crate::aether::build_location::CHOICE_OPTIONS.iter().map(|s| s.to_string()).collect::<Vec<_>>()]);
    assert_eq!(r.aether.history().into_iter().map(|turn| turn.text).collect::<Vec<_>>(), vec![
        "Compila el proyecto".to_owned(), crate::aether::build_location::QUESTION.to_owned(),
    ]);

    r.aether.say("Compila en mi PC").unwrap();
    assert_eq!(offered(&r).len(), 1, "the selected destination is not mistaken for a new ambiguous request");
}

#[test]
fn cancelling_the_build_choice_does_not_reopen_the_picker_or_run_a_tool() {
    let r = rig(&[r#"{"say":"No se ejecutó ningún build."}"#], none());
    r.aether.say("compila el proyecto").unwrap();
    assert_eq!(r.aether.say("Cancelar (no compilar)").unwrap().reply, "Listo. No compilaré ahora.");
    assert_eq!(offered(&r).len(), 1);
    assert!(r.prompts().is_empty(), "cancellation is a no-op and does not call an agent");
    assert!(r.events().iter().all(|event| !matches!(event, AetherEvent::Tool { .. })), "cancellation must not launch tools");
}

#[test]
fn cloud_delivery_gate_allows_cloud_requests_and_blocks_local_or_question_turns() {
    let deliver_call = serde_json::json!({
        "calls": [{
            "tool": "cloud_machine",
            "args": {
                "action": "deliver",
                "folder": "C:\\repo",
                "target": "main",
                "platforms": ["windows", "linux"],
                "repair_agent": "claude",
                "max_repairs": 3
            }
        }]
    }).to_string();

    // Local build request must block cloud_machine(action="deliver") at the destination gate.
    let local = rig(&[&deliver_call, r#"{"say":"No lancé en la nube."}"#], none());
    local.aether.say("Compila en mi PC").unwrap();
    assert!(local.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", local.events());

    // Question/hedged turn must also block cloud_machine(action="deliver") at the destination gate.
    let question = rig(&[&deliver_call, r#"{"say":"Primero dime dónde."}"#], none());
    question.aether.say("¿Compilo y mergeo en la VM?").unwrap();
    assert!(question.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", question.events());

    // Unambiguous cloud delivery prompt with conditional repair + PC recipient passes the destination gate
    // and never opens the local/cloud destination picker.
    let cloud = rig(&[&deliver_call, r#"{"say":"Entendido."}"#], none());
    cloud.aether.say("Mergea las 3 ramas en main, compila en la VM para Windows y Linux, si hay un error que Claude lo arregle y deja los binarios en mi PC").unwrap();
    assert!(offered(&cloud).is_empty(), "cloud delivery prompt must not open destination picker");
    assert!(!cloud.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", cloud.events());
}
