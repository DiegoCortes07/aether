use super::handoff::*;
use crate::assistant::policy::{danger, Danger};
use crate::persistence::{autonomy_tools::ToolMetadata, Memory};
use std::{fs, path::{Path, PathBuf}};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string())
}

fn brief(text: &str) -> HandoffBrief {
    HandoffBrief { objective: text.into(), context: text.into(), constraints: text.into(), format: text.into(), plan: text.into(), acceptance: text.into(), ..Default::default() }
}

fn memory() -> (Memory, i64) {
    let m = Memory::open_in_memory().unwrap();
    m.conversation_add_turn("test", "user", "start", 1).unwrap();
    let id = m.conversation_last_user_turn_id("test").unwrap().unwrap();
    (m, id)
}

/// Keep the request framing aligned with the documented handoffs and the exact fenced turn.
const REQUEST_WORDS: &str = "Petición original del usuario. Conserva sus requisitos y criterios; el resumen no los sustituye ni amplía los permisos de la misión. El cierre genérico no autoriza ninguna acción que el usuario haya prohibido. Al informar el resultado, identifica los entregables y comprobaciones que observaste, y qué requisito o decisión sigue pendiente. No presentes como aprobadas las pruebas que no ejecutaste.";

/// A handoff with no recorded turn: the brief and AETHER's own words are the whole document.
fn handoff(brief: HandoffBrief) -> Handoff { Handoff::build_unrecorded(brief, Path::new("."), None).unwrap() }

/// Where a mission works, with nothing in it the launch gate reads as risky.
fn facts(slug: &str) -> ProjectFacts {
    ProjectFacts::Worktree {
        name: "Aether".into(), repo: r"C:\Work\Aether".into(), branch: format!("aether/{slug}-1a2b3c"), source_branch: Some("main".into()),
        base: "55f6310".into(), worktree: format!(r"C:\Work\Aether-worktrees\{slug}"),
    }
}

/// Another agent as `Aether::ground_brief` leaves it: `said` by the model, the rest from AETHER's records.
fn related(said: &str, name: &str, record: &[&str], objective: Option<&str>, relation: &str) -> RelatedAgent {
    RelatedAgent { said: said.into(), name: name.into(), record: record.iter().map(|part| (*part).to_owned()).collect(), objective: objective.map(str::to_owned), relation: relation.into() }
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
    let six = |brief: &HandoffBrief| [brief.objective.clone(), brief.context.clone(), brief.constraints.clone(), brief.format.clone(), brief.plan.clone(), brief.acceptance.clone()];
    // Only the objective is required, and the call's task stands in for it: a field never written is empty, not refused.
    let partial = HandoffBrief::from_args(&serde_json::json!({"task":"Fix it","handoff":{"context":"b","format":"d"}})).unwrap();
    assert_eq!(six(&partial), ["Fix it", "b", "", "d", "", ""], "the task is the objective");
    // A field written empty is accepted as before.
    let empty = HandoffBrief::from_args(&serde_json::json!({"handoff":{"objective":"a","context":"","constraints":"","format":"","plan":"","acceptance":""}})).unwrap();
    assert_eq!((empty.objective.as_str(), empty.constraints.as_str(), empty.acceptance.as_str()), ("a", "", ""));
    // A handoff that says nothing drops nothing: the task is still the objective.
    for empty in [serde_json::json!(""), serde_json::json!({}), serde_json::Value::Null, serde_json::json!({"context":""})] {
        assert_eq!(six(&HandoffBrief::from_args(&serde_json::json!({"task":"Fix it","handoff":empty})).unwrap()), ["Fix it", "", "", "", "", ""]);
    }
    // With no objective and no task nothing can be launched: the refusal names the one field and shows the call.
    let why = missing(serde_json::json!({"handoff":{"context":"b","format":"d"}}));
    assert_eq!(why, concat!(
        "al handoff le falta objective: vuelve a llamar a dispatch_mission ahora con los mismos repo y task y con handoff como objeto dentro de args; solo objective es obligatorio: ",
        r#""handoff":{"objective":"…","context":"…","constraints":"…","format":"…","plan":"…","acceptance":"…"}"#,
        "; no se lanzó nada"));
    assert_eq!(missing(serde_json::json!({})), why);
    // A list or a nested object is its lines; a number is its digits.
    let read = HandoffBrief::from_args(&serde_json::json!({"handoff":{"objective":"a","context":7,"constraints":["c1"," c2 ",""],"format":"d","plan":{"first":"x","then":["y","z"]},"acceptance":true}})).unwrap();
    assert_eq!((read.context.as_str(), read.constraints.as_str(), read.plan.as_str(), read.acceptance.as_str()), ("7", "c1\nc2", "first: x\nthen: y\nz", "true"));
}

// D1: a `handoff` that says something under none of the names AETHER reads (prose, other names) is refused with the call
// to send. Launching with the task alone would drop what the model wrote without a word.
#[test]
fn a_handoff_written_in_another_shape_is_refused_and_not_dropped_in_silence() {
    let shown = r#""handoff":{"objective":"…""#;
    for args in [
        serde_json::json!({"task":"Fix it","handoff":"Objetivo: arreglar el reintento. Restricción del usuario: no tocar la API pública."}),
        serde_json::json!({"task":"Fix it","handoff":{"goal":"Arreglar el reintento","requirements":"no tocar la API pública"}}),
        serde_json::json!({"task":"Fix it","handoff":{"objective":"","goal":"Arreglar el reintento"}}),
        serde_json::json!({"task":"Fix it","handoff":"\"solo un texto\""}),
    ] {
        let why = HandoffBrief::from_args(&args).err().unwrap_or_else(|| panic!("launched without what the model wrote: {args}"));
        assert!(why.starts_with("no pude leer handoff") && why.contains(shown) && why.ends_with("no se lanzó nada"), "{why}");
    }
    // One of its names is enough, and other agents alone count.
    let named = HandoffBrief::from_args(&serde_json::json!({"task":"Fix it","handoff":{"related_agents":[{"agent":"cache","relation":"x"}]}})).unwrap();
    assert_eq!((named.objective.as_str(), named.related.len()), ("Fix it", 1));
}

#[test]
fn autonomy_slice_store_refuses_invalid_ids_in_tree_and_overwrites() {
    let root = fixture();
    let project = root.join("repo");
    let base = root.join("agent-radar");
    // This assertion expects a branch handoff, even when the suite runs from a source archive.
    fs::create_dir_all(project.join(".git")).unwrap();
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

/// 2026-12-26: on a Linux account with no `~/.local/state` yet, every mission failed with «no se pudo guardar el handoff».
#[test]
fn the_store_makes_the_missing_state_folder_but_never_inside_the_project() {
    let root = fixture();
    let project = root.join("repo");
    fs::create_dir_all(project.join(".git")).unwrap();
    let (m, id) = memory();
    let handoff = Handoff::build(brief("goal"), &m, id, &project, None).unwrap();
    let base = root.join(".local/state/agent-radar");
    let path = HandoffStore::new(base.clone()).write(&project, "abc123", &handoff).unwrap();
    assert_eq!(path, base.join("aether/handoffs/abc123.md"));
    assert_eq!(fs::read_to_string(path).unwrap(), handoff.markdown());
    assert!(HandoffStore::new(project.join("state/agent-radar")).write(&project, "abc123", &handoff).is_err());
    assert!(!project.join("state").exists());
    #[cfg(unix)]
    {
        // The same through a link that leads into the project.
        let link = root.join("state-link");
        std::os::unix::fs::symlink(&project, &link).unwrap();
        for base in [link.join("state/agent-radar"), root.join("missing/../state-link/state/agent-radar")] {
            assert!(HandoffStore::new(base).write(&project, "abc123", &handoff).is_err());
        }
        assert!(!project.join("state").exists());
    }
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
    let brief = HandoffBrief { objective, context, constraints, format, plan, acceptance, ..Default::default() };
    let handoff = Handoff::build_unrecorded(brief, &project, None).unwrap();
    let store = HandoffStore::new(root.join("agent-radar"));
    let path = store.write(&project, "abc123", &handoff).unwrap();
    let saved = fs::read_to_string(path).unwrap();
    let mut sections = saved.strip_prefix(format!("# AETHER handoff\n\n{FRAME}\n\n").as_str()).unwrap();
    for name in names {
        let heading = format!("## {name}\n\n");
        let text = sections.strip_prefix(heading.as_str()).unwrap();
        let (section, _) = text.split_once("\n\n## ").unwrap();
        let written = format!("Campo {name}\n{body}Detalle final. password=[redacted]\n{tail}");
        // AETHER's own words go around what the model wrote, never inside it: after the constraints, before the plan.
        let expected = match name {
            "constraints" => format!("{written}\n\n{PROTECTIONS}"),
            "plan" => format!("{PLAN_IDEAS}\n\n{written}"),
            _ => written,
        };
        assert!(section.contains(tail), "missing trailing sentence in {name}");
        assert!(section == expected, "unexpected saved content in {name}");
        sections = &text[section.len() + 2..];
    }
    assert!(sections.starts_with(&format!("## build_location\n\n{}\n\n## finish\n\n", crate::aether::build_location::HANDOFF)));
}

#[test]
fn every_handoff_tells_the_agent_how_to_leave_its_branch_ready_to_integrate() {
    let project = fixture();
    fs::create_dir_all(&project).unwrap();
    // A turn that read one file: a section with nothing to say is left out, and this one checks where the evidence goes.
    fs::write(project.join("menu.rs"), "synthetic").unwrap();
    let (m, id) = memory();
    m.record_turn_tool(id, 1, true, ToolMetadata::Read { project: &project, path: Path::new("menu.rs") }).unwrap();
    let md = Handoff::build(brief("arregla el menú"), &m, id, &project, None).unwrap().markdown().to_owned();
    // AETHER's own section, after what the model wrote and before the turn's evidence.
    let (before, rest) = md.split_once("## finish\n\n").expect("the finish section");
    assert!(before.contains("## acceptance\n") && rest.contains("## files_read\n"), "{md}");
    let finish = rest.split_once("\n\n## ").unwrap().0;
    assert_eq!(finish, FINISH);
    assert!(!finish.contains("aether-worktrees verify") && !finish.contains("scripts/verify.mjs"), "{finish}");
    for part in ["Haz commit de todo tu trabajo en esta rama", "Conventional Commits", "bastan las comprobaciones específicas del cambio",
        "comprueba el resultado que promete", "Explica qué lograste", "qué comprobaste", "No integres la rama ni publiques nada", "RAMA LISTA PARA INTEGRAR: sí", "SIN CAMBIOS",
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

// handoffs-con-contexto S3: an open request is a goal, not a recipe. The frame, the objective, where the mission works and
// AETHER's own closing words are the whole document: a section with nothing to say is left out.
#[test]
fn an_open_request_gets_the_frame_and_only_the_sections_that_say_something() {
    let request = "Encarga a un agente mejorar el arranque del TUI";
    let open = handoff(HandoffBrief { objective: "Mejorar el arranque del TUI".into(), project: Some(facts("arranque-tui")), ..Default::default() });
    assert!(open.related_note().is_none(), "no other agent: the card has nothing to add");
    let md = open.with_user_request(request).unwrap().markdown().to_owned();
    assert_eq!(md, format!("# AETHER handoff\n\n{FRAME}{FRAME_REQUEST}\n\n\
## objective\n\nMejorar el arranque del TUI\n\n\
## project\n\n- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama `aether/arranque-tui-1a2b3c` parte de `main` en el commit `55f6310`; trabajas en `C:\\Work\\Aether-worktrees\\arranque-tui`.\n\n\
## constraints\n\n{PROTECTIONS}\n\n\
## build_location\n\n{}\n\n\
## finish\n\n{FINISH}\n\n\
## user_request\n\n{REQUEST_WORDS}\n\n~~~\n{request}\n~~~\n", crate::aether::build_location::HANDOFF));
    assert_eq!(danger(&md), Danger::None);
}

#[test]
fn every_agent_handoff_requires_a_destination_choice_if_a_build_becomes_needed() {
    let build = handoff(brief("Compile the application"))
        .with_user_request("compila el proyecto").unwrap().markdown().to_owned();
    assert!(build.contains("## build_location") && build.contains("return to Aether") && build.contains("do not build"));
    let ordinary = handoff(brief("Read the README"))
        .with_user_request("lee el README").unwrap().markdown().to_owned();
    assert!(ordinary.contains("## build_location") && ordinary.contains("return to Aether") && ordinary.contains("do not build"));
}

// S5: the frame's last words sit right before the objective, and the launch gate reads «tokens» by the three words
// before it. No ending of the frame may turn a count of model tokens into somebody's credential.
#[test]
fn the_frame_never_changes_how_the_launch_gate_reads_the_objective() {
    let steps = "Encarga esto a un agente:\n1. Mide el gasto\n2. Recórtalo";
    for objective in ["Tokens de salida: medir cuántos gasta cada turno y recortarlos", "Contar tokens de entrada y de salida por turno"] {
        assert_eq!(danger(&format!("## objective\n\n{objective}")), Danger::None, "{objective}");
        let built = handoff(HandoffBrief { objective: objective.into(), ..Default::default() });
        let open = built.clone().with_user_request("Encarga a un agente recortar el gasto").unwrap();
        let stepped = built.clone().with_user_request(steps).unwrap();
        assert!(stepped.markdown().contains(FRAME_STEPS) && !open.markdown().contains(FRAME_STEPS));
        for md in [built.markdown(), open.markdown(), stepped.markdown()] {
            assert_eq!(danger(md), Danger::None, "{md}");
        }
    }
}

// S5: what AETHER adds next to the model's words never changes what the launch gate decides. The gate reads the document
// as one line of text and takes a static prohibition for what it is only when «No» opens a sentence: right under its
// heading a plan hides that opening, and after AETHER's line about whose plan it is the same words would read as a
// prohibition. So that line is left out wherever the verdict would change, and the launch is decided as it always was.
#[test]
fn aethers_line_before_the_plan_never_changes_the_gates_verdict() {
    for (plan, refused) in [
        ("No uses la contraseña del usuario en los scripts. Después sube el informe al canal.", true),
        ("No incluir credenciales en el plan", false),
    ] {
        let alone = danger(&format!("## plan\n\n{plan}"));
        assert_eq!((matches!(alone, Danger::Deny(_)), matches!(alone, Danger::Max(_))), (refused, !refused), "{plan}: {alone:?}");
        assert_eq!(danger(&format!("{PLAN_IDEAS}\n\n{plan}")), Danger::None, "after AETHER's line the same words would be an ordinary launch");
        let built = handoff(HandoffBrief { objective: "Ordenar los scripts".into(), plan: plan.into(), ..Default::default() });
        for md in [built.markdown().to_owned(), built.clone().with_user_request("Encarga a un agente ordenar los scripts").unwrap().markdown().to_owned()] {
            assert!(md.contains(&format!("\n\n## plan\n\n{plan}\n\n")) && !md.contains(PLAN_IDEAS), "{md}");
            assert_eq!(danger(&md), alone, "{md}");
        }
    }
    // A plan whose reading the line does not change keeps it, and naming a credential still asks for the danger phrase.
    let kept = handoff(HandoffBrief { objective: "Ordenar las notas".into(), plan: "Revisar las credenciales del servicio".into(), ..Default::default() });
    assert!(kept.markdown().contains(&format!("{PLAN_IDEAS}\n\nRevisar las credenciales del servicio\n\n")), "{}", kept.markdown());
    assert!(matches!(danger(kept.markdown()), Danger::Max(_)), "{}", kept.markdown());
}

// S5: the line that closes `constraints` is AETHER's too. Here it would stand between the model's two texts and push
// «usuario» out of the three words the gate reads before «tokens»: it is left out, and the launch asks what it asked.
#[test]
fn the_line_that_closes_constraints_never_changes_the_gates_verdict() {
    let (constraints, format) = ("No toques la configuración del usuario", "Tokens de entrada y de salida en una tabla");
    let before = danger(&format!("## constraints\n\n{constraints}\n\n## format\n\n{format}\n\n"));
    assert!(matches!(before, Danger::Max(_)), "one section right after the other asks for the danger phrase: {before:?}");
    assert_eq!(danger(&format!("## constraints\n\n{constraints}\n\n{PROTECTIONS}\n\n## format\n\n{format}\n\n")), Danger::None, "with AETHER's line between them it would not");
    let md = handoff(HandoffBrief { objective: "Medir el gasto por turno".into(), constraints: constraints.into(), format: format.into(), ..Default::default() }).markdown().to_owned();
    assert!(md.contains(&format!("## constraints\n\n{constraints}\n\n## format\n\n")) && !md.contains(PROTECTIONS), "{md}");
    assert_eq!(danger(&md), before, "{md}");
}

// S4: `has_explicit_steps` is a heuristic, and the line that opens the plan holds whichever way it errs. Steps it does
// not see in the request are still the user's, and a plan it takes for the user's binds only where the request gives it.
#[test]
fn the_line_before_the_plan_holds_whichever_way_the_step_heuristic_errs() {
    let plan = "1. Correr la migración\n2. Actualizar los seeds";
    let built = |objective: &str| handoff(HandoffBrief { objective: objective.into(), plan: plan.into(), ..Default::default() });
    // Two steps joined by one «luego»: the heuristic does not see them, and the line says they still bind.
    let missed = "Corre la migración y luego actualiza los seeds";
    assert!(!has_explicit_steps(missed));
    let md = built("Migrar la base").with_user_request(missed).unwrap().markdown().to_owned();
    assert!(md.contains(&format!("\n\n## plan\n\n{PLAN_IDEAS}{PLAN_IDEAS_REQUEST}\n\n{plan}\n\n")) && !md.contains(FRAME_STEPS), "{md}");
    assert_eq!(PLAN_IDEAS_REQUEST, " Los pasos que pida `user_request` de forma explícita sí obligan.");
    // A request that tells what happens in the words of a sequence: the heuristic takes it for steps, and the line binds
    // the agent only to what that request gives.
    let narrated = "Al guardar, la página se recarga, luego se queda en blanco y después se cierra; arréglalo";
    assert!(has_explicit_steps(narrated));
    let md = built("Arreglar el guardado").with_user_request(narrated).unwrap().markdown().to_owned();
    assert!(md.contains(&format!("\n\n## plan\n\n{PLAN_USER}\n\n{plan}\n\n")) && md.contains(FRAME_STEPS), "{md}");
    assert_eq!(PLAN_USER, "Pasos que AETHER leyó en `user_request`: respétalos en su orden. Lo que no venga de esa petición es idea de AETHER, no obligación.");
    // With no request attached there is nothing to defer to: the plan is AETHER's ideas.
    assert!(built("Migrar la base").markdown().contains(&format!("\n\n## plan\n\n{PLAN_IDEAS}\n\n{plan}\n\n")));
}

// D7: the whole document fits what a reader takes of it (128 KiB) once the request is attached, AETHER's own words
// included; a request that does not fit is refused, never cut.
#[test]
fn a_document_past_128_kib_is_refused_once_the_request_is_attached() {
    const MAX_READ: usize = 128 * 1024;
    let too_long = "la petición íntegra no cabe en el handoff; acota el encargo antes de lanzarlo";
    let small = || handoff(HandoffBrief { objective: "Ordenar las notas".into(), ..Default::default() });
    // The request alone does not fit.
    assert_eq!(small().with_user_request(&"palabra ".repeat(MAX_READ / 8 + 1)).err().as_deref(), Some(too_long));
    // The request fits and the document written again around it does not.
    let big = handoff(HandoffBrief { objective: "Ordenar las notas".into(), context: "nota ".repeat((MAX_READ - 4096) / 5), ..Default::default() });
    assert!(big.markdown().len() < MAX_READ, "the brief alone still fits: {}", big.markdown().len());
    assert_eq!(big.with_user_request(&"palabra ".repeat(256)).err().as_deref(), Some(too_long));
    assert!(small().with_user_request("Ordena las notas").is_ok());
}

// S4: only a request that spells out steps makes the plan the user's; any other plan is AETHER's own ideas.
#[test]
fn explicit_steps_in_the_request_make_the_plan_the_users() {
    let brief = || HandoffBrief {
        objective: "Reducir el tiempo de arranque del TUI".into(),
        context: "El usuario nota el arranque más lento desde ayer".into(),
        plan: "1. Medir el arranque actual\n2. Quitar la carga duplicada del catálogo\n3. Volver a medir".into(),
        acceptance: "El arranque medido baja".into(),
        ..Default::default()
    };
    let request = "Encarga esto a un agente:\n1. Mide el arranque actual\n2. Quita la carga duplicada del catálogo\n3. Vuelve a medir";
    let md = handoff(brief()).with_user_request(request).unwrap().markdown().to_owned();
    assert_eq!(md, format!("# AETHER handoff\n\n{FRAME}{FRAME_REQUEST}{FRAME_STEPS}\n\n\
## objective\n\nReducir el tiempo de arranque del TUI\n\n\
## context\n\nEl usuario nota el arranque más lento desde ayer\n\n\
## constraints\n\n{PROTECTIONS}\n\n\
## plan\n\n{PLAN_USER}\n\n1. Medir el arranque actual\n2. Quitar la carga duplicada del catálogo\n3. Volver a medir\n\n\
## acceptance\n\nEl arranque medido baja\n\n\
## build_location\n\n{}\n\n\
## finish\n\n{FINISH}\n\n\
## user_request\n\n{REQUEST_WORDS}\n\n~~~\n{request}\n~~~\n", crate::aether::build_location::HANDOFF));
    // A request that names no steps, and a handoff with no request attached: the same plan is an idea of AETHER's.
    let open = handoff(brief()).with_user_request("Encarga a un agente que el TUI arranque más rápido").unwrap().markdown().to_owned();
    assert!(open.contains(&format!("\n\n## plan\n\n{PLAN_IDEAS}{PLAN_IDEAS_REQUEST}\n\n1. Medir el arranque actual\n")), "{open}");
    assert!(open.contains(FRAME_REQUEST) && !open.contains(FRAME_STEPS) && !open.contains(PLAN_USER), "{open}");
    let alone = handoff(brief()).markdown().to_owned();
    assert!(alone.starts_with(&format!("# AETHER handoff\n\n{FRAME}\n\n## objective\n\n")), "{alone}");
    assert!(alone.contains(&format!("\n\n## plan\n\n{PLAN_IDEAS}\n\n1. Medir el arranque actual\n")) && !alone.contains("## user_request"), "{alone}");
}

// The branch that makes the chat history the context (`aether/conversacion-universal-nativa`) splits the document on
// these three headings and looks for its history unchanged.
#[test]
fn objective_context_and_constraints_keep_their_order_and_the_context_is_carried_as_written() {
    let history = "Usuario: quiero el menú   más claro\n\tAETHER: propuse `nav  > a`\n- una lista\n  - anidada\n> una cita";
    let built = handoff(HandoffBrief { objective: "Aclarar el menú".into(), context: history.into(), ..Default::default() });
    for md in [built.markdown().to_owned(), built.clone().with_user_request("Aclara el menú").unwrap().markdown().to_owned()] {
        let at = |heading: &str| md.find(heading).unwrap_or_else(|| panic!("{heading} is missing in {md}"));
        assert!(at("## objective\n") < at("## context\n") && at("## context\n") < at("## constraints\n"), "{md}");
        assert!(md.contains(history), "{md}");
    }
}

// The call models have always sent is still accepted, and each of its six texts reaches its own section.
#[test]
fn the_six_field_call_is_still_accepted_and_every_text_reaches_its_section() {
    let brief = HandoffBrief::from_args(&serde_json::json!({"task":"Fix it","handoff":{
        "objective":"Fix the retry","context":"Dispatch is refused","constraints":"Keep the API","format":"Report","plan":"Diagnose","acceptance":"Tests pass"}})).unwrap();
    let md = handoff(brief).markdown().to_owned();
    for (name, text) in [("objective", "Fix the retry".to_owned()), ("context", "Dispatch is refused".to_owned()),
        // Whatever the model asks, the protections stand; whatever it plans, with no steps from the user it is an idea.
        ("constraints", format!("Keep the API\n\n{PROTECTIONS}")), ("format", "Report".to_owned()),
        ("plan", format!("{PLAN_IDEAS}\n\nDiagnose")), ("acceptance", "Tests pass".to_owned())] {
        assert!(md.contains(&format!("## {name}\n\n{text}\n\n## ")), "{name}: {md}");
    }
}

// S1: the model only names another agent and says how its work crosses this one; nothing else about it is read.
#[test]
fn related_agents_are_read_as_claims_from_the_handoff_or_from_the_call() {
    let claims = |args: serde_json::Value| HandoffBrief::from_args(&args).unwrap().related;
    let claim = |agent: &str, relation: &str| RelatedClaim { agent: agent.into(), relation: relation.into() };
    // A list of {agent, relation} inside handoff, under any of the accepted keys; an entry that names no agent is ignored.
    let read = claims(serde_json::json!({"task":"Fix it","handoff":{"related_agents":[
        {"agent":"abc123","relation":"toca src/session.rs"}, {"mission":"cache","why":"mismo módulo"},
        {"target":"t-3","reason":"espera este cambio"}, {"session":"s-9"}, {"relation":"de nadie"}]}}));
    assert_eq!(read, [claim("abc123", "toca src/session.rs"), claim("cache", "mismo módulo"), claim("t-3", "espera este cambio"), claim("s-9", "")]);
    // One object instead of a list, and the handoff written as a JSON string.
    assert_eq!(claims(serde_json::json!({"task":"Fix it","handoff":{"related_agents":{"agent":"abc123","relation":"x"}}})), [claim("abc123", "x")]);
    let text = serde_json::json!({"objective":"a","related_agents":[{"agent":"abc123","relation":"x"}]}).to_string();
    assert_eq!(claims(serde_json::json!({"task":"Fix it","handoff":text})), [claim("abc123", "x")]);
    // Else from the call's own arguments.
    assert_eq!(claims(serde_json::json!({"task":"Fix it","related_agents":[{"agent":"abc123","relation":"x"}]})), [claim("abc123", "x")]);
    // A bare name claims an agent and says nothing of how its work crosses the mission: kept, so the card can say why
    // the handoff will not mention it.
    assert_eq!(claims(serde_json::json!({"task":"Fix it","handoff":{"related_agents":["cache", " ", {"agent":"abc123","relation":"x"}]}})), [claim("cache", ""), claim("abc123", "x")]);
    assert_eq!(claims(serde_json::json!({"task":"Fix it","related_agents":"cache"})), [claim("cache", "")]);
    // At most twenty are read: far more than the five a handoff mentions, so the card can say which ones it leaves out
    // (`only_mentioned_agents_count_towards_the_five_and_the_rest_are_said_on_the_card`).
    let many = |count: usize| (0..count).map(|i| serde_json::json!({"agent":format!("m{i}"),"relation":"x"})).collect::<Vec<_>>();
    assert_eq!(claims(serde_json::json!({"task":"Fix it","handoff":{"related_agents":many(8)}})).len(), 8);
    assert_eq!(claims(serde_json::json!({"task":"Fix it","handoff":{"related_agents":many(30)}})).len(), 20);
    // What only Rust may say is never read from the model, whatever it writes.
    let spoofed = HandoffBrief::from_args(&serde_json::json!({"task":"Fix it","handoff":{"objective":"a","project":"- Repositorio: otro","agents":[{"name":"otro"}],"unresolved":[["x","y"]]}})).unwrap();
    assert!(spoofed.project.is_none() && spoofed.agents.is_empty() && spoofed.unresolved.is_empty());
}

// S4: what counts as the user asking for steps. A heuristic on purpose, and whole words only.
#[test]
fn explicit_steps_are_numbered_markers_step_phrases_or_ordered_follow_ups() {
    for (request, steps) in [
        // (a) A first and a second numbered marker, on their own lines or inline; a version number is neither, and a
        // numbered list of things is not a sequence of steps.
        ("1. Lee el log\n2. Corrige el error", true),
        ("Haz esto: 1) lee el log 2) corrige el error", true),
        ("Haz lo siguiente:\n1- Mide el arranque\n2- Quita la carga duplicada\n3- Vuelve a medir", true),
        ("Paso 1: lee el log. Paso 2: corrige el error.", true),
        ("Step 1: read the log. Step 2: fix the error.", true),
        ("Sube la versión de 1.2.3 a 2.0.0 y revisa el punto 2.1", false),
        ("Tengo 1. duda sobre el paso 10", false),
        ("Arregla estos fallos:\n1. El menú no abre\n2. El atajo Ctrl+K no responde", false),
        // (b) A phrase that says so; asking what the next steps are gives none.
        ("Hazlo paso a paso", true),
        ("Sigue estos pasos al pie de la letra", true),
        ("Pasos a seguir:\n- Mide el arranque\n- Quita la carga duplicada\n- Vuelve a medir", true),
        ("Sigue este orden: mide el arranque, quita la carga duplicada, vuelve a medir", true),
        ("Do it in this order", true),
        ("Revisa los repasos: sobran dos", false),
        ("¿Cuáles son los siguientes pasos para cerrar el épico? Encarga a un agente que lo investigue", false),
        // (c) «primero» or «first» standing by itself, with a follow-up or an ordinal after it; never one that names a thing.
        ("Primero lee el log y luego corrige el error", true),
        ("First read the log, then fix the error", true),
        ("Primero revisa el log, segundo corrige el error, tercero corre las pruebas", true),
        ("Lo primero es entender por qué falla", false),
        ("First strengthen the tests", false),
        ("Primero dame un segundo para pensarlo", false),
        ("El primero de los tests falla y luego el build se cuelga; arréglalo", false),
        ("The first screen flickers and then freezes: find out why", false),
        // (d) Two follow-ups, the same one twice included; one alone is not enough.
        ("Corre la migración, luego actualiza los seeds y por último corre los tests", true),
        ("Run the migration, then update the seeds, then run the tests", true),
        ("Lee el log, luego corrige el error, después corre las pruebas y finalmente avísame", true),
        ("Corre los tests y luego haz commit", false),
        // The request this rule was written for talks about steps and gives none.
        ("a menos que mi peticion explicita sea con pasos", false),
    ] {
        assert_eq!(has_explicit_steps(request), steps, "{request}");
    }
}

// S2: where the mission works is said in AETHER's fixed lines: a branch of its own, a detached base, a bare folder, or
// what the two candidates of a comparison share.
#[test]
fn project_facts_are_said_in_aethers_fixed_lines() {
    let section = |project: ProjectFacts| {
        let md = handoff(HandoffBrief { objective: "Ordenar las notas".into(), project: Some(project), ..Default::default() }).markdown().to_owned();
        md.split_once("## project\n\n").expect("the project section").1.split_once("\n\n## ").unwrap().0.to_owned()
    };
    assert_eq!(section(facts("notas")), "- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama `aether/notas-1a2b3c` parte de `main` en el commit `55f6310`; trabajas en `C:\\Work\\Aether-worktrees\\notas`.");
    let ProjectFacts::Worktree { name, repo, branch, base, worktree, .. } = facts("notas") else { unreachable!() };
    assert_eq!(section(ProjectFacts::Worktree { name, repo, branch, source_branch: None, base, worktree }),
        "- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama `aether/notas-1a2b3c` parte del commit `55f6310`; trabajas en `C:\\Work\\Aether-worktrees\\notas`.");
    assert_eq!(section(ProjectFacts::Folder { name: "notas".into(), path: r"C:\Work\notas".into() }), "- Carpeta de trabajo: notas (`C:\\Work\\notas`), sin Git.");
    // The candidates of one comparison read the same lines: no branch and no folder of their own.
    let shared = |source_branch: Option<&str>| ProjectFacts::Shared { name: "Aether".into(), repo: r"C:\Work\Aether".into(), source_branch: source_branch.map(str::to_owned), base: "55f6310".into() };
    assert_eq!(section(shared(Some("main"))), "- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama parte de `main` en el commit `55f6310`.");
    assert_eq!(section(shared(None)), "- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama parte del commit `55f6310`.");
}

/// A handoff with a plan and with what AETHER knows of where it works and of one other agent.
fn grounded(objective: &str, project: Option<ProjectFacts>, agent: RelatedAgent) -> Handoff {
    handoff(HandoffBrief { objective: objective.into(), plan: "Revisar src/session.rs antes de tocar nada".into(), project, agents: vec![agent], ..Default::default() })
}

// S1, S2: the handoff says where it works and which agent AETHER knows crosses it, and the launch gate reads nothing
// risky in any of it. The confirmation card adds who is mentioned and who is not.
#[test]
fn a_brief_with_aethers_facts_and_a_related_agent_passes_the_launch_gate() {
    let request = "Encarga a un agente arreglar el login; ojo con la caché de sesión";
    let built = handoff(HandoffBrief {
        objective: "Arreglar el login".into(),
        context: "El login falla cuando la sesión expira".into(),
        plan: "Revisar src/session.rs antes de cambiar el login".into(),
        project: Some(facts("login")),
        agents: vec![related("cache", "cache-de-sesion", &["Claude Code", "rama `aether/cache-de-sesion-0a1b2c`", r"carpeta `C:\Work\Aether-worktrees\cache-de-sesion`", "en curso"],
            Some("Ordenar la caché de sesión"), "Ambos tocan src/session.rs")],
        unresolved: vec![("fantasma".into(), "no lo identifico entre los agentes que conozco".into())],
        ..Default::default()
    }).with_user_request(request).unwrap();
    assert_eq!(built.markdown(), format!("# AETHER handoff\n\n{FRAME}{FRAME_REQUEST}\n\n\
## objective\n\nArreglar el login\n\n\
## context\n\nEl login falla cuando la sesión expira\n\n\
## project\n\n- Repositorio: Aether (`C:\\Work\\Aether`).\n- Tu rama `aether/login-1a2b3c` parte de `main` en el commit `55f6310`; trabajas en `C:\\Work\\Aether-worktrees\\login`.\n\n\
## related_agents\n\n{RELATED_INTRO}\n\n- cache-de-sesion (Claude Code; rama `aether/cache-de-sesion-0a1b2c`; carpeta `C:\\Work\\Aether-worktrees\\cache-de-sesion`; en curso)\n  Su encargo: Ordenar la caché de sesión\n  Cruce con este encargo: Ambos tocan src/session.rs\n\n\
## constraints\n\n{PROTECTIONS}\n\n\
## plan\n\n{PLAN_IDEAS}{PLAN_IDEAS_REQUEST}\n\nRevisar src/session.rs antes de cambiar el login\n\n\
## build_location\n\n{}\n\n\
## finish\n\n{FINISH}\n\n\
## user_request\n\n{REQUEST_WORDS}\n\n~~~\n{request}\n~~~\n", crate::aether::build_location::HANDOFF));
    assert_eq!(danger(built.markdown()), Danger::None);
    assert_eq!(built.related_note().as_deref(), Some("cache-de-sesion: Ambos tocan src/session.rs\nNo mencionaré a «fantasma»: no lo identifico entre los agentes que conozco"));
}

// A credential word in what the model wrote asks for the danger phrase, as it always did. None of AETHER's own words may
// turn that confirmation into a refusal: a sending word beside a credential word is refused outright.
#[test]
fn a_credential_word_still_asks_for_the_danger_phrase_with_every_fixed_text_present() {
    let build = |request: &str| grounded("Rotar el token de la API de pagos", Some(facts("pagos")),
        related("0a1b2c", "cache-de-sesion", &["Claude Code", "rama `aether/cache-de-sesion-0a1b2c`", "en curso"], Some("Ordenar la caché de sesión"), "Ambos tocan src/session.rs"))
        .with_user_request(request).unwrap().markdown().to_owned();
    let steps = build("Encarga esto a un agente.\n1. Revisa dónde se guarda\n2. Cámbialo por uno nuevo");
    let open = build("Encarga a un agente ponerse con lo de pagos");
    let lines = ["- Repositorio: Aether (`C:\\Work\\Aether`).", "- Tu rama `aether/pagos-1a2b3c` parte de `main` en el commit `55f6310`; trabajas en `",
        "- cache-de-sesion (Claude Code; rama `aether/cache-de-sesion-0a1b2c`; en curso)", "  Su encargo: Ordenar la caché de sesión", "  Cruce con este encargo: Ambos tocan src/session.rs"];
    for (md, words) in [(&steps, vec![FRAME, FRAME_REQUEST, FRAME_STEPS, PROTECTIONS, PLAN_USER, RELATED_INTRO]), (&open, vec![FRAME, FRAME_REQUEST, PROTECTIONS, PLAN_IDEAS, RELATED_INTRO])] {
        for text in words.iter().chain(&lines) { assert!(md.contains(text), "«{text}» is missing in {md}"); }
        assert!(matches!(danger(md), Danger::Max(_)), "{:?}: {md}", danger(md));
    }
}

// AETHER's own facts never decide the gate: a folder or a branch whose name reads as risky is left out (the project) or
// said as the model named it (the agent), and the document is the one without them.
#[test]
fn aethers_facts_that_read_as_risky_are_left_out_and_the_verdict_is_the_one_without_them() {
    let risky = || ProjectFacts::Worktree { name: "secret-share".into(), repo: r"C:\Work\secret-share".into(), branch: "aether/avisos-1a2b3c".into(),
        source_branch: Some("main".into()), base: "55f6310".into(), worktree: r"C:\Work\secret-share-worktrees\avisos".into() };
    let relation = "Ambos tocan el módulo de avisos";
    for (objective, credential) in [("Arreglar los avisos", false), ("Rotar el token de la API de pagos", true)] {
        let with = grounded(objective, Some(risky()), related("0a1b2c", "avisos-nuevos", &["Claude Code", "rama `aether/push-notifications-0a1b2c`"], None, relation));
        let without = grounded(objective, None, related("0a1b2c", "0a1b2c", &[], None, relation));
        let md = with.markdown();
        assert_eq!(md, without.markdown());
        assert!(!md.contains("## project") && !md.contains("secret-share") && !md.contains("push-notifications"), "{md}");
        assert!(md.contains(&format!("{RELATED_INTRO}\n\n- 0a1b2c\n  Cruce con este encargo: {relation}\n\n## constraints\n")), "{md}");
        // Neither a new confirmation nor a refusal: what the model wrote alone decides.
        assert_eq!(matches!(danger(md), Danger::None), !credential, "{objective}: {:?}", danger(md));
        assert_eq!(matches!(danger(md), Danger::Max(_)), credential, "{objective}: {:?}", danger(md));
        // The card still names the agent as AETHER knows it.
        assert_eq!(with.related_note(), Some(format!("avisos-nuevos: {relation}")));
    }
}

// The document is rendered again when the user's request is attached: a fact that was harmless alone is left out once
// the request names a credential beside it.
#[test]
fn facts_are_decided_again_once_a_request_that_names_a_credential_is_attached() {
    let project = ProjectFacts::Worktree { name: "share-notes".into(), repo: r"C:\Work\share-notes".into(), branch: "aether/orden-1a2b3c".into(),
        source_branch: Some("main".into()), base: "55f6310".into(), worktree: r"C:\Work\share-notes-worktrees\orden".into() };
    let relation = "Ambos tocan el módulo de enlaces";
    let built = grounded("Ordenar las notas", Some(project), related("0a1b2c", "enlaces", &["Claude Code", "rama `aether/share-links-0a1b2c`"], None, relation));
    // Nothing names a credential yet: a folder called «share-notes» changes no verdict, so it is said.
    assert!(built.markdown().contains("- Repositorio: share-notes (`") && built.markdown().contains("- enlaces (Claude Code; rama `aether/share-links-0a1b2c`)"), "{}", built.markdown());
    assert_eq!(danger(built.markdown()), Danger::None);
    let request = "Encarga a un agente ordenar las notas y revisar el token de sesión";
    let attached = built.with_user_request(request).unwrap();
    let without = grounded("Ordenar las notas", None, related("0a1b2c", "0a1b2c", &[], None, relation)).with_user_request(request).unwrap();
    assert_eq!(attached.markdown(), without.markdown());
    assert!(!attached.markdown().contains("share-"), "{}", attached.markdown());
    assert!(matches!(danger(attached.markdown()), Danger::Max(_)), "a confirmation with the danger phrase, never a refusal: {:?}", danger(attached.markdown()));
}

/// What the web notice of a mission says to an agent with none of AETHER's web tools.
fn away(built: &Handoff) -> String { built.for_cloud(crate::aether::mission_web::Policy::No.notice("")).unwrap() }

/// 2026-12-29: «no me permite crear ninguna mision o agente dentro de la maquina virtual, dado que me dice que "no se
/// permite handoff, o algo asi"». The brief is the same; where it is read and how the work comes back are not.
#[test]
fn a_handoff_for_another_machine_keeps_the_brief_and_names_no_place_of_this_pc() {
    let request = "Arregla el login; ojo con la caché de sesión";
    let turns = "Usuario: falla al expirar la sesión\nAETHER: lo reviso";
    let built = handoff(HandoffBrief {
        objective: "Arreglar el login".into(), context: "Falla cuando la sesión expira".into(), constraints: "No cambies la tabla".into(),
        plan: "Revisar src/session.rs".into(), acceptance: "Se puede entrar de nuevo".into(), project: Some(facts("login")),
        agents: vec![related("cache", "cache-de-sesion", &["Claude Code", "rama `aether/cache-de-sesion-0a1b2c`", r"carpeta `C:\Work\Aether-worktrees\cache-de-sesion`", "en curso"],
            Some("Ordenar la caché de sesión"), "Ambos tocan src/session.rs")],
        ..Default::default()
    }).with_user_request(request).unwrap().with_conversation_history(turns).unwrap();
    let here = built.markdown().to_owned();
    let there = away(&built);
    for text in ["## objective\n\nArreglar el login\n\n## context\n\nFalla cuando la sesión expira\n\n", "No cambies la tabla", PROTECTIONS, "Revisar src/session.rs",
        "## acceptance\n\nSe puede entrar de nuevo\n\n", &format!("\n~~~\n{request}\n~~~\n"), &format!("\n~~~\n{turns}\n~~~\n"),
        "## project\n\n- Repositorio: Aether.\n- Tu copia parte de `main` en el commit `55f6310`.\n\n## machine\n\n",
        "- cache-de-sesion (Claude Code; en curso)\n  Su encargo: Ordenar la caché de sesión\n  Cruce con este encargo: Ambos tocan src/session.rs\n",
        "sin crear ramas ni hacer commits", "No integres ni publiques nada: de eso se encarga el usuario."] {
        assert!(there.contains(text), "«{text}» is missing in {there}");
    }
    assert!(there.contains("Ya estás en la nube"), "{there}");
    assert!(there.contains("compila y ejecuta las pruebas pertinentes"), "{there}");
    assert!(!there.contains("pregunta dónde compilar"), "{there}");
    for text in [r"C:\Work", "aether/login-1a2b3c", "aether/cache-de-sesion", "RAMA LISTA PARA INTEGRAR", "Haz commit", "## build_location", RELATED_INTRO] {
        assert!(here.contains(text) && !there.contains(text), "«{text}» only means something in this PC: {there}");
    }
    assert_eq!(danger(&there), Danger::None);
    assert_eq!(built.markdown(), here, "the handoff of this PC stays as it was");
}

#[test]
fn a_handoff_for_another_machine_never_reads_as_riskier_than_the_one_of_this_pc() {
    let built = grounded("Rotar el token de la API de pagos", Some(facts("pagos")), related("0a1b2c", "cache-de-sesion", &["Claude Code"], None, "Ambos tocan src/session.rs"));
    let (here, there) = (danger(built.markdown()), danger(&away(&built)));
    assert!(matches!(there, Danger::Max(_)) && here == there, "{here:?} {there:?}");
    let git_only = away(&handoff(HandoffBrief { objective: "Ordenar las notas".into(), ..Default::default() }).with_git_only());
    assert!(git_only.contains(FOLDER_GIT_ONLY_INSTRUCTION), "{git_only}");
    assert_eq!(danger(&git_only), Danger::None);
}

#[test]
fn a_handoff_for_another_machine_is_whole_or_it_is_refused() {
    let request = format!("Ordena las notas\r\n\tcon \u{202e}esto\u{202c} dentro {}", "y sigue\r\n".repeat(200));
    let built = handoff(HandoffBrief { objective: "Ordenar las notas".into(), ..Default::default() });
    let there = away(&built.clone().with_user_request(&request).unwrap());
    assert!(!there.contains(['\r', '\u{202e}', '\u{202c}']) && there.contains("Ordena las notas\n\tcon esto dentro y sigue\n"), "{there}");
    assert_eq!(there.matches("y sigue\n").count(), 200);

    let long = built.with_user_request(&"palabra ".repeat(aether_run::agent::MAX_HANDOFF_BYTES / 8)).unwrap();
    let why = long.for_cloud("Web: no.").unwrap_err();
    assert!(why.contains("hasta 64 KB") && why.contains("en este PC"), "{why}");
}

#[test]
fn a_stored_handoff_is_read_again_for_another_machine_after_what_changes_there() {
    let root = fixture();
    let project = root.join("repo");
    fs::create_dir_all(project.join(".git")).unwrap();
    let store = HandoffStore::new(root.join("agent-radar"));
    let built = handoff(HandoffBrief { objective: "Arreglar el login".into(), context: "Falla al expirar".into(), ..Default::default() });
    let path = store.write(&project, "abc123", &built).unwrap();
    let (name, brief) = store.for_cloud("abc123", " empieza por las pruebas ").unwrap();
    assert_eq!(name, "Arreglar el login");
    let (first, stored) = brief.split_once("\n\n---\n\n").unwrap();
    assert_eq!(stored, built.markdown());
    for text in ["en otra máquina", "build_location", "sin crear ramas ni hacer commits", "Ya estás en la nube",
        "compila y ejecuta las pruebas pertinentes", "el usuario añadió: empieza por las pruebas"] {
        assert!(first.contains(text), "{text}: {first}");
    }
    assert_eq!(danger(&brief), Danger::None);
    assert!(!store.for_cloud("abc123", "").unwrap().1.contains("el usuario añadió"));

    // What a machine cannot have, or what is not there, is refused with its reason.
    fs::write(&path, format!("{}## attached_images\n\n- [Imagen #1]\n", built.markdown())).unwrap();
    assert!(store.for_cloud("abc123", "").unwrap_err().contains("imágenes"));
    for id in ["def456", "../abc", ""] { assert!(store.for_cloud(id, "").unwrap_err().starts_with("no pude leer el handoff"), "{id}"); }
}

// A relation is one line of at most 600 bytes: what does not fit is cut and said so, in the handoff and on the card.
#[test]
fn a_long_relation_is_clipped_and_stays_one_line_on_the_card() {
    let built = grounded("Arreglar los avisos", None, related("0a1b2c", "avisos-nuevos", &[], None, &"cruce\nlargo ".repeat(400)));
    let relation = built.markdown().split_once("  Cruce con este encargo: ").expect("the entry").1.split_once("\n\n## ").unwrap().0.to_owned();
    assert!(relation.len() <= 600 && relation.starts_with("cruce largo cruce largo") && relation.ends_with("\n[truncado]"), "{} bytes: {relation}", relation.len());
    let note = built.related_note().unwrap();
    assert!(note.starts_with("avisos-nuevos: cruce largo") && note.ends_with(" [truncado]") && note.lines().count() == 1, "{note}");
}

// Where the mission works is a few lines of at most 1024 bytes, however long its paths are.
#[test]
fn long_project_facts_are_clipped() {
    let long = |name: &str| format!(r"C:\Work\{}", format!("{name} ").repeat(60));
    let project = ProjectFacts::Worktree { name: "Aether".into(), repo: long("carpeta"), branch: format!("aether/{}", "rama-".repeat(80)),
        source_branch: Some("fuente-".repeat(60)), base: "55f6310".into(), worktree: long("worktree") };
    let md = handoff(HandoffBrief { objective: "Ordenar las notas".into(), project: Some(project), ..Default::default() }).markdown().to_owned();
    let section = md.split_once("## project\n\n").expect("the project section").1.split_once("\n\n## ").unwrap().0;
    assert!(section.len() <= 1024 && section.starts_with("- Repositorio: Aether (`C:\\Work\\carpeta carpeta") && section.ends_with("\n[truncado]"), "{} bytes: {section}", section.len());
}

/// The three handoffs `docs/aether-handoffs.md` shows, each with the user's own request attached: an open request, one
/// that spells out steps, and one whose work crosses another agent's.
fn documented() -> [(&'static str, Handoff); 3] {
    let works = |slug: &str| ProjectFacts::Worktree {
        name: "tienda".into(), repo: r"C:\proyectos\tienda".into(), branch: format!("aether/{slug}-a1b2c3"), source_branch: Some("main".into()),
        base: "4f2a9c1".into(), worktree: format!(r"C:\proyectos\tienda-worktrees\{slug}"),
    };
    let open = handoff(HandoffBrief {
        objective: "Que buscar en la tienda se sienta inmediato aunque haya muchos productos. Hoy la espera hace que los clientes abandonen la búsqueda.".into(),
        context: "El buscador iba bien hasta que se cargó el catálogo de invierno. El usuario lo contó así: «escribo dos letras y se queda pegado» y «la gente se va antes de ver nada». Cuando AETHER ofreció mostrar un aviso de carga, respondió: «no, lo que quiero es que no haya que esperar». No pidió ninguna técnica concreta. La búsqueda vive en `src/search/`.".into(),
        project: Some(works("buscador-rapido")),
        ..Default::default()
    }).with_user_request("el buscador de la tienda tarda mucho cuando hay muchos productos, quiero que vaya rápido").unwrap();
    let steps = handoff(HandoffBrief {
        objective: "Archivar los pedidos de 2023 y reflejarlo en el informe mensual.".into(),
        plan: "1. Añadir la columna `archived` a pedidos.\n2. Marcar como archivados los pedidos de 2023.\n3. Actualizar el informe mensual.".into(),
        project: Some(works("archivar-pedidos")),
        ..Default::default()
    }).with_user_request("primero añade la columna `archived` a pedidos, luego marca como archivados los pedidos de 2023 y por último actualiza el informe mensual").unwrap();
    let crossing = handoff(HandoffBrief {
        objective: "Poder exportar a CSV el listado de informes.".into(),
        context: "El listado usa el componente `ReportsTable` (`src/reports/table.tsx`).".into(),
        plan: "Poner el botón junto a los filtros y generar el CSV en el cliente.".into(),
        project: Some(works("exportar-informes")),
        agents: vec![related("informes-filtros", "informes-filtros",
            &["Claude Code", "rama `aether/informes-filtros-9f8e7d`", r"carpeta `C:\proyectos\tienda-worktrees\informes-filtros`", "en curso"],
            Some("Añadir filtros por fecha a la pantalla de informes."), "Está cambiando `ReportsTable`, el mismo componente que usará la exportación.")],
        unresolved: vec![("el agente de facturación".into(), "no lo identifico entre los agentes que conozco".into())],
        ..Default::default()
    }).with_user_request("añade exportar a CSV en el listado de informes; ojo que informes-filtros está cambiando esa misma tabla, y el agente de facturación también anda por ahí").unwrap();
    [("open request", open), ("request with steps", steps), ("related agent", crossing)]
}

// S6: the page that shows how handoffs look quotes what this code writes, so the two cannot drift apart. Each example is
// an ordinary launch for the gate, and the third one's card lines are on the page too.
#[test]
fn documented_examples() {
    let page = include_str!("../../../../docs/aether-handoffs.md").replace("\r\n", "\n");
    // `finish` and the words that open `user_request` are the same in every handoff: the page prints them whole in the
    // first example and marks where they go in the others.
    let abridged = |md: &str| md.replace(FINISH, "[… the same closing words as in the first example …]")
        .replace(REQUEST_WORDS, "[… the same opening words as in the first example …]");
    for (name, example) in documented() {
        let md = example.markdown();
        assert_eq!(danger(md), Danger::None, "the {name} example: {md}");
        let shown = if name == "open request" { md.to_owned() } else { abridged(md) };
        assert!(page.contains(&format!("````markdown\n{shown}````\n")), "docs/aether-handoffs.md no longer shows the {name} handoff as the code writes it:\n{shown}");
        for line in example.related_note().unwrap_or_default().lines() {
            assert!(page.contains(line), "docs/aether-handoffs.md no longer shows the card line of the {name} example: {line}");
        }
    }
    let [(_, open), (_, steps), (_, crossing)] = documented();
    assert!(!open.markdown().contains("## plan") && !open.markdown().contains(FRAME_STEPS), "{}", open.markdown());
    assert!(steps.markdown().contains(FRAME_STEPS) && steps.markdown().contains(PLAN_USER), "{}", steps.markdown());
    assert!(crossing.markdown().contains(PLAN_IDEAS) && crossing.markdown().contains("- informes-filtros (Claude Code; "), "{}", crossing.markdown());
    // The agent AETHER could not identify is named by the user's own request and by nothing AETHER wrote.
    let (written, request) = crossing.markdown().split_once("## user_request").expect("the request is attached");
    assert!(!written.contains("facturación") && request.contains("el agente de facturación"), "{}", crossing.markdown());
    assert_eq!(crossing.related_note().map(|note| note.lines().count()), Some(2));
}

#[test]
fn the_original_chat_turns_are_a_fenced_data_section_with_precedence_over_the_summary() {
    let history = "\n[user]\nAplica esto\n\n[aether]\nPropuesta: usa X\n\n[user]\nCorrección: usa Y\n";
    let built = handoff(HandoffBrief { objective: "Aplicar X".into(), context: "Resumen del modelo".into(), ..Default::default() })
        .with_user_request("si, dejale eso a un solo agente").unwrap()
        .with_conversation_history(history).unwrap();
    let md = built.markdown();
    assert!(md.contains(FRAME_CONVERSATION));
    assert!(md.contains(&format!("## conversation\n\n{CONVERSATION_WORDS}\n\n~~~\n{history}\n~~~\n")), "{md}");
    // The model's own fields stay: the summary does not replace what and why, and precedence is stated.
    assert!(md.contains("## objective\n\nAplicar X\n\n## context\n\nResumen del modelo\n\n"), "{md}");
    assert!(md.contains("prevalecen los mensajes originales"));
    // `context` stays first and `constraints` closes the brief; the conversation data sits after the related agents
    // and before the protections, and `user_request` stays the bounded closing block.
    assert!(md.find("## conversation").unwrap() < md.find("## constraints").unwrap());
    assert!(md.find("## conversation").unwrap() < md.find("## finish").unwrap());
    assert!(md.find("## user_request").unwrap() > md.find("## finish").unwrap());
    let tricky = "usa ~~~~ dentro del chat";
    let fenced = handoff(HandoffBrief { objective: "A".into(), ..Default::default() }).with_conversation_history(tricky).unwrap();
    assert!(fenced.markdown().contains(&format!("## conversation\n\n{CONVERSATION_WORDS}\n\n~~~~~\n{tricky}\n~~~~~\n")), "{}", fenced.markdown());
    // Control characters, unredacted secrets and a document past the read limit are refused.
    assert!(handoff(HandoffBrief { objective: "A".into(), ..Default::default() }).with_conversation_history("line\0break").is_err());
    assert!(handoff(HandoffBrief { objective: "A".into(), ..Default::default() }).with_conversation_history("password=synthetic-value").is_err());
    let too_long = "palabra ".repeat(128 * 1024 / 8 + 1);
    assert!(handoff(HandoffBrief { objective: "A".into(), ..Default::default() }).with_conversation_history(&too_long).is_err());
}

#[test]
fn a_followup_is_the_original_turn_not_a_claim_of_complete_history() {
    let request = "¿Y el otro paso?";
    let original = handoff(HandoffBrief { objective: "Revisar el cambio".into(), ..Default::default() });
    assert!(!original.markdown().contains("## user_request"));
    let sent = original.with_user_request(request).unwrap();
    let (frame, body) = sent.markdown().split_once("## objective").unwrap();
    assert!(frame.contains("mensaje original de este turno, no todo el historial"), "{frame}");
    assert!(frame.contains("prevalece sobre este resumen"));
    assert!(frame.contains("no inventes pasos ni permisos"));
    assert!(body.ends_with(&format!("\n~~~\n{request}\n~~~\n")));
    assert!(!body.contains("## plan") && !body.contains("## context"));
    assert_eq!(danger(sent.markdown()), Danger::None);
}

#[test]
fn agent_web_research_guidance_is_conditional_safe_and_idempotent() {
    for task in ["Implement web search in the settings panel", "Do not search online for volcanoes",
        "Investiga este módulo", "No busques en internet; usa solo el material local"] {
        assert_eq!(with_task_done_instruction(task.into()), format!("{task} {TASK_DONE_INSTRUCTION}"));
    }
    let once = with_task_done_instruction("Search the web for public sources about volcanoes".into());
    assert_eq!(once, with_task_done_instruction(once.clone()));
    assert!(once.contains("solo el tema público") && once.contains("cita enlaces reales"));
    assert!(once.contains("web_search y web_fetch") && once.contains("sin usar shell"));
    assert!(once.contains("sin usar shell ni otro mecanismo para eludirla"));
}

#[test]
fn agent_web_research_handoff_preserves_verbatim_request_and_guidance() {
    let denied = handoff(HandoffBrief { objective: "Busca en internet noticias".into(), ..Default::default() })
        .with_user_request("No busques en internet; usa el material local").unwrap();
    assert!(!denied.markdown().contains("public_web_research"));
    let request = "Investiga en la web fuentes públicas sobre volcanes.";
    let research_handoff = handoff(HandoffBrief { objective: "Revisa el tema".into(), ..Default::default() }).with_user_request(request).unwrap();
    assert!(research_handoff.markdown().contains(&format!("\n{request}\n")));
    assert!(research_handoff.markdown().contains("## public_web_research\n\n"));
    assert!(research_handoff.markdown().contains("respeta las aprobaciones y restricciones vigentes"));
    let hackmas = handoff(HandoffBrief { objective: "Investiga sobre la Hackmas de fly.io".into(), ..Default::default() })
        .with_user_request("Investiga sobre la Hackmas de fly.io").unwrap();
    assert!(hackmas.markdown().contains("public_web_research"));
    let local = handoff(HandoffBrief { objective: "Investiga este módulo".into(), ..Default::default() }).with_user_request("Investiga este módulo").unwrap();
    assert!(!local.markdown().contains("public_web_research"));
}

#[test]
fn agent_web_research_approval_instructions_surface_guidance_without_changing_local_tasks() {
    let brief = HandoffBrief { objective: "Busca en internet fuentes públicas sobre volcanes".into(), ..Default::default() };
    let web = brief.instruction_text(None);
    assert!(web.contains("## public_web_research\n\n"));
    let local = brief.instruction_text(Some("Investiga este módulo"));
    assert!(!local.contains("public_web_research"));
}

#[test]
fn agent_web_research_standalone_prompt_keeps_completion_last_and_no_task_empty() {
    let task = "Busca en internet fuentes públicas sobre volcanes".to_owned();
    let prompt = with_task_done_instruction(task);
    assert!(!prompt.contains(['\n', '\r']));
    assert!(prompt.contains("solo el tema público"));
    assert!(prompt.ends_with(TASK_DONE_INSTRUCTION));
    assert_eq!(with_task_done_instruction(prompt.clone()), prompt);
    assert_eq!(with_task_done_instruction(String::new()), "");
    let local = "Investiga este módulo".to_owned();
    assert_eq!(with_task_done_instruction(local.clone()), format!("{local} {TASK_DONE_INSTRUCTION}"));
    let too_long = "Busca en internet ".to_owned() + &"x".repeat(crate::aether::FIRST_TASK_CHARS);
    assert_eq!(with_task_done_instruction(too_long.clone()), too_long, "the task is not dropped or shortened when the established cap cannot fit its completion marker");
}

#[test]
fn integration_handoff_replaces_do_not_integrate_finish_and_stays_policy_clean() {
    let base = handoff(HandoffBrief { objective: "Integra las ramas feature/a y feature/b en main".into(), ..Default::default() });
    assert!(base.markdown().contains("No integres la rama ni publiques nada"), "default finish stays unchanged");

    let integrated = base.with_integration_target("main");
    let md = integrated.markdown();
    assert!(!md.contains("No integres la rama ni publiques nada"), "integration handoff must not contradict integration goal: {md}");
    assert!(md.contains("INTEGRACIÓN LISTA (main): sí") && md.contains("No publiques nada fuera del repositorio local"), "{md}");
    assert_eq!(danger(md), Danger::None, "integration finish words must never trigger policy danger");

    let git_only_integrated = integrated.with_git_only();
    assert!(git_only_integrated.markdown().contains(crate::aether::cloud_policy::MISSION_INSTRUCTION));
    assert!(git_only_integrated.markdown().contains("INTEGRACIÓN LISTA (main): sí"));
}
