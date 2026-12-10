use super::*;

fn lines(items: &[Choice]) -> Vec<&str> {
    items.iter().map(|c| c.line.as_str()).collect()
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
    for word in ["help", "status", "rename", "recommend", "memory", "mission", "export", "clear", "keys", "changes", "model", "provider", "effort"] {
        assert!(!has_selector(word), "/{word}");
        assert_eq!(choices(word, &Data::default()), None, "/{word}");
    }
}

#[test]
fn every_row_runs_a_line_of_its_own_command() {
    let data = Data {
        agents: vec![("t-1".into(), "claude".into())],
        missions: vec![("fix-login".into(), "arregla el login".into())],
        roots: vec!["C:/work".into()],
        mcp: vec![("files".into(), true), ("web".into(), false)],
        watched: vec!["claude".into()],
        folders: vec!["C:/work/app".into()],
        hidden: vec!["s-9".into()],
        conversations: vec![("c1".into(), "hola · 3 líneas".into(), true)],
        prompts: vec!["revisar".into()],
        projects: vec!["C:/work/app".into()],
        profiles: vec![("opus".into(), true)],
        ..Data::default()
    };
    for word in SELECTORS {
        let items = choices(word, &data).unwrap();
        assert!(!items.is_empty(), "/{word} lists something with data");
        for item in &items {
            assert!(item.line == *word || item.line.starts_with(&format!("{word} ")), "/{word}: {}", item.line);
        }
    }
}

#[test]
fn the_theme_rows_are_the_palettes_with_the_one_in_use_marked() {
    let items = choices("theme", &Data::default()).unwrap();
    assert_eq!(lines(&items), ["theme constelación", "theme alto-contraste", "theme claro"]);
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
    assert!(choices("tail", &Data::default()).unwrap().is_empty(), "no agents: nothing to choose, the bare command answers");
}

#[test]
fn the_in_use_value_of_on_off_commands_is_marked() {
    let items = choices("plan", &Data { plan: Some(true), ..Data::default() }).unwrap();
    assert!(items[0].current && !items[1].current);
    assert!(choices("edits", &Data::default()).unwrap().iter().all(|c| !c.current), "unknown without a chat");
}
