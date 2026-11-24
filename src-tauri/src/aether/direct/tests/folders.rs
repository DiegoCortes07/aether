//! Approved launch folders through AETHER (independent verification of the feature): what a yes saves, that a no, a
//! failed start, a forged or used token and an unconfirmed dangerous start save nothing, that code-authorized and
//! automatic starts never save, that missions ignore approved folders, that revoking works by any spelling (also for a
//! deleted folder), and that a start in a working root itself keeps its question and its reply.
use super::*;
use crate::assistant::actions::RawProposal;
use serde_json::json;

fn outside(name: &str) -> (std::path::PathBuf, String) {
    let p = std::env::temp_dir().join(format!("aether-probe-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    let s = p.to_string_lossy().into_owned();
    (p, s)
}

fn real(p: &std::path::Path) -> String {
    let r = p.canonicalize().unwrap().to_string_lossy().into_owned();
    r.strip_prefix(r"\\?\").unwrap_or(&r).to_owned()
}

fn spawn_raw(folder: &str) -> RawProposal {
    RawProposal { title: "Iniciar un agente".into(), target_session: folder.into(), action: "term_spawn".into(), payload: "codex".into(), explanation: "x".into(), launch: LaunchOptions::default() }
}

/// AETHER's model asks to start codex in `folder` with a task; the turn ends with what it says (the question).
fn model_start(r: &Rig, folder: &str) -> String {
    r.model.2.lock().unwrap().push_back(json!({"calls": [{"tool": "start_agent", "args": {"program": "codex", "folder": folder, "task": "arregla los tests"}}]}).to_string());
    r.aether.say("arranca un agente").unwrap().reply
}

/// What a yes to a start with a task says when no folder is saved: the reply of every start before this feature.
const STARTED: &str = "Hecho. Agente iniciado. Le paso la tarea en cuanto esté listo.";

#[test]
fn a_start_in_a_working_root_itself_and_inside_it_keep_their_questions_and_replies() {
    let r = rig();
    let root = r.t.root.to_string_lossy().into_owned();
    // The model's start in a root itself waits for the yes, and neither its question nor its reply speak of saving.
    let question = model_start(&r, &root);
    assert!(question.starts_with(&format!("Para esto necesito tu OK: voy a iniciar codex en {root}")) && !question.contains("recordar"), "{question}");
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED, "the reply to a yes in a root itself, as before");
    // A typed start in a root itself and one inside it run as they did (the code authorizes them, nothing is asked).
    for folder in [root.clone(), r.repo()] {
        let typed = r.direct("start_agent", json!({"program": "codex", "folder": folder}));
        assert!(matches!(typed, Direct::Answer(ref d) if d.starts_with("done:")), "{folder}: {typed:?}");
    }
    assert!(r.memory.aether_launch_folders().is_empty() && r.audit("aether_launch_folder_add").is_empty());
}

#[test]
fn the_yes_saves_exactly_that_folder_and_only_its_path_and_later_typed_starts_there_do_not_ask() {
    let r = rig();
    let roots_before = r.memory.aether_roots();
    let (dir, folder) = outside("exact");
    let task = "revisa el README y resume los cambios";
    let asked = r.direct("start_agent", json!({"program": "codex", "folder": folder, "task": task}));
    let Direct::Asked(question) = asked else { panic!("the first start asks: {asked:?}") };
    assert!(question.contains("recordar esta carpeta para no volver a preguntar"), "{question}");
    assert!(r.memory.aether_launch_folders().is_empty(), "nothing saved before the yes");
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("como carpeta aprobada"), "{reply}");
    assert_eq!(r.memory.aether_launch_folders(), vec![real(&dir)], "exactly that folder");
    let adds: Vec<_> = r.memory.audit_list(50).into_iter().filter(|a| a.action_kind == "aether_launch_folder_add").collect();
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0].payload, real(&dir), "the path, nothing else");
    assert!(adds[0].target_session.is_none() && adds[0].approved_by_user && !adds[0].payload.contains("README"));
    assert_eq!(r.memory.aether_roots(), roots_before, "aether_roots untouched");
    for args in [json!({"program": "codex", "folder": folder}), json!({"program": "codex", "folder": folder, "task": task}),
                 json!({"program": "codex", "folder": folder.to_uppercase().replace('\\', "/")})] {
        let confirms = r.confirms();
        let out = r.direct("start_agent", args.clone());
        assert!(matches!(&out, Direct::Answer(d) if d.starts_with("done:")), "{args}: {out:?}");
        assert_eq!(r.confirms(), confirms, "no question: {args}");
    }
    assert_eq!(r.audit("aether_launch_folder_add").len(), 1, "a code-authorized start saves nothing again");
    let below = dir.join("sub");
    std::fs::create_dir_all(&below).unwrap();
    let asked = r.direct("start_agent", json!({"program": "codex", "folder": below.to_string_lossy()}));
    assert!(matches!(asked, Direct::Asked(_)), "{asked:?}");
    r.aether.say("no").unwrap();
    assert_eq!(r.memory.aether_launch_folders(), vec![real(&dir)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_no_a_failed_start_a_forged_or_used_token_and_an_unconfirmed_dangerous_start_save_nothing() {
    let r = rig();
    let (dir, folder) = outside("rejected");
    let start = |task: Option<&str>| match task {
        Some(task) => r.direct("start_agent", json!({"program": "codex", "folder": folder, "task": task})),
        None => r.direct("start_agent", json!({"program": "codex", "folder": folder})),
    };
    assert!(matches!(start(None), Direct::Asked(_)));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.memory.aether_launch_folders().is_empty(), "a no saves nothing");
    assert!(matches!(start(None), Direct::Asked(_)));
    std::fs::remove_dir_all(&dir).unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(!reply.contains("carpeta aprobada"), "{reply}");
    assert!(r.memory.aether_launch_folders().is_empty(), "a failed start saves nothing: {reply}");
    std::fs::create_dir_all(&dir).unwrap();
    let (Some(p), _, _) = r.aether.assistant.propose_with(&spawn_raw(&folder), None, true) else { panic!("issued") };
    assert!(r.aether.assistant.folder_to_remember(&p.token).is_some());
    let mut forged = p.proposal.clone();
    forged.payload = "claude".into();
    assert_eq!(r.aether.assistant.execute_user_approved(&p.token, &forged, None).unwrap_err().code, "action_tampered");
    assert_eq!(r.aether.assistant.execute_user_approved(&p.token, &p.proposal, None).unwrap_err().code, "action_unknown");
    assert!(r.memory.aether_launch_folders().is_empty(), "a forged or used token saves nothing");
    assert!(matches!(start(Some("revisa las credenciales del archivo .env")), Direct::Asked(_)));
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(!reply.contains("carpeta aprobada") && r.memory.aether_launch_folders().is_empty(), "a plain yes to a dangerous start: {reply}");
    r.aether.say("no").unwrap();
    assert!(r.memory.aether_launch_folders().is_empty() && r.audit("aether_launch_folder_add").is_empty());
    assert!(!r.writes().iter().any(|w| w.contains("aether-probe-rejected")), "nothing started: {:?}", r.writes());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn model_starts_in_an_approved_folder_run_alone_only_with_auto_spawn_and_code_authorized_runs_never_save() {
    let r = rig();
    let (dir, folder) = outside("model");
    let (unapproved_dir, unapproved) = outside("model-unapproved");
    r.memory.aether_add_launch_folder(&real(&dir), 5).unwrap();
    let (pending, _, auto) = r.aether.assistant.propose(&spawn_raw(&folder), None);
    assert!(pending.is_some() && auto.is_none(), "switches off: it asks, as inside a root");
    assert_eq!(r.aether.assistant.folder_to_remember(&pending.unwrap().token), None, "an approved folder carries nothing to save");
    r.autonomy(true);
    let (pending, _, auto) = r.aether.assistant.propose(&spawn_raw(&folder), None);
    assert!(pending.is_none() && auto.is_some_and(|a| a.status == "ok"), "auto_spawn on: it starts alone, as inside a root");
    let (pending, _, auto) = r.aether.assistant.propose(&spawn_raw(&unapproved), None);
    assert!(auto.is_none(), "a folder never approved still asks whatever the switches say");
    let pending = pending.expect("asks");
    assert!(r.aether.assistant.folder_to_remember(&pending.token).is_some());
    assert!(r.aether.assistant.execute_action(&pending.token, &pending.proposal, None).is_ok());
    assert_eq!(r.memory.aether_launch_folders(), vec![real(&dir)], "execute_action (code-authorized) saves nothing");
    assert_eq!(r.audit("aether_launch_folder_add").len(), 1, "only the direct add above");
    let _ = (std::fs::remove_dir_all(dir), std::fs::remove_dir_all(unapproved_dir));
}

#[test]
fn missions_ignore_approved_launch_folders() {
    let r = rig();
    let other = crate::aether::dispatch::worktree_tests::temp_repo();
    let repo = other.repo.to_string_lossy().into_owned();
    let args = json!({"repo": repo, "task": "agrega un test", "slug": "fuera"});
    let without = r.direct("dispatch_mission", args.clone());
    if matches!(without, Direct::Asked(_)) { r.aether.say("no").unwrap(); }
    r.memory.aether_add_launch_folder(&real(&other.repo), 9).unwrap();
    let with = r.direct("dispatch_mission", args);
    if matches!(with, Direct::Asked(_)) { r.aether.say("no").unwrap(); }
    assert_eq!(with, without, "an approved folder changes nothing for a mission");
    assert!(!other.root.join("proj-worktrees").join("fuera").exists());
    let _ = std::fs::remove_dir_all(&other.root);
}

#[test]
fn a_revocation_works_by_any_spelling_also_for_a_deleted_folder_and_is_audited() {
    let r = rig();
    let (dir, folder) = outside("revoke");
    assert!(matches!(r.direct("start_agent", json!({"program": "codex", "folder": folder})), Direct::Asked(_)));
    r.aether.say("sí").unwrap();
    let saved = r.memory.aether_launch_folders();
    assert_eq!(saved, vec![real(&dir)]);
    std::fs::remove_dir_all(&dir).unwrap();
    let spelled = format!("{}/", folder.to_uppercase().replace('\\', "/"));
    let out = r.direct("forget_launch_folder", json!({"folder": spelled}));
    let Direct::Answer(text) = out else { panic!("{out:?}") };
    assert!(text.contains("forgotten"), "{text}");
    assert!(r.memory.aether_launch_folders().is_empty());
    let removes: Vec<_> = r.memory.audit_list(50).into_iter().filter(|a| a.action_kind == "aether_launch_folder_remove").collect();
    assert_eq!(removes.len(), 1);
    assert_eq!(removes[0].payload, saved[0]);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(matches!(r.direct("start_agent", json!({"program": "codex", "folder": folder})), Direct::Asked(_)));
    r.aether.say("no").unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_saved_folder_that_becomes_a_root_asks_again_and_its_yes_saves_nothing_more() {
    let r = rig();
    let (dir, folder) = outside("becomes-root");
    r.memory.aether_add_launch_folder(&real(&dir), 5).unwrap();
    r.memory.aether_add_root(&folder, 6).unwrap();
    // A root itself now: the model's start there asks again, as in any root itself, and its yes says nothing of saving.
    let question = model_start(&r, &folder);
    assert!(question.starts_with("Para esto necesito tu OK") && !question.contains("recordar"), "{question}");
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED, "a root itself: its reply as before");
    assert_eq!(r.audit("aether_launch_folder_add").len(), 1, "only the direct add above");
    let _ = std::fs::remove_dir_all(dir);
}
