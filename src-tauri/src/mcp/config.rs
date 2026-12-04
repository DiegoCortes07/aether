//! `<data_root>/mcp-servers.json`: written by the user, never by the model. Parsed strictly; a missing file means no
//! servers, a file that is corrupt or invalid is an error that names the problem, and then no server starts.
use std::{collections::BTreeMap, path::{Path, PathBuf}};

use serde::Deserialize;

use super::{McpError, Result};

pub const MAX_FILE_BYTES: u64 = 256 * 1024;
pub const MAX_SERVERS: usize = 32;
const MAX_ARGS: usize = 64;
const MAX_ARG_LEN: usize = 4096;
const MAX_VARS: usize = 64;
const MAX_VAR_VALUE: usize = 4096;
const MAX_ALLOWLIST: usize = 256;
const MAX_TOOL_NAME: usize = 128;
const MAX_COMMAND_LEN: usize = 1024;
const MAX_DESCRIPTION: usize = 200;
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const MAX_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Stdio,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// A server is off until the user turns it on.
    #[serde(default)]
    pub enabled: bool,
    /// What the server is for, in the user's words: the only thing about it the prompt carries every turn.
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_transport")]
    pub transport: Transport,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// Values the user hands to the server explicitly.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Names of host variables the user lets the server inherit explicitly.
    #[serde(default)]
    pub inherit_env: Vec<String>,
    /// Tools the user vouches for as read-only. Nothing else is trusted, whatever the server says about itself.
    #[serde(default)]
    pub read_only_allowlist: Vec<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

fn default_transport() -> Transport { Transport::Stdio }

impl ServerConfig {
    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub servers: BTreeMap<String, ServerConfig>,
}

/// `<data_root>/mcp-servers.json`; `None` when the platform has no data root.
pub fn default_path() -> Option<PathBuf> {
    crate::platform_paths::data_root().map(|root| root.join("mcp-servers.json"))
}

/// A missing file is an empty configuration. Anything else that is wrong is an error.
pub fn load(path: &Path) -> Result<Config> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(McpError::new(format!("no se pudo leer mcp-servers.json ({})", e.kind()))),
    };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(McpError::new(format!("mcp-servers.json no es un archivo válido de hasta {} KiB", MAX_FILE_BYTES / 1024)));
    }
    let bytes = std::fs::read(path).map_err(|e| McpError::new(format!("no se pudo leer mcp-servers.json ({})", e.kind())))?;
    parse(&bytes)
}

/// The user's typed `/mcp enable|disable`: sets `enabled` of one server in the file and returns what it was. Every other
/// field is kept as it is. A file that is invalid, or a server it does not have, is an error and nothing is written. The
/// write is a temporary file next to the real one, renamed over it (a crash leaves the old file); an unchanged value
/// writes nothing. Only the user's own command may call this: no tool of the model reaches it.
pub fn set_enabled(path: &Path, server: &str, enabled: bool) -> Result<bool> {
    let config = load(path)?;
    let before = config.servers.get(server).ok_or_else(|| McpError::new(format!("el servidor `{server}` no está en mcp-servers.json")))?.enabled;
    if before == enabled { return Ok(before); }
    let io = |e: std::io::Error| McpError::new(format!("no se pudo escribir mcp-servers.json ({})", e.kind()));
    let mut document: serde_json::Value = serde_json::from_slice(&std::fs::read(path).map_err(io)?).map_err(|e| McpError::new(format!("mcp-servers.json inválido: {e}")))?;
    let entry = document.get_mut("servers").and_then(|s| s.get_mut(server)).and_then(|s| s.as_object_mut())
        .ok_or_else(|| McpError::new("mcp-servers.json inválido: forma inesperada"))?;
    entry.insert("enabled".into(), serde_json::Value::Bool(enabled));
    let text = serde_json::to_string_pretty(&document).map_err(|e| McpError::new(e.to_string()))?;
    parse(text.as_bytes())?;
    let temporary = path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    };
    write().map_err(|e| { let _ = std::fs::remove_file(&temporary); io(e) })?;
    Ok(before)
}

pub fn parse(bytes: &[u8]) -> Result<Config> {
    let config: Config = serde_json::from_slice(bytes).map_err(|e| McpError::new(format!("mcp-servers.json inválido: {e}")))?;
    validate(&config)?;
    Ok(config)
}

fn invalid(name: &str, problem: &str) -> McpError {
    McpError::new(format!("mcp-servers.json inválido: servidor `{name}`: {problem}"))
}

pub fn valid_server_name(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn valid_var_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 128
        && bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate(config: &Config) -> Result<()> {
    if config.servers.len() > MAX_SERVERS {
        return Err(McpError::new(format!("mcp-servers.json inválido: más de {MAX_SERVERS} servidores")));
    }
    for (name, server) in &config.servers {
        let ServerConfig { description, command, args, cwd, env: values, inherit_env, read_only_allowlist, timeout_secs, .. } = server;
        if !valid_server_name(name) {
            return Err(McpError::new(format!("mcp-servers.json inválido: el nombre `{}` no cumple [a-z0-9_-]{{1,32}}", name.chars().take(40).collect::<String>())));
        }
        if description.chars().count() > MAX_DESCRIPTION || description.contains('\0') {
            return Err(invalid(name, "`description` demasiado larga"));
        }
        if command.trim().is_empty() || command.len() > MAX_COMMAND_LEN || command.contains('\0') {
            return Err(invalid(name, "`command` vacío o demasiado largo"));
        }
        if args.len() > MAX_ARGS || args.iter().any(|a| a.len() > MAX_ARG_LEN || a.contains('\0')) {
            return Err(invalid(name, "`args` excede los límites"));
        }
        if let Some(cwd) = cwd {
            if cwd.as_os_str().is_empty() || cwd.as_os_str().len() > MAX_COMMAND_LEN || cwd.to_string_lossy().contains('\0') {
                return Err(invalid(name, "`cwd` inválido"));
            }
        }
        if values.len() > MAX_VARS || inherit_env.len() > MAX_VARS {
            return Err(invalid(name, "demasiadas variables en `env` o `inherit_env`"));
        }
        if values.iter().any(|(k, v)| !valid_var_name(k) || v.len() > MAX_VAR_VALUE || v.contains('\0')) {
            return Err(invalid(name, "`env` tiene un nombre o un valor inválido"));
        }
        if inherit_env.iter().any(|k| !valid_var_name(k)) {
            return Err(invalid(name, "`inherit_env` tiene un nombre inválido"));
        }
        if read_only_allowlist.len() > MAX_ALLOWLIST || read_only_allowlist.iter().any(|t| t.is_empty() || t.len() > MAX_TOOL_NAME || t.contains('\0')) {
            return Err(invalid(name, "`read_only_allowlist` inválida"));
        }
        if let Some(secs) = timeout_secs {
            if !(1..=MAX_TIMEOUT_SECS).contains(secs) {
                return Err(invalid(name, &format!("`timeout_secs` debe estar entre 1 y {MAX_TIMEOUT_SECS}")));
            }
        }
    }
    Ok(())
}
