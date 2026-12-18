//! One look for every answer, whichever model wrote it.
//!
//! The colours of an answer come from its Markdown, and each model marks as much as it likes: one writes its conclusion in
//! bold, its labels and its files in code, another sends the same words as bare prose, all of it grey on the screen. `dress`
//! adds the marks the voice of AETHER asks for (`aether::RULES`) and a model left out, so they are drawn by the same
//! renderer and in the same colours as the ones it wrote:
//!
//! - the conclusion an answer opens with, when detail follows it;
//! - the label a paragraph or an item of a list starts with, and a short line that heads what is under it;
//! - files, paths, branches, flags and other names of code, as `` `code` ``;
//! - the room between the parts: one blank row, also around a list and around a block of code, and a wall of text in
//!   paragraphs.
//!
//! Only what is drawn changes. The log keeps the text as it came, and with it the history the models read, `/copy` and
//! `/export`. No word is added, removed or moved. What a model already marked stays as it is, and code, tables, headings,
//! quotes, the sources and the question of an approval are never touched: a block of code only gets its blank row above and
//! below, never a change inside its fences.
//!
//! A draft is drawn block by block (`Laid::render_draft`), so what a block looks like may depend only on itself, on
//! whether the answer starts with it and on whether something follows it (`Part`).
use super::table;
use std::borrow::Cow;

/// Which piece of an answer a text is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    /// The answer starts with it.
    pub(super) opens: bool,
    /// Another block comes after it.
    pub(super) goes_on: bool,
}

impl Part {
    pub(super) const WHOLE: Part = Part { opens: true, goes_on: false };
}

/// How the engine starts the question of an approval (`Aether::ask`): what the user authorizes is shown as it is.
const APPROVALS: [&str; 3] = ["Para esto necesito tu OK:", "⚠ Esto es peligroso (", "Esto es peligroso ("];
/// A conclusion of fewer words is only an opener («Hecho.», «Claro.»): the sentence after it goes with it.
const LEAD_WORDS: usize = 4;
/// A longer first sentence is marked up to its first colon or semicolon.
const LEAD_CHARS: usize = 160;
/// And without one, no longer than this.
const LEAD_MOST: usize = 240;
/// An answer of one paragraph has detail from here on; a shorter one is a plain reply.
const DETAIL_CHARS: usize = 180;
/// The most a short line that heads what is under it, or a label, takes.
const TITLE_CHARS: usize = 48;
const LABEL_CHARS: usize = 40;
/// A wall of text is cut at the first sentence that ends after `WALL_CHARS`, when at least `WALL_REST` are left.
const WALL_CHARS: usize = 420;
const WALL_REST: usize = 200;

const FILES: [&str; 48] = [
    "bat", "c", "cmd", "conf", "cpp", "cs", "css", "csv", "db", "dll", "docx", "env", "exe", "go", "h", "html", "ini", "java", "js", "json",
    "jsonc", "jsonl", "jsx", "kt", "lock", "log", "md", "mjs", "pdf", "php", "png", "pptx", "ps1", "py", "rb", "rs", "scss", "sh", "sql",
    "sqlite", "svg", "toml", "ts", "tsx", "txt", "xlsx", "yaml", "yml",
];
const BRANCHES: [&str; 14] = [
    "aether/", "bugfix/", "build/", "chore/", "ci/", "docs/", "feat/", "feature/", "fix/", "hotfix/", "origin/", "perf/", "refactor/", "test/",
];
/// What ends in a dot and ends no sentence.
const SHORTENED: [&str; 16] = ["aprox", "art", "cap", "dr", "dra", "ej", "fig", "núm", "p", "pág", "sr", "sra", "ud", "uds", "vs", "máx"];

/// What a line of Markdown is, by the rules of `markdown_tracked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Blank,
    Heading,
    Item,
    Prose,
    /// A rule or a quote.
    Other,
}

fn kind(line: &str) -> Kind {
    let body = line.trim();
    let hashes = body.len() - body.trim_start_matches('#').len();
    if body.is_empty() { Kind::Blank }
    else if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') { Kind::Heading }
    else if marker(line) > 0 { Kind::Item }
    else if body.starts_with('>') || (body.len() >= 3 && ['-', '*', '_'].iter().any(|mark| body.chars().all(|c| c == *mark))) { Kind::Other }
    else { Kind::Prose }
}

/// How many bytes of `line` its indent and the mark of a list item take; 0 when it is none.
fn marker(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let body = &line[indent..];
    if ["- ", "* ", "+ "].iter().any(|mark| body.starts_with(mark)) { return indent + 2; }
    super::numbered(body).map_or(0, |(number, _)| indent + number.len() + 1)
}

/// The sources the engine ends an answer with: from there on nothing is AETHER's prose.
fn is_footer(line: &str) -> bool {
    line.trim_start_matches([' ', '#', '*']).to_ascii_lowercase().starts_with("fuentes consultadas")
}

/// Where each sentence of `line` ends, after its closing marks. A dot inside `` `code` ``, in a number or a name, after a
/// short form or before a lower-case word ends none.
fn sentence_ends(line: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let (mut code, coded) = (false, line.matches('`').count() % 2 == 0);
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '`' { code = coded && !code; }
        if code || !matches!(c, '.' | '!' | '?' | '…') { continue; }
        let mut end = at + c.len_utf8();
        while let Some((next, _)) = chars.next_if(|(_, c)| matches!(c, '.' | '!' | '?' | '…' | '»' | '”' | '"' | ')' | '*')) {
            end = next + line[next..].chars().next().map_or(0, char::len_utf8);
        }
        let rest = &line[end..];
        let word = line[..at].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_lowercase();
        let follows = rest.trim_start().chars().next();
        if follows.is_none() || (rest.starts_with(char::is_whitespace) && !follows.is_some_and(char::is_lowercase) && !(c == '.' && SHORTENED.contains(&word.as_str()))) {
            ends.push(end);
        }
    }
    ends
}

fn words(text: &str) -> usize { text.split_whitespace().count() }

fn chars(text: &str) -> usize { text.chars().count() }

/// Whether `line` is a short line that heads the text or the list right under it (`next`): «Pendiente:», «Tema · dato». One
/// with a blank row under it only leads into the next block, and stays prose.
fn is_title(line: &str, next: Option<&str>) -> bool {
    let body = line.trim();
    if chars(body) > TITLE_CHARS || words(body) > 7 || line.starts_with(' ') || body.ends_with(['.', '!', '?', ',', ';']) { return false; }
    (body.ends_with(':') || body.contains(" · ")) && next.is_some_and(|next| matches!(kind(next), Kind::Prose | Kind::Item) && !next.trim_start().starts_with("```"))
}

/// Where the label `text` starts with ends: `Carpeta:` before its value, `opencode` before its « · ». In a list also the
/// first words of an item when a dash or a full stop sets them apart from the rest. None when it starts with a sentence.
fn label(text: &str, listed: bool) -> Option<usize> {
    let most = if listed { 5 } else { 3 };
    let ends = [(": ", 1, true), (" · ", 0, listed), (" — ", 0, listed), (" – ", 0, listed), (". ", 1, listed)];
    let (at, kept) = ends.iter().filter(|(_, _, read)| *read).filter_map(|(mark, kept, _)| text.find(mark).map(|at| (at, *kept))).min()?;
    let head = &text[..at];
    let clean = !head.is_empty() && !head.contains(['`', '*', ',', ';', '?', '!', '(', '|']) && (listed || head.starts_with(char::is_uppercase));
    // «p. ej.» is no label.
    (clean && chars(head) > 2 && words(head) <= most && chars(head) <= LABEL_CHARS && !text[at + kept..].trim().is_empty()).then_some(at + kept)
}

/// The conclusion the answer opens with, as the line it ends on and the byte it ends at there: the first sentence of the
/// paragraph `from..to`, when there is something after it.
fn lead(all: &[&str], from: usize, to: usize, more: bool) -> Option<(usize, usize)> {
    if all[from..to].iter().any(|line| line.contains("**")) || is_title(all[from], all.get(from + 1).copied()) { return None; }
    let mut said = String::new();
    let mut found = None;
    'lines: for (at, line) in all.iter().enumerate().take(to).skip(from) {
        let mut start = 0;
        let mut ends = sentence_ends(line);
        if at + 1 == to && ends.last() != Some(&line.trim_end().len()) { ends.push(line.trim_end().len()); }
        for end in ends {
            said.push_str(&line[start..end]);
            start = end;
            if words(&said) >= LEAD_WORDS { found = Some((at, end)); break 'lines; }
        }
        said.push_str(&line[start..]);
        said.push(' ');
    }
    let (mut at, mut end) = found?;
    if said.trim_end().trim_end_matches(['»', '”', '"', ')', '*']).ends_with('?') { return None; }
    if chars(&said) > LEAD_CHARS {
        let clause = [": ", "; "].iter().filter_map(|mark| all[from].find(mark)).min()
            .filter(|cut| (at > from || *cut < end) && words(&all[from][..*cut]) >= LEAD_WORDS && chars(&all[from][..*cut]) <= LEAD_CHARS);
        match clause {
            Some(cut) => (at, end) = (from, cut + 1),
            None if chars(&said) > LEAD_MOST => return None,
            None => {}
        }
    }
    let rest = !all[at][end..].trim().is_empty() || at + 1 < to;
    let long = all[from..to].iter().map(|line| chars(line)).sum::<usize>() >= DETAIL_CHARS;
    (more || (rest && long)).then_some((at, end))
}

/// `line` with its bytes `from..to` in bold. Where a mark would be left open (a lone `**`, a cut inside `` `code` ``) it stays
/// as it is.
fn embolden(line: &str, from: usize, to: usize) -> String {
    let head = line[from..to].trim_end();
    if head.is_empty() || line.matches("**").count() % 2 == 1 || head.matches('`').count() % 2 == 1 { return line.to_owned(); }
    format!("{}**{head}**{}", &line[..from], &line[from + head.len()..])
}

/// Whether `word`, bare of the marks around it, is the name of something in code and not a word of the prose.
fn is_code(word: &str) -> bool {
    let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '@' | '~');
    if chars(word) < 3 || chars(word) > 160 || word.contains("://") || word.contains(['`', '|', '<', '>', '[', ']', '«', '»']) { return false; }
    let bytes = word.as_bytes();
    if bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') { return true; }
    if !word.is_ascii() { return false; }
    if let Some(flag) = word.strip_prefix("--") { return flag.starts_with(|c: char| c.is_ascii_lowercase()) && flag.chars().all(|c| name(c) || c == '='); }
    if let Some(call) = word.strip_suffix("()") { return !call.is_empty() && call.chars().all(|c| name(c) || c == ':'); }
    // `chat.rs:120` and `chat.rs:120:4` are the file.
    let file = word.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':');
    let file = if file.len() < word.len() && word[file.len()..].starts_with(':') { file } else { word };
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let named = |part: &&str| !part.is_empty() && part.chars().all(name);
    let last = parts[parts.len() - 1];
    if let Some((stem, kind)) = last.rsplit_once('.') {
        // «Node.js» and «Next.js» are products, not files.
        let product = parts.len() == 1 && kind == "js" && stem.starts_with(|c: char| c.is_ascii_uppercase());
        if FILES.contains(&kind) && !product && !stem.is_empty() && parts.iter().enumerate().all(|(n, part)| named(part) || (n == 0 && part.is_empty())) { return true; }
    }
    if parts.len() > 1 {
        if BRANCHES.iter().any(|branch| word.len() > branch.len() && word.starts_with(branch)) { return parts.iter().all(named); }
        // `/model`, `./src`, `src/tui/`, `src-tauri/src/tui`; never «y/o», «24/7» or a date.
        if parts.len() == 2 && parts[0].is_empty() { return parts[1].len() > 2 && parts[1].bytes().all(|b| b.is_ascii_lowercase() || b == b'-'); }
        let whole = parts.iter().enumerate().all(|(n, part)| named(part) || ((n == 0 || n + 1 == parts.len()) && part.is_empty()));
        let worded = word.bytes().any(|b| b.is_ascii_alphabetic());
        let marked = matches!(parts[0], "." | ".." | "~") || last.is_empty() || (parts.len() > 2 && word.contains(['-', '_', '.']));
        return whole && worded && marked;
    }
    let hash = (7..=40).contains(&word.len()) && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && word.bytes().any(|b| b.is_ascii_digit()) && word.bytes().any(|b| b.is_ascii_alphabetic());
    let joined = word.split("::").count() > 1 || word.trim_matches('_').contains('_');
    hash || (joined && word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':')))
}

/// `line` with the names of code it says as `` `code` ``. A line with a lone backtick is left alone.
fn chips(line: &str) -> Cow<'_, str> {
    if line.matches('`').count() % 2 == 1 { return line.into(); }
    let mut out = String::new();
    let mut kept = 0;
    let (mut at, mut code) = (0, false);
    for piece in line.split_inclusive([' ', '\t']) {
        let start = at;
        at += piece.len();
        // A streamed paragraph is visited on every update. Plain words and numbers can
        // neither toggle a backtick nor name code (a hash needs both letters and digits).
        let word = piece.trim_end();
        if word.bytes().all(|b| b.is_ascii_alphabetic()) || word.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let marks = piece.matches('`').count();
        let inside = code || marks > 0;
        code ^= marks % 2 == 1;
        if inside { continue; }
        let bare = word.trim_start_matches(['(', '«', '“', '"', '\'', '¿', '¡', '*']);
        let lead = word.len() - bare.len();
        let closing = |c: char| ",.;:!?»”\"'…*".contains(c);
        let mut bare = bare.trim_end_matches(closing);
        // «(dress()).»: the last bracket is of the sentence, the one before it of the call.
        while bare.ends_with(')') && bare.matches(')').count() > bare.matches('(').count() { bare = bare[..bare.len() - 1].trim_end_matches(closing); }
        if !is_code(bare) { continue; }
        out.push_str(&line[kept..start + lead]);
        out.push('`');
        out.push_str(bare);
        out.push('`');
        kept = start + lead + bare.len();
    }
    if kept == 0 { return line.into(); }
    out.push_str(&line[kept..]);
    out.into()
}

/// `line` in paragraphs: cut where a sentence ends once a paragraph is long and enough of it is left, never inside a bold.
fn paragraphs(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    if line.len() > WALL_CHARS {
        for end in sentence_ends(line) {
            let (said, left) = rest.split_at(end - (line.len() - rest.len()));
            if chars(said) >= WALL_CHARS && chars(left.trim()) >= WALL_REST && said.matches("**").count() % 2 == 0 {
                out.push(said);
                rest = left.trim_start();
            }
        }
    }
    out.push(rest);
    out
}

/// `text`, a piece of an answer, with the marks and the room of AETHER's look. The same text gives the same result.
pub(super) fn dress(text: &str, part: Part) -> Cow<'_, str> {
    if text.trim().is_empty() { return "".into(); }
    if part.opens && APPROVALS.iter().any(|asks| text.trim_start().starts_with(asks)) { return text.into(); }
    let all: Vec<&str> = text.split('\n').collect();
    let fence = |line: &str| line.trim_start().starts_with("```");
    let mut out: Vec<Cow<'_, str>> = Vec::with_capacity(all.len() + 4);
    let blank = |out: &mut Vec<Cow<'_, str>>| if out.last().is_some_and(|line| !line.trim().is_empty()) { out.push("".into()) };
    let (mut at, mut fenced, mut opening, mut above) = (0, false, part.opens, Kind::Blank);
    // A block of code just closed: what is written right under it stands a row apart (chat-mejoras S3).
    let mut closed = false;
    // The conclusion: the line it starts on and where it ends.
    let mut marked: Option<(usize, (usize, usize))> = None;
    while let Some(line) = all.get(at).copied() {
        if std::mem::take(&mut closed) && !line.trim().is_empty() { blank(&mut out); }
        if fenced || fence(line) {
            // And one above it, when the model glued it to its paragraph.
            if !fenced { blank(&mut out); }
            fenced ^= fence(line);
            closed = !fenced;
            (opening, above) = (false, Kind::Other);
            out.push(line.into());
            at += 1;
            continue;
        }
        if is_footer(line) {
            out.extend(all[at..].iter().map(|line| Cow::from(*line)));
            break;
        }
        if let Some((_, taken)) = table::read(&all[at..]) {
            (opening, above) = (false, Kind::Other);
            out.extend(all[at..at + taken].iter().map(|line| Cow::from(*line)));
            at += taken;
            continue;
        }
        let is = kind(line);
        match is {
            Kind::Blank => blank(&mut out),
            Kind::Heading => {
                if above != Kind::Heading { blank(&mut out); }
                out.push(line.into());
            }
            Kind::Other => out.push(line.into()),
            Kind::Item => {
                // A list hugs the short line that heads it, and a nested one the item it is under.
                let heads = |over: &str| is_title(over, Some(line)) || (chars(over) <= TITLE_CHARS && over.trim_end().ends_with([':', '*']));
                if above == Kind::Prose && ![line, all[at - 1]].iter().any(|line| line.starts_with(' ')) && !heads(all[at - 1]) { blank(&mut out); }
                let from = marker(line);
                let words = match label(&line[from..], true) {
                    Some(end) if !line.contains("**") => embolden(line, from, from + end),
                    _ => line.to_owned(),
                };
                out.push(format!("{}{}", &words[..from], chips(&words[from..])).into());
            }
            Kind::Prose => {
                if above == Kind::Item && !line.starts_with(' ') { blank(&mut out); }
                if std::mem::take(&mut opening) {
                    let to = (at..all.len()).find(|n| kind(all[*n]) != Kind::Prose || fence(all[*n]) || is_footer(all[*n]) || table::read(&all[*n..]).is_some()).unwrap_or(all.len());
                    let more = part.goes_on || all[to..].iter().take_while(|line| !is_footer(line)).any(|line| !line.trim().is_empty());
                    marked = lead(&all, at, to, more).map(|end| (at, end));
                }
                for (n, paragraph) in paragraphs(line).into_iter().enumerate() {
                    if n > 0 { out.push("".into()); }
                    let indent = paragraph.len() - paragraph.trim_start().len();
                    let bold = match marked {
                        Some((first, (last, end))) if (first..=last).contains(&at) && n == 0 => Some(if at == last { end } else { line.trim_end().len() }),
                        _ if paragraph.contains("**") => None,
                        _ if n == 0 && is_title(line, all.get(at + 1).copied()) => Some(line.trim_end().len()),
                        _ => label(&paragraph[indent..], false).map(|end| indent + end),
                    };
                    let words = bold.map_or_else(|| paragraph.to_owned(), |end| embolden(paragraph, indent, end.min(paragraph.len())));
                    out.push(chips(&words).into_owned().into());
                }
            }
        }
        if is != Kind::Blank { opening = false; }
        above = is;
        at += 1;
    }
    out.join("\n").into()
}

#[cfg(test)]
mod tests;
