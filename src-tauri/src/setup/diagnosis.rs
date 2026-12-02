//! Step 1: what this machine has (read only: it stats files and asks Engram's loopback port, nothing is started).
use super::Env;
use crate::assistant::availability::{self, Host};
use std::path::PathBuf;

pub(crate) const ENGRAM_ADDRESS: &str = "127.0.0.1:7437";

pub(crate) struct Finding {
    pub name: &'static str,
    pub found: bool,
    pub detail: String,
}

fn on_path(cli: &str, host: &Host) -> Option<PathBuf> {
    let names = availability::executables(cli);
    host.path.iter().find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
}

fn cli(name: &'static str, found: bool, session: Option<bool>) -> Finding {
    let detail = match (found, session) {
        (false, _) => "no encontrado",
        (true, Some(true)) => "instalado · sesión iniciada",
        (true, Some(false)) => "instalado · sin sesión",
        (true, None) => "instalado",
    };
    Finding { name, found, detail: detail.to_owned() }
}

pub(crate) fn diagnose(env: &Env) -> Vec<Finding> {
    let h = &env.host;
    let claude = availability::claude_cli(h);
    let codex = availability::codex_cli(h);
    let engram = (env.engram_up)();
    vec![
        cli("claude", claude, claude.then(|| availability::claude_session(h))),
        cli("codex", codex, codex.then(|| availability::codex_session(h))),
        cli("opencode", on_path("opencode", h).is_some(), None),
        cli("agy", availability::agy_cli(h), None),
        cli("gentle-shell", on_path("gentle-shell", h).is_some(), None),
        cli("gh", on_path("gh", h).is_some(), None),
        Finding { name: "Engram", found: engram, detail: format!("{} en {ENGRAM_ADDRESS}", if engram { "responde" } else { "no responde" }) },
    ]
}

/// A plain-text table: name, state, detail.
pub(crate) fn render(findings: &[Finding]) -> String {
    let mut out = format!("{:<14} {:<7} {}\n", "Herramienta", "Estado", "Detalle");
    for f in findings {
        out.push_str(&format!("{:<14} {:<7} {}\n", f.name, if f.found { "ok" } else { "falta" }, f.detail));
    }
    out.trim_end().to_owned()
}
