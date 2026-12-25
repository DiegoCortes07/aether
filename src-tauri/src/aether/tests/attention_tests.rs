//! The lookout, the real event projection, local Git and the chat sink. Never a real agent.
use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo};
use crate::persistence::verify_receipts::ReceiptPolicy;

fn with_events(add: impl FnOnce(&EventStore, &str)) -> Rig {
    let seq = Arc::new(Seq { replies: Mutex::default(), prompts: Mutex::default() });
    let dir = std::env::temp_dir().join(format!("chat-attention-{}", uuid::Uuid::new_v4()));
    rig_events_runner_in(seq.clone(), seq, none(), Arc::new(workspace::SystemRunner), dir, add)
}

fn emit(store: &EventStore, at: u64, id: &str, folder: &str, kind: Kind, text: Option<&str>) {
    let mut e = AgentEvent::new(Agent::Claude, id, at, kind);
    e.project = Some(folder.into());
    e.asks = kind == Kind::Message && text.is_some_and(crate::model::asks_user);
    e.text = text.map(str::to_owned);
    store.push(e);
}

#[test]
fn attention_reports_the_unfinished_session_once_and_not_a_turn_pause_or_a_declared_finish() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for (id, closing, end) in [
            ("50a58829-dd6d-4452-a2bd-000000000001", None, Kind::SessionEnd),
            ("clean-declaration", Some("Todo hecho.\nAETHER:TASK_DONE"), Kind::SessionEnd),
            ("only-a-turn", None, Kind::TurnEnd),
            ("newer-passing-test", Some("Un informe."), Kind::SessionEnd),
        ] {
            emit(store, now - 100, id, cwd, Kind::Prompt, None);
            if closing.is_some() { emit(store, now - 50, id, cwd, Kind::Message, closing); }
            emit(store, now, id, cwd, end, None);
        }
    });
    for id in ["50a58829-dd6d-4452-a2bd-000000000001", "only-a-turn", "newer-passing-test"] {
        r.memory.verify_receipt_insert(&receipt(id, &r.host.cwd, "failed", "not chat content"), now, ReceiptPolicy::default()).unwrap();
    }
    r.memory.verify_receipt_insert(&receipt("newer-passing-test", &r.host.cwd, "passed", ""), now + 1, ReceiptPolicy::default()).unwrap();
    r.aether.bind_conversation("tui");
    r.aether.settle.lock().unwrap().idle_ms = 300;
    r.aether.attach();
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while r.says().is_empty() && std::time::Instant::now() < until { std::thread::sleep(Duration::from_millis(15)); }
    std::thread::sleep(Duration::from_millis(150)); // more than one observation
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let notice = &notices[0];
    assert!(notice.contains("la última prueba registrada terminó con fallos") && notice.contains("Reanuda la sesión 00000001"), "{notice}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { suggestions }
        if protocol::suggested(suggestions) == ["Reanuda la sesión 00000001"])));
    assert!(!notice.contains("not chat content") && !notice.contains("terminó su tarea"), "{notice}");
    assert!(r.host.log.lock().unwrap().is_empty() && r.aether.question_expires().is_none() && r.prompts().is_empty());
    assert_eq!(r.memory.conversation_turns("tui", 5).iter().map(|t| &t.text).collect::<Vec<_>>(), [notice]);
}

#[test]
fn attention_checks_only_the_linked_branch_and_counts_local_changes_after_consent() {
    let repo = temp_repo();
    let linked = repo.root.join("agent-tree");
    git(&repo.repo, &["worktree", "add", "-q", "-b", "delivery", &linked.to_string_lossy()]);
    std::fs::write(linked.join("feature.txt"), "commit me").unwrap();
    git(&linked, &["add", "feature.txt"]);
    git(&linked, &["commit", "-qm", "delivery"]);
    std::fs::write(linked.join("pending.txt"), "not committed").unwrap();
    let path = workspace::real_path(&linked).unwrap().to_string_lossy().into_owned();
    let now = crate::collector::now_ms();
    let r = with_events(|store, _| {
        emit(store, now - 300, "interrupted-agent", &path, Kind::Prompt, None);
        emit(store, now - 200, "interrupted-agent", &path, Kind::Message, Some("Progreso sin declaración."));
        emit(store, now - 100, "interrupted-agent", &path, Kind::SessionEnd, None);
    });
    r.memory.aether_add_root(&repo.repo.to_string_lossy(), now).unwrap();
    r.memory.aether_add_worktree_read(&path, &repo.repo.to_string_lossy()).unwrap();
    r.aether.settle.lock().unwrap().idle_ms = 300;
    r.aether.attach();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while r.says().is_empty() && std::time::Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let notice = &notices[0];
    assert!(notice.contains("1 cambio sin commit") && notice.contains("delivery") && notice.contains("sin integrar") && notice.contains("interrupted-agent"), "{notice}");
    assert!(!notice.contains("fallos") && !notice.contains("pending.txt"));
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
}

#[test]
fn attention_uses_terminal_exit_and_deduplicates_even_when_the_lookout_restarts() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for id in ["completed-agent", "exited-agent", "active-agent", "without-evidence"] {
            emit(store, now - 200, id, cwd, Kind::Prompt, None);
            if id == "completed-agent" {
                emit(store, now - 100, id, cwd, Kind::Message, Some("RAMA LISTA PARA INTEGRAR: sí"));
            }
            emit(store, now, id, cwd, if id == "exited-agent" { Kind::TurnEnd } else { Kind::SessionEnd }, None);
        }
    });
    for id in ["completed-agent", "exited-agent", "active-agent"] {
        r.memory.verify_receipt_insert(&receipt(id, &r.host.cwd, "failed", "private"), now, ReceiptPolicy::default()).unwrap();
    }
    for (id, alive) in [("exited-agent", false), ("active-agent", true)] {
        r.host.extra.lock().unwrap().push(SessionInfo {
            linked_session_id: Some(id.into()), id: id.into(), program: "claude".into(), title: id.into(),
            cwd: r.host.cwd.clone(), started_ms: now - 300, alive, exit_code: (!alive).then_some(0), idle_ms: Some(0), agents: vec![],
        });
    }
    for _ in 0..2 {
        attention::Lookout::default().check(&r.aether, now);
    }
    assert_eq!(r.says().len(), 1, "{:?}", r.says());
    assert!(r.says()[0].contains("exited-agent"));
    assert_eq!(r.memory.aether_turns(10).len(), 1);
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
}
