//! Project card (C-01a): what AETHER knows about a folder, built without a model and without a shell.
//! Pure: files are read from a fixed list of names (manifests and README, each capped), git goes through the
//! injected `Runner`, and everything that reaches the card is redacted. No database, no clock, no network.
use super::workspace::Runner;
use crate::assistant::lookups::{secret_dir, secretish_component, skip_dir};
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
const MAX_BRANCHES: usize = 15;
const MAX_ENTRIES: usize = 30;
const MAX_MEMBERS: usize = 15;
const MAX_CHILDREN: usize = 12;
/// Directory reads never look at more than this many names.
const MAX_SCANNED: usize = 500;
/// Folders that usually hold the main source, in the order they are described.
const SOURCE_DIRS: [&str; 10] = ["src", "src-tauri/src", "app", "lib", "crates", "packages", "apps", "cmd", "internal", "pkg"];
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
    /// "abc1234 2026-11-10 Author · subject", at most 5
    pub commits: Vec<String>,
    /// `git status --porcelain` lines, at most 20
    pub changes: Vec<String>,
    pub changed_total: usize,
    pub readme: String,
    /// at most 10
    pub recent_files: Vec<String>,
    /// Local branches, the current one first and marked `* `; at most 15 of `branches_total`
    pub branches: Vec<String>,
    pub branches_total: usize,
    /// Top-level entries (`dir/` first, then files; no noise, secrets or links); at most 30 of `entries_total`
    pub entries: Vec<String>,
    pub entries_total: usize,
    /// `cargo: member`, `npm: pattern`, `tauri: src-tauri`; at most 15
    pub workspace: Vec<String>,
    /// `src/: child/, file.rs` for the main source folders, one level deep
    pub source_dirs: Vec<String>,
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
pub(super) fn bounded(s: &str, max: usize) -> String {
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

/// `git log` output: `\x01hash\x1fdate\x1fauthor\x1fsubject` for each commit, then the names of its files.
/// Gives the commit rows (at most 5) and the file names of those same commits.
fn parse_log(out: &str) -> (Vec<String>, String) {
    let (mut commits, mut files) = (Vec::new(), Vec::new());
    for line in out.lines() {
        if let Some(header) = line.strip_prefix('\x01') {
            if commits.len() == MAX_COMMITS { break; }
            let mut parts = header.splitn(4, '\x1f');
            let (hash, date, author, subject) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let author = bounded(author, 40);
            let meta = [hash, date, author.as_str()].iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
            let row = if subject.trim().is_empty() { meta } else { format!("{meta} · {}", subject.trim()) };
            commits.push(bounded(&row, LINE_MAX));
        } else if !line.trim().is_empty() {
            files.push(line);
        }
    }
    (commits, files.join("\n"))
}

/// `git branch --format=%(HEAD)%(refname:short)`: `*` marks the current branch, ` ` or `+` the others.
fn parse_branches(out: &str) -> (Vec<String>, usize) {
    let (mut current, mut others, mut total) = (None, Vec::new(), 0);
    for line in non_blank_lines(out) {
        let (marker, name) = match line.chars().next() { Some(m @ ('*' | '+' | ' ')) => (m, &line[1..]), _ => (' ', line) };
        let name = bounded(name.trim(), LINE_MAX);
        if name.is_empty() { continue; }
        total += 1;
        if marker == '*' && current.is_none() { current = Some(format!("* {name}")); } else { others.push(name); }
    }
    (current.into_iter().chain(others).take(MAX_BRANCHES).collect(), total)
}

// ---- structure ----

/// `Some(is_dir)` for a real file or folder; links and junctions are never followed or listed.
fn plain_kind(path: &Path) -> Option<bool> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() { return None; }
    #[cfg(windows)]
    { use std::os::windows::fs::MetadataExt; if meta.file_attributes() & 0x400 != 0 { return None; } }
    Some(meta.is_dir())
}

/// A name worth showing: not build noise, not a secret folder and not credential-like.
fn listable(name: &str, is_dir: bool) -> bool {
    !(secretish_component(name, || !is_dir) || secret_dir(name) || name.contains(':') || skip_dir(name))
}

/// The listable names of one folder, folders first and then files, each group in case-insensitive order.
fn children(dir: &Path) -> Vec<(String, bool)> {
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<(String, bool)> = read.take(MAX_SCANNED).flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = plain_kind(&e.path())?;
            listable(&name, is_dir).then_some((name, is_dir))
        })
        .collect();
    out.sort_by(|a, b| (!a.1, a.0.to_lowercase()).cmp(&(!b.1, b.0.to_lowercase())));
    out
}

fn shown((name, is_dir): &(String, bool)) -> String { if *is_dir { format!("{name}/") } else { name.clone() } }

/// Top-level entries (at most 30) and how many there are in all.
fn top_level(dir: &Path) -> (Vec<String>, usize) {
    let all = children(dir);
    (all.iter().take(MAX_ENTRIES).map(|c| bounded(&shown(c), LINE_MAX)).collect(), all.len())
}

/// The main source folders that exist, each with its own children (at most 12), one level and no deeper.
fn source_dirs_of(dir: &Path) -> Vec<String> {
    SOURCE_DIRS.iter().filter_map(|rel| {
        let mut path = dir.to_path_buf();
        for part in rel.split('/') { path.push(part); if plain_kind(&path) != Some(true) { return None; } }
        let kids: Vec<String> = children(&path).iter().take(MAX_CHILDREN).map(shown).collect();
        Some(bounded(&if kids.is_empty() { format!("{rel}/") } else { format!("{rel}/: {}", kids.join(", ")) }, LINE_MAX))
    }).collect()
}

/// Every double-quoted string of a TOML array value.
fn quoted_items(value: &str) -> Vec<String> {
    value.split('"').skip(1).step_by(2).map(str::to_owned).collect()
}

/// `members = [...]` of the `[workspace]` table of a Cargo.toml; anything unparseable gives nothing.
fn cargo_members(text: &str) -> Vec<String> {
    let mut in_workspace = false;
    let mut out = Vec::new();
    let mut lines = text.lines().map(|raw| strip_comment(raw).trim()).peekable();
    while let Some(line) = lines.next() {
        if let Some(header) = line.strip_prefix('[') {
            in_workspace = header.strip_suffix(']').is_some_and(|h| h.trim() == "workspace");
        } else if let (true, Some((key, value))) = (in_workspace, line.split_once('=')) {
            if key.trim() == "members" { out.extend(quoted_items(&continued(value.trim(), &mut lines))); }
        }
    }
    out
}

/// `workspaces` of a package.json: an array of patterns or `{ "packages": [...] }`.
fn npm_workspaces(text: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else { return vec![] };
    let list = match json.get("workspaces") { Some(v) if v.is_array() => v.as_array(), Some(v) => v.get("packages").and_then(|p| p.as_array()), None => None };
    list.into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// Workspace members and the Tauri backend, from the manifests already read; at most 15 rows.
fn workspace_of(dir: &Path, cargo: Option<&str>, package: Option<&str>) -> Vec<String> {
    let mut rows: Vec<String> = cargo.map(cargo_members).unwrap_or_default().into_iter().map(|m| format!("cargo: {m}"))
        .chain(package.map(npm_workspaces).unwrap_or_default().into_iter().map(|m| format!("npm: {m}"))).collect();
    if plain_kind(&dir.join("src-tauri")) == Some(true) { rows.push("tauri: src-tauri".to_owned()); }
    rows.into_iter().take(MAX_MEMBERS).map(|r| bounded(&r, LINE_MAX)).collect()
}

// ---- README ----

/// `#`..`######` followed by a space (or nothing) is a heading; its level is the number of `#`.
fn heading_level(line: &str) -> Option<usize> {
    let n = line.chars().take_while(|&c| c == '#').count();
    let rest = &line[n..];
    ((1..=6).contains(&n) && (rest.is_empty() || rest.starts_with(' '))).then_some(n)
}

/// Use the same Markdown heading rules for cached cards and guarded title lookups.
pub(super) fn readme_title(text: &str) -> Option<&str> {
    text.lines().find_map(|line| heading_level(line).map(|level| line[level..].trim()))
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
    let package_text = read_capped(&dir.join("package.json"));
    let cargo_text = read_capped(&dir.join("Cargo.toml"));
    let (node_deps, scripts) = package_text.as_deref().map(parse_package).unwrap_or_default();
    let cargo_deps = cargo_text.as_deref().map(parse_cargo).unwrap_or_default();
    let mut all_deps: Vec<Dependency> = node_deps.iter().cloned().chain(cargo_deps).collect();
    let stack = stack_of(dir, &node_deps, &all_deps);
    all_deps.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    all_deps.dedup();
    all_deps.truncate(MAX_DEPS);

    let branch = git(runner, dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map(|o| bounded(o.trim(), LINE_MAX)).filter(|b| !b.is_empty());
    // One log call gives the commit rows and, below each, the files it touched.
    let (commits, files) = git(runner, dir, &["log", "-n", "5", "--name-only", "--format=%x01%h%x1f%as%x1f%an%x1f%s"]).map(|o| parse_log(&o)).unwrap_or_default();
    let status = git(runner, dir, &["status", "--porcelain"]).unwrap_or_default();
    let (branches, branches_total) = git(runner, dir, &["branch", "--format=%(HEAD)%(refname:short)"]).map(|o| parse_branches(&o)).unwrap_or_default();
    let (entries, entries_total) = top_level(dir);
    Ok(ProjectCard {
        path: redacted(&dir.to_string_lossy()),
        name: redacted(&dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        stack,
        dependencies: all_deps,
        commands: commands_of(dir, scripts),
        branch,
        commits,
        changes: non_blank_lines(&status).take(MAX_CHANGES).map(|l| bounded(l, LINE_MAX)).collect(),
        changed_total: non_blank_lines(&status).count(),
        readme: readme_of(dir),
        recent_files: recent_files(&files),
        branches, branches_total, entries, entries_total,
        workspace: workspace_of(dir, cargo_text.as_deref(), package_text.as_deref()),
        source_dirs: source_dirs_of(dir),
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

/// Priority order: header, path, changes, commits, branches, structure, recent files, commands, dependencies, README.
fn card_lines(card: &ProjectCard) -> Vec<String> {
    let mut head = vec![card.name.clone()];
    if !card.stack.is_empty() { head.push(card.stack.join(", ")); }
    if let Some(branch) = &card.branch { head.push(format!("branch {branch}")); }
    let mut out = vec![head.join(" · "), format!("Path: {}", card.path)];
    let rows = |items: &[String]| items.iter().map(|i| format!("  {i}")).collect::<Vec<_>>();
    block(&mut out, format!("Changes ({} total):", card.changed_total), rows(&card.changes));
    block(&mut out, "Commits:".to_owned(), rows(&card.commits));
    block(&mut out, format!("Branches ({}):", card.branches_total), rows(&card.branches));
    if !card.entries.is_empty() { out.push(format!("Structure ({} top-level): {}", card.entries_total, card.entries.join(", "))); }
    block(&mut out, "Workspace:".to_owned(), rows(&card.workspace));
    block(&mut out, "Source:".to_owned(), rows(&card.source_dirs));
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
