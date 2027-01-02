//! A small grammar for project tasks, separate from the verification allowlist.
//! No model-supplied executable path, shell string, environment or redirection.
use super::Kind;
use super::git::{Action, Selection};
use crate::verify::{allowlist::Program, exec};
use std::{io::Read, path::{Path, PathBuf}, process::Command};

const INVALID: &str = "Usa un comando de servidor, compilación o Git admitido, sin shell ni operadores. Para Git: git switch rama, git pull, git add, git commit o git merge rama. Indica los archivos en paths y el mensaje del commit en message. Para cualquier otro comando local (scripts, CLI, python, etc.), usa run_operation.";
const MANIFEST: &str = "No pude verificar el archivo o el script en esa carpeta. Revisa la carpeta y los scripts del proyecto.";
const AFTER: &str = "after solo admite continue (sigues con la tarea) o leave (lo dejas en marcha).";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Recipe {
    pub(super) kind: Kind,
    program: String,
    pub(super) args: Vec<String>,
    pub(super) git: Option<Action>,
    /// Left on its own: only its lines show in the chat, and none of them brings the model back.
    pub(super) leave: bool,
}

fn port(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<u16>().is_ok_and(|n| n != 0)
}

impl Recipe {
    pub(super) fn from_args(args: &serde_json::Value) -> Result<Self, String> {
        let fields = args.as_object().ok_or("Faltan folder y command.")?;
        let line = args["command"].as_str().ok_or("Falta command.")?;
        if let Some(unknown) = fields.keys().find(|k| !matches!(k.as_str(), "folder" | "command" | "paths" | "message" | "after")) {
            return Err(format!("parámetro no admitido «{}» en project_process (solo se aceptan folder, command, paths, message y after). {INVALID}", crate::assistant::clean(unknown, 40)));
        }
        let leave = match args["after"].as_str() {
            Some("leave") => true,
            Some("continue") => false,
            None if args["after"].is_null() => false,
            _ => return Err(AFTER.into()),
        };
        if matches!(line, "git add" | "git commit") {
            let files = Selection::parse(line, fields.get("paths"), fields.get("message"))?;
            return Ok(Self { kind: Kind::Git, program: "git".into(), args: Vec::new(), git: Some(Action::Files(files)), leave });
        }
        if fields.contains_key("paths") || fields.contains_key("message") {
            return Err(format!("paths y message solo se usan con «git add» o «git commit». {INVALID}"));
        }
        Ok(Self { leave, ..Self::parse(line)? })
    }

    pub(super) fn parse(line: &str) -> Result<Self, String> {
        if line.len() > 300 || line.chars().any(char::is_control) { return Err(INVALID.into()); }
        let words: Vec<_> = line.split_ascii_whitespace().collect();
        let Some((&program, args)) = words.split_first() else { return Err(INVALID.into()); };
        let (kind, args, git) = match (program, args) {
            ("git", ["switch", branch]) if super::git::branch_shape(branch) => (Kind::Git, Vec::new(), Some(Action::Switch((*branch).into()))),
            ("git", ["pull"]) => (Kind::Git, Vec::new(), Some(Action::Pull)),
            ("git", ["merge", branch]) if super::git::branch_shape(branch) && !branch.starts_with("refs/") =>
                (Kind::Git, Vec::new(), Some(Action::Merge((*branch).into()))),
            ("npm" | "pnpm" | "yarn" | "bun", _) => {
                let rest = args.strip_prefix(&["run"]).unwrap_or(args);
                let Some((&script, options)) = rest.split_first() else { return Err(INVALID.into()); };
                let kind = match script {
                    "dev" | "start" | "serve" | "preview" => Kind::Server,
                    "build" => Kind::Build,
                    _ => return Err(INVALID.into()),
                };
                let mut argv = vec!["run", script];
                if !options.is_empty() {
                    let ["--port", value] = options.strip_prefix(&["--"]).unwrap_or(options) else {
                        return Err(INVALID.into());
                    };
                    if kind != Kind::Server || !port(value) { return Err(INVALID.into()); }
                    if program == "npm" { argv.push("--"); }
                    argv.extend(["--port", *value]);
                }
                (kind, argv, None)
            }
            ("node", ["server.js" | "server.mjs" | "app.js" | "index.js"]) => (Kind::Server, args.to_vec(), None),
            ("cargo", ["run"] | ["run", "--release"]) |
            ("go", ["run", "."]) | ("dotnet", ["run"]) => (Kind::Server, args.to_vec(), None),
            ("cargo", ["build"] | ["build", "--release"] | ["build", "--workspace"]) |
            ("go", ["build"] | ["build", "." | "./..."]) |
            ("dotnet", ["build"] | ["build", "-c", "Debug" | "Release"]) => (Kind::Build, args.to_vec(), None),
            ("python" | "python3", ["-m", "http.server"] | ["-m", "http.server", _]) => {
                let number = args.get(2).copied().unwrap_or("8000");
                if !port(number) { return Err(INVALID.into()); }
                // Without -u the line that says it serves stays in its buffer, and -I ignores PYTHONUNBUFFERED.
                (Kind::Server, vec!["-I", "-u", "-m", "http.server", number, "--bind", "127.0.0.1"], None)
            }
            _ => return Err(INVALID.into()),
        };
        Ok(Self { kind, program: program.into(), args: args.into_iter().map(str::to_owned).collect(), git, leave: false })
    }

    pub(super) fn display(&self) -> String {
        if let Some(action) = &self.git { return action.display(); }
        std::iter::once(self.program.as_str()).chain(self.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
    }

    /// In particular, never let npm walk upwards into a different project's package.json.
    pub(super) fn fingerprint(&self, cwd: &Path) -> Result<Vec<u8>, String> {
        if self.git.is_some() { return Ok(Vec::new()); }
        let file = match self.program.as_str() {
            "npm" | "pnpm" | "yarn" | "bun" => "package.json",
            "node" => self.args[0].as_str(),
            "cargo" => "Cargo.toml",
            "go" => "go.mod",
            _ => return Ok(Vec::new()),
        };
        let path = cwd.join(file);
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) { return Err(MANIFEST.into()); }
        let mut bytes = Vec::new();
        const MAX: usize = 1024 * 1024;
        std::fs::File::open(&path).map_err(|_| MANIFEST)?.take((MAX + 1) as u64)
            .read_to_end(&mut bytes).map_err(|_| MANIFEST)?;
        if bytes.len() > MAX { return Err(MANIFEST.into()); }
        if file == "package.json" {
            let package: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| MANIFEST)?;
            let script = self.args[1].as_str();
            if !package["scripts"][script].as_str().is_some_and(|s| !s.trim().is_empty()) {
                return Err(format!("No hay script «{script}» en package.json de esa carpeta."));
            }
        }
        Ok(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().to_vec())
    }

    pub(super) fn resolve(&self, root: &Path) -> Result<PathBuf, String> {
        let path = std::env::var("PATH").unwrap_or_default();
        if self.git.is_some() { return super::git::executable(&path, root); }
        let known = match self.program.as_str() {
            "cargo" => Some(Program::Cargo),
            "npm" => Some(Program::Npm),
            "pnpm" => Some(Program::Pnpm),
            "node" => Some(Program::Node),
            "go" => Some(Program::Go),
            "dotnet" => Some(Program::Dotnet),
            _ => None,
        };
        let file = if let Some(program) = known {
            exec::resolve_program(program, &path, &[root])
        } else {
            // Only literal tool names from the grammar above, never the working directory.
            #[cfg(windows)]
            let names: &[&str] = match self.program.as_str() {
                "python" | "python3" => &["python.exe", "python3.exe"],
                "yarn" => &["yarn.exe", "yarn.cmd"],
                "bun" => &["bun.exe"],
                _ => &[],
            };
            #[cfg(unix)]
            let names = &[self.program.as_str()];
            exec::resolve_in_path(names, &path, &[root])
        };
        file.filter(|path| exec::safe_executable(path, root))
            .ok_or_else(|| format!("No encontré «{}» en el PATH fuera del repositorio.", self.program))
    }

    pub(super) fn command(&self, path: &Path, cwd: &Path, root: &Path) -> Result<Command, String> {
        let spec = exec::Spec {
            program: path.to_owned(), args: self.args.clone(), cwd: cwd.to_owned(),
            scratch: super::super::edit::run::default_scratch_dir(), target_dir: None,
            host_env: crate::verify::runtime::host_env_now(), timeout: exec::DEFAULT_TIMEOUT,
            forbidden: vec![root.to_owned()],
        };
        let tmp = spec.scratch.join("tmp");
        if exec::real_location_problem(&tmp).is_some() || std::fs::create_dir_all(&tmp).is_err() {
            return Err("No pude preparar la carpeta temporal local.".into());
        }
        let mut command = Command::new(path);
        command.current_dir(cwd).args(&self.args).env_clear().envs(exec::build_env(&spec));
        command.env("COREPACK_ENABLE_NETWORK", "0").env("GIT_TERMINAL_PROMPT", "0");
        if self.kind == Kind::Server { command.env("HOST", "127.0.0.1").env("BROWSER", "none"); }
        Ok(command)
    }
}
