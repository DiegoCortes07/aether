//! Edits in the interactive chat: nothing asks, what the limit lets through comes back with one `/undo`, and only the
//! user's words open what stays closed.
use super::*;
use dispatch::worktree_tests::{temp_repo, TempRepo};
use edit::checkpoint::CheckpointStore;
use serde_json::{json, Value};
use std::path::Path;

struct Chat { r: Rig, repo: TempRepo }

impl Chat {
    /// A chat over a repository that has these files committed, besides its README.
    fn new(files: &[(&str, &str)]) -> Self {
        let repo = repo_with(files);
        let r = interactive(&[]);
        save_root(&r, &repo.root);
        *r.aether.checkpoints.lock().unwrap() = Some(CheckpointStore::new(r.folder.join("checkpoints")));
        Self { r, repo }
    }

    /// Says `order` while the model makes `calls`, and returns what it read after them.
    fn ask(&self, order: &str, calls: &[Value]) -> String {
        let before = self.r.prompts().len();
        *self.r.seq.replies.lock().unwrap() = VecDeque::from([json!({ "say": "", "calls": calls }).to_string(), r#"{"say":"Listo."}"#.to_owned()]);
        self.r.aether.say(order).unwrap();
        assert!(!self.r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "nothing asks: {order}");
        self.r.prompts().get(before + 1).cloned().unwrap_or_default()
    }

    fn call(&self, tool: &str, args: Value) -> Value { call_in(&self.repo, tool, args) }

    fn replace(&self, path: &str, old: &str, new: &str) -> Value { self.call("edit_file", json!({ "path": path, "edits": [{ "old": old, "new": new }] })) }

    fn read(&self, path: &str) -> String { std::fs::read_to_string(self.repo.repo.join(path)).unwrap_or_else(|_| "(no file)".into()) }

    fn write(&self, path: &str, text: &str) { std::fs::write(self.repo.repo.join(path), text).unwrap(); }

    fn undo(&self) -> Result<usize, String> { self.r.aether.undo_exchange_with_files().map(|undone| undone.restored_files.len()) }

    fn edits_done(&self) -> usize { self.r.memory.audit_list(200).iter().filter(|e| e.action_kind == "aether_edit" && matches!(e.execution_status.as_str(), "ok" | "auto_ok") && !e.approved_by_user).count() }
}

fn call_in(repo: &TempRepo, tool: &str, mut args: Value) -> Value {
    args["folder"] = json!(repo.repo);
    json!({ "tool": tool, "args": args })
}

fn repo_with(files: &[(&str, &str)]) -> TempRepo {
    let repo = temp_repo();
    fixture_git(&repo.repo, &["config", "core.autocrlf", "false"]);
    for (path, text) in files {
        let path = repo.repo.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if !files.is_empty() {
        fixture_git(&repo.repo, &["add", "-A"]);
        fixture_git(&repo.repo, &["commit", "-q", "-m", "fixture"]);
    }
    repo
}

#[test]
fn one_request_changes_files_of_two_projects_at_any_length_and_one_undo_brings_all_back() {
    let chat = Chat::new(&[]);
    let other = repo_with(&[]);
    save_root(&chat.r, &other.root);
    let readme = chat.read("README.md");
    let long = (1..=300).map(|n| format!("línea {n}\n")).collect::<String>();
    let seen = chat.ask("documenta los dos proyectos", &[
        chat.replace("README.md", "# proj", &long),
        chat.call("write_file", json!({ "path": "docs/guía/uso.md", "content": long })),
        call_in(&other, "edit_file", json!({ "path": "README.md", "edits": [{ "old": "# proj", "new": "# otro" }] })),
    ]);
    assert!(chat.read("README.md").contains("línea 300") && chat.read("docs/guía/uso.md") == long, "{seen}");
    assert_eq!(std::fs::read_to_string(other.repo.join("README.md")).unwrap(), "# otro\n");
    assert!(seen.contains("También creé la carpeta docs/guía."), "{seen}");
    assert_eq!(chat.edits_done(), 3);

    assert_eq!(chat.undo(), Ok(3));
    assert_eq!((chat.read("README.md"), std::fs::read_to_string(other.repo.join("README.md")).unwrap()), (readme.clone(), readme));
    assert!(!chat.repo.repo.join("docs").exists(), "the folders it made go with their last file");
}

#[test]
fn what_it_created_is_edited_again_and_a_file_is_renamed_or_deleted_with_its_copy() {
    let chat = Chat::new(&[("viejo.txt", "uno\ndos\n"), ("sobra.txt", "adiós\n")]);
    let seen = chat.ask("ordena los archivos", &[
        chat.call("write_file", json!({ "path": "nuevo.txt", "content": "a\n" })),
        chat.replace("nuevo.txt", "a", "b"),
        chat.call("edit_file", json!({ "path": "viejo.txt", "rename_to": "textos/nombre.txt" })),
        chat.replace("textos/nombre.txt", "uno", "1"),
        chat.call("edit_file", json!({ "path": "sobra.txt", "delete": true })),
    ]);
    assert_eq!((chat.read("nuevo.txt"), chat.read("textos/nombre.txt")), ("b\n".into(), "1\ndos\n".into()), "{seen}");
    assert_eq!((chat.read("viejo.txt"), chat.read("sobra.txt")), ("(no file)".into(), "(no file)".into()));
    assert!(seen.contains("Renombré viejo.txt a textos/nombre.txt.") && seen.contains("Borré sobra.txt; /undo lo recupera."), "{seen}");
    // All of it is what /diff shows, a later request goes on from there, and each /undo takes one request back.
    let store = chat.r.aether.checkpoint_store().unwrap();
    let diff = store.pending_diff(&workspace::SystemRunner, "interactive", &chat.repo.repo).unwrap().unwrap();
    for line in ["A nuevo.txt", "D sobra.txt", "A textos/nombre.txt", "D viejo.txt", "-adiós"] { assert!(diff.contains(line), "{line}: {diff}"); }
    chat.ask("corrige el texto", &[chat.replace("nuevo.txt", "b", "c")]);
    assert_eq!(chat.read("nuevo.txt"), "c\n");
    assert_eq!(chat.undo(), Ok(1));
    assert_eq!(chat.read("nuevo.txt"), "b\n");
    chat.undo().unwrap();
    assert_eq!((chat.read("viejo.txt"), chat.read("sobra.txt")), ("uno\ndos\n".into(), "adiós\n".into()));
    assert!(!chat.repo.repo.join("nuevo.txt").exists() && !chat.repo.repo.join("textos").exists());
}

#[test]
fn a_rename_never_replaces_a_file_and_only_what_git_or_this_chat_has_is_deleted() {
    let chat = Chat::new(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    chat.write("mío.txt", "sin copia\n");
    let seen = chat.ask("limpia la carpeta", &[
        chat.call("edit_file", json!({ "path": "a.txt", "rename_to": "b.txt" })),
        chat.call("edit_file", json!({ "path": "mío.txt", "delete": true })),
        chat.call("edit_file", json!({ "path": "a.txt", "delete": true, "rename_to": "c.txt" })),
        chat.call("write_file", json!({ "path": "a.txt", "content": "otro\n" })),
        chat.replace("falta.txt", "a", "b"),
    ]);
    assert_eq!((chat.read("a.txt"), chat.read("b.txt"), chat.read("mío.txt")), ("a\n".into(), "b\n".into(), "sin copia\n".into()));
    for why in ["ya hay algo con el nombre nuevo", "[permission] mío.txt no está en Git ni lo creé yo", "[arguments] una sola cosa por llamada", "ya existe; cámbialo con edit_file", "no existe; créalo con write_file"] {
        assert!(seen.contains(why), "{why}: {seen}");
    }
    assert_eq!(chat.edits_done(), 0);
}

#[test]
fn the_users_unsaved_changes_open_only_when_their_words_name_the_file() {
    let mine = "# proj\nlo que estoy escribiendo\n";
    for (order, goes) in [("mejora la documentación", false), ("mejora la documentación sin tocar README.md", false), ("arregla el título de README.md", true)] {
        let chat = Chat::new(&[]);
        chat.write("README.md", mine);
        let seen = chat.ask(order, &[chat.replace("README.md", "# proj", "# Proyecto")]);
        if goes {
            assert_eq!(chat.read("README.md"), mine.replace("# proj", "# Proyecto"), "{order}: {seen}");
            assert!(seen.contains("Tus cambios sin confirmar siguen ahí; /undo vuelve a tu versión."), "{seen}");
            assert_eq!(chat.undo(), Ok(1));
        } else {
            assert!(seen.contains("refused: [permission] dirty_tree") && seen.contains("README.md; pregunta al usuario"), "{order}: {seen}");
        }
        assert_eq!(chat.read("README.md"), mine, "{order}");
    }
}

#[test]
fn a_yes_to_the_question_that_names_the_file_opens_it_and_so_does_the_order_about_its_conflict() {
    let chat = Chat::new(&[("lista.txt", "a\n")]);
    chat.write("README.md", "# proj\nmío\n");
    *chat.r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"¿Cambio README.md encima de tus cambios sin confirmar?"}"#.to_owned()]);
    chat.r.aether.say("mejora la documentación").unwrap();
    let seen = chat.ask("sí", &[chat.replace("README.md", "# proj", "# Proyecto")]);
    assert_eq!(chat.read("README.md"), "# Proyecto\nmío\n", "{seen}");

    let marks = "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> otra\n";
    chat.write("lista.txt", marks);
    let solve = [chat.replace("lista.txt", marks, "a\nb\n")];
    let seen = chat.ask("mejora el proyecto", &solve);
    assert!(seen.contains("dirty_tree") && chat.read("lista.txt") == marks, "{seen}");
    let seen = chat.ask("resuelve el conflicto que quedó", &solve);
    assert_eq!(chat.read("lista.txt"), "a\nb\n", "{seen}");
}

#[test]
fn dependencies_are_changed_and_told_and_what_runs_by_itself_needs_its_name() {
    let ci = ".github/workflows/ci.yml";
    let chat = Chat::new(&[("package.json", "{ \"version\": \"1\" }\n"), (ci, "on: push\n"), ("AGENTS.md", "reglas\n")]);
    let calls = [chat.replace("package.json", "\"1\"", "\"2\""), chat.replace(ci, "on: push", "on: [push]"), chat.replace("AGENTS.md", "reglas", "otras")];
    let seen = chat.ask("arregla lo que falla", &calls);
    assert!(chat.read("package.json").contains("\"2\"") && seen.contains("package.json es de las dependencias."), "{seen}");
    assert_eq!((chat.read(ci), chat.read("AGENTS.md")), ("on: push\n".into(), "reglas\n".into()));
    assert!(seen.contains("refused: [permission] needs_naming") && seen.contains(&format!("{ci} es de la integración continua del proyecto; pregúntale")), "{seen}");
    let seen = chat.ask("arregla el workflow de la CI", &calls[1..]);
    assert_eq!((chat.read(ci), chat.read("AGENTS.md")), ("on: [push]\n".into(), "reglas\n".into()), "{seen}");
    assert!(seen.contains(&format!("{ci} es de la integración continua del proyecto.")), "{seen}");
}

#[test]
fn secrets_binaries_and_a_live_agent_stay_closed_whatever_the_words_say() {
    let chat = Chat::new(&[("datos.bin", "a\0b"), ("conf.py", "x = 1\n")]);
    let key = format!("api_key = \"{}\"", "a1b2c3d4".repeat(3));
    let seen = chat.ask("edita .env, datos.bin y conf.py", &[
        chat.call("write_file", json!({ "path": ".env", "content": "A=1\n" })),
        chat.replace("datos.bin", "a", "b"),
        chat.replace("conf.py", "x = 1", &key),
        chat.call("write_file", json!({ "path": "claves.py", "content": key })),
    ]);
    assert!(!chat.repo.repo.join(".env").exists() && !chat.repo.repo.join("claves.py").exists() && chat.read("conf.py") == "x = 1\n");
    assert!(seen.contains("refused: [safety] secret") && seen.contains("refused: [no-tool] binary"), "{seen}");
    assert_eq!(seen.matches("lo que escribes parece una credencial real").count(), 2, "{seen}");

    chat.r.host.extra.lock().unwrap().push(SessionInfo { id: "otro".into(), program: "codex".into(), title: "t".into(), cwd: chat.repo.repo.to_string_lossy().into_owned(),
        linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![] });
    chat.r.aether.snapshot.refresh();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !chat.r.aether.snapshot.get().terminals.iter().any(|t| t.id == "otro") {
        assert!(std::time::Instant::now() < until, "the terminal was not seen");
        std::thread::sleep(Duration::from_millis(5));
    }
    let seen = chat.ask("edita conf.py", &[chat.replace("conf.py", "x = 1", "x = 2")]);
    assert!(seen.contains("refused: [state] live_agent") && seen.contains("espera a que termine") && chat.read("conf.py") == "x = 1\n", "{seen}");
}

#[test]
fn a_change_undo_could_not_keep_is_refused_before_it_is_made() {
    let big = |name: &str| format!("{name}\n1\n2\n3\n4\n{}\n", "a".repeat(11 * 1024 * 1024));
    let chat = Chat::new(&[("uno.txt", &big("uno")), ("dos.txt", &big("dos"))]);
    let seen = chat.ask("cambia los títulos", &[chat.replace("uno.txt", "uno", "UNO"), chat.replace("dos.txt", "dos", "DOS")]);
    assert!(chat.read("uno.txt").starts_with("UNO\n") && chat.read("dos.txt").starts_with("dos\n"));
    assert!(seen.contains("refused: [limit]") && seen.contains("20 MiB por petición"), "{seen}");
    assert_eq!(chat.undo(), Ok(1));
    assert!(chat.read("uno.txt").starts_with("uno\n"));
}

#[test]
fn undo_is_all_or_nothing_and_can_finish_what_was_cut_in_the_middle() {
    let chat = Chat::new(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    chat.ask("cambia los dos", &[chat.replace("a.txt", "a", "A"), chat.replace("b.txt", "b", "B")]);
    chat.write("b.txt", "lo mío\n");
    let why = chat.undo().unwrap_err();
    assert!(why.contains("b.txt") && !why.contains("a.txt"), "{why}");
    assert_eq!((chat.read("a.txt"), chat.read("b.txt")), ("A\n".into(), "lo mío\n".into()), "none of them moved");
    // As a cut leaves it: one file already back and the other not yet.
    chat.write("a.txt", "a\n");
    chat.write("b.txt", "B\n");
    chat.undo().unwrap();
    assert_eq!((chat.read("a.txt"), chat.read("b.txt")), ("a\n".into(), "b\n".into()));
}

#[test]
fn a_git_that_does_not_answer_is_told_as_that_and_a_change_that_could_not_be_made_failed() {
    let chat = Chat::new(&[("notas.txt", "a\n")]);
    std::fs::remove_file(chat.repo.repo.join("notas.txt")).unwrap();
    let seen = chat.ask("crea notas.txt", &[chat.call("write_file", json!({ "path": "notas.txt", "content": "b\n" }))]);
    assert!(seen.contains("failed: No pude hacerlo: changed_since_proposal") && !chat.repo.repo.join("notas.txt").exists(), "{seen}");
    std::fs::write(chat.repo.repo.join(".git/index"), "broken").unwrap();
    let seen = chat.ask("edita README.md", &[chat.replace("README.md", "# proj", "# x")]);
    assert!(seen.contains("refused: [state] git_failed") && !seen.contains("dirty_tree") && chat.read("README.md") == "# proj\n", "{seen}");
}

#[test]
fn a_delegation_takes_several_pending_files_back_together_or_none() {
    let chat = Chat::new(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let store = chat.r.aether.checkpoint_store().unwrap();
    let pending = || store.delegation_checkpoint(&workspace::SystemRunner, "interactive", &chat.repo.repo, true);
    chat.ask("prepara los archivos", &[
        chat.replace("a.txt", "a", "A"),
        chat.call("write_file", json!({ "path": "c/nuevo.txt", "content": "c\n" })),
        chat.call("edit_file", json!({ "path": "b.txt", "delete": true })),
    ]);
    let kept = pending().unwrap().expect("three files wait");
    assert_eq!((kept.files.len(), kept.named().as_str()), (3, "a.txt y 2 más"));
    let (diff, _) = kept.diff(&workspace::SystemRunner, &chat.repo.repo).unwrap();
    assert!(diff.starts_with("M a.txt\nD b.txt\nA c/nuevo.txt\n"), "{diff}");
    chat.write("a.txt", "de otro\n");
    assert!(kept.restore(&workspace::SystemRunner, &chat.repo.repo).unwrap_err().contains("changed_since_proposal"));
    assert_eq!((chat.read("a.txt"), chat.read("b.txt"), chat.read("c/nuevo.txt")), ("de otro\n".into(), "(no file)".into(), "c\n".into()));
    chat.write("a.txt", "A\n");
    kept.restore(&workspace::SystemRunner, &chat.repo.repo).unwrap();
    assert_eq!((chat.read("a.txt"), chat.read("b.txt")), ("a\n".into(), "b\n".into()));
    assert!(!chat.repo.repo.join("c").exists() && pending().unwrap().is_none());
}

#[test]
fn the_status_line_counts_every_pending_file_of_the_chat() {
    let chat = Chat::new(&[]);
    chat.ask("prepara los archivos", &[chat.replace("README.md", "# proj", "# otro"), chat.call("write_file", json!({ "path": "nuevo.txt", "content": "a\nb\n" }))]);
    fixture_git(&chat.repo.repo, &["add", "nuevo.txt"]);
    let store = chat.r.aether.checkpoint_store().unwrap();
    let files = chat.r.aether.pending_edits(&store, &chat.repo.repo, "interactive").files;
    assert_eq!(files.into_iter().collect::<Vec<_>>(), [(Path::new("README.md").to_path_buf(), 2), (Path::new("nuevo.txt").to_path_buf(), 2)]);
}


/// Only the user's work is the user's: what a formatter, an install or a scaffolder that AETHER ran left in the files is
/// AETHER's, in those it had edited before and in those that only the command touched.
#[test]
fn what_its_own_command_changed_is_not_unsaved_work_of_the_user() {
    let chat = Chat::new(&[("a.txt", "uno\n"), ("b.txt", "uno\n")]);
    let format = if cfg!(windows) { "Set-Content a.txt dos; Set-Content b.txt dos" } else { "echo dos > a.txt; echo dos > b.txt" };
    let steps = [
        chat.replace("a.txt", "uno", "uno  "),
        chat.call("run_operation", json!({ "command": format, "purpose": "Dar formato" })),
        chat.replace("a.txt", "dos", "tres"),
        chat.replace("b.txt", "dos", "tres"),
    ];
    let before = chat.r.prompts().len();
    *chat.r.seq.replies.lock().unwrap() = steps.iter().map(|step| json!({ "say": "", "calls": [step] }).to_string())
        .chain([r#"{"say":"Listo."}"#.to_owned()]).collect();
    chat.r.aether.say("formatea el proyecto y arregla lo que quede").unwrap();
    let seen = chat.r.prompts().split_off(before).join("\n");
    assert!(seen.contains("] run_operation -> Operación local: código 0;"), "the command did not run: {seen}");
    assert!(!seen.contains("dirty_tree"), "{seen}");
    assert_eq!((chat.read("a.txt").trim(), chat.read("b.txt").trim()), ("tres", "tres"), "{seen}");
}

/// What the user changed by hand before the command stays theirs, whatever the command did next to it.
#[test]
fn what_the_user_had_unsaved_stays_theirs_after_a_command() {
    let chat = Chat::new(&[("a.txt", "uno\n"), ("b.txt", "uno\n")]);
    chat.write("b.txt", "lo que estoy escribiendo\n");
    let format = if cfg!(windows) { "Set-Content a.txt dos" } else { "echo dos > a.txt" };
    let steps = [
        chat.call("run_operation", json!({ "command": format, "purpose": "Dar formato" })),
        chat.replace("b.txt", "escribiendo", "borrando"),
    ];
    let before = chat.r.prompts().len();
    *chat.r.seq.replies.lock().unwrap() = steps.iter().map(|step| json!({ "say": "", "calls": [step] }).to_string())
        .chain([r#"{"say":"Listo."}"#.to_owned()]).collect();
    chat.r.aether.say("formatea el proyecto y arregla lo que quede").unwrap();
    let seen = chat.r.prompts().split_off(before).join("\n");
    assert!(seen.contains("refused: [permission] dirty_tree"), "{seen}");
    assert_eq!(chat.read("b.txt"), "lo que estoy escribiendo\n");
}

/// A folder without Git has files too: the change is made, or the refusal says how to make it there.
#[test]
fn a_file_of_a_folder_without_git_is_changed_or_its_refusal_says_the_way_on() {
    let chat = Chat::new(&[]);
    let plain = chat.repo.root.join("sueltos");
    std::fs::create_dir(&plain).unwrap();
    std::fs::write(plain.join("servidor.js"), "const puerto = 3000;\n").unwrap();
    let call = json!({ "tool": "edit_file", "args": { "folder": plain, "path": "servidor.js", "edits": [{ "old": "3000", "new": "4000" }] } });
    let seen = chat.ask("cambia el puerto a 4000 en servidor.js", &[call]);
    let told = seen.rsplit_once("] edit_file -> ").map_or("", |(_, rest)| rest.split("</tool_results>").next().unwrap_or_default());
    let done = std::fs::read_to_string(plain.join("servidor.js")).unwrap().contains("4000");
    assert!(done || told.contains("run_operation"), "{told}");
}

/// Interactive `write_file` prototypes stay on disk when the user later launches an agent via the picker.
#[test]
fn interactive_agent_launch_after_write_file_preserves_created_prototype() {
    let chat = Chat::new(&[]);
    chat.ask("crea un prototipo en design/jobs/proto.html", &[
        chat.call("write_file", json!({ "path": "design/jobs/proto.html", "content": "<h1>Prototipo</h1>\n" })),
    ]);
    assert_eq!(chat.read("design/jobs/proto.html"), "<h1>Prototipo</h1>\n");

    let handoff_base = chat.r.folder.join("agent-radar");
    *chat.r.aether.handoff_store.lock().unwrap() = Some(edit::handoff::HandoffStore::new(handoff_base.clone()));
    chat.r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    chat.r.aether.enable_launch_selection();
    *chat.r.aether.launch_fixture.lock().unwrap() = Some(vec![
        crate::terminal::launch_models::Choice { id: "claude-opus-5-6".into(), efforts: None },
    ]);
    let dispatch = json!({ "say": "", "calls": [{ "tool": "dispatch_mission", "args": {
        "repo": chat.repo.repo, "program": "claude", "slug": "otra-tarea", "task": "Implementa otra mejora",
        "handoff": { "objective": "Implementa otra mejora", "context": "Trabajo separado del prototipo" }
    } }] }).to_string();
    *chat.r.seq.replies.lock().unwrap() = VecDeque::from([dispatch]);

    let proposed = chat.r.aether.say("lanza un agente para implementar otra mejora").unwrap().reply;
    let view = chat.r.aether.launch_selection().unwrap_or_else(|| panic!("expected picker: {proposed}"));
    assert!(!view.facts.asks, "interactive launch must not ask to revert earlier files: {:?}", view.facts);
    chat.r.aether.choose_launch_model(&view.id, "claude-opus-5-6").unwrap();
    let reply = chat.r.aether.launch_chosen(&view.id, &view.facts.danger, None).unwrap().reply;
    assert!(reply.starts_with("Hecho."), "{reply}");
    assert_eq!(chat.read("design/jobs/proto.html"), "<h1>Prototipo</h1>\n", "uncommitted prototype must survive agent launch");
    let entry = std::fs::read_dir(handoff_base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
    let md = std::fs::read_to_string(entry.path()).unwrap();
    assert!(!md.contains("design/jobs/proto.html") && !md.contains("## partial_diff"), "{md}");
}
