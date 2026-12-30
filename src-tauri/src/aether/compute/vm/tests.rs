use super::*;
use crate::aether::compute::{node, remote::{self, tests::Temp}, store::{Observation, Outcome, Store}};
use serde_json::{json, Value};
use std::cell::RefCell;

const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";
const STOPS: u64 = 8 * 60 * 60 * 1000;

/// A registry with one project and the keys an installer would have made.
fn lab() -> (Temp, Store, String) {
    let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&temp.0).unwrap();
    let mut store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    controller::enroll(&store.conn).unwrap();
    let project = store.project("vm-test").unwrap();
    fake_keys(&store.dir, FIRST);
    (temp, store, project)
}

fn fake_keys(root: &Path, set: &str) {
    let folder = controller::keys(root).join(set);
    store::private_dir(&controller::keys(root)).unwrap();
    store::private_dir(&folder).unwrap();
    for (number, slot) in SLOTS.iter().enumerate() {
        fs::write(folder.join(slot), "PRIVATE HALF").unwrap();
        fs::write(folder.join(slot).with_extension("pub"), format!("{} aether\n", public(number as u8 + 1))).unwrap();
    }
}

fn public(fill: u8) -> String {
    let mut blob = 11u32.to_be_bytes().to_vec();
    blob.extend(b"ssh-ed25519");
    blob.extend(32u32.to_be_bytes());
    blob.extend([fill; 32]);
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

fn label(store: &Store, set: &str, slot: &str) -> String {
    controller::for_key(&store.dir, &controller::keys(&store.dir).join(set).join(slot)).unwrap()[..12].to_owned()
}

/// What the installer prints for these accounts: slot, user and name in the policy.
fn printed(store: &Store, project: &str, host: &str, pin: u8, accounts: &[(&str, &str, &str)]) -> String {
    let accounts: Vec<_> = accounts.iter()
        .map(|(slot, user, id)| json!([slot, user, label(store, FIRST, slot), id])).collect();
    seal(&json!({"v":1,"set":FIRST,"host":host,"port":22,"google":false,"project":project,
        "pin":public(pin).strip_prefix("ssh-ed25519 ").unwrap(),"accounts":accounts}))
}

fn seal(value: &Value) -> String {
    let body = machines::b64_encode(value.to_string().as_bytes()).replace('+', "-").replace('/', "_");
    let body = body.trim_end_matches('=');
    format!("{PREFIX}{body}.{}{END}", &sha256(body.as_bytes())[..8])
}

/// A machine that answers as the node does. `state` is the identity of its disk.
fn answers<'a>(project: &'a str, state: &'a str, seen: &'a RefCell<Vec<String>>)
    -> impl Fn(&Path, &machines::Machine, &Value) -> Result<Value, String> + 'a
{
    move |_, machine, body| {
        let op = body["op"].as_str().unwrap();
        seen.borrow_mut().push(format!("{op} {}@{}", machine.user, machine.host));
        let role = if machine.user == "aether-build" { "build" } else { "agent" };
        let mut result = json!({"machine":machine.id,"state_id":state.repeat(32),"boot_id":"b".repeat(64),"now_ms":1000,
            "stops_ms":STOPS,"source":node_source()});
        if op == "hello" {
            for (name, value) in [("use",json!(1)),("min",json!(1)),("max",json!(1)),("caps",json!(["hello","probe"]))] { result[name] = value; }
        } else {
            let tools: &[&str] = if role == "build" { &["git","aether-node","node","npm","cargo","rustc"] } else { &["git","aether-node","codex","claude"] };
            for (name, value) in [("role",json!(role)),("projects",json!([project])),("linux",json!(true)),("arch",json!("x64")),
                ("systemd_persistent",json!(true)),("memory_mib",json!(16_000)),("tools",json!(tools)),
                ("network",json!(role == "agent")),("spending",json!(false))] { result[name] = value; }
            if role == "agent" {
                for (name, value) in [("codex_version","codex-cli 0.180.0"),("session_alias","vm"),("model","gpt-6.3-astra")] { result[name] = json!(value); }
                result["agents"] = json!({"codex":{"session_alias":"vm","version":"codex-cli 0.180.0","model":"gpt-6.3-astra"},
                    "claude":{"session_alias":"vm","version":"2.1.358 (Claude Code)","model":"opus"}});
            }
        }
        Ok(json!({"rid":body["rid"],"ok":true,"result":result}))
    }
}

const BOTH: &[(&str, &str, &str)] = &[("agent-1", "aether-agent", "nube"), (BUILD, "aether-build", "nube-compila")];

#[test]
fn the_installer_carries_every_source_file_of_the_node() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = Vec::new();
    let mut folders = vec![root.join("crates/aether-node"), root.join("crates/aether-run")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() {
                if !matches!(name, "tests" | "target") { folders.push(path); }
            } else if (name.ends_with(".rs") && name != "tests.rs") || matches!(name, "Cargo.toml" | "Cargo.lock") {
                found.push(path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    found.sort();
    let mut carried: Vec<_> = SOURCES.iter().map(|(path, _)| path.to_string()).collect();
    carried.sort();
    assert_eq!(carried, found);
}

#[test]
fn the_installer_holds_public_keys_and_labels_and_is_the_same_the_next_time() {
    let (_temp, store, project) = lab();
    let text = script(&store.dir, "nube2", &project, "https://github.com/owner/repo.git").unwrap();
    assert!(text.starts_with(&format!("#!/bin/bash\n{MARK}")) && !text.contains('\r'));
    assert!(!text.contains("PRIVATE HALF"));
    for slot in SLOTS {
        let key = controller::keys(&store.dir).join("nube2").join(slot);
        let line = format!("'{} {}'", controller::for_key(&store.dir, &key).unwrap(), controller::public_key(&key).unwrap());
        assert!(text.contains(&line), "{slot}");
    }
    assert!(text.contains(&format!("PROJECT='{project}'\nPROJECT_URL='https://github.com/owner/repo.git'\nSOURCE='{}'\n", node_source())));
    assert_eq!(text, script(&store.dir, "nube2", &project, "https://github.com/owner/repo.git").unwrap());
    for unsafe_url in ["https://github.com/a/b'; reboot #", "https://github.com/a/$(id)", "a\nb"] {
        assert!(script(&store.dir, FIRST, &project, unsafe_url).is_err(), "{unsafe_url}");
    }
}

#[test]
fn a_new_installer_replaces_its_own_file_and_no_other() {
    let (temp, ..) = lab();
    let mine = format!("#!/bin/bash\n{MARK}one\n");
    assert_eq!(write(&temp.0, &mine).unwrap(), temp.0.join(FILE));
    assert_eq!(write(&temp.0, &mine.replace("one", "two")).unwrap(), temp.0.join(FILE));
    assert!(fs::read_to_string(temp.0.join(FILE)).unwrap().ends_with("two\n"));
    fs::write(temp.0.join(FILE), "#!/bin/bash\necho mine\n").unwrap();
    assert_eq!(write(&temp.0, &mine).unwrap(), temp.0.join("aether-vm-2.sh"));
    assert_eq!(fs::read_to_string(temp.0.join(FILE)).unwrap(), "#!/bin/bash\necho mine\n");
}

#[cfg(target_os = "linux")]
#[test]
fn windows_build_setup_is_opt_in_and_matches_the_installed_compiler() {
    let setup = unix(SETUP);
    assert!(setup.contains("if [ -t 0 ] && read -r -p '  ¿Preparar también ejecutables de Windows x64"));
    assert!(setup.contains("[sS]|[sS][iIíÍ]) install_windows_target; windows=release-windows"));
    assert!(setup.contains("if (found[0] === 'release-windows') saved.projects[project].releaseWindows = true;"));
    let target = &setup[setup.find("install_windows_target() {").unwrap()..setup.find("install_aether_node() {").unwrap()];
    assert!(target.contains("/usr/bin/rustc --version"));
    assert!(target.contains("rust-std-$version-x86_64-pc-windows-gnu"));
    assert!(target.contains("gcc-mingw-w64-x86-64"));
    assert!(target.find("sha256sum --check").unwrap() < target.find("tar -xJf").unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn reserved_administrators_stop_setup_before_mutation() {
    let setup = unix(SETUP);
    let functions = &setup[setup.find("administrator() {").unwrap()..setup.find("create_account() {").unwrap()];
    let main = &setup[setup.find("main() {").unwrap()..setup.find("\n  packages\n").unwrap()];
    let script = [r#"
set -euo pipefail
AGENT_USER=aether-agent BUILD_USER=aether-build
check_machine() { :; }
stop() { echo refused; exit 1; }
sysctl() { exit 42; }
mktemp() { exit 42; }
chmod() { exit 42; }
sudo() { echo "User $4 is not allowed to run sudo on vm."; return 0; }
id() {
  case $1 in
    -u) echo 1001 ;;
    -nG) if [[ $2 == "$privileged" ]]; then echo sudo; else echo users; fi ;;
  esac
}
"#, functions, main, "\n}\nmain\n"].concat();
    for user in ["aether-agent", "aether-build"] {
        let out = std::process::Command::new("bash").env("privileged", user).args(["-c", &script]).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(out.stdout, b"refused\n");
        assert!(out.stderr.is_empty());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn administrator_handles_debian13_sudo_exit_zero_and_fails_closed() {
    let setup = unix(SETUP);
    let functions = &setup[setup.find("administrator() {").unwrap()..setup.find("create_account() {").unwrap()];
    let run_case = |sudo_body: &str| -> i32 {
        let script = format!(
            "set -euo pipefail\nid() {{ case $1 in -u) echo 1001 ;; -nG) echo aether-build ;; esac; }}\nsudo() {{ {sudo_body}; }}\n{functions}\nif administrator aether-build; then echo admin; else echo regular; fi\n"
        );
        let out = std::process::Command::new("bash").args(["-c", &script]).output().unwrap();
        assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
        if out.stdout == b"admin\n" { 0 } else if out.stdout == b"regular\n" { 1 } else { panic!("unexpected {:?}", out.stdout) }
    };
    // Debian 13 Trixie (sudo 1.9.16+): exits 0 with "is not allowed to run sudo" -> regular user (1).
    assert_eq!(run_case(r#"echo "User aether-build is not allowed to run sudo on aether-lab."; return 0"#), 1);
    // Real sudo privileges: exits 0 with "may run the following commands" -> admin (0).
    assert_eq!(run_case(r#"printf 'User aether-build may run the following commands on aether-lab:\n    (ALL) ALL\n'; return 0"#), 0);
    // Older sudo: exits 1 with "is not allowed to run sudo" -> regular user (1).
    assert_eq!(run_case(r#"echo "User aether-build is not allowed to run sudo on vm." >&2; return 1"#), 1);
    // sudo-rs: "may not run sudo" -> regular user (1).
    assert_eq!(run_case(r#"echo "Sorry, user aether-build may not run sudo on vm." >&2; return 1"#), 1);
    // Generic sudo error or unknown output -> fail closed as admin (0).
    assert_eq!(run_case(r#"echo "sudo: unable to read /etc/sudoers" >&2; return 1"#), 0);
    assert_eq!(run_case(r#"return 0"#), 0);
}

#[test]
fn setup_script_parses_debian13_sudo_output_supports_windows_flag_and_preserves_slots() {
    let setup = unix(SETUP);
    let admin = &setup[setup.find("administrator() {").unwrap()..setup.find("require_unprivileged() {").unwrap()];
    assert!(admin.contains("LC_ALL=C sudo -n -l -U \"$1\""), "{admin}");
    assert!(admin.contains("*\"may run the following commands\"*) return 0 ;;"), "{admin}");
    assert!(admin.contains("*\"is not allowed to run sudo\"*|*\"may not run sudo\"*) return 1 ;;"), "{admin}");
    assert!(admin.contains("*) return 0 ;;"), "{admin}");
    assert!(setup.contains("--windows) auto_windows=true ;;"));
    assert!(setup.contains("if $auto_windows;\n      then") || setup.contains("if $auto_windows;\n        install_windows_target") || setup.contains("if $auto_windows; then\n        install_windows_target; windows=release-windows"));
    assert!(setup.contains("account_matches_agent_key"));
    assert!(setup.contains("AGENT_SLOT_INDEX"));
}

#[test]
fn an_existing_complete_but_unusable_set_is_not_reused_or_replaced() {
    let (_temp, store, project) = lab();
    let folder = controller::keys(&store.dir).join(FIRST);
    assert_eq!(script(&store.dir, FIRST, &project, "").unwrap_err(),
        "OpenSSH no pudo validar las claves. Crea otro instalador con /equipos instalador nuevo.");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2 * SLOTS.len());
    for (number, slot) in SLOTS.iter().enumerate() {
        let key = folder.join(slot);
        assert_eq!(fs::metadata(&key).unwrap().len(), "PRIVATE HALF".len() as u64);
        assert_eq!(controller::public_key(&key).unwrap(), public(number as u8 + 1));
    }
}

#[test]
fn an_existing_incomplete_set_is_not_filled_or_replaced() {
    let (_temp, store, _) = lab();
    let folder = controller::keys(&store.dir).join("nube2");
    store::private_dir(&folder).unwrap();
    let sentinel = folder.join("legacy.pub");
    fs::write(&sentinel, "unchanged").unwrap();
    assert_eq!(keys(&store.dir, "nube2").unwrap_err(),
        "Falta una clave. Crea otro instalador con /equipos instalador nuevo.");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "unchanged");
}

#[test]
fn a_key_is_made_once_and_its_label_does_not_depend_on_the_address() {
    if ssh::command("ssh-keygen").unwrap().arg("-?").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() {
        return; // An optional Windows feature.
    }
    let (_temp, store, _) = lab();
    let made = keys(&store.dir, "nube2").unwrap();
    assert_eq!(made, keys(&store.dir, "nube2").unwrap());
    for slot in SLOTS {
        // Windows OpenSSH refuses a key readable by extra groups. Do not read
        // the key here; let the system client validate its permissions.
        #[cfg(windows)]
        let keygen = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\OpenSSH\ssh-keygen.exe");
        #[cfg(not(windows))]
        let keygen = "ssh-keygen";
        let status = std::process::Command::new(keygen).args(["-y", "-P", "", "-f"])
            .arg(controller::keys(&store.dir).join("nube2").join(slot))
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
        assert!(status.success(), "OpenSSH rejected {slot}");
    }
    assert_eq!(made.len(), SLOTS.len());
    assert_eq!(made.iter().collect::<std::collections::BTreeSet<_>>().len(), SLOTS.len());
    let folder = controller::keys(&store.dir).join("nube2");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2 * SLOTS.len(), "no temporary file is left");
    assert_eq!(sets(&store.dir), ["nube", "nube2"]);

    let account = |host| Account { id:"nube", host, user:"aether-agent", port:22, trust:MachineTrust::Own, pin:&public(9), identity:folder.join("agent-1").to_str().unwrap() }.adopted(&store);
    let label = controller::for_machine(&store.dir, &account("first.invalid")).unwrap();
    assert!(made[0].starts_with(&label));
    assert_eq!(label, controller::for_machine(&store.dir, &account("second.invalid")).unwrap());
}

impl Account<'_> {
    fn adopted(self, store: &Store) -> machines::Machine { machines::adopt(&store.conn, &self, 1).unwrap() }
}

#[test]
fn quoted_or_embedded_registration_is_not_authorization() {
    let line = seal(&json!({"v":1}));
    for text in [format!("`{line}`"), format!("> {line}"), format!("No conectes:\n{line}"),
        format!("{line}\n¿qué significa?"), format!("{line}\n{line}"), format!("/equipos conectar «{line}»"),
        format!("Listo. Copia la línea:\n{line}\nno conectar")] {
        assert_eq!(pasted(&text), None);
    }
    let output = format!("Listo. Copia entera la línea siguiente y pégala en el chat de Aether:\r\n\r\n{line}");
    assert_eq!(pasted(&output), Some(line));
}

#[test]
fn the_pasted_line_is_recognized_however_the_terminal_cut_it() {
    let line = "aether-vm1:abcdefghij.12345678:fin";
    for text in [line.to_owned(), format!("  {line}\n"), "aether-vm1:abc\r\ndefghij.1234\n  5678:fin".into(),
        format!("Listo. Copia la línea:\n\n{line}\n\nusuario@vm:~$ "), format!("/equipos conectar {line}"),
        format!("conectar {line}")] {
        assert_eq!(pasted(&text).as_deref(), Some(line), "{text:?}");
    }
    assert_eq!(pasted("aether-vm1:abc").as_deref(), Some("aether-vm1:abc"), "cut short: the command explains it");
    assert_eq!(pasted("¿qué es aether-vm1: y para qué sirve?"), None);
    assert_eq!(pasted("compila la rama"), None);
}

#[test]
fn a_pasted_line_connects_its_accounts_and_allows_only_its_project() {
    let (_temp, mut store, project) = lab();
    let other = store.project("another").unwrap();
    let seen = RefCell::new(Vec::new());
    let line = printed(&store, &project, "203.0.113.7", 9, BOTH);
    let out = connect_with(&mut store, &line, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    assert!(out.contains("aether-agent: Claude, Codex") && out.contains("aether-build: lista para compilar"), "{out}");
    assert!(out.contains(&format!("se apaga sola a las {}", store.clock(STOPS))), "{out}");
    assert_eq!(*seen.borrow(), ["hello aether-agent@203.0.113.7", "probe aether-agent@203.0.113.7",
        "hello aether-build@203.0.113.7", "probe aether-build@203.0.113.7"]);
    for (id, build, agent) in [("nube", false, true), ("nube-compila", true, false)] {
        let grant = machines::get_grant(&store.conn, id, &project).unwrap();
        assert_eq!((grant.build, grant.agent), (build, agent), "{id}");
        assert_eq!(machines::get_grant(&store.conn, id, &other).unwrap(), Default::default());
        assert_eq!(machines::get(&store.conn, id).unwrap().unwrap().state, "active");
    }
}

#[test]
fn connect_rejects_unusable_private_keys_before_adopting_or_touching_ssh() {
    let (_temp, mut store, project) = lab();
    let nobody = |_: &Path, _: &machines::Machine, _: &Value| -> Result<Value, String> { panic!("must not reach SSH") };
    let line = printed(&store, &project, "203.0.113.7", 9, BOTH);
    // `lab()` writes dummy "PRIVATE HALF", which OpenSSH rejects; production `connect` must fail closed before DB adoption.
    let err = connect(&mut store, &line, 1000, &nobody).unwrap_err();
    assert!(err.contains("OpenSSH"), "{err}");
    assert!(machines::list(&store.conn).unwrap().is_empty(), "runs.db must stay untouched on invalid key");
}

#[test]
fn connect_does_not_clobber_active_machine_identity_when_mismatched_key_is_refused() {
    let (_temp, mut store, project) = lab();
    fake_keys(&store.dir, "nube2");
    let seen = RefCell::new(Vec::new());
    let good = printed(&store, &project, "203.0.113.7", 9, BOTH);
    connect_with(&mut store, &good, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    let original_id = machines::get(&store.conn, "nube-compila").unwrap().unwrap().identity_file.unwrap();
    assert!(original_id.contains("nube") && !original_id.contains("nube2"), "{original_id}");

    // Now paste a line from `nube2` whose key the VM refuses; `nube-compila` must keep its working `nube` identity!
    let nube2_accounts: Vec<_> = BOTH.iter().map(|(slot, user, id)| {
        let lbl = controller::for_key(&store.dir, &controller::keys(&store.dir).join("nube2").join(slot)).unwrap()[..12].to_owned();
        json!([slot, user, lbl, id])
    }).collect();
    let bad_line = seal(&json!({"v":1,"set":"nube2","host":"203.0.113.7","port":22,"google":false,"project":project,
        "pin":public(9).strip_prefix("ssh-ed25519 ").unwrap(),"accounts":nube2_accounts}));
    let refused = |_: &Path, _: &machines::Machine, _: &Value| -> Result<Value, String> {
        Err("remote outcome unknown: SSH key refused".into())
    };
    let out = connect_with(&mut store, &bad_line, 1001, &refused, &|_, _| true).unwrap();
    assert!(out.contains("SSH key refused"), "{out}");
    let after = machines::get(&store.conn, "nube-compila").unwrap().unwrap();
    assert_eq!(after.identity_file.as_deref(), Some(original_id.as_str()));
    assert_eq!(after.state, "active");
}

#[test]
fn choose_set_prefers_active_valid_db_set_and_skips_broken_legacy_sets() {
    let (_temp, mut store, project) = lab();
    fake_keys(&store.dir, "nube2");
    let seen = RefCell::new(Vec::new());
    let line = printed(&store, &project, "203.0.113.7", 9, BOTH);
    connect_with(&mut store, &line, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();

    // `runs.db` uses `nube`, even though unused `nube2` exists on disk -> must pick `nube`!
    let (chosen, _) = choose_set_with(&store, false, &|_, _| true).unwrap();
    assert_eq!(chosen, "nube");

    // If `nube` fails OpenSSH validation while `nube2` passes -> must pick `nube2`!
    let (chosen, _) = choose_set_with(&store, false, &|p, _| p.to_string_lossy().contains("nube2")).unwrap();
    assert_eq!(chosen, "nube2");

    // If ALL existing sets (`nube`, `nube2`) fail OpenSSH validation -> auto-allocate `nube3` instead of dead-ending!
    let (chosen, _) = choose_set_with(&store, false, &|_, _| false).unwrap();
    assert_eq!(chosen, "nube3");

    // Explicit `another = true` always allocates the next set (`nube3`).
    let (chosen, _) = choose_set_with(&store, true, &|_, _| true).unwrap();
    assert_eq!(chosen, "nube3");
}

#[test]
fn a_line_that_is_damaged_or_from_another_installer_never_reaches_the_machine() {
    let (_temp, mut store, project) = lab();
    let nobody = |_: &Path, _: &machines::Machine, _: &Value| -> Result<Value, String> { panic!("must not reach SSH") };
    let good = printed(&store, &project, "203.0.113.7", 9, BOTH);
    let mut cut = good.clone();
    cut.remove(PREFIX.len() + 20);
    assert_eq!(connect_with(&mut store, &cut, 1, &nobody, &|_, _| true).unwrap_err(), DAMAGED);
    assert_eq!(connect_with(&mut store, good.trim_end_matches(END), 1, &nobody, &|_, _| true).unwrap_err(), DAMAGED);

    let line = |change: &dyn Fn(&mut Value)| {
        let mut value = json!({"v":1,"set":FIRST,"host":"203.0.113.7","port":22,"google":true,"project":project,
            "pin":public(9).strip_prefix("ssh-ed25519 ").unwrap(),"accounts":[["agent-1","aether-agent",label(&store, FIRST, "agent-1"),"nube"]]});
        change(&mut value);
        seal(&value)
    };
    let foreign = [
        line(&|v| v["project"] = json!("d".repeat(64))),
        line(&|v| v["set"] = json!("../../other")),
        line(&|v| v["set"] = json!("nube7")),
        line(&|v| v["accounts"][0][0] = json!("../agent-1")),
        line(&|v| v["accounts"][0][0] = json!("agent-2")),
        line(&|v| v["accounts"][0][2] = json!("0".repeat(12))),
        line(&|v| v["accounts"][0][2] = json!("")),
    ];
    let refused = [
        line(&|v| v["accounts"][0][1] = json!("root")),
        line(&|v| v["accounts"][0][3] = json!("github")),
        line(&|v| v["host"] = json!("-oProxyCommand=x")),
        line(&|v| v["pin"] = json!("AAAA")),
    ];
    let damaged = [line(&|v| v["v"] = json!(2)), line(&|v| v["extra"] = json!(1)), line(&|v| v["accounts"] = json!([]))];
    for text in &foreign { assert_eq!(connect_with(&mut store, text, 1, &nobody, &|_, _| true).unwrap_err(), FOREIGN); }
    for text in &damaged { assert_eq!(connect_with(&mut store, text, 1, &nobody, &|_, _| true).unwrap_err(), DAMAGED); }
    for text in &refused { assert!(connect_with(&mut store, text, 1, &nobody, &|_, _| true).is_err()); }
    assert!(machines::list(&store.conn).unwrap().is_empty());
}

#[test]
fn an_account_that_does_not_answer_is_reported_and_gets_no_permission() {
    let (_temp, mut store, project) = lab();
    let seen = RefCell::new(Vec::new());
    let line = printed(&store, &project, "203.0.113.7", 9, BOTH);
    let node = answers(&project, "a1", &seen);
    let half = |root: &Path, machine: &machines::Machine, body: &Value| {
        if machine.user == "aether-build" { Err("remote outcome unknown: SSH transport failed".to_owned()) } else { node(root, machine, body) }
    };
    let out = connect_with(&mut store, &line, 1000, &half, &|_, _| true).unwrap();
    assert!(out.contains("aether-agent: Claude, Codex") && out.contains("aether-build: no quedó lista."), "{out}");
    assert!(!machines::get_grant(&store.conn, "nube-compila", &project).unwrap().build);
    // The same line again finishes what was missing.
    let out = connect_with(&mut store, &line, 1000, &node, &|_, _| true).unwrap();
    assert!(out.contains("aether-build: lista para compilar"), "{out}");
    assert!(machines::get_grant(&store.conn, "nube-compila", &project).unwrap().build);
}

#[test]
fn a_new_address_keeps_an_open_run_and_a_new_machine_starts_without_permissions() {
    let (_temp, mut store, project) = lab();
    let seen = RefCell::new(Vec::new());
    let first = printed(&store, &project, "203.0.113.7", 9, BOTH);
    connect_with(&mut store, &first, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    let plan = node::propose(&mut store, &project, COMMIT, "full", "nube-compila", 1001).unwrap();
    let accept = |_: &Path, _: &machines::Machine, body: &Value| Ok(json!({"rid":body["rid"],"ok":true,"result":{
        "run":plan.id(),"attempt":1,"state":"accepted","duplicate":false}}));
    let run = node::execute(&mut store, &plan, remote::Action::Start(plan.challenge()), || 1002, accept).unwrap();

    // Google gave the same machine another address: its open run is still followed there.
    let moved = printed(&store, &project, "203.0.113.8", 9, BOTH);
    connect_with(&mut store, &moved, 1003, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    assert!(machines::get_grant(&store.conn, "nube", &project).unwrap().agent);
    let asked = RefCell::new(String::new());
    let run = node::execute(&mut store, &run, remote::Action::Status, || 1004, |_: &Path, machine: &machines::Machine, body: &Value| {
        *asked.borrow_mut() = machine.host.clone();
        Ok(json!({"rid":body["rid"],"ok":true,"result":{"run":plan.id(),"attempt":1,"state":"running","job":"x","stage":"verify"}}))
    }).map(|_| store.lookup(&project, plan.id()).unwrap()).unwrap();
    assert_eq!(*asked.borrow(), "203.0.113.8");

    // Another machine in its place is not the one that was authorized.
    let recreated = printed(&store, &project, "203.0.113.8", 10, BOTH);
    let why = connect_with(&mut store, &recreated, 1005, &|_, _, _| panic!("must not reach SSH"), &|_, _| true).unwrap_err();
    assert!(why.contains(&format!("/equipos perdida nube-compila {}", run.id())), "{why}");
    let run = store.lookup(&project, run.id()).unwrap();
    store.observe(&run, Observation::Finished(Outcome::Incomplete, &json!({"local_only":true})), 1005).unwrap();
    let fail = |_: &Path, _: &machines::Machine, _: &Value| Err("remote outcome unknown".to_owned());
    connect_with(&mut store, &recreated, 1006, &fail, &|_, _| true).unwrap();
    for id in ["nube", "nube-compila"] {
        assert_eq!(machines::get_grant(&store.conn, id, &project).map(|g| (g.build, g.agent)).unwrap(), (false, false));
        let machine = machines::get(&store.conn, id).unwrap().unwrap();
        assert_eq!((machine.state.as_str(), machine.state_id), ("pairing", None));
    }
    connect_with(&mut store, &recreated, 1000, &answers(&project, "c3", &seen), &|_, _| true).unwrap();
    assert!(machines::get_grant(&store.conn, "nube-compila", &project).unwrap().build);
}

#[test]
fn the_address_of_a_machine_paired_by_hand_passes_to_the_installer() {
    let (_temp, mut store, project) = lab();
    let identity = store.dir.join("by-hand").to_str().unwrap().to_owned();
    machines::begin_pairing(&store.conn, "manual", "203.0.113.7", "aether-agent", 22, MachineTrust::Own, &public(9), Some(&identity), 1).unwrap();
    let seen = RefCell::new(Vec::new());
    let line = printed(&store, &project, "203.0.113.7", 9, BOTH);
    connect_with(&mut store, &line, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    let old = machines::get(&store.conn, "manual").unwrap().unwrap();
    assert_eq!((old.state.as_str(), old.host.as_str()), ("removed", "manual.removed.invalid"));
    assert!(machines::get_grant(&store.conn, "nube", &project).unwrap().agent);

    // The installer keeps the name that account already had in its policy, now with the new key.
    let (_temp, mut store, project) = lab();
    let identity = store.dir.join("by-hand").to_str().unwrap().to_owned();
    machines::begin_pairing(&store.conn, "lab-agent", "203.0.113.7", "aether-agent", 22, MachineTrust::Own, &public(9), Some(&identity), 1).unwrap();
    let line = printed(&store, &project, "203.0.113.7", 9, &[("agent-1", "aether-agent", "lab-agent")]);
    connect_with(&mut store, &line, 1000, &answers(&project, "a1", &seen), &|_, _| true).unwrap();
    let same = machines::get(&store.conn, "lab-agent").unwrap().unwrap();
    assert!(same.state == "active" && same.identity_file.unwrap().contains("compute-ssh-keys"));
}
