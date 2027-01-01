//! A request that runs out of steps while it still finds something goes on by itself, three stretches at the most.
use super::ask_user::Chat;
use super::*;

const ORDER: &str = "Prepara un resumen del menú nuevo";

fn rig_of(access: crate::aether::HostAccess) -> Rig {
    let provider = Envelope::new(&[]);
    let mut r = rig_with(false, provider.clone());
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = access;
    r.aether.attach();
    r.aether.bind_conversation("tui");
    r.aether.assistant.set_claude(provider);
    r.aether.assistant.set_engine("claude", false, 1).unwrap();
    for n in 1..=2 * crate::aether::MAX_STEPS { std::fs::write(r.folder.join(format!("parte-{n}.md")), format!("TEXTO_{n} de la guía\n")).unwrap(); }
    r
}

fn run(r: &Rig, script: impl Fn(usize, &mut Mcp) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> Arc<Chat> {
    let chat = Chat::new(script);
    let runner = chat.clone();
    r.aether.set_native_runner_for(Arc::new(move |_| Some(runner.clone() as Arc<dyn NativeRunner>)));
    chat
}

fn part(folder: &str, n: usize) -> Value { json!({"folder": folder, "path": format!("parte-{n}.md")}) }
fn out_of_steps() -> Result<NativeAnswer, AssistantError> { Err(AssistantError::new("max_turns", "demasiados pasos")) }

fn progress(r: &Rig) -> Vec<String> {
    r.events().into_iter().filter_map(|e| match e { AetherEvent::Say { text, is_final: false } if text.contains("límite de pasos") => Some(text), _ => None }).collect()
}

#[test]
fn a_request_that_still_finds_something_has_three_stretches_before_it_asks() {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    let folder = r.folder();
    let chat = run(&r, move |turn, mcp| {
        let (text, failed) = mcp.call("read_file", part(&folder, turn));
        assert!(!failed && text.contains(&format!("TEXTO_{turn}")), "{text}");
        out_of_steps()
    });
    let reply = r.aether.say(ORDER).unwrap().reply;
    let turns = chat.turns();
    assert_eq!(turns.len(), 3);
    assert!(turns[2].1.contains("TEXTO_1") && turns[2].1.contains("TEXTO_2"), "each one starts from what the others found: {}", turns[2].1);
    assert_eq!(progress(&r), ["Llegué al límite de pasos de este tramo y sigo (2 de 3).", "Llegué al límite de pasos de este tramo y sigo (3 de 3)."]);
    assert!(reply.starts_with("Llegué al límite de pasos antes de concluir."), "{reply}");
    assert_eq!(reply.matches("¿Quieres que continúe?").count(), 1, "{reply}");
}

#[test]
fn a_later_stretch_gives_the_answer_and_keeps_the_groups_that_were_turned_on() {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    let folder = r.folder();
    let chat = run(&r, move |turn, mcp| {
        if turn == 2 {
            assert!(mcp.names().iter().any(|n| n == "hidden_agents"));
            return answer("La guía tiene una sola parte.");
        }
        assert!(!mcp.call("more_tools", json!({"group": "ocultos"})).1);
        assert!(!mcp.call("read_file", part(&folder, 1)).1);
        out_of_steps()
    });
    assert_eq!(r.aether.say(ORDER).unwrap().reply.lines().next(), Some("La guía tiene una sola parte."));
    assert_eq!(chat.turns().len(), 2);
}

#[test]
fn a_stretch_that_ended_well_goes_on_in_the_same_session_of_the_provider() {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    let folder = r.folder();
    let chat = run(&r, move |turn, mcp| {
        if turn == 2 { return answer("Esto es lo que dicen todas."); }
        let last = (1..=2 * crate::aether::MAX_STEPS).find(|n| mcp.call("read_file", part(&folder, *n)).0.contains("No more tools"));
        assert!(last.is_some(), "the calls of a turn have a limit");
        answer("Leí casi todas las partes.")
    });
    let reply = r.aether.say(ORDER).unwrap().reply;
    assert!(reply.starts_with("Esto es lo que dicen todas.") && !reply.contains("¿Quieres que continúe?"), "{reply}");
    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].0, Some(uuid::Uuid::from_u128(9).to_string()));
    assert!(turns[1].1.contains("Leí casi todas las partes."), "{}", turns[1].1);
}

#[test]
fn a_new_conversation_of_the_provider_reads_again_how_the_project_wants_its_work() {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    crate::aether::dispatch::worktree_tests::git(&r.folder, &["init", "-q"]);
    std::fs::write(r.folder.join("AGENTS.md"), "Usa tabuladores.\n").unwrap();
    let folder = r.folder();
    let chat = run(&r, move |turn, mcp| {
        let (text, failed) = mcp.call("read_file", part(&folder, turn));
        assert!(!failed && text.contains(&format!("TEXTO_{turn}")) && text.contains("From its AGENTS.md") && text.contains("Usa tabuladores."), "{text}");
        let (text, _) = mcp.call("read_file", part(&folder, 10 + turn));
        assert!(text.contains("TEXTO_") && !text.contains("Usa tabuladores."), "once in each: {text}");
        if turn == 2 { answer("El menú tiene dos partes.") } else { out_of_steps() }
    });
    r.aether.say(ORDER).unwrap();
    assert_eq!(chat.turns().len(), 2);
}

#[test]
fn without_anything_new_or_in_the_supervised_chat_the_first_limit_asks() {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    let chat = run(&r, |_, _| out_of_steps());
    r.aether.say(ORDER).unwrap();
    assert_eq!((chat.turns().len(), progress(&r).len()), (1, 0));

    let r = rig_of(crate::aether::HostAccess::Chat);
    let folder = r.folder();
    let chat = run(&r, move |turn, mcp| { mcp.call("read_file", part(&folder, turn)); out_of_steps() });
    let reply = r.aether.say(ORDER).unwrap().reply;
    assert_eq!(chat.turns().len(), 1);
    assert!(reply.contains("¿Quieres que continúe?"), "{reply}");
}


const FIXES_AND_CHECKS: &str = "arregla el login y comprueba que los tests pasen";

/// A rig like the others of this file, whose user lets Aether change things here.
fn fixes(script: impl Fn(usize, &mut Mcp) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> (Rig, Arc<Chat>) {
    let r = rig_of(crate::aether::HostAccess::Interactive);
    r.memory.set_settings(&crate::persistence::AutonomySettings { enabled: true, edits: true, ..Default::default() }, 3).unwrap();
    let chat = run(&r, script);
    (r, chat)
}

/// The host sends the model on with what is left of the request, which is to check: a check runs something.
#[test]
fn the_check_left_after_a_change_can_still_run() {
    let (r, chat) = fixes(|turn, mcp| {
        let (text, failed) = mcp.call("run_operation", json!({"command": format!("echo listo-{turn}")}));
        assert!(!failed && text.contains(&format!("listo-{turn}")), "run {turn} of the model: {text}");
        answer(if turn == 1 { "Cambié el login." } else { "Los tests pasan." })
    });
    let reply = r.aether.say(FIXES_AND_CHECKS).unwrap().reply;
    assert_eq!(chat.turns().len(), 2, "the check was still to do: {reply}");
    assert!(reply.contains("Los tests pasan."), "{reply}");
}

/// «Comprueba que…» is done once a command of the turn did it, whatever tool ran it, and the answer that tells it stays.
#[test]
fn a_check_that_a_command_already_did_is_not_left() {
    let (r, chat) = fixes(|turn, mcp| {
        if turn > 1 { return answer("En este turno no puedo correr los tests."); }
        for command in ["echo cambio", "echo pasan"] {
            let (text, failed) = mcp.call("run_operation", json!({"command": command}));
            assert!(!failed, "{text}");
        }
        answer("Cambié el login y los tests pasan.")
    });
    let reply = r.aether.say(FIXES_AND_CHECKS).unwrap().reply;
    assert_eq!(chat.turns().len(), 1, "it was all done: {reply}");
    assert!(reply.contains("Cambié el login y los tests pasan."), "{reply}");
}
