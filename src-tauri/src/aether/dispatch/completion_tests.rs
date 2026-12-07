use super::{completion::{Evidence, Report, Verification}, diff::MissionDiff, effective::Observed};
use crate::verify::integrity::{Change, Kind};

const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn evidence() -> Evidence {
    Evidence {
        branch: Some("aether/fix".into()),
        diff: MissionDiff {
            head: Some(HEAD.into()),
            committed: vec![Change { path: "src/menu.rs".into(), kind: Kind::Modified }],
            ..MissionDiff::default()
        },
        complete: true,
        comparison: Some(("main".into(), 1, 0)),
        ..Evidence::default()
    }
}

#[test]
fn mission_completion_report_exit_zero_is_not_verification() {
    let report = Report::new("fix", &super::watch::Settled::Exited(Some(0)).describe(), None, &evidence(), Verification::Unknown, None, BASE, "aether/fix");
    assert!(report.ready.is_none());
    assert_eq!(report.text, format!("Misión «fix»: el agente terminó (código 0). Modelo enlazado: desconocido; esfuerzo enlazado: desconocido. Rama: aether/fix; HEAD: {HEAD}. Archivos cambiados: src/menu.rs. Verificación: no verificada. RAMA LISTA PARA INTEGRAR: no (sin verificación aplicable al HEAD)."));
}

#[test]
fn mission_completion_report_requires_observed_branch_clean_tree_and_current_pass() {
    let binding = Observed { model: Some("test/observed-model".into()), effort: Some("medium".into()), ..Observed::default() };
    let make = |e: &Evidence, verification, restriction| Report::new("fix", "observación cerrada", Some(&binding), e, verification, restriction, BASE, "aether/fix");
    let mut e = evidence();
    let passed = Verification::Passed("cargo test");
    let report = make(&e, passed, None);
    assert_eq!(report.ready, Some(("main".into(), 1, 0)));
    assert_eq!(report.text, format!("Misión «fix»: observación cerrada. Modelo enlazado: test/observed-model; esfuerzo enlazado: medium. Rama: aether/fix; HEAD: {HEAD}. Archivos cambiados: src/menu.rs. Verificación: aprobada para este HEAD (cargo test). RAMA LISTA PARA INTEGRAR: sí (árbol limpio; 1 commit(s) por delante y 0 por detrás de main)."));
    for (check, reason) in [(Verification::Unknown, "sin verificación aplicable al HEAD"), (Verification::Failed("cargo test"), "falló la verificación de este HEAD")] {
        assert!(make(&e, check, None).text.ends_with(&format!("RAMA LISTA PARA INTEGRAR: no ({reason}).")));
    }
    assert!(make(&e, passed, Some("misión detenida")).text.ends_with("RAMA LISTA PARA INTEGRAR: no (misión detenida)."));
    e.branch = Some("otra".into());
    assert!(make(&e, passed, None).text.ends_with("RAMA LISTA PARA INTEGRAR: no (no se observó la rama de la misión en su worktree)."));
    e.branch = Some("aether/fix".into());
    e.diff.uncommitted.push(("scratch.md".into(), "?".into()));
    let dirty = make(&e, passed, None);
    assert!(dirty.text.contains("Archivos cambiados: scratch.md, src/menu.rs."));
    assert!(dirty.text.contains("Verificación: no verificada."));
    assert!(dirty.text.ends_with("RAMA LISTA PARA INTEGRAR: no (hay cambios sin commitear)."));
    e.diff.uncommitted.clear();
    e.legacy_receipt = true;
    assert!(make(&e, passed, None).text.ends_with("RAMA LISTA PARA INTEGRAR: no (hay un recibo local cuya procedencia no se puede comprobar)."));
    e.legacy_receipt = false;
    e.diff.truncated = true;
    assert!(make(&e, passed, None).text.ends_with("RAMA LISTA PARA INTEGRAR: no (lectura Git incompleta)."));
}

#[test]
fn mission_completion_binding_does_not_mix_sessions_models_or_old_effort() {
    use crate::model::{Agent, AgentEvent, Kind};
    use crate::terminal::gentle_extension::OrchestratorAck;
    use super::completion::observed_binding;
    let mut first = AgentEvent::new(Agent::Claude, "linked", 1, Kind::Prompt);
    first.model = Some("older-model".into());
    first.effort = Some("high".into());
    let mut last = AgentEvent::new(Agent::Claude, "linked", 2, Kind::Prompt);
    last.model = Some("new-model".into());
    let mut other = AgentEvent::new(Agent::Claude, "elsewhere", 3, Kind::Prompt);
    other.model = Some("foreign-model".into());
    other.effort = Some("medium".into());
    let ack = OrchestratorAck { applied: true, reason: None, model: Some("older-model".into()), thinking: Some("high".into()), profile: None };
    let binding = observed_binding(&[last, first, other], "linked", Some(ack)).unwrap();
    assert_eq!((binding.model.as_deref(), binding.effort), (Some("new-model"), None));
    assert!(observed_binding(&[], "linked", None).is_none());
}

#[test]
fn mission_completion_receipt_rejects_stale_dirty_or_foreign_evidence() {
    use super::completion::receipt_verdict;
    use crate::persistence::verify_receipts::{ReceiptRow, ReceiptSource};
    use crate::verify::{baseline::Baseline, worker::tree_fingerprint};
    let project = "fixture/mission";
    let mut row = ReceiptRow {
        project: project.into(), head: Some(HEAD.into()), command: "cargo test --test synthetic-do-not-display".into(), verdict: "passed".into(),
        source: ReceiptSource { kind: "verify_run".into(), reference: "fixture".into() },
        fingerprint: tree_fingerprint(project, &Baseline { head: Some(HEAD.into()), ..Baseline::default() }),
        ..ReceiptRow::default()
    };
    let verified = receipt_verdict(&row, project, HEAD);
    assert_eq!(verified, Verification::Passed("cargo test (argumentos omitidos)"));
    let render = |verification| Report::new("fix", "cerrada", None, &evidence(), verification, None, BASE, "aether/fix").text;
    let report = render(verified);
    assert!(report.contains("Verificación: aprobada para este HEAD (cargo test (argumentos omitidos))."), "{report}");
    assert!(!report.contains("synthetic-do-not-display"));
    row.command = "arbitrary-command synthetic-do-not-display".into();
    let report = render(receipt_verdict(&row, project, HEAD));
    assert!(report.contains("Verificación: aprobada para este HEAD (comando no mostrado)."), "{report}");
    assert!(!report.contains("arbitrary-command") && !report.contains("synthetic-do-not-display"));
    row.command = "cargo test".into();
    assert_eq!(receipt_verdict(&row, project, BASE), Verification::Unknown);
    assert_eq!(receipt_verdict(&row, "fixture/other", HEAD), Verification::Unknown);
    row.verdict = "failed".into();
    assert_eq!(receipt_verdict(&row, project, HEAD), Verification::Failed("cargo test"));
    row.fingerprint = "1234".into();
    assert_eq!(receipt_verdict(&row, project, HEAD), Verification::Unknown);
    row.fingerprint = tree_fingerprint(project, &Baseline { head: Some(HEAD.into()), ..Baseline::default() });
    row.source.kind = "agent_claim".into();
    assert_eq!(receipt_verdict(&row, project, HEAD), Verification::Unknown);
}

#[test]
fn mission_completion_ignores_unused_global_lfs_but_does_not_run_applicable_filters() {
    use std::{fs, path::{Path, PathBuf}, process::Command};
    use crate::aether::workspace::{pin_git_env, Runner};
    use super::{completion::inspect, worktree::Plan, worktree_tests::TempRepo};

    struct FixtureGit(PathBuf);
    impl Runner for FixtureGit {
        fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
            assert_eq!(program, "git");
            let mut cmd = Command::new(program);
            for (name, _) in std::env::vars_os() {
                if name.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") { cmd.env_remove(name); }
            }
            pin_git_env(&mut cmd);
            let result = cmd.current_dir(cwd).args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ATTR_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", self.0.join("global.gitconfig"))
                .env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0)
                .output().map_err(|err| err.to_string())?;
            let mut text = result.stdout;
            text.extend(result.stderr);
            Ok((result.status.code().unwrap_or(-1), String::from_utf8(text).map_err(|err| err.to_string())?))
        }
    }
    let root = std::env::temp_dir().join(format!("aether-completion-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let temp = TempRepo { repo: root.join("repo"), root };
    fs::create_dir(&temp.repo).unwrap();
    let config = temp.root.join("global.gitconfig");
    let stock = "[filter \"lfs\"]\n clean = git-lfs clean -- %f\n smudge = git-lfs smudge -- %f\n process = git-lfs filter-process\n required = true\n[core]\n autocrlf = true\n";
    fs::write(&config, stock).unwrap();
    let runner = FixtureGit(temp.root.clone());
    let git = |cwd: &Path, args: &[&str]| {
        let (code, text) = runner.run("git", &args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(), cwd).unwrap();
        assert_eq!(code, 0, "git {args:?}: {text}");
        text.trim().to_owned()
    };
    git(&temp.repo, &["init", "-q", "-b", "main"]);
    git(&temp.repo, &["config", "user.name", "Fixture"]);
    git(&temp.repo, &["config", "user.email", "fixture@example.invalid"]);
    git(&temp.repo, &["config", "commit.gpgsign", "false"]);
    fs::write(temp.repo.join("base.txt"), "base\r\n").unwrap();
    git(&temp.repo, &["add", "base.txt"]);
    git(&temp.repo, &["commit", "-qm", "base"]);
    let path = temp.root.join("mission");
    git(&temp.repo, &["worktree", "add", "-qb", "aether/fix", path.to_str().unwrap()]);
    let base = git(&temp.repo, &["rev-parse", "HEAD"]);
    let plan = Plan { repo: temp.repo.clone(), path, branch: "aether/fix".into(), slug: "fix".into(),
        commit_base: base, source_branch: Some("main".into()), briefs: None };
    let changed = plan.path.join("change.txt");
    fs::write(&changed, "change\r\n").unwrap();
    git(&plan.path, &["add", "change.txt"]);
    git(&plan.path, &["commit", "-qm", "change"]);
    let tip = git(&plan.path, &["rev-parse", "HEAD"]);
    let snapshot = || {
        let mut observed = Evidence::default();
        observed.complete = inspect(&runner, &plan, &mut observed).is_some();
        Report::new("fix", "cerrada", None, &observed, Verification::Passed("cargo test"), None, &plan.commit_base, &plan.branch)
    };
    let before = git(&plan.path, &["ls-files", "--stage"]);
    let clean = snapshot();
    assert_eq!(clean.ready, Some(("main".into(), 1, 0)), "{}", clean.text);
    assert!(clean.text.contains(&format!("HEAD: {tip}. Archivos cambiados: change.txt. Verificación: aprobada para este HEAD (cargo test).")));
    fs::write(&changed, "not committed\r\n").unwrap();
    assert!(snapshot().text.ends_with("RAMA LISTA PARA INTEGRAR: no (hay cambios sin commitear)."));
    fs::write(&changed, "change\r\n").unwrap();
    fs::write(&config, format!("{stock}[filter \"lfs\"]\n process = \"echo unexpected > FILTER-RAN\"\n clean = \"echo unexpected > FILTER-RAN\"\n")).unwrap();
    fs::write(temp.repo.join(".git/info/attributes"), "change.txt filter=lfs\n").unwrap();
    let filtered = snapshot();
    assert!(filtered.text.ends_with("RAMA LISTA PARA INTEGRAR: no (lectura Git incompleta)."), "{}", filtered.text);
    assert!(!plan.path.join("FILTER-RAN").exists());
    assert_eq!(git(&plan.path, &["ls-files", "--stage"]), before);
    assert_eq!(git(&plan.path, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&temp.repo, &["rev-parse", "HEAD"]), plan.commit_base);
}
