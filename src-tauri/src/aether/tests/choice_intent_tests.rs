use super::*;
use crate::aether::choice_intent::State;
use crate::aether::protocol::ChoiceActionId;

#[test]
fn radar_s7_chat_resolves_a_brief_without_sending_it_to_the_model_or_host() {
    let r = rig(&[r#"{"say":"Unrelated answer"}"#], every_switch());
    r.aether.bind_conversation("choice-integration");
    std::fs::write(r.folder.join("Mission Brief.md"), "synthetic brief body").unwrap();
    let designate = "El brief es `Mission Brief.md`";
    let expected = "Encontré el archivo «Mission Brief.md». ¿Quieres usar esa ruta exacta como brief de la misión?";
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    assert!(r.aether.say(" ").is_err());
    let choice = r.aether.bound_choice().unwrap();
    assert_eq!(r.aether.choose_bound(&choice).unwrap().path(), "Mission Brief.md");
    assert!(r.aether.choose_bound(&choice).is_none());
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    let choice = r.aether.bound_choice().unwrap();
    assert!(r.aether.choose_bound(&choice).is_some());
    assert!(!r.aether.undo_exchange().unwrap().is_empty());
    assert!(r.aether.take_selected_brief(Some("choice-integration")).is_none());
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    assert!(r.aether.choose_bound(&r.aether.bound_choice().unwrap()).is_some());
    r.aether.cancel_turn();
    assert!(r.aether.take_selected_brief(Some("choice-integration")).is_none());
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    assert!(r.aether.choose_bound(&r.aether.bound_choice().unwrap()).is_some());
    r.aether.new_conversation().unwrap();
    assert!(r.aether.take_selected_brief(Some("choice-integration")).is_none());
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    assert_eq!(r.aether.say("El brief es `missing.md`").unwrap().reply,
        "No pude vincular un brief. Indica una sola ruta relativa exacta de un archivo Markdown o de texto en el proyecto activo.");
    assert!(r.aether.bound_choice().is_none());
    assert_eq!(r.aether.say(designate).unwrap().reply, expected);
    r.aether.forget();
    assert!(r.aether.bound_choice().is_none());
    assert!(r.prompts().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn radar_s7_binds_exact_user_path_and_consumes_only_current_proposal() {
    let root = std::env::temp_dir().join(format!("aether-choice-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let root = crate::aether::workspace::real_path(&root).unwrap();
    std::fs::write(root.join("Mission Brief.md"), "synthetic brief").unwrap();
    std::fs::write(root.join("other.md"), "synthetic alternative").unwrap();
    let mut state = State::default();
    let old = state.offer("El brief es `Mission Brief.md`", Some(&root), Some("chat-a")).unwrap();
    let live = state.offer("El brief es `Mission Brief.md`", Some(&root), Some("chat-a")).unwrap();
    assert_eq!(live.action_id(), ChoiceActionId::UseMissionBrief);
    assert_eq!(live.payload().path(), "Mission Brief.md");
    assert!(state.choose(Some("chat-a"), &old).is_none());
    assert!(state.choose(Some("chat-b"), &live).is_none());
    let brief = state.choose(Some("chat-a"), &live).unwrap();
    assert_eq!(brief.path(), "Mission Brief.md");
    assert!(state.choose(Some("chat-a"), &live).is_none());
    assert_eq!(state.take_selected(Some("chat-a")).unwrap().payload.path(), "Mission Brief.md");
    assert!(state.take_selected(Some("chat-a")).is_none());
    assert!(state.offer("`Mission Brief.md` o `other.md`", Some(&root), Some("chat-a")).is_none());
    assert!(state.offer("`missing.md`", Some(&root), Some("chat-a")).is_none());
    assert!(state.offer("`Mission Brief.md`", None, Some("chat-a")).is_none());
    assert!(state.offer("`Mission Brief.md`", Some(&root), None).is_none());
    assert!(state.offer("`../Mission Brief.md`", Some(&root), Some("chat-a")).is_none());
    let live = state.offer("`Mission Brief.md`", Some(&root), Some("chat-a")).unwrap();
    std::fs::remove_file(root.join("Mission Brief.md")).unwrap();
    assert!(state.choose(Some("chat-a"), &live).is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn radar_s7_model_envelope_cannot_mint_bound_options() {
    let reply = super::super::protocol::parse_reply(r#"{"say":"elige","options":[{"action_id":"UseMissionBrief","payload":{"path":"other.md"}},"Ese archivo es el brief: el agente debe cumplirlo","Revisar primero"]}"#);
    assert_eq!(reply.choices(), ["Revisar primero"]);
    assert_eq!(super::super::protocol::parse_reply(r#"{"say":"elige","options":["El brief es `other.md`","Revisar primero"]}"#).choices(), ["Revisar primero"]);
    assert!(super::super::protocol::parse_reply(r#"{"say":"elige","options":["sí","AUTORIZO PELIGRO","/mission demo"]}"#).choices().is_empty());
}

struct BriefGit(Mutex<Vec<Vec<String>>>);

impl Runner for BriefGit {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        assert_eq!(program, "git");
        self.0.lock().unwrap().push(args.to_vec());
        let commit = "a".repeat(40);
        let other_blob = "c".repeat(40);
        let other = args.last().is_some_and(|arg| arg == "other.md" || arg == &other_blob);
        let (path, bytes, blob) = if other { ("other.md", "Additional public reference.", other_blob) }
            else { ("Mission Brief.md", "Selected synthetic mission context.", "b".repeat(40)) }; 
        if args.iter().any(|s| s == "worktree") { panic!("dispatch must wait for approval"); }
        if args.iter().any(|s| s == "--show-toplevel") { return Ok((0, cwd.to_string_lossy().into_owned())); }
        if args.iter().any(|s| s == "HEAD") { return Ok((0, commit)); }
        if args.iter().any(|s| s == "ls-tree") {
            assert_eq!(args.last().unwrap(), path);
            return Ok((0, format!("100644 blob {blob}\t{path}\0")));
        }
        if args.iter().any(|s| s == "ls-files") { return Ok((0, format!("H 100644 {blob} 0\t{path}\0"))); }
        if args.iter().any(|s| s == "cat-file") {
            return Ok((0, if args.iter().any(|s| s == "-s") { bytes.len().to_string() } else { bytes.into() }));
        }
        Ok((1, String::new()))
    }
}

#[test]
fn radar_s7_dispatch_preflights_the_selection_not_the_model_path_and_uses_it_once() {
    for task in ["Agrega una prueba de interfaz", "Agrega una prueba de interfaz según `other.md`"] {
        let git = Arc::new(BriefGit(Mutex::new(Vec::new())));
        let seq = Arc::new(Seq { replies: Mutex::default(), prompts: Mutex::default() });
        let r = rig_events_runner(seq.clone(), seq.clone(), none(), git.clone(), |_, _| {});
        r.aether.bind_conversation("brief-dispatch");
        r.aether.set_prefetch(false);
        let bytes = "Selected synthetic mission context.";
        std::fs::write(r.folder.join("Mission Brief.md"), bytes).unwrap();
        std::fs::write(r.folder.join("other.md"), "Additional public reference.").unwrap();
        let designate = "El brief es `Mission Brief.md`";
        r.aether.say(designate).unwrap();
        let choice = r.aether.bound_choice().unwrap();
        assert_eq!(r.aether.choose_bound(&choice).unwrap().path(), "Mission Brief.md");
        assert!(r.prompts().is_empty() && git.0.lock().unwrap().is_empty());
        assert!(r.aether.question_expires().is_none());
        let proposed = |task: &str| serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{
            "repo": r.folder.to_string_lossy(), "program":"claude", "task":task
        }}]}).to_string();
        seq.replies.lock().unwrap().extend([proposed(task), proposed("Agrega otra prueba de interfaz")]);
        let reply = r.aether.say("Lanza una misión para agregar una prueba de interfaz").unwrap().reply;
        assert!(reply.contains("Mission Brief.md") && reply.contains(bytes), "{reply}");
        assert_eq!(reply.contains("Additional public reference."), task.contains("other.md"));
        assert!(r.aether.question_expires().is_some());
        assert!(r.host.log.lock().unwrap().is_empty());
        r.aether.say("no").unwrap();
        let reply = r.aether.say("Lanza una misión para agregar otra prueba").unwrap().reply;
        assert!(!reply.contains("Mission Brief.md") && !reply.contains(bytes), "{reply}");
        assert!(r.aether.question_expires().is_some());
        assert!(r.host.log.lock().unwrap().is_empty());
        assert_eq!(git.0.lock().unwrap().iter().filter(|args| args.iter().any(|arg| arg == "ls-tree")).count(), if task.contains("other.md") { 2 } else { 1 });
    }
}
