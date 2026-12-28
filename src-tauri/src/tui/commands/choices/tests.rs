use super::*;

fn lines(items: &[Choice]) -> Vec<&str> {
    items.iter().map(|c| c.line.as_str()).collect()
}

/// An agent of the radar that works in `project`.
fn agent(word: &str, program: &str, project: &str) -> AgentRow {
    AgentRow { word: word.into(), program: program.into(), project: project.into(), state: "trabajando".into(), alive: true, hosted: true, ..AgentRow::default() }
}

fn ended(word: &str) -> AgentRow {
    AgentRow { state: "terminó".into(), alive: false, ..agent(word, "codex", "radar") }
}

fn hidden(agent: AgentRow) -> AgentRow {
    AgentRow { hidden: true, state: "oculto · activo".into(), ..agent }
}

#[test]
fn every_selector_is_a_command_of_the_table_that_takes_arguments() {
    for word in SELECTORS {
        let command = super::super::find(word).unwrap_or_else(|| panic!("/{word} is not in the table"));
        assert!(command.takes_args, "/{word} takes no arguments: there is nothing to choose");
        assert!(choices(word, &Data::default()).is_some(), "/{word} has a selector, so it answers with a list");
    }
}

#[test]
fn free_text_and_argumentless_commands_keep_the_plain_input() {
    for word in ["help", "status", "rename", "recommend", "memory", "export", "clear", "keys", "changes", "model", "provider", "effort"] {
        assert!(!has_selector(word), "/{word}");
        assert_eq!(choices(word, &Data::default()), None, "/{word}");
    }
}

#[test]
fn every_row_runs_a_line_of_its_own_command() {
    let data = Data {
        agents: vec![agent("t-1", "claude", "radar"), ended("t-2")],
        comparisons: vec![("m-1".into(), "arregla el login".into(), "opus / sonnet".into())],
        messages: vec![("user".into(), "hola".into())],
        missions: vec![("fix-login".into(), "arregla el login".into())],
        roots: vec!["C:/work".into()],
        mcp: vec![("files".into(), true), ("web".into(), false)],
        watched: vec![("t-1".into(), "t-1 (claude · «build»)".into())],
        folders: vec!["C:/work/app".into()],
        hidden: vec![hidden(agent("s-9", "codex", "radar"))],
        conversations: vec![Conversation { id: "c1".into(), title: "hola".into(), idle_ms: 0, turns: 3, current: true }],
        prompts: vec!["revisar".into()],
        projects: vec!["C:/work/app".into()],
        profiles: vec![("opus".into(), true)],
        vision: vec![crate::assistant::image_reader::Offer { word: "auto".into(), label: "auto".into(), ..Default::default() }],
        ..Data::default()
    };
    for word in SELECTORS {
        let items = choices(word, &data).unwrap();
        assert!(!items.is_empty(), "/{word} lists something with data");
        for item in &items {
            assert!(item.line == *word || item.line.starts_with(&format!("{word} ")), "/{word}: {}", item.line);
            assert!(item.then != Then::Next || choices(&item.line, &data).is_some(), "/{} opens a list", item.line);
        }
    }
}

#[test]
fn the_theme_rows_are_the_palettes_with_the_one_in_use_marked() {
    let items = choices("theme", &Data::default()).unwrap();
    assert_eq!(lines(&items), [
        "theme constelación", "theme alto-contraste", "theme claro", "theme nebulosa", "theme medianoche", "theme eclipse",
        "theme aurora", "theme marte", "theme cobalto", "theme selene", "theme alba", "theme nácar", "theme duna", "theme manglar", "theme prisma",
    ]);
    assert_eq!(items.iter().map(|c| c.about.as_str()).collect::<Vec<_>>(), [
        "oscuro, el predeterminado", "máximo contraste para leer mejor", "fondo claro", "berenjena y lavanda, el de órbita",
        "azul de noche y luz cálida, el de horizonte", "casi negro y oro", "verde polar sobre agua profunda", "tierra roja y luz azul, el de colonia",
        "azul pleno y amarillo", "claro, gris frío y ultramar", "claro y cálido, rosa y ciruela", "claro, vidrio marino y mora",
        "claro, marfil cálido, índigo y óxido", "oscuro, verde de manglar, nectarina y menta", "oscuro, ciruela, coral e hielo",
    ]);
    assert_eq!(items.iter().filter(|c| c.current).count(), 1);
    assert!(items[0].current && items[0].said().ends_with("(actual)"), "{}", items[0].said());
    assert!(items.iter().all(|c| c.then == Then::Run));
}

#[test]
fn the_key_rows_are_the_words_key_takes_with_the_state_of_each_engine_and_never_a_key() {
    let data = Data { key_states: vec![("deepseek", "Disponible".into()), ("anthropic-api", "Sin clave.".into())], ..Data::default() };
    let items = choices("key", &data).unwrap();
    for item in &items {
        let word = item.line.strip_prefix("key ").unwrap();
        assert!(crate::tui::keys::SecretTarget::from_arg(word).is_some(), "{word} is a word /key takes");
    }
    assert_eq!(items[0].said(), "DeepSeek · Disponible");
    assert!(items.iter().any(|c| c.said() == "Anthropic · Sin clave."), "{items:?}");
    assert_eq!(items.last().unwrap().line, "key opencode-go");
}

#[test]
fn a_verb_opens_the_values_it_acts_on_one_level_deeper() {
    let data = Data { mcp: vec![("files".into(), true), ("web".into(), false)], roots: vec!["C:/work".into()], ..Data::default() };
    let mcp = choices("mcp", &data).unwrap();
    assert_eq!(lines(&mcp), ["mcp", "mcp enable", "mcp disable", "mcp restart"]);
    assert!(mcp[1].said().ends_with(" ›"), "{}", mcp[1].said());
    assert_eq!(lines(&choices("mcp enable", &data).unwrap()), ["mcp enable web"], "only what is off can be enabled");
    assert_eq!(lines(&choices("mcp disable", &data).unwrap()), ["mcp disable files"]);
    assert_eq!(lines(&choices("roots remove", &data).unwrap()), ["roots remove C:/work"]);
    let set = choices("budget set", &data).unwrap();
    assert!(set.iter().all(|c| c.then == Then::Type), "a cap is a number to type");
    assert_eq!(lines(&choices("autonomy set edits", &data).unwrap()), ["autonomy set edits on", "autonomy set edits off"]);
}

#[test]
fn without_data_a_verb_that_needs_it_is_not_offered() {
    assert_eq!(lines(&choices("roots", &Data::default()).unwrap()), ["roots", "roots add"]);
    assert_eq!(lines(&choices("mcp", &Data::default()).unwrap()), ["mcp"]);
    assert!(choices("tail", &Data::default()).unwrap().is_empty(), "no agents: nothing to choose, `nothing` says why");
}

#[test]
fn the_in_use_value_of_on_off_commands_is_marked() {
    let items = choices("plan", &Data { plan: Some(true), ..Data::default() }).unwrap();
    assert!(items[0].current && !items[1].current);
    assert!(choices("edits", &Data::default()).unwrap().iter().all(|c| !c.current), "unknown without a chat");
}

#[test]
fn a_conversation_says_how_long_ago_it_was_used_and_how_many_turns_it_has() {
    const MINUTE: u64 = 60_000;
    const DAY: u64 = 24 * 60 * MINUTE;
    for (ms, said) in [
        (0, "ahora"), (MINUTE - 1, "ahora"), (4 * MINUTE, "hace 4 min"), (59 * MINUTE, "hace 59 min"), (60 * MINUTE, "hace 1 h"), (DAY - 1, "hace 23 h"),
        (DAY, "hace 1 día"), (9 * DAY, "hace 9 días"), (59 * DAY, "hace 59 días"), (60 * DAY, "hace 2 meses"), (729 * DAY, "hace 24 meses"), (730 * DAY, "hace 2 años"),
    ] {
        assert_eq!(ago(ms), said, "{ms}");
    }
    let talk = |id: &str, idle_ms: u64, turns: usize, current: bool| Conversation { id: id.into(), title: format!("título de {id}"), idle_ms, turns, current };
    let data = Data { conversations: vec![talk("c1", 0, 1, true), talk("c2", 3 * DAY, 12, false)], ..Data::default() };
    let rows: Vec<_> = choices("resume", &data).unwrap().into_iter().map(|c| (c.line, c.label, c.about, c.more, c.current)).collect();
    let row = |line: &str, label: &str, about: &str, more: &str, current| (line.to_owned(), label.to_owned(), about.to_owned(), more.to_owned(), current);
    assert_eq!(rows, [row("resume c1", "título de c1", "ahora", "1 turno", true), row("resume c2", "título de c2", "hace 3 días", "12 turnos", false)]);
}

#[test]
fn what_enter_does_with_every_row_is_a_note_and_each_row_says_only_what_tells_it_apart() {
    let data = Data { agents: vec![agent("t-1", "codex", "radar"), agent("t-2", "claude", "voybus")], roots: vec!["C:/work".into()], ..Data::default() };
    let stop = choices("stop", &data).unwrap();
    assert!(stop.iter().all(|c| c.note == "Lo detiene (pide confirmación)"));
    assert_eq!(stop.iter().map(Choice::said).collect::<Vec<_>>(), ["Codex · radar · trabajando · t-1", "Claude Code · voybus · trabajando · t-2"]);
    let roots = choices("roots remove", &data).unwrap();
    assert!(roots[0].path && roots[0].about.is_empty() && roots[0].note == "La quita (pide confirmación)");
}

#[test]
fn an_agent_is_called_by_its_name_and_says_the_title_of_its_terminal_only_when_it_adds_something() {
    let named = AgentRow { name: "revisor".into(), title: "arreglar login".into(), ..agent("t-1", "codex", "radar") };
    let plain = AgentRow { title: "Codex".into(), ..agent("t-2", "codex", "radar") };
    let unknown = AgentRow { word: "0f8a2c1e-aaaa-bbbb-cccc-123456789012".into(), state: "oculto hace 3 min".into(), hidden: true, ..AgentRow::default() };
    let data = Data { agents: vec![named, plain], hidden: vec![unknown], ..Data::default() };
    let tail = choices("tail", &data).unwrap();
    assert_eq!(tail.iter().map(Choice::said).collect::<Vec<_>>(), ["revisor · radar · arreglar login · trabajando · t-1", "Codex · radar · trabajando · t-2"]);
    assert!(tail.iter().all(|c| c.brand == "codex"));
    let back = choices("unhide", &data).unwrap();
    assert_eq!(back[0].line, "unhide 0f8a2c1e-aaaa-bbbb-cccc-123456789012", "the line takes the whole id");
    assert_eq!(back[0].said(), "Agente sin datos · oculto hace 3 min · 0f8a2c1e-aa…");
}

#[test]
fn each_agent_command_lists_the_agents_it_can_act_on_the_hidden_ones_after_the_visible() {
    let data = Data { agents: vec![ended("t-2"), agent("t-1", "claude", "radar"), hidden(agent("t-3", "codex", "radar"))], ..Data::default() };
    let words = |command: &str| choices(command, &data).unwrap().iter().map(|c| c.line.rsplit(' ').next().unwrap().to_owned()).collect::<Vec<_>>();
    for command in ["open", "tail", "restart"] {
        assert_eq!(words(command), ["t-1", "t-2", "t-3"], "/{command}");
    }
    for command in ["send", "stop", "interrupt", "approve", "deny"] {
        assert_eq!(words(command), ["t-1", "t-3"], "/{command} needs one that runs");
    }
    assert_eq!(words("forget"), ["t-2"], "one that runs cannot be forgotten");
    assert_eq!(words("hide"), ["t-1", "t-2"], "what is hidden is not hidden again");
    assert_eq!(words("alias"), ["t-1", "t-2"]);
    assert_eq!(words("watch"), ["watch", "t-1", "t-2"]);
    let open = choices("open", &data).unwrap();
    assert_eq!((open[0].note.as_str(), open[2].note.as_str()), ("Abre su terminal", "Lo devuelve al radar y abre su terminal"));
}

#[test]
fn the_agent_that_waits_for_a_permission_goes_first_only_where_it_is_answered() {
    let waits = AgentRow { waiting: true, ..agent("t-2", "codex", "radar") };
    let data = Data { agents: vec![agent("t-1", "claude", "radar"), waits], ..Data::default() };
    assert_eq!(lines(&choices("approve", &data).unwrap()), ["approve t-2", "approve t-1"]);
    assert_eq!(lines(&choices("deny", &data).unwrap()), ["deny t-2", "deny t-1"]);
    assert_eq!(lines(&choices("stop", &data).unwrap()), ["stop t-1", "stop t-2"]);
}

#[test]
fn open_leads_to_the_hidden_agents_that_have_no_terminal_to_open() {
    let gone = AgentRow { hosted: false, ..hidden(agent("s-9", "claude", "radar")) };
    let data = Data { hidden: vec![gone.clone()], ..Data::default() };
    let open = choices("open", &data).unwrap();
    assert_eq!((lines(&open), open[0].then), (vec!["unhide"], Then::Next));
    assert_eq!(lines(&choices(&open[0].line, &data).unwrap()), ["unhide s-9"]);
    let deleted = Data { hidden: vec![AgentRow { deleted: true, ..gone }], ..Data::default() };
    assert!(choices("open", &deleted).unwrap().is_empty(), "a deleted one is not offered to open");
    let hosted = hidden(agent("t-3", "codex", "radar"));
    let both = Data { agents: vec![hosted.clone()], hidden: vec![hosted], ..Data::default() };
    assert_eq!(lines(&choices("open", &both).unwrap()), ["open t-3"], "one with a terminal is already in the list");
}

#[test]
fn with_nothing_to_choose_every_agent_and_mission_command_says_why_and_what_to_do() {
    let empty = Data::default();
    for word in SELECTORS.iter().filter(|word| choices(word, &empty).unwrap().is_empty()) {
        if ["profile", "resume", "vision", "fork"].contains(word) {
            assert_eq!(nothing(word, &empty), None, "/{word}: the bare command says it");
        } else {
            let why = nothing(word, &empty).unwrap_or_else(|| panic!("/{word} says nothing"));
            assert!(why.starts_with("No hay ") && !why.contains("Uso:"), "/{word}: {why}");
        }
    }
    let some = Data { hidden: vec![hidden(agent("s-9", "codex", "radar"))], ..Data::default() };
    assert!(nothing("stop", &some).unwrap().ends_with("/unhide muestra los que ocultaste."));
    assert!(!nothing("stop", &empty).unwrap().contains("/unhide"));
}

#[test]
fn a_folder_with_blanks_is_quoted_so_the_line_reads_as_typed() {
    let data = Data { projects: vec!["C:/mis cosas/app".into()], ..Data::default() };
    for word in ["project", "worktrees", "mission"] {
        let items = choices(word, &data).unwrap();
        let row = items.iter().find(|c| c.path).unwrap();
        assert_eq!((row.line.as_str(), row.label.as_str()), (format!("{word} \"C:/mis cosas/app\"").as_str(), "C:/mis cosas/app"));
        let arg = row.line.split_once(' ').unwrap().1.to_owned() + if word == "mission" { " arregla el login" } else { "" };
        assert!(matches!(crate::tui::commands::direct::Direct::parse(word, &arg), Some(Ok(_))), "/{word} {arg}");
    }
}

#[test]
fn fork_lists_the_messages_newest_first_with_the_number_it_takes() {
    let data = Data { messages: vec![("user".into(), "hola".into()), ("aether".into(), "¿qué hacemos?".into())], ..Data::default() };
    let rows = choices("fork", &data).unwrap();
    assert_eq!(lines(&rows), ["fork 2", "fork 1"]);
    assert_eq!(rows.iter().map(Choice::said).collect::<Vec<_>>(), ["¿qué hacemos? · AETHER · n.º 2", "hola · tú · n.º 1"]);
}

#[test]
fn the_settings_that_had_no_selector_mark_the_value_in_use() {
    let data = Data { synthesis: Some(true), voice: Some((crate::voice::Mode::Avanzado, false, true)), motor: Some("flash".into()), ..Data::default() };
    let current = |line: &str| lines_in_use(&choices(line, &data).unwrap());
    assert_eq!(current("synthesis"), ["synthesis on"]);
    assert_eq!(current("voz"), ["voz avanzado"]);
    assert_eq!(current("voz conversar"), ["voz conversar si"]);
    assert_eq!(current("computer motor"), ["computer motor flash"]);
    assert_eq!(lines_in_use(&choices("computer motor", &Data::default()).unwrap()), ["computer motor auto"]);
    assert_eq!(lines_in_use(&choices("voz", &Data::default()).unwrap()), Vec::<String>::new(), "unknown without a folder");
}

fn lines_in_use(items: &[Choice]) -> Vec<String> {
    items.iter().filter(|c| c.current).map(|c| c.line.clone()).collect()
}

#[test]
fn night_tracks_appear_in_diff_merge_and_discard_selectors_after_missions() {
    let data = Data {
        missions: vec![("fix-login".into(), "arregla el login".into())],
        night_tracks: vec![
            ("enc1:F1".into(), "objetivo cumplido · Verificada · Cache HTTP".into()),
            ("enc1:F2".into(), "implementada, pendiente de verificación · Exportar CSV".into()),
        ],
        ..Data::default()
    };
    for command in ["diff", "merge", "discard"] {
        let items = choices(command, &data).unwrap();
        let expected = [
            format!("{command} fix-login"),
            format!("{command} enc1:F1"),
            format!("{command} enc1:F2"),
        ];
        assert_eq!(
            lines(&items),
            expected.iter().map(String::as_str).collect::<Vec<_>>(),
            "/{command}"
        );
        assert_eq!(items[1].label, "enc1:F1");
        assert_eq!(items[1].about, "objetivo cumplido · Verificada · Cache HTTP");
        assert!(items.iter().all(|c| c.then == Then::Run));
    }
    assert_eq!(
        lines(&choices("resolve", &data).unwrap()),
        ["resolve fix-login"],
        "night tracks do not leak into /resolve"
    );
}
