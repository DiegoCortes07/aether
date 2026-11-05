//! Project card (C-01a): what AETHER knows about a folder, built without a model and without a shell.
//! Pure: files are read from a fixed list of names (manifests and README, each capped), git goes through the
//! injected `Runner`, and everything that reaches the card is redacted. No database, no clock, no network.
use super::workspace::Runner;
use crate::assistant::redact;
use std::io::Read;
use std::path::Path;

const FILE_CAP: u64 = 256 * 1024;
const LINE_MAX: usize = 120;
const README_MAX: usize = 600;
const MAX_DEPS: usize = 40;
const MAX_COMMANDS: usize = 30;
const MAX_COMMITS: usize = 5;
const MAX_CHANGES: usize = 20;
const MAX_RECENT: usize = 10;
/// Framework labels, in the order they appear in the stack.
const FRAMEWORKS: [&str; 5] = ["next", "react", "vue", "svelte", "tauri"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency { pub name: String, pub version: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub path: String,
    pub name: String,
    pub stack: Vec<String>,
    pub dependencies: Vec<Dependency>,
    /// (name, command line)
    pub commands: Vec<(String, String)>,
    pub branch: Option<String>,
    /// "abc1234 subject", at most 5
    pub commits: Vec<String>,
    /// `git status --porcelain` lines, at most 20
    pub changes: Vec<String>,
    pub changed_total: usize,
    pub readme: String,
    /// at most 10
    pub recent_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardError { NotADirectory }

// ---- files ----

/// The only way a file is read: fixed name, a regular file (links are never followed), at most 256 KiB, invalid UTF-8 converted lossily.
fn read_capped(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).ok()?.file_type().is_file() { return None; }
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(FILE_CAP).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Redacts the whole text and then each path segment: a token is only recognised when it opens the token (`feat/sk-…`).
fn redacted(s: &str) -> String {
    // The segment pass can mask an already masked value (`key=[redacted]`): collapse that back to one mask.
    redact(s).split_inclusive(['/', '\\']).map(redact).collect::<String>().replace("[[redacted]]", "[redacted]")
}

/// Redact first, then cut: a secret cut in half would no longer be recognised.
fn bounded(s: &str, max: usize) -> String {
    redacted(s).chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect()
}

fn dependency(name: &str, version: &str) -> Dependency {
    Dependency { name: bounded(name, LINE_MAX), version: bounded(version, LINE_MAX) }
}

// ---- package.json ----

fn string_map(json: &serde_json::Value, key: &str) -> Vec<(String, String)> {
    json.get(key).and_then(|v| v.as_object()).into_iter().flatten()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
        .collect()
}

/// package.json: dependencies, devDependencies and scripts; invalid JSON (or one cut by the cap) gives nothing.
fn parse_package(text: &str) -> (Vec<Dependency>, Vec<(String, String)>) {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else { return (vec![], vec![]) };
    let deps = ["dependencies", "devDependencies"].iter()
        .flat_map(|k| string_map(&json, k))
        .map(|(n, v)| dependency(&n, &v))
        .collect();
    let mut scripts = string_map(&json, "scripts");
    scripts.sort();
    scripts.truncate(MAX_COMMANDS);
    (deps, scripts.iter().map(|(n, l)| (bounded(n, LINE_MAX), bounded(l, LINE_MAX))).collect())
}

// ---- Cargo.toml (no toml crate: a small line parser) ----

/// Drops a `#` comment, ignoring any `#` inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// What follows `key =` inside an inline table, when `key` is a whole word.
fn inline_field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    body.match_indices(key).find_map(|(i, _)| {
        let rest = body[i + key.len()..].trim_start().strip_prefix('=')?;
        let whole_word = !body[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
        whole_word.then_some(rest.trim_start())
    })
}

fn quoted(s: &str) -> Option<&str> { s.strip_prefix('"')?.split('"').next() }

/// `name = "1"` and `name = { version = "1", .. }` give the version; path/git/workspace without one name themselves.
fn cargo_version(value: &str) -> String {
    if let Some(v) = quoted(value) { return v.to_owned(); }
    if !value.starts_with('{') { return "*".to_owned(); }
    if let Some(v) = inline_field(value, "version").and_then(quoted) { return v.to_owned(); }
    ["path", "git", "workspace"].iter().find(|k| inline_field(value, k).is_some()).map_or("*", |k| *k).to_owned()
}

/// Net change of bracket/brace depth on a line, ignoring brackets inside quoted strings.
fn depth_delta(line: &str) -> i32 {
    let (mut quoted, mut delta) = (false, 0);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' | '{' if !quoted => delta += 1,
            ']' | '}' if !quoted => delta -= 1,
            _ => {}
        }
    }
    delta
}

/// `[name]` or `[[name]]` with a bare dotted name: where a runaway multi-line value must stop.
fn is_table_header(line: &str) -> bool {
    line.strip_prefix('[').and_then(|r| r.strip_suffix(']'))
        .is_some_and(|inner| inner.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | ']' | ' ')))
}

/// A value left open on its line takes the following lines until the depth returns to 0 (or a table header / the end).
fn continued<'a>(first: &str, lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>) -> String {
    let mut text = first.to_owned();
    let mut depth = depth_delta(first);
    while depth > 0 {
        let Some(next) = lines.next_if(|l| !is_table_header(l)) else { break };
        text.push(' ');
        text.push_str(next);
        depth += depth_delta(next);
    }
    text
}

/// Only `[dependencies]` and `[dev-dependencies]` count; anything unparseable is skipped, never an error.
fn parse_cargo(text: &str) -> Vec<Dependency> {
    let mut in_deps = false;
    let mut out = Vec::new();
    let mut lines = text.lines().map(|raw| strip_comment(raw).trim()).peekable();
    while let Some(line) = lines.next() {
        if let Some(header) = line.strip_prefix('[') {
            in_deps = header.strip_suffix(']').is_some_and(|h| matches!(h.trim(), "dependencies" | "dev-dependencies"));
        } else if let (true, Some((key, value))) = (in_deps, line.split_once('=')) {
            let value = continued(value.trim(), &mut lines);
            let name = key.trim().trim_matches('"');
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                out.push(dependency(name, &cargo_version(&value)));
            }
        }
    }
    out
}

// ---- stack and commands ----

/// Fixed order: rust, node, typescript, frameworks, python, go.
fn stack_of(dir: &Path, node_deps: &[Dependency], all_deps: &[Dependency]) -> Vec<String> {
    // Existence-only probe: it never reads content, so following a link here leaks nothing.
    let has = |n: &str| dir.join(n).is_file();
    let named = |deps: &[Dependency], n: &str| deps.iter().any(|d| d.name == n);
    let mut out: Vec<&str> = Vec::new();
    if has("Cargo.toml") { out.push("rust"); }
    if has("package.json") {
        out.push("node");
        if has("tsconfig.json") || named(node_deps, "typescript") { out.push("typescript"); }
    }
    out.extend(FRAMEWORKS.iter().copied().filter(|f| named(all_deps, f)));
    if has("pyproject.toml") || has("requirements.txt") { out.push("python"); }
    if has("go.mod") { out.push("go"); }
    out.into_iter().map(str::to_owned).collect()
}

/// Scripts first (sorted by name), then the two fixed cargo commands for a cargo project.
fn commands_of(dir: &Path, mut scripts: Vec<(String, String)>) -> Vec<(String, String)> {
    if dir.join("Cargo.toml").is_file() {
        scripts.extend(["cargo test", "cargo build"].map(|c| (c.to_owned(), c.to_owned())));
    }
    scripts
}

// ---- git through the runner ----

/// One fixed git command line in `dir`; its output only when it exits 0.
fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match runner.run("git", &args, dir) { Ok((0, out)) => Some(out), _ => None }
}

fn non_blank_lines(out: &str) -> impl Iterator<Item = &str> + '_ { out.lines().filter(|l| !l.trim().is_empty()) }

/// Unique paths in order of first appearance, at most 10.
fn recent_files(out: &str) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::new();
    for line in non_blank_lines(out).map(str::trim) {
        if seen.len() == MAX_RECENT { break; }
        if !seen.contains(&line) { seen.push(line); }
    }
    seen.into_iter().map(|l| bounded(l, LINE_MAX)).collect()
}

// ---- README ----

/// `#`..`######` followed by a space (or nothing) is a heading; its level is the number of `#`.
fn heading_level(line: &str) -> Option<usize> {
    let n = line.chars().take_while(|&c| c == '#').count();
    let rest = &line[n..];
    ((1..=6).contains(&n) && (rest.is_empty() || rest.starts_with(' '))).then_some(n)
}

/// From the first heading to the next heading of the same or a higher level; the whole text without headings.
fn first_section(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().enumerate().find_map(|(i, l)| heading_level(l).map(|level| (i, level)));
    let Some((start, level)) = first else { return text.to_owned() };
    let end = lines[start + 1..].iter()
        .position(|l| heading_level(l).is_some_and(|other| other <= level))
        .map_or(lines.len(), |p| start + 1 + p);
    lines[start..end].join("\n")
}

/// CRLF becomes LF, tabs become spaces, every other control character goes.
fn plain_text(raw: &str) -> String {
    raw.replace("\r\n", "\n").chars().filter_map(|c| match c {
        '\n' => Some(c),
        '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }).collect()
}

/// First section, redacted before it is cut to 600 characters; empty when there is no README.
fn readme_of(dir: &Path) -> String {
    let Some(raw) = read_capped(&dir.join("README.md")) else { return String::new() };
    let section = first_section(&redacted(&plain_text(&raw)));
    section.trim().chars().take(README_MAX).collect()
}

// ---- the card ----

/// Builds the card of `dir`; git failures only empty the git fields.
pub fn build_card(runner: &dyn Runner, dir: &Path) -> Result<ProjectCard, CardError> {
    if !dir.is_dir() { return Err(CardError::NotADirectory); }
    let (node_deps, scripts) = read_capped(&dir.join("package.json")).map(|t| parse_package(&t)).unwrap_or_default();
    let cargo_deps = read_capped(&dir.join("Cargo.toml")).map(|t| parse_cargo(&t)).unwrap_or_default();
    let mut all_deps: Vec<Dependency> = node_deps.iter().cloned().chain(cargo_deps).collect();
    let stack = stack_of(dir, &node_deps, &all_deps);
    all_deps.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    all_deps.dedup();
    all_deps.truncate(MAX_DEPS);

    let branch = git(runner, dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map(|o| bounded(o.trim(), LINE_MAX)).filter(|b| !b.is_empty());
    let commits = git(runner, dir, &["log", "-5", "--pretty=format:%h %s"]).unwrap_or_default();
    let status = git(runner, dir, &["status", "--porcelain"]).unwrap_or_default();
    let files = git(runner, dir, &["log", "-5", "--name-only", "--pretty=format:"]).unwrap_or_default();
    Ok(ProjectCard {
        path: redacted(&dir.to_string_lossy()),
        name: redacted(&dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        stack,
        dependencies: all_deps,
        commands: commands_of(dir, scripts),
        branch,
        commits: non_blank_lines(&commits).take(MAX_COMMITS).map(|l| bounded(l, LINE_MAX)).collect(),
        changes: non_blank_lines(&status).take(MAX_CHANGES).map(|l| bounded(l, LINE_MAX)).collect(),
        changed_total: non_blank_lines(&status).count(),
        readme: readme_of(dir),
        recent_files: recent_files(&files),
    })
}

// ---- text for the model ----

/// One line: control characters become spaces and the end is trimmed (leading spaces are kept).
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim_end().to_owned()
}

/// A titled block of rows; a block without rows is left out.
fn block(out: &mut Vec<String>, title: String, rows: Vec<String>) {
    if rows.is_empty() { return; }
    out.push(title);
    out.extend(rows);
}

/// Priority order: header, path, changes, commits, recent files, commands, dependencies, README.
fn card_lines(card: &ProjectCard) -> Vec<String> {
    let mut head = vec![card.name.clone()];
    if !card.stack.is_empty() { head.push(card.stack.join(", ")); }
    if let Some(branch) = &card.branch { head.push(format!("branch {branch}")); }
    let mut out = vec![head.join(" · "), format!("Path: {}", card.path)];
    let rows = |items: &[String]| items.iter().map(|i| format!("  {i}")).collect::<Vec<_>>();
    block(&mut out, format!("Changes ({} total):", card.changed_total), rows(&card.changes));
    block(&mut out, "Commits:".to_owned(), rows(&card.commits));
    block(&mut out, "Recent files:".to_owned(), rows(&card.recent_files));
    block(&mut out, "Commands:".to_owned(), card.commands.iter().map(|(n, l)| format!("  {n}: {l}")).collect());
    block(&mut out, format!("Dependencies ({}):", card.dependencies.len()), card.dependencies.iter().map(|d| format!("  {} {}", d.name, d.version)).collect());
    block(&mut out, "README:".to_owned(), card.readme.lines().map(|l| format!("  {l}")).collect());
    out
}

/// The card as text for the model, never longer than `max_chars`: whole lines in priority order, then a final `…`.
pub fn card_text(card: &ProjectCard, max_chars: usize) -> String {
    let lines: Vec<String> = card_lines(card).iter().map(|l| one_line(l)).collect();
    let full = lines.join("\n");
    if full.chars().count() <= max_chars { return full; }
    // Whole lines are kept while the `\n…` marker still fits.
    let (mut used, mut kept) = (0, 0);
    for line in &lines {
        let added = line.chars().count() + usize::from(kept > 0);
        if used + added + 2 > max_chars { break; }
        used += added;
        kept += 1;
    }
    if kept == 0 { return lines.first().map(|h| h.chars().take(max_chars).collect()).unwrap_or_default(); }
    format!("{}\n…", lines[..kept].join("\n"))
}

#[cfg(test)]
mod tests;
