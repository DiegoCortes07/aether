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
        let parent = std::env::current_dir().unwrap().join(".tmp").join(format!("topic-{}", uuid::Uuid::new_v4()));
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
    resolve_code_target(user, recognized, &[], &[], None, kept.as_ref())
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
    assert!(p[1].contains(REFUSED) && p[1].contains("basta con que escriba su nombre en este mismo chat"), "{}", p[1]);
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
    for said in ["cuéntame el plan", "la ayudantia la da otro, no dsm", "la ayudantia de hoy", "una matematica", "qué hace agent-radar-history"] {
        assert_eq!(resolve(said, &all, Some(&aether)), CodeTarget::Resolved { target: aether.clone(), via: Via::Thread, actor: None }, "{said}");
    }
}
