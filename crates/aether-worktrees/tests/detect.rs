//! Default verification steps detected from marker files, and the cache accelerator table.
//! The project tools are fake executables on a private `PATH` (`.cmd` shims on Windows), so the
//! tests prove what would run, where, and that it runs without a shell or a real toolchain.
mod common;

use common::{command_of, fake_path, fake_tool, path_arg, Fake, Repo, Sandbox};
use serde_json::Value;

const TOOLS: [&str; 8] = ["cargo", "npm", "pnpm", "yarn", "bun", "go", "python", "dotnet"];

fn repo_with_fake_tools(sandbox: &Sandbox) -> Repo {
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("README.md", "readme\n", "first");
    for tool in TOOLS {
        fake_tool(&sandbox.bin_dir(), tool, Fake::Echo);
    }
    repo
}

fn verify(sandbox: &Sandbox, repo: &Repo, extra: &[&str]) -> common::Run {
    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["verify", "--json", "--repo", path_arg(&repo.dir)]).args(extra);
    common::run(&mut tool)
}

/// `(cwd, command)` of every step that ran.
fn ran(document: &Value) -> Vec<(String, String)> {
    document["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (step["cwd"].as_str().unwrap().to_owned(), command_of(step)))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(cwd, command)| ((*cwd).to_owned(), (*command).to_owned())).collect()
}

#[test]
fn each_project_type_gets_its_default_steps_at_the_root_and_one_level_down() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    repo.write("package.json", r#"{ "scripts": { "test": "node --test", "lint": "eslint ." } }"#);
    repo.write("pnpm-lock.yaml", "");
    repo.write("backend/Cargo.toml", "[package]\nname = \"backend\"\n");
    repo.write("svc/go.mod", "module example.invalid/svc\n");
    repo.write("tools/pyproject.toml", "[project]\nname = \"tools\"\n");
    repo.write("checks/pytest.ini", "[pytest]\n");
    repo.write("app/App.csproj", "<Project />\n");
    repo.write("suite/Suite.sln", "\n");
    // No lockfile of its own: it follows the one at the root of the checkout.
    repo.write("web/package.json", r#"{ "scripts": { "test": "vitest" } }"#);
    // Never looked at: hidden directories, dependency and build output, anything deeper.
    repo.write(".hidden/Cargo.toml", "");
    repo.write("node_modules/package.json", r#"{ "scripts": { "test": "x" } }"#);
    repo.write("target/Cargo.toml", "");
    repo.write("dist/package.json", r#"{ "scripts": { "test": "x" } }"#);
    repo.write("build/go.mod", "");
    repo.write("vendor/go.mod", "");
    repo.write(".venv/pyproject.toml", "");
    repo.write("deep/inner/Cargo.toml", "");

    let quick = verify(&sandbox, &repo, &["--quick"]);
    assert_eq!(quick.code, 0, "{}\n{}", quick.stdout, quick.stderr);
    let document = quick.json();
    assert_eq!(document["source"], "detected");
    assert_eq!(document["result"], "passed");
    assert_eq!(
        ran(&document),
        pairs(&[
            (".", "pnpm run lint"),
            ("app", "dotnet build"),
            ("backend", "cargo check --all-targets"),
            ("suite", "dotnet build"),
            ("svc", "go vet ./..."),
        ])
    );
    // The fake really ran, in the step's own directory, through its PATHEXT shim on Windows.
    assert_eq!(document["steps"][2]["outputTail"], "FAKE cargo check --all-targets");
    assert_eq!(document["steps"][2]["exitCode"], 0);

    let full = verify(&sandbox, &repo, &[]);
    assert_eq!(full.code, 0, "{}\n{}", full.stdout, full.stderr);
    let document = full.json();
    assert_eq!(document["source"], "detected");
    assert_eq!(
        ran(&document),
        pairs(&[
            (".", "pnpm test"),
            ("app", "dotnet test"),
            ("backend", "cargo test"),
            ("checks", "python -m pytest"),
            ("suite", "dotnet test"),
            ("svc", "go test ./..."),
            ("tools", "python -m pytest"),
            ("web", "pnpm test"),
        ])
    );
    assert_eq!(document["steps"][0]["outputTail"], "FAKE pnpm test");
}

#[test]
fn the_node_package_manager_follows_the_lockfile_and_the_steps_follow_the_scripts() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    let all = r#"{ "scripts": { "test": "vitest", "lint": "eslint .", "typecheck": "tsc --noEmit" } }"#;
    repo.write("with-yarn/package.json", all);
    repo.write("with-yarn/yarn.lock", "");
    repo.write("with-bun/package.json", all);
    repo.write("with-bun/bun.lockb", "");
    repo.write("with-bun-text/package.json", all);
    repo.write("with-bun-text/bun.lock", "");
    repo.write("with-pnpm/package.json", all);
    repo.write("with-pnpm/pnpm-lock.yaml", "");
    repo.write("no-lockfile/package.json", r#"{ "scripts": { "test": "vitest", "lint": "eslint ." } }"#);
    // npm's placeholder is not a test suite; with no quick script either, nothing runs here.
    repo.write("only-stub/package.json", r#"{ "scripts": { "test": "echo \"Error: no test specified\" && exit 1" } }"#);
    repo.write("no-scripts/package.json", r#"{ "name": "x" }"#);
    repo.write("broken/package.json", "{ not json");

    let quick = verify(&sandbox, &repo, &["--quick"]);
    assert_eq!(quick.code, 0, "{}\n{}", quick.stdout, quick.stderr);
    assert_eq!(
        ran(&quick.json()),
        pairs(&[
            ("no-lockfile", "npm run lint"),
            ("with-bun", "bun run typecheck"),
            ("with-bun-text", "bun run typecheck"),
            ("with-pnpm", "pnpm run typecheck"),
            ("with-yarn", "yarn run typecheck"),
        ])
    );

    let full = verify(&sandbox, &repo, &["--full"]);
    assert_eq!(full.code, 0, "{}\n{}", full.stdout, full.stderr);
    assert_eq!(
        ran(&full.json()),
        pairs(&[
            ("no-lockfile", "npm test"),
            ("with-bun", "bun run test"),
            ("with-bun-text", "bun run test"),
            ("with-pnpm", "pnpm test"),
            ("with-yarn", "yarn test"),
        ])
    );
}

#[test]
fn config_steps_replace_the_detected_ones_one_level_at_a_time() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    repo.write("go.mod", "module example.invalid/root\n");
    repo.config(r#"{ "verify": { "quick": [ { "run": "git --version" } ] } }"#);

    let quick = verify(&sandbox, &repo, &["--quick"]).json();
    assert_eq!(quick["source"], "config");
    assert_eq!(ran(&quick), pairs(&[(".", "git --version")]));

    // `full` is not in the config, so it still comes from detection.
    let full = verify(&sandbox, &repo, &["--full"]).json();
    assert_eq!(full["source"], "detected");
    assert_eq!(ran(&full), pairs(&[(".", "go test ./...")]));
}

#[test]
fn a_detected_project_without_quick_steps_says_so_instead_of_passing() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    repo.write("pyproject.toml", "[project]\nname = \"x\"\n");

    let quick = verify(&sandbox, &repo, &["--quick"]);
    assert_eq!(quick.code, 1);
    assert_eq!(quick.json()["result"], "not-configured");
    let full = verify(&sandbox, &repo, &["--full"]);
    assert_eq!(full.code, 0, "{}", full.stderr);
    assert_eq!(ran(&full.json()), pairs(&[(".", "python -m pytest")]));
}

/// A Cargo project whose `cargo` prints the `RUSTC_WRAPPER` it was started with.
fn cargo_project(sandbox: &Sandbox, with_sccache: bool) -> Repo {
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("Cargo.toml", "[package]\nname = \"x\"\n", "first");
    fake_tool(&sandbox.bin_dir(), "cargo", Fake::PrintRustcWrapper);
    if with_sccache {
        fake_tool(&sandbox.bin_dir(), "sccache", Fake::Echo);
    }
    repo
}

#[test]
fn cargo_steps_use_sccache_when_it_is_on_path_and_say_so() {
    let sandbox = Sandbox::new();
    let repo = cargo_project(&sandbox, true);

    let json = verify(&sandbox, &repo, &["--quick"]);
    assert_eq!(json.code, 0, "{}\n{}", json.stdout, json.stderr);
    let document = json.json();
    assert_eq!(command_of(&document["steps"][0]), "cargo check --all-targets");
    assert_eq!(document["steps"][0]["outputTail"], "RUSTC_WRAPPER=[sccache]");
    assert_eq!(document["steps"][0]["accelerator"], "RUSTC_WRAPPER=sccache");

    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["verify", "--quick", "--repo", path_arg(&repo.dir)]);
    let text = common::run(&mut tool);
    assert_eq!(text.code, 0, "{}", text.stderr);
    assert!(text.stdout.contains("RUSTC_WRAPPER=sccache"), "{}", text.stdout);
    assert!(text.stdout.contains("RUSTC_WRAPPER=[sccache]"), "{}", text.stdout);

    // Only Cargo steps get it: another program in the same run is left alone.
    repo.config(r#"{ "verify": { "quick": [ { "run": "git --version" }, { "run": "cargo check" } ] } }"#);
    let mixed = verify(&sandbox, &repo, &["--quick"]).json();
    assert_eq!(mixed["steps"][0]["accelerator"], Value::Null);
    assert_eq!(mixed["steps"][1]["accelerator"], "RUSTC_WRAPPER=sccache");
}

#[test]
fn sccache_is_not_forced_when_the_wrapper_is_already_set_or_the_config_turns_the_cache_off() {
    let sandbox = Sandbox::new();
    let repo = cargo_project(&sandbox, true);

    // Already set in the inherited environment.
    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir()))
        .env("RUSTC_WRAPPER", "my-wrapper")
        .args(["verify", "--json", "--quick", "--repo", path_arg(&repo.dir)]);
    let inherited = common::run(&mut tool).json();
    assert_eq!(inherited["steps"][0]["outputTail"], "RUSTC_WRAPPER=[my-wrapper]");
    assert_eq!(inherited["steps"][0]["accelerator"], Value::Null);

    // Already set by the config's own `env`.
    repo.config(r#"{ "verify": { "env": { "RUSTC_WRAPPER": "from-config" } } }"#);
    let configured = verify(&sandbox, &repo, &["--quick"]).json();
    assert_eq!(configured["steps"][0]["outputTail"], "RUSTC_WRAPPER=[from-config]");
    assert_eq!(configured["steps"][0]["accelerator"], Value::Null);

    // Turned off by the config.
    repo.config(r#"{ "verify": { "cache": false } }"#);
    let off = verify(&sandbox, &repo, &["--quick"]).json();
    assert_eq!(off["steps"][0]["outputTail"], "RUSTC_WRAPPER=[]");
    assert_eq!(off["steps"][0]["accelerator"], Value::Null);

    // `"cache": true` is the default behavior, spelled out.
    repo.config(r#"{ "verify": { "cache": true } }"#);
    let on = verify(&sandbox, &repo, &["--quick"]).json();
    assert_eq!(on["steps"][0]["accelerator"], "RUSTC_WRAPPER=sccache");
}

#[test]
fn without_sccache_on_path_cargo_steps_run_unchanged() {
    if ["sccache", "sccache.exe", "sccache.cmd", "sccache.bat"].iter().any(|name| common::git_dir_on_path().join(name).is_file()) {
        eprintln!("skipped: a real sccache lives next to git, so it cannot be kept off PATH");
        return;
    }
    let sandbox = Sandbox::new();
    let repo = cargo_project(&sandbox, false);

    let run = verify(&sandbox, &repo, &["--quick"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["steps"][0]["outputTail"], "RUSTC_WRAPPER=[]");
    assert_eq!(document["steps"][0]["accelerator"], Value::Null);
}

#[test]
fn build_detects_default_commands_per_project_type_and_respects_config_override() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    repo.write("package.json", r#"{ "scripts": { "build": "vite build", "test": "vitest" } }"#);
    repo.write("pnpm-lock.yaml", "");
    repo.write("backend/Cargo.toml", "[package]\nname = \"backend\"\n");
    repo.write("svc/go.mod", "module example.invalid/svc\n");
    repo.write("tools/pyproject.toml", "[project]\nname = \"tools\"\n");
    repo.write("app/App.csproj", "<Project />\n");
    // Node package without a build script gets no build step.
    repo.write("web/package.json", r#"{ "scripts": { "test": "vitest" } }"#);

    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["build", "--json", "--repo", path_arg(&repo.dir)]);
    let run = common::run(&mut tool);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["level"], "build");
    assert_eq!(document["source"], "detected");
    assert_eq!(document["result"], "passed");
    assert_eq!(
        ran(&document),
        pairs(&[
            (".", "pnpm run build"),
            ("app", "dotnet build"),
            ("backend", "cargo build"),
            ("svc", "go build ./..."),
        ])
    );

    // Config override replaces detected build steps without affecting verify.
    repo.config(r#"{ "build": { "steps": [ { "run": "git --version" } ] } }"#);
    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["build", "--json", "--repo", path_arg(&repo.dir)]);
    let overridden = common::run(&mut tool);
    assert_eq!(overridden.code, 0, "{}\n{}", overridden.stdout, overridden.stderr);
    let document = overridden.json();
    assert_eq!(document["source"], "config");
    assert_eq!(ran(&document), pairs(&[(".", "git --version")]));
}

#[test]
fn python_only_or_node_without_build_script_reports_not_configured_for_build() {
    let sandbox = Sandbox::new();
    let repo = repo_with_fake_tools(&sandbox);
    repo.write("pyproject.toml", "[project]\nname = \"x\"\n");
    repo.write("web/package.json", r#"{ "scripts": { "test": "vitest", "build": "   " } }"#);

    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["build", "--json", "--repo", path_arg(&repo.dir)]);
    let run = common::run(&mut tool);
    assert_eq!(run.code, 1);
    let document = run.json();
    assert_eq!(document["level"], "build");
    assert_eq!(document["source"], "none");
    assert_eq!(document["result"], "not-configured");
}

#[test]
fn cargo_build_steps_use_sccache_unless_build_cache_is_false() {
    let sandbox = Sandbox::new();
    let repo = cargo_project(&sandbox, true);

    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["build", "--json", "--repo", path_arg(&repo.dir)]);
    let on = common::run(&mut tool);
    assert_eq!(on.code, 0, "{}\n{}", on.stdout, on.stderr);
    let document = on.json();
    assert_eq!(command_of(&document["steps"][0]), "cargo build");
    assert_eq!(document["steps"][0]["outputTail"], "RUSTC_WRAPPER=[sccache]");
    assert_eq!(document["steps"][0]["accelerator"], "RUSTC_WRAPPER=sccache");

    repo.config(r#"{ "build": { "cache": false } }"#);
    let mut tool = sandbox.tool();
    tool.env("PATH", fake_path(&sandbox.bin_dir())).args(["build", "--json", "--repo", path_arg(&repo.dir)]);
    let off = common::run(&mut tool).json();
    assert_eq!(off["steps"][0]["outputTail"], "RUSTC_WRAPPER=[]");
    assert_eq!(off["steps"][0]["accelerator"], Value::Null);
}
