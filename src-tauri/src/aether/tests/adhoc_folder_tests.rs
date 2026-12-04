//! odd/tasks/aether-c7-adhoc-folders.md T1 (S1, S2, S4, S5, S6): the rule that keeps whole Desktop/Documents/HOME out of
//! the roots stays as it was, `create_project` can skip git, and a refusal of a whole broad folder proposes a safe subfolder.
use super::*;
use std::path::PathBuf;

fn home() -> PathBuf { std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap() }
fn on() -> AutonomySettings { AutonomySettings { enabled: true, auto_create: true, ..Default::default() } }
const BROAD: &str = "esa carpeta es demasiado amplia como raíz: elige una subcarpeta (por ejemplo Documents\\GitHub)";

/// Nothing is created in the real home: every case is a path that is only inspected.
#[test]
fn the_refusals_of_root_is_acceptable_are_pinned_exactly() {
    let home = home();
    let sep = std::path::MAIN_SEPARATOR;
    for whole in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "OneDrive", "OneDrive - Empresa", "Contacts", "Favorites", "Links", "Saved Games"] {
        assert_eq!(workspace::root_is_acceptable(&home.join(whole).to_string_lossy()).unwrap_err(), BROAD, "{whole}");
    }
    for secret in [".ssh", ".aws", ".gnupg", ".kube", ".docker", ".azure", ".gcloud", ".config", ".claude", ".gemini", ".git", ".password-store"] {
        for p in [home.join(secret), home.join(secret).join("sub")] {
            assert_eq!(workspace::root_is_acceptable(&p.to_string_lossy()).unwrap_err(), "esa carpeta guarda configuración o claves; no puede ser una raíz", "{p:?}");
        }
    }
    assert_eq!(workspace::root_is_acceptable(&home.to_string_lossy()).unwrap_err(), "tu carpeta personal (o una que la contiene) es demasiado amplia como raíz");
    assert_eq!(workspace::root_is_acceptable(&home.parent().unwrap().to_string_lossy()).unwrap_err(), "tu carpeta personal (o una que la contiene) es demasiado amplia como raíz");
    for sys in ["C:\\", "C:\\Windows", "C:\\Windows\\System32", "C:\\Program Files\\x", "C:\\ProgramData"] {
        assert!(workspace::root_is_acceptable(sys).is_err(), "{sys}");
    }
    #[cfg(windows)]
    for sys in ["C:\\", "C:\\Windows", "C:\\Windows\\System32", "C:\\Program Files\\x", "C:\\ProgramData"] {
        assert_eq!(workspace::root_is_acceptable(sys).unwrap_err(), "esa carpeta es del sistema o una raíz de disco", "{sys}");
    }
    assert_eq!(workspace::root_is_acceptable(&home.join("AppData").to_string_lossy()).unwrap_err(), "esa carpeta es del sistema o una raíz de disco");
    #[cfg(windows)]
    assert_eq!(workspace::root_is_acceptable("\\\\server\\share\\x").unwrap_err(), "las rutas de red no se aceptan");
    assert_eq!(workspace::root_is_acceptable("//server/share/x").unwrap_err(), "las rutas de red no se aceptan");
    for relative in ["relative/dir", "", "Documents"] {
        assert_eq!(workspace::root_is_acceptable(relative).unwrap_err(), "la ruta debe ser absoluta", "{relative:?}");
    }
    // A subfolder of a broad folder is the way in.
    for sub in [format!("Documents{sep}GitHub"), format!("Desktop{sep}Aether-Proyectos"), format!("Downloads{sep}x{sep}y")] {
        assert!(workspace::root_is_acceptable(&home.join(&sub).to_string_lossy()).is_ok(), "{sub}");
    }
}

#[test]
fn a_refused_whole_broad_folder_comes_with_a_safe_subfolder_proposal_and_secrets_and_system_stay_dry() {
    let home = home();
    for whole in ["Desktop", "Documents", "Downloads", "OneDrive - Empresa"] {
        let path = home.join(whole);
        let proposed = path.join("Aether-Proyectos");
        let why = workspace::root_refusal(&path.to_string_lossy()).unwrap_err();
        assert_eq!(why, format!("{BROAD}. Puedo registrar {} como raíz segura (una subcarpeta) con un solo paso de confirmación: add_root con esa ruta.", proposed.display()), "{whole}");
        assert!(workspace::root_is_acceptable(&proposed.to_string_lossy()).is_ok(), "the proposal must itself be acceptable");
    }
    let dry = [home.join(".ssh"), home.join(".aws").join("x"), home.clone(), PathBuf::from("C:\\Windows"), PathBuf::from("C:\\"), PathBuf::from("\\\\server\\share\\x"), PathBuf::from("relative")];
    for p in dry {
        let s = p.to_string_lossy().into_owned();
        assert_eq!(workspace::root_refusal(&s).unwrap_err(), workspace::root_is_acceptable(&s).unwrap_err(), "{s}");
    }
    let fine = home.join("Documents").join("GitHub").to_string_lossy().into_owned();
    assert_eq!(workspace::root_refusal(&fine).unwrap(), workspace::root_is_acceptable(&fine).unwrap());
}

#[test]
fn add_root_and_typed_roots_add_refuse_a_whole_broad_folder_with_the_proposal_and_add_nothing() {
    let docs = home().join("Documents");
    let proposal = format!("Puedo registrar {} como raíz segura", docs.join("Aether-Proyectos").display());
    let b = build(vec![call("add_root", &format!(r#"{{"path":"{}"}}"#, esc(&docs.to_string_lossy()))), DONE.into()], on());
    b.aether.say("agrega Documents como raíz").unwrap();
    let p = b.seq.prompts.lock().unwrap()[1].clone();
    assert!(p.contains("refused: esa carpeta es demasiado amplia como raíz") && p.contains(&proposal) && p.contains("add_root con esa ruta"), "{p}");
    let secret = build(vec![call("add_root", &format!(r#"{{"path":"{}"}}"#, esc(&home().join(".ssh").to_string_lossy()))), DONE.into()], on());
    secret.aether.say("agrega .ssh").unwrap();
    let p = secret.seq.prompts.lock().unwrap()[1].clone();
    assert!(p.contains("refused: esa carpeta guarda configuración o claves; no puede ser una raíz") && !p.contains("Puedo registrar"), "{p}");
    let typed = build(vec![], on());
    let Ok(crate::aether::direct::Direct::Refused(reply)) = typed.aether.run_direct(&Call { tool: "add_root".into(), args: serde_json::json!({"path": docs.to_string_lossy()}) }) else { panic!("refused") };
    assert!(reply.contains(&proposal) && reply.contains("add_root con esa ruta"), "{reply}");
    assert!(typed.memory.audit_list(10).iter().all(|e| e.action_kind != "aether_add_root"), "nothing was added or asked");
}

#[test]
fn git_false_creates_the_folder_and_readme_without_any_git_command_after_the_users_yes() {
    let b = build(vec![call("create_project", r#"{"name":"notas","description":"Mis notas","git":false}"#)], none());
    let q = b.aether.say("crea notas sin git").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK: voy a crear el proyecto «notas» en ") && q.contains("sin Git (no se ejecuta git init)") && !q.contains(".gitignore y git"), "{q}");
    assert!(!b.root.join("notas").exists(), "asking creates nothing");
    let done = b.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el proyecto en ") && done.contains("sin Git (no se ejecutó git init)") && !done.contains("primer commit"), "{done}");
    assert_eq!(std::fs::read_to_string(b.root.join("notas/README.md")).unwrap(), "# notas\n\nMis notas\n");
    assert!(!b.root.join("notas/.git").exists());
    assert!(b.cmds.calls().is_empty(), "no git command ran: {:?}", b.cmds.calls());
}

#[test]
fn git_false_runs_alone_when_autonomy_allows_and_says_so() {
    let b = build(vec![call("create_project", r#"{"name":"proto","git":false}"#), DONE.into()], on());
    b.aether.say("crea proto sin git").unwrap();
    assert!(b.root.join("proto/README.md").is_file() && !b.root.join("proto/.git").exists() && b.cmds.calls().is_empty());
    assert!(b.seq.prompts.lock().unwrap()[1].contains("sin Git (no se ejecutó git init)"));
}

#[test]
fn without_git_false_create_project_is_unchanged_including_a_non_boolean_value() {
    for args in [r#"{"name":"blog","description":"Mi blog"}"#, r#"{"name":"blog","description":"Mi blog","git":true}"#, r#"{"name":"blog","description":"Mi blog","git":"false"}"#] {
        let b = build(vec![call("create_project", args)], none());
        let q = b.aether.say("crea un proyecto blog").unwrap().reply;
        assert!(q.contains("con README, .gitignore y git") && !q.contains("sin Git"), "{args}: {q}");
        let done = b.aether.say("sí").unwrap().reply;
        assert!(done.contains("con su primer commit"), "{done}");
        assert_eq!(b.cmds.calls(), vec!["git init -b main", "git add -A", "git commit -m Initial commit"], "{args}");
    }
}

#[test]
fn workspace_create_project_without_git_leaves_no_git_trace() {
    let root = std::env::temp_dir().join(format!("adhoc-root-{}", uuid::Uuid::new_v4()));
    let runner = RecordingRunner::default();
    let made = workspace::create_project_with(&runner, &root.to_string_lossy(), "n", "", false).unwrap();
    assert_eq!(std::fs::read_to_string(made.path.join("README.md")).unwrap(), "# n\n");
    assert!(!made.path.join(".git").exists() && !made.path.join(".gitignore").exists() && !made.committed);
    assert!(runner.0.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(root);
}
