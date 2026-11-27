//! Answering a question about the user's own files: «¿dónde se menciona nicole en este proyecto y qué se dice?».
//! The observed failure: the only hit sat far into a long Markdown line of a long document, so the search
//! fragment stopped before the name and the read stopped before the line, with no way to ask for the rest.
use super::*;

const DOC: &str = "outputs/estado_de_pago/Documentacion_Modulo_Estado_de_Pago_20261125.md";
const DOC_LINES: usize = 113;

/// 72 ordinary lines (well past one page of a read), the paragraph on line 73 as ONE long line with the name far
/// from its start, then 40 more lines.
fn document() -> String {
    let mut text = String::new();
    for i in 1..=72 { text.push_str(&format!("Línea {i}: detalle del módulo Estado de Pago, validaciones del flujo y campos del formulario de aprobación.\n")); }
    text.push_str("INICIO_DEL_PARRAFO El flujo de aprobación del estado de pago ");
    text.push_str(&"recorre las etapas de borrador, revisión técnica y visado contable; ".repeat(5));
    text.push_str("la responsable del flujo es Nicole Fuentes, quien aprueba cada estado de pago antes de enviarlo a Finanzas porque firma como jefa de proyecto. FIN_DEL_PARRAFO\n");
    for i in 74..DOC_LINES { text.push_str(&format!("Línea {i}: anexos, bitácora de cambios y pendientes del módulo.\n")); }
    text.push_str("ULTIMA_LINEA del documento\n");
    text
}

fn project() -> Rig {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    let file = DOC.split('/').fold(r.folder.clone(), |p, part| p.join(part));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, document()).unwrap();
    r
}

/// The number a result gives after `"offset": `, when it offers a continuation.
fn next_offset(text: &str) -> Option<u64> {
    let rest = text.split_once("\"offset\": ")?.1;
    rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

#[test]
fn a_search_hit_far_into_a_long_line_shows_the_match_and_says_how_to_read_around_it() {
    let r = project();
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "nicole"}));
    assert!(found.contains("Documentacion_Modulo_Estado_de_Pago_20261125.md:73:"), "{found}");
    assert!(found.contains("la responsable del flujo es Nicole Fuentes, quien aprueba cada estado de pago"), "the fragment holds the match and what is said: {found}");
    assert!(found.contains("read_file") && found.contains("\"line\""), "the result says how to read the whole paragraph: {found}");
    assert!(found.contains("búsqueda terminada") && !found.contains("acotada"), "nothing was left out, so nothing says otherwise: {found}");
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
    let mut all = first.clone();
    let mut next = next_offset(&first);
    assert!(next.is_some(), "a cut read names its continuation: {first}");
    let mut pages = 1;
    while let Some(offset) = next {
        let page = local_read(&r, serde_json::json!({"folder": r.folder, "path": DOC, "offset": offset}));
        assert!(next_offset(&page).is_none_or(|n| n > offset), "every page moves forward: {page}");
        next = next_offset(&page);
        all.push_str(&page);
        pages += 1;
        assert!(pages <= 6, "a 12 KiB document is read in a few pages");
    }
    for i in (1..=72).chain(74..DOC_LINES) { assert!(all.contains(&format!("Línea {i}:")), "line {i} was never returned"); }
    assert!(all.contains("Nicole Fuentes") && all.contains("ULTIMA_LINEA"), "the paragraph and the end were reached");
    assert!(!all.rsplit("### lookup").next().unwrap().contains("[recortado]"), "the last page is not cut");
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
fn a_search_says_which_files_it_could_not_review_and_why() {
    let r = project();
    std::fs::write(r.folder.join("historial_grande.md"), format!("{}\nnicole al final\n", "relleno ".repeat(40_000))).unwrap();
    std::fs::write(r.folder.join("plano.bin"), b"nicole\0binario").unwrap();
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "nicole"}));
    assert!(found.contains("búsqueda acotada") && !found.contains("búsqueda terminada"), "{found}");
    assert!(found.contains("historial_grande.md") && found.contains("256 KiB"), "the file that was too large is named with the reason: {found}");
    assert!(found.contains("plano.bin") && found.contains("no son texto"), "the file that is not text is named with the reason: {found}");
    assert!(found.contains(".md:73:"), "what could be searched still was: {found}");

    let many = (1..=30).map(|i| format!("mención {i} de nicole\n")).collect::<String>();
    std::fs::write(r.folder.join("menciones.md"), many).unwrap();
    let found = local_tool(&r, "search", serde_json::json!({"folder": r.folder, "pattern": "nicole"}));
    assert!(found.contains("máximo de 20 aciertos"), "{found}");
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
    ] {
        assert!(RULES.contains(phrase), "missing: {phrase}");
    }
}
