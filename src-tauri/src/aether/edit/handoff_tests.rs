use super::handoff::*;
use crate::persistence::{autonomy_tools::ToolMetadata, Memory};
use std::{fs, path::{Path, PathBuf}};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string())
}

fn brief(text: &str) -> HandoffBrief {
    HandoffBrief { objective: text.into(), context: text.into(), constraints: text.into(), format: text.into(), plan: text.into(), acceptance: text.into() }
}

fn memory() -> (Memory, i64) {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("test", "user", "start", 1).unwrap();
    let id = m.conversation_last_user_turn_id("test").unwrap().unwrap();
    (m, id)
}

#[test]
fn autonomy_slice_handoff_has_bounded_rust_fields() {
    let project = fixture();
    fs::create_dir_all(&project).unwrap();
    let path = Path::new("lib.rs");
    fs::write(project.join(path), "FILE_CONTENT_NOT_METADATA").unwrap();
    let (m, id) = memory();
    let read = || ToolMetadata::Read { project: &project, path };
    m.record_turn_tool(id, 1, true, read()).unwrap();
    m.record_turn_tool(id, 2, true, read()).unwrap();
    let failed = Path::new("failed.rs");
    fs::write(project.join(failed), "synthetic").unwrap();
    m.record_turn_tool(id, 3, false, ToolMetadata::Read { project: &project, path: failed }).unwrap();
    let long = "á ".repeat(5000);
    let diff = format!("+{}", "ñ ".repeat(2500));
    let handoff = Handoff::build(brief(&long), &m, id, &project, Some((path, &diff))).unwrap();
    let md = handoff.markdown();
    for name in ["objective", "context", "constraints", "format", "plan", "acceptance", "files_read", "partial_diff"] {
        assert!(md.contains(&format!("## {name}\n")), "missing {name}");
    }
    assert_eq!(md.matches("- lib.rs\n").count(), 1);
    assert!(!md.contains("FILE_CONTENT_NOT_METADATA"));
    assert!(!md.contains("failed.rs"));
    // The full brief and the fixed closing section do not count against the Rust evidence limit.
    let (_, evidence) = md.split_at(md.find("## files_read\n\n").unwrap());
    assert!(evidence.len() <= 8192);
    let partial = evidence.split_once("## partial_diff\n\n").unwrap().1.trim_end_matches('\n');
    assert!(partial.len() <= 4096 && partial.contains("[truncado]"));
    assert!(Handoff::build(brief("ok"), &m, id, &project, Some((Path::new(".env"), "secret"))).is_err());
    // Evidence the model writes is never read, so it cannot reach the handoff; the six fields keep their lines.
    let spoofed = HandoffBrief::from_args(&serde_json::json!({"handoff":{"objective":"a","context":"b","constraints":"c","format":"d","plan":"line 1\nline 2","acceptance":"f","files_read":"- spoof.rs","partial_diff":"+spoof"}})).unwrap();
    assert_eq!(spoofed.plan, "line 1\nline 2");
    assert!(!Handoff::build(spoofed, &m, id, &project, None).unwrap().markdown().contains("spoof"));
}

#[test]
fn autonomy_slice_brief_says_what_is_missing_instead_of_one_same_refusal() {
    let missing = |args: serde_json::Value| HandoffBrief::from_args(&args).err().expect("refused");
    let why = missing(serde_json::json!({"task":"Fix it","handoff":{"context":"b","format":"d"}}));
    assert!(why.starts_with("al handoff le falta constraints, plan, acceptance: "), "the task is the objective: {why}");
    // A field written empty is accepted as before; only one that was never written is missing.
    let empty = HandoffBrief::from_args(&serde_json::json!({"handoff":{"objective":"a","context":"","constraints":"","format":"","plan":"","acceptance":""}})).unwrap();
    assert_eq!((empty.objective.as_str(), empty.constraints.as_str(), empty.acceptance.as_str()), ("a", "", ""));
    assert!(why.contains(r#""handoff":{"objective":"…","context":"…","constraints":"…","format":"…","plan":"…","acceptance":"…"}"#) && why.ends_with("no se lanzó nada"), "{why}");
    assert!(missing(serde_json::json!({"task":"Fix it","handoff":"just prose"})).starts_with("al handoff le falta context, constraints, format, plan, acceptance: "));
    assert!(missing(serde_json::json!({})).starts_with("al handoff le falta objective, context, "));
    // A list or a nested object is its lines; a number is its digits.
    let read = HandoffBrief::from_args(&serde_json::json!({"handoff":{"objective":"a","context":7,"constraints":["c1"," c2 ",""],"format":"d","plan":{"first":"x","then":["y","z"]},"acceptance":true}})).unwrap();
    assert_eq!((read.context.as_str(), read.constraints.as_str(), read.plan.as_str(), read.acceptance.as_str()), ("7", "c1\nc2", "first: x\nthen: y\nz", "true"));
}

#[test]
fn autonomy_slice_store_refuses_invalid_ids_in_tree_and_overwrites() {
    let root = fixture();
    let project = root.join("repo");
    let base = root.join("agent-radar");
    fs::create_dir_all(&project).unwrap();
    let (m, id) = memory();
    let handoff = Handoff::build(brief("goal"), &m, id, &project, None).unwrap();
    let store = HandoffStore::new(base.clone());
    for invalid in ["../x", "con", "ABC123", "123456.md", ""] {
        assert!(store.write(&project, invalid, &handoff).is_err());
        assert!(!base.exists());
    }
    assert!(HandoffStore::new(project.clone()).write(&project, "abc123", &handoff).is_err());
    assert!(!project.join("aether").exists());
    let path = store.write(&project, "abc123", &handoff).unwrap();
    assert_eq!(path, base.join("aether/handoffs/abc123.md"));
    assert!(store.write(&project, "abc123", &handoff).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), handoff.markdown());
}

#[test]
fn autonomy_slice_store_preserves_every_long_brief_section() {
    let root = fixture();
    let project = root.join("repo");
    fs::create_dir_all(&project).unwrap();
    let names = ["objective", "context", "constraints", "format", "plan", "acceptance"];
    let body = "Descripción de la cola de peticiones encadenadas. 🧵\n\tSiguiente paso.\n".repeat(160);
    assert!(body.len() > 8192);
    let tail = "Esta es la última frase y debe llegar íntegra.";
    let [objective, context, constraints, format, plan, acceptance] = names.map(|name| {
        format!("Campo {name}\n{body}Detalle\r\u{0000} final. password=synthetic-value\n{tail}")
    });
    let brief = HandoffBrief { objective, context, constraints, format, plan, acceptance };
    let handoff = Handoff::build_unrecorded(brief, &project, None).unwrap();
    let store = HandoffStore::new(root.join("agent-radar"));
    let path = store.write(&project, "abc123", &handoff).unwrap();
    let saved = fs::read_to_string(path).unwrap();
    let mut sections = saved.strip_prefix("# AETHER handoff\n\n").unwrap();
    for name in names {
        let heading = format!("## {name}\n\n");
        let text = sections.strip_prefix(heading.as_str()).unwrap();
        let (section, _) = text.split_once("\n\n## ").unwrap();
        let expected = format!("Campo {name}\n{body}Detalle final. password=[redacted]\n{tail}");
        assert!(section.ends_with(tail), "missing trailing sentence in {name}");
        assert!(section == expected, "unexpected saved content in {name}");
        sections = &text[section.len() + 2..];
    }
    assert!(sections.starts_with("## finish\n\n"));
}

#[test]
fn every_handoff_tells_the_agent_how_to_leave_its_branch_ready_to_integrate() {
    let project = fixture();
    fs::create_dir_all(&project).unwrap();
    let md = Handoff::build_unrecorded(brief("arregla el menú"), &project, None).unwrap().markdown().to_owned();
    // AETHER's own section, after what the model wrote and before the turn's evidence.
    let (before, rest) = md.split_once("## finish\n\n").expect("the finish section");
    assert!(before.contains("## acceptance\n") && rest.contains("## files_read\n"), "{md}");
    let finish = rest.split_once("\n\n## ").unwrap().0;
    assert_eq!(finish, FINISH);
    for part in ["Haz commit de todo tu trabajo en esta rama", "Conventional Commits", "Ejecuta la verificación del proyecto y déjala en verde",
        "`.aether/project.json`", "No integres la rama ni publiques nada", "RAMA LISTA PARA INTEGRAR: sí", "SIN CAMBIOS",
        "nunca cierres con `RAMA LISTA PARA INTEGRAR: sí`", "nombrando los tests fallidos exactos"] {
        assert!(finish.contains(part), "{part} missing from: {finish}");
    }
    // A long brief still fits: neither the brief nor the closing words count against the evidence limit.
    assert!(Handoff::build_unrecorded(brief(&"á ".repeat(5000)), &project, None).is_ok());
    // Nothing in it reads as a dangerous instruction to the launch gate.
    assert!(matches!(crate::assistant::policy::danger(&md), crate::assistant::policy::Danger::None), "the handoff must not ask for the danger phrase");
    assert!(matches!(crate::assistant::policy::danger(FINISH_LINE), crate::assistant::policy::Danger::None));
    fs::remove_dir_all(&project).unwrap();
}
