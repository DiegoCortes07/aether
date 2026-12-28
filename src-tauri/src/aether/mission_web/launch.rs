//! Only an opaque endpoint crosses the authenticated terminal channel. The terminal
//! host builds its own command using its own executable, not a path from a proposal.
use std::{ffi::OsString, io::Write, path::PathBuf};

use crate::terminal::protocol::{PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE, TermError};

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum LaunchConfig {
    Blocked,
    Native,
    Bridge { label: String, token_file: PathBuf },
}

impl std::fmt::Debug for LaunchConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Blocked => "Blocked",
            Self::Native => "Native",
            Self::Bridge { .. } => "Bridge(<redacted>)",
        })
    }
}

impl LaunchConfig {
    pub(crate) fn valid(&self) -> bool {
        let hex = |s: &str, size| s.len() == size && s.bytes().all(|c| c.is_ascii_hexdigit());
        match self {
            Self::Bridge { label, token_file } =>
                label.strip_prefix("aether-mcp-").is_some_and(|s| hex(s, 12))
                    && super::mcp_bridge::valid_token_file_path(token_file),
            _ => true,
        }
    }

    pub(super) fn path(&self) -> Option<PathBuf> {
        let Self::Bridge { label, .. } = self else { return None; };
        let root = super::mcp_bridge::private_temp_root().ok()?;
        self.valid().then(|| root.join(format!("{label}-mission.json")))
    }

    pub(crate) fn configure(
        &self, program: &str, args: &mut Vec<OsString>, env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<(OsString, OsString)>, TermError> {
        if !self.valid() { return Err(TermError::bad_request()); }
        match (self, program) {
            (Self::Blocked, PROGRAM_CODEX) => args.extend(["-c".into(), "web_search=disabled".into()]),
            (Self::Native, PROGRAM_CODEX) => args.extend(["-c".into(), "web_search=\"live\"".into()]),
            (Self::Blocked, PROGRAM_CLAUDE) =>
                args.extend(["--disallowedTools".into(), "WebSearch,WebFetch".into()]),
            (Self::Bridge { .. }, PROGRAM_CLAUDE) =>
                args.extend(["--mcp-config".into(), self.path().unwrap().into_os_string()]),
            (Self::Blocked, PROGRAM_OPENCODE) => {
                // A per-process restriction, not a rewrite of the user's saved configuration.
                if env("OPENCODE_CONFIG_CONTENT").is_some() {
                    return Err(TermError::new("web_config_conflict",
                        "AETHER no puede restringir esta configuración de OpenCode. Elige otro agente."));
                }
                let deny = serde_json::json!({"permission":{
                    "webfetch":"deny", "websearch":"deny", "codesearch":"deny"
                }});
                return Ok(vec![("OPENCODE_CONFIG_CONTENT".into(), deny.to_string().into())]);
            }
            (Self::Bridge { .. }, PROGRAM_OPENCODE) => {
                if env("OPENCODE_CONFIG").is_some() || env("OPENCODE_CONFIG_CONTENT").is_some() {
                    return Err(TermError::new("web_config_conflict",
                        "Ya hay una configuración de OpenCode; AETHER no la reemplazó. Elige otro agente o solo local."));
                }
                return Ok(vec![("OPENCODE_CONFIG".into(), self.path().unwrap().into_os_string())]);
            }
            _ => return Err(TermError::launch_unsupported()),
        }
        Ok(Vec::new())
    }

    /// Called by the terminal host only after argument validation. Never follow or
    /// replace an existing file. Windows CLIs need a file instead of inline JSON.
    pub(crate) fn prepare(&self, program: &str) -> std::io::Result<()> {
        let Self::Bridge { label, token_file } = self else { return Ok(()); };
        let path = self.path().ok_or(std::io::ErrorKind::InvalidInput)?;
        let exe = std::env::current_exe()?;
        let config = match program {
            PROGRAM_CLAUDE => super::mcp_bridge::mcp_config(&exe, label, token_file),
            PROGRAM_OPENCODE => serde_json::json!({"mcp":{"aether":{
                "type":"local", "enabled":true,
                "command":[exe, super::mcp_bridge::FLAG, "--pipe", label, "--token-file", token_file]
            }}}),
            _ => return Err(std::io::ErrorKind::InvalidInput.into()),
        };
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        open.open(path)?.write_all(config.to_string().as_bytes())
    }
}
