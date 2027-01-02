//! Opt-in proof of the real subagent path. No native command permissions, shell
//! prompts or test provider responses: the only model input is a synthetic hunk.
use super::*;
use crate::assistant::{availability::{tests_host, Host}, Limits, Provider, ProviderReply, AssistantError};
use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};

pub(in crate::aether) struct Subagent {
    selected: Arc<dyn Provider>,
    pub(in crate::aether) calls: AtomicUsize,
}

impl Provider for Subagent {
    fn name(&self) -> &'static str { self.selected.name() }
    fn model(&self) -> String { self.selected.model() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        assert!(prompt.starts_with("You are a merge-conflict resolution subagent."));
        assert!(prompt.contains("extensions.txt") && prompt.contains("<<<<<<< HEAD") && prompt.contains(">>>>>>> incoming"));
        assert_eq!(self.calls.fetch_add(1, Ordering::SeqCst), 0, "only the single synthetic conflict may be sent");
        let answer = self.selected.run(prompt, stop, limits);
        if let Err(e) = &answer { println!("subagent provider error: {}", e.code); }
        answer
    }
}

pub(in crate::aether) fn selected(scenario: &str) -> Arc<Subagent> {
    assert!(matches!(scenario, "synthetic-conflict-only" | "ordinary-merge"));
    assert_eq!(std::env::var("AETHER_OPERATION_LOCAL_CHECK").as_deref(), Ok(scenario));
    for variable in ["AGENT_RADAR_ASSISTANT_DIR", "AGENT_RADAR_ASSISTANT_OPENCODE_DIR"] {
        let path = PathBuf::from(std::env::var_os(variable).expect("fresh scratch path"));
        assert!(path.is_absolute() && !path.exists());
    }
    let engine = std::env::var("AETHER_OPERATION_PROBE_ENGINE").unwrap();
    let model = std::env::var("AETHER_OPERATION_PROBE_MODEL").unwrap();
    assert!(crate::assistant::valid_model(&model));
    tests_host::set(Host::from_lookup(&|name| std::env::var_os(name)));
    let cli: Arc<dyn Provider> = match engine.as_str() {
        "claude" => Arc::new(crate::assistant_claude::ClaudeProvider::detect()),
        "openai" => Arc::new(crate::assistant_codex::OpenAiProvider::detect()),
        "agy" => Arc::new(crate::assistant_agy::AgyProvider::detect()),
        "opencode" if model.contains('/') => Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine()),
        _ => panic!("select a supported CLI"),
    };
    let selected = cli.with_model(&model).expect("the requested CLI model");
    assert_eq!(selected.model(), model);
    Arc::new(Subagent { selected, calls: AtomicUsize::new(0) })
}

pub(in crate::aether) const HEADER: &str = "# Enabled extensions: keep every entry, one per line, in alphabetical order.";

pub(in crate::aether) fn extensions() -> (String, String) {
    let random = uuid::Uuid::new_v4().simple().to_string();
    (format!("analytics-{}", &random[..5]), format!("reports-{}", &random[5..10]))
}

pub(in crate::aether) fn conflict(repo: &Path, topic: &str, local: &str, incoming: &str) -> (String, String) {
    commit_file(repo, "extensions.txt", &format!("{HEADER}\n"));
    git(repo, &["switch", "-q", "-c", topic]);
    commit_file(repo, "extensions.txt", &format!("{HEADER}\n{incoming}\n"));
    let tip = git_head(repo);
    git(repo, &["switch", "-q", "main"]);
    commit_file(repo, "extensions.txt", &format!("{HEADER}\n{local}\n"));
    (git_head(repo), tip)
}

#[test]
#[ignore = "live: one signed-in CLI resolves a disposable Git conflict under the original integration approval"]
fn selected_cli_resolves_conflict_and_resumes_verified_integration() {
    let subagent = selected("synthetic-conflict-only");
    let fixture = temp_repo();
    let repo = &fixture.repo;
    let proof = fixture.root.join("verification-count");
    let (local, incoming) = extensions();
    write_project_config(repo, json!([{"run":["node","-e",
        "const fs=require('fs');let rows=fs.readFileSync('extensions.txt','utf8').trim().split(/\\r?\\n/);if(rows.length!==3||rows[1]!==process.argv[1]||rows[2]!==process.argv[2])process.exit(9);fs.appendFileSync(process.argv[3],'x')",
        local,incoming,proof]}]), json!([]));
    let topic = "aether/add-reports-abc123";
    let (before, tip) = conflict(repo, topic, &local, &incoming);

    let memory = Arc::new(crate::persistence::Memory::open_in_memory().unwrap());
    memory.set_settings(&crate::persistence::AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&fixture.root.to_string_lossy(), 2).unwrap();
    let h = crate::aether::worktree_tools::tests::harness_with_provider(subagent.clone(), memory);
    let assistant = &h.aether.assistant;
    let engine = std::env::var("AETHER_OPERATION_PROBE_ENGINE").unwrap();
    match engine.as_str() {
        "claude" => assistant.set_claude(subagent.clone()),
        "openai" => assistant.set_openai(subagent.clone()),
        "opencode" => assistant.set_opencode(subagent.clone()),
        _ => {}
    }
    assistant.set_engine(&engine, false, 3).unwrap();
    h.aether.attach();
    h.aether.bind_conversation("synthetic-integration");
    let question = h.aether.say(ORDER).unwrap().reply;
    assert!(question.contains("subagente") && question.contains(&subagent.model()), "missing resolver identity");
    assert_eq!(cards(&h), 1);
    assert_eq!(subagent.calls.load(Ordering::SeqCst), 0);
    assert_eq!(git_head(repo), before);
    assert!(h.aether.say("sí").unwrap().reply.contains("en segundo plano"));
    let report = outcome(&h);
    assert_eq!(subagent.calls.load(Ordering::SeqCst), 1, "{report}");
    assert_eq!(cards(&h), 1, "the resolver must not require a second user action");
    assert!(h.aether.question_expires().is_none());
    assert!(report.contains("1/1") && report.contains("subagente"), "{report}");
    assert_eq!(git(repo, &["show", "-s", "--format=%P", "main"]), format!("{before} {tip}"));
    assert_eq!(git(repo, &["rev-parse", topic]), tip);
    assert_eq!(git(repo, &["status", "--porcelain"]), "");
    assert_eq!(git(repo, &["show", "main:extensions.txt"]), format!("{HEADER}\n{local}\n{incoming}"));
    assert_eq!(std::fs::read_to_string(proof).unwrap(), "x");
    println!("{engine}: automatic resolver calls=1, approvals=1, verified candidate=1, both exact parents and both random values preserved, clean checkout");
}

#[test]
fn finished_open_agy_terminal_branch_is_included_on_first_integration_attempt() {
    use crate::assistant::actions::Terminals;
    use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

    struct OpenAgyHost {
        session: SessionInfo,
        screen: Vec<String>,
    }

    impl Terminals for OpenAgyHost {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![self.session.clone()]) }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
        fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::not_found()) }
        fn kill(&self, _: &str) -> Result<(), TermError> { Err(TermError::not_found()) }
        fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(self.screen.clone()) }
        fn screen(&self, _: &str) -> Result<Vec<String>, TermError> { Ok(self.screen.clone()) }
        fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::not_found()) }
    }

    let f = temp_repo();
    let repo = project(&f, "agyopen", success());
    let tree = f.root.join("agy-worktree");
    git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap(), "aether/agyopen-abc123"]);

    let h = harness(&[], &f.root);
    h.aether.assistant.set_terminals(Arc::new(OpenAgyHost {
        session: SessionInfo {
            id: "agy1".into(),
            program: "agy".into(),
            title: "agyopen".into(),
            cwd: tree.to_string_lossy().into_owned(),
            linked_session_id: None,
            started_ms: 1,
            alive: true,
            exit_code: None,
            idle_ms: Some(8_000),
            agents: vec![],
        },
        screen: vec![
            "Informe final: implementé los cambios y los dejé commiteados.".into(),
            "RAMA LISTA PARA INTEGRAR: sí".into(),
            "".into(),
            ">".into(),
        ],
    }));
    h.aether.attach();

    let card = h.aether.say(ORDER).unwrap().reply;
    assert!(card.contains("aether/agyopen-abc123") && !card.contains("el agente sigue trabajando"), "{card}");
    assert_eq!(cards(&h), 1, "{card}");
    h.aether.say("sí").unwrap();
    let report = outcome(&h);
    assert!(report.contains("1/1"), "{report}");
    assert_integrated(&repo);
}
