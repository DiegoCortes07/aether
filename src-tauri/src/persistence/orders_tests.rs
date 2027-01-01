use super::orders::{Unsaved, NEWER};
use super::*;
use crate::aether::orders::{Command, Grant, Hire, Land, Order, Place, Status, Telling};

const NOW: u64 = 1_794_744_000_000;

fn sample(id: &str, chat: Option<&str>, now: u64) -> Order {
    let grant = Grant { words: "Lanza dos agentes, integra en develop y compila".into(), later: vec![], land: Land::Into("develop".into()), build: true, place: Some(Place::Here), unchecked: false, strays: false, holds: vec![], then: String::new() };
    let hire = |name: &str| Hire { title: format!("Hacer {name}"), task: format!("Haz {name}"), ..Default::default() };
    Order::new(id, chat, "Dos mejoras", "C:/repos/app", vec![hire("login"), hire("ajustes")], grant, now)
}

fn stored(m: &Memory, id: &str, chat: Option<&str>, now: u64) -> Order { let order = sample(id, chat, now); m.order_create(&order, now).unwrap(); order }

fn kinds(m: &Memory) -> Vec<String> { m.audit_list(1000).into_iter().map(|entry| entry.action_kind).collect() }

fn lines(m: &Memory, chat: &str) -> Vec<String> { m.conversation_turns(chat, 100).into_iter().map(|turn| turn.text).collect() }

/// An order that waits for the user, with its question to tell.
fn asking(order: &mut Order, now: u64) {
    order.steps[2].ask(crate::aether::orders::Asks::Trouble, "¿Sigo?".into(), vec!["Sí".into()], now);
    order.tell_question(2, "**Necesito que elijas.**".into());
}

fn file() -> (std::path::PathBuf, impl Drop) {
    struct Gone(std::path::PathBuf);
    impl Drop for Gone { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let dir = std::env::temp_dir().join(format!("aether-orders-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    (dir.join("memory.db"), Gone(dir))
}

#[test]
fn a_stored_order_loads_equal_and_its_start_is_audited() {
    let m = Memory::open_in_memory().unwrap();
    let order = stored(&m, "o1", Some("chat"), NOW);
    assert_eq!(m.order_load("o1").unwrap(), Some(order));
    assert_eq!(m.order_load("other").unwrap(), None);
    assert!(m.order_create(&sample("o1", None, NOW), NOW).is_err(), "one id, one order");
    assert_eq!((kinds(&m), m.orders_to_run().unwrap()), (vec!["order_create".to_owned()], vec!["o1".to_owned()]));
    assert!(m.audit_list(1)[0].payload.contains("\"step\":\"agent-1\""), "{}", m.audit_list(1)[0].payload);
}

/// Two processes, or one that went on with an old copy: only the first one to save did anything.
#[test]
fn an_old_copy_is_not_saved_over_a_newer_one() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", None, NOW);
    let (mut first, mut second) = (m.order_load("o1").unwrap().unwrap(), m.order_load("o1").unwrap().unwrap());
    first.steps[0].note = "en marcha".into();
    m.order_save(&mut first, &[], NOW + 1).unwrap();
    second.steps[0].note = "otra cosa".into();
    assert_eq!(m.order_save(&mut second, &[], NOW + 2), Err(Unsaved::Stale));
    assert_eq!(m.order_load("o1").unwrap().unwrap(), first);
    assert_eq!(first.revision, 1);
    // Nothing new: nothing is written, and the next one is still the same.
    m.order_save(&mut first, &[], NOW + 3).unwrap();
    assert_eq!((first.revision, kinds(&m).len()), (1, 1));
    assert_eq!(m.order_save(&mut sample("other", None, NOW), &[], NOW), Err(Unsaved::Failed("ese encargo ya no existe".into())));
}

#[test]
fn nothing_is_saved_over_what_the_user_wrote_until_it_is_read() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", None, NOW);
    let mut order = m.order_load("o1").unwrap().unwrap();
    assert!(m.order_command("o1", &Command::Cancel, NOW + 1).unwrap());
    order.steps[0].note = "lanzando".into();
    assert_eq!(m.order_save(&mut order, &[], NOW + 2), Err(Unsaved::Unread));
    let (mut order, commands) = m.order_with_commands("o1").unwrap().unwrap();
    assert_eq!(commands.iter().map(|(_, command)| command.clone()).collect::<Vec<_>>(), [Command::Cancel]);
    assert!(order.obey(&commands[0].1, NOW + 2));
    // Another one came in between.
    m.order_command("o1", &Command::Pause, NOW + 2).unwrap();
    let taken: Vec<i64> = commands.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(m.order_save(&mut order, &taken, NOW + 3), Err(Unsaved::Unread));
    let (mut order, commands) = m.order_with_commands("o1").unwrap().unwrap();
    for (_, command) in &commands { order.obey(command, NOW + 3); }
    let taken: Vec<i64> = commands.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(taken.len(), 2);
    m.order_save(&mut order, &taken, NOW + 4).unwrap();
    assert_eq!((m.order_load("o1").unwrap().unwrap().status, m.order_with_commands("o1").unwrap().unwrap().1.len()), (Status::Cancelled, 0));
    assert_eq!(kinds(&m), ["order_update", "order_create"]);
    assert!(m.audit_list(1)[0].payload.contains("cancel") && m.audit_list(1)[0].payload.contains("\"before\":\"working\""), "{}", m.audit_list(1)[0].payload);
    assert!(!m.order_command("o1", &Command::Resume, NOW + 5).unwrap(), "there is nothing to resume");
    assert!(m.orders_to_run().unwrap().is_empty() && !m.order_is_open("o1"));
}

#[test]
fn stopping_everything_reaches_every_order_that_is_not_over() {
    let m = Memory::open_in_memory().unwrap();
    for (at, id) in ["o1", "o2", "o3"].iter().enumerate() { stored(&m, id, None, NOW + at as u64); }
    let mut over = m.order_load("o2").unwrap().unwrap();
    over.obey(&Command::Cancel, NOW + 9);
    m.order_save(&mut over, &[], NOW + 9).unwrap();
    assert_eq!(m.orders_command_all(&Command::Pause, NOW + 10).unwrap(), 2);
    assert_eq!(m.orders_to_run().unwrap(), ["o1", "o3"]);
    assert_eq!(m.orders_seen(NOW + 10).unwrap().len(), 2, "one that ended before is not in the list");
    assert_eq!(m.orders_seen(NOW + 9).unwrap().len(), 3);
}

/// What the chat has to tell is stored with what happened, and the chat of the order is the first one to tell it.
#[test]
fn news_are_told_once_and_by_the_chat_of_their_order_first() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", Some("chat-a"), NOW);
    let mut order = m.order_load("o1").unwrap().unwrap();
    asking(&mut order, NOW + 1);
    m.order_save(&mut order, &[], NOW + 1).unwrap();
    assert!(order.news.is_empty(), "they are the store's now");
    assert_eq!(lines(&m, "chat-a"), ["«Dos mejoras» · **Necesito que elijas.**\n1. Sí"], "a window that is opened tomorrow reads it there");
    assert!(m.orders_tell(Some("chat-b"), NOW + 2_000).unwrap().is_empty(), "its own chat goes first");
    let told = m.orders_tell(Some("chat-a"), NOW + 2_000).unwrap();
    assert_eq!((told.len(), told[0].kind, told[0].here, told[0].order.as_str()), (1, Telling::Question, true, "o1"));
    assert!(m.orders_tell(Some("chat-a"), NOW + 3_000).unwrap().is_empty() && m.orders_tell(None, NOW + 60_000).unwrap().is_empty(), "once");
}

#[test]
fn another_chat_tells_what_the_own_one_did_not() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", Some("chat-a"), NOW);
    let mut order = m.order_load("o1").unwrap().unwrap();
    asking(&mut order, NOW + 1);
    m.order_save(&mut order, &[], NOW + 1).unwrap();
    let told = m.orders_tell(Some("chat-b"), NOW + 10_001).unwrap();
    assert_eq!((told.len(), told[0].here), (1, false));
    assert!(m.orders_tell(Some("chat-a"), NOW + 20_000).unwrap().is_empty());
}

#[test]
fn a_question_that_was_answered_before_it_was_told_is_not_told() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", None, NOW);
    let mut order = m.order_load("o1").unwrap().unwrap();
    asking(&mut order, NOW + 1);
    m.order_save(&mut order, &[], NOW + 1).unwrap();
    order.steps[2].note = "lo mismo".into();
    m.order_save(&mut order, &[], NOW + 2).unwrap();
    let answer = Command::Answer { step: "join".into(), asked_ms: NOW + 1, reply: crate::aether::orders::Reply::Again(String::new()), words: "sí".into() };
    assert!(order.obey(&answer, NOW + 3));
    m.order_save(&mut order, &[], NOW + 3).unwrap();
    assert!(m.orders_tell(None, NOW + 60_000).unwrap().is_empty());
}

/// Written by a program that is newer than this one: it is somebody else's.
#[test]
fn a_newer_document_is_left_alone() {
    let m = Memory::open_in_memory().unwrap();
    for id in ["o1", "o2"] { stored(&m, id, None, NOW); }
    m.conn.lock().unwrap().execute("UPDATE aether_orders SET format = 99 WHERE id = 'o1'", []).unwrap();
    assert_eq!(m.order_load("o1").unwrap_err(), NEWER);
    assert_eq!(m.orders_to_run().unwrap(), ["o2"]);
    assert_eq!(m.orders_seen(0).unwrap().iter().map(|order| order.id.as_str()).collect::<Vec<_>>(), ["o2"]);
}

#[test]
fn what_cannot_be_read_hides_nothing_else() {
    let m = Memory::open_in_memory().unwrap();
    for id in ["o1", "o2"] { stored(&m, id, None, NOW); }
    m.conn.lock().unwrap().execute_batch("UPDATE aether_orders SET body = '{' WHERE id = 'o1'; INSERT INTO aether_order_commands (order_id, ts, body) VALUES ('o2', 1, 'nada');").unwrap();
    m.order_command("o2", &Command::Pause, NOW).unwrap();
    assert!(m.order_load("o1").is_err());
    assert_eq!(m.orders_seen(0).unwrap().len(), 1);
    assert_eq!(m.order_with_commands("o2").unwrap().unwrap().1.iter().map(|(_, command)| command.clone()).collect::<Vec<_>>(), [Command::Pause]);
}

/// Whoever shows them keeps what they had, and nobody takes it for a project without orders.
#[test]
fn a_read_that_fails_is_not_an_empty_list() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", None, NOW);
    assert_eq!(m.orders_seen(0).unwrap().len(), 1);
    // That `abs` is an error while the rows are read, as one of the disk or a lock would be.
    m.conn.lock().unwrap().execute_batch("ALTER TABLE aether_orders RENAME TO kept; CREATE VIEW aether_orders AS SELECT id, status, abs(-9223372036854775807 - 1) AS format, revision, created_ms, updated_ms, body FROM kept;").unwrap();
    assert!(m.orders_seen(0).is_err());
}

/// Somebody who writes without end is told, and what was already written stays.
#[test]
fn what_nobody_reads_has_an_end() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "o1", None, NOW);
    for _ in 0..64 { assert!(m.order_command("o1", &Command::Pause, NOW).unwrap()); }
    assert_eq!(m.order_command("o1", &Command::Pause, NOW).unwrap_err(), "ese encargo todavía no lee lo último que le escribiste");
    assert_eq!(m.order_with_commands("o1").unwrap().unwrap().1.len(), 64);
}

#[test]
fn only_the_last_ones_that_ended_are_kept() {
    let m = Memory::open_in_memory().unwrap();
    for n in 0..53u64 {
        stored(&m, &format!("o{n:02}"), None, NOW + n);
        if n == 1 { continue; }
        let mut order = m.order_load(&format!("o{n:02}")).unwrap().unwrap();
        order.obey(&Command::Cancel, NOW + n);
        // A check of this one may still be running.
        if n == 0 { order.drops.push(crate::aether::orders::Job { id: "o00-1".into(), commit: "c".into(), place: Place::Here, build: false, remote: None }); }
        m.order_save(&mut order, &[], NOW + n).unwrap();
    }
    stored(&m, "last", None, NOW + 99);
    let left: Vec<String> = m.orders_seen(0).unwrap().into_iter().map(|order| order.id).collect();
    assert_eq!(left.len(), 53, "50 that ended, one at work, the new one, and the one with something left to stop");
    assert!(["o00", "o01", "o52", "last"].iter().all(|id| left.iter().any(|one| one == id)) && !left.iter().any(|id| id == "o02"));
}

/// Two processes over one file, as they are: the window writes while the other one works.
#[test]
fn two_processes_share_one_store() {
    let (path, _gone) = file();
    let (window, worker) = (Memory::open(&path).unwrap(), Memory::open(&path).unwrap());
    worker.orders_durable().unwrap();
    stored(&window, "o1", Some("chat"), NOW);
    let (mut order, _) = worker.order_with_commands("o1").unwrap().unwrap();
    order.steps[0].note = "lo hace claude".into();
    worker.order_save(&mut order, &[], NOW + 1).unwrap();
    assert_eq!(window.orders_seen(NOW).unwrap()[0].steps[0].note, "lo hace claude");
    let writer = std::thread::spawn(move || {
        for n in 0..80 {
            let command = if n % 2 == 0 { Command::Pause } else { Command::Resume };
            // It may have written more than the other one read: then it waits for it.
            while window.order_command("o1", &command, NOW + 2).is_err() { std::thread::sleep(std::time::Duration::from_millis(2)); }
        }
    });
    let (mut read, mut refused) = (0, 0);
    loop {
        let last = writer.is_finished();
        let (mut order, commands) = worker.order_with_commands("o1").unwrap().unwrap();
        for (_, command) in &commands { order.obey(command, NOW + 3); }
        let taken: Vec<i64> = commands.iter().map(|(seq, _)| *seq).collect();
        match worker.order_save(&mut order, &taken, NOW + 3) { Ok(()) => read += taken.len(), Err(Unsaved::Unread) => refused += 1, Err(other) => panic!("{other:?}") }
        if last && taken.is_empty() { break; }
    }
    writer.join().unwrap();
    assert_eq!(read, 80, "not one was lost, {refused} saves waited");
    assert_eq!(worker.order_load("o1").unwrap().unwrap().status, Status::Working);
}
