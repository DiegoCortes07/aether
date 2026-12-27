use super::ranking::Means;
use super::router::{self, brief, classify, describe, Kind, Ranked, Recommendation, SUMMARY_CHARS, TITLE_CHARS};
use crate::terminal::gentle_profiles::ProfileInfo;
use crate::terminal::protocol::ProgramInfo;

/// What a machine with these programs has: every quota unread and the profile whose orchestrator is Opus.
fn means(programs: &[ProgramInfo]) -> Means {
    let profile = |name: &str| ProfileInfo { name: name.into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: false };
    Means { programs: programs.to_vec(), profiles: ["opus-sonnet-deepseek", "opus-deepseek-fleet", "gemini-anthropic-mix"].map(profile).to_vec(), ..Means::default() }
}

fn recommend(task: &str, programs: &[ProgramInfo]) -> Option<Recommendation> { router::recommend(task, &means(programs)) }
fn ranked(task: &str, programs: &[ProgramInfo]) -> Vec<Ranked> { router::ranked(task, &means(programs)) }
fn choose(explicit: &str, task: &str, programs: &[ProgramInfo]) -> Result<Recommendation, String> { router::choose(explicit, task, &means(programs)) }

fn prog(id: &str, label: &str, available: bool) -> ProgramInfo {
    ProgramInfo { id: id.into(), label: label.into(), available, can_resume: false }
}

fn all() -> Vec<ProgramInfo> {
    vec![
        prog("shell", "Consola", true),
        prog("claude", "Claude Code", true),
        prog("codex", "Codex", true),
        prog("opencode", "OpenCode", true),
        prog("agy", "Antigravity CLI", true),
        prog("gentle-shell", "Gentle Shell", true),
    ]
}

#[test]
fn ui_tui_and_frontend_work_goes_to_claude_code() {
    for task in ["arregla el CSS de la pantalla de ajustes", "haz la TUI de la constelación", "nuevo componente React para el frontend", "mejora el diseño del botón"] {
        assert_eq!(classify(task), Kind::Frontend, "{task}");
        let r = recommend(task, &all()).unwrap();
        assert_eq!(r.program, "claude", "{task}");
        assert!(!r.fallback && !r.chosen);
        assert!(r.reason.contains("Claude Code") && r.reason.contains("interfaz"), "{}", r.reason);
    }
}

#[test]
fn tdd_and_rust_backend_work_goes_to_gentle_shell_then_claude() {
    for task in ["implementa con TDD el parser en Rust", "añade pruebas al backend de la API", "corrige el test de cargo del servidor"] {
        assert_eq!(classify(task), Kind::Backend, "{task}");
        assert_eq!(recommend(task, &all()).unwrap().program, "gentle-shell", "{task}");
    }
    let no_gentle: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let r = recommend("implementa el backend en Rust con TDD", &no_gentle).unwrap();
    assert_eq!(r.program, "claude");
    assert!(r.fallback && r.reason.contains("Gentle Shell") && r.reason.contains("no está disponible"), "{}", r.reason);
}

#[test]
fn docs_go_to_the_best_writer_and_a_quick_search_to_the_cheapest() {
    for task in ["documenta el módulo de cuotas en el README", "prepara las slides de la presentación", "investiga y resume cómo funciona el verificador"] {
        assert_eq!(classify(task), Kind::Docs, "{task}");
        let r = recommend(task, &all()).unwrap();
        assert_eq!((r.program.as_str(), r.top[0].model.as_deref()), ("agy", Some("gemini-4-neon-medium")), "{task}");
    }
    assert_eq!(classify("busca dónde se define el host ConPTY"), Kind::Search);
    let r = recommend("busca dónde se define el host ConPTY", &all()).unwrap();
    assert_eq!((r.program.as_str(), r.top[0].model.as_deref()), ("codex", Some("gpt-6-luna")));
}

/// The programs in the order the router would offer them: pick one, take it away, ask again.
fn chain(task: &str) -> Vec<String> {
    let mut left = all();
    let mut out = Vec::new();
    while let Some(r) = recommend(task, &left) {
        left.retain(|p| p.id != r.program);
        out.push(r.program);
    }
    out
}

#[test]
fn the_order_of_the_agents_changes_with_the_work() {
    let cases: [(&str, Kind, &[&str]); 8] = [
        ("arregla el CSS de la pantalla", Kind::Frontend, &["claude", "gentle-shell", "codex", "agy", "opencode"]),
        ("implementa el parser en Rust con TDD", Kind::Backend, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("refactor grande del módulo de cuotas", Kind::Refactor, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("documenta el README", Kind::Docs, &["agy", "claude", "gentle-shell", "codex", "opencode"]),
        ("busca dónde se define el host", Kind::Search, &["codex", "claude", "agy", "gentle-shell", "opencode"]),
        ("revisa el diff de esta rama", Kind::Review, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("arregla el login", Kind::Development, &["claude", "gentle-shell", "codex", "agy", "opencode"]),
        ("hazlo", Kind::General, &["claude", "gentle-shell", "codex", "agy", "opencode"]),
    ];
    for (task, kind, expected) in cases {
        assert_eq!(classify(task), kind, "{task}");
        // Claude Code and Gentle Shell run the same model here: the user's order of 2026-11-23 says which goes first.
        assert_eq!(chain(task), expected, "{task}");
    }
}

#[test]
fn review_refactor_and_search_words_decide_their_kind() {
    assert_eq!(classify("revisa los tests del backend"), Kind::Review, "a review beats the backend words it names");
    assert_eq!(classify("juzga el diff de la API"), Kind::Review);
    assert_eq!(classify("refactoriza el módulo de cuotas"), Kind::Refactor);
    assert_eq!(classify("refactor del backend en Rust con TDD"), Kind::Backend, "more backend words than refactor words");
    assert_eq!(classify("investiga cómo se guarda la sesión"), Kind::Search);
    let r = recommend("revisa el diff de esta rama", &all()).unwrap();
    assert!(r.reason.contains("Gentle Shell") && r.reason.contains("revisar un diff"), "{}", r.reason);
}

/// The mission «implementar-salida-internet» (2026-12-27): recommended as documentation when it was development.
const INTERNET_ACCESS: &str = "Desarrollar y arreglar en Aether todo lo que detalla el documento «Salida a internet en Aether: problemática y comportamiento deseado» (docs/aether-internet-access.md, en la rama aether/objetivo-documentar-en-el-escritorio-la-e8aa83): la decisión de buscar debe basarse en la intención y no en un filtro cerrado de palabras";

#[test]
fn a_development_task_that_cites_a_document_is_development_and_gets_no_writing_model() {
    // As it was sent, and with the rest of its objective, which names the web tools it asks for.
    let whole = format!("{INTERNET_ACCESS}; herramientas web invocables (web_search y web_fetch) con el mismo contrato para todos los modelos; autorización y herramienta web para agentes nativos por misión; y transparencia cuando una petición pública no sale a internet. El criterio de aceptación está en las secciones 4, 5 y 6 del documento.");
    for task in [INTERNET_ACCESS, whole.as_str()] {
        assert_eq!(classify(task), Kind::Development, "{task}");
        let r = recommend(task, &all()).unwrap();
        assert!(r.reason.starts_with("Claude Code: el encargo es de desarrollo"), "{}", r.reason);
        assert_eq!(chain(task), ["claude", "gentle-shell", "codex", "agy", "opencode"], "the agents of any other code, not the best writers");
        assert_eq!(r.top, recommend("hazlo", &all()).unwrap().top, "and their models");
        let role = super::models::role(task, r.kind);
        assert_eq!(role, super::models::Role::Code(Kind::Development));
        let advice = super::models::advise("gentle-shell", role, &means(&all()).profiles);
        assert_eq!((advice.profile.as_deref(), advice.brief.as_str()), (Some("opus-sonnet-deepseek"), "para código"));
    }
}

#[test]
fn what_a_task_only_cites_does_not_say_what_kind_of_work_it_is() {
    for task in [
        "implementa docs/plan.md", "Desarrolla el documento docs/plan.md", "implementa lo que dice la documentación", "corrige los fallos que describe el README",
        "arregla lo que está en docs/pendientes.md", "arregla el login según la documentación", "corrige el fallo descrito en el README",
        "añade el modo nocturno que describe docs/night.md", "ejecuta el plan de docs/plan.md", "lee docs/plan.md y desarrolla lo que pide",
        "crea el flujo que detalla el documento «Resumen y documentación» (docs/flujo.md)", "arregla el login en la rama aether/documentar-cuotas-a1b2c3",
        "arregla `/resume`", "implement what docs/plan.md describes", "fix the login as described in the docs", "corrige el renderizado de markdown del chat",
        "arregla src/aether/dispatch/diff.rs", "corrige los hallazgos de la revisión", "implementa el flujo de docs/flujo.md, con auditoría de fidelidad",
        "porfa arregla el login segun el readme", "quiero que agregues un modo oscuro segun el readme", "necesito que modifiques el login como dice docs/login.md",
        "arregla el fallo de arranque, los detalles estan en docs/arranque.md", "arregla el fallo de arranque y no toques el readme",
        "haz un juego con las reglas que estan en docs/reglas.md", "configura el linter como dice el readme", "ejecuta los pasos del readme",
        "sigue las instrucciones del README para instalar", "lee docs/plan.md y añade lo que pide", "mira docs/fallo.md y arreglalo",
    ] {
        assert_eq!(classify(task), Kind::Development, "{task}");
    }
    // The area it works on still says more than «development», wherever it is named.
    assert_eq!(classify("implementa la pantalla de ajustes que detalla docs/ajustes.md"), Kind::Frontend);
    assert_eq!(classify("arregla src/tui/chat.rs como dice la documentación"), Kind::Frontend);
    assert_eq!(classify("implementa con TDD el parser que describe el README"), Kind::Backend);
    assert_eq!(classify("arregla el fallo de la api, los detalles estan en docs/api.md"), Kind::Backend);
    assert_eq!(classify("mejora el rendimiento de la tui y la documentacion"), Kind::Frontend);
    assert_eq!(classify("arregla el scroll de la pagina de documentacion"), Kind::Frontend);
    assert_eq!(classify("arregla la web, no carga sin internet"), Kind::Frontend);
    // A verb this does not know does not turn its source into the work.
    for task in ["me arreglas el login segun el readme", "update the quotas as the README says", "resuelve los comentarios de la revision", "aplica los cambios de la revision"] {
        assert_eq!(classify(task), Kind::General, "{task}");
    }
    // A branch and a quotation are nobody's request to write.
    assert_eq!(classify("lleva a main la rama aether/documentar-benchmarks-e-indicadores-4dbba9"), Kind::General);
    assert_eq!(classify("tenemos que mejorar la recomendacion de aether, me aparecia como \"documentacion\", cuando claramente era desarrollo"), Kind::General);
}

#[test]
fn a_task_that_asks_for_code_is_no_search_nor_documentation_even_when_it_also_asks_for_them() {
    for task in [
        "arregla la búsqueda de archivos", "implementa la búsqueda semántica", "corrige dónde se guarda la sesión", "investiga por qué falla el login y arréglalo",
        "arregla el login y actualiza el README", "implementa el comando /cuotas y documenta su uso en el README", "quiero que arregles el login y documentes el cambio en docs/login.md",
        "hay que corregir el login; después resume los cambios", "Arreglar la investigación web de Aether: poder decir «búscalo en internet»",
        "implementa el resumen de cuotas al terminar cada turno", "arregla el resumen de la sesion, sale vacio", "haz un juego donde los jugadores esquivan bloques",
        "create a function to find duplicate files", "create a script to search the docs", "optimize the search function",
    ] {
        assert_eq!(classify(task), Kind::Development, "{task}");
    }
    assert_eq!(classify("añade pruebas al parser y actualiza la documentación"), Kind::Backend);
    assert_eq!(classify("mejora la pantalla de ajustes y documenta el cambio en el README"), Kind::Frontend);
    // Work on something that is not known to be code is no quick search either.
    for task in ["haz que la busqueda ignore los acentos", "quiero que la busqueda ignore los acentos", "mejora la presentacion de los errores en el chat"] {
        assert_eq!(classify(task), Kind::General, "{task}");
    }
    assert_eq!(classify("Investigar y reducir la latencia de los agentes"), Kind::General);
    assert_eq!(classify("Que AETHER tenga una salida a internet útil. Se quiere que, cuando el usuario pida buscar algo en la web, lo haga"), Kind::General);
}

#[test]
fn a_task_that_asks_to_write_is_documentation_whatever_it_writes_about() {
    for task in [
        "actualiza docs/aether-tui.md", "actualiza `docs/plan.md`", "añade una sección a docs/plan.md", "corrige las erratas de docs/guia.md", "actualiza el documento docs/plan.md",
        "añade una sección sobre la API al README", "corrige los errores de la documentación", "arregla el enlace roto en el README", "actualiza los comandos del README",
        "documenta la TUI en el README", "actualiza la documentación de la interfaz", "Desarrolla la documentación de la API", "documenta cómo implementar un plugin",
        "documenta el módulo de cuotas y añade ejemplos", "Añadir a Faro documentación clara de benchmarks que demuestren que la solución es válida",
        "Añadir al proyecto BRISA (equipo-demo) documentación clara de benchmarks", "crea una presentación del proyecto", "update the README",
        "add a section to docs/plan.md", "explica cómo se implementa el router", "explica qué hace el commit que arregla el login", "resume lo que dice el README",
        "lee docs/plan.md y dime qué falta", "escribe un informe según docs/plantilla.md", "no implementes nada, solo documenta el plan", "investiga el fallo y actualiza docs/fallos.md",
        "\"documenta el README\"", "documenta/explica el módulo",
        "actualiza 'docs/plan.md'", "actualiza el archivo docs/plan.md", "hay que actualizar el archivo README.md", "crea el archivo docs/guia.md con los pasos para instalar aether",
        "actualiza el estado de docs/roadmap.md", "actualiza el plan docs/plan.md", "mejora la explicacion de docs/router.md", "arregla lo que esta mal en el README",
        "el readme esta desactualizado, actualizalo", "la documentacion quedo vieja, hay que actualizarla", "el readme tiene erratas, corrigelas",
        "actualiza el README para agregar los comandos nuevos", "escribe en docs/plan.md un plan para implementar la cola", "documenta el flujo de cuotas en docs/cuotas.md y agrega un diagrama",
        "lee docs/plan.md y dime que hay que hacer", "resume docs/plan.md y haz una lista de lo que falta", "traduce `README.md` al ingles", "que dice el readme sobre la instalacion",
        "explica como puedo agregar un comando", "sigue con la documentacion", "aplica las correcciones al README", "porfa documentame el modulo",
        "Cerrar lo que queda pendiente de la entrega y dejar la documentación exacta",
    ] {
        assert_eq!(classify(task), Kind::Docs, "{task}");
    }
}

#[test]
fn looking_for_how_to_build_something_is_still_a_search() {
    for task in ["busca cómo arreglar el error 0x80", "investiga cómo implementar la cola", "busca información para implementar la cola", "busca en la web qué hacen los demás", "investiga la forma de buscar y arreglar duplicados"] {
        assert_eq!(classify(task), Kind::Search, "{task}");
    }
    assert_eq!(classify("necesito un agente para arreglar el login"), Kind::Development, "what the agent is for is what is asked");
    // A question asks to know, whatever its verbs do; and «haz una búsqueda» asks for the search.
    for task in [
        "investiga como podemos mejorar la latencia", "busca donde hay que cambiar el timeout", "donde puedo cambiar el modelo por defecto",
        "busca una libreria que ayude a optimizar imagenes", "research the best way to implement a queue", "haz una busqueda en internet de alternativas a stripe",
        "quiero que hagas una busqueda de librerias de graficos",
    ] {
        assert_eq!(classify(task), Kind::Search, "{task}");
    }
}

#[test]
fn a_review_that_is_asked_for_is_a_review_even_with_something_to_mend() {
    for task in ["haz code review de la rama", "revisame el diff y arregla los fallos", "haz una revision de seguridad siguiendo docs/seguridad.md", "revisa el diff y corrige los errores"] {
        assert_eq!(classify(task), Kind::Review, "{task}");
    }
}

#[test]
fn a_task_with_no_signal_defaults_to_claude_code_and_says_why() {
    assert_eq!(classify("hazlo"), Kind::General);
    let r = recommend("hazlo", &all()).unwrap();
    assert_eq!(r.program, "claude");
    assert!(r.reason.contains("general"), "{}", r.reason);
}

#[test]
fn a_tie_between_interface_and_backend_words_picks_the_interface() {
    // "TUI en Rust con tests": the spec routes TUI work to Claude Code even when it is written in Rust.
    assert_eq!(classify("una TUI en Rust con tests"), Kind::Frontend);
}

#[test]
fn only_spawnable_programs_are_suggested() {
    let programs = vec![prog("shell", "Consola", true), prog("test-shell", "Test", true), prog("claude", "Claude Code", false), prog("agy", "Antigravity CLI", true)];
    let r = recommend("arregla el CSS", &programs).unwrap();
    assert_eq!(r.program, "agy", "unavailable claude and bare shells are never suggested");
    assert!(r.fallback);
    assert!(recommend("arregla el CSS", &[prog("shell", "Consola", true)]).is_none(), "nothing to start is nothing to suggest");
}

#[test]
fn the_users_explicit_program_always_wins_and_must_be_startable() {
    let r = choose("codex", "arregla el CSS de la pantalla", &all()).unwrap();
    assert_eq!(r.program, "codex");
    assert!(r.chosen && !r.fallback && r.reason.contains("lo elegiste tú"), "{}", r.reason);
    assert_eq!(r.top.iter().map(|p| p.model.as_deref().unwrap()).collect::<Vec<_>>(), ["gpt-6.2-astra", "gpt-6.1-terra", "gpt-6-luna"], "the best of the agent that was named");
    assert!(choose("shell", "x", &all()).is_err(), "a bare shell is never an agent");
    assert!(choose("nope", "x", &all()).is_err());
    assert_eq!(choose("", "arregla el CSS", &all()).unwrap().program, "claude", "empty means recommend");
    assert!(choose("", "x", &[]).is_err());
}

#[test]
fn accents_and_case_do_not_change_the_kind() {
    assert_eq!(classify("DOCUMENTACIÓN del módulo"), Kind::Docs);
    assert_eq!(classify("documentacion del modulo"), Kind::Docs);
    assert_eq!(classify("Diseño de la Interfaz"), Kind::Frontend);
}

#[test]
fn a_task_is_named_on_one_line_and_cut_at_a_word() {
    assert_eq!(brief("arregla  el\nlogin ", TITLE_CHARS), "arregla el login", "a short task is shown whole, on one line");
    let long = "revisa por qué se duplican los subagentes de antigravity en el radar y propón un arreglo";
    assert_eq!(brief(long, 40), "revisa por qué se duplican los…", "never cut inside a word");
    assert_eq!(brief("arregla el login del panel", 17), "arregla el login…", "a cut that lands on a word's end keeps the word");
    assert_eq!(brief(&"x".repeat(50), 10), format!("{}…", "x".repeat(9)), "one endless word is cut where it must");
    assert_eq!(brief(" \n ", TITLE_CHARS), "");
    assert!(brief(&long.repeat(4), SUMMARY_CHARS).chars().count() <= SUMMARY_CHARS);
}

#[test]
fn two_simultaneous_tasks_keep_names_that_tell_them_apart() {
    let (ui, api) = ("arregla el CSS del menú lateral de ajustes", "implementa el endpoint de facturas con TDD");
    assert_ne!(brief(ui, TITLE_CHARS), brief(api, TITLE_CHARS));
    assert_eq!(brief(ui, TITLE_CHARS), ui);
    assert!(SUMMARY_CHARS > TITLE_CHARS, "the prompt summary says more than the name of the task");
}

#[test]
fn the_ranked_agents_are_the_startable_ones_best_first_and_each_says_why_it_stands_there() {
    let task = "arregla el CSS de la pantalla de ajustes";
    let mut programs = all();
    programs.retain(|p| p.id != "agy");
    let got = ranked(task, &programs);
    let ids: Vec<&str> = got.iter().map(|r| r.program.as_str()).collect();
    assert_eq!(ids, ["claude", "gentle-shell", "codex", "opencode"], "the console left out");
    assert_eq!(got[0].program, recommend(task, &programs).unwrap().program, "the first is what recommend picks");
    assert_eq!(got[0].why, "el encargo es de interfaz (UI, TUI o frontend); Claude Opus 5.6, aún sin resultados públicos: se estima por Claude Opus 5.5");
    assert_eq!(got[2].why, "opción 3 para este encargo; GPT-6.2-Astra, 2.º en Arena WebDev y 2.º en Arena Agent");
    assert_eq!(got[3].why, "opción 4 para este encargo; usa el modelo que tenga configurado; no hay resultados públicos con los que compararlo");
    for r in &got {
        assert_eq!(r.description, describe(&r.program));
        assert!(!r.description.is_empty() && !r.label.is_empty());
    }
}

#[test]
fn a_missing_ideal_agent_is_said_once() {
    let programs: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let r = recommend("revisa el diff de la rama", &programs).unwrap();
    assert_eq!((r.program.as_str(), r.fallback), ("claude", true));
    assert!(r.reason.ends_with("(el ideal, Gentle Shell, no está disponible)"), "{}", r.reason);
    assert!(ranked("revisa el diff", &[prog("shell", "Consola", true)]).is_empty(), "nothing an agent can start, no tabs");
}

#[test]
fn choose_normalizes_program_aliases_and_never_falls_back_when_explicit_program_is_unavailable() {
    let programs = all();
    for alias in ["Claude Code", "claude-code", "CLAUDE", "claude_code"] {
        let pick = choose(alias, "investigar /live", &programs).unwrap_or_else(|e| panic!("{alias}: {e}"));
        assert_eq!(pick.program, "claude", "{alias}");
        assert!(pick.chosen, "{alias}");
    }
    assert_eq!(choose("Gentle Shell", "revisa tests", &programs).unwrap().program, "gentle-shell");
    assert_eq!(choose("Antigravity CLI", "investigar", &programs).unwrap().program, "agy");
    // When Claude is explicitly requested but unavailable, refuse clearly instead of falling back to agy.
    let without_claude: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "claude").collect();
    assert!(choose("Claude Code", "investigar /live", &without_claude).is_err());
}
