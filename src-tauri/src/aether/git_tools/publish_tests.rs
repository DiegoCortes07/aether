//! publish_branches against real git: a repository whose `origin` is a local bare repository (shown to the code as a
//! GitHub address) and a scripted `gh` (odd/tasks/aether-self-sufficient.md S3).
use super::*;
use crate::aether::dispatch::worktree_tests::{git as sh, temp_repo, TempRepo};
use crate::aether::workspace::SystemRunner;
use std::sync::{Arc, Mutex};

pub(crate) const URL: &str = "https://github.com/test/proj.git";
pub(crate) const PR_URL: &str = "https://github.com/test/proj/pull/7";

/// Real git for everything except the address `origin` reports (so the GitHub check passes on a local bare remote),
/// and `gh` answered from a table (no table entry: `gh` is not installed). Remembers every command.
pub(crate) struct Hybrid { pub url: Mutex<String>, gh: Mutex<Vec<(String, i32, String)>>, calls: Mutex<Vec<String>> }
impl Hybrid {
    pub(crate) fn new() -> Arc<Self> { Arc::new(Self { url: Mutex::new(URL.into()), gh: Mutex::new(vec![]), calls: Mutex::new(vec![]) }) }
    /// The later answer for the same prefix wins.
    pub(crate) fn gh(&self, prefix: &str, code: i32, out: &str) { self.gh.lock().unwrap().push((prefix.into(), code, out.into())); }
    pub(crate) fn calls(&self) -> Vec<String> { self.calls.lock().unwrap().clone() }
    /// The usual GitHub: no PR open yet, and a new one gets PR_URL.
    pub(crate) fn github(&self) {
        self.gh("gh pr list", 0, "[]\n");
        self.gh("gh pr create", 0, &format!("Creating pull request for feat into main\n\n{PR_URL}\n"));
    }
}
impl Runner for Hybrid {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.lock().unwrap().push(line.clone());
        if program == "gh" {
            return self.gh.lock().unwrap().iter().rev().find(|(k, ..)| line.starts_with(k.as_str())).map(|(_, c, o)| (*c, o.clone()))
                .ok_or_else(|| "no se pudo ejecutar gh: ¿está instalado?".to_owned());
        }
        if line == "git remote get-url --push origin" { return Ok((0, format!("{}\n", self.url.lock().unwrap()))); }
        SystemRunner.run(program, args, cwd)
    }
}

/// `main` pushed to a local bare `origin` with its HEAD set; returns the repository and the bare remote.
pub(crate) fn published() -> (TempRepo, PathBuf) { publish_main(temp_repo()) }

/// The same under `base` (the folder guard refuses the system temp folder, which lives under AppData).
pub(crate) fn published_under(base: &Path) -> (TempRepo, PathBuf) {
    let root = base.join(format!("aether-publish-test-{}", uuid::Uuid::new_v4()));
    let repo = root.join("proj");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = TempRepo { root: workspace::real_path(&root).unwrap(), repo: workspace::real_path(&repo).unwrap() };
    sh(&repo.repo, &["init", "-q", "-b", "main"]);
    sh(&repo.repo, &["config", "user.name", "Aether Test"]);
    sh(&repo.repo, &["config", "user.email", "aether@example.invalid"]);
    sh(&repo.repo, &["config", "commit.gpgsign", "false"]);
    commit(&repo.repo, "README.md", "# proj\n");
    publish_main(repo)
}

fn publish_main(repo: TempRepo) -> (TempRepo, PathBuf) {
    let bare = repo.root.join("remote.git");
    sh(&repo.root, &["init", "-q", "--bare", "-b", "main", &bare.to_string_lossy()]);
    sh(&repo.repo, &["remote", "add", "origin", &bare.to_string_lossy()]);
    sh(&repo.repo, &["push", "-q", "-u", "origin", "main"]);
    sh(&repo.repo, &["remote", "set-head", "origin", "main"]);
    (repo, bare)
}

pub(crate) fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    sh(dir, &["add", "-A"]);
    sh(dir, &["commit", "-q", "-m", &format!("edit {file}")]);
}

/// A branch from `main` with `n` commits, back on `main` afterwards.
pub(crate) fn branch(dir: &Path, name: &str, n: usize) {
    sh(dir, &["checkout", "-q", "-b", name, "main"]);
    for i in 0..n { commit(dir, &format!("{}-{i}.txt", name.replace('/', "-")), &format!("{name} {i}\n")); }
    sh(dir, &["checkout", "-q", "main"]);
}

fn names(v: &[&str]) -> Vec<String> { v.iter().map(|s| (*s).to_owned()).collect() }
fn remote_tip(bare: &Path, name: &str) -> Option<String> {
    let out = std::process::Command::new("git").args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).current_dir(bare).output().unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[test]
fn new_branches_are_pushed_without_force_with_upstream_and_get_one_pr_each_in_one_report() {
    let (repo, bare) = published();
    let dir = &repo.repo;
    branch(dir, "feat/a", 1);
    branch(dir, "feat/b", 2);
    std::fs::write(dir.join("wip.txt"), "not committed\n").unwrap();
    let h = Hybrid::new();
    h.github();
    let p = plan(&*h, dir, &names(&["feat/a", "feat/b"]), "", true, "", "").unwrap();
    assert_eq!(p.base, "main");
    assert_eq!(p.checked, 3);
    assert!(p.danger().is_empty(), "feature branches into a PR need one yes, not the phrase");
    let summary = p.summary();
    for part in ["feat/a (1 commit(s) nuevo(s) y PR nueva a main)", "feat/b (2 commit(s) nuevo(s) y PR nueva a main)", "sin forzar", "sin ejecutar los hooks", URL, "No commiteo nada"] {
        assert!(summary.contains(part), "{part} missing from: {summary}");
    }
    assert!(remote_tip(&bare, "feat/a").is_none(), "nothing leaves before the yes");

    // Each part is told right before it is done: with how many pushes and PRs there were by then.
    let mut parts = Vec::new();
    let report = run_telling(&*h, &p, &mut |part| {
        let calls = h.calls();
        let made = |start: &str| calls.iter().filter(|c| c.starts_with(start)).count();
        parts.push((part.to_owned(), made("git push"), made("gh pr create")));
    }).unwrap();
    let told: Vec<_> = parts.iter().map(|(part, pushes, prs)| (part.as_str(), *pushes, *prs)).collect();
    assert_eq!(told, [
        ("Revisando los commits que salen", 0, 0),
        ("Subiendo feat/a · 1/2", 0, 0), ("Abriendo la PR de feat/a · 1/2", 1, 0),
        ("Subiendo feat/b · 2/2", 1, 1), ("Abriendo la PR de feat/b · 2/2", 2, 1),
    ]);
    assert!(report.contains("feat/a: subida (1 commit(s) nuevo(s))") && report.contains("feat/b: subida (2 commit(s) nuevo(s))"), "{report}");
    assert!(report.contains(&format!("feat/a: PR abierta a main: {PR_URL}")) && report.contains(&format!("feat/b: PR abierta a main: {PR_URL}")), "{report}");
    for name in ["feat/a", "feat/b"] {
        assert_eq!(remote_tip(&bare, name).as_deref(), Some(sh(dir, &["rev-parse", name]).as_str()));
        assert_eq!(sh(dir, &["rev-parse", "--abbrev-ref", &format!("{name}@{{u}}")]), format!("origin/{name}"));
    }
    let calls = h.calls();
    assert!(calls.iter().any(|c| c == "gh pr create --base main --head feat/a --fill"), "{calls:?}");
    assert!(!calls.iter().any(|c| c.starts_with("git push") && (c.contains("--force") || c.contains(" -f ") || c.contains(":refs/heads/main") || c.contains('+'))), "never forced: {calls:?}");
    assert!(sh(dir, &["status", "--porcelain"]).contains("?? wip.txt"), "uncommitted work stays uncommitted");
}

#[test]
fn a_push_straight_into_the_default_branch_needs_the_phrase_and_opens_no_pr() {
    let (repo, bare) = published();
    commit(&repo.repo, "main.txt", "on main\n");
    let h = Hybrid::new();
    h.github();
    let p = plan(&*h, &repo.repo, &names(&["main"]), "", true, "", "").unwrap();
    assert_eq!(p.danger(), vec!["sube commits directamente a «main», sin PR ni revisión".to_owned()]);
    assert!(p.summary().contains("main (1 commit(s) nuevo(s), sin PR)"), "{}", p.summary());
    let report = run(&*h, &p).unwrap();
    assert!(report.contains("main: subida"), "{report}");
    assert_eq!(remote_tip(&bare, "main").as_deref(), Some(sh(&repo.repo, &["rev-parse", "main"]).as_str()));
    assert!(!h.calls().iter().any(|c| c.starts_with("gh pr")), "no PR of main into main: {:?}", h.calls());
}

#[test]
fn a_branch_whose_remote_copy_has_other_commits_is_left_out_never_forced() {
    let (repo, bare) = published();
    let dir = &repo.repo;
    branch(dir, "feat/a", 1);
    sh(dir, &["push", "-q", "-u", "origin", "feat/a"]);
    let other = repo.root.join("other");
    sh(&repo.root, &["clone", "-q", "-b", "feat/a", &bare.to_string_lossy(), &other.to_string_lossy()]);
    sh(&other, &["config", "user.name", "Other"]);
    sh(&other, &["config", "user.email", "other@example.invalid"]);
    commit(&other, "theirs.txt", "theirs\n");
    sh(&other, &["push", "-q", "origin", "feat/a"]);
    let theirs = remote_tip(&bare, "feat/a").unwrap();
    sh(dir, &["fetch", "-q", "origin"]);
    sh(dir, &["checkout", "-q", "feat/a"]);
    commit(dir, "mine.txt", "mine\n");
    sh(dir, &["checkout", "-q", "main"]);
    branch(dir, "feat/b", 1);
    let h = Hybrid::new();
    h.github();
    let alone = plan(&*h, dir, &names(&["feat/a"]), "", true, "", "").unwrap_err();
    assert!(alone.starts_with("no hay nada que subir") && alone.contains("git pull --rebase"), "{alone}");
    let p = plan(&*h, dir, &names(&["feat/a", "feat/b"]), "", true, "", "").unwrap();
    assert!(p.summary().contains("feat/a (no se sube"), "{}", p.summary());
    let report = run(&*h, &p).unwrap();
    assert!(report.contains("feat/a: no la subí") && report.contains("feat/b: subida"), "{report}");
    assert_eq!(remote_tip(&bare, "feat/a"), Some(theirs), "their commit is still there: nothing was forced");
}

#[test]
fn credentials_and_sensitive_paths_never_leave_but_ordinary_code_does() {
    let (repo, bare) = published();
    let dir = &repo.repo;
    let h = Hybrid::new();
    h.github();
    // Built at run time so this file never carries a line the scan itself would flag.
    let token = format!("ghp{}{}", '_', "a1".repeat(18));
    let key = format!("-----BEGIN RSA {} KEY-----\nMIIabc\n", "PRIVATE");
    for (name, file, text) in [("s/env", ".env", "A=1\n".to_owned()), ("s/token", "config.rs", format!("const K: &str = \"{token}\";\n")), ("s/key", "notes.txt", key)] {
        sh(dir, &["checkout", "-q", "-b", name, "main"]);
        commit(dir, file, &text);
        sh(dir, &["checkout", "-q", "main"]);
        let why = plan(&*h, dir, &names(&[name]), "", true, "", "").unwrap_err();
        assert!(why.contains("credenciales o rutas sensibles"), "{name}: {why}");
    }
    sh(dir, &["checkout", "-q", "-b", "s/message", "main"]);
    std::fs::write(dir.join("m.txt"), "m\n").unwrap();
    sh(dir, &["add", "-A"]);
    sh(dir, &["commit", "-q", "-m", &format!("use {token}")]);
    sh(dir, &["checkout", "-q", "main"]);
    assert!(plan(&*h, dir, &names(&["s/message"]), "", true, "", "").unwrap_err().contains("credenciales"), "a token in a commit message");
    // What source code is full of: hashes, `token: String`, `password` as a word.
    let code = "struct Pending { token: String }\nconst HEAD: &str = \"05a3e0e4248fdd32987a2fe0637b54b2e8f8719a\";\nfn password_rules() {}\n";
    sh(dir, &["checkout", "-q", "-b", "feat/code", "main"]);
    commit(dir, "code.rs", code);
    sh(dir, &["checkout", "-q", "main"]);
    let p = plan(&*h, dir, &names(&["feat/code"]), "", true, "", "").unwrap();
    run(&*h, &p).unwrap();
    assert!(remote_tip(&bare, "feat/code").is_some());
    for name in ["s/env", "s/token", "s/key", "s/message"] { assert!(remote_tip(&bare, name).is_none(), "{name} never left"); }
}

#[test]
fn a_branch_already_pushed_with_its_pr_open_is_reported_and_one_without_pr_only_gets_its_pr() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    branch(dir, "feat/a", 1);
    sh(dir, &["push", "-q", "-u", "origin", "feat/a"]);
    let h = Hybrid::new();
    h.github();
    h.gh("gh pr list --head feat/a", 0, "[{\"url\":\"https://github.com/test/proj/pull/3\"}]\n");
    let why = plan(&*h, dir, &names(&["feat/a"]), "", true, "", "").unwrap_err();
    assert_eq!(why, "no hay nada que subir ni PRs que abrir: feat/a: ya está en origin y su PR está abierta (https://github.com/test/proj/pull/3)");
    let h = Hybrid::new();
    h.github();
    let p = plan(&*h, dir, &names(&["feat/a"]), "", true, "", "").unwrap();
    assert!(p.summary().contains("feat/a (ya está en origin; abro su PR a main)"), "{}", p.summary());
    let report = run(&*h, &p).unwrap();
    assert_eq!(report, format!("feat/a: PR abierta a main: {PR_URL}"));
    assert!(!h.calls().iter().any(|c| c.starts_with("git push")), "nothing to push");
}

#[test]
fn a_changed_origin_stops_everything() {
    let (repo, bare) = published();
    branch(&repo.repo, "feat/a", 1);
    let h = Hybrid::new();
    h.github();
    let p = plan(&*h, &repo.repo, &names(&["feat/a"]), "", true, "", "").unwrap();
    *h.url.lock().unwrap() = "https://github.com/someone-else/proj.git".into();
    assert_eq!(run(&*h, &p).unwrap_err(), "el remoto «origin» cambió desde que te lo mostré; no subí nada");
    assert!(remote_tip(&bare, "feat/a").is_none());
}

#[test]
fn without_gh_prs_are_refused_with_the_way_out_and_pr_false_still_pushes() {
    let (repo, bare) = published();
    branch(&repo.repo, "feat/a", 1);
    let h = Hybrid::new();
    let why = plan(&*h, &repo.repo, &names(&["feat/a"]), "", true, "", "").unwrap_err();
    assert!(why.contains("gh no está disponible") && why.contains("pr:false"), "{why}");
    let p = plan(&*h, &repo.repo, &names(&["feat/a"]), "", false, "", "").unwrap();
    assert!(p.summary().contains("feat/a (1 commit(s) nuevo(s), sin PR)"), "{}", p.summary());
    let report = run(&*h, &p).unwrap();
    assert!(report.contains("feat/a: subida") && !report.contains("PR"), "{report}");
    assert!(remote_tip(&bare, "feat/a").is_some());
}

#[test]
fn a_title_of_its_own_goes_to_the_one_pr_with_its_body() {
    let (repo, _bare) = published();
    branch(&repo.repo, "feat/a", 1);
    let h = Hybrid::new();
    h.github();
    let p = plan(&*h, &repo.repo, &names(&["feat/a"]), "", true, "Mi título", "Qué cambia").unwrap();
    run(&*h, &p).unwrap();
    assert!(h.calls().iter().any(|c| c == "gh pr create --base main --head feat/a --title Mi título --body Qué cambia"), "{:?}", h.calls());
}

#[test]
fn bad_requests_are_refused_before_anything_runs() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    branch(dir, "feat/a", 1);
    branch(dir, "feat/b", 1);
    let h = Hybrid::new();
    h.github();
    let refused = |list: &[&str], base: &str, title: &str| plan(&*h, dir, &names(list), base, true, title, "").unwrap_err();
    assert!(refused(&[], "", "").starts_with("falta «branches»"));
    assert!(refused(&["-x"], "", "").contains("no es un nombre de rama válido"));
    assert!(refused(&["a:b"], "", "").contains("no es un nombre de rama válido"));
    assert!(refused(&["nope"], "", "").contains("no hay una rama local «nope»"));
    let many: Vec<String> = (0..11).map(|i| format!("b{i}")).collect();
    assert!(plan(&*h, dir, &many, "", true, "", "").unwrap_err().contains("demasiadas ramas"));
    assert!(refused(&["feat/a", "feat/b"], "", "Un título").contains("un título propio solo vale para una rama"));
    assert!(refused(&["feat/a"], "develop", "").contains("«develop» no está en origin"));
    *h.url.lock().unwrap() = "C:/somewhere/remote.git".into();
    assert!(refused(&["feat/a"], "", "").contains("no es de GitHub"));
    assert!(!h.calls().iter().any(|c| c.starts_with("git push") || c.starts_with("gh pr create")));
}

// ---- regressions from the independent verification (odd/tasks/aether-self-sufficient.md L9) ----

#[test]
fn the_default_branch_needs_the_phrase_whatever_base_says() {
    let (repo, bare) = published();
    commit(&repo.repo, "main.txt", "on main\n");
    sh(&repo.repo, &["push", "-q", "origin", "main:develop"]);
    commit(&repo.repo, "main2.txt", "more on main\n");
    let h = Hybrid::new();
    h.github();
    for (base, pr) in [("zzz", false), ("develop", true)] {
        let p = plan(&*h, &repo.repo, &names(&["main"]), base, pr, "", "").unwrap();
        assert_eq!(p.danger(), vec!["sube commits directamente a «main», sin PR ni revisión".to_owned()], "base {base}");
    }
    assert!(remote_tip(&bare, "main").is_some_and(|tip| tip != sh(&repo.repo, &["rev-parse", "main"])), "nothing pushed by planning");
}

/// The scan follows what origin really has (`git ls-remote`), not the local origin/* refs: a repointed origin that lacks
/// the history gets the whole history scanned, at plan time and again right before pushing.
#[test]
fn commits_the_destination_lacks_are_scanned_even_when_local_remote_refs_say_otherwise() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    let token = format!("ghp{}{}", '_', "z9".repeat(18));
    commit(dir, "config.rs", &format!("const K: &str = \"{token}\";\n"));
    sh(dir, &["push", "-q", "origin", "main"]);
    branch(dir, "feat/clean", 1);
    let empty = repo.root.join("empty.git");
    sh(&repo.root, &["init", "-q", "--bare", "-b", "main", &empty.to_string_lossy()]);
    let h = Hybrid::new();
    h.github();
    // Planned against the real origin: only the clean commit leaves.
    let p = plan(&*h, dir, &names(&["feat/clean"]), "", true, "", "").unwrap();
    assert_eq!(p.checked, 1);
    // origin repointed to an empty repository between the question and the yes: the push would carry the token commit.
    sh(dir, &["remote", "set-url", "origin", &empty.to_string_lossy()]);
    let why = run(&*h, &p).unwrap_err();
    assert!(why.contains("credenciales"), "{why}");
    assert!(remote_tip(&empty, "feat/clean").is_none(), "nothing reached the new origin");
    // Planned against the empty origin from the start: refused before asking.
    let why = plan(&*h, dir, &names(&["feat/clean"]), "", false, "", "").unwrap_err();
    assert!(why.contains("credenciales"), "{why}");
}

#[test]
fn an_origin_that_pushes_to_several_addresses_is_refused() {
    let (repo, bare) = published();
    branch(&repo.repo, "feat/a", 1);
    let second = repo.root.join("second.git");
    sh(&repo.root, &["init", "-q", "--bare", "-b", "main", &second.to_string_lossy()]);
    sh(&repo.repo, &["remote", "set-url", "--add", "--push", "origin", &bare.to_string_lossy()]);
    sh(&repo.repo, &["remote", "set-url", "--add", "--push", "origin", &second.to_string_lossy()]);
    let h = Hybrid::new();
    h.github();
    assert!(plan(&*h, &repo.repo, &names(&["feat/a"]), "", true, "", "").unwrap_err().contains("varias direcciones"));
}

#[test]
fn more_credential_formats_are_caught_and_templates_are_not() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    let h = Hybrid::new();
    h.github();
    let pgp = format!("-----BEGIN PGP {} KEY BLOCK-----\n", "PRIVATE");
    let url = format!("postgres://admin:{}@db.example.com/app\n", "s3cretpw");
    let npm = format!("//registry.npmjs.org/:_authToken=npm{}{}\n", '_', "A1b2".repeat(9));
    for (name, text) in [("s/pgp", pgp), ("s/url", url), ("s/npm", npm)] {
        sh(dir, &["checkout", "-q", "-b", name, "main"]);
        commit(dir, "leak.txt", &text);
        sh(dir, &["checkout", "-q", "main"]);
        assert!(plan(&*h, dir, &names(&[name]), "", true, "", "").unwrap_err().contains("credenciales"), "{name}");
    }
    sh(dir, &["checkout", "-q", "-b", "feat/template", "main"]);
    commit(dir, "t.rs", "let u = format!(\"https://x-access-token:{}@github.com/o/r.git\", t);\nlet v = \"https://user:$PASS@host\";\n");
    sh(dir, &["checkout", "-q", "main"]);
    assert!(plan(&*h, dir, &names(&["feat/template"]), "", true, "", "").is_ok(), "a URL template is not a credential");
}
