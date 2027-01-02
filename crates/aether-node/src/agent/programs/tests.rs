use super::*;
use crate::agent::{AgentPolicy, ProjectPolicy, MAX_LOG_BYTES};
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt};

const OPENCODE_ID: &str = "ses_0123456789abcdef0123456789abcdef";

fn program() -> AgentProgram {
    AgentProgram { path: "/usr/local/bin/agent".into(), home: None, version: None, model: "model-1".into(), session_alias: "work".into() }
}

fn spec(profile: &str) -> AgentSpec {
    AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40),
        "lab", profile, "Fix \"it\"", 9_000_000).unwrap()
}

fn policy(agents: &[&str]) -> AgentPolicy {
    AgentPolicy {
        version: 1, machine: "lab".into(), session_alias: String::new(), codex_version: String::new(), codex_path: PathBuf::new(),
        codex_home: None, model: String::new(), agents: agents.iter().map(|name| ((*name).to_owned(), program())).collect(),
        network: true, spending: false, terminal: false,
        projects: BTreeMap::from([("a".repeat(64), ProjectPolicy { source_bare: "/srv/project.git".into(), allow_import: false })]),
    }
}

pub(super) fn scratch(name: &str) -> PathBuf { scratch_in(&std::env::temp_dir(), name) }

fn scratch_in(parent: &Path, name: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = parent.join(format!("aether-programs-{name}-{}-{nonce}", std::process::id()));
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

pub(super) fn log(folder: &Path, events: &[Value]) -> PathBuf {
    let path = folder.join("agent.log");
    let text: String = events.iter().map(|event| format!("{event}\n")).collect();
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    path
}

#[test]
fn a_policy_can_allow_several_agents_with_or_without_codex() {
    let several = policy(&["claude", "agy", "gentle-shell"]);
    assert!(several.validate().is_ok());
    assert_eq!(several.programs().map(|(name, _)| name).collect::<Vec<_>>(), ["claude", "agy", "gentle-shell"]);
    assert!(several.program("codex").is_none());

    assert!(policy(&[]).validate().is_err(), "an agent account without agents");
    assert!(policy(&["gemini"]).validate().is_err(), "an unknown agent");

    // The first format keeps its exact bytes: the runs saved with it stay bound to the same policy.
    let first = r#"{"version":1,"machine":"lab","sessionAlias":"work","codexVersion":"codex-cli 1.2.3","codexPath":"/usr/bin/codex","codexHome":null,"model":"gpt","network":true,"spending":false,"projects":{}}"#;
    let mut first: AgentPolicy = serde_json::from_str(first).unwrap();
    assert!(!serde_json::to_string(&first).unwrap().contains("agents"));
    first.projects = policy(&["claude"]).projects;
    assert!(first.validate().is_ok());
    assert_eq!(first.program("codex").unwrap().version.as_deref(), Some("codex-cli 1.2.3"));
    first.agents.insert("claude".into(), program());
    assert!(first.validate().is_ok());
    first.agents.insert("codex".into(), program());
    assert!(first.validate().is_err(), "codex described twice");
    first.agents.remove("codex");
    first.codex_version.clear();
    assert!(first.validate().is_err(), "codex described by halves");
}

#[test]
fn an_agent_needs_a_safe_path_model_and_label() {
    for change in [
        |p: &mut AgentProgram| p.path = "agent".into(), |p: &mut AgentProgram| p.home = Some("home".into()),
        |p: &mut AgentProgram| p.model.clear(), |p: &mut AgentProgram| p.model = "--dangerously-skip-permissions".into(),
        |p: &mut AgentProgram| p.session_alias = "../other".into(), |p: &mut AgentProgram| p.version = Some(String::new()),
    ] {
        let mut changed = program();
        change(&mut changed);
        assert!(changed.validate("claude").is_err(), "{changed:?}");
    }
    let mut own_folder = program();
    own_folder.home = Some("/srv/login".into());
    assert!(own_folder.validate("claude").is_ok());
    assert!(own_folder.validate("agy").is_err(), "Antigravity has no option for another folder");
    let mut opencode = program();
    assert!(opencode.validate(PROFILE_OPENCODE).is_err(), "OpenCode needs a provider/model id");
    opencode.model = "openai/gpt-5.1".into();
    assert!(opencode.validate(PROFILE_OPENCODE).is_ok());
    for model in ["gpt-5.1", "openai/", "openai/gpt/latest", "openai/$(cmd)"] {
        opencode.model = model.into();
        assert!(opencode.validate(PROFILE_OPENCODE).is_err(), "{model}");
    }
}

#[test]
fn every_agent_starts_without_a_screen_with_fixed_flags_and_reads_only_the_summary() {
    let state = scratch("flags");
    let folder = scratch_in(&state, "checkout");
    let line = |profile: &str| {
        let command = command(&spec(profile), &program(), &state, &folder).unwrap();
        let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
        (command.get_program().to_string_lossy().into_owned(), args)
    };
    let (codex, args) = line("codex");
    assert_eq!((codex.as_str(), args.join(" ").as_str()), ("/usr/local/bin/agent", "exec --json --sandbox workspace-write --model model-1 -"));

    let (claude, args) = line("claude");
    assert_eq!(claude, "/usr/local/bin/agent");
    assert!(!args.iter().any(|a| a == "--no-session-persistence"));
    let settings: Value = serde_json::from_str(&args[args.iter().position(|a| a == "--settings").unwrap() + 1]).unwrap();
    assert_eq!(settings["sandbox"], json!({"enabled":true,"failIfUnavailable":true,"autoAllowBashIfSandboxed":true,"allowUnsandboxedCommands":false}));

    if Path::new(BWRAP).is_file() {
        for profile in ["agy", "gentle-shell"] {
            let (outer, args) = line(profile);
            assert_eq!(outer, BWRAP, "{profile}");
            assert!(args.iter().any(|a| a == "--new-session"));
            if profile == "gentle-shell" {
                let sessions = state.join("sessions");
                assert!(sessions.is_dir());
                let dir = sessions.to_str().unwrap();
                assert!(args.windows(3).any(|w| w == ["--bind", dir, dir]));
                assert!(args.windows(2).any(|w| w == ["--session-dir", dir]));
                assert!(!args.iter().any(|a| a == "--no-session"));
            }
            assert!(args.iter().any(|arg| arg == "/usr/local/bin/agent"), "{profile}");
        }
    }
    for profile in aether_run::agent::profiles() {
        let args = arguments(&spec(profile), &program(), None, "/sessions").unwrap();
        assert!(!args.iter().any(|arg| arg.contains("dangerously") || arg.contains("resume") || arg.contains("continue")), "{profile}");
        assert!(args.windows(2).any(|pair| pair == ["--model", "model-1"]), "{profile}");
        let sent = String::from_utf8(input(&spec(profile))).unwrap();
        let expected = format!("Fix \"it\"\n\n{BUILD_GUIDANCE}");
        assert!(expected.contains("ya estás en la nube"));
        assert!(expected.contains("compila y ejecuta las pruebas pertinentes"));
        if profile == "agy" {
            assert_eq!(sent.matches('\n').count(), 1);
            assert_eq!(serde_json::from_str::<Value>(&sent).unwrap(), json!({"event":"user","message":{"role":"user","content":expected}}));
        } else { assert_eq!(sent, expected); }
    }
    fs::remove_dir_all(state).unwrap();
}

#[test]
fn every_agent_receives_the_whole_handoff_and_not_its_short_name() {
    let brief = "# Handoff\n\n## objective\n\nArregla \"parse()\"\n\n## conversation\n\nuser: hola\taqui\n";
    for profile in aether_run::agent::profiles() {
        let task = spec(profile).with_handoff(brief).unwrap();
        let sent = String::from_utf8(input(&task)).unwrap();
        let text = if profile == "agy" {
            assert_eq!(sent.matches('\n').count(), 1, "one JSON line");
            serde_json::from_str::<Value>(&sent).unwrap()["message"]["content"].as_str().unwrap().to_owned()
        } else { sent };
        assert_eq!(text, format!("{HANDOFF_LEAD}\n\n{brief}\n\n{BUILD_GUIDANCE}"), "{profile}");
        assert!(text.contains("ya estás en la nube"), "{profile}");
        assert!(text.contains("compila y ejecuta las pruebas pertinentes"), "{profile}");
        assert!(!text.contains("¿Llevo la compilación a la nube?"), "{profile}");
        assert!(!text.contains(&task.summary), "{profile}");
    }
}

#[test]
fn repair_mode_uses_non_interactive_guidance_across_every_agent() {
    let brief = "# Repair\nFix missing cfg(windows) import in src/auth.rs.\n";
    for profile in aether_run::agent::profiles() {
        let repair = spec(profile).with_repair(true);
        let sent = String::from_utf8(input(&repair.clone().with_handoff(brief).unwrap())).unwrap();
        let text = if profile == "agy" {
            assert_eq!(sent.matches('\n').count(), 1, "one JSON line");
            serde_json::from_str::<Value>(&sent).unwrap()["message"]["content"].as_str().unwrap().to_owned()
        } else { sent };
        assert_eq!(text, format!("{HANDOFF_LEAD}\n\n{brief}\n\n{REPAIR_GUIDANCE}"), "{profile}");
        assert!(!text.contains("¿Llevo la compilación a la nube?"), "{profile}");

        let short = String::from_utf8(input(&repair)).unwrap();
        let short_text = if profile == "agy" {
            serde_json::from_str::<Value>(&short).unwrap()["message"]["content"].as_str().unwrap().to_owned()
        } else { short };
        assert_eq!(short_text, format!("{}\n\n{REPAIR_GUIDANCE}", repair.summary), "{profile}");
    }
}

#[test]
fn the_longest_handoff_fits_in_the_input_of_every_agent() {
    let brief = "\"".repeat(aether_run::agent::MAX_HANDOFF_BYTES);
    for profile in aether_run::agent::profiles() {
        for repair in [false, true] {
            let sent = input(&spec(profile).with_handoff(&brief).unwrap().with_repair(repair));
            assert!(sent.len() <= 2 * aether_run::agent::MAX_HANDOFF_BYTES + 8 * 1024, "{profile} repair={repair}: {}", sent.len());
        }
    }
}

#[test]
fn opencode_uses_its_json_cli_protocol_and_never_confuses_session_alias_with_session_id() {
    let config = program();
    let task = spec(PROFILE_OPENCODE);
    let fresh = arguments(&task, &config, None, "").unwrap();
    assert_eq!(fresh, ["run", "--model", "model-1", "--format", "json"]);
    let id = "ses_0123456789abcdef0123456789abcdef";
    let resumed = arguments(&task, &config, Some(id), "").unwrap();
    assert_eq!(resumed, ["--session", id]);
    assert!(arguments(&task, &config, Some("vm"), "").is_err());
}

#[test]
fn per_run_model_and_effort_override_apply_exact_cli_flags_per_agent() {
    let config = program();
    let codex_task = spec(PROFILE_CODEX).with_model("gpt-6.3-astra").unwrap().with_effort("xhigh").unwrap();
    let codex = arguments(&codex_task, &config, None, "").unwrap();
    assert_eq!(codex, ["exec", "--json", "--sandbox", "workspace-write", "--model", "gpt-6.3-astra", "-c", "model_reasoning_effort=xhigh", "-"]);
    let codex_resume = arguments(&codex_task.with_effort("high").unwrap(), &config, Some("01900000-0000-7000-8000-000000000000"), "").unwrap();
    assert!(codex_resume.windows(2).any(|w| w == ["--model", "gpt-6.3-astra"]));
    assert!(codex_resume.windows(2).any(|w| w == ["-c", "model_reasoning_effort=high"]));

    let claude_task = spec(PROFILE_CLAUDE).with_model("claude-opus-5-6").unwrap().with_effort("high").unwrap();
    let claude = arguments(&claude_task, &config, None, "").unwrap();
    assert!(claude.windows(2).any(|w| w == ["--model", "claude-opus-5-6"]));
    assert!(claude.windows(2).any(|w| w == ["--effort", "high"]));

    let mut agy_task = spec(PROFILE_ANTIGRAVITY).with_model("gemini-4-neon-xhigh").unwrap();
    let agy = arguments(&agy_task, &config, None, "").unwrap();
    assert!(agy.windows(2).any(|w| w == ["--model", "gemini-4-neon-xhigh"]));
    agy_task.effort = Some("high".into());
    assert!(arguments(&agy_task, &config, None, "").is_err());

    let mut opencode_task = spec(PROFILE_OPENCODE).with_model("openai/gpt-6.3-astra").unwrap();
    let opencode = arguments(&opencode_task, &config, None, "").unwrap();
    assert_eq!(opencode, ["run", "--model", "openai/gpt-6.3-astra", "--format", "json"]);
    opencode_task.effort = Some("high".into());
    assert!(arguments(&opencode_task, &config, None, "").is_err());

    let gentle_task = spec(PROFILE_GENTLE_SHELL).with_model("claude-bridge/claude-opus-5-6").unwrap().with_effort("medium").unwrap();
    let gentle = arguments(&gentle_task, &config, None, "/sessions").unwrap();
    assert!(gentle.windows(2).any(|w| w == ["--model", "claude-bridge/claude-opus-5-6"]));
    assert!(gentle.windows(2).any(|w| w == ["--thinking", "medium"]));
}

#[test]
fn swarm_applies_only_to_the_approved_agy_task_and_preserves_the_selected_model() {
    let config = program();
    let mut ordinary = spec(PROFILE_ANTIGRAVITY);
    ordinary.summary = "/swarm Fix it".into();
    let disabled = "--disable-slash-commands";
    let plain = arguments(&ordinary, &config, None, "").unwrap();
    assert!(plain.iter().any(|arg| arg == disabled), "the summary cannot enable slash commands");
    for model in ["gemini-4-neon-low", "gemini-4-neon-xhigh", "claude-opus-5-5-high", "gemini-pro-orchestrator-neon"] {
        let task = ordinary.clone().with_model(model).unwrap().with_mode(LaunchMode::Swarm).unwrap();
        let args = arguments(&task, &config, None, "").unwrap();
        assert_eq!(args, ["--input-format", "stream-json", "--output-format", "stream-json",
            "--mode", "auto", "--sandbox", "--no-server", "--model", model]);
        let message = |task: &AgentSpec| {
            let sent = input(task);
            assert_eq!(sent.iter().filter(|&&byte| byte == b'\n').count(), 1);
            let event: Value = serde_json::from_slice(&sent).unwrap();
            assert_eq!(event["event"], "user");
            assert_eq!(event["message"]["role"], "user");
            event["message"]["content"].as_str().unwrap().to_owned()
        };
        assert_eq!(message(&task), format!("/swarm Fix it\n\n{BUILD_GUIDANCE}"));
        let brief = "Fix \"it\"\n/other";
        let with_brief = task.clone().with_handoff(brief).unwrap();
        assert_eq!(message(&with_brief), format!("/swarm {HANDOFF_LEAD}\n\n{brief}\n\n{BUILD_GUIDANCE}"));
        assert!(arguments(&task.with_repair(true), &config, None, "").is_err());
    }
    ordinary.mode = Some(LaunchMode::Ultracode);
    assert!(arguments(&ordinary, &config, None, "").is_err());
}

#[test]
fn claude_ultracode_uses_one_flag_and_scopes_the_level_to_the_child() {
    let config = program();
    for (mode, effort, flag, level) in [
        (None, Some("low"), "low", None),
        (None, Some("ultracode"), "ultracode", None),
        (Some(LaunchMode::Ultracode), None, "ultracode", None),
        (Some(LaunchMode::Ultracode), Some("ultracode"), "ultracode", None),
        (Some(LaunchMode::Ultracode), Some("medium"), "ultracode", Some("medium")),
        (Some(LaunchMode::Ultracode), Some("max"), "ultracode", Some("max")),
    ] {
        let mut task = spec(PROFILE_CLAUDE).with_model("claude-opus-5-6").unwrap();
        if let Some(mode) = mode { task = task.with_mode(mode).unwrap(); }
        if let Some(effort) = effort { task = task.with_effort(effort).unwrap(); }
        let cmd = command(&task, &config, Path::new("/state"), Path::new("/state/checkout")).unwrap();
        let scoped = cmd.get_envs().find(|(key, _)| *key == "CLAUDE_CODE_EFFORT_LEVEL")
            .and_then(|(_, value)| value).and_then(|v| v.to_str());
        assert_eq!(scoped, level);
        for resume in [None, Some("01940baa-b63a-724a-81a1-3ea5267d0ff0")] {
            let args = arguments(&task, &config, resume, "").unwrap();
            assert_eq!(args.iter().filter(|a| *a == "--effort").count(), 1);
            assert!(args.windows(2).any(|w| w == ["--effort", flag]));
            assert!(args.windows(2).any(|w| w == ["--model", "claude-opus-5-6"]));
        }
        assert_eq!(input(&task), format!("{}\n\n{BUILD_GUIDANCE}", task.summary).into_bytes());
    }
}

#[test]
fn opencode_only_completes_after_a_final_stop_event() {
    let intermediate = format!("{}\n", json!({"type":"step_finish","part":{"reason":"tool-calls"}}));
    let final_stop = format!("{}\n", json!({"type":"step_finish","part":{"reason":"stop"}}));
    assert_eq!(closing_event(PROFILE_OPENCODE, intermediate.as_bytes()), Closing::Other);
    assert_eq!(closing_event(PROFILE_OPENCODE, final_stop.as_bytes()), Closing::Done);
    assert_eq!(closing_event(PROFILE_OPENCODE, format!("{final_stop}{intermediate}").as_bytes()), Closing::Other,
        "a later nonterminal event must not inherit an earlier success");
}

#[test]
fn opencode_only_gets_its_scoped_writable_data_and_state_folders() {
    let root = scratch("opencode-home");
    let home = scratch_in(&root, "home");
    let state = scratch_in(&root, "state");
    let checkout = scratch_in(&state, "checkout");
    let runtime = scratch_in(&root, "runtime");
    prepare_home(&home, PROFILE_OPENCODE, &program(), false).unwrap();
    let args = contained(PROFILE_OPENCODE, &home, &state, &checkout, &runtime, None, None, false, &directory).unwrap();
    for folder in [".local/share/opencode", ".local/state/opencode"] {
        let path = home.join(folder);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(args.windows(3).any(|a| a[0] == "--bind" && Path::new(&a[1]) == path && a[2] == a[1]));
    }
    assert!(!args.iter().any(|arg| arg.contains(".opencode")), "installed binaries stay read-only");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_containment_hides_the_node_and_opens_only_the_checkout_and_the_login() {
    let args = contained(PROFILE_CODEX, Path::new("/home/a"), Path::new("/home/a/.local/state/aether-node-agent"),
        Path::new("/home/a/.local/state/aether-node-agent/runs/r/1/checkout"), Path::new("/run/user/7"),
        None, None, false, &|path| Ok(!path.ends_with(".codex"))).unwrap().join(" ");
    for hidden in ["/home/a/.local/state/aether-node-agent", "/home/a/.config/aether-node-agent", "/home/a/.ssh", "/run/user/7"] {
        assert!(args.contains(&format!("--tmpfs {hidden}")), "{hidden}");
    }
    assert!(args.contains("--ro-bind / /"));
    assert!(args.contains("--bind /home/a/.gemini /home/a/.gemini") && !args.contains(".codex"), "only folders that exist");
    // The checkout is inside the hidden state, so it has to be mounted after it.
    let (state, checkout) = (args.find("--tmpfs /home/a/.local/state").unwrap(), args.find("--bind /home/a/.local/state").unwrap());
    assert!(state < checkout);
    assert!(args.ends_with("--chdir /home/a/.local/state/aether-node-agent/runs/r/1/checkout --"));
}

#[test]
fn fresh_profile_folders_are_private_and_only_writable_where_allowed() {
    let root = scratch_in(std::env::current_exe().unwrap().parent().unwrap(), "fresh");
    let home = scratch_in(&root, "home");
    let runtime = scratch_in(&root, "runtime");
    let state = home.join(".local/state/aether-node-agent");
    let checkout = state.join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    let cache = home.join(".cache");
    let config = program();
    prepare_home(&home, PROFILE_CODEX, &config, true).unwrap();
    assert!(cache.is_dir());
    assert!(!home.join(".pi").exists() && !home.join(".gentle-shell").exists());
    fs::write(cache.join("keep"), b"original").unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..2 {
        prepare_home(&home, PROFILE_GENTLE_SHELL, &config, false).unwrap();
    }
    assert_eq!(fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(fs::read(cache.join("keep")).unwrap(), b"original");
    let args = contained(PROFILE_GENTLE_SHELL, &home, &state, &checkout, &runtime, None, None, false, &directory).unwrap();
    for folder in [".pi", ".gentle-shell", ".local/share/gentle-shell"] {
        let path = home.join(folder);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(args.windows(3).any(|a| a[0] == "--bind" && Path::new(&a[1]) == path && a[2] == a[1]));
    }
    assert!(!home.join(".gemini").exists() && !home.join(".claude").exists() && !home.join(".codex").exists());
    assert!(!args.windows(2).any(|a| a[0] == "--bind" && Path::new(&a[1]) == home));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn fresh_profile_folders_do_not_follow_links_or_replace_custom_homes() {
    let root = scratch("linked-home");
    let other = scratch_in(&root, "elsewhere");
    let home = scratch_in(&root, "home");
    let custom = AgentProgram { home: Some(other.clone()), ..program() };
    prepare_home(&home, PROFILE_GENTLE_SHELL, &custom, false).unwrap();
    assert!(!home.join(".gentle-shell").exists() && !home.join(".pi").exists());
    let local = home.join(".local");
    fs::create_dir_all(&local).unwrap();
    std::os::unix::fs::symlink(&other, local.join("share")).unwrap();
    assert_eq!(prepare_home(&home, PROFILE_GENTLE_SHELL, &program(), false).unwrap_err(), UNSAFE_MOUNT);
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn fresh_profile_folders_reject_unsafe_parents_before_making_changes() {
    let home = scratch("unsafe-home");
    let local = home.join(".local");
    fs::create_dir(&local).unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o777)).unwrap();
    let prepare = || prepare_home(&home, PROFILE_GENTLE_SHELL, &program(), false);
    assert_eq!(prepare().unwrap_err(), UNSAFE_MOUNT);
    assert!(!home.join(".cache").exists() && !home.join(".pi").exists());
    fs::set_permissions(&local, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(local.join("share"), b"keep").unwrap();
    assert_eq!(prepare().unwrap_err(), UNSAFE_MOUNT);
    assert_eq!(fs::read(local.join("share")).unwrap(), b"keep");
    assert!(!home.join(".gentle-shell").exists());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn fresh_profile_folders_allow_agent_bootstrap_but_not_writes_to_parents() {
    if !Command::new(BWRAP).args(["--unshare-pid", "--ro-bind", "/", "/", "--", "/bin/true"])
        .status().is_ok_and(|s| s.success()) {
        eprintln!("bubblewrap unavailable: cannot exercise first launch");
        return;
    }
    let home = scratch_in(std::env::current_exe().unwrap().parent().unwrap(), "first-launch");
    let state = scratch_in(&home, "state");
    let checkout = scratch_in(&state, "checkout");
    let runtime = scratch_in(&home, "runtime");
    prepare_home(&home, PROFILE_GENTLE_SHELL, &program(), false).unwrap();
    let args = contained(PROFILE_GENTLE_SHELL, &home, &state, &checkout, &runtime, None, None, false, &directory).unwrap();
    let script = r#"set -e
        mkdir "$1/.gentle-shell/agent" "$1/.pi/gentle-ai" "$1/.local/share/gentle-shell/data" "$1/.cache/work"
        for p in "$1" "$1/.local" "$1/.local/share"; do
            if mkdir "$p/unexpected" 2>/dev/null; then exit 1; fi
        done"#;
    let output = Command::new(BWRAP).args(args).args(["/bin/sh", "-c", script, "sh"]).arg(&home).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty() && output.stderr.is_empty(), "{output:?}");
    assert!(home.join(".gentle-shell/agent").is_dir());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_contained_process_writes_in_the_checkout_and_reaches_nothing_of_the_node() {
    // The shared temporary folder stays writable, so the account of this test lives beside the test program instead.
    let root = scratch_in(std::env::current_exe().unwrap().parent().unwrap(), "contained");
    let (home, runtime) = (root.join("home"), root.join("runtime"));
    let state = home.join(".local/state/aether-node-agent");
    let checkout = state.join("runs/r/1/checkout");
    for folder in [&checkout, &home.join(".config/aether-node-agent"), &home.join(".ssh"), &home.join(".gemini"), &runtime] { fs::create_dir_all(folder).unwrap(); }
    for secret in [home.join(".config/aether-node-agent/policy.json"), home.join(".ssh/authorized_keys"), state.join("other"), runtime.join("bus")] { fs::write(secret, "secret").unwrap(); }
    let script = r#"cd "$1" && echo ok > made; echo ok > "$2/.gemini/login"; echo no > "$2/.bashrc"; echo no > /usr/bin/x
        for hidden in "$2/.config/aether-node-agent/policy.json" "$2/.ssh/authorized_keys" "$2/.local/state/aether-node-agent/other" "$3/bus"; do [ -e "$hidden" ] && echo "$hidden" >> "$1/seen"; done; true"#;
    let output = Command::new(BWRAP).args(contained(PROFILE_CODEX, &home, &state, &checkout, &runtime, None, None, false, &directory).unwrap())
        .args(["/bin/sh", "-c", script, "sh"]).args([&checkout, &home, &runtime]).output();
    match output {
        Ok(output) if output.status.success() => {
            assert_eq!(fs::read_to_string(checkout.join("made")).unwrap(), "ok\n");
            assert!(home.join(".gemini/login").exists(), "the login of the agent can be renewed");
            assert!(!home.join(".bashrc").exists() && !checkout.join("seen").exists());
        }
        // Some machines forbid user namespaces; there the agent does not start either.
        other => eprintln!("containment not tried here: {other:?}"),
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn terminals_resume_only_the_given_id_inside_a_private_pid_namespace() {
    let state = scratch("tty");
    let checkout = scratch_in(&state, "checkout");
    let sessions = scratch_in(&state, "login");
    fs::create_dir(state.join("sessions")).unwrap();
    fs::set_permissions(state.join("sessions"), fs::Permissions::from_mode(0o700)).unwrap();
    let id = "01940baa-b63a-724a-81a1-3ea5267d0ff0";
    for (profile, flags, model) in [
        ("codex", format!("resume {id} --sandbox workspace-write --ask-for-approval on-request"), "model-1"),
        ("claude", format!("--resume {id} --permission-mode acceptEdits --strict-mcp-config --settings {CLAUDE_SETTINGS}"), "model-1"),
        ("agy", format!("--conversation {id} --mode auto --sandbox"), "model-1"),
        (PROFILE_OPENCODE, format!("--session {OPENCODE_ID}"), "openai/gpt-test"),
        ("gentle-shell", format!("--isolated -- --session-dir {}/sessions --session {id} --no-mcp", state.display()), "model-1"),
    ] {
        let config = AgentProgram { model: model.into(), ..program() };
        let session = if profile == PROFILE_OPENCODE { OPENCODE_ID } else { id };
        let build = |id: &str| interactive(&spec(profile), &config, &state, &checkout, id);
        assert!(build("--help").is_err());
        if !Path::new(BWRAP).is_file() {
            assert!(build(session).is_err());
            continue;
        }
        let cmd = build(session).unwrap();
        assert_eq!(cmd.get_program(), BWRAP);
        let args = cmd.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>().join(" ");
        assert!(args.contains("--unshare-pid") && args.contains("--proc /proc") && !args.contains("--new-session"));
        let expected = if profile == PROFILE_OPENCODE { format!("-- /usr/local/bin/agent {flags}") }
            else { format!("-- /usr/local/bin/agent {flags} --model model-1") };
        assert!(args.ends_with(&expected), "{args}");
        let unsafe_home = AgentProgram { home: Some(sessions.clone()), ..config };
        assert!(interactive(&spec(profile), &unsafe_home, &state, &checkout, session).is_err());
    }
    fs::remove_dir_all(state).unwrap();
}

#[test]
fn unattended_codex_can_recover_from_a_full_file_without_extending_it() {
    codex_at_file_limit(false);
}

#[test]
fn interactive_codex_can_recover_from_a_full_file_without_extending_it() {
    // As for containment itself, execution requires a host permitting user namespaces.
    if !Command::new(BWRAP).args(["--unshare-pid", "--ro-bind", "/", "/", "--", "/bin/true"])
        .status().is_ok_and(|s| s.success()) {
        eprintln!("bubblewrap unavailable: cannot exercise interactive Codex");
        return;
    }
    codex_at_file_limit(true);
}

fn codex_at_file_limit(tty: bool) {
    use std::os::unix::process::CommandExt;

    let state = scratch(if tty { "tty-fsize" } else { "exec-fsize" });
    let checkout = scratch_in(&state, "checkout");
    let path = checkout.join("codex");
    fs::write(&path, b"#!/bin/sh\nif printf x 2>/dev/null >> full; then exit 2; fi\nprintf continued\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let full = checkout.join("full");
    fs::write(&full, b"1234").unwrap();
    let program = AgentProgram { path, ..program() };
    let mut cmd = if tty {
        interactive(&spec("codex"), &program, &state, &checkout, "01940baa-b63a-724a-81a1-3ea5267d0ff0")
    } else {
        command(&spec("codex"), &program, &state, &checkout)
    }.unwrap();
    unsafe {
        cmd.pre_exec(|| {
            let limit = libc::rlimit { rlim_cur: 4, rlim_max: 4 };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 { return Err(std::io::Error::last_os_error()); }
            Ok(())
        });
    }
    let output = cmd.output().unwrap();
    let after = fs::read(full).unwrap();
    fs::remove_dir_all(state).unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"continued");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(after, b"1234");
}

#[test]
fn mounts_refuse_links_including_dangling_and_intermediate_ones() {
    let home = scratch("mounts");
    let state = scratch_in(&home, "state");
    let checkout = scratch_in(&state, "checkout");
    let login = scratch_in(&home, "login");
    let build = || contained(PROFILE_CODEX, &home, &state, &checkout, &home.join("runtime"), Some(&login), None, true, &directory);
    let args = build().unwrap();
    let p = login.to_str().unwrap();
    assert!(args.windows(3).any(|w| w == ["--bind", p, p]));
    for name in [".ssh", ".config", ".local", ".cache"] {
        let path = home.join(name);
        std::os::unix::fs::symlink(&state, &path).unwrap();
        assert!(build().is_err());
        fs::remove_file(&path).unwrap();
    }
    std::os::unix::fs::symlink(home.join("missing"), home.join(".ssh")).unwrap();
    assert!(build().is_err());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_agent_succeeds_only_when_its_last_event_says_so() {
    let folder = scratch("verdict");
    let answer = |reason: &str, error: &str| json!({"type":"message_end","message":{"role":"assistant","stopReason":reason,"errorMessage":error}});
    let settled = json!({"type":"agent_settled","aborted":false});
    let claude = |error: bool, text: &str| json!({"type":"result","subtype":"success","is_error":error,"result":text});
    let agy = |status: &str, error: &str| json!({"event":"result","result":{"status":status,"error":error}});
    for (profile, code, events, expected) in [
        ("claude", 0, vec![claude(false, "done")], Verdict::Completed),
        ("claude", 0, vec![claude(true, "API error")], Verdict::Failed),
        ("claude", 1, vec![claude(true, "You\u{2019}ve hit your limit \u{b7} resets 3pm")], Verdict::Quota),
        ("claude", 1, vec![json!({"type":"result","is_error":true,"api_error_status":429})], Verdict::Quota),
        ("claude", 0, vec![claude(false, "done"), json!({"type":"assistant"})], Verdict::Failed),
        ("agy", 0, vec![agy("SUCCESS", "")], Verdict::Completed),
        ("agy", 0, vec![agy("ERROR", "tool failed")], Verdict::Failed),
        ("agy", 1, vec![agy("ERROR", "RESOURCE_EXHAUSTED")], Verdict::Quota),
        ("gentle-shell", 0, vec![answer("stop", ""), settled.clone()], Verdict::Completed),
        ("gentle-shell", 0, vec![answer("error", "bad request"), settled.clone()], Verdict::Failed),
        ("gentle-shell", 1, vec![answer("error", "usage limit reached"), settled.clone()], Verdict::Quota),
        ("gentle-shell", 0, vec![answer("stop", "")], Verdict::Failed),
        ("gentle-shell", 0, vec![settled.clone()], Verdict::Failed),
        ("codex", 0, vec![], Verdict::Completed),
        ("codex", 1, vec![json!({"type":"turn.failed","error":{"code":"quota_exceeded"}})], Verdict::Quota),
    ] {
        assert_eq!(verdict(profile, Some(code), &log(&folder, &events)), expected, "{profile} {code} {events:?}");
    }
    // What the agent wrote about a quota is not evidence, and neither is a process ended by a signal.
    assert_eq!(verdict("claude", Some(1), &log(&folder, &[json!({"type":"assistant","result":"quota"})])), Verdict::Failed);
    assert_eq!(verdict("claude", None, &log(&folder, &[claude(false, "done")])), Verdict::Failed);
    assert_eq!(verdict("claude", Some(0), &folder.join("absent")), Verdict::Failed);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_long_session_keeps_its_closing_events_within_the_log_limit() {
    let folder = scratch("session-log");
    let live = || fs::File::create(folder.join(overflow::NAME)).unwrap();
    let mut events = vec![json!({"type":"session"}), json!({"type":"message_update","text":"partial"}), json!({"type":"agent_end","messages":["all"]})];
    events.extend((0..50).map(|n| json!({"type":"tool_execution_end","n":n,"text":"x".repeat(100)})));
    events.push(json!({"type":"agent_settled","aborted":false}));
    let sent: String = events.iter().map(|event| format!("{event}\n")).collect();
    let mut kept = Vec::new();
    record(sent.as_bytes(), &mut kept, 2_000, &live()).unwrap();
    assert!(kept.len() <= 2_000);
    let kept = String::from_utf8(kept).unwrap();
    assert!(kept.starts_with("{\"type\":\"session\"}") && kept.ends_with("{\"aborted\":false,\"type\":\"agent_settled\"}\n"), "{kept}");
    assert!(!kept.contains("message_update") && !kept.contains("agent_end"));

    let mut kept = Vec::new();
    let oversized = [vec![b'x'; MAX_LINE as usize + 10], b"\n{\"type\":\"result\"}\n".to_vec()].concat();
    record(oversized.as_slice(), &mut kept, MAX_LINE * 2, &live()).unwrap();
    assert_eq!(kept, b"{\"type\":\"result\"}\n");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_full_log_keeps_the_first_session_and_the_actual_last_records_not_an_earlier_error() {
    let folder = scratch("full-agent-log");
    let path = folder.join("agent.log");
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let started = json!({"type":"thread.started","thread_id":id});
    let noisy = json!({"type":"item.completed","item":{"type":"command_execution","aggregated_output":"x".repeat(180)}});
    let old = json!({"type":"error","code":"quota_exceeded"});
    let answer = json!({"type":"item.completed","item":{"type":"agent_message","text":"done"}});
    let prefix = format!("{started}\n{}", format!("{noisy}\n{old}\n").repeat(100));
    for (end, code, expected) in [
        (json!({"type":"turn.completed"}), 0, Verdict::Completed),
        (json!({"type":"turn.failed","error":{"code":"quota_exceeded"}}), 1, Verdict::Quota),
        (json!({"type":"turn.failed","error":{"message":"network unavailable"}}), 1, Verdict::Failed),
    ] {
        let input = format!("{prefix}{answer}\n{end}\n");
        let mut kept = Vec::new();
        let live = fs::File::create(folder.join(overflow::NAME)).unwrap();
        record(input.as_bytes(), &mut kept, 1024, &live).unwrap();
        assert!(kept.len() <= 1024 && kept.ends_with(format!("{answer}\n{end}\n").as_bytes()));
        assert!(kept.split(|b| *b == b'\n').filter(|line| !line.is_empty()).all(|line| serde_json::from_slice::<Value>(line).is_ok()));
        fs::write(&path, kept).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(session(PROFILE_CODEX, &path).unwrap(), id);
        assert_eq!(verdict(PROFILE_CODEX, Some(code), &path), expected);
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn five_mib_final_message_survives_a_following_completion_for_verdict_and_answer() {
    let folder = scratch("five-mib-answer");
    let final_message = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"{}\"}}}}\n", "x".repeat(5 * 1024 * 1024));
    let input = format!("{final_message}{{\"type\":\"turn.completed\"}}\n");
    let live = fs::File::create(folder.join(overflow::NAME)).unwrap();
    let mut kept = Vec::new();
    record(input.as_bytes(), &mut kept, MAX_LOG_BYTES, &live).unwrap();
    assert!(kept.ends_with(b"{\"type\":\"turn.completed\"}\n"));
    let path = folder.join("agent.log");
    fs::write(&path, kept).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(verdict(PROFILE_CODEX, Some(0), &path), Verdict::Completed);
    let tail = quota::final_tail(&path).unwrap();
    assert!(tail.windows(b"item.completed".len()).any(|w| w == b"item.completed"));
    let Some((reply, failed)) = crate::agent::answer::last_words(PROFILE_CODEX, &tail) else { panic!("final answer was not recoverable") };
    assert!(!failed && reply.len() == 5 * 1024 * 1024);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_close_cannot_silently_push_a_full_size_reply_out_of_the_answer_window() {
    let folder = scratch("reply-evicted-at-close");
    let live = fs::File::create(folder.join(overflow::NAME)).unwrap();
    let mut input = b"{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"".to_vec();
    let end = b"\"}}\n";
    input.resize(MAX_LINE as usize - end.len(), b'x');
    input.extend_from_slice(end);
    input.extend_from_slice(b"{\"type\":\"turn.completed\"}"); // provider exited without the last newline
    let mut kept = Vec::new();
    record(&input[..], &mut kept, MAX_LOG_BYTES, &live).unwrap();
    assert!(kept.ends_with(CAPTURE_ERROR));
    let path = folder.join("agent.log");
    fs::write(&path, &kept).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(verdict(PROFILE_CODEX, Some(0), &path), Verdict::Failed);
    assert_eq!(final_capture_diagnostic(&quota::final_tail(&path).unwrap()), Some(CAPTURE_ERROR_TEXT));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn opencode_cannot_report_a_retained_suffix_as_a_complete_reply() {
    let folder = scratch("opencode-fragment-window");
    let path = folder.join("agent.log");
    let fragment = |text: String| format!("{}\n", json!({"type":"text","part":{"type":"text","text":text}}));
    let stop = b"{\"type\":\"step_finish\",\"part\":{\"reason\":\"stop\"}}\n";
    let five_mib = 5 * 1024 * 1024;
    for (first, second) in [(five_mib, five_mib), (MAX_LINE as usize, 3), (2, 3)] {
        let left = fragment("a".repeat(first));
        let right = fragment("b".repeat(second));
        let input = left.as_bytes().chain(right.as_bytes()).chain(&stop[..]);
        let live = fs::File::create(folder.join(overflow::NAME)).unwrap();
        let mut kept = Vec::new();
        record(input, &mut kept, MAX_LINE * 2, &live).unwrap();
        fs::write(&path, kept).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let tail = quota::final_tail(&path).unwrap();
        let answer = crate::agent::answer::last_words(PROFILE_OPENCODE, &tail);
        if first == 2 {
            assert_eq!(verdict(PROFILE_OPENCODE, Some(0), &path), Verdict::Completed);
            assert_eq!(answer, Some(("aabbb".into(), false)));
        } else {
            assert_eq!(verdict(PROFILE_OPENCODE, Some(0), &path), Verdict::Failed);
            assert_eq!(answer, Some((CAPTURE_ERROR_TEXT.into(), true)));
        }
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_unretainable_record_is_diagnostic_unless_a_real_final_answer_follows_it() {
    let folder = scratch("unretainable-answer");
    let live = fs::File::create(folder.join(overflow::NAME)).unwrap();
    let huge_tool = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"command_execution\",\"aggregated_output\":\"{}\"}}}}\n", "x".repeat(overflow::CAPACITY as usize));
    let good = format!("{}{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"fresh answer\"}}}}\n{{\"type\":\"turn.completed\"}}\n", huge_tool);
    let mut kept = Vec::new();
    record(good.as_bytes(), &mut kept, MAX_LOG_BYTES, &live).unwrap();
    assert!(!String::from_utf8_lossy(&kept).contains("aether.capture_error"));
    let path = folder.join("agent.log");
    fs::write(&path, &kept).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(verdict(PROFILE_CODEX, Some(0), &path), Verdict::Completed);

    let final_unretainable = format!("{{\"type\":\"turn.failed\",\"error\":{{\"code\":\"quota_exceeded\"}}}}\n{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"{}\"}}}}\n{{\"type\":\"turn.completed\"}}\n", "x".repeat(overflow::CAPACITY as usize));
    let mut kept = Vec::new();
    record(final_unretainable.as_bytes(), &mut kept, MAX_LOG_BYTES, &live).unwrap();
    assert!(String::from_utf8_lossy(&kept).ends_with("aether.capture_error\",\"reason\":\"provider_record_unretainable\"}\n"));
    fs::write(&path, kept).unwrap();
    assert_eq!(verdict(PROFILE_CODEX, Some(0), &path), Verdict::Failed);
    assert_eq!(verdict(PROFILE_CODEX, Some(1), &path), Verdict::Failed, "an older quota is not authoritative after an unretainable final response");
    let tail = quota::final_tail(&path).unwrap();
    assert_eq!(crate::agent::answer::last_words(PROFILE_CODEX, &tail), Some((CAPTURE_ERROR_TEXT.into(), true)));
    let no_reply = format!("{final_unretainable}{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\" \"}}}}\n");
    let mut kept = Vec::new();
    record(no_reply.as_bytes(), &mut kept, MAX_LOG_BYTES, &live).unwrap();
    assert!(kept.ends_with(CAPTURE_ERROR), "a blank event is not a recovered answer");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn stderr_capture_drains_all_input_and_keeps_only_the_private_tail() {
    let input = format!("{}last useful error", "x".repeat(STDERR_TAIL_BYTES * 3));
    let kept = capture_stderr(input.as_bytes()).unwrap();
    assert_eq!(kept.len(), STDERR_TAIL_BYTES);
    assert!(String::from_utf8(kept).unwrap().ends_with("last useful error"));
}

#[test]
fn versions_are_one_plain_line_and_a_pin_must_match() {
    assert_eq!(version_line(b"2.1.358 (Claude Code)\n").as_deref(), Some("2.1.358 (Claude Code)"));
    for bad in [&b""[..], b"\n", b"one\ntwo\n", b"bad\x1b[0m\n"] { assert_eq!(version_line(bad), None); }
    assert_eq!(gentle_version(br#"{"schema":"gentle-shell.version/v1","gentleShell":"5.5.0","pi":"1.6.0","home":{"dir":"/home/a"}}"#).as_deref(),
        Some("gentle-shell 5.5.0 pi 1.6.0"));
    assert_eq!(gentle_version(br#"{"gentleShell":"5.5.0","pi":"1.6.0"}"#), None);

    let folder = scratch("version");
    let path = folder.join("agent");
    fs::write(&path, "#!/bin/sh\necho 1.6.4\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut installed = AgentProgram { path, ..program() };
    assert_eq!(installed_version("agy", &installed).as_deref(), Some("1.6.4"), "without a pin the installed version is reported");
    installed.version = Some("1.6.4".into());
    assert!(installed_version("agy", &installed).is_some());
    installed.version = Some("1.6.5".into());
    assert!(installed_version("agy", &installed).is_none());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn agy_prepares_gemini_and_cache_and_contained_for_auth_masks_runtime_dir() {
    let root = scratch("agy-auth-parity");
    let home = scratch_in(&root, "home");
    let state = scratch_in(&root, "state");
    let runtime = scratch_in(&root, "runtime");
    let config = program();

    prepare_home(&home, PROFILE_ANTIGRAVITY, &config, false).unwrap();
    for folder in [".gemini", ".cache"] {
        let path = home.join(folder);
        assert!(path.is_dir(), "{folder}");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
    }

    let args = contained_for_auth_with(
        PROFILE_ANTIGRAVITY,
        &home,
        &state,
        &runtime,
        None,
        false,
        &directory,
    )
    .unwrap();
    let joined = args.join(" ");
    assert!(joined.contains("--new-session"), "{joined}");
    assert!(joined.contains(&format!("--bind {} {}", home.join(".gemini").display(), home.join(".gemini").display())));
    assert!(joined.contains(&format!("--bind {} {}", home.join(".cache").display(), home.join(".cache").display())));
    assert!(joined.contains(&format!("--tmpfs {}", runtime.display())));
    assert!(joined.contains(&format!("--tmpfs {}", state.display())));
    assert!(joined.ends_with(&format!("--chdir {} --", home.display())));

    let tty_args = contained_for_auth_with(
        PROFILE_ANTIGRAVITY,
        &home,
        &state,
        &runtime,
        None,
        true,
        &directory,
    )
    .unwrap();
    assert!(!tty_args.iter().any(|a| a == "--new-session"));

    let env = auth_env(PROFILE_ANTIGRAVITY, &config, home.to_str().unwrap(), false);
    assert!(env.iter().any(|(k, v)| k == "HOME" && v == home.to_str().unwrap()));
    assert!(!env.iter().any(|(k, _)| k == "DBUS_SESSION_BUS_ADDRESS" || k == "XDG_RUNTIME_DIR"));

    prepare_auth_home(&home, PROFILE_CODEX, &config).unwrap();
    assert!(home.join(".codex").is_dir());
    prepare_auth_home(&home, PROFILE_CLAUDE, &config).unwrap();
    assert!(home.join(".claude").is_dir());

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn antigravity_launches_in_auto_sandbox_mode_for_autonomous_and_interactive_runs() {
    let config = program();
    let task = spec(PROFILE_ANTIGRAVITY);
    let autonomous = arguments(&task, &config, None, "").unwrap();
    assert!(autonomous.windows(3).any(|w| w == ["--mode", "auto", "--sandbox"]), "{autonomous:?}");
    assert!(!autonomous.iter().any(|arg| arg == "accept-edits"), "{autonomous:?}");

    let id = "01940baa-b63a-724a-81a1-3ea5267d0ff0";
    let interactive_args = arguments(&task, &config, Some(id), "").unwrap();
    assert!(interactive_args.windows(3).any(|w| w == ["--mode", "auto", "--sandbox"]), "{interactive_args:?}");
    assert!(!interactive_args.iter().any(|arg| arg == "accept-edits"), "{interactive_args:?}");
}
