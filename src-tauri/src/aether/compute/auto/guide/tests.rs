use super::*;
use crate::aether::{cloud_guide, native_tools, processes};

#[test]
fn a_machine_of_the_user_is_recognized_as_people_type_it() {
    for said in [
        "compila en la nube", "Compila esto en la NUBE porfa", "lanza un agente en la nuve que arregle el login", "manda a claude a la vm",
        "como va lo de la nube?", "quiero correr las pruebas en google cloud", "compila el proyecto en google", "usa mi máquina virtual",
        "usa mi maquina virtual para compilar", "un agente en mi maquina remota", "prepara el aether compute", "quiero usar el aether computer",
        "run an agent in the cloud", "build it on my VM", "trae el resultado de gcp", "comprueba la instancia con gcloud",
        "todos esto, llevalo a compilar a la maquina virtual",
        "quiero conectarme en mi máquina virtual con mis agentes y revisar/autenticar los proveedores",
    ] {
        assert!(named(said), "{said}");
    }
    for said in [
        "compila el proyecto", "busca en google como se hace", "lanza un agente que arregle el login", "abre google", "mata el servidor",
        "que hizo el agente de claude?", "nueve pruebas fallan", "revisa el virtual dom", "usa el computer para abrir spotify", "levanta el servidor local",
    ] {
        assert!(!named(said), "{said}");
    }
}

#[test]
fn compiling_in_the_cloud_is_not_a_process_of_this_pc() {
    assert_eq!(processes::direct_tool("compila en la nube"), None);
    assert_eq!(processes::direct_tool("por favor compila el proyecto en la vm"), None);
    assert_eq!(processes::direct_tool("compila el proyecto"), None);
}

#[test]
fn the_tool_exists_only_in_the_turns_that_speak_of_the_machine_and_is_not_the_one_of_github() {
    let find = |sections: &str| native_tools::tools_for(false, sections).into_iter().find(|tool| tool["name"] == "cloud_machine");
    assert!(find("").is_none());
    let tool = find(GUIDE).unwrap();
    let props = &tool["inputSchema"]["properties"];
    assert_eq!(tool["inputSchema"]["required"], serde_json::json!(["action"]));
    assert_eq!(props["action"]["enum"],
        serde_json::json!(["status", "agent", "build", "deliver", "result", "cancel", "prepare", "terminal", "repair", "files", "restart", "auth_status", "auth_login", "auth_cancel"]));
    assert_eq!(props["provider"]["type"], "string");
    assert!(GUIDE.contains("`auth_status`") && GUIDE.contains("`auth_login`") && GUIDE.contains("`auth_cancel`"));
    assert!(GUIDE.contains("`restart`") && GUIDE.contains("`run_operation`") && GUIDE.contains("gcloud"));
    assert!(GUIDE.contains("`deliver`") && GUIDE.contains("requested branches only"));
    assert!(GUIDE.contains("Honor the user's chosen location") && GUIDE.contains("prefer the configured cloud builder"));
    assert!(GUIDE.contains("ask before using this PC") && !GUIDE.contains("ONE confirmation card"));
    assert!(GUIDE.contains("`files`") && GUIDE.contains("offline"));
    assert!(GUIDE.contains("release-windows") && GUIDE.contains("Windows"));
    assert!(props["agent"]["enum"].as_array().unwrap().iter().any(|id| id == "opencode"));
    assert_eq!(props["level"]["enum"],
        serde_json::json!(["release", "full", "release-windows"]));
    assert_eq!(props["branches"]["type"], "array");
    assert_eq!(props["branches"]["items"]["type"], "string");
    assert_eq!(props["target"]["type"], "string");
    assert_eq!(props["platforms"]["items"]["enum"], serde_json::json!(["windows", "linux"]));
    assert_eq!(props["repair_agent"]["enum"],
        serde_json::json!(["claude", "antigravity", "codex", "gentle-shell", "opencode", "none"]));
    assert_eq!(props["max_repairs"]["type"], "integer");
    for flag in ["deliver_binaries", "install_binaries", "integrate_target", "cleanup_worktrees", "windows"] {
        assert_eq!(props[flag]["type"], "boolean", "{flag} must be boolean");
    }
    assert_eq!(props["mode"]["enum"], serde_json::json!(["auto", "script"]));
    assert!(GUIDE.contains("`repair`") && GUIDE.contains("never choose a profile"));
    assert!(GUIDE.contains("active local IDs for cancel") && GUIDE.contains("ask if ambiguous"));
    assert!(GUIDE.contains("Local `stop_agent` is not cloud cancel") && GUIDE.contains("never choose an agent"));
    assert!(GUIDE.contains("4h max per agent, independent of VM auto-stop") && GUIDE.contains("2.5h max"));
    assert_eq!(tool["annotations"]["readOnlyHint"], false);
    // A plan only reads: there it does not exist at all.
    assert!(!native_tools::tools_for(true, GUIDE).iter().any(|tool| tool["name"] == "cloud_machine"));
    assert!(GUIDE.contains("never `cloud_integration`") && !cloud_guide::GUIDE.contains("cloud_machine"));
    assert!(GUIDE.len() < 2_400, "{}", GUIDE.len());
}
