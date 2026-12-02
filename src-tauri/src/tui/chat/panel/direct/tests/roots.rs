//! `/roots` through the panel (aether-install-setup S3): typed, run on the turn thread with no model call, answered in
//! the log. Over the same rig as the other agent commands; the rig's working root is a temporary folder, never the
//! real profile.
use super::*;
use crate::tui::commands::find;

/// A folder some other test may not have made a root of: a fresh temporary one.
fn fresh_folder(r: &Rig) -> String {
    let dir = r.dir.join("otra-raiz");
    std::fs::create_dir_all(&dir).unwrap();
    crate::aether::workspace::real_path(&dir).unwrap().to_string_lossy().into_owned()
}

#[test]
fn roots_lists_the_saved_roots_with_no_provider_ready_and_never_reaches_the_model() {
    let mut r = rig_with(false);
    r.run("roots");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Raíces de trabajo (1)");
    assert!(body.starts_with(&format!("{} · existe", r.dir.to_string_lossy())), "{body}");
    assert!(!body.contains("valor por defecto"), "a saved root is in use: {body}");
    assert!(r.calls() == 0 && r.writes().is_empty());
}

#[test]
fn roots_says_when_the_default_root_is_in_use() {
    let mut r = rig_with(false);
    Memory::open(&r.db).unwrap().aether_remove_root(&r.dir.to_string_lossy(), 5).unwrap();
    r.run("roots");
    let (_, body) = output(&r.last());
    let default = crate::aether::default_root();
    assert!(body.starts_with(&default) && body.contains("valor por defecto"), "{body}");
}

#[test]
fn roots_add_asks_on_the_card_and_saves_only_after_the_yes_with_no_provider_ready() {
    let mut r = rig_with(false);
    let audited = r.audit("aether_root_add").len();
    let folder = fresh_folder(&r);
    r.run(&format!("roots add {folder}"));
    assert!(r.entries().iter().any(|e| matches!(e, Entry::Confirm { what, .. } if what.contains(&folder))), "{:?}", r.entries());
    assert!(r.panel.asking());
    assert_eq!(Memory::open(&r.db).unwrap().aether_roots().len(), 1, "nothing saved before the yes");
    r.say("sí");
    assert!(Memory::open(&r.db).unwrap().aether_roots().contains(&folder));
    assert!(r.audit("aether_root_add").len() > audited && r.audit("aether_root_add").iter().all(|s| s == "ok"), "the add is audited: {:?}", r.audit("aether_root_add"));
    assert_eq!(r.calls(), 0, "neither the command nor its yes reached the model");
}

#[test]
fn roots_add_refused_by_the_workspace_rules_and_a_declined_add_write_nothing() {
    let mut r = rig_with(true);
    let audited = r.audit("aether_root_add").len();
    r.run("roots add carpeta/relativa");
    let Entry::Error(why) = r.last() else { panic!("{:?}", r.last()) };
    assert!(why.contains("La ruta debe ser absoluta") && why.ends_with(&format!("Uso: {}", find("roots").unwrap().usage)), "{why}");
    assert!(!r.panel.asking());
    let folder = fresh_folder(&r);
    r.run(&format!("roots add {folder}"));
    r.say("no");
    assert!(matches!(r.last(), Entry::Aether { text, .. } if text == "Cancelado. No hice nada."), "{:?}", r.last());
    assert_eq!(Memory::open(&r.db).unwrap().aether_roots().len(), 1);
    assert_eq!(r.audit("aether_root_add").len(), audited, "a no writes no audit row");
}

#[test]
fn roots_remove_asks_then_removes_and_an_unknown_root_is_refused_without_a_question() {
    let mut r = rig_with(false);
    let root = r.dir.to_string_lossy().into_owned();
    r.run(r#"roots remove D:\no\guardada"#);
    let Entry::Error(why) = r.last() else { panic!("{:?}", r.last()) };
    assert!(why.contains("no es una raíz guardada"), "{why}");
    assert!(!r.panel.asking() && Memory::open(&r.db).unwrap().aether_roots() == vec![root.clone()]);
    r.run(&format!("roots remove {root}"));
    assert!(r.panel.asking());
    assert_eq!(Memory::open(&r.db).unwrap().aether_roots(), vec![root], "nothing removed before the yes");
    r.say("sí");
    assert!(Memory::open(&r.db).unwrap().aether_roots().is_empty());
    assert!(r.audit("aether_root_remove").contains(&"ok".to_owned()));
    assert_eq!(r.calls(), 0);
}

#[test]
fn roots_without_a_chat_answers_with_the_usual_sin_chat_note() {
    let mut bare = Panel::no_session();
    bare.run_command("roots");
    assert_eq!(bare.note(), Some("Sin chat no hay AETHER que ejecute /roots."));
    bare.run_command(r"roots add C:\x");
    assert_eq!(bare.note(), Some("Sin chat no hay AETHER que ejecute /roots."));
}
