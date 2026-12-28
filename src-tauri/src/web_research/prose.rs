//! What a model or a page wrote about public sources, made safe to show.
//!
//! The rule is unchanged: a link reaches the chat only from the search result, never from this text. What changed is the
//! price of a slip. One stray address, citation mark or unusual symbol used to discard a whole answer and leave a bare
//! list of links; now only the sentence that carries the address goes, and marks that are only decoration are undone.
//! Nothing here adds a word, and a figure is never changed: a character that means something is kept or written in its
//! plain form («−18» as «-18»), because deleting it would turn a correct figure into a wrong one.
use std::collections::HashSet;
use std::sync::LazyLock;

pub(crate) const MAX_PROSE_BYTES: usize = 16_000;
/// After something was removed, fewer words than this say nothing by themselves («Ver enlace»).
const MIN_KEPT_WORDS: usize = 4;
const MAX_LINK_LABEL_CHARS: usize = 300;

/// One printed call object (`{"tool":...}` or `{"name":...,"args"|"arguments"|"input"|"parameters":...}`),
/// scoped to `{...}` spans so ordinary technical prose quoting a key name (`"tool":`) is not wiped.
pub(crate) fn prints_one_call(text: &str) -> bool {
    let normalized = text.replace('\'', "\"").replace("\\\"", "\"");
    let bytes = normalized.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let mut depth = 0usize;
        let mut end = normalized.len();
        for (offset, &b) in bytes[i..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let span = &normalized[i..end];
        let has_key = |name: &str| {
            let needle = format!("\"{name}\"");
            span.match_indices(&needle).any(|(at, found)| span[at + found.len()..].trim_start().starts_with(':'))
        };
        if has_key("tool")
            || (has_key("name") && ["args", "arguments", "input", "parameters"].iter().any(|name| has_key(name)))
        {
            return true;
        }
        i += 1;
    }
    false
}

/// `hosts` are the sites of the verified sources: their names may stay in the text, any other address may not.
pub(crate) fn clean(raw: &str, hosts: &[String]) -> Option<String> {
    if prints_one_call(raw) { return None; }
    let text = raw.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "  ");
    let (text, unlinked) = unlink(&text);
    let (text, untagged) = strip_tags(&text);
    let mut cut = unlinked || untagged;
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") { continue; }
        let (mark, body) = split_mark(line);
        if body.trim().is_empty() {
            // One blank row between parts.
            if lines.last().is_some_and(|last| !last.is_empty()) { lines.push(String::new()); }
            continue;
        }
        let body = visible(&undecorated(body));
        let (body, dropped) = without_addresses(&body, hosts);
        cut |= dropped;
        let body = tidy(&spaced_colons(&body));
        if !body.is_empty() { lines.push(format!("{mark}{body}")); }
    }
    let mut text = shortened(lines.join("\n").trim());
    // Removing marks can join what they kept apart. Drop only the offending line(s) in one bounded
    // second pass instead of wiping valid prose elsewhere in the answer.
    if !text.is_empty() && has_address(&text, hosts) {
        cut = true;
        let mut kept: Vec<&str> = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                if kept.last().is_some_and(|last| !last.is_empty()) { kept.push(""); }
                continue;
            }
            if !has_address(line, hosts) { kept.push(line); }
        }
        text = shortened(kept.join("\n").trim());
    }
    if text.is_empty() || has_address(&text, hosts) { return None; }
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    (words > 0 && (!cut || words >= MIN_KEPT_WORDS)).then_some(text)
}

/// The host of an HTTP(S) address, as `clean` compares it.
pub(crate) fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    Some(host.strip_prefix("www.").unwrap_or(&host).to_owned())
}

/// Markdown links and images, and the citation marks search models add. A link leaves its words; an image, a numbered
/// mark or a label that is itself an address leaves nothing.
fn unlink(text: &str) -> (String, bool) {
    let text = text.replace("[[", "[").replace("]]", "]");
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['[', '【']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if let Some(inner) = tail.strip_prefix('【') {
            if let Some(end) = inner.find('】').filter(|end| !inner[..*end].contains('\n')) {
                rest = &inner[end + '】'.len_utf8()..];
                continue;
            }
            rest = inner;
            continue;
        }
        let inner = &tail[1..];
        let Some(end) = inner.find([']', '\n']).filter(|end| inner[*end..].starts_with(']')) else {
            rest = inner;
            continue;
        };
        let label = &inner[..end];
        let after = &inner[end + 1..];
        let image = out.ends_with('!');
        if let Some(target) = after.strip_prefix('(').and_then(closing_paren) {
            if image { out.pop(); }
            if !image && label.chars().count() <= MAX_LINK_LABEL_CHARS && !is_reference(label) && !has_address(label, &[]) {
                out.push_str(label);
            }
            changed = true;
            rest = &after[1 + target..];
        } else {
            if !is_reference(label) { out.push_str(label); }
            rest = after;
        }
    }
    out.push_str(rest);
    (out.replace("()", ""), changed)
}

/// `[1]`, `[1, 2]`, `[^3]`: a mark that points at a list this text does not carry.
fn is_reference(label: &str) -> bool {
    // «[0, 1]» is an interval: no list of sources starts at zero.
    label.chars().any(|c| c.is_ascii_digit()) && !label.starts_with('0') && label.chars().all(|c| c.is_ascii_digit() || matches!(c, '^' | ',' | ' ' | '-' | '–'))
}

/// The length up to and including the `)` that closes an already open parenthesis on this line.
fn closing_paren(text: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (at, c) in text.char_indices() {
        match c {
            '\n' => return None,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 { return Some(at + 1); }
            }
            _ => {}
        }
    }
    None
}

/// Tags go and their words stay. A `<` that opens no tag («<5 %») is prose.
fn strip_tags(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let inner = &rest[at + 1..];
        // `Vec<String>` is a type.
        let generic = out.ends_with(char::is_alphanumeric) && inner.starts_with(|c: char| c.is_ascii_uppercase());
        let opens = !generic && inner.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!'));
        match inner.find(['>', '\n']).filter(|end| opens && inner[*end..].starts_with('>')) {
            Some(end) => {
                out.push(' ');
                changed = true;
                rest = &inner[end + 1..];
            }
            None => {
                out.push('<');
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    (out, changed)
}

/// The mark a line starts with, in the one form the chat draws, and what follows it.
fn split_mark(line: &str) -> (String, &str) {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    let body = body.strip_prefix("> ").unwrap_or(body);
    let hashes = body.len() - body.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') { return ("### ".into(), body[hashes..].trim_start()); }
    for bullet in ["- ", "• ", "▪ ", "▸ ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(bullet) { return (format!("{indent}- "), rest.trim_start()); }
    }
    let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=2).contains(&digits) {
        if let Some(rest) = body[digits..].strip_prefix(". ").or_else(|| body[digits..].strip_prefix(") ")) {
            return (format!("{indent}{}. ", &body[..digits]), rest.trim_start());
        }
    }
    (indent.into(), body)
}

fn undecorated(line: &str) -> String {
    // «2**10» is a power and no bold.
    let mut power = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("**") {
        power.push_str(&rest[..at]);
        rest = &rest[at + 2..];
        if power.ends_with(|c: char| c.is_ascii_digit()) && rest.starts_with(|c: char| c.is_ascii_digit()) { power.push('^'); }
    }
    power.push_str(rest);
    let line = power.replace("__", "").replace("~~", "").replace('`', "").replace(" * ", " × ")
        .replace(['“', '”'], "\"").replace(['‘', '’'], "'").replace('…', "...");
    if !line.contains('*') { return line; }
    // What is left is emphasis, or a product between figures.
    let chars: Vec<char> = line.chars().collect();
    let digit = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_digit);
    chars.iter().enumerate().filter_map(|(at, &c)| match c {
        '*' if digit(at.checked_sub(1)) && digit(Some(at + 1)) => Some('×'),
        '*' => None,
        c => Some(c),
    }).collect()
}

/// Control, invisible, direction and private-use characters: they can hide an address or reorder what is read.
fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffd}' | '\u{e000}'..='\u{f8ff}' | '\u{e0000}'..='\u{10ffff}')
}

/// The line as the chat can draw it. Look-alikes of a minus, a hyphen, a dot or a slash become the plain character, so a
/// figure reads the same and an address cannot hide behind one. Brackets left over from markup go; every other symbol stays.
fn visible(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    for (at, &c) in chars.iter().enumerate() {
        match c {
            '\u{2212}' | '\u{2010}' | '\u{2011}' | '\u{fe63}' | '\u{ff0d}' => out.push('-'),
            '\u{2012}' => out.push('–'),
            '\u{2032}' => out.push('\''),
            '\u{2033}' => out.push('"'),
            '\u{ff0e}' | '\u{2024}' | '\u{ff61}' => out.push('.'),
            '\u{3002}' => out.push_str(". "),
            '\u{ff1a}' => out.push(':'),
            '\u{ff20}' => out.push('@'),
            '\u{ff0f}' | '\u{2044}' | '\u{2215}' => out.push('/'),
            '[' | ']' | '{' | '}' => {}
            // An escape («\$5») or an address that hides its dot; in a path it stays.
            '\\' if !chars.get(at + 1).is_some_and(|n| n.is_alphanumeric()) => {}
            // It compares. With a space it can never open a tag.
            '<' if chars.get(at + 1).is_some_and(|n| n.is_alphabetic() || matches!(n, '/' | '!' | '?')) => out.push_str("< "),
            c if c.is_whitespace() => out.push(' '),
            c if hidden(c) => {}
            c => out.push(c),
        }
    }
    spaced_sentences(&out)
}

/// Words that open a sentence and are also top-level domains.
const OPENERS: &[&str] = &[
    "Al", "De", "Es", "La", "Me", "Mi", "No", "Se", "Si", "Su", "Am", "As", "At", "Be", "By", "Do", "In", "Is", "It", "My", "So", "To",
];

/// «…en abril.No hay precio» is two sentences and not the address `abril.no`: the missing space goes back. Only between
/// two plain words with the sentence going on after them, so no address is taken apart to pass as text.
fn spaced_sentences(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 4);
    for (at, &c) in chars.iter().enumerate() {
        out.push(c);
        if c != '.' || at == 0 || !(chars[at - 1].is_lowercase() || chars[at - 1].is_ascii_digit()) { continue; }
        let next: String = chars[at + 1..].iter().take_while(|c| !c.is_whitespace()).collect();
        let goes_on = chars.get(at + 1 + next.chars().count() + 1).is_some_and(|c| c.is_lowercase());
        let before = chars[..at].iter().rev().take_while(|c| !c.is_whitespace()).all(|c| c.is_alphanumeric());
        if goes_on && before && OPENERS.contains(&next.as_str()) { out.push(' '); }
    }
    out
}

/// `line` without the parentheses and, failing that, the sentences that carry an address.
fn without_addresses(line: &str, hosts: &[String]) -> (String, bool) {
    if !has_address(line, hosts) { return (line.to_owned(), false); }
    // A row of a table keeps its columns: only the cell goes.
    if line.trim_start().starts_with('|') {
        let cells: Vec<String> = line.split('|').map(|cell| if has_address(cell, hosts) { format!(" {} ", without_addresses(cell, hosts).0.trim()) } else { cell.to_owned() }).collect();
        return (cells.join("|"), true);
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('(') {
        let Some(end) = closing_paren(&rest[at + 1..]) else { break; };
        let group = &rest[at..at + 1 + end];
        out.push_str(&rest[..at]);
        if has_address(group, hosts) { out.truncate(out.trim_end().len()); } else { out.push_str(group); }
        rest = &rest[at + 1 + end..];
    }
    out.push_str(rest);
    let kept: String = sentences(&out).into_iter().filter(|s| !has_address(s, hosts)).collect();
    (kept, true)
}

/// Ends in a dot and ends no sentence.
const SHORTENED: &[&str] = &["dr", "dra", "sr", "sra", "ej", "p", "pág", "núm", "art", "vs", "aprox", "etc", "mr", "ms", "mrs", "st"];

fn sentences(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?') { continue; }
        let mut end = at + c.len_utf8();
        while let Some((next, mark)) = chars.next_if(|(_, c)| matches!(c, '.' | '!' | '?' | '"' | '\'' | '»' | ')')) { end = next + mark.len_utf8(); }
        let word = line[start..at].rsplit([' ', '(']).next().unwrap_or_default().to_lowercase();
        if !line[end..].starts_with(' ') || SHORTENED.contains(&word.as_str()) { continue; }
        out.push(&line[start..end + 1]);
        start = end + 1;
    }
    if start < line.len() { out.push(&line[start..]); }
    out
}

const SCHEMES: &[&str] = &[
    "http", "https", "ftp", "ftps", "file", "mailto", "tel", "sms", "javascript", "vbscript", "data", "about", "ssh", "ws", "wss", "blob",
];

/// A URL, an email address, a `scheme:payload` or a domain that is not the site of a verified source.
/// «Hotel: 80 €» and «metadata: sí» are prose: a scheme is the whole word, with its payload right behind the colon.
fn has_address(text: &str, hosts: &[String]) -> bool {
    if text.contains("://") { return true; }
    text.split_whitespace().any(|word| {
        let lower = word.to_lowercase();
        lower.match_indices(':').any(|(at, _)| {
            let scheme = lower[..at].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
            SCHEMES.contains(&scheme) && lower[at + 1..].starts_with(|c: char| !matches!(c, '"' | '\'' | ')' | '.' | ',' | ';'))
        })
    }) || addresses(text, hosts)
}

/// Whether a dotted word of `text` is an address. A verified site may be named («según nodejs.org»); a page of it, a
/// port or a mailbox is an address like any other: on a shared site the path is somebody else's.
fn addresses(text: &str, hosts: &[String]) -> bool {
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    let mut from = 0;
    while let Some(start) = text[from..].find(inside).map(|at| from + at) {
        let end = text[start..].find(|c| !inside(c)).map_or(text.len(), |at| start + at);
        let mut after = text[end..].chars();
        let port = text[end..].starts_with(':') && text[end + 1..].starts_with(|c: char| c.is_ascii_digit());
        let page = match after.next() {
            // Browsers read «\» as «/».
            Some('/' | '\\' | '?' | '#') => after.next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '_' | '%' | '-' | '~' | '@' | '=' | '\\')),
            _ => false,
        };
        let page = page || text[..start].ends_with('@');
        // «main.py:42» is a line of a file; a site with a port is an address.
        if address_word(&text[start..end], if page || port { &[] } else { hosts }, page) { return true; }
        from = end;
    }
    false
}

/// Every top-level domain there is. A dotted word that ends in none of them is a version, a figure, an abbreviation, a
/// file or code (`GPT-5.6`, `2.º`, `EE.UU.`, `package.json`, `torch.compile`), never a site.
static TLDS: LazyLock<HashSet<&str>> = LazyLock::new(|| include_str!("tlds.txt").lines().filter(|line| !line.starts_with('#')).map(str::trim).collect());

/// Not delegated to anyone, and still the ending of an address: reserved names and those of private networks.
const PRIVATE_ENDINGS: &[&str] = &["example", "test", "invalid", "localhost", "local", "internal", "lan", "home", "corp", "onion"];

fn is_tld(label: &str) -> bool {
    TLDS.contains(label) || PRIVATE_ENDINGS.contains(&label)
        // The list writes «.рф» as `xn--p1ai`. No ending of two letters or more in Latin script needs that form.
        || label.chars().count() >= 2 && label.chars().all(char::is_alphabetic) && label.chars().any(|c| c > '\u{24f}')
}

/// Names and abbreviations whose ending is also a top-level domain.
const NAMES: &[&str] = &["asp.net", "ado.net", "vb.net", "m.sc", "b.sc"];
/// Endings of source files that are also top-level domains. Their usual names are files; `algo.sh` can be a site.
const SOURCE_ENDINGS: &[&str] = &["py", "md", "rs", "sh", "cc", "pl", "so", "zip", "ps", "ml", "mk"];
const SOURCE_NAMES: &[&str] = &[
    "main", "app", "index", "lib", "mod", "test", "tests", "setup", "config", "settings", "utils", "helpers", "types", "models", "views", "urls",
    "routes", "server", "client", "run", "build", "install", "script", "train", "model", "manage", "init", "conftest", "example", "demo", "readme",
    "changelog", "contributing", "license",
];

/// `page`: something follows or precedes the word that only an address has, so it is no file, ordinal or product name.
fn address_word(word: &str, hosts: &[String], page: bool) -> bool {
    let word = word.trim_matches(['.', '-', '_']);
    if !word.contains('.') { return false; }
    if word.parse::<std::net::Ipv4Addr>().is_ok() { return true; }
    let lower = word.to_lowercase();
    let site = lower.strip_prefix("www.").unwrap_or(&lower);
    if !page && NAMES.contains(&lower.as_str()) || hosts.iter().any(|host| host == site || host.strip_suffix(site).is_some_and(|head| head.ends_with('.'))) {
        return false;
    }
    let parts: Vec<&str> = word.split('.').collect();
    // No domain has such a part: an ellipsis with no space after it, «U.S.-based».
    if parts.iter().any(|part| part.is_empty() || part.starts_with('-') || part.ends_with('-')) { return false; }
    let (last, name) = (lower.rsplit('.').next().unwrap_or_default(), parts[parts.len() - 2]);
    if !is_tld(last) || name.contains('_') { return false; }
    if parts.len() == 2 && !page {
        // Main.java, README.md, main.py
        let source = last == "java" || SOURCE_ENDINGS.contains(&last)
            && (SOURCE_NAMES.contains(&name.to_lowercase().as_str()) || name.chars().count() > 1 && name.chars().all(|c| c.is_uppercase() || c.is_ascii_digit()));
        // 1.er, 2.do, 3.ra
        let ordinal = name.chars().all(|c| c.is_ascii_digit()) && name.len() <= 3 && matches!(last, "er" | "do" | "ra" | "ro" | "to" | "ta" | "mo" | "ma" | "vo" | "va" | "no" | "na");
        if source || ordinal { return false; }
    }
    true
}

/// `nota:texto` reads as a link target to some renderers: a space after the colon makes it prose. Times and ratios stay.
fn spaced_colons(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 8);
    for (at, &c) in chars.iter().enumerate() {
        out.push(c);
        let ratio = at > 0 && chars[at - 1].is_ascii_digit() && chars.get(at + 1).is_some_and(char::is_ascii_digit);
        if c == ':' && !ratio && chars.get(at + 1).is_some_and(|n| n.is_alphanumeric()) { out.push(' '); }
    }
    out
}

/// Closes the gaps left by what was removed.
fn tidy(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').filter(|word| !word.is_empty()).collect();
    let mut out = String::with_capacity(line.len());
    for word in words {
        let mark = matches!(word, "." | "," | ";");
        if !out.is_empty() && !mark { out.push(' '); }
        out.push_str(word);
    }
    out
}

/// Whole paragraphs, or at least whole sentences, up to the most one answer shows.
fn shortened(text: &str) -> String {
    if text.len() <= MAX_PROSE_BYTES { return text.to_owned(); }
    let head = &text[..text.floor_char_boundary(MAX_PROSE_BYTES)];
    let end = head.rfind('\n').into_iter().chain(head.rfind(". ").map(|at| at + 1)).max().unwrap_or(head.len());
    head[..end].trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::clean;

    fn shown(raw: &str) -> Option<String> { clean(raw, &["nodejs.org".into(), "docs.example.org".into()]) }

    #[test]
    fn prose_with_ordinary_words_and_symbols_is_kept_whole() {
        for text in [
            "Hotel: 80 € por noche; metadata: completa; perfil: público.",
            "En EE.UU. y RR.HH. del Dr. Pérez, S.A., a las 10:30 a.m.",
            "Node.js 24.2.1, la 5.0.0-rc.1 y Chrome 131.0.6778.86 leen package.json.",
            "Costó $1.250.000 (≈ 1.300 US$), <5 % más → 3 × 2 ≥ 6.",
            "Según nodejs.org y example.org, sale en abril.",
            "GPT-5.6 cuesta 1,25 US$; DeepSeek-V3.2, Llama-3.3-70B y Python3.12 leen H.264 por USB3.2 con PM2.5.",
            "El 2.º, la 3.ª y el 1.er puesto; main.py, README.md, Main.java, test_utils.py y torch.compile con react@19.0.0.",
            "Fueron 10^6 usuarios, 9,1 × 10⁻³¹ kg, ₹79,900, un 40 % ± 2 y 5'9\" de alto.",
            "| WiFi 7 | ✅ | ❌ |",
            "Está en C:\\Archivos\\app según la guía.",
            "¿Lo dice nodejs.org? Sí: a < 3 y x > 2, en el intervalo 0, 1.",
        ] {
            assert_eq!(shown(text).as_deref(), Some(text));
        }
    }

    #[test]
    fn only_the_sentence_with_an_address_goes() {
        for (raw, want) in [
            ("La batería dura 20 horas. Más en https://invented.example/x. Pesa 1,2 kg.", "La batería dura 20 horas. Pesa 1,2 kg."),
            ("Pesa 1,2 kg con la batería puesta (ver invented.example).", "Pesa 1,2 kg con la batería puesta."),
            ("- Sale el 3 de abril de 2027.\n- Escribe a ventas@invented.example\n- Cuesta 300 euros.", "- Sale el 3 de abril de 2027.\n- Cuesta 300 euros."),
            ("El modelo nuevo dura más ([nodejs.org](https://nodejs.org/x?utm=1)).", "El modelo nuevo dura más."),
            ("El [informe anual](https://invented.example/a_(b)) confirma la cifra [1][2].", "El informe anual confirma la cifra."),
            ("El dato es firme【4†source】 y reciente, según la agencia.", "El dato es firme y reciente, según la agencia."),
            ("Lo publicó la agencia [[1]](https://invented.example/1), con sede en U.S.-based oficinas... luego siguió.", "Lo publicó la agencia, con sede en U.S.-based oficinas... luego siguió."),
            ("Primer pasaje … segundo pasaje de la página [2] .", "Primer pasaje ... segundo pasaje de la página."),
            ("La mínima fue de −18 °C (−0,8 % en el día), 10‑15 € en 2024‑2025.", "La mínima fue de -18 °C (-0,8 % en el día), 10-15 € en 2024-2025."),
            ("- ❌ Exportar a PDF en el plan gratuito", "- ❌ Exportar a PDF en el plan gratuito"),
            ("Son 5*3 y *mucho* más; el tipo Vec<String> y a<b, en [0, 1].", "Son 5×3 y mucho más; el tipo Vec< String> y a< b, en 0, 1."),
            ("Descarga el instalador desde nodejs.org/attacker/latest hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("Descarga github.com\\attacker\\payload y nodejs.org\\otro hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("Baja install.sh/payload, app.sh/x, ACME.ZIP/x o 123.to/abc hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("Escribe a ventas@evil.Com o a ventas@install.sh hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("Baja Evil-Tools.Com/instalador o visita Evil-Tools.Es hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("El error sale en main.py:42 y 2**10 = 1024, con 10**6 usuarios.", "El error sale en main.py: 42 y 2^10 = 1024, con 10^6 usuarios."),
            ("Entra en nodejs.org:8080 o nodejs.org?next=x ya. La versión estable es la 24.", "La versión estable es la 24."),
            ("Escribe a alguien@nodejs.org hoy mismo. La versión estable es la 24.", "La versión estable es la 24."),
            ("Salió en abril.No hay precio en Chile todavía.", "Salió en abril. No hay precio en Chile todavía."),
            ("| Plan básico anual | 80 € | invented.example |", "| Plan básico anual | 80 € | |"),
            ("<b>La NASA</b> publicó las fechas nuevas.", "La NASA publicó las fechas nuevas."),
        ] {
            assert_eq!(shown(raw).map(|s| s.trim().to_owned()).as_deref(), Some(want), "{raw}");
        }
    }

    #[test]
    fn a_text_that_is_only_an_address_or_a_link_is_nothing() {
        for raw in [
            "https://invented.example/x", "Ver [enlace](https://invented.example/x)", "![img](https://invented.example)",
            "java**script**:alert(1)", "ht**tp**:evil", "mail**to**:usuario", "tel:5551234", "vbscript:msgbox(1)",
            "Servidor interno 192.168.1.10", "Más detalles en **invented.example**", "Escribe a usuario@invented.example",
            "Mira evil\u{200b}.com ahora mismo por favor", "Mira evil．com ahora mismo por favor", "Mira evil.рф ahora mismo por favor",
            "Mira 1.evil.xn--p1ai ahora mismo por favor", "Mira algo.sh ahora mismo por favor", "", "  \n", "🙂",
        ] {
            assert_eq!(shown(raw), None, "{raw}");
        }
    }

    #[test]
    fn structure_survives_in_the_form_the_chat_draws() {
        assert_eq!(
            shown("## **Precio**\n• Base: 300 euros\n  * Con IVA: 363 euros\n\n\n1. Compra:ahora\n```\nnpm install\n```\n> Cita breve").as_deref(),
            Some("### Precio\n- Base: 300 euros\n  - Con IVA: 363 euros\n\n1. Compra: ahora\nnpm install\nCita breve"),
        );
        let long = "Una frase completa sobre el tema. ".repeat(1_000);
        let cut = shown(&long).unwrap();
        assert!(cut.len() <= super::MAX_PROSE_BYTES && cut.ends_with("tema."), "{}", &cut[cut.len() - 40..]);
    }

    #[test]
    fn a_stray_rejoined_address_drops_only_its_own_line_not_the_whole_answer() {
        let raw = "### Resumen verificado\n- Node.js 24 mejora el rendimiento y la seguridad en producción.\n- java**script**:alert(1)\n- Incluye soporte extendido según nodejs.org.";
        let cleaned = shown(raw).expect("valid lines must survive");
        assert!(cleaned.contains("Node.js 24 mejora el rendimiento") && cleaned.contains("según nodejs.org."), "{cleaned}");
        assert!(!cleaned.to_ascii_lowercase().contains("javascript"), "{cleaned}");
    }
}
