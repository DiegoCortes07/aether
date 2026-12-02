//! Step 1: what this machine has (read only: it stats files and asks Engram's loopback port, nothing is started).
use super::{Env, Tone};
use crate::assistant::availability::{self, Host};
use std::path::PathBuf;

pub(crate) const ENGRAM_ADDRESS: &str = "127.0.0.1:7437";

/// Ready, waiting on the user, or not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State { Ready, NeedsLogin, Missing }

impl State {
    fn icon(self) -> char {
        match self { Self::Ready => '✓', Self::NeedsLogin => '○', Self::Missing => '·' }
    }

    fn tone(self) -> Tone {
        match self { Self::Ready => Tone::Ok, Self::NeedsLogin => Tone::Warn, Self::Missing => Tone::Dim }
    }
}

pub(crate) struct Finding {
    pub name: &'static str,
    #[cfg_attr(not(test), allow(dead_code))]
    pub found: bool,
    pub state: State,
    /// One short phrase: «listo», «falta iniciar sesión», «no instalado».
    pub status: &'static str,
    /// What to do or where to look, when that helps.
    pub hint: String,
}

fn on_path(cli: &str, host: &Host) -> Option<PathBuf> {
    let names = availability::executables(cli);
    host.path.iter().find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
}

fn cli(name: &'static str, found: bool, session: Option<bool>, login_hint: &str) -> Finding {
    let (state, status, hint) = match (found, session) {
        (false, _) => (State::Missing, "no instalado", ""),
        (true, Some(false)) => (State::NeedsLogin, "falta iniciar sesión", login_hint),
        (true, _) => (State::Ready, "listo", ""),
    };
    Finding { name, found, state, status, hint: hint.to_owned() }
}

pub(crate) fn diagnose(env: &Env) -> Vec<Finding> {
    let h = &env.host;
    let claude = availability::claude_cli(h);
    let codex = availability::codex_cli(h);
    let engram = (env.engram_up)();
    vec![
        cli("claude", claude, claude.then(|| availability::claude_session(h)), "claude → /login"),
        cli("codex", codex, codex.then(|| availability::codex_session(h)), "codex login"),
        cli("opencode", on_path("opencode", h).is_some(), None, ""),
        cli("agy", availability::agy_cli(h), None, ""),
        cli("gentle-shell", on_path("gentle-shell", h).is_some(), None, ""),
        cli("gh", on_path("gh", h).is_some(), None, ""),
        Finding {
            name: "Engram", found: engram, state: if engram { State::Ready } else { State::Missing },
            status: if engram { "responde" } else { "no responde" }, hint: ENGRAM_ADDRESS.to_owned(),
        },
    ]
}

/// The table, one line per row with the tone of its state: name, icon and word, hint. The columns are padded to the widest word.
pub(crate) fn lines(findings: &[Finding]) -> Vec<(Tone, String)> {
    let name_width = findings.iter().map(|f| f.name.chars().count()).max().unwrap_or(0).max(14);
    let status_width = findings.iter().map(|f| f.status.chars().count()).max().unwrap_or(0).max("Estado".len());
    let mut out = vec![(Tone::Dim, format!("  {:<name_width$}   {:<status_width$} ", "Herramienta", "Estado").trim_end().to_owned())];
    for f in findings {
        let row = format!("  {:<name_width$} {} {:<status_width$}  {}", f.name, f.state.icon(), f.status, f.hint);
        out.push((f.state.tone(), row.trim_end().to_owned()));
    }
    out
}

/// The table as plain text.
pub(crate) fn render(findings: &[Finding]) -> String {
    lines(findings).into_iter().map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}
