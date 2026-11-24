//! Default verification steps, detected from marker files.
//!
//! Detection is a table ([`RULES`]): one row per project type. Supporting another type means
//! adding a [`ProjectKind`] and a row; nothing else in the crate knows about Rust, Node or any
//! other toolchain.
use crate::config::Step;
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectKind {
    Cargo,
    Node,
    Go,
    Python,
    Dotnet,
}

impl ProjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectKind::Cargo => "cargo",
            ProjectKind::Node => "node",
            ProjectKind::Go => "go",
            ProjectKind::Python => "python",
            ProjectKind::Dotnet => "dotnet",
        }
    }
}

/// The commands of one detected project; any level may be absent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Commands {
    pub quick: Option<Vec<String>>,
    pub full: Option<Vec<String>>,
    pub build: Option<Vec<String>>,
}

/// One row of the detection table.
pub struct Rule {
    pub kind: ProjectKind,
    /// Returns the marker file that identifies the project, given the file names of a directory.
    pub marker: fn(files: &[String]) -> Option<String>,
    /// Builds the commands for a project found in `dir` of the checkout rooted at `root`.
    pub commands: fn(dir: &Path, root: &Path) -> Commands,
}

pub const RULES: &[Rule] = &[
    Rule {
        kind: ProjectKind::Cargo,
        marker: |files| named(files, &["Cargo.toml"]),
        commands: |_, _| fixed(&["cargo", "check", "--all-targets"], &["cargo", "test"], &["cargo", "build"]),
    },
    Rule { kind: ProjectKind::Node, marker: |files| named(files, &["package.json"]), commands: node_commands },
    Rule {
        kind: ProjectKind::Go,
        marker: |files| named(files, &["go.mod"]),
        commands: |_, _| fixed(&["go", "vet", "./..."], &["go", "test", "./..."], &["go", "build", "./..."]),
    },
    Rule {
        kind: ProjectKind::Python,
        marker: |files| named(files, &["pyproject.toml", "pytest.ini"]),
        commands: |_, _| Commands { quick: None, full: Some(words(&["python", "-m", "pytest"])), build: None },
    },
    Rule {
        kind: ProjectKind::Dotnet,
        marker: |files| with_extension(files, &["sln", "csproj"]),
        commands: |_, _| fixed(&["dotnet", "build"], &["dotnet", "test"], &["dotnet", "build"]),
    },
];

/// Directories that hold dependencies or build output, never a project of their own.
const SKIPPED_DIRECTORIES: [&str; 6] = ["node_modules", "target", "dist", "build", "vendor", ".venv"];

/// A project found in the checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub kind: ProjectKind,
    /// Directory relative to the checkout; empty for the root.
    pub dir: String,
    pub marker: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detection {
    pub projects: Vec<Project>,
    pub quick: Vec<Step>,
    pub full: Vec<Step>,
    pub build: Vec<Step>,
}

/// Looks for marker files at the root of the checkout and in its immediate subdirectories
/// (hidden directories and [`SKIPPED_DIRECTORIES`] excluded). The root comes first, then the
/// subdirectories by name; inside a directory the order is that of [`RULES`].
pub fn detect(root: &Path) -> Detection {
    let mut detection = Detection::default();
    let mut directories = vec![String::new()];
    directories.extend(subdirectories(root));
    for dir in directories {
        let path = if dir.is_empty() { root.to_path_buf() } else { root.join(&dir) };
        let files = file_names(&path);
        for rule in RULES {
            let Some(marker) = (rule.marker)(&files) else { continue };
            let commands = (rule.commands)(&path, root);
            detection.quick.extend(commands.quick.map(|argv| Step { argv, cwd: dir.clone() }));
            detection.full.extend(commands.full.map(|argv| Step { argv, cwd: dir.clone() }));
            detection.build.extend(commands.build.map(|argv| Step { argv, cwd: dir.clone() }));
            detection.projects.push(Project { kind: rule.kind, dir: dir.clone(), marker });
        }
    }
    detection
}

fn subdirectories(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        // `file_type` does not follow links, so a linked directory is never entered.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && !SKIPPED_DIRECTORIES.contains(&name.as_str()))
        .collect();
    names.sort();
    names
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn named(files: &[String], markers: &[&str]) -> Option<String> {
    markers.iter().find(|marker| files.iter().any(|file| file == *marker)).map(|marker| (*marker).to_owned())
}

fn with_extension(files: &[String], extensions: &[&str]) -> Option<String> {
    let matches = |file: &&String| {
        Path::new(file.as_str()).extension().and_then(|found| found.to_str()).is_some_and(|found| extensions.iter().any(|wanted| found.eq_ignore_ascii_case(wanted)))
    };
    files.iter().find(matches).cloned()
}

fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

fn fixed(quick: &[&str], full: &[&str], build: &[&str]) -> Commands {
    Commands { quick: Some(words(quick)), full: Some(words(full)), build: Some(words(build)) }
}

/// Lockfile → package manager, in priority order. No lockfile means npm.
const NODE_LOCKFILES: [(&str, &str); 4] = [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("bun.lockb", "bun"), ("bun.lock", "bun")];

/// Scripts that make a quick check, the first one present wins.
const NODE_QUICK_SCRIPTS: [&str; 2] = ["typecheck", "lint"];

fn node_commands(dir: &Path, root: &Path) -> Commands {
    let manager = package_manager(dir).or_else(|| package_manager(root)).unwrap_or("npm");
    let manifest = fs::read_to_string(dir.join("package.json")).ok().and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok());
    let script = |name: &str| manifest.as_ref().and_then(|manifest| manifest["scripts"][name].as_str()).filter(|script| !script.trim().is_empty());

    let quick = NODE_QUICK_SCRIPTS.iter().find(|name| script(name).is_some()).map(|name| words(&[manager, "run", name]));
    // `npm init` writes a placeholder that only prints an error; that is not a test suite.
    let has_tests = script("test").is_some_and(|script| !script.contains("no test specified"));
    // `bun test` is bun's own runner and ignores the script, so bun goes through `run`.
    let full = has_tests.then(|| if manager == "bun" { words(&[manager, "run", "test"]) } else { words(&[manager, "test"]) });
    let build = script("build").map(|_| words(&[manager, "run", "build"]));
    Commands { quick, full, build }
}

fn package_manager(dir: &Path) -> Option<&'static str> {
    NODE_LOCKFILES.iter().find(|(lockfile, _)| dir.join(lockfile).is_file()).map(|(_, manager)| *manager)
}
