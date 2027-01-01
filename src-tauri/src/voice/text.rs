//! The words of voice: what of a reply is read aloud, how it is cut for a natural voice, and how the machine tells the
//! user's words from its own echo, a spoken command or a transcription made of nothing.

/// Most characters read aloud of one reply; the rest stays on screen and the voice says so.
pub(crate) const MAX_SPOKEN: usize = 700;
/// Said after a reply cut at `MAX_SPOKEN`.
pub(crate) const REST_ON_SCREEN: &str = "El resto está en pantalla.";
/// Said in place of a fenced code block.
const CODE_ON_SCREEN: &str = "Te dejo un bloque de código en pantalla.";
/// Said in place of a table.
const TABLE_ON_SCREEN: &str = "Te dejo una tabla en pantalla.";
/// The longest piece sent to the natural voice at once: the first one is heard sooner.
const MAX_PIECE: usize = 240;
/// A piece shorter than this joins the next one: fewer, smoother calls.
const MIN_PIECE: usize = 40;

/// The phrases that wake the advanced mode. Said «éter» or «aether», so both spellings are listened for.
pub(crate) const WAKE_PHRASES: [&str; 4] = ["hola aether", "hola éter", "oye aether", "oye éter"];
/// The phrases that cut a reply while it is read aloud (barge-in). None is a common word of a reply («para» is), so the
/// voice reading its own text cannot match one by accident; `Machine` still drops one its own text contains.
pub(crate) const STOP_PHRASES: [&str; 6] = ["aether para", "éter para", "aether espera", "éter espera", "detente", "silencio"];

/// What a whole utterance asks of the voice itself, never sent to the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// «deja de escuchar»: close the microphone, end the conversation and the wake word.
    StopListening,
    /// «para», «cancela»: stop what AETHER is doing and stop speaking.
    Cancel,
}

/// Lowercase words without accents or punctuation, one space apart: «¡Hola, Éter!» is «hola eter».
pub(crate) fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        if c == ' ' {
            if !out.is_empty() && !out.ends_with(' ') { out.push(' '); }
        } else {
            out.push(c);
        }
    }
    out.trim_end().to_owned()
}

/// What an utterance asks of the voice, when it is all it says.
pub(crate) fn command(heard: &str) -> Option<Command> {
    let words = normalize(heard);
    let words = words.strip_prefix("aether ").or_else(|| words.strip_prefix("eter ")).unwrap_or(&words);
    match words {
        "deja de escuchar" | "para de escuchar" | "deja de oir" | "adios" | "hasta luego" => Some(Command::StopListening),
        "para" | "detente" | "cancela" | "cancelar" | "basta" | "alto" => Some(Command::Cancel),
        _ => None,
    }
}

/// What an urgent word asks of a computer control session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgent {
    /// «para»: the hands stop and the task ends.
    Stop,
    /// «espera»: the hands stay still until «sigue».
    Pause,
    /// «sigue».
    Resume,
}

const STOP: [&str; 9] = ["para", "para ya", "detente", "alto", "basta", "cancela", "cancelar", "frena", "stop"];
const PAUSE: [&str; 5] = ["espera", "espera un momento", "un momento", "aguanta", "pausa"];
const RESUME: [&str; 4] = ["sigue", "ya sigue", "continua", "reanuda"];
/// Words that before one of `STOP` make it part of an instruction: «pulsa cancelar» names a button, «más alto» a place.
const NOT_A_NAME: [&str; 32] = [
    "el", "la", "un", "una", "al", "de", "en", "y", "o", "que", "es", "mas", "menos", "muy", "tan", "pulsa", "presiona", "aprieta",
    "toca", "clic", "click", "dale", "elige", "selecciona", "marca", "busca", "escribe", "pon", "boton", "tecla", "opcion", "volumen",
];

/// The stop and pause phrases the Windows recognizer listens for by itself while it takes dictation, so that they need no
/// transcription. No resume word is here: one heard by mistake would set the hands moving.
pub(crate) const URGENT_PHRASES: [&str; 20] = [
    "para", "para ya", "no para", "detente", "alto", "basta", "cancela", "cancelar", "frena", "stop", "aether para", "éter para",
    "espera", "espera un momento", "un momento", "aguanta", "no espera", "pausa", "aether espera", "éter espera",
];

/// What an utterance asks of a control session when it is all it says: «para el servidor» asks nothing urgent. One unknown
/// word may come before a stop word, because Whisper writes «Aether» in many ways.
pub(crate) fn urgent(heard: &str) -> Option<Urgent> {
    let heard = normalize(heard);
    let mut words: Vec<&str> = heard.split(' ').filter(|w| !matches!(*w, "aether" | "eter")).collect();
    // «¡Para, para, para!» is one «para».
    words.dedup();
    if words.ends_with(&["por", "favor"]) { words.truncate(words.len() - 2); }
    let all = words.join(" ");
    let all = all.as_str();
    if STOP.contains(&all) { return Some(Urgent::Stop); }
    if PAUSE.contains(&all) { return Some(Urgent::Pause); }
    if RESUME.contains(&all) { return Some(Urgent::Resume); }
    let (first, rest) = all.split_once(' ')?;
    if STOP.contains(&rest) && !NOT_A_NAME.contains(&first) { return Some(Urgent::Stop); }
    (first == "no" && PAUSE.contains(&rest)).then_some(Urgent::Pause)
}

/// What a typed line that is only an order to stop asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// «para»: what AETHER is doing now.
    Turn,
    /// «para todo»: that, the jobs of the chat and what goes on alone.
    Everything,
}

/// Typed for one of `STOP`, but never heard as a whole phrase.
const STOP_TYPED: [&str; 7] = ["deten", "parate", "paralo", "detenlo", "parar", "detener", "cancelalo"];
const STOP_EVERYTHING: [&str; 11] = [
    "para todo", "parar todo", "paralo todo", "deten todo", "detener todo", "detenlo todo", "cancela todo", "cancelar todo", "frena todo", "stop todo", "stop all",
];

/// What a typed line asks to stop, when it is all it says: «para el servidor» is an order like any other. Unlike
/// `urgent`, no unknown word is let through: what is typed was not misheard.
pub(crate) fn typed_stop(line: &str) -> Option<Halt> {
    let line = after_no(line.trim());
    // A command has its own way, and neither a question nor a quoted word orders anything.
    if line.starts_with(['/', '!', '@', '"', '\'', '«', '“', '‘', '`', '>']) || line.contains('?') { return None; }
    let said = normalize(line);
    let mut words: Vec<&str> = said.split(' ').filter(|w| !matches!(*w, "aether" | "eter" | "oye" | "bro" | "ya" | "porfa" | "porfavor")).collect();
    if let Some(at) = words.windows(2).position(|pair| pair == ["por", "favor"]) { words.drain(at..at + 2); }
    words.dedup();
    let all = words.join(" ");
    if STOP_EVERYTHING.contains(&all.as_str()) { return Some(Halt::Everything); }
    (STOP.contains(&all.as_str()) || STOP_TYPED.contains(&all.as_str())).then_some(Halt::Turn)
}

/// Whether a typed line stops first and then says something else: «para, usa la otra rama», «no, para. Está mal».
pub(crate) fn leading_stop(line: &str) -> bool {
    let line = after_no(line.trim()).trim_start_matches('¡');
    // The dot of «stop.sh» or «para.txt» belongs to a name and ends nothing.
    let ends = |&(at, c): &(usize, char)| matches!(c, ',' | ';' | '!' | '\n') || (c == '.' && !line[at + 1..].starts_with(char::is_alphanumeric));
    let Some((at, _)) = line.char_indices().find(ends) else { return false };
    let (first, rest) = (&line[..at], normalize(&line[at + 1..]));
    // «para, por favor, el servidor», «para, por ejemplo, las fotos»; «alto, 30 px».
    !rest.is_empty() && !rest.starts_with("por ") && normalize(first) != "alto" && typed_stop(first) == Some(Halt::Turn)
}

/// The line without a «no,» before it. «no para» without the comma says that something does not stop.
fn after_no(line: &str) -> &str {
    let bare = line.trim_start_matches('¡');
    match bare.get(..2) {
        Some(no) if no.eq_ignore_ascii_case("no") && bare[2..].starts_with([',', '.', '!']) => bare[3..].trim_start(),
        _ => line,
    }
}

/// Whether `phrase` appears word for word in `text`: a keyword the voice is itself reading is no user's word.
pub(crate) fn contains_phrase(text: &str, phrase: &str) -> bool {
    let (text, phrase) = (normalize(text), normalize(phrase));
    !phrase.is_empty() && format!(" {text} ").contains(&format!(" {phrase} "))
}

/// Whether what the microphone heard is the voice's own reply coming back from the speakers: most of its word pairs are
/// in what was just read aloud. Two words or fewer are never echo («no», «sí, gracias»): the user's short answers pass.
pub(crate) fn is_echo(heard: &str, spoken: &str) -> bool {
    let heard = normalize(heard);
    let heard: Vec<&str> = heard.split(' ').filter(|w| !w.is_empty()).collect();
    if heard.len() < 3 { return false; }
    let spoken = normalize(spoken);
    let spoken: Vec<&str> = spoken.split(' ').filter(|w| !w.is_empty()).collect();
    let pairs: std::collections::HashSet<(&str, &str)> = spoken.windows(2).map(|w| (w[0], w[1])).collect();
    let found = heard.windows(2).filter(|w| pairs.contains(&(w[0], w[1]))).count();
    found * 10 >= (heard.len() - 1) * 6
}

/// Whisper turns silence and noise into stock phrases of the videos it learned from; those are no words of the user.
pub(crate) fn is_hallucination(text: &str) -> bool {
    let words = normalize(text);
    if words.is_empty() { return true; }
    const STOCK: [&str; 9] = [
        "amara org", "subtitulos realizados por", "subtitulos por", "subtitulado por", "gracias por ver",
        "suscribete", "transcripcion por", "musica", "silencio",
    ];
    let bracketed = { let t = text.trim(); (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')')) };
    bracketed || STOCK.iter().any(|stock| words == *stock || (words.contains(stock) && *stock != "musica" && *stock != "silencio"))
}

/// What of a reply is read aloud: the prose of its markdown, with code and tables named instead of read, links by their
/// words and addresses as «un enlace», and at most `MAX_SPOKEN` characters, cut at a sentence.
pub(crate) fn speakable(reply: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let (mut in_code, mut code_said, mut table_said) = (false, false, false);
    for line in reply.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if !in_code && !code_said { parts.push(CODE_ON_SCREEN.to_owned()); code_said = true; }
            in_code = !in_code;
            continue;
        }
        if in_code || trimmed.is_empty() { continue; }
        if trimmed.starts_with('|') {
            if !table_said { parts.push(TABLE_ON_SCREEN.to_owned()); table_said = true; }
            continue;
        }
        let line = trimmed.trim_start_matches('#').trim_start_matches('>').trim();
        let line = strip_marker(line);
        let line = plain(line);
        if line.is_empty() { continue; }
        // A line without its own stop ends its sentence: list items are read one after the other, not as one.
        let ends = line.ends_with(['.', '!', '?', ':', ';', '…']);
        parts.push(if ends { line } else { format!("{line}.") });
    }
    let all = parts.join(" ");
    cut(&all)
}

/// A list item's bullet or number, gone.
fn strip_marker(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ ")) { return rest; }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        if let Some(rest) = line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") ")) { return rest; }
    }
    line
}

/// Inline markdown made prose: links by their words, addresses as «un enlace», no emphasis or code marks.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        // [words](address)
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(close) = after.find("](") {
                if let Some(end) = after[close + 2..].find(')') {
                    out.push_str(&after[..close]);
                    rest = &after[close + 2 + end + 1..];
                    continue;
                }
            }
        }
        if rest.starts_with("http://") || rest.starts_with("https://") {
            out.push_str("un enlace");
            rest = rest.find(char::is_whitespace).map_or("", |at| &rest[at..]);
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        // An underscore inside a word (`snake_case`) is part of it; at its edge it is an emphasis mark.
        let inside_word = c == '_' && out.chars().last().is_some_and(char::is_alphanumeric) && rest[1..].chars().next().is_some_and(char::is_alphanumeric);
        if !matches!(c, '*' | '_' | '`') || inside_word {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` within `MAX_SPOKEN`, cut after its last whole sentence that fits, and `REST_ON_SCREEN` after it.
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_SPOKEN { return text.to_owned(); }
    let head: String = text.chars().take(MAX_SPOKEN).collect();
    let end = head.rfind(['.', '!', '?', '…']).map(|at| at + head[at..].chars().next().map_or(1, char::len_utf8));
    let head = match end { Some(end) if end > MAX_SPOKEN / 3 => head[..end].to_owned(), _ => head.rsplit_once(' ').map_or(head.clone(), |(h, _)| h.to_owned()) };
    format!("{} {REST_ON_SCREEN}", head.trim_end())
}

/// `text` in the pieces the natural voice reads one after the other: whole sentences, the short ones joined, none much
/// longer than `MAX_PIECE`.
pub(crate) fn pieces(text: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        let stop = matches!(c, '.' | '!' | '?' | '…' | ';' | ':');
        if (stop && chars.peek().is_none_or(|n| n.is_whitespace())) || (current.len() >= MAX_PIECE && c == ',') || current.len() >= MAX_PIECE * 2 {
            let s = current.trim().to_owned();
            if !s.is_empty() { sentences.push(s); }
            current.clear();
        }
    }
    let tail = current.trim();
    if !tail.is_empty() { sentences.push(tail.to_owned()); }
    let mut out: Vec<String> = Vec::new();
    for s in sentences {
        match out.last_mut() {
            Some(last) if last.len() < MIN_PIECE && last.len() + 1 + s.len() <= MAX_PIECE => { last.push(' '); last.push_str(&s); }
            _ => out.push(s),
        }
    }
    out
}
