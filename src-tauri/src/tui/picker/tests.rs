use super::*;
use crossterm::event::{KeyCode as K, KeyEventKind as Kind, KeyModifiers as M};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn key(code: K) -> KeyEvent {
    KeyEvent::new_with_kind(code, M::NONE, Kind::Press)
}
fn ch(c: char) -> KeyEvent {
    key(K::Char(c))
}
fn programs() -> Vec<Program> {
    vec![Program { id: "codex".into(), label: "Codex".into() }, Program { id: "claude".into(), label: "Claude Code".into() }]
}
fn folders() -> Vec<Folder> {
    vec![
        Folder { path: r"C:\work\radar".into(), why: SESSION_PROJECT },
        Folder { path: r"C:\work\radar\sub dir".into(), why: TERMINAL_FOLDER },
    ]
}
fn launcher() -> Launcher {
    Launcher::new(programs(), folders())
}
fn drawn(manage: &Manage) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
    terminal.draw(|f| render(f, f.area(), manage)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>() + "\n").collect()
}

fn remote(agent: &str, run: &str) -> CloudTab {
    CloudTab {
        agent: agent.into(), machine: "nube-2".into(),
        root: std::path::PathBuf::from("proyecto"), run: run.repeat(32),
    }
}

#[test]
fn the_cloud_row_opens_the_exact_session_and_never_runs_new() {
    let choices = vec![remote("Codex", "a"), remote("Claude", "b")];
    let mut picker = Manage::New(Launcher::new(programs(), folders()).with_cloud(choices.clone()));
    let screen = drawn(&picker);
    assert!(screen.contains("Nube"), "{screen}");
    picker.key(key(K::Down));
    picker.key(key(K::Down));
    assert_eq!(picker.key(key(K::Enter)), Outcome::Redraw);
    let cloud = drawn(&picker);
    for text in ["Codex", "Claude", "nube-2", "bbbbbbbb", "proyecto"] {
        assert!(cloud.contains(text), "{cloud}");
    }
    assert_eq!(picker.paste("no enviar"), Outcome::None);
    assert_eq!(picker.key(key(K::Down)), Outcome::Redraw);
    assert_eq!(picker.key(key(K::Enter)), Outcome::Cloud(choices[1].clone()));
    assert_eq!(picker.key(key(K::Esc)), Outcome::Redraw);
    assert_eq!(picker.key(key(K::Esc)), Outcome::Close);
    let mut remote_only = Launcher::new(vec![], vec![]).with_cloud(choices.clone());
    remote_only.key(key(K::Enter));
    assert_eq!(remote_only.key(key(K::Enter)), Outcome::Cloud(choices[0].clone()));
}

#[test]
fn remote_tabs_ignore_input_while_waiting_and_discard_late_replies_on_escape() {
    let mut launcher = Launcher::new(vec![], vec![]).with_cloud(vec![]);
    assert_eq!(launcher.key(key(K::Enter)), Outcome::BrowseCloud);
    let (tx, rx) = std::sync::mpsc::channel();
    launcher.wait_for(rx);
    let mut picker = Manage::New(launcher);
    assert!(drawn(&picker).contains("Buscando sesiones"));
    assert_eq!(picker.key(key(K::Enter)), Outcome::None);
    assert_eq!(picker.paste("texto"), Outcome::None);
    assert_eq!(picker.key(key(K::Esc)), Outcome::Close);
    drop(picker);
    assert!(tx.send(Ok(CloudReply::Tabs(vec![]))).is_err());
}

#[test]
fn direct_cloud_row_open_shows_its_target_and_escape_discards_the_late_reply() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut picker = Manage::New(Launcher::opening(remote("Codex", "a"), rx));
    let screen = drawn(&picker);
    for text in ["Abriendo la terminal", "Codex", "nube-2", "aaaaaaaa", "Esc cierra"] {
        assert!(screen.contains(text), "{screen}");
    }
    assert_eq!(picker.key(key(K::Enter)), Outcome::None, "Enter cannot redirect a pending exact-run open");
    assert_eq!(picker.paste("no enviar"), Outcome::None);
    assert_eq!(picker.key(key(K::Esc)), Outcome::Close);
    drop(picker);
    assert!(tx.send(Ok(CloudReply::Tabs(vec![]))).is_err(), "a cancelled modal discards the stale reply");
}

#[test]
fn remote_tabs_scroll_and_fit_a_narrow_picker_without_losing_the_exact_id() {
    let mut choices = vec![remote("Codex", "a"); 1000];
    choices[999] = remote("Claude", "b");
    choices[999].root = std::path::PathBuf::from("proyecto-muy-largo".repeat(40));
    let mut picker = Manage::New(Launcher::new(vec![], vec![]).with_cloud(choices.clone()));
    picker.key(key(K::Enter));
    for _ in 0..999 { picker.key(key(K::Down)); }
    let mut t = Terminal::new(TestBackend::new(48, 8)).unwrap();
    t.draw(|f| render(f, f.area(), &picker)).unwrap();
    let buffer = t.backend().buffer();
    let content: String = buffer.content.iter().map(|c| c.symbol()).collect();
    assert!(content.contains("Claude"), "{content}");
    assert_eq!(picker.key(key(K::Enter)), Outcome::Cloud(choices[999].clone()));
}

#[test]
fn enter_on_a_program_then_on_the_default_folder_runs_new_with_that_folder() {
    let mut l = launcher();
    assert_eq!(l.key(key(K::Enter)), Outcome::Redraw, "the program step leads to the folders");
    assert_eq!(l.key(key(K::Enter)), Outcome::Run(r#"new codex @"C:\work\radar""#.into()), "the selected session's project is the default");
    // Another program and the second folder: its path is quoted whole, blanks included.
    let mut l = launcher();
    for k in [key(K::Down), key(K::Enter), ch('j')] {
        l.key(k);
    }
    assert_eq!(l.key(key(K::Enter)), Outcome::Run(r#"new claude @"C:\work\radar\sub dir""#.into()));
}

#[test]
fn the_last_folder_row_types_a_path_and_esc_backs_out_one_step_at_a_time() {
    let mut l = launcher();
    l.key(key(K::Enter));
    for _ in 0..5 {
        l.key(key(K::Down));
    }
    assert_eq!(l.key(key(K::Enter)), Outcome::Redraw, "the row after the folders types one");
    assert_eq!(l.key(key(K::Enter)), Outcome::None, "an empty path starts nothing");
    for c in r"D:\otro".chars() {
        assert_eq!(l.key(ch(c)), Outcome::Redraw);
    }
    // `q` and `j` are letters of the path here, and AltGr (Ctrl+Alt) types too.
    l.key(ch('q'));
    l.key(KeyEvent::new_with_kind(K::Char('\\'), M::CONTROL | M::ALT, Kind::Press));
    l.key(key(K::Backspace));
    assert_eq!(l.key(key(K::Backspace)), Outcome::Redraw);
    assert_eq!(l.paste(" mas\ncosas"), Outcome::Redraw, "a paste is one line of the path");
    assert_eq!(l.key(key(K::Enter)), Outcome::Run(r#"new codex @"D:\otro mas cosas""#.into()));
    // Esc: the path goes back to the folders, the folders to the programs, the programs close the picker.
    let mut l = launcher();
    l.key(key(K::Enter));
    l.key(key(K::Up));
    l.key(key(K::Up));
    assert_eq!(l.key(key(K::Esc)), Outcome::Redraw, "back to the programs");
    assert_eq!(l.key(key(K::Down)), Outcome::Redraw);
    assert_eq!(l.key(key(K::Enter)), Outcome::Redraw);
    for _ in 0..5 {
        l.key(key(K::Down));
    }
    l.key(key(K::Enter));
    assert_eq!(l.key(key(K::Esc)), Outcome::Redraw, "back to the folders");
    assert_eq!(l.key(key(K::Esc)), Outcome::Redraw, "back to the programs");
    assert_eq!(l.key(key(K::Esc)), Outcome::Close);
    assert_eq!(launcher().key(ch('q')), Outcome::Close, "q closes from the programs, as in the provider picker");
    assert_eq!(launcher().key(KeyEvent::new_with_kind(K::Char('c'), M::CONTROL, Kind::Press)), Outcome::Close, "Ctrl+C clears it, as the filter");
}

#[test]
fn with_no_folder_known_the_only_row_types_one_and_releases_and_held_keys_never_start_anything() {
    let mut l = Launcher::new(programs(), Vec::new());
    l.key(key(K::Enter));
    assert_eq!(l.key(key(K::Enter)), Outcome::Redraw, "the only row: type a folder");
    assert_eq!(l.key(KeyEvent::new_with_kind(K::Char('x'), M::NONE, Kind::Release)), Outcome::None);
    l.key(ch('x'));
    assert_eq!(l.key(KeyEvent::new_with_kind(K::Enter, M::NONE, Kind::Repeat)), Outcome::None, "a held Enter starts nothing");
    let mut l = launcher();
    assert_eq!(l.key(KeyEvent::new_with_kind(K::Down, M::NONE, Kind::Repeat)), Outcome::Redraw, "a held arrow keeps moving");
    assert_eq!(l.key(key(K::Down)), Outcome::None, "clamped at the last program");
}

#[test]
fn the_window_names_the_step_its_rows_and_that_aether_will_ask_before_starting() {
    let mut manage = Manage::New(launcher());
    let text = drawn(&manage);
    assert!(text.contains("Nueva terminal · programa"), "{text}");
    assert!(text.lines().any(|l| l.contains('❯') && l.contains(" Codex ") && l.contains("codex")) && text.contains("claude") && text.contains("Claude Code"), "{text}");
    assert!(text.contains(ASKS), "{text}");
    assert!(text.contains("Enter sigue") && text.contains("Esc cierra"), "{text}");
    let Manage::New(l) = &mut manage else { unreachable!() };
    l.key(key(K::Enter));
    let text = drawn(&manage);
    assert!(text.contains("Nueva terminal · carpeta para codex"), "{text}");
    assert!(text.contains(r"❯ C:\work\radar") && text.contains(SESSION_PROJECT) && text.contains(TERMINAL_FOLDER) && text.contains(TYPE_FOLDER), "{text}");
    assert!(text.contains("Enter inicia") && text.contains("Esc vuelve"), "{text}");
    let Manage::New(l) = &mut manage else { unreachable!() };
    for _ in 0..2 {
        l.key(key(K::Down));
    }
    l.key(key(K::Enter));
    l.key(ch('D'));
    let text = drawn(&manage);
    assert!(text.contains("carpeta ❯ D"), "{text}");
}

#[test]
fn each_program_wears_its_colour_and_so_does_the_window_once_one_is_chosen() {
    let own = |agent: &str| theme::identity(agent).color;
    let find = |manage: &Manage, needle: &str| {
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|f| render(f, f.area(), manage)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..20).find_map(|y| {
            let row: String = (0..100).map(|x| buffer[(x, y)].symbol()).collect();
            row.find(needle).map(|at| buffer[(row[..at].chars().count() as u16, y)].fg)
        }).unwrap_or_else(|| panic!("{needle}"))
    };
    let mut manage = Manage::New(launcher());
    assert_eq!((find(&manage, "Codex "), find(&manage, "Claude Code ")), (own("codex"), own("claude")));
    assert_eq!((find(&manage, "Nueva terminal"), find(&manage, "❯")), (theme::FOCUS, own("codex")), "the list mixes agents: the frame is nobody's");
    let Manage::New(l) = &mut manage else { unreachable!() };
    l.key(key(K::Enter));
    assert_eq!((find(&manage, "Nueva terminal"), find(&manage, "❯")), (own("codex"), own("codex")));
}

#[test]
fn the_name_prompt_starts_from_the_name_it_has_and_enter_runs_alias_with_what_was_typed() {
    let mut r = Rename::new("a1", "codex · build", Some("viejo"));
    for _ in 0.."viejo".len() {
        r.key(key(K::Backspace));
    }
    assert_eq!(r.key(key(K::Backspace)), Outcome::None, "nothing left to delete");
    // Every character is text, `q`, `j` and AltGr included; a paste is one line.
    for c in "mi q".chars() {
        assert_eq!(r.key(ch(c)), Outcome::Redraw);
    }
    r.key(KeyEvent::new_with_kind(K::Char('@'), M::CONTROL | M::ALT, Kind::Press));
    assert_eq!(r.paste("j\nk"), Outcome::Redraw);
    assert_eq!(r.key(key(K::Enter)), Outcome::Run("alias t-a1 mi q@j k".into()));
    // An empty name takes it away; Esc and Ctrl+C change nothing.
    let mut r = Rename::new("a1", "codex · build", None);
    assert_eq!(r.key(key(K::Enter)), Outcome::Run("alias t-a1".into()));
    assert_eq!(Rename::new("a1", "x", Some("y")).key(key(K::Esc)), Outcome::Close);
    assert_eq!(Rename::new("a1", "x", Some("y")).key(KeyEvent::new_with_kind(K::Char('c'), M::CONTROL, Kind::Press)), Outcome::Close);
    assert_eq!(Rename::new("a1", "x", None).key(KeyEvent::new_with_kind(K::Enter, M::NONE, Kind::Repeat)), Outcome::None, "a held Enter saves nothing");
    let text = drawn(&Manage::Rename(Rename::new("a1", "codex · build", Some("viejo"))));
    assert!(text.contains("Nombre de t-a1 (codex · build)") && text.contains("nombre ❯ viejo") && text.contains(RENAME_NOTE) && text.contains("Enter guarda"), "{text}");
}
