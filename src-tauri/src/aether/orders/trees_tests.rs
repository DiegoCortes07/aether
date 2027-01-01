//! The Git of an order over real repositories.
use super::driver::{Landed, Merged, Snag};
use super::model::{Aim, Tip, Tree};
use super::stopped::Left;
use super::trees::{branches, carry, grow, head, land, left, main_checkout, merge, name, plant, strays};
use crate::aether::workspace::{Runner, SystemRunner};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Repo { root: PathBuf, repo: PathBuf }

impl Drop for Repo { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "core.autocrlf=false"]).args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn write(dir: &Path, file: &str, text: &str) { std::fs::write(dir.join(file), text).unwrap(); }

fn commit(dir: &Path, file: &str, text: &str) -> String {
    write(dir, file, text);
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "-m", &format!("change {file}")]);
    git(dir, &["rev-parse", "HEAD"])
}

impl Repo {
    fn new() -> Self {
        let root = crate::aether::workspace::real_path(&std::env::temp_dir()).unwrap().join(format!("aether-order-{}", uuid::Uuid::new_v4().simple()));
        let repo = root.join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        for (key, value) in [("user.name", "Ana"), ("user.email", "ana@example.com"), ("core.autocrlf", "false")] { git(&repo, &["config", key, value]); }
        commit(&repo, "a.txt", "one\n");
        git(&repo, &["branch", "develop"]);
        Self { root, repo }
    }

    /// A branch with a commit of its own, as an agent leaves it.
    fn agent(&self, name: &str, from: &str, file: &str, text: &str) -> Tip {
        let dir = self.root.join(name);
        git(&self.repo, &["worktree", "add", "-b", name, &dir.to_string_lossy(), from]);
        Tip { branch: name.into(), sha: commit(&dir, file, text) }
    }

    fn order(&self) -> Tree {
        let tree = plant(&SystemRunner, &self.repo, Some("develop"), "Tres mejoras", "ab12cd").unwrap();
        grow(&SystemRunner, &self.repo, &tree).unwrap();
        tree
    }

    fn tip(&self, branch: &str) -> String { git(&self.repo, &["rev-parse", branch]) }
}

fn clean(tree: &Tree) -> bool { git(Path::new(&tree.path), &["status", "--porcelain", "--untracked-files=all"]).is_empty() }

fn aim(repo: &Repo, tree: &Tree, branch: &str) -> Aim { Aim { branch: branch.into(), from: repo.tip(branch), to: head(&SystemRunner, tree).unwrap() } }

#[test]
fn an_order_has_a_branch_and_a_folder_of_its_own() {
    let repo = Repo::new();
    let tree = plant(&SystemRunner, &repo.repo, Some("develop"), "Tres mejoras", "ab12cd").unwrap();
    assert!(tree.branch == "aether/encargo-tres-mejoras-ab12cd" && tree.base == repo.tip("develop") && !Path::new(&tree.path).exists(), "{tree:?}");
    grow(&SystemRunner, &repo.repo, &tree).unwrap();
    grow(&SystemRunner, &repo.repo, &tree).unwrap();
    assert_eq!((head(&SystemRunner, &tree).unwrap(), clean(&tree)), (tree.base.clone(), true));
    // The same title again, with its folder there.
    let other = plant(&SystemRunner, &repo.repo, Some("develop"), "Tres mejoras", "ab12ce").unwrap();
    assert!(other.path != tree.path && other.branch != tree.branch, "{other:?}");
    assert!(name(&SystemRunner, &repo.repo, Some("nope"), "x", "ab12cf").unwrap_err().contains("no existe"));
}

#[test]
fn branches_are_joined_once_and_a_clash_leaves_the_folder_as_it_was() {
    let repo = Repo::new();
    let (one, two, three) = (repo.agent("one", "develop", "b.txt", "b\n"), repo.agent("two", "develop", "c.txt", "c\n"), repo.agent("three", "develop", "b.txt", "otra cosa\n"));
    let tree = repo.order();
    for tip in [&one, &two] { assert_eq!(merge(&SystemRunner, &tree, tip).unwrap(), Merged::Yes); }
    let joined = head(&SystemRunner, &tree).unwrap();
    assert_eq!(merge(&SystemRunner, &tree, &one).unwrap(), Merged::Yes);
    assert_eq!(head(&SystemRunner, &tree).unwrap(), joined, "what is there is not joined again");
    assert_eq!(merge(&SystemRunner, &tree, &three).unwrap(), Merged::Clash(vec!["b.txt".into()]));
    assert_eq!((head(&SystemRunner, &tree).unwrap(), clean(&tree)), (joined, true));
    assert!(git(&repo.repo, &["log", "-1", "--format=%s", &tree.branch]).contains("Merge branch 'two'"));
    assert_eq!(git(&repo.repo, &["status", "--porcelain"]), "", "the folder of the user is not touched");
}

#[test]
fn what_a_cut_left_half_done_is_undone_and_kept() {
    let repo = Repo::new();
    let (one, three) = (repo.agent("one", "develop", "b.txt", "b\n"), repo.agent("three", "develop", "b.txt", "otra cosa\n"));
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    let joined = head(&SystemRunner, &tree).unwrap();
    let path = Path::new(&tree.path);
    // The process died between the clash and its abort, with something else there.
    assert!(!Command::new("git").args(["merge", &three.sha]).current_dir(path).output().unwrap().status.success());
    write(path, "notes.txt", "a medias\n");
    grow(&SystemRunner, &repo.repo, &tree).unwrap();
    assert!(clean(&tree) && head(&SystemRunner, &tree).unwrap() == joined && !path.join("notes.txt").exists());
    let kept = git(&repo.repo, &["for-each-ref", "--format=%(refname)", "refs/aether/orders"]);
    assert_eq!(kept.lines().count(), 1, "{kept}");
    assert_eq!(git(&repo.repo, &["show", &format!("{kept}:notes.txt")]), "a medias");
    assert_eq!(merge(&SystemRunner, &tree, &three).unwrap(), Merged::Clash(vec!["b.txt".into()]), "and it can be tried again");
}

#[test]
fn a_lock_that_nobody_holds_is_taken_away_only_when_it_is_old() {
    let repo = Repo::new();
    let tree = repo.order();
    let lock = PathBuf::from(git(Path::new(&tree.path), &["rev-parse", "--path-format=absolute", "--git-path", "index.lock"]));
    std::fs::write(&lock, "").unwrap();
    assert!(matches!(grow(&SystemRunner, &repo.repo, &tree), Err(Snag::Busy(_))) && lock.exists());
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    std::fs::File::options().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    grow(&SystemRunner, &repo.repo, &tree).unwrap();
    assert!(!lock.exists());
}

#[test]
fn a_folder_that_somebody_removed_comes_back_with_its_commits() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    std::fs::remove_dir_all(&tree.path).unwrap();
    grow(&SystemRunner, &repo.repo, &tree).unwrap();
    assert!(Path::new(&tree.path).join("b.txt").exists() && head(&SystemRunner, &tree).unwrap() == one.sha);
}

#[test]
fn commits_that_the_target_lacks_are_counted() {
    let repo = Repo::new();
    let start = repo.tip("main");
    assert_eq!(strays(&SystemRunner, &repo.repo, "develop", std::slice::from_ref(&start)).unwrap(), 0);
    commit(&repo.repo, "b.txt", "b\n");
    let later = commit(&repo.repo, "c.txt", "c\n");
    assert_eq!(strays(&SystemRunner, &repo.repo, "develop", &[start, later]).unwrap(), 2);
    assert!(matches!(strays(&SystemRunner, &repo.repo, "gone", &["x".into()]), Err(Snag::Yours(_))));
}

#[test]
fn the_target_moves_with_its_folder_or_without_one() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    // Nobody has it open.
    let develop = aim(&repo, &tree, "develop");
    assert_eq!(land(&SystemRunner, &repo.repo, &develop).unwrap(), Landed::Yes);
    assert_eq!((repo.tip("develop"), land(&SystemRunner, &repo.repo, &develop).unwrap()), (develop.to.clone(), Landed::Yes), "and it is found moved");
    // The user has it open: their folder goes with it.
    assert_eq!(land(&SystemRunner, &repo.repo, &aim(&repo, &tree, "main")).unwrap(), Landed::Yes);
    assert!(repo.repo.join("b.txt").exists() && git(&repo.repo, &["status", "--porcelain"]).is_empty());
}

#[test]
fn a_target_that_went_on_is_not_overwritten() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    let main = aim(&repo, &tree, "main");
    let moved = commit(&repo.repo, "z.txt", "z\n");
    assert_eq!(land(&SystemRunner, &repo.repo, &main).unwrap(), Landed::Moved);
    assert_eq!(repo.tip("main"), moved);
}

#[test]
fn what_the_user_has_in_that_folder_is_theirs() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    let main = aim(&repo, &tree, "main");
    write(&repo.repo, "a.txt", "sin guardar\n");
    let Err(Snag::Yours(why)) = land(&SystemRunner, &repo.repo, &main) else { panic!("it moved a folder with changes") };
    assert!(why.contains("1 cambio(s) sin commitear"), "{why}");
    assert_eq!((repo.tip("main"), std::fs::read_to_string(repo.repo.join("a.txt")).unwrap()), (main.from.clone(), "sin guardar\n".to_owned()));
    git(&repo.repo, &["checkout", "a.txt"]);
    // A file of theirs that Git does not know, with the name of one that comes.
    write(&repo.repo, "b.txt", "mío\n");
    assert!(matches!(land(&SystemRunner, &repo.repo, &main), Err(Snag::Yours(_))));
    assert_eq!(std::fs::read_to_string(repo.repo.join("b.txt")).unwrap(), "mío\n");
    std::fs::remove_file(repo.repo.join("b.txt")).unwrap();
    assert_eq!(land(&SystemRunner, &repo.repo, &main).unwrap(), Landed::Yes);
}

/// The runner of the crate, used here only so that the trait is the real one.
/// What the chat offers as the place where an order ends: first the ones that people work on.
#[test]
fn the_branches_of_a_project_are_listed_by_who_uses_them() {
    let repo = Repo::new();
    git(&repo.repo, &["checkout", "-b", "zeta/mia"]);
    for name in ["aether/otra-1a2b3c", "alfa"] { git(&repo.repo, &["branch", name]); }
    assert_eq!(branches(&SystemRunner, &repo.repo).unwrap(), ["develop", "main", "zeta/mia", "alfa", "aether/otra-1a2b3c"]);
    let side = repo.root.join("side");
    git(&repo.repo, &["worktree", "add", "-b", "aether/lado-4d5e6f", &side.to_string_lossy()]);
    assert_eq!(main_checkout(&side), main_checkout(&repo.repo), "a folder of a branch is the same project");
    assert!(branches(&SystemRunner, &repo.root).is_err());
}

#[test]
fn git_runs_through_the_runner_of_the_crate() {
    let repo = Repo::new();
    assert_eq!(SystemRunner.run("git", &["rev-parse".into(), "--is-inside-work-tree".into()], &repo.repo).unwrap().0, 0);
}

fn read(dir: &Path, file: &str) -> Option<String> { std::fs::read_to_string(dir.join(file)).ok() }

#[test]
fn what_an_agent_left_is_read_from_its_folder() {
    let repo = Repo::new();
    let start = repo.tip("develop");
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = Tree { branch: "one".into(), path: repo.root.join("one").to_string_lossy().into_owned(), base: start.clone() };
    let whole = Left { base: start.clone(), head: one.sha.clone(), loose: vec![], halfway: false };
    assert_eq!(left(&SystemRunner, &tree, &start).unwrap(), whole);
    let dir = Path::new(&tree.path);
    write(dir, "a.txt", "changed\n");
    write(dir, "con espacios.txt", "new\n");
    let mut loose = left(&SystemRunner, &tree, &start).unwrap().loose;
    loose.sort();
    assert_eq!(loose, ["a.txt", "con espacios.txt"]);
    git(dir, &["reset", "--hard"]);
    git(dir, &["clean", "-fd"]);
    // A merge that stopped at a clash.
    commit(&repo.repo, "b.txt", "other\n");
    assert!(!Command::new("git").args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "merge", "main"]).current_dir(dir).output().unwrap().status.success());
    let stuck = left(&SystemRunner, &tree, &start).unwrap();
    assert!(stuck.halfway && stuck.loose == ["b.txt"], "{stuck:?}");
}

#[test]
fn whoever_goes_on_gets_what_was_not_committed_and_the_other_folder_is_not_touched() {
    let repo = Repo::new();
    commit(&repo.repo, "gone.txt", "bye\n");
    commit(&repo.repo, ".gitignore", "target/\n");
    repo.agent("one", "main", "b.txt", "b\n");
    let old = Tree { branch: "one".into(), path: repo.root.join("one").to_string_lossy().into_owned(), base: repo.tip("main") };
    let plan = name(&SystemRunner, &repo.repo, Some("one"), "sigue", "ab12cd").unwrap();
    crate::aether::dispatch::worktree::create(&SystemRunner, &plan).unwrap();
    let new = super::trees::tree_of(&plan);
    assert!(!carry(&SystemRunner, &old, &new).unwrap(), "there is nothing to bring");
    let (from, to) = (Path::new(&old.path), Path::new(&new.path));
    write(from, "a.txt", "half way\n");
    write(from, "staged.txt", "staged\n");
    git(from, &["add", "staged.txt"]);
    std::fs::create_dir_all(from.join("src/deep")).unwrap();
    write(from, "src/deep/new.rs", "fn new() {}\n");
    std::fs::create_dir_all(from.join("target")).unwrap();
    write(from, "target/big.bin", "ignored\n");
    std::fs::remove_file(from.join("gone.txt")).unwrap();
    let index = PathBuf::from(git(from, &["rev-parse", "--path-format=absolute", "--git-path", "index"]));
    let before = (git(from, &["status", "--porcelain", "--untracked-files=all"]), std::fs::read(&index).unwrap());
    assert!(carry(&SystemRunner, &old, &new).unwrap());
    assert_eq!((read(to, "a.txt").as_deref(), read(to, "staged.txt").as_deref(), read(to, "src/deep/new.rs").as_deref()), (Some("half way\n"), Some("staged\n"), Some("fn new() {}\n")));
    assert!(read(to, "gone.txt").is_none() && read(to, "target/big.bin").is_none());
    // Loose there, as it was here, and nothing else changed.
    assert_eq!(git(to, &["status", "--porcelain", "--untracked-files=all"]), " M a.txt\n D gone.txt\n?? src/deep/new.rs\n?? staged.txt".trim());
    assert_eq!(head(&SystemRunner, &new).unwrap(), repo.tip("one"));
    assert_eq!((git(from, &["status", "--porcelain", "--untracked-files=all"]), read(from, "a.txt").as_deref()), (before.0, Some("half way\n")));
}


/// A folder of packages that no `.gitignore` names has more files than what is read of any other command of Git.
#[test]
fn an_agent_that_left_thousands_of_loose_files_is_read_all_the_same() {
    let repo = Repo::new();
    let start = repo.tip("develop");
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = Tree { branch: "one".into(), path: repo.root.join("one").to_string_lossy().into_owned(), base: start.clone() };
    let packages = Path::new(&tree.path).join("paquetes");
    std::fs::create_dir(&packages).unwrap();
    for n in 0..2_000 { write(&packages, &format!("{n:0>30}"), ""); }
    let found = left(&SystemRunner, &tree, &start).unwrap();
    assert!(found.head == one.sha && !found.loose.is_empty());
}


#[test]
fn a_target_that_took_commits_during_the_check_keeps_them() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    // While that is checked, somebody else brings a commit to the branch where it ends, which nobody has open.
    let side = repo.root.join("side");
    git(&repo.repo, &["worktree", "add", &side.to_string_lossy(), "develop"]);
    let other = commit(&side, "c.txt", "c\n");
    git(&repo.repo, &["worktree", "remove", "--force", &side.to_string_lossy()]);
    // The end of the target is read once the checks passed, as the driver does.
    assert_eq!(land(&SystemRunner, &repo.repo, &aim(&repo, &tree, "develop")).unwrap(), Landed::Moved);
    assert_eq!(repo.tip("develop"), other);
}

#[test]
fn a_target_open_in_a_folder_that_took_commits_during_the_check_is_joined_again() {
    let repo = Repo::new();
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    // The user has `main` open, and commits there while that is checked.
    let mine = commit(&repo.repo, "d.txt", "d\n");
    assert_eq!(land(&SystemRunner, &repo.repo, &aim(&repo, &tree, "main")).unwrap(), Landed::Moved);
    assert_eq!(repo.tip("main"), mine);
}

/// The index of the open target can exceed the ordinary Git output limit even when clean.
#[test]
fn an_open_target_with_more_than_64_kib_of_tracked_names_can_land() {
    let repo = Repo::new();
    for n in 0..850 { write(&repo.repo, &format!("{n:080}"), "tracked\n"); }
    git(&repo.repo, &["add", "--all"]);
    git(&repo.repo, &["commit", "-m", "track long names"]);
    git(&repo.repo, &["switch", "develop"]);
    git(&repo.repo, &["merge", "--ff-only", "main"]);
    git(&repo.repo, &["switch", "main"]);
    let one = repo.agent("one", "develop", "b.txt", "b\n");
    let tree = repo.order();
    merge(&SystemRunner, &tree, &one).unwrap();
    let target = aim(&repo, &tree, "main");
    assert!(git(&repo.repo, &["ls-files", "-v", "-z"]).len() > 65_536);
    assert_eq!(land(&SystemRunner, &repo.repo, &target).unwrap(), Landed::Yes);
    assert_eq!(repo.tip("main"), target.to);
    assert_eq!(std::fs::read_to_string(repo.repo.join(format!("{:080}", 849))).unwrap(), "tracked\n");
    assert!(git(&repo.repo, &["status", "--porcelain"]).is_empty());
}
