//! An opt-in Playwright child using only a locally trusted installation and a frozen origin.

use super::web;
use serde::Serialize;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};

const SCRIPT: &str = include_str!("../../../scripts/live-browser.cjs");
const UNAVAILABLE: &str = "Navegador no disponible: revisa Node, Playwright y Chromium/Chrome, o aprueba un plan HTTP básico.";
const OUTSIDE: &str = "La navegación queda fuera del origen local aprobado.";
const TARGET_UNAVAILABLE: &str = "El servidor local no respondió; no se pudo verificar este paso.";
const STOPPED: &str = "El navegador visible se cerró o no respondió a tiempo.";
const CAPTURE: &str = "No se pudo guardar la captura en la carpeta de Aether.";
const BOOT: Duration = Duration::from_secs(18);
const STEP: Duration = Duration::from_secs(7);

fn origin(value: &str) -> Result<&str, String> {
    // Reuse the HTTP adapter's exact plain path and explicit canonical port rules. Keep the
    // actual host spelling below: localhost and 127.0.0.1 are distinct web origins.
    let normalized = value
        .strip_prefix("http://localhost:")
        .map(|rest| format!("http://127.0.0.1:{rest}"));
    web::validate_url(normalized.as_deref().unwrap_or(value)).map_err(|_| OUTSIDE.to_owned())?;
    let authority_and_path = &value["http://".len()..];
    let end = authority_and_path
        .find('/')
        .map_or(value.len(), |index| index + "http://".len());
    Ok(&value[..end])
}

pub(super) fn validate_goto(base: &str, value: &str) -> Result<(), String> {
    goto_url(base, value).map(|_| ())
}

fn goto_url(base: &str, value: &str) -> Result<String, String> {
    let base = origin(base)?;
    let url = if value.starts_with('/') {
        format!("{base}{value}")
    } else {
        value.to_owned()
    };
    if origin(&url)? == base {
        Ok(url)
    } else {
        Err(OUTSIDE.into())
    }
}

fn local_absolute(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
    }
    #[cfg(not(windows))]
    true
}

fn existing_local(path: &Path) -> Option<PathBuf> {
    if !local_absolute(path) {
        return None;
    }
    fs::canonicalize(path)
        .ok()
        .filter(|resolved| local_absolute(resolved))
}

fn installation() -> Option<(PathBuf, PathBuf)> {
    let module = existing_local(Path::new(&env::var_os("AETHER_LIVE_PLAYWRIGHT")?))?;
    if !module.is_dir() {
        return None;
    }
    // No lookup in PATH, in the project's node_modules, or in Node's global search paths.
    let node = if let Some(node) = env::var_os("AETHER_LIVE_NODE") {
        existing_local(Path::new(&node))
    } else {
        #[cfg(windows)]
        {
            let base = PathBuf::from(env::var_os("ProgramFiles")?);
            existing_local(&base.join("nodejs").join("node.exe"))
        }
        #[cfg(not(windows))]
        ["/usr/bin/node", "/usr/local/bin/node"]
            .into_iter()
            .find_map(|name| existing_local(Path::new(name)))
    }?;
    #[cfg(windows)]
    if !node
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    node.is_file().then_some((node, module))
}

fn screenshot_path(root: &Path) -> Result<PathBuf, String> {
    let error = || CAPTURE.to_owned();
    if !local_absolute(root) {
        return Err(error());
    }
    fs::create_dir_all(root).map_err(|_| error())?;
    let root = existing_local(root).ok_or_else(error)?;
    Ok(root.join(format!("live-test-{}.png", uuid::Uuid::new_v4())))
}

fn browser_environment(command: &mut Command) {
    command.env_clear();
    // Keep just OS home/temp and display coordinates for Chromium. Never inherit Node
    // loaders, browser executable overrides, shell/loader variables, proxies, or PATH.
    for key in [
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "TEMP",
        "TMP",
        "HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
    ] {
        if let Some(value) = env::var_os(key) {
            if matches!(key, "DISPLAY" | "WAYLAND_DISPLAY") || local_absolute(Path::new(&value)) {
                command.env(key, value);
            }
        }
    }
}

pub(super) struct Browser {
    child: Child,
    input: Option<SyncSender<Vec<u8>>>,
    replies: Receiver<String>,
    approved_url: String,
    data_root: PathBuf,
    last_capture_name: Option<String>,
}

impl Browser {
    pub(super) fn open(url: &str, data_root: &Path) -> Result<Self, String> {
        origin(url)?;
        let (node, module) = installation().ok_or(UNAVAILABLE)?;
        let mut command = Command::new(node);
        command
            .args([
                "--no-global-search-paths",
                "--input-type=commonjs",
                "-e",
                SCRIPT,
            ])
            .current_dir(&module)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW for the Node helper, not Chromium.
        }
        browser_environment(&mut command);
        let mut child = command.spawn().map_err(|_| UNAVAILABLE)?;
        let mut input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        let (send, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (tx, replies) = mpsc::sync_channel(1);
        let runner = Self {
            child,
            input: Some(send),
            replies,
            approved_url: url.into(),
            data_root: data_root.into(),
            last_capture_name: None,
        };
        thread::Builder::new()
            .name("live-browser-requests".into())
            .spawn(move || {
                for request in requests {
                    if input.write_all(&request).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| UNAVAILABLE)?;
        thread::Builder::new()
            .name("live-browser-replies".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                let mut line = String::new();
                loop {
                    line.clear();
                    match (&mut reader).take(64).read_line(&mut line) {
                        Ok(n) if n > 0 && line.ends_with('\n') => {
                            if tx.send(line.trim_end().to_owned()).is_err() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            })
            .map_err(|_| UNAVAILABLE)?;
        let reply = runner.exchange(
            &serde_json::json!({"url": url, "module": module.to_str().ok_or(UNAVAILABLE)?}),
            BOOT,
        );
        match reply.as_deref() {
            Ok("ok") => Ok(runner),
            Ok("target_unavailable") => Err(TARGET_UNAVAILABLE.into()),
            Ok("outside") => Err(OUTSIDE.into()),
            Ok("closed") => Err(STOPPED.into()),
            Ok("step_failed") => Err("El navegador no pudo abrir la página local aprobada.".into()),
            _ => Err(UNAVAILABLE.into()),
        }
    }

    pub(super) fn step(
        &mut self,
        action: &str,
        value: &str,
        selector: Option<&str>,
    ) -> Result<(), String> {
        let goto;
        let mut destination = None;
        let mut deadline = STEP;
        let value = match action {
            "goto" => {
                goto = goto_url(&self.approved_url, value)?;
                &goto
            }
            "click" | "fill" | "expect_text" => value,
            "interact" => {
                let seconds = value
                    .parse::<u64>()
                    .ok()
                    .filter(|seconds| (1..=60).contains(seconds) && seconds.to_string() == value)
                    .ok_or("La interacción manual debe durar entre 1 y 60 segundos.")?;
                deadline = Duration::from_secs(seconds + 3);
                value
            }
            "screenshot" => {
                destination = Some(screenshot_path(&self.data_root)?);
                ""
            }
            _ => return Err("La acción del navegador no está permitida.".into()),
        };
        let destination_text = destination
            .as_ref()
            .map(|name| name.to_str().ok_or(CAPTURE))
            .transpose()?;
        let reply = self.exchange(
            &serde_json::json!({"action": action, "value": value, "selector": selector, "destination": destination_text}),
            deadline,
        );
        match reply.as_deref() {
            Ok("ok") => {
                if let Some(path) = destination {
                    self.last_capture_name =
                        path.file_name().and_then(|s| s.to_str()).map(str::to_owned);
                }
                Ok(())
            }
            Ok("target_unavailable") => Err(TARGET_UNAVAILABLE.into()),
            Ok("outside") => Err(OUTSIDE.into()),
            Ok("closed") => {
                self.stop();
                Err(STOPPED.into())
            }
            Ok("step_failed") => Err("El navegador no pudo completar esta acción.".into()),
            Ok("text_missing") => {
                Err("No apareció el texto esperado en la página renderizada.".into())
            }
            Ok("capture_failed") => Err(CAPTURE.into()),
            _ => {
                // Once the pipe stalls, do not send another command or consume a stale reply.
                self.stop();
                Err(STOPPED.into())
            }
        }
    }

    pub(super) fn last_capture_name(&self) -> Option<&str> {
        self.last_capture_name.as_deref()
    }

    fn exchange(&self, value: &impl Serialize, deadline: Duration) -> Result<String, ()> {
        let mut buffer = serde_json::to_vec(value).map_err(|_| ())?;
        if buffer.len() >= 8192 {
            return Err(());
        }
        buffer.push(b'\n');
        self.input
            .as_ref()
            .ok_or(())?
            .try_send(buffer)
            .map_err(|_| ())?;
        self.replies.recv_timeout(deadline).map_err(|_| ())
    }

    fn stop(&mut self) {
        self.input.take();
        let until = Instant::now() + Duration::from_millis(1400);
        while Instant::now() < until {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Err(_) => break,
                Ok(None) => thread::sleep(Duration::from_millis(20)),
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_keeps_the_exact_host_and_port_and_disallows_nonplain_routes() {
        let base = "http://localhost:5173/start";
        for value in ["/", "/account", "http://localhost:5173/end"] {
            assert!(validate_goto(base, value).is_ok(), "{value}");
        }
        for value in [
            "//example.invalid",
            "/../accounts",
            "/%2f",
            "/a?q=1",
            "/a#b",
            "http://127.0.0.1:5173/",
            "http://localhost:05173/",
            "http://localhost:5174/",
            "https://localhost:5173/",
            "http://evil@localhost:5173/",
            "http://localhost.:5173/",
        ] {
            assert!(validate_goto(base, value).is_err(), "{value}");
        }
        assert!(validate_goto("http://127.0.0.1:5173/", "/account").is_ok());
        assert!(validate_goto("http://localhost/", "/account").is_err());
    }

    #[test]
    fn rejects_relative_storage_without_touching_it() {
        assert!(screenshot_path(Path::new("not-a-data-root")).is_err());
    }

    #[test]
    fn helper_does_not_inherit_injection_or_secret_variables() {
        const STAGE: &str = "AETHER_ENVIRONMENT_TEST_STAGE";
        const SENTINELS: &[&str] = &[
            "NODE_OPTIONS",
            "NODE_PATH",
            "PLAYWRIGHT_BROWSERS_PATH",
            "PW_TEST_SCREENSHOT_NO_FONTS_READY",
            "HTTPS_PROXY",
            "AETHER_TEST_PRETEND_TOKEN",
        ];
        let mut child = Command::new(env::current_exe().unwrap());
        child.args([
            "--exact",
            "live_test::headed::tests::helper_does_not_inherit_injection_or_secret_variables",
            "--nocapture",
        ]);
        match env::var(STAGE).as_deref() {
            Ok("clean") => {
                for key in SENTINELS {
                    assert!(env::var_os(key).is_none(), "unexpected {key}");
                }
                return;
            }
            Ok("dirty") => {
                for key in SENTINELS {
                    assert!(env::var_os(key).is_some(), "missing fixture {key}");
                }
                browser_environment(&mut child);
                child.env(STAGE, "clean");
            }
            _ => {
                child.env(STAGE, "dirty");
                child.envs(SENTINELS.iter().map(|key| (key, "fixture-only")));
            }
        }
        let result = child.output().unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && output.contains("1 passed"),
            "{output}"
        );
    }
}
