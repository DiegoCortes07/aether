use super::*;

fn parse(line: &str) -> Option<Result<Direct, String>> {
    let (word, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    Direct::parse(word, arg)
}

fn ok(line: &str) -> Direct {
    match parse(line) {
        Some(Ok(direct)) => direct,
        other => panic!("{line:?}: {other:?}"),
    }
}

fn usage(line: &str) -> String {
    match parse(line) {
        Some(Err(note)) => note,
        other => panic!("{line:?} should be refused with its usage: {other:?}"),
    }
}

#[test]
fn every_agent_command_parses_its_arguments() {
    assert_eq!(ok("agents"), Direct::Agents);
    assert_eq!(ok("missions"), Direct::Missions);
    assert_eq!(ok("tail codex"), Direct::Tail { agent: "codex".into(), lines: TAIL_DEFAULT });
    assert_eq!(ok("tail t-a1 5"), Direct::Tail { agent: "t-a1".into(), lines: 5 });
    assert_eq!(ok("tail t-a1 500"), Direct::Tail { agent: "t-a1".into(), lines: TAIL_MAX }, "at most 60 lines");
    assert_eq!(ok("send codex corre  los tests"), Direct::Send { agent: "codex".into(), text: "corre  los tests".into() });
    assert_eq!(ok("stop t-a1"), Direct::Stop { agent: "t-a1".into() });
    assert_eq!(ok("open build"), Direct::Open { agent: "build".into() });
    assert_eq!(ok("diff cmd"), Direct::Diff { mission: "cmd".into() });
    assert_eq!(ok("recommend arregla el login"), Direct::Recommend { task: "arregla el login".into() });
    assert_eq!(ok("new codex arregla el login"), Direct::New { program: "codex".into(), folder: None, task: "arregla el login".into() });
    assert_eq!(ok(r"new claude @C:\repo revisa la UI"), Direct::New { program: "claude".into(), folder: Some(r"C:\repo".into()), task: "revisa la UI".into() });
    assert_eq!(ok(r#"new claude @"C:\Mis repos\app" revisa la UI"#), Direct::New { program: "claude".into(), folder: Some(r"C:\Mis repos\app".into()), task: "revisa la UI".into() }, "a quoted folder with spaces");
    assert_eq!(ok(r"mission C:\repo agrega un test"), Direct::Mission { repo: r"C:\repo".into(), task: "agrega un test".into() });
    assert_eq!(ok(r#"mission "C:\Mis repos\app" agrega un test"#), Direct::Mission { repo: r"C:\Mis repos\app".into(), task: "agrega un test".into() });
    assert_eq!(ok(r"mission @C:\repo agrega un test"), Direct::Mission { repo: r"C:\repo".into(), task: "agrega un test".into() }, "an @ before the repo is allowed");
    assert_eq!(ok("tail \"fix login\""), Direct::Tail { agent: "fix login".into(), lines: TAIL_DEFAULT }, "a quoted title");
}

#[test]
fn arguments_that_do_not_fit_are_refused_with_the_usage_of_the_table() {
    for (line, name) in [
        ("agents x", "agents"), ("missions x", "missions"), ("tail", "tail"), ("tail a b", "tail"), ("tail a 0", "tail"), ("tail a 3 4", "tail"),
        ("send", "send"), ("send codex", "send"), ("send codex   ", "send"), ("stop", "stop"), ("stop a b", "stop"), ("open", "open"),
        ("open a b", "open"), ("diff", "diff"), ("recommend", "recommend"), ("new", "new"), ("new codex", "new"), ("new codex @C:\\repo", "new"),
        ("new codex @ tarea", "new"), ("mission", "mission"), ("mission C:\\repo", "mission"), ("mission @ tarea", "mission"),
    ] {
        let note = usage(line);
        let command = find(name).unwrap();
        assert_eq!(note, format!("Uso: {} — {}.", command.usage, command.about), "{line:?}");
    }
    assert!(parse("provider deepseek").is_none() && parse("clear").is_none() && parse("zzz").is_none(), "only the agent commands are parsed here");
}

#[test]
fn each_command_calls_its_tool_with_the_arguments_the_tool_takes() {
    let call = |d: Direct, folder: Option<&str>| d.call(folder).map(|c| (c.tool, c.args));
    assert_eq!(call(Direct::Agents, None), Some(("terminal_agents".into(), json!({}))));
    assert_eq!(call(ok("tail codex 7"), None), Some(("terminal_agents".into(), json!({"target": "codex", "lines": 7}))));
    assert_eq!(call(ok("send codex hola"), None), Some(("message_agent".into(), json!({"target": "codex", "text": "hola"}))));
    assert_eq!(call(ok("stop codex"), None), Some(("stop_agent".into(), json!({"target": "codex"}))));
    assert_eq!(call(ok("new codex @C:/r tarea"), Some("C:/radar")), Some(("start_agent".into(), json!({"program": "codex", "folder": "C:/r", "task": "tarea"}))), "the typed folder wins");
    assert_eq!(call(ok("new codex tarea"), Some("C:/radar")), Some(("start_agent".into(), json!({"program": "codex", "folder": "C:/radar", "task": "tarea"}))), "the radar's folder");
    assert_eq!(call(ok("new codex tarea"), None), None, "no folder at all: no call");
    assert_eq!(call(ok("open codex"), None), None, "/open resolves, it calls no tool");
    assert_eq!(call(ok("mission C:/r tarea"), None), Some(("dispatch_mission".into(), json!({"repo": "C:/r", "task": "tarea"}))));
    assert_eq!(call(Direct::Missions, None), Some(("mission_status".into(), json!({}))));
    assert_eq!(call(ok("diff cmd"), None), Some(("mission_status".into(), json!({"mission": "cmd"}))));
    assert_eq!(call(ok("recommend tarea"), None), Some(("recommend_agent".into(), json!({"task": "tarea"}))));
}

#[test]
fn a_refusal_is_one_sentence_ending_in_the_usage_and_names_commands_not_tools() {
    assert_eq!(
        refusal("no encuentro ningún agente activo «x»; consúltalos con terminal_agents", "send"),
        "No encuentro ningún agente activo «x»; consúltalos con /agents. Uso: /send <agente> <texto>"
    );
    assert_eq!(refusal("ya hay 3 misiones en marcha; detenla con stop_agent.", "mission"), "Ya hay 3 misiones en marcha; detenla con /stop. Uso: /mission <repo> <tarea>");
}

#[test]
fn the_agents_answer_reads_as_one_line_per_agent() {
    let answer = json!({"state": "terminal_agents", "truncated": false, "rows": [
        {"target": "t-a1", "id": "a1", "program": "codex", "title": "build", "cwd": "C:/repo", "workingDirectory": "C:/repo/sub", "alive": true, "exitCode": null, "linkedSession": "s-1", "waitingForAnswer": true, "mission": {"id": "m1", "slug": "cmd", "state": "terminal iniciada"}},
        {"target": "t-a4", "id": "a4", "program": "claude", "title": "old", "cwd": "C:/repo", "workingDirectory": null, "alive": false, "exitCode": 1, "linkedSession": null, "mission": null},
    ]}).to_string();
    let (title, body) = Direct::Agents.present(&answer).unwrap();
    assert_eq!(title, "Agentes (2)");
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines[0], "t-a1 · codex · «build» · activa, espera una respuesta · C:/repo/sub · sesión s-1 · misión cmd (terminal iniciada)");
    assert_eq!(lines[1], "t-a4 · claude · «old» · terminó (código 1) · C:/repo");
    let (_, empty) = Direct::Agents.present(&json!({"rows": []}).to_string()).unwrap();
    assert!(empty.contains("no tiene agentes") && empty.contains("/new"), "{empty}");
}

#[test]
fn the_tail_answer_shows_the_agent_then_its_last_lines() {
    let answer = json!({"rows": [{"target": "t-a1", "program": "codex", "title": "build", "cwd": "C:/repo", "alive": true}], "tail": {"target": "t-a1", "lines": ["compilando", "listo"]}}).to_string();
    let (title, body) = ok("tail a1").present(&answer).unwrap();
    assert_eq!(title, "Últimas 2 líneas de t-a1");
    assert_eq!(body, "t-a1 · codex · «build» · activa · C:/repo\ncompilando\nlisto");
    assert!(ok("tail a1").present(&json!({"rows": []}).to_string()).unwrap_err().ends_with("Uso: /tail <agente> [n]"));
}

#[test]
fn missions_and_diff_read_the_mission_rows_and_never_claim_a_merge() {
    let answer = json!({"rows": [{"mission": "m1", "slug": "cmd", "agent": "Codex", "terminal": "t-n1", "branch": "aether/cmd-m1", "worktree": "C:/proj-worktrees/cmd", "base": "abc1234", "state": "terminal iniciada", "diff": "2 archivos cambiados"}]}).to_string();
    let (title, body) = Direct::Missions.present(&answer).unwrap();
    assert_eq!(title, "Misiones (1)");
    assert!(body.starts_with("cmd (m1) · Codex · t-n1 · rama aether/cmd-m1\n  terminal iniciada\n  2 archivos cambiados"), "{body}");
    assert!(body.contains("Nada se integró en tu árbol"));
    let (title, body) = ok("diff cmd").present(&answer).unwrap();
    assert_eq!(title, "Cambios de la misión cmd");
    assert!(body.starts_with("2 archivos cambiados\nRama aether/cmd-m1 en C:/proj-worktrees/cmd (desde abc1234)") && body.contains("Nada se integró"), "{body}");
    let missing = ok("diff otra").present(&json!({"rows": []}).to_string()).unwrap_err();
    assert_eq!(missing, "No hay ninguna misión «otra» en esta sesión; /missions las lista. Uso: /diff <misión>");
    let (_, none) = Direct::Missions.present(&json!({"rows": []}).to_string()).unwrap();
    assert!(none.contains("No hay misiones despachadas"), "{none}");
}

#[test]
fn the_recommendation_names_the_agent_the_model_and_that_it_is_only_a_suggestion() {
    let answer = json!({"state": "recommendation", "program": "codex", "label": "Codex", "reason": "backend en Rust", "fallback": false, "model": "gpt-6-astra", "profile": null, "modelReason": "riguroso", "efforts": ["low", "high"]}).to_string();
    let (title, body) = ok("recommend arregla").present(&answer).unwrap();
    assert_eq!(title, "Recomendación");
    assert_eq!(body.lines().take(3).collect::<Vec<_>>(), ["Agente: Codex (codex) — backend en Rust", "Modelo sugerido: gpt-6-astra — riguroso", "Esfuerzos: low, high"]);
    assert!(body.ends_with("inicia el que elijas."), "{body}");
}

#[test]
fn help_lists_every_command_of_the_table_and_points_to_the_shortcuts() {
    let (title, body) = help_text();
    assert_eq!(title, "Comandos");
    for c in &COMMANDS {
        assert!(body.lines().any(|l| l.starts_with(c.usage) && l.ends_with(c.about)), "{} missing:\n{body}", c.usage);
    }
    assert!(body.ends_with("Atajos de teclado: pulsa ? en el radar."), "{body}");
    assert!(body.chars().count() < 4_000, "fits one log entry whole");
    assert!(!body.contains("Comando desconocido"));
}
