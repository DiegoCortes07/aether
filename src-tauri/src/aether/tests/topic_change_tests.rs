//! A conversation that changes subject: the user asks about another authorized folder in the same chat, naming it the way
//! people say it («ayudantia de dsm» for `Ayudantias - DSM`), and its documents are read without opening a new chat.
use super::*;
use std::path::{Path, PathBuf};

const DSM_ASK: &str = "puedes revisar dentro de ayudantia de dsm, cuanto es el tiempo maximo que dura la presentacion de la entrega3?";

/// The rig's folder is `Aether`; `Ayudantias - DSM`, beside it, is a saved root without git and with one document.
struct Topic { r: Rig, dsm: PathBuf, parent: PathBuf }
impl Drop for Topic { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.parent); } }
impl Topic {
    /// The chat is already about `Aether`: its first turn named it.
    fn new() -> Self {
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
        // Outside this checkout, which may be a linked worktree itself: nothing inside one is named by loose words.
        let parent = std::env::temp_dir().join(format!("topic-{}", uuid::Uuid::new_v4()));
        let dsm = parent.join("Ayudantias - DSM");
        std::fs::create_dir_all(&dsm).unwrap();
        std::fs::write(dsm.join("entrega3.md"), "La presentacion dura como maximo 15 minutos (DSM_MARKER)\n").unwrap();
        let r = rig_events_runner_in(seq.clone() as Arc<dyn Provider>, seq, none(), Arc::new(workspace::SystemRunner), parent.join("Aether"), |_, _| {});
        r.memory.aether_add_root(&dsm.to_string_lossy(), crate::collector::now_ms()).unwrap();
        let t = Topic { r, dsm, parent };
        let (_, p) = t.turn("¿Qué dice notes.md en Aether?", vec![u1_read(&t.r.folder, "notes.md")]);
        assert!(p[1].contains("FOUND_ME"), "{}", p[1]);
        assert_eq!(t.kept(), "Aether");
        t
    }
    fn turn(&self, user: &str, calls: Vec<serde_json::Value>) -> (String, Vec<String>) { u3_turn(&self.r, user, None, calls) }
    fn kept(&self) -> String { u3_destination(&self.r).expect("the chat has a destination").label }
    fn read_dsm(&self) -> serde_json::Value { u1_read(&self.dsm, "entrega3.md") }
}

fn resolve(user: &str, recognized: &[PathBuf], kept: Option<&Path>) -> CodeTarget {
    let kept = kept.map(|p| thread::Destination { worktree: p.to_path_buf(), label: label(p), actor: None });
    resolve_code_target(user, recognized, &[], &[], None, kept.as_ref(), &[])
}

fn resolve_with_active_root(user: &str, recognized: &[PathBuf], active: &[PathBuf], bounds: &[Bound], kept: Option<&Path>) -> CodeTarget {
    let kept = kept.map(|p| thread::Destination { worktree: p.to_path_buf(), label: label(p), actor: None });
    resolve_code_target(user, recognized, &[], bounds, None, kept.as_ref(), active)
}

fn resolve_with_aliases(user: &str, recognized: &[PathBuf], aliases: &[(String, PathBuf)], active: &[PathBuf]) -> CodeTarget {
    resolve_code_target(user, recognized, aliases, &[], None, None, active)
}

#[test]
fn homonymous_projects_prefer_the_kept_destination_then_one_saved_active_root() {
    let active = PathBuf::from("projects/activo/Bruma");
    let observed = PathBuf::from("projects/archivo/Bruma");
    let recognized = [active.clone(), observed.clone()];
    let selected = |target: &PathBuf| CodeTarget::Resolved { target: target.clone(), via: Via::User, actor: None };

    assert_eq!(resolve_with_active_root("¿Qué hace Bruma?", &recognized, std::slice::from_ref(&active), &[], None), selected(&active));
    assert_eq!(resolve_with_active_root("¿Qué hace Bruma?", &recognized, std::slice::from_ref(&active), &[], Some(&observed)), selected(&observed));
    assert!(matches!(resolve_with_active_root("¿Qué hace Bruma?", &recognized, &[], &[], None),
        CodeTarget::Ambiguous { reason: "multiple_matches", .. }), "without a verified preference, ask: {:?}", resolve_with_active_root("¿Qué hace Bruma?", &recognized, &[], &[], None));
    assert!(matches!(resolve_with_active_root("¿Qué hace Bruma?", &recognized, &recognized, &[], None),
        CodeTarget::Ambiguous { reason: "multiple_matches", .. }), "multiple active roots are not a preference");
    assert_eq!(resolve_with_active_root("¿Qué hace Bruma?", &recognized, &[active.clone(), active.clone()], &[], None), selected(&active),
        "duplicate spellings of the same saved root are one candidate");
}

#[test]
fn current_repository_reference_uses_only_one_active_saved_project_and_never_overrides_explicit_target_or_actor() {
    let active = PathBuf::from("projects/activo/Bruma");
    let observed = PathBuf::from("projects/archivo/Bruma");
    let other = PathBuf::from("projects/otro/Aether");
    let recognized = [active.clone(), observed.clone(), other.clone()];
    let selected = |target: &PathBuf| CodeTarget::Resolved { target: target.clone(), via: Via::User, actor: None };

    assert_eq!(resolve_with_active_root("¿Qué hace este repositorio?", &recognized, std::slice::from_ref(&active), &[], None), selected(&active));
    assert!(matches!(resolve_with_active_root("¿Qué hace este reporte?", &recognized, std::slice::from_ref(&active), &[], None),
        CodeTarget::Ambiguous { reason: "missing_target", .. }), "a loose substring is not a deictic reference");
    assert!(matches!(resolve_with_active_root("¿Qué hace este repositorio?", &recognized, &[], &[], None),
        CodeTarget::Ambiguous { reason: "missing_target", .. }), "no active project means no inferred target");
    assert!(matches!(resolve_with_active_root("¿Qué hace este repositorio?", &recognized, &[active.clone(), other.clone()], &[], None),
        CodeTarget::Ambiguous { reason: "missing_target", .. }), "multiple active projects stay ambiguous");

    let explicit_path = format!("¿Qué hace {}?", observed.display());
    assert_eq!(resolve_with_active_root(&explicit_path, &recognized, std::slice::from_ref(&active), &[], None), selected(&observed));
    assert!(matches!(resolve_with_active_root("¿Qué hace Bruma y Aether?", &recognized, std::slice::from_ref(&active), &[], None),
        CodeTarget::Ambiguous { reason: "multiple_matches", .. }), "different explicit names stay a real conflict");
    assert!(matches!(resolve_with_active_root("Compara las dos carpetas Bruma", &recognized, std::slice::from_ref(&active), &[], None),
        CodeTarget::Ambiguous { reason: "multiple_matches", .. }), "a request to compare both homonyms stays multi-target");
    assert!(matches!(resolve_with_aliases("¿Qué hace Bruma, en la tarea archivo-verificado?", &recognized,
        &[("archivo-verificado".into(), active.clone())], std::slice::from_ref(&active)),
        CodeTarget::Ambiguous { reason: "multiple_matches", .. }), "an explicit alias is not hidden by the active-root preference");

    let actor = Bound {
        focus: thread::Focus { source: "opencode".into(), session_id: "opencode-session-8".into(), actor: None },
        trees: vec![observed.clone()],
    };
    assert_eq!(resolve_with_active_root("¿Qué está haciendo OpenCode en Bruma?", &recognized, std::slice::from_ref(&active), &[actor], None),
        CodeTarget::Resolved { target: observed, via: Via::Actor,
            actor: Some(thread::Focus { source: "opencode".into(), session_id: "opencode-session-8".into(), actor: None }) },
        "a named actor is stronger than an active-root preference");
}

#[test]
fn a_game_title_does_not_have_to_name_its_folder_or_move_the_thread() {
    let t = Topic::new();
    let game = t.parent.join("cloud9-event-game");
    let research = t.parent.join("Cloud9Hackathon");
    for (dir, title) in [(&game, "Same Call"), (&research, "Event research")] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("README.md"), format!("# {title}\n")).unwrap();
        save_root(&t.r, dir);
    }
    std::fs::write(game.join("package.json"), r#"{"name":"same-call","scripts":{"dev":"start-the-game"}}"#).unwrap();
    let (_, p) = t.turn("el proyecto literalmente se llama same call, no lo puedes ver bien?", vec![
        u1_read(&research, "README.md"), u1_read(&game, "README.md"), u1_read(&game, "package.json"),
    ]);
    let focus = u3_target(&p[0]);
    assert_eq!(focus["target"]["label"], "Aether");
    let others = focus["otherProjects"].as_array().unwrap();
    assert!(others.iter().any(|p| p["label"] == "cloud9-event-game" && p["path"] == projects::display_path(&settled(&game))));
    assert!(others.iter().any(|p| p["label"] == "Cloud9Hackathon"));
    assert!(!others.iter().any(|p| p["label"] == "Aether"));
    assert!(!p[0].contains("start-the-game"), "no speculative file reads");
    assert!(p[1].contains("Event research") && p[1].contains("Same Call") && p[1].contains("start-the-game"));
    assert!(offered(&t.r).is_empty());
    assert_eq!(t.kept(), "Aether");
    u1_passive(&t.r);
}

#[test]
fn a_file_request_by_product_title_does_not_use_the_held_projects_file() {
    let t = Topic::new();
    let game = t.parent.join("cloud9-event-game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("README.md"), "# Same Call\nGAME_README\n").unwrap();
    std::fs::write(t.r.folder.join("README.md"), "# Aether\nWRONG_HELD_README\n").unwrap();
    save_root(&t.r, &game);

    let (answer, p) = t.turn("Resume README.md de Same Call", vec![
        u2_range(&t.r.folder, "README.md", 1.into(), 10.into()),
    ]);
    assert!(p[0].contains("GAME_README"), "{answer}");
    assert!(!p.iter().any(|page| page.contains("WRONG_HELD_README")));
    assert!(p[1].contains("refused"), "only the matching project's README may be paged");
    assert!(answer.contains("cloud9-event-game"), "{answer}");
    assert!(offered(&t.r).is_empty());
    assert_eq!(t.kept(), "Aether");
    let (_, next) = t.turn("Resume README.md de este proyecto", vec![]);
    assert!(next[0].contains("WRONG_HELD_README") && !next[0].contains("GAME_README"));
    u1_passive(&t.r);
}

#[test]
fn a_cached_title_can_prioritize_a_project_but_cannot_authorize_a_stale_match() {
    let t = Topic::new();
    let game = t.parent.join("cloud9-event-game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("README.md"), "# Same Call\nTITLE_PROBE_ONLY\n").unwrap();
    std::fs::write(game.join("notes.md"), "GAME_NOTES\n").unwrap();
    save_root(&t.r, &game);
    assert_eq!(evidence(&t.r, "project_card", serde_json::json!({"path":game}))["state"], "available");
    for i in 0..10 {
        let extra = t.parent.join(format!("00-extra-{i}"));
        std::fs::create_dir_all(&extra).unwrap();
        save_root(&t.r, &extra);
    }
    let (answer, p) = t.turn("Resume `notes.md` del proyecto Same Call", vec![
        u2_range(&game, "README.md", 1.into(), 10.into()),
    ]);
    assert!(p[0].contains("GAME_NOTES") && !p[0].contains("FOUND_ME"), "{answer}");
    assert!(p[1].contains("refused") && !p.iter().any(|page| page.contains("TITLE_PROBE_ONLY")));
    std::fs::write(game.join("README.md"), "# Another Game\n").unwrap();
    let (missing, p) = t.turn("Resume notes.md de Same Call", vec![]);
    assert!(p.is_empty() && missing.contains("título"), "{missing}");
    assert_eq!(t.kept(), "Aether");
    u1_passive(&t.r);
}

#[test]
fn conflicting_actors_do_not_hide_the_held_project_outside_their_worktrees() {
    let (r, _w) = u3_rig();
    let tree = ScratchTree::new();
    let aether = tree.project("Aether");
    std::fs::write(aether.join("quota.md"), "QUOTA_EVIDENCE").unwrap();
    save_root(&r, &aether);
    u3_turn(&r, "Hablemos de Aether", None, vec![]);
    for i in 0..10 { save_root(&r, &tree.project(&format!("00-other-{i}"))); }
    let (_, p) = u3_turn(&r, "¿Qué hace claude con las cuotas?", None, vec![u1_read(&aether, "quota.md")]);
    let focus = u3_target(&p[0]);
    assert_eq!(focus["reason"], "multiple_actors");
    assert_eq!(u3_labels(&focus), ["main-repo", "second-tree"]);
    let others = focus["otherProjects"].as_array().unwrap();
    assert!(others.len() <= 8 && focus["otherProjectsTruncated"] == true);
    assert_eq!(others[0]["label"], "Aether");
    assert!(p[1].contains("QUOTA_EVIDENCE"));
    let held = u3_destination(&r).unwrap();
    assert_eq!(held.label, "Aether");
    assert!(held.actor.is_none());
    u1_passive(&r);
}

#[test]
fn a_project_clue_filters_before_the_inventory_limit_without_reading_unrequested_files() {
    let tree = ScratchTree::new();
    let game = tree.project("cloud9-event-game");
    std::fs::write(game.join("README.md"), "# Same Call\nUNRELATED_BODY\n").unwrap();
    let r = project_folder_rig(|store, _| {
        for i in 0..66 {
            let mut event = AgentEvent::new(Agent::Claude, format!("clue-{i}"), crate::collector::now_ms(), Kind::Prompt);
            event.project = Some(tree.0.join(format!("aaa-{i}")).to_string_lossy().into_owned());
            store.push(event);
        }
    });
    save_root(&r, &game);
    let list = |args| evidence(&r, "list_projects", args);
    let all = list(serde_json::json!({}));
    assert_eq!(all["truncated"], true);
    assert!(!all.to_string().contains("cloud9-event-game"));
    let by_name = list(serde_json::json!({"query":"Cloud9 event"}));
    assert_eq!(by_name["projects"], serde_json::json!([game]));
    assert_eq!(by_name["truncated"], false);
    let by_title = || list(serde_json::json!({"query":"same call"}));
    assert_eq!(by_title()["projects"], serde_json::json!([]), "a cold inventory does not scan READMEs");
    assert_eq!(evidence(&r, "project_card", serde_json::json!({"path":game}))["state"], "available");
    assert_eq!(by_title()["projects"], by_name["projects"], "an observed title is a clue, not a new root");
    assert_eq!(list(serde_json::json!({"query":"unrelated body"}))["projects"], serde_json::json!([]));
    assert_eq!(list(serde_json::json!({})), all, "an unfiltered inventory is unchanged");
    for args in [serde_json::json!({"query":true}), serde_json::json!({"query":"  "}), serde_json::json!({"query":"game","path":game})] {
        assert_eq!(list(args)["state"], "refused");
    }
    r.memory.aether_remove_root(&game.to_string_lossy(), 2).unwrap();
    assert_eq!(by_title()["projects"], serde_json::json!([]), "a cached title cannot restore a removed project");
    u1_passive(&r);
}

#[test]
fn another_authorized_folder_named_the_way_people_say_it_is_read_in_the_same_chat() {
    let t = Topic::new();
    let list = serde_json::json!({"tool":"list_dir","args":{"folder":t.dsm,"path":""}});
    let (_, p) = t.turn(DSM_ASK, vec![list, t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["explicit"].as_bool(), target["target"]["label"].as_str()), (Some("user"), Some(true), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("entrega3.md") && p[1].contains("DSM_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    // The follow-up that names nothing stays on the new subject, and Aether is the other project now.
    let search = serde_json::json!({"tool":"search","args":{"folder":t.dsm,"pattern":"minutos"}});
    let (_, p) = t.turn("no puedes ver la informacion??", vec![search, u1_read(&t.r.folder, "notes.md")]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str()), (Some("thread"), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("DSM_MARKER") && p[1].contains("FOUND_ME"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn one_word_of_the_folder_lets_the_read_move_an_inherited_destination() {
    let t = Topic::new();
    let (_, p) = t.turn("¿y en lo de dsm cuanto dura la entrega3?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    // A loose word alone never decides: the chat's destination stands until a read of that folder confirms it.
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str(), target["alsoNamed"][0]["label"].as_str()), (Some("thread"), Some("Aether"), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("DSM_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn asking_for_something_inside_my_ayudantias_reads_that_folder() {
    let t = Topic::new();
    std::fs::create_dir_all(t.dsm.join("Entrega 3")).unwrap();
    std::fs::write(t.dsm.join("Entrega 3").join("rubrica.md"), "La rubrica pide una demo (RUBRICA_MARKER)\n").unwrap();
    let list = serde_json::json!({"tool":"list_dir","args":{"folder":t.dsm,"path":"Entrega 3"}});
    let (_, p) = t.turn("dentro de la entrega 3 de mis ayudantias, que se dice en la rubrica?", vec![list, u1_read(&t.dsm, "Entrega 3/rubrica.md")]);
    assert_eq!(u3_target(&p[0])["alsoNamed"][0]["label"], "Ayudantias - DSM");
    assert!(p[1].contains("RUBRICA_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn a_shared_word_allows_comparison_before_any_optional_clarification() {
    let t = Topic::new();
    let poo = t.parent.join("Ayudantias - POO");
    std::fs::create_dir_all(&poo).unwrap();
    std::fs::write(poo.join("rubrica.md"), "POO_MARKER\n").unwrap();
    t.r.memory.aether_add_root(&poo.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let (_, p) = t.turn("que se dice en la rubrica de mis ayudantias?", vec![t.read_dsm(), u1_read(&poo, "rubrica.md")]);
    let target = u3_target(&p[0]);
    let mut could: Vec<&str> = target["couldBe"].as_array().expect("the folders that fit").iter().map(|c| c["label"].as_str().unwrap()).collect();
    could.sort();
    assert_eq!((target["target"]["label"].as_str(), target["alsoNamed"].is_null(), could), (Some("Aether"), true, vec!["Ayudantias - DSM", "Ayudantias - POO"]), "{target}");
    assert!(!p[0].contains("do not guess and read none"));
    assert!(p[1].contains("DSM_MARKER") && p[1].contains("POO_MARKER"), "{}", p[1]);
    assert!(offered(&t.r).is_empty());
    assert_eq!(t.kept(), "Aether");
    // An actual choice, if needed after investigating, can still move the chat.
    let asks = serde_json::json!({"say":"¿De cuál ayudantía?","options":["Ayudantias - DSM","Ayudantias - POO"]}).to_string();
    *t.r.seq.replies.lock().unwrap() = [asks].into_iter().collect();
    t.r.aether.say("¿Y cuál tiene un plazo?").unwrap();
    assert_eq!(offered(&t.r), [["Ayudantias - DSM", "Ayudantias - POO"]]);
    let (_, p) = t.turn("2", vec![u1_read(&poo, "rubrica.md")]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str()), (Some("user"), Some("Ayudantias - POO")), "{target}");
    assert!(p[1].contains("POO_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - POO");
    // A word only one of them has leaves no doubt.
    let (_, p) = t.turn("y en las ayudantias, lo de dsm?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert!(target["couldBe"].is_null() && target["alsoNamed"][0]["label"] == "Ayudantias - DSM", "{target}");
    assert!(p[1].contains("DSM_MARKER"), "{}", p[1]);
    u1_passive(&t.r);
}

#[test]
fn the_prompt_treats_ambiguity_as_a_reason_to_investigate_not_to_require_exact_names() {
    let (r, beta) = u1_two_repos();
    let (_, p) = u3_turn(&r, "¿Cómo funciona el módulo de notas?", None, vec![u1_read(&beta.0, "b-notes.md")]);
    assert_eq!(u3_target(&p[0])["state"], "ambiguous");
    assert!(p[0].contains("not a read boundary"));
    for obsolete in ["read only inside that path", "folder's exact name", "Never read both"] {
        assert!(!p[0].contains(obsolete), "{obsolete}");
    }
    assert!(p[1].contains("BETA_ONLY_MARKER"), "{}", p[1]);
    u1_passive(&r);
}

#[test]
fn a_direct_request_that_points_to_another_folder_is_left_to_the_model() {
    let t = Topic::new();
    // `notes.md` is in Aether: without the hint this is answered from there, with no model step.
    std::fs::write(t.dsm.join("notes.md"), "DSM_NOTES_MARKER\n").unwrap();
    let (_, p) = t.turn("resume notes.md de dsm", vec![u1_read(&t.dsm, "notes.md")]);
    assert_eq!(p.len(), 2, "the model chose what to read");
    assert!(p[1].contains("DSM_NOTES_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    // With no other folder named, the file of the kept project is read before the model's first step.
    let (reply, p) = t.turn("resume notes.md", vec![]);
    assert!(p[0].contains("DSM_NOTES_MARKER"), "{}", p[0]);
    assert!(reply.contains("notes.md"), "{reply}");
    u1_passive(&t.r);
}

#[test]
fn a_spoken_name_never_hides_the_folder_the_stricter_rules_find() {
    let (r, w) = u3_rig();
    let base = std::env::temp_dir().join("topic-order");
    let [dsm, dsm_2026, visual] = ["Ayudantias - DSM", "Ayudantias - DSM 2026", "pruebas-visuales-live"].map(|n| base.join(n));
    let user = |target: &PathBuf| CodeTarget::Resolved { target: target.clone(), via: Via::User, actor: None };
    let all = [r.folder.clone(), dsm.clone(), visual.clone()];
    let said = "deja la ayudantia de dsm y revisa las pruebas visuales";
    let target = resolve(said, &all, Some(&dsm));
    assert_eq!(target, user(&visual));
    assert_eq!(TurnTarget::pointed(said, &all, &target).named, [dsm.clone()], "the other named folder is still offered");
    assert_eq!(resolve("revisa la ayudantia de dsm 2026", &[r.folder.clone(), dsm.clone(), dsm_2026.clone()], Some(&r.folder)), user(&dsm_2026));
    // «main-repo» is not recognized itself: its name leads to its worktree.
    assert_eq!(resolve("deja la ayudantia de dsm y vuelve a main-repo", &[dsm.clone(), w.0.clone()], Some(&dsm)), user(&w.0));
}

#[test]
fn a_folder_inside_a_linked_worktree_is_not_pointed_to_by_loose_words() {
    let (r, w) = u3_rig();
    let inside = w.0.join("src-tauri");
    std::fs::create_dir_all(&inside).unwrap();
    let all = [r.folder.clone(), inside.clone()];
    let said = "¿qué versión de tauri usamos?";
    let target = resolve(said, &all, Some(&r.folder));
    assert_eq!(target, CodeTarget::Resolved { target: r.folder.clone(), via: Via::Thread, actor: None });
    assert!(TurnTarget::pointed(said, &all, &target).is_empty());
    // A worktree whose repository is gone still has its `.git` file.
    let orphan = w.1.join("lost-tree");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join(".git"), "gitdir: C:/nowhere/.git/worktrees/lost-tree\n").unwrap();
    let all = [r.folder.clone(), orphan];
    let target = resolve("esto está lost", &all, Some(&r.folder));
    assert!(TurnTarget::pointed("esto está lost", &all, &target).is_empty());
}

#[test]
fn leaving_the_current_project_by_name_still_reaches_the_other_named_folder() {
    let t = Topic::new();
    let (_, p) = t.turn("deja Aether, ahora revisa la ayudantia de dsm", vec![t.read_dsm(), u1_read(&t.r.folder, "notes.md")]);
    let target = u3_target(&p[0]);
    assert_eq!((target["target"]["label"].as_str(), target["alsoNamed"][0]["label"].as_str()), (Some("Aether"), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("DSM_MARKER") && p[1].contains("FOUND_ME"), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn a_question_that_names_no_other_folder_can_read_another_project_without_repinning() {
    let t = Topic::new();
    let (_, p) = t.turn("¿Y por qué?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert!(target["alsoNamed"].is_null(), "{target}");
    assert!(p[1].contains("DSM_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Aether");
    // The same holds for an explicit project.
    let (_, p) = t.turn("¿Qué dice notes.md en Aether?", vec![t.read_dsm()]);
    assert!(p[1].contains("DSM_MARKER"), "{}", p[1]);
    assert_eq!(t.kept(), "Aether");
    u1_passive(&t.r);
}

#[test]
fn a_denied_read_of_a_hinted_folder_neither_leaks_content_nor_moves_the_thread() {
    let t = Topic::new();
    std::fs::write(t.dsm.join(".env"), "TOKEN=NEVER_EXPOSE_THIS").unwrap();
    let (reply, p) = t.turn("¿Y los datos de dsm?", vec![u1_read(&t.dsm, ".env"), u1_read(&t.dsm, "../Aether/notes.md")]);
    assert_eq!(u3_target(&p[0])["alsoNamed"][0]["label"], "Ayudantias - DSM");
    assert!(p[1].matches("refused: ").count() >= 2, "{}", p[1]);
    assert!(!p.iter().any(|s| s.contains("NEVER_EXPOSE_THIS")));
    assert!(reply.contains("Lectura de archivos (no disponible)") && !reply.contains("contenido leído"), "{reply}");
    assert_eq!(t.kept(), "Aether");
    u1_passive(&t.r);
}

#[test]
fn a_loose_word_never_moves_the_chat_to_a_sibling_worktree() {
    let (r, w) = u3_rig();
    u3_turn(&r, "¿Qué dice notes.md en main-repo?", None, vec![]);
    assert_eq!(u3_destination(&r).unwrap().label, "main-repo");
    // `second-tree` is a worktree of the same repository: its name is a task, so everyday words do not point to it.
    let (_, p) = u3_turn(&r, "¿y el second?", None, vec![u1_read(&w.0, "notes.md")]);
    assert!(u3_target(&p[0])["alsoNamed"].is_null() && p[1].contains("W2_ONLY_MARKER"), "{}", p[1]);
    assert_eq!(u3_destination(&r).unwrap().label, "main-repo");
    u1_passive(&r);
}

#[test]
fn folder_names_match_through_accents_plurals_and_linking_words_but_only_whole() {
    let base = std::env::temp_dir().join("topic-names");
    let [aether, dsm, math, plan, radar] = ["Aether", "Ayudantias - DSM", "Matemáticas", "Plan A", "agent-radar"].map(|n| base.join(n));
    let all = [aether.clone(), dsm.clone(), math.clone(), plan.clone(), radar.clone()];
    let user = |target: &PathBuf| CodeTarget::Resolved { target: target.clone(), via: Via::User, actor: None };
    for said in ["revisa la ayudantía de DSM", "en ayudantias dsm", "mira las Ayudantías de la DSM, por favor", "abre Ayudantias - DSM", "abre ayudantias-dsm"] {
        assert_eq!(resolve(said, &all, Some(&aether)), user(&dsm), "{said}");
    }
    assert_eq!(resolve("qué hay en matematicas", &all, Some(&aether)), user(&math));
    assert_eq!(resolve("qué hay en agent radar", &all, Some(&aether)), user(&radar));
    // Part of a name, its words apart, one everyday word, or a longer identifier is not the folder: the chat stays put.
    for said in ["cuéntame el plan", "la ayudantia la da otro, no dsm", "la ayudantia de hoy", "una matematica", "qué hace agent-radar-history", "qué hace agent_radar.rs"] {
        assert_eq!(resolve(said, &all, Some(&aether)), CodeTarget::Resolved { target: aether.clone(), via: Via::Thread, actor: None }, "{said}");
    }
}
