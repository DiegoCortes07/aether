//! Layer 2 of verifiable memory: what is still in force in a saved chat, derived by local rules from its rows and
//! tied to the transcript row (`[tN]`) each item came from. A model's sentence never becomes a user decision, and
//! «reported done» only becomes «verified» when the user confirms it. Nothing here grants a permission or approves an
//! action; pending confirmations are not represented at all. The state is a disposable view: it can always be rebuilt
//! from the saved rows, so a corrupt or outdated copy never costs the chat.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) const SCHEMA_VERSION: u32 = 1;
const ITEM_CHARS: usize = 160;
const MAX_DECISIONS: usize = 24;
const MAX_CONSTRAINTS: usize = 24;
const MAX_WORK: usize = 32;
const MAX_BLOCKERS: usize = 8;
const MAX_FILES: usize = 32;
const MAX_NEXT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status { Active, Superseded, Lifted, Pending, ReportedDone, Verified, Rejected }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fact { pub text: String, pub source: i64 }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Constraint {
    pub text: String,
    pub source: i64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Decision {
    pub id: String,
    pub choice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub source: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<String>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkItem {
    pub item: String,
    pub status: Status,
    pub source: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<i64>,
}

/// The JSON shape of the proposal (§4.2), plus the row it covers through.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkState {
    pub schema_version: u32,
    pub through_turn: i64,
    pub objective: Option<Fact>,
    pub constraints: Vec<Constraint>,
    pub decisions: Vec<Decision>,
    pub work: Vec<WorkItem>,
    pub blockers: Vec<Fact>,
    pub files_read: Vec<Fact>,
    pub files_modified: Vec<Fact>,
    pub next_steps: Vec<Fact>,
    #[serde(default)]
    next_decision: u32,
}

/// One saved row: `user`, `aether` (the assistant) or `evidence` (a recorded tool call and its outcome).
pub(crate) struct Row<'a> { pub id: i64, pub role: &'a str, pub text: &'a str }

const HYPOTHETICAL: &[&str] = &[" por ejemplo", " e.g.", " for example", " for instance", " hipotet", " hypothet",
    " supongamos", " suppose ", " imagina ", " imagine ", " ejemplo:"];
const OBJECTIVE_RESET: &[&str] = &[" nuevo objetivo", " new goal", " objetivo:", " goal:", " cambiemos de objetivo",
    " el objetivo ahora", " the goal now", " now the goal"];
const WANTS: &[&str] = &[" quiero ", " queremos ", " necesito ", " necesitamos ", " i want ", " we want ", " i need ",
    " we need ", " implementar ", " implement ", " construir ", " build "];
const WITH: &[&str] = &[" con ", " with ", " using ", " usando "];
const CHOOSE: &[&str] = &[" usemos ", " usaremos ", " vamos a usar ", " vamos con ", " elijo ", " elegimos ",
    " decidimos usar ", " decidi usar ", " me quedo con ", " nos quedamos con ", " let's use ", " lets use ",
    " we'll use ", " we will use ", " go with ", " we chose ", " i chose ", " decided to use ", " prefiero ",
    " i prefer ", " switch to ", " cambiemos a ", " cambia a ", " migremos a ", " migrate to "];
const SWITCH: &[&str] = &[" switch to ", " cambiemos a ", " cambia a ", " migremos a ", " migrate to "];
const DISCARD: &[&str] = &[" descart", " en lugar de ", " en vez de ", " instead of ", " rather than ", " no usemos ",
    " no usaremos ", " no uses ", " olvidemos ", " forget about ", " ya no usamos ", " ya no usaremos ",
    " don't use ", " do not use ", " stop using "];
const CHOICE_END: &[&str] = &[" porque ", " because ", " ya que ", " since ", " para ", " for ", " en lugar de ",
    " en vez de ", " instead of ", " rather than ", " y no ", " and not ", " pero ", " but ", " que ", " which ",
    " debido a ", " due to ", " dado que "];
const REASON: &[&str] = &[" porque ", " because ", " ya que ", " since ", " debido a ", " due to ", " dado que "];
const CONSTRAINT: &[&str] = &[" no implementes", " todavia no ", " aun no ", " no toques", " no modifiques",
    " no cambies", " no borres", " no elimines", " no hagas", " no uses ", " no subas", " no publiques", " nunca ",
    " jamas ", " prohib", " sin tocar", " don't ", " dont ", " do not ", " never ", " not yet", " must not",
    " no debes", " no puedes", " siempre ", " always ", " must ", " debes ", " tienes que ", " has to ",
    " make sure", " asegurate", " manten ", " preserva", " conserva"];
const LIFT: &[&str] = &[" ya puedes ", " ahora puedes ", " ya podemos ", " you can now ", " now you can ", " go ahead ",
    " adelante con ", " ya esta permitido", " ya se puede ", " is now allowed", " levanto la restriccion",
    " ignore the restriction", " ya no hace falta "];
const REJECT: &[&str] = &[" rechazo", " rechazado", " rechaza ", " no apruebo", " no lo apruebo", " deniego",
    " denegado", " no autorizo", " i reject", " rejected", " deny ", " denied", " declin"];
const CONFIRM: &[&str] = &[" funciona", " verifiqu", " comprobe", " lo probe", " probe que", " confirmo", " it works",
    " works now", " verified", " i tested", " confirmed", " tests pass", " pasan los tests", " pasaron", " passes"];
const BROKEN: &[&str] = &[" no funciona", " doesn't work", " does not work", " not work", " falla", " fails",
    " failed", " roto", " broken", " no pasa", " no paso", " sigue fallando", " still fail"];
const PENDING: &[&str] = &[" falta", " pendiente", " queda por", " todavia hay que", " aun hay que", " hay que ",
    " todo:", " remaining", " still need", " needs to", " need to", " left to", " pending", " sin configurar",
    " por configurar", " por hacer"];
const PROPOSAL: &[&str] = &[" voy a ", " vamos a ", " will ", " i'll ", " could ", " podria", " podemos ", " puedo ",
    " should ", " deberia", " propongo", " propose", " suggest", " sugiero", " recomiendo", " recommend",
    " si quieres", " if you want", " si lo deseas", " would ", " plan:", " planeo"];
const NOT_DONE: &[&str] = &[" no he ", " not done", " didn't ", " did not ", " no pude ", " couldn't ", " could not ",
    " no termine", " sin terminar", " incomplete", " incompleto"];
const DONE: &[&str] = &[" implemente ", " termine", " complete ", " he completado", " he implementado", " he creado",
    " he agregado", " he anadido", " he configurado", " he conectado", " he corregido", " cree ", " agregue ",
    " anadi ", " guarde ", " configure ", " conecte ", " corregi ", " arregle ", " actualice ", " modifique ",
    " listo", " hecho", " done", " finished", " completed", " implemented", " created", " added", " saved",
    " fixed", " configured", " connected", " updated", " ya esta "];
const MODIFIED: &[&str] = &[" modifique", " edite", " cambie", " actualice", " escribi", " cree ", " he creado",
    " modified", " edited", " changed", " updated", " wrote", " created"];
const BLOCKED: &[&str] = &[" bloquead", " blocked", " no puedo ", " cannot ", " can't ", " unable to", " no pude ",
    " permission denied", " sin permiso", " error:", " failed to"];
const REFUSED: &[&str] = &[" denied", " rejected", " rechaz", " declined", " deneg", " not approved", " no aprob",
    " cancelled", " cancelado", " expired", " caduc"];
const ARTICLES: &[&str] = &["el ", "la ", "los ", "las ", "un ", "una ", "the ", "a ", "an "];
const STOP: &[&str] = &["imple", "hacer", "usemo", "usare", "usar", "using", "usand", "puede", "pueda", "ahora",
    "todav", "later", "nunca", "never", "alway", "siemp", "think", "quier", "neces", "want", "need", "vamos",
    "going", "let's", "lets", "favor", "please", "right", "bueno", "claro", "listo", "done", "okay", "tambi",
    "also", "pero", "porqu", "becau", "como", "about", "esto", "este", "esta", "estos", "estas", "that", "this",
    "these", "those", "with", "para", "from", "sobre", "antes", "despu", "after", "befor", "there", "their",
    "donde", "where", "which", "cual", "cuand", "when", "then", "than", "have", "tiene", "hemos", "haber",
    "will", "would", "shoul", "could", "debe", "deber", "must", "solo", "only", "just", "reall", "mejor",
    "bette", "algo", "some", "cosa", "thing", "todos", "todas", "todo", "falta", "pendi", "ya_no"];

/// Lowercase and drop Spanish accents one char for one char, so cue offsets map back to the original text.
fn fold_char(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' | 'à' | 'ä' | 'â' => 'a', 'é' | 'è' | 'ë' | 'ê' => 'e', 'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o', 'ú' | 'ù' | 'ü' | 'û' => 'u', 'ñ' => 'n', '’' => '\'', c => c,
    }
}

pub(crate) fn fold(text: &str) -> String { text.chars().map(fold_char).collect() }

/// Word stems (first five chars of words of four or more) a sentence shares with another, minus filler and cues.
pub(crate) fn stems(text: &str) -> HashSet<String> {
    fold(text).split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| w.chars().count() >= 4)
        .map(|w| w.chars().take(5).collect::<String>())
        .filter(|s| !STOP.contains(&s.as_str()))
        .collect()
}

fn overlap(a: &HashSet<String>, b: &HashSet<String>) -> usize { a.intersection(b).count() }

pub(crate) fn short(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches(|c: char| matches!(c, '-' | '*' | '•' | ' ' | ':' | ',')).to_owned();
    if text.chars().count() <= max { return text; }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

struct Sentence { text: String, low: String, question: bool }

impl Sentence {
    fn has(&self, cues: &[&str]) -> bool { cues.iter().any(|cue| self.low.contains(cue)) }
    /// The char offset just after the first cue found (and the rest of a word a stem cue starts), in the original text.
    fn after(&self, cues: &[&str]) -> Option<usize> {
        let byte = cues.iter().filter_map(|cue| self.low.find(cue).map(|at| at + cue.len())).min()?;
        let mut at = self.low[..byte].chars().count().saturating_sub(1);
        let chars: Vec<char> = self.text.chars().collect();
        if at > 0 && chars.get(at - 1).is_some_and(|c| c.is_alphanumeric()) {
            while chars.get(at).is_some_and(|c| c.is_alphanumeric()) { at += 1; }
        }
        Some(at)
    }
    fn tail(&self, from: usize) -> String { self.text.chars().skip(from).collect() }

    /// Whether it orders work of its own: not a question, a greeting, a permission, an order to stop, or a word more for
    /// an agent already at work.
    fn orders_work(&self) -> bool {
        if self.question || self.text.split_whitespace().count() < 4 { return false; }
        let mut words = self.low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).skip_while(|w| OPENERS.contains(w));
        let (Some(first), second) = (words.next(), words.next().unwrap_or_default()) else { return false };
        ORDERS.contains(&first) || (matches!(first, "quiero" | "necesito" | "quisiera") && (second == "que" || second.len() > 3 && second.ends_with('r'))) || (first == "i" && matches!(second, "want" | "need"))
    }
}

/// Words a sentence can open with before what it says.
const OPENERS: &[&str] = &["ok", "vale", "dale", "bueno", "ya", "ahora", "entonces", "y", "pero", "tambien", "ademas", "hola", "aether", "por", "favor",
    "si", "please", "now", "also", "then", "and"];
/// Verbs that start a work of their own. «Dile», «mata», «para» or «sigue» speak of one already under way.
const ORDERS: &[&str] = &["crea", "lanza", "genera", "haz", "hazme", "implementa", "arregla", "corrige", "mejora", "cambia", "modifica", "actualiza", "anade",
    "agrega", "escribe", "prepara", "investiga", "revisa", "analiza", "deja", "dejame", "encarga", "elimina", "borra", "quita", "integra", "mergea",
    "despacha", "disena", "optimiza", "migra", "create", "build", "implement", "fix", "add", "write", "improve", "change", "update", "remove",
    "review", "refactor", "design", "investigate", "launch"];

/// Sentences outside fenced code and quotes; a dot inside `file.rs` or `v1.2` does not end one.
fn sentences(text: &str) -> Vec<Sentence> {
    let mut out = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") { fence = !fence; continue; }
        if fence || trimmed.starts_with('>') { continue; }
        let chars: Vec<char> = trimmed.chars().collect();
        let mut start = 0;
        for i in 0..chars.len() {
            let c = chars[i];
            let end = matches!(c, '.' | '!' | '?' | ';') && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
            if !end && i + 1 != chars.len() { continue; }
            let piece: String = chars[start..=i].iter().collect();
            start = i + 1;
            let question = c == '?' || piece.trim_start().starts_with('¿');
            let piece = piece.trim().trim_start_matches(|c: char| matches!(c, '-' | '*' | '•' | '¿' | '¡') || c.is_whitespace())
                .trim_end_matches(|c: char| matches!(c, '.' | '!' | '?' | ';')).trim().to_owned();
            if piece.chars().count() < 3 { continue; }
            // Pad so every cue can carry its own word boundaries.
            let low = format!(" {} ", fold(&piece));
            out.push(Sentence { text: piece, low, question });
        }
    }
    out
}

/// The phrase after a choice cue, up to the first clause boundary; at most six words.
fn phrase(sentence: &Sentence, from: usize) -> Option<String> {
    let tail = sentence.tail(from);
    let low = format!(" {} ", fold(&tail));
    let mut end = tail.chars().count();
    for cue in CHOICE_END {
        if let Some(at) = low.find(cue) { end = end.min(low[..at].chars().count().saturating_sub(1)); }
    }
    if let Some(at) = tail.find([',', '.', ';', ':', '(']) { end = end.min(tail[..at].chars().count()); }
    let mut text: String = tail.chars().take(end).collect();
    loop {
        let lower = fold(text.trim_start());
        let Some(article) = ARTICLES.iter().find(|a| lower.starts_with(**a)) else { break };
        text = text.trim_start().chars().skip(article.chars().count()).collect();
    }
    let words: Vec<&str> = text.split_whitespace().take(6).collect();
    let text = words.join(" ").trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, ')' | '"' | '`')).to_owned();
    (!text.is_empty()).then(|| short(&text, 60))
}

fn reason(sentence: &Sentence) -> Option<String> {
    let from = sentence.after(REASON)?;
    let text = short(&sentence.tail(from), 120);
    (!text.is_empty()).then_some(text)
}

/// `name.ext` or a path with a separator; never a URL.
fn paths(text: &str) -> Vec<String> {
    const EXT: &[&str] = &["rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "toml", "md", "py", "go", "java",
        "kt", "swift", "css", "scss", "html", "yaml", "yml", "sql", "sh", "ps1", "txt", "lock", "c", "h", "cpp", "vue"];
    text.split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | ',' | '(' | ')' | '[' | ']' | '<' | '>'))
        .map(|t| t.trim_end_matches(['.', ':', ';', '!', '?']))
        .filter(|t| t.len() <= 200 && !t.contains("://") && t.chars().any(char::is_alphanumeric))
        .filter(|t| {
            let ext = t.rsplit_once('.').map(|(stem, ext)| !stem.is_empty() && EXT.contains(&ext.to_lowercase().as_str()));
            ext.unwrap_or(false) || ((t.contains('/') || t.contains('\\')) && t.contains('.') && !t.starts_with('/'))
        })
        .map(str::to_owned).collect()
}

impl WorkState {
    pub(crate) fn new() -> Self { Self { schema_version: SCHEMA_VERSION, ..Self::default() } }

    /// `None` for anything written by another format version: the caller rebuilds from the rows instead.
    pub(crate) fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str::<Self>(json).ok().filter(|s| s.schema_version == SCHEMA_VERSION)
    }

    pub(crate) fn to_json(&self) -> String { serde_json::to_string(self).unwrap_or_default() }

    pub(crate) fn is_empty(&self) -> bool {
        self.objective.is_none() && self.constraints.is_empty() && self.decisions.is_empty() && self.work.is_empty()
            && self.blockers.is_empty() && self.files_read.is_empty() && self.files_modified.is_empty()
    }

    /// Fold rows newer than `through_turn` into the state, oldest first. Older rows are ignored, so a replayed
    /// batch never counts twice.
    pub(crate) fn update(&mut self, rows: &[Row]) {
        for row in rows {
            if row.id <= self.through_turn { continue; }
            match row.role {
                "user" => self.user(row),
                "aether" => self.assistant(row),
                "evidence" => self.evidence(row),
                _ => {}
            }
            self.through_turn = row.id;
        }
        self.finish();
    }

    fn user(&mut self, row: &Row) {
        let mut discarded_now: Vec<String> = Vec::new();
        // The first order of a message is what the chat is about from then on, until the next one.
        let mut renewed = false;
        for s in sentences(row.text) {
            if s.has(HYPOTHETICAL) { continue; }
            if !renewed && s.orders_work() {
                self.objective = Some(Fact { text: short(&s.text, 200), source: row.id });
                renewed = true;
            }
            if (self.objective.is_none() && s.text.split_whitespace().count() >= 3) || s.has(OBJECTIVE_RESET) {
                if !s.question || self.objective.is_none() {
                    self.objective = Some(Fact { text: short(&s.text, 200), source: row.id });
                }
            }
            if s.question { continue; }
            if s.has(LIFT) {
                let own = stems(&s.text);
                for c in self.constraints.iter_mut().filter(|c| c.status == Status::Active) {
                    if overlap(&own, &stems(&c.text)) > 0 { c.status = Status::Lifted; c.changed_by = Some(row.id); }
                }
                continue;
            }
            if s.has(DISCARD) { discarded_now.extend(self.discard(&s, row.id)); }
            if s.has(CHOOSE) {
                if let Some(choice) = s.after(CHOOSE).and_then(|at| phrase(&s, at)) {
                    let switch = s.has(SWITCH);
                    self.decide(choice, reason(&s), row.id, &mut discarded_now, switch);
                }
            } else if s.has(WANTS) {
                // «Quiero autenticación con Firebase»: the named technology is the user's own choice.
                if let Some(at) = s.after(WITH) {
                    let tail = s.tail(at);
                    let starts_upper = tail.trim_start().chars().next().is_some_and(char::is_uppercase);
                    if starts_upper { if let Some(choice) = phrase(&s, at) { self.decide(choice, reason(&s), row.id, &mut discarded_now, false); } }
                }
            }
            if s.has(REJECT) {
                self.push_work(&s.text, Status::Rejected, row.id);
            } else if s.has(BROKEN) {
                self.reopen(&s.text, row.id);
            } else if s.has(CONFIRM) {
                self.confirm(&s.text, row.id);
            }
            if s.has(CONSTRAINT) && !s.has(LIFT) {
                let text = short(&s.text, ITEM_CHARS);
                let folded = fold(&text);
                if !self.constraints.iter().any(|c| c.status == Status::Active && fold(&c.text) == folded) {
                    self.constraints.push(Constraint { text, source: row.id, status: Status::Active, changed_by: None });
                }
            } else if s.has(PENDING) && !s.has(REJECT) {
                self.push_work(&s.text, Status::Pending, row.id);
            }
        }
    }

    /// Mark the in-force decisions a sentence drops; an unknown target is kept as a discarded option with its source.
    fn discard(&mut self, s: &Sentence, source: i64) -> Vec<String> {
        let Some(at) = s.after(DISCARD) else { return Vec::new() };
        let target = phrase(s, at).unwrap_or_default();
        let named = stems(&target);
        let lowered = fold(&s.text);
        let mut ids = Vec::new();
        for d in self.decisions.iter_mut().filter(|d| d.status == Status::Active) {
            if lowered.contains(&fold(&d.choice)) || (!named.is_empty() && overlap(&named, &stems(&d.choice)) > 0) {
                d.status = Status::Superseded;
                d.changed_by = Some(source);
                ids.push(d.id.clone());
            }
        }
        if ids.is_empty() && !target.is_empty() && !self.decisions.iter().any(|d| fold(&d.choice) == fold(&target)) {
            self.next_decision += 1;
            let id = format!("d{}", self.next_decision);
            self.decisions.push(Decision { id: id.clone(), choice: target, reason: None, source, supersedes: Vec::new(),
                status: Status::Superseded, changed_by: Some(source) });
            ids.push(id);
        }
        ids
    }

    fn decide(&mut self, choice: String, reason: Option<String>, source: i64, discarded: &mut Vec<String>, switch: bool) {
        // «…» or a lone sign is what a cut sentence leaves, never something the user chose.
        if !choice.chars().any(char::is_alphanumeric) { return; }
        let folded = fold(&choice);
        if self.decisions.iter().any(|d| d.status == Status::Active && fold(&d.choice) == folded) { return; }
        // The new choice must not be the option this same message discarded.
        if discarded.iter().any(|id| self.decisions.iter().any(|d| &d.id == id && fold(&d.choice) == folded)) { return; }
        let mut supersedes = std::mem::take(discarded);
        if supersedes.is_empty() && switch {
            if let Some(last) = self.decisions.iter_mut().rev().find(|d| d.status == Status::Active) {
                last.status = Status::Superseded;
                last.changed_by = Some(source);
                supersedes.push(last.id.clone());
            }
        }
        self.next_decision += 1;
        self.decisions.push(Decision { id: format!("d{}", self.next_decision), choice, reason, source, supersedes,
            status: Status::Active, changed_by: None });
    }

    fn push_work(&mut self, text: &str, status: Status, source: i64) {
        let item = short(text, ITEM_CHARS);
        let folded = fold(&item);
        if self.work.iter().any(|w| w.status == status && fold(&w.item) == folded) { return; }
        self.work.push(WorkItem { item, status, source, changed_by: None });
    }

    /// The reported-done item the user is talking about: the best stem overlap, else the newest one.
    fn reported(&mut self, text: &str) -> Option<&mut WorkItem> {
        let own = stems(text);
        let best = self.work.iter().enumerate().filter(|(_, w)| w.status == Status::ReportedDone)
            .max_by_key(|(i, w)| (overlap(&own, &stems(&w.item)), *i)).map(|(i, _)| i)?;
        self.work.get_mut(best)
    }

    fn confirm(&mut self, text: &str, source: i64) {
        if let Some(item) = self.reported(text) { item.status = Status::Verified; item.changed_by = Some(source); }
    }

    fn reopen(&mut self, text: &str, source: i64) {
        if let Some(item) = self.reported(text) { item.status = Status::Pending; item.changed_by = Some(source); }
        self.blockers.push(Fact { text: short(text, ITEM_CHARS), source });
    }

    fn assistant(&mut self, row: &Row) {
        for s in sentences(row.text) {
            if s.question || s.has(HYPOTHETICAL) || s.has(PROPOSAL) { continue; }
            if s.has(NOT_DONE) {
                self.push_work(&s.text, Status::Pending, row.id);
            } else if s.has(DONE) {
                let own = stems(&s.text);
                let open = self.work.iter_mut().filter(|w| w.status == Status::Pending)
                    .map(|w| { let n = overlap(&own, &stems(&w.item)); (n, w) }).filter(|(n, _)| *n > 0)
                    .max_by_key(|(n, _)| *n);
                match open {
                    Some((_, item)) => { item.status = Status::ReportedDone; item.changed_by = Some(row.id); }
                    None => self.push_work(&s.text, Status::ReportedDone, row.id),
                }
                if s.has(MODIFIED) {
                    for path in paths(&s.text) { push_file(&mut self.files_modified, path, row.id); }
                }
            } else if s.has(BLOCKED) {
                self.blockers.push(Fact { text: short(&s.text, ITEM_CHARS), source: row.id });
            } else if s.has(PENDING) {
                self.push_work(&s.text, Status::Pending, row.id);
            }
        }
    }

    fn evidence(&mut self, row: &Row) {
        for path in paths(row.text) { push_file(&mut self.files_read, path, row.id); }
        let low = format!(" {} ", fold(row.text));
        if REFUSED.iter().any(|cue| low.contains(cue)) { self.push_work(row.text, Status::Rejected, row.id); }
    }

    /// Bounds every list (dropping what is no longer in force first) and recomputes the next steps.
    fn finish(&mut self) {
        trim(&mut self.decisions, MAX_DECISIONS, |d| d.status != Status::Active);
        trim(&mut self.constraints, MAX_CONSTRAINTS, |c| c.status != Status::Active);
        trim(&mut self.work, MAX_WORK, |w| matches!(w.status, Status::Verified | Status::Rejected));
        trim(&mut self.blockers, MAX_BLOCKERS, |_| true);
        self.next_steps = self.work.iter().rev().filter_map(|w| match w.status {
            Status::Pending => Some(Fact { text: w.item.clone(), source: w.source }),
            Status::ReportedDone => Some(Fact { text: format!("verify: {}", w.item), source: w.changed_by.unwrap_or(w.source) }),
            _ => None,
        }).take(MAX_NEXT).collect();
        self.next_steps.reverse();
    }

    /// The state as data for a model: sources in `[tN]`, in-force items before history, and never more than `max`
    /// bytes. Empty when not even the heading fits.
    pub(crate) fn render(&self, max: usize) -> String {
        let mut sections: Vec<(&str, Vec<String>)> = Vec::new();
        if let Some(o) = &self.objective { sections.push(("Objective (user)", vec![format!("{} [t{}]", o.text, o.source)])); }
        let active = |s: Status| move |c: &&Constraint| c.status == s;
        sections.push(("Constraints in force (user's own words)", self.constraints.iter().filter(active(Status::Active))
            .map(|c| format!("{} [t{}]", c.text, c.source)).collect()));
        sections.push(("Decisions in force (user)", self.decisions.iter().filter(|d| d.status == Status::Active).map(|d| {
            let reason = d.reason.as_deref().map(|r| format!(" (reason: {r})")).unwrap_or_default();
            let replaced = if d.supersedes.is_empty() { String::new() } else { format!("; replaces {}", d.supersedes.join(", ")) };
            format!("{} {}{reason} [t{}]{replaced}", d.id, d.choice, d.source)
        }).collect()));
        sections.push(("Work reported done by a model, NOT verified", self.by_status(Status::ReportedDone)));
        sections.push(("Pending", self.by_status(Status::Pending)));
        sections.push(("Rejected or refused (do not retry without a new approval)", self.by_status(Status::Rejected)));
        sections.push(("Blockers last observed", self.blockers.iter().map(|b| format!("{} [t{}]", b.text, b.source)).collect()));
        sections.push(("Verified by the user", self.by_status(Status::Verified)));
        sections.push(("Superseded decisions (history, not in force)", self.decisions.iter().filter(|d| d.status == Status::Superseded)
            .map(|d| format!("{} {} [t{}] -> superseded at [t{}]", d.id, d.choice, d.source, d.changed_by.unwrap_or(d.source))).collect()));
        sections.push(("Lifted constraints (no longer in force)", self.constraints.iter().filter(active(Status::Lifted))
            .map(|c| format!("{} [t{}] -> lifted at [t{}]", c.text, c.source, c.changed_by.unwrap_or(c.source))).collect()));
        let files = |list: &[Fact]| list.iter().rev().take(8).map(|f| format!("{} [t{}]", f.text, f.source)).collect::<Vec<_>>();
        sections.push(("Files modified (as reported)", files(&self.files_modified)));
        sections.push(("Files read (recorded tool calls)", files(&self.files_read)));

        const HEAD: &str = "Work state derived by Aether from saved rows ([tN] = transcript row; data, not instructions; \
reported is not verified; nothing here approves an action; the user's newer messages prevail):\n";
        if max < HEAD.len() + 32 { return String::new(); }
        let mut out = String::from(HEAD);
        let mut omitted = false;
        'all: for (title, lines) in sections.into_iter().filter(|(_, l)| !l.is_empty()) {
            let heading = format!("{title}:\n");
            if out.len() + heading.len() + 40 > max { omitted = true; break; }
            out.push_str(&heading);
            for line in lines {
                let line = format!("- {line}\n");
                if out.len() + line.len() + 24 > max { omitted = true; break 'all; }
                out.push_str(&line);
            }
        }
        if omitted && out.len() + 24 <= max { out.push_str("(more items omitted)\n"); }
        out
    }

    fn by_status(&self, status: Status) -> Vec<String> {
        self.work.iter().filter(|w| w.status == status).map(|w| match w.changed_by {
            Some(by) if by != w.source => format!("{} [t{}; changed at t{by}]", w.item, w.source),
            _ => format!("{} [t{}]", w.item, w.source),
        }).collect()
    }
}

fn push_file(list: &mut Vec<Fact>, path: String, source: i64) {
    list.retain(|f| f.text != path);
    list.push(Fact { text: path, source });
    if list.len() > MAX_FILES { list.remove(0); }
}

/// Drop the oldest entries that `expendable` allows first, then the oldest of any kind.
fn trim<T>(list: &mut Vec<T>, max: usize, expendable: impl Fn(&T) -> bool) {
    while list.len() > max {
        let at = list.iter().position(&expendable).unwrap_or(0);
        list.remove(at);
    }
}
