use super::*;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;
use ratatui::Terminal;

#[test]
fn the_table_is_well_formed() {
    let mut seen = Vec::new();
    for c in &COMMANDS {
        assert!(!c.name.is_empty() && c.name == c.name.to_lowercase() && !c.name.contains(char::is_whitespace), "{c:?}");
        assert!(c.usage.starts_with(&format!("/{}", c.name)), "the usage starts with the slash and the name: {c:?}");
        assert!(!c.about.is_empty(), "{c:?}");
        assert!(!seen.contains(&c.name), "duplicate {}", c.name);
        seen.push(c.name);
    }
    assert_eq!(
        seen,
        [
            "provider", "key", "login", "model", "effort", "help", "status", "agents", "tail", "send", "stop", "new", "open", "mission", "missions", "diff", "merge", "resolve", "discard", "recommend",
            "approve", "deny", "deliver", "interrupt", "restart", "forget", "folders", "roots", "setup", "watch", "web", "alerts", "alias", "worktrees", "project", "memory", "profile",
            "reset", "resume", "rename", "undo", "compact", "compare", "export", "copy", "retry", "context", "prompt", "cost", "usage", "hide", "unhide", "hidden", "tools", "edits", "synthesis", "autonomy", "budget", "benchmarks", "computer", "compilar", "equipos", "gasto", "ausencia", "llevar", "nube", "mcp", "pipelines", "planet", "prs", "integrations", "interfaz", "cuotas", "integrador", "stop-integrator", "integrator-prompt", "live", "theme", "keys", "changes", "voz", "tree", "fork", "clone", "adjuntar", "vision", "processes", "kill", "triage", "clear",
        ],
        "the commands that exist today, `clear` last"
    );
}

#[test]
fn triage_command_is_discoverable_and_preserves_existing_t_and_tr_completions() {
    let triage = find("triage").unwrap();
    assert_eq!((triage.usage, triage.takes_args), ("/triage [off|auto|<motor> [modelo]]", true));
    assert_eq!(matching("t").first().map(|c| c.name), Some("tail"));
    assert_eq!(matching("tr").iter().map(|c| c.name).collect::<Vec<_>>(), ["tree", "triage"]);
    assert_eq!(matching("tri").iter().map(|c| c.name).collect::<Vec<_>>(), ["triage"]);
}

#[test]
fn mission_review_and_continuous_memory_are_discoverable_without_new_commands() {
    let merge = find("merge").unwrap();
    assert_eq!((merge.usage, merge.takes_args), ("/merge <misión>", true));
    for notice in ["revisión", "sin push"] {
        assert!(merge.about.contains(notice), "{}", merge.about);
    }
    let compact = find("compact").unwrap();
    assert_eq!((compact.usage, compact.takes_args), ("/compact", false));
    assert!(compact.about.contains("hechos fijados"), "{}", compact.about);
}

#[test]
fn supervised_process_controls_are_discoverable_and_have_argument_completion() {
    let processes = find("processes").unwrap();
    assert_eq!((processes.usage, processes.takes_args), ("/processes [id]", true));
    assert!(processes.about.contains("/procesos"));
    assert!(processes.about.contains("mata el servidor"));
    let kill = find("kill").unwrap();
    assert_eq!((kill.usage, kill.takes_args), ("/kill <id>", true));
    assert!(kill.about.contains("/processes"));
    assert!(find("consola").is_none() && find("plan").is_none(), "ordinary chat requires no mode switch");
    let edits = find("edits").unwrap();
    assert_eq!((edits.usage, edits.takes_args), ("/edits on|off", true));
    assert!(edits.about.contains("crear") && edits.about.contains("activadas por defecto"), "{}", edits.about);
    let tools = find("tools").unwrap();
    assert!(tools.about.contains("/tools disponibles") && !tools.about.contains("/edits on"), "{}", tools.about);
    assert_eq!(matching("kil").iter().map(|c| c.name).collect::<Vec<_>>(), ["kill"]);
}

#[test]
fn deliver_help_keeps_the_existing_deny_completion() {
    let help = find("deliver").unwrap();
    assert_eq!((help.usage, help.takes_args), ("/deliver <misión>", true));
    assert!(help.about.contains("reintenta") && !help.about.contains("confirmación"));
    let parsed = direct::Direct::parse("deliver", "prueba").unwrap().unwrap();
    assert!(parsed.is_write());
    let call = parsed.call(None).unwrap();
    assert_eq!((call.tool.as_str(), call.text("mission").as_str()), ("deliver_mission", "prueba"));
    for arg in ["", "prueba otra"] {
        assert!(direct::Direct::parse("deliver", arg).unwrap().unwrap_err().contains("/deliver <misión>"));
    }
    assert_eq!(matching("de").iter().map(|c| c.name).collect::<Vec<_>>(), ["deny", "deliver"]);
}

#[test]
fn find_and_matching_ignore_case_and_match_by_prefix() {
    assert_eq!(find("PROVIDER").map(|c| c.name), Some("provider"));
    assert!(find("pro").is_none() && find("").is_none());
    assert_eq!(matching("").len(), COMMANDS.len());
    assert_eq!(matching("P").iter().map(|c| c.name).collect::<Vec<_>>(), ["provider", "project", "profile", "prompt", "pipelines", "planet", "prs", "processes"], "the removed plan command is not offered");
    assert!(find("plan").is_none(), "Aether has no user-facing plan command");
    assert_eq!(matching("PROV").iter().map(|c| c.name).collect::<Vec<_>>(), ["provider"]);
    assert!(matching("zzz").is_empty());
    assert_eq!(matching("comp").first().map(|c| c.name), Some("compact"));
    assert_eq!(matching("au").first().map(|c| c.name), Some("autonomy"));
    assert_eq!(matching("l").iter().map(|c| c.name).collect::<Vec<_>>(), ["login", "llevar", "live"]);
}

#[test]
fn the_unknown_note_names_the_command_it_looks_like_and_fits_in_a_line() {
    for (typed, meant) in [("statsu", "status"), ("satus", "status"), ("mision", "mission"), ("provder", "provider"), ("expo", "export"), ("/helo", "help"), ("estado", "status"), ("Ayuda", "help"), ("gasto", "gasto"), ("costo", "cost"), ("gastp", "gasto"), ("maquinas", "nube"), ("Máquina", "nube"), ("vms", "nube")] {
        assert_eq!(unknown_note(typed), format!("Comando desconocido. ¿Querías /{meant}? Escribe / para verlos todos."), "{typed}");
    }
    for typed in ["", "zz", "frobnicate", "impostor"] {
        assert_eq!(unknown_note(typed), "Comando desconocido. Escribe / para ver los que hay.", "{typed}");
    }
    for c in &COMMANDS { assert!(unknown_note(&format!("{}x", c.name)).chars().count() <= 90, "{}", c.name); }
}

#[test]
fn the_preview_clamps_a_choice_past_the_end_and_has_none_without_a_match() {
    assert!(matches!(Preview::for_line("", 99), Some(Preview::List { cursor, .. }) if cursor == COMMANDS.len() - 1));
    assert!(Preview::for_line("zzz", 0).is_none());
    assert_eq!(Preview::for_line("provider x", 0).map(|p| p.rows()), Some(1));
    assert_eq!(Preview::for_line("", 0).map(|p| p.rows()), Some(COMMANDS.len()));
}

#[test]
fn a_click_maps_to_the_suggestion_drawn_under_it_following_the_window() {
    let all = Preview::for_line("", 0).unwrap();
    let area = Rect::new(0, 0, 40, 6); // four rows inside the border
    for row in 0..4u16 {
        assert_eq!(suggestion_at(area, &all, Position::new(5, row + 1)), Some(usize::from(row)));
    }
    assert_eq!(suggestion_at(area, &all, Position::new(5, 0)), None, "the top border");
    assert_eq!(suggestion_at(area, &all, Position::new(5, 5)), None, "the bottom border");
    assert_eq!(suggestion_at(area, &all, Position::new(0, 2)), None, "the side border");
    // Two rows fit and the cursor is on the last suggestion: the window shows the last two.
    let last = Preview::for_line("", 3).unwrap();
    let small = Rect::new(0, 0, 40, 4);
    assert_eq!(suggestion_at(small, &last, Position::new(5, 1)), Some(2));
    assert_eq!(suggestion_at(small, &last, Position::new(5, 2)), Some(3));
    let usage = Preview::for_line("provider ", 0).unwrap();
    assert_eq!(suggestion_at(Rect::new(0, 0, 40, 3), &usage, Position::new(5, 1)), None, "a hint is not clickable");
}

pub(super) fn drawn(w: u16, h: u16, area: Rect, preview: &Preview) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, area, preview)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect()
}

#[test]
fn the_list_draws_every_command_with_the_cursor_on_the_chosen_one_and_the_usage_draws_one_row() {
    let tall = COMMANDS.len() as u16 + 2;
    let rows = drawn(110, tall + 2, Rect::new(0, 1, 110, tall), &Preview::for_line("", 1).unwrap());
    assert!(rows[1].contains("Comandos"), "{rows:?}");
    for (i, c) in COMMANDS.iter().enumerate() {
        assert!(rows[2 + i].contains(&format!("/{}", c.name)) && rows[2 + i].contains(c.about), "{}", rows[2 + i]);
        assert_eq!(rows[2 + i].contains('❯'), i == 1, "only the chosen row has the cursor: {}", rows[2 + i]);
    }
    let rows = drawn(60, 5, Rect::new(0, 1, 60, 3), &Preview::for_line("provider a", 0).unwrap());
    assert!(rows[2].contains("/provider <motor>"), "{rows:?}");
    assert!(!rows[2].contains('❯'));
}

#[test]
fn a_narrow_popup_cuts_with_an_ellipsis_and_never_leaves_its_area() {
    let rows = drawn(24, 8, Rect::new(2, 1, 20, 6), &Preview::for_line("", 0).unwrap());
    assert!(rows[2].contains('…'), "{rows:?}");
    for row in &rows {
        assert!(row.chars().take(2).all(|c| c == ' ') && row.chars().skip(22).all(|c| c == ' '), "outside the area: {row:?}");
    }
}

#[test]
fn the_preview_after_a_completion_is_the_hint_row_or_the_one_matching_name() {
    // T1 (S7): what `State::complete` leaves in the input maps to the hint row (arguments) or the single matching name.
    for c in COMMANDS.iter().filter(|c| c.takes_args) {
        assert!(matches!(Preview::for_line(&format!("{} ", c.name), 0), Some(Preview::Usage(u)) if u == c), "{}", c.name);
    }
    for c in COMMANDS.iter().filter(|c| !c.takes_args) {
        assert!(matches!(Preview::for_line(c.name, 0), Some(Preview::List { ref items, cursor: 0, .. }) if items == &[c]), "{}", c.name);
        assert!(matches!(Preview::for_line(&format!("{} ", c.name), 0), Some(Preview::Usage(u)) if u == c), "{} still shows its guide after a space", c.name);
    }
}

#[test]
fn every_name_in_the_table_is_found_and_a_proper_prefix_is_not() {
    // The key machine runs Enter on a word `find` knows and completes any other one `matching` lists.
    // `mission` is both a command and a proper prefix of `missions`: that prefix finds its own command, never the longer one.
    for c in &COMMANDS {
        assert_eq!(find(c.name), Some(c));
        let prefix = &c.name[..c.name.len() - 1];
        assert!(find(prefix).is_none_or(|other| other.name == prefix), "{}", c.name);
        assert!(matching(prefix).contains(&c), "{}", c.name);
    }
    assert_eq!(find("mission").map(|c| c.name), Some("mission"));
    assert_eq!(find("missions").map(|c| c.name), Some("missions"));
}

#[test]
fn the_agent_commands_say_their_arguments_and_which_ones_ask_for_confirmation() {
    // S11: the usage of every direct command, as the popup and the refusals show it.
    let usage = |name: &str| find(name).map(|c| (c.usage, c.takes_args));
    assert_eq!(usage("agents"), Some(("/agents", false)));
    assert_eq!(usage("tail"), Some(("/tail <agente> [n]", true)));
    assert_eq!(usage("send"), Some(("/send <agente> <texto>", true)));
    assert_eq!(usage("stop"), Some(("/stop <agente>", true)));
    assert_eq!(usage("new"), Some(("/new <programa> [carpeta] [tarea]", true)));
    assert_eq!(usage("open"), Some(("/open <agente>", true)));
    assert_eq!(usage("mission"), Some(("/mission <repo> <tarea>", true)));
    assert_eq!(usage("missions"), Some(("/missions", false)));
    assert_eq!(usage("diff"), Some(("/diff <misión>", true)));
    assert_eq!(usage("recommend"), Some(("/recommend <tarea>", true)));
    assert_eq!(usage("help"), Some(("/help", false)));
    assert_eq!(usage("status"), Some(("/status", false)));
    for write in ["send", "stop", "new", "mission", "approve", "deny", "interrupt", "forget", "restart"] {
        let protected = matches!(write, "stop" | "forget" | "restart");
        assert_eq!(find(write).unwrap().about.contains("pide confirmación"), protected, "{write}");
    }
    assert_eq!(COMMANDS.last().map(|c| c.name), Some("clear"), "the key machine's tests expect `clear` last");
}

// ---- T3 (S10): /model <nombre> and the hint row with the valid models ---------------------------------------------

#[test]
fn model_takes_a_name_and_says_so_in_the_table() {
    let model = find("model").unwrap();
    assert_eq!((model.usage, model.takes_args), ("/model <nombre>", true));
    assert_eq!(model.about, "elige la mente de AETHER: proveedor y modelo");
    assert!(matches!(Preview::for_line("model ", 0), Some(Preview::Usage(c)) if c == model), "no models known: the plain usage row");
}

#[test]
fn after_model_and_a_space_the_hint_row_lists_the_models_of_the_active_provider() {
    let names = ["deepseek-flash", "deepseek-v4-pro"];
    let model = find("model").unwrap();
    for line in ["model ", "model deep", "model  x"] {
        let preview = Preview::for_line_with(line, 0, &names).unwrap();
        assert!(matches!(&preview, Preview::Models(c, n) if *c == model && n == &names), "{line}");
        assert_eq!(preview.rows(), 1);
    }
    assert!(matches!(Preview::for_line_with("provider ", 0, &names), Some(Preview::Usage(_))), "only /model lists models");
    assert!(matches!(Preview::for_line_with("mod", 0, &names), Some(Preview::List { .. })), "while the word is typed it is the command list");
    assert!(matches!(Preview::for_line_with("model ", 0, &[]), Some(Preview::Usage(_))), "nothing to list");
    let rows = drawn(80, 5, Rect::new(0, 1, 80, 3), &Preview::for_line_with("model ", 0, &names).unwrap());
    assert!(rows[2].contains("/model <nombre>") && rows[2].contains("deepseek-flash · deepseek-v4-pro"), "{rows:?}");
    assert!(!rows[2].contains('❯'), "a hint, not a suggestion");
    assert_eq!(suggestion_at(Rect::new(0, 0, 80, 3), &Preview::for_line_with("model ", 0, &names).unwrap(), Position::new(5, 1)), None);
}

#[test]
fn a_narrow_model_hint_cuts_with_an_ellipsis_inside_its_area() {
    let preview = Preview::for_line_with("model ", 0, &["deepseek-flash", "deepseek-v4-pro"]).unwrap();
    let rows = drawn(30, 5, Rect::new(2, 1, 24, 3), &preview);
    assert!(rows[2].contains('…'), "{rows:?}");
    for row in &rows {
        assert!(row.chars().take(2).all(|c| c == ' ') && row.chars().skip(26).all(|c| c == ' '), "outside the area: {row:?}");
    }
}

// ---- T4 (S2): /effort and the hint row with the levels of the active model --------------------------------------

#[test]
fn effort_takes_a_level_and_says_so_in_the_table() {
    let effort = find("effort").unwrap();
    assert_eq!((effort.usage, effort.takes_args), ("/effort <nivel>", true));
    assert_eq!(effort.about, "elige el esfuerzo de pensamiento del modelo");
    assert!(matches!(Preview::for_line("effort ", 0), Some(Preview::Usage(c)) if c == effort), "no levels known: the plain usage row");

}

#[test]
fn after_effort_and_a_space_the_hint_row_lists_the_levels_of_the_active_model() {
    let levels = ["low", "medium", "high", "default"];
    let effort = find("effort").unwrap();
    for line in ["effort ", "effort hi", "effort  x"] {
        let preview = Preview::for_line_with_hints(line, 0, &[], &levels).unwrap();
        assert!(matches!(&preview, Preview::Models(c, n) if *c == effort && n == &levels), "{line}");
        assert_eq!(preview.rows(), 1);
    }
    assert!(matches!(Preview::for_line_with_hints("provider ", 0, &[], &levels), Some(Preview::Usage(_))), "only /effort lists levels");
    assert!(matches!(Preview::for_line_with_hints("model ", 0, &["deepseek-flash"], &levels), Some(Preview::Models(c, n)) if c.name == "model" && n == ["deepseek-flash"]), "/model still lists models");
    assert!(matches!(Preview::for_line_with_hints("effort ", 0, &["deepseek-flash"], &[]), Some(Preview::Usage(_))), "a model without levels: the usage");
    assert!(matches!(Preview::for_line_with_hints("ef", 0, &[], &levels), Some(Preview::List { .. })), "while the word is typed it is the command list");
    let rows = drawn(80, 5, Rect::new(0, 1, 80, 3), &Preview::for_line_with_hints("effort ", 0, &[], &levels).unwrap());
    assert!(rows[2].contains("/effort <nivel>") && rows[2].contains("low · medium · high · default"), "{rows:?}");
    assert!(!rows[2].contains('❯'), "a hint, not a suggestion");
}

#[test]
fn forget_follows_restart_alias_follows_alerts_and_clear_stays_last() {
    // terminal-manager S8: `/forget` asks like every write; `/alias` only names a terminal on this computer.
    let names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
    let at = names.iter().position(|n| *n == "restart").unwrap();
    assert_eq!(names[at + 1], "forget");
    let at = names.iter().position(|n| *n == "alerts").unwrap();
    assert_eq!(names[at + 1], "alias");
    // `/al` still completes to `/alerts`, as it did before `/alias` existed: the preview's first match wins.
    assert_eq!(matching("al").iter().map(|c| c.name).collect::<Vec<_>>(), ["alerts", "alias"]);
    assert_eq!(names.last(), Some(&"clear"));
    let forget = find("forget").unwrap();
    assert!(forget.takes_args && forget.usage == "/forget <agente>" && forget.about.contains("pide confirmación"), "{forget:?}");
    let alias = find("alias").unwrap();
    assert!(alias.takes_args && alias.usage == "/alias <agente> [nombre]" && !alias.about.contains("pide confirmación"), "{alias:?}");
}

/// The names of the table before terminal-manager T5b, in their order.
const BEFORE_T5B: [&str; 46] = [
    "provider", "key", "login", "model", "effort", "help", "status", "agents", "tail", "send", "stop", "new", "open", "mission", "missions", "diff", "merge", "resolve", "discard", "recommend",
    "approve", "deny", "interrupt", "restart", "forget", "watch", "alerts", "alias", "worktrees", "project", "memory", "profile",
    "reset", "resume", "rename", "undo", "compact", "export", "copy", "retry", "context", "cost", "usage", "theme", "keys", "clear",
];

#[test]
fn no_new_row_and_no_own_command_changes_the_first_match_of_any_short_prefix_of_the_old_names() {
    // The user's own commands follow every built-in. Every 1–3 letter prefix of a remaining name keeps its first match.
    let own: Vec<String> = ["p", "pr", "pro", "pla", "a", "al", "co", "res", "zz", "help"].iter().map(|s| s.to_string()).collect();
    for name in BEFORE_T5B {
        for len in 1..=3.min(name.len()) {
            let prefix = &name[..len];
            let before = BEFORE_T5B.iter().find(|n| n.starts_with(prefix)).copied();
            assert_eq!(matching(prefix).first().map(|c| c.name), before, "/{prefix}");
            for line in [prefix.to_owned(), prefix.to_uppercase()] {
                match Preview::for_line_full(&line, 0, &[], &[], &own) {
                    Some(Preview::List { items, own: listed, cursor: 0 }) => {
                        assert_eq!(items.first().map(|c| c.name), before, "/{line} with own commands");
                        assert!(!listed.iter().any(|n| find(n).is_some()), "a built-in's name is never an own command: {listed:?}");
                    }
                    other => panic!("/{line}: {other:?}"),
                }
            }
        }
    }
}

#[test]
fn own_commands_follow_the_built_ins_and_say_so() {
    let own = vec!["deploy".to_owned(), "plantilla".to_owned(), "help".to_owned()];
    let Some(Preview::List { items, own: listed, .. }) = Preview::for_line_full("pl", 0, &[], &[], &own) else { panic!() };
    assert_eq!((items.iter().map(|c| c.name).collect::<Vec<_>>(), listed.clone()), (vec!["planet"], vec!["plantilla".to_owned()]));
    let preview = Preview::for_line_full("pl", 1, &[], &[], &own).unwrap();
    assert!(matches!(preview, Preview::List { cursor: 1, .. }) && preview.rows() == 2, "the cursor reaches the own command");
    let rows = drawn(80, 6, Rect::new(0, 1, 80, 4), &preview);
    assert!(rows.iter().any(|row| row.contains("/plantilla") && row.contains(OWN_ABOUT)), "{rows:#?}");
    assert!(matches!(Preview::for_line_full("dep", 0, &[], &[], &own), Some(Preview::List { ref items, ref own, .. }) if items.is_empty() && own == &["deploy".to_owned()]));
    assert!(Preview::for_line_full("zzz", 0, &[], &[], &own).is_none());
}

#[test]
fn native_command_is_removed_from_registry_autocomplete_and_docs() {
    assert!(find("native").is_none());
    assert!(matching("na").is_empty());
    assert_eq!(matching("n").first().map(|c| c.name), Some("new"), "`/n` still completes to `/new`");
    let docs = include_str!("../../../../docs/aether-tui-commands.md");
    assert!(!docs.contains("/native"), "docs/aether-tui-commands.md must not list /native");
}

#[test]
fn registry_pins_the_provider_help_names_every_engine_in_setup_order() {
    assert_eq!(PROVIDER_USAGE, "/provider <motor>: auto | deepseek | agy | claude | openai | opencode | anthropic-api | openai-api | local | openrouter | groq | kimi | zai | gemini");
    for id in crate::assistant::registry::IDS { assert!(PROVIDER_USAGE.split(" | ").any(|w| w.ends_with(id)), "a new engine row is listed in the usage: {id}"); }
    assert!(API_HELP.starts_with("anthropic-api y openai-api: facturación por clave API (no sesión CLI)."));
}

#[test]
fn compute_build_search_and_recovery_are_discoverable_without_a_new_top_level_command() {
    let command = find("compilar").unwrap();
    assert!(command.takes_args);
    for action in ["buscar", "ver", "comprobar", "confirmar", "actualizar", "recoger", "archivos", "entrega", "espacio"] {
        assert!(command.usage.contains(action), "{}: {action}", command.usage);
    }
    assert!(command.about.contains("fuera del PC") && command.about.contains("confirmación"));
    let machines = find("equipos").unwrap();
    assert!(machines.usage.contains("baja") && machines.usage.contains("perdida"));
    let agent = find("llevar").unwrap();
    for action in ["ver", "comprobar", "confirmar", "recoger", "parche"] {
        assert!(agent.usage.contains(action), "{}: {action}", agent.usage);
    }
}
