//! A conversation that changes subject: the user asks about another authorized folder in the same chat, naming it the way
//! people say it («ayudantia de dsm» for `Ayudantias - DSM`), and its documents are read without opening a new chat.
use super::*;
use std::path::{Path, PathBuf};

const REFUSED: &str = "refused: el destino de la pregunta es";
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
fn another_authorized_folder_named_the_way_people_say_it_is_read_in_the_same_chat() {
    let t = Topic::new();
    let list = serde_json::json!({"tool":"list_dir","args":{"folder":t.dsm,"path":""}});
    let (_, p) = t.turn(DSM_ASK, vec![list, t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["explicit"].as_bool(), target["target"]["label"].as_str()), (Some("user"), Some(true), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("entrega3.md") && p[1].contains("DSM_MARKER") && !p[1].contains(REFUSED), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    // The follow-up that names nothing stays on the new subject, and Aether is the other project now.
    let search = serde_json::json!({"tool":"search","args":{"folder":t.dsm,"pattern":"minutos"}});
    let (_, p) = t.turn("no puedes ver la informacion??", vec![search, u1_read(&t.r.folder, "notes.md")]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str()), (Some("thread"), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("DSM_MARKER") && p[1].contains(REFUSED) && !p[1].contains("FOUND_ME"), "{}", p[1]);
    u1_passive(&t.r);
}

#[test]
fn one_word_of_the_folder_lets_the_read_move_an_inherited_destination() {
    let t = Topic::new();
    let (_, p) = t.turn("¿y en lo de dsm cuanto dura la entrega3?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    // A loose word alone never decides: the chat's destination stands until a read of that folder confirms it.
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str(), target["alsoNamed"][0]["label"].as_str()), (Some("thread"), Some("Aether"), Some("Ayudantias - DSM")), "{target}");
    assert!(p[1].contains("DSM_MARKER") && !p[1].contains(REFUSED), "{}", p[1]);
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
    assert!(p[1].contains("RUBRICA_MARKER") && !p[1].contains(REFUSED), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn a_word_that_fits_several_folders_is_the_users_choice_and_the_option_they_pick_moves_the_chat() {
    let t = Topic::new();
    let poo = t.parent.join("Ayudantias - POO");
    std::fs::create_dir_all(&poo).unwrap();
    std::fs::write(poo.join("rubrica.md"), "POO_MARKER\n").unwrap();
    t.r.memory.aether_add_root(&poo.to_string_lossy(), crate::collector::now_ms()).unwrap();
    // The model tries one anyway, is refused, and asks with the folders as options.
    let asks = serde_json::json!({"say":"¿De cuál ayudantía?","options":["Ayudantias - DSM","Ayudantias - POO"]}).to_string();
    let reads = serde_json::json!({"say":"Reviso.","calls":[t.read_dsm()]}).to_string();
    *t.r.seq.replies.lock().unwrap() = [reads, asks].into_iter().collect();
    let seen = t.r.prompts().len();
    t.r.aether.say("que se dice en la rubrica de mis ayudantias?").unwrap();
    let p = t.r.prompts().split_off(seen);
    let target = u3_target(&p[0]);
    let mut could: Vec<&str> = target["couldBe"].as_array().expect("the folders that fit").iter().map(|c| c["label"].as_str().unwrap()).collect();
    could.sort();
    assert_eq!((target["target"]["label"].as_str(), target["alsoNamed"].is_null(), could), (Some("Aether"), true, vec!["Ayudantias - DSM", "Ayudantias - POO"]), "{target}");
    assert!(p[0].contains("do not guess and read none. Ask which one, offering up to 3 as options"));
    assert!(p[1].contains(REFUSED) && !p[1].contains("DSM_MARKER"), "a guess is not read: {}", p[1]);
    assert_eq!(offered(&t.r), [["Ayudantias - DSM", "Ayudantias - POO"]]);
    assert_eq!(t.kept(), "Aether");
    // The second option, by its number: the chat goes there and the document is read.
    let (_, p) = t.turn("2", vec![u1_read(&poo, "rubrica.md")]);
    let target = u3_target(&p[0]);
    assert_eq!((target["via"].as_str(), target["target"]["label"].as_str()), (Some("user"), Some("Ayudantias - POO")), "{target}");
    assert!(p[1].contains("POO_MARKER") && !p[1].contains(REFUSED), "{}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - POO");
    // A word only one of them has leaves no doubt.
    let (_, p) = t.turn("y en las ayudantias, lo de dsm?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert!(target["couldBe"].is_null() && target["alsoNamed"][0]["label"] == "Ayudantias - DSM", "{target}");
    assert!(p[1].contains("DSM_MARKER"), "{}", p[1]);
    u1_passive(&t.r);
}

#[test]
fn an_ambiguous_question_asks_for_the_folder_with_options() {
    let (r, beta) = u1_two_repos();
    let (alpha, other) = (u1_name(&r.folder), u1_name(&beta.0));
    *r.seq.replies.lock().unwrap() = [serde_json::json!({"say":"¿Cuál de los dos?","options":[alpha, other]}).to_string()].into_iter().collect();
    r.aether.say("¿Cómo funciona el módulo de notas?").unwrap();
    assert!(r.prompts()[0].contains("\"state\":\"ambiguous\"") && r.prompts()[0].contains("offering up to 3 as options whose labels are the folder's exact name"));
    let (_, p) = u3_turn(&r, &other, None, vec![u1_read(&beta.0, "b-notes.md")]);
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
    assert!(p[1].contains("DSM_NOTES_MARKER") && !p[1].contains(REFUSED), "{}", p[1]);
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
    assert!(p[1].contains("DSM_MARKER") && p[1].contains(REFUSED) && !p[1].contains("FOUND_ME"), "one destination per turn: {}", p[1]);
    assert_eq!(t.kept(), "Ayudantias - DSM");
    u1_passive(&t.r);
}

#[test]
fn a_question_that_names_no_other_folder_keeps_the_refusal_and_says_how_to_switch() {
    let t = Topic::new();
    let (_, p) = t.turn("¿Y por qué?", vec![t.read_dsm()]);
    let target = u3_target(&p[0]);
    assert!(target["alsoNamed"].is_null(), "{target}");
    assert!(p[1].contains(REFUSED) && p[1].contains("ofrécesela como opción con su nombre exacto"), "{}", p[1]);
    assert!(!t.r.prompts().iter().any(|x| x.contains("DSM_MARKER")));
    assert_eq!(t.kept(), "Aether");
    // An explicit project with nothing else named is still the only one read.
    let (_, p) = t.turn("¿Qué dice notes.md en Aether?", vec![t.read_dsm()]);
    assert!(p[1].contains(REFUSED) && !p[1].contains("DSM_MARKER"), "{}", p[1]);
    u1_passive(&t.r);
}

#[test]
fn a_loose_word_never_moves_the_chat_to_a_sibling_worktree() {
    let (r, w) = u3_rig();
    u3_turn(&r, "¿Qué dice notes.md en main-repo?", None, vec![]);
    assert_eq!(u3_destination(&r).unwrap().label, "main-repo");
    // `second-tree` is a worktree of the same repository: its name is a task, so everyday words do not point to it.
    let (_, p) = u3_turn(&r, "¿y el second?", None, vec![u1_read(&w.0, "notes.md")]);
    assert!(u3_target(&p[0])["alsoNamed"].is_null() && p[1].contains(REFUSED) && !p[1].contains("W2_ONLY_MARKER"), "{}", p[1]);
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
