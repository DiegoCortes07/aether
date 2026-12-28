use super::*;

fn client(chat: &str) -> Scope {
    Scope { family: "tui".into(), chat: chat.into(), project: None, overview: false }
}

fn begin(db: &Memory, scope: &Scope) -> Purpose {
    let id = db.insert_chat_turn(&scope.chat, "user", "Quiero preparar el entorno", 10).unwrap();
    let purpose = Purpose::new(scope, id, 10, "Preparar el entorno".into());
    db.edit_purposes(scope, id, &[&purpose], Some(id)).unwrap();
    db.purpose_book(scope).unwrap().unwrap().items.remove(0)
}

#[test]
fn projects_private_chats_and_families_are_separate_even_for_overviews() {
    let db = Memory::open_in_memory().unwrap();
    let mut owner = client("tui");
    owner.project = Some("/work/a".into());
    let mut item = begin(&db, &owner);
    let mut next = client("tui-new");
    next.project = Some("/work/b".into());
    assert!(db.purpose_book(&next).unwrap().unwrap().items.is_empty());
    next.project = Some("/work/a".into());
    assert_eq!(db.purpose_book(&next).unwrap().unwrap().items.len(), 1);
    let other = Scope { chat: "different".into(), family: "different".into(), ..next.clone() };
    assert!(db.purpose_book(&other).unwrap().unwrap().items.is_empty());
    let control = db.insert_chat_turn("tui", "user", "Solo este proyecto", 12).unwrap();
    item.restricted = true;
    db.edit_purposes(&owner, control, &[&item], Some(item.id)).unwrap();
    next.project = None;
    next.overview = true;
    assert!(db.purpose_book(&next).unwrap().unwrap().items.is_empty());
    db.exclude_purposes(&owner, control, true).unwrap();
    assert!(db.purpose_book(&owner).unwrap().is_none());
    db.exclude_purposes(&owner, control, false).unwrap();
    assert!(db.purpose_book(&owner).unwrap().unwrap().items.is_empty(), "no resurrection");
}

#[test]
fn undo_forget_and_late_notices_obey_the_source_turn_and_revision() {
    let db = Memory::open_in_memory().unwrap();
    let source = client("tui");
    let other = client("tui-next");
    let mut item = begin(&db, &source);
    let turn = db.insert_chat_turn("tui-next", "user", "Falta verificar", 20).unwrap();
    item.put("next", turn, 20, "Verificar");
    assert!(db.edit_purposes(&source, turn, &[&item], Some(item.id)).is_err(), "wrong user turn");
    db.edit_purposes(&other, turn, &[&item], Some(item.id)).unwrap();
    let mut seen = db.purpose_book(&other).unwrap().unwrap();
    assert_eq!(seen.focus, Some(item.id));
    let mut updated = seen.items.remove(0);
    updated.put("signal", turn, 30, "reportado");
    db.observe_purpose(&other, &updated, Some(("Informe, no verificación", 30))).unwrap();
    assert!(db.observe_purpose(&other, &updated, Some(("duplicado", 31))).is_err());
    assert_eq!(db.conversation_turns("tui-next", 8).len(), 2);
    db.conversation_undo("tui-next").unwrap();
    let surviving = db.purpose_book(&source).unwrap().unwrap().items.remove(0);
    assert!(surviving.parts.is_empty());
    assert_eq!(surviving.id, item.id);
    db.conversation_clear_turns("tui").unwrap();
    assert!(db.purpose_book(&other).unwrap().unwrap().items.is_empty());
    assert!(db.observe_purpose(&other, &surviving, Some(("fantasma", 40))).is_err());
}

#[test]
fn a_late_write_cannot_publish_in_an_excluded_chat_or_resurrect_a_forgotten_goal() {
    let db = Memory::open_in_memory().unwrap();
    let source = client("tui");
    let mut item = begin(&db, &source);
    let next = client("tui-other");
    let turn = db.insert_chat_turn(&next.chat, "user", "No uses este chat", 20).unwrap();
    db.exclude_purposes(&next, turn, true).unwrap();
    assert!(!db.watch_goal(&next.chat, turn, "example-agent", "claude", 21).unwrap());
    assert!(db.observe_purpose(&next, &item, Some(("private", 21))).is_err());
    assert_eq!(db.conversation_turns(&next.chat, 8).len(), 1);
    let erase = db.insert_chat_turn("tui", "user", "Olvídalo", 22).unwrap();
    item.forget = true;
    db.edit_purposes(&source, erase, &[&item], None).unwrap();
    item.forget = false;
    assert!(db.observe_purpose(&source, &item, Some(("late", 23))).is_err());
    assert!(db.purpose_book(&source).unwrap().unwrap().items.is_empty());
}
