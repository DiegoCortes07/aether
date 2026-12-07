//! `/roots` through `run_direct` (aether-install-setup S3): the list says whether the default is in use and which folders
//! exist, and an add or a remove asks on the standard card and writes (with its audit row) only after the yes. No model
//! turn is involved, and nothing here touches the real profile: the roots live in an in-memory database and the folders
//! are temporary ones.
use super::*;
use serde_json::json;

fn listed(r: &Rig) -> serde_json::Value {
    let Direct::Answer(text) = r.direct("list_roots", json!({})) else { panic!("an answer") };
    serde_json::from_str(&text).unwrap()
}

fn refused(direct: Direct) -> String {
    let Direct::Refused(why) = direct else { panic!("refused: {direct:?}") };
    why
}

#[test]
fn the_list_names_the_saved_roots_and_whether_each_folder_exists() {
    let r = rig();
    let gone = r.t.root.join("borrada").to_string_lossy().into_owned();
    r.memory.aether_add_root(&gone, 3).unwrap();
    let answer = listed(&r);
    assert_eq!(answer["default"], json!(false));
    assert_eq!(answer["roots"], json!([{ "path": r.t.root.to_string_lossy(), "exists": true }, { "path": gone, "exists": false }]));
    assert_eq!(r.model_calls(), 0, "a command never reaches the model");
}

#[test]
fn with_no_saved_root_the_list_shows_the_default_one_and_says_so() {
    let r = rig();
    r.memory.aether_remove_root(&r.t.root.to_string_lossy(), 5).unwrap();
    let answer = listed(&r);
    let default = crate::aether::default_root();
    assert_eq!(answer["default"], json!(true));
    assert_eq!(answer["roots"], json!([{ "path": default, "exists": std::path::Path::new(&default).exists() }]));
}

#[test]
fn a_root_the_workspace_rules_reject_is_refused_before_any_question_and_writes_nothing() {
    let r = rig();
    let (roots, confirms, audit) = (r.memory.aether_roots(), r.confirms(), r.memory.audit_list(50).len());
    let why = refused(r.direct("add_root", json!({ "path": "carpeta/relativa" })));
    assert!(why.contains("la ruta debe ser absoluta"), "{why}");
    assert_eq!((r.memory.aether_roots(), r.confirms(), r.memory.audit_list(50).len()), (roots, confirms, audit));
    assert!(r.aether.pending.lock().unwrap().is_none(), "no question is left open");
}

#[test]
fn a_confirmed_add_saves_the_root_with_its_audit_row_and_a_declined_one_saves_nothing() {
    let r = rig();
    let other = temp_repo();
    let folder = other.root.to_string_lossy().into_owned();
    let before = r.memory.aether_roots();
    let audited = r.audit("aether_root_add").len();
    let Direct::Asked(question) = r.direct("add_root", json!({ "path": folder })) else { panic!("asks") };
    assert!(question.contains(&folder), "{question}");
    assert_eq!(r.confirms(), 1, "the standard card went out");
    assert_eq!(r.memory.aether_roots(), before, "nothing is saved before the yes");
    r.aether.say("no").unwrap();
    assert_eq!(r.memory.aether_roots(), before, "a no saves nothing");
    assert_eq!(r.audit("aether_root_add").len(), audited, "a no writes no audit row");
    let Direct::Asked(_) = r.direct("add_root", json!({ "path": folder })) else { panic!("asks again") };
    r.aether.say("sí").unwrap();
    let mut expected = before;
    expected.push(folder.clone());
    assert_eq!(r.memory.aether_roots(), expected);
    let rows: Vec<_> = r.memory.audit_list(50).into_iter().filter(|a| a.action_kind == "aether_root_add" && a.execution_status == "ok" && a.payload.contains(&folder)).collect();
    assert!(!rows.is_empty() && rows.iter().all(|a| a.approved_by_user && a.payload.contains(&folder)), "{rows:?}");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn a_confirmed_remove_deletes_the_row_with_its_audit_row_and_a_declined_one_keeps_it() {
    let r = rig();
    let root = r.t.root.to_string_lossy().into_owned();
    // Typed in another spelling (slashes, case, trailing separator): the saved spelling is what goes.
    let typed = format!("{}\\", root.replace(std::path::MAIN_SEPARATOR, "/").to_uppercase());
    let Direct::Asked(question) = r.direct("remove_root", json!({ "path": typed })) else { panic!("asks") };
    assert!(question.contains(&root), "the card names the saved spelling: {question}");
    assert_eq!(r.confirms(), 1);
    assert_eq!(r.memory.aether_roots(), vec![root.clone()], "nothing is removed before the yes");
    r.aether.say("no").unwrap();
    assert_eq!(r.memory.aether_roots(), vec![root.clone()], "a no removes nothing");
    assert!(r.audit("aether_root_remove").iter().all(|(_, status)| status != "ok"), "a no is audited as rejected, never as done");
    let Direct::Asked(_) = r.direct("remove_root", json!({ "path": root })) else { panic!("asks again") };
    r.aether.say("sí").unwrap();
    assert!(r.memory.aether_roots().is_empty());
    let rows: Vec<_> = r.memory.audit_list(50).into_iter().filter(|a| a.action_kind == "aether_root_remove" && a.execution_status == "ok").collect();
    assert!(rows.iter().all(|a| a.approved_by_user), "{rows:?}");
    assert!(rows.iter().any(|a| a.payload == root), "the row of the same step carries the path: {rows:?}");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn removing_a_root_that_is_not_saved_is_refused_with_a_sentence_and_writes_nothing() {
    let r = rig();
    let (roots, confirms, audit) = (r.memory.aether_roots(), r.confirms(), r.memory.audit_list(50).len());
    let why = refused(r.direct("remove_root", json!({ "path": "D:\\no\\guardada" })));
    assert!(why.contains("no es una raíz guardada"), "{why}");
    assert_eq!((r.memory.aether_roots(), r.confirms(), r.memory.audit_list(50).len()), (roots, confirms, audit));
    assert!(r.aether.pending.lock().unwrap().is_none());
    // The default root is not saved either: it cannot be removed, and the sentence says so.
    r.memory.aether_remove_root(&r.t.root.to_string_lossy(), 5).unwrap();
    let why = refused(r.direct("remove_root", json!({ "path": crate::aether::default_root() })));
    assert!(why.contains("valor por defecto"), "{why}");
}

#[test]
fn the_model_cannot_remove_a_root() {
    let r = rig();
    let outcome = r.aether.run_tool_recorded(&Call { tool: "remove_root".into(), args: json!({ "path": r.t.root.to_string_lossy() }) }, 4_000, None, false);
    assert!(matches!(&outcome, ToolOutcome::Result(text) if text.starts_with("refused: unknown tool")), "remove_root is typed-only: the model's table does not know it");
    assert!(r.aether.pending.lock().unwrap().is_none());
    assert_eq!(r.memory.aether_roots(), vec![r.t.root.to_string_lossy().into_owned()]);
}

/// A profile folder and the folders under it, spelled the way this platform spells them.
fn profile() -> std::path::PathBuf { std::path::PathBuf::from(if cfg!(windows) { r"C:\Users\u" } else { "/home/u" }) }

#[test]
fn the_default_root_is_the_github_folder_of_the_known_documents_folder_when_there_is_one() {
    let home = profile();
    let moved = home.join("OneDrive").join("Documentos");
    assert_eq!(crate::aether::default_root_in(Some(moved.clone()), &home), moved.join("GitHub"));
    #[cfg(windows)]
    assert_eq!(crate::aether::default_root_in(Some(moved), &home), std::path::PathBuf::from(r"C:\Users\u\OneDrive\Documentos\GitHub"));
}

#[test]
fn without_a_known_documents_folder_the_default_root_falls_back_to_documents_of_the_profile() {
    let home = profile();
    let fallback = home.join("Documents").join("GitHub");
    #[cfg(windows)]
    assert_eq!(fallback, std::path::PathBuf::from(r"C:\Users\u\Documents\GitHub"));
    assert_eq!(crate::aether::default_root_in(None, &home), fallback);
    assert_eq!(crate::aether::default_root_in(Some(std::path::PathBuf::new()), &home), fallback, "an empty answer is no answer");
}

#[cfg(windows)]
#[test]
fn the_known_documents_folder_resolves_to_an_existing_absolute_folder_on_windows() {
    let documents = crate::aether::known_documents().expect("the Known Folder API answers");
    assert!(documents.is_absolute() && documents.is_dir(), "{documents:?}");
}

#[test]
fn on_unix_the_default_root_is_the_first_existing_of_documents_github_and_projects() {
    let home = profile();
    let github = home.join("Documents").join("GitHub");
    let projects = home.join("projects");
    let has = |dirs: Vec<std::path::PathBuf>| move |p: &std::path::Path| dirs.iter().any(|d| d == p);
    assert_eq!(crate::aether::unix_default_root_in(&home, has(vec![github.clone(), projects.clone()])), github, "Documents/GitHub wins when both exist");
    assert_eq!(crate::aether::unix_default_root_in(&home, has(vec![projects.clone()])), projects, "projects is used when it is the only one");
    assert_eq!(crate::aether::unix_default_root_in(&home, has(vec![github.clone()])), github);
}

#[test]
fn on_unix_with_neither_folder_the_default_root_stays_documents_github_and_is_never_the_home_folder() {
    let home = profile();
    let root = crate::aether::unix_default_root_in(&home, |_| false);
    assert_eq!(root, home.join("Documents").join("GitHub"), "shown as missing, as Windows shows its default");
    assert_ne!(root, home, "the home folder is never a default root");
}
