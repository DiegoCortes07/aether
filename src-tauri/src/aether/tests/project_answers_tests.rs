//! Answering a question about the user's own files: «¿dónde se menciona nicole en este proyecto y qué se dice?»,
//! «¿cómo funciona X en este proyecto?». The observed failure: the only hit sat far into a long Markdown line of a
//! long document, so the search fragment stopped before the name and the read stopped before the line, with no way
//! to ask for the rest. No limit of these tools is a dead end: each one is a page that names how to get the next.
use super::*;

const DOC: &str = "outputs/estado_de_pago/Documentacion_Modulo_Estado_de_Pago_20261125.md";
const DOC_LINES: usize = 113;

/// 72 ordinary lines (well past one page of a read), the paragraph on line 73 as ONE long line with the name far
/// from its start, then 40 more lines.
fn document() -> String {
    let mut text = String::new();
    for i in 1..=72 { text.push_str(&format!("Línea {i}: {}\n", "detalle del módulo Estado de Pago, validaciones del flujo y campos del formulario de aprobación. ".repeat(2))); }
    text.push_str("INICIO_DEL_PARRAFO El flujo de aprobación del estado de pago ");
    text.push_str(&"recorre las etapas de borrador, revisión técnica y visado contable; ".repeat(5));
    text.push_str("la responsable del flujo es Nicole Fuentes, quien aprueba cada estado de pago antes de enviarlo a Finanzas porque firma como jefa de proyecto. FIN_DEL_PARRAFO\n");
    for i in 74..DOC_LINES { text.push_str(&format!("Línea {i}: anexos, bitácora de cambios y pendientes del módulo.\n")); }
    text.push_str("ULTIMA_LINEA del documento\n");
    text
}

fn project() -> Rig {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    write(&r, DOC, &document());
    r
}

fn write(r: &Rig, relative: &str, text: &str) {
    let file = relative.split('/').fold(r.folder.clone(), |p, part| p.join(part));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// What a result gives after `"<key>": `, when it offers a continuation: a number, or a quoted cursor.
fn next(text: &str, key: &str) -> Option<String> {
    let rest = text.split_once(&format!("\"{key}\": "))?.1;
    Some(match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?.to_owned(),
        None => rest.chars().take_while(char::is_ascii_digit).collect(),
    })
}

/// Every page of a search, following the cursor each unfinished one names.
fn search_all(r: &Rig, folder: &std::path::Path, pattern: &str) -> Vec<String> {
    let mut pages = vec![local_tool(r, "search", serde_json::json!({"folder": folder, "pattern": pattern}))];
    while let Some(after) = next(pages.last().unwrap(), "after") {
        assert!(pages.last().unwrap().contains("búsqueda sin terminar"), "only an unfinished search names a cursor");
        pages.push(local_tool(r, "search", serde_json::json!({"folder": folder, "pattern": pattern, "after": after})));
        assert!(pages.len() <= 12, "the search never ends: {}", pages.last().unwrap());
    }
    pages
}

#[test]
fn a_search_hit_far_into_a_long_line_shows_the_match_and_says_how_to_read_around_it() {
    let r = project();
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "nicole"}));
    assert!(found.contains("outputs/estado_de_pago/Documentacion_Modulo_Estado_de_Pago_20261125.md:73:"), "the path can be copied into read_file as it is: {found}");
    assert!(found.contains("la responsable del flujo es Nicole Fuentes, quien aprueba cada estado de pago"), "the fragment holds the match and what is said: {found}");
    assert!(found.contains("read_file") && found.contains("\"line\""), "the result says how to read the whole paragraph: {found}");
    assert!(found.contains("búsqueda terminada") && found.contains("sin límites alcanzados") && !found.contains("\"after\""), "nothing was left out, so nothing says otherwise: {found}");
    assert_eq!(found.matches(".md:").count(), 1, "one hit, as on disk: {found}");
}

#[test]
fn read_file_at_the_line_of_a_hit_returns_the_whole_paragraph_with_lines_around_it() {
    let r = project();
    for line in [serde_json::json!(73), serde_json::json!("73")] {
        let text = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC, "line": line}));
        assert!(text.contains("INICIO_DEL_PARRAFO") && text.contains("Nicole Fuentes") && text.contains("FIN_DEL_PARRAFO"), "{text}");
        assert!(text.contains("Línea 72:") && text.contains("Línea 74:"), "the lines around the hit come too: {text}");
        assert!(!text.contains("Línea 1:"), "it starts near the line, not at the top: {text}");
        assert!(text.contains(&format!("de {DOC_LINES}")), "it says which lines of how many: {text}");
    }
}

#[test]
fn a_read_that_is_cut_names_the_offset_that_continues_it_until_the_whole_file_was_read() {
    let r = project();
    let first = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC}));
    assert!(first.contains("Línea 1:") && !first.contains("Nicole"), "the first page stops before line 73: {first}");
    assert!(first.contains("[recortado]"), "{first}");
    assert!(first.len() > 9_000 && first.len() <= 12_000, "a page takes the room the step has for one result: {}", first.len());
    let mut all = first.clone();
    let mut offset = next(&first, "offset");
    assert!(offset.is_some(), "a cut read names its continuation: {first}");
    let mut pages = 1;
    while let Some(at) = offset {
        let at: u64 = at.parse().unwrap();
        let page = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC, "offset": at}));
        offset = next(&page, "offset");
        assert!(offset.as_ref().is_none_or(|n| n.parse::<u64>().unwrap() > at), "every page moves forward: {page}");
        all.push_str(&page);
        pages += 1;
        assert!(pages <= 6, "a 20 KiB document is read in a few pages");
    }
    for i in (1..=72).chain(74..DOC_LINES) { assert!(all.contains(&format!("Línea {i}:")), "line {i} was never returned"); }
    assert!(all.contains("Nicole Fuentes") && all.contains("ULTIMA_LINEA"), "the paragraph and the end were reached");
    assert!(!all.rsplit("### lookup").next().unwrap().contains("[recortado]"), "the last page is not cut");
}

#[test]
fn a_page_is_cut_to_the_room_the_step_has_and_still_names_its_continuation() {
    // An engine with little room left gives a small budget: the page shrinks to it instead of being clipped afterwards,
    // which would lose the notice that continues it.
    let r = project();
    let call = Call { tool: "read_file".into(), args: serde_json::json!({"folder": r.folder, "path": DOC}) };
    let ToolOutcome::Result(small) = r.aether.run_tool(&call, 3_000) else { panic!("read-only result required") };
    assert!(small.len() <= 3_000, "{}", small.len());
    assert!(small.contains("Línea 1:") && small.contains("[recortado]") && next(&small, "offset").is_some(), "{small}");
}

#[test]
fn a_small_file_reads_as_before_and_a_line_or_offset_past_the_end_is_refused_with_the_size() {
    let r = project();
    let small = local_read(&r, serde_json::json!({"folder": r.folder, "path": "notes.md"}));
    assert!(small.ends_with(")\nFOUND_ME in the notes\n\n\n"), "a file that fits has no header and no notice: {small:?}");
    let past = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC, "line": 500}));
    assert!(past.contains("refused") && past.contains(&format!("{DOC_LINES} líneas")), "{past}");
    let past = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC, "offset": 9_000_000}));
    assert!(past.contains("refused") && past.contains("caracteres"), "{past}");
    let secret = local_read(&r, serde_json::json!({"folder": r.folder, "path": ".env", "line": 1}));
    assert!(secret.contains("refused") && !secret.contains("líneas"), "a line does not open what the guards refuse: {secret}");
}

#[test]
fn a_file_larger_than_the_old_256_kib_limit_is_searched_and_read_to_its_end() {
    let r = project();
    let mut text = "relleno del historial de cambios del módulo\n".repeat(9_000);
    text.push_str("la última nota la firmó Nicole al cierre\n");
    assert!(text.len() > 256 * 1024);
    write(&r, "historial_grande.md", &text);
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "firmó nicole"}));
    assert!(found.contains("historial_grande.md:9001:") && found.contains("búsqueda terminada"), "{found}");
    let read = local_read(&r, serde_json::json!({"folder": r.folder, "path": "historial_grande.md", "line": 9001}));
    assert!(read.contains("la última nota la firmó Nicole al cierre") && read.contains("de 9001") && !read.contains("[recortado]"), "{read}");
}

#[test]
fn a_search_says_which_files_it_could_not_review_and_why() {
    let r = project();
    write(&r, "volcado_enorme.md", &format!("{}\nnicole al final\n", "relleno ".repeat(1_100_000)));
    std::fs::write(r.folder.join("plano.bin"), b"nicole\0binario").unwrap();
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "nicole"}));
    assert!(found.contains("búsqueda terminada con omisiones") && !found.contains("sin límites alcanzados"), "{found}");
    assert!(found.contains("volcado_enorme.md") && found.contains("de más de 8 MiB"), "the file that was too large is named with the reason: {found}");
    assert!(found.contains("plano.bin") && found.contains("que no son texto"), "the file that is not text is named with the reason: {found}");
    assert!(found.contains(".md:73:"), "what could be searched still was: {found}");
}

#[test]
fn a_search_with_more_hits_than_one_page_continues_where_it_stopped_and_loses_none() {
    let r = project();
    write(&r, "menciones.md", &(1..=150).map(|i| format!("mención {i:03} de nicole en el acta\n")).collect::<String>());
    let pages = search_all(&r, &r.folder, "nicole");
    assert!(pages.len() >= 3, "150 hits do not fit two pages: {}", pages.len());
    assert!(pages[0].contains("hay más") && pages.last().unwrap().contains("búsqueda terminada"), "{}", pages[0]);
    let all = pages.concat();
    for i in 1..=150 { assert_eq!(all.matches(&format!("mención {i:03} de nicole")).count(), 1, "hit {i} must come exactly once"); }
    assert_eq!(all.matches("Documentacion_Modulo_Estado_de_Pago_20261125.md:73:").count(), 1, "a file after the long one is still reached");
}

#[test]
fn a_search_over_more_entries_than_one_call_walks_continues_until_the_last_file() {
    let r = project();
    let folder = r.folder.join("muchos");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    for i in 0..2_050 { std::fs::write(folder.join(format!("archivo_{i:04}.txt")), "nada que ver\n").unwrap(); }
    std::fs::write(folder.join("sub").join("al_final.txt"), "aquí aparece nicole\n").unwrap();
    std::fs::write(folder.join("zz_ultimo.txt"), "y aquí nicole otra vez\n").unwrap();
    let pages = search_all(&r, &folder, "nicole");
    assert!(pages.len() >= 2 && pages[0].contains("búsqueda sin terminar") && pages[0].contains("2000 entradas"), "{}", pages[0]);
    let all = pages.concat();
    assert_eq!((all.matches("sub/al_final.txt:1:").count(), all.matches("zz_ultimo.txt:1:").count()), (1, 1), "{}", pages.last().unwrap());
    assert!(pages.last().unwrap().contains("búsqueda terminada"), "{}", pages.last().unwrap());
}

#[test]
fn a_search_reaches_a_file_many_folders_down() {
    let r = project();
    let deep = (1..=12).map(|i| format!("nivel{i}")).collect::<Vec<_>>().join("/");
    write(&r, &format!("{deep}/nota.md"), "en lo más hondo está nicole\n");
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "hondo está nicole"}));
    assert!(found.contains(&format!("{deep}/nota.md:1:")) && found.contains("búsqueda terminada"), "{found}");
}

#[test]
fn a_folder_with_more_entries_than_one_listing_names_the_skip_that_shows_the_rest() {
    let r = project();
    let folder = r.folder.join("entregas");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..230 { std::fs::write(folder.join(format!("entrega_{i:03}.md")), "x").unwrap(); }
    let mut all = String::new();
    let mut skip = Some("0".to_owned());
    let mut pages = 0;
    while let Some(at) = skip {
        let page = local_tool(&r, "list_dir", serde_json::json!({"folder": folder, "skip": at.parse::<u64>().unwrap()}));
        skip = next(&page, "skip");
        all.push_str(&page);
        pages += 1;
        assert!(pages <= 5, "{page}");
    }
    assert!(pages >= 3 && all.contains("de 230"), "230 entries are shown 100 at a time: {pages}");
    for i in 0..230 { assert_eq!(all.matches(&format!("entrega_{i:03}.md")).count(), 1, "entry {i} must be listed exactly once"); }
    // A folder that fits one listing reads as before: its names, nothing else.
    let small = local_tool(&r, "list_dir", serde_json::json!({"folder": r.folder, "path": "outputs"}));
    assert!(small.ends_with(")\nestado_de_pago/\n\n"), "{small:?}");
}

#[test]
fn the_rules_tell_aether_to_read_around_every_hit_and_to_keep_paging_instead_of_giving_up() {
    for phrase in [
        r#"{"tool":"read_file","args":{"folder":"...","path":"relative file","line":73}}"#,
        "A search fragment is only a pointer",
        "call read_file with \"line\" set to that hit's line number",
        "ends with [recortado]",
        "Never tell the user a file was cut or could not be confirmed while a continuation is offered",
        "naming the file and the reason the tool gave",
        "call search again with the \"after\" it names until it says «búsqueda terminada»",
        "names the \"skip\" to pass for the next ones",
        "«¿Cómo funciona X en este proyecto?» is answered from the code and the documents themselves",
        "keep reading over as many steps as it takes to explain the flow from end to end",
    ] {
        assert!(RULES.contains(phrase), "missing: {phrase}");
    }
    assert!(MAX_STEPS >= 20, "room to read across the files of a feature before answering");
}

/// odd/tasks/aether-haiku-latency-live-detection.md S3: World and the rules name a mechanism, the code says how it works.
#[test]
fn an_implementation_question_reads_the_code_even_when_world_or_the_rules_already_name_the_mechanism() {
    for phrase in [
        "<world>, project cards and these rules say what exists and what is allowed, never how it is built",
        "how a mechanism works or is implemented",
        "is never answered from them alone, even when they already name it: read the code",
        "AETHER and Radar themselves included, when their code is in a working root",
        "«¿cómo funcionan los frenos, los permisos o la auditoría de AETHER?»",
        "name where it lives (functions, constants, tables, files, the exact phrases the code checks)",
        "Search distinctive names first",
        "A document read this turn (README, docs) that explains the mechanism and names where it lives is enough",
    ] {
        assert!(RULES.contains(phrase), "missing: {phrase}");
    }
    // The shortcut keeps its words, and the implementation exception comes right after it.
    let shortcut = RULES.find("Answer without tools in this first turn only for").unwrap();
    let exception = RULES.find("never how it is built").unwrap();
    assert!(shortcut < exception && exception - shortcut < 400, "the exception sits next to the shortcut it limits");
}

/// S2: every step is a model call, so a step carries every independent call the model already knows it needs.
#[test]
fn the_rules_ask_for_independent_searches_and_reads_in_one_step() {
    assert!(RULES.contains("(at most 6 per step)"));
    assert!(RULES.contains("put every search and read you already know you need in the same step"));
    assert!(RULES.contains("never ask for a page or a session you already have"));
    assert_eq!(MAX_CALLS_PER_STEP, 6);
    // More calls in a step do not grow the prompt budget planned around a step's results.
    assert_eq!(context::TOOL_RESULTS_BYTES, 3 * context::TOOL_RESULT_BYTES);
}
