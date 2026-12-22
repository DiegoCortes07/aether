//! «Cuando terminen los dos, integra las 5 ramas y recompila Aether»: one call names a batch by its branches, whatever
//! AETHER still knows of the missions behind them.
use super::*;
use crate::aether::worktree_tools::tests::{add_worktree, commit_file, git_head, harness, one_call, write_project_config, Harness};
use crate::aether::Call;
use crate::persistence::MissionBrief;

/// The branches of the request that motivated this: (slug, id). Nobody works in the first three any more.
const LEFT: [(&str, &str); 3] =
    [("watch-off-selector", "c82c08"), ("proveedor-y-cancelacion", "1296f2"), ("diagnostico-local-fallos", "f5ed25")];
const RUNNING: [(&str, &str); 2] = [("mejorar-busqueda-web-resolver-buscalo", "640d26"), ("benchmarks-modelos-agentes", "983238")];

fn all() -> impl Iterator<Item = (&'static str, &'static str)> { LEFT.into_iter().chain(RUNNING) }

fn branch(slug: &str, id: &str) -> String { format!("aether/{slug}-{id}") }

fn slugs() -> Vec<&'static str> { all().map(|(slug, _)| slug).collect() }

struct Case { h: Harness, repo: TempRepo }

impl Case {
    fn tree(&self, slug: &str) -> PathBuf { self.repo.root.join(slug) }

    fn schedule(&self, args: Value) -> ToolOutcome {
        self.h.aether.run_tool(&Call { tool: "schedule_worktree_integration".into(), args }, 16_000)
    }

    /// The answer of a call that asks nothing.
    fn answer(&self, args: Value) -> String {
        match self.schedule(args) {
            ToolOutcome::Result(text) => text,
            ToolOutcome::Ask(question) => panic!("expected an answer, got a question: {question}"),
        }
    }

    fn refusal(&self, args: Value) -> String {
        let text = self.answer(args);
        assert!(text.starts_with("refused:"), "expected a refusal: {text}");
        assert!(self.h.aether.scheduled.list().is_empty(), "a refusal registers nothing");
        text
    }

    /// The branches the only schedule integrates, by short name and sorted.
    fn scheduled(&self) -> Vec<String> {
        let list = self.h.aether.scheduled.list();
        assert_eq!(list.len(), 1, "one schedule");
        let mut names = list[0].branches();
        names.sort();
        names
    }

    fn status(&self) -> String { list_schedules_public(&self.h)["schedules"][0]["status"].as_str().unwrap_or_default().to_owned() }
}

fn brief(slug: &str, id: &str, tree: &Path) -> MissionBrief {
    MissionBrief {
        id: id.into(), created_ms: 1, slug: slug.into(), branch: branch(slug, id),
        worktree: tree.to_string_lossy().into_owned(), objective: "o".into(), why: None,
    }
}

/// The five branches as they were that night: one known only from the record of an earlier run, one of a mission of this
/// run that the user stopped, one that no mission explains, and two whose agents still work.
fn real_case(replies: &[&str]) -> Case {
    let repo = temp_repo();
    write_project_config(
        &repo.repo,
        json!([{ "run": ["git", "rev-parse", "--is-inside-work-tree"] }]),
        json!([{ "run": ["git", "--version"] }]),
    );
    let h = harness(replies, &repo.root);
    for (slug, id) in all() {
        let tree = add_worktree(&repo, slug, &branch(slug, id));
        commit_file(&tree, &format!("{slug}.txt"), slug);
    }
    let tree = |slug: &str| repo.root.join(slug);
    h.memory.mission_brief_save(&brief(LEFT[0].0, LEFT[0].1, &tree(LEFT[0].0))).unwrap();
    let mut stopped = mission(LEFT[1].1, LEFT[1].0, &branch(LEFT[1].0, LEFT[1].1), &repo.repo, &tree(LEFT[1].0));
    stopped.settled = Some("la detuviste tú (la terminal terminó con código 1)".into());
    stopped.failed = stopped.settled.clone();
    stopped.settled_ms = Some(5);
    h.aether.missions.lock().unwrap().push(stopped);
    for (slug, id) in RUNNING {
        h.aether.missions.lock().unwrap().push(mission(id, slug, &branch(slug, id), &repo.repo, &tree(slug)));
    }
    Case { repo, h }
}

#[test]
fn one_request_waits_for_the_two_that_work_then_integrates_the_five_branches_and_rebuilds() {
    let call = one_call("schedule_worktree_integration", json!({ "branches": slugs(), "rebuild": true, "mode": "preauthorized" }));
    let c = real_case(&[&call]);
    let before = git_head(&c.repo.repo);

    // One question, now, that says everything it authorizes.
    let question = c.h.aether.say("Cuando terminen los dos, integra las 5 ramas y recompila Aether").unwrap().reply;
    for slug in slugs() {
        assert!(question.contains(slug), "missing {slug}: {question}");
    }
    assert!(question.contains(&format!("cuando terminen [{}, {}]", RUNNING[0].0, RUNNING[1].0)), "whom it waits for: {question}");
    assert!(question.contains("«main»") && question.contains("git --version") && question.contains("publish_branches"), "{question}");
    assert!(c.h.aether.scheduled.list().is_empty(), "nothing is registered before the yes");
    let ok = c.h.aether.say("sí").unwrap().reply;
    assert!(ok.starts_with("Hecho."), "{ok}");

    // Neither the finished ones nor the first of the two are enough.
    c.h.aether.scheduled_tick();
    settle_mission(&c.h, RUNNING[0].1, "el agente terminó (código 0)", None);
    c.h.aether.scheduled_tick();
    assert_eq!(c.status(), "waiting");
    assert_eq!(git_head(&c.repo.repo), before, "git is untouched while somebody works");

    settle_mission(&c.h, RUNNING[1].1, "el agente terminó (código 0)", None);
    c.h.aether.scheduled_tick();
    let outcome = wait_background_outcome(&c.h, std::time::Duration::from_secs(120));
    assert!(outcome.starts_with("Hecho. Integración completada") && outcome.contains("Recompilación OK"), "{outcome}");
    for slug in slugs() {
        assert!(c.repo.repo.join(format!("{slug}.txt")).is_file(), "{slug} is not in the base: {outcome}");
        assert!(outcome.contains(slug), "{outcome}");
    }
}

#[test]
fn a_branch_answers_to_its_names_and_to_those_of_its_mission() {
    let (slug, id) = LEFT[2];
    let (recorded, recorded_id) = LEFT[0];
    for (name, expected) in [
        (branch(slug, id), branch(slug, id)),
        (format!("{slug}-{id}"), branch(slug, id)),
        (slug.to_owned(), branch(slug, id)),
        (id.to_owned(), branch(slug, id)),
        (recorded.to_owned(), branch(recorded, recorded_id)),
        (recorded_id.to_owned(), branch(recorded, recorded_id)),
        (LEFT[1].0.to_owned(), branch(LEFT[1].0, LEFT[1].1)),
        (RUNNING[0].1.to_owned(), branch(RUNNING[0].0, RUNNING[0].1)),
    ] {
        for key in ["branches", "missions"] {
            let c = real_case(&[]);
            let said = c.answer(json!({ key: [name], "repo": c.repo.repo.to_string_lossy() }));
            assert!(!said.starts_with("refused:"), "{key} {name}: {said}");
            assert_eq!(c.scheduled(), [expected.clone()], "{key} {name}");
        }
    }
}

#[test]
fn the_same_branch_named_twice_goes_in_once() {
    let c = real_case(&[]);
    let (slug, id) = RUNNING[0];
    let said = c.answer(json!({ "branches": [slug, branch(slug, id)], "missions": [id] }));
    assert!(!said.starts_with("refused:"), "{said}");
    assert_eq!(c.scheduled(), [branch(slug, id)]);
}

#[test]
fn a_name_that_fits_several_branches_is_refused_naming_them() {
    let c = real_case(&[]);
    add_worktree(&c.repo, "otra", "aether/diagnostico-local-fallos-0a0a0a");
    let why = c.refusal(json!({ "branches": ["diagnostico-local-fallos"], "repo": c.repo.repo.to_string_lossy() }));
    assert!(why.contains("aether/diagnostico-local-fallos-f5ed25") && why.contains("aether/diagnostico-local-fallos-0a0a0a"), "{why}");
    // The mission of this run called so does not win over another branch in silence.
    let (slug, id) = RUNNING[0];
    git(&c.repo.repo, &["branch", &format!("feature/{slug}"), "main"]);
    let why = c.refusal(json!({ "branches": [slug] }));
    assert!(why.contains(&branch(slug, id)) && why.contains(&format!("feature/{slug}")), "{why}");
    // The whole name is never ambiguous.
    let said = c.answer(json!({ "branches": ["aether/diagnostico-local-fallos-f5ed25"], "repo": c.repo.repo.to_string_lossy() }));
    assert!(!said.starts_with("refused:"), "{said}");
}

#[test]
fn an_unknown_name_is_refused_with_the_branches_that_wait_to_be_integrated() {
    let c = real_case(&[]);
    let why = c.refusal(json!({ "branches": ["no-existe", RUNNING[0].0] }));
    assert!(why.contains("«no-existe»"), "{why}");
    for (slug, id) in all() {
        assert!(why.contains(&branch(slug, id)), "{why}");
    }
    let why = c.refusal(json!({ "branches": ["main", RUNNING[0].0] }));
    assert!(why.contains("«main»") && why.contains("rama base"), "{why}");
}

#[test]
fn without_a_list_every_pending_branch_goes_in_and_the_rest_is_said() {
    let c = real_case(&[]);
    // Unfinished work nobody is at, one already in the base, and an agent that has not committed anything yet.
    std::fs::write(c.tree(LEFT[0].0).join("a-medias.txt"), "x").unwrap();
    add_worktree(&c.repo, "ya-integrada", "aether/ya-integrada-111111");
    let fresh = add_worktree(&c.repo, "recien-lanzada", "aether/recien-lanzada-222222");
    c.h.aether.missions.lock().unwrap().push(mission("222222", "recien-lanzada", "aether/recien-lanzada-222222", &c.repo.repo, &fresh));
    // Two branches without a worktree: one with something of its own.
    git(&c.repo.repo, &["branch", "feature/suelta", &branch(LEFT[2].0, LEFT[2].1)]);
    git(&c.repo.repo, &["branch", "feature/vieja", "main"]);

    let said = c.answer(json!({}));
    assert!(!said.starts_with("refused:"), "{said}");
    let mut expected: Vec<String> = all().skip(1).map(|(slug, id)| branch(slug, id)).chain(["aether/recien-lanzada-222222".to_owned()]).collect();
    expected.sort();
    assert_eq!(c.scheduled(), expected);
    assert!(said.contains(LEFT[0].0) && said.contains("sin commitear"), "what stays out is said: {said}");
    assert!(!said.contains("ya-integrada") && !said.contains("feature/vieja"), "an integrated branch is not pending: {said}");
    assert!(said.contains("sin worktree: feature/suelta (nómbralas si también las quieres)"), "{said}");
}

#[test]
fn a_pending_branch_without_a_worktree_is_never_no_pending_branch() {
    let repo = temp_repo();
    let c = Case { h: harness(&[], &repo.root), repo };
    git(&c.repo.repo, &["checkout", "-q", "-b", "feature/suelta"]);
    commit_file(&c.repo.repo, "suelta.txt", "x");
    git(&c.repo.repo, &["checkout", "-q", "main"]);
    let args = |branches: Value| json!({ "repo": c.repo.repo.to_string_lossy(), "branches": branches });
    let why = c.refusal(args(Value::Null));
    assert!(why.contains("sin worktree: feature/suelta"), "{why}");
    let said = c.answer(args(json!(["feature/suelta"])));
    assert!(!said.starts_with("refused:"), "{said}");
    assert_eq!(c.scheduled(), ["feature/suelta"]);
}

#[test]
fn an_empty_list_is_not_every_branch_and_only_names_them_too() {
    let c = real_case(&[]);
    for (key, list) in [("branches", json!([])), ("missions", json!([])), ("ramas", json!([RUNNING[0].0]))] {
        let why = c.refusal(json!({ key: list }));
        assert!(why.contains(&format!("«{key}» no nombra ninguna rama")), "{why}");
    }
    // The name the other integration tools give to the same list.
    let said = c.answer(json!({ "only": [RUNNING[0].0], "missions": [], "wait_for": [] }));
    assert!(!said.starts_with("refused:"), "{said}");
    assert_eq!(c.scheduled(), [branch(RUNNING[0].0, RUNNING[0].1)]);
}

#[test]
fn a_named_branch_that_cannot_go_in_is_refused_with_every_reason_at_once() {
    let c = real_case(&[]);
    std::fs::write(c.tree(LEFT[0].0).join("a-medias.txt"), "x").unwrap();
    git(&c.repo.repo, &["worktree", "lock", &c.tree(LEFT[2].0).to_string_lossy()]);
    let why = c.refusal(json!({ "branches": slugs() }));
    assert!(why.contains(LEFT[0].0) && why.contains("sin commitear"), "{why}");
    assert!(why.contains(LEFT[2].0) && why.contains("bloqueado"), "{why}");
    assert!(!why.contains(LEFT[1].0), "only what is wrong is named: {why}");

    // Changes in the worktree of an agent that still works are what it is doing, not a problem.
    let c = real_case(&[]);
    std::fs::write(c.tree(RUNNING[0].0).join("a-medias.txt"), "x").unwrap();
    let said = c.answer(json!({ "branches": slugs() }));
    assert!(!said.starts_with("refused:"), "{said}");
    assert_eq!(c.scheduled().len(), 5);
}

#[test]
fn its_card_says_what_a_yes_brings_now_and_later() {
    let brings = |branches: Value| {
        let c = real_case(&[]);
        let ToolOutcome::Ask(question) = c.schedule(json!({ "branches": branches, "mode": "preauthorized" })) else { panic!("it asks once") };
        assert!(!question.contains("sin volver a pedir confirmación"), "it may have to ask again: {question}");
        let events = c.h.events.lock().unwrap();
        events.iter().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => parts.last().map(|part| part.text.clone()), _ => None }).unwrap()
    };
    assert_eq!(brings(json!(slugs())), "Se hará más tarde. Si un agente queda a medias, volveré a preguntarte.");
    assert_eq!(brings(json!([LEFT[0].0])), "Sigue en segundo plano: puedes seguir escribiendo y te aviso al terminar.");
}

#[test]
fn it_can_wait_for_work_it_does_not_integrate() {
    let c = real_case(&[]);
    let said = c.answer(json!({ "branches": [LEFT[0].0, LEFT[2].0], "wait_for": [RUNNING[1].0] }));
    assert!(said.contains(&format!("espero a [{}]", RUNNING[1].0)), "{said}");
    assert_eq!(c.scheduled(), [branch(LEFT[2].0, LEFT[2].1), branch(LEFT[0].0, LEFT[0].1)]);
    c.h.aether.scheduled_tick();
    assert_eq!(c.status(), "waiting");
    settle_mission(&c.h, RUNNING[1].1, "el agente terminó (código 0)", None);
    c.h.aether.scheduled_tick();
    assert_eq!(c.status(), "ready");
    let shown = c.h.events.lock().unwrap().iter().rev().find_map(|e| match e {
        AetherEvent::Confirm { what, .. } => Some(what.clone()),
        _ => None,
    });
    let shown = shown.expect("the card of the integration");
    assert!(shown.contains(LEFT[0].0) && shown.contains(LEFT[2].0) && !shown.contains(RUNNING[1].0), "{shown}");
}

#[test]
fn a_preauthorized_batch_leaves_out_what_is_already_integrated_and_says_it() {
    let c = real_case(&[]);
    add_worktree(&c.repo, "ya-integrada", "aether/ya-integrada-111111");
    let ToolOutcome::Ask(question) = c.schedule(json!({ "branches": ["ya-integrada", RUNNING[0].0], "mode": "preauthorized" })) else {
        panic!("a preauthorized batch asks once")
    };
    assert!(question.contains("ya-integrada") && question.contains("sin commits por delante de «main»"), "{question}");
    let ok = c.h.aether.say("sí").unwrap().reply;
    assert!(ok.starts_with("Hecho."), "{ok}");
    assert_eq!(c.scheduled(), [branch(RUNNING[0].0, RUNNING[0].1)]);

    let c = real_case(&[]);
    add_worktree(&c.repo, "ya-integrada", "aether/ya-integrada-111111");
    let why = c.refusal(json!({ "branches": ["ya-integrada"], "mode": "preauthorized", "repo": c.repo.repo.to_string_lossy() }));
    assert!(why.contains("ya-integrada") && why.contains("sin commits por delante de «main»"), "{why}");
}

#[test]
fn the_card_warns_of_what_would_stop_it_today() {
    let c = real_case(&[]);
    // The same new file in two finished branches, a base with a change of the user's, and no way to rebuild.
    for slug in [LEFT[0].0, LEFT[1].0] {
        commit_file(&c.tree(slug), "compartido.txt", slug);
    }
    write_project_config(&c.repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    std::fs::write(c.repo.repo.join("README.md"), "# mío\n").unwrap();
    let ToolOutcome::Ask(question) = c.schedule(json!({ "branches": slugs(), "rebuild": true, "mode": "preauthorized" })) else {
        panic!("warnings do not refuse")
    };
    assert!(question.contains("compartido.txt"), "a predicted conflict: {question}");
    assert!(question.contains("cambios sin commitear"), "the state of the base: {question}");
    assert!(question.contains("sin pasos de compilación"), "nothing to rebuild with: {question}");
}

#[test]
fn branches_nobody_knows_a_repository_for_need_it_named() {
    let c = real_case(&[]);
    c.h.aether.missions.lock().unwrap().clear();
    let c2 = Case { repo: c.repo, h: harness(&[], c.h.aether.roots().first().map(Path::new).unwrap()) };
    let why = c2.refusal(json!({ "branches": [LEFT[2].0] }));
    assert!(why.contains("«repo»"), "{why}");
    // A worktree of the repository names it as well as its main checkout.
    let said = c2.answer(json!({ "branches": [LEFT[2].0], "repo": c2.tree(LEFT[0].0).to_string_lossy() }));
    assert!(!said.starts_with("refused:"), "{said}");
    assert_eq!(c2.scheduled(), [branch(LEFT[2].0, LEFT[2].1)]);
}

#[test]
fn what_a_batch_says_by_itself_reaches_the_open_chat() {
    let repo = repo_with_verify();
    let h = harness(&[""], &repo.root);
    h.aether.attach();
    let chat = h.aether.console_events();
    let lost = expected("", "perdida", "aether/perdida-a1b2c3", &repo.root.join("perdida"));
    h.aether.scheduled.add(sample_schedule(&repo.repo, vec![lost], Mode::Preauthorized));
    h.aether.scheduled_tick();
    let said = std::iter::from_fn(|| chat.try_recv().ok()).find_map(|message| match message {
        crate::aether::ConsoleMessage::BackgroundSay(text) => Some(text),
        _ => None,
    });
    assert!(said.as_ref().is_some_and(|text| text.contains("bloqueada") && text.contains("ya no existe")), "{said:?}");
}
