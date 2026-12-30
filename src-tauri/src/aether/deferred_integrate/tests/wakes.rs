//! Which ends of a deferred integration bring the model back to the chat (`waits.rs`), and which are only a line in it.
use super::awaiting::{case, Case, QUIET};
use super::*;
use crate::aether::worktree_tools::tests::commit_file;

/// `case` with an engine that can open turns.
fn followed() -> Case {
    let c = case();
    let _ = c.h.aether.me.set(Arc::downgrade(&c.h.aether));
    c
}

/// The mission behind `slug`, as its watch left it.
fn launched(c: &Case, slug: &str, settled: Option<&str>) {
    let mut m = mission(&format!("m-{slug}"), slug, &format!("aether/{slug}-a1b2c3"), &c.repo.repo, &c.tree(slug));
    m.settled = settled.map(str::to_owned);
    c.h.aether.missions.lock().unwrap().push(m);
}

/// The only line AETHER said by itself, which the conversation keeps once.
fn only_line(c: &Case) -> String {
    let said = c.said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(c.h.aether.history().iter().filter(|turn| turn.text == said[0]).count(), 1, "{said:?}");
    said[0].clone()
}

#[test]
fn a_blocked_batch_brings_the_model_back_with_its_reason() {
    let c = followed();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    assert_eq!((c.look(), c.h.aether.wake_due()), ("waiting".into(), false));
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.terminal("uno", |t| t.alive = false);
    assert_eq!((c.look(), c.h.aether.wake_due()), ("blocked".into(), true));
    let said = only_line(&c);
    assert!(said.contains("bloqueada") && said.contains("sin commitear"), "{said}");
}

/// `followed`, in a conversation the user can leave and come back to, with what the terminal reads.
fn in_a_chat() -> (Case, crate::aether::console_queue::Receiver) {
    let c = followed();
    c.h.aether.bind_conversation("tui");
    let console = c.h.aether.console_events();
    (c, console)
}

/// Whether the open chat showed a line by itself, or how an integration ended.
fn shows(console: &crate::aether::console_queue::Receiver) -> bool {
    use crate::aether::ConsoleMessage;
    console.try_iter().any(|message| match message {
        ConsoleMessage::BackgroundSay(_) => true,
        ConsoleMessage::Event(told) => matches!(told.event, AetherEvent::IntegratorResult { .. }),
        _ => false,
    })
}

fn lines(c: &Case) -> Vec<String> {
    c.h.aether.history().into_iter().filter(|turn| turn.role == "aether" && turn.text.contains("ntegración")).map(|turn| turn.text).collect()
}

/// By then the user may be in another conversation, which asked for nothing.
#[test]
fn a_blocked_batch_is_told_to_the_chat_that_asked_for_it() {
    let (c, _console) = in_a_chat();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    assert!(c.h.aether.comes_back(), "it may say that it will be back");
    c.h.aether.new_conversation().unwrap();
    assert!(!c.h.aether.comes_back(), "nothing of this one is on its way");
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.terminal("uno", |t| t.alive = false);
    assert_eq!((c.look(), c.h.aether.wake_due()), ("blocked".into(), false));
    assert_eq!(lines(&c), Vec::<String>::new());
    c.h.aether.resume_conversation("tui").unwrap();
    assert!(c.h.aether.wake_due() && lines(&c).last().is_some_and(|text| text.contains("bloqueada")), "{:?}", lines(&c));
}

#[test]
fn a_batch_that_goes_in_by_itself_ends_in_the_chat_that_asked_for_it() {
    let (c, console) = in_a_chat();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.preauthorize();
    c.h.aether.new_conversation().unwrap();
    shows(&console);
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "started");
    let start = std::time::Instant::now();
    while !c.h.aether.background.running().is_empty() && start.elapsed() < std::time::Duration::from_secs(120) { std::thread::sleep(std::time::Duration::from_millis(20)); }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!shows(&console), "the open chat asked for nothing");
    c.h.aether.resume_conversation("tui").unwrap();
    while !c.h.aether.wake_due() && start.elapsed() < std::time::Duration::from_secs(120) { std::thread::sleep(std::time::Duration::from_millis(20)); }
    assert!(c.h.aether.wake_due(), "the chat that asked never knew how it ended");
    let said = lines(&c);
    assert!(said.iter().any(|text| text.contains("iniciada")) && said.last().unwrap().starts_with("Terminó la integración"), "{said:?}");
}

/// Its card is where the user is. The chat that asked for it keeps that it was asked.
#[test]
fn a_batch_that_is_ready_asks_where_the_user_is_and_says_so_where_it_was_asked_for() {
    let (c, _console) = in_a_chat();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    c.h.aether.new_conversation().unwrap();
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
    assert!(c.h.aether.question_expires().is_some() && lines(&c).len() == 1 && lines(&c)[0].contains(" lista."), "{:?}", lines(&c));
    c.h.aether.say("no").unwrap();
    c.h.aether.resume_conversation("tui").unwrap();
    assert!(lines(&c).last().is_some_and(|text| text.ends_with(" lista: te la pregunté en la conversación que tenías abierta.")), "{:?}", lines(&c));
}

/// They may accept it wherever they are. What was going to follow from it waits in the chat that asked.
#[test]
fn a_batch_accepted_in_another_chat_goes_on_in_the_one_that_asked_for_it() {
    let (c, _console) = in_a_chat();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    c.h.aether.new_conversation().unwrap();
    c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    assert_eq!(c.look(), "ready");
    let started = c.h.aether.say("sí").unwrap().reply;
    assert!(started.contains("Te aviso aquí cuando termine y sigo en la conversación que la pidió."), "{started}");
    assert!(!c.h.aether.comes_back(), "no turn is on its way to the open one");

    let start = std::time::Instant::now();
    let ended = || lines(&c).last().is_some_and(|text| text.starts_with("Terminó la integración"));
    while !ended() && start.elapsed() < std::time::Duration::from_secs(120) { std::thread::sleep(std::time::Duration::from_millis(20)); }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(ended() && !c.h.aether.wake_due(), "who said yes reads how it ended, and asked for nothing else: {:?}", lines(&c));
    c.h.aether.resume_conversation("tui").unwrap();
    assert!(ended() && c.h.aether.wake_due(), "the chat that asked never knew how it ended: {:?}", lines(&c));
}

#[test]
fn a_batch_that_waits_for_the_user_opens_no_turn() {
    let c = followed();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    // Its agent is silent for long now, with something to commit.
    std::fs::write(c.tree("uno").join("a medias.txt"), "x").unwrap();
    c.terminal("uno", |t| t.idle_ms = Some(700_000));
    assert_eq!((c.look(), c.h.aether.wake_due()), ("waiting".into(), false));
    assert!(only_line(&c).contains("espero a «uno»"));

    commit_file(&c.tree("uno"), "a medias.txt", "x");
    assert_eq!((c.look(), c.h.aether.wake_due()), ("ready".into(), false));
    assert!(c.said()[1].contains(" lista.") && c.h.aether.question_expires().is_some(), "{:?}", c.said());
    c.h.aether.say("no").unwrap();
    assert!(!c.h.aether.wake_due(), "their answer is all that was missing");
}

#[test]
fn a_batch_whose_agents_ended_without_commits_brings_the_model_back() {
    let c = followed();
    for slug in ["uno", "dos"] {
        git(&c.tree(slug), &["reset", "-q", "--hard", "main"]);
        c.terminal(slug, |t| t.idle_ms = Some(500));
    }
    c.preauthorize();
    for slug in ["uno", "dos"] { c.terminal(slug, |t| t.idle_ms = Some(QUIET)); }
    assert_eq!((c.look(), c.h.aether.wake_due()), ("cancelled".into(), true));
    assert!(only_line(&c).contains("no queda nada por integrar"));
}

/// With `/merge`, which leaves the branches there, or by other means that also clean them up.
#[test]
fn a_batch_the_user_integrated_meanwhile_is_only_a_line() {
    for cleaned in [false, true] {
        let c = followed();
        for slug in ["uno", "dos"] { launched(&c, slug, Some("el agente terminó (código 0)")); }
        c.terminal("dos", |t| t.idle_ms = Some(500));
        c.preauthorize();
        assert_eq!(c.look(), "waiting");
        c.host.list.lock().unwrap().clear();
        for slug in ["uno", "dos"] {
            let branch = format!("aether/{slug}-a1b2c3");
            git(&c.repo.repo, &["merge", "-q", "--no-edit", &branch]);
            if !cleaned { continue; }
            git(&c.repo.repo, &["worktree", "remove", &c.tree(slug).to_string_lossy()]);
            git(&c.repo.repo, &["branch", "-q", "-d", &branch]);
        }
        if !cleaned { for m in c.h.aether.missions.lock().unwrap().iter_mut() { m.merged = Some("deadbee".into()); } }
        assert_eq!((c.look(), c.h.aether.wake_due()), ("cancelled".into(), false), "cleaned: {cleaned}");
        assert!(only_line(&c).contains("no queda nada por integrar"));
    }
}

#[test]
fn what_the_user_discards_or_stops_opens_no_turn() {
    let c = followed();
    launched(&c, "uno", None);
    c.ask("confirm_when_ready");
    assert_eq!(c.look(), "waiting");
    c.h.aether.missions.lock().unwrap()[0].discarded = true;
    assert_eq!((c.look(), c.h.aether.wake_due()), ("cancelled".into(), false));
    assert!(only_line(&c).contains("se descartó con /discard"));

    let c = followed();
    c.terminal("uno", |t| t.idle_ms = Some(500));
    c.ask("confirm_when_ready");
    c.h.aether.stop_all();
    assert_eq!((c.look(), c.h.aether.wake_due()), ("cancelled".into(), false));
    assert!(c.said().is_empty(), "{:?}", c.said());
}

/// «Parar todo» leaves a cloud wait alone: it still ends, and says so.
#[test]
fn a_cloud_wait_that_ends_brings_the_model_back_but_not_after_a_full_stop() {
    for stopped in [false, true] {
        let c = followed();
        let memory = &c.h.memory;
        memory.cloud_enable_for_test(&c.repo.repo);
        let mut p = memory.cloud_projects().unwrap().remove(0);
        p.waiting = vec!["aether/uno-a1b2c3".into()];
        memory.cloud_store(&mut p).unwrap();
        let mut chats = Default::default();
        c.terminal("uno", |t| t.idle_ms = Some(500));
        c.h.aether.cloud_waiting_tick(&mut chats);
        assert!(!c.h.aether.wake_due(), "its agent still works");
        if stopped { c.h.aether.stop_all(); }
        c.terminal("uno", |t| t.alive = false);
        c.h.aether.cloud_waiting_tick(&mut chats);
        let queued = memory.cloud_projects().unwrap().remove(0);
        assert!(queued.waiting.is_empty() && queued.queue.len() == 1, "{:?}", queued.notice);
        let line = queued.notice.unwrap();
        let shown = c.h.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Say { text, .. } if *text == line)).count();
        let kept = c.h.aether.history().iter().filter(|turn| turn.text == line).count();
        assert_eq!((shown, kept, c.h.aether.wake_due()), (1, 1, !stopped), "{line}");
        assert!(chats.is_empty(), "nothing is left to come back");
    }
}
