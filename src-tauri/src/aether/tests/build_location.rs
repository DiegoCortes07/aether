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
