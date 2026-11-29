//! Facts about the code of a named file checked by Radar itself, without the model (S8).
//!
//! A file review by a fast model missed defects the baseline found by reading the code with its tools, and invented
//! others. These checks run over the files the turn already read (the named file, the HTML and CSS around it) and find
//! what can be decided by reading alone: a function nothing calls, an id the script looks up that no page has, a CSS
//! variable nobody defines, an export of a name that does not exist, a key handler that a held key repeats. Each fact
//! names its line, so the answer can quote it and never has to guess it.
use std::collections::BTreeSet;

/// Facts listed at most: the answer is a review, not a lint report.
const MAX_FACTS: usize = 10;
/// Names that look like functions defined in a file but are run by the platform, never called by name.
const ENTRY_POINTS: [&str; 6] = ["main", "init", "start", "setup", "constructor", "render"];

/// The facts about `named` (a path) given every file read as (path, text). Empty for a file that is not a script.
pub(super) fn facts(named: &str, files: &[(String, String)]) -> Vec<String> {
    let ext = |p: &str| p.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !matches!(ext(named).as_str(), "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx") { return Vec::new(); }
    let Some(code) = joined(files, |p| p.eq_ignore_ascii_case(named)) else { return Vec::new() };
    let pages = joined(files, |p| matches!(ext(p).as_str(), "html" | "htm")).unwrap_or_default();
    let styles = joined(files, |p| ext(p) == "css").unwrap_or_default();
    let mut out = Vec::new();
    unused_functions(&code, &pages, &mut out);
    if !pages.is_empty() { missing_ids(&code, &pages, &mut out); }
    undefined_css_vars(&code, &format!("{styles}\n{pages}"), &mut out);
    missing_exports(&code, &mut out);
    unguarded_key_repeat(&code, &mut out);
    out.truncate(MAX_FACTS);
    out
}

/// A page `read_file` returned, with each line of the file numbered (`374| …`) from the first line its header names
/// (S8: a review counted lines by eye and cited about fifteen wrong ones in one answer). The header and the notes after
/// the text are left as they are.
pub(super) fn numbered(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut lines = text.split_inclusive('\n').peekable();
    // The lookup's own line (`### lookup 1 (read_file …)`) and the page header (`[líneas 41–80 de …]`) are not the file's.
    if lines.peek().is_some_and(|l| l.starts_with("### lookup ")) { out.push_str(lines.next().unwrap_or_default()); }
    let mut n = 1;
    if let Some(rest) = lines.peek().and_then(|l| l.strip_prefix("[líneas ")) {
        n = rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(1);
        out.push_str(lines.next().unwrap_or_default());
    }
    let body: Vec<&str> = lines.collect();
    let end = body.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    for (i, line) in body.iter().enumerate() {
        if i >= end || is_note(line) { out.push_str(line); continue; }
        out.push_str(&format!("{n}| {line}"));
        n += 1;
    }
    out
}

/// A line read_file adds around a file's text, never one of the file's own.
fn is_note(line: &str) -> bool {
    line.starts_with("### lookup ") || line.starts_with("[líneas ") || line.starts_with("…[recortado]") || line.starts_with("…[fin de lo")
}

/// Every read of the files `want` picks, pages in order, with the page headers read_file adds left out.
fn joined(files: &[(String, String)], want: impl Fn(&str) -> bool) -> Option<String> {
    let parts: Vec<&str> = files.iter().filter(|(p, _)| want(p)).map(|(_, t)| t.as_str()).collect();
    if parts.is_empty() { return None; }
    // Each page without its notes and the blank lines read_file ends it with, so a line number counts the file's lines.
    let mut all: Vec<&str> = Vec::new();
    for t in &parts {
        let lines: Vec<&str> = t.lines().filter(|l| !is_note(l)).collect();
        let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
        all.extend_from_slice(&lines[..end]);
    }
    Some(all.join("\n"))
}

fn line_of(code: &str, at: usize) -> usize { code[..at].matches('\n').count() + 1 }

fn ident(c: char) -> bool { c.is_alphanumeric() || c == '_' || c == '$' }

/// How many times `name` appears in `code` as a whole word.
fn uses(code: &str, name: &str) -> usize {
    code.match_indices(name).filter(|(i, _)| {
        let before = code[..*i].chars().next_back().is_none_or(|c| !ident(c));
        let after = code[i + name.len()..].chars().next().is_none_or(|c| !ident(c));
        before && after
    }).count()
}

/// `function name(` and `const name = (…) =>` / `const name = function`: the name and where it is defined.
fn functions(code: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for (i, _) in code.match_indices("function ") {
        if i > 0 && code[..i].chars().next_back().is_some_and(ident) { continue; }
        let name: String = code[i + 9..].chars().take_while(|c| ident(*c)).collect();
        if !name.is_empty() { out.push((name, i)); }
    }
    for decl in ["const ", "let ", "var "] {
        for (i, _) in code.match_indices(decl) {
            if i > 0 && code[..i].chars().next_back().is_some_and(ident) { continue; }
            let rest = &code[i + decl.len()..];
            let name: String = rest.chars().take_while(|c| ident(*c)).collect();
            let after = rest[name.len()..].trim_start();
            let Some(value) = after.strip_prefix('=') else { continue };
            let value = value.trim_start();
            let arrow = value.starts_with("function") || value.starts_with("async ") || (value.starts_with('(') && value.split_once('\n').map_or(value, |(l, _)| l).contains("=>"));
            if !name.is_empty() && arrow { out.push((name, i)); }
        }
    }
    out
}

/// A function the script never names again, nor a page read (`onclick="restart()"`).
fn unused_functions(code: &str, pages: &str, out: &mut Vec<String>) {
    for (name, at) in functions(code) {
        if ENTRY_POINTS.contains(&name.as_str()) || uses(code, &name) > 1 || uses(pages, &name) > 0 { continue; }
        out.push(format!("`{name}` (línea {}) se define y nada en el archivo lo llama ni lo exporta.", line_of(code, at)));
    }
}

/// `getElementById('x')` and `querySelector('#x')` against the `id="x"` of the pages read.
fn missing_ids(code: &str, pages: &str, out: &mut Vec<String>) {
    let ids: BTreeSet<String> = ["id=\"", "id='"].iter().flat_map(|open| pages.match_indices(open).map(move |(i, _)| {
        pages[i + open.len()..].chars().take_while(|c| *c != '"' && *c != '\'').collect::<String>()
    })).collect();
    let mut seen = BTreeSet::new();
    for (call, prefix) in [("getElementById(", ""), ("querySelector(", "#")] {
        for (i, _) in code.match_indices(call) {
            let rest = &code[i + call.len()..];
            let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else { continue };
            let Some(inner) = rest[1..].strip_prefix(prefix) else { continue };
            let id: String = inner.chars().take_while(|c| *c != quote).collect();
            if id.is_empty() || !id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') || ids.contains(&id) || !seen.insert(id.clone()) { continue; }
            out.push(format!("`{call}'{prefix}{id}')` (línea {}) busca un id que ningún HTML leído tiene: devuelve null.", line_of(code, i)));
        }
    }
}

/// `var(--x)` used in the script with no `--x:` in the styles or pages read.
fn undefined_css_vars(code: &str, styles: &str, out: &mut Vec<String>) {
    if styles.trim().is_empty() { return; }
    let mut seen = BTreeSet::new();
    for (i, _) in code.match_indices("var(--") {
        let name: String = code[i + 4..].chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
        if name.len() < 4 || styles.contains(&format!("{name}:")) || !seen.insert(name.clone()) { continue; }
        out.push(format!("`var({name})` (línea {}) usa una variable CSS que ningún estilo leído define.", line_of(code, i)));
    }
}

/// `module.exports = { a, b }` naming something the file never defines.
fn missing_exports(code: &str, out: &mut Vec<String>) {
    let Some(at) = code.find("module.exports") else { return };
    let Some(open) = code[at..].find('{').map(|o| at + o) else { return };
    let Some(close) = code[open..].find('}').map(|c| open + c) else { return };
    for item in code[open + 1..close].split(',') {
        let name: String = item.split(':').next_back().unwrap_or_default().trim().chars().take_while(|c| ident(*c)).collect();
        if !name.is_empty() && uses(code, &name) <= 1 {
            out.push(format!("`module.exports` (línea {}) exporta `{name}`, que el archivo no define.", line_of(code, at)));
        }
    }
}

/// A `keydown` handler in a file that never reads `.repeat`: holding a key fires its action again and again.
fn unguarded_key_repeat(code: &str, out: &mut Vec<String>) {
    let Some(at) = code.find("'keydown'").or_else(|| code.find("\"keydown\"")) else { return };
    if code.contains(".repeat") { return; }
    out.push(format!("El manejador de `keydown` (línea {}) nunca mira `event.repeat`: una tecla mantenida repite su acción (por ejemplo, pausa o caída directa).", line_of(code, at)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(js: &str, html: &str, css: &str) -> Vec<(String, String)> {
        vec![("game.js".into(), js.into()), ("index.html".into(), html.into()), ("styles.css".into(), css.into())]
    }

    #[test]
    fn a_function_nothing_calls_an_id_no_page_has_and_an_undefined_css_variable_are_found_with_their_lines() {
        let js = "const board = document.getElementById('board');\nconst score = document.querySelector('#puntos');\nfunction drawPiece() {}\nfunction tick() { draw(); }\nfunction draw() {}\ntick();\nel.style.color = 'var(--acento)';\n";
        let found = facts("game.js", &files(js, "<canvas id=\"board\"></canvas>", ":root { --fondo: #000; }"));
        assert!(found.iter().any(|f| f.starts_with("`drawPiece` (línea 3)")), "{found:?}");
        assert!(!found.iter().any(|f| f.contains("`tick`") || f.contains("`draw`")), "called ones are fine: {found:?}");
        assert!(found.iter().any(|f| f.contains("'#puntos'") && f.contains("línea 2")), "{found:?}");
        assert!(!found.iter().any(|f| f.contains("'board'")), "an id the page has: {found:?}");
        assert!(found.iter().any(|f| f.contains("var(--acento)") && f.contains("línea 7")), "{found:?}");
    }

    #[test]
    fn an_export_of_a_missing_name_and_a_key_handler_without_repeat_are_found_and_guarded_code_is_not() {
        let js = "function move() {}\nmove();\ndocument.addEventListener('keydown', (e) => { if (e.key === 'p') pause(); });\nmodule.exports = { move, rotate };\n";
        let found = facts("game.js", &files(js, "", ""));
        assert!(found.iter().any(|f| f.contains("exporta `rotate`")), "{found:?}");
        assert!(!found.iter().any(|f| f.contains("exporta `move`")), "{found:?}");
        assert!(found.iter().any(|f| f.contains("`keydown` (línea 3)")), "{found:?}");
        let guarded = "document.addEventListener('keydown', (e) => { if (e.repeat) return; });\n";
        assert!(facts("game.js", &files(guarded, "", "")).is_empty());
    }

    #[test]
    fn a_read_page_is_numbered_from_the_line_its_header_names_and_its_notes_are_not() {
        assert_eq!(numbered("let a = 1;\nlet b = 2;\n"), "1| let a = 1;\n2| let b = 2;\n");
        let page = "[líneas 41–42 de 90 · caracteres 900–940 de 2000]\nfunction tick() {\n}\n…[recortado] Quedan 1060 caracteres: llama otra vez a read_file con \"offset\": 940 para seguir leyendo.";
        assert_eq!(numbered(page), "[líneas 41–42 de 90 · caracteres 900–940 de 2000]\n41| function tick() {\n42| }\n…[recortado] Quedan 1060 caracteres: llama otra vez a read_file con \"offset\": 940 para seguir leyendo.");
        // As the dispatch gives it: the lookup's own line first and blank lines after the text, neither numbered.
        assert_eq!(numbered("### lookup 1 (read_file C:/p › game.js)\nlet a;\nlet b;\n\n\n"), "### lookup 1 (read_file C:/p › game.js)\n1| let a;\n2| let b;\n\n\n");
        let found = facts("game.js", &[("game.js".into(), "### lookup 1 (read_file C:/p › game.js)\nlet a;\nfunction lonely() {}\n\n".into())]);
        assert_eq!(found, ["`lonely` (línea 2) se define y nada en el archivo lo llama ni lo exporta."], "a fact's line counts the file's lines");
    }

    #[test]
    fn only_a_script_is_checked_and_page_headers_of_a_read_are_left_out() {
        assert!(facts("styles.css", &files("", "", "a{}")).is_empty());
        let paged = "[líneas 1–2 de 2 · caracteres 0–20 de 20]\nfunction lonely() {}\n";
        assert_eq!(facts("game.js", &[("game.js".into(), paged.into())]), ["`lonely` (línea 1) se define y nada en el archivo lo llama ni lo exporta."]);
    }
}

