//! What a task asks for, told apart from what it only names. Pure: the folded text goes in, a [`Reading`] comes out.
//!
//! «Desarrolla lo que detalla docs/plan.md» asks to build and names a document; «actualiza docs/plan.md» asks to write one.
//! The words are the same, so the router cannot count them alone. Two things are read here:
//!
//! - **What is named**: a path, a branch or an identifier, a quoted title, and what follows «según» or «que detalla». None
//!   of it says what kind of work is asked.
//! - **What is asked**: the verbs that head a clause as an order, a duty or a wish («arregla», «hay que arreglar», «que
//!   se arregle»), and whether what they act on is a text or the software. «Explica cómo implementar X» asks to explain.
use super::router;
use crate::aether::backlog::scan_quotes;

/// What stands between a word and the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap { None, Comma, Stop }

#[derive(Debug)]
pub(super) struct Word<'a> {
    pub text: &'a str,
    /// The words of one path or file name share it.
    chunk: usize,
    gap: Gap,
    /// Inside parentheses.
    aside: bool,
    /// Inside quotes: a title, a label, someone's words.
    quoted: bool,
    /// Part of a path, a branch, an address or an identifier.
    named: bool,
    /// Part of the path or the name of a document.
    document: bool,
    /// Part of what a source says: «según el README», «lo que detalla la documentación».
    reported: bool,
    /// Part of the text the task asks to write.
    written: bool,
}

impl Word<'_> {
    /// Whether the word says what is asked, and not only what is named.
    pub fn asks(&self) -> bool { self.written || !(self.quoted || self.named || self.reported) }
    /// Whether the word is worth something when nothing is asked in so many words: a document counts then, and a source
    /// only when the task is to read (`reads`).
    pub fn mentions(&self, reads: bool) -> bool { (self.document || !(self.quoted || self.named)) && (reads || !self.reported) }
}

/// The kind of thing a verb asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Makes software and nothing else, unless its object is a text: «implementa», «desarrolla».
    Build,
    /// Mends what is broken: «arregla», «corrige».
    Repair,
    /// Changes what is there: «mejora», «añade».
    Modify,
    /// Makes something new, of any kind: «crea», «haz».
    Make,
    /// Carries out what something else says: «sigue», «ejecuta».
    Follow,
    /// Reads, explains, searches or reviews.
    Study,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// «arregla», which is also «(el commit) arregla».
    Order,
    Infinitive,
    /// «(que se) arregle».
    Wish,
    /// The English base form.
    Base,
}

/// Spanish verbs in -ar, by their stem.
const REGULAR: &[(Act, &[&str])] = &[
    (Act::Build, &["implement", "desarroll", "codific", "depur"]),
    (Act::Repair, &["arregl", "repar", "solucion"]),
    (Act::Modify, &[
        "agreg", "mejor", "cambi", "modific", "actualiz", "quit", "elimin", "optimiz", "aceler", "migr", "integr", "adapt",
        "ajust", "conect", "simplific", "reemplaz", "incorpor", "configur", "instal", "renombr", "borr", "logr",
    ]),
    (Act::Make, &["gener", "prepar", "mont"]),
    (Act::Follow, &["ejecut", "aplic", "continu"]),
    (Act::Study, &["document", "explic", "busc", "investig", "revis", "audit", "juzg", "analiz", "explor"]),
];
/// Every other verb, by the forms that matter.
const IRREGULAR: &[(Act, Form, &[&str])] = &[
    (Act::Build, Form::Base, &["implement", "develop"]),
    (Act::Repair, Form::Order, &["corrige"]),
    (Act::Repair, Form::Infinitive, &["corregir"]),
    (Act::Repair, Form::Wish, &["corrija", "corrijas", "corrijan"]),
    (Act::Repair, Form::Base, &["fix", "repair"]),
    (Act::Modify, Form::Order, &["anade", "reduce", "resuelve", "pon"]),
    (Act::Modify, Form::Infinitive, &["anadir", "reducir", "resolver", "poner"]),
    (Act::Modify, Form::Wish, &["anada", "anadas", "anadan", "reduzca", "reduzcan", "resuelva", "resuelvas", "resuelvan"]),
    (Act::Modify, Form::Base, &["add", "improve", "change", "update", "remove", "replace", "optimize"]),
    (Act::Make, Form::Order, &["crea", "escribe", "construye", "haz"]),
    (Act::Make, Form::Infinitive, &["crear", "escribir", "construir", "hacer"]),
    (Act::Make, Form::Wish, &["escriba", "escribas", "construya", "construyas", "haga", "hagas"]),
    (Act::Make, Form::Base, &["create", "write", "build", "make", "generate"]),
    (Act::Follow, Form::Order, &["sigue", "cumple"]),
    (Act::Follow, Form::Infinitive, &["seguir", "cumplir"]),
    (Act::Follow, Form::Base, &["follow", "apply", "execute"]),
    (Act::Study, Form::Order, &["resume", "encuentra"]),
    (Act::Study, Form::Infinitive, &["resumir", "encontrar"]),
    (Act::Study, Form::Base, &["document", "explain", "summarize", "search", "find", "research", "review"]),
];
/// What may be stuck to the end of a Spanish verb: «arréglalo».
const PRONOUNS: &[&str] = &["", "lo", "la", "los", "las", "le", "les", "me", "nos", "te", "se", "melo", "mela", "selo", "sela"];
/// What may stand between a verb and what governs it: «cómo se implementa».
const CLITICS: &[&str] = &["se", "me", "te", "le", "les", "nos", "lo", "ya"];

/// Words after which a new order may start.
const JOINS: &[&str] = &[
    "y", "e", "o", "u", "and", "or", "then", "luego", "despues", "tambien", "ademas", "ahora", "primero", "finalmente",
    "entonces", "favor", "please", "pero", "but", "also", "now", "hola", "solo", "just", "porfa", "porfavor", "oye", "ok", "vale",
    "bueno", "dale",
];
/// What an order may start with and still be one: «en Aether arregla el login».
const LEADS: &[&str] = &["en", "para", "in", "for", "on"];
/// An infinitive after one of these is what something is about, not what is asked: «cómo implementar», «la opción de buscar».
const UNASKED: &[&str] = &[
    "del", "al", "como", "sobre", "por", "donde", "cuando", "cual", "si", "puede", "pueden", "pueda", "puedan", "poder",
    "pida", "pide", "tras", "hasta", "el", "la", "un", "una",
];
const NEGATIONS: &[&str] = &["no", "sin", "nunca", "never", "not", "without"];
/// Before «que», what makes a wish of what follows: «quiero que arregles».
const WANTS: &[&str] = &[
    "quiero", "queremos", "quiere", "quieren", "quisiera", "necesito", "necesitamos", "necesita", "gustaria", "encantaria", "pido",
    "falta", "haz", "hacer", "lograr", "conseguir",
];
/// After one of these the clause is a question, and its infinitives ask nothing: «cómo podemos mejorar la latencia».
const QUESTIONS: &[&str] = &["como", "donde", "cual", "cuales", "cuando", "quien", "si", "how", "where", "which", "whether", "why"];
/// What asks for an answer: «dime qué hay que hacer».
const TELLS: &[&str] = &[
    "dime", "dinos", "diga", "digas", "digan", "cuentame", "cuentes", "muestrame", "muestres", "averigua", "averiguar", "averigues",
    "saber", "tell",
];
const READS: &[&str] = &["lee", "leer", "leas", "mira", "read"];
/// «hay que arreglar» is asked, «dime qué arreglar» is not.
const OBLIGED: &[&str] = &["hay", "habria", "tienes", "tienen", "tiene", "tenemos", "tengo", "tendrias", "tendriamos"];
/// «encárgate de arreglar» is asked, «la forma de arreglar» is not.
const TAKEN_ON: &[&str] = &["encargate", "ocupate", "trata", "termina", "acaba", "tarea", "encargo", "mision", "objetivo", "trabajo"];

const SOURCES: &[&str] = &["segun", "siguiendo", "conforme", "basandote", "basandose", "according"];
/// Followed by «en»: «descrito en el README». By their stem, then as they are.
const TOLD: &[&str] = &["descrit", "detallad", "definid", "explicad", "indicad", "recogid", "listad", "especificad", "documentad", "basad", "anotad"];
const TOLD_IN_ENGLISH: &[&str] = &["described", "detailed", "defined", "explained", "listed", "specified", "documented", "based"];
/// Followed by «en» too: «los detalles están en docs/api.md».
const FOUND: &[&str] = &["esta", "estan", "viene", "vienen", "aparece", "aparecen"];
/// What a source does, after «que», «como» or «as».
const SAYS: &[&str] = &[
    "detalla", "detallan", "dice", "dicen", "describe", "describen", "pide", "piden", "explica", "explican", "indica", "indican",
    "lista", "listan", "define", "definen", "recoge", "recogen", "menciona", "mencionan", "propone", "proponen", "plantea",
    "plantean", "especifica", "especifican", "marca", "marcan", "prioriza", "says", "describes", "explains", "lists", "defines",
];
/// «lo que falta en el README» is what is asked, not what the README says.
const LACKS: &[&str] = &["falta", "faltan", "falte", "sobra", "sobran"];
/// Neither is «lo que está mal en el README».
const WRONG: &[&str] = &[
    "mal", "roto", "rota", "desactualizado", "desactualizada", "viejo", "vieja", "incompleto", "incompleta", "obsoleto", "obsoleta",
];

/// Skipped on the way from a verb to what it acts on.
const DETERMINERS: &[&str] = &[
    "el", "la", "los", "las", "lo", "un", "una", "unos", "unas", "este", "esta", "estos", "estas", "ese", "esa", "esos", "esas",
    "mi", "mis", "tu", "tus", "su", "sus", "nuestro", "nuestra", "todo", "toda", "todos", "todas", "algun", "alguna", "otro",
    "otra", "nuevo", "nueva", "nuevos", "nuevas", "gran", "varios", "varias", "bien", "tambien", "the", "a", "an", "this",
    "that", "my", "our", "new", "all", "some",
];
/// «añade **al selector** un comando»: where, before what.
const COMPLEMENTS: &[&str] = &["a", "al", "en", "to", "in", "con", "with"];
/// What names a document whatever it says: its name comes next.
const FILES: &[&str] = &["archivo", "fichero", "documento", "ruta", "file", "document", "path"];
/// Where a change goes: «una sección **al** README».
const INTO: &[&str] = &["a", "al", "en", "to", "into", "in", "on"];
const OF: &[&str] = &["de", "del", "of"];
/// What makes a document a means or a subject instead of the place of the change: «usando la documentación».
const GOVERNS: &[&str] = &["con", "sin", "usando", "para", "como", "sobre", "que", "with", "without", "using", "for", "about", "from", "as"];
/// The verbs that can only change what a document already says: «actualiza el estado de docs/roadmap.md».
const EDITS: &[&str] = &["actualiz", "actualic", "modific", "modifiqu", "update"];

/// Words for the documents a task may ask to write. `CLEAR` are the ones that can be nothing else.
const TEXTS: &[&str] = &["doc", "docs", "documentacion", "documentation", "readme", "presentacion", "presentaciones", "slides", "deck", "pptx", "resumen"];
const CLEAR: &[&str] = &["doc", "docs", "documentacion", "documentation", "readme"];
/// Writings that are no sign of documentation work, but that are not software either.
const WRITINGS: &[&str] = &["informe", "informes", "articulo", "articulos", "manual", "tutorial", "ensayo", "texto", "textos", "wiki", "faq", "report", "article"];
/// Writings a developer is also told to carry out: «implementa la propuesta».
const SPECS: &[&str] = &["documento", "documentos", "document", "guia", "guias", "guide", "propuesta", "proposal", "nota", "notas"];
/// Parts of a text: they are documentation when the task is about a document.
const PARTS: &[&str] = &[
    "seccion", "secciones", "apartado", "apartados", "parrafo", "parrafos", "capitulo", "errata", "erratas", "typo", "typos",
    "redaccion", "ortografia", "tilde", "tildes", "enlace", "enlaces", "indice", "ejemplo", "ejemplos", "comentario", "comentarios",
    "tabla", "tablas", "titulo", "titulos", "frase", "frases", "explicacion", "explicaciones", "section", "sections", "link", "links",
    "example", "examples",
];
/// Things only software has, besides the words the router knows an area of work by.
const SOFTWARE: &[&str] = &[
    "app", "aplicacion", "bug", "bugs", "buscador", "busqueda", "chat", "clase", "cli", "codigo", "comando", "comandos", "flag", "funcion",
    "funciones", "funcionalidad", "funcionalidades", "herramienta", "herramientas", "hook", "juego", "libreria", "login", "metodo", "modulo",
    "modulos", "opcion", "opciones", "panel", "plugin", "script", "scripts", "selector", "servicio", "sistema", "soporte",
    "code", "command", "feature", "function", "library", "module", "option", "search", "support",
];

/// What ends a word or a path. A point and a colon do not: `docs/plan.md`, `https://…`.
const BREAKS: &[char] = &['«', '»', '“', '”', '‘', '’', '"', '`', '(', ')', '[', ']', '{', '}', ',', ';', '!', '?', '¿', '¡', '—', '–', '…', '|', '<', '>'];
/// Folders and file endings that make a path a document.
const FOLDERS: &[&str] = &["doc", "docs", "documentacion", "documentation"];
const ENDINGS: &[&str] = &["md", "mdx", "rst", "adoc", "docx", "pptx", "pdf"];

/// What the words of a task ask for.
#[derive(Debug)]
pub(super) struct Reading<'a> {
    pub words: Vec<Word<'a>>,
    /// The first thing asked is to write documentation, and nothing asks to build.
    pub writes: bool,
    /// The first thing asked is a text of any kind: to write, explain or summarize it.
    pub texts: bool,
    /// Something asks to make or mend software.
    pub builds: bool,
    /// Something asks for a change that is not to a text.
    pub changes: bool,
    /// Something asks to make, change or carry out anything that is not a text.
    pub makes: bool,
    /// Something asks to read, explain, search or review.
    pub studies: bool,
    /// Something asks for a review.
    pub reviews: bool,
    /// The task is to read something, or to answer about it.
    pub reads: bool,
}

/// Reads `text`, already folded (`router::fold`).
pub(super) fn read(text: &str) -> Reading<'_> {
    let mut words = split(text);
    mark_reported(&mut words);
    let orders = orders(&words);
    let (mut writes, mut texts, mut builds, mut changes) = (false, false, false, false);
    let (mut makes, mut studies, mut reviews) = (false, false, false);
    for (n, &(at, act, form)) in orders.iter().enumerate() {
        // Before any word of an area: «nuevo componente React y actualiza el README» is not documentation work.
        let leads = n == 0 && words[..at].iter().all(|w| !router::names_work(w.text));
        let errand = is_errand(&words, at, act, form);
        if errand || act == Act::Study {
            studies = true;
            reviews |= errand && !is_lookup(&words, at, form);
            reviews |= ["revis", "audit", "juzg", "review"].iter().any(|stem| words[at].text.starts_with(*stem));
            texts |= n == 0 && router::names_docs(words[at].text);
            writes |= leads && words[at].text.starts_with("document");
            continue;
        }
        let software = object(&words, at, form).is_some_and(|o| is_software(&words[o]));
        if let Some(text) = target(&words, at, act, form) {
            texts |= n == 0;
            writes |= leads && !software && (words[text].document || CLEAR.contains(&words[text].text));
            let chunk = words[text].chunk;
            words.iter_mut().filter(|w| w.chunk == chunk).for_each(|w| w.written = true);
            continue;
        }
        makes = true;
        changes |= act == Act::Modify;
        builds |= matches!(act, Act::Build | Act::Repair) || (software && act != Act::Follow) || follows(&words, at, act);
    }
    let reads = texts || words.iter().any(|w| TELLS.contains(&w.text) || READS.contains(&w.text));
    Reading { writes: writes && !builds, texts, builds, changes, makes, studies, reviews, reads, words }
}

/// Whether the task opens with a wish about how something should be («Que AETHER tenga…», «quiero que la búsqueda ignore los
/// acentos») and that something is neither a document nor an answer.
pub(super) fn wishes(task: &str, reading: &Reading) -> bool {
    let words = &reading.words;
    // Unfolded, so that «¿Qué…?» is not one.
    let bare = task.trim_start().get(..4).is_some_and(|open| open.eq_ignore_ascii_case("que ")) && !task.trim_end().ends_with('?');
    let wanted = words.iter().take(4).position(|w| w.text == "que").is_some_and(|at| WANTS.contains(&before(words, at, 1)));
    if !(bare || wanted) || reading.studies { return false; }
    let other = |text: &str| router::names_docs(text) || TELLS.contains(&text) || verb(text).is_some_and(|(act, _)| act == Act::Study);
    let first = words.iter().enumerate().take_while(|(i, w)| *i == 0 || w.gap != Gap::Stop);
    first.map(|(_, w)| w).all(|w| !(w.asks() && other(w.text)))
}

/// Whether the «web» at `at` is the internet and not a page: «busca en la web», `web_search`, «salida a internet».
pub(super) fn is_online(words: &[Word], at: usize) -> bool {
    const LOOKUPS: &[&str] = &[
        "busca", "buscar", "busqueda", "busquedas", "investiga", "investigar", "investigacion", "consulta", "consultas", "acceso", "salida",
        "search", "research", "browse",
    ];
    let looks = |w: &Word| LOOKUPS.contains(&w.text);
    words[at].text == "web" && ((words.iter().any(|w| w.text == "internet") && words.iter().any(looks))
        || words.get(at + 1).is_some_and(|w| matches!(w.text, "search" | "fetch"))
        || words[at.saturating_sub(3)..at].iter().any(looks))
}

fn split(text: &str) -> Vec<Word<'_>> {
    let mut words: Vec<Word> = Vec::new();
    let (mut chunk, mut gap, mut depth) = (0usize, Gap::Stop, 0usize);
    let mut open: Option<(usize, bool)> = None;
    scan_quotes(text, |at, c, outside| {
        if !c.is_whitespace() && !BREAKS.contains(&c) {
            if open.is_none() { open = Some((at, !outside)); }
            return;
        }
        if let Some((from, quoted)) = open.take() {
            chunk += 1;
            push(&mut words, &text[from..at], chunk, &mut gap, quoted, depth > 0);
        }
        match c {
            '(' => { depth += 1; gap = Gap::Stop; }
            ')' => { depth = depth.saturating_sub(1); gap = gap.max(Gap::Comma); }
            ',' => gap = gap.max(Gap::Comma),
            '«' | '»' | '“' | '”' | '‘' | '’' | '"' | '`' => {}
            c if c.is_whitespace() && c != '\n' => {}
            _ => gap = Gap::Stop,
        }
    });
    if let Some((from, quoted)) = open { push(&mut words, &text[from..], chunk + 1, &mut gap, quoted, depth > 0); }
    // A task that is a quotation from end to end is asked in the words it quotes.
    if words.iter().all(|w| w.quoted) { words.iter_mut().for_each(|w| w.quoted = false); }
    words
}

/// Adds the words of `raw`, a run of text with no space in it, and leaves in `gap` what it closes with.
fn push<'a>(words: &mut Vec<Word<'a>>, raw: &'a str, chunk: usize, gap: &mut Gap, quoted: bool, aside: bool) {
    let body = raw.trim_end_matches(['.', ':']).trim_matches(['*', '_', '#', '~', '\'']).trim_end_matches(['.', ':']);
    // «documenta/explica» are two verbs, not a path.
    let named = (body.contains(['/', '\\', '_']) || body.contains("::")) && !body.split('/').all(|part| verb(part).is_some());
    let document = is_document(body);
    let before = words.len();
    for text in raw.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        words.push(Word { text, chunk, gap: std::mem::replace(gap, Gap::None), aside, quoted, named, document, reported: false, written: false });
    }
    // A run with no word in it is a dash, a bullet or a loose mark.
    if words.len() == before || raw.trim_end_matches(['*', '_', '~']).ends_with(['.', ':']) { *gap = Gap::Stop; }
}

fn is_document(body: &str) -> bool {
    let ending = body.rsplit_once('.').is_some_and(|(name, ending)| !name.is_empty() && ENDINGS.contains(&ending));
    ending || (body.contains(['/', '\\']) && body.split(['/', '\\']).any(|part| FOLDERS.contains(&part)))
}

fn verb(word: &str) -> Option<(Act, Form)> {
    // The English ones first and as they are: «create» is not «crea» with a pronoun.
    if let Some((act, form, _)) = IRREGULAR.iter().find(|(_, form, forms)| *form == Form::Base && forms.contains(&word)) {
        return Some((*act, *form));
    }
    let regular = REGULAR.iter().find_map(|(act, stems)| stems.iter().find_map(|stem| regular_form(word, stem)).map(|form| (*act, form)));
    regular.or_else(|| {
        IRREGULAR.iter()
            .find(|(_, _, forms)| forms.iter().any(|form| word.strip_prefix(*form).is_some_and(|end| PRONOUNS.contains(&end))))
            .map(|(act, form, _)| (*act, *form))
    })
}

/// The form `word` is of the Spanish verb in -ar with this stem.
fn regular_form(word: &str, stem: &str) -> Option<Form> {
    // Before «e» some stems are spelled otherwise: «busque», «agregue», «actualice».
    let respelled = [('c', "qu"), ('g', "gu"), ('z', "c")].into_iter().find_map(|(last, instead)| stem.strip_suffix(last).map(|root| (root, instead)));
    let (root, instead) = respelled.unwrap_or((stem, ""));
    let wished = word.strip_prefix(root).and_then(|end| end.strip_prefix(instead));
    if wished.is_some_and(|end| matches!(end, "e" | "es" | "en" | "emos")) { return Some(Form::Wish); }
    let ending = word.strip_prefix(stem)?;
    if ending.strip_prefix("ar").is_some_and(|end| PRONOUNS.contains(&end)) { return Some(Form::Infinitive); }
    ending.strip_prefix('a').is_some_and(|end| PRONOUNS.contains(&end)).then_some(Form::Order)
}

/// Whether `word` looks like a Spanish infinitive, for the verbs that are in no list here: «dejar», «tocar».
fn ends_as_infinitive(word: &str) -> bool { word.len() > 3 && ["ar", "er", "ir"].iter().any(|end| word.ends_with(*end)) }

/// Marks what a source says, up to the next pause or the next order.
fn mark_reported(words: &mut [Word]) {
    let mut inside = false;
    for at in 0..words.len() {
        let joined = at > 0 && JOINS.contains(&words[at - 1].text) && (verb(words[at].text).is_some() || ends_as_infinitive(words[at].text));
        if words[at].gap != Gap::None || joined { inside = false; }
        inside = inside || opens_report(words, at);
        words[at].reported = inside;
    }
}

fn opens_report(words: &[Word], at: usize) -> bool {
    let text = words[at].text;
    if SOURCES.contains(&text) { return true; }
    let told = TOLD.iter().any(|stem| text.strip_prefix(*stem).is_some_and(|end| matches!(end, "o" | "a" | "os" | "as")));
    if told || TOLD_IN_ENGLISH.contains(&text) || FOUND.contains(&text) { return matches!(after(words, at, 1), "en" | "in" | "by" | "on"); }
    if !matches!(text, "que" | "como" | "as") { return false; }
    let n = if CLITICS.contains(&after(words, at, 1)) { 2 } else { 1 };
    let (says, prior) = (after(words, at, n), before(words, at, 1));
    if text == "que" && prior == "lo" { return !says.is_empty() && !LACKS.contains(&says) && !WRONG.contains(&after(words, at, n + 1)); }
    // «qué dice el README» asks about a document, it does not cite it.
    let question = text == "que" && (words[at].gap == Gap::Stop || TELLS.contains(&prior));
    SAYS.contains(&says) && !question
}

/// The word `n` places after `at` with no pause between them, or nothing.
fn after<'a>(words: &[Word<'a>], at: usize, n: usize) -> &'a str {
    words.get(at + n).filter(|_| words[at + 1..=at + n].iter().all(|w| w.gap == Gap::None)).map_or("", |w| w.text)
}

/// The word `n` places before `at` with no pause between them, or nothing.
fn before<'a>(words: &[Word<'a>], at: usize, n: usize) -> &'a str {
    let Some(from) = at.checked_sub(n) else { return "" };
    if words[from + 1..=at].iter().all(|w| w.gap == Gap::None) { words[from].text } else { "" }
}

/// What the words before a verb have made of its clause.
#[derive(Debug, Clone, Copy, Default)]
struct Before {
    /// Its last verb asked for nothing: neither does the infinitive joined to it («cómo buscar y arreglar»).
    idle: bool,
    /// It is a question: «dónde hay que cambiar el límite».
    question: bool,
    /// It asks to read, search or review.
    study: bool,
    /// It already asks for something: «actualiza el README para agregar los comandos» asks for one thing.
    ordered: bool,
}

/// The verbs that ask for something, in their order.
fn orders(words: &[Word]) -> Vec<(usize, Act, Form)> {
    let mut out: Vec<(usize, Act, Form)> = Vec::new();
    let mut clause = Before::default();
    for (at, word) in words.iter().enumerate() {
        if word.gap != Gap::None { clause = Before::default(); }
        if word.quoted || word.named || word.reported { continue; }
        clause.question |= QUESTIONS.contains(&word.text) || TELLS.contains(&word.text);
        let Some((act, form)) = verb(word.text) else { continue };
        clause.idle = !is_asked(words, at, form, clause);
        if clause.idle { continue; }
        clause.study |= act == Act::Study;
        clause.ordered = true;
        out.push((at, act, form));
    }
    out
}

/// Whether the verb at `at` asks for something, instead of telling what something does or is for.
fn is_asked(words: &[Word], at: usize, form: Form, clause: Before) -> bool {
    let mut n = 1;
    while CLITICS.contains(&before(words, at, n)) { n += 1; }
    let (prev, prior) = (before(words, at, n), before(words, at, n + 1));
    if (1..=n + 1).any(|k| NEGATIONS.contains(&before(words, at, k))) { return false; }
    match form {
        // «se implementa» tells; an order carries its pronoun behind.
        Form::Order => n == 1 && (prev.is_empty() || JOINS.contains(&prev) || opens_clause(words, at)),
        Form::Base => prev.is_empty() || (JOINS.contains(&prev) && !clause.idle) || matches!(prev, "you" | "must" | "should")
            || (prev == "to" && !(clause.question || clause.study || clause.ordered)),
        Form::Infinitive => match prev {
            joined if JOINS.contains(&joined) => !clause.idle,
            "que" => {
                let further = before(words, at, n + 2);
                OBLIGED.contains(&prior) && !clause.question && further != "que" && !NEGATIONS.contains(&further)
            }
            _ if clause.question || clause.study => false,
            "de" => TAKEN_ON.contains(&prior),
            // «un agente para arreglar X» asks for it; «escribe un plan para arreglar X» asks for the plan.
            "para" => !clause.ordered,
            other => !UNASKED.contains(&other),
        },
        Form::Wish => {
            let from = (0..=at).rev().find(|k| words[*k].gap == Gap::Stop).unwrap_or(0);
            let wished = |k: usize| words[k].text == "que" && (k == from || words[k].gap != Gap::None || WANTS.contains(&words[k - 1].text));
            (from..at).any(wished) && !matches!(prev, "de" | "el" | "los" | "las" | "un" | "una" | "sus" | "mis" | "tus")
        }
    }
}

/// Whether only a place or a purpose stands between the start of the clause and the verb at `at`: «en Aether arregla…».
fn opens_clause(words: &[Word], at: usize) -> bool {
    let mut from = at;
    while from > 0 && words[from].gap == Gap::None { from -= 1; }
    from < at && at - from <= 6 && LEADS.contains(&words[from].text) && words[from..at].iter().all(|w| w.text != "que" && verb(w.text).is_none())
}

/// What the verb at `at` acts on: the first word after it that is neither a determiner nor a complement.
fn object(words: &[Word], at: usize, form: Form) -> Option<usize> {
    let mut k = at + 1;
    let near = |k: usize| words.get(k).filter(|w| w.gap == Gap::None);
    while let Some(word) = near(k) {
        // In English «a» is an article.
        if COMPLEMENTS.contains(&word.text) && !(form == Form::Base && word.text == "a") {
            k += 1;
            while near(k).is_some_and(|w| DETERMINERS.contains(&w.text)) { k += 1; }
            let chunk = near(k)?.chunk;
            while near(k).is_some_and(|w| w.chunk == chunk) { k += 1; }
        } else if DETERMINERS.contains(&word.text) || word.text.chars().all(|c| c.is_ascii_digit()) {
            k += 1;
        } else {
            return Some(k);
        }
    }
    None
}

fn is_software(word: &Word) -> bool {
    if word.document { return false; }
    word.named || (!word.quoted && (SOFTWARE.contains(&word.text) || router::names_area(word.text)))
}

/// Whether the verb at `at` asks only for what its object says: «haz una búsqueda», «haz code review», «ejecuta una auditoría».
fn is_errand(words: &[Word], at: usize, act: Act, form: Form) -> bool {
    let empty = act == Act::Follow || (act == Act::Make && (words[at].text.starts_with("ha") || words[at].text == "make"));
    let review = |o: usize| router::names_review(words[o].text) || (words[o].text == "code" && router::names_review(after(words, o, 1)));
    empty && (is_lookup(words, at, form) || object(words, at, form).is_some_and(review))
}

/// Whether what the verb at `at` acts on is a search to do. «Haz la búsqueda más rápida» is about one that exists.
fn is_lookup(words: &[Word], at: usize, form: Form) -> bool {
    object(words, at, form).is_some_and(|o| {
        matches!(words[o].text, "busqueda" | "busquedas" | "investigacion" | "search" | "research") && before(words, o, 1) != "la"
    })
}

/// Whether what the verb at `at` asks is what a document says: «añade el modo que describe docs/night.md», «ejecuta docs/plan.md»,
/// «lee docs/plan.md y haz lo que pide».
fn follows(words: &[Word], at: usize, act: Act) -> bool {
    let clause = clause(words, at);
    let near = clause.iter().take_while(|k| words[**k].gap != Gap::Comma).count();
    clause.iter().enumerate().any(|(n, &k)| {
        let word = &words[k];
        let source = word.document || (!(word.quoted || word.named) && (TEXTS.contains(&word.text) || SPECS.contains(&word.text)));
        if word.reported { return source || (SAYS.contains(&word.text) && words.iter().any(|w| w.document)); }
        // «sigue con la documentación» and «aplica los cambios al README» work on the text itself.
        let from = governor(words, k);
        act == Act::Follow && source && n < near && !matches!(from, "con" | "with") && !INTO.contains(&from)
    })
}

/// The words of the clause the verb at `at` opens, without the parentheses in it.
fn clause(words: &[Word], at: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for k in at + 1..words.len() {
        let word = &words[k];
        if word.aside && !words[at].aside { continue; }
        let joined = word.gap == Gap::Comma || JOINS.contains(&words[k - 1].text);
        let order = joined && !word.named && verb(word.text).is_some_and(|(_, form)| form != Form::Wish);
        if word.gap == Gap::Stop || order { break; }
        out.push(k);
    }
    out
}

/// What the word at `at` hangs from: the one before it, past the determiners and «el archivo».
fn governor<'a>(words: &[Word<'a>], at: usize) -> &'a str {
    let mut k = at;
    while k > 0 && words[k - 1].chunk == words[at].chunk { k -= 1; }
    while k > 0 && words[k].gap == Gap::None {
        k -= 1;
        let text = words[k].text;
        // «a» is both: before a document it is where the change goes.
        if text == "a" || !(DETERMINERS.contains(&text) || FILES.contains(&text)) { return text; }
    }
    ""
}

/// The text the verb at `at` asks to write or to change, when that is what it asks: the place of one of its words.
fn target(words: &[Word], at: usize, act: Act, form: Form) -> Option<usize> {
    if act == Act::Study { return None; }
    let head = object(words, at, form);
    let clause = clause(words, at);
    // An app shows summaries and presents things too: those words are a text when it is made, or when no software is named with it.
    let area = clause.iter().any(|k| is_software(&words[*k]));
    let is_text = |text: &str| CLEAR.contains(&text)
        || (TEXTS.contains(&text) && (act == Act::Make || !(area || (text == "resumen" && matches!(act, Act::Build | Act::Repair)))));
    if let Some(o) = head.filter(|_| act != Act::Follow) {
        let word = &words[o];
        if word.document { return (act != Act::Build).then_some(o); }
        if !word.named && !word.quoted {
            if is_text(word.text) || WRITINGS.contains(&word.text) { return Some(o); }
            // «actualiza el archivo docs/plan.md»: the path is the text.
            let path = words.get(o + 1).filter(|w| w.document && w.gap == Gap::None).map(|_| o + 1);
            if act != Act::Build && path.is_some() && FILES.contains(&word.text) { return path; }
            if act != Act::Build && SPECS.contains(&word.text) { return path.or(Some(o)); }
        }
    }
    // Making software is never a change to a document, however many it names.
    if act == Act::Build { return None; }
    // «actualízalo», «corrígelas»
    let pronoun = ["lo", "la", "los", "las"].iter().any(|end| words[at].text.strip_suffix(*end).is_some_and(|rest| verb(rest).is_some()));
    if let Some(k) = subject(words, at).filter(|_| pronoun && matches!(act, Act::Repair | Act::Modify)) { return Some(k); }
    let part = head.is_some_and(|o| PARTS.contains(&words[o].text));
    let edits = EDITS.iter().any(|stem| words[at].text.starts_with(*stem));
    // Once software is named, only the place of the change makes it a change to a document.
    let mut software = pronoun || head.is_some_and(|o| is_software(&words[o]));
    for k in clause {
        let word = &words[k];
        // «y no toques el README»
        if NEGATIONS.contains(&word.text) && (word.gap != Gap::None || JOINS.contains(&words[k - 1].text)) { break; }
        // «los comandos del README» are in it; «el comando, con su documentación» is software.
        if software && (word.gap != Gap::None || JOINS.contains(&word.text) || matches!(word.text, "que" | "con" | "with" | "that")) { break; }
        software |= !part && is_software(word);
        if word.reported || (word.quoted && !word.document) { continue; }
        let from = governor(words, k);
        // «ejecuta los pasos en docs/plan.md» reads them there; «aplica los cambios a docs/plan.md» writes them.
        let into = if act == Act::Follow { matches!(from, "a" | "al" | "to" | "into") } else { INTO.contains(&from) };
        let held = OF.contains(&from) || head.is_some_and(|o| words[o].text == from);
        if word.document && (into || (part && act != Act::Follow && OF.contains(&from)) || (edits && !software && held)) { return Some(k); }
        if word.named || !is_text(word.text) { continue; }
        let about = GOVERNS.contains(&from) || (act == Act::Repair && JOINS.contains(&from)) || ends_as_infinitive(from);
        let inside = into || (word.text == "readme" && OF.contains(&from));
        let fits = if act == Act::Follow { into } else if software { inside } else { !about };
        if fits { return Some(k); }
    }
    // «documenta el módulo y añade ejemplos»
    head.filter(|_| part && act != Act::Follow && words.iter().any(|w| w.asks() && router::names_docs(w.text)))
}

/// The document the pronoun of an order goes back to: «el README está viejo, actualízalo». Only when the sentence is
/// about it: in «mira docs/fallo.md y arréglalo» it is not.
fn subject(words: &[Word], at: usize) -> Option<usize> {
    let is_text = |k: usize| {
        let word = &words[k];
        !word.reported && (word.document || (CLEAR.contains(&word.text) && !(word.quoted || word.named))) && governor(words, k).is_empty()
    };
    let nearest = (0..at).rev().find(|k| is_text(*k) || is_software(&words[*k]) || SAYS.contains(&words[*k].text));
    nearest.filter(|k| is_text(*k))
}
