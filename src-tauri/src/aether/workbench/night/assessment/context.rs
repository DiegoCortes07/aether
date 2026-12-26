//! Bounded context for the tool-free Claude reviewer, from a fresh checkout.
use crate::aether::{
    edit::paths,
    workspace::{Runner, SystemRunner},
};
use std::{fmt::Write, path::Path};

pub(in crate::aether::workbench::night) fn excerpts(root: &Path) -> Result<String, String> {
    let (code, files) =
        SystemRunner.run("git", &["ls-files".into(), "-z".into(), "--".into()], root)?;
    if code != 0 {
        return Err("no se pudo enumerar la base".into());
    }
    let mut names: Vec<_> = files
        .split('\0')
        .filter(|name| {
            !name.is_empty()
                && name.len() <= 200
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
                && !name.split('/').any(|part| {
                    part.starts_with('.')
                        || matches!(
                            part.to_ascii_lowercase().as_str(),
                            "secrets" | "vendor" | "node_modules" | "target"
                        )
                })
                && matches!(
                    name.rsplit('.').next(),
                    Some(
                        "md" | "rs"
                            | "js"
                            | "ts"
                            | "tsx"
                            | "jsx"
                            | "py"
                            | "go"
                            | "java"
                            | "cs"
                            | "html"
                            | "css"
                            | "cpp"
                            | "c"
                            | "h"
                            | "vue"
                            | "svelte"
                    )
                )
        })
        .take(4096)
        .collect();
    names.sort_by_key(|name| {
        (
            !name.eq_ignore_ascii_case("README.md"),
            !name.starts_with("src/"),
            name.len(),
        )
    });
    let mut evidence = String::new();
    for name in names.into_iter().take(48) {
        let rel = Path::new(name);
        if matches!(
            paths::classify_write_path(root, rel),
            paths::PathGuard::Refuse(_)
        ) {
            continue;
        }
        let Ok(file) = paths::validate_existing_file_on_disk(root, rel) else {
            continue;
        };
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024)
        {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(file) else {
            continue;
        };
        if content.contains('\0') || crate::assistant::redact(&content) != content {
            continue;
        }
        for (i, line) in content
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .take(8)
        {
            if evidence.len() >= 16384 {
                return Ok(evidence);
            }
            let snippet: String = line.chars().filter(|c| !c.is_control()).take(180).collect();
            let _ = writeln!(evidence, "{name}:{} {snippet}", i + 1);
        }
    }
    if evidence.is_empty() {
        Err("sin muestras de código seguras para justificar la propuesta".into())
    } else {
        Ok(evidence)
    }
}
