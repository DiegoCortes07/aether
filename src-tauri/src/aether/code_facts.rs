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
    let data = joined(files, |p| ext(p) == "json").unwrap_or_default();
    let mut out = Vec::new();
    let everything: String = files.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("
");
    undefined_calls(&code, &everything, &mut out);
    unused_functions(&code, &pages, &mut out);
    if !pages.is_empty() { missing_ids(&code, &pages, &mut out); }
    undefined_css_vars(&code, &format!("{styles}\n{pages}"), &mut out);
    missing_exports(&code, &mut out);
    unguarded_key_repeat(&code, &mut out);
    keys_ignore_pause(&code, &mut out);
    leftover_markers(&code, &mut out);
    reduce_without_start(&code, &mut out);
    try_around_drawing(&code, &mut out);
    catch_around_drawing(&code, &mut out);
    fixed_currency(&code, &data, &mut out);
    unescaped_html(&code, &mut out);
    json_without_ok(&code, &mut out);
    max_of_spread(&code, &mut out);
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

/// Names a script calls bare that no file read defines, nor names any other way (a parameter, an import, a
/// destructured binding): calling one throws a ReferenceError (S10: a game calling `spawnPiece` it never wrote).
const GLOBALS: &[&str] = &["getComputedStyle", "matchMedia", "encodeURI", "decodeURI", "atob", "btoa", "addEventListener", "removeEventListener", "dispatchEvent", "requestIdleCallback", "scrollTo", "postMessage", "setImmediate", "getSelection", "open", "close", "print", "escape", "unescape", "eval", "RegExp", "Function", "Proxy", "Image", "Audio", "setTimeout", "setInterval", "clearTimeout", "clearInterval", "requestAnimationFrame", "cancelAnimationFrame", "parseInt", "parseFloat", "isNaN", "isFinite", "Number", "String", "Boolean", "Array", "Object", "Date", "fetch", "alert", "confirm", "prompt", "structuredClone", "queueMicrotask", "encodeURIComponent", "decodeURIComponent", "Symbol", "Promise", "Error", "BigInt", "require", "import", "if", "for", "while", "switch", "catch", "return", "typeof", "super", "with", "function"];

fn undefined_calls(code: &str, everything: &str, out: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::new();
    // Calls are looked for in the code alone; a definition or other mention anywhere in the text counts.
    let code = &code_only(code);
    for (i, _) in code.match_indices('(') {
        let name: String = code[..i].chars().rev().take_while(|c| ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        if name.len() < 3 || name.chars().next().is_some_and(|c| c.is_ascii_digit()) || GLOBALS.contains(&name.as_str()) || seen.contains(&name) { continue; }
        let start = i - name.len();
        let before = code[..start].trim_end();
        if before.ends_with('.') || before.ends_with("?.") || before.ends_with("new") || before.ends_with("function") || before.ends_with("async") { continue; }
        // A method or function definition: `name(args) {`.
        if call_args(code, i).is_some_and(|(inside, _)| code[i + inside.len() + 2..].trim_start().starts_with('{')) { continue; }
        seen.push(name.clone());
        // Named anywhere other than as a bare call: defined, a parameter, imported, a property.
        let other = everything.match_indices(name.as_str()).any(|(j, _)| {
            let b = everything[..j].chars().next_back().is_none_or(|c| !ident(c));
            let after = &everything[j + name.len()..];
            let a = after.chars().next().is_none_or(|c| !ident(c));
            b && a && !after.starts_with('(')
        });
        if other || functions(everything).iter().any(|(n, _)| *n == name) { continue; }
        out.push(format!("`{name}` se llama (línea {}) y ningún archivo leído lo define: al llegar ahí lanza ReferenceError.", line_of(code, start)));
        if out.len() >= 3 { break; }
    }
}

/// `code` with the text of its strings and comments blanked (same length, lines kept): a call written inside a CSS
/// string (`"rgba(0,0,0,.5)"`) or a comment is no call.
fn code_only(code: &str) -> String {
    let (mut out, mut quote, mut line_comment, mut block_comment) = (String::with_capacity(code.len()), None::<char>, false, false);
    let mut chars = code.chars().peekable();
    let pad = |out: &mut String, c: char| if c == '\n' { out.push('\n') } else { out.push_str(&" ".repeat(c.len_utf8())) };
    while let Some(c) = chars.next() {
        if line_comment { if c == '\n' { line_comment = false; } pad(&mut out, c); continue; }
        if block_comment {
            if c == '*' && chars.peek() == Some(&'/') { chars.next(); block_comment = false; out.push_str("  "); } else { pad(&mut out, c); }
            continue;
        }
        if let Some(q) = quote {
            if c == '\\' { out.push(' '); if let Some(n) = chars.next() { pad(&mut out, n); } continue; }
            if c == q { quote = None; out.push(c); } else { pad(&mut out, c); }
            continue;
        }
        match c {
            '"' | '\'' | '`' => { quote = Some(c); out.push(c); }
            '/' if chars.peek() == Some(&'/') => { chars.next(); line_comment = true; out.push_str("  "); }
            '/' if chars.peek() == Some(&'*') => { chars.next(); block_comment = true; out.push_str("  "); }
            // A regular expression (`/[&<>"']/g`): after an operator or an opening, never after a value.
            '/' if out.trim_end().chars().next_back().is_none_or(|p| "(,=:[!&|?{};+-*%<>~^".contains(p)) || out.trim_end().ends_with("return") => {
                out.push(c);
                let mut class = false;
                while let Some(r) = chars.next() {
                    if r == '\\' { out.push(' '); if let Some(n) = chars.next() { pad(&mut out, n); } continue; }
                    if r == '\n' { out.push(r); break; }
                    if r == '[' { class = true; } else if r == ']' { class = false; } else if r == '/' && !class { out.push(r); break; }
                    pad(&mut out, r);
                }
            }
            _ => out.push(c),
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

/// The arguments of the call whose `(` is at `open`: the text up to its matching `)`, and how many arguments it has at
/// its own depth (commas inside nested calls, arrows and literals do not count).
fn call_args(code: &str, open: usize) -> Option<(&str, usize)> {
    let (mut depth, mut args, mut quote) = (0i32, 1usize, None::<char>);
    for (i, c) in code[open..].char_indices() {
        if let Some(q) = quote { if c == q { quote = None; } continue; }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => { depth -= 1; if depth == 0 { return Some((&code[open + 1..open + i], args)); } }
            ',' if depth == 1 => args += 1,
            _ => {}
        }
    }
    None
}

/// `.reduce(fn)` with no start value: on an empty list it throws a TypeError.
fn reduce_without_start(code: &str, out: &mut Vec<String>) {
    for (i, _) in code.match_indices(".reduce(") {
        let Some((_, args)) = call_args(code, i + 7) else { continue };
        if args == 1 { out.push(format!("`.reduce(…)` (línea {}) no tiene valor inicial: con una lista vacía lanza TypeError.", line_of(code, i))); }
    }
}

/// A `try` whose body draws (a `render…`/`draw…`/`pintar…`/`dibujar…` call) and whose `catch` speaks of loading: a
/// drawing bug is reported to the user as a failed load.
fn try_around_drawing(code: &str, out: &mut Vec<String>) {
    for (i, _) in code.match_indices("try {") {
        let Some((body, _)) = call_args(code, i + 4) else { continue };
        let draws = DRAW_WORDS.iter().any(|w| body.match_indices(w).any(|(j, _)| body[j..].chars().take_while(|c| ident(*c)).count() > 0 && body[j..].contains('(')));
        let after = &code[i + 4 + body.len()..];
        let Some(catch) = after.find("catch").filter(|c| *c < 40) else { continue };
        let handler: String = after[catch..].chars().take(300).collect::<String>().to_lowercase();
        if draws && LOAD_WORDS.iter().any(|w| handler.contains(w)) {
            out.push(format!("El `try` de la línea {} también envuelve el dibujo: un fallo al pintar se muestra como un error de carga.", line_of(code, i)));
        }
    }
}

/// Words a failed load is reported with, and calls that draw.
const LOAD_WORDS: [&str; 4] = ["carg", "load", "fetch", "data.json"];
const DRAW_WORDS: [&str; 5] = ["render", "draw", "pintar", "dibujar", "renderizar"];

/// `name().catch(…)` whose handler speaks of loading while `name` also draws: a drawing bug is reported as a failed load
/// (S8, f18: the promise form the `try` check did not see).
fn catch_around_drawing(code: &str, out: &mut Vec<String>) {
    for (i, _) in code.match_indices(").catch(") {
        let name: String = code[..i].chars().rev().skip_while(|c| *c == '(').take_while(|c| ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        if name.is_empty() { continue; }
        let handler: String = code[i..].chars().take(300).collect::<String>().to_lowercase();
        if !LOAD_WORDS.iter().any(|w| handler.contains(w)) { continue; }
        let Some(def) = code.find(&format!("function {name}(")).and_then(|d| code[d..].find('{').map(|b| d + b)) else { continue };
        let Some((body, _)) = call_args(code, def) else { continue };
        if DRAW_WORDS.iter().any(|w| body.contains(&format!("{w}")) && body.contains('(')) {
            out.push(format!("`{name}().catch(…)` (línea {}) atrapa también el dibujo que hace `{name}`: un fallo al pintar se muestra como un error de carga.", line_of(code, i)));
        }
    }
}

/// A currency written in the code (`currency: 'USD'`) while the data read names its own (`"moneda"`, `"currency"`).
fn fixed_currency(code: &str, data: &str, out: &mut Vec<String>) {
    if !["\"moneda\"", "\"currency\""].iter().any(|k| data.contains(k)) { return; }
    for key in ["currency: '", "currency: \"", "currency:'", "currency:\""] {
        if let Some(i) = code.find(key) {
            let value: String = code[i + key.len()..].chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if value.len() == 3 {
                out.push(format!("`currency: '{value}'` (línea {}) fija la moneda aunque los datos leídos traen la suya.", line_of(code, i)));
                return;
            }
        }
    }
}

/// `innerHTML` built from interpolated values: the data goes in as markup, unescaped.
fn unescaped_html(code: &str, out: &mut Vec<String>) {
    for (i, _) in code.match_indices("innerHTML") {
        let rest = code[i + 9..].trim_start();
        let Some(value) = rest.strip_prefix("+=").or_else(|| rest.strip_prefix('=').filter(|r| !r.starts_with('='))) else { continue };
        let value: String = value.chars().take_while(|c| *c != ';' && *c != '\n').collect();
        if value.contains("${") || value.contains("\" +") || value.contains("' +") {
            out.push(format!("`innerHTML` (línea {}) recibe valores interpolados sin escapar: un texto con `<` se vuelve marcado.", line_of(code, i)));
            return;
        }
    }
}

/// `fetch(…)` read with `.json()` and no `response.ok` check: a 404 page is parsed as JSON and fails with a confusing message.
fn json_without_ok(code: &str, out: &mut Vec<String>) {
    let Some(at) = code.find("fetch(") else { return };
    if !code.contains(".json()") || code.contains(".ok") || code.contains(".status") { return; }
    out.push(format!("`fetch` (línea {}) lee `.json()` sin mirar `response.ok`: un 404 se intenta leer como JSON y el error no dice qué faltó.", line_of(code, at)));
}

/// `Math.max(...list)` / `Math.min(...list)` with the list alone: an empty one gives `-Infinity` / `Infinity`. A second
/// argument (`Math.max(...list, 1)`) is the guard, and is fine.
fn max_of_spread(code: &str, out: &mut Vec<String>) {
    for call in ["Math.max(...", "Math.min(..."] {
        let alone = code.match_indices(call).find(|(i, _)| call_args(code, i + 8).is_some_and(|(_, args)| args == 1));
        if let Some((i, _)) = alone {
            let empty = if call.contains("max") { "-Infinity" } else { "Infinity" };
            out.push(format!("`{}…)` (línea {}) con una lista vacía da {empty}.", &call[..call.len() - 3], line_of(code, i)));
        }
    }
}

/// A file with a pause flag whose `keydown` handler never reads it, nor do the moves it calls: moving, rotating or
/// dropping still works while paused (S10: the defect the baseline found most often in the live reviews).
fn keys_ignore_pause(code: &str, out: &mut Vec<String>) {
    let Some(flag) = ["paused", "isPaused", "pausado"].into_iter().find(|f| uses(code, f) > 0) else { return };
    let Some(at) = code.find("'keydown'").or_else(|| code.find("\"keydown\"")) else { return };
    let start = code[..at].rfind("addEventListener").map_or(at, |s| s);
    let Some((args, _)) = call_args(code, start + code[start..].find('(').unwrap_or(0)) else { return };
    // Read in a condition (`if (paused) return`, `&& !paused`), not only set (`paused = !paused`).
    let checks = |body: &str| { let b: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        [format!("if({flag}"), format!("if(!{flag}"), format!("{flag}&&"), format!("{flag}||"), format!("&&!{flag}"), format!("||{flag}"), format!("{flag})return"), format!("{flag}?")].iter().any(|p| b.contains(p.as_str())) };
    // The handler written inline, or the one it names (`addEventListener('keydown', onKey)`).
    let named = args.split_once(',').map(|(_, h)| h.trim()).filter(|h| !h.is_empty() && h.chars().all(|c| ident(c) || c == '.'));
    let mut bodies: Vec<String> = match named {
        Some(name) => definitions(code, name.rsplit('.').next().unwrap_or(name)),
        None => vec![args.to_owned()],
    };
    // What it calls, two calls deep: a move may check the flag itself. Any call whose definition is not found leaves it
    // unknown, and an unknown is never reported.
    let mut seen: Vec<String> = Vec::new();
    if bodies.is_empty() { return; }
    for _ in 0..3 {
        if bodies.is_empty() { break; }
        if bodies.iter().any(|b| checks(b)) { return; }
        let mut next = Vec::new();
        for body in &bodies {
            for (i, _) in body.match_indices('(') {
                let name: String = body[..i].chars().rev().take_while(|c| ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
                if name.len() < 3 || GLOBALS.contains(&name.as_str()) || seen.contains(&name) { continue; }
                let method = body[..i - name.len()].trim_end().ends_with('.');
                seen.push(name.clone());
                let found = definitions(code, &name);
                if found.is_empty() && method && !KNOWN_METHODS.contains(&name.as_str()) { return; }
                next.extend(found);
            }
        }
        bodies = next;
    }
    if bodies.is_empty() {
        out.push(format!("El manejador de `keydown` (línea {}) nunca mira `{flag}`, ni las funciones que llama: mover, girar o bajar la pieza funciona en pausa.", line_of(code, at)));
    }
}

/// Markers a draft leaves in its comments (`// @@PIECES@@`, `TODO`, `FIXME`): parts still to fill or to clean up
/// (S10: the baseline found them in two live reviews AETHER missed).
fn leftover_markers(code: &str, out: &mut Vec<String>) {
    let mut lines = Vec::new();
    for (n, line) in code.lines().enumerate() {
        let Some(comment) = line.find("//").map(|c| &line[c..]).or_else(|| line.trim_start().starts_with('*').then_some(line)) else { continue };
        let at = comment.find("@@").filter(|i| comment[i + 2..].contains("@@"));
        if at.is_some() || ["TODO", "FIXME", "XXX"].iter().any(|w| comment.contains(w)) { lines.push(n + 1); }
    }
    if lines.is_empty() { return; }
    let shown: Vec<String> = lines.iter().take(4).map(|n| n.to_string()).collect();
    out.push(format!("Quedan marcadores de borrador en comentarios (línea{} {}): partes por completar o por limpiar.", if lines.len() > 1 { "s" } else { "" }, shown.join(", ")));
}

/// Methods of the platform a handler calls (`e.preventDefault()`, `keys.includes(…)`): never the game's own.
const KNOWN_METHODS: &[&str] = &["preventDefault", "stopPropagation", "includes", "indexOf", "toLowerCase", "toUpperCase", "push", "pop", "has", "get", "set", "add", "delete", "forEach", "map", "filter", "some", "every", "find", "log", "warn", "error", "contains", "toggle", "remove", "querySelector", "getElementById", "focus", "blur", "startsWith", "endsWith", "trim"];

/// The bodies of every definition of `name`: `function name(…) {`, a method `name(…) {`, `name = (…) => {`,
/// `name = function (…) {` and `name: function (…) {`.
fn definitions(code: &str, name: &str) -> Vec<String> {
    let plain = code_only(code);
    let mut out = Vec::new();
    for (i, _) in plain.match_indices(name) {
        if plain[..i].chars().next_back().is_some_and(ident) { continue; }
        let after = &plain[i + name.len()..];
        if after.chars().next().is_some_and(ident) { continue; }
        let rest = after.trim_start();
        let open = if rest.starts_with('(') {
            // `name(…) {`: a definition, not a call.
            let paren = i + name.len() + (after.len() - rest.len());
            let Some((inside, _)) = call_args(code, paren) else { continue };
            let end = paren + inside.len() + 2;
            if !plain[end.min(plain.len())..].trim_start().starts_with('{') || plain[..i].trim_end().ends_with('.') { continue; }
            end + plain[end..].find('{').unwrap_or(0)
        } else if rest.starts_with('=') && !rest.starts_with("==") || rest.starts_with(':') {
            let head: String = rest.chars().take(120).collect();
            if !(head.contains("=>") || head.contains("function")) { continue; }
            let Some(brace) = head.find('{') else { continue };
            i + name.len() + (after.len() - rest.len()) + brace
        } else { continue };
        if let Some((body, _)) = call_args(code, open) { out.push(body.to_owned()); }
    }
    out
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
    fn the_edge_inputs_and_hidden_errors_a_dashboard_review_names_are_found_and_guarded_code_is_not() {
        let js = "async function init() {\n  try {\n    const res = await fetch('data.json');\n    const data = await res.json();\n    render(data);\n  } catch (e) {\n    status.textContent = 'No se pudieron cargar los datos';\n  }\n}\nfunction total(rows) { return rows.reduce((a, r) => a + r.ventas); }\nfunction top(rows) { return Math.max(...rows.map(r => r.ventas)); }\nfunction render(d) { tabla.innerHTML = `<td>${d.region}</td>`; }\ninit();\n";
        let found = facts("app.js", &[("app.js".into(), js.into())]);
        let has = |needle: &str, line: usize| found.iter().any(|f| f.contains(needle) && f.contains(&format!("línea {line}")));
        assert!(has("valor inicial", 10), "{found:?}");
        assert!(has("también envuelve el dibujo", 2), "{found:?}");
        assert!(has("`innerHTML`", 12), "{found:?}");
        assert!(has("`fetch`", 3), "{found:?}");
        assert!(has("-Infinity", 11), "{found:?}");
        let guarded = "async function init() {\n  const res = await fetch('data.json');\n  if (!res.ok) throw new Error(res.status);\n  const data = await res.json();\n  try { parse(data); } catch (e) { status.textContent = 'No se pudieron cargar'; }\n  render(data);\n}\nfunction total(rows) { return rows.reduce((a, r) => a + r.ventas, 0); }\nfunction top(rows) { return Math.max(...rows.map(r => r.ventas), 1); }\nfunction render(d) { tabla.textContent = d.region; }\ninit();\nrender;\nparse;\ntotal;\ntop;\n";
        assert!(facts("app.js", &[("app.js".into(), guarded.into())]).is_empty(), "{:?}", facts("app.js", &[("app.js".into(), guarded.into())]));
    }

    #[test]
    fn a_promise_catch_around_drawing_and_a_fixed_currency_are_found_and_their_guarded_forms_are_not() {
        let js = "async function iniciar() {\n  const d = await cargar();\n  renderTabla(d);\n}\niniciar().catch(() => { estado.textContent = 'No se pudo cargar data.json'; });\nconst fmt = new Intl.NumberFormat('es-ES', { style: 'currency', currency: 'USD' });\nfmt;\ncargar;\nrenderTabla;\n";
        let files = vec![("app.js".to_owned(), js.to_owned()), ("data.json".to_owned(), "{\"moneda\": \"CLP\", \"registros\": []}".to_owned())];
        let found = facts("app.js", &files);
        assert!(found.iter().any(|f| f.starts_with("`iniciar().catch(…)` (línea 5)")), "{found:?}");
        assert!(found.iter().any(|f| f.starts_with("`currency: 'USD'` (línea 6)")), "{found:?}");
        // The currency is the data's own (or the data names none), and the catch guards only the load.
        let guarded = "async function iniciar() {\n  const d = await cargar();\n  return d;\n}\niniciar().catch(() => { estado.textContent = 'No se pudo cargar'; });\nconst fmt = new Intl.NumberFormat('es-ES', { style: 'currency', currency: 'USD' });\nfmt;\ncargar;\n";
        assert!(facts("app.js", &[("app.js".into(), guarded.into()), ("data.json".into(), "{\"registros\": []}".into())]).is_empty());
    }

    #[test]
    fn a_call_to_a_function_no_file_defines_is_found_and_parameters_methods_and_globals_are_not() {
        let code = "const board = [];
function init() { spawnPiece(); setTimeout(tick, 10); draw(board); }
function draw(b) { b.forEach((r) => paint(r)); }
function apply(cb) { cb(1); }
const game = { start() { this.reset(); }, reset() {} };
function paint(r) {}
init();
";
        let found = facts("game.js", &[("game.js".into(), code.into())]);
        assert!(found.iter().any(|f| f.contains("`spawnPiece` se llama (línea 2)")), "{found:?}");
        assert!(found.iter().all(|f| !f.contains("`tick` se llama") && !f.contains("`cb` se llama") && !f.contains("`start` se llama") && !f.contains("`setTimeout`")), "{found:?}");
        // Defined in another script the page loads: no fact.
        let other = facts("game.js", &[("game.js".into(), code.into()), ("pieces.js".into(), "function spawnPiece() {}".into())]);
        assert!(other.iter().all(|f| !f.contains("spawnPiece")), "{other:?}");
        // A call inside a string or after a regular expression with a quote in it is no call, and a later definition counts.
        let tricky = "const esc = (s) => s.replace(/[&<>\"']/g, (c) => c);\nel.style.background = 'rgba(0,0,0,.5)';\nwindow.addEventListener('resize', debounce(draw, 200));\nfunction draw() {}\nfunction debounce(f, ms) { return f; }\n";
        let marked = facts("game.js", &[("game.js".into(), "const a = 1;\n// @@PIECES@@\nconst b = 2; // TODO: score\nconst url = 'http://x'; \n".into())]);
        assert!(marked.iter().any(|f| f.contains("marcadores de borrador") && f.contains("líneas 2, 3")), "{marked:?}");
        let quiet = facts("app.js", &[("app.js".into(), tricky.into())]);
        assert!(quiet.iter().all(|f| !f.contains("ReferenceError")), "{quiet:?}");
    }

    #[test]
    fn a_key_handler_that_ignores_the_pause_flag_is_found_and_one_whose_moves_check_it_is_not() {
        let open = "let paused = false;\nfunction move(dx) { x += dx; }\ndocument.addEventListener('keydown', (e) => { if (e.repeat) return; if (e.key === 'ArrowLeft') move(-1); if (e.key === 'p') paused = !paused; });\n";
        // A handler that only toggles the flag, while its moves never check it, is the defect too.
        assert!(facts("game.js", &[("game.js".into(), open.into())]).iter().any(|f| f.contains("nunca mira `paused`")));
        let ignores = "let paused = false;\nfunction move(dx) { x += dx; }\nfunction toggle() { paused = !paused; }\ndocument.addEventListener('keydown', (e) => { if (e.repeat) return; if (e.key === 'ArrowLeft') move(-1); if (e.key === 'p') toggle(); });\n";
        let found = facts("game.js", &[("game.js".into(), ignores.into())]);
        assert!(found.iter().any(|f| f.contains("nunca mira `paused`") && f.contains("línea 4")), "{found:?}");
        let guarded = "let paused = false;\nfunction move(dx) { if (paused) return; x += dx; }\nfunction toggle() { paused = !paused; }\ndocument.addEventListener('keydown', (e) => { if (e.repeat) return; if (e.key === 'ArrowLeft') move(-1); if (e.key === 'p') toggle(); });\n";
        assert!(facts("game.js", &[("game.js".into(), guarded.into())]).iter().all(|f| !f.contains("funciona en pausa")), "a move that checks the flag guards it");
        // A class whose methods check it, called from a named handler: guarded (the false claim of q5-agy).
        let class = "class Game {\n  constructor() { this.isPaused = false; }\n  move(dx) { if (this.gameOver || this.isPaused) return; this.x += dx; }\n  togglePause() { this.isPaused = !this.isPaused; }\n}\nconst game = new Game();\nfunction onKey(e) { if (e.key === 'ArrowLeft') game.move(-1); if (e.key === 'p') game.togglePause(); }\ndocument.addEventListener('keydown', onKey);\n";
        assert!(facts("game.js", &[("game.js".into(), class.into())]).iter().all(|f| !f.contains("funciona en pausa")), "{:?}", facts("game.js", &[("game.js".into(), class.into())]));
        // A method it calls that no file defines: unknown, never reported.
        let unknown = "let paused = false;\ndocument.addEventListener('keydown', (e) => { engine.step(); });\n";
        assert!(facts("game.js", &[("game.js".into(), unknown.into())]).iter().all(|f| !f.contains("funciona en pausa")));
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
