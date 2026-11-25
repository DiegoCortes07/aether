//! The optional per-repository file `.aether/project.json`.
//!
//! Every key is optional, but nothing is tolerated silently: a syntax error, a wrong type, an
//! unknown key or a step that would leave the checkout is an error naming the file and the key.
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, io, path::Path};

/// Location of the file, relative to the top level of a checkout.
pub const CONFIG_FILE: &str = ".aether/project.json";

/// How a branch is brought up to date with the base before it is integrated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strategy {
    #[default]
    Merge,
    Rebase,
}

/// One verification command: a program with its arguments, run without a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Program followed by its arguments; never empty.
    pub argv: Vec<String>,
    /// Directory relative to the checkout, `/`-separated; empty means the checkout root.
    pub cwd: String,
}

impl Step {
    pub fn new(argv: &[&str], cwd: &str) -> Self {
        Step { argv: argv.iter().map(|part| (*part).to_owned()).collect(), cwd: cwd.to_owned() }
    }

    /// The directory as shown to the user: `.` for the checkout root.
    pub fn cwd_label(&self) -> &str {
        if self.cwd.is_empty() {
            "."
        } else {
            &self.cwd
        }
    }

    /// The command as one line, with double quotes around arguments that contain spaces.
    pub fn command_line(&self) -> String {
        command_line(&self.argv)
    }
}

pub fn command_line(argv: &[String]) -> String {
    let quoted: Vec<String> = argv
        .iter()
        .map(|part| if part.is_empty() || part.contains(char::is_whitespace) { format!("\"{part}\"") } else { part.clone() })
        .collect();
    quoted.join(" ")
}

/// The `verify` section. `None` for a level means "not configured: use the detected steps".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerifyConfig {
    pub quick: Option<Vec<Step>>,
    pub full: Option<Vec<Step>>,
    pub env: BTreeMap<String, String>,
    pub timeout_secs: Option<u64>,
    pub cache: Option<bool>,
}

/// The `build` section. `None` for `steps` means "not configured: use the detected build steps".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildConfig {
    pub steps: Option<Vec<Step>>,
    pub env: BTreeMap<String, String>,
    pub timeout_secs: Option<u64>,
    pub cache: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectConfig {
    pub base: Option<String>,
    pub strategy: Strategy,
    pub verify: VerifyConfig,
    pub build: BuildConfig,
    /// Extra directories (names or relative paths) whose ignored contents can be regenerated,
    /// so they never keep a worktree from being removed.
    pub regenerable: Vec<String>,
}

/// Reads the config of the checkout whose top level is `checkout`. A missing file is the
/// default config; anything else that is wrong is an error naming the file.
pub fn load(checkout: &Path) -> Result<ProjectConfig, String> {
    let path = checkout.join(CONFIG_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ProjectConfig::default()),
        Err(error) => return Err(format!("{}: no se pudo leer: {error}", path.display())),
    };
    parse(&text).map_err(|problem| format!("{}: {problem}", path.display()))
}

/// Parses the text of a config file. The error describes the problem without naming a file.
pub fn parse(text: &str) -> Result<ProjectConfig, String> {
    // Windows PowerShell 5.1 writes a byte order mark that JSON does not allow.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let document: Value = serde_json::from_str(text).map_err(|error| format!("JSON inválido: {error}"))?;
    let root = object(&document, "el documento")?;
    known_keys(root, "", &["base", "integrate", "verify", "build"])?;

    let mut config = ProjectConfig::default();
    if let Some(value) = root.get("base") {
        let base = value.as_str().map(str::trim).filter(|base| !base.is_empty());
        config.base = Some(base.ok_or("\"base\" debe ser el nombre de una rama (texto no vacío)")?.to_owned());
    }
    if let Some(value) = root.get("integrate") {
        let integrate = object(value, "\"integrate\"")?;
        known_keys(integrate, "integrate.", &["strategy", "regenerable"])?;
        if let Some(value) = integrate.get("strategy") {
            config.strategy = match value.as_str() {
                Some("merge") => Strategy::Merge,
                Some("rebase") => Strategy::Rebase,
                _ => return Err(format!("\"integrate.strategy\" debe ser \"merge\" o \"rebase\", no {value}")),
            };
        }
        if let Some(value) = integrate.get("regenerable") {
            let list = value.as_array().ok_or("\"integrate.regenerable\" debe ser una lista de nombres de directorio o rutas relativas")?;
            for (index, value) in list.iter().enumerate() {
                let key = format!("integrate.regenerable[{index}]");
                let text = value.as_str().ok_or_else(|| format!("\"{key}\" debe ser un texto"))?;
                let path = relative_dir(text).map_err(|problem| format!("\"{key}\": {problem}"))?;
                if path.is_empty() {
                    return Err(format!("\"{key}\" debe nombrar un directorio"));
                }
                config.regenerable.push(path);
            }
        }
    }
    if let Some(value) = root.get("verify") {
        config.verify = verify(object(value, "\"verify\"")?)?;
    }
    if let Some(value) = root.get("build") {
        config.build = build(object(value, "\"build\"")?)?;
    }
    Ok(config)
}

fn verify(section: &Map<String, Value>) -> Result<VerifyConfig, String> {
    known_keys(section, "verify.", &["quick", "full", "env", "timeoutSecs", "cache"])?;
    Ok(VerifyConfig {
        quick: section.get("quick").map(|value| steps(value, "verify.quick")).transpose()?,
        full: section.get("full").map(|value| steps(value, "verify.full")).transpose()?,
        env: parse_env(section, "verify")?,
        timeout_secs: parse_timeout_secs(section, "verify")?,
        cache: parse_cache(section, "verify")?,
    })
}

fn build(section: &Map<String, Value>) -> Result<BuildConfig, String> {
    known_keys(section, "build.", &["steps", "env", "timeoutSecs", "cache"])?;
    Ok(BuildConfig {
        steps: section.get("steps").map(|value| steps(value, "build.steps")).transpose()?,
        env: parse_env(section, "build")?,
        timeout_secs: parse_timeout_secs(section, "build")?,
        cache: parse_cache(section, "build")?,
    })
}

fn parse_env(section: &Map<String, Value>, prefix: &str) -> Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    if let Some(value) = section.get("env") {
        for (name, value) in object(value, &format!("\"{prefix}.env\""))? {
            let text = value.as_str().ok_or_else(|| format!("\"{prefix}.env.{name}\" debe ser un texto"))?;
            if name.is_empty() || name.contains('=') {
                return Err(format!("\"{prefix}.env.{name}\" no es un nombre de variable válido"));
            }
            env.insert(name.clone(), text.to_owned());
        }
    }
    Ok(env)
}

fn parse_timeout_secs(section: &Map<String, Value>, prefix: &str) -> Result<Option<u64>, String> {
    match section.get("timeoutSecs") {
        None => Ok(None),
        Some(value) => {
            let seconds = value.as_u64().filter(|seconds| *seconds > 0);
            Ok(Some(seconds.ok_or_else(|| format!("\"{prefix}.timeoutSecs\" debe ser un número entero de segundos mayor que 0"))?))
        }
    }
}

fn parse_cache(section: &Map<String, Value>, prefix: &str) -> Result<Option<bool>, String> {
    match section.get("cache") {
        None => Ok(None),
        Some(value) => Ok(Some(value.as_bool().ok_or_else(|| format!("\"{prefix}.cache\" debe ser true o false"))?)),
    }
}

fn steps(value: &Value, key: &str) -> Result<Vec<Step>, String> {
    let list = value.as_array().ok_or_else(|| format!("\"{key}\" debe ser una lista de pasos"))?;
    list.iter().enumerate().map(|(index, value)| step(value, &format!("{key}[{index}]"))).collect()
}

fn step(value: &Value, key: &str) -> Result<Step, String> {
    let fields = value.as_object().ok_or_else(|| format!("\"{key}\" debe ser un objeto con \"run\""))?;
    known_keys(fields, &format!("{key}."), &["run", "cwd"])?;
    let argv = match fields.get("run") {
        Some(Value::String(text)) => split_command(text).map_err(|problem| format!("\"{key}.run\": {problem}"))?,
        Some(Value::Array(parts)) if !parts.is_empty() => parts
            .iter()
            .map(|part| part.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("\"{key}.run\" debe contener solo textos"))?,
        _ => return Err(format!("\"{key}.run\" debe ser un comando: un texto o una lista de textos no vacía")),
    };
    if argv[0].trim().is_empty() {
        return Err(format!("\"{key}.run\" no nombra ningún programa"));
    }
    let cwd = match fields.get("cwd") {
        None => String::new(),
        Some(value) => {
            let text = value.as_str().ok_or_else(|| format!("\"{key}.cwd\" debe ser un texto"))?;
            relative_dir(text).map_err(|problem| format!("\"{key}.cwd\": {problem}"))?
        }
    };
    Ok(Step { argv, cwd })
}

/// Splits a command on whitespace. A `"double quoted"` segment keeps its spaces and may sit in
/// the middle of a word (`--format="a b"`). There is no escaping, expansion or shell syntax.
pub fn split_command(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut in_quotes = false;
    for character in text.chars() {
        match character {
            '"' => {
                in_quotes = !in_quotes;
                in_word = true;
            }
            _ if character.is_whitespace() && !in_quotes => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            _ => {
                word.push(character);
                in_word = true;
            }
        }
    }
    if in_quotes {
        return Err("hay una comilla doble sin cerrar".to_owned());
    }
    if in_word {
        words.push(word);
    }
    if words.is_empty() {
        return Err("el comando está vacío".to_owned());
    }
    Ok(words)
}

/// Normalizes a directory relative to the checkout to `a/b` form, refusing anything that could
/// leave it: absolute paths, drive letters and `..`.
fn relative_dir(text: &str) -> Result<String, String> {
    let outside = "debe ser un directorio relativo dentro del checkout (sin rutas absolutas ni \"..\")";
    if text.starts_with(['/', '\\']) || text.contains(':') {
        return Err(outside.to_owned());
    }
    let mut parts = Vec::new();
    for part in text.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(outside.to_owned()),
            part => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{what} debe ser un objeto JSON"))
}

fn known_keys(map: &Map<String, Value>, prefix: &str, known: &[&str]) -> Result<(), String> {
    match map.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("clave desconocida \"{prefix}{key}\" (claves válidas: {})", known.join(", "))),
        None => Ok(()),
    }
}
