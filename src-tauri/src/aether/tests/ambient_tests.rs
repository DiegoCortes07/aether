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
    for absent in [
        "MUESTRARIO_PRIVADO", "CONFIGURAR_HUESPED", "NO_COPIAR_COMANDO",
        "## What you did recently", "## Background Git", "Proyecto no identificado", "- t-gs1:",
    ] {
        assert!(!world.contains(absent), "{absent}: {world}");
    }
    for present in [
        "Waiting at their own permission prompt (never type into them): efgh5678",
        "UnattendedBlock on efgh5678",
        "## What you may do alone",
        "## Working roots",
        "session_list",
        "(+1 hosted terminals in other projects)",
    ] {
        assert!(world.contains(present), "{present}: {world}");
    }
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn radar_cursor_does_not_leak_into_ordinary_prose_but_explicit_deictic_cues_focus_it() {
    let r = two_projects();
    // Ordinary prose with an incidental Radar cursor stays Minimal (no Selected session, no unrelated project leak).
    r.aether.say_scoped("¿Cómo mejorarías el diseño de este personaje?", false, Some("design-efgh5678")).unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    for absent in ["## Selected session", "MUESTRARIO_PRIVADO", "CONFIGURAR_HUESPED", "## Background Git"] {
        assert!(!world.contains(absent), "ordinary prose leaked {absent}:\n{world}");
    }

    // Explicit deictic cues focus on the selected Radar session without leaking the other project.
    for cue in [
        "Revisa este agente",
        "Muéstrame esa sesión",
        "¿Qué pasó con el seleccionado?",
        "Inspect this agent",
    ] {
        let r = two_projects();
        r.aether.say_scoped(cue, false, Some("machine-abcd1234")).unwrap();
        let prompts = r.prompts();
        let world = section(&prompts[0], "world");
        assert!(world.contains("## Selected session"), "{cue}: missing Selected session:\n{world}");
        assert!(world.contains("CONFIGURAR_HUESPED"), "{cue}: missing focused session:\n{world}");
        assert!(!world.contains("MUESTRARIO_PRIVADO"), "{cue}: leaked unrelated project:\n{world}");
    }

    // Questions like "¿Qué hace este botón?" / "¿Cómo va el diseño?" without a cursor stay Minimal
    // (asks_about_an_agent no longer floods Overview).
    for prose in ["¿Qué hace este botón?", "¿Cómo va el diseño?"] {
        let r = two_projects();
        r.aether.say(prose).unwrap();
        let prompts = r.prompts();
        let world = section(&prompts[0], "world");
        assert!(!world.contains("CONFIGURAR_HUESPED") && !world.contains("MUESTRARIO_PRIVADO"), "{prose}: {world}");
        assert!(!world.contains("## What you did recently"), "{prose}: {world}");
    }
}

#[test]
fn fleet_overview_phrases_ignore_radar_cursor_unless_narrowed_by_a_single_folder_or_tag() {
    for phrase in [
        "¿Qué novedades hay en mis proyectos?",
        "¿En qué proyectos estamos?",
        "¿Cómo vamos?",
        "¿Cómo van todos los agentes?",
    ] {
        let r = two_projects();
        r.aether.say_scoped(phrase, false, Some("design-efgh5678")).unwrap();
        let prompts = r.prompts();
        let world = section(&prompts[0], "world");
        assert!(world.contains("CONFIGURAR_HUESPED") && world.contains("MUESTRARIO_PRIVADO"), "{phrase}:\n{world}");
        assert!(!world.contains("## Selected session"), "{phrase} must not inject Radar cursor:\n{world}");
    }

    // Narrowed by a single folder or tag -> Focused instead of Overview.
    let r = two_projects();
    r.aether.say("¿Qué novedades en el proyecto vmops?").unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    assert!(world.contains("CONFIGURAR_HUESPED") && !world.contains("MUESTRARIO_PRIVADO"), "{world}");

    let r = two_projects();
    r.aether.say("¿Cómo vamos con #abcd1234?").unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[0], "world");
    assert!(world.contains("CONFIGURAR_HUESPED") && !world.contains("MUESTRARIO_PRIVADO"), "{world}");
}

#[test]
fn basename_matching_ignores_generic_stopwords_without_a_folder_cue() {
    let now = crate::collector::now_ms();
    let make_row = |id: &str, project: &str| {
        let mut e = AgentEvent::new(Agent::Claude, id, now, Kind::Prompt);
        e.project = Some(project.into());
        e
    };
    let events = [
        make_row("sess-app1", "C:/work/app"),
        make_row("sess-docs", "C:/work/docs"),
        make_row("sess-aeth", "C:/work/aether"),
        make_row("sess-ui22", "C:/work/my-ui"),
        make_row("sess-vmop", "C:/work/vmops"),
    ];
    let rows = crate::assistant::session_rows(&events);
    let snap = snapshot::Data::default();

    // Generic stopwords alone fall back to Minimal.
    for prose in [
        "Quiero mejorar la app de notas",
        "Escribe mejores docs para la api",
        "¿Cómo funciona aether con el chat?",
        "Falla un test en main",
    ] {
        let scope = ambient::Ambient::for_turn(prose, None, None, None, None, &rows, &snap, now);
        assert!(scope.minimal(), "expected Minimal for `{prose}`, got {scope:?}");
    }

    // Preceded by an explicit folder cue -> Focused on that project.
    for (prompt, expected) in [
        ("Revisa el proyecto app", "sess-app1"),
        ("Mira la carpeta docs", "sess-docs"),
        ("Abre el repo aether", "sess-aeth"),
    ] {
        let scope = ambient::Ambient::for_turn(prompt, None, None, None, None, &rows, &snap, now);
        assert!(!scope.minimal() && !scope.overview() && scope.includes(expected), "`{prompt}` -> {scope:?}");
    }

    // Distinctive tokens (len >= 5 or containing '-'/'_') match directly.
    let by_dash = ambient::Ambient::for_turn("Revisa my-ui por favor", None, None, None, None, &rows, &snap, now);
    assert!(by_dash.includes("sess-ui22") && !by_dash.includes("sess-vmop"), "{by_dash:?}");
    let by_len = ambient::Ambient::for_turn("Seguimos con vmops", None, None, None, None, &rows, &snap, now);
    assert!(by_len.includes("sess-vmop") && !by_len.includes("sess-ui22"), "{by_len:?}");
}

#[test]
fn held_folder_and_goal_project_anchor_mental_desk_git_and_hosted_terminals() {
    struct Owned(std::path::PathBuf);
    impl Drop for Owned { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let base = std::env::temp_dir().join(format!("aether-desk-{}", uuid::Uuid::new_v4()));
    let alpha = base.join("alpha-desk");
    let beta = base.join("beta-desk");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let _owned = Owned(base);
    let alpha_str = alpha.to_string_lossy().into_owned();
    let beta_str = beta.to_string_lossy().into_owned();
    let _ = ordinary_git_fixture(&alpha_str);

    let seq = Arc::new(Seq {
        replies: Mutex::new(vec![r#"{"say":"Entendido."}"#.to_owned(); 6].into()),
        prompts: Mutex::default(),
    });
    let r = rig_events_runner(seq.clone(), seq, none(), Arc::new(workspace::SystemRunner), |store, _| {
        let now = crate::collector::now_ms();
        for (id, folder, text) in [
            ("alpha-1111", alpha_str.as_str(), "ALPHA_SECRET_WORK"),
            ("beta-2222", beta_str.as_str(), "BETA_OTHER_WORK"),
        ] {
            let mut e = AgentEvent::new(Agent::Claude, id, now, Kind::Prompt);
            e.project = Some(folder.into());
            e.text = Some(text.into());
            store.push(e);
        }
    });
    r.memory.aether_add_root(&alpha_str, 1).unwrap();
    r.memory.aether_add_root(&beta_str, 2).unwrap();
    assert!(r.aether.project_state.wait_for_facts(&alpha_str, Duration::from_secs(15)));
    r.host.extra.lock().unwrap().extend([
        SessionInfo {
            id: "alpha-term".into(), program: "claude".into(), title: "a".into(), cwd: alpha_str.clone(),
            linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
        },
        SessionInfo {
            id: "beta-term".into(), program: "codex".into(), title: "b".into(), cwd: beta_str.clone(),
            linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
        },
    ]);
    r.aether.snapshot.refresh();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while r.aether.snapshot.get().terminals.len() < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }

    // Turn 1 names alpha-desk -> pins thread destination (held_folder).
    r.aether.say("Trabajemos en alpha-desk").unwrap();
    // Turn 2 is an ordinary follow-up without naming alpha-desk -> stays focused on alpha-desk via held_folder!
    r.aether.say("¿Qué rama tenemos lista aquí?").unwrap();
    let prompts = r.prompts();
    let world = section(&prompts[1], "world");
    assert!(world.contains("ALPHA_SECRET_WORK"), "held_folder must keep alpha session:\n{world}");
    assert!(!world.contains("BETA_OTHER_WORK"), "held_folder must omit beta session:\n{world}");
    assert!(world.contains("## Background Git") && world.contains("fixture-branch"), "single-project Focused must resolve Background Git:\n{world}");
    assert!(world.contains("- t-alpha-term:"), "matching project terminal must appear:\n{world}");
    assert!(!world.contains("- t-beta-term:") && !world.contains("- t-gs1:"), "other projects' terminals must be omitted:\n{world}");
    assert!(world.contains("(+2 hosted terminals in other projects)"), "other projects' terminals must be counted:\n{world}");
}

#[test]
fn parent_child_expansion_prioritizes_live_relatives_before_ended_ones() {
    let now = 1_800_000_000_000u64;
    let mut events = Vec::new();
    let mut root = AgentEvent::new(Agent::Claude, "root-orch", now - 5_000, Kind::Prompt);
    root.project = Some("C:/work/vmops".into());
    events.push(root);
    // 20 ended children + 25 live children under the same orchestrator.
    for i in 0..20u64 {
        let id = format!("ended-{i:02}");
        let mut p = AgentEvent::new(Agent::Claude, &id, now - 40_000 + i * 10, Kind::Prompt);
        p.parent_session_id = Some("root-orch".into());
        let mut end = AgentEvent::new(Agent::Claude, &id, now - 39_000 + i * 10, Kind::SessionEnd);
        end.parent_session_id = Some("root-orch".into());
        events.push(p);
        events.push(end);
    }
    for i in 0..25u64 {
        let id = format!("live-{i:02}");
        let mut p = AgentEvent::new(Agent::Claude, &id, now - 2_000 + i * 10, Kind::Prompt);
        p.parent_session_id = Some("root-orch".into());
        events.push(p);
    }
    let rows = crate::assistant::session_rows(&events);
    let snap = snapshot::Data::default();
    let scope = ambient::Ambient::for_turn("Revisa #root-orch", Some("root-orch"), None, None, None, &rows, &snap, now);
    let live_kept = (0..25).filter(|i| scope.includes(&format!("live-{i:02}"))).count();
    let ended_kept = (0..20).filter(|i| scope.includes(&format!("ended-{i:02}"))).count();
    assert_eq!(live_kept, 24, "live relatives must get up to +24 slots before ended relatives");
    assert_eq!(ended_kept, 8, "ended relatives must be bounded to +8 slots");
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

#[test]
fn twenty_agents_across_many_projects_scale_honestly_under_overview_focused_and_minimal_desks() {
    let now = crate::collector::now_ms();
    let seq = Arc::new(Seq {
        replies: Mutex::new(vec![r#"{"say":"Entendido."}"#.to_owned(); 4].into()),
        prompts: Mutex::default(),
    });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        for i in 0..20u64 {
            let sid = format!("fleet-agent-{i:02}");
            let folder = format!("C:/work/proj-{:02}", i % 8);
            let mut p = AgentEvent::new(Agent::Claude, &sid, now - 5_000 + i * 10, Kind::Prompt);
            p.project = Some(folder.clone());
            p.text = Some(format!("TASK_MARKER_{i:02}"));
            store.push(p);
            if i == 19 {
                let mut wait = AgentEvent::new(Agent::Claude, &sid, now - 100, Kind::PermissionRequest);
                wait.project = Some(folder);
                wait.tool = Some("Bash".into());
                store.push(wait);
            }
        }
    });

    // Populate 8 remembered projects in SQLite via real Memory::observe flush.
    for p_idx in 0..8u64 {
        let folder = format!("C:/work/proj-{p_idx:02}");
        let sid = format!("mem-sess-{p_idx:02}");
        let mut p = AgentEvent::new(Agent::Claude, &sid, now - 10_000 + p_idx * 100, Kind::Prompt);
        p.project = Some(folder.clone());
        let mut end = AgentEvent::new(Agent::Claude, &sid, now - 9_900 + p_idx * 100, Kind::TurnEnd);
        end.project = Some(folder);
        r.memory.observe(&p);
        r.memory.observe(&end);
    }
    assert_eq!(r.memory.top_projects(20).len(), 8);

    // Seed 10 open alerts in the monitor.
    for a_idx in 0..10u64 {
        let asked = now - crate::monitor::BLOCK_MS - 100 - a_idx;
        let ev = AgentEvent::new(Agent::Claude, &format!("fleet-agent-{a_idx:02}"), asked, Kind::PermissionRequest);
        r.aether.monitor.observe_at(&ev, asked);
    }
    r.aether.monitor.tick_at(now);

    // Seed 14 extra hosted terminals (+1 default t-gs1 = 15 total).
    r.host.extra.lock().unwrap().extend((0..14).map(|i| SessionInfo {
        id: format!("ht{i:02}"),
        program: "claude".into(),
        title: format!("h{i}"),
        cwd: format!("C:/work/proj-{:02}", i % 8),
        linked_session_id: None,
        started_ms: 1,
        alive: true,
        exit_code: None,
        idle_ms: None,
        agents: vec![],
    }));
    r.aether.snapshot.refresh();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while r.aether.snapshot.get().terminals.len() < 15 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }

    // 1) Overview: bounded, honest overflow counts, priority sections above Agents, no duplicate agentTree, evidence <= 8 KiB.
    r.aether.say("¿Cómo van todos los agentes?").unwrap();
    // 2) Focused on proj-03: only proj-03 sessions & terminals, zero unrelated tasks, honest other-terminals count.
    r.aether.say("Retomemos proj-03").unwrap();
    // 3) Minimal: no unrelated agents/evidence/memories/git, while keeping open alerts & permission waits.
    r.aether.say("¿Cómo elijo el espaciado entre botones?").unwrap();

    let prompts = r.prompts();
    let overview = section(&prompts[0], "world");
    let pos_alerts = overview.find("## Open alerts").expect("alerts section");
    let pos_mem = overview.find("## Remembered about projects").expect("remembered section");
    let pos_agents = overview.find("## Agents and sessions").expect("agents section");
    assert!(pos_alerts < pos_agents && pos_mem < pos_agents, "alerts & project memory must sit above Agents:\n{overview}");
    assert!(overview.contains("(+2 more open alerts not shown)"), "{overview}");
    assert!(overview.contains("(+3 more remembered projects not shown)"), "{overview}");
    assert!(overview.contains("(+3 more hosted terminals not shown)"), "{overview}");
    let ev_raw = overview.split("## First-turn observed agent evidence\n").nth(1).unwrap().lines().next().unwrap();
    assert!(ev_raw.len() <= 8_000, "evidence exceeded 8 KiB: {}", ev_raw.len());
    let ev_json: serde_json::Value = serde_json::from_str(ev_raw).unwrap();
    assert!(ev_json.get("agentTree").is_none(), "agentTree must be removed:\n{ev_json}");
    let kept_live = ev_json["live"].as_array().unwrap().len();
    let omitted_live = ev_json["omittedLiveCount"].as_u64().unwrap() as usize;
    // 20 fleet agents + 1 default `radar-1` session seeded by `rig_events`.
    assert_eq!(kept_live + omitted_live, 21, "all 21 observed agents must be accounted for:\n{ev_json}");
    assert!(omitted_live >= 9 && ev_json["truncated"] == serde_json::json!(true), "{ev_json}");

    let focused = section(&prompts[1], "world");
    assert!(focused.contains("TASK_MARKER_03") && focused.contains("TASK_MARKER_11") && focused.contains("TASK_MARKER_19"), "{focused}");
    assert!(!focused.contains("TASK_MARKER_00") && !focused.contains("TASK_MARKER_01"), "unrelated project leaked:\n{focused}");
    assert!(focused.contains("hosted terminals in other projects)"), "{focused}");
    let foc_raw = focused.split("## First-turn observed agent evidence\n").nth(1).unwrap().lines().next().unwrap();
    let foc_json: serde_json::Value = serde_json::from_str(foc_raw).unwrap();
    assert_eq!(foc_json["omittedLiveCount"], serde_json::json!(0));
    assert_eq!(foc_json["truncated"], serde_json::json!(false));

    let minimal = section(&prompts[2], "world");
    assert!(!minimal.contains("TASK_MARKER_03") && !minimal.contains("## First-turn observed agent evidence"), "{minimal}");
    assert!(!minimal.contains("## Remembered about projects") && !minimal.contains("## Background Git"), "{minimal}");
    assert!(minimal.contains("## Open alerts") && minimal.contains("Waiting at their own permission prompt"), "{minimal}");
}

#[test]
fn named_harness_status_query_focuses_that_harness_without_catching_ordinary_prose_or_web_queries() {
    let now = crate::collector::now_ms();
    let seq = Arc::new(Seq {
        replies: Mutex::new(vec![r#"{"say":"Entendido."}"#.to_owned(); 4].into()),
        prompts: Mutex::default(),
    });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let mut claude = AgentEvent::new(Agent::Claude, "claude-1111", now, Kind::Prompt);
        claude.project = Some("C:/work/compiler".into());
        claude.text = Some("Revisar el compilador".into());
        store.push(claude);
        let mut codex = AgentEvent::new(Agent::Codex, "codex-2222", now, Kind::Prompt);
        codex.project = Some("C:/work/frontend".into());
        codex.text = Some("CODEX_OTHER_TASK".into());
        store.push(codex);
    });

    r.aether.say("¿Qué está haciendo Claude?").unwrap();
    r.aether.say("¿Qué hace este botón?").unwrap();
    r.aether.say("¿Cómo va el diseño?").unwrap();
    r.aether.say("Busca en internet qué novedades trae Claude").unwrap();

    let prompts = r.prompts();
    let claude_world = section(&prompts[0], "world");
    assert!(claude_world.contains("Revisar el compilador"), "{claude_world}");
    assert!(!claude_world.contains("CODEX_OTHER_TASK"), "unrelated harness must stay out:\n{claude_world}");

    for (idx, label) in [(1, "botón"), (2, "diseño"), (3, "web query")] {
        let w = section(&prompts[idx], "world");
        assert!(!w.contains("Revisar el compilador") && !w.contains("CODEX_OTHER_TASK"), "{label} must stay Minimal:\n{w}");
    }
}
