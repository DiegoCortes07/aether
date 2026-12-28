//! `/compilar`, `/equipos`, `/llevar` and `/ausencia` share one folder guard. A working root may be the project
//! itself; everything else outside the roots stays refused.
use super::*;
use crate::aether::dispatch::worktree_tests::temp_repo;
use std::path::Path;

const OUTSIDE: &str = "esa carpeta no está dentro de tus raíces de trabajo";
const NO_REPOSITORY: &str = "elige una carpeta de proyecto con un repositorio Git local";

/// Real Git and a journal on disk (Compute needs one), with `root` as the only working root.
fn engine(data: &Path, root: &Path) -> Rig {
    let r = early_exit_rig();
    let memory = Arc::new(Memory::open(&data.join("memory.db")).unwrap());
    memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    r.aether.assistant.set_memory(memory);
    r
}

fn run(r: &Rig, command: &str, folder: &Path, args: &str) -> Result<String, String> {
    r.aether.compute_command(command, &format!("@\"{}\" {args}", folder.display()), None)
}

#[test]
fn a_working_root_that_is_itself_the_repository_is_a_compute_project() {
    let t = temp_repo();
    let r = engine(&t.root.join("data"), &t.repo);
    let sub = t.repo.join("src");
    std::fs::create_dir(&sub).unwrap();

    let whole = run(&r, "equipos", &t.repo, "proyecto").unwrap();
    let id = whole.rsplit(' ').next().unwrap();
    assert!(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{whole}");
    // The identifier belongs to the repository: a folder inside the root still works and gives the same one.
    assert_eq!(run(&r, "equipos", &sub, "proyecto").unwrap(), whole);
    let selected = t.repo.to_string_lossy();
    assert_eq!(r.aether.compute_command("equipos", "proyecto", Some(&selected)).unwrap(), whole);

    run(&r, "compilar", &t.repo, "lista").unwrap();
    run(&r, "ausencia", &t.repo, "").unwrap();
    // No such run: the refusal comes from the history, past the folder guard.
    assert_ne!(run(&r, "llevar", &t.repo, "ver 00000000").unwrap_err(), OUTSIDE);
}

#[test]
fn compute_still_refuses_folders_outside_the_roots_and_roots_without_a_repository() {
    let t = temp_repo();
    // Siblings that share the start of the root's name; the second one differs only in a space `trim` removes.
    let siblings = [t.root.join("proj-otro"), t.root.join("proj\u{a0}")];
    for sibling in &siblings { std::fs::create_dir(sibling).unwrap(); }
    let r = engine(&t.root.join("data"), &t.repo);
    let [other, spaced] = siblings;
    // Also the folder that holds the root, a missing folder and a file.
    for folder in [t.root.clone(), other, spaced, t.repo.join("no-existe"), t.repo.join("README.md")] {
        assert_eq!(run(&r, "equipos", &folder, "proyecto").unwrap_err(), OUTSIDE, "{}", folder.display());
    }
    // A root that only groups projects is not one.
    let r = engine(&t.root.join("data2"), &t.root);
    assert_eq!(run(&r, "equipos", &t.root, "proyecto").unwrap_err(), NO_REPOSITORY);
    assert!(run(&r, "equipos", &t.repo, "proyecto").is_ok(), "a project inside a root works as before");
}
