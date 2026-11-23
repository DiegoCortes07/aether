//! Which commands may be run as a project's check. Pure: it only reads a string. The command comes from the user's
//! confirmation, but its suggestion can come from files an agent may edit, so it is held to a short list of test runners
//! with plain arguments: no shell, no quoting, no paths that leave the project, and only the options listed here for each
//! runner. A list of forbidden options always loses (`--exec=`, `--experimental_loader`, an abbreviation, an alias), so
//! every option that is not listed is refused.
//!
//! What this does and does not guarantee: it fixes which program runs and keeps the command from doing anything but
//! running the project's tests. The tests themselves are the project's code (`build.rs`, `conftest.py`, `package.json`
//! scripts, MSBuild targets) and run with the user's permissions.

/// The program of a command as the check runs it: a name from the list, never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program { Cargo, Node, Npm, Pnpm, Pytest, Go, Dotnet }

impl Program {
    /// The name searched in the `PATH`.
    pub fn name(self) -> &'static str {
        match self {
            Program::Cargo => "cargo",
            Program::Node => "node",
            Program::Npm => "npm",
            Program::Pnpm => "pnpm",
            Program::Pytest => "pytest",
            Program::Go => "go",
            Program::Dotnet => "dotnet",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub program: Program,
    pub args: Vec<String>,
}

impl Checked {
    /// The command as the user will read it back: program and arguments, single spaced.
    pub fn display(&self) -> String {
        std::iter::once(self.program.name()).chain(self.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
    }
}

/// The longest command accepted, in characters.
pub const MAX_COMMAND_CHARS: usize = 300;
/// Arguments after the program, the fixed subcommand included.
pub const MAX_ARGS: usize = 16;
pub const MAX_ARG_CHARS: usize = 120;

const SHELLS: [&str; 14] = ["cmd", "powershell", "pwsh", "sh", "bash", "zsh", "fish", "wsl", "wscript", "cscript", "mshta", "rundll32", "start", "explorer"];

/// An option a runner accepts. `values` is the closed set of values it takes, when it takes only certain ones.
type Opt = (&'static str, Option<&'static [&'static str]>);

const REPORTERS: &[&str] = &["spec", "dot", "tap", "junit", "lcov"];
const SCRIPT_REPORTERS: &[&str] = &["dot", "spec", "tap", "default", "verbose"];
const TRACEBACKS: &[&str] = &["auto", "long", "short", "line", "native", "no"];
const CONFIGURATIONS: &[&str] = &["Debug", "Release"];
const VERBOSITY: &[&str] = &["q", "quiet", "m", "minimal", "n", "normal", "d", "detailed"];

const CARGO: &[Opt] = &[
    ("--offline", None), ("--locked", None), ("--frozen", None), ("--release", None), ("-r", None), ("--workspace", None), ("-p", None),
    ("--package", None), ("--lib", None), ("--bins", None), ("--bin", None), ("--tests", None), ("--test", None), ("--doc", None),
    ("--features", None), ("-F", None), ("--all-features", None), ("--no-default-features", None), ("--exclude", None), ("--no-fail-fast", None),
    ("--manifest-path", None), ("-j", None), ("--jobs", None), ("-q", None), ("--quiet", None),
];
const CARGO_CHECK: &[Opt] = &[
    ("--offline", None), ("--locked", None), ("--frozen", None), ("--release", None), ("-r", None), ("--workspace", None), ("-p", None),
    ("--package", None), ("--lib", None), ("--bins", None), ("--bin", None), ("--tests", None), ("--test", None), ("--doc", None),
    ("--all-targets", None), ("--features", None), ("-F", None), ("--all-features", None), ("--no-default-features", None), ("--exclude", None),
    ("--no-fail-fast", None), ("--manifest-path", None), ("-j", None), ("--jobs", None), ("-q", None), ("--quiet", None),
];
/// What `cargo test` passes on to the test harness after `--`.
const CARGO_AFTER: &[Opt] = &[
    ("--exact", None), ("--nocapture", None), ("--test-threads", None), ("--ignored", None), ("--include-ignored", None), ("--skip", None),
    ("--show-output", None), ("--quiet", None), ("-q", None),
];
/// Read-only lint-level flags `cargo clippy` accepts after `--` (never `--fix`).
const CLIPPY_AFTER: &[Opt] = &[
    ("-D", None), ("-W", None), ("-A", None), ("-F", None), ("--deny", None), ("--warn", None), ("--allow", None), ("--forbid", None),
];
const NODE: &[Opt] = &[
    ("--test-name-pattern", None), ("--test-skip-pattern", None), ("--test-only", None), ("--test-concurrency", None), ("--test-timeout", None),
    ("--test-force-exit", None), ("--test-shard", None), ("--test-reporter", Some(REPORTERS)),
];
const NPM: &[Opt] = &[
    ("--silent", None), ("--if-present", None), ("--workspaces", None), ("--workspace", None), ("-w", None), ("--ignore-scripts", None),
];
/// What `npm test` and `pnpm test` pass on to the project's own test script after `--`.
const SCRIPT_AFTER: &[Opt] = &[("--run", None), ("--coverage", None), ("--bail", None), ("--silent", None), ("--reporter", Some(SCRIPT_REPORTERS))];
const PYTEST: &[Opt] = &[
    ("-x", None), ("--exitfirst", None), ("-q", None), ("--quiet", None), ("-v", None), ("--verbose", None), ("-k", None), ("-m", None), ("--maxfail", None),
    ("--tb", Some(TRACEBACKS)), ("--lf", None), ("--ff", None), ("--collect-only", None), ("--co", None), ("--durations", None), ("--disable-warnings", None),
];
/// Go reads `-x` and `--x` alike; only the single-dash spelling is accepted here.
const GO: &[Opt] = &[
    ("-run", None), ("-count", None), ("-v", None), ("-short", None), ("-race", None), ("-timeout", None), ("-failfast", None), ("-parallel", None),
    ("-tags", None), ("-shuffle", None), ("-json", None), ("-p", None),
];
const DOTNET: &[Opt] = &[
    ("--filter", None), ("--no-build", None), ("--no-restore", None), ("--nologo", None), ("-c", Some(CONFIGURATIONS)), ("--configuration", Some(CONFIGURATIONS)),
    ("-v", Some(VERBOSITY)), ("--verbosity", Some(VERBOSITY)),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Verify,
    Aether,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CargoSub {
    Test,
    Check,
    Clippy,
}

/// The fixed words that must follow the program.
fn fixed(program: Program) -> &'static [&'static str] {
    match program {
        Program::Cargo | Program::Npm | Program::Pnpm | Program::Go | Program::Dotnet => &["test"],
        Program::Node => &["--test"],
        Program::Pytest => &[],
    }
}

fn cargo_sub(word: Option<&str>, scope: Scope) -> Option<CargoSub> {
    match (scope, word) {
        (_, Some("test")) => Some(CargoSub::Test),
        (Scope::Aether, Some("check")) => Some(CargoSub::Check),
        (Scope::Aether, Some("clippy")) => Some(CargoSub::Clippy),
        _ => None,
    }
}

/// The options a runner accepts, before and after its `--` (where it has one).
fn options(program: Program, cargo_sub: Option<CargoSub>, after_separator: bool) -> &'static [Opt] {
    match (program, cargo_sub, after_separator) {
        (Program::Cargo, Some(CargoSub::Check | CargoSub::Clippy), false) => CARGO_CHECK,
        (Program::Cargo, Some(CargoSub::Clippy), true) => CLIPPY_AFTER,
        (Program::Cargo, _, false) => CARGO,
        (Program::Cargo, _, true) => CARGO_AFTER,
        (Program::Npm | Program::Pnpm, _, false) => NPM,
        (Program::Npm | Program::Pnpm, _, true) => SCRIPT_AFTER,
        (Program::Node, _, _) => NODE,
        (Program::Pytest, _, _) => PYTEST,
        (Program::Go, _, _) => GO,
        (Program::Dotnet, _, _) => DOTNET,
    }
}

/// Whether a runner has a `--` that hands the rest to what it runs.
fn has_separator(program: Program, cargo_sub: Option<CargoSub>) -> bool {
    match program {
        Program::Cargo => !matches!(cargo_sub, Some(CargoSub::Check)),
        Program::Npm | Program::Pnpm => true,
        _ => false,
    }
}

fn program_of(word: &str) -> Option<Program> {
    [Program::Cargo, Program::Node, Program::Npm, Program::Pnpm, Program::Pytest, Program::Go, Program::Dotnet].into_iter().find(|p| p.name() == word)
}

/// A word that is, or could be taken for, a shell: `cmd`, `CMD.EXE`, `powershell`, `sh`.
fn is_shell(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    let stem = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    let stem = stem.strip_suffix(".exe").or_else(|| stem.strip_suffix(".cmd")).or_else(|| stem.strip_suffix(".bat")).unwrap_or(stem);
    SHELLS.contains(&stem)
}

fn allowed_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '@' | '+' | '=' | ',' | '.' | ':' | '/' | '-')
}

/// A value inside an argument (the part after an `=` or a `,` counts too): relative, inside the project, no drive.
fn path_problem(part: &str) -> Option<&'static str> {
    if part.starts_with('/') {
        return Some("una ruta absoluta o de red");
    }
    let mut chars = part.chars();
    if chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':') {
        return Some("una unidad de disco");
    }
    if part.split('/').any(|segment| segment == "..") {
        return Some("una ruta que sale del proyecto");
    }
    None
}

fn check_value(arg: &str, value: &str) -> Result<(), String> {
    for part in value.split(['=', ',']) {
        if let Some(problem) = path_problem(part) {
            return Err(format!("el argumento `{}` es {problem}", arg.chars().take(40).collect::<String>()));
        }
    }
    Ok(())
}

pub fn check(command: &str) -> Result<Checked, String> {
    check_with_scope(command, Scope::Verify)
}

/// AETHER command allowlist: everything `check` accepts plus `cargo check` and `cargo clippy` (read-only).
pub fn check_aether(command: &str) -> Result<Checked, String> {
    check_with_scope(command, Scope::Aether)
        .map_err(|why| format!("solo comandos de verificación permitidos: {why}"))
}

fn check_with_scope(command: &str, scope: Scope) -> Result<Checked, String> {
    if command.chars().count() > MAX_COMMAND_CHARS {
        return Err(format!("el comando es demasiado largo (máximo {MAX_COMMAND_CHARS} caracteres)"));
    }
    let words: Vec<&str> = command.split(' ').filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first().copied() else { return Err("el comando está vacío".to_string()) };
    if is_shell(first) {
        return Err(format!("`{}` es un shell o un intérprete de comandos: no se ejecuta", first.chars().take(40).collect::<String>()));
    }
    if command.chars().any(|c| !allowed_char(c)) {
        return Err("el comando solo admite letras, números y . _ - / : = , @ + (sin comillas ni símbolos de shell)".to_string());
    }
    let Some(program) = program_of(first) else {
        return Err(format!("`{}` no está en la lista de ejecutores permitidos (cargo, node, npm, pnpm, pytest, go, dotnet)", first.chars().take(40).collect::<String>()));
    };
    let rest = &words[1..];
    let (fixed_len, sub) = if program == Program::Cargo {
        let Some(sub) = cargo_sub(rest.first().copied(), scope) else {
            let expected = match scope {
                Scope::Verify => "solo se admite `cargo test` con argumentos sencillos",
                Scope::Aether => "solo se admite `cargo test`, `cargo check` o `cargo clippy` con argumentos sencillos",
            };
            return Err(expected.to_string());
        };
        (1, Some(sub))
    } else {
        let fixed = fixed(program);
        if rest.len() < fixed.len() || rest[..fixed.len()] != *fixed {
            let expected = if fixed.is_empty() { program.name().to_string() } else { format!("{} {}", program.name(), fixed.join(" ")) };
            return Err(format!("solo se admite `{expected}` con argumentos sencillos"));
        }
        (fixed.len(), None)
    };
    if rest.len() > MAX_ARGS {
        return Err(format!("demasiados argumentos (máximo {MAX_ARGS})"));
    }
    let extra = &rest[fixed_len..];
    let mut after_separator = false;
    let mut seen_manifest_path = false;
    let mut i = 0;
    while i < extra.len() {
        let arg = extra[i];
        i += 1;
        if arg.chars().count() > MAX_ARG_CHARS {
            return Err(format!("un argumento es demasiado largo (máximo {MAX_ARG_CHARS} caracteres)"));
        }
        if arg == "--" {
            if !has_separator(program, sub) || after_separator {
                return Err("`--` no se admite aquí".to_string());
            }
            after_separator = true;
            continue;
        }
        if arg.starts_with('@') {
            return Err(format!("el argumento `{}` leería otro archivo de argumentos", arg.chars().take(40).collect::<String>()));
        }
        if !arg.starts_with('-') {
            check_value(arg, arg)?;
            continue;
        }
        if program == Program::Go && arg.starts_with("--") {
            return Err(format!("la opción `{}` no está permitida (Go solo se admite con un guion)", arg.chars().take(40).collect::<String>()));
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg, None),
        };
        let Some((_, values)) = options(program, sub, after_separator).iter().find(|(known, _)| *known == name) else {
            return Err(format!("la opción `{}` no está permitida para `{}`", name.chars().take(40).collect::<String>(), program.name()));
        };
        if program == Program::Cargo && name == "--manifest-path" {
            if seen_manifest_path {
                return Err("solo se admite un `--manifest-path`".to_string());
            }
            seen_manifest_path = true;
            let mp_val = match inline {
                Some(v) => v,
                None => extra.get(i).copied().unwrap_or(""),
            };
            let trimmed = mp_val.trim_end_matches(['/', '\\']);
            let has_normal = std::path::Path::new(trimmed)
                .components()
                .any(|c| matches!(c, std::path::Component::Normal(_)));
            if trimmed.is_empty() || trimmed == "." || mp_val.ends_with(['/', '\\']) || !has_normal {
                return Err("la ruta de `--manifest-path` debe señalar un archivo Cargo.toml dentro del proyecto".to_string());
            }
        }
        if let Some(allowed) = values {
            let value = match inline {
                Some(value) => value,
                None => {
                    let next = extra.get(i).copied().filter(|w| !w.starts_with('-'));
                    if next.is_some() { i += 1; }
                    next.unwrap_or("")
                }
            };
            if !allowed.contains(&value) {
                return Err(format!("la opción `{name}` solo admite: {}", allowed.join(", ")));
            }
        } else if let Some(value) = inline {
            check_value(arg, value)?;
        }
    }
    Ok(Checked { program, args: rest.iter().map(|s| s.to_string()).collect() })
}
