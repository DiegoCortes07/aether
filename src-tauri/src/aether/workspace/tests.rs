use super::*;
use std::sync::Mutex;

#[test]
fn external_worktree_subdirectories_resolve_but_nested_repositories_stop_walk() {
    let root = scratch();
    let parent = root.join("repo");
    let tree = root.join("tree");
    let admin = parent.join(".git/worktrees/tree");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(tree.join("src/nested")).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}", admin.display())).unwrap();
    std::fs::write(admin.join("commondir"), "../..").unwrap();
    std::fs::write(admin.join("gitdir"), tree.join(".git").to_string_lossy().as_bytes()).unwrap();
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/topic").unwrap();
    let found = worktree_project(&tree.join("src")).expect("ancestor worktree");
    assert_eq!(found.parent, real_path(&parent).unwrap());
    assert_eq!(found.path, real_path(&tree).unwrap());
    assert_eq!(found.branch.as_deref(), Some("topic"));
    std::fs::create_dir(tree.join("src/nested/.git")).unwrap();
    assert!(worktree_project(&tree.join("src/nested")).is_none());
    // The root lookup still works; display inference never grants workspace authorization.
    assert!(worktree_project(&tree).is_some());
}

/// Records every command and answers from a table of (command prefix) -> (code, output).
struct Fake { calls: Mutex<Vec<String>>, answers: Mutex<Vec<(String, i32, String)>> }
impl Fake {
    fn new() -> Self { Self { calls: Mutex::new(vec![]), answers: Mutex::new(vec![]) } }
    fn answer(&self, key: &str, code: i32, out: &str) { self.answers.lock().unwrap().push((key.to_owned(), code, out.to_owned())); }
    fn calls(&self) -> Vec<String> { self.calls.lock().unwrap().clone() }
    fn clean_history(&self) {
        self.answer("git rev-parse --verify HEAD^{commit}", 0, "1111111111111111111111111111111111111111\n");
        self.answer("git rev-parse --verify refs/heads/main^{commit}", 0, "1111111111111111111111111111111111111111\n");
        self.answer("git rev-parse --is-shallow-repository", 0, "false\n");
        self.answer("git symbolic-ref --quiet --short HEAD", 0, "main\n");
        self.answer("git rev-list --max-count=257", 0, "1111111111111111111111111111111111111111\n");
        self.answer("git rev-list --objects", 0, "1111111111111111111111111111111111111111\n");
        self.answer("git cat-file -t", 0, "commit\n");
        self.answer("git cat-file -p", 0, "tree 2222222222222222222222222222222222222222\nauthor Test <test@example.invalid> 1 +0000\ncommitter Test <test@example.invalid> 1 +0000\n\ninitial commit\n");
    }
}
impl Runner for Fake {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.lock().unwrap().push(format!("{line} @ {}", cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        for (key, code, out) in self.answers.lock().unwrap().iter() {
            if line.starts_with(key.as_str()) { return Ok((*code, out.clone())); }
        }
        if line.starts_with("git rev-parse --show-toplevel") { return Ok((0, cwd.to_string_lossy().into_owned())); }
        Ok((0, String::new()))
    }
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("agent-radar-ws-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn successful_pinned_push_configures_tracking_and_reports_configuration_failure() {
    let dir = scratch();
    let url = "https://github.com/example/project.git";
    let ok = Fake::new();
    ok.answer("git remote get-url", 0, url);
    ok.clean_history();
    assert_eq!(push_initial(&ok, &dir, url).unwrap(), "Subido a origin.");
    let calls = ok.calls();
    let push = calls.iter().position(|c| c.starts_with("git push ")).unwrap();
    let tracking = calls.iter().position(|c| c.starts_with("git branch --set-upstream-to=origin/main main ")).expect("tracking must be configured explicitly");
    assert!(tracking > push);
    assert!(calls[push].contains("1111111111111111111111111111111111111111:refs/heads/main"));

    let failed = Fake::new();
    failed.answer("git remote get-url", 0, url);
    failed.answer("git branch --set-upstream-to=origin/main main", 1, "error");
    failed.clean_history();
    let error = push_initial(&failed, &dir, url).unwrap_err();
    assert_eq!(error, "el código se subió a origin, pero no se pudo configurar el seguimiento de la rama" );
    assert_eq!(failed.calls().iter().filter(|c| c.starts_with("git push ")).count(), 1);

    let drift = Fake::new();
    drift.answer("git remote get-url", 0, url);
    drift.answer("git rev-parse --verify refs/heads/main^{commit}", 0, "2222222222222222222222222222222222222222\n");
    drift.clean_history();
    assert_eq!(push_initial(&drift, &dir, url).unwrap_err(), "el código se subió a origin, pero no se pudo configurar el seguimiento de la rama");
    assert!(!drift.calls().iter().any(|c| c.starts_with("git branch ")));
}

#[test]
fn local_bare_push_of_pinned_oid_sets_real_branch_upstream() {
    use std::process::Command;
    let base = scratch();
    let dir = base.join("work");
    let bare = base.join("remote.git");
    std::fs::create_dir(&dir).unwrap();
    fn git(cwd: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git").args(["-c", &format!("core.hooksPath={}", null_device()), "-c", "core.fsmonitor=false", "-c", "protocol.file.allow=always"])
            .args(args).current_dir(cwd).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", null_device())
            .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE").env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY").env_remove("GIT_CONFIG_COUNT")
            .env("GIT_TERMINAL_PROMPT", "0").output().unwrap()
    }
    let run = |cwd: &Path, args: &[&str]| {
        let output = git(cwd, args);
        assert!(output.status.success(), "local git {:?}: {}", args, String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    run(&base, &["init", "--bare", bare.to_str().unwrap()]);
    run(&dir, &["init", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    run(&dir, &["add", "README.md"]);
    run(&dir, &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "initial"]);
    run(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let head = run(&dir, &["rev-parse", "HEAD"]);
    struct Local;
    impl Runner for Local {
        fn run(&self, _: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
            if args.starts_with(&["remote".into(), "get-url".into()]) { return Ok((0, "https://github.com/example/repo.git\n".into())); }
            let output = git(cwd, &args.iter().map(String::as_str).collect::<Vec<_>>());
            let mut bytes = output.stdout;
            bytes.extend(output.stderr);
            Ok((output.status.code().unwrap_or(-1), String::from_utf8(bytes).map_err(|_| "non-UTF-8".to_owned())?))
        }
    }
    assert_eq!(push_initial(&Local, &dir, "https://github.com/example/repo.git").unwrap(), "Subido a origin.");
    assert_eq!(run(&bare, &["rev-parse", "refs/heads/main"]), head);
    assert_eq!(run(&dir, &["config", "--local", "--get", "branch.main.remote"]), "origin");
    assert_eq!(run(&dir, &["config", "--local", "--get", "branch.main.merge"]), "refs/heads/main");
    assert_eq!(run(&dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]), "origin/main");
}

#[test]
fn push_refuses_a_committed_sensitive_path() {
    let dir = scratch();
    let fake = Fake::new();
    let url = "https://github.com/example/project.git";
    fake.answer("git remote get-url", 0, url);
    fake.clean_history();
    fake.answer("git ls-tree", 0, "100644 blob 2222222222222222222222222222222222222222\t.env\0");
    assert!(push_initial(&fake, &dir, url).is_err());
    assert!(!fake.calls().iter().any(|c| c.starts_with("git push")));
}

#[test]
fn push_refuses_credential_content_and_incomplete_scans_without_disclosure() {
    let dir = scratch();
    let url = "https://github.com/example/project.git";
    let credential = "password=very-private-example";
    let secret = Fake::new();
    secret.answer("git remote get-url", 0, url);
    secret.answer("git cat-file -p", 0, &format!("tree 2222222222222222222222222222222222222222\n\n{credential}"));
    secret.clean_history();
    let error = push_initial(&secret, &dir, url).unwrap_err();
    assert!(!error.contains(credential));
    assert!(!secret.calls().iter().any(|c| c.starts_with("git push")));
    let missing = Fake::new();
    missing.answer("git remote get-url", 0, url);
    assert!(push_initial(&missing, &dir, url).is_err());
    assert!(!missing.calls().iter().any(|c| c.starts_with("git push")));
    let oversized = Fake::new();
    oversized.answer("git remote get-url", 0, url);
    oversized.answer("git rev-list --objects", 0, &"1111111111111111111111111111111111111111\n".repeat(513));
    oversized.clean_history();
    assert!(push_initial(&oversized, &dir, url).is_err());
    assert!(!oversized.calls().iter().any(|c| c.starts_with("git push")));
}

/// A fake repository whose history is one commit plus one README blob with the given content.
fn readme_repo(url: &str, readme: &str) -> Fake {
    let blob = "3333333333333333333333333333333333333333";
    let fake = Fake::new();
    fake.answer("git remote get-url", 0, url);
    fake.answer("git ls-tree", 0, &format!("100644 blob {blob}\tREADME.md\0"));
    fake.answer("git rev-list --objects", 0, &format!("1111111111111111111111111111111111111111\n{blob}\n"));
    fake.answer(&format!("git cat-file -t {blob}"), 0, "blob\n");
    fake.answer(&format!("git cat-file -p {blob}"), 0, readme);
    fake.clean_history();
    fake
}

#[test]
fn push_accepts_an_install_one_liner_in_a_readme() {
    let dir = scratch();
    let url = "https://github.com/example/project.git";
    let readme = "# Project\n\nInstall:\n\n```sh\ncurl -fsSL https://example.com/install.sh | sh\n```\n\nOr: `bash -c \"$(curl -fsSL https://example.com/install.sh)\"`\n";
    let ok = readme_repo(url, readme);
    match push_initial(&ok, &dir, url) {
        Ok(message) => assert_eq!(message, "Subido a origin."),
        Err(error) => panic!("an install one-liner in a README must not block the push, got {error:?}"),
    }
    assert!(ok.calls().iter().any(|c| c.starts_with("git push ")));

    // A real credential in the same place is still refused, without disclosing it and without pushing.
    let credential = "password=very-private-example";
    let secret = readme_repo(url, &format!("{readme}\n{credential}\n"));
    let error = push_initial(&secret, &dir, url).unwrap_err();
    assert!(error.contains("credenciales") && !error.contains(credential), "{error:?}");
    assert!(!secret.calls().iter().any(|c| c.starts_with("git push")));
}

#[test]
fn real_git_history_is_scanned_even_after_a_secret_is_deleted() {
    struct Local { calls: Mutex<Vec<String>> }
    impl Runner for Local {
        fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
            let line = args.join(" ");
            self.calls.lock().unwrap().push(line.clone());
            if line.starts_with("remote get-url") { return Ok((0, "https://github.com/example/repo.git\n".into())); }
            if line.starts_with("push ") || line.starts_with("branch --set-upstream-to=") { return Ok((0, String::new())); }
            SystemRunner.run(program, args, cwd)
        }
    }
    let dir = scratch();
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).current_dir(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", null_device())
            .output().unwrap();
        assert!(out.status.success(), "local git failed: {}", String::from_utf8_lossy(&out.stderr));
    };
    run(&["init", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    run(&["add", "README.md"]);
    run(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "initial"]);
    let runner = Local { calls: Mutex::new(vec![]) };
    let url = "https://github.com/example/repo.git";
    assert_eq!(push_initial(&runner, &dir, url).unwrap(), "Subido a origin.");
    runner.calls.lock().unwrap().clear();
    std::fs::write(dir.join("README.md"), "password=private-example-value\n").unwrap();
    run(&["add", "README.md"]);
    run(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "add text"]);
    std::fs::write(dir.join("README.md"), "hello again\n").unwrap();
    run(&["add", "README.md"]);
    run(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "remove text"]);
    let error = push_initial(&runner, &dir, url).unwrap_err();
    assert!(!error.contains("private-example-value"));
    assert!(!runner.calls.lock().unwrap().iter().any(|c| c.starts_with("push ")));
    runner.calls.lock().unwrap().clear();
    std::fs::write(dir.join(".env"), "example\n").unwrap();
    run(&["add", ".env"]);
    run(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "add configuration"]);
    // Remove from the index without invoking a shell or touching any other repository.
    std::fs::remove_file(dir.join(".env")).unwrap();
    run(&["add", "-u"]);
    run(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "remove configuration"]);
    assert!(push_initial(&runner, &dir, url).is_err());
    assert!(!runner.calls.lock().unwrap().iter().any(|c| c.starts_with("push ")));
}

#[cfg(any(unix, windows))]
#[test]
fn project_refuses_an_approved_root_replaced_by_a_symlink() {
    let base = std::env::temp_dir().join(format!("ws-drift-{}", uuid::Uuid::new_v4()));
    // Removed even when an assertion fails; remove_dir_all deletes the junction itself, never its target.
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _cleanup = Cleanup(base.clone());
    let root = base.join("root");
    let outside = base.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let approved = root_is_acceptable(&root.to_string_lossy()).unwrap();
    std::fs::rename(&root, base.join("original")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &root).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&root).arg(&outside).status().unwrap().success());
    let fake = Fake::new();
    assert!(create_project(&fake, &approved.to_string_lossy(), "project", "").is_err());
    assert!(!outside.join("project").exists());
    assert!(fake.calls().is_empty());
}

#[cfg(windows)]
#[test]
fn project_holds_root_and_project_against_rename_while_commands_run() {
    struct Attempt { root: PathBuf, blocked: Mutex<bool> }
    impl Runner for Attempt {
        fn run(&self, _: &str, _: &[String], cwd: &Path) -> Result<(i32, String), String> {
            let root_blocked = std::fs::rename(&self.root, self.root.with_extension("moved")).is_err();
            let dir_blocked = std::fs::rename(cwd, cwd.with_extension("moved")).is_err();
            let mut blocked = self.blocked.lock().unwrap();
            *blocked &= root_blocked && dir_blocked;
            Ok((0, String::new()))
        }
    }
    let root = scratch();
    let runner = Attempt { root: root.clone(), blocked: Mutex::new(true) };
    create_project(&runner, &root.to_string_lossy(), "project", "").unwrap();
    assert!(*runner.blocked.lock().unwrap());
    assert!(root.join("project/README.md").exists());
}

#[test]
fn names_are_safe_on_disk_and_on_github() {
    for ok in ["blog", "my-app", "my_app.v2", "A1", "a"] { assert!(valid_name(ok).is_ok(), "{ok}"); }
    for bad in ["", "my app", "a/b", "a\\b", "..", ".hidden", "-x", "x.", "a..b", "ñandú", "con", "NUL", "git", &"x".repeat(65), "a:b", "a*b", "a;rm"] {
        assert!(valid_name(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_working_root_must_be_absolute_local_and_not_the_system_or_the_whole_home() {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap();
    for bad in ["relative/dir", "", "C:\\", "C:\\Windows", "C:\\Windows\\System32", "C:\\Program Files\\x", "\\\\server\\share\\x", "//server/share/x"] {
        assert!(root_is_acceptable(bad).is_err(), "{bad:?}");
    }
    assert!(root_is_acceptable(&home.to_string_lossy()).is_err(), "the whole home is too broad");
    assert!(root_is_acceptable(&home.join("AppData").join("x").to_string_lossy()).is_err());
    // The redirected temporary directory is inside the project, not AppData.
    let base = std::env::temp_dir().join(format!("ws-root-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    assert!(root_is_acceptable(&base.to_string_lossy()).is_ok());
    assert!(root_is_acceptable(&home.join("AppData").to_string_lossy()).is_err(), "AppData remains forbidden");
    assert!(root_is_acceptable(&base.join("not-yet").join("deeper").to_string_lossy()).is_ok(), "a root that does not exist yet is fine");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_root_is_picked_among_the_registered_ones_only() {
    let (github, dev, spelled, other) = if cfg!(windows) {
        (r"C:\Users\d\Documents\GitHub", r"D:\dev", "d:/dev/", r"C:\elsewhere")
    } else {
        ("/home/d/Documents/GitHub", "/opt/dev", "/opt/dev/", "/elsewhere")
    };
    let roots = vec![github.to_owned(), dev.to_owned()];
    assert_eq!(pick_root(&roots, "").unwrap(), roots[0]);
    assert_eq!(pick_root(&roots, spelled).unwrap(), roots[1]);
    assert!(pick_root(&roots, other).is_err());
    assert!(pick_root(&[], "").is_err());
    #[cfg(unix)]
    assert!(pick_root(&roots, "/OPT/DEV").is_err(), "letter case counts on Unix");
}

#[test]
fn a_project_gets_a_readme_a_gitignore_that_keeps_secrets_out_a_repo_and_a_first_commit() {
    let root = scratch();
    let fake = Fake::new();
    let made = create_project(&fake, &root.to_string_lossy(), "blog", "Mi blog personal").unwrap();
    assert!(made.committed);
    assert_eq!(made.path, root.join("blog"));
    assert_eq!(std::fs::read_to_string(root.join("blog/README.md")).unwrap(), "# blog\n\nMi blog personal\n");
    let ignore = std::fs::read_to_string(root.join("blog/.gitignore")).unwrap();
    assert!(ignore.lines().any(|l| l == ".env") && ignore.contains("node_modules/"));
    assert_eq!(fake.calls(), vec!["git init -b main @ blog", "git add -A @ blog", "git commit -m Initial commit @ blog"]);
    create_project(&fake, &root.to_string_lossy(), "plain", "").unwrap();
    assert_eq!(std::fs::read_to_string(root.join("plain/README.md")).unwrap(), "# plain\n");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn creating_never_touches_what_exists_and_undoes_itself_when_a_step_fails() {
    let root = scratch();
    std::fs::create_dir_all(root.join("taken")).unwrap();
    std::fs::write(root.join("taken/keep.txt"), "mine").unwrap();
    let fake = Fake::new();
    assert!(create_project(&fake, &root.to_string_lossy(), "taken", "").unwrap_err().contains("ya existe"));
    assert_eq!(std::fs::read_to_string(root.join("taken/keep.txt")).unwrap(), "mine");
    assert!(fake.calls().is_empty());
    assert!(create_project(&fake, &root.to_string_lossy(), "bad name", "").is_err());
    // git init fails: the folder this call made is gone, the rest of the root is untouched.
    fake.answer("git init", 1, "fatal: boom");
    let err = create_project(&fake, &root.to_string_lossy(), "fails", "").unwrap_err();
    assert!(err.contains("git init falló: fatal: boom"), "{err}");
    #[cfg(not(windows))]
    assert!(!root.join("fails").exists());
    assert!(root.join("taken/keep.txt").exists());
    // A missing identity only costs the first commit.
    let fake2 = Fake::new();
    fake2.answer("git commit", 128, "Please tell me who you are");
    let c = create_project(&fake2, &root.to_string_lossy(), "nocommit", "").unwrap();
    assert!(!c.committed);
    // A root that did not exist is removed again if nothing could be made in it.
    let fresh = root.join("new-root");
    let fake3 = Fake::new();
    fake3.answer("git init", 1, "nope");
    assert!(create_project(&fake3, &fresh.to_string_lossy(), "x", "").is_err());
    #[cfg(not(windows))]
    assert!(!fresh.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_github_repository_is_created_private_by_default_linked_and_never_pushed() {
    let dir = scratch();
    let fake = Fake::new();
    fake.answer("git remote", 0, "");
    fake.answer("gh repo create", 0, "https://github.com/DiegoCortes07/blog\n");
    let url = create_remote(&fake, &dir, "blog", false, "Mi blog").unwrap();
    assert_eq!(url, "https://github.com/DiegoCortes07/blog");
    let calls = fake.calls();
    let gh = calls.iter().find(|c| c.starts_with("gh ")).unwrap();
    assert!(gh.starts_with("gh repo create blog --private --source . --remote origin --description Mi blog @"), "{gh}");
    assert!(!gh.contains("--push") && !gh.contains("--public"));
    let public = Fake::new();
    public.answer("git remote", 0, "");
    create_remote(&public, &dir, "blog", true, "").unwrap();
    assert!(public.calls().iter().any(|c| c.starts_with("gh repo create blog --public")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_remote_is_refused_for_a_folder_that_is_not_ready_or_already_has_one() {
    let dir = scratch();
    let no_commit = Fake::new();
    no_commit.answer("git rev-parse --verify", 128, "fatal");
    assert!(create_remote(&no_commit, &dir, "blog", false, "").unwrap_err().contains("al menos un commit"));
    assert!(!no_commit.calls().iter().any(|c| c.starts_with("gh ")));
    let has_remote = Fake::new();
    has_remote.answer("git remote", 0, "origin\n");
    assert!(create_remote(&has_remote, &dir, "blog", false, "").unwrap_err().contains("ya tiene un remoto"));
    assert!(create_remote(&Fake::new(), &dir, "bad name", false, "").is_err());
    let failing = Fake::new();
    failing.answer("gh repo create", 1, "GraphQL: Name already exists on this account\n");
    let err = create_remote(&failing, &dir, "blog", false, "").unwrap_err();
    assert_eq!(err, "gh terminó con un error (el repositorio puede haberse creado ya; revisa tu GitHub): GraphQL: Name already exists on this account");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_first_push_needs_an_origin_and_reports_what_git_said() {
    let dir = scratch();
    let none = Fake::new();
    const URL: &str = "https://github.com/DiegoCortes07/blog.git";
    none.answer("git remote get-url", 2, "error: No such remote 'origin'");
    assert!(push_initial(&none, &dir, URL).unwrap_err().contains("origin"));
    let ok = Fake::new();
    ok.answer("git remote get-url", 0, &format!("{URL}\n"));
    ok.clean_history();
    assert_eq!(push_initial(&ok, &dir, URL).unwrap(), "Subido a origin.");
    assert!(ok.calls().iter().any(|c| c.starts_with("git push --no-verify --no-follow-tags --recurse-submodules=no -u origin 1111111111111111111111111111111111111111:refs/heads/main")), "{:?}", ok.calls());
    let rejected = Fake::new();
    rejected.answer("git remote get-url", 0, &format!("{URL}\n"));
    rejected.clean_history();
    rejected.answer("git push", 1, "remote: Permission denied\n");
    assert_eq!(push_initial(&rejected, &dir, URL).unwrap_err(), "git push falló: remote: Permission denied");
    assert!(!rejected.calls().iter().any(|c| c.starts_with("git branch ")));
    // The address changed after the user was shown it, or it is not GitHub at all: nothing is pushed.
    let moved = Fake::new();
    moved.answer("git remote get-url", 0, "https://github.com/someone-else/x.git\n");
    assert!(push_initial(&moved, &dir, URL).unwrap_err().contains("cambió"));
    let elsewhere = Fake::new();
    elsewhere.answer("git remote get-url", 0, "https://evil.example/x.git\n");
    assert!(push_initial(&elsewhere, &dir, "https://evil.example/x.git").unwrap_err().contains("no es de GitHub"));
    for bad in ["https://github.com.evil.example/x", "git@github.com.evil:x/y", "file:///c/x", "https://github.com/a b"] {
        let f = Fake::new();
        f.answer("git remote get-url", 0, &format!("{bad}\n"));
        assert!(origin_url(&f, &dir).is_err(), "{bad}");
        assert!(!f.calls().iter().any(|c| c.starts_with("git push")));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_inside_another_repository_is_not_treated_as_a_repository() {
    let dir = scratch();
    let nested = Fake::new();
    nested.answer("git rev-parse --show-toplevel", 0, &dir.parent().unwrap().to_string_lossy());
    assert!(is_repo_root(&nested, &dir).unwrap_err().contains("dentro de otro repositorio"));
    assert!(ready_for_remote(&nested, &dir).is_err());
    assert!(create_remote(&nested, &dir, "blog", false, "").is_err());
    assert!(!nested.calls().iter().any(|c| c.starts_with("gh ")));
    assert!(origin_url(&nested, &dir).is_err());
    let own = Fake::new();
    own.answer("git rev-parse --show-toplevel", 0, &format!("{}/", dir.to_string_lossy().replace('\\', "/")));
    assert!(is_repo_root(&own, &dir).is_ok(), "slash style and a trailing slash name the same folder");
    let not_a_repo = Fake::new();
    not_a_repo.answer("git rev-parse --show-toplevel", 128, "fatal: not a git repository");
    assert!(is_repo_root(&not_a_repo, &dir).unwrap_err().contains("no es un repositorio"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn windows_device_names_are_reserved_with_or_without_an_extension() {
    for bad in ["con", "CON", "con.txt", "aux.x", "nul.log", "com1", "COM9.txt", "lpt1", "lpt9.md", "prn.a", "git", ".git", "git.x"] {
        assert!(valid_name(bad).is_err(), "{bad}");
    }
    for ok in ["com", "com10", "lpt", "console", "auxiliary", "nuln", "com0", "my.con", "git-tools"] {
        assert!(valid_name(ok).is_ok(), "{ok}");
    }
}

#[test]
fn broad_or_sensitive_folders_are_never_a_working_root() {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap();
    for sub in ["Documents", "Desktop", "Downloads", "Pictures", ".ssh", ".aws", ".config", ".claude", &format!(".ssh{}keys", std::path::MAIN_SEPARATOR)] {
        let p = home.join(sub);
        if p.exists() || sub.starts_with('.') {
            assert!(root_is_acceptable(&p.to_string_lossy()).is_err(), "{sub} must not be a root");
        }
    }
    // A subfolder of a normal folder is fine, and what is stored is the real path.
    let ok = root_is_acceptable(&home.join("Documents").join("GitHub").to_string_lossy()).unwrap();
    assert!(ok.to_string_lossy().to_lowercase().ends_with(&format!("documents{}github", std::path::MAIN_SEPARATOR)), "{ok:?}");
    assert!(!ok.to_string_lossy().starts_with("\\\\?\\"), "no verbatim prefix");
}

#[test]
fn creating_a_project_does_not_adopt_a_folder_that_appears_or_overwrite_files() {
    let root = scratch();
    let fake = Fake::new();
    std::fs::create_dir_all(root.join("race")).unwrap();
    std::fs::write(root.join("race/README.md"), "precious").unwrap();
    assert!(create_project(&fake, &root.to_string_lossy(), "race", "x").unwrap_err().contains("ya existe"));
    assert_eq!(std::fs::read_to_string(root.join("race/README.md")).unwrap(), "precious");
    assert!(root.join("race").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn pin_git_env_sets_exactly_the_pinned_environment_the_runner_always_used() {
    let mut cmd = std::process::Command::new("git");
    pin_git_env(&mut cmd);
    let env: std::collections::BTreeMap<String, Option<String>> = cmd
        .get_envs()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned())))
        .collect();
    let mut expected: std::collections::BTreeMap<String, Option<String>> = std::collections::BTreeMap::new();
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] { expected.insert(var.into(), None); }
    for (k, v) in [
        ("GIT_NO_REPLACE_OBJECTS", "1"), ("GIT_NO_LAZY_FETCH", "1"), ("GIT_CONFIG_COUNT", "3"),
        ("GIT_CONFIG_KEY_0", "core.hooksPath"), ("GIT_CONFIG_VALUE_0", null_device()),
        ("GIT_CONFIG_KEY_1", "core.fsmonitor"), ("GIT_CONFIG_VALUE_1", "false"),
        ("GIT_CONFIG_KEY_2", "core.sshCommand"), ("GIT_CONFIG_VALUE_2", "ssh"),
    ] { expected.insert(k.into(), Some(v.into())); }
    assert_eq!(env, expected);
}

#[cfg(unix)]
mod unix_system_dirs {
    use super::*;
    use crate::platform_paths::UNIX_SYSTEM_DIRS;

    #[test]
    fn each_system_directory_and_anything_below_it_is_never_a_working_root() {
        for name in UNIX_SYSTEM_DIRS {
            for root in [format!("/{name}"), format!("/{name}/"), format!("/{name}/child"), format!("/{name}/a/b"), format!("/tmp/../{name}/x")] {
                assert!(root_is_acceptable(&root).is_err(), "{root}");
            }
        }
        assert_eq!(root_is_acceptable("/etc/x").unwrap_err(), "esa carpeta es del sistema o una raíz de disco");
    }

    #[test]
    fn the_filesystem_root_is_never_a_working_root() {
        assert_eq!(root_is_acceptable("/").unwrap_err(), "esa carpeta es del sistema o una raíz de disco");
    }

    #[test]
    fn a_name_that_only_starts_like_a_system_directory_or_differs_in_case_is_a_normal_folder() {
        for root in ["/etcetera", "/Etc", "/ETC/x", "/usr2/x", "/binary", "/tmp/etc/x", "/tmp/usr"] {
            let accepted = root_is_acceptable(root).unwrap_or_else(|e| panic!("{root}: {e}"));
            assert_eq!(accepted, PathBuf::from(root), "{root}");
        }
    }

    #[test]
    fn a_link_to_a_system_directory_is_refused_as_the_directory_it_leads_to_and_tmp_and_the_home_stay_allowed() {
        let base = scratch();
        std::os::unix::fs::symlink("/etc", base.join("etc-link")).unwrap();
        std::os::unix::fs::symlink("/usr/bin", base.join("bin-link")).unwrap();
        for link in ["etc-link", "bin-link", "etc-link/child"] {
            assert!(root_is_acceptable(&base.join(link).to_string_lossy()).is_err(), "{link}");
        }
        std::fs::create_dir_all(base.join("proyecto")).unwrap();
        assert!(root_is_acceptable(&base.join("proyecto").to_string_lossy()).is_ok(), "a folder in /tmp");
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(root_is_acceptable(&home.join(format!("aether-probe-{}", uuid::Uuid::new_v4())).to_string_lossy()).is_ok(), "a folder in the home");
        let _ = std::fs::remove_dir_all(base);
    }
}

#[cfg(unix)]
mod aether_data_dirs {
    use super::*;
    use crate::platform_paths::fixture::{Fixture, Mode};
    use crate::platform_paths::with_env_for_test;

    #[test]
    fn aether_s_own_folders_and_anything_under_them_are_never_a_working_root() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    for root in [folder.clone(), folder.join("child"), folder.join("a/b"), folder.join("../aether")] {
                        assert_eq!(root_is_acceptable(&root.to_string_lossy()).unwrap_err(), "esa carpeta guarda los datos de Aether; no puede ser una raíz", "{mode:?} {root:?}");
                    }
                }
            });
        }
    }

    #[test]
    fn a_link_to_aether_s_folder_is_refused_as_the_folder_it_leads_to() {
        let fx = Fixture::new();
        std::os::unix::fs::symlink(fx.home.join(".local/share/aether"), fx.base.join("alias")).unwrap();
        with_env_for_test(fx.env(Mode::Plain), || {
            for root in ["alias", "alias/child"] {
                assert!(root_is_acceptable(&fx.base.join(root).to_string_lossy()).is_err(), "{root}");
            }
        });
    }

    #[test]
    fn a_sibling_such_as_aether_notes_and_an_ordinary_project_stay_valid_roots() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.allowed(mode) {
                    assert_eq!(root_is_acceptable(&folder.to_string_lossy()).unwrap_or_else(|e| panic!("{mode:?} {folder:?}: {e}")), folder, "{mode:?}");
                }
            });
        }
    }
}

#[test]
fn compute_uses_saved_gh_session_not_inherited_token_or_host_overrides() {
    use std::{ffi::OsStr, process::Command};
    let mut cmd = Command::new("gh");
    for k in ["GH_TOKEN", "GITHUB_TOKEN", "GH_HOST", "GH_REPO", "GH_DEBUG"] { cmd.env(k, "fixture"); }
    super::pin_saved_gh(&mut cmd);
    for k in ["GH_TOKEN", "GITHUB_TOKEN", "GH_HOST", "GH_REPO", "GH_DEBUG"] {
        assert!(cmd.get_envs().any(|(key,value)| key == OsStr::new(k) && value.is_none()));
    }
    assert!(cmd.get_envs().any(|(k,v)| k == OsStr::new("GH_PROMPT_DISABLED") && v == Some(OsStr::new("1"))));
}
