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
    assert!(matches!(r.direct("dispatch_mission", serde_json::json!({ "repo": r.repo(), "task": "agrega un test", "slug": slug })), Direct::Answer(text) if text.contains("Creé el worktree")));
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

#[test]
fn mission_question_requires_confirmation_and_only_reads_a_dated_bound_reply() {
    use serde_json::json;
    let r = rig();
    let (_, _, hosted) = dispatched(&r, "pregunta");
    assert!(wait_for(|| r.writes().contains(&format!("{hosted}:\r"))), "{:?}", r.writes());
    let other = String::from("a2"); // Another hosted agent in the same project.
    for (id, session) in [(&hosted, "bound"), (&other, "other")] {
        let mut sessions = r.host.sessions.lock().unwrap();
        let s = sessions.iter_mut().find(|s| &s.id == id).unwrap();
        s.linked_session_id = Some(session.into());
        s.program = "gentle-shell".into();
    }
    *r.aether.transcript_roots.lock().unwrap() = Some(vec![r.t.root.clone()]);
    let ask = |args| r.direct("ask_mission_agent", args);
    let question = json!({"mission":"pregunta","question":"¿Por qué cambiaste la prueba?"});
    let mission_id = r.aether.missions.lock().unwrap().iter().find(|m| m.hosted == hosted).unwrap().request.id.clone();
    let read = || r.direct("mission_followups", json!({"mission":"pregunta"}));
    let before = r.writes();
    r.autonomy(true);
    assert_eq!(read(), Direct::Answer("[]".into()));
    assert!(matches!(ask(json!({"mission":"pregunta","question":"¿Por qué?","approved":true})), Direct::Refused(_)));
    assert_eq!(ask(json!({"mission":"desconocida","question":"¿Por qué?"})), Direct::Refused("no encuentro la misión; usa su id de mission_status".into()));
    let generic = || r.direct("message_agent", json!({"target":format!("t-{hosted}"),"text":format!("[Aether: pregunta posterior de la misión {mission_id}] ¿Por qué?")}));
    assert_eq!(generic(), Direct::Refused("las preguntas posteriores de misión requieren ask_mission_agent".into()));
    let link = |terminal: &str, session: Option<&str>| {
        r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == terminal).unwrap().linked_session_id = session.map(str::to_owned);
    };
    let unbound = Direct::Refused("no hay un único agente activo identificado para esa misión".into());
    link(&hosted, None);
    assert_eq!(ask(question.clone()), unbound);
    link(&hosted, Some("bound"));
    link(&other, Some("bound"));
    assert_eq!(ask(question.clone()), unbound);
    link(&other, Some("other"));
    r.model.2.lock().unwrap().push_back(json!({"calls":[{"tool":"ask_mission_agent","args":question.clone()}]}).to_string());
    let proposal = r.aether.say("Pregúntale al agente de la misión pregunta por qué cambió la prueba.").unwrap().reply;
    assert!(proposal.contains("¿Por qué cambiaste la prueba?"), "{proposal}");
    assert_eq!(r.writes(), before);
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert_eq!(r.writes(), before);
    assert!(r.audit("ask_mission_agent").is_empty());
    assert!(matches!(ask(question.clone()), Direct::Asked(_)));
    link(&hosted, Some("replacement"));
    assert!(r.aether.say("sí").unwrap().reply.contains("cambió"));
    assert_eq!(r.writes(), before);
    assert!(r.audit("ask_mission_agent").is_empty());
    link(&hosted, Some("bound"));
    *r.host.tail.lock().unwrap() = vec!["❯ borrador sin enviar".into()];
    assert!(matches!(ask(question.clone()), Direct::Asked(_)));
    let held = r.aether.say("sí").unwrap().reply;
    assert!(held.contains("entrada vacía"), "{held}");
    assert_eq!(r.writes(), before);
    *r.host.tail.lock().unwrap() = vec!["❯".into()];
    assert!(matches!(ask(question), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let writes = r.writes();
    let sent = writes[before.len()].strip_prefix(&format!("{hosted}:")).unwrap();
    assert!(sent.starts_with(&format!("[Aether: pregunta posterior de la misión {mission_id}]")));
    assert_eq!(writes[before.len() + 1..], [format!("{hosted}:\r")]);
    assert_eq!(r.audit("ask_mission_agent"), [(true, "ok".into())]);
    assert_eq!(read(), Direct::Answer("[]".into()));
    let transcript = |session: &str, prompt: &str, answer: &str| {
        let date = |s| crate::timeutil::parse_iso_ms(s).unwrap();
        let rows = [json!({"type":"session","id":session}),
            json!({"type":"message","id":"prompt","message":{"timestamp":date("2099-05-01T12:00:01Z"),"role":"user","content":prompt}}),
            json!({"type":"message","id":"answer","parentId":"prompt","message":{"timestamp":date("2099-05-01T12:00:02Z"),"role":"assistant","content":[{"type":"text","text":answer}]}})];
        std::fs::write(r.t.root.join(format!("{session}.jsonl")), rows.map(|row| row.to_string()).join("\n") + "\n").unwrap();
    };
    transcript("other", sent, "Explicación de otra misión");
    transcript("bound", "Otro encargo", "Respuesta a otro encargo");
    assert_eq!(read(), Direct::Answer("[]".into()));
    transcript("bound", sent, "Porque la prueba no cubría el caso.");
    let Direct::Answer(text) = read() else { panic!("expected follow-ups") };
    let result: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(result[0]["kind"], "explicación posterior");
    assert_eq!(result[0]["answeredAt"], "2099-05-01T12:00:02Z");
    assert_eq!(result[0]["text"], "Porque la prueba no cubría el caso.");
    r.aether.missions.lock().unwrap().clear();
    assert_eq!(r.direct("mission_followups", json!({"mission": mission_id})), Direct::Answer(text));
    assert_eq!(r.writes(), writes);
}

fn commit_file(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", "--", name]);
    git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

/// Everything a refused or failed command must leave as it was: the commit, the status (ignored files included), every
/// ref with its commit and every worktree with its commit. Of the source repository, or of a mission's worktree.
fn snapshot(repo: &Path) -> Vec<String> {
    vec![
        git(repo, &["rev-parse", "HEAD"]),
        git(repo, &["status", "--porcelain", "--untracked-files=all"]),
        git(repo, &["status", "--porcelain=v2", "--ignored"]),
        git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"]),
        git(repo, &["worktree", "list", "--porcelain"]),
    ]
}

/// The git runner of the dispatch, which once armed makes that many commits on the mission's branch right before
/// `git merge` runs (`late-1.txt`, `late-2.txt`, …): the race between the check after the yes and the merge itself.
struct CommitsBeforeMerge { tree: std::sync::Mutex<Option<(PathBuf, usize)>>, made: std::sync::Mutex<usize> }

impl workspace::Runner for CommitsBeforeMerge {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if args.first().is_some_and(|a| a == "merge") && args.iter().any(|a| a == "--no-ff") {
            if let Some((tree, n)) = self.tree.lock().unwrap().take() {
                for _ in 0..n {
                    let k = { let mut made = self.made.lock().unwrap(); *made += 1; *made };
                    commit_file(&tree, &format!("late-{k}.txt"), "tarde\n");
                }
            }
        }
        workspace::SystemRunner.run(program, args, cwd)
    }
}

/// A file git checked out, with its line endings as committed (git may write CRLF on Windows, `core.autocrlf`).
fn text(path: &Path) -> String { std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") }

fn merge(r: &Rig, mission: &str) -> Direct { r.direct("merge_mission", serde_json::json!({ "mission": mission })) }
fn discard(r: &Rig, mission: &str) -> Direct { r.direct("discard_mission", serde_json::json!({ "mission": mission })) }
fn resolve(r: &Rig, mission: &str) -> Direct { r.direct("resolve_mission", serde_json::json!({ "mission": mission })) }

#[test]
fn typed_merge_reviews_recorded_handoff_and_real_diff_before_asking_without_mutating() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "review-me");
    stopped(&r, "review-me", &hosted);
    std::fs::create_dir_all(tree.join("src")).unwrap();
    commit_file(&tree, "src/lib.rs", "pub fn reviewed() -> bool { true }\n");

    let id = r.aether.missions.lock().unwrap().iter().find(|m| m.hosted == hosted).unwrap().request.id.clone();
    let handoff_root = r.t.root.join("mission-review-handoffs");
    let handoff_path = handoff_root.join("aether").join("handoffs").join(format!("{id}.md"));
    std::fs::create_dir_all(handoff_path.parent().unwrap()).unwrap();
    std::fs::write(&handoff_path, format!("# Handoff\n\n## acceptance\n\nDo not expose token=supersecretvalue. Verify `src/lib.rs` returns true.\n\n## finish\n\nDone.\n")).unwrap();
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(handoff_root));
    let pointer = format!("{} ", crate::aether::agents::HANDOFF_TASK)
        + &handoff_path.to_string_lossy();
    r.aether.missions.lock().unwrap().iter_mut().find(|m| m.request.id == id).unwrap().request.task = pointer;

    let base_before = git(&r.t.repo, &["rev-parse", "HEAD"]);
    let branch_before = git(&tree, &["rev-parse", "HEAD"]);
    let prompt_count = r.model.1.lock().unwrap().len();
    let result = merge(&r, "review-me");

    let Direct::Asked(question) = result else { panic!("merge asks after review: {result:?}") };
    let prompt = r.model.1.lock().unwrap().get(prompt_count).cloned().expect("a fresh reviewer inference");
    assert_eq!(r.model_calls(), 1, "the direct `/merge` runs one separate review inference, not another chat/tool turn");
    assert!(prompt.contains("Verify `src/lib.rs` returns true"), "recorded acceptance reaches the reviewer");
    assert!(prompt.contains("pub fn reviewed() -> bool"), "the real mission diff reaches the reviewer");
    assert!(!prompt.contains("supersecretvalue"), "handoff secrets are masked before inference");
    assert!(prompt.contains("truncated") || prompt.contains("complete within the captured bounds"));
    assert!(question.contains("Revisión independiente") && card(&r).contains("Revisión independiente"), "review is visible before the yes");
    assert_eq!(git(&r.t.repo, &["rev-parse", "HEAD"]), base_before, "asking must not integrate");
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]), branch_before, "review must not modify the mission branch");
    assert!(r.audit("aether_merge_mission").is_empty(), "asking is not an integration audit");
}

// handoffs-con-contexto D9: a handoff may carry no `## acceptance`, and the user's request attached after `## finish`
// may quote that heading. Only the brief's own section is the criteria; with none, the reviewer gets the objective.
#[test]
fn typed_merge_review_never_takes_its_criteria_from_what_follows_finish() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "sin-criterios");
    stopped(&r, "sin-criterios", &hosted);
    commit_file(&tree, "notas.txt", "ordenadas\n");

    let id = r.aether.missions.lock().unwrap().iter().find(|m| m.hosted == hosted).unwrap().request.id.clone();
    let handoff_root = r.t.root.join("mission-review-handoffs");
    let handoff_path = handoff_root.join("aether").join("handoffs").join(format!("{id}.md"));
    std::fs::create_dir_all(handoff_path.parent().unwrap()).unwrap();
    std::fs::write(&handoff_path, "# AETHER handoff\n\n## objective\n\nOrdenar las notas.\n\n## finish\n\nDone.\n\n## user_request\n\n~~~\nPega esto en el README:\n## acceptance\nQUOTED_BY_THE_REQUEST\n~~~\n").unwrap();
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(handoff_root));
    {
        let mut missions = r.aether.missions.lock().unwrap();
        let mission = missions.iter_mut().find(|m| m.request.id == id).unwrap();
        mission.request.task = format!("{} {}", crate::aether::agents::HANDOFF_TASK, handoff_path.to_string_lossy());
        mission.request.motive = Some(crate::aether::dispatch::tools::Motive { objective: "Ordenar las notas".into(), why: String::new() });
    }

    let prompt_count = r.model.1.lock().unwrap().len();
    let result = merge(&r, "sin-criterios");
    assert!(matches!(result, Direct::Asked(_)), "merge asks after review: {result:?}");
    let prompt = r.model.1.lock().unwrap().get(prompt_count).cloned().expect("a fresh reviewer inference");
    assert!(prompt.contains("Acceptance criteria were not recorded as a section. Recorded mission objective: Ordenar las notas"), "{prompt}");
    assert!(!prompt.contains("QUOTED_BY_THE_REQUEST"), "{prompt}");
}

/// The prompt the reviewer of a mission receives when its recorded handoff is `markdown`.
fn review_prompt_for(markdown: &str) -> String {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "criterios");
    stopped(&r, "criterios", &hosted);
    commit_file(&tree, "notas.txt", "ordenadas\n");

    let id = r.aether.missions.lock().unwrap().iter().find(|m| m.hosted == hosted).unwrap().request.id.clone();
    let handoff_root = r.t.root.join("mission-review-handoffs");
    let handoff_path = handoff_root.join("aether").join("handoffs").join(format!("{id}.md"));
    std::fs::create_dir_all(handoff_path.parent().unwrap()).unwrap();
    std::fs::write(&handoff_path, markdown).unwrap();
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(handoff_root));
    {
        let mut missions = r.aether.missions.lock().unwrap();
        let mission = missions.iter_mut().find(|m| m.request.id == id).unwrap();
        mission.request.task = format!("{} {}", crate::aether::agents::HANDOFF_TASK, handoff_path.to_string_lossy());
        mission.request.motive = Some(crate::aether::dispatch::tools::Motive { objective: "Documentar el formato".into(), why: String::new() });
    }

    let prompt_count = r.model.1.lock().unwrap().len();
    let result = merge(&r, "criterios");
    assert!(matches!(result, Direct::Asked(_)), "merge asks after review: {result:?}");
    let prompts = r.model.1.lock().unwrap();
    prompts.get(prompt_count).cloned().expect("a fresh reviewer inference")
}

// handoffs-con-contexto D9: the model's texts are written as it sent them and the request is quoted whole. A brief about
// handoffs may list their headings, and a request may paste a whole handoff: neither hides the brief's own criteria
// from the reviewer, and neither passes for them.
#[test]
fn typed_merge_review_reads_the_briefs_own_acceptance_whatever_its_texts_quote() {
    let quoting_brief = "# AETHER handoff\n\n## objective\n\nDocumentar el formato.\n\n## context\n\nUn handoff tiene estas secciones:\n## objective\n## acceptance\nQUOTED_BY_THE_BRIEF\n## finish\n\n## acceptance\n\nREAL_CRITERIA\n\n## finish\n\nDone.\n";
    let prompt = review_prompt_for(quoting_brief);
    assert!(prompt.contains("REAL_CRITERIA") && !prompt.contains("QUOTED_BY_THE_BRIEF"), "{prompt}");
    // The request's fence is longer than any run of tildes inside it, so a shorter fence it quotes closes nothing.
    let quoting_request = format!("{quoting_brief}\n## user_request\n\n~~~~\nMira este handoff:\n## acceptance\nQUOTED_BY_THE_REQUEST\n## finish\n~~~\ncon una valla corta dentro\n~~~~\n");
    let prompt = review_prompt_for(&quoting_request);
    assert!(prompt.contains("REAL_CRITERIA") && !prompt.contains("QUOTED_BY_THE_REQUEST") && !prompt.contains("QUOTED_BY_THE_BRIEF"), "{prompt}");
}

#[test]
fn resolve_refuses_missing_and_nonconflicting_missions_without_a_card() {
    let r = rig();
    let (tree, _, host) = dispatched(&r, "clean");
    stopped(&r, "clean", &host);
    commit_file(&tree, "README.md", "# clean\n");
    assert_eq!(refused(&r, || resolve(&r, "missing")), "no hay ninguna misión «missing» en esta sesión; /missions las lista");
    assert!(refused(&r, || resolve(&r, "clean")).contains("no hay conflictos"));
    assert!(r.audit("aether_resolve_mission").is_empty());
}

#[derive(Clone, Copy, PartialEq)]
enum ResolutionCase { Both, SilentDrop, DeclaredDrop, NoDropReason, Duplicate, Markers, MovedMarkers, Setext, WrongParents }

fn resolve_case(case: ResolutionCase) {
    use ResolutionCase::*;
    let accepted = matches!(case, Both | DeclaredDrop | Setext);
    const COMMON: &str = "\nUnchanged section\n-----------------\n# alpha\n";
    const SETEXT: &str = "# alpha\n# beta\n\nHeading\n=======\n";
    let r = rig();
    std::fs::create_dir(r.t.repo.join(".aether")).unwrap();
    commit_file(&r.t.repo, ".aether/project.json", r#"{"verify":{"full":[{"run":"git diff --cached --check"}]}}"#);
    if case == Markers { commit_file(&r.t.repo, ".gitattributes", "README.md conflict-marker-size=4\n"); }
    if case == Duplicate { commit_file(&r.t.repo, "README.md", &format!("# original\n{COMMON}")); }
    let (alpha, _, a) = dispatched(&r, "alpha");
    let (beta, _, b) = dispatched(&r, "beta");
    stopped(&r, "alpha", &a);
    stopped(&r, "beta", &b);
    let suffix = if case == Duplicate { COMMON } else { "" };
    commit_file(&alpha, "README.md", &format!("# alpha\n{suffix}"));
    commit_file(&beta, "README.md", &format!("# beta\n{suffix}"));
    assert!(matches!(merge(&r, "alpha"), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Integré"));
    let before = snapshot(&r.t.repo);
    let original = git(&beta, &["rev-parse", "HEAD"]);
    assert!(matches!(merge(&r, "beta"), Direct::Asked(_)));
    let reply = r.aether.say("sí").unwrap().reply;
    let offer = reply.contains("/resolve beta");
    assert_eq!(snapshot(&r.t.repo), before);
    // Enter runs the simulated resolver's Git commands synchronously. Give them the
    // same window as wait_for_integrator_test, not the short terminal watch timeout.
    r.aether.settle.lock().unwrap().max_ms = 40_000;
    *r.host.on_submit.lock().unwrap() = Some(Box::new(move |_, tree| {
        assert!(text(&tree.join("README.md")).contains("<<<<"));
        if case == WrongParents { git(tree, &["merge", "--abort"]); }
        let resolved = match case {
            Both | WrongParents | MovedMarkers => "# alpha\n# beta\n",
            SilentDrop | DeclaredDrop | NoDropReason | Duplicate => "# beta\n",
            Markers => "<<<< HEAD\n# beta\n====\n# alpha\n>>>> base\n",
            Setext => SETEXT,
        };
        std::fs::write(tree.join("README.md"), format!("{resolved}{suffix}")).unwrap();
        git(tree, &["add", "README.md"]);
        if !matches!(case, Markers | MovedMarkers | Setext) { assert_eq!(git(tree, &["diff", "--cached", "--check"]), ""); }
        if case == MovedMarkers {
            std::fs::write(tree.join("notes.md"), "<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> base\n").unwrap();
            git(tree, &["add", "notes.md"]);
        }
        match case {
            DeclaredDrop => { git(tree, &["commit", "-q", "-m", "resuelve", "-m", "Aether-Drop: base README.md\nAether-Drop-Reason: base README.md | La decisión alfa queda en la sección de beta."]); }
            NoDropReason => { git(tree, &["commit", "-q", "-m", "resuelve", "-m", "Aether-Drop: base README.md"]); }
            _ => { git(tree, &["commit", "-q", "-m", "resuelve"]); }
        }
    }));
    let result = resolve(&r, "beta");
    assert!(matches!(&result, Direct::Asked(_)), "{result:?}");
    assert!(offer, "{reply}");
    let what = card(&r);
    for expected in ["README.md", "# alpha", "# beta", "conserva la intención de ambos lados", ".aether/project.json"] {
        assert!(what.contains(expected), "missing {expected}: {what}");
    }
    assert_eq!(snapshot(&r.t.repo), before);
    assert!(r.audit("aether_resolve_mission").is_empty());
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("segundo plano"), "{reply}");
    let result = || r.events.lock().unwrap().iter().find_map(|e| match e {
        AetherEvent::IntegratorResult { text } if text.starts_with("Integrador «beta»:") => Some(text.clone()),
        _ => None,
    });
    assert!(wait_for_integrator_test(|| result().is_some()), "no final integrator report");
    let result = result().unwrap();
    assert!(result.contains("README.md"), "{result}");
    assert_eq!(git(&r.t.repo, &["rev-parse", "HEAD"]), before[0]);
    assert_eq!(git(&beta, &["rev-parse", "HEAD"]), original);
    assert_eq!(git(&beta, &["status", "--porcelain"]), "");
    assert_eq!(git(&r.t.repo, &["status", "--porcelain"]), before[1]);
    assert_eq!(r.audit("aether_merge_mission"), [(true, "failed".into()), (true, "ok".into())]);
    assert_eq!(r.audit("aether_resolve_mission"), [(true, if accepted { "ok" } else { "failed" }.into())], "{result}");
    if accepted {
        assert!(result.contains("/merge resolve-beta"), "{result}");
        assert_eq!(row(&r, "beta")["resolution"], "resolve-beta");
        assert_eq!(row(&r, "resolve-beta")["resolves"], "beta");
        assert!(matches!(merge(&r, "resolve-beta"), Direct::Asked(_)));
        assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Integré"));
        let expected = match case { DeclaredDrop => "# beta\n", Setext => SETEXT, _ => "# alpha\n# beta\n" };
        assert_eq!(text(&r.t.repo.join("README.md")), expected);
    } else {
        let reason = match case {
            Markers => "marcadores de conflicto en README.md", MovedMarkers => "marcadores de conflicto en notes.md",
            WrongParents => "sus padres no son exactamente", NoDropReason => "falta una explicación", _ => "faltan líneas",
        };
        assert!(result.contains(reason) && !result.contains("/merge"), "{result}");
        assert!(matches!(merge(&r, "resolve-beta"), Direct::Refused(_)));
    }
    assert_eq!(r.model_calls(), 2 + usize::from(accepted), "review alpha, beta and only an accepted resolution");
}

#[test]
fn resolve_conflicting_missions_and_merge_verified_resolution() { resolve_case(ResolutionCase::Both); }

#[test]
fn resolve_rejects_a_silent_loss_of_one_side() { resolve_case(ResolutionCase::SilentDrop); }

#[test]
fn resolve_accepts_an_explicitly_declared_side() { resolve_case(ResolutionCase::DeclaredDrop); }

#[test]
fn resolve_rejects_even_custom_width_conflict_markers() { resolve_case(ResolutionCase::Markers); }

#[test]
fn resolve_rejects_the_wrong_commit_parents_even_when_all_lines_are_present() { resolve_case(ResolutionCase::WrongParents); }

#[test]
fn resolve_correction_rejects_an_unchanged_duplicate_in_place_of_a_lost_addition() { resolve_case(ResolutionCase::Duplicate); }

#[test]
fn resolve_correction_rejects_a_drop_with_no_explanation() { resolve_case(ResolutionCase::NoDropReason); }

#[test]
fn resolve_correction_rejects_markers_moved_to_another_file() { resolve_case(ResolutionCase::MovedMarkers); }

#[test]
fn resolve_correction_allows_a_markdown_setext_underline() { resolve_case(ResolutionCase::Setext); }

// The Windows full suite can have dozens of concurrent Git processes; this wait is for the verified outcome, not a UI deadline.
fn wait_for_integrator_test(f: impl Fn() -> bool) -> bool {
    (0..1_600).any(|_| {
        if f() { return true; }
        std::thread::sleep(Duration::from_millis(25));
        false
    })
}

fn active_integrator(screen: Option<Vec<String>>) -> (Rig, std::path::PathBuf, crate::terminal::protocol::SessionInfo) {
    let r = rig();
    r.memory.attach_hidden(&r.store.hidden());
    *r.aether.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 120_000, max_ms: 180_000 };
    let (tree, _, host) = dispatched(&r, "beta");
    stopped(&r, "beta", &host);
    commit_file(&tree, "README.md", "# beta\n");
    commit_file(&r.t.repo, "README.md", "# alpha\n");
    let (other, _, _) = dispatched(&r, "other");
    assert!(other.exists());
    if let Some(screen) = screen { *r.host.tail.lock().unwrap() = screen; }
    assert!(matches!(resolve(&r, "beta"), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.contains("segundo plano"));
    let terminal = || r.host.sessions.lock().unwrap().iter().find(|s| std::path::Path::new(&s.cwd).ends_with("resolve-beta")).cloned();
    assert!(wait_for_integrator_test(|| terminal().is_some()));
    let session = terminal().unwrap();
    let mut event = AgentEvent::new(Agent::Claude, "internal-beta", crate::collector::now_ms(), Kind::Prompt);
    event.project = Some(session.cwd.clone());
    r.store.push(event);
    (r, tree, session)
}

#[test]
fn resolve_internal_agent_is_not_counted_or_targetable() {
    let (r, _, s) = active_integrator(None);
    let Direct::Answer(answer) = r.direct("terminal_agents", serde_json::json!({})) else { panic!("/agents") };
    assert!(!answer.contains(&s.cwd) && !answer.contains(&format!("t-{}", s.id)), "{answer}");
    assert!(crate::assistant::session_rows(&r.store.snapshot()).iter().all(|row| row.id != "internal-beta"));
    assert!(r.aether.resolve_terminal(&s.id).is_err());
    assert!(matches!(r.direct("message_agent", serde_json::json!({"target":s.id,"text":"hola"})), Direct::Refused(_)));
    *r.host.kill_result.lock().unwrap() = Some(Ok(1));
    r.aether.stop_all();
    assert!(wait_for(|| !r.audit("aether_resolve_end").is_empty()));
    assert_eq!(r.audit("aether_resolve_stop"), [(true, "ok".into())]);
}

#[test]
fn resolve_waits_at_trust_without_writing_and_does_not_cap_missions() {
    let (r, _, s) = active_integrator(Some(vec!["sk-proj-abcdefghijklmnop1234".into(), "Do you trust the files in this folder?".into(), "1. Yes, proceed".into()]));
    let status = || match r.direct("integrator_status", serde_json::json!({})) { Direct::Answer(text) => text, other => panic!("{other:?}") };
    assert!(wait_for(|| status().contains("necesita tu respuesta")));
    let status = status();
    assert!(status.contains("/integrator-prompt") && status.contains("Do you trust") && !status.contains("abcdefghijklmnop1234"), "{status}");
    assert!(matches!(r.direct("integrator_prompt", serde_json::json!({"mission":"beta"})), Direct::Answer(a) if a.contains(&s.id)));
    assert!(!r.writes().iter().any(|w| w.starts_with(&format!("{}:", s.id))));
    assert!(refused(&r, || resolve(&r, "beta")).contains("ya hay una operación en segundo plano"));
    assert!(matches!(r.direct("dispatch_mission", serde_json::json!({ "repo": r.repo(), "task": "agrega un test", "slug": "second" })), Direct::Answer(_)));
    // The integrator, "other" and "second" already run: a fourth at once is not refused by count.
    assert!(matches!(r.direct("dispatch_mission", serde_json::json!({ "repo": r.repo(), "task": "agrega un test", "slug": "third" })), Direct::Answer(_)));
    *r.host.kill_result.lock().unwrap() = Some(Ok(1));
    r.aether.stop_all();
    assert!(wait_for(|| r.writes().contains(&format!("kill {}", s.id))));
    assert!(wait_for(|| !r.audit("aether_resolve_end").is_empty()));
}

#[test]
fn resolve_correction_hides_a_linked_session_even_without_a_project() {
    let (r, _, s) = active_integrator(Some(vec!["Do you trust the files in this folder?".into()]));
    let id = "linked-integrator-without-project";
    r.host.sessions.lock().unwrap().iter_mut().find(|t| t.id == s.id).unwrap().linked_session_id = Some(id.into());
    // Let the worker observe the host link before sending the first event for this session. No prior event can
    // teach EventStore a project for it, so folder-only filtering cannot hide it.
    let polls = r.host.tail_reads.load(Ordering::SeqCst);
    assert!(wait_for(|| r.host.tail_reads.load(Ordering::SeqCst) >= polls + 2));
    r.store.push(AgentEvent::new(Agent::Claude, id, crate::collector::now_ms(), Kind::PermissionRequest));
    *r.host.kill_result.lock().unwrap() = Some(Ok(1));
    r.aether.stop_all();
    assert!(wait_for(|| !r.audit("aether_resolve_end").is_empty()));
    assert!(crate::assistant::session_rows(&r.store.snapshot()).iter().all(|row| row.id != id));
    assert!(matches!(r.direct("work_alerts", serde_json::json!({})), Direct::Answer(a) if !a.contains(id)));
    assert!(r.memory.hidden_agents().is_empty(), "not a user visibility flag");
}

#[test]
fn resolve_correction_failed_stop_keeps_the_live_terminal_and_repo_reserved_for_retry() {
    let (r, tree, s) = active_integrator(Some(vec!["Do you trust the files in this folder?".into()]));
    let state = |dir: &Path| (git(dir, &["rev-parse", "HEAD"]), git(dir, &["status", "--porcelain"]));
    let before = (state(&r.t.repo), state(&tree));
    let status = || match r.direct("integrator_status", serde_json::json!({})) { Direct::Answer(text) => text, other => panic!("{other:?}") };
    *r.host.kill_result.lock().unwrap() = Some(Err(TermError::io()));
    r.aether.stop_all();
    assert!(wait_for(|| r.events.lock().unwrap().iter().any(|event| match event {
        AetherEvent::Integrator { body, .. } | AetherEvent::IntegratorResult { text: body } => body.contains("no pude detener"),
        _ => false,
    })), "the failure is reported");
    let still = status();
    assert!(still.contains("no pude detener") && still.contains("/stop-integrator") && still.contains("Do you trust"), "{still}");
    assert!(r.host.sessions.lock().unwrap().iter().any(|t| t.id == s.id && t.alive));
    assert!(r.audit("aether_resolve_end").is_empty(), "no end without observed exit");
    assert!(refused(&r, || resolve(&r, "beta")).contains("ya hay una operación en segundo plano"));
    // stop_all ends mission watches; the retained integrator does not hold back new missions, however many.
    assert!(wait_for(|| row(&r, "other")["state"].as_str().is_some_and(|s| s.contains("parar todo"))));
    for slug in ["first-after-stop", "second-after-stop", "third-after-stop"] {
        assert!(matches!(r.direct("dispatch_mission", serde_json::json!({"repo":r.repo(),"task":"agrega un test","slug":slug})), Direct::Answer(_)));
    }
    let stop = || r.direct("stop_integrator", serde_json::json!({"mission":"beta"}));
    assert!(matches!(stop(), Direct::Asked(_)));
    assert_eq!(r.writes().iter().filter(|w| **w == format!("kill {}", s.id)).count(), 1);
    *r.host.kill_result.lock().unwrap() = Some(Ok(1));
    assert!(r.aether.say("sí").unwrap().reply.contains("detener"));
    assert!(wait_for(|| status().contains("No hay integradores activos")));
    assert!(r.host.sessions.lock().unwrap().iter().any(|t| t.id == s.id && t.exit_code == Some(1)));
    assert_eq!(r.audit("aether_resolve_stop"), [(true, "ok".into()), (true, "ok".into())]);
    assert_eq!(r.audit("aether_resolve_end"), [(false, "stopped".into())]);
    assert_eq!((state(&r.t.repo), state(&tree)), before);
}

#[test]
fn resolve_running_status_keeps_chat_free_has_one_card_and_stops_without_touching_either_branch() {
    let (r, tree, s) = active_integrator(None);
    let state = |dir: &Path| (git(dir, &["rev-parse", "HEAD"]), git(dir, &["status", "--porcelain"]));
    let (main, original) = (state(&r.t.repo), state(&tree));
    assert!(matches!(r.direct("mission_status", serde_json::json!({})), Direct::Answer(a) if a.contains("\"slug\":\"other\"")));
    r.model.2.lock().unwrap().push_back(r#"{"say":"El integrador está resolviendo; la misión other sigue en marcha."}"#.into());
    assert!(r.aether.say("¿qué tal todo?").unwrap().reply.contains("other sigue"));
    assert!(r.model.1.lock().unwrap().last().is_some_and(|p| p.contains("resolviendo") && p.contains("other")));
    let Direct::Answer(status) = r.direct("integrator_status", serde_json::json!({})) else { panic!("/integrador") };
    assert!(status.contains("resolviendo") && status.contains("README.md"));
    let owner = crate::terminal::protocol::native_launch_owner(&s).unwrap();
    assert!(wait_for(|| r.writes().iter().any(|w| w == &format!("{}:\r", s.id))), "task submitted");
    let mut verifying = AgentEvent::new(Agent::Claude, owner.session_id, crate::collector::now_ms(), Kind::ToolStart);
    verifying.tool = Some("Bash".into());
    verifying.detail = Some("aether-worktrees verify".into());
    verifying.project = Some(s.cwd.clone());
    verifying.model = Some("fixture-model".into());
    r.store.push(verifying);
    assert!(wait_for(|| matches!(r.direct("integrator_status", serde_json::json!({})), Direct::Answer(a) if a.contains("verificando") && a.contains("fixture-model"))));
    assert!(matches!(r.direct("stop_integrator", serde_json::json!({"mission":"beta"})), Direct::Asked(_)));
    assert!(!r.writes().contains(&format!("kill {}", s.id)), "no stop before the yes");
    *r.host.kill_result.lock().unwrap() = Some(Ok(1));
    assert!(r.aether.say("sí").unwrap().reply.contains("detener"));
    assert!(wait_for(|| r.writes().contains(&format!("kill {}", s.id))));
    let cards = || r.events.lock().unwrap().iter().map(|e| serde_json::to_value(e).unwrap()).filter(|e| e["type"] == "integrator").collect::<Vec<_>>();
    assert!(wait_for(|| cards().last().is_some_and(|c| c["phase"] == "detenido")));
    let updates = cards();
    assert!(updates.len() >= 3 && updates.iter().all(|c| c["id"] == updates[0]["id"]));
    assert_eq!(updates[0]["phase"], "preparando worktree");
    assert!(updates.iter().any(|c| c["phase"] == "resolviendo"));
    assert!(wait_for(|| r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::IntegratorResult { text } if text.starts_with("Integrador «beta»:"))).count() == 1));
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Say{text,..} if text.starts_with("Integrador «beta»:"))));
    assert_eq!(r.audit("aether_resolve_stop"), [(true, "ok".into())]);
    assert_eq!(r.audit("aether_resolve_end"), [(false, "stopped".into())]);
    assert_eq!((state(&r.t.repo), state(&tree)), (main, original));
}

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

fn model_call(r: &Rig, tool: &str, args: serde_json::Value, answer: &str) {
    r.model.2.lock().unwrap().extend([
        serde_json::json!({"calls": [{"tool": tool, "args": args}]}).to_string(),
        serde_json::json!({"say": answer}).to_string(),
    ]);
}

#[test]
fn lab_small_dispatch_rejects_nonliteral_repo_paths_before_confirmation() {
    let r = rig();
    let parent = r.t.repo.join("..").join("proj").to_string_lossy().into_owned();
    let why = "Indica el repositorio por su ruta completa, sin «..», para despachar la misión ahí";
    let audit = r.memory.audit_list(50);
    for repo in [parent.clone(), "proj".into(), format!("{}\t", r.repo()), format!("{}\u{200b}", r.repo())] {
        assert_eq!(refused(&r, || r.direct("dispatch_mission", serde_json::json!({"repo": repo, "task": "agrega un test"}))), why);
        assert_eq!(r.memory.audit_list(50), audit);
    }
    assert_eq!(r.model_calls(), 0);
    let before = snapshot(&r.t.repo);
    let answer = "¿Cuál es la ruta completa del repositorio?";
    model_call(&r, "dispatch_mission", serde_json::json!({"repo": parent, "task": "agrega un test"}), answer);
    assert_eq!(r.aether.say("Agrega un test en ese repositorio").unwrap().reply,
        format!("{answer}\n\nNo se ejecutó: dispatch_mission — {why}."));
    assert!(r.model.1.lock().unwrap()[1].contains(&format!("refused: {why}")));
    assert_eq!(snapshot(&r.t.repo), before);
    assert_eq!(r.confirms(), 0);
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.memory.audit_list(50), audit);
    assert!(r.writes().is_empty());
    assert!(!r.t.root.join("proj-worktrees").exists());
}

#[test]
fn lab_small_dispatch_keeps_the_start_folder_refusal() {
    let r = rig();
    let outside = temp_repo();
    let folder = outside.repo.join("..").join("proj");
    assert_eq!(refused(&r, || r.direct("start_agent", serde_json::json!({"folder": folder, "program": "codex"}))),
        "Indica la carpeta por su ruta completa, sin «..», para iniciar el agente ahí");
    assert!(r.audit("term_spawn").is_empty());
    assert!(r.writes().is_empty());
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn lab_small_dispatch_leaves_an_explicit_slug_collision_to_the_user() {
    let r = rig();
    let container = r.t.root.join("proj-worktrees");
    std::fs::create_dir_all(container.join("lab-h-dup")).unwrap();
    let sentinel = container.join("lab-h-dup").join("keep.txt");
    std::fs::write(&sentinel, "mío\n").unwrap();
    let args = serde_json::json!({"repo": r.repo(), "task": "agrega un test", "slug": "lab-h-dup"});
    let why = "ya existe la carpeta de la misión «lab-h-dup»; no la toco; el usuario pidió ese nombre: pregúntale qué hacer y no elijas otro slug por tu cuenta";
    let audit = r.memory.audit_list(50);
    assert_eq!(refused(&r, || r.direct("dispatch_mission", args.clone())), why);
    assert_eq!(r.memory.audit_list(50), audit);
    assert_eq!(r.model_calls(), 0);
    let before = snapshot(&r.t.repo);
    let answer = "El nombre lab-h-dup ya está ocupado. ¿Qué quieres hacer?";
    model_call(&r, "dispatch_mission", args, answer);
    assert_eq!(r.aether.say("Usa el nombre exacto lab-h-dup para agregar un test").unwrap().reply,
        format!("{answer}\n\nNo se ejecutó: dispatch_mission — {why}."));
    let prompts = r.model.1.lock().unwrap();
    assert!(prompts[1].contains(&format!("refused: {why}")));
    assert!(prompts[0].contains(r#""slug":"optional, a-z 0-9 and dashes; if taken, ask the user""#), "the model is told to ask, not to pick another slug");
    assert_eq!(snapshot(&r.t.repo), before);
    assert_eq!(text(&sentinel), "mío\n");
    assert_eq!(std::fs::read_dir(&container).unwrap().count(), 1);
    assert_eq!(r.confirms(), 0);
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.memory.audit_list(50), audit);
    assert!(r.writes().is_empty());
    // A slug derived from the task was not requested by the user; retain the existing recovery advice.
    std::fs::create_dir(container.join("agrega-un-test")).unwrap();
    assert_eq!(refused(&r, || r.direct("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "agrega un test"}))),
        "ya existe la carpeta de la misión «agrega-un-test»; no la toco; revisa la carpeta del repositorio o usa otro nombre corto (slug) e inténtalo de nuevo");
    assert_eq!(r.memory.audit_list(50), audit);
}

fn settlement(r: &Rig, slug: &str) -> String {
    let prefix = format!("Misión «{slug}» con ");
    let report = || r.events.lock().unwrap().iter().find_map(|e| match e {
        AetherEvent::Say { text, is_final: true } if text.starts_with(&prefix) && text.contains("sin cambios: ") => Some(text.clone()),
        _ => None,
    });
    assert!(wait_for(|| report().is_some()), "the watch reported {slug}");
    report().unwrap()
}

#[test]
fn lab_small_dispatch_reports_an_approved_stop_as_the_users_action_but_not_a_failed_kill() {
    use serde_json::json;
    for (slug, chat, kill) in [("typed-stop", false, Ok(1)), ("chat-stop", true, Ok(1)), ("failed-stop", false, Err(TermError::io()))] {
        let r = rig();
        r.aether.settle.lock().unwrap().max_ms = 60_000;
        let (tree, branch, hosted) = dispatched(&r, slug);
        // The Enter that submits the task is part of the delivery: wait for it, or it can land after the kill below.
        assert!(wait_for(|| r.writes().contains(&format!("{hosted}:\r"))), "the task was submitted");
        let base = git(&tree, &["rev-parse", "--short=7", "HEAD"]);
        let before = (snapshot(&r.t.repo), snapshot(&tree));
        let writes = r.writes();
        let audit_status = if kill.is_ok() { "ok" } else { "failed" };
        *r.host.kill_result.lock().unwrap() = Some(kill);
        let args = json!({"target": slug});
        let Direct::Asked(question) = (if chat {
            model_call(&r, "stop_agent", args, "");
            Direct::Asked(r.aether.say("Detén esa misión").unwrap().reply)
        } else { r.direct("stop_agent", args) }) else { panic!("stop must ask") };
        assert!(question.starts_with("Para esto necesito tu OK: voy a detener "), "{question}");
        assert_eq!(r.confirms(), 1);
        assert_eq!(r.writes(), writes);
        assert!(r.audit("term_kill").is_empty());
        let reply = r.aether.say("sí").unwrap().reply;
        let why = if audit_status == "ok" {
            assert_eq!(reply, "Hecho. Terminal detenida.");
            "la detuviste tú (la terminal terminó con código 1)"
        } else {
            assert_eq!(reply, "No pude hacerlo: No se pudo detener la terminal");
            assert_eq!(row(&r, slug)["state"], "terminal iniciada; este estado no confirma entrega ni ejecución");
            r.host.exit(&hosted, 1);
            "el agente terminó (código 1)"
        };
        let report = settlement(&r, slug);
        let state = row(&r, slug);
        let agent = state["agent"].as_str().unwrap();
        assert_eq!(report, format!("Misión «{slug}» con {agent}: sin cambios: {why}. No hay nada que revisar ni integrar."));
        assert!(row(&r, slug).to_string().contains(&base) && branch.contains(slug), "the base and the branch are in its status");
        assert_eq!(state["state"], why);
        assert_eq!(r.audit("term_kill"), [(true, audit_status.to_owned())]);
        assert_eq!(r.writes(), [writes, vec![format!("kill {hosted}")]].concat());
        assert_eq!((snapshot(&r.t.repo), snapshot(&tree)), before);
        assert_eq!(r.model_calls(), usize::from(chat));
    }
}

fn set_plan(r: &Rig, slug: &str, change: impl Fn(&mut crate::aether::dispatch::worktree::Plan)) {
    let mut missions = r.aether.missions.lock().unwrap();
    change(&mut missions.iter_mut().find(|m| m.request.plan.slug == slug).unwrap().request.plan);
}

#[test]
fn merge_says_what_it_will_do_then_merges_no_ff_only_after_the_yes_audited_and_with_one_review() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "m1");
    stopped(&r, "m1", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let tip = git(&tree, &["rev-parse", "HEAD"]);
    let before = snapshot(&r.t.repo);
    let head = before[0].clone();
    let Direct::Asked(question) = merge(&r, "m1") else { panic!("asks") };
    assert!(question.contains(&format!("Para esto necesito tu OK: voy a integrar la rama {branch} de la misión «m1» (1 commit; 1 file changed, 1 insertion(+), hasta el commit {})", &tip[..7])), "{question}");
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
    assert_eq!(r.model_calls(), 1, "the typed merge requested exactly one independent review; its yes and the later refusal did not call the model");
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
    assert_eq!(refused(&r, || merge(&r, "m2")), "el worktree de la misión tiene 1 archivo sin seguimiento (draft.txt); solo se integra lo commiteado: pídele al agente que haga commit (/send <agente> haz commit de tus cambios) y vuelve a intentarlo");
    std::fs::write(tree.join("README.md"), "# cambiado en la misión\n").unwrap();
    assert_eq!(refused(&r, || merge(&r, "m2")), "el worktree de la misión tiene 1 archivo modificado sin commitear (README.md) y 1 archivo sin seguimiento (draft.txt); solo se integra lo commiteado: pídele al agente que haga commit (/send <agente> haz commit de tus cambios) y vuelve a intentarlo");
    assert!(r.audit("aether_merge_mission").is_empty());
    assert_eq!(r.model_calls(), 0);
}

/// The source repository's `.aether/project.json` lists `.atl` as regenerable, committed before the dispatch.
fn regenerable_atl(r: &Rig) {
    std::fs::create_dir_all(r.t.repo.join(".aether")).unwrap();
    commit_file(&r.t.repo, ".aether/project.json", r#"{ "integrate": { "regenerable": [".atl"] } }"#);
}

#[test]
fn merge_and_mission_status_ignore_untracked_files_under_a_regenerable_folder_of_the_project() {
    let r = rig();
    regenerable_atl(&r);
    let (tree, branch, hosted) = dispatched(&r, "m10");
    stopped(&r, "m10", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    // What a tool hook leaves in every worktree: untracked, never the agent's work.
    std::fs::create_dir_all(tree.join(".atl")).unwrap();
    std::fs::write(tree.join(".atl").join("skill-registry.md"), "# registro\n").unwrap();
    let diff = row(&r, "m10")["diff"].as_str().unwrap().to_owned();
    assert!(diff.contains("feature.txt") && !diff.contains(".atl"), "a regenerable untracked file is no change of the mission: {diff}");
    assert!(matches!(merge(&r, "m10"), Direct::Asked(_)), "the tool folder does not block /merge");
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with(&format!("Hecho. Integré la rama {branch} (1 commit)")), "{reply}");
    assert_eq!(text(&r.t.repo.join("feature.txt")), "nuevo\n");
    assert!(!r.t.repo.join(".atl").exists(), "tool files never reach the source branch");
    assert!(tree.join(".atl").join("skill-registry.md").is_file(), "and they stay where the tool left them");
    assert_eq!(r.audit("aether_merge_mission"), [(true, "ok".to_owned())]);
    // A regenerable name never hides a tracked change: modified work still waits for its commit.
    std::fs::write(tree.join("feature.txt"), "cambiado\n").unwrap();
    commit_file(&tree, "more.txt", "más\n");
    assert!(refused(&r, || merge(&r, "m10")).starts_with("el worktree de la misión tiene 1 archivo modificado sin commitear (feature.txt);"));
}

#[test]
fn merge_does_not_ask_to_commit_an_untracked_file_that_looks_like_a_tools_own() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "m11");
    stopped(&r, "m11", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    std::fs::create_dir_all(tree.join(".atl")).unwrap();
    std::fs::write(tree.join(".atl").join("cache.json"), "{}\n").unwrap();
    let why = refused(&r, || merge(&r, "m11"));
    assert_eq!(why, "el worktree de la misión tiene 1 archivo sin seguimiento (.atl/cache.json) que parece de una herramienta: no lo commitees en la misión; añade su carpeta a integrate.regenerable de .aether/project.json (o a .git/info/exclude) y vuelve a intentarlo");
    assert!(!why.contains("haga commit"), "{why}");
    // Next to the agent's own untracked work, the commit advice is for that work only.
    std::fs::write(tree.join("draft.txt"), "a medias\n").unwrap();
    assert_eq!(refused(&r, || merge(&r, "m11")), "el worktree de la misión tiene 1 archivo sin seguimiento (draft.txt); solo se integra lo commiteado: pídele al agente que haga commit (/send <agente> haz commit de tus cambios) y vuelve a intentarlo. Además tiene 1 archivo sin seguimiento (.atl/cache.json) que parece de una herramienta: no lo commitees en la misión; añade su carpeta a integrate.regenerable de .aether/project.json (o a .git/info/exclude)");
    assert!(r.audit("aether_merge_mission").is_empty());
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
    assert_eq!(r.model_calls(), 2, "only the two requests that reached confirmation are reviewed");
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
    assert!(reply.starts_with("No pude hacerlo: el worktree de la misión tiene 1 archivo sin seguimiento (draft.txt)") && reply.ends_with("; no integré nada"), "{reply}");
    assert_eq!(snapshot(&r.t.repo), before);
    // The check comes before the audit row: a yes that the check stops ran nothing and left no row, like any refusal,
    // and the chat's tool line says it failed.
    assert!(r.audit("aether_merge_mission").is_empty(), "no approved row for what never ran");
    let failed = r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "aether_merge_mission")).count();
    assert_eq!(failed, 3);
    assert_eq!(r.model_calls(), 3, "one independent review per merge question");
}

#[test]
fn merge_integrates_exactly_the_commit_the_card_showed_even_when_the_branch_moves_during_the_merge() {
    let hook = Arc::new(CommitsBeforeMerge { tree: std::sync::Mutex::new(None), made: std::sync::Mutex::new(0) });
    let r = rig_with(hook.clone());
    let (tree, branch, hosted) = dispatched(&r, "m9");
    stopped(&r, "m9", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let tip = git(&tree, &["rev-parse", "HEAD"]);
    let head = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert!(matches!(merge(&r, "m9"), Direct::Asked(_)));
    // A commit lands on the mission's branch after the check of the yes, right before git merges.
    *hook.tree.lock().unwrap() = Some((tree.clone(), 1));
    let reply = r.aether.say("sí").unwrap().reply;
    let late = git(&tree, &["rev-parse", "HEAD"]);
    assert_ne!(late, tip, "the late commit was made");
    let merged = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert_eq!(reply, format!(
        "Hecho. Integré la rama {branch} (1 commit) en tu rama main de {} con el commit de merge {} (git merge --no-ff). No subí nada (sin push), no toqué otras ramas y la rama y el worktree de la misión siguen ahí; /discard m9 los borra cuando quieras. Ojo: después de la pregunta llegó 1 commit nuevo a la rama {branch} y NO se integró: integré solo hasta el commit {} de la pregunta; /merge m9 lo integra.",
        r.repo(), &merged[..7], &tip[..7],
    ), "exactly the commits of the card, and the newer one is said not to be integrated");
    assert_eq!(git(&r.t.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]), format!("{merged} {head} {tip}"), "the commit shown, not the branch's new one");
    assert_eq!(git(&r.t.repo, &["log", "-1", "--format=%s"]), format!("Merge branch '{branch}'"), "git's own message for a branch merge");
    assert!(!r.t.repo.join("late-1.txt").exists());
    assert_eq!(git(&r.t.repo, &["rev-list", "--count", &format!("main..{late}")]), "1", "the late commit is still only the mission's");
    assert_eq!(text(&r.t.repo.join("feature.txt")), "nuevo\n");
    assert_eq!(r.audit("aether_merge_mission"), [(true, "ok".to_owned())]);

    // The late commit is merged by its own /merge; two more land during that merge, and the reply counts them.
    let Direct::Asked(question) = merge(&r, "m9") else { panic!("asks") };
    assert!(question.contains(&format!("(1 commit; 1 file changed, 1 insertion(+), hasta el commit {})", &late[..7])), "{question}");
    *hook.tree.lock().unwrap() = Some((tree.clone(), 2));
    let reply = r.aether.say("sí").unwrap().reply;
    let again = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert!(reply.ends_with(&format!(
        "/discard m9 los borra cuando quieras. Ojo: después de la pregunta llegaron 2 commits nuevos a la rama {branch} y NO se integraron: integré solo hasta el commit {} de la pregunta; /merge m9 los integra.",
        &late[..7],
    )), "{reply}");
    assert_eq!(git(&r.t.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]), format!("{again} {merged} {late}"));
    assert!(r.t.repo.join("late-1.txt").is_file() && !r.t.repo.join("late-2.txt").exists() && !r.t.repo.join("late-3.txt").exists());
    assert_eq!(git(&r.t.repo, &["rev-list", "--count", &format!("main..refs/heads/{branch}")]), "2");
    assert_eq!(r.model_calls(), 2, "one independent review per merge question");
}

#[test]
fn a_merge_into_a_branch_other_than_main_keeps_gits_own_message() {
    let r = rig();
    git(&r.t.repo, &["switch", "-q", "-c", "otra"]);
    let (tree, branch, hosted) = dispatched(&r, "m11");
    stopped(&r, "m11", &hosted);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let tip = git(&tree, &["rev-parse", "HEAD"]);
    let head = git(&r.t.repo, &["rev-parse", "HEAD"]);
    let Direct::Asked(question) = merge(&r, "m11") else { panic!("asks") };
    assert!(question.contains(&format!("en tu rama otra de {}", r.repo())), "{question}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with(&format!("Hecho. Integré la rama {branch} (1 commit) en tu rama otra de ")));
    let merged = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert_eq!(git(&r.t.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]), format!("{merged} {head} {tip}"));
    assert_eq!(git(&r.t.repo, &["log", "-1", "--format=%s"]), format!("Merge branch '{branch}' into otra"), "git names the branch merged into when it is not main or master");
    assert_eq!(git(&r.t.repo, &["symbolic-ref", "--short", "HEAD"]), "otra");
    assert_eq!(git(&r.t.repo, &["rev-parse", "main"]), head, "main did not move");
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
    assert_eq!(reply, "No pude hacerlo: git merge encontró conflictos en README.md · Agente pendiente; lo aborté (git merge --abort), tu repositorio quedó exactamente como estaba y nada se integró: pídele al agente que integre main en su rama y resuelva los conflictos, y vuelve a pedir /merge; o usa /resolve m5 para lanzar un integrador de Aether");
    assert_eq!(snapshot(&r.t.repo), before, "the same commit, status, branches and worktrees");
    assert!(!r.t.repo.join(".git").join("MERGE_HEAD").exists(), "no merge is left half done");
    assert_eq!(text(&r.t.repo.join("README.md")), "# del usuario\n");
    assert_eq!(std::fs::read_to_string(r.t.repo.join("notas.txt")).unwrap(), "mías, sin seguimiento\n", "an untracked file is not touched at all");
    assert!(!r.t.repo.join("feature.txt").exists());
    assert!(git(&r.t.repo, &["rev-parse", &format!("refs/heads/{branch}")]).len() == 40, "the mission's branch stays");
    assert_eq!(r.audit("aether_merge_mission"), [(true, "failed".to_owned())]);
    assert_eq!(row(&r, "m5")["merged"], serde_json::Value::Null);
    assert_eq!(r.model_calls(), 1, "one independent review per merge question");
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
    assert_eq!(r.model_calls(), 1, "one independent review per merge question");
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
    assert!(report.ends_with(&format!(". Su rama ya se integró en tu árbol con tu /merge (commit {merged}).")), "{report}");
    assert!(!report.contains("Lista para integrar"), "{report}");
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
        // And a proposal from the model gets no token for them.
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
    assert_eq!(r.model_calls(), 1, "one independent review per merge question");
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
fn discard_list_needs_one_typed_answer_at_the_highest_risk_and_rechecks_each_tree() {
    let r = rig();
    let (a, _, host_a) = dispatched(&r, "da");
    stopped(&r, "da", &host_a);
    let (b, _, host_b) = dispatched(&r, "db");
    stopped(&r, "db", &host_b);
    std::fs::write(b.join("draft.txt"), "a medias").unwrap();
    assert!(matches!(discard(&r, "da,da"), Direct::Refused(_)));
    assert!(matches!(discard(&r, "da,missing"), Direct::Refused(_)));
    assert!(r.aether.question_expires().is_none());
    let Direct::Asked(q) = discard(&r, "da,db") else { panic!("expected a single approval") };
    assert!(q.contains("«da»") && q.contains("«db»") && q.contains("draft.txt") && q.contains(MAX_PHRASE), "{q}");
    r.aether.say("sí").unwrap();
    assert!(a.is_dir() && b.is_dir() && r.audit("aether_discard_mission").is_empty());
    r.aether.say("no").unwrap();
    assert!(r.aether.question_expires().is_none() && a.is_dir() && b.is_dir());
    assert!(matches!(discard(&r, "da,db"), Direct::Asked(_)));
    std::fs::write(a.join("late.txt"), "not shown").unwrap();
    let report = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(a.join("late.txt").exists() && !b.exists(), "{report}");
    assert!(report.contains("«da»") && report.contains("«db»"), "{report}");
    assert!(r.aether.question_expires().is_none());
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
    assert!(r.audit("aether_discard_mission").is_empty(), "the check comes before the audit row: nothing ran, no row");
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

#[test]
fn discard_sees_the_agent_a_restart_started_in_the_missions_worktree() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "d6");
    stopped(&r, "d6", &hosted);
    // The real /restart: the mission's agent runs again, in a new terminal of the host, in the same worktree.
    assert!(matches!(r.direct("restart_agent", serde_json::json!({ "target": format!("t-{hosted}") })), Direct::Asked(_)));
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Agente reiniciado.");
    let new = r.host.sessions.lock().unwrap().last().map(|s| s.id.clone()).unwrap();
    assert_ne!(new, hosted);
    assert_eq!(row(&r, "d6")["terminal"], format!("t-{new}"), "the mission follows its agent to the new terminal");
    std::fs::write(tree.join("notas.txt"), "del agente\n").unwrap();
    let before = (snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("README.md")), text(&tree.join("notas.txt")));
    let why = refused(&r, || discard(&r, "d6"));
    assert_eq!(why, format!("el agente de la misión «d6» sigue activo (t-{new}): detén el agente primero con /stop t-{new} y vuelve a pedir /discard"));
    assert_eq!((snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("README.md")), text(&tree.join("notas.txt"))), before, "nothing was deleted");
    // /merge warns about the same agent.
    std::fs::remove_file(tree.join("notas.txt")).unwrap();
    commit_file(&tree, "feature.txt", "nuevo\n");
    let Direct::Asked(question) = merge(&r, "d6") else { panic!("asks") };
    assert!(question.contains(&format!("; ojo: su agente sigue activo (t-{new}) y solo se integra lo que ya está commiteado ahora. ¿Lo hago?")), "{question}");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.audit("aether_discard_mission").is_empty() && r.audit("aether_merge_mission").is_empty());
    assert_eq!(r.model_calls(), 1, "one independent review per merge question");
}

#[test]
fn discard_waits_for_every_terminal_working_inside_the_worktree_but_not_for_a_folder_next_to_it() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "d7");
    stopped(&r, "d7", &hosted);
    let folder = tree.to_string_lossy().into_owned();
    // A folder whose name only starts like the worktree's is not inside it.
    r.host.sessions.lock().unwrap().push(agent("s1", "claude", "vecina", &format!("{folder}0"), true));
    assert!(matches!(discard(&r, "d7"), Direct::Asked(q) if q.starts_with("Para esto necesito tu OK")));
    // Between the card and the yes, a terminal opens in a folder of the worktree (written another way).
    r.host.sessions.lock().unwrap().push(agent("s2", "codex", "otra", &format!("{}/src/", folder.replace('\\', "/")), true));
    let before = (snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("README.md")));
    assert_eq!(r.aether.say("sí").unwrap().reply, "No pude hacerlo: sigue activa una terminal dentro del worktree de la misión «d7» (t-s2): detenla primero con /stop t-s2 y vuelve a pedir /discard; no borré nada");
    assert_eq!((snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("README.md"))), before, "nothing was deleted");
    assert!(r.audit("aether_discard_mission").is_empty(), "nothing ran, no row");
    // A console shell started elsewhere whose running agent reports the worktree as its folder; and the mission's own
    // agent back as well.
    r.host.sessions.lock().unwrap().retain(|s| s.id != "s2");
    let run = crate::terminal::console::AgentRun { run_id: Some("r1".into()), agent: "claude".into(), cwd: folder.clone(), started_ms: 2, ended_ms: None, session_id: Some("s-x".into()) };
    let shell = SessionInfo { program: crate::terminal::console::PROGRAM_SHELL.into(), agents: vec![run], ..agent("s3", "shell", "consola", &r.repo(), true) };
    r.host.sessions.lock().unwrap().push(shell);
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == hosted).unwrap().alive = true;
    assert_eq!(refused(&r, || discard(&r, "d7")), format!("siguen activas 2 terminales dentro del worktree de la misión «d7» (t-{hosted}, t-s3): detenlas primero con /stop t-{hosted} y /stop t-s3 y vuelve a pedir /discard"));
    // Once its agent ended, the shell no longer works there: only what still runs counts.
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == hosted).unwrap().alive = false;
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == "s3").unwrap().agents[0].ended_ms = Some(3);
    assert!(matches!(discard(&r, "d7"), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Descarté la misión «d7»"));
    assert!(!tree.exists() && git(&r.t.repo, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/{branch}")]).is_empty());
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
}

#[test]
fn discard_names_the_gitignored_files_it_deletes_and_one_that_cannot_be_regenerated_needs_the_exact_phrase() {
    let r = rig();
    commit_file(&r.t.repo, ".gitignore", "target/\n*.env\n");
    let (tree, branch, hosted) = dispatched(&r, "d8");
    stopped(&r, "d8", &hosted);
    std::fs::create_dir_all(tree.join("target").join("debug")).unwrap();
    std::fs::write(tree.join("target").join("debug").join("app.exe"), "bin").unwrap();
    std::fs::write(tree.join("secret.env"), "TOKEN=1\n").unwrap();
    let Direct::Asked(question) = discard(&r, "d8") else { panic!("asks") };
    let lost = "1 ruta ignorada por git (secret.env)";
    assert!(question.starts_with(&format!("⚠ Esto es peligroso (se pierden {lost}; no se puede deshacer desde aquí): voy a descartar la misión «d8»")), "{question}");
    assert!(question.contains(&format!("; se perderán {lost}; también se borra 1 ruta ignorada por git que se puede regenerar (target/); no toco tu árbol")), "{question}");
    assert!(!question.contains("no se pierde"), "{question}");
    assert!(card(&r).contains(&format!("se perderán {lost}")), "the card says it too");
    let before = (snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("secret.env")));
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with(&format!("Esto es peligroso (se pierden {lost}; no se puede deshacer desde aquí). Para autorizarlo escribe exactamente {MAX_PHRASE}")), "a plain yes is not enough: {reply}");
    assert_eq!((snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("secret.env"))), before, "nothing was deleted");
    assert!(r.aether.question_expires().is_some() && r.audit("aether_discard_mission").is_empty());
    let reply = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert_eq!(reply, format!("Hecho. Descarté la misión «d8»: borré su worktree {} y su rama {branch}. Se perdieron {lost}. También se borró 1 ruta ignorada por git que se puede regenerar (target/). Tu árbol, tus otras ramas y tus terminales no se tocaron.", tree.to_string_lossy()));
    assert!(!tree.exists());
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn discard_whose_only_ignored_files_are_build_output_takes_a_plain_yes_and_says_they_can_be_regenerated() {
    let r = rig();
    commit_file(&r.t.repo, ".gitignore", "target/\nnode_modules/\n");
    let (tree, branch, hosted) = dispatched(&r, "d9");
    stopped(&r, "d9", &hosted);
    std::fs::create_dir_all(tree.join("target").join("debug")).unwrap();
    std::fs::write(tree.join("target").join("debug").join("app.exe"), "bin").unwrap();
    std::fs::create_dir_all(tree.join("web").join("node_modules").join("x")).unwrap();
    std::fs::write(tree.join("web").join("node_modules").join("x").join("index.js"), "x").unwrap();
    let Direct::Asked(question) = discard(&r, "d9") else { panic!("asks") };
    let regen = "2 rutas ignoradas por git que se pueden regenerar (target/, web/node_modules/)";
    assert_eq!(question, format!(
        "Para esto necesito tu OK: voy a descartar la misión «d9»: borrar su worktree {} (git worktree remove --force) y su rama {branch} (git branch -D) en {}; no se pierde trabajo: sus commits ya están en otra rama y no tiene cambios sin commitear; también se borran {regen}; no toco tu árbol, tus otras ramas ni tus terminales. ¿Lo hago? (responde sí o no)",
        tree.to_string_lossy(), r.repo(),
    ));
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, format!("Hecho. Descarté la misión «d9»: borré su worktree {} y su rama {branch}. También se borraron {regen}. Tu árbol, tus otras ramas y tus terminales no se tocaron.", tree.to_string_lossy()));
    assert!(!tree.exists());
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
}

#[test]
fn an_ignored_file_inside_a_tracked_build_folder_is_work_that_would_be_lost_and_needs_the_exact_phrase() {
    let r = rig();
    // The repository tracks a `build/` folder; only `*.env` (and `target/`) are ignored.
    commit_file(&r.t.repo, ".gitignore", "target/\n*.env\n");
    std::fs::create_dir_all(r.t.repo.join("build")).unwrap();
    commit_file(&r.t.repo, "build/app.txt", "seguido\n");
    let (tree, branch, hosted) = dispatched(&r, "d11");
    stopped(&r, "d11", &hosted);
    // git lists a file ignored inside a tracked folder one by one, and a wholly ignored folder once.
    std::fs::write(tree.join("build").join("prod.env"), "TOKEN=1\n").unwrap();
    std::fs::create_dir_all(tree.join("target").join("debug")).unwrap();
    std::fs::write(tree.join("target").join("debug").join("app.exe"), "bin").unwrap();
    let Direct::Asked(question) = discard(&r, "d11") else { panic!("asks") };
    let lost = "1 ruta ignorada por git (build/prod.env)";
    assert!(question.starts_with(&format!("⚠ Esto es peligroso (se pierden {lost}; no se puede deshacer desde aquí): voy a descartar la misión «d11»")), "{question}");
    assert!(question.contains(&format!("; se perderán {lost}; también se borra 1 ruta ignorada por git que se puede regenerar (target/); no toco tu árbol")), "{question}");
    assert!(card(&r).contains(&format!("se perderán {lost}")), "the card names the secret as lost, not as regenerable");
    let before = (snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("build").join("prod.env")));
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with(&format!("Esto es peligroso (se pierden {lost}; no se puede deshacer desde aquí). Para autorizarlo escribe exactamente {MAX_PHRASE}")), "a plain yes is not enough: {reply}");
    assert_eq!((snapshot(&r.t.repo), snapshot(&tree), text(&tree.join("build").join("prod.env"))), before, "nothing was deleted");
    assert!(r.aether.question_expires().is_some() && r.audit("aether_discard_mission").is_empty());
    let reply = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert_eq!(reply, format!("Hecho. Descarté la misión «d11»: borré su worktree {} y su rama {branch}. Se perdieron {lost}. También se borró 1 ruta ignorada por git que se puede regenerar (target/). Tu árbol, tus otras ramas y tus terminales no se tocaron.", tree.to_string_lossy()));
    assert!(!tree.exists());
    assert_eq!(r.audit("aether_discard_mission"), [(true, "ok".to_owned())]);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn worktrees_says_a_discarded_mission_is_gone_instead_of_listing_its_deleted_folder() {
    let r = rig();
    let (_, _, kept) = dispatched(&r, "w1");
    let (tree, _, hosted) = dispatched(&r, "w2");
    stopped(&r, "w2", &hosted);
    assert!(matches!(discard(&r, "w2"), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Descarté"));
    let Direct::Answer(text) = r.direct("work_worktrees", serde_json::json!({})) else { panic!("an answer") };
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let rows = value["missions"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{value}");
    assert_eq!((rows[0]["slug"].as_str(), rows[0]["discarded"].as_bool(), rows[0]["alive"].as_bool()), (Some("w2"), Some(true), Some(false)), "{value}");
    assert!(!tree.exists());
    assert_eq!((rows[1]["slug"].as_str(), rows[1]["discarded"].as_bool(), rows[1]["terminal"].as_str()), (Some("w1"), Some(false), Some(format!("t-{kept}").as_str())), "{value}");
}

#[test]
fn a_spoken_yes_never_merges_or_discards_and_says_so_in_its_own_words() {
    let r = rig();
    let (tree, _, hosted) = dispatched(&r, "v1");
    stopped(&r, "v1", &hosted);
    let (_, _, other) = dispatched(&r, "v2");
    stopped(&r, "v2", &other);
    commit_file(&tree, "feature.txt", "nuevo\n");
    let typed = "Por seguridad, integrar o descartar una misión solo lo autorizo si lo escribes con el teclado. Por voz solo puedes decir «no».";
    for (ask, slug) in [(merge as fn(&Rig, &str) -> Direct, "v1"), (discard, "v2")] {
        let ask = ask(&r, slug);
        assert!(matches!(ask, Direct::Asked(_)), "{ask:?}");
        let before = (snapshot(&r.t.repo), snapshot(&tree));
        assert_eq!(r.aether.say_with("sí", true).unwrap().reply, typed);
        assert!(r.aether.question_expires().is_some(), "the question still waits for a typed answer");
        assert_eq!((snapshot(&r.t.repo), snapshot(&tree)), before);
        assert_eq!(r.aether.say_with("no", true).unwrap().reply, "Cancelado. No hice nada.");
    }
    assert!(r.audit("aether_merge_mission").is_empty() && r.audit("aether_discard_mission").is_empty());
    assert_eq!(r.model_calls(), 1, "one independent review per merge question");
}

#[test]
fn a_git_failure_is_reported_whole_instead_of_cut_at_160_characters() {
    let r = rig();
    let (tree, branch, hosted) = dispatched(&r, "d10");
    stopped(&r, "d10", &hosted);
    let reason = format!("{}end", "kept on purpose ".repeat(15));
    git(&r.t.repo, &["worktree", "lock", "--reason", &reason, &tree.to_string_lossy()]);
    assert!(matches!(discard(&r, "d10"), Direct::Asked(_)));
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, format!(
        "No pude hacerlo: git worktree remove falló (fatal: cannot remove a locked working tree, lock reason: {reason}); la rama {branch} se conserva y la carpeta {} puede haber quedado a medias: revísala",
        tree.to_string_lossy(),
    ));
    assert!(tree.join("README.md").is_file() && git(&r.t.repo, &["rev-parse", &format!("refs/heads/{branch}")]).len() == 40);
    assert_eq!(r.audit("aether_discard_mission"), [(true, "failed".to_owned())], "git ran: the approved row stays, failed");
}

#[test]
fn discard_cancels_a_waiting_deferred_integration_immediately_while_another_mission_still_runs() {
    let r = rig();
    // Keep the second mission's watch alive so only `/discard` can trigger re-evaluation.
    *r.aether.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 60_000, max_ms: 60_000 };
    r.aether.attach();
    let (tree_a, _branch_a, hosted_a) = dispatched(&r, "da");
    stopped(&r, "da", &hosted_a);
    let (tree_b, branch_b, _hosted_b) = dispatched(&r, "db");

    let repo_head = git(&r.t.repo, &["rev-parse", "HEAD"]);
    let b_head = git(&tree_b, &["rev-parse", "HEAD"]);
    let b_status = git(&tree_b, &["status", "--porcelain", "--untracked-files=all"]);

    let scheduled = r.aether.run_tool(
        &Call {
            tool: "schedule_worktree_integration".into(),
            args: serde_json::json!({
                "missions": ["da", "db"],
                "mode": "confirm_when_ready",
            }),
        },
        4_000,
    );
    let ToolOutcome::Result(msg) = scheduled else {
        panic!("expected Result from schedule_worktree_integration");
    };
    assert!(
        msg.contains("Integración diferida") && !msg.starts_with("refused:"),
        "expected schedule to register, got {msg}"
    );

    let list_schedules = || -> serde_json::Value {
        let ToolOutcome::Result(raw) = r.aether.run_tool(
            &Call {
                tool: "list_scheduled_integrations".into(),
                args: serde_json::json!({}),
            },
            4_000,
        ) else {
            panic!("list_scheduled_integrations must return Result");
        };
        serde_json::from_str(&raw).expect("valid JSON from list_scheduled_integrations")
    };
    let before_list = list_schedules();
    assert_eq!(before_list["schedules"][0]["status"], "waiting", "{before_list}");

    let Direct::Asked(_) = discard(&r, "da") else { panic!("expected /discard confirmation") };
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Hecho. Descarté la misión «da»"), "{reply}");
    assert!(!tree_a.exists(), "discarded mission worktree must be removed");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let list = list_schedules();
        let status_cancelled = list["schedules"][0]["status"] == "cancelled"
            && list["schedules"][0]["detail"]
                .as_str()
                .is_some_and(|s| s.contains("se descartó con /discard"));
        let has_say_event = r.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Say { text, is_final: true }
                if text.contains("se descartó con /discard") && text.contains("No toqué Git")
        ));
        let has_stored_turn = r.memory.aether_turns(50).iter().any(|t| {
            t.role == "aether"
                && t.text.contains("se descartó con /discard")
                && t.text.contains("No toqué Git")
        });
        if status_cancelled && has_say_event && has_stored_turn {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected /discard to cancel waiting schedule and report in chat; list={list}, has_say_event={has_say_event}, has_stored_turn={has_stored_turn}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    assert!(tree_b.is_dir(), "the running mission's worktree must stay untouched");
    assert!(
        r.aether
            .missions
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.request.plan.slug == "db")
            .is_some_and(|m| m.settled.is_none()),
        "mission db must still be running (not settled by its watch)"
    );
    assert_eq!(
        (
            git(&tree_b, &["rev-parse", "HEAD"]),
            git(&tree_b, &["status", "--porcelain", "--untracked-files=all"]),
        ),
        (b_head.clone(), b_status),
        "the running mission's worktree state must stay untouched"
    );
    assert_eq!(
        git(&r.t.repo, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]),
        format!("refs/heads/{branch_b} {b_head}\nrefs/heads/main {repo_head}"),
        "only the discarded mission's branch may be removed; mission B and main stay untouched"
    );
}

#[test]
fn merge_refuses_an_ignored_target_collision_without_mutating_the_source() {
    let r = rig();
    let repo = PathBuf::from(r.repo());
    commit_file(&repo, ".gitignore", "private.txt\n");
    let (tree, _, hosted) = dispatched(&r, "ignored-collision");
    stopped(&r, "ignored-collision", &hosted);
    std::fs::write(tree.join("private.txt"), "mission version\n").unwrap();
    git(&tree, &["add", "-f", "private.txt"]);
    git(&tree, &["commit", "-q", "-m", "mission private file"]);

    std::fs::write(repo.join("private.txt"), "user version\n").unwrap();
    let before = text(&repo.join("private.txt"));
    let result = merge(&r, "ignored-collision");
    assert!(matches!(result, Direct::Refused(ref why) if why.contains("private.txt")), "{result:?}");
    assert_eq!(text(&repo.join("private.txt")), before, "the ignored file survives the refusal");
    assert!(r.audit("aether_merge_mission").is_empty(), "preflight refusal does not audit an integration");
}
