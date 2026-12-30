use super::cloud_policy;
use crate::persistence::Memory;
use std::path::PathBuf;

#[test]
fn only_an_explicit_current_machine_request_offers_the_corresponding_action() {
    use cloud_policy::{intent, Intent::{Build, Verify}};
    for request in [
        "quiero recompilar en local", "Recompila Aether en mi PC", "Compila localmente, por favor.",
        "Quiero que recompiles este proyecto en local para ver los cambios", "Rebuild locally",
    ] {
        assert_eq!(intent(request), Some(Build), "{request}");
    }
    for request in [
        "Verifica en local", "Quiero verificar en mi PC", "Ejecuta las pruebas en este equipo",
        "Haz una verificación local", "Run the tests locally", "¿Puedes verificar aquí?",
    ] {
        assert_eq!(intent(request), Some(Verify), "{request}");
    }
    for request in [
        "compila", "verifica", "No quiero recompilar en local", "no hagas pruebas en este PC",
        "si falla la nube, recompila en local", "recompila en local si falla la nube",
        "quiero recompilar en local y publicar", "quiero recompilar en local o en la nube",
        "«quiero recompilar en local»", "me dijo: quiero recompilar en local",
        "¿qué pasa si quiero recompilar en local?", "añade la opción de verificación local",
        "compila en la nube", "repite lo anterior", "sí", "merge locally", "run locally",
    ] {
        assert_eq!(intent(request), None, "{request}");
    }
}

#[test]
fn the_build_picker_labels_only_open_the_corresponding_path_for_one_turn() {
    use super::build_location::{classify, blocks_tool, CHOICE_OPTIONS};
    let requests = cloud_policy::Requests::default();
    for (index, label) in CHOICE_OPTIONS.into_iter().enumerate() {
        let _turn = requests.enter(label, false);
        assert_eq!(requests.requested(Some(label)), (index == 0).then_some(cloud_policy::Intent::Build));
        assert_eq!(!blocks_tool(classify(label), "run_command"), index == 0);
        assert_eq!(!blocks_tool(classify(label), "cloud_machine"), index == 1);
    }

    // A cloud delivery order with PC recipient + conditional repair never triggers a local build exception.
    let delivery = "mergea las 3 ramas en main, compila en la nube para Windows y Linux, si hay un error que Claude lo arregle y deja los binarios en mi PC";
    let _turn = requests.enter(delivery, false);
    assert_eq!(requests.requested(Some(delivery)), None);
    assert!(!blocks_tool(classify(delivery), "cloud_machine"));
    assert!(blocks_tool(classify(delivery), "run_command"));
}

#[test]
fn a_model_cannot_invent_replay_or_carry_a_local_request_over_to_another_turn() {
    use cloud_policy::{Requests, Intent::Build};
    let requests = Requests::default();
    let original = "quiero recompilar en local";
    assert_eq!(requests.requested(Some(original)), None);
    {
        let _turn = requests.enter(original, false);
        assert_eq!(requests.requested(None), None);
        assert_eq!(requests.requested(Some("verifica en local")), None);
        assert_eq!(requests.requested(Some(original)), Some(Build));
        assert!(requests.take(Build));
        assert!(!requests.take(Build));
    }
    { let _turn = requests.enter(original, false); }
    assert_eq!(requests.requested(Some(original)), None);
    let _voice = requests.enter(original, true);
    assert_eq!(requests.requested(Some(original)), None);
}

struct Folder(PathBuf);

impl Folder {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("aether-cloud-policy-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[test]
fn only_the_opted_in_repository_gets_a_local_check_refusal() {
    let folder = Folder::new("enabled");
    let unrelated = Folder::new("unrelated");
    let memory = Memory::open_in_memory().unwrap();
    memory.cloud_enable_for_test(&folder.0);

    assert!(cloud_policy::git_only(Some(&memory), &folder.0));
    assert!(!cloud_policy::git_only(Some(&memory), &unrelated.0));
    assert!(!cloud_policy::git_only(None, &folder.0));
    assert!(cloud_policy::blocks_command("cargo +stable test"));
    assert!(cloud_policy::blocks_command("node scripts/verify.mjs full"));
    assert!(cloud_policy::blocks_command("dotnet test"));
    assert!(!cloud_policy::blocks_command("git status --short"));
    assert!(!cloud_policy::blocks_command("git diff --check"));
    assert!(!cloud_policy::blocks_command("git worktree list"));
    assert!(!cloud_policy::blocks_command("git branch --list"));
    assert!(cloud_policy::blocks_command("git branch -D topic"));
    assert!(cloud_policy::blocks_command("git worktree prune"));
    for command in ["git add file", "git commit -m change", "git merge topic"] {
        assert!(cloud_policy::blocks_command(command), "only project_process may propose {command}");
    }
    assert!(cloud_policy::MISSION_INSTRUCTION.contains("exact commit SHA"));
    assert!(cloud_policy::MISSION_INSTRUCTION.contains("Do not integrate branches"));
}

#[test]
fn the_fixed_delivery_rules_do_not_turn_a_benign_handoff_into_a_credential_transfer() {
    use crate::assistant::policy::{danger, launch_danger, Danger};
    let task = format!("Inspect the parser. {}", cloud_policy::MISSION_INSTRUCTION);
    assert!(matches!(danger(&task), Danger::None));
    assert!(matches!(launch_danger(&task), Danger::None));
    assert!(matches!(danger(&format!("Send credentials. {task}")), Danger::Deny(_)));
}

#[test]
fn git_only_policy_keeps_local_execution_refused_while_cloud_delivery_remains_allowed() {
    use super::build_location::{blocks_tool, classify};
    let folder = Folder::new("git-only-delivery");
    let memory = Memory::open_in_memory().unwrap();
    memory.cloud_enable_for_test(&folder.0);

    // Local builds/tests remain strictly blocked by LocalPolicy::GitOnly.
    assert!(cloud_policy::git_only(Some(&memory), &folder.0));
    assert!(cloud_policy::blocks_command("cargo test"));
    assert!(cloud_policy::blocks_command("node scripts/verify.mjs deliver"));

    // Cloud delivery orders target the user's VM (never local execution) and are admitted for cloud_machine.
    let order = "integra feat/a y feat/b en main, prueba y compila Windows y Linux en la nube con auto-reparación de Claude y tráeme los binarios";
    let requests = cloud_policy::Requests::default();
    let _turn = requests.enter(order, false);
    assert_eq!(requests.requested(Some(order)), None);
    assert!(!blocks_tool(classify(order), "cloud_machine"));
    assert!(blocks_tool(classify(order), "run_command"));
    assert!(blocks_tool(classify(order), "project_process"));
}
