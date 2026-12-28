//! Exercise the shared first request, not just the topic classifier. A second representation
//! of the same observation in the prompt must not put unrelated instructions back.
use super::*;
use crate::aether::context_tests::section;

fn two_projects() -> Rig {
    let seq = Arc::new(Seq {
        replies: Mutex::new(vec![r#"{"say":"Entendido."}"#.to_owned(); 4].into()),
        prompts: Mutex::default(),
    });
    rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        for (id, folder, text) in [
            ("machine-abcd1234", "C:/work/vmops", "CONFIGURAR_HUESPED"),
            ("design-efgh5678", "C:/work/lienzo", "MUESTRARIO_PRIVADO"),
        ] {
            let mut event = AgentEvent::new(Agent::Claude, id, now, Kind::Prompt);
            event.project = Some(folder.into());
            event.text = Some(text.into());
            store.push(event);
        }
        let mut pending = AgentEvent::new(Agent::Claude, "design-efgh5678", now + 1, Kind::PermissionRequest);
        pending.tool = Some("Bash".into());
        pending.detail = Some("NO_COPIAR_COMANDO".into());
        store.push(pending);
    })
}

#[test]
fn the_user_can_widen_attention_without_moving_the_radar_cursor() {
    let r = two_projects();
    r.aether.say_scoped("¿Cómo van todos los agentes?", false, Some("design-efgh5678")).unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    assert!(world.contains("CONFIGURAR_HUESPED") && world.contains("MUESTRARIO_PRIVADO"), "{world}");
}

#[test]
fn ordinary_questions_leave_out_ambient_work_but_keep_attention_and_permission_facts() {
    let r = two_projects();
    let now = crate::collector::now_ms();
    let asked = now - crate::monitor::BLOCK_MS - 1;
    let alert = AgentEvent::new(Agent::Claude, "design-efgh5678", asked, Kind::PermissionRequest);
    r.aether.monitor.observe_at(&alert, asked);
    r.aether.monitor.tick_at(now);
    r.aether.say("¿Cómo elijo una tipografía legible?").unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    for absent in ["MUESTRARIO_PRIVADO", "CONFIGURAR_HUESPED", "NO_COPIAR_COMANDO", "## What you did recently"] {
        assert!(!world.contains(absent), "{absent}: {world}");
    }
    for present in ["Waiting at their own permission prompt (never type into them): efgh5678",
        "UnattendedBlock on efgh5678", "## What you may do alone", "## Working roots", "session_list", "- t-gs1:"] {
        assert!(world.contains(present), "{present}: {world}");
    }
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn a_missing_tag_does_not_silently_substitute_recent_work() {
    let r = two_projects();
    r.aether.say("¿Qué hizo el agente #noexiste?").unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    assert!(!world.contains("MUESTRARIO_PRIVADO") && !world.contains("CONFIGURAR_HUESPED"), "{world}");
    assert!(world.contains("session_list") && world.contains("sin datos"), "{world}");
}

#[test]
fn a_selected_session_and_an_explicit_tag_focus_both_views_without_hiding_other_waits() {
    for (question, selected) in [
        ("¿Qué está haciendo?", Some("machine-abcd1234")),
        ("¿Cómo va el agente #abcd1234?", None),
        ("Retomemos vmops.", None),
    ] {
        let r = two_projects();
        r.aether.say_scoped(question, false, selected).unwrap();
        let prompts = r.prompts();
        let world = section(&prompts[0], "world");
        let (tree, json) = world.split_once("## First-turn observed agent evidence").unwrap();
        assert!(tree.contains("abcd1234") && json.contains("CONFIGURAR_HUESPED"), "{world}");
        assert!(tree.contains("never type into them): efgh5678"), "{tree}");
        assert!(!world.contains("MUESTRARIO_PRIVADO") && !world.contains("NO_COPIAR_COMANDO"), "{world}");
    }
}

#[test]
fn overview_after_a_focused_turn_restores_the_roster_without_mutating_the_event_store() {
    let r = two_projects();
    r.aether.say("Retomemos vmops").unwrap();
    r.aether.say("¿Cómo van todos los agentes?").unwrap();
    let prompts = r.prompts();
    assert!(!section(&prompts[0], "world").contains("MUESTRARIO_PRIVADO"));
    let world = section(&prompts[1], "world");
    for expected in ["MUESTRARIO_PRIVADO", "CONFIGURAR_HUESPED", "NO_COPIAR_COMANDO", "## What you did recently"] {
        assert!(world.contains(expected), "{expected}: {world}");
    }
    assert!(r.host.log.lock().unwrap().is_empty());
}
