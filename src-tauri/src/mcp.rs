//! MCP servers (C6): configuration, a contained stdio client and a registry with lifecycle.
pub mod config;
mod client;
#[cfg(test)]
pub(crate) mod tests;

pub use client::ToolInfo;

/// Unicode format characters that hide what a text says (bidi controls, zero-width, soft hyphen, tags, BOM).
pub(crate) fn invisible(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{180B}'..='\u{180F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FFA0}'
        | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0100}'..='\u{E01EF}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// Text that came from a server, made safe to show or to put in a prompt: credentials redacted, controls and newlines
/// turned into one space, invisible characters dropped, whitespace collapsed, and cut to `max` characters.
pub fn sanitize(text: &str, max: usize) -> String {
    let redacted = crate::assistant::redact(text);
    let spaced: String = redacted.chars().filter(|c| !invisible(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Text exactly as it is, for a card the user decides on: nothing collapsed or cut, and every control, invisible or
/// line-separator character written as `\u{XXXX}` so it can be seen instead of acting on the terminal.
pub fn show_exact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || invisible(c) || matches!(c, '\u{2028}' | '\u{2029}') { out.push_str(&format!("\\u{{{:X}}}", c as u32)); } else { out.push(c); }
    }
    out
}

/// A tool name a server may list: printable, no whitespace or separator, so it is safe to show and to call by name.
pub fn valid_tool_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.chars().any(|c| c.is_control() || c.is_whitespace() || invisible(c) || c == ':')
}
pub use config::{Config, ServerConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError(String);

impl McpError {
    pub(crate) fn new(message: impl Into<String>) -> Self { Self(message.into()) }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}

impl std::error::Error for McpError {}

pub type Result<T> = std::result::Result<T, McpError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub enabled: bool,
    pub alive: bool,
    /// It was running and its process ended on its own (until it is started, stopped or restarted again).
    pub crashed: bool,
    pub tools: Vec<String>,
}

/// The only host variables a server sees without the user opting in: what a program needs to run at all.
#[cfg(windows)]
pub const ENV_ALLOWLIST: [&str; 8] = ["PATH", "PATHEXT", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP"];
#[cfg(not(windows))]
pub const ENV_ALLOWLIST: [&str; 4] = ["PATH", "HOME", "LANG", "TMPDIR"];

/// Environment names are case-insensitive on Windows only.
fn same_name(a: &str, b: &str) -> bool { if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b } }

/// The whole environment of a server: the allowlist from the host, the host names the user listed in `inherit_env`, and
/// the values the user gave in `env` (which win). Nothing else, so the keys of Aether never reach a server by accident.
fn build_env(host: &[(String, String)], config: &ServerConfig) -> Vec<(String, String)> {
    let ServerConfig { env: values, inherit_env, .. } = config;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |name: &str, value: &str| {
        out.retain(|(n, _)| !same_name(n, name));
        out.push((name.to_string(), value.to_string()));
    };
    for (name, value) in host {
        if ENV_ALLOWLIST.iter().chain(inherit_env.iter().map(String::as_str).collect::<Vec<_>>().iter()).any(|allowed| same_name(allowed, name)) {
            put(name, value);
        }
    }
    for (name, value) in values { put(name, value); }
    out
}

/// The environment of this process as a list, for `Registry::new`.
/// Variables that are not valid Unicode are left out: they cannot be a name or a value the user listed.
pub fn process_env() -> Vec<(String, String)> {
    std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).collect()
}

/// Configured servers and the ones running. Dropping it terminates every child.
pub struct Registry {
    config: Config,
    host_env: Vec<(String, String)>,
    running: std::collections::BTreeMap<String, client::Client>,
    /// Servers whose process ended without being stopped.
    crashed: std::collections::BTreeSet<String>,
}

impl Registry {
    pub fn new(config: Config, host_env: Vec<(String, String)>) -> Self {
        Self { config, host_env, running: Default::default(), crashed: Default::default() }
    }

    /// An invalid file is an error and no registry exists, so no server can start.
    pub fn load(path: &std::path::Path, host_env: Vec<(String, String)>) -> Result<Self> {
        Ok(Self::new(config::load(path)?, host_env))
    }

    fn configured(&self, server: &str) -> Result<&ServerConfig> {
        let config = self.config.servers.get(server).ok_or_else(|| McpError::new(format!("el servidor `{server}` no está configurado")))?;
        if !config.enabled { return Err(McpError::new(format!("el servidor `{server}` está deshabilitado"))); }
        Ok(config)
    }

    /// Starts the server unless it already runs. Only a configured, enabled server can start.
    pub fn start(&mut self, server: &str) -> Result<()> {
        let config = self.configured(server)?.clone();
        if self.running.get_mut(server).is_some_and(|c| c.is_alive()) { return Ok(()); }
        self.running.remove(server);
        self.crashed.remove(server);
        let client = client::Client::start(&config, build_env(&self.host_env, &config))
            .map_err(|e| McpError::new(format!("servidor `{server}`: {e}")))?;
        self.running.insert(server.to_string(), client);
        Ok(())
    }

    pub fn stop(&mut self, server: &str) {
        self.running.remove(server);
        self.crashed.remove(server);
    }

    pub fn restart(&mut self, server: &str) -> Result<()> {
        self.configured(server)?;
        self.stop(server);
        self.start(server)
    }

    pub fn stop_all(&mut self) {
        self.running.clear();
        self.crashed.clear();
    }

    /// Adopts a configuration read again from the file (C6 S6). A server that is gone, disabled or launched differently
    /// stops; one that only changed its allowlist or description keeps running. Allowlists apply from here on.
    pub fn reconfigure(&mut self, config: Config) {
        let launch = |s: &ServerConfig| ServerConfig { description: String::new(), read_only_allowlist: Vec::new(), ..s.clone() };
        let stale: Vec<String> = self.running.keys()
            .filter(|name| !config.servers.get(*name).is_some_and(|new| new.enabled && self.config.servers.get(*name).is_some_and(|old| launch(old) == launch(new))))
            .cloned().collect();
        for name in stale { self.running.remove(&name); }
        self.crashed.retain(|name| config.servers.get(name).is_some_and(|s| s.enabled));
        self.config = config;
    }

    /// Config side only; persisting it is the caller's job. Disabling stops the server.
    pub fn set_enabled(&mut self, server: &str, enabled: bool) -> Result<()> {
        let config = self.config.servers.get_mut(server).ok_or_else(|| McpError::new(format!("el servidor `{server}` no está configurado")))?;
        config.enabled = enabled;
        if !enabled { self.stop(server); }
        Ok(())
    }

    pub fn config(&self) -> &Config { &self.config }

    /// Never starts anything: a server that is not running lists no tools.
    pub fn list_servers(&mut self) -> Vec<ServerInfo> {
        let names: Vec<String> = self.config.servers.keys().cloned().collect();
        names
            .into_iter()
            .map(|name| {
                let was_running = self.running.contains_key(&name);
                let alive = self.running.get_mut(&name).is_some_and(|c| c.is_alive());
                if !alive { self.running.remove(&name); }
                if was_running && !alive { self.crashed.insert(name.clone()); }
                let tools = self.running.get(&name).map(|c| c.tools.iter().map(|t| t.name.clone()).collect()).unwrap_or_default();
                ServerInfo { enabled: self.config.servers[&name].enabled, crashed: self.crashed.contains(&name), name, alive, tools }
            })
            .collect()
    }

    pub fn tools(&mut self, server: &str) -> Result<Vec<ToolInfo>> {
        self.start(server)?;
        Ok(self.running.get(server).map(|c| c.tools.clone()).unwrap_or_default())
    }

    pub fn call(&mut self, server: &str, tool: &str, arguments: serde_json::Value) -> Result<serde_json::Value> {
        if tool.is_empty() || tool.len() > 128 { return Err(McpError::new("nombre de herramienta inválido")); }
        self.start(server)?;
        let result = self.running.get_mut(server).ok_or_else(|| McpError::new("el servidor no está en marcha"))?.call(tool, arguments);
        if self.running.get_mut(server).is_some_and(|c| !c.is_alive()) {
            self.running.remove(server);
            self.crashed.insert(server.to_string());
        }
        result
    }

    pub fn pid(&self, server: &str) -> Option<u32> { self.running.get(server).map(|c| c.pid()) }
}
