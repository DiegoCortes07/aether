//! The model, effort and profile of a new agent (odd/tasks/aether-agent-control.md, T3; S1-S3).
use super::*;
use aether_run::agent::LaunchMode::{Swarm, Ultracode};

fn ok(program: &str, model: &str, effort: &str, profile: &str) -> LaunchOptions { launch::validate(program, model, effort, profile).unwrap() }
fn refused(program: &str, model: &str, effort: &str, profile: &str) -> String { launch::validate(program, model, effort, profile).unwrap_err() }

#[test]
fn a_choice_is_mapped_to_each_programs_catalog_and_spelled_as_the_catalog_does() {
    let o = ok("claude", "opus", "HIGH", "");
    assert_eq!((o.model.as_deref(), o.effort.as_deref(), o.profile), (Some("claude-opus-5-6"), Some("high"), None), "an alias becomes the full name");
    assert_eq!(ok("claude", "Claude-Sonnet-5-5", "", "").model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(ok("codex", "gpt-6-astra", "ultra", "").effort.as_deref(), Some("ultra"));
    assert_eq!(ok("codex", "gpt-6.2-astra", "ultra", "").model.as_deref(), Some("gpt-6.2-astra"), "Astra 6.2 takes the exact Codex id and ultra");
    assert_eq!(ok("codex", "GPT-6.2-Sol", "max", "").model.as_deref(), Some("gpt-6.2-sol"), "Sol 6.2 is spelled as the catalog does");
    assert_eq!(ok("codex", "6.2-astra", "", "").model.as_deref(), Some("gpt-6.2-astra"), "one name that contains the word is that model");
    assert_eq!(ok("codex", "default", "", ""), LaunchOptions::default(), "Codex's own default is no -m at all");
    assert_eq!(ok("agy", "gemini-4-hydrogen-high", "", "").model.as_deref(), Some("gemini-4-hydrogen-high"));
    assert_eq!(ok("opencode", "anthropic/claude-opus-5-5", "", "").model.as_deref(), Some("anthropic/claude-opus-5-5"), "no catalog: any safe name");
    let g = ok("gentle-shell", "claude-bridge/claude-opus-5-6", "medium", "work");
    assert_eq!((g.model.as_deref(), g.effort.as_deref(), g.profile.as_deref()), (Some("claude-bridge/claude-opus-5-6"), Some("medium"), Some("work")));
    assert_eq!(ok("claude", "", "", ""), LaunchOptions::default(), "no choice, no options");
}

#[test]
fn discovered_efforts_beyond_a_fixed_list_are_launchable_for_each_program() {
    use crate::assistant::discovery::{inject, Found, Source};
    let found = |id: &str, efforts: &[&str], default: Option<&str>| Found {
        id: id.into(), display: None,
        efforts: Some(efforts.iter().map(|e| (*e).to_owned()).collect()),
        default_effort: default.map(str::to_owned),
    };
    let _codex = inject(Source::Codex, vec![found("gpt-6.3-astra", &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"], Some("medium"))]);
    let codex = ok("codex", "gpt-6.3-astra", "persistent", "");
    assert_eq!((codex.model.as_deref(), codex.effort.as_deref()), (Some("gpt-6.3-astra"), Some("persistent")));
    assert_eq!(ok("codex", "gpt-6.3-astra", "PERSISTENT", "").effort.as_deref(), Some("persistent"));
    assert!(refused("codex", "gpt-6.3-astra", "extreme", "").contains("persistent"), "the refusal names the discovered levels");
    let _claude = inject(Source::Claude, vec![found("claude-opus-5-5", &["low", "high", "persistent"], None)]);
    assert_eq!(ok("claude", "claude-opus-5-5", "persistent", "").effort.as_deref(), Some("persistent"));
    let _agy = inject(Source::Agy, vec![
        Found { display: Some("Gemini 5 Xenon (Low)".into()), ..found("gemini-5-xenon-low", &[], None) },
        Found { display: Some("Gemini 5 Xenon (Persistent)".into()), ..found("gemini-5-xenon-persistent", &[], None) },
    ]);
    assert_eq!(crate::assistant::models::with_effort("agy", "gemini-5-xenon-low", "persistent"), Some("gemini-5-xenon-persistent"));
    let _gentle = inject(Source::GentleShell, vec![
        Found { efforts: Some(vec!["off".into()]), ..found("antigravity/gemini-4-carbon", &[], None) },
    ]);
    assert_eq!(ok("gentle-shell", "antigravity/gemini-4-carbon", "off", "").effort.as_deref(), Some("off"));
    assert!(refused("gentle-shell", "antigravity/gemini-4-carbon", "high", "").contains("off"));
}

#[test]
fn ultracode_is_an_effort_of_a_claude_code_launch_and_of_nothing_else() {
    use crate::assistant::models;
    let o = ok("claude", "opus", "Ultracode", "");
    assert_eq!((o.model.as_deref(), o.effort.as_deref()), (Some("claude-opus-5-6"), Some("ultracode")));
    assert_eq!(ok("claude", "", "ultracode", "").effort.as_deref(), Some("ultracode"), "Claude Code's own default model");
    assert_eq!(launch::efforts_for("claude", "claude-opus-5-6"), ["low", "medium", "high", "xhigh", "max", "ultracode"]);
    // A model without xhigh cannot run it, and the refusal does not offer it.
    let m = refused("claude", "claude-opus-4-6", "ultracode", "");
    assert!(m.ends_with("Esfuerzos válidos: low, medium, high, max."), "{m}");
    // No other program has it.
    assert_eq!(launch::efforts_for("openai", "gpt-6.2-astra"), models::efforts_for("openai", "gpt-6.2-astra"));
    for (program, model) in [("codex", "gpt-6.2-astra"), ("agy", "gemini-4-neon-high"), ("opencode", "anthropic/claude-opus-5-5"), ("gentle-shell", "claude-bridge/claude-opus-5-6")] {
        refused(program, model, "ultracode", "");
    }
    // The chat's own engines send their effort to the provider, which knows no such level.
    for engine in ["claude", "anthropic-api"] {
        for model in models::names(engine) { assert_eq!(models::find_effort(engine, model, "ultracode"), None, "{engine} {model}"); }
    }
}

#[test]
fn a_picker_mode_preserves_the_selected_level_and_stays_with_its_agent() {
    for model in crate::assistant::models::names("agy") {
        let swarm = launch::validate_with_mode("agy", model, "", "", Some(Swarm)).unwrap();
        assert_eq!((swarm.model.as_deref(), swarm.effort.as_deref(), swarm.mode), (Some(model), None, Some(Swarm)));
        assert!(launch::describe(&swarm).ends_with("modo /swarm"));
    }
    for level in ["", "low", "medium", "high", "xhigh", "max"] {
        let options = launch::validate_with_mode("claude", "opus", level, "", Some(Ultracode)).unwrap();
        assert_eq!((options.effort.as_deref(), options.mode), ((!level.is_empty()).then_some(level), Some(Ultracode)));
        let lines = launch::card_lines(&options, "Claude Code", "", None, false);
        assert!(lines.iter().any(|s| s == "Modo: /ultracode"));
        if !level.is_empty() { assert!(lines.contains(&format!("Esfuerzo: {level}"))); }
    }
    assert!(launch::validate_with_mode("claude", "claude-opus-4-6", "low", "", Some(Ultracode)).unwrap_err().contains("xhigh"));
    assert!(launch::validate_with_mode("claude", "", "low", "", Some(Ultracode)).is_err());
    assert!(launch::validate_with_mode("agy", "gemini-4-neon-high", "low", "", Some(Swarm)).is_err());
    for (program, mode) in [("codex", Swarm), ("claude", Swarm), ("agy", Ultracode), ("gentle-shell", Ultracode)] {
        assert!(launch::validate_with_mode(program, "", "", "", Some(mode)).is_err());
    }
}

#[test]
fn a_launch_mode_is_bound_to_the_approved_proposal_and_cannot_come_from_json() {
    let parsed: LaunchOptions = serde_json::from_value(serde_json::json!({"mode":"ultracode", "effort":"low"})).unwrap();
    assert_eq!(parsed.mode, None);
    let w = world();
    let reg = Registry::new();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("spawned-before", &project));
    let raw = RawProposal {
        launch: LaunchOptions { mode: Some(Ultracode), model: Some("opus".into()), ..parsed },
        ..raw("term_spawn", &project, "claude")
    };
    let issued = reg.issue(&raw, &w, std::slice::from_ref(&project), NOW).unwrap();
    assert_eq!(issued.proposal.launch.mode, Some(Ultracode));
    assert!(issued.target_label.contains("esfuerzo low, modo /ultracode"));
    let mut changed = issued.proposal;
    changed.launch.mode = None;
    assert_eq!(reg.execute(&issued.token, &changed, &w, Some(&memory()), NOW + 1).unwrap_err().code, "action_tampered");
    assert!(w.log().is_empty());
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn a_choice_the_program_cannot_take_is_refused_naming_the_valid_ones() {
    let m = refused("claude", "zzz-model", "", "");
    assert!(m.contains("zzz-model") && m.contains("claude-opus-5-5") && m.contains("claude-sonnet-5-5"), "{m}");
    let m = refused("codex", "gemini-4-hydrogen-high", "", "");
    assert!(m.contains("gpt-6-astra"), "{m}");
    let m = refused("codex", "astra", "", "");
    assert!(m.contains("ambiguo") && m.contains("gpt-6.2-astra") && m.contains("gpt-6-astra"), "two Astra generations are listed, not guessed: {m}");
    let m = refused("agy", "hydrogen", "", "");
    assert!(m.contains("gemini-4-hydrogen-low") && m.contains("gemini-4-hydrogen-xhigh") && m.contains("ambiguo"), "several matches are listed, not guessed: {m}");
    let m = refused("claude", "opus", "ultra", "");
    assert!(m.contains("low, medium, high, xhigh, max"), "{m}");
    let m = refused("agy", "gemini-4-hydrogen-low", "high", "");
    assert!(m.contains("dentro del id del modelo"), "agy has no separate effort: {m}");
    assert!(refused("opencode", "x", "high", "").contains("OpenCode"), "OpenCode has no effort flag");
    assert!(refused("opencode", "--evil", "", "").contains("no es un nombre de modelo válido"));
    assert!(refused("claude", "", "", "work").contains("solo existen en Gentle Shell"));
    assert!(refused("gentle-shell", "", "", "a b").contains("no es válido"));
    assert!(refused("shell", "opus", "", "").contains("no permite elegir"));
}

#[test]
fn a_chosen_model_picks_its_program_when_none_was_named() {
    assert_eq!(launch::program_for_model("opus").unwrap(), ("claude", "claude-opus-5-6"));
    assert_eq!(launch::program_for_model("gpt-6-astra").unwrap(), ("codex", "gpt-6-astra"));
    assert_eq!(launch::program_for_model("gpt-6.2-astra").unwrap(), ("codex", "gpt-6.2-astra"));
    assert_eq!(launch::program_for_model("gpt-6.2-sol").unwrap(), ("codex", "gpt-6.2-sol"));
    assert_eq!(launch::program_for_model("gemini-4-hydrogen-high").unwrap(), ("agy", "gemini-4-hydrogen-high"));
    assert!(launch::program_for_model("zzz").unwrap_err().contains("claude-opus-5-6"));
}

#[test]
fn a_spawn_with_a_choice_goes_through_spawn_launch_and_the_card_carries_it() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("spawned-before", &project));
    let chosen = RawProposal { launch: LaunchOptions { model: Some("opus".into()), effort: Some("high".into()), profile: None, ..Default::default() }, ..raw("term_spawn", &project, "claude") };
    let issued = reg.issue(&chosen, &w, &[project.clone()], NOW).unwrap();
    assert_eq!(issued.proposal.launch.model.as_deref(), Some("claude-opus-5-6"), "validated and canonical in what the user sees");
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert_eq!(w.log(), vec![format!("spawn_launch claude {project} Asistente Some(\"claude-opus-5-6\")/Some(\"high\")/None")]);
    assert!(mem.audit_list(5)[0].payload.contains("claude-opus-5-6"), "the audit row says which model");
    // A bad choice is refused at the proposal, before any token exists.
    let bad = RawProposal { launch: LaunchOptions { model: Some("zzz".into()), ..Default::default() }, ..raw("term_spawn", &project, "claude") };
    assert_eq!(reg.issue(&bad, &w, &[project.clone()], NOW).unwrap_err().code, "action_invalid");
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn a_spawn_without_a_choice_still_calls_plain_spawn() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("spawned-before", &project));
    let issued = reg.issue(&raw("term_spawn", &project, "claude"), &w, &[project.clone()], NOW).unwrap();
    assert!(issued.proposal.launch.is_empty());
    assert!(!serde_json::to_string(&issued.proposal).unwrap().contains("launch"), "an ordinary proposal serializes as it always did");
    reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!(w.log(), vec![format!("spawn claude {project} Asistente")]);
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn every_spawn_error_says_the_cause_and_what_to_do() {
    let say = |program: &str, code: &str| launch::spawn_error(program, &TermError::new(code, "interno"));
    let m = say("claude", "host_outdated");
    assert!(m.contains("versión anterior") && m.contains("Ciérralo"), "{m}");
    let m = launch::spawn_error("gentle-shell", &TermError::host_stale());
    assert!(m.contains("no confirma compatibilidad") && m.contains("Se conservaron") && !m.contains("Cierra esas terminales"), "{m}");
    // A busy host of an older protocol: how many terminals hold it, where they are, and what frees it, said once.
    let m = launch::spawn_error("gentle-shell", &TermError::host_protocol_mismatch(1, 2, Some(4)));
    assert!(m.contains("protocolo v1, esperado v2") && m.contains("4 terminales activas") && m.contains("lista de terminales"), "{m}");
    assert!(m.contains("Cuando terminen o las cierres") && !m.contains("activa(s)") && !m.contains("Ciérralo cuando termines"), "{m}");
    let m = say("codex", "launch_unsupported");
    assert!(m.contains("Codex") && m.contains("sin esa opción"), "{m}");
    assert!(say("claude", "bad_launch").contains("no es válido"));
    assert!(say("gentle-shell", "unknown_profile").contains("perfil"));
    let m = say("claude", "program_missing");
    let (claude, agy, gentle) = if cfg!(windows) { ("claude.exe", "agy.exe", "gentle-shell.cmd") } else { ("claude", "agy", "~/.local/bin") };
    assert!(m.contains(claude) && m.contains("PATH"), "names the executable it looked for: {m}");
    assert!(say("agy", "program_missing").contains(agy));
    assert!(say("gentle-shell", "program_missing").contains(gentle));
    assert!(say("claude", "unavailable").contains("host de terminales"));
    assert!(say("claude", "no_host").contains("host de terminales"));
    let other = say("claude", "spawn_failed");
    assert!(other.contains("No se pudo iniciar") && other.contains("spawn_failed"), "an unmapped code still says what failed: {other}");
}

#[test]
fn host_adaptations_are_said_before_choosing_and_keep_the_model_and_effort() {
    use crate::terminal::protocol::LaunchAdaptation;
    let note = launch::adaptation_note(&[LaunchAdaptation::SharedCargoTarget, LaunchAdaptation::MissionWeb]);
    assert!(note.contains("otra compilación") && note.contains("su propio target") && note.contains("política web"), "{note}");
    assert!(note.contains("modelo y el esfuerzo elegidos sí se aplican") && note.contains("no se cerraron"), "{note}");
    let one = launch::adaptation_note(&[LaunchAdaptation::MissionWeb]);
    assert!(one.contains("política web") && !one.contains("Cargo compartido"), "{one}");
    let incompatible = launch::host_incompatibility_note("opencode", &TermError::host_build_mismatch());
    assert!(incompatible.contains("no se cerraron") && incompatible.contains("elegir otro agente"), "{incompatible}");
}

#[test]
fn a_spawn_the_host_refuses_reports_the_cause_not_a_generic_failure() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("spawned-before", &project));
    let chosen = RawProposal { launch: LaunchOptions { model: Some("opus".into()), ..Default::default() }, ..raw("term_spawn", &project, "claude") };
    let issued = reg.issue(&chosen, &w, &[project.clone()], NOW).unwrap();
    *w.spawn_error.lock().unwrap() = Some(TermError::host_outdated());
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "action_failed");
    assert!(err.message.contains("versión anterior"), "{}", err.message);
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn an_unavailable_program_says_which_executable_was_missing_and_what_is_available() {
    let w = world();
    let reg = Registry::new();
    let err = reg.issue(&raw("term_spawn", "C:\\work\\alpha", "codex"), &w, &[], NOW).unwrap_err();
    let codex = if cfg!(windows) { "codex.exe" } else { "codex" };
    assert!(err.message.contains("Codex") && err.message.contains(codex) && err.message.contains("PATH") && err.message.contains("Claude Code"), "{}", err.message);
    let err = reg.issue(&raw("term_spawn", "C:\\work\\alpha", "shell"), &w, &[], NOW).unwrap_err();
    assert!(err.message.contains("solo puede iniciar agentes"), "{}", err.message);
}

#[test]
fn the_executables_named_in_a_refusal_are_the_ones_the_host_looks_for() {
    #[cfg(windows)]
    let named = [("claude", "claude.exe"), ("codex", "codex.exe o codex.cmd"), ("opencode", "opencode.exe u opencode.cmd"), ("agy", "agy.exe o agy.cmd")];
    #[cfg(unix)]
    let named = [("claude", "claude"), ("codex", "codex"), ("opencode", "opencode"), ("agy", "agy")];
    for (program, words) in named {
        assert_eq!(launch::executables(program), words);
        assert!(!crate::terminal::protocol::cli_executables(program).is_empty() && crate::terminal::protocol::cli_executables(program).iter().all(|n| words.contains(n)), "{program}");
    }
    #[cfg(windows)]
    assert!(launch::executables("gentle-shell").starts_with("gentle-shell.cmd"));
    #[cfg(unix)]
    assert_eq!(launch::executables("gentle-shell"), "gentle-shell (en el PATH o en ~/.local/bin)");
    assert_eq!(launch::executables("nope"), "su ejecutable");
    assert!(crate::terminal::protocol::cli_executables("nope").is_empty());
}

/// A host of another build that still runs terminals: it refuses a start that asks for the shared Cargo directory
/// (`host_stale`, or `host_outdated` when `outdated`) and takes any other; `refuse_all` refuses every start.
struct StaleHost { outdated: bool, refuse_all: bool, log: Mutex<Vec<String>> }
impl StaleHost {
    fn new(outdated: bool, refuse_all: bool) -> Self { Self { outdated, refuse_all, log: Mutex::new(vec![]) } }
    fn refusal(&self) -> TermError { if self.outdated { TermError::host_outdated() } else { TermError::host_stale() } }
}
impl Terminals for StaleHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![]) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Ok(()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
        if self.refuse_all { return Err(self.refusal()); }
        Ok("plain-1".into())
    }
    fn spawn_launch(&self, program: &str, cwd: &str, _: &str, o: &LaunchOptions) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("spawn_launch {program} {cwd} {:?} shared={}", o.model, o.shared_cargo_target));
        if o.shared_cargo_target || self.refuse_all { return Err(self.refusal()); }
        Ok("launch-1".into())
    }
}

#[test]
fn a_host_that_refuses_the_shared_cargo_directory_gets_one_retry_without_it() {
    for outdated in [false, true] {
        let host = StaleHost::new(outdated, false);
        let shared = LaunchOptions { shared_cargo_target: true, ..Default::default() };
        assert_eq!(launch::start_noted(&host, "claude", "C:/w", "t", &shared), Ok(("plain-1".to_owned(), true)), "no choice: a plain spawn");
        assert_eq!(host.log.lock().unwrap().clone(), vec!["spawn_launch claude C:/w None shared=true".to_owned(), "spawn claude C:/w".to_owned()]);
        let host = StaleHost::new(outdated, false);
        let chosen = LaunchOptions { model: Some("claude-opus-5-5".into()), shared_cargo_target: true, ..Default::default() };
        assert_eq!(launch::start_noted(&host, "claude", "C:/w", "t", &chosen), Ok(("launch-1".to_owned(), true)), "a choice: the same choice, still launched");
        assert_eq!(host.log.lock().unwrap().clone(), vec![
            "spawn_launch claude C:/w Some(\"claude-opus-5-5\") shared=true".to_owned(),
            "spawn_launch claude C:/w Some(\"claude-opus-5-5\") shared=false".to_owned()]);
        assert_eq!(launch::start(&StaleHost::new(outdated, false), "claude", "C:/w", "t", &shared), Ok("plain-1".to_owned()), "start keeps its signature");
        let current = StaleHost::new(outdated, false);
        assert_eq!(launch::start_noted(&current, "claude", "C:/w", "t", &LaunchOptions::default()), Ok(("plain-1".to_owned(), false)), "nothing degraded");
    }
}

#[test]
fn a_retry_the_host_also_refuses_says_the_hosts_cause_and_alternatives() {
    let host = StaleHost::new(true, true);
    let chosen = LaunchOptions { model: Some("claude-opus-5-5".into()), shared_cargo_target: true, ..Default::default() };
    let why = launch::start_noted(&host, "claude", "C:/w", "t", &chosen).unwrap_err();
    assert_eq!(why, launch::spawn_error("claude", &TermError::host_outdated()));
    assert!(why.contains("Ciérralo") && why.contains("sin elegir modelo") && !why.contains("directorio de Cargo compartido"), "{why}");
    assert_eq!(host.log.lock().unwrap().len(), 2, "one retry, never a loop");
    // Without the shared directory asked for, a refusal is not retried.
    let host = StaleHost::new(false, true);
    let plain = LaunchOptions { model: Some("claude-opus-5-5".into()), ..Default::default() };
    assert_eq!(launch::start_noted(&host, "claude", "C:/w", "t", &plain).unwrap_err(), launch::spawn_error("claude", &TermError::host_stale()));
    assert_eq!(host.log.lock().unwrap().len(), 1);
}
