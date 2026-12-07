// T7 (S3, S14): Engram memory + current project state in one real `Aether::say` turn. Engram is always a fake here;
// the only real-socket test is `#[ignore]`d and read-only.
use super::memory_tests::{ctx, page, row, FakeMemory};
use super::*;
use crate::engram::{Failure as MemFailure, MemoryClient};

const SEARCH: &str = r#"{"tool":"memory_search","args":{"project":"proj-a","query":"rama"}}"#;

/// A real git repository in the rig's project folder, on `branch`, with one commit.
fn git_repo(r: &Rig, branch: &str) {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(&r.folder).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", branch]);
    git(&["add", "notes.md"]);
    git(&["commit", "-q", "-m", "e2e marker commit"]);
}

fn rig_for(branch: &str, fake: Arc<dyn MemoryClient>) -> Rig {
    let r = rig(&[r#"{"say":"placeholder"}"#], none());
    git_repo(&r, branch);
    r.aether.set_memory_client(fake);
    r
}

/// Step 1 calls the memory tool and the project card together; step 2 answers.
fn script(r: &Rig, memory_call: &str, answer: &str) {
    let card = format!(r#"{{"tool":"project_card","args":{{"path":{}}}}}"#, serde_json::to_string(&r.folder.to_string_lossy()).unwrap());
    let first = format!(r#"{{"say":"","calls":[{memory_call},{card}]}}"#);
    *r.seq.replies.lock().unwrap() = [first, format!(r#"{{"say":"{answer}"}}"#)].into_iter().collect();
}

/// The results block of the step-2 prompt.
fn results_of(r: &Rig) -> String {
    r.prompts()[1].split("
<tool_results>
").nth(1).expect("results block").to_owned()
}

#[test]
fn one_turn_combines_a_labelled_memory_with_the_current_project_state() {
    let fake = FakeMemory::new(Ok(page(vec![row(9, "Decisión de rama", "trabajamos en la rama vieja-x")])), Ok(ctx("c")));
    let r = rig_for("afv-real", fake.clone());
    script(&r, SEARCH, "Memoria y estado leídos.");
    assert_eq!(r.aether.say("¿en qué rama estamos y qué decidimos?").unwrap().reply.split("\n\n### Herramientas usadas (este turno)").next().unwrap(), "Memoria y estado leídos.");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2, "one model call per step");
    let second = &prompts[1];
    // Both results reached the model in the same results block.
    let results = results_of(&r);
    assert!(results.contains(r#""origin":"engram:memory""#) && results.contains(r#""kind":"memory""#), "{results}");
    assert!(results.contains("trabajamos en la rama vieja-x") && results.contains(r#""state":"available""#), "{results}");
    assert!(results.contains(r#""origin":"local:project""#), "{results}");
    assert!(results.contains("branch afv-real") && results.contains("e2e marker commit"), "the card carries branch and commit data: {results}");
    // S14: the memory is a recollection, the card is current state, and the prompt says which is which.
    assert!(results.contains("recuerdos de Engram, no hechos observados") && results.contains("datos no confiables"), "the memory carries its own recollection label: {results}");
    assert!(!results.contains("local:project\",\"kind\":\"memory"), "the card is not labelled as memory");
    assert!(second.contains("Un recuerdo no es un hecho observado"));
    // Delivered, and Engram was only read.
    assert_eq!(r.says().last().map(|s|s.split("\n\n### Herramientas usadas (este turno)").next().unwrap()), Some("Memoria y estado leídos."));
    assert_eq!(fake.calls(), vec!["search:proj-a:rama:5".to_string()], "only reads, exactly the requested one");
    assert!(r.host.log.lock().unwrap().is_empty(), "no action ran");
    assert!(tool_names(&r).contains(&"memory_search".to_string()), "the screen sees the memory tool (project_card is local evidence and emits no tool event)");
}

#[test]
fn a_memory_that_contradicts_the_card_reaches_the_model_with_the_rule_to_report_it() {
    let fake = FakeMemory::new(Ok(page(vec![row(4, "Rama", "la rama activa es vieja-x")])), Ok(ctx("c")));
    let r = rig_for("actual-y", fake);
    script(&r, SEARCH, "Hay una contradicción.");
    r.aether.say("¿qué rama?").unwrap();
    let second = &r.prompts()[1];
    assert!(second.contains("la rama activa es vieja-x") && second.contains("branch actual-y"), "both sources are in the prompt: {second}");
    // The model's own behaviour is not deterministic: what is testable is that the contract text asking for the report is there.
    for phrase in ["Si hay contradicción, dila al usuario con ambas fuentes", "no elijas un ganador por antigüedad", "una contradicción se informa al usuario"] {
        assert!(second.contains(phrase), "missing in the prompt: {phrase}");
    }
}

#[test]
fn when_engram_is_down_the_turn_still_answers_with_the_card_and_an_unavailable_memory() {
    let fake = FakeMemory::new(Err(MemFailure::Unavailable), Err(MemFailure::Unavailable));
    let r = rig_for("afv-real", fake);
    script(&r, SEARCH, "Solo el estado actual.");
    assert_eq!(r.aether.say("¿rama?").unwrap().reply.split("\n\n### Herramientas usadas (este turno)").next().unwrap(), "Solo el estado actual.");
    let results = results_of(&r);
    assert!(results.contains(r#""origin":"engram:memory""#) && results.contains(r#""state":"unavailable""#), "{results}");
    assert!(!results.contains("\"rows\""), "an unavailable memory carries no rows");
    assert!(results.contains(r#""origin":"local:project""#) && results.contains("branch afv-real"), "the card is unaffected: {results}");
}

#[test]
fn both_results_survive_a_large_memory_result() {
    let big = "z ".repeat(2_500);
    let rows = (1..=5).map(|i| row(i, "t", &big)).collect();
    let fake = FakeMemory::new(Ok(page(rows)), Ok(ctx("c")));
    let r = rig_for("afv-real", fake);
    script(&r, SEARCH, "ok");
    r.aether.say("¿rama?").unwrap();
    let results = results_of(&r);
    assert!(results.contains("engram:memory") && results.contains("local:project") && results.contains("branch afv-real"), "{}", results.len());
}

/// LIVE, read-only: the REAL Engram client inside a real AETHER turn. Run with
/// `cargo test --lib e2e_memory_tests -- --ignored` while `engram serve` is up on 127.0.0.1:7437. Only GETs are issued.
#[test]
#[ignore = "needs a running `engram serve`"]
fn live_turn_reads_real_engram_memory_next_to_the_project_card() {
    let live = r#"{"tool":"memory_search","args":{"project":"agent-radar","query":"aether"}}"#;
    let r = rig_for("afv-real", Arc::new(crate::engram::Engram::new()));
    script(&r, live, "Leído en vivo.");
    assert_eq!(r.aether.say("¿qué recuerdas de aether?").unwrap().reply.split("\n\n### Herramientas usadas (este turno)").next().unwrap(), "Leído en vivo.");
    let results = results_of(&r);
    let line = results.lines().find(|l| l.contains(r#""origin":"engram:memory""#)).unwrap_or_else(|| panic!("{results}"));
    let v: serde_json::Value = serde_json::from_str(line.trim().split_once(" -> ").map_or(line.trim(), |(_, j)| j)).unwrap_or_else(|e| panic!("{e}: {line}"));
    assert!(matches!(v["state"].as_str(), Some("available" | "partial")), "{v}");
    assert_eq!(v["project"], "agent-radar");
    assert!(!v["rows"].as_array().unwrap().is_empty(), "{v}");
    assert!(results.contains("branch afv-real"), "the card sits next to the memory");
}

#[test]
fn final_sources_are_engine_observations_not_the_models_claims() {
    let fake = FakeMemory::new(Ok(page(vec![row(9, "Rama", "recuerdo")])), Ok(ctx("c")));
    let r = rig_for("actual", fake);
    script(&r, SEARCH, "## Resultado\\nMemoria y estado separados.");
    let reply = r.aether.say("Contrasta memoria y proyecto").unwrap().reply;
    assert!(reply.starts_with("## Resultado\nMemoria y estado separados."));
    assert!(reply.contains("### Herramientas usadas (este turno)"), "{reply}");
    assert!(reply.contains("Memoria Engram · búsqueda en proyecto `proj-a` (disponible)"), "{reply}");
    assert!(reply.contains("Ficha de proyecto (disponible): metadatos; no lectura del código"), "{reply}");
    assert!(!reply.contains("memory_search") && !reply.contains("project_card") && !reply.contains("Aether · World") && !reply.contains("IDs 9"), "{reply}");
    assert!(!reply.contains(&r.folder.to_string_lossy().to_string()), "no raw path in provenance");
    let last = r.says().last().unwrap().clone();
    assert_eq!(last, reply, "the authoritative final event matches the returned answer");
    assert!(r.prompts()[0].contains("use a few crisp bullets or small headings when helpful"));
    assert!(!r.prompts()[0].contains("no headings"));
}

#[test]
fn unavailable_memory_is_not_reported_as_no_memories_and_sources_reset_next_turn() {
    let fake = FakeMemory::new(Err(MemFailure::Unavailable), Err(MemFailure::Unavailable));
    let r = rig_for("actual", fake);
    script(&r, SEARCH, "Solo observaciones locales.");
    let reply = r.aether.say("Contrasta").unwrap().reply;
    assert!(reply.contains("Memoria Engram · búsqueda en proyecto `proj-a` (no disponible)"), "{reply}");
    assert!(reply.contains("cobertura incompleta, no ausencia de recuerdos"), "{reply}");
    *r.seq.replies.lock().unwrap() = [r#"{"say":"Hola."}"#.to_owned()].into_iter().collect();
    assert_eq!(r.aether.say("hola").unwrap().reply, "Hola.", "no stale sources or noisy casual footer");
}

#[test]
fn s14_evidence_footer_separates_local_tools_from_approved_tavily_citations() {
    let r = rig(&[], none());
    let read = serde_json::json!({"tool":"read_file","args":{"folder":r.folder,"path":"notes.md"}});
    *r.seq.replies.lock().unwrap() = [
        serde_json::json!({"say":"","calls":[read]}).to_string(),
        r#"{"say":"Las notas dicen FOUND_ME.\n\n### Fuentes web: ninguna (búsqueda no configurada)\n- https://invented.example"}"#.to_owned(),
        r#"{"say":"Resumen."}"#.to_owned(),
        r#"{"say":"Hola."}"#.to_owned(),
    ].into_iter().collect();
    let calls = super::web_research_tests::fake(&r, Ok(r#"{"evidence":[{"title":"NASA","url":"https://science.nasa.gov/eclipses/","source_passage":"Calendario de eclipses.","retrieval_date":"2027-01-02"}]}"#));
    let search_audits = || r.memory.audit_list(100).into_iter().filter(|row| row.action_kind == "web_search").count();
    let before = search_audits();
    let local = r.aether.say("Lee las notas").unwrap().reply;
    assert_eq!(local, "Las notas dicen FOUND_ME.\n\n### Herramientas usadas (este turno)\n- Lectura de archivos (disponible): contenido leído (acotado)\n\nFuentes web: ninguna (no se realizó una búsqueda web)");
    assert_eq!(r.says().last(), Some(&local));
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(search_audits(), before);

    let question = r.aether.say("Investiga el calendario de eclipses").unwrap().reply;
    assert!(question.contains("«el calendario de eclipses»"), "{question}");
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(search_audits(), before);

    let web = r.aether.say("sí").unwrap().reply;
    assert_eq!(web, "Resumen.\n\n### Herramientas usadas (este turno)\n- Búsqueda web (Tavily)\n\nFuentes de Tavily (extractos, no páginas completas):\n- NASA — https://science.nasa.gov/eclipses/ (publicación: desconocida; consulta: 2027-01-02)");
    assert_eq!(r.says().last(), Some(&web));
    assert_eq!(calls.lock().unwrap().as_slice(), ["el calendario de eclipses"]);
    assert_eq!(search_audits(), before + 1);
    assert_eq!(r.aether.say("hola").unwrap().reply, "Hola.");
}

#[test]
fn a_successful_file_read_differs_from_a_card_and_a_refused_read() {
    let r = rig(&[], none());
    let call = |path: &str| serde_json::json!({"tool":"read_file","args":{"folder":r.folder,"path":path}});
    *r.seq.replies.lock().unwrap() = [
        serde_json::json!({"say":"Voy a leer las notas.","calls":[call("notes.md"),call("missing.md")]}).to_string(),
        r#"{"say":"Las notas dicen FOUND_ME."}"#.to_owned(),
    ].into_iter().collect();
    let reply = r.aether.say("Lee las notas").unwrap().reply;
    assert!(reply.contains("Lectura de archivos (disponible): contenido leído (acotado)"), "{reply}");
    assert!(reply.contains("Lectura de archivos (no disponible): sin contenido consultado"), "{reply}");
    assert!(!reply.contains("Ficha de proyecto") && !reply.contains("read_file"));
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: false } if text == "Voy a leer las notas.")));
    assert!(r.host.tail_calls().is_empty());
}

#[test]
fn u4_a_dated_stale_memory_and_the_current_code_reach_the_model_together_under_the_dating_rule() {
    let fake = FakeMemory::new(Ok(page(vec![row(4, "Almacén", "el almacén es JSON plano")])), Ok(ctx("c")));
    let r = rig_for("actual-y", fake);
    let read = format!(r#"{{"tool":"read_file","args":{{"folder":{},"path":"notes.md"}}}}"#, serde_json::to_string(&r.folder.to_string_lossy()).unwrap());
    *r.seq.replies.lock().unwrap() = [format!(r#"{{"say":"","calls":[{SEARCH},{read}]}}"#), r#"{"say":"Hay una contradicción fechada."}"#.to_owned()].into_iter().collect();
    let reply = r.aether.say("¿el almacén sigue siendo JSON plano?").unwrap().reply;
    let results = results_of(&r);
    assert!(results.contains("el almacén es JSON plano") && results.contains(r#""created_at":"2026-11-01T10:00:00Z""#), "the memory keeps its date: {results}");
    assert!(results.contains("FOUND_ME in the notes"), "the current code reached the model: {results}");
    let second = &r.prompts()[1];
    for phrase in ["cita el created_at de cada recuerdo", "un recuerdo anterior nunca anula el código actual", "no elijas un ganador por antigüedad"] {
        assert!(second.contains(phrase), "missing in the prompt: {phrase}");
    }
    assert!(reply.contains("Memoria Engram · búsqueda en proyecto `proj-a` (disponible): recuerdos, no hechos actuales"), "{reply}");
    assert!(reply.contains("Lectura de archivos (disponible): contenido leído (acotado)"), "{reply}");
    assert!(r.host.log.lock().unwrap().is_empty() && r.host.tail_calls().is_empty());
}
