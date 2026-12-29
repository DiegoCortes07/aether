use super::*;
use crate::aether::changes::tests::{edit, event, Lab, NOW};
use crossterm::event::KeyCode as K;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::json;

const AREA: Rect = Rect::new(0, 0, 140, 30);

struct Rig {
    lab: Lab,
    events: Arc<Vec<AgentEvent>>,
    roots: Vec<String>,
    changes: Changes,
}

impl Rig {
    fn new(lab: Lab, events: Vec<AgentEvent>) -> Self {
        let roots = lab.roots();
        Self { lab, events: events.into(), roots, changes: Changes::default() }
    }

    fn open(lab: Lab, events: Vec<AgentEvent>) -> Self {
        let mut rig = Self::new(lab, events);
        rig.start(None);
        rig
    }

    fn start(&mut self, session: Option<&str>) {
        let roots = self.roots.clone();
        let feed = Feed { events: &self.events, worktrees: Vec::new(), now: NOW };
        self.changes.open(&feed, Arc::new(move || roots.clone()), session);
        self.settle();
    }

    fn view(&self) -> &View {
        self.changes.view.as_ref().unwrap()
    }

    fn editor(&self) -> &Editor {
        &self.view().editor.as_ref().unwrap().1
    }

    /// Ticks until no thread has anything left to answer.
    fn settle(&mut self) {
        let start = Instant::now();
        loop {
            self.changes.tick(&Feed { events: &self.events, worktrees: Vec::new(), now: NOW }, AREA);
            let v = self.view();
            if !(v.scanning || v.diffing || v.opening || v.saving || v.peeking || v.again) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "stuck");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn press(&mut self, code: K, mods: KeyModifiers) -> Outcome {
        let outcome = self.changes.key(KeyEvent::new(code, mods), AREA);
        if outcome != Outcome::Close {
            self.settle();
        }
        outcome
    }

    fn key(&mut self, code: K) -> Outcome {
        self.press(code, KeyModifiers::NONE)
    }

    fn ctrl(&mut self, c: char) -> Outcome {
        self.press(K::Char(c), KeyModifiers::CONTROL)
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(K::Char(c));
        }
    }

    /// The open file is compared with the disk now.
    fn look(&mut self) {
        self.changes.view.as_mut().unwrap().peeked = Instant::now() - 2 * PEEK;
        self.settle();
    }

    fn screen(&self) -> String {
        self.screen_at(AREA.width, AREA.height)
    }

    fn screen_at(&self, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render(f, &self.changes, None)).unwrap();
        let buf = terminal.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }

    fn selected(&self) -> String {
        self.view().snapshot.rows[self.view().selected().unwrap()].rel.clone()
    }

    fn click(&mut self, word: &str) -> Outcome {
        let screen = self.screen();
        let (y, row) = screen.lines().enumerate().find(|(_, row)| row.contains(word)).unwrap_or_else(|| panic!("no «{word}»\n{screen}"));
        let x = row[..row.find(word).unwrap()].chars().count();
        let outcome = self.changes.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x as u16, row: y as u16, modifiers: KeyModifiers::NONE }, AREA);
        self.settle();
        outcome
    }
}

/// A repository where `a` (claude) edited `a.txt` and is at rest, and `new.rs` is nobody's.
fn rested() -> Rig {
    let lab = Lab::new();
    lab.write("app/a.txt", b"one\ntwo\nthree\n");
    lab.write("app/src/new.rs", b"fn main() {}\n");
    let app = lab.path("app");
    let events = vec![edit("a", &app, 1, &format!("{app}/a.txt (+1)")), event("a", &app, 2, "turn.end", json!({}))];
    Rig::open(lab, events)
}

#[test]
fn opening_shows_the_view_before_scanning_and_uses_fresh_events_when_the_scan_returns() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"one\n");
    lab.write("app/b.txt", b"two\n");
    let app = lab.path("app");
    let mut rig = Rig::new(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt"))]);
    let roots = rig.roots.clone();
    let feed = Feed { events: &rig.events, worktrees: Vec::new(), now: NOW };
    rig.changes.open(&feed, Arc::new(move || roots.clone()), Some("b"));
    assert!(rig.screen().contains("Leyendo los cambios"));
    assert!(rig.view().seen.is_empty(), "folder projection belongs to the worker, not the opening key");
    Arc::make_mut(&mut rig.events).push(edit("b", &app, 2, &format!("{app}/b.txt")));
    rig.settle();
    assert_eq!(rig.selected(), "b.txt", "the scan must not overwrite newer activity");
    assert!(rig.screen().contains("1 + two"));
}

#[test]
fn the_files_are_listed_by_agent_and_by_project_with_their_diff() {
    let mut rig = rested();
    let screen = rig.screen();
    for part in ["± cambios", "por agente", "por proyecto", "sin agente atribuible", "~ a.txt", "+ new.rs", "src", "+1", "sin confirmar", "3 + three"] {
        assert!(screen.contains(part), "«{part}»\n{screen}");
    }
    assert!(!screen.contains("trabajando") && !screen.contains("sigue activo"), "the agent rests\n{screen}");
    assert_eq!(rig.selected(), "a.txt");
    rig.key(K::Char('j'));
    assert_eq!(rig.selected(), "src/new.rs");
    assert!(rig.screen().contains("1 + fn main() {}"), "{}", rig.screen());
    rig.key(K::Tab);
    let screen = rig.screen();
    assert!(screen.contains("app  main") && !screen.contains("trabajando"), "{screen}");
    assert_eq!(rig.selected(), "src/new.rs", "the same file after the change of grouping");
    assert_eq!(rig.click("por agente"), Outcome::Redraw);
    assert_eq!(rig.view().by, By::Agent);
    assert_eq!(rig.key(K::Esc), Outcome::Close);
    rig.key(K::Tab);
    rig.changes.close();
    rig.start(None);
    assert_eq!(rig.view().by, By::Project, "it opens in the grouping it was left in");
}

#[test]
fn enter_goes_into_the_whole_file_and_esc_comes_back_to_the_list() {
    let lab = Lab::new();
    let text: String = (1..=60).map(|n| format!("line {n}\n")).collect();
    lab.write("app/a.txt", text.as_bytes());
    lab.commit("app");
    lab.write("app/a.txt", text.replace("line 30\n", "changed\n").as_bytes());
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt")), event("a", &app, 2, "turn.end", json!({}))]);
    assert!(rig.screen().contains("Enter  abrir"), "{}", rig.screen());
    rig.key(K::Enter);
    let screen = rig.screen();
    assert!(screen.contains("30 − line 30") && screen.contains("30 + changed"), "on the first change\n{screen}");
    assert!(!screen.contains("trabajando") && !screen.contains("~ a.txt"), "the file has the whole width\n{screen}");
    rig.key(K::Home);
    assert!(rig.screen().contains(" 1   line 1 "), "{}", rig.screen());
    rig.key(K::End);
    assert!(rig.screen().contains("60   line 60"), "{}", rig.screen());
    rig.key(K::Esc);
    assert!(rig.screen().contains("~ a.txt"), "{}", rig.screen());
}

#[test]
fn it_opens_on_the_files_of_the_session_selected_on_the_radar() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"x\n");
    lab.write("app/b.txt", b"x\n");
    let app = lab.path("app");
    let mut rig = Rig::new(lab, vec![edit("b", &app, 1, &format!("{app}/b.txt")), edit("a", &app, 2, &format!("{app}/a.txt"))]);
    rig.start(Some("b"));
    assert_eq!(rig.selected(), "b.txt");
    rig.start(Some("a/agent-7"));
    assert_eq!(rig.selected(), "a.txt", "a sub-agent inside its session");
    rig.start(Some("unknown"));
    assert_eq!(rig.selected(), "a.txt");
}

#[test]
fn a_line_is_edited_where_the_diff_was_and_saved() {
    let mut rig = rested();
    rig.key(K::Right);
    rig.key(K::Char('e'));
    assert_eq!((rig.editor().line, rig.editor().col), (2, 0), "on the changed line");
    rig.key(K::End);
    rig.typed(" más");
    assert!(rig.changes.unsaved());
    assert!(rig.screen().contains("● sin guardar") && rig.screen().contains("3:10"), "{}", rig.screen());
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nthree\n", "nothing is written before Ctrl+S");
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), "one\ntwo\nthree más\n".as_bytes());
    assert!(!rig.changes.unsaved() && rig.screen().contains("Guardado, sin commit."), "{}", rig.screen());
    rig.ctrl('s');
    assert!(rig.screen().contains("No hay nada que guardar."));
    rig.key(K::Esc);
    assert!(rig.view().editor.is_none());
    assert!(rig.screen().contains("+ three más"), "the diff has it\n{}", rig.screen());
}

#[test]
fn a_file_an_agent_changed_meanwhile_is_not_written_over_until_the_user_says_so() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.typed("mine ");
    rig.lab.write("app/a.txt", b"agent\n");
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"agent\n");
    let screen = rig.screen();
    assert!(screen.contains("El archivo cambió en disco desde que lo abriste") && screen.contains("Ctrl+O guardar la mía encima"), "{screen}");
    // Plain letters answer nothing and write nothing.
    rig.typed("rs");
    assert_eq!(rig.lab.read("app/a.txt"), b"agent\n");
    rig.key(K::Backspace);
    rig.key(K::Backspace);
    rig.key(K::Esc);
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"agent\n", "going on editing decided nothing");
    // A third version between the question and the answer is another question.
    rig.lab.write("app/a.txt", b"agent again\n");
    rig.ctrl('o');
    assert_eq!(rig.lab.read("app/a.txt"), b"agent again\n");
    assert!(matches!(rig.view().ask, Some(Ask::Conflict(_))));
    rig.ctrl('o');
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nmine three\n");
}

#[test]
fn what_was_being_typed_never_answers_a_conflict() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.typed("mine ");
    rig.lab.write("app/a.txt", b"AGENT WORK\n");
    // The save is on its way while the user goes on typing, and its question comes up in the middle.
    rig.changes.key(KeyEvent::new(K::Char('s'), KeyModifiers::CONTROL), AREA);
    rig.typed("las ");
    assert!(matches!(rig.view().ask, Some(Ask::Conflict(_))));
    rig.typed("sesiones reales del día");
    assert_eq!(rig.changes.paste(" const x = 1;", AREA), Outcome::Redraw);
    // Nor does an impatient second Ctrl+S.
    rig.ctrl('s');
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"AGENT WORK\n");
    assert_eq!(rig.editor().bytes(), "one\ntwo\nmine las sesiones reales del día const x = 1;three\n".as_bytes(), "and not a letter is lost");
}

#[test]
fn the_caret_is_never_under_the_question() {
    let lab = Lab::new();
    lab.write("app/a.txt", "x\n".repeat(100).as_bytes());
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt")), event("a", &app, 2, "turn.end", json!({}))]);
    rig.key(K::Char('e'));
    rig.press(K::End, KeyModifiers::CONTROL);
    rig.typed("here");
    rig.lab.write("app/a.txt", b"agent\n");
    rig.ctrl('s');
    let screen = rig.screen();
    assert!(screen.contains("El archivo cambió en disco") && screen.contains("here"), "{screen}");
}

#[test]
fn a_version_that_was_saved_comes_back_after_an_agent_replaced_it() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.typed("mine ");
    rig.ctrl('s');
    rig.lab.write("app/a.txt", b"AGENT\n");
    rig.look();
    assert_eq!(rig.editor().bytes(), b"AGENT\n");
    rig.ctrl('z');
    assert_eq!(rig.editor().bytes(), b"one\ntwo\nmine three\n");
    assert!(rig.changes.unsaved());
}

#[test]
fn undo_after_taking_the_disks_version_gives_the_bom_back() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"\xEF\xBB\xBFone\r\ntwo\r\n");
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt")), event("a", &app, 2, "turn.end", json!({}))]);
    rig.key(K::Char('e'));
    rig.typed("x");
    let mine = rig.editor().bytes();
    rig.lab.write("app/a.txt", b"agent\r\n");
    rig.ctrl('s');
    rig.ctrl('r');
    assert_eq!(rig.editor().bytes(), b"agent\r\n");
    rig.ctrl('z');
    assert_eq!(rig.editor().bytes(), mine);
    rig.ctrl('y');
    assert_eq!(rig.editor().bytes(), b"agent\r\n");
}

#[test]
fn what_is_left_out_of_a_long_list_is_said_by_agent_too() {
    let lab = Lab::new();
    (0..420).for_each(|i| lab.write(&format!("app/build/out{i}.txt"), b"x\n"));
    lab.write("app/src/z.rs", b"fn main() {}\n");
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/src/z.rs (+1)")), event("a", &app, 2, "turn.end", json!({}))]);
    assert_eq!(rig.selected(), "src/z.rs");
    assert!(rig.screen().contains("+ z.rs") && !rig.screen().contains("sin diferencias"), "{}", rig.screen());
    rig.key(K::End);
    assert!(matches!(rig.view().items.last(), Some(Item::Note(0))));
    assert_eq!(rig.view().snapshot.trees[0].note.as_deref(), Some("20 archivos más sin mostrar"));
}

#[test]
fn the_version_on_disk_can_be_taken_and_mine_comes_back_with_undo() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.typed("mine ");
    rig.lab.write("app/a.txt", b"agent\n");
    rig.ctrl('s');
    rig.ctrl('r');
    assert_eq!((rig.editor().bytes().as_slice(), rig.changes.unsaved()), (b"agent\n".as_slice(), false));
    rig.ctrl('z');
    assert_eq!(rig.editor().bytes(), b"one\ntwo\nmine three\n");
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nmine three\n", "over the version the user saw");
}

#[test]
fn a_change_on_disk_is_seen_before_saving() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.lab.write("app/a.txt", b"agent\n");
    rig.look();
    assert_eq!(rig.editor().bytes(), b"agent\n", "nobody had typed: the new version is on screen");
    assert!(rig.screen().contains("esta es la versión nueva"), "{}", rig.screen());
    rig.typed("x");
    rig.lab.write("app/a.txt", b"agent 2\n");
    rig.look();
    assert_eq!(rig.editor().bytes(), b"agent\nx", "what was typed stays");
    assert!(rig.screen().contains("cambió en disco"), "{}", rig.screen());
    std::fs::remove_file(rig.lab.0.join("app/a.txt")).unwrap();
    rig.ctrl('s');
    assert!(rig.screen().contains("No se guardó. El archivo ya no existe en disco."), "{}", rig.screen());
    assert!(rig.changes.unsaved(), "the text is still here");
}

#[test]
fn an_agent_at_work_on_the_file_is_shown_and_takes_a_second_ctrl_s() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"one\ntwo\nthree\n");
    let app = lab.path("app");
    let start = event("a", &app, 1, "tool.start", json!({ "tool": "Edit", "detail": format!("{app}/a.txt"), "callId": "k" }));
    let mut rig = Rig::open(lab, vec![start]);
    let name = crate::tui::theme::display_name("claude", None).to_owned();
    assert!(rig.screen().contains(&format!("● {name} lo está editando")) && rig.screen().contains("● trabajando"), "{}", rig.screen());
    rig.key(K::Char('e'));
    rig.typed("x");
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nthree\n", "it asks first");
    assert!(rig.screen().contains(&format!("{name} está editando este archivo ahora")), "{}", rig.screen());
    rig.key(K::Esc);
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nthree\n");
    // Its tool ended while the file was open: it is still at work.
    Arc::make_mut(&mut rig.events).push(event("a", &app, 2, "tool.end", json!({ "tool": "Edit", "callId": "k", "status": "ok" })));
    rig.settle();
    rig.ctrl('s');
    assert!(rig.screen().contains("sigue trabajando y ya editó este archivo"), "{}", rig.screen());
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nxthree\n");
    // At rest, one Ctrl+S is enough.
    Arc::make_mut(&mut rig.events).push(event("a", &app, 3, "turn.end", json!({})));
    rig.typed("y");
    rig.ctrl('s');
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nxythree\n");
}

#[test]
fn leaving_with_something_unsaved_asks_first() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    rig.typed("x");
    for leave in [K::Esc, K::Char('c')] {
        let mods = if leave == K::Esc { KeyModifiers::NONE } else { KeyModifiers::CONTROL };
        rig.press(leave, mods);
        assert!(rig.screen().contains("Hay cambios sin guardar"), "{}", rig.screen());
        rig.key(K::Esc);
        assert!(rig.changes.unsaved());
    }
    rig.key(K::Esc);
    assert_eq!(rig.click("Ctrl+D descartarlos"), Outcome::Redraw);
    assert!(rig.view().editor.is_none());
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\nthree\n");
}

#[test]
fn a_folder_outside_the_roots_is_shown_and_not_edited() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"one\n");
    let app = lab.path("app");
    let mut rig = Rig::new(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt"))]);
    rig.roots.clear();
    rig.start(None);
    assert!(rig.screen().contains("− two"), "{}", rig.screen());
    rig.key(K::Char('e'));
    assert!(rig.view().editor.is_none());
    assert!(rig.screen().contains("fuera de tus raíces de trabajo"), "{}", rig.screen());
}

#[test]
fn a_mission_is_shown_with_its_branch_and_edited_in_its_worktree() {
    let lab = Lab::new();
    let wt = lab.worktree();
    lab.write(&format!("{wt}/a.txt"), b"one\ntwo\ncommitted\n");
    lab.commit(&wt);
    let dir = lab.path(&wt);
    let mut rig = Rig::open(lab, vec![event("m", &dir, 1, "prompt", json!({})), event("m", &dir, 2, "turn.end", json!({}))]);
    let screen = rig.screen();
    assert!(screen.contains("por su worktree") && screen.contains("desde main") && screen.contains("+ committed"), "{screen}");
    rig.key(K::Tab);
    assert!(rig.screen().contains("app  aether/m"), "{}", rig.screen());
    rig.key(K::Char('e'));
    rig.typed("x");
    rig.ctrl('s');
    assert_eq!(rig.lab.read(&format!("{wt}/a.txt")), b"one\ntwo\nxcommitted\n");
    assert_eq!(rig.lab.read("app/a.txt"), b"one\ntwo\n", "the repository's own copy is another file");
}

#[test]
fn a_deleted_file_is_shown_and_not_edited() {
    let lab = Lab::new();
    std::fs::remove_file(lab.0.join("app/gone.txt")).unwrap();
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![event("a", &app, 1, "prompt", json!({}))]);
    assert!(rig.screen().contains("− gone.txt") && rig.screen().contains("− bye"), "{}", rig.screen());
    rig.key(K::Char('e'));
    assert!(rig.view().editor.is_none() && rig.screen().contains("El archivo está borrado"));
}

#[test]
fn nothing_modified_says_so() {
    let lab = Lab::new();
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![event("a", &app, 1, "prompt", json!({}))]);
    assert!(rig.screen().contains("Ningún archivo modificado"), "{}", rig.screen());
    for code in [K::Char('j'), K::Char('e'), K::Right, K::Enter, K::Tab, K::End] {
        rig.key(code);
    }
    assert_eq!(rig.key(K::Esc), Outcome::Close);
}

#[test]
fn a_paste_goes_to_the_text_only_while_editing() {
    let mut rig = rested();
    assert_eq!(rig.changes.paste("x", AREA), Outcome::Nothing);
    rig.key(K::Char('e'));
    assert_eq!(rig.changes.paste("1\n2\n", AREA), Outcome::Redraw);
    assert_eq!(rig.editor().bytes(), b"one\ntwo\n1\n2\nthree\n");
    rig.key(K::Esc);
    assert_eq!(rig.changes.paste("x", AREA), Outcome::Nothing, "a question is not typed over");
}

#[test]
fn a_click_puts_the_caret_and_moves_the_cursor_of_the_diff() {
    let mut rig = rested();
    rig.click("one");
    assert_eq!((rig.view().pane, rig.view().shown.as_ref().unwrap().at), (Pane::File, 0));
    rig.click("editar aquí");
    assert_eq!(rig.editor().line, 0);
    rig.click("ree");
    assert_eq!((rig.editor().line, rig.editor().col), (2, 2));
}

#[test]
fn the_list_is_a_table_with_the_weight_of_every_file_and_the_total_on_its_frame() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"one\ntwo\nthree\n");
    lab.write("app/src/long.rs", "x\n".repeat(12).as_bytes());
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt")), edit("a", &app, 2, &format!("{app}/src/long.rs")), event("a", &app, 3, "turn.end", json!({}))]);
    let screen = rig.screen();
    assert!(screen.contains("╭ 2 archivos ─") && screen.contains("─ +13 ╮"), "{screen}");
    // The counts end in the same column and each bar starts in the same one.
    let of = |name: &str, word: &str| screen.lines().find(|row| row.contains(name)).and_then(|row| row.find(word).map(|at| row[..at].chars().count())).unwrap_or_else(|| panic!("{name} {word}\n{screen}"));
    assert_eq!(of("~ a.txt", "━"), of("+ long.rs", "━"));
    assert_eq!(of("~ a.txt", "+1") + 2, of("+ long.rs", "+12") + 3);
    // The frame with the keys is the lit one.
    let lit = |rig: &Rig| {
        let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
        terminal.draw(|f| render(f, &rig.changes, None)).unwrap();
        let g = draw::geometry(AREA, rig.view());
        terminal.backend().buffer()[(g.file.x, g.file.y)].fg == crate::tui::theme::FOCUS
    };
    assert!(!lit(&rig));
    rig.key(K::Enter);
    assert!(lit(&rig));
}

#[test]
fn a_changed_line_says_which_part_of_it_changed_and_the_file_which_change_it_is_on() {
    let lab = Lab::new();
    let text: String = (1..=90).map(|n| format!("let value_{n} = wait(2);\n")).collect();
    lab.write("app/a.txt", text.as_bytes());
    lab.commit("app");
    lab.write("app/a.txt", text.replace("value_5 = wait(2)", "value_5 = wait(250)").replace("let value_80 = wait(2);\n", "other\n").as_bytes());
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt")), event("a", &app, 2, "turn.end", json!({}))]);
    let hot: Vec<_> = rig.view().shown.as_ref().unwrap().rows.iter().filter_map(|row| if let DiffRow::Line { kind, hot, .. } = row { (*kind != "ctx").then_some(*hot) } else { None }).collect();
    assert_eq!(hot, [Some((20, 20)), Some((20, 22)), None, None], "what differs; two lines with nothing in common are just two lines");
    assert!(!rig.screen().contains("cambio 1 de 2"), "only inside the file\n{}", rig.screen());
    rig.key(K::Enter);
    assert!(rig.screen().contains(" cambio 1 de 2 ╯") || rig.screen().contains(" cambio 1 de 2 ─╯"), "{}", rig.screen());
    rig.key(K::Char('n'));
    assert!(rig.screen().contains(" cambio 2 de 2 "), "{}", rig.screen());
    rig.key(K::Home);
    assert!(rig.screen().contains(" 2 cambios "), "above the first one\n{}", rig.screen());
    // The border is a map of the file: a mark near its start and another near its end.
    let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
    terminal.draw(|f| render(f, &rig.changes, None)).unwrap();
    let g = draw::geometry(AREA, rig.view());
    let marks: Vec<u16> = (0..g.text.height).filter(|y| terminal.backend().buffer()[(g.file.right() - 1, g.text.y + y)].fg == crate::tui::theme::AMBER).collect();
    assert_eq!(marks.len(), 2, "{marks:?}");
    assert!(marks[0] < 3 && marks[1] > g.text.height * 3 / 4, "{marks:?}");
}

#[test]
fn only_lines_that_took_the_place_of_another_are_compared() {
    assert_eq!(apart("a = 1;", "a = 22;"), Some(((4, 5), (4, 6))));
    assert_eq!(apart("aa", "aaa"), Some(((2, 2), (2, 3))), "the shared start and end never overlap");
    assert_eq!(apart("día uno", "día dos"), Some(((4, 7), (4, 7))), "by characters, not bytes");
    assert_eq!(apart("    uno", "    dos"), None, "the same indent says nothing");
    assert_eq!(apart("", "x"), None);
    let line = |kind, text: &str| DiffRow::Line { kind, old: None, new: None, text: text.into(), hot: None };
    let mut rows = vec![line("del", "a = 1"), line("add", "a = 2"), line("add", "b = 3"), line("ctx", "c"), line("add", "a = 1")];
    mark_pairs(&mut rows);
    assert!(rows.iter().all(|row| matches!(row, DiffRow::Line { hot: None, .. })), "one line became two: {rows:?}");
}

#[test]
fn the_words_of_a_change_are_readable_on_every_theme() {
    use crate::tui::theme::{under, EMERALD, NEUTRAL, RUBY, TEXT};
    for colour in [EMERALD, RUBY] {
        for t in [0.14, 0.3] {
            let ground = crate::tui::theme::mix(crate::tui::universe::NIGHT, colour, t);
            let words = [TEXT, NEUTRAL];
            for name in ["constelación", "alto-contraste", "claro"] {
                for word in words {
                    let contrast = crate::tui::theme::contrast_under(name, word, ground);
                    assert!(contrast >= 4.5, "{name} {colour:?} {t}: {contrast:.2} on {:?}", under(name, ground));
                }
            }
        }
    }
}

#[test]
fn every_size_of_screen_is_drawn() {
    let mut rig = rested();
    let sizes = [(1, 1), (3, 2), (10, 5), (40, 8), (60, 20), (89, 24), (90, 24), (300, 80)];
    let all = |rig: &mut Rig| {
        for (w, h) in sizes {
            let area = Rect::new(0, 0, w, h);
            rig.changes.tick(&Feed { events: &rig.events, worktrees: Vec::new(), now: NOW }, area);
            rig.screen_at(w, h);
            rig.changes.mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: w / 2, row: h / 2, modifiers: KeyModifiers::NONE }, area);
        }
    };
    all(&mut rig);
    assert!(rig.screen_at(60, 20).contains("a.txt") && !rig.screen_at(60, 20).contains("three"), "narrow: the list alone");
    rig.key(K::Home);
    rig.key(K::Right);
    all(&mut rig);
    assert!(rig.screen_at(60, 20).contains("three"), "narrow: the diff alone\n{}", rig.screen_at(60, 20));
    rig.key(K::Char('e'));
    rig.typed("\t日本");
    all(&mut rig);
    rig.key(K::Esc);
    all(&mut rig);
}

#[test]
fn control_characters_of_a_file_never_reach_the_screen() {
    let lab = Lab::new();
    lab.write("app/a.txt", b"\x1b[31mred\x07\n");
    let app = lab.path("app");
    let mut rig = Rig::open(lab, vec![edit("a", &app, 1, &format!("{app}/a.txt"))]);
    assert!(rig.screen().contains("·[31mred·") && !rig.screen().contains('\x1b'), "{}", rig.screen());
    rig.key(K::Char('e'));
    assert!(rig.screen().contains("·[31mred·") && !rig.screen().contains('\x1b'), "{}", rig.screen());
}

// ---------- through the real loop ----------

/// Steps of a run: when one is ready its events arrive together, as a terminal types a paste.
type Step<'a> = (Box<dyn Fn() -> bool + 'a>, Vec<crossterm::event::Event>);

fn key_event(code: K, mods: KeyModifiers) -> crossterm::event::Event {
    crossterm::event::Event::Key(KeyEvent::new(code, mods))
}

fn keys(text: &str) -> Vec<crossterm::event::Event> {
    text.chars().map(|c| key_event(if c == '\n' { K::Enter } else { K::Char(c) }, KeyModifiers::NONE)).collect()
}

fn at_once<'a>(events: Vec<crossterm::event::Event>) -> Step<'a> {
    (Box::new(|| true), events)
}

/// Runs the loop over `board` and returns the last screen.
fn drive(board: crate::tui::Board, steps: Vec<Step>) -> String {
    let mut steps: std::collections::VecDeque<Step> = steps.into();
    steps.push_back(at_once(vec![crate::tui::scripted_quit()]));
    let mut burst: std::collections::VecDeque<crossterm::event::Event> = Default::default();
    let (started, mut quiet) = (Instant::now(), 0);
    let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
    let source = |wait: Duration| -> std::io::Result<Option<crossterm::event::Event>> {
        assert!(started.elapsed() < Duration::from_secs(30), "stuck with {} steps left", steps.len());
        if let Some(event) = burst.pop_front() {
            return Ok(Some(event));
        }
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        quiet += 1;
        if quiet > 12 && steps.front().is_some_and(|(ready, _)| ready()) {
            quiet = 0;
            burst.extend(steps.pop_front().unwrap().1);
            return Ok(burst.pop_front());
        }
        Ok(None)
    };
    crate::tui::run_loop_hosted(&mut terminal, source, || None, |_| None, None, || {}, || {}, board, crate::terminal::client::ClientConfig::for_app()).unwrap();
    let buf = terminal.backend().buffer();
    (0..AREA.height).map(|y| (0..AREA.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
}

#[test]
fn c_and_the_command_open_it_and_esc_gives_the_radar_back() {
    let board = crate::tui::Board::default;
    let opened = drive(board(), vec![at_once(keys("c"))]);
    assert!(opened.contains("± cambios") && opened.contains("Ningún archivo modificado"), "{opened}");
    let typed = drive(board(), vec![at_once(keys("/")), at_once(keys("changes")), at_once(keys("\n"))]);
    assert!(typed.contains("± cambios"), "{typed}");
    let closed = drive(board(), vec![at_once(keys("c")), at_once(vec![key_event(K::Esc, KeyModifiers::NONE)])]);
    assert!(!closed.contains("± cambios"), "{closed}");
}

#[test]
fn the_loop_gives_the_editor_its_keys_its_pastes_and_the_ctrl_c_that_would_lose_them() {
    let mut rig = rested();
    rig.key(K::Char('e'));
    let path = rig.lab.0.join("app/a.txt");
    let board = crate::tui::Board { changes: std::mem::take(&mut rig.changes), events: rig.events.clone(), ..Default::default() };
    let steps = vec![
        // A paste the terminal types, then a letter that is a command everywhere else.
        at_once(keys("uno\n  dos\n")),
        at_once(keys("q")),
        // Twice: it neither quits nor drops the text.
        at_once(vec![key_event(K::Char('c'), KeyModifiers::CONTROL)]),
        at_once(vec![key_event(K::Char('c'), KeyModifiers::CONTROL)]),
        at_once(vec![key_event(K::Esc, KeyModifiers::NONE)]),
        at_once(vec![key_event(K::Char('s'), KeyModifiers::CONTROL)]),
        (Box::new(|| std::fs::read(&path).unwrap() != b"one\ntwo\nthree\n"), vec![key_event(K::Down, KeyModifiers::NONE)]),
    ];
    let screen = drive(board, steps);
    assert_eq!(std::fs::read(&path).unwrap(), b"one\ntwo\nuno\n  dos\nqthree\n");
    assert!(screen.contains("± cambios"), "{screen}");
}

/// The view over a project that looks like a real one, for the preview page: a mission at work, another agent, a file of
/// the user. `keys` are pressed once everything was read.
pub(in crate::tui) fn scene(w: u16, h: u16, keys: &[(K, KeyModifiers)], conflict: bool) -> ratatui::buffer::Buffer {
    let lab = Lab::new();
    let code = "use std::time::Duration;\n\n/// Cuánto espera un reintento.\nconst WAIT: Duration = Duration::from_secs(2);\n\npub fn retry(times: u32) -> bool {\n    // Un intento por vuelta.\n    for n in 0..times {\n        if send(n) {\n            return true;\n        }\n    }\n    false\n}\n";
    lab.write("app/src/net/retry.rs", code.as_bytes());
    lab.write("app/src/main.rs", b"mod net;\n\nfn main() {}\n");
    lab.write("app/README.md", b"# Demo\n");
    lab.commit("app");
    let wt = lab.worktree();
    let changed = code.replace("from_secs(2)", "from_millis(250)").replace("        if send(n) {", "        std::thread::sleep(WAIT * n);\n        if send(n) {");
    lab.write(&format!("{wt}/src/net/retry.rs"), changed.as_bytes());
    lab.write(&format!("{wt}/src/net/backoff.rs"), b"pub fn next(n: u32) -> u32 {\n    n * 2\n}\n");
    std::fs::remove_file(lab.0.join(&wt).join("gone.txt")).unwrap();
    lab.write("app/src/main.rs", b"mod net;\n\nfn main() {\n    net::retry(3);\n}\n");
    lab.write("app/README.md", "# Demo\n\nNotas mías.\n".as_bytes());
    let (app, dir) = (lab.path("app"), lab.path(&wt));
    let events = vec![
        event("x", &app, 1, "tool.end", json!({ "agent": "codex", "tool": "apply_patch", "detail": format!("{app}/src/main.rs"), "callId": "1", "status": "ok" })),
        event("x", &app, 2, "turn.end", json!({ "agent": "codex" })),
        edit("m", &dir, 3, &format!("{dir}/src/net/backoff.rs (+3)")),
        event("m", &dir, 4, "tool.start", json!({ "tool": "Edit", "detail": format!("{dir}/src/net/retry.rs (+1/-1)"), "callId": "9" })),
    ];
    let mut rig = Rig::open(lab, events);
    let area = Rect::new(0, 0, w, h);
    for (code, mods) in keys {
        if conflict && (*code, *mods) == (K::Char('s'), KeyModifiers::CONTROL) {
            rig.lab.write(&format!("{wt}/src/net/retry.rs"), b"pub fn retry() {}\n");
        }
        rig.changes.key(KeyEvent::new(*code, *mods), area);
        rig.settle();
        rig.changes.tick(&Feed { events: &rig.events, worktrees: Vec::new(), now: NOW }, area);
    }
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, &rig.changes, None)).unwrap();
    terminal.backend().buffer().clone()
}

#[test]
fn surface_exposes_redacted_filename_delta_and_note_without_full_path_or_secrets() {
    let lab = Lab::new();
    lab.write("app/secret-folder/src/lib.rs", b"fn a() {}\n");
    lab.commit("app");
    lab.write("app/secret-folder/src/lib.rs", b"fn a() {}\nfn b() {}\n");
    let app = lab.path("app");
    let events = vec![
        edit("a", &app, 1, &format!("{app}/secret-folder/src/lib.rs (+1)")),
        event("a", &app, 2, "turn.end", json!({})),
    ];
    let mut rig = Rig::open(lab, events);
    {
        let v = rig.changes.view.as_mut().unwrap();
        v.snapshot.rows[0].added = Some(3);
        v.snapshot.rows[0].removed = Some(1);
        v.shown = None;
        v.note = Some(("No pude guardar: token=my-secret-value".into(), true));
    }
    let facts = rig.changes.surface().expect("changes open");
    assert!(facts.focus.as_deref().unwrap().contains("lib.rs (+3/-1)"), "{facts:?}");
    assert!(!facts.focus.as_deref().unwrap().contains("secret-folder"), "must never expose full path: {facts:?}");
    assert!(facts.blocker.as_deref().unwrap().contains("No pude guardar"), "{facts:?}");
    assert!(!format!("{facts:?}").contains("my-secret-value"), "note must be redacted: {facts:?}");
}
