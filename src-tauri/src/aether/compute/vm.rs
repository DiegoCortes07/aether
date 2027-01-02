//! Prepares a Linux machine of the user with one file and one pasted line.
//!
//! Aether writes an installer that carries a new SSH key for each account and the source of the node, which is not
//! published anywhere. The person runs it on the machine, and it answers with a line that names the server key and
//! the accounts. Writing the installer contacts nobody; pasting its line is the authorization to connect.
use super::{
    controller, equipos,
    machines::{self, Account, MachineTrust, Role},
    remote::Transport, source::Checkout, ssh, store::{self, Store},
};
use aether_run::{agent::profile_name, sha256};
use serde::Deserialize;
use std::{fmt::Write as _, fs, path::{Path, PathBuf}, process::Stdio};

pub(in crate::aether) mod gcloud;
#[cfg(test)]
mod tests;

const SETUP: &str = include_str!("vm/setup.sh");
const FILE: &str = "aether-vm.sh";
const MARK: &str = "# aether-vm.sh: ";
const PREFIX: &str = "aether-vm1:";
const END: &str = ":fin";
const FIRST: &str = "nube";
const BUILD: &str = "build";
const SLOTS: [&str; 4] = ["agent-1", "agent-2", "agent-3", BUILD];
const STOP_HOURS: u32 = 8;
/// The first model of each agent in a new account. The policy of the account keeps whatever it already had.
const MODELS: [(&str, &str); 4] = [
    ("codex", "gpt-6.3-astra"), ("claude", "opus"), ("agy", "gemini-4-neon-high"), ("gentle-shell", "claude-bridge/claude-opus-5-6"),
];
const DAMAGED: &str = "La línea está incompleta o cambió al copiarla. Cópiala otra vez desde «aether-vm1:» hasta «:fin», aunque ocupe varios renglones.";
const FOREIGN: &str = "Esa línea no corresponde a un instalador creado por este Aether. Crea uno con /equipos instalador y ejecútalo en la máquina.";

macro_rules! sources {
    ($($path:literal),* $(,)?) => { &[$(($path, include_str!(concat!("../../../../", $path)))),*] };
}

/// What the machine compiles. A test compares this list with the folders.
const SOURCES: &[(&str, &str)] = sources![
    "crates/aether-node/Cargo.lock", "crates/aether-node/Cargo.toml",
    "crates/aether-node/src/agent.rs", "crates/aether-node/src/agent/answer.rs",
    "crates/aether-node/src/agent/auth.rs", "crates/aether-node/src/agent/auth/pty_session.rs",
    "crates/aether-node/src/agent/checkpoint.rs",
    "crates/aether-node/src/agent/events.rs", "crates/aether-node/src/agent/launch.rs",
    "crates/aether-node/src/agent/overflow.rs",
    "crates/aether-node/src/agent/preflight.rs", "crates/aether-node/src/agent/programs.rs",
    "crates/aether-node/src/agent/programs/session.rs",
    "crates/aether-node/src/agent/terminal.rs", "crates/aether-node/src/agent/terminal/pty.rs",
    "crates/aether-node/src/agent/quota.rs", "crates/aether-node/src/agent/result.rs",
    "crates/aether-node/src/agent/snapshot.rs",
    "crates/aether-node/src/agent/state.rs", "crates/aether-node/src/agent/view.rs",
    "crates/aether-node/src/agent/view/events.rs", "crates/aether-node/src/artifacts.rs",
    "crates/aether-node/src/budget.rs", "crates/aether-node/src/checkout.rs",
    "crates/aether-node/src/checkout/history.rs", "crates/aether-node/src/checkout/source_guard.rs",
    "crates/aether-node/src/control.rs", "crates/aether-node/src/gate.rs",
    "crates/aether-node/src/idle.rs", "crates/aether-node/src/incoming.rs",
    "crates/aether-node/src/isolation.rs", "crates/aether-node/src/lib.rs",
    "crates/aether-node/src/main.rs", "crates/aether-node/src/power.rs", "crates/aether-node/src/preflight.rs",
    "crates/aether-node/src/plain.rs", "crates/aether-node/src/private_state.rs", "crates/aether-node/src/progress.rs",
    "crates/aether-node/src/queue.rs", "crates/aether-node/src/readiness.rs", "crates/aether-node/src/redact.rs",
    "crates/aether-node/src/storage.rs", "crates/aether-node/src/usage.rs",
    "crates/aether-run/Cargo.lock", "crates/aether-run/Cargo.toml",
    "crates/aether-run/src/agent.rs", "crates/aether-run/src/agent/activity.rs",
    "crates/aether-run/src/auth.rs",
    "crates/aether-run/src/bundle.rs", "crates/aether-run/src/deliver.rs",
    "crates/aether-run/src/lib.rs", "crates/aether-run/src/usage.rs", "crates/aether-run/src/windows_release.rs",
];

/// Git may check these files out with Windows line endings.
fn unix(text: &str) -> String { text.replace("\r\n", "\n") }

pub(super) fn sources() -> &'static [(&'static str, &'static str)] { SOURCES }

pub(super) fn unix_text(text: &str) -> String { unix(text) }

/// Names the exact node this Aether carries, whatever line endings its copy of the files has.
pub(super) fn node_source() -> String {
    let mut all = String::new();
    for (path, text) in SOURCES {
        let _ = writeln!(all, "{path} {}", sha256(unix(text).as_bytes()));
    }
    sha256(all.as_bytes())
}

/// The line of the installer inside a pasted message, without the breaks a terminal adds to it.
pub(crate) fn pasted(text: &str) -> Option<String> {
    let text = text.trim();
    let (before, rest) = text.split_once(PREFIX)?;
    let installer = match before.trim_end() {
        // The TUI sees the whole command; compute receives only its arguments.
        "" | "/equipos conectar" | "conectar" => false,
        "Listo. Copia la línea:" | "Listo. Copia entera la línea siguiente y pégala en el chat de Aether:" => true,
        _ => return None,
    };
    if !before.is_empty() && !before.ends_with(char::is_whitespace) { return None; }
    let token = match rest.split_once(END) {
        Some((_, "")) | None => rest,
        Some((body, tail)) => {
            // A selection from the installer may include the next empty shell prompt.
            let prompt = tail.trim();
            if !installer || !tail.starts_with(['\r', '\n']) || !prompt.contains('@') || !prompt.contains(':')
                || !prompt.ends_with(['$', '#']) || prompt.contains(char::is_whitespace) { return None; }
            &rest[..body.len() + END.len()]
        }
    };
    Some(format!("{PREFIX}{}", token.split_whitespace().collect::<String>()))
}

/// One private key for each account the installer can prepare. The same ones serve for every installer of a machine,
/// so running a newer one there leaves its access as it was.
fn keys(root: &Path, set: &str) -> Result<Vec<String>, String> {
    let folder = controller::keys(root);
    store::private_dir(&folder)?;
    let folder = folder.join(set);
    let fresh = !folder.try_exists().map_err(|_| "No se pudo comprobar la carpeta de claves.")?;
    #[cfg(windows)]
    if fresh {
        crate::observer::windows_security::create_private_directory(&folder)
            .map_err(|_| "No se pudo crear una carpeta privada para las claves de la máquina.")?;
    }
    #[cfg(windows)]
    if !super::private::safe_dir(&folder) { return Err("Carpeta de claves no válida.".into()); }
    #[cfg(not(windows))]
    store::private_dir(&folder)?;
    SLOTS.iter().map(|slot| {
        let key = folder.join(slot);
        // Never fill a partial legacy set in a directory of unknown permissions.
        if fresh { new_key(&key)?; }
        else if !fs::symlink_metadata(&key).is_ok_and(|meta| meta.is_file() && super::private::regular(&meta)) {
            return Err("Falta una clave. Crea otro instalador con /equipos instalador nuevo.".into());
        }
        let public = controller::public_key(&key)?;
        if !fresh && !valid_pair(&key, &public) {
            return Err("OpenSSH no pudo validar las claves. Crea otro instalador con /equipos instalador nuevo.".into());
        }
        Ok(format!("{} {public}", controller::for_key(root, &key)?))
    }).collect()
}

// Only OpenSSH opens the private half. Its output is the public key, optionally followed by a comment.
fn valid_pair(path: &Path, public: &str) -> bool {
    let Ok(mut check) = ssh::command("ssh-keygen") else { return false; };
    check.args(["-y", "-P", "", "-f"]).arg(path).stdin(Stdio::null()).stderr(Stdio::null()).output()
        .is_ok_and(|out| out.status.success() && String::from_utf8_lossy(&out.stdout)
            .split_ascii_whitespace().take(2).eq(public.split_ascii_whitespace()))
}

fn new_key(path: &Path) -> Result<(), String> {
    const FAILED: &str = "No se pudo crear la clave SSH de la máquina. Comprueba que Windows tenga instalado el cliente OpenSSH.";
    let temporary = path.with_file_name(format!("new-{}", uuid::Uuid::new_v4().simple()));
    let done = ssh::command("ssh-keygen")?.args(["-q", "-t", "ed25519", "-N", "", "-C", "aether", "-f"]).arg(&temporary)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    // Windows OpenSSH checks the resulting permissions. Do not publish
    // a pair that the client refuses, even on a volume without ACLs.
    let done = done && controller::public_key(&temporary).is_ok_and(|public| valid_pair(&temporary, &public));
    // The public half first: a private key in its place always has it.
    let moved = done
        && fs::rename(temporary.with_extension("pub"), path.with_extension("pub")).is_ok()
        && fs::rename(&temporary, path).is_ok();
    if moved { return Ok(()); }
    let _ = fs::remove_file(&temporary);
    let _ = fs::remove_file(temporary.with_extension("pub"));
    Err(FAILED.into())
}

/// Extract the `aether-vm1:...:fin` token from installer stdout, even across wrapped lines.
pub(super) fn extract_pasted_line(stdout: &str) -> Option<String> {
    if let Some(found) = pasted(stdout) { return Some(found); }
    let start = stdout.rfind(PREFIX)?;
    let tail = &stdout[start..];
    let end = tail.find(END)? + END.len();
    pasted(&tail[..end])
}

/// Checks whether a local private key path is readable and accepted by OpenSSH against its `.pub`.
pub(super) fn valid_pair_for_path(path: &Path) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && super::private::regular(&meta)) {
        return false;
    }
    controller::public_key(path).is_ok_and(|public| valid_pair(path, &public))
}

fn set_valid_with(root: &Path, set: &str, check_pair: &dyn Fn(&Path, &str) -> bool) -> bool {
    if set_number(set).is_none() { return false; }
    let folder = controller::keys(root).join(set);
    #[cfg(windows)]
    if !super::private::safe_dir(&folder) { return false; }
    #[cfg(not(windows))]
    if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) { return false; }
    SLOTS.iter().all(|slot| {
        let key = folder.join(slot);
        fs::symlink_metadata(&key).is_ok_and(|meta| meta.is_file() && super::private::regular(&meta))
            && controller::public_key(&key).is_ok_and(|public| check_pair(&key, &public))
    })
}

fn set_of_identity(keys_root: &Path, identity: &str) -> Option<String> {
    let path = Path::new(identity);
    let slot = path.file_name()?.to_str()?;
    if !SLOTS.contains(&slot) { return None; }
    let set_dir = path.parent()?;
    if set_dir.parent()? != keys_root { return None; }
    let name = set_dir.file_name()?.to_str()?;
    set_number(name).map(|_| name.to_owned())
}

/// Active key set referenced by registered machines in `runs.db` whose 4 slots all pass OpenSSH validation.
#[allow(dead_code)]
pub(super) fn active_valid_set(store: &Store) -> Result<Option<String>, String> {
    active_valid_set_with(store, &valid_pair)
}

fn active_valid_set_with(
    store: &Store,
    check_pair: &dyn Fn(&Path, &str) -> bool,
) -> Result<Option<String>, String> {
    let keys_root = controller::keys(&store.dir);
    let mut rows = machines::list(&store.conn).unwrap_or_default();
    rows.retain(|m| m.state != "removed");
    rows.sort_by_key(|m| (
        m.state != "active",
        std::cmp::Reverse(m.seen_ms.unwrap_or(0)),
        m.id.clone(),
    ));
    for machine in rows {
        let Some(identity) = machine.identity_file.as_deref() else { continue };
        let Some(set) = set_of_identity(&keys_root, identity) else { continue };
        if set_valid_with(&store.dir, &set, check_pair) {
            return Ok(Some(set));
        }
    }
    Ok(None)
}

fn choose_set_with(
    store: &Store,
    another: bool,
    check_pair: &dyn Fn(&Path, &str) -> bool,
) -> Result<(String, Vec<String>), String> {
    let known = sets(&store.dir);
    let next_set = || match known.last() {
        Some(last) => format!("{FIRST}{}", set_number(last).unwrap_or(1) + 1),
        None => FIRST.into(),
    };
    let set = if another {
        next_set()
    } else if let Some(active) = active_valid_set_with(store, check_pair)? {
        active
    } else if let Some(valid) = known.iter().rev().find(|s| set_valid_with(&store.dir, s, check_pair)) {
        valid.clone()
    } else {
        next_set()
    };
    Ok((set, known))
}

/// Generates the full installer script using the reconciled active valid key set (without writing to Downloads).
pub(super) fn script_for_store(store: &Store, repo: &Checkout<'_>, project: &str) -> Result<(String, String), String> {
    store.writable()?;
    machines::initialize(&store.conn)?;
    controller::enroll(&store.conn)?;
    let (set, _) = choose_set_with(store, false, &valid_pair)?;
    let slug = repo.slug().ok();
    let url = slug.as_ref().map(|slug| format!("https://github.com/{slug}.git")).unwrap_or_default();
    let text = script(&store.dir, &set, project, &url)?;
    Ok((set, text))
}

/// The names of the machines an installer was already made for, in order.
fn sets(root: &Path) -> Vec<String> {
    let mut found: Vec<_> = fs::read_dir(controller::keys(root)).into_iter().flatten().flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| Some((set_number(&name)?, name))).collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

fn set_number(name: &str) -> Option<u32> {
    let number = name.strip_prefix(FIRST)?;
    if number.is_empty() { return Some(1); }
    number.parse().ok().filter(|n| *n > 1 && !number.starts_with(['0', '+']))
}

fn script(root: &Path, set: &str, project: &str, url: &str) -> Result<String, String> {
    // Everything goes between single quotes, and none of it may close them.
    if [set, project, url].iter().any(|value| !value.bytes().all(|b| b.is_ascii_alphanumeric() || b":/._-".contains(&b))) {
        return Err("El origen del proyecto no se puede escribir en el instalador.".into());
    }
    let keys = keys(root, set)?;
    let (build, agents) = keys.split_last().ok_or(FOREIGN)?;
    let mut out = format!(
        "#!/bin/bash\n{MARK}prepara la máquina «{set}» para Aether {}. Se ejecuta en ella: sudo bash {FILE}\n\
         SET='{set}'\nPROJECT='{project}'\nPROJECT_URL='{url}'\nSOURCE='{}'\nAGENT_USER='aether-agent'\nBUILD_USER='aether-build'\n\
         STOP_HOURS={STOP_HOURS}\ndeclare -A MODELS=(", env!("CARGO_PKG_VERSION"), node_source());
    for (agent, model) in MODELS { let _ = write!(out, "[{agent}]='{model}' "); }
    out.push_str(")\nAGENT_KEYS=(");
    for key in agents { let _ = write!(out, "'{key}' "); }
    let _ = write!(out, ")\nBUILD_KEY='{build}'\n\n# The program that receives the jobs, as it is compiled below.\nunpack() {{\n");
    for (path, text) in SOURCES {
        const DELIMITER: &str = "AETHER_SOURCE_FILE";
        let text = unix(text);
        if text.lines().any(|line| line == DELIMITER) { return Err("El código del nodo no se puede incluir en el instalador.".into()); }
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let _ = write!(out, "mkdir -p \"$1/{folder}\"\ncat > \"$1/{path}\" <<'{DELIMITER}'\n{text}");
        if !text.ends_with('\n') { out.push('\n'); }
        let _ = writeln!(out, "{DELIMITER}");
    }
    out.push_str("}\n\n");
    out.push_str(&unix(SETUP));
    Ok(out)
}

/// Where the browser that uploads the file starts looking.
fn downloads(data: &Path) -> PathBuf {
    ["USERPROFILE", "HOME"].iter().filter_map(std::env::var_os).map(PathBuf::from)
        .flat_map(|home| [home.join("Downloads"), home.join("Descargas")])
        .find(|folder| folder.is_absolute() && folder.is_dir())
        .unwrap_or_else(|| data.to_owned())
}

/// Leaves the file with its short name, which the person has to type, unless another file has it.
fn write(folder: &Path, text: &str) -> Result<PathBuf, String> {
    for number in 1..100 {
        let path = folder.join(if number == 1 { FILE.to_owned() } else { format!("aether-vm-{number}.sh") });
        let free = match fs::read(&path) {
            Ok(bytes) => bytes.split(|b| *b == b'\n').nth(1).is_some_and(|line| line.starts_with(MARK.as_bytes())),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
        if free {
            fs::write(&path, text).map_err(|error| format!("No se pudo guardar {}: {error}", path.display()))?;
            return Ok(path);
        }
    }
    Err(format!("No se pudo guardar {FILE} en {}.", folder.display()))
}

pub(super) fn installer(store: &Store, repo: &Checkout<'_>, project: &str, another: bool) -> Result<String, String> {
    installer_in(store, repo, project, another, &downloads(&store.dir))
}

fn installer_in(store: &Store, repo: &Checkout<'_>, project: &str, another: bool, folder: &Path) -> Result<String, String> {
    store.writable()?;
    machines::initialize(&store.conn)?;
    controller::enroll(&store.conn)?;
    let (set, known) = choose_set_with(store, another, &valid_pair)?;
    let slug = repo.slug().ok();
    let url = slug.as_ref().map(|slug| format!("https://github.com/{slug}.git")).unwrap_or_default();
    let path = write(folder, &script(&store.dir, &set, project, &url)?)?;
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or(FILE);
    let again = if known.contains(&set) { "\nEs la misma máquina del instalador anterior: al ejecutarlo se actualiza y conserva sus cuentas y sesiones. Para otra máquina: /equipos instalador nuevo" } else { "" };
    let private = if slug.is_none() { "\nEste proyecto no tiene un origen de GitHub: Aether enviará el código desde este PC." } else { "" };
    Ok(format!(
        "Instalador listo: {}\n\
         1. En Google Cloud, enciende la VM (Debian 13) y pulsa SSH.\n\
         2. En esa ventana pulsa «Subir archivo» y elige {name}.\n\
         3. Escribe: sudo bash {name}\n\
         4. Copia la última línea que muestre y pégala aquí.\n\
         El instalador crea las cuentas, instala lo que falte, te deja iniciar sesión en tus agentes y programa el apagado {STOP_HOURS} horas después de cada encendido. No contiene contraseñas ni claves privadas.{again}{private}",
        path.display(),
    ))
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Line {
    v: u8,
    set: String,
    host: String,
    port: u16,
    google: bool,
    project: String,
    pin: String,
    /// Slot of the key, user of the machine, start of the label of the key and name of the account in its policy.
    accounts: Vec<(String, String, String, String)>,
}

fn parse(text: &str) -> Result<Line, String> {
    let (body, sum) = text.strip_prefix(PREFIX).and_then(|rest| rest.strip_suffix(END))
        .and_then(|rest| rest.split_once('.')).ok_or(DAMAGED)?;
    if sum.len() != 8 || !sha256(body.as_bytes()).starts_with(sum) { return Err(DAMAGED.into()); }
    // Node writes base64url without padding.
    let mut padded = body.replace('-', "+").replace('_', "/");
    while padded.len() % 4 != 0 { padded.push('='); }
    let bytes = machines::b64_decode(&padded).ok_or(DAMAGED)?;
    let line: Line = serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
    if line.v != 1 || line.accounts.is_empty() || line.accounts.len() > SLOTS.len() { return Err(DAMAGED.into()); }
    Ok(line)
}

/// Registers the accounts of the line, checks each one and allows the project in it. The line proves that it answers
/// an installer of this Aether: it repeats the label of the keys that only that file had.
pub(super) fn connect(store: &mut Store, text: &str, now: u64, send: &Transport<'_>) -> Result<String, String> {
    connect_with(store, text, now, send, &valid_pair)
}

fn connect_with(
    store: &mut Store,
    text: &str,
    now: u64,
    send: &Transport<'_>,
    check_pair: &dyn Fn(&Path, &str) -> bool,
) -> Result<String, String> {
    store.writable()?;
    machines::initialize(&store.conn)?;
    let line = parse(text)?;
    if set_number(&line.set).is_none() || !store.knows_project(&line.project)? { return Err(FOREIGN.into()); }
    let folder = controller::keys(&store.dir).join(&line.set);
    let pin = format!("ssh-ed25519 {}", line.pin);
    let trust = if line.google { MachineTrust::Google } else { MachineTrust::Own };
    let mut accounts = Vec::new();
    for (slot, user, label, id) in &line.accounts {
        let key = SLOTS.contains(&slot.as_str()).then(|| folder.join(slot)).filter(|key| key.is_file()).ok_or(FOREIGN)?;
        if label.len() != 12 || !controller::for_key(&store.dir, &key)?.starts_with(label.as_str()) { return Err(FOREIGN.into()); }
        let public = controller::public_key(&key)?;
        if !check_pair(&key, &public) {
            return Err("La clave SSH local de ese instalador fue rechazada por OpenSSH (permisos o archivo no válido). Genera un instalador nuevo y ejecútalo en la VM.".into());
        }
        let identity = key.into_os_string().into_string().map_err(|_| FOREIGN)?;
        accounts.push((id, user, identity, if slot == BUILD { Role::Build } else { Role::Agent }));
    }
    let mut previous = Vec::with_capacity(accounts.len());
    for (id, user, identity, _) in &accounts {
        previous.push(machines::get(&store.conn, id)?);
        machines::adopt(&store.conn, &Account { id, host: &line.host, user, port: line.port, trust, pin: &pin, identity }, now)?;
    }
    let mut out = format!("Máquina «{}» en {}", line.set, line.host);
    let (mut ready, mut stops) = (0, None);
    for ((id, user, identity, role), prev) in accounts.iter().zip(previous.into_iter()) {
        let found = match check(store, &line.project, id, *role, now, send) {
            Ok(found) => { ready += 1; stops = stops.or(machines::stops_ms(&store.conn, id)?); found }
            Err(why) => {
                // Never clobber an already-working active account's identity when a mismatched/refused key is pasted.
                if let Some(prev) = prev {
                    let key_error = why.contains("SSH key refused") || why.contains("local SSH key permissions");
                    if key_error
                        && prev.state == "active"
                        && prev.pinned_host_key == pin
                        && prev.user == **user
                        && prev.identity_file.as_deref() != Some(identity.as_str())
                    {
                        if let Some(prev_identity) = prev.identity_file.as_deref() {
                            let _ = machines::adopt(&store.conn, &Account {
                                id,
                                host: &prev.host,
                                user: &prev.user,
                                port: prev.port,
                                trust: prev.trust,
                                pin: &prev.pinned_host_key,
                                identity: prev_identity,
                            }, now);
                        }
                    }
                }
                format!("no quedó lista. {why}")
            }
        };
        let _ = write!(out, "\n· {user}: {found}");
    }
    out.push_str(match ready {
        0 => "\nNo quedó conectada ninguna cuenta. Comprueba que la máquina siga encendida y pega la línea otra vez.",
        _ => "\nYa puedes pedir en el chat que compile o que un agente trabaje en la nube.",
    });
    if let Some(at) = stops {
        let _ = write!(out, "\nLa máquina se apaga sola a las {}.", store.clock(at));
    } else if line.google && ready > 0 {
        out.push_str("\nEl apagado automático no está activo todavía: detén la VM e iníciala otra vez, y pega la línea de nuevo.");
    }
    if line.google {
        out.push_str("\nGoogle cobra mientras esté encendida, y el disco siempre. Aether no comprueba la facturación.");
    }
    Ok(out)
}

fn check(store: &Store, project: &str, id: &str, role: Role, now: u64, send: &Transport<'_>) -> Result<String, String> {
    let machine = machines::get(&store.conn, id)?.ok_or(FOREIGN)?;
    let checked = equipos::check(store, &machine, now, send)?;
    if checked.facts.role != Some(role) || checked.machine.state != "active" {
        return Err("La máquina no pudo confirmar que aísla los trabajos. Ejecuta otra vez el instalador en ella.".into());
    }
    let grant = machines::get_grant(&store.conn, id, project)?;
    // Granting again what is already allowed would leave the open runs without their permission.
    if !(match role { Role::Build => grant.build, Role::Agent => grant.agent }) {
        machines::update_grant(&store.conn, id, project, role, true, grant.revision, Some(checked.machine.revision), now)?;
    }
    Ok(match role {
        Role::Build => "lista para compilar".into(),
        Role::Agent => checked.agents.keys().filter_map(|agent| profile_name(agent)).collect::<Vec<_>>().join(", "),
    })
}
