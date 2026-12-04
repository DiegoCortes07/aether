//! Conservative libtest default for the Cargo shim only; never export it into a shell.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::Command,
};

/// Call for Cargo invocations whose command inherits the shim's environment.
/// An explicit libtest `--test-threads` flag still takes precedence over this default.
pub fn apply(command: &mut Command, args: &[OsString]) {
    if command_var(command, "RUST_TEST_THREADS").is_some() || !is_plain_test(args) {
        return;
    }
    let cwd = match command.get_current_dir() {
        Some(dir) if dir.is_absolute() => dir.to_owned(),
        Some(_) => return,
        None => match env::current_dir() {
            Ok(dir) => dir,
            Err(_) => return,
        },
    };
    let Some(home) = cargo_home(command, &cwd) else { return };
    // Cargo discovers config from the invocation directory, even with --manifest-path.
    let Ok(canonical_cwd) = cwd.canonicalize() else { return };
    if may_set_threads(&home) || cwd.ancestors().chain(canonical_cwd.ancestors()).any(|dir| may_set_threads(&dir.join(".cargo"))) {
        return;
    }
    command.env("RUST_TEST_THREADS", "2");
}

fn is_plain_test(args: &[OsString]) -> bool {
    let mut args = args.iter().peekable();
    if args.peek().is_some_and(|arg| arg.to_str().is_some_and(|arg| arg.starts_with('+'))) {
        args.next();
    }
    if !args.next().is_some_and(|arg| arg == "test") {
        return false;
    }
    args.take_while(|arg| *arg != "--").all(|arg| arg.to_str().is_some_and(|arg| {
        !["--config", "--directory", "-C", "-Z", "--help", "-h"]
            .iter().any(|prefix| arg.starts_with(prefix))
    }))
}

fn command_var(command: &Command, name: &str) -> Option<OsString> {
    if let Some((_, value)) = command.get_envs().find(|(key, _)| {
        *key == OsStr::new(name) || (cfg!(windows) && key.to_str().is_some_and(|key| key.eq_ignore_ascii_case(name)))
    }) {
        return value.map(OsStr::to_owned);
    }
    env::var_os(name)
}

fn cargo_home(command: &Command, cwd: &Path) -> Option<PathBuf> {
    if let Some(home) = command_var(command, "CARGO_HOME") {
        if home.is_empty() { return None; }
        let home = PathBuf::from(home);
        if home.is_absolute() { return Some(home); }
        // A drive-relative or root-relative Windows path can resolve differently.
        if home.has_root() || matches!(home.components().next(), Some(std::path::Component::Prefix(_))) {
            return None;
        }
        return Some(cwd.join(home));
    }
    let home = PathBuf::from(command_var(command, if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    home.is_absolute().then(|| home.join(".cargo"))
}

fn may_set_threads(dir: &Path) -> bool {
    // Check both names rather than guessing which has precedence on this Cargo version.
    ["config", "config.toml"].iter().any(|name| config_may_set_threads(&dir.join(name)))
}

fn config_may_set_threads(path: &Path) -> bool {
    const MAX_CONFIG_BYTES: u64 = 256 * 1024;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_CONFIG_BYTES => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return false,
        _ => return true,
    }
    let mut text = String::new();
    if fs::File::open(path).and_then(|file| file.take(MAX_CONFIG_BYTES + 1).read_to_string(&mut text)).is_err()
        || text.len() as u64 > MAX_CONFIG_BYTES
    {
        return true;
    }
    // Not a TOML parser: an unescaped key must contain its literal spelling, even in quoted,
    // dotted or inline-table form. Unicode escapes can conceal either relevant key, and an
    // include can import any settings. False positives (e.g. a comment) only skip the default.
    // A literal backslash followed by a non-Unicode escape cannot construct either key.
    let folded = text.to_ascii_lowercase();
    folded.contains("rust_test_threads") || folded.contains("include")
        || has_unicode_escape(text.as_bytes())
}

fn has_unicode_escape(text: &[u8]) -> bool {
    let mut bytes = text.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' { continue; }
        let digits = match bytes.next() {
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => continue, // Includes an escaped backslash, common in Windows paths.
        };
        if bytes.clone().take(digits).filter(u8::is_ascii_hexdigit).count() == digits {
            return true;
        }
    }
    false
}
