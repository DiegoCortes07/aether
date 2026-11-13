use super::*;
use std::ffi::OsString;
use std::fs;

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x").unwrap();
}

fn exe(name: &str) -> String { if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() } }

fn host(root: &Path) -> Host {
    Host { path: vec![root.join("bin")], home: Some(root.join("home")), local_app_data: Some(root.join("local")), app_data: Some(root.join("roaming")), ..Host::default() }
}

#[test]
fn nothing_installed_means_cli_missing_everywhere() {
    let d = Tmp::new();
    let h = host(&d.0);
    for a in [agy(&h), claude(&h), openai(&h)] { assert_eq!(a, Availability::Missing("CLI no encontrada.")); }
}

#[test]
fn agy_is_ready_when_found_on_path_or_in_the_install_dir() {
    let d = Tmp::new();
    let h = host(&d.0);
    touch(&d.0.join("bin").join(exe("agy")));
    assert_eq!(agy(&h), Availability::Ready);
    let d2 = Tmp::new();
    let h2 = host(&d2.0);
    touch(&d2.0.join("local").join("agy").join("bin").join(exe("agy")));
    assert_eq!(agy(&h2), Availability::Ready);
}

#[test]
fn claude_needs_the_cli_and_then_the_credentials_file() {
    let d = Tmp::new();
    let h = host(&d.0);
    touch(&d.0.join("home").join(".claude").join(".credentials.json"));
    assert_eq!(claude(&h), Availability::Missing(CLI_MISSING), "a session without the CLI is not usable");
    touch(&d.0.join("home").join(".local").join("bin").join(exe("claude")));
    assert_eq!(claude(&h), Availability::Ready);
    fs::remove_file(d.0.join("home").join(".claude").join(".credentials.json")).unwrap();
    assert_eq!(claude(&h), Availability::Missing("Sin sesión."));
}

#[test]
fn claude_config_dir_moves_the_credentials() {
    let d = Tmp::new();
    let mut h = host(&d.0);
    h.claude_config_dir = Some(d.0.join("cfg").into_os_string());
    touch(&d.0.join("bin").join(exe("claude")));
    assert_eq!(claude(&h), Availability::Missing(NO_SESSION));
    touch(&d.0.join("cfg").join(".credentials.json"));
    assert_eq!(claude(&h), Availability::Ready);
}

#[test]
fn codex_needs_the_cli_and_auth_json_in_codex_home_or_the_profile() {
    let d = Tmp::new();
    let mut h = host(&d.0);
    let cmd = if cfg!(windows) { "codex.cmd" } else { "codex" };
    touch(&d.0.join("roaming").join("npm").join(cmd));
    assert_eq!(openai(&h), Availability::Missing(NO_SESSION));
    touch(&d.0.join("home").join(".codex").join("auth.json"));
    assert_eq!(openai(&h), Availability::Ready);
    h.codex_home = Some(d.0.join("elsewhere"));
    assert_eq!(openai(&h), Availability::Missing(NO_SESSION), "CODEX_HOME wins over the profile");
    touch(&d.0.join("elsewhere").join("auth.json"));
    assert_eq!(openai(&h), Availability::Ready);
}

#[test]
fn a_directory_is_not_a_session_and_nothing_is_written_or_read() {
    let d = Tmp::new();
    let h = host(&d.0);
    touch(&d.0.join("bin").join(exe("claude")));
    fs::create_dir_all(d.0.join("home").join(".claude").join(".credentials.json")).unwrap();
    let before = listing(&d.0);
    assert_eq!(claude(&h), Availability::Missing(NO_SESSION));
    assert_eq!(listing(&d.0), before);
}

fn listing(root: &Path) -> Vec<(PathBuf, u64)> {
    fn walk(p: &Path, out: &mut Vec<(PathBuf, u64)>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            let m = e.metadata().unwrap();
            out.push((e.path(), m.len()));
            if m.is_dir() { walk(&e.path(), out); }
        }
    }
    let mut out = vec![];
    walk(root, &mut out);
    out.sort();
    out
}

#[test]
fn the_host_is_built_from_an_injected_lookup() {
    let vars: Vec<(&str, OsString)> = vec![("USERPROFILE", "U".into()), ("LOCALAPPDATA", "L".into()), ("APPDATA", "A".into()), ("CODEX_HOME", "C".into()), ("CLAUDE_CONFIG_DIR", "K".into()), ("PATH", std::env::join_paths(["p1", "p2"]).unwrap())];
    let h = Host::from_lookup(&|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone()));
    assert_eq!((h.home, h.local_app_data, h.app_data, h.codex_home), (Some("U".into()), Some("L".into()), Some("A".into()), Some("C".into())));
    assert_eq!((h.claude_config_dir, h.path), (Some("K".into()), vec![PathBuf::from("p1"), PathBuf::from("p2")]));
    assert!(Host::from_lookup(&|_| None).path.is_empty());
}

/// A fresh directory under the system temp dir, removed on drop (it only ever holds what the test made).
pub(crate) struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new() -> Self {
        let p = std::env::temp_dir().join(format!("agent-radar-avail-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn agy_only_counts_the_executable_the_provider_can_run() {
    // The provider runs `agy.exe` (Windows) or `agy`; a `.cmd` shim or an extensionless file is not what it spawns.
    let d = Tmp::new();
    let h = host(&d.0);
    if cfg!(windows) {
        touch(&d.0.join("bin").join("agy.cmd"));
        touch(&d.0.join("bin").join("agy"));
        touch(&d.0.join("local").join("agy").join("bin").join("agy.cmd"));
        assert_eq!(agy(&h), Availability::Missing(CLI_MISSING), "shims the provider cannot run are not «Disponible»");
    }
    touch(&d.0.join("bin").join(exe("agy")));
    assert_eq!(agy(&h), Availability::Ready);
}

#[test]
fn claude_and_codex_count_only_runnable_executables() {
    // Rule T4 will reuse: claude.exe (native installer) or claude.cmd (npm); codex.cmd (npm) or codex.exe. Never an extensionless file on Windows.
    if !cfg!(windows) { return; }
    let d = Tmp::new();
    let h = host(&d.0);
    touch(&d.0.join("bin").join("claude"));
    touch(&d.0.join("bin").join("codex"));
    assert_eq!((claude_cli(&h), codex_cli(&h)), (false, false));
    touch(&d.0.join("roaming").join("npm").join("claude.cmd"));
    touch(&d.0.join("roaming").join("npm").join("codex.cmd"));
    assert_eq!((claude_cli(&h), codex_cli(&h)), (true, true));
}
