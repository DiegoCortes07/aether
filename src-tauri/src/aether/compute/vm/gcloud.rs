//! Automatic Google Cloud VM lifecycle over the user's already-authenticated `gcloud` CLI.
//!
//! Discovery is strictly read-only. Mutating actions (starting a stopped VM, surgically upgrading
//! `/usr/local/bin/aether-node` and the optional Windows x64 toolchain, or first-time provisioning)
//! run only after a single explicit typed confirmation card and never touch existing SSH keys,
//! `authorized_keys`, `.aether-state-id`, agent sessions, or agent policies during an upgrade.

use super::{
    super::{
        auto::Io,
        controller, equipos,
        machines::{self, Account, Machine, MachineTrust, Role},
        source::Checkout,
        store::Store,
    },
    extract_pasted_line, node_source, script_for_store, sources, unix_text, valid_pair_for_path,
};
use crate::aether::ConfirmPart;
use aether_run::{agent::profile_name, deliver, windows_release};
use serde_json::Value;
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

pub(in crate::aether::compute) mod inventory;
pub(in crate::aether::compute) mod restart;
pub(in crate::aether::compute) mod sessions;

/// Audit / background-process kind for `gcloud`-driven VM lifecycle actions.
pub(in crate::aether) const AUDIT: &str = "aether_cloud_vm";

#[cfg_attr(test, allow(dead_code))]
const MAX_STDOUT: usize = 1024 * 1024;
#[cfg_attr(test, allow(dead_code))]
const MAX_STDERR: usize = 256 * 1024;
const DISCOVER_TIMEOUT: Duration = Duration::from_secs(30);
const START_TIMEOUT: Duration = Duration::from_secs(180);
const STOP_TIMEOUT: Duration = Duration::from_secs(180);
const SSH_EXEC_TIMEOUT: Duration = Duration::from_secs(600);
const MINGW_TOOL: &str = "x86_64-w64-mingw32-gcc";

/// Pluggable execution boundary for `gcloud` invocations so unit tests never contact GCP.
pub(in crate::aether::compute) trait GcloudRunner: Send + Sync {
    fn run(
        &self,
        args: &[String],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<(i32, String, String), String>;
}

/// Real `gcloud` runner invoking the installed CLI directly with no shell and no interactive prompts.
#[cfg_attr(test, allow(dead_code))]
pub(in crate::aether::compute) struct SystemGcloudRunner;

impl GcloudRunner for SystemGcloudRunner {
    fn run(
        &self,
        args: &[String],
        stdin_bytes: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<(i32, String, String), String> {
        let Some(program) = resolve_gcloud_binary() else {
            return Err("gcloud_not_found: no se encontró gcloud CLI instalado en este PC".into());
        };
        let mut cmd = Command::new(&program);
        cmd.args(args)
            .env("CLOUDSDK_CORE_DISABLE_PROMPTS", "1")
            .stdin(if stdin_bytes.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("no se pudo ejecutar gcloud ({}): {e}", program.display()))?;
        let writer = if let Some(bytes) = stdin_bytes {
            let owned = bytes.to_vec();
            let mut pipe = child
                .stdin
                .take()
                .ok_or_else(|| "no se pudo abrir la entrada estándar de gcloud".to_owned())?;
            Some(thread::spawn(move || {
                let res = pipe.write_all(&owned);
                drop(pipe);
                res
            }))
        } else {
            None
        };
        let stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| "no se pudo leer la salida de gcloud".to_owned())?;
        let stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| "no se pudo leer el error de gcloud".to_owned())?;
        let out_reader = thread::spawn(move || read_capped(stdout_pipe, MAX_STDOUT));
        let err_reader = thread::spawn(move || read_capped(stderr_pipe, MAX_STDERR));

        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => {
                    terminate(&mut child);
                    break None;
                }
            }
            if Instant::now() >= deadline {
                terminate(&mut child);
                break None;
            }
            thread::sleep(Duration::from_millis(25));
        };
        if let Some(handle) = writer {
            let _ = handle.join();
        }
        let stdout = out_reader.join().ok().and_then(Result::ok).unwrap_or_default();
        let stderr = err_reader.join().ok().and_then(Result::ok).unwrap_or_default();
        let Some(status) = status else {
            return Err("gcloud excedió el tiempo límite esperando respuesta".into());
        };
        let code = status.code().unwrap_or(1);
        Ok((
            code,
            String::from_utf8_lossy(&stdout).into_owned(),
            String::from_utf8_lossy(&stderr).into_owned(),
        ))
    }
}

#[cfg_attr(test, allow(dead_code))]
fn read_capped<R: Read>(mut reader: R, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let keep = limit.saturating_sub(out.len()).min(n);
        out.extend_from_slice(&buf[..keep]);
    }
    Ok(out)
}

#[cfg_attr(test, allow(dead_code))]
fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Locates `gcloud.cmd` (Windows) or `gcloud` (Unix) without invoking a shell.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn resolve_gcloud_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    let names = ["gcloud.cmd", "gcloud.exe"];
    #[cfg(not(windows))]
    let names = ["gcloud"];

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let candidate = PathBuf::from(local)
                .join(r"Google\Cloud SDK\google-cloud-sdk\bin\gcloud.cmd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        for root in [r"C:\Program Files (x86)", r"C:\Program Files"] {
            let candidate = PathBuf::from(root)
                .join(r"Google\Cloud SDK\google-cloud-sdk\bin\gcloud.cmd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(not(windows))]
    {
        for candidate in ["/usr/bin/gcloud", "/usr/local/bin/gcloud"] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let candidate = PathBuf::from(home).join("google-cloud-sdk/bin/gcloud");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Scoped per-data-dir test runner registry (zero live gcloud in unit tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
struct UnavailableTestRunner;

#[cfg(test)]
impl GcloudRunner for UnavailableTestRunner {
    fn run(&self, _: &[String], _: Option<&[u8]>, _: Duration) -> Result<(i32, String, String), String> {
        Err("gcloud_not_found: gcloud desactivado en pruebas sin doble explícito".into())
    }
}

#[cfg(test)]
fn test_registry() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<dyn GcloudRunner>>> {
    static REG: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<dyn GcloudRunner>>>,
    > = std::sync::OnceLock::new();
    REG.get_or_init(Default::default)
}

/// Registers a mock `GcloudRunner` for a specific test `data_dir` (inherited across background
/// threads spawned for that `Store`) and automatically unregisters it on drop.
#[cfg(test)]
pub(in crate::aether::compute) struct TestGcloudScope {
    key: PathBuf,
}

#[cfg(test)]
impl TestGcloudScope {
    pub(in crate::aether::compute) fn install(
        data_dir: &Path,
        runner: Arc<dyn GcloudRunner>,
    ) -> Self {
        let key = data_dir.to_path_buf();
        test_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), runner);
        Self { key }
    }
}

#[cfg(test)]
impl Drop for TestGcloudScope {
    fn drop(&mut self) {
        test_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
}

/// Returns the active `GcloudRunner` for `data_dir`. In tests, defaults to an offline stub unless
/// registered via `TestGcloudScope` so no test ever invokes real `gcloud`.
pub(in crate::aether::compute) fn runner_for(data_dir: &Path) -> Arc<dyn GcloudRunner> {
    #[cfg(test)]
    {
        let map = test_registry().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(runner) = map
            .get(data_dir)
            .or_else(|| data_dir.parent().and_then(|parent| map.get(parent)))
            .cloned()
        {
            return runner;
        }
        return Arc::new(UnavailableTestRunner);
    }
    #[cfg(not(test))]
    {
        let _ = data_dir;
        Arc::new(SystemGcloudRunner)
    }
}

// ---------------------------------------------------------------------------
// Read-only GCE discovery & matching
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct GceVm {
    pub project: String,
    pub zone: String,
    pub name: String,
    pub status: String,
    pub nat_ip: Option<String>,
    pub machine_type: String,
    pub last_start_ts: Option<String>,
}

impl GceVm {
    pub(in crate::aether) fn is_running(&self) -> bool {
        self.status.eq_ignore_ascii_case("RUNNING")
    }

    pub(in crate::aether) fn masked_ip(&self) -> String {
        match self.nat_ip.as_deref() {
            Some(ip) => mask_ip(ip),
            None => "sin IP externa activa".into(),
        }
    }
}

fn mask_ip(ip: &str) -> String {
    let parts: Vec<&str> = ip.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        format!("{}.{}.*.*", parts[0], parts[1])
    } else {
        ip.to_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether::compute) enum Discovery {
    Found {
        account: String,
        project: String,
        vms: Vec<GceVm>,
    },
    Unavailable(String),
}

fn safe_gcp_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn tail_segment(url_or_name: &str) -> &str {
    url_or_name.rsplit('/').next().unwrap_or(url_or_name).trim()
}

pub(super) fn parse_auth_json(raw: &str) -> Option<String> {
    let list: Value = serde_json::from_str(raw).ok()?;
    let entries = list.as_array()?;
    for item in entries {
        if item.get("status").and_then(Value::as_str) == Some("ACTIVE") {
            if let Some(account) = item
                .get("account")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(account.to_owned());
            }
        }
    }
    None
}

pub(super) fn parse_instance_value(item: &Value, project: &str) -> Option<GceVm> {
    let name = item.get("name").and_then(Value::as_str)?.trim();
    let zone = tail_segment(item.get("zone").and_then(Value::as_str)?);
    let status = item.get("status").and_then(Value::as_str)?.trim();
    if !safe_gcp_token(project) || !safe_gcp_token(name) || !safe_gcp_token(zone) || status.is_empty() {
        return None;
    }
    let machine_type = item
        .get("machineType")
        .and_then(Value::as_str)
        .map(tail_segment)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_owned();
    let nat_ip = item
        .get("networkInterfaces")
        .and_then(Value::as_array)
        .and_then(|ifaces| {
            ifaces.iter().find_map(|iface| {
                iface
                    .get("accessConfigs")
                    .and_then(Value::as_array)
                    .and_then(|configs| {
                        configs.iter().find_map(|cfg| {
                            cfg.get("natIP")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|ip| !ip.is_empty() && machines::endpoint_ok(ip, "u", 22))
                                .map(str::to_owned)
                        })
                    })
            })
        });
    let last_start_ts = item
        .get("lastStartTimestamp")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some(GceVm {
        project: project.to_owned(),
        zone: zone.to_owned(),
        name: name.to_owned(),
        status: status.to_owned(),
        nat_ip,
        machine_type,
        last_start_ts,
    })
}

pub(super) fn parse_instances_json(raw: &str, project: &str) -> Result<Vec<GceVm>, String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|_| "no se pudo interpretar la lista de VMs de gcloud".to_owned())?;
    let Some(items) = parsed.as_array() else {
        return Err("respuesta inesperada al listar VMs en gcloud".into());
    };
    Ok(items
        .iter()
        .filter_map(|item| parse_instance_value(item, project))
        .collect())
}

/// Strictly read-only discovery via the user's local `gcloud` CLI.
pub(in crate::aether::compute) fn discover(runner: &dyn GcloudRunner) -> Discovery {
    let auth_args = vec![
        "auth".into(),
        "list".into(),
        "--filter=status:ACTIVE".into(),
        "--format=json".into(),
        "--quiet".into(),
    ];
    let (code, stdout, stderr) = match runner.run(&auth_args, None, DISCOVER_TIMEOUT) {
        Ok(res) => res,
        Err(why) => return Discovery::Unavailable(why),
    };
    if code != 0 {
        return Discovery::Unavailable(format!(
            "gcloud no pudo consultar la sesión activa ({})",
            brief_err(&stderr, &stdout)
        ));
    }
    let Some(account) = parse_auth_json(&stdout) else {
        return Discovery::Unavailable(
            "gcloud CLI no tiene sesión activa (ejecuta «gcloud auth login»)".into(),
        );
    };

    let proj_args = vec![
        "config".into(),
        "get-value".into(),
        "project".into(),
        "--quiet".into(),
    ];
    let (code, proj_out, proj_err) = match runner.run(&proj_args, None, DISCOVER_TIMEOUT) {
        Ok(res) => res,
        Err(why) => return Discovery::Unavailable(why),
    };
    let project = proj_out
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('('))
        .unwrap_or("")
        .to_owned();
    if code != 0 || !safe_gcp_token(&project) {
        let hint = if proj_err.trim().is_empty() {
            "ejecuta «gcloud config set project <ID>»".to_owned()
        } else {
            brief_err(&proj_err, &proj_out)
        };
        return Discovery::Unavailable(format!(
            "gcloud no tiene proyecto activo configurado ({hint})"
        ));
    }

    // List across ALL zones (never rely on gcloud's default compute/zone!).
    let list_args = vec![
        "compute".into(),
        "instances".into(),
        "list".into(),
        format!("--project={project}"),
        "--format=json".into(),
        "--quiet".into(),
    ];
    let (code, list_out, list_err) = match runner.run(&list_args, None, DISCOVER_TIMEOUT) {
        Ok(res) => res,
        Err(why) => return Discovery::Unavailable(why),
    };
    if code != 0 {
        return Discovery::Unavailable(format!(
            "gcloud no pudo listar las VMs del proyecto {project} ({})",
            brief_err(&list_err, &list_out)
        ));
    }
    let vms = match parse_instances_json(&list_out, &project) {
        Ok(vms) => vms,
        Err(why) => return Discovery::Unavailable(why),
    };
    Discovery::Found { account, project, vms }
}

/// Matches a discovered GCE VM against `runs.db` machines (by explicit name, IP match, or sole VM).
pub(in crate::aether::compute) fn match_vm(
    vms: &[GceVm],
    registered: &[Machine],
    wanted: Option<&str>,
) -> Option<GceVm> {
    let active_machines: Vec<&Machine> = registered
        .iter()
        .filter(|m| m.state != "removed")
        .collect();

    if let Some(name) = wanted.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(vm) = vms.iter().find(|vm| vm.name.eq_ignore_ascii_case(name)) {
            return Some(vm.clone());
        }
        let hosts: Vec<&str> = active_machines
            .iter()
            .filter(|m| {
                m.id == name
                    || m.id
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with('-'))
            })
            .map(|m| m.host.as_str())
            .collect();
        if let Some(vm) = vms
            .iter()
            .find(|vm| vm.nat_ip.as_deref().is_some_and(|ip| hosts.contains(&ip)))
        {
            return Some(vm.clone());
        }
        // If VM is stopped (no ephemeral natIP) and there is a single VM in the project, match it.
        if vms.len() == 1 && !hosts.is_empty() {
            return Some(vms[0].clone());
        }
        return None;
    }

    // Prefer a VM whose external IP matches a registered Google (or active) machine.
    let mut ranked: Vec<(u8, &GceVm)> = Vec::new();
    for vm in vms {
        if let Some(ip) = vm.nat_ip.as_deref() {
            if let Some(m) = active_machines.iter().find(|m| m.host == ip) {
                let score = match (m.trust, m.state.as_str()) {
                    (MachineTrust::Google, "active") => 0,
                    (MachineTrust::Google, _) => 1,
                    (_, "active") => 2,
                    _ => 3,
                };
                ranked.push((score, vm));
            }
        }
    }
    ranked.sort_by_key(|(score, vm)| (*score, vm.name.as_str()));
    if let Some((_, vm)) = ranked.first() {
        return Some((*vm).clone());
    }

    // Single VM in the project (fresh setup or stopped VM with ephemeral IP).
    if vms.len() == 1 {
        return Some(vms[0].clone());
    }
    None
}

pub(in crate::aether::compute) fn gcloud_ssh_key_exists() -> bool {
    let home = ["USERPROFILE", "HOME"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|p| p.is_absolute());
    let Some(home) = home else {
        return false;
    };
    home.join(".ssh").join("google_compute_engine").is_file()
}

// ---------------------------------------------------------------------------
// Plans & confirmation card formatting
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) enum VmAction {
    /// VM already paired with valid keys: start if stopped, surgically upgrade `/usr/local/bin/aether-node`
    /// and optional Windows x64 toolchain without touching SSH keys, `authorized_keys`, `.aether-state-id`,
    /// agent logins, or agent policies.
    SurgicalUpgrade {
        start_vm: bool,
        upgrade_node: bool,
        install_windows: bool,
    },
    /// First-time provisioning or key-refusal reconciliation: upload `aether-vm.sh` using
    /// `active_valid_set`, execute non-interactively (`--windows` when requested), and auto-connect.
    Provision {
        start_vm: bool,
        install_windows: bool,
        reason: String,
    },
}

/// Complete upfront plan for `cloud_machine(action="prepare", mode="auto")`.
#[derive(Clone, Debug)]
pub(in crate::aether) struct VmPlan {
    pub project: String,
    pub repo_root: PathBuf,
    pub vm: GceVm,
    pub action: VmAction,
    pub registered_accounts: Vec<String>,
    pub first_gcloud_ssh_bootstrap: bool,
}

impl VmPlan {
    pub(in crate::aether) fn target_lock(&self) -> String {
        format!("vm:{}:{}", self.vm.project, self.vm.name)
    }

    pub(in crate::aether) fn summary(&self) -> String {
        match &self.action {
            VmAction::SurgicalUpgrade {
                start_vm,
                upgrade_node,
                install_windows,
            } => {
                let mut verbs = Vec::new();
                if *start_vm {
                    verbs.push("encender");
                }
                if *upgrade_node {
                    verbs.push("actualizar aether-node");
                }
                if *install_windows {
                    verbs.push("activar compilación Windows x64");
                }
                if verbs.is_empty() {
                    verbs.push("verificar");
                }
                format!(
                    "{} en la VM «{}» ({}) vía gcloud",
                    verbs.join(", "),
                    self.vm.name,
                    self.vm.zone
                )
            }
            VmAction::Provision {
                start_vm,
                install_windows,
                ..
            } => {
                let mut parts = Vec::new();
                if *start_vm {
                    parts.push("encender");
                }
                parts.push("preparar y vincular");
                if *install_windows {
                    parts.push("con soporte Windows x64");
                }
                format!(
                    "{} la VM «{}» ({}) vía gcloud",
                    parts.join(" "),
                    self.vm.name,
                    self.vm.zone
                )
            }
        }
    }

    pub(in crate::aether) fn facts(&self) -> Vec<(&'static str, String)> {
        let mut facts = vec![
            (
                "VM de Google Cloud",
                format!(
                    "{} · proyecto {} · zona {} · {} · estado {} · IP {}",
                    self.vm.name,
                    self.vm.project,
                    self.vm.zone,
                    self.vm.machine_type,
                    self.vm.status,
                    self.vm.masked_ip()
                ),
            ),
            (
                "Cuentas registradas",
                if self.registered_accounts.is_empty() {
                    "ninguna todavía (se registrarán automáticamente)".into()
                } else {
                    self.registered_accounts.join(", ")
                },
            ),
        ];
        match &self.action {
            VmAction::SurgicalUpgrade {
                start_vm,
                upgrade_node,
                install_windows,
            } => {
                let mut steps = Vec::new();
                if *start_vm {
                    steps.push("encender instancia GCE y esperar SSH");
                }
                if *upgrade_node {
                    steps.push("compilar y sustituir atómicamente /usr/local/bin/aether-node");
                }
                if *install_windows {
                    steps.push("instalar MinGW + rust-std Windows x64 y activar releaseWindows en aether-build");
                }
                steps.push("comprobar hello y probe en cada cuenta");
                facts.push(("Operación automática", format!("actualización quirúrgica: {}", steps.join(" → "))));
                facts.push((
                    "Se conserva intacto",
                    "claves SSH, authorized_keys, state_id, sesiones de agentes y políticas de agentes".into(),
                ));
            }
            VmAction::Provision {
                start_vm,
                install_windows,
                reason,
            } => {
                let mut steps = Vec::new();
                if *start_vm {
                    steps.push("encender instancia GCE");
                }
                steps.push(if *install_windows {
                    "subir y ejecutar aether-vm.sh --windows"
                } else {
                    "subir y ejecutar aether-vm.sh"
                });
                steps.push("registrar cuentas y verificar hello/probe sin copiar líneas");
                facts.push(("Operación automática", steps.join(" → ")));
                facts.push(("Motivo", reason.clone()));
                facts.push((
                    "Se conserva intacto",
                    "cuentas existentes, sesiones de agentes iniciadas y repositorios bare".into(),
                ));
            }
        }
        facts
    }

    pub(in crate::aether) fn details(&self) -> String {
        self.facts()
            .into_iter()
            .fold(String::new(), |text, (name, value)| format!("{text}\n{name}: {value}"))
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(self.summary())];
        parts.extend(
            self.facts()
                .into_iter()
                .map(|(name, value)| ConfirmPart::data(name, value)),
        );
        parts
    }

    pub(in crate::aether) fn consequences(&self) -> Vec<&'static str> {
        let mut out = vec![
            "Corre en segundo plano usando tu sesión activa de gcloud CLI; puedes seguir escribiendo y te aviso al terminar.",
            "Google Cloud cobra mientras la VM está encendida, y el disco/IP reservada mientras existan.",
        ];
        if self.first_gcloud_ssh_bootstrap {
            out.push("Primera conexión SSH de gcloud en este PC: creará automáticamente la clave ~/.ssh/google_compute_engine (--quiet) sin pedir contraseña.");
        }
        out
    }
}

/// Optional automatic VM start/upgrade step attached directly onto a `DeliveryPlan` confirmation card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct VmPreflight {
    pub vm: GceVm,
    pub start_vm: bool,
    pub upgrade_node: bool,
    pub install_windows: bool,
    pub first_gcloud_ssh_bootstrap: bool,
}

impl VmPreflight {
    pub(in crate::aether) fn describe_es(&self) -> String {
        let mut parts = Vec::new();
        if self.start_vm {
            parts.push(format!("encender «{}» ({})", self.vm.name, self.vm.zone));
        }
        if self.upgrade_node {
            parts.push("actualizar /usr/local/bin/aether-node".into());
        }
        if self.install_windows {
            parts.push("activar MinGW + rust-std Windows x64".into());
        }
        format!(
            "vía gcloud ({}) sin tocar claves ni sesiones",
            parts.join(" + ")
        )
    }
}

// ---------------------------------------------------------------------------
// Planning (`prepare_vm_plan`)
// ---------------------------------------------------------------------------

fn matching_registered(
    db: &Store,
    vm: &GceVm,
    wanted: Option<&str>,
) -> Result<Vec<Machine>, String> {
    let all = machines::list(&db.conn)?;
    let mut matched: Vec<Machine> = all
        .iter()
        .filter(|m| m.state != "removed")
        .filter(|m| match vm.nat_ip.as_deref() {
            Some(ip) => m.host == ip,
            None => m.trust == MachineTrust::Google,
        })
        .cloned()
        .collect();
    if matched.is_empty() {
        if let Some(name) = wanted.map(str::trim).filter(|s| !s.is_empty()) {
            matched = all
                .into_iter()
                .filter(|m| {
                    m.state != "removed"
                        && (m.id == name
                            || m.id
                                .strip_prefix(name)
                                .is_some_and(|rest| rest.starts_with('-')))
                })
                .collect();
        }
    }
    Ok(matched)
}

fn local_managed_keys_valid(db: &Store, accounts: &[Machine]) -> bool {
    let keys_root = controller::keys(&db.dir);
    for m in accounts {
        let Some(identity) = m.identity_file.as_deref() else {
            return false;
        };
        let path = Path::new(identity);
        if path.starts_with(&keys_root) && !valid_pair_for_path(path) {
            return false;
        }
    }
    true
}

/// Read-only preflight that inspects `gcloud` and `runs.db` to plan a 1-confirmation automatic VM action.
///
/// Returns `Ok(Err(reason))` when `gcloud` CLI is not available/authenticated so callers with
/// `mode=None` can fall back cleanly to the offline `aether-vm.sh` installer.
pub(in crate::aether::compute) fn prepare_vm_plan(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    wanted_machine: Option<&str>,
    install_windows: bool,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<Result<VmPlan, String>, String> {
    machines::initialize(&db.conn)?;
    let vms = match discover(runner) {
        Discovery::Found { vms, project: gcp_project, .. } => {
            if vms.is_empty() {
                return Err(format!(
                    "no se encontró ninguna VM de Compute Engine en el proyecto «{gcp_project}»"
                ));
            }
            vms
        }
        Discovery::Unavailable(reason) => return Ok(Err(reason)),
    };

    let all_registered = machines::list(&db.conn)?;
    let Some(vm) = match_vm(&vms, &all_registered, wanted_machine) else {
        let names = vms
            .iter()
            .map(|v| format!("{} ({})", v.name, v.zone))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "no pude identificar una única VM entre [{names}]; indica cuál quieres usar con «machine»"
        ));
    };

    let matched = matching_registered(db, &vm, wanted_machine)?;
    let registered_accounts: Vec<String> = matched.iter().map(|m| m.id.clone()).collect();
    let start_vm = !vm.is_running();
    let first_gcloud_ssh_bootstrap = !gcloud_ssh_key_exists();

    let action = if matched.is_empty() {
        VmAction::Provision {
            start_vm,
            install_windows,
            reason: "la VM aún no está registrada en este Aether".into(),
        }
    } else if !local_managed_keys_valid(db, &matched) {
        VmAction::Provision {
            start_vm,
            install_windows,
            reason: "las claves SSH locales no pasaron la validación de OpenSSH; se generará un juego válido".into(),
        }
    } else if start_vm {
        // VM is stopped and registered local keys are valid: start + surgical upgrade preserves everything.
        VmAction::SurgicalUpgrade {
            start_vm: true,
            upgrade_node: true,
            install_windows,
        }
    } else {
        // VM is running: probe registered accounts read-only to see if keys work and whether upgrade/MinGW is needed.
        let mut key_refused = false;
        let mut needs_node = false;
        let mut needs_windows = false;
        let mut probed_build = false;
        for m in &matched {
            let role = machines::role(&db.conn, &m.id)?;
            match equipos::check(db, m, (io.now)(), io.request) {
                Ok(checked) => {
                    if checked.outdated {
                        needs_node = true;
                    }
                    match role {
                        Some(Role::Build) => {
                            probed_build = true;
                            if !checked.caps.iter().any(|c| c == deliver::CAPABILITY) {
                                needs_node = true;
                            }
                            if install_windows
                                && (!checked.caps.iter().any(|c| c == windows_release::CAPABILITY)
                                    || !checked.facts.tools.iter().any(|t| t == MINGW_TOOL))
                            {
                                needs_windows = true;
                            }
                        }
                        Some(Role::Agent) => {
                            if !checked.caps.iter().any(|c| c == deliver::REPAIR_CAPABILITY) {
                                needs_node = true;
                            }
                        }
                        None => {
                            needs_node = true;
                        }
                    }
                }
                Err(why) => {
                    if why.contains("SSH key refused") || why.contains("local SSH key permissions") {
                        key_refused = true;
                        break;
                    }
                    needs_node = true;
                }
            }
        }
        if key_refused {
            VmAction::Provision {
                start_vm: false,
                install_windows,
                reason: "la VM rechazó las claves SSH registradas; se reconciliará la vinculación conservando sesiones".into(),
            }
        } else {
            if install_windows && !probed_build {
                needs_windows = true;
            }
            VmAction::SurgicalUpgrade {
                start_vm: false,
                upgrade_node: needs_node,
                install_windows: needs_windows,
            }
        }
    };

    Ok(Ok(VmPlan {
        project: project.to_owned(),
        repo_root: repo.root.to_path_buf(),
        vm,
        action,
        registered_accounts,
        first_gcloud_ssh_bootstrap,
    }))
}

// ---------------------------------------------------------------------------
// Tar builder & remote surgical script builder
// ---------------------------------------------------------------------------

/// Packs `vm::SOURCES` (`crates/aether-node` + `crates/aether-run`) into an uncompressed POSIX
/// `ustar` archive with `\n` line endings, matching `vm::node_source()` byte-for-byte.
pub(super) fn build_sources_tar() -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(512 * 1024);
    for (path, text) in sources() {
        let normalized = unix_text(text);
        let bytes = normalized.as_bytes();
        append_tar_file(&mut out, path, bytes)?;
    }
    // End-of-archive marker: two 512-byte zero blocks.
    out.resize(out.len() + 1024, 0);
    Ok(out)
}

fn append_tar_file(out: &mut Vec<u8>, name: &str, data: &[u8]) -> Result<(), String> {
    if name.len() > 100 || !name.is_ascii() || name.starts_with('/') || name.contains("..") {
        return Err(format!("ruta no válida para el archivo tar del nodo: {name}"));
    }
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_oct = format!("{:011o}\0", data.len());
    header[124..136].copy_from_slice(size_oct.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[265..270].copy_from_slice(b"root\0");
    header[297..302].copy_from_slice(b"root\0");

    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    let chksum = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(chksum.as_bytes());

    out.extend_from_slice(&header);
    out.extend_from_slice(data);
    let rem = data.len() % 512;
    if rem != 0 {
        out.resize(out.len() + (512 - rem), 0);
    }
    Ok(())
}

fn lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Builds the idempotent, non-destructive remote bash script uploaded via `gcloud compute scp`
/// and executed via `sudo bash /tmp/aether-node-upd-<id>.sh` (never over `stdin`, because
/// Windows `gcloud compute ssh --quiet` uses PuTTY `plink` with `putty_force_connect`, which
/// feeds `y\n` into remote `stdin`).
///
/// Guarantees:
/// - Compiles `aether-node` as `nobody` with `AETHER_NODE_SOURCE=$SOURCE` and swaps
///   `/usr/local/bin/aether-node` atomically (`root:root`, `0755`, `/usr/local{,/bin}` `g-w,o-w`).
/// - Optionally installs MinGW + matching `rust-std-<ver>-x86_64-pc-windows-gnu` (never touching
///   `rustc`/`cargo` so `/var/cache/aether-node/<proj>/toolchain.json` stays valid!) and atomically
///   enables `releaseWindows: true` in `/home/aether-build/.config/aether-node/policy.json`.
/// - Never touches SSH keys, `authorized_keys`, `.aether-state-id`, agent logins, or agent policies.
pub(super) fn surgical_upgrade_script(
    remote_tar: Option<&str>,
    remote_script: Option<&str>,
    source_hash: &str,
    project_id: &str,
    upgrade_node: bool,
    install_windows: bool,
) -> Result<String, String> {
    if !lower_hex(source_hash, 64) || !lower_hex(project_id, 64) {
        return Err("identificador de origen o proyecto inválido para actualización remota".into());
    }
    let valid_tmp = |path: &str, prefix: &str| {
        path.starts_with(prefix)
            && path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
    };
    if let Some(tar) = remote_tar {
        if !valid_tmp(tar, "/tmp/aether-node-src-") {
            return Err("ruta temporal remota no válida".into());
        }
    }
    if let Some(script_path) = remote_script {
        if !valid_tmp(script_path, "/tmp/aether-node-upd-") {
            return Err("ruta temporal remota de script no válida".into());
        }
    }

    let tar_path = remote_tar.unwrap_or("");
    let script_path = remote_script.unwrap_or("");
    let mut s = String::new();
    let _ = writeln!(s, "set -Eeuo pipefail");
    let _ = writeln!(s, "exec </dev/null");
    let _ = writeln!(s, "umask 022");
    let _ = writeln!(s, "export LC_ALL=C.UTF-8 DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a");
    let _ = writeln!(s, "NODE_BIN=/usr/local/bin/aether-node");
    let _ = writeln!(s, "LIB=/usr/local/lib/aether-node");
    let _ = writeln!(s, "SOURCE='{source_hash}'");
    let _ = writeln!(s, "PROJECT='{project_id}'");
    let _ = writeln!(s, "TAR_FILE='{tar_path}'");
    let _ = writeln!(s, "SCRIPT_FILE='{script_path}'");
    let _ = writeln!(s, "WORK=$(mktemp -d /var/tmp/aether-node-upd.XXXXXX)");
    let _ = writeln!(s, "chmod 755 \"$WORK\"");
    s.push_str("trap 'rm -rf -- \"$WORK\"; [ -z \"$TAR_FILE\" ] || rm -f -- \"$TAR_FILE\"; [ -z \"$SCRIPT_FILE\" ] || rm -f -- \"$SCRIPT_FILE\"' EXIT\n");

    s.push_str(
        r#"as_user() {
  local user=$1 folder=$2 home; shift 2
  home=$(getent passwd "$user" | cut -d: -f6)
  setpriv --reuid "$(id -u "$user")" --regid "$(id -g "$user")" --init-groups env -i -C "$folder" HOME="$home" USER="$user" \
    LOGNAME="$user" SHELL=/bin/bash TERM=dumb LANG=C.UTF-8 PATH="$home/.local/bin:/usr/local/bin:/usr/bin:/bin" \
    XDG_RUNTIME_DIR="/run/user/$(id -u "$user")" "$@"
}
"#,
    );

    if upgrade_node {
        s.push_str(
            r#"if [ ! -x "$NODE_BIN" ] || [ "$(cat "$LIB/source" 2>/dev/null || true)" != "$SOURCE" ]; then
  mkdir -p "$WORK/code" "$WORK/build"
  tar -xf "$TAR_FILE" -C "$WORK/code"
  chown -R nobody "$WORK"
  as_user nobody "$WORK/build" env HOME="$WORK/build" CARGO_HOME="$WORK/build/cargo" CARGO_TARGET_DIR="$WORK/build/target" AETHER_NODE_SOURCE="$SOURCE" \
    /usr/bin/cargo build --quiet --locked --release --manifest-path "$WORK/code/crates/aether-node/Cargo.toml" --bin aether-node
  chmod g-w,o-w /usr/local /usr/local/bin
  install -o root -g root -m 755 "$WORK/build/target/release/aether-node" "$NODE_BIN.new"
  mv -f "$NODE_BIN.new" "$NODE_BIN"
  mkdir -p "$LIB"
  printf '%s\n' "$SOURCE" > "$LIB/source"
fi
"#,
        );
    }

    if install_windows {
        s.push_str(
            r#"if [ ! -x /usr/bin/x86_64-w64-mingw32-gcc ]; then
  apt-get -o DPkg::Lock::Timeout=600 update -qq
  apt-get -o DPkg::Lock::Timeout=600 install -y -qq --no-install-recommends \
    gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64 mingw-w64-x86-64-dev >/dev/null
fi
[ -x /usr/bin/x86_64-w64-mingw32-gcc ] || { echo 'missing /usr/bin/x86_64-w64-mingw32-gcc' >&2; exit 1; }
lib=$(/usr/bin/rustc --print target-libdir --target x86_64-pc-windows-gnu)
if ! compgen -G "$lib/libstd-*.rlib" >/dev/null; then
  version=$(/usr/bin/rustc --version | awk '{ print $2 }')
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "unexpected rustc version: $version" >&2; exit 1; }
  from=https://static.rust-lang.org/dist
  name="rust-std-$version-x86_64-pc-windows-gnu"
  curl -fsSL "$from/$name.tar.xz" -o "$WORK/$name.tar.xz"
  curl -fsSL "$from/$name.tar.xz.sha256" -o "$WORK/$name.tar.xz.sha256"
  (cd "$WORK" && sha256sum --check --quiet "$name.tar.xz.sha256")
  tar -xJf "$WORK/$name.tar.xz" -C "$WORK"
  "$WORK/$name/install.sh" --prefix=/usr --disable-ldconfig >/dev/null
  compgen -G "$lib/libstd-*.rlib" >/dev/null || { echo 'missing rust-std windows target after install' >&2; exit 1; }
fi
if id aether-build >/dev/null 2>&1; then
  bhome=$(getent passwd aether-build | cut -d: -f6)
  bpolicy="$bhome/.config/aether-node/policy.json"
  if [ -f "$bpolicy" ] && [ ! -L "$bpolicy" ]; then
    as_user aether-build / /usr/bin/node - "$bpolicy" "$PROJECT" <<'NODE'
const [file, project] = process.argv.slice(2);
const fs = require('fs');
const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
if (saved.projects && saved.projects[project] && saved.projects[project].releaseWindows !== true) {
  saved.projects[project].releaseWindows = true;
  fs.writeFileSync(`${file}.new`, JSON.stringify(saved, null, 2) + '\n', { mode: 0o600 });
  fs.renameSync(`${file}.new`, file);
}
NODE
  fi
fi
"#,
        );
    }

    let _ = writeln!(s, "echo AETHER_SURGICAL_OK");
    Ok(s)
}

// ---------------------------------------------------------------------------
// Execution (`execute_vm_plan`, `execute_preflight`)
// ---------------------------------------------------------------------------

struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn gcloud_ssh_args(vm: &GceVm, command: &str) -> Result<Vec<String>, String> {
    if !safe_gcp_token(&vm.project) || !safe_gcp_token(&vm.zone) || !safe_gcp_token(&vm.name) {
        return Err("identificador de VM de Google Cloud no válido".into());
    }
    Ok(vec![
        "compute".into(),
        "ssh".into(),
        "--quiet".into(),
        format!("--zone={}", vm.zone),
        format!("--project={}", vm.project),
        vm.name.clone(),
        format!("--command={command}"),
    ])
}

fn gcloud_scp_args(vm: &GceVm, local: &Path, remote_path: &str) -> Result<Vec<String>, String> {
    if !safe_gcp_token(&vm.project) || !safe_gcp_token(&vm.zone) || !safe_gcp_token(&vm.name) {
        return Err("identificador de VM de Google Cloud no válido".into());
    }
    Ok(vec![
        "compute".into(),
        "scp".into(),
        "--quiet".into(),
        format!("--zone={}", vm.zone),
        format!("--project={}", vm.project),
        local.to_string_lossy().into_owned(),
        format!("{}:{remote_path}", vm.name),
    ])
}

fn start_and_wait_vm(
    vm: &GceVm,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<GceVm, String> {
    if !safe_gcp_token(&vm.project) || !safe_gcp_token(&vm.zone) || !safe_gcp_token(&vm.name) {
        return Err("identificador de VM de Google Cloud no válido".into());
    }
    (io.say)(&format!("encendiendo VM «{}» ({})", vm.name, vm.zone));
    let start_args = vec![
        "compute".into(),
        "instances".into(),
        "start".into(),
        vm.name.clone(),
        format!("--zone={}", vm.zone),
        format!("--project={}", vm.project),
        "--quiet".into(),
    ];
    let (code, stdout, stderr) = runner.run(&start_args, None, START_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "gcloud no pudo encender la VM «{}»: {}",
            vm.name,
            brief_err(&stderr, &stdout)
        ));
    }

    let describe_args = vec![
        "compute".into(),
        "instances".into(),
        "describe".into(),
        vm.name.clone(),
        format!("--zone={}", vm.zone),
        format!("--project={}", vm.project),
        "--format=json".into(),
        "--quiet".into(),
    ];
    let mut current = vm.clone();
    for attempt in 0..30 {
        let (code, out, err) = runner.run(&describe_args, None, DISCOVER_TIMEOUT)?;
        if code == 0 {
            if let Ok(val) = serde_json::from_str::<Value>(&out) {
                if let Some(parsed) = parse_instance_value(&val, &vm.project) {
                    current = parsed;
                    if current.is_running() && current.nat_ip.is_some() {
                        break;
                    }
                }
            }
        } else if attempt == 29 {
            return Err(format!(
                "no se pudo confirmar el arranque de «{}»: {}",
                vm.name,
                brief_err(&err, &out)
            ));
        }
        if !(io.wait)(Duration::from_secs(3)) {
            return Err("espera de arranque de VM cancelada al cerrar Aether".into());
        }
    }
    if !current.is_running() {
        return Err(format!(
            "la VM «{}» no llegó a estado RUNNING (estado actual: {})",
            current.name, current.status
        ));
    }

    // Wait for sshd on the freshly booted VM to accept commands.
    (io.say)(&format!("esperando SSH en «{}»", current.name));
    let ping_args = gcloud_ssh_args(&current, "true")?;
    for attempt in 0..8 {
        let res = runner.run(&ping_args, None, Duration::from_secs(30));
        if matches!(res, Ok((0, _, _))) {
            return Ok(current);
        }
        if attempt == 7 {
            let why = match res {
                Ok((_, out, err)) => brief_err(&err, &out),
                Err(why) => why,
            };
            return Err(format!(
                "la VM «{}» encendió pero SSH no respondió a tiempo: {why}",
                current.name
            ));
        }
        if !(io.wait)(Duration::from_secs(4)) {
            return Err("espera de SSH en la VM cancelada al cerrar Aether".into());
        }
    }
    Ok(current)
}

/// If a VM restarted with a new ephemeral IP, update matching accounts in `runs.db` ONLY when the
/// VM's ed25519 SSH host key fingerprint matches the previously pinned fingerprint.
fn reconcile_ip_if_changed(
    db: &mut Store,
    old_ip: Option<&str>,
    vm: &GceVm,
    now: u64,
    runner: &dyn GcloudRunner,
) -> Result<(), String> {
    let Some(new_ip) = vm.nat_ip.as_deref() else {
        return Ok(());
    };
    if old_ip == Some(new_ip) {
        return Ok(());
    }
    let ssh_args = gcloud_ssh_args(vm, "cat /etc/ssh/ssh_host_ed25519_key.pub")?;
    let (code, stdout, _) = runner.run(&ssh_args, None, DISCOVER_TIMEOUT)?;
    if code != 0 {
        return Ok(());
    }
    let Some(line) = stdout.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let kind = parts.next()?;
        let key = parts.next()?;
        (kind == "ssh-ed25519").then(|| format!("{kind} {key}"))
    }) else {
        return Ok(());
    };
    let Ok((canonical_pin, fingerprint)) = machines::parse_pin(&line) else {
        return Ok(());
    };
    for m in machines::list(&db.conn)? {
        if m.state == "removed" || m.trust != MachineTrust::Google || m.host == new_ip {
            continue;
        }
        if m.fingerprint != fingerprint {
            continue;
        }
        if let Some(identity) = m.identity_file.as_deref() {
            let _ = machines::adopt(
                &db.conn,
                &Account {
                    id: &m.id,
                    host: new_ip,
                    user: &m.user,
                    port: m.port,
                    trust: m.trust,
                    pin: &canonical_pin,
                    identity,
                },
                now,
            );
        }
    }
    Ok(())
}

fn run_surgical_upgrade(
    vm: &GceVm,
    project: &str,
    upgrade_node: bool,
    install_windows: bool,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<(), String> {
    if !upgrade_node && !install_windows {
        return Ok(());
    }
    let source_hash = node_source();
    let op_id = uuid::Uuid::new_v4().simple().to_string();
    let mut _local_tar_guard = None;
    let remote_tar = if upgrade_node {
        (io.say)(&format!("subiendo código de aether-node a «{}»", vm.name));
        let tar_bytes = build_sources_tar()?;
        let local_tar = std::env::temp_dir().join(format!("aether-node-src-{op_id}.tar"));
        fs::write(&local_tar, &tar_bytes)
            .map_err(|e| format!("no se pudo preparar el archivo temporal de aether-node: {e}"))?;
        let remote = format!("/tmp/aether-node-src-{op_id}.tar");
        let scp_args = gcloud_scp_args(vm, &local_tar, &remote)?;
        _local_tar_guard = Some(TempFileGuard(local_tar));
        let (code, stdout, stderr) = runner.run(&scp_args, None, START_TIMEOUT)?;
        if code != 0 {
            return Err(format!(
                "gcloud compute scp falló al subir aether-node: {}",
                brief_err(&stderr, &stdout)
            ));
        }
        Some(remote)
    } else {
        None
    };

    let remote_script = format!("/tmp/aether-node-upd-{op_id}.sh");
    let script = surgical_upgrade_script(
        remote_tar.as_deref(),
        Some(&remote_script),
        &source_hash,
        project,
        upgrade_node,
        install_windows,
    )?;
    let local_script = std::env::temp_dir().join(format!("aether-node-upd-{op_id}.sh"));
    fs::write(&local_script, script.as_bytes())
        .map_err(|e| format!("no se pudo preparar el script temporal de actualización: {e}"))?;
    let _local_script_guard = TempFileGuard(local_script.clone());
    let scp_script_args = gcloud_scp_args(vm, &local_script, &remote_script)?;
    let (code, stdout, stderr) = runner.run(&scp_script_args, None, START_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "gcloud compute scp falló al subir el script de actualización: {}",
            brief_err(&stderr, &stdout)
        ));
    }

    let step_msg = match (upgrade_node, install_windows) {
        (true, true) => format!("compilando aether-node y toolchain Windows x64 en «{}»", vm.name),
        (true, false) => format!("compilando aether-node en «{}»", vm.name),
        (false, true) => format!("instalando MinGW y rust-std Windows x64 en «{}»", vm.name),
        (false, false) => unreachable!(),
    };
    (io.say)(&step_msg);
    let ssh_args = gcloud_ssh_args(vm, &format!("sudo bash {remote_script}"))?;
    let (code, stdout, stderr) = runner.run(&ssh_args, None, SSH_EXEC_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "falló la actualización quirúrgica en «{}»: {}",
            vm.name,
            brief_err(&stderr, &stdout)
        ));
    }
    Ok(())
}

fn run_provision(
    db: &mut Store,
    repo: &Checkout<'_>,
    vm: &GceVm,
    project: &str,
    install_windows: bool,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<String, String> {
    (io.say)(&format!("generando y subiendo instalador a «{}»", vm.name));
    let (_set, script_text) = script_for_store(db, repo, project)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let local_sh = std::env::temp_dir().join(format!("aether-vm-{id}.sh"));
    fs::write(&local_sh, script_text.as_bytes())
        .map_err(|e| format!("no se pudo guardar el instalador temporal: {e}"))?;
    let _guard = TempFileGuard(local_sh.clone());
    let remote_sh = format!("/tmp/aether-vm-{id}.sh");
    let scp_args = gcloud_scp_args(vm, &local_sh, &remote_sh)?;
    let (code, stdout, stderr) = runner.run(&scp_args, None, START_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "gcloud compute scp falló al subir el instalador: {}",
            brief_err(&stderr, &stdout)
        ));
    }

    let remote_wrapper = format!("/tmp/aether-vm-run-{id}.sh");
    let flag = if install_windows { " --windows" } else { "" };
    let wrapper = format!(
        "set -Eeuo pipefail\nexec </dev/null\ntrap 'rm -f -- {remote_sh} {remote_wrapper}' EXIT\nbash {remote_sh}{flag}\n"
    );
    let local_wrapper = std::env::temp_dir().join(format!("aether-vm-run-{id}.sh"));
    fs::write(&local_wrapper, wrapper.as_bytes())
        .map_err(|e| format!("no se pudo guardar el lanzador temporal del instalador: {e}"))?;
    let _wrapper_guard = TempFileGuard(local_wrapper.clone());
    let scp_wrapper_args = gcloud_scp_args(vm, &local_wrapper, &remote_wrapper)?;
    let (code, stdout, stderr) = runner.run(&scp_wrapper_args, None, START_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "gcloud compute scp falló al subir el lanzador del instalador: {}",
            brief_err(&stderr, &stdout)
        ));
    }

    (io.say)(&format!("ejecutando instalador en «{}»", vm.name));
    let ssh_args = gcloud_ssh_args(vm, &format!("sudo bash {remote_wrapper}"))?;
    let (code, stdout, stderr) = runner.run(&ssh_args, None, SSH_EXEC_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "el instalador en «{}» falló: {}",
            vm.name,
            brief_err(&stderr, &stdout)
        ));
    }
    let Some(line) = extract_pasted_line(&stdout) else {
        return Err(format!(
            "el instalador terminó en «{}» pero no devolvió la línea «aether-vm1:...:fin»",
            vm.name
        ));
    };
    (io.say)("registrando y verificando cuentas en Aether");
    super::connect(db, &line, (io.now)(), io.request)
}

/// Runs the confirmed `VmPlan` end-to-end and verifies every registered account via `equipos::check`.
pub(in crate::aether::compute) fn execute_vm_plan(
    db: &mut Store,
    repo: &Checkout<'_>,
    plan: &VmPlan,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<String, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;

    let old_ip = plan.vm.nat_ip.clone();
    let mut vm = plan.vm.clone();
    let start_vm = match &plan.action {
        VmAction::SurgicalUpgrade { start_vm, .. } | VmAction::Provision { start_vm, .. } => *start_vm,
    };
    if start_vm {
        vm = start_and_wait_vm(&vm, io, runner)?;
        reconcile_ip_if_changed(db, old_ip.as_deref(), &vm, (io.now)(), runner)?;
    }

    match &plan.action {
        VmAction::SurgicalUpgrade {
            upgrade_node,
            install_windows,
            ..
        } => {
            run_surgical_upgrade(&vm, &plan.project, *upgrade_node, *install_windows, io, runner)?;
            verify_accounts_summary(db, &vm, &plan.registered_accounts, io)
        }
        VmAction::Provision {
            install_windows, ..
        } => {
            let connected = run_provision(db, repo, &vm, &plan.project, *install_windows, io, runner)?;
            let summary = verify_accounts_summary(db, &vm, &[], io).unwrap_or_default();
            if summary.is_empty() {
                Ok(connected)
            } else {
                Ok(format!("{connected}\n\n{summary}"))
            }
        }
    }
}

/// Executes an approved `VmPreflight` (start + surgical upgrade) at the start of `run_delivery`.
pub(in crate::aether::compute) fn execute_preflight(
    db: &mut Store,
    project: &str,
    preflight: &VmPreflight,
    io: &Io<'_>,
    runner: &dyn GcloudRunner,
) -> Result<GceVm, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    let old_ip = preflight.vm.nat_ip.clone();
    let mut vm = preflight.vm.clone();
    if preflight.start_vm {
        vm = start_and_wait_vm(&vm, io, runner)?;
        reconcile_ip_if_changed(db, old_ip.as_deref(), &vm, (io.now)(), runner)?;
    }
    if preflight.upgrade_node || preflight.install_windows {
        run_surgical_upgrade(
            &vm,
            project,
            preflight.upgrade_node,
            preflight.install_windows,
            io,
            runner,
        )?;
    }
    // Re-probe matching accounts so runs.db reflects updated tools/caps/boot_id/stops_ms.
    let matched = matching_registered(db, &vm, None)?;
    for m in &matched {
        let _ = equipos::check(db, m, (io.now)(), io.request);
    }
    Ok(vm)
}

fn verify_accounts_summary(
    db: &Store,
    vm: &GceVm,
    hint_ids: &[String],
    io: &Io<'_>,
) -> Result<String, String> {
    (io.say)(&format!("verificando cuentas en «{}»", vm.name));
    let mut accounts = matching_registered(db, vm, None)?;
    if accounts.is_empty() && !hint_ids.is_empty() {
        for id in hint_ids {
            if let Some(m) = machines::get(&db.conn, id)? {
                accounts.push(m);
            }
        }
    }
    if accounts.is_empty() {
        return Ok(format!(
            "VM «{}» ({}) lista, pero no hay cuentas registradas para este proyecto.",
            vm.name, vm.zone
        ));
    }

    let mut out = format!(
        "VM «{}» ({}, {}) verificada vía gcloud:",
        vm.name,
        vm.zone,
        vm.masked_ip()
    );
    let mut ok_count = 0usize;
    for m in &accounts {
        let role = machines::role(&db.conn, &m.id)?;
        match equipos::check(db, m, (io.now)(), io.request) {
            Ok(checked) => {
                ok_count += 1;
                let ver = if checked.outdated { "desactualizado" } else { "actualizado" };
                let caps_list: Vec<&str> = [
                    deliver::CAPABILITY,
                    windows_release::CAPABILITY,
                    deliver::REPAIR_CAPABILITY,
                ]
                .into_iter()
                .filter(|cap| checked.caps.iter().any(|c| c == cap))
                .collect();
                let caps_text = if caps_list.is_empty() {
                    String::new()
                } else {
                    format!(" · caps: {}", caps_list.join(", "))
                };
                let extra = match role {
                    Some(Role::Build) => {
                        let mingw = if checked.facts.tools.iter().any(|t| t == MINGW_TOOL) {
                            "MinGW listo"
                        } else {
                            "sin MinGW"
                        };
                        format!("compilación · {mingw}")
                    }
                    Some(Role::Agent) => {
                        let names: Vec<_> = checked
                            .agents
                            .keys()
                            .filter_map(|a| profile_name(a))
                            .collect();
                        if names.is_empty() {
                            "agentes: ninguno".into()
                        } else {
                            format!("agentes: {}", names.join(", "))
                        }
                    }
                    None => "sin rol".into(),
                };
                let _ = write!(out, "\n· {} ({}): {ver} · {extra}{caps_text}", m.id, m.user);
            }
            Err(why) => {
                let _ = write!(out, "\n· {} ({}): error al verificar ({why})", m.id, m.user);
            }
        }
    }
    if ok_count == 0 {
        return Err(format!("{out}\nNinguna cuenta respondió correctamente tras la operación."));
    }
    Ok(out)
}

fn brief_err(stderr: &str, stdout: &str) -> String {
    let raw = if stderr.trim().is_empty() { stdout } else { stderr };
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines.iter().rev().take(3).rev().copied().collect::<Vec<_>>().join(" | ");
    let clean = crate::assistant::clean(&tail, 240);
    if clean.is_empty() { "sin detalle".into() } else { clean }
}

// ---------------------------------------------------------------------------
// Unit tests (100% mocked, zero live GCP traffic)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::compute::{
        machines::{Agents, Probe},
        remote::tests::Temp,
    };
    use serde_json::json;
    use std::sync::Mutex;

    struct FakeGcloud {
        calls: Mutex<Vec<(Vec<String>, Option<String>)>>,
        handler: Box<dyn Fn(&[String], Option<&[u8]>) -> Result<(i32, String, String), String> + Send + Sync>,
    }

    impl FakeGcloud {
        fn new(
            handler: impl Fn(&[String], Option<&[u8]>) -> Result<(i32, String, String), String> + Send + Sync + 'static,
        ) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                handler: Box::new(handler),
            }
        }

        fn seen(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().iter().map(|(a, _)| a.clone()).collect()
        }
    }

    impl GcloudRunner for FakeGcloud {
        fn run(
            &self,
            args: &[String],
            stdin: Option<&[u8]>,
            _timeout: Duration,
        ) -> Result<(i32, String, String), String> {
            self.calls.lock().unwrap().push((
                args.to_vec(),
                stdin.map(|b| String::from_utf8_lossy(b).into_owned()),
            ));
            (self.handler)(args, stdin)
        }
    }

    fn sample_instances_json(status: &str, nat_ip: Option<&str>) -> String {
        let access = match nat_ip {
            Some(ip) => json!([{"natIP": ip}]),
            None => json!([]),
        };
        json!([{
            "name": "aether-lab",
            "zone": "https://www.googleapis.com/compute/v1/projects/gen-lang-client-0112429518/zones/us-central1-f",
            "machineType": "https://www.googleapis.com/compute/v1/projects/gen-lang-client-0112429518/zones/us-central1-f/machineTypes/e2-standard-8",
            "status": status,
            "lastStartTimestamp": "2026-12-29T12:36:08.655-08:00",
            "networkInterfaces": [{"accessConfigs": access}]
        }])
        .to_string()
    }

    #[test]
    fn discovery_parses_active_account_project_zone_and_matches_by_ip() {
        let runner = FakeGcloud::new(|args, _| {
            let cmd = args.join(" ");
            if cmd.starts_with("auth list") {
                Ok((0, r#"[{"account":"user@example.com","status":"ACTIVE"}]"#.into(), String::new()))
            } else if cmd.starts_with("config get-value project") {
                Ok((0, "gen-lang-client-0112429518\n".into(), String::new()))
            } else if cmd.starts_with("compute instances list") {
                // Must NOT restrict to default zone!
                assert!(!args.iter().any(|a| a.starts_with("--zone")), "{args:?}");
                assert!(args.iter().any(|a| a == "--project=gen-lang-client-0112429518"));
                Ok((0, sample_instances_json("RUNNING", Some("35.188.64.255")), String::new()))
            } else {
                panic!("unexpected gcloud call: {args:?}");
            }
        });

        let Discovery::Found { account, project, vms } = discover(&runner) else {
            panic!("expected Discovery::Found");
        };
        assert_eq!(account, "user@example.com");
        assert_eq!(project, "gen-lang-client-0112429518");
        assert_eq!(vms.len(), 1);
        assert_eq!(vms[0].name, "aether-lab");
        assert_eq!(vms[0].zone, "us-central1-f");
        assert_eq!(vms[0].machine_type, "e2-standard-8");
        assert_eq!(vms[0].nat_ip.as_deref(), Some("35.188.64.255"));
        assert_eq!(vms[0].masked_ip(), "35.188.*.*");

        // Match by IP against multiple VMs.
        let other = GceVm {
            project: project.clone(),
            zone: "southamerica-east1-b".into(),
            name: "other-vm".into(),
            status: "RUNNING".into(),
            nat_ip: Some("34.95.1.2".into()),
            machine_type: "e2-medium".into(),
            last_start_ts: None,
        };
        let reg = vec![Machine {
            id: "nube-compila".into(),
            host: "35.188.64.255".into(),
            user: "aether-build".into(),
            port: 22,
            identity_file: Some("/key".into()),
            trust: MachineTrust::Google,
            pinned_host_key: String::new(),
            fingerprint: String::new(),
            observed_fingerprint: None,
            state: "active".into(),
            linux: Some(true),
            x64: Some(true),
            systemd_persistent: Some(true),
            memory_mib: Some(32099),
            tools: vec![],
            revision: 1,
            created_ms: 1,
            seen_ms: Some(10),
            state_id: None,
            boot_id: None,
        }];
        let matched = match_vm(&[other, vms[0].clone()], &reg, None).unwrap();
        assert_eq!(matched.name, "aether-lab");
        assert_eq!(matched.zone, "us-central1-f");
    }

    #[test]
    fn discovery_returns_unavailable_when_gcloud_missing_or_unauthenticated() {
        let missing = FakeGcloud::new(|_, _| Err("gcloud_not_found: missing".into()));
        assert!(matches!(discover(&missing), Discovery::Unavailable(msg) if msg.contains("gcloud_not_found")));

        let unauthed = FakeGcloud::new(|args, _| {
            if args.first().map(String::as_str) == Some("auth") {
                Ok((0, "[]".into(), String::new()))
            } else {
                panic!("must stop after empty auth list");
            }
        });
        assert!(matches!(discover(&unauthed), Discovery::Unavailable(msg) if msg.contains("gcloud auth login")));
    }

    #[test]
    fn build_sources_tar_has_valid_ustar_headers_and_unix_line_endings() {
        let bytes = build_sources_tar().unwrap();
        assert_eq!(bytes.len() % 512, 0);
        assert!(bytes.ends_with(&[0u8; 1024]));

        let mut offset = 0;
        let mut names = Vec::new();
        while offset + 512 <= bytes.len() {
            let header = &bytes[offset..offset + 512];
            if header.iter().all(|&b| b == 0) {
                break;
            }
            assert_eq!(&header[257..263], b"ustar\0");
            let name_end = header[..100].iter().position(|&b| b == 0).unwrap_or(100);
            let name = std::str::from_utf8(&header[..name_end]).unwrap().to_owned();
            // Verify checksum.
            let stored = std::str::from_utf8(&header[148..154]).unwrap().trim();
            let stored_sum = u32::from_str_radix(stored, 8).unwrap();
            let mut copy = [0u8; 512];
            copy.copy_from_slice(header);
            copy[148..156].copy_from_slice(b"        ");
            let computed_sum: u32 = copy.iter().map(|&b| u32::from(b)).sum();
            assert_eq!(stored_sum, computed_sum, "bad tar checksum for {name}");

            let size_str = std::str::from_utf8(&header[124..135]).unwrap().trim();
            let size = usize::from_str_radix(size_str, 8).unwrap();
            offset += 512;
            let content = &bytes[offset..offset + size];
            assert!(!content.windows(2).any(|w| w == b"\r\n"), "CRLF leaked into {name}");
            names.push(name);
            offset += size.div_ceil(512) * 512;
        }
        assert_eq!(names.len(), sources().len());
        assert!(names.iter().any(|n| n == "crates/aether-run/src/deliver.rs"));
        assert!(names.iter().any(|n| n == "crates/aether-node/src/lib.rs"));
    }

    #[test]
    fn surgical_upgrade_script_preserves_keys_state_and_agent_policies() {
        let src = node_source();
        let proj = "a".repeat(64);
        let script = surgical_upgrade_script(
            Some("/tmp/aether-node-src-abc.tar"),
            Some("/tmp/aether-node-upd-abc.sh"),
            &src,
            &proj,
            true,
            true,
        )
        .unwrap();
        assert!(script.contains("exec </dev/null"));
        assert!(script.contains("SCRIPT_FILE='/tmp/aether-node-upd-abc.sh'"));
        assert!(!script.contains('\r'));
        assert!(script.contains(&format!("AETHER_NODE_SOURCE=\"$SOURCE\"")));
        assert!(script.contains("install -o root -g root -m 755"));
        assert!(script.contains("mv -f \"$NODE_BIN.new\" \"$NODE_BIN\""));
        assert!(script.contains("gcc-mingw-w64-x86-64"));
        assert!(script.contains("rust-std-$version-x86_64-pc-windows-gnu"));
        assert!(script.contains("sha256sum --check --quiet"));
        assert!(script.contains("releaseWindows = true"));
        assert!(!script.contains("authorized_keys"), "surgical upgrade must never touch SSH keys");
        assert!(!script.contains(".aether-state-id"), "surgical upgrade must never touch state_id");
        assert!(!script.contains("aether-node-agent"), "surgical upgrade must never touch agent policy");
    }

    #[test]
    fn execute_vm_plan_starts_terminated_vm_and_runs_surgical_upgrade_preserving_zone_and_project() {
        let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        fs::create_dir_all(&temp.0).unwrap();
        let mut db = Store::open(&temp.0).unwrap();
        machines::initialize(&db.conn).unwrap();
        let project = db.project("gcloud-test").unwrap();

        let mut blob = 11u32.to_be_bytes().to_vec();
        blob.extend(b"ssh-ed25519");
        blob.extend(32u32.to_be_bytes());
        blob.extend([5u8; 32]);
        let pin = format!("ssh-ed25519 {}", machines::b64_encode(&blob));
        let key_path = temp.0.join("ext-key");
        fs::write(&key_path, "dummy").unwrap();
        machines::begin_pairing(
            &db.conn,
            "nube-compila",
            "35.188.64.255",
            "aether-build",
            22,
            MachineTrust::Google,
            &pin,
            key_path.to_str(),
            1,
        )
        .unwrap();
        machines::record_verified_probe(
            &db.conn,
            "nube-compila",
            &Probe {
                host_key: pin,
                role: Some(Role::Build),
                projects: vec![project.clone()],
                linux: true,
                x64: true,
                systemd_persistent: true,
                memory_mib: 32099,
                tools: vec!["aether-node".into(), "cargo".into(), "rustc".into()],
                state_id: "1".repeat(64),
                boot_id: "2".repeat(64),
                stops_ms: None,
            },
            &Agents::new(),
            None,
            10,
        )
        .unwrap();

        let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started_flag = started.clone();
        let uploaded_scripts = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let uploaded_scripts_cb = uploaded_scripts.clone();
        let runner = FakeGcloud::new(move |args, stdin| {
            let joined = args.join(" ");
            if joined.starts_with("auth list") {
                Ok((0, r#"[{"account":"user@example.com","status":"ACTIVE"}]"#.into(), String::new()))
            } else if joined.starts_with("config get-value project") {
                Ok((0, "gen-lang-client-0112429518\n".into(), String::new()))
            } else if joined.starts_with("compute instances list") {
                Ok((0, sample_instances_json("TERMINATED", Some("35.188.64.255")), String::new()))
            } else if joined.starts_with("compute instances start") {
                assert!(args.iter().any(|a| a == "--zone=us-central1-f"));
                assert!(args.iter().any(|a| a == "--project=gen-lang-client-0112429518"));
                started_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok((0, "Updated.".into(), String::new()))
            } else if joined.starts_with("compute instances describe") {
                let status = if started_flag.load(std::sync::atomic::Ordering::SeqCst) {
                    "RUNNING"
                } else {
                    "TERMINATED"
                };
                let arr: Value = serde_json::from_str(&sample_instances_json(status, Some("35.188.64.255"))).unwrap();
                Ok((0, arr[0].to_string(), String::new()))
            } else if joined.starts_with("compute scp") {
                assert!(args.iter().any(|a| a == "--quiet"));
                assert!(args.iter().any(|a| a == "--zone=us-central1-f"));
                assert!(stdin.is_none(), "scp must never rely on stdin");
                let local = &args[args.len() - 2];
                let remote = &args[args.len() - 1];
                if remote.ends_with(".sh") {
                    let text = fs::read_to_string(local).unwrap();
                    uploaded_scripts_cb.lock().unwrap().push((remote.clone(), text));
                }
                Ok((0, String::new(), String::new()))
            } else if joined.starts_with("compute ssh") {
                assert!(args.iter().any(|a| a == "--quiet"));
                assert!(args.iter().any(|a| a == "--zone=us-central1-f"));
                // Windows gcloud compute ssh --quiet uses PuTTY plink with putty_force_connect,
                // which replaces stdin with `y\n`. Remote scripts must NEVER be piped over stdin.
                assert!(stdin.is_none(), "gcloud compute ssh must never pipe stdin: {args:?}");
                let cmd = args.iter().find_map(|a| a.strip_prefix("--command=")).unwrap();
                assert!(!cmd.contains("bash -s"), "must run uploaded script file, not bash -s: {cmd}");
                assert!(!cmd.contains('\''), "must not rely on single quotes through Windows gcloud.cmd: {cmd}");
                Ok((0, "AETHER_SURGICAL_OK\n".into(), String::new()))
            } else {
                panic!("unexpected gcloud call: {args:?}");
            }
        });

        let repo = Checkout::new(&crate::aether::workspace::SystemRunner, &temp.0);
        let source = node_source();
        let project_t = project.clone();
        let transport = move |_: &Path, machine: &Machine, body: &Value| -> Result<Value, String> {
            let op = body["op"].as_str().unwrap();
            let rid = body["rid"].as_u64().unwrap();
            if op == "hello" {
                Ok(json!({
                    "rid": rid, "ok": true,
                    "result": {
                        "use": 1, "min": 1, "max": 1, "machine": machine.id,
                        "state_id": "1".repeat(64), "boot_id": "3".repeat(64), "now_ms": 1000,
                        "caps": ["hello", "probe", "sources", "log", deliver::CAPABILITY, windows_release::CAPABILITY]
                    }
                }))
            } else {
                Ok(json!({
                    "rid": rid, "ok": true,
                    "result": {
                        "role": "build", "machine": machine.id, "projects": [project_t.clone()],
                        "linux": true, "arch": "x64", "systemd_persistent": true, "memory_mib": 32099,
                        "tools": ["aether-node", "cargo", "rustc", MINGW_TOOL],
                        "network": false, "spending": false,
                        "state_id": "1".repeat(64), "boot_id": "3".repeat(64), "now_ms": 1000,
                        "source": source
                    }
                }))
            }
        };
        let io = Io {
            events: None,
            now: &|| 1000,
            request: &transport,
            wait: &|_| true,
            say: &|_| {},
        };

        let plan = prepare_vm_plan(&mut db, &repo, &project, None, true, &io, &runner)
            .unwrap()
            .unwrap();
        assert_eq!(
            plan.action,
            VmAction::SurgicalUpgrade {
                start_vm: true,
                upgrade_node: true,
                install_windows: true,
            }
        );

        let report = execute_vm_plan(&mut db, &repo, &plan, &io, &runner).unwrap();
        assert!(report.contains("nube-compila (aether-build): actualizado"), "{report}");
        assert!(report.contains("MinGW listo"), "{report}");
        assert!(report.contains(deliver::CAPABILITY), "{report}");
        assert!(runner.seen().iter().any(|a| a.starts_with(&["compute".into(), "instances".into(), "start".into()])));
        assert!(runner.seen().iter().any(|a| a.starts_with(&["compute".into(), "scp".into()])));
        assert!(runner.seen().iter().any(|a| a.starts_with(&["compute".into(), "ssh".into()])));
        let scripts = uploaded_scripts.lock().unwrap();
        assert_eq!(scripts.len(), 1, "surgical upgrade script must be uploaded via scp");
        let (remote, text) = &scripts[0];
        assert!(remote.contains(":/tmp/aether-node-upd-"), "{remote}");
        assert!(!text.contains('\r'), "uploaded script must use Unix LF endings");
        assert!(!text.contains("${{"), "must never emit broken double-brace bash substitution: {text}");
        assert!(text.contains("exec </dev/null"));
        assert!(text.contains("SCRIPT_FILE='/tmp/aether-node-upd-"));
        assert!(text.contains("trap 'rm -rf -- \"$WORK\"; [ -z \"$TAR_FILE\" ] || rm -f -- \"$TAR_FILE\"; [ -z \"$SCRIPT_FILE\" ] || rm -f -- \"$SCRIPT_FILE\"' EXIT"));
        assert!(text.contains("AETHER_NODE_SOURCE="));
        assert!(text.contains("gcc-mingw-w64-x86-64"));
    }

    #[test]
    fn provision_uploads_wrapper_script_and_never_pipes_stdin_to_gcloud_ssh() {
        let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        fs::create_dir_all(&temp.0).unwrap();
        let mut db = Store::open(&temp.0).unwrap();
        machines::initialize(&db.conn).unwrap();
        let project = db.project("gcloud-provision-test").unwrap();
        let repo = Checkout::new(&crate::aether::workspace::SystemRunner, &temp.0);
        let vm = GceVm {
            project: "gen-lang-client-0112429518".into(),
            zone: "us-central1-f".into(),
            name: "aether-lab".into(),
            status: "RUNNING".into(),
            nat_ip: Some("35.188.64.255".into()),
            machine_type: "e2-standard-8".into(),
            last_start_ts: None,
        };
        let uploaded = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let uploaded_cb = uploaded.clone();
        let runner = FakeGcloud::new(move |args, stdin| {
            let joined = args.join(" ");
            assert!(stdin.is_none(), "gcloud must never pipe stdin on Windows: {args:?}");
            if joined.starts_with("compute scp") {
                let local = &args[args.len() - 2];
                let remote = &args[args.len() - 1];
                let text = fs::read_to_string(local).unwrap();
                uploaded_cb.lock().unwrap().push((remote.clone(), text));
                Ok((0, String::new(), String::new()))
            } else if joined.starts_with("compute ssh") {
                let cmd = args.iter().find_map(|a| a.strip_prefix("--command=")).unwrap();
                assert!(cmd.starts_with("sudo bash /tmp/aether-vm-run-"), "{cmd}");
                assert!(!cmd.contains("bash -s"), "{cmd}");
                // Return sentinel error after checking ssh args so we don't need full connect handshake.
                Ok((1, String::new(), "stop-after-ssh-check".into()))
            } else {
                panic!("unexpected gcloud call: {args:?}");
            }
        });
        let transport = |_: &Path, _: &Machine, _: &Value| -> Result<Value, String> { unreachable!() };
        let io = Io { events: None, now: &|| 1000, request: &transport, wait: &|_| true, say: &|_| {} };

        let err = run_provision(&mut db, &repo, &vm, &project, true, &io, &runner).unwrap_err();
        assert!(err.contains("stop-after-ssh-check"), "{err}");
        let files = uploaded.lock().unwrap();
        assert_eq!(files.len(), 2, "must upload installer script and wrapper script via scp");
        assert!(files[0].0.contains(":/tmp/aether-vm-"));
        assert!(files[1].0.contains(":/tmp/aether-vm-run-"));
        assert!(files[1].1.contains("exec </dev/null"));
        assert!(files[1].1.contains("--windows"));
        assert!(files[1].1.contains("trap 'rm -f -- "));
    }
}
