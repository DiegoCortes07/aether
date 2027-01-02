//! Pinned SSH transport for `aether-node serve` and the separate, fixed `attach` command.
//!
//! This module never discovers identities or routes. Callers must select and authorize a
//! registry entry before calling `request`; every argument is validated again at this boundary.

use ring::digest::{digest, SHA256};
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

const MAX_MESSAGE: usize = 1024 * 1024;
pub(super) const TRANSPORT_FAILED: &str = "remote outcome unknown: SSH transport failed";
pub(super) const TRANSPORT_TIMEOUT: &str = "remote outcome unknown: SSH timed out or exited unexpectedly";
const MAX_STDERR: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(35);
const NODE: &str = "/usr/local/bin/aether-node";

fn safe_machine(machine: &super::machines::Machine, op: &str) -> Result<(String, String), String> {
    let id = &machine.id;
    use super::machines::{alias_ok, endpoint_ok, identity_ok, parse_pin};
    let allowed_state = match machine.state.as_str() {
        "pairing" => matches!(op,"hello"|"probe"),
        "active" => true,
        "paused" => matches!(op,
            "hello" | "probe" | "status" | "cancel" | "recv" | "storage" | "log"
            | "agent_status" | "agent_cancel" | "agent_result" | "agent_recv"
            | "agent_events" | "agent_suspend" | "agent_checkpoint" | "agent_checkpoint_recv" | "agent_answer" | "agent_steps" | "agent_visit"
            | "agent_auth_status" | "agent_auth_poll" | "agent_auth_cancel"
        ),
        _ => false,
    };
    if !allowed_state || !alias_ok(id) || !endpoint_ok(&machine.host, &machine.user, machine.port) {
        return Err("invalid or unsafe SSH registry endpoint".into());
    }
    let (canonical, computed) = parse_pin(&machine.pinned_host_key)?;
    if computed != machine.fingerprint || canonical != machine.pinned_host_key {
        return Err("registry host-key fingerprint does not match its pin".into());
    }
    let identity = machine.identity_file.as_deref().filter(|s| identity_ok(s))
        .ok_or("machine has no explicit, absolute local SSH identity file reference")?;
    Ok((canonical, identity.to_owned()))
}

fn pin_file(root: &Path, machine: &super::machines::Machine, key: &str) -> Result<PathBuf, String> {
    if !root.is_absolute() { return Err("trusted compute root must be absolute".into()); }
    if root.to_str().is_none_or(|s| s.chars().any(char::is_control) || s.contains(['%', '$', '"'])) {
        return Err("unsafe known-hosts path".into());
    }
    let root_meta = fs::symlink_metadata(root).map_err(|e| format!("trusted compute root unavailable ({})", e.kind()))?;
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() { return Err("trusted compute root is not a real directory".into()); }
    let dir = root.join("compute-ssh-known-hosts");
    #[cfg(unix)] let created = { use std::os::unix::fs::DirBuilderExt; let mut builder=fs::DirBuilder::new(); builder.mode(0o700).create(&dir) };
    #[cfg(not(unix))] let created = fs::create_dir(&dir);
    match created { Ok(()) => {}, Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists => {}, Err(e) => return Err(format!("private SSH pin directory unavailable ({})",e.kind())) }
    let meta=fs::symlink_metadata(&dir).map_err(|e|format!("private SSH pin directory unavailable ({})",e.kind()))?;
    if !meta.is_dir() || meta.file_type().is_symlink() { return Err("private SSH pin directory is unsafe".into()); }
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e|format!("private SSH pin directory unavailable ({})",e.kind()))?; }
    let hash = digest(&SHA256, machine.pinned_host_key.as_bytes());
    let suffix: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    let path = dir.join(format!("{}-{suffix}.known_hosts", machine.id));
    let alias = format!("aether-compute-{}", machine.id);
    let contents = format!("{alias} {key}\n");
    let mut options=OpenOptions::new(); options.write(true).create_new(true);
    #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
    match options.open(&path) {
        Ok(mut file) => {
            file.write_all(contents.as_bytes()).map_err(|e|format!("private SSH pin file unavailable ({})",e.kind()))?;
            file.sync_all().map_err(|e|format!("private SSH pin file unavailable ({})",e.kind()))?;
        }
        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists => {
            let meta=fs::symlink_metadata(&path).map_err(|e|format!("private SSH pin file unavailable ({})",e.kind()))?;
            if !meta.is_file() || meta.file_type().is_symlink() || meta.len() != contents.len() as u64
                || fs::read(&path).map_err(|e|format!("private SSH pin file unavailable ({})",e.kind()))? != contents.as_bytes()
            { return Err("private SSH pin file is unsafe or mismatched".into()); }
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(|e|format!("private SSH pin file unavailable ({})",e.kind()))?; }
        }
        Err(e) => return Err(format!("private SSH pin file unavailable ({})",e.kind())),
    }
    Ok(path)
}

fn ssh_args(machine: &super::machines::Machine, identity: &str, known_hosts: &Path) -> Vec<String> {
    let mut args = pinned_args(machine, identity, known_hosts, false);
    args.push("serve".into());
    args
}

fn pinned_args(machine: &super::machines::Machine, identity: &str, known_hosts: &Path, tty: bool) -> Vec<String> {
    let alias = format!("aether-compute-{}", machine.id);
    let flag = if tty { "-tt" } else { "-T" };
    let mut args = vec![flag.into(), "-F".into(), "none".into(), "-i".into(), identity.into()];
    if tty {
        for option in ["EscapeChar=none", "ServerAliveInterval=15", "ServerAliveCountMax=2"] {
            args.push("-o".into());
            args.push(option.into());
        }
    }
    for (key, value) in [
        ("IdentitiesOnly", "yes"), ("IdentityAgent", "none"), ("ForwardAgent", "no"),
        // If -i fails, do not let OpenSSH add its default set of private keys.
        ("IdentityFile", "none"), ("CertificateFile", "none"),
        ("ForwardX11", "no"), ("ClearAllForwardings", "yes"), ("ControlMaster", "no"),
        ("ControlPath", "none"), ("ControlPersist", "no"), ("BatchMode", "yes"),
        ("PreferredAuthentications", "publickey"), ("PasswordAuthentication", "no"),
        ("KbdInteractiveAuthentication", "no"), ("PubkeyAuthentication", "yes"),
        ("GSSAPIAuthentication", "no"), ("HostbasedAuthentication", "no"),
        ("ProxyCommand", "none"), ("PermitLocalCommand", "no"),
        ("RequestTTY", if tty { "force" } else { "no" }), ("StrictHostKeyChecking", "yes"),
        ("GlobalKnownHostsFile", "none"), ("HostKeyAlgorithms", "ssh-ed25519"),
        ("CheckHostIP", "no"), ("UpdateHostKeys", "no"), ("ConnectionAttempts", "1"),
        ("ConnectTimeout", "10"),
    ] { args.push("-o".into()); args.push(format!("{key}={value}")); }
    args.push("-o".into()); args.push(format!("HostKeyAlias={alias}"));
    let path=known_hosts.to_string_lossy().replace('\\',"\\\\").replace('"',"\\\"");
    args.push("-o".into()); args.push(format!("UserKnownHostsFile=\"{path}\""));
    args.push("-p".into()); args.push(machine.port.to_string());
    args.push(format!("{}@{}", machine.user, machine.host));
    args.push(NODE.into());
    args
}

fn attach_args(
    machine: &super::machines::Machine, identity: &str, known_hosts: &Path,
    client: &str, run: &str, spec: &str,
) -> Result<Vec<String>, String> {
    // SSH joins remote arguments with spaces. Every variable word must be a fixed-size hex id.
    let state = machine.state_id.as_deref().unwrap_or_default();
    if !super::attach::valid_run(run) || ![client, state, spec].into_iter().all(super::machines::valid_state_id) {
        return Err("invalid terminal binding".into());
    }
    let mut args = pinned_args(machine, identity, known_hosts, true);
    args.extend(["attach", "--client", client, "--state", state, "--run", run, "--spec", spec].map(String::from));
    Ok(args)
}

/// Inherit the terminal (including ConPTY); `command` hides the console for batch jobs only.
pub(super) fn terminal(
    root: &Path, machine: &super::machines::Machine, client: &str, run: &str, spec: &str,
) -> Result<Command, String> {
    let (key, identity) = safe_machine(machine, "attach")?;
    let pin = pin_file(root, machine, &key)?;
    let args = attach_args(machine, &identity, &pin, client, run, spec)?;
    #[cfg(windows)]
    let program = windows_openssh("ssh")?;
    #[cfg(not(windows))]
    let program = PathBuf::from("/usr/bin/ssh");
    if !program.is_absolute() { return Err("invalid SSH path".into()); }
    let mut cmd = Command::new(program);
    limit_environment(&mut cmd);
    cmd.args(args).current_dir(root).env("TERM", "xterm-256color");
    Ok(cmd)
}

pub(super) fn read_capped<R: Read>(mut reader: R, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut out=Vec::new(); let mut buf=[0u8;8192];
    loop { let n=reader.read(&mut buf)?; if n==0 {break;} let keep=limit.saturating_add(1).saturating_sub(out.len()).min(n); out.extend_from_slice(&buf[..keep]); }
    Ok(out)
}

fn stop(child: &mut Child) { let _=child.kill(); let _=child.wait(); }

fn validate_response(bytes: &[u8], rid: u64) -> Result<Value, String> {
    if bytes.len()>MAX_MESSAGE { return Err("remote outcome unknown: response exceeded 1 MiB".into()); }
    let response: Value=serde_json::from_slice(bytes).map_err(|_|"remote outcome unknown: invalid JSON response".to_owned())?;
    let obj=response.as_object().ok_or_else(||"remote outcome unknown: invalid response envelope".to_owned())?;
    if obj.get("rid").and_then(Value::as_u64)!=Some(rid) { return Err("remote outcome unknown: response rid mismatch".into()); }
    match obj.get("ok").and_then(Value::as_bool) {
        Some(true) if obj.len()==3 && obj.contains_key("result") && !obj.contains_key("error") => Ok(response),
        Some(false) if obj.len()==3 && obj.get("error").and_then(Value::as_object).is_some_and(|e|
            e.len()==2 && e.get("code").and_then(Value::as_str).is_some() && e.get("reason").and_then(Value::as_str).is_some()) => Ok(response),
        _ => Err("remote outcome unknown: invalid response envelope".into()),
    }
}

struct WireBytes {
    bytes: Vec<u8>,
    sensitive: bool,
}

impl WireBytes {
    fn wipe_vec(bytes: &mut Vec<u8>) {
        for byte in bytes.iter_mut() {
            // SAFETY: `byte` points to an initialized element inside the live `Vec<u8>`.
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        bytes.clear();
    }
}

impl Drop for WireBytes {
    fn drop(&mut self) {
        if self.sensitive {
            Self::wipe_vec(&mut self.bytes);
        }
    }
}

// Preserve the exact request bytes, including any frozen inner spec. The
// forced command sees one envelope and the same byte bound as the receiver.
fn gate_message<'a>(
    registry: &str,
    state_id: Option<&str>,
    body: &'a Value,
    sent_ms: u64,
) -> Result<(Vec<u8>, u64, &'a str), String> {
    let (mut inner, rid, op) = validate_request(body)?;
    let sensitive = op == "agent_auth_input";
    if !super::machines::valid_state_id(registry) || sent_ms == 0 {
        if sensitive { WireBytes::wipe_vec(&mut inner); }
        return Err("invalid controller identity or clock".into());
    }
    let request = match std::str::from_utf8(&inner) {
        Ok(text) => text,
        Err(_) => {
            if sensitive { WireBytes::wipe_vec(&mut inner); }
            return Err("invalid request JSON".into());
        }
    };
    let mut frame = serde_json::json!({
        "gate":2, "registry":registry, "rid":rid, "request":request, "sent_ms":sent_ms
    });
    match state_id {
        Some(id) if super::machines::valid_state_id(id) => frame["state_id"] = Value::String(id.into()),
        None if op == "hello" => {}
        _ => {
            if sensitive {
                WireBytes::wipe_vec(&mut inner);
                if let Some(Value::String(mut s)) = frame.as_object_mut().and_then(|o| o.remove("request")) {
                    // SAFETY: zero bytes are valid UTF-8 and `s` is dropped right after.
                    unsafe { for b in s.as_bytes_mut() { std::ptr::write_volatile(b, 0); } }
                    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
                }
            }
            return Err("Falta la identidad del estado remoto. Revisa /equipos probar.".into());
        }
    }
    let encoded = serde_json::to_vec(&frame);
    if sensitive {
        WireBytes::wipe_vec(&mut inner);
        if let Some(Value::String(mut s)) = frame.as_object_mut().and_then(|o| o.remove("request")) {
            // SAFETY: zero bytes are valid UTF-8 and `s` is dropped right after.
            unsafe { for b in s.as_bytes_mut() { std::ptr::write_volatile(b, 0); } }
            std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        }
    }
    let mut bytes = encoded.map_err(|_| "invalid gate message")?;
    if bytes.len() > MAX_MESSAGE {
        if sensitive { WireBytes::wipe_vec(&mut bytes); }
        return Err("request exceeds 1 MiB".into());
    }
    Ok((bytes, rid, op))
}

/// SSH inherits only what it needs to start. The OpenSSH that ships with Windows exits with 255 and no
/// message, whatever its arguments, when `ProgramData` is missing.
fn limit_environment(cmd: &mut Command) {
    cmd.env_clear();
    #[cfg(unix)] { cmd.env("PATH", "/usr/bin:/bin").env("LC_ALL", "C"); }
    #[cfg(windows)] {
        for name in ["SystemRoot", "WINDIR", "ProgramData", "TEMP", "TMP"] {
            if let Some(value) = std::env::var_os(name) { cmd.env(name, value); }
        }
    }
}

// The Git for Windows programs can precede Windows OpenSSH on PATH. They
// use different path handling and different rules for securing private keys.
#[cfg(windows)]
fn windows_openssh(program: &str) -> Result<PathBuf, String> {
    let root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("missing SystemRoot")?);
    if !root.is_absolute() || !matches!(program, "ssh" | "ssh-keygen") { return Err("invalid SSH path".into()); }
    Ok(root.join(r"System32\OpenSSH").join(format!("{program}.exe")))
}

/// An OpenSSH program without a console window and with the limited environment.
pub(super) fn command(program: &str) -> Result<Command, String> {
    #[cfg(windows)]
    let program = windows_openssh(program)?;
    let mut cmd = Command::new(program);
    limit_environment(&mut cmd);
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    Ok(cmd)
}

fn classify_ssh_stderr(diagnostics: &str) -> Option<&'static str> {
    if diagnostics.contains("Host key verification failed")
        || diagnostics.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
    {
        return Some("host_key_rejected: SSH refused the pinned host identity");
    }
    if diagnostics.contains("bad permissions")
        || diagnostics.contains("UNPROTECTED PRIVATE KEY FILE")
        || (diagnostics.contains("Permissions for") && diagnostics.contains("are too open"))
    {
        return Some("remote outcome unknown: local SSH key permissions rejected by OpenSSH");
    }
    if diagnostics.contains("Permission denied (") {
        return Some("remote outcome unknown: SSH key refused");
    }
    None
}

/// Send one bounded request to a manually paired host. A transport failure has an unknown remote
/// outcome; callers must not retry automatically. Host-key rejection is returned as a stable error.
pub(super) fn request(root: &Path, machine: &super::machines::Machine, body: &Value) -> Result<Value, String> {
    let registry = super::controller::for_machine(root, machine)?;
    let sent_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .ok().and_then(|d| u64::try_from(d.as_millis()).ok()).ok_or("invalid controller clock")?;
    let (input, rid, op) = gate_message(&registry, machine.state_id.as_deref(), body, sent_ms)?;
    let input = WireBytes { bytes: input, sensitive: op == "agent_auth_input" };
    let (key, identity) = safe_machine(machine, op)?;
    let known_hosts=pin_file(root,machine,&key)?;
    let args=ssh_args(machine,&identity,&known_hosts);
    let mut cmd = command("ssh")?;
    cmd.args(args).current_dir(root);
    let (job, mut child) = crate::opencode_process::spawn_owned_with_stdin(&mut cmd, std::process::Stdio::piped())
        .map_err(|_| "remote outcome unknown: SSH could not start")?;
    let Some(mut stdin)=child.stdin.take() else { stop(&mut child); return Err("remote outcome unknown: SSH input unavailable".into()); };
    let Some(stdout)=child.stdout.take() else { stop(&mut child); return Err("remote outcome unknown: SSH output unavailable".into()); };
    let Some(stderr)=child.stderr.take() else { stop(&mut child); return Err("remote outcome unknown: SSH diagnostics unavailable".into()); };
    let writer=thread::spawn(move || { let result=stdin.write_all(&input.bytes); drop(input); drop(stdin); result });
    let out_reader=thread::spawn(move || read_capped(stdout,MAX_MESSAGE));
    let err_reader=thread::spawn(move || read_capped(stderr,MAX_STDERR));
    // Explicit sealing can include a cold checkout and a bounded Git pack.
    // Normal status and individual chunks retain their short deadline.
    let deadline = Instant::now() + match op {
        "agent_result" | "agent_snapshot" | "agent_suspend" => Duration::from_secs(540),
        "preflight" | "agent_preflight" => Duration::from_secs(90),
        "agent_auth_status" => Duration::from_secs(45),
        _ => TIMEOUT,
    };
    let status=loop {
        match child.try_wait() { Ok(Some(status))=>break Some(status), Ok(None)=>{}, Err(_)=>{stop(&mut child);break None;} }
        if Instant::now()>=deadline { stop(&mut child); break None; }
        thread::sleep(Duration::from_millis(20));
    };
    drop(job);
    let sent = matches!(writer.join(), Ok(Ok(())));
    let stdout=out_reader.join().ok().and_then(Result::ok).unwrap_or_default();
    let stderr=err_reader.join().ok().and_then(Result::ok).unwrap_or_default();
    let diagnostics=String::from_utf8_lossy(&stderr);
    if let Some(error) = classify_ssh_stderr(&diagnostics) {
        if error.starts_with("host_key_rejected:") { return Err(error.into()); }
        let Some(_status) = status else { return Err(TRANSPORT_TIMEOUT.into()); };
        return Err(error.into());
    }
    let Some(status)=status else { return Err(TRANSPORT_TIMEOUT.into()); };
    if !sent || !status.success() { return Err(TRANSPORT_FAILED.into()); }
    if op == "agent_steps" && stdout.len() >= 512 * 1024 {
        return Err("remote outcome unknown: activity response too large".into());
    }
    validate_response(&stdout,rid)
}

fn validate_request(body: &Value) -> Result<(Vec<u8>,u64,&str),String> {
    let bytes=serde_json::to_vec(body).map_err(|_|"invalid request JSON".to_owned())?;
    if bytes.len()>MAX_MESSAGE { return Err("request exceeds 1 MiB".into()); }
    let rid=body.get("rid").and_then(Value::as_u64).ok_or_else(||"request rid must be an unsigned integer".to_owned())?;
    let op=body.get("op").and_then(Value::as_str).ok_or_else(||"request must be an aether-node v1 operation".to_owned())?;
    if body.get("v").and_then(Value::as_u64)!=Some(1) || !matches!(op,
        "hello" | "probe" | "preflight" | "start" | "status" | "cancel" | "recv" | "storage" | "log" | "put"
        | "agent_preflight" | "agent_start" | "agent_status" | "agent_cancel" | "agent_result"
        | "agent_snapshot" | "agent_snapshot_recv"
        | "agent_recv" | "agent_events" | "agent_suspend" | "agent_checkpoint" | "agent_checkpoint_recv" | "agent_answer" | "agent_steps" | "agent_visit" | "sources" | "usage"
        | "agent_auth_status" | "agent_auth_start" | "agent_auth_poll" | "agent_auth_input" | "agent_auth_cancel"
    ) {
        return Err("request must be an aether-node v1 operation".into());
    }
    Ok((bytes,rid,op))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use super::super::machines::b64_encode as encode_base64;
    const IDENTITY: &str = if cfg!(windows) { "C:/lab/identity" } else { "/home/user/key" };

    fn pinned_machine(user: &str, identity: &str) -> super::super::machines::Machine {
        let mut blob=Vec::new(); blob.extend_from_slice(&11u32.to_be_bytes()); blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32u32.to_be_bytes()); blob.extend(std::iter::repeat(7u8).take(32));
        let key=encode_base64(&blob); let fingerprint=format!("SHA256:{}",encode_base64(digest(&SHA256,&blob).as_ref()).trim_end_matches('='));
        super::super::machines::Machine { id:"lab-1".into(),host:"host.example".into(),user:user.into(),port:2222,
            identity_file:Some(identity.into()),trust:super::super::machines::MachineTrust::Own,
            pinned_host_key:format!("ssh-ed25519 {key}"),fingerprint,observed_fingerprint:None,state:"active".into(),linux:Some(true),x64:Some(true),
            systemd_persistent:Some(true),memory_mib:Some(8192),tools:vec![],revision:1,created_ms:1,seen_ms:None,
            state_id: Some("a".repeat(64)), boot_id: Some("b".repeat(64)) }
    }

    #[test]
    fn only_attach_requests_a_pty_and_visit_remains_a_read() {
        let mut machine = pinned_machine("agent", IDENTITY);
        let pin = Path::new("known_hosts");
        let run = "d".repeat(32);
        let client = "c".repeat(64);
        let spec = "b".repeat(64);
        let args = attach_args(&machine, IDENTITY, pin, &client, &run, &spec).unwrap();
        assert_eq!(args[0], "-tt");
        for option in ["EscapeChar=none", "ServerAliveInterval=15", "BatchMode=yes",
            "IdentityAgent=none", "StrictHostKeyChecking=yes", "ClearAllForwardings=yes"] {
            assert!(args.iter().any(|a| a == option));
        }
        assert!(!args.iter().any(|a| a == "RequestTTY=no" || a == "serve"));
        assert_eq!(args[args.len()-11..].join(" "), format!(
            "agent@host.example {NODE} attach --client {client} --state {} --run {run} --spec {spec}", "a".repeat(64)));
        assert!(attach_args(&machine, IDENTITY, pin, &client, "x;id", &spec).is_err());
        assert!(attach_args(&machine, IDENTITY, pin, "", &run, &spec).is_err());
        assert!(attach_args(&machine, IDENTITY, pin, &client, &run, "").is_err());
        machine.state = "paused".into();
        assert!(safe_machine(&machine, "attach").is_err());
        for op in ["agent_steps", "agent_visit"] {
            assert!(safe_machine(&machine, op).is_ok());
            assert!(validate_request(&json!({"op":op,"v":1,"rid":1})).is_ok());
        }
        assert!(validate_request(&json!({"op":"attach","v":1,"rid":1})).is_err());
    }

    #[test]
    fn response_requires_matching_rid_and_complete_v1_envelope() {
        assert_eq!(validate_response(br#"{"rid":7,"ok":true,"result":{"state":"accepted"}}"#,7).unwrap()["rid"],7);
        assert!(validate_response(br#"{"rid":8,"ok":true,"result":{}}"#,7).unwrap_err().contains("rid mismatch"));
        assert!(validate_response(br#"{"rid":7,"ok":false,"error":{"code":"denied","reason":"blocked"}}"#,7).is_ok());
        assert!(validate_response(br#"{"rid":7,"ok":true}"#,7).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn the_openssh_of_windows_starts_with_the_limited_environment() {
        // By full path: another `ssh` earlier in PATH, such as Git's, does not need `ProgramData`.
        let ssh = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\OpenSSH\ssh.exe");
        assert_eq!(command("ssh").unwrap().get_program(), ssh.as_os_str());
        assert_eq!(command("ssh-keygen").unwrap().get_program(), ssh.with_file_name("ssh-keygen.exe").as_os_str());
        if !ssh.is_file() { return; } // An optional Windows feature.
        let mut cmd = Command::new(ssh);
        limit_environment(&mut cmd);
        let output = cmd.arg("-V").output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn ssh_arguments_are_fixed_and_endpoint_values_are_single_arguments() {
        let machine=super::super::machines::Machine { id:"lab-1".into(),host:"host.example".into(),user:"builder".into(),port:2222,
            identity_file:Some("/home/user/.ssh/key".into()),trust:super::super::machines::MachineTrust::Own,
            pinned_host_key:String::new(),fingerprint:String::new(),observed_fingerprint:None,state:"active".into(),linux:Some(true),x64:Some(true),
            systemd_persistent:Some(true),memory_mib:Some(8192),tools:vec![],revision:1,created_ms:1,seen_ms:None,
            state_id: Some("a".repeat(64)), boot_id: Some("b".repeat(64)) };
        let args=ssh_args(&machine,"/home/user/.ssh/key",Path::new("/private/pins/host"));
        assert!(args.windows(2).any(|p|p[0]=="-F" && p[1]=="none"));
        assert!(args.iter().any(|a|a=="builder@host.example"));
        assert!(args.ends_with(&["/usr/local/bin/aether-node".into(),"serve".into()]));
        assert!(args.iter().any(|a|a=="IdentityAgent=none"));
        assert!(args.iter().any(|a|a=="IdentityFile=none"));
        assert!(args.iter().any(|a|a=="StrictHostKeyChecking=yes"));
        assert!(!args.iter().any(|a|a.contains("ProxyCommand=" ) && a!="ProxyCommand=none"));
    }

    #[test]
    fn requests_require_v1_rid_and_known_operation_before_any_transport() {
        let body=json!({"v":1,"rid":4,"op":"hello"});
        assert_eq!(validate_request(&body).unwrap().1,4);
        assert_eq!(validate_request(&json!({"v":1,"rid":5,"op":"preflight"})).unwrap().2, "preflight");
        assert!(validate_request(&json!({"v":2,"rid":4,"op":"hello"})).is_err());
        assert!(validate_request(&json!({"v":1,"rid":4,"op":"unknown"})).is_err());
        assert!(validate_request(&json!({"v":1,"op":"hello"})).is_err());
        assert!(validate_request(&json!({"v":1,"rid":4,"op":"hello","pad":"x".repeat(MAX_MESSAGE)})).is_err());
    }

    #[test]
    fn gate_binds_the_same_rid_and_exact_inner_bytes_with_a_single_size_budget() {
        let registry = "b".repeat(64);
        let body = json!({"v":1,"rid":17,"op":"put","payload":"line\n\"escaped\""});
        let (raw, _, _) = validate_request(&body).unwrap();
        let state = "a".repeat(64);
        let (frame, rid, op) = gate_message(&registry, Some(&state), &body, 1000).unwrap();
        assert_eq!((rid, op), (17, "put"));
        let outer: Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(outer, json!({"gate":2,"rid":17,"registry":registry,"sent_ms":1000,
            "state_id":state,"request":std::str::from_utf8(&raw).unwrap()}));
        let big = json!({"v":1,"rid":17,"op":"put","payload":"x".repeat(MAX_MESSAGE - 80)});
        assert!(validate_request(&big).is_ok());
        assert!(gate_message(&registry, Some(&state), &big, 1000).is_err());
        assert!(gate_message("invalid", Some(&state), &body, 1000).is_err());
    }

    #[test]
    fn only_an_initial_hello_can_omit_the_persistent_node_identity() {
        let registry = "f".repeat(64);
        let hello = json!({"op":"hello","rid":7,"v":1});
        let (frame, _, _) = gate_message(&registry, None, &hello, 123).unwrap();
        let unbound: Value = serde_json::from_slice(&frame).unwrap();
        assert!(unbound.get("state_id").is_none());
        assert_eq!(unbound["sent_ms"], 123);
        assert!(gate_message(&registry, None, &hello, 0).is_err());
        assert!(gate_message(&registry, Some(&"A".repeat(64)), &hello, 123).is_err());
        for op in ["probe", "preflight", "start", "put", "status", "recv", "storage",
                   "agent_preflight", "agent_start", "agent_cancel"] {
            let body = json!({"op":op, "rid":7, "v":1});
            assert!(gate_message(&registry, None, &body, 123).is_err(), "{op}");
            assert!(gate_message(&registry, Some(&"b".repeat(64)), &body, 123).is_ok());
        }
    }

    #[test]
    fn storage_can_inspect_a_paused_attempt_but_agent_readiness_needs_an_active_host() {
        let mut machine = pinned_machine("builder", IDENTITY);
        for op in ["agent_preflight", "storage"] {
            let query = json!({"v":1,"op":op,"rid":2});
            assert_eq!(validate_request(&query).unwrap().2, op);
            for state in ["active", "paused", "pairing", "blocked", "removed"] {
                machine.state = state.into();
                assert_eq!(safe_machine(&machine, op).is_ok(),
                    state == "active" || state == "paused" && op == "storage",
                    "{op} on {state}");
            }
        }
        for op in ["agent_storage", "cleanup", "storage_delete", "preflight_agent"] {
            assert!(validate_request(&json!({"v":1,"op":op,"rid":2})).is_err());
        }
    }

    #[test]
    fn live_pickup_requires_a_paired_active_machine_and_valid_wire_operations() {
        for op in ["agent_snapshot", "agent_snapshot_recv"] {
            assert!(validate_request(&json!({"v":1,"op":op,"rid":7})).is_ok());
            let mut machine = pinned_machine("builder", IDENTITY);
            assert!(safe_machine(&machine, op).is_ok());
            for state in ["pairing", "paused", "blocked"] {
                machine.state = state.into();
                assert!(safe_machine(&machine, op).is_err());
            }
        }
    }

    #[test]
    fn point_of_use_validation_rejects_root_options_globs_and_unpaired_state() {
        assert!(safe_machine(&pinned_machine("root",IDENTITY),"hello").is_err());
        assert!(safe_machine(&pinned_machine("Root",IDENTITY),"hello").is_err());
        assert!(safe_machine(&pinned_machine("-oProxyCommand=bad",IDENTITY),"hello").is_err());
        assert!(safe_machine(&pinned_machine("builder","/home/user/*.pem"),"hello").is_err());
        let mut pairing=pinned_machine("builder",IDENTITY); pairing.state="pairing".into();
        assert!(safe_machine(&pairing,"hello").is_ok());
        assert!(safe_machine(&pairing,"probe").is_ok());
        assert!(safe_machine(&pairing,"start").is_err());
        assert!(safe_machine(&pairing,"preflight").is_err());
        assert!(safe_machine(&pairing,"status").is_err());
        let mut paused=pinned_machine("builder",IDENTITY); paused.state="paused".into();
        for op in ["agent_start", "agent_status", "agent_cancel", "agent_result", "agent_recv", "agent_events", "agent_steps",
                   "agent_suspend", "agent_checkpoint", "agent_checkpoint_recv"] {
            assert!(validate_request(&json!({"v":1,"op":op,"rid":7})).is_ok());
            assert!(safe_machine(&pairing,op).is_err());
            assert_eq!(safe_machine(&paused,op).is_ok(),op != "agent_start");
        }
        assert!(validate_request(&json!({"v":1,"op":"put","rid":8})).is_ok());
        assert!(safe_machine(&pairing,"put").is_err());
        assert!(safe_machine(&paused,"put").is_err());
        assert!(safe_machine(&pinned_machine("builder",IDENTITY),"put").is_ok());
        assert!(safe_machine(&paused,"recv").is_ok());
        assert!(safe_machine(&pairing,"recv").is_err());
        assert!(validate_request(&json!({"v":1,"op":"recv","rid":8})).is_ok());
        assert!(safe_machine(&paused,"status").is_ok());
        assert!(safe_machine(&paused,"cancel").is_ok());
        assert!(safe_machine(&paused,"start").is_err());
        assert!(safe_machine(&paused,"preflight").is_err());
        let mut blocked=pinned_machine("builder",IDENTITY); blocked.state="blocked".into();
        assert!(safe_machine(&blocked,"hello").is_err());
        assert!(safe_machine(&pinned_machine("builder",IDENTITY),"start").is_ok());
    }

    #[test]
    fn ssh_stderr_distinguishes_local_key_permissions_from_remote_key_refusal() {
        let bad_acl = "Permissions for 'C:\\Users\\diego\\AppData\\Roaming\\dev.diegocortes.agentradar\\compute\\compute-ssh-keys\\nube\\build' are too open.\r\n\
            Load key \"...\": bad permissions\r\n\
            aether-build@35.188.64.255: Permission denied (publickey).\r\n";
        assert_eq!(
            classify_ssh_stderr(bad_acl),
            Some("remote outcome unknown: local SSH key permissions rejected by OpenSSH")
        );
        let unprotected = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            @         WARNING: UNPROTECTED PRIVATE KEY FILE!          @\n\
            @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            Permission denied (publickey).";
        assert_eq!(
            classify_ssh_stderr(unprotected),
            Some("remote outcome unknown: local SSH key permissions rejected by OpenSSH")
        );
        assert_eq!(
            classify_ssh_stderr("aether-build@35.188.64.255: Permission denied (publickey)."),
            Some("remote outcome unknown: SSH key refused")
        );
        assert_eq!(
            classify_ssh_stderr("Host key verification failed."),
            Some("host_key_rejected: SSH refused the pinned host identity")
        );
        assert_eq!(classify_ssh_stderr("Connection timed out"), None);
    }

    #[test]
    fn agent_auth_operations_enforce_state_boundaries_and_wipe_wire_input() {
        let mut active = pinned_machine("agent", IDENTITY);
        let mut paused = pinned_machine("agent", IDENTITY);
        paused.state = "paused".into();
        let mut pairing = pinned_machine("agent", IDENTITY);
        pairing.state = "pairing".into();
        let mut blocked = pinned_machine("agent", IDENTITY);
        blocked.state = "blocked".into();
        let registry = "b".repeat(64);
        let state = "a".repeat(64);

        for op in ["agent_auth_status", "agent_auth_start", "agent_auth_poll", "agent_auth_input", "agent_auth_cancel"] {
            let body = json!({"v":1,"rid":11,"op":op});
            assert_eq!(validate_request(&body).unwrap().2, op);
            assert!(safe_machine(&active, op).is_ok(), "{op} active");
            assert!(safe_machine(&pairing, op).is_err(), "{op} pairing");
            assert!(safe_machine(&blocked, op).is_err(), "{op} blocked");
            assert_eq!(
                safe_machine(&paused, op).is_ok(),
                matches!(op, "agent_auth_status" | "agent_auth_poll" | "agent_auth_cancel"),
                "{op} paused"
            );
            assert!(gate_message(&registry, None, &body, 1000).is_err(), "{op} needs state_id");
            assert!(gate_message(&registry, Some(&state), &body, 1000).is_ok(), "{op} with state_id");
        }

        let mut buf = b"secret-oauth-code".to_vec();
        WireBytes::wipe_vec(&mut buf);
        assert!(buf.is_empty());
        active.state = "removed".into();
        assert!(safe_machine(&active, "agent_auth_status").is_err());
    }
}
