//! The command selectors in the loop (`commands::choices`): a bare command opens its list in the picker modal of
//! `/model` and `/effort`, Enter runs the row's line as typed (or opens the next level, or leaves it in the input), Esc
//! goes back a level or closes, and the text forms answer as before.

use super::*;

/// The modal's title for `line`.
fn titled(frame: &str, line: &str) -> bool {
    frame.contains(&format!("/{line} ")) && frame.contains(provider::CHOICE_HINT.split(" · ").next().unwrap())
}

fn no_selector(frame: &str) -> bool {
    !frame.contains(provider::CHOICE_HINT) && !frame.contains(provider::CHOICE_BACK_HINT)
}

/// A chat over a fresh database with the fake credential store, after `events`; the last frame.
fn chat_screen(events: Vec<Event>) -> String {
    let (_dir, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    run_chat(panel, events)
}

fn esc() -> Event {
    press(KeyCode::Esc)
}

fn enter() -> Event {
    press(KeyCode::Enter)
}

/// Every command with a selector, in a chat with nothing on the radar: alone, it opens its list (titled by the command,
/// with its keys) or, with nothing to list (no agents, no missions), answers as the bare command did; Esc then closes
/// it, nothing chosen.
#[test]
fn every_command_with_a_selector_opens_it_alone_or_answers_as_before_and_esc_closes_it() {
    for word in commands::choices::SELECTORS {
        let frame = chat_screen(command(word));
        // What lists without the running program's data always opens; the rest (agents, missions, installed CLIs for
        // /new, this computer's Gentle Shell profiles) opens when there is something to list, else answers as the bare command did.
        let listed = *word != "new" && commands::choices::choices(word, &commands::choices::Data::default()).is_some_and(|items| !items.is_empty());
        assert!(!frame.contains("Comando desconocido"), "/{word}:\n{frame}");
        if listed || !no_selector(&frame) {
            assert!(titled(&frame, word), "/{word} opens its selector:\n{frame}");
            assert!(frame.contains("SELECTOR"), "the mode badge says it:\n{frame}");
        }
        let closed = chat_screen([command(word), vec![esc()]].concat());
        assert!(no_selector(&closed), "/{word}: Esc closes it:\n{closed}");
    }
}

/// The text forms are the same lines they were: nothing opens for them.
#[test]
fn a_command_with_its_argument_runs_as_typed_and_opens_no_selector() {
    for line in ["theme claro", "cuotas quitar todas", "plan on", "budget set global 10", "interfaz clásica"] {
        let frame = chat_screen(command(line));
        assert!(no_selector(&frame), "/{line}:\n{frame}");
    }
    assert!(aether_note(&chat_screen(command("theme claro"))).contains("Tema «claro» activado"));
}

// ---- /theme ---------------------------------------------------------------------------------------------------------

/// Runs the loop with a chat-less panel over `events`; the terminal, to read the colours of the last frame.
fn bare_terminal(mut events: Vec<Event>) -> Terminal<TestBackend> {
    theme::preview_theme("constelación");
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(Panel::no_session()), || {}, || {}).unwrap();
    terminal
}

const LIGHT: ratatui::style::Color = ratatui::style::Color::Rgb(250, 250, 252);

fn light(terminal: &Terminal<TestBackend>) -> bool {
    terminal.backend().buffer().content.iter().any(|cell| cell.bg == LIGHT)
}

#[test]
fn bare_theme_lists_the_palettes_with_the_one_in_use_under_the_cursor() {
    let frame = screen(&bare_terminal(command("theme")));
    assert!(titled(&frame, "theme"), "{frame}");
    let rows: Vec<(usize, &str)> = ["❯ constelación ", "  alto-contraste ", "  claro "]
        .iter()
        .map(|row| frame.lines().enumerate().find(|(_, l)| l.contains(&format!("│ {row}"))).unwrap_or_else(|| panic!("no row «{row}»\n{frame}")))
        .collect();
    assert!(rows.windows(2).all(|w| w[1].0 == w[0].0 + 1), "{frame}");
    assert!(rows[0].1.contains("oscuro, el predeterminado") && rows[0].1.contains("✓ actual") && !rows[1].1.contains("✓") && rows[2].1.contains("fondo claro"), "{frame}");
    assert_eq!(theme::active_theme(), "constelación", "opening changes nothing");
}

#[test]
fn moving_in_the_theme_selector_previews_the_row_and_esc_goes_back_to_the_theme_in_use() {
    let moved = bare_terminal([command("theme"), vec![press(KeyCode::Down), press(KeyCode::Down)]].concat());
    assert!(light(&moved), "the cursor on «claro» paints the screen in it");
    assert!(screen(&moved).contains("│ ❯ claro"), "{}", screen(&moved));
    // Previewing one theme must not recolour the samples of the other themes.
    for name in ["constelación", "alto-contraste", "claro", "nácar", "duna", "manglar", "prisma"] {
        let tones = theme::palette_tones(name).unwrap();
        let row = moved.backend().buffer().content.chunks(120).find(|row| {
            row.iter().map(|cell| cell.symbol()).collect::<String>().contains(&format!(" {name} "))
        }).unwrap_or_else(|| panic!("missing palette: {name}"));
        assert!(row.windows(11).any(|sample| {
            sample[0].bg == tones.sky[0] && sample[6].bg == tones.sky[5]
                && sample[7].bg == tones.accent && sample[10].bg == tones.accent2
        }), "missing original gradient and accents for {name}");
    }
    let cancelled = bare_terminal([command("theme"), vec![press(KeyCode::Char('j')), press(KeyCode::Char('j')), esc()]].concat());
    assert!(!light(&cancelled), "Esc puts the theme in use back");
    assert_eq!(theme::active_theme(), "constelación");
    assert!(no_selector(&screen(&cancelled)));
}

#[test]
fn enter_in_the_theme_selector_applies_the_row_as_theme_name_does() {
    let chosen = bare_terminal([command("theme"), vec![press(KeyCode::Down), press(KeyCode::Down), enter()]].concat());
    let frame = screen(&chosen);
    assert!(light(&chosen), "{frame}");
    assert!(no_selector(&frame), "{frame}");
    assert!(aether_note(&frame).contains("Tema «claro» activado"), "the note of /theme claro:\n{frame}");
    assert_eq!(theme::active_theme(), "claro");
    theme::preview_theme("constelación");
}

// ---- /key -----------------------------------------------------------------------------------------------------------

#[test]
fn bare_key_lists_the_engines_and_enter_asks_for_the_key_of_the_row_in_the_hidden_entry() {
    let store = Arc::new(FakeStore::default());
    let (_dir, db, panel) = key_chat(&store);
    let listed = run_chat(panel, command("key"));
    assert!(titled(&listed, "key"), "{listed}");
    let row = |label: &str| listed.lines().find(|l| l.contains(&format!(" {label}  "))).unwrap_or_else(|| panic!("no {label}\n{listed}"));
    assert!(row("DeepSeek").contains("│ ❯ "), "the first engine under the cursor:\n{listed}");
    assert!(row("OpenCode Go").contains("solo para ver su cuota"), "{listed}");
    let (_dir2, _db2, panel) = key_chat(&store);
    let asking = run_chat(panel, [command("key"), vec![enter()]].concat());
    assert!(no_selector(&asking), "{asking}");
    assert!(asking.contains("clave de DeepSeek (oculta)"), "the input bar asks for it:\n{asking}");
    assert!(aether_note(&asking).contains("Escribe o pega la clave de DeepSeek"), "and the note says how:\n{asking}");
    let (_dir3, db3, panel) = key_chat(&store);
    let saved = run_chat(panel, [command("key"), vec![enter(), Event::Paste(MARKER.to_owned()), enter()]].concat());
    assert!(aether_note(&saved).contains("Clave de DeepSeek guardada"), "{saved}");
    assert!(!saved.contains(MARKER), "{saved}");
    assert_eq!(store.saved().as_deref(), Some(MARKER));
    let audit = crate::persistence::Memory::open(&db3).unwrap().audit_list(50);
    assert!(audit.iter().any(|e| e.action_kind == "deepseek_key" && e.execution_status == "ok"), "the same audited write as /key deepseek");
    drop(db);
}

#[test]
fn enter_on_an_empty_key_entry_keeps_it_open_says_why_and_stores_nothing() {
    let store = Arc::new(FakeStore::default());
    let (_dir, db, panel) = key_chat(&store);
    let frame = run_chat(panel, [command("key deepseek"), vec![enter()]].concat());
    assert!(frame.contains("clave de DeepSeek (oculta)"), "still asking:\n{frame}");
    assert!(aether_note(&frame).contains("Escribe o pega la clave antes de Enter"), "{frame}");
    assert_eq!(store.saved(), None);
    assert!(crate::persistence::Memory::open(&db).unwrap().audit_list(50).iter().all(|e| e.action_kind != "deepseek_key"), "nothing audited");
}

#[test]
fn a_rejected_key_from_the_selector_is_said_and_never_drawn() {
    let store = Arc::new(FakeStore::default());
    let (_dir, _db, panel) = key_chat(&store);
    let frame = run_chat(panel, [command("key"), vec![enter(), Event::Paste("short".into()), enter()]].concat());
    assert!(aether_note(&frame).contains("no tiene un formato válido"), "{frame}");
    assert!(!frame.contains("short"), "{frame}");
    assert_eq!(store.saved(), None);
}

#[test]
fn bare_key_without_a_chat_says_there_is_nowhere_to_store_it_and_lists_nothing() {
    let frame = bare_chat_screen(command("key"));
    assert!(no_selector(&frame), "{frame}");
    assert!(aether_note(&frame).contains("Sin chat no hay dónde guardar la clave."), "{frame}");
}

#[test]
fn key_with_an_engine_still_opens_the_entry_at_once() {
    let frame = chat_screen(command("key anthropic"));
    assert!(no_selector(&frame) && frame.contains("clave de Anthropic (oculta)"), "{frame}");
}

// ---- levels: /cuotas, /mcp, /budget, /roots, /autonomy -------------------------------------------------------------

#[test]
fn a_verb_row_opens_its_values_and_esc_goes_back_to_the_verb_then_closes() {
    let deeper = chat_screen([command("cuotas"), vec![enter()]].concat());
    assert!(titled(&deeper, "cuotas quitar"), "Enter on «quitar» lists the quotas on screen:\n{deeper}");
    assert!(deeper.contains(provider::CHOICE_BACK_HINT), "{deeper}");
    let back = chat_screen([command("cuotas"), vec![enter(), esc()]].concat());
    assert!(back.contains("│ ❯ quitar"), "Esc comes back to the row that opened it:\n{back}");
    let closed = chat_screen([command("cuotas"), vec![enter(), esc(), esc()]].concat());
    assert!(no_selector(&closed), "{closed}");
}

#[test]
fn enter_on_a_value_runs_its_line_as_typed() {
    // The quotas hidden are this test thread's: each run starts with every quota on screen.
    let typed_line = commands::choices::choices("cuotas quitar", &Default::default()).unwrap()[0].line.clone();
    let chosen = chat_screen([command("cuotas"), vec![enter(), enter()]].concat());
    super::quota::shown::command("agregar todas");
    let typed = chat_screen(command(&typed_line));
    super::quota::shown::command("agregar todas");
    assert!(no_selector(&chosen), "{chosen}");
    assert_eq!(aether_note(&chosen), aether_note(&typed), "the selector's row answers as /{typed_line}");
}

#[test]
fn the_first_row_of_a_status_command_is_its_bare_form() {
    // /roots answers from a worker, after the loop that ran it may have ended: its row is checked by what it lists.
    let roots = chat_screen_until("Raíces de trabajo", [command("roots"), vec![enter()]].concat());
    assert!(no_selector(&roots) && roots.contains("Raíces de trabajo"), "/roots: the «lista» row lists the roots:\n{roots}");
    for word in ["budget", "mcp", "autonomy"] {
        let chosen = chat_screen([command(word), vec![enter()]].concat());
        let typed = bare_note_of(word);
        assert!(no_selector(&chosen), "/{word}:\n{chosen}");
        assert_eq!(transcript_tail(&chosen), transcript_tail(&typed), "/{word}: the «estado» row is /{word}");
    }
}

/// A `TestBackend` that keeps the text of the last frame it drew, for `chat_screen_until`.
struct Watched {
    inner: ratatui::backend::TestBackend,
    last: std::rc::Rc<std::cell::RefCell<String>>,
}

impl ratatui::backend::Backend for Watched {
    type Error = <ratatui::backend::TestBackend as ratatui::backend::Backend>::Error;
    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.inner.draw(content)?;
        let buf = self.inner.buffer();
        *self.last.borrow_mut() = (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        Ok(())
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> { self.inner.hide_cursor() }
    fn show_cursor(&mut self) -> Result<(), Self::Error> { self.inner.show_cursor() }
    fn get_cursor_position(&mut self) -> Result<ratatui::layout::Position, Self::Error> { self.inner.get_cursor_position() }
    fn set_cursor_position<P: Into<ratatui::layout::Position>>(&mut self, position: P) -> Result<(), Self::Error> { self.inner.set_cursor_position(position) }
    fn clear(&mut self) -> Result<(), Self::Error> { self.inner.clear() }
    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> Result<(), Self::Error> { self.inner.clear_region(clear_type) }
    fn size(&self) -> Result<ratatui::layout::Size, Self::Error> { self.inner.size() }
    fn window_size(&mut self) -> Result<ratatui::backend::WindowSize, Self::Error> { self.inner.window_size() }
    fn flush(&mut self) -> Result<(), Self::Error> { self.inner.flush() }
}

impl Ring for Watched {
    fn ring(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `chat_screen` for a command that answers from a worker thread (`/roots` reads the disk): once `events` are spent the
/// loop keeps ticking idle until a frame shows `answer`, and only then quits. The wait is bounded; on timeout the last
/// frame is returned and the caller's assertion fails with it on screen.
fn chat_screen_until(answer: &str, events: Vec<Event>) -> String {
    const DEADLINE: Duration = Duration::from_secs(5);
    let (_dir, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let last = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let mut terminal = Terminal::new(Watched { inner: ratatui::backend::TestBackend::new(120, 30), last: last.clone() }).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    let started = std::time::Instant::now();
    let seen = last.clone();
    let source = || {
        if let Some(event) = queue.pop_front() {
            return Ok(Some(event));
        }
        if seen.borrow().contains(answer) || started.elapsed() > DEADLINE {
            return Ok(Some(ctrl_c()));
        }
        std::thread::sleep(Duration::from_millis(5));
        Ok(None)
    };
    run_loop_chat(&mut terminal, one_at_a_time(source), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let frame = last.borrow().clone();
    frame
}

/// The last frame of a chat after the bare command `word` typed with its selector skipped: the text form.
fn bare_note_of(word: &str) -> String {
    let (_dir, _db, mut panel) = key_chat(&Arc::new(FakeStore::default()));
    panel.run_command_scoped(word, None);
    run_chat(panel, Vec::new())
}

/// The rows of the screen above the input bar and the frame edge beside it (where the focus is, not what came out).
fn transcript_tail(frame: &str) -> Vec<String> {
    frame.lines().take(frame.lines().count().saturating_sub(2)).map(str::to_owned).collect()
}

#[test]
fn a_row_to_finish_by_hand_puts_its_line_in_the_input() {
    let frame = chat_screen([command("roots"), vec![press(KeyCode::Down), enter()]].concat());
    assert!(no_selector(&frame), "{frame}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("/roots add "), "{frame}");
    let budget = chat_screen([command("budget"), vec![press(KeyCode::Down), enter(), enter()]].concat());
    assert!(budget.lines().last().map(input_part).unwrap().contains("/budget set global "), "{budget}");
}

#[test]
fn autonomy_set_walks_flag_then_on_or_off() {
    let frame = chat_screen([command("autonomy"), vec![press(KeyCode::Down), press(KeyCode::Down), press(KeyCode::Down), enter()]].concat());
    assert!(titled(&frame, "autonomy set"), "{frame}");
    let flag = chat_screen([command("autonomy"), vec![press(KeyCode::Down), press(KeyCode::Down), press(KeyCode::Down), enter(), enter()]].concat());
    assert!(titled(&flag, "autonomy set enabled"), "{flag}");
    assert!(flag.contains("│ ❯ on"), "{flag}");
}

// ---- on/off and toggles: /edits, /interfaz, /planet; and /plan, /live, /copy, which act alone ------------------

#[test]
fn on_off_commands_mark_the_state_in_use_and_enter_switches_it() {
    let frame = chat_screen(command("edits"));
    assert!(frame.lines().any(|l| l.contains("│ ❯ off ") && l.contains("apaga") && l.contains("✓ actual")), "edits start off:\n{frame}");
    // The cursor starts on the state in use (off); the row above it is on.
    let on = chat_screen([command("edits"), vec![press(KeyCode::Up), enter()]].concat());
    assert!(no_selector(&on), "{on}");
    assert_eq!(aether_note(&on), aether_note(&chat_screen(command("edits on"))), "the row is /edits on");
}

/// `/plan`, `/live` and `/copy` already do something alone (switch plan mode, open the view, copy the reply): they
/// keep doing it, and only the preview lists their values.
#[test]
fn commands_whose_bare_form_acts_keep_acting_and_open_no_selector() {
    let plan = chat_screen(command("plan"));
    assert!(no_selector(&plan) && aether_note(&plan).contains("Modo plan activado"), "{plan}");
    for word in ["live", "copy"] {
        let frame = chat_screen(command(word));
        assert!(no_selector(&frame), "/{word}:\n{frame}");
    }
    assert_eq!(suggested("/plan ").unwrap(), ["on", "off"]);
}

#[test]
fn toggle_commands_list_their_values() {
    for (word, value, about) in [("interfaz", "riel", "Riel · Órbita"), ("planet", "corazón", ""), ("edits", "on", "enciende"), ("theme", "claro", "fondo claro")] {
        let frame = chat_screen(command(word));
        assert!(titled(&frame, word) && frame.lines().any(|l| l.contains(&format!(" {value}  ")) && l.contains(about)), "/{word}: «{value}»\n{frame}");
    }
}

// ---- the preview ------------------------------------------------------------------------------------------------

/// The suggestions after `/<line>` typed in the input.
fn suggested(line: &str) -> Option<Vec<String>> {
    let mut state = State::default();
    state.handle(key(KeyCode::Char('i'), KeyModifiers::NONE, KeyEventKind::Press));
    for c in line.chars() {
        state.handle(key(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Press));
    }
    match state.preview() {
        Some(commands::Preview::Arguments { items, .. }) => Some(items.into_iter().map(|v| v.insert).collect()),
        _ => None,
    }
}

#[test]
fn the_preview_after_a_selector_command_and_a_space_lists_the_same_words() {
    assert_eq!(suggested("/budget ").unwrap(), ["set", "clear"]);
    assert_eq!(suggested("/budget set ").unwrap(), ["set global", "set project", "set mission", "set mission-tokens"]);
    assert_eq!(suggested("/key ").unwrap().first().map(String::as_str), Some("deepseek"));
    assert_eq!(suggested("/autonomy pre").unwrap(), ["preset"]);
    assert_eq!(suggested("/mcp "), None, "the servers are the selector's: the preview keeps the usage");
    assert_eq!(suggested("/rename "), None, "free text keeps the usage");
}
