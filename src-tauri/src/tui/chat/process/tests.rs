use super::*;

fn text(line: Line<'static>) -> String { line.to_string() }

/// A single call that ended, as `Log::push_tool` keeps it, in a wide row.
fn done(tool: &str, ok: bool, argument: &str) -> String {
    let detail = if argument.is_empty() { String::new() } else { format!("{ARGUMENT}{argument}") };
    text(ended(tool, ok, &detail, 1, None, 90))
}

#[test]
fn every_tool_the_engine_offers_is_said_in_words_and_never_by_its_name() {
    let offered: Vec<String> = crate::aether::native_tools::tools_for(false, "").iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect();
    assert!(offered.len() > 40, "{offered:?}");
    // Those a section of the turn adds, the answers the engine gives by itself and the names an approved action reports.
    let others = [
        "edit_file", "write_file", "run_command", "run_operation", "aether_operation", "aether_stop_process", "resume_agent", "restart_agent", "dispatch_pipeline", "pipeline_create", "pipeline_resume", "pipeline_cancel",
        "workbench_start", "workbench_resume", "workbench_pause", "workbench_cancel", "workbench_return", "workbench_limits", "live_test_plan", "live_test_note", "mcp_call",
        "computer_task", "computer_observe", "computer_act", "cloud_integration", "cloud_machine", "aether_cloud_machine", "aether_cloud_delivery", "aether_cloud_vm", "aether_cloud_auth", "web_search", "web_research_intent", "resolve_mission",
        "work_alerts", "work_worktrees", "forget_launch_folder", "term_spawn", "term_write", "term_kill", "term_key", "term_restart", "term_resume",
        "term_forget", "aether_edit", "aether_run", "aether_dispatch_mission", "aether_compare_missions", "aether_merge_mission", "aether_deliver_mission",
        "aether_worktrees_integrate", "aether_agent_integration", "aether_git_publish", "aether_memory_save", "computer_live", "computer_use",
    ];
    for tool in offered.iter().map(String::as_str).chain(others) {
        assert!(words(tool).is_some(), "{tool} has no words");
        for tense in [Tense::Now, Tense::Done, Tense::Failed] {
            let (said, _) = sentence(tool, tense, &[], 1);
            assert!(!said.contains('_') && !said.contains('{') && said.chars().next().is_some_and(char::is_uppercase), "{tool}: {said}");
        }
    }
    // One of another server, or a new one, is said by the only thing known of it.
    assert_eq!(done("herramienta_nueva", true, ""), " ✓ Usé herramienta_nueva");
    assert_eq!(done("herramienta_nueva", false, ""), " ✕ No pude usar herramienta_nueva");
}

#[test]
fn every_act_of_the_hands_is_said_in_words_once_it_ended() {
    use aether_desktop::{Act, Button, Chord, Key, Point};
    let at = Point { x: 1, y: 1 };
    let click = |button, count| Act::Click { at, button, count };
    let press = |times| Act::Press { chord: Chord { ctrl: false, alt: false, shift: false, win: false, key: Key::Enter }, times };
    let scroll = |down, right| Act::Scroll { at: None, down, right };
    for (act, done, undone) in [
        (click(Button::Left, 1), "Hice clic en Edge", "No pude hacer clic en Edge"),
        (click(Button::Right, 1), "Hice clic derecho en Edge", "No pude hacer clic derecho en Edge"),
        (click(Button::Left, 2), "Hice doble clic en Edge", "No pude hacer doble clic en Edge"),
        (click(Button::Left, 3), "Hice triple clic en Edge", "No pude hacer triple clic en Edge"),
        (Act::Move { at }, "Moví el puntero en Edge", "No pude mover el puntero en Edge"),
        (Act::Drag { path: vec![at, at] }, "Arrastré con el ratón en Edge", "No pude arrastrar con el ratón en Edge"),
        (scroll(3, 0), "Me desplacé hacia abajo en Edge", "No pude desplazarme hacia abajo en Edge"),
        (scroll(-3, 0), "Me desplacé hacia arriba en Edge", "No pude desplazarme hacia arriba en Edge"),
        (scroll(0, -1), "Me desplacé a la izquierda en Edge", "No pude desplazarme a la izquierda en Edge"),
        (scroll(0, 1), "Me desplacé a la derecha en Edge", "No pude desplazarme a la derecha en Edge"),
        (Act::Type { text: "clave".into() }, "Escribí 5 caracteres en Edge", "No pude escribir 5 caracteres en Edge"),
        (press(1), "Pulsé enter en Edge", "No pude pulsar enter en Edge"),
        (press(3), "Pulsé enter 3 veces en Edge", "No pude pulsar enter 3 veces en Edge"),
        // Where they land is what they name.
        (Act::Open { app: "spotify".into() }, "Abrí spotify", "No pude abrir spotify"),
        (Act::Focus { window: "Correo".into() }, "Pasé a Correo", "No pude pasar a Correo"),
    ] {
        let said = |done| gesture(&Step { what: aether_desktop::grammar::describe(&act), app: "Edge".into(), done, times: 1 });
        assert_eq!((said(true).as_str(), said(false).as_str()), (done, undone));
    }
}

#[test]
fn a_task_on_the_desktop_shows_its_newest_acts_still_and_leaves_one_line() {
    use crate::aether::pilot::Trail;
    let step = |what: &str, app: &str, done, times| Step { what: what.into(), app: app.into(), done, times };
    let trail = Trail { acts: 5, undone: 1, steps: [step("clic", "Edge", true, 3), step("escribe 12 caracteres", "", false, 1), step("abre spotify", "", true, 1)].into() };
    let said = |state, paused, trail: &Trail| desktop(&Progress { state, paused, trail: trail.clone() }, 90).into_iter().map(text).collect::<Vec<_>>();
    let rows = said(Mark::Acting, false, &trail);
    assert_eq!(rows, [" ✓ Hice clic en Edge · 3 veces", " ✕ No pude escribir 12 caracteres", " ✓ Abrí spotify", " ● Mirando tu pantalla y dando el siguiente paso"]);
    // Before its first act there is only what it is at; the ones that no longer have a row are counted.
    assert_eq!(said(Mark::Acting, false, &Trail::default()), rows[3..]);
    assert_eq!(said(Mark::Acting, false, &Trail { acts: 12, ..trail.clone() })[..2], [" · 12 acciones en tu computador", rows[0].as_str()]);
    for (state, paused, last) in [
        (Mark::Asking, false, " ◆ Esperando tu respuesta para seguir en tu computador"),
        (Mark::Held, false, " ◆ Tienes tú el ratón o el teclado: sigo cuando los sueltes"),
        (Mark::Held, true, " ◆ En pausa: escribe «sigue» y continúo"),
    ] {
        assert_eq!(said(state, paused, &trail).last().map(String::as_str), Some(last));
    }
    for width in [20, 34, 60] {
        let rows = desktop(&Progress { state: Mark::Held, paused: false, trail: Trail { acts: 12, ..trail.clone() } }, width);
        assert!(rows.iter().all(|row| row.width() <= width), "{width}: {rows:?}");
    }

    let line = |acts, undone, steps: &[Step], ms| desktop_over(&Over { trail: Trail { acts, undone, steps: steps.to_vec().into() }, took: Duration::from_millis(ms) });
    assert_eq!(line(1, 0, &[step("abre spotify", "", true, 1)], 420), "Abrí spotify · 420 ms");
    assert_eq!(line(1, 1, &[step("abre spotify", "", false, 1)], 420), "No pude abrir spotify · 420 ms");
    assert_eq!(line(12, 0, &[step("clic", "Edge", true, 1)], 34_200), "12 acciones en tu computador · 34,2 s");
    assert_eq!(line(12, 1, &[step("clic", "Edge", true, 1)], 34_200), "12 acciones en tu computador · 1 no se hizo · 34,2 s");
    assert_eq!(line(12, 2, &[step("clic", "Edge", true, 1)], 65_000), "12 acciones en tu computador · 2 no se hicieron · 1 min 05 s");
}

#[test]
fn a_call_names_what_it_acted_on_as_a_person_would() {
    for (tool, argument, said) in [
        ("read_file", "src/tui/chat.rs", " ✓ Leí chat.rs"),
        ("read_file", "", " ✓ Leí un archivo"),
        ("list_dir", "C:\\work\\aether\\docs\\", " ✓ Miré la carpeta docs"),
        ("list_dir", ".", " ✓ Miré una carpeta"),
        ("search", "«PlanTracker» en aether", " ✓ Busqué «PlanTracker» en aether"),
        ("git_status", "C:/work/aether", " ✓ Revisé el estado de git en aether"),
        ("git", "log en aether", " ✓ Consulté git log en aether"),
        ("terminal_agents", "t-gs1", " ✓ Miré la terminal t-gs1"),
        ("term_write", "t-gs1", " ✓ Escribí a t-gs1"),
        ("mission_status", "mejorar-chat", " ✓ Revisé la misión mejorar-chat"),
        // How a session was read says nothing to a person; whose it is does.
        ("session_read", "claude #a1b2c3 index kinds=user", " ✓ Leí una conversación de Claude Code"),
        ("session_read", "? tail", " ✓ Leí la conversación de un agente"),
        ("session_list", "pi skip=40 limit=20", " ✓ Miré las conversaciones de Gentle Shell"),
        ("session_list", "? @aether-lab limit=20", " ✓ Miré las conversaciones de aether-lab"),
        ("session_read", "claude @aether-lab #a1b2c3 at=61", " ✓ Leí una conversación de aether-lab"),
        ("session_read", "? @cloud- #a1b2c3 text", " ✓ Leí una conversación de un trabajo en la nube"),
        // An id the engine masked names nothing, and a program is no place.
        ("agent_status", "[redacted]", " ✓ Revisé qué hacen tus agentes"),
        ("mission_status", "[redacted]", " ✓ Revisé tus misiones"),
        ("read_file", "C:/[redacted]/notas.md", " ✓ Leí notas.md"),
        ("start_agent", "claude", " ✓ Preparé el lanzamiento de un agente"),
        ("message_agent", "all", " ✓ Preparé un mensaje para todos tus agentes"),
        // What was only proposed was prepared; the action the user approved says that it was done.
        ("dispatch_mission", "C:/work/aether", " ✓ Preparé el lanzamiento de un agente en aether"),
        ("aether_dispatch_mission", "", " ✓ Lancé el agente"),
        ("term_spawn", "Claude Code", " ✓ Abrí Claude Code en su terminal"),
        ("aether_run", "cargo check", " ✓ Ejecuté cargo check"),
        ("aether_cloud_delivery", "", " ✓ Inicié la entrega en la nube"),
        ("aether_cloud_vm", "", " ✓ Inicié la preparación de la VM en la nube"),
        ("aether_cloud_auth", "", " ✓ Inicié el inicio de sesión en tu máquina"),
        ("web_search", "calendario de eclipses", " ✓ Busqué «calendario de eclipses» en la web"),
    ] {
        assert_eq!(done(tool, true, argument), said, "{tool} {argument}");
    }
    assert_eq!(done("read_file", false, "docs/plan.md"), " ✕ No pude leer plan.md");
    assert_eq!(done("web_search", false, ""), " ✕ No pude buscar en la web");
}

#[test]
fn several_calls_are_one_sentence_that_counts_the_different_things() {
    let many = |tool: &str, detail: &str, times: u32| text(ended(tool, true, &format!("{ARGUMENT}{detail}"), times, None, 90));
    assert_eq!(many("read_file", "src/a.rs (10 ms) · src/b.rs (20 ms) · docs/c.md (30 ms)", 3), " ✓ Leí 3 archivos · a.rs · b.rs · c.md");
    assert_eq!(many("read_file", "chat/mod.rs (10 ms) · panel/mod.rs (20 ms)", 2), " ✓ Leí 2 archivos · chat/mod.rs · panel/mod.rs", "the same name twice says its folder");
    // The pages of one file are one file.
    assert_eq!(many("read_file", "src/a.rs (10 ms) · src/a.rs (20 ms)", 2), " ✓ Leí 2 veces a.rs");
    assert_eq!(many("session_read", "claude #a1b2c3 index (1 ms) · claude #a1b2c3 text (2 ms)", 2), " ✓ Leí 2 veces una conversación de Claude Code");
    assert_eq!(many("session_read", "claude #a1b2c3 index (1 ms) · codex #d4e5f6 index (2 ms)", 2), " ✓ Leí 2 conversaciones de tus agentes · Claude Code · Codex");
    assert_eq!(many("git", "log en aether (22 ms) · diff en aether (19 ms)", 2), " ✓ Consulté 2 veces git · log en aether · diff en aether");
    assert_eq!(text(ended("agent_tree", true, "", 3, None, 90)), " ✓ Revisé 3 veces qué hacen tus agentes");
    // Two calls and one name, a masked id among them or a text that holds the mark between two: none is named.
    assert_eq!(many("terminal_agents", "t-gs1 (20 ms)", 2), " ✓ Miré 2 veces las terminales de tus agentes");
    assert_eq!(many("mission_status", "[redacted] (1 ms) · mejorar-chat (2 ms)", 2), " ✓ Revisé 2 veces tus misiones");
    assert_eq!(many("search", "«a · b» en src (10 ms) · «c» en src (20 ms)", 2), " ✓ Busqué 2 veces en los archivos");
}

#[test]
fn a_time_is_said_once_it_is_worth_reading_and_a_long_call_also_says_its_limit() {
    let took = |ms| text(ended("git_status", true, "", 1, Some(ms), 60));
    assert_eq!(took(99), " ✓ Revisé el estado de git");
    assert_eq!(took(312), " ✓ Revisé el estado de git  312 ms");
    assert_eq!(took(2_340), " ✓ Revisé el estado de git  2,3 s");
    let at = |secs| text(running("git_status", "C:/work/aether", 0, secs, 80));
    assert_eq!(at(0), " ◓ Revisando el estado de git en aether");
    assert_eq!(at(4), " ◓ Revisando el estado de git en aether  4 s");
    assert_eq!(at(20), " ◓ Revisando el estado de git en aether  20 s · límite 75 s");
    // It turns with the live row's clock, and its words are cleaned like every text of the log.
    assert_eq!(text(running("read_file", "notas\u{1b}[31m.md", 1, 0, 80)), " ◑ Leyendo notas.md");
}

#[test]
fn each_part_of_a_long_action_is_said_while_it_goes_on_and_once_it_is_over() {
    let agent = |stops| Stage::Agent { label: "Codex en web".into(), stops, nth: 2, of: 5 };
    let results = |count| Stage::Results { provider: "Claude Code".into(), count };
    for (stage, now, done) in [
        (Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() }, "Lanzando el agente", "Lancé el agente"),
        (Stage::Action { tool: "aether_run".into(), acts_on: "cargo check".into() }, "Ejecutando cargo check", "Ejecuté cargo check"),
        (Stage::Brief, "Escribiendo el encargo del agente", "Escribí el encargo del agente"),
        (Stage::Worktree("parser".into()), "Creando el worktree «parser»", "Creé el worktree «parser»"),
        (Stage::Terminal("Claude Code".into()), "Abriendo Claude Code en su terminal", "Abrí Claude Code en su terminal"),
        (agent(false), "Escribiendo a Codex en web · 2 de 5", "Escribí a Codex en web · 2 de 5"),
        (agent(true), "Deteniendo a Codex en web · 2 de 5", "Detuve a Codex en web · 2 de 5"),
        (Stage::Review { mission: "parser".into(), engine: "Claude".into() }, "Claude revisa los cambios de «parser»", "Claude revisó los cambios de «parser»"),
        (Stage::Web { query: "eclipses 2027".into(), provider: "Claude Code".into() }, "Buscando «eclipses 2027» en la web con Claude Code", "Busqué «eclipses 2027» en la web con Claude Code"),
        (results(1), "Claude Code resume 1 resultado", "Claude Code resumió 1 resultado"),
        (results(7), "Claude Code resume 7 resultados", "Claude Code resumió 7 resultados"),
    ] {
        assert_eq!((part(&stage, Tense::Now).as_str(), part(&stage, Tense::Done).as_str()), (now, done));
    }
}

#[test]
fn the_parts_hang_from_their_action_and_those_that_are_over_say_how_long_they_took() {
    let began = Instant::now() - std::time::Duration::from_millis(4_300);
    let at = |stage, ms| (stage, began + std::time::Duration::from_millis(ms));
    let action = || at(Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() }, 0);
    let rows = |stages: &[(Stage, Instant)], width| parts(stages, 0, width).into_iter().map(text).collect::<Vec<_>>();
    assert_eq!(rows(&[action()], 90), [" ◓ Lanzando el agente  4 s"]);
    // One that was over at once says no time, as a call.
    let stages = [action(), at(Stage::Brief, 20), at(Stage::Worktree("par\u{1b}[31mser".into()), 60), at(Stage::Terminal("Codex".into()), 1_260)];
    let whole = rows(&stages, 90);
    // Its clock is the one of the whole action, and the end of its row says which tool it is.
    assert!(whole[0].starts_with(" ◓ Lanzando el agente  4 s ") && whole[0].trim_end().ends_with(" aether_dispatch_mission"), "{whole:?}");
    assert_eq!(whole[1..], [
        " ├─ ✓ Escribí el encargo del agente",
        " ├─ ✓ Creé el worktree «parser»  1,2 s",
        " ╰─ ◓ Abriendo Codex en su terminal  3 s",
    ]);
    // Without room for the tree the action leaves its row to them.
    let narrow = rows(&stages, 23);
    assert_eq!(narrow.len(), 3, "{narrow:?}");
    assert!(narrow[0].starts_with(" ✓ Escribí el") && narrow[2].starts_with(" ◓ Abriendo"), "{narrow:?}");
}

#[test]
fn the_wait_for_the_model_is_said_by_the_signs_it_gave() {
    let row = |model: Option<&str>, asked, heard: Option<u64>, writes| {
        let wait = Wait { model: model.map(str::to_owned), asked: Duration::from_secs(asked), heard: heard.map(Duration::from_secs) };
        waiting(&wait, writes, false, 0, 90).map(text)
    };
    let said = |row: Option<String>, words: &str| assert_eq!(row.as_deref(), Some(words));
    said(row(Some("Claude Opus 5.5"), 0, None, false), " ◓ Esperando a Claude Opus 5.5");
    said(row(Some("Gemini 4 Neon (High)"), 14, None, false), " ◓ Esperando a Gemini 4 Neon  14 s");
    said(row(Some("Claude Opus 5.5"), 22, None, false), " ◓ Esperando a Claude Opus 5.5  22 s · límite 90 s");
    // It works: however long that takes, there is no limit to say.
    said(row(Some("Claude Opus 5.5"), 80, Some(1), false), " ◓ Claude Opus 5.5 prepara el siguiente paso  1 min 20 s");
    // It went quiet: since when, not how long the whole wait is.
    said(row(Some("Claude Opus 5.5"), 80, Some(16), false), " ◓ Claude Opus 5.5 no da señales  16 s · límite 90 s");
    // While it writes only a silence is said.
    assert_eq!((row(None, 5, None, true), row(None, 40, Some(2), true)), (None, None));
    said(row(Some("Claude Opus 5.5"), 40, Some(20), true), " ◓ Claude Opus 5.5 no da señales  20 s · límite 90 s");
    // Nobody said which model it is.
    said(row(None, 3, None, false), " ◓ Esperando al modelo  3 s");
    said(row(None, 3, Some(0), false), " ◓ El modelo prepara el siguiente paso  3 s");
    // A refused launch ends the turn sooner, and nobody told this row when.
    let wait = Wait { model: None, asked: Duration::from_secs(22), heard: None };
    said(waiting(&wait, false, true, 0, 90).map(text), " ◓ Esperando al modelo  22 s");
}

#[test]
fn a_narrow_row_gives_up_the_names_then_the_time_and_last_the_end_of_its_words() {
    let detail = format!("{ARGUMENT}uno.rs (10 ms) · dos.rs (20 ms) · tres.rs (30 ms)");
    let at = |width| text(ended("read_file", true, &detail, 3, Some(1_100), width));
    assert_eq!(at(60), " ✓ Leí 3 archivos · uno.rs · dos.rs · tres.rs  1,1 s");
    assert_eq!(at(32), " ✓ Leí 3 archivos · uno.rs…  1,1 s");
    assert_eq!(at(21), " ✓ Leí 3 archivos  1,1 s");
    assert_eq!(at(16), " ✓ Leí 3 archivos");
    assert_eq!(at(8), " ✓ Leí 3 a…");
    for width in 0..70 {
        assert!(cells(&at(width)) <= 3 + width, "{width}: {}", at(width));
    }
}
