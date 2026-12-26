//! Only a closed command family can appear on a night card. These commands
//! still run *project code*; an argv gate is not a sandbox for untrusted projects.
use std::path::{Component, Path};

pub(super) fn allowed(argv: &[String]) -> bool {
    let Some((tool, args)) = argv.split_first() else {
        return false;
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match (tool.as_str(), args.as_slice()) {
        ("git", ["status", "--porcelain"] | ["diff", "--check"] | ["rev-parse", "HEAD"]) => true,
        ("cargo", ["build" | "check" | "test" | "bench", flags @ ..]) => flags.iter().all(|f| {
            matches!(
                *f,
                "--locked"
                    | "--offline"
                    | "--workspace"
                    | "--all-targets"
                    | "--all-features"
                    | "--release"
                    | "--bins"
                    | "--lib"
                    | "--tests"
                    | "--quiet"
            )
        }),
        ("node", ["--test"]) => true,
        ("node", [script] | ["--test", script]) => {
            !script.starts_with(['.', '-', '/'])
                && script
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
                && script
                    .split('/')
                    .all(|s| !s.starts_with('.') && !s.is_empty())
                && matches!(
                    Path::new(script).extension().and_then(|e| e.to_str()),
                    Some("js" | "mjs" | "cjs")
                )
                && Path::new(script)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
        }
        _ => false,
    }
}

// Do not pass ambient Git configuration, credential helpers, prompts or
// transport authority into children. The Cloud client is a separate caller.
pub(super) const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_CONFIG_COUNT", "3"),
    ("GIT_CONFIG_KEY_0", "credential.helper"),
    ("GIT_CONFIG_VALUE_0", ""),
    ("GIT_CONFIG_KEY_1", "core.hooksPath"),
    (
        "GIT_CONFIG_VALUE_1",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
    ),
    ("GIT_CONFIG_KEY_2", "protocol.allow"),
    ("GIT_CONFIG_VALUE_2", "never"),
];
