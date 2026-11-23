use super::allowlist::*;

fn ok(command: &str) -> Checked { check(command).unwrap_or_else(|e| panic!("{command:?} was refused: {e}")) }
fn refused(command: &str) -> String { check(command).err().unwrap_or_else(|| panic!("{command:?} was accepted")) }

#[test]
fn the_seven_runners_of_the_list_are_accepted_exactly_as_written() {
    for (command, program, args) in [
        ("cargo test", Program::Cargo, vec!["test"]),
        ("node --test", Program::Node, vec!["--test"]),
        ("npm test", Program::Npm, vec!["test"]),
        ("pnpm test", Program::Pnpm, vec!["test"]),
        ("pytest", Program::Pytest, vec![]),
        ("go test ./...", Program::Go, vec!["test", "./..."]),
        ("dotnet test", Program::Dotnet, vec!["test"]),
    ] {
        let checked = ok(command);
        assert_eq!(checked.program, program, "{command}");
        assert_eq!(checked.args, args, "{command}");
        assert_eq!(checked.display(), command, "it reads back as it was confirmed");
    }
}

#[test]
fn plain_extra_arguments_are_accepted_and_whitespace_is_normalised() {
    assert_eq!(ok("  cargo   test   --offline  -p  my_crate  ").display(), "cargo test --offline -p my_crate");
    assert_eq!(ok("cargo test --manifest-path src-tauri/Cargo.toml").args, vec!["test", "--manifest-path", "src-tauri/Cargo.toml"]);
    assert_eq!(ok("npm test -- --run --reporter=dot").args, vec!["test", "--", "--run", "--reporter=dot"]);
    assert_eq!(ok("node --test ui/a.test.cjs ui/b.test.cjs").args.len(), 3);
    assert_eq!(ok("pytest tests/test_a.py::test_b -k smoke -x").args, vec!["tests/test_a.py::test_b", "-k", "smoke", "-x"]);
    assert_eq!(ok("go test -run TestA ./pkg/...").program, Program::Go);
    assert_eq!(ok("dotnet test --filter Category=Unit").args, vec!["test", "--filter", "Category=Unit"]);
    assert_eq!(ok("cargo test a,b@1+2").args.len(), 2);
}

#[test]
fn shells_and_interpreters_are_refused_by_name_with_their_own_reason() {
    for command in [
        "cmd /c cargo test", "cmd.exe /c npm test", "CMD /C dir", "powershell -Command cargo test", "powershell.exe -File x.ps1",
        "pwsh -c ls", "sh -c cargo test", "bash -c 'npm test'", "zsh -c x", "wsl cargo test", "wscript x.js", "cscript x.js",
        "python -m pytest", "python3 -m pytest", "pip install x", "git status", "curl http://x", "rm -rf .", "del /s *",
    ] {
        let why = refused(command);
        assert!(!why.is_empty(), "{command}");
    }
    assert!(refused("cmd /c cargo test").contains("shell"), "{}", refused("cmd /c cargo test"));
    assert!(refused("sh -c cargo test").contains("shell"));
    assert!(refused("powershell -Command x").contains("shell"));
    assert!(refused("python -m pytest").contains("lista"));
}

#[test]
fn a_program_given_as_a_path_or_with_an_extension_is_refused() {
    for command in ["./cargo test", ".\\cargo test", "C:\\Tools\\cargo.exe test", "/usr/bin/cargo test", "cargo.exe test", "npm.cmd test", "node.exe --test", "..\\node --test", "tools/pytest"] {
        refused(command);
    }
}

#[test]
fn the_fixed_subcommand_must_be_there_and_exact() {
    for command in ["cargo", "cargo build", "cargo run", "cargo TEST", "cargo test2", "node", "node script.js", "node --check x.js", "npm", "npm install", "npm run test", "npm run build", "pnpm", "pnpm install", "pnpm run test", "go", "go build", "go run main.go", "go vet", "dotnet", "dotnet build", "dotnet run", ""] {
        refused(command);
    }
    refused("   ");
    refused("test cargo");
}

#[test]
fn shell_syntax_quoting_and_control_characters_are_refused_anywhere() {
    for bad in ["&", "&&", "|", "||", ";", "<", ">", ">>", "2>&1", "^", "%", "%PATH%", "!", "\"", "'", "`", "$", "$(x)", "${x}", "(", ")", "{", "}", "[", "]", "*", "?", "~", "#", "\\"] {
        let command = format!("cargo test a{bad}b");
        refused(&command);
        refused(&format!("cargo test {bad}"));
    }
    for control in ["\n", "\r", "\t\u{7}", "\u{0}", "\u{1b}", "\u{85}", "\u{2028}"] {
        refused(&format!("cargo test{control}--offline"));
        refused(&format!("cargo test --offline{control}"));
    }
    refused("cargo test && cmd /c calc");
    refused("cargo test; rm -rf /");
    refused("cargo test | tee out");
    refused("cargo test > out.txt");
    refused("cargo test $(whoami)");
    refused("cargo test \"a b\"");
    refused("cargo test 'a b'");
}

#[test]
fn arguments_that_leave_the_project_or_name_another_drive_are_refused() {
    for arg in ["..", "../x", "a/../x", "a/..", "./../x", "/abs", "/c", "/", "C:", "C:/x", "c:x", "Z:/", "x/", "a//b", "./", "."] {
        match check(&format!("cargo test {arg}")) {
            Ok(c) => assert!(matches!(arg, "x/" | "a//b" | "./" | "."), "{arg:?} was accepted as {c:?}"),
            Err(_) => {}
        }
    }
    for arg in ["..", "../x", "a/../x", "/abs", "/c", "C:/x", "c:x", "Z:/"] {
        refused(&format!("go test {arg}"));
        refused(&format!("pytest {arg}"));
    }
    refused("cargo test --manifest-path ../other/Cargo.toml");
    refused("cargo test --manifest-path=../other/Cargo.toml");
    refused("node --test //server/share/x.js");
    refused("pytest \\\\server\\share");
    ok("cargo test ab:cd");
    ok("pytest tests/test_a.py::test_b");
}

#[test]
fn flags_that_load_or_run_other_code_or_move_the_output_are_refused_in_every_form() {
    for command in [
        "cargo test --config build.rustc-wrapper=evil", "cargo test --config=x", "cargo test -Zunstable-options", "cargo test -Z x", "cargo test --target-dir out",
        "cargo test --target-dir=out",
        "node --test --eval x", "node --test -e x", "node --test -p x", "node --test --print x", "node --test --require ./x.js", "node --test -r ./x.js", "node --test --import ./x.mjs",
        "node --test --loader ./x.mjs", "node --test --experimental-loader ./x.mjs", "node --test --require=./x.js", "node --test --import=./x.mjs",
        "npm test --script-shell cmd", "npm test --script-shell=cmd", "npm test --prefix ../x", "npm test --userconfig x", "npm test --globalconfig=x", "npm test --registry http://x",
        "pnpm test --script-shell x", "pnpm test --config.x=y",
        "pytest -p evil_plugin", "pytest -pevil", "pytest -c other.ini", "pytest --rootdir x", "pytest --confcutdir x", "pytest --rootdir=x",
        "go test -exec evil", "go test -toolexec evil", "go test -exec=evil", "go test -overlay x.json", "go test -modfile x.mod", "go test -C x ./...",
        "dotnet test --logger x", "dotnet test -p:X=1", "dotnet test --property X=1",
    ] {
        refused(command);
    }
    ok("cargo test --features a");
    ok("pytest -k name -x --maxfail=2");
    ok("go test -run X -count=1 ./...");
}

#[test]
fn the_size_of_the_command_is_bounded() {
    ok(&format!("cargo test {}", "a".repeat(MAX_ARG_CHARS)));
    refused(&format!("cargo test {}", "a".repeat(MAX_ARG_CHARS + 1)));
    let sixteen = std::iter::repeat("a").take(MAX_ARGS - 1).collect::<Vec<_>>().join(" ");
    assert_eq!(ok(&format!("cargo test {sixteen}")).args.len(), MAX_ARGS);
    refused(&format!("cargo test {sixteen} a"));
    refused(&format!("cargo test {}", "a ".repeat(400)));
    let long = format!("cargo test {}", ["abcdefghij"; 40].join(" "));
    assert!(long.chars().count() > MAX_COMMAND_CHARS);
    refused(&long);
}

#[test]
fn non_ascii_text_and_look_alikes_are_refused_instead_of_normalised() {
    for command in ["cargo test ñ", "cargo test 日本語", "cargo test é", "cargо test", "cargo tеst", "cargo test ａ", "cargo\u{a0}test", "cargo test\u{a0}a", "cargo\u{3000}test"] {
        refused(command);
    }
}

#[test]
fn values_after_a_comma_or_an_equals_sign_are_held_to_the_same_rules_as_paths() {
    for command in ["cargo test a,../x", "cargo test a,/abs", "cargo test --features=a,C:/x", "cargo test --features a,b,../c", "pytest a=../x", "go test x=/abs"] {
        refused(command);
    }
    ok("cargo test --features a,b,c");
}

#[test]
fn every_spelling_of_a_shell_gets_the_shell_reason() {
    for command in ["cmd.exe /c x", "CMD /C x", "Cmd.Exe", "bash", "BASH -c x", "pwsh -c x", "powershell.exe", "C:\\Windows\\System32\\cmd.exe /c x", "/bin/sh -c x", "sh.exe", "wsl cargo test", "start x", "run.bat", "x/cmd.cmd"] {
        let why = refused(command);
        assert!(why.contains("shell") || why.contains("lista"), "{command}: {why}");
    }
    for command in ["cmd.exe /c x", "CMD /C x", "BASH -c x", "pwsh -c x", "powershell.exe", "C:\\Windows\\System32\\cmd.exe /c x", "/bin/sh -c x", "sh.exe"] {
        assert!(refused(command).contains("es un shell o un intérprete"), "{command}: {}", refused(command));
    }
}

#[test]
fn the_whole_command_is_bounded_to_exactly_three_hundred_characters() {
    assert_eq!(MAX_COMMAND_CHARS, 300);
    let command = |last: usize| format!("cargo test {} {} {}", "a".repeat(MAX_ARG_CHARS), "b".repeat(MAX_ARG_CHARS), "c".repeat(last));
    let exact = command(300 - ("cargo test ".len() + MAX_ARG_CHARS * 2 + 2));
    assert_eq!(exact.chars().count(), 300);
    ok(&exact);
    let one_more = command(300 - ("cargo test ".len() + MAX_ARG_CHARS * 2 + 2) + 1);
    assert_eq!(one_more.chars().count(), 301);
    assert!(refused(&one_more).contains("demasiado largo"), "{}", refused(&one_more));
}

#[test]
fn every_spelling_that_reaches_a_denied_option_is_refused_because_only_listed_options_pass() {
    for command in [
        // found by the independent check: each of these ran something else, or opened something, against the real tools
        "go test --exec=cmd ./...", "go test --toolexec=x ./...", "go test --overlay=x.json ./...", "go test --modfile=x.mod ./...",
        "node --test --experimental_loader=./x.mjs", "node --test --experimental-loader ./x.mjs", "node --test --inspect=0.0.0.0:9229", "node --test --inspect-brk",
        "node --test --inspect-wait", "node --test --inspect-port=9229", "node --test --env-file=.env", "node --test --env-file-if-exists=.env",
        "node --test --experimental-config-file=x.json", "node --test --test-reporter=./evil.js", "node --test --test-reporter ./evil.js",
        "node --test --openssl-config=x.cnf", "node --test --watch",
        "npm test --script-s=powershell", "npm test --regis=http://x", "npm test --pref=../x", "npm test --node-options=--inspect=0.0.0.0:9229",
        "npm test --node-options=--require=./x.js", "pnpm test --npm-path=x/npm.cmd", "pnpm test --filter x", "pnpm test --dir x",
        "pytest -o addopts=-pevil", "pytest --override-ini=addopts=-pevil", "pytest --config-file=x.ini", "pytest --rootd x", "pytest --conf x", "pytest --pyargs x",
        "pytest --junitxml=x.xml", "dotnet test @args.rsp", "dotnet test --property:X=1", "dotnet test -l x", "dotnet test --settings x.runsettings",
        "dotnet test -s x.runsettings", "dotnet test --test-adapter-path x", "dotnet test -a x", "dotnet test -e X=1", "dotnet test --collect x",
        "cargo test --target x", "cargo test -C x", "cargo test --config=x", "cargo test --offlin", "cargo test --Offline", "cargo test --off_line",
        "cargo test -- --offline", "cargo test --exact", "go test -ldflags=-X", "go test -gcflags=-m", "go test -o x", "go test -c", "go test -work", "go test -mod=mod",
        "go test -vet=off", "go test -coverprofile=x", "node --test -", "cargo test -", "cargo test -- --",
    ] {
        refused(command);
    }
}

#[test]
fn the_options_that_make_the_seven_runners_useful_are_accepted() {
    for command in [
        "cargo test --offline --locked --release -p my_crate --lib --no-fail-fast --manifest-path src-tauri/Cargo.toml",
        "cargo test --workspace --exclude other --features a,b --no-default-features -j 2 -q",
        "cargo test my_test -- --exact --nocapture --test-threads=1 --skip slow --show-output --ignored",
        "node --test --test-name-pattern=login --test-concurrency=2 --test-timeout=60000 ui/a.test.cjs",
        "node --test --test-reporter=dot --test-skip-pattern slow --test-only",
        "npm test", "npm test --silent --if-present --workspaces", "npm test --workspace=packages/a -- --run --coverage --bail --reporter=dot",
        "npm test -- --reporter spec", "pnpm test -- --run",
        "pytest -x -q -v -k smoke -m fast --maxfail=2 --tb=short --lf --collect-only --durations=5 --disable-warnings tests/test_a.py::test_b",
        "go test -run TestA -count=1 -v -short -race -timeout 60s -failfast ./pkg/...", "go test -parallel 4 -tags integration -shuffle on -json ./...",
        "dotnet test --filter Category=Unit --no-build --no-restore -c Release --verbosity minimal --nologo", "dotnet test --configuration Debug -v q",
    ] {
        ok(command);
    }
}

#[test]
fn options_with_a_fixed_set_of_values_take_only_those_values_in_both_forms() {
    for command in [
        "node --test --test-reporter=junit", "node --test --test-reporter junit", "npm test -- --reporter=verbose", "npm test -- --reporter verbose",
        "pytest --tb=no", "pytest --tb long", "dotnet test -c Debug", "dotnet test --configuration=Release", "dotnet test -v detailed", "dotnet test --verbosity=q",
    ] {
        ok(command);
    }
    for command in [
        "node --test --test-reporter=custom", "node --test --test-reporter custom", "node --test --test-reporter", "npm test -- --reporter=./evil.js", "npm test -- --reporter",
        "pytest --tb=weird", "pytest --tb", "dotnet test -c Weird", "dotnet test --configuration", "dotnet test -v loud", "dotnet test -v",
    ] {
        refused(command);
    }
}

#[test]
fn the_separator_opens_the_options_after_it_only_where_a_runner_has_them_and_only_once() {
    ok("cargo test -- --nocapture");
    ok("npm test -- --run");
    ok("pnpm test -- --run");
    for command in ["node --test -- --x", "pytest -- x", "go test -- x", "dotnet test -- X=1", "cargo test -- -- --nocapture", "npm test -- -- --run", "cargo test -- --offline", "npm test -- --silent --if-present"] {
        refused(command);
    }
    ok("npm test -- --silent");
    refused("cargo test --nocapture");
    refused("npm test --run");
}

#[test]
fn go_takes_its_options_in_the_single_dash_spelling_only() {
    ok("go test -run X");
    for command in ["go test --run X", "go test --count=1", "go test --v", "go test --short"] {
        refused(command);
    }
}

#[test]
fn a_response_file_or_an_at_sign_in_front_is_never_accepted_but_one_inside_a_value_is() {
    for command in ["dotnet test @a.rsp", "cargo test @a", "pytest @x", "go test @x", "node --test @x", "npm test -- @x", "cargo test --features @x"] {
        refused(command);
    }
    ok("cargo test a@1");
    ok("cargo test --features a@1");
}

#[test]
fn verify_check_still_rejects_cargo_check_and_clippy() {
    for cmd in [
        "cargo check",
        "cargo check --manifest-path src-tauri/Cargo.toml --lib",
        "cargo clippy",
        "cargo clippy --all-targets -- -D warnings",
    ] {
        let err = refused(cmd);
        assert!(err.contains("cargo test"), "{cmd}: {err}");
    }
}

#[test]
fn check_aether_accepts_test_check_and_clippy_with_safe_flags() {
    for cmd in [
        "cargo test",
        "cargo check",
        "cargo check --manifest-path src-tauri/Cargo.toml --lib",
        "cargo check --all-targets --offline",
        "cargo clippy",
        "cargo clippy --all-targets -- -D warnings",
        "cargo clippy -- -W clippy::all -A dead_code --deny=warnings",
        "node --test",
        "npm test",
        "pnpm test",
        "pytest",
        "go test ./...",
        "dotnet test",
    ] {
        let checked = check_aether(cmd).unwrap_or_else(|e| panic!("{cmd:?} was refused: {e}"));
        assert_eq!(checked.display(), cmd);
    }
}

#[test]
fn check_aether_rejects_mutating_flags_shells_and_metacharacters() {
    for cmd in [
        "cargo clippy --fix",
        "cargo clippy -- --fix",
        "cargo clippy --allow-dirty",
        "cargo clippy --allow-staged",
        "cargo check -- --nocapture",
        "cargo fix",
        "cargo run",
        "cargo fmt",
        "powershell -c cargo check",
        "cmd /c cargo clippy",
        "bash -c 'cargo test'",
        "cargo check && dir",
        "cargo check | more",
        "cargo check; ls",
        "cargo check > out.txt",
        "cargo clippy -- -D ../evil",
    ] {
        let err = check_aether(cmd).expect_err(&format!("{cmd:?} should be refused"));
        assert!(
            err.contains("solo comandos de verificación permitidos"),
            "{cmd}: {err}"
        );
    }
}
