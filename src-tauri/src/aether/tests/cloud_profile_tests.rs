//! Exercise the real chat, approval and dispatch path with the existing fake terminal host.
use super::*;

fn profile_call(project: &str, action: &str) -> Call {
    Call { tool: "cloud_integration".into(), args: serde_json::json!({"action":action,"folder":project}) }
}

fn opted_in() -> AutonomySettings {
    AutonomySettings { enabled: true, auto_create: true, auto_spawn: true, auto_message: true, ..Default::default() }
}

#[test]
fn creating_a_project_offers_a_draft_without_starting_anything() {
    let b = build(vec![call("create_project", r#"{"name":"notas","git":false}"#)], none());
    let question = b.aether.say("crea notas sin Git").unwrap().reply;
    assert!(!question.contains("cloud.json"));
    let created = b.aether.say("sí").unwrap().reply;
    assert!(created.contains(".aether/cloud.json") && created.contains("agente"), "{created}");
    assert!(b.aether.question_expires().is_none());
    assert!(b.aether.say("no").unwrap().reply.contains("No"));
    assert!(b.host.spawned.lock().unwrap().is_empty());
    assert!(!b.root.join("notas/.aether").exists());
    assert!(b.memory.cloud_projects().unwrap().is_empty());
}

#[test]
fn even_automatic_creation_and_a_yes_to_the_offer_still_need_a_written_launch_approval() {
    let b = build(vec![call("create_project", r#"{"name":"app","git":false}"#), DONE.into()], opted_in());
    let created = b.aether.say("crea app sin git").unwrap().reply;
    assert!(created.contains(".aether/cloud.json"), "{created}");
    let approve = b.aether.say("sí").unwrap().reply;
    assert!(approve.contains(".aether/cloud.json"), "{approve}");
    assert!(b.aether.question_expires().is_some());
    b.aether.say_with("sí", true).unwrap();
    assert!(b.host.spawned.lock().unwrap().is_empty());
    assert!(b.aether.question_expires().is_some());
    let yes = if b.aether.pending.lock().unwrap().as_ref().unwrap().danger().is_empty() { "sí" } else { MAX_PHRASE };
    b.aether.say(yes).unwrap();
    assert_eq!(b.host.spawned.lock().unwrap().len(), 1);
    assert!(wait_for(|| b.host_log().iter().any(|line| line.contains(".aether/cloud.json") && line.contains("github-actions"))));
    assert!(b.memory.cloud_projects().unwrap().is_empty());
    assert!(!b.root.join("app/.aether/cloud.json").exists(), "the agent, not activation, writes the file");
}

#[test]
fn missing_profile_on_activation_offers_an_agent_and_an_intervening_file_stops_dispatch() {
    let b = build(vec![], opted_in());
    let folder = b.project("plain");
    let ToolOutcome::Ask(offer) = b.aether.cloud_tool(&profile_call(&folder, "enable"), 8000) else { panic!("expected offer") };
    assert!(offer.contains(".aether/cloud.json") && offer.contains("agente"));
    assert!(b.aether.question_expires().is_none());
    b.aether.say("sí").unwrap();
    let path = b.root.join("plain/.aether/cloud.json");
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "existing invalid profile").unwrap();
    let yes = if b.aether.pending.lock().unwrap().as_ref().unwrap().danger().is_empty() { "sí" } else { MAX_PHRASE };
    b.aether.say(yes).unwrap();
    assert!(b.host.spawned.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "existing invalid profile");
    assert!(matches!(b.aether.cloud_tool(&profile_call(&folder, "draft"), 8000), ToolOutcome::Result(_)));
    assert!(b.aether.question_expires().is_none());
    assert!(b.memory.cloud_projects().unwrap().is_empty());
}

#[test]
fn a_saved_project_card_offers_once_but_status_can_offer_again() {
    let b = build(vec![], none());
    let folder = b.project("previous");
    let card = Call { tool: "project_card".into(), args: serde_json::json!({"path":folder}) };
    b.aether.project_tool(&card, 8000);
    assert!(b.aether.queued_profile_offer().unwrap().contains(".aether/cloud.json"));
    b.aether.say("no").unwrap();
    b.aether.project_tool(&card, 8000);
    assert!(b.aether.queued_profile_offer().is_none());
    assert!(matches!(b.aether.cloud_tool(&profile_call(&folder, "status"), 8000), ToolOutcome::Ask(_)));
    assert!(b.host.spawned.lock().unwrap().is_empty());
}

#[test]
fn draft_never_targets_a_link_an_outside_folder_or_an_extra_tool_argument() {
    let b = build(vec![], none());
    let folder = b.project("local");
    let mut injected = profile_call(&folder, "draft");
    injected.args["task"] = serde_json::json!("do something else");
    assert!(matches!(b.aether.cloud_tool(&injected, 8000), ToolOutcome::Result(_)));
    let outside = b.root.parent().unwrap().to_string_lossy();
    assert!(matches!(b.aether.cloud_tool(&profile_call(&outside, "draft"), 8000), ToolOutcome::Result(_)));
    let parent = b.root.join("local/.aether");
    std::fs::create_dir(&parent).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("missing", parent.join("cloud.json")).unwrap();
    #[cfg(not(unix))]
    std::fs::create_dir(parent.join("cloud.json")).unwrap();
    assert!(matches!(b.aether.cloud_tool(&profile_call(&folder, "draft"), 8000), ToolOutcome::Result(_)));
    assert!(b.aether.question_expires().is_none() && b.host.spawned.lock().unwrap().is_empty());
}

/// Real Git with a GitHub origin; the first call to `gh` is when the user cancels.
struct Cancelling { engine: std::sync::OnceLock<Arc<Aether>>, seen: Mutex<Vec<bool>> }
impl workspace::Runner for Cancelling {
    fn run(&self, program: &str, args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        if args.first().is_some_and(|arg| arg == "remote") { return Ok((0, "https://github.com/DiegoCortes07/aether.git\n".into())); }
        workspace::SystemRunner.run(program, args, cwd)
    }
    fn run_gh(&self, _: &[String], _: &std::path::Path, _: bool) -> Result<(i32, String), String> {
        self.engine.get().unwrap().stop.store(true, Ordering::SeqCst);
        self.seen.lock().unwrap().push(crate::tool_time::cancelled());
        Err("stopped".into())
    }
}

#[test]
fn cancelling_the_turn_reaches_the_commands_of_a_confirmed_remote_operation() {
    let b = build(vec![], none());
    let runner = Arc::new(Cancelling { engine: Default::default(), seen: Mutex::default() });
    let aether = Aether::with(b.aether.assistant.clone(), Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_: &AetherEvent| {}), runner.clone(), Duration::from_millis(1500));
    assert!(runner.engine.set(aether.clone()).is_ok());
    let folder = b.project("app");
    assert!(std::process::Command::new("git").args(["-C", &folder, "init", "-q"]).status().unwrap().success());
    b.memory.cloud_enable_for_test(std::path::Path::new(&folder));
    let request = serde_json::from_value(serde_json::json!({"action":"refresh","folder":folder})).unwrap();
    let plan = aether.cloud_plan(request).unwrap();
    assert!(aether.execute_cloud(&plan, &b.memory).is_err());
    assert_eq!(*runner.seen.lock().unwrap(), [true]);
    assert!(b.memory.cloud_projects().unwrap().remove(0).pending.is_none(), "the reservation is released");
}
