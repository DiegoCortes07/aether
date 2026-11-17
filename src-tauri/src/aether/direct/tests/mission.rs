//! `/merge` and `/discard` through `run_direct` (aether-tui-terminal-manager S13): real git repositories under the
//! temp folder, a mission dispatched the real way (worktree, fake agent, task), and the user's answers through `say`.
//! Every refusal and every failure is checked to leave the repository exactly as it was.
use super::*;
use crate::aether::dispatch::worktree_tests::git;
use crate::aether::Pending;
use crate::assistant::actions::RawProposal;
use crate::assistant::policy::MAX_PHRASE;
use std::path::{Path, PathBuf};

/// A mission dispatched the real way: its worktree, its branch and the terminal its agent runs in.
fn dispatched(r: &Rig, slug: &str) -> (PathBuf, String, String) {
    assert!(matches!(r.direct("dispatch_mission", serde_json::json!({ "repo": r.repo(), "task": "agrega un test", "slug": slug })), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let m = r.aether.missions.lock().unwrap().iter().rev().find(|m| m.request.plan.slug == slug).cloned().expect("dispatched");
    let hosted = m.hosted.clone();
    // The task was typed: nothing of the dispatch is still running in its own thread.
    assert!(wait_for(|| r.writes().iter().any(|w| w.starts_with(&format!("{hosted}:agrega un test")))), "the task was delivered");
    (m.request.plan.path, m.request.plan.branch, hosted)
}

/// The agent's terminal ended, and the mission's watch already said so (it reads the worktree one last time).
fn stopped(r: &Rig, slug: &str, hosted: &str) {
    if let Some(s) = r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == hosted) {
        s.alive = false;
        s.exit_code = Some(0);
    }
    let announced = format!("Misión «{slug}» con");
    assert!(wait_for(|| r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Say { text, .. } if text.starts_with(&announced)))), "the watch settled");
}

fn commit_file(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", "--", name]);
    git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

/// Everything a refused or failed command must leave as it was: the commit, the status, every branch with its commit
/// and every worktree with its commit.
fn snapshot(repo: &Path) -> Vec<String> {
    vec![
        git(repo, &["rev-parse", "HEAD"]),
        git(repo, &["status", "--porcelain", "--untracked-files=all"]),
        git(repo, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]),
        git(repo, &["worktree", "list", "--porcelain"]),
    ]
}

/// A file git checked out, with its line endings as committed (git may write CRLF on Windows, `core.autocrlf`).
fn text(path: &Path) -> String { std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") }

fn merge(r: &Rig, mission: &str) -> Direct { r.direct("merge_mission", serde_json::json!({ "mission": mission })) }
fn discard(r: &Rig, mission: &str) -> Direct { r.direct("discard_mission", serde_json::json!({ "mission": mission })) }

/// A refusal that asked nothing and changed nothing: its sentence.
fn refused(r: &Rig, run: impl Fn() -> Direct) -> String {
    let (before, cards) = (snapshot(&r.t.repo), r.confirms());
    let Direct::Refused(why) = run() else { panic!("refused") };
    assert_eq!(snapshot(&r.t.repo), before, "a refusal changes nothing: {why}");
    assert_eq!(r.confirms(), cards, "a refusal asks nothing: {why}");
    assert!(r.aether.question_expires().is_none(), "nothing is pending: {why}");
    why
}

fn card(r: &Rig) -> String {
    r.events.lock().unwrap().iter().rev().find_map(|e| if let AetherEvent::Confirm { what, .. } = e { Some(what.clone()) } else { None }).expect("a card")
}

fn row(r: &Rig, mission: &str) -> serde_json::Value {
    let Direct::Answer(text) = r.direct("mission_status", serde_json::json!({ "mission": mission })) else { panic!("an answer") };
    serde_json::from_str::<serde_json::Value>(&text).unwrap()["rows"][0].clone()
}

fn set_plan(r: &Rig, slug: &str, change: impl Fn(&mut crate::aether::dispatch::worktree::Plan)) {
    let mut missions = r.aether.missions.lock().unwrap();
    change(&mut missions.iter_mut().find(|m| m.request.plan.slug == slug).unwrap().request.plan);
}

#[test]
fn merge_says_what_it_will_do_then_merges_no_ff_only_after_the_yes_audited_and_without_the_model() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "m1");
    stopped(&r, "m1", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let tip = git(&tree, &["rev-parse", "HEAD"]);
    let before = snapshot(&r.t.repo);
    let head = before[0].clone();
    let Direct::Asked(question) = merge(&r, "m1") else { panic!("asks") };
    assert!(question.starts_with(&format!("Para esto necesito tu OK: voy a integrar la rama {branch} de la misión «m1» (1 commit; 1 file changed, 1 insertion(+), hasta el commit {})", &tip[..7])), "{question}");
    for part in [format!("en tu rama main de {} (commit {})", r.repo(), &head[..7]), "con git merge --no-ff --no-edit".into(), "si hay conflictos lo aborto".into(),
        "no subo nada (sin push), no toco otras ramas y conservo la rama y el worktree de la misión. ¿Lo hago?".into()] {
        assert!(question.contains(&part), "{part}: {question}");
    }
    assert!(!question.contains("sigue activo"), "a stopped agent is no warning: {question}");
    let what = card(&r);
    assert!(what.contains(&format!("\ngit diff --stat main...{branch}:\n│ feature.txt | 1 +\n│ 1 file changed, 1 insertion(+)")), "the card shows what comes in: {what}");
    assert_eq!(snapshot(&r.t.repo), before, "nothing before the yes");
    assert!(r.audit("aether_merge_mission").is_empty(), "nothing ran, nothing is audited yet");

    let reply = r.aether.say("sí").unwrap().reply;
    let merged = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert_eq!(reply, format!(
        "Hecho. Integré la rama {branch} (1 commit) en tu rama main de {} con el commit de merge {} (git merge --no-ff). No subí nada (sin push), no toqué otras ramas y la rama y el worktree de la misión siguen ahí; /discard m1 los borra cuando quieras.",
        r.repo(), &merged[..7],
    ));
    // --no-ff: a merge commit whose parents are the old commit and the mission's, with git's own message.
    assert_eq!(git(&r.t.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]), format!("{merged} {head} {tip}"));
    assert_eq!(git(&r.t.repo, &["log", "-1", "--format=%s"]), format!("Merge branch '{branch}'"));
    assert_eq!(text(&r.t.repo.join("feature.txt")), "nuevo\n");
    assert_eq!(git(&r.t.repo, &["symbolic-ref", "--short", "HEAD"]), "main", "still on its branch");
    assert_eq!(git(&r.t.repo, &["status", "--porcelain", "--untracked-files=all"]), "");
    // Only main moved: the mission's branch and worktree stay, and no other branch appeared.
    assert_eq!(git(&r.t.repo, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]), format!("refs/heads/{branch} {tip}\nrefs/heads/main {merged}"));
    assert!(tree.join("feature.txt").is_file());
    assert_eq!(r.audit("aether_merge_mission"), [(true, "ok".to_owned())]);
    let audit = r.memory.audit_list(20).into_iter().find(|a| a.action_kind == "aether_merge_mission").unwrap();
    assert_eq!(audit.target_session.as_deref(), Some(format!("{} | main <- {branch} | {}", r.repo(), &tip[..7]).as_str()));
    let mission = row(&r, "m1");
    assert_eq!((mission["merged"].as_str(), mission["into"].as_str()), (Some(&merged[..7]), Some("main")), "{mission}");
    // Merged once: the branch has nothing new for main any more.
    let why = refused(&r, || merge(&r, "m1"));
    assert_eq!(why, format!("la rama {branch} no tiene commits que no estén ya en main: no hay nada que integrar"));
    assert_eq!(r.model_calls(), 0, "neither the command nor its yes reached the model");
}

#[test]
fn merge_refuses_an_unknown_mission_a_branch_with_nothing_new_and_uncommitted_work() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "m2");
    stopped(&r, "m2", &hosted);
    assert_eq!(refused(&r, || merge(&r, "zz")), "no hay ninguna misión «zz» en esta sesión; /missions las lista");
    assert_eq!(refused(&r, || merge(&r, "")), "falta decir qué misión: su id o su slug; /missions las lista");
    assert_eq!(refused(&r, || merge(&r, "m2")), format!("la rama {branch} no tiene commits que no estén ya en main: no hay nada que integrar"));
    // Committed work next to uncommitted work: only committed work is merged, so it waits for the commit.
    commit_file(&tree, "done.txt", "hecho\n");
    std::fs::write(tree.join("draft.txt"), "a medias\n").unwrap();
    assert_eq!(refused(&r, || merge(&r, "m2")), "el worktree de la misión tiene 1 cambio sin commitear (draft.txt); solo se integra lo commiteado: pídele al agente que haga commit (/send <agente> haz commit de tus cambios) y vuelve a intentarlo");
    std::fs::write(tree.join("README.md"), "# cambiado en la misión\n").unwrap();
    assert!(refused(&r, || merge(&r, "m2")).starts_with("el worktree de la misión tiene 2 cambios sin commitear (README.md, draft.txt)"));
    assert!(r.audit("aether_merge_mission").is_empty());
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn merge_refuses_a_source_with_tracked_changes_on_another_branch_or_mid_operation_but_not_for_untracked_files() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "m3");
    stopped(&r, "m3", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    // An untracked file of the source is not a change to a tracked file: it asks, and «no» runs nothing.
    std::fs::write(r.t.repo.join("notas.txt"), "mías\n").unwrap();
    assert!(matches!(merge(&r, "m3"), Direct::Asked(_)));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.audit("aether_merge_mission").is_empty(), "a «no» runs nothing and leaves no row");
    std::fs::remove_file(r.t.repo.join("notas.txt")).unwrap();
    std::fs::write(r.t.repo.join("README.md"), "# cambiado\n").unwrap();
    assert_eq!(refused(&r, || merge(&r, "m3")), "tu repositorio tiene 1 cambio sin commitear en main (README.md); solo integro en un árbol limpio: haz commit o guárdalos (git stash) y vuelve a intentarlo");
    git(&r.t.repo, &["add", "README.md"]);
    assert!(refused(&r, || merge(&r, "m3")).starts_with("tu repositorio tiene 1 cambio sin commitear en main (README.md)"), "a staged change too");
    git(&r.t.repo, &["reset", "-q", "--hard"]);
    git(&r.t.repo, &["switch", "-q", "-c", "otra"]);
    assert_eq!(refused(&r, || merge(&r, "m3")), "tu repositorio está en la rama otra y la misión salió de main: cambia tú a main (git switch main) y vuelve a intentarlo; yo no cambio de rama");
    git(&r.t.repo, &["switch", "-q", "main"]);
    let head = git(&r.t.repo, &["rev-parse", "HEAD"]);
    std::fs::write(r.t.repo.join(".git").join("MERGE_HEAD"), format!("{head}\n")).unwrap();
    assert_eq!(refused(&r, || merge(&r, "m3")), "tu repositorio tiene una integración (merge) a medias: termina esa operación o abórtala y vuelve a intentarlo");
    std::fs::remove_file(r.t.repo.join(".git").join("MERGE_HEAD")).unwrap();
    std::fs::create_dir(r.t.repo.join(".git").join("rebase-merge")).unwrap();
    assert_eq!(refused(&r, || merge(&r, "m3")), "tu repositorio tiene un rebase a medias: termina esa operación o abórtala y vuelve a intentarlo");
    std::fs::remove_dir(r.t.repo.join(".git").join("rebase-merge")).unwrap();
    assert!(matches!(merge(&r, "m3"), Direct::Asked(_)), "with all of that fixed it asks");
    assert!(r.audit("aether_merge_mission").is_empty());
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_merge_whose_branch_or_source_moved_after_the_question_merges_nothing_and_says_so() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "m4");
    stopped(&r, "m4", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let changed = "No pude hacerlo: tu repositorio o la rama de la misión cambiaron desde la pregunta; no integré nada: vuelve a pedir /merge para ver lo nuevo";
    // The agent (or anyone) committed again between the card and the yes.
    assert!(matches!(merge(&r, "m4"), Direct::Asked(_)));
    commit_file(&tree, "more.txt", "más\n");
    let before = snapshot(&r.t.repo);
    assert_eq!(r.aether.say("sí").unwrap().reply, changed);
    assert_eq!(snapshot(&r.t.repo), before);
    // The user committed in the source.
    assert!(matches!(merge(&r, "m4"), Direct::Asked(_)));
    commit_file(&r.t.repo, "mio.txt", "mío\n");
    let before = snapshot(&r.t.repo);
    assert_eq!(r.aether.say("sí").unwrap().reply, changed);
    assert_eq!(snapshot(&r.t.repo), before);
    // The worktree got uncommitted work: every precondition is read again.
    assert!(matches!(merge(&r, "m4"), Direct::Asked(_)));
    std::fs::write(tree.join("draft.txt"), "a medias\n").unwrap();
    let before = snapshot(&r.t.repo);
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("No pude hacerlo: el worktree de la misión tiene 1 cambio sin commitear (draft.txt)") && reply.ends_with("; no integré nada"), "{reply}");
    assert_eq!(snapshot(&r.t.repo), before);
    assert_eq!(r.audit("aether_merge_mission"), [(true, "failed".to_owned()), (true, "failed".to_owned()), (true, "failed".to_owned())], "each yes left its approved, failed row");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_conflicting_merge_is_aborted_and_leaves_the_repository_exactly_as_it_was() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "m5");
    stopped(&r, "m5", &hosted);
    commit_file(&tree, "README.md", "# de la misión\n");
    commit_file(&tree, "feature.txt", "nuevo\n");
    commit_file(&r.t.repo, "README.md", "# del usuario\n");
    std::fs::write(r.t.repo.join("notas.txt"), "mías, sin seguimiento\n").unwrap();
    assert!(matches!(merge(&r, "m5"), Direct::Asked(_)));
    let before = snapshot(&r.t.repo);
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, "No pude hacerlo: git merge encontró conflictos en README.md; lo aborté (git merge --abort), tu repositorio quedó exactamente como estaba y nada se integró: pídele al agente que integre main en su rama y resuelva los conflictos, y vuelve a pedir /merge");
    assert_eq!(snapshot(&r.t.repo), before, "the same commit, status, branches and worktrees");
    assert!(!r.t.repo.join(".git").join("MERGE_HEAD").exists(), "no merge is left half done");
    assert_eq!(text(&r.t.repo.join("README.md")), "# del usuario\n");
    assert_eq!(std::fs::read_to_string(r.t.repo.join("notas.txt")).unwrap(), "mías, sin seguimiento\n", "an untracked file is not touched at all");
    assert!(!r.t.repo.join("feature.txt").exists());
    assert!(git(&r.t.repo, &["rev-parse", &format!("refs/heads/{branch}")]).len() == 40, "the mission's branch stays");
    assert_eq!(r.audit("aether_merge_mission"), [(true, "failed".to_owned())]);
    assert_eq!(row(&r, "m5")["merged"], serde_json::Value::Null);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn merge_warns_while_the_agent_runs_and_refuses_a_mission_that_did_not_record_its_branch() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "m6");
    commit_file(&tree, "feature.txt", "nuevo\n");
    let Direct::Asked(question) = merge(&r, "m6") else { panic!("an alive agent is a warning, not a refusal") };
    assert!(question.contains(&format!("; ojo: su agente sigue activo (t-{hosted}) y solo se integra lo que ya está commiteado ahora. ¿Lo hago?")), "{question}");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    // Dispatched on a detached HEAD: there is no branch to integrate into.
    set_plan(&r, "m6", |p| p.source_branch = None);
    assert_eq!(refused(&r, || merge(&r, "m6")), "no sé de qué rama salió esta misión: tu repositorio no estaba en ninguna rama (HEAD suelto) cuando se despachó; intégrala tú con git");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_mission_merged_while_its_agent_ran_is_announced_as_integrated_when_it_ends() {
    let r = rig();
    // The watch only ends when the agent does, whatever the test's pace.
    *r.aether.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 200, max_ms: 600_000 };
    let (tree, _, hosted) = dispatched(&r, "m8");
    commit_file(&tree, "feature.txt", "nuevo\n");
    assert!(matches!(merge(&r, "m8"), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Integré"));
    let merged = git(&r.t.repo, &["rev-parse", "--short=7", "HEAD"]);
    stopped(&r, "m8", &hosted);
    let said: Vec<String> = r.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::Say { text, .. } = e { Some(text.clone()) } else { None }).collect();
    let report = said.iter().find(|s| s.starts_with("Misión «m8» con")).unwrap();
    assert!(report.ends_with(&format!("; su rama se integró en tu árbol con tu /merge (commit {merged}).")), "{report}");
    assert!(!report.contains("nada se integró"), "{report}");
}

#[test]
fn merge_and_discard_are_typed_commands_only_the_model_can_neither_run_nor_propose_them() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "m7");
    stopped(&r, "m7", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let before = snapshot(&r.t.repo);
    for tool in ["merge_mission", "discard_mission"] {
        // The model's tool table does not know them.
        let model = r.aether.run_tool(&Call { tool: tool.into(), args: serde_json::json!({ "mission": "m7" }) }, 4_000);
        assert!(matches!(&model, ToolOutcome::Result(text) if text.starts_with("refused: unknown tool")), "{tool}");
        // And a model's desktop proposal gets no token for them.
        let raw = RawProposal { title: "x".into(), target_session: format!("t-{hosted}"), action: tool.into(), payload: "m7".into(), explanation: String::new(), launch: LaunchOptions::default() };
        let (issued, _, auto) = r.aether.assistant.propose_with(&raw, None, false);
        assert!(issued.is_none() && auto.is_none(), "{tool}");
    }
    // An op nobody said yes to never runs, whoever hands it to `run_op`.
    for ask in [merge, discard] {
        let direct = ask(&r, "m7");
        assert!(matches!(direct, Direct::Asked(_)), "{direct:?}");
        let Some(Pending::Op { op, .. }) = r.aether.take_pending() else { panic!("an op is pending") };
        assert_eq!(r.aether.run_op(&op, false).unwrap_err(), "integrar o descartar una misión solo se hace desde un comando que escribiste, siempre con tu confirmación; no hice nada");
    }
    assert_eq!(snapshot(&r.t.repo), before);
    assert!(tree.join("feature.txt").is_file());
    assert!(r.audit("aether_merge_mission").is_empty() && r.audit("aether_discard_mission").is_empty(), "nothing ran, nothing is audited");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn discard_is_refused_while_the_agent_runs() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "d1");
    let why = refused(&r, || discard(&r, "d1"));
    assert_eq!(why, format!("el agente de la misión «d1» sigue activo (t-{hosted}): detén el agente primero con /stop t-{hosted} y vuelve a pedir /discard"));
    assert!(tree.is_dir() && git(&r.t.repo, &["rev-parse", &format!("refs/heads/{branch}")]).len() == 40);
    assert!(r.audit("aether_discard_mission").is_empty());
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn discard_with_nothing_to_lose_takes_a_plain_yes_and_deletes_only_that_missions_worktree_and_branch() {
    let r = rig();
    let (other_tree, other_branch, _) = dispatched(&r, "d3");
    let (tree, branch, hosted) = dispatched(&r, "d2");
    stopped(&r, "d2", &hosted);
    git(&r.t.repo, &["branch", "keep"]);
    let head = git(&r.t.repo, &["rev-parse", "HEAD"]);
    let Direct::Asked(question) = discard(&r, "d2") else { panic!("asks") };
    assert_eq!(question, format!(
        "Para esto necesito tu OK: voy a descartar la misión «d2»: borrar su worktree {} (git worktree remove --force) y su rama {branch} (git branch -D) en {}; no se pierde nada: sus commits ya están en otra rama y no tiene cambios sin commitear; no toco tu árbol, tus otras ramas ni tus terminales. ¿Lo hago? (responde sí o no)",
        tree.to_string_lossy(), r.repo(),
    ));
    assert!(tree.is_dir(), "nothing before the yes");
    assert!(r.audit("aether_discard_mission").is_empty());
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, format!("Hecho. Descarté la misión «d2»: borré su worktree {} y su rama {branch}. Tu árbol, tus otras ramas y tus terminales no se tocaron.", tree.to_string_lossy()));
    assert!(!tree.exists(), "its worktree is gone");
    // Exactly its branch went: main, keep and the other mission's branch stay with their commits.
    let base = git(&other_tree, &["rev-parse", "HEAD"]);
    assert_eq!(git(&r.t.repo, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]), format!("refs/heads/{other_branch} {base}\nrefs/heads/keep {head}\nrefs/heads/main {head}"));
    assert!(other_tree.is_dir(), "the other mission's worktree stays (and so does the folder that holds it)");
    assert_eq!(git(&r.t.repo, &["worktree", "list", "--porcelain"]).lines().filter(|l| l.starts_with("worktree ")).count(), 2);
    assert_eq!((git(&r.t.repo, &["rev-parse", "HEAD"]), git(&r.t.repo, &["status", "--porcelain", "--untracked-files=all"])), (head, String::new()), "the user's tree is untouched");
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
    let mission = row(&r, "d2");
    assert_eq!((mission["discarded"].as_bool(), mission["state"].as_str()), (Some(true), Some("descartada con /discard: su worktree y su rama se borraron")), "{mission}");
    assert_eq!(refused(&r, || discard(&r, "d2")), "la misión «d2» ya se descartó");
    assert_eq!(refused(&r, || merge(&r, "d2")), "la misión «d2» ya se descartó: su rama ya no existe");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn discard_that_would_lose_commits_or_uncommitted_work_needs_the_exact_phrase() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "d4");
    stopped(&r, "d4", &hosted);
    commit_file(&tree, "work.txt", "trabajo\n");
    std::fs::write(tree.join("draft.txt"), "a medias\n").unwrap();
    let Direct::Asked(question) = discard(&r, "d4") else { panic!("asks") };
    let lost = "1 commit que ninguna otra rama tiene y 1 cambio sin commitear (draft.txt)";
    assert!(question.starts_with(&format!("⚠ Esto es peligroso (se pierden {lost}; no se puede deshacer desde aquí): voy a descartar la misión «d4»")), "{question}");
    assert!(question.contains(&format!("; se perderán {lost};")) && question.ends_with(&format!("Para autorizarlo escribe exactamente {MAX_PHRASE}; o «no» para cancelar.")), "{question}");
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Esto es peligroso (") && reply.contains(&format!("escribe exactamente {MAX_PHRASE}")), "a plain yes is not enough: {reply}");
    assert!(tree.join("draft.txt").is_file() && r.aether.question_expires().is_some(), "nothing was deleted and the question still waits");
    let reply = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert_eq!(reply, format!("Hecho. Descarté la misión «d4»: borré su worktree {} y su rama {branch}. Se perdieron {lost}. Tu árbol, tus otras ramas y tus terminales no se tocaron.", tree.to_string_lossy()));
    assert!(!tree.exists() && !r.t.root.join("proj-worktrees").exists(), "the worktree and the folder it left empty are gone");
    assert_eq!(git(&r.t.repo, &["for-each-ref", "--format=%(refname)", "refs/heads"]), "refs/heads/main");
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_discard_is_checked_again_after_the_yes_and_never_deletes_what_is_not_the_missions_own() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "d5");
    stopped(&r, "d5", &hosted);
    // Uncommitted work appeared between the card (nothing to lose) and the yes.
    assert!(matches!(discard(&r, "d5"), Direct::Asked(q) if q.starts_with("Para esto necesito tu OK")));
    std::fs::write(tree.join("nuevo.txt"), "recién\n").unwrap();
    let before = snapshot(&r.t.repo);
    assert_eq!(r.aether.say("sí").unwrap().reply, "No pude hacerlo: la misión cambió desde la pregunta (commits o cambios nuevos); no borré nada: vuelve a pedir /discard para ver lo que se perdería");
    assert_eq!(snapshot(&r.t.repo), before);
    assert!(tree.join("nuevo.txt").is_file());
    std::fs::remove_file(tree.join("nuevo.txt")).unwrap();
    // The agent came back between the card and the yes.
    assert!(matches!(discard(&r, "d5"), Direct::Asked(_)));
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == hosted).unwrap().alive = true;
    assert_eq!(r.aether.say("sí").unwrap().reply, format!("No pude hacerlo: el agente de la misión «d5» sigue activo (t-{hosted}): detén el agente primero con /stop t-{hosted} y vuelve a pedir /discard; no borré nada"));
    assert!(tree.is_dir());
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == hosted).unwrap().alive = false;
    assert_eq!(r.audit("aether_discard_mission"), [(true, "failed".to_owned()), (true, "failed".to_owned())]);
    // A plan that points at the user's repository, or at a branch that is not the mission's, is never offered.
    let not_own = "la carpeta de la misión ya no es el worktree que AETHER creó para ella (falta, se movió o cambió de rama); no borro nada";
    let path = tree.clone();
    let repo = r.t.repo.clone();
    set_plan(&r, "d5", |p| p.path = repo.clone());
    assert_eq!(refused(&r, || discard(&r, "d5")), not_own);
    set_plan(&r, "d5", |p| p.path = path.clone());
    set_plan(&r, "d5", |p| p.branch = "main".into());
    assert_eq!(refused(&r, || discard(&r, "d5")), not_own);
    set_plan(&r, "d5", |p| p.branch = branch.clone());
    // The worktree moved to another branch: no longer the mission's.
    git(&tree, &["switch", "-q", "-c", "ajena"]);
    assert_eq!(refused(&r, || discard(&r, "d5")), not_own);
    assert!(tree.is_dir() && r.t.repo.join("README.md").is_file());
    assert_eq!(r.model_calls(), 0);
}
