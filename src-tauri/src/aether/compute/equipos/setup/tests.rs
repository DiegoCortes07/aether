use super::*;
use serde_json::{json, Value};
use std::{cell::Cell, path::{Path, PathBuf}};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-setup-preview-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn key() -> String {
    let mut blob = Vec::new();
    blob.extend_from_slice(&11u32.to_be_bytes());
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&32u32.to_be_bytes());
    blob.extend(std::iter::repeat(9u8).take(32));
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

const PROJECT: &str = "a";

#[test]
fn builder_preview_matches_serde_policy_and_keeps_import_off() {
    let project = PROJECT.repeat(64);
    let value = template("lab-build", &project, machines::Role::Build);
    assert_eq!(value["version"], 1);
    assert_eq!(value["machine"], "lab-build");
    assert_eq!(value["projects"][project.as_str()]["sourceBare"], "<absolute-preprovisioned-bare-repository>");
    assert_eq!(value["projects"][project.as_str()]["allowImport"], false);
    assert_eq!(value["projects"][project.as_str()]["full"], false);
    assert_eq!(value["projects"][project.as_str()]["release"], false);
    assert!(value.get("network").is_none());
    assert!(value.get("spending").is_none());
}

#[test]
fn agent_preview_has_separate_account_profile_and_no_secret_or_session_path() {
    let project = PROJECT.repeat(64);
    let value = template("trusted-agent", &project, machines::Role::Agent);
    assert_eq!(value["sessionAlias"], "<operator-label-not-session-id>");
    assert_eq!(value["codexVersion"], "");
    assert_eq!(value["codexPath"], "<absolute-codex-executable>");
    assert_eq!(value["codexHome"], serde_json::Value::Null);
    assert_eq!(value["model"], "");
    assert_eq!(value["network"], true);
    assert_eq!(value["spending"], false);
    assert_eq!(value["projects"][project.as_str()]["sourceBare"], "<absolute-preprovisioned-bare-repository>");
    assert_eq!(value["projects"][project.as_str()]["allowImport"], false);
    assert!(serde_json::to_string(&value).unwrap().find("identity").is_none());
    assert!(serde_json::to_string(&value).unwrap().find("credential").is_none());
}

#[test]
fn role_gate_rejects_other_role_and_cross_alias_account_history() {
    assert!(role_compatible(machines::Role::Build, Some(machines::Role::Build), false, false));
    assert!(role_compatible(machines::Role::Build, None, false, false));
    assert!(!role_compatible(machines::Role::Build, Some(machines::Role::Agent), false, false));
    assert!(!role_compatible(machines::Role::Agent, None, true, false));
    assert!(!role_compatible(machines::Role::Agent, None, false, true));
}

#[test]
fn placeholders_are_not_silent_operational_defaults() {
    let value = template("lab-build", &PROJECT.repeat(64), machines::Role::Build);
    let project = PROJECT.repeat(64);
    assert!(value["projects"][project.as_str()]["sourceBare"].as_str().unwrap().starts_with('<'));
    assert_eq!(value["projects"][project.as_str()]["full"], json!(false));
    assert_eq!(value["projects"][project.as_str()]["release"], json!(false));
}

#[test]
fn command_is_local_preview_and_omits_identity_file_reference() {
    let temp = Temp::new();
    let mut store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    let project = "b".repeat(64);
    let identity = temp.0.join("local identity file").to_string_lossy().into_owned();
    machines::begin_pairing(&store.conn, "lab", "linux.example", "builder", 2222,
        machines::MachineTrust::Google, &key(), Some(&identity), 1).unwrap();
    let calls = Cell::new(0);
    let transport = |_: &Path, _: &machines::Machine, _: &Value| {
        calls.set(calls.get() + 1);
        Err("setup preview must not use transport".into())
    };

    let output = super::super::command_with_transport(&mut store, Some(&project),
        "preparar lab build", 2, &transport).unwrap();
    assert!(output.contains("Vista previa offline"));
    assert!(output.contains("allowImport"));
    let machine = machines::get(&store.conn, "lab").unwrap().unwrap();
    let id = crate::aether::compute::controller::for_machine(&store.dir, &machine).unwrap();
    assert!(output.contains(&format!("/usr/local/bin/aether-node gate --client {id} --role build")));
    assert!(!output.contains("agent-serve"));
    let agent = preview(&store, Some(&project), "lab", machines::Role::Agent).unwrap();
    assert!(agent.contains(&format!("gate --client {id} --role agent")) && agent.contains("codexVersion"));
    assert!(!agent.contains("activa solo las recetas"));
    assert!(!output.contains(&identity));
    assert_eq!(calls.get(), 0);
    assert_eq!(machines::get_grant(&store.conn, "lab", &project).unwrap(), machines::ProjectGrant::default());
    assert!(super::super::command_with_transport(&mut store, None, "preparar lab build", 3, &transport).is_err());
    assert!(super::super::command_with_transport(&mut store, Some(&project), "preparar lab shell", 4, &transport).is_err());
    assert_eq!(calls.get(), 0);
}

#[test]
fn preview_refuses_cross_alias_account_role_history() {
    let temp = Temp::new();
    let store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    let pin = key();
    let built = machines::begin_pairing(&store.conn, "build-one", "linux.example", "shared", 22,
        machines::MachineTrust::Google, &pin, None, 1).unwrap();
    machines::record_probe(&store.conn, &built.id, &machines::Probe {
        host_key: pin.clone(), role: Some(machines::Role::Build), projects: vec!["c".repeat(64)],
        linux: true, x64: true, systemd_persistent: true, memory_mib: 8192, tools: vec!["node".into()],
        state_id: "a".repeat(64), boot_id: "b".repeat(64), stops_ms: None,
    }, 2).unwrap();
    machines::begin_pairing(&store.conn, "agent-two", "other.example", "shared", 22,
        machines::MachineTrust::Google, &pin, None, 3).unwrap();

    let error = preview(&store, Some(&"c".repeat(64)), "agent-two", machines::Role::Agent).unwrap_err();
    assert!(error.contains("mismo usuario y pin SSH"));
    assert_eq!(machines::role(&store.conn, "agent-two").unwrap(), None);
}
