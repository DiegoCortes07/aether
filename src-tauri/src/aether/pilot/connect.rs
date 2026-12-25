//! `/computer connect <cli>`: adds the MCP server of the desktop (`shim`) to an agent, with that agent's own command. Only when
//! the user types it: it changes the configuration of another program.
use super::shim::{FLAG, NAME};
use crate::terminal::protocol::{query_argv, PROGRAM_AGY, PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE};
use std::path::{Path, PathBuf};

const COPY: &str = "aether-computer-mcp.exe";
const USAGE: &str = "Usa /computer connect claude, codex, opencode o agy.";

/// The arguments with which each CLI adds a local server for the user.
fn arguments(program: &str, exe: &str) -> Vec<String> {
    let words: &[&str] = match program {
        PROGRAM_CLAUDE => &["mcp", "add", "--transport", "stdio", "--scope", "user", NAME, "--", exe, FLAG],
        PROGRAM_CODEX => &["mcp", "add", NAME, "--", exe, FLAG],
        PROGRAM_OPENCODE => &["mcp", "add", NAME, "--global", "--", exe, FLAG],
        _ => &["mcp", "add", NAME, exe, "--", FLAG],
    };
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn program(word: &str) -> Option<&'static str> {
    match word.to_lowercase().as_str() {
        "claude" | "claude-code" => Some(PROGRAM_CLAUDE),
        "codex" => Some(PROGRAM_CODEX),
        "opencode" => Some(PROGRAM_OPENCODE),
        "agy" | "antigravity" => Some(PROGRAM_AGY),
        _ => None,
    }
}

pub(super) fn command(word: &str) -> String {
    let Some(program) = program(word) else { return USAGE.into() };
    let Some(root) = crate::platform_paths::data_root() else { return "No encontré la carpeta de datos de Aether.".into() };
    let exe = match std::env::current_exe().and_then(|exe| copy(&exe, &root.join("bin"))) {
        Ok(exe) => exe,
        Err(_) => return "No pude preparar el programa que usará el agente.".into(),
    };
    let arguments = arguments(program, &exe.to_string_lossy());
    let env = |name: &str| std::env::var(name).ok();
    let Some(argv) = query_argv(program, &arguments.iter().map(String::as_str).collect::<Vec<_>>(), &env) else {
        return format!("No encontré {program} instalado.");
    };
    let (target, rest) = argv.split_first().expect("a command line has a program");
    let rest: Vec<String> = rest.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    match crate::aether::workspace::SystemRunner.exec(&target.to_string_lossy(), &rest, &root, false, Some(2_000)) {
        Ok((0, _)) => format!("{program} ya puede usar tu escritorio: reinícialo, abre el control aquí con /computer on y pídeselo a él. La primera vez te pediré permiso."),
        Ok((_, said)) if said.to_lowercase().contains("already") => format!("{program} ya estaba conectado."),
        Ok((_, said)) => format!("{program} no aceptó el servidor: {}", super::short(&said, 300)),
        Err(why) => format!("No pude conectar {program}: {why}"),
    }
}

/// Brings the copy the agents start up to this build, when there is one.
pub(super) fn refresh() {
    let (Ok(exe), Some(root)) = (std::env::current_exe(), crate::platform_paths::data_root()) else { return };
    let bin = root.join("bin");
    let size = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
    if size(&bin.join(COPY)).is_some_and(|len| Some(len) != size(&exe)) { let _ = copy(&exe, &bin); }
}

/// A copy with a name that does not change, so that the agent finds it after an update, and an agent that keeps it open never
/// stops Aether itself from being replaced.
fn copy(exe: &Path, bin: &Path) -> std::io::Result<PathBuf> {
    let target = bin.join(COPY);
    std::fs::create_dir_all(bin)?;
    match std::fs::copy(exe, &target) {
        Ok(_) => Ok(target),
        // An agent is running it: that copy still answers, and the next session replaces it.
        Err(_) if target.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) => Ok(target),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_gets_its_own_form_of_the_same_server() {
        for p in [PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE, PROGRAM_AGY] {
            let args = arguments(p, "C:\\x y\\a.exe");
            assert_eq!(args[..2], ["mcp", "add"], "{p}");
            for word in [NAME, "C:\\x y\\a.exe", FLAG] { assert_eq!(args.iter().filter(|a| *a == word).count(), 1, "{p} {word}"); }
        }
        assert_eq!(arguments(PROGRAM_AGY, "a.exe")[3..], ["a.exe", "--", FLAG]);
        assert_eq!(command("bash"), USAGE);
    }

    #[test]
    fn the_copy_keeps_its_name_and_a_locked_one_is_used_as_it_is() {
        let dir = std::env::temp_dir().join(format!("aether-connect-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("a.exe");
        std::fs::write(&exe, b"one").unwrap();
        let copied = copy(&exe, &dir.join("bin")).unwrap();
        assert_eq!(std::fs::read(&copied).unwrap(), b"one");
        std::fs::write(&exe, b"second").unwrap();
        assert_eq!(copy(&exe, &dir.join("bin")).unwrap(), copied);
        assert_eq!(std::fs::read(&copied).unwrap(), b"second");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
