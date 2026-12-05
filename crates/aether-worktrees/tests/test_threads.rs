use std::{env, ffi::OsString, fs, path::PathBuf, process::Command, time::{SystemTime, UNIX_EPOCH}};

use aether_worktrees::shim::install;

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn cargo_test_defaults_only_when_project_and_user_have_not_chosen_threads() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = Fixture(env::temp_dir().join(format!("worktrees-test-threads-{}-{nonce}", std::process::id())));
    fs::create_dir(&root.0).unwrap();
    let project = root.0.join("project");
    let cargo_home = root.0.join("cargo-home");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::create_dir(&cargo_home).unwrap();
    fs::write(project.join("Cargo.toml"), "[package]\nname='test-threads-fixture'\nversion='0.0.0'\nedition='2021'\n").unwrap();
    fs::write(project.join("src/lib.rs"), r#"
        #[test]
        fn selected_threads() {
            let threads = std::env::var("RUST_TEST_THREADS").unwrap_or_default();
            assert_eq!(threads, std::env::var("EXPECTED_THREADS").unwrap());
            println!("THREADS={threads}");
        }
    "#).unwrap();
    let nested = project.join("nested");
    fs::create_dir_all(nested.join(".cargo")).unwrap();
    fs::create_dir(nested.join("src")).unwrap();
    fs::copy(project.join("Cargo.toml"), nested.join("Cargo.toml")).unwrap();
    fs::copy(project.join("src/lib.rs"), nested.join("src/lib.rs")).unwrap();
    fs::write(nested.join(".cargo/config.toml"), "[env]\nRUST_TEST_THREADS='11'\n").unwrap();
    let cargo = env::var_os("CARGO").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap();
    let shims = install(std::path::Path::new(env!("CARGO_BIN_EXE_aether-worktrees")), &root.0).unwrap();
    let path = env::join_paths(std::iter::once(cargo.parent().unwrap().to_owned()).chain(env::split_paths(&env::var_os("PATH").unwrap()))).unwrap();
    let run = |expected: &str, threads: Option<&str>, extra: &[&str]| {
        // This subprocess inherits the outer wrapper's held machine slot. The fixture has no dependencies.
        let mut command = Command::new(shims.join(format!("cargo{}", env::consts::EXE_SUFFIX)));
        command.env("PATH", &path).env_remove("AETHER_DISABLE_BUILD_SHIM").env("AETHER_BUILD_SEMAPHORE_DIR", root.0.join("slots"));
        command.current_dir(&project).env("CARGO_HOME", &cargo_home)
            .env("CARGO_TARGET_DIR", root.0.join("target")).env("EXPECTED_THREADS", expected)
            .env_remove("RUST_TEST_THREADS");
        if let Some(threads) = threads { command.env("RUST_TEST_THREADS", threads); }
        let args: Vec<OsString> = ["test", "--offline", "--quiet"].into_iter().chain(extra.iter().copied())
            .chain(["--", "--nocapture", "--test-threads=1"]).map(Into::into).collect();
        let result = command.args(&args).output().unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(0), "expected {expected}, extra flags {extra:?}\n{stdout}\n{stderr}");
        assert!(stdout.lines().any(|line| line == format!("THREADS={expected}")), "{stdout}");
        assert_eq!(stderr, "");
    };
    run("2", None, &[]);
    fs::create_dir(project.join(".cargo")).unwrap();
    let local_config = project.join(".cargo/config.toml");
    fs::write(&local_config, r#"[build]
jobs = 1
[env]
UNRELATED_PATH = "C:\\Users\\fixture"
"#).unwrap();
    run("2", None, &[]);
    run("2", None, &["--manifest-path", "nested/Cargo.toml"]);
    run("5", Some("5"), &[]);
    run("8", None, &["--config", "env.RUST_TEST_THREADS='8'"]);
    fs::write(cargo_home.join("config.toml"), "[env]\nRUST_TEST_THREADS='6'\n").unwrap();
    run("6", None, &[]);
    fs::write(&local_config, "[env]\nRUST_TEST_THREADS='7'\n").unwrap();
    run("7", None, &["--manifest-path", "Cargo.toml"]);
    run("5", Some("5"), &[]);
    fs::write(&local_config, r#""env"."RUST_TEST_\u0054HREADS" = '9'"#).unwrap();
    run("9", None, &[]);
}
