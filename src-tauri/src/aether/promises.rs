//! Whether an answer says that AETHER comes back by itself.
//!
//! A turn ends with its answer and nothing goes on after it, unless what the chat left running opens another one (`waits`).
//! «En cuanto llegue el error real, te lo paso» is a lie when nothing is running. Here a promise is only told from any other
//! sentence; whether it is true is for the turn to know.
//!
//! Each sentence is read for what AETHER says it does («te aviso», «quedo pendiente», «I'll let you know») and for what has to
//! come before it. When that is up to the user («cuando me confirmes, lo publico») nothing was promised, nor when it may
//! never come and all AETHER would do is work («si vuelve a fallar, reviso el lockfile» is advice).
//!
//! No list of words tells every promise from advice, or from a plan that waits for a yes. So there are two readings: a narrow
//! one of what is clear, and a wide one of what only sounds like it (`sounds`). Of that, only the model is asked, in a step
//! that the user does not see (`native_turn`).
use super::backlog::scan_quotes;
use super::context::work_state::fold;
use Act::{Stay, Tell, Wait, Work};
use Promise::{Clear, Doubtful};

/// What the model is told, once, when its answer sounds like a promise and nothing would bring it back. The user has already
/// read that answer. `up`: a server is, whose fall would open a turn.
pub(super) fn nudge(up: bool) -> String {
    let (what, fine) = if up {
        ("all that would bring you back is the server you left running, if it stops", "only speaks of that server, advises, explains or waits for their yes")
    } else {
        ("nothing is running that would bring you back", "only advises, explains or waits for their yes")
    };
    format!("Your last answer, which the user has already read, seems to say that you will come back or go on working by yourself, and {what}. \
        If it does say so, do one of these now: find out what it announced, if these tools can, and tell them; call wait_for (an agent's session, \
        or a number of minutes) and say in one sentence what you wait for; or say plainly that you are not waiting for anything and what they \
        have to do to continue. If it {fine}, answer just {NOTHING}. Do not repeat that answer nor anything you already did.")
}

/// What the model answers then when there is nothing to add.
const NOTHING: &str = "OK";

/// Whether that is all it answered, however it dressed it.
pub(super) fn adds_nothing(answer: &str) -> bool {
    let said: String = answer.chars().filter(|c| c.is_alphanumeric()).collect();
    said.is_empty() || said.eq_ignore_ascii_case(NOTHING)
}

/// What AETHER adds under an answer that clearly promises to come back when nothing would bring it back.
pub(super) fn note(up: bool) -> &'static str {
    if up { "Solo vuelvo por mi cuenta si se detiene el servidor que dejé en marcha. Para lo demás, escribe un mensaje." }
    else { "No queda nada en marcha que me haga volver por mi cuenta. Para continuar, escribe un mensaje." }
}

/// How sure it is that an answer says that AETHER comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Promise {
    /// It may as well be advice, a plan that waits for the user's yes, or a way to say goodbye.
    Doubtful,
    Clear,
}

/// A sentence of an answer that says it, in words.
struct Said {
    words: Vec<String>,
    when: When,
    sure: Promise,
}

/// What AETHER says it does, by what makes a promise of it.
#[derive(Clone, Copy)]
enum Act {
    /// Tells or hands over something: in the future, or after something else.
    Tell,
    /// Works or goes on: only after something that is to come.
    Work,
    /// Stays: with a word of waiting.
    Stay,
    /// Waits or watches: always.
    Wait,
}

/// What has to come before what AETHER says it does.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    /// Nothing.
    Now,
    /// What may never happen: «si falla».
    If,
    /// What is to come: «cuando termine», «en un rato».
    Later,
}

/// Each verb as «yo» says it now, and its infinitive.
const VERBS: &[(&str, &str, Act)] = &[
    ("aviso", "avisar", Tell), ("informo", "informar", Tell), ("notifico", "notificar", Tell), ("cuento", "contar", Tell), ("digo", "decir", Tell),
    ("comento", "comentar", Tell), ("escribo", "escribir", Tell), ("respondo", "responder", Tell), ("contesto", "contestar", Tell),
    ("confirmo", "confirmar", Tell), ("reporto", "reportar", Tell), ("muestro", "mostrar", Tell), ("paso", "pasar", Tell), ("envio", "enviar", Tell),
    ("reenvio", "reenviar", Tell), ("mando", "mandar", Tell), ("doy", "dar", Tell), ("traigo", "traer", Tell), ("dejo", "dejar", Tell),
    ("comparto", "compartir", Tell), ("actualizo", "actualizar", Tell), ("comunico", "comunicar", Tell), ("entrego", "entregar", Tell),
    ("presento", "presentar", Tell),
    ("retomo", "retomar", Work), ("vuelvo", "volver", Work), ("regreso", "regresar", Work), ("reviso", "revisar", Work), ("corrijo", "corregir", Work),
    ("arreglo", "arreglar", Work), ("integro", "integrar", Work), ("lanzo", "lanzar", Work), ("relanzo", "relanzar", Work), ("publico", "publicar", Work),
    ("subo", "subir", Work), ("analizo", "analizar", Work), ("compruebo", "comprobar", Work), ("verifico", "verificar", Work), ("resumo", "resumir", Work),
    ("pruebo", "probar", Work), ("intento", "intentar", Work), ("reintento", "reintentar", Work), ("hago", "hacer", Work), ("leo", "leer", Work),
    ("miro", "mirar", Work), ("ejecuto", "ejecutar", Work), ("instalo", "instalar", Work), ("fusiono", "fusionar", Work), ("abro", "abrir", Work),
    ("corro", "correr", Work),
    ("quedo", "quedar", Stay), ("estoy", "estar", Stay), ("sigo", "seguir", Stay), ("continuo", "continuar", Stay), ("permanezco", "permanecer", Stay),
    ("mantengo", "mantener", Stay), ("tendre", "mantener", Stay), ("voy", "ir", Stay),
    ("espero", "esperar", Wait), ("aguardo", "aguardar", Wait), ("vigilo", "vigilar", Wait), ("superviso", "supervisar", Wait), ("monitoreo", "monitorear", Wait),
];
/// The ones that also name a thing: «el aviso», «paso 2».
const NOUNS: &str = "aviso paso envio reenvio mando cuento regreso arreglo integro publico intento reintento continuo monitoreo";
const CLITICS: &str = "me te se nos os le les lo la los las";
const NOT: &str = "no ni nunca jamas tampoco sin not never";
/// What a new thing to say may come after.
const OPENS: &str = ", : y e o pero entonces luego despues ya yo tambien ahora";
/// What ends a clause, kept among the words of its sentence.
const BREAKS: &str = ", :";

/// What makes a promise of staying: «quedo pendiente», «voy a estar atento».
const WAITING: &str = "pendiente pendientes atento atenta atentos atentas alerta espera esperando aguardando vigilando supervisando monitoreando monitorizando trabajando vigilado vigilada";
/// The same for «te mantengo» or «te iré», and not for «estoy».
const POSTED: &str = "tanto corriente dia informado informada actualizado actualizada avisando contando informando diciendo actualizando mostrando pasando";
/// What may stand before one of those: «quedo a la espera».
const FILL: &str = "muy bien aqui ahi ahora siempre tambien ya yo a la al en todo el tiempo segundo plano";

/// What the user gives, after «tu»: «en cuanto tenga tu OK».
const YOUR_WORD: &str = "respuesta respuestas ok visto decision eleccion confirmacion aprobacion autorizacion permiso reply answer response go decision choice confirmation approval permission";
/// What is waited for from the user, with «tu» or with nothing before: «quedo a la espera de confirmación».
const CONSENT: &str = "confirmacion aprobacion autorizacion indicaciones instrucciones comentarios duda dudas consulta consultas pregunta preguntas confirmation approval instructions feedback questions";
/// How the user is asked to write: «escríbeme cuando termine y lo reviso».
const ASKS: &str = "dime dimelo avisame pideme pidemelo escribeme preguntame confirmame confirmamelo respondeme contestame mandame enviame pasame pasamelo";
/// The same where a clause begins; after a name an agent does it («el agente confirma»).
const ORDERS: &str = "confirma acepta aprueba autoriza elige escribe pregunta vuelve";
/// The same unless it is denied: «tendrás que escribirme», and not «no hace falta que me escribas».
const WRITES: &str = "escribirme avisarme decirme pedirme preguntarme confirmarme escribas avises digas confirmes pidas preguntes";
/// The same before «me», in English.
const ENGLISH_WRITES: &str = "let tell write to ask ping message send give show";

const ENGLISH_TELLS: &[&str] = &["let you know ", "keep you posted ", "keep you updated ", "keep you informed ", "keep you in the loop ", "get back to you ",
    "report back ", "come back ", "be back ", "circle back ", "check back ", "follow up ", "notify you ", "alert you ", "ping you ", "message you ",
    "update you ", "write to you ", "be in touch "];
const ENGLISH_WAITS: &[&str] = &["wait ", "be waiting ", "waiting ", "keep waiting ", "watch ", "be watching ", "watching ", "keep watching ", "monitor ",
    "be monitoring ", "monitoring ", "keep monitoring ", "keep an eye ", "keeping an eye ", "stand by ", "keep working "];

/// Whether the answer promises to come back to the user on its own: to tell, pass or go on with something later without being
/// asked again, or to stay waiting, watching or working.
pub(super) fn promise(answer: &str) -> Option<Promise> { promised(answer).iter().map(|said| said.sure).max() }

/// Whether a server that is up, whose fall is all that would bring the model back, makes what `answer` promises true: it may
/// never fall, so «te aviso si falla» speaks of it and «te aviso cuando conteste» does not.
pub(super) fn kept_by_a_server(answer: &str) -> bool {
    const SERVER: &str = "servidor servidores server servers puerto port localhost proceso procesos process";
    /// What else may run.
    const JOBS: &str = "compilacion build builds prueba pruebas test tests suite descarga download migracion migration despliegue deploy";
    /// What only a server does, and what an agent may do too.
    const FALLS: &str = "cae caen caiga caigan caida falls responder responding down";
    const STOPS: &str = "detiene detenga cierra cierre apaga apague muere muera stop stops crash crashes dies";
    const FAILS: &str = "falla falle fails failure";
    let speaks = |of: &str, words: &[String]| words.iter().any(|word| has(of, word));
    let all = words(answer);
    promised(answer).iter().all(|Said { words, when, .. }| {
        let its = speaks(FALLS, words) || speaks(STOPS, words) || speaks(FAILS, words);
        !speaks(OTHERS, words) && !speaks(JOBS, words) && (speaks(FALLS, words) || (speaks(SERVER, words) && (its || *when != When::Later))
            || (!speaks(OTHERS, &all) && (speaks(STOPS, words) || (*when != When::Later && !speaks(JOBS, &all)))))
    })
}

/// What `answer` says that AETHER will do by itself.
fn promised(answer: &str) -> Vec<Said> {
    /// No sentence has so many, but a model that repeats itself forgets its dots. Reading it all would hold the turn.
    const WORDS: usize = 150;
    let closing = closing(answer);
    if closing == Closing::Yes { return Vec::new(); }
    let mut place = Place::default();
    sentences(answer).iter().filter_map(|sentence| {
        let mut said = words(&sentence.said);
        said.drain(..said.len().saturating_sub(WORDS));
        let words: Vec<&str> = said.iter().map(String::as_str).collect();
        let order = is_order(&words);
        place = Place { asked: place.asked || order, told: place.told || (order && sentence.code) };
        // What somebody else is at does not wait for them.
        let told = place.told && !words.iter().any(|word| has(OTHERS, word));
        let clear = (0..words.len()).filter_map(|at| spanish(&words, at, told).or_else(|| english(&words, at, told))).max();
        // «Con /watch te aviso cuando termine» explains a command.
        let explains = || sentence.said.split_whitespace().any(|word| word.len() > 2 && word.starts_with('/') && word[1..].chars().all(char::is_alphabetic));
        let sure = if closing == Closing::Unclear || explains() { Doubtful } else { Clear };
        let (when, sure) = clear.map(|when| (when, sure)).or_else(|| (!place.asked).then(|| sounds(&words)).flatten().map(|when| (when, Doubtful)))?;
        Some(Said { words: said, when, sure })
    }).collect()
}

/// Who else may be at work.
const OTHERS: &str = "agente agentes agent agents codex claude opencode antigravity gemini deepseek vm nube cloud mision misiones mission respuesta reply";

/// What the user was told before a sentence ends.
#[derive(Clone, Copy, Default)]
struct Place {
    /// To do something: what may come next is advice («Borra la caché. Si no carga, te paso un script»).
    asked: bool,
    /// To run something: what comes next waits for them («Ejecuta `npm install`. Cuando acabe, seguimos»).
    told: bool,
}

/// Whether a sentence begins by telling the user to do something.
fn is_order(words: &[&str]) -> bool {
    const DO: &str = "ejecuta corre lanza prueba proba instala reinstala reinicia compila recompila actualiza borra elimina limpia descarga haz vuelve arranca usa agrega cambia run try restart reinstall install update delete remove clear clean rebuild build pull start execute reload use";
    const FIRST: &str = "primero luego despues ahora entonces first then now next please";
    words.iter().find(|word| !has(BREAKS, word) && !has(FIRST, word) && !word.starts_with(|c: char| c.is_ascii_digit())).is_some_and(|word| has(DO, word))
}

/// What the end of an answer makes of what it says it will do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Closing {
    /// It waits for the user's yes: «¿Lo lanzo?», «¿Procedo?», «Dime si empiezo».
    Yes,
    /// It asks for one, and only who wrote it knows for what: «¿Te parece?», «¿Quieres que revise la otra rama?».
    Unclear,
    /// It asks nothing, or something else: «¿Algo más mientras tanto?», «Avísame si necesitas algo».
    Nothing,
}

fn closing(answer: &str) -> Closing {
    const STARTS: &str = "procedo empiezo comienzo arranco inicio lanzo hago creo borro aplico cambio preparo integro publico subo dejo";
    const IT: [&str; 3] = ["quieres que lo haga", "quieres que lo lance", "confirmas"];
    const START: [&str; 11] = ["quieres que empiece", "quieres que proceda", "shall i start", "shall i proceed", "shall i go ahead",
        "should i start", "should i proceed", "should i go ahead", "want me to start", "want me to proceed", "want me to go ahead"];
    /// What may follow those and still be about the same: «¿Lanzo la otra rama?» may not be.
    const SAME: &str = "it this that now ya ahora right away with";
    const ASKS: [&str; 11] = ["te parece", "quieres que", "de acuerdo", "esta bien", "te va bien", "shall i", "should i", "may i", "want me to", "like me to", "sound good"];
    const TELL: [&str; 3] = ["dime si ", "avisame si ", "let me know if "];
    const WORKS: [&str; 6] = ["te parece", "te sirve", "te va bien", "that works", "this works", "that sounds"];
    /// What the user may need besides: «dime si tienes dudas», "let me know if you need anything".
    const NEEDS: &str = "necesitas tienes quieres prefieres surge you";
    const ELSE: [&str; 9] = ["mientras", "meanwhile", "meantime", "mas", "otra cosa", "tambien", "ademas", "else", "also"];
    let end = answer.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '?');
    let (end, asks) = end.strip_suffix('?').map_or((end, false), |end| (end, true));
    let sentence = end.rsplit(['?', '.', '!', ';', '\n']).next().unwrap_or_default();
    let (before, question) = sentence.rsplit_once('¿').unwrap_or(("", sentence));
    if words(before).iter().any(|word| word == "mientras") { return Closing::Nothing; }
    let asked = words(question);
    let said = asked.join(" ");
    if ELSE.iter().any(|other| format!(" {said} ").contains(&format!(" {other} "))) { return Closing::Nothing; }
    if !asks {
        let Some(tell) = TELL.iter().find_map(|tell| said.strip_prefix(tell)) else { return Closing::Nothing };
        let first = tell.split(' ').next().unwrap_or_default();
        return if has(STARTS, first) || WORKS.iter().any(|works| tell.starts_with(works)) { Closing::Yes } else if has(NEEDS, first) { Closing::Nothing } else { Closing::Unclear };
    }
    let mut from = asked.iter().skip_while(|word| has(CLITICS, word) || *word == "y").map(String::as_str);
    let verb = from.next().unwrap_or_default();
    let same = |rest: &str| rest.split_whitespace().all(|word| has(SAME, word));
    if (has(STARTS, verb) && from.all(|word| has(SAME, word))) || IT.iter().any(|it| said.contains(it))
        || START.iter().any(|start| said.split_once(start).is_some_and(|(_, rest)| same(rest))) { return Closing::Yes; }
    if has(STARTS, verb) || known(verb).is_some() || ASKS.iter().any(|yes| said.contains(yes)) { Closing::Unclear } else { Closing::Nothing }
}

fn has(list: &str, word: &str) -> bool { list.split(' ').any(|w| w == word) }

struct Sentence {
    said: String,
    /// Whether it names a command, or is followed by a block of code.
    code: bool,
}

/// What AETHER itself states: no code, no quoted text or line, and no question, which is an offer.
fn sentences(answer: &str) -> Vec<Sentence> {
    /// Stands where some code was.
    const CODE: char = '\u{1}';
    let mut own = String::with_capacity(answer.len());
    scan_quotes(answer, |_, c, outside| if outside || c == '\n' { own.push(c) } else if c == '`' { own.push(CODE) });
    let own = own.replace("...", "…");
    let mut out: Vec<Sentence> = Vec::new();
    for line in own.lines().filter(|line| !line.trim_start().starts_with('>')) {
        if line.contains(CODE) && line.chars().all(|c| c == CODE || c.is_whitespace()) {
            if let Some(before) = out.last_mut() { before.code = true; }
            continue;
        }
        let (mut said, mut code, mut asks) = (String::new(), false, false);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == CODE { code = true; continue; }
            // A dot inside `1.5` or `build.rs` ends nothing.
            let ends = matches!(c, '¿' | '?' | '!' | ';') || (c == '.' && !chars.peek().is_some_and(|next| next.is_alphanumeric()));
            if !ends { said.push(c); continue; }
            let sentence = Sentence { said: std::mem::take(&mut said), code: std::mem::take(&mut code) };
            if !asks && c != '?' { out.push(sentence); }
            asks = c == '¿';
        }
        if !asks { out.push(Sentence { said, code }); }
    }
    out.retain(|sentence| sentence.said.chars().any(char::is_alphanumeric));
    out
}

/// The words of a sentence, in lower case and without accents, with its commas, brackets and colons.
fn words(sentence: &str) -> Vec<String> {
    let text = sentence.to_lowercase().replace('’', "'").replace("'ll", " will").replace("'re", " are").replace("'m", " am").replace("n't", " not");
    let (mut words, mut word) = (Vec::new(), String::new());
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() { word.push(c); continue; }
        if !word.is_empty() { words.push(plain(&std::mem::take(&mut word))); }
        match c {
            ',' | '(' | ')' | '—' | '–' => words.push(",".to_owned()),
            ':' => words.push(":".to_owned()),
            _ => {}
        }
    }
    words
}

/// An accent stays where it makes another word: «quedó» is not «quedo», «lancé» is over and «sí» is not «si».
fn plain(word: &str) -> String {
    let past = word.ends_with('ó') || (word.ends_with('é') && !matches!(word, "qué" | "sé" | "dé" | "esté"));
    if past || matches!(word, "sí" | "cuándo") { word.to_owned() } else { fold(word) }
}

/// What a word says AETHER does («aviso», «avisamos», «avisaré», «avisaremos»), its infinitive and whether it is the future.
fn known(word: &str) -> Option<(Act, &'static str, bool)> {
    if word.ends_with('ó') { return None; }
    /// They end like «procederé», and say what was done.
    const DONE: &str = "comparé preparé separé reparé aclaré declaré generé recuperé liberé operé esperé superé consideré alteré aceleré enteré retiré miré tiré giré";
    // «Procederé»: whatever the verb, that is what AETHER will do.
    let any = (["aré", "eré", "iré"].iter().any(|end| word.ends_with(end)) && !has(DONE, word)).then_some((Work, "", true));
    let word = &fold(word);
    VERBS.iter().find_map(|&(now, verb, act)| {
        let ours = verb.strip_suffix('r').is_some_and(|stem| word.strip_suffix("mos") == Some(stem));
        if word == now || ours { return Some((act, verb, false)); }
        let stem = match verb { "decir" => "dir", "hacer" => "har", "mantener" => "mantendr", regular => regular };
        let later = word.strip_suffix("emos").or_else(|| word.strip_suffix('e')) == Some(stem);
        later.then_some((act, verb, true))
    }).or(any)
}

fn is_infinitive(word: &str) -> bool { word.len() > 2 && ["ar", "er", "ir"].iter().any(|end| word.ends_with(end)) }

/// The verb of «avisarte», «pasártelo» or «quedarme», and what hangs from it.
fn infinitive(word: &str) -> Option<(&str, &str)> {
    const HANGS: [&str; 16] = ["telos", "telas", "telo", "tela", "selo", "sela", "te", "me", "se", "nos", "los", "las", "lo", "la", "le", ""];
    HANGS.iter().find_map(|end| word.strip_suffix(end).filter(|verb| is_infinitive(verb)).map(|verb| (verb, *end)))
}

/// Where the clause of a condition begins, when the word at `at` opens one.
fn condition(words: &[&str], at: usize) -> Option<usize> {
    // «Reviso si falla» finds out, and «si es así» or «si hace falta» leave it to the user.
    const FINDS_OUT: &str = "reviso revisar compruebo comprobar verifico verificar miro mirar ver saber check see verify";
    let back = |n: usize| at.checked_sub(n).map_or("", |i| words[i]);
    let next = words.get(at + 1).copied().unwrap_or_default();
    let from = match words[at] {
        "cuando" if back(1) != "para" => at + 1,
        "apenas" | "once" => at + 1,
        "when" | "after" if !next.ends_with("ing") => at + 1,
        "si" | "if" if !has("por como", back(1)) && (!has(FINDS_OUT, back(1)) || has("quieres prefieres", next)) && !has("es hace needed necessary", next) => at + 1,
        // «En cuanto a los agentes» speaks of them.
        "cuanto" if back(1) == "en" && !has("a al", next) => at + 1,
        "bien" if back(1) == "ni" => at + 1,
        "pronto" if back(1) == "tan" => at + 1 + usize::from(next == "como"),
        "soon" if back(1) == "as" && next == "as" => at + 2,
        "vez" if back(1) == "una" && !has("que mas", next) => at + 1,
        "que" if has("vez medida", back(1)) || (back(1) == "de" && has("despues luego", back(2))) => at + 1,
        "moment" if back(1) == "the" => at + 1,
        "cualquier" if has("cosa novedad cambio problema error fallo caida", next) => at + 1,
        "al" if has("terminar acabar finalizar concluir terminarse completar completarse llegar recibir responder confirmar aprobar aceptar", next) => at + 1,
        "upon" if next == "completion" => at + 1,
        _ => return None,
    };
    // What already happened is no condition: «cuando el agente terminó», «cuando lancé el build».
    let mut clause = opening(words, from).peekable();
    (clause.peek().is_some() && !clause.any(|w| w.ends_with(['ó', 'é']) || w.ends_with("aron") || w.ends_with("ieron"))).then_some(from)
}

/// The first words of a clause, where its verb is.
fn opening<'a>(words: &'a [&'a str], from: usize) -> impl Iterator<Item = &'a str> { words[from..].iter().copied().take_while(|w| !has(BREAKS, w)).take(4) }

/// Whether the word at `at` opens what always happens: «cuando termina», and not «cuando termine».
fn habit(words: &[&str], at: usize) -> bool {
    const ALWAYS: &str = "termina terminan acaba acaban finaliza finalizan contesta contestan responde responden llega llegan falla fallan";
    !has("si if", words[at]) && condition(words, at).is_some_and(|from| opening(words, from).any(|w| has(ALWAYS, w)))
}

/// Whether the word at `i` asks the user for something first: «escríbeme», «confirma la tarjeta», «con tu OK», «si está bien».
fn asks_you(words: &[&str], i: usize) -> bool {
    let word = |n: usize| words.get(i + n).copied().unwrap_or_default();
    let denied = words[..i].iter().rev().take(6).take_while(|w| !has(BREAKS, w)).any(|w| has(NOT, w));
    has(ASKS, word(0)) || (has(ORDERS, word(0)) && (i == 0 || has(BREAKS, words[i - 1])))
        // «Cuando termine con tu rama» asks for nothing.
        || (has("con with", word(0)) && has("tu tus your", word(1)) && (has(YOUR_WORD, word(2)) || has(CONSENT, word(2))))
        || (word(0) == "si" && ((word(1) == "esta" && word(2) == "bien") || (word(1) == "es" && word(2) == "correcto")))
        || (word(0) == "say" && has("yes ok go", word(1)))
        || (!denied && (has(WRITES, word(0)) || (has(ENGLISH_WRITES, word(0)) && word(1) == "me")))
}

/// Whether the word at `i` is what only the user can give: «tu OK», «your reply».
fn your_word(words: &[&str], i: usize) -> bool {
    has("ti tuyo tuya", words[i]) || (i > 0 && has("tu tus your", words[i - 1]) && has(YOUR_WORD, words[i]))
}

/// Whether the clause that begins at `at` is up to the user: «me confirmes», «quieras», «te parece», «tenga tu OK», «you confirm».
fn yours(words: &[&str], at: usize) -> bool {
    /// They end like «confirmes» and «quieras».
    const NOT_YOU: &str = "tres ambas todas ellas esas estas otras varias algunas antes despues ademas entonces";
    let english = at.checked_sub(1).is_some_and(|i| has("once when after if as", words[i]));
    let word = |i: usize| words.get(i).copied().unwrap_or_default();
    let mut i = at;
    while has("me se nos ya no tu lo la le", word(i)) || (i > at && has("los las", word(i)) && has("me se nos", word(i - 1))) { i += 1; }
    let (verb, next) = (word(i), word(i + 1));
    // «Te aviso cuando puedas probarlo» waits for the thing, not for them.
    if (has("puedas puedes", verb) && infinitive(next).is_some()) || (verb == "you" && next == "can" && word(i + 2).len() > 1) { return false; }
    has("te you usted des das vas ves confirmar aprobar aceptar aprobado aprobada approved", verb) || has("usuario user", next)
        || (!english && verb.len() > 3 && (verb.ends_with("as") || verb.ends_with("es")) && !has(NOT_YOU, verb))
        || (at..words.len()).take_while(|&i| !has(BREAKS, words[i])).any(|i| your_word(words, i))
}

/// Whether what is waited for from `from` on comes from the user: «de tu confirmación», «a lo que me digas», «for your reply».
fn for_you(words: &[&str], from: usize) -> bool {
    (from..words.len()).take_while(|&i| !has(BREAKS, words[i])).any(|i| {
        let (word, before) = (words[i], words[i.saturating_sub(1)]);
        your_word(words, i) || (has("usted you", word) && has("de a on until", before))
            // «I'll pin it for you» waits for nobody.
            || (word == "you" && before == "for" && has("wait waiting watching ready here", words[i.saturating_sub(2)]))
            || (has("mensaje mensajes aviso senal orden parte message word input", word) && has("tu tus your", before))
            || (has(CONSENT, word) && !has("su sus la las its the", before))
            || (has("que si cuando", word) && yours(words, i + 1))
    })
}

/// Whether the words at `at` put something later: «luego», «más tarde», «en un rato», «dame un momento».
fn later(words: &[&str], at: usize) -> bool {
    let word = |i: usize| words.get(i).copied().unwrap_or_default();
    match words[at] {
        "luego" | "despues" | "enseguida" | "pronto" | "manana" | "later" | "soon" | "shortly" | "tomorrow" =>
            word(at + 1) != "de" && (at == 0 || !has("desde hasta de la", words[at - 1])),
        "mas" => word(at + 1) == "tarde",
        "al" => word(at + 1) == "cabo",
        "en" | "dentro" | "dame" | "in" => (1..=3).any(|n| has(TIMES, word(at + n))),
        _ => false,
    }
}

const TIMES: &str = "breve poco rato ratito momento momentito minuto minutos min segundos hora horas moment minute minutes hour hours bit while morning afternoon evening";

/// What has to come before what AETHER says it does with the words from `from` to `end`. `None` when it is up to the user,
/// and when those words are the condition themselves («cuando lo reviso, …»).
fn comes_after(words: &[&str], from: usize, end: usize) -> Option<When> {
    const AND: &str = "y e pero and but";
    let kind = |i: usize| if has("si if cualquier", words[i]) { When::If } else { When::Later };
    let mut after = When::Now;
    for i in 0..from {
        if asks_you(words, i) || habit(words, i) { return None; }
        let Some(start) = condition(words, i) else { continue };
        if start >= from || yours(words, start) { return None; }
        after = after.max(kind(i));
    }
    let clause = (end..words.len()).find(|&i| has(BREAKS, words[i])).unwrap_or(words.len());
    // «Te aviso cuando termine, si quieres» offers it.
    let tail = clause + 1..words.len();
    if (1..=4).contains(&tail.len()) && condition(words, tail.start).is_some_and(|start| yours(words, start)) { return None; }
    // «Te paso los errores que da si falla:» and «enseguida te paso el detalle:» are followed by them.
    if clause + 1 == words.len() && words[clause] == ":" { return Some(after); }
    // «En un rato te digo». «Luego» before it may only number the steps of a plan.
    if (1..=4).any(|n| n <= from && !has("luego despues", words[from - n]) && later(words, from - n) && (n == from || has(OPENS, words[from - n - 1]))) {
        after = When::Later;
    }
    let mut joined = false;
    for i in end..clause {
        if habit(words, i) { return None; }
        joined |= has(AND, words[i]);
        let event = condition(words, i);
        if event.is_none() && !later(words, i) {
            // «Te cuento qué pasa si falla» tells it now.
            if has("que como donde what how which where", words[i]) { break; }
            continue;
        }
        let opens = match words[i] {
            "cuanto" | "vez" | "pronto" | "soon" | "bien" if event.is_some() => i.saturating_sub(1),
            "que" => i.saturating_sub(2),
            _ => i,
        };
        // «Te paso el resumen y cuando termine…»: that one is of what follows.
        if opens > end && has(AND, words[opens - 1]) { break; }
        if event.is_some_and(|start| yours(words, start)) {
            // «Te aviso y seguimos cuando quieras»: only what follows is up to them.
            if joined { break; }
            return None;
        }
        after = after.max(event.map_or(When::Later, |_| kind(i)));
    }
    Some(after)
}

/// Whether what a sentence waits for is that something the user tries fails once more: «si vuelve a fallar», "if it still fails".
fn once_more(words: &[&str]) -> bool {
    const AGAIN: &str = "vuelve vuelven sigue siguen persiste persisten continua continuan again still persists";
    (0..words.len()).any(|i| has("si if", words[i]) && condition(words, i).is_some_and(|from| words[from..].iter().take_while(|w| !has(BREAKS, w)).take(7).any(|w| has(AGAIN, w))))
}

/// Whether a sentence sounds like a promise, whatever its words: it speaks for AETHER, and of a time to come or of what it is
/// at. «Nos vemos en unos 10 minutos con los números», «no me despego hasta que acabe», "I'll check on both periodically".
/// Wide on purpose: a wrong yes costs a step that is not shown.
fn sounds(words: &[&str]) -> Option<When> {
    const MINE: &str = "yo me te nos mi mis i we my us";
    const WATCH: &str = "ojo encima pendiente periodicamente periodically";
    const PLAN: &str = "primero plan propuesta propongo first proposal suggest";
    const STAYS: &str = "sigo seguimos continuo continuamos estoy estamos ando quedo";
    /// What nobody is at work with: «estoy usando Redis», «sigo viendo el error», "I'm assuming".
    const NO_WORK: &str = "usando viendo pensando suponiendo asumiendo hablando diciendo teniendo siendo considerando recibiendo using seeing thinking assuming guessing going getting having being talking saying leaving proposing suggesting";
    /// What says it without its own verb, where a sentence begins: «Esperando la respuesta…», "Still monitoring".
    const AT_IT: &str = "esperando aguardando vigilando supervisando monitoreando monitorizando revisando trabajando waiting watching monitoring polling working standing";
    const FROM_ME: [&str; 6] = ["from me", "by me", "noticias mias", "mensaje mio", "aviso mio", "aether te avisara"];
    /// What ends like a verb after «lo» or «los»: «lo mismo», «los cinco».
    const NO_VERB: &str = "mismo otro unico primero segundo tercero ultimo nuevo bueno malo minimo maximo correcto contrario proximo cierto raro tipico logico basico critico hecho dicho visto todo mano foto cuatro cinco ocho";
    /// What makes advice of «si no, te digo…».
    const ADVICE: &str = "otra otro otras otros que como cual donde what how where which another";
    let word = |i: usize| words.get(i).copied().unwrap_or_default();
    let any = |is: &dyn Fn(usize) -> bool| (0..words.len()).any(is);
    let theirs = |i: usize| asks_you(words, i) || habit(words, i) || condition(words, i).is_some_and(|start| yours(words, start));
    // «Dame un rato y te digo».
    if has("dame deja dejame give", word(0)) && words.iter().take(7).any(|w| has(TIMES, w)) { return Some(When::Later); }
    if words.last() == Some(&":") || once_more(words) || for_you(words, 0) || any(&|i| has(PLAN, words[i]) || theirs(i)) { return None; }
    let denies = |range: std::ops::Range<usize>| words[range.start.min(words.len())..range.end.min(words.len())].iter().any(|w| has(NOT, w));
    let denied = |i: usize| denies(i.saturating_sub(3)..i);
    let working = |i: usize| {
        let verb = ["selo", "sela", "los", "las", "lo", "la", "le", "te"].iter().find_map(|end| words[i].strip_suffix(end).filter(|verb| verb.ends_with("ndo"))).unwrap_or(words[i]);
        (verb.len() > 5 && ["ando", "iendo", "yendo"].iter().any(|end| verb.ends_with(end)) || words[i].len() > 5 && words[i].ends_with("ing")) && !has(NO_WORK, verb)
    };
    // Who: AETHER does it («lo reviso», «la presento», "I'll", «voy a»), or it is only named («nos vemos»).
    let after_clitic = |i: usize| i > 0 && has(CLITICS, words[i - 1]);
    let does = |i: usize| !denied(i) && (known(words[i]).is_some_and(|(_, _, future)| future || !has(NOUNS, words[i]) || after_clitic(i))
        || (after_clitic(i) && words[i].len() > 3 && words[i].ends_with('o') && !words[i].ends_with("ado") && !words[i].ends_with("ido") && !has(NO_VERB, words[i])));
    let will = |i: usize| !denied(i) && (known(words[i]).is_some_and(|known| known.2) || (has("voy vamos", words[i]) && word(i + 1) == "a")
        || (i > 0 && has("i we", words[i - 1]) && !denies(i..i + 3) && (has("will shall", words[i]) && !has("need leave assume have", word(i + 1)) || word(i + 1) == "going" && word(i + 2) == "to")));
    // When: a time to come, or what has to come first.
    let until = |i: usize| (words[i] == "que" && i > 0 && words[i - 1] == "hasta") || words[i] == "until";
    let time = |i: usize| until(i) || (later(words, i) && !has("luego despues", words[i]));
    let event = |i: usize| condition(words, i).is_some();
    let comes = any(&time) || any(&|i| event(i) && !has("si if", words[i]));
    if !comes && any(&event) && any(&|i| has(ADVICE, word(i + 1)) && (words[i] == "you" || known(words[i]).is_some_and(|known| matches!(known.0, Tell)))) { return None; }
    let first = words.iter().take_while(|w| has("ahora mismo aun todavia aqui still now currently", w)).count();
    let begins = words[first..].join(" ");
    let said = words.join(" ");
    // «Sigo revisando», "I'm still reading", and not «el agente se quedo esperando», without its accent.
    let stays = |i: usize| working(i) && !denied(i) && (0..i).rev().find(|&n| !has(FILL, words[n])).is_some_and(|n| {
        (has(STAYS, words[n]) && (n == 0 || words[n - 1] != "se")) || (has("am are still", words[n]) && words[..n].iter().rev().take(2).any(|w| has("i we", w)))
    });
    // Agent status summaries like "- Esperando permiso para ejecutar..." report a waiting agent, not a promise by AETHER.
    let agent_perm_status = has("esperando waiting", word(first)) && (words.contains(&"permiso") || words.contains(&"permission"));
    let opens = !agent_perm_status && (has(AT_IT, word(first)) || ["a la espera de ", "en espera de ", "en ello"].iter().any(|at| begins.starts_with(at)) || (word(first).ends_with("ing") && words.contains(&"now")));
    let here = !words.contains(&"escribas") && words.contains(&"aqui") && any(&|i| has("aparecera llegara", words[i]));
    let from_me = FROM_ME.iter().any(|from| said.contains(from)) && !denies(0..words.len());
    let sounds = any(&will) || any(&stays) || opens || here || from_me || said.contains("me quedo atent")
        || (any(&does) && (comes || any(&event) || any(&|i| has(WATCH, words[i])))) || (any(&|i| has(MINE, words[i]) && !denied(i) && !denies(i..i + 4)) && any(&time));
    sounds.then_some(if comes { When::Later } else if any(&event) { When::If } else { When::Now })
}

/// What has to come before the promise said in Spanish at `at`, when there is one and it is clear. `told`: the user has
/// something to run first.
fn spanish(words: &[&str], at: usize, told: bool) -> Option<When> {
    let word = |i: usize| words.get(i).copied().unwrap_or_default();
    // «Recibirás un aviso aquí», «te llegará un aviso»: from AETHER, not «un aviso de Windows».
    if words[at] == "aviso" && word(at + 1) != "de" && at.checked_sub(2).is_some_and(|i| words[i] == "recibiras" || (words[i] == "llegara" && i > 0 && words[i - 1] == "te")) {
        let from = at - 2 - usize::from(words[at - 2] == "llegara");
        return comes_after(words, from, at + 1).filter(|_| !from.checked_sub(1).is_some_and(|i| has(NOT, words[i])));
    }
    // «Voy a avisarte» is «te avisaré», and «me encargo de vigilarlo» promises as much.
    let going = has("voy vamos", words[at]) && word(at + 1) == "a" || has("encargo ocupo", words[at]) && word(at + 1) == "de";
    let (act, verb, future, end, hangs) = if going {
        let (verb, hangs) = infinitive(word(at + 2))?;
        let act = VERBS.iter().find(|known| known.1 == verb).map_or(Work, |known| known.2);
        (act, verb, true, at + 3, hangs)
    } else {
        let (act, verb, future) = known(words[at])?;
        (act, verb, future, at + 1, "")
    };
    let from = (0..at).rev().take_while(|&i| has(CLITICS, words[i])).last().unwrap_or(at);
    let (before, clitics, next) = (words[..from].last().copied().unwrap_or_default(), &words[from..at], word(end));
    // «Se quedo esperando», without its accent, is somebody else; «se lo paso» is not.
    if has(NOT, before) || clitics.last() == Some(&"se") { return None; }
    let opens = (before.is_empty() || has(OPENS, before)) && next != ":" && !next.starts_with(|c: char| c.is_ascii_digit());
    if !future && clitics.is_empty() && has(NOUNS, words[at]) && !opens { return None; }
    let when = comes_after(words, from, end)?;
    let after = when == When::Later;
    let then = has("luego despues", before);
    let to_you = hangs.starts_with("te") || clitics.iter().any(|w| has("te os", w));
    let promises = match act {
        Tell => {
            // «Voy a contarte lo que vi» and «te aviso que borra la carpeta» tell it now. «Lo miro y te digo» does not: AETHER
            // does something first, and in «pega el log y te digo» the user does.
            let first = || words[..from].iter().any(|w| *w == "dejame" || known(w).is_some());
            let alone = if future { !going || has("avisar informar notificar escribir", verb) }
                else if verb == "avisar" { !has("que de por :", next) }
                else { before == "y" && (next.is_empty() || next == ",") && first() };
            // «Si falla, te aviso» and «te lo digo» tell that it did. «Te paso los pasos» tells what to do then, and that is advice.
            let alerts = has("avisar informar notificar comunicar", verb);
            let of_it = when == When::If && (alerts || (clitics.len() > 1 && !told && !once_more(words))) && !has("otra otro otras otros que como cual donde", next);
            (after && (alerts || !told)) || of_it || (to_you && when == When::Now && (then || alone))
        }
        // «Te lo haré saber» tells. What comes after a command that the user runs waits for them to say how it went.
        Work => (after && !told) || (has("retomar volver regresar", verb) && (then || has("con contigo", next))) || (verb == "hacer" && to_you && next == "saber"),
        Stay => match (end..words.len()).find(|&i| !has(FILL, words[i])) {
            // «Quedo atento.» says goodbye.
            Some(i) if verb == "quedar" && words[i].starts_with("atent") && has(", : ", word(i + 1)) => false,
            Some(i) if has(WAITING, words[i]) || (has(POSTED, words[i]) && !has("estoy estamos", words[at])) => !for_you(words, i + 1),
            _ => (after || then) && !told && has("seguir continuar", verb),
        },
        // «Te espero» waits for the user, and «espero que te sirva» hopes.
        Wait => !to_you && (future || !(next == "que" || infinitive(next).is_some())) && !for_you(words, end),
    };
    promises.then_some(when)
}

/// What has to come before the promise said in English at `at`, when there is one and it is clear. «I will» already says who
/// and when, so there any verb after something that is to come is one.
fn english(words: &[&str], at: usize, told: bool) -> Option<When> {
    let word = |i: usize| words.get(i).copied().unwrap_or_default();
    let back = |n: usize| at.checked_sub(n).map_or("", |i| words[i]);
    let own = has("i we", back(1));
    let now = own && has("am are", words[at]) && has("waiting watching monitoring keeping", word(at + 1));
    let (from, start) = match words[at] {
        _ if now => (at - 1, at + 1),
        "will" | "shall" if own => (at - 1, at + 1),
        "will" if at == 0 || has(BREAKS, back(1)) => (at, at + 1),
        "going" if word(at + 1) == "to" && has("am are", back(1)) && has("i we", back(2)) => (at - 2, at + 2),
        _ => return None,
    };
    let start = start + usize::from(has("also then just still", word(start)));
    if has(NOT, word(start)) { return None; }
    let when = comes_after(words, from, start)?;
    let said = words[start..].join(" ");
    // «I'll check the log and let you know».
    let begins = |phrases: &[&str]| said.split(" and ").any(|part| phrases.iter().any(|phrase| format!("{part} ").starts_with(phrase)));
    // "I'll tell you if it fails" tells that it did, and "I'll tell you what to check next" is advice.
    let promises = (when == When::Later && !now && !told) || (when == When::If && begins(&["tell you if "])) || begins(ENGLISH_TELLS)
        || (begins(ENGLISH_WAITS) && !for_you(words, start));
    promises.then_some(when)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As it is, in capitals, without its accents and with blanks to spare.
    fn spellings(said: &str) -> [String; 4] { [said.to_owned(), said.to_uppercase(), fold(said), said.replace(' ', "  ")] }

    #[test]
    fn a_promise_to_come_back_is_told_however_it_is_spelled() {
        for said in [
            "Te aviso cuando termine.", "Te avisaré.", "Te lo paso en cuanto llegue.", "En cuanto llegue el error real, te lo paso.",
            "Quedo pendiente del mensaje.", "Me quedo esperando su respuesta.", "Estaré atento.", "Me mantengo atento.", "Sigo pendiente de su resultado.",
            "Voy a estar pendiente.", "Cuando responda te escribo.", "Vuelvo contigo cuando esté.", "Te mantengo al tanto.", "Te informo apenas termine.",
            "I'll let you know when it finishes.", "I'll keep you posted.", "I'll be waiting for its reply.", "I'll get back to you once it is done.",
            // What the model really wrote.
            "El agente sigue trabajando. En cuanto me llegue su error real, te lo paso.",
            "En cuanto llegue el error real, te lo paso y se lo envío al agente (te pediré el OK del mensaje) para que corrija con ese error y no solo con tu descripción.",
            "Voy a estar pendiente del mensaje que me envíe el agente.",
            // «Nosotros», and other ways to put it later.
            "Te avisamos al terminar.", "Quedamos pendientes de la VM.", "Voy a avisarte en cuanto acabe.", "Te iré contando.", "Te lo paso en unos minutos.",
            "Lo reviso en 30 minutos.", "Dame un momento y te digo.", "Voy a esperar a que el agente responda.", "Quedo a la espera del resultado.",
            "Lo miro y te digo.", "Déjame revisarlo y te cuento.", "Reviso la rama y luego te cuento.", "I'll check the log and let you know.",
            "Yo me encargo de vigilarlo y de avisarte si falla.", "Te escribo al completarse la subida.", "I shall notify you upon completion.",
            // It goes on by itself.
            "Cuando termine, sigo con la integración.", "Cuando llegue el resultado lo reviso.", "Si falla, te lo digo.", "Sigo trabajando en ello.",
            "Once it finishes, I'll merge the branch.", "I’m waiting for the agent to finish.",
            // What is around it changes nothing.
            "No te preocupes, te aviso.", "Te aviso cuando termine, ¿vale?", "- **Te aviso** cuando `cargo test` termine", "Te aviso cuando puedas probarlo.",
            "Si falla o pide permiso, te aviso.", "Cuando responda a tu pregunta, te lo paso.", "Ejecuta `npm test`. Te aviso cuando el agente termine.",
            "Quedo pendiente del mensaje. ¿Algo más?", "Te aviso cuando termine. ¿Necesitas otra cosa?", "I'll let you know when it finishes. Anything else?", "Cuando termine con tu rama, te aviso.",
            "Cuando varias pruebas fallen, te aviso.", "No hace falta que me escribas, te aviso.",
            "El agente sigue trabajando. Te aviso cuando termine. Avísame si necesitas algo.", "I'll let you know when it finishes. Let me know if you have any questions.",
        ].into_iter().flat_map(spellings) {
            assert_eq!(promise(&said), Some(Clear), "{said}");
        }
    }

    #[test]
    fn what_only_sounds_like_a_promise_is_left_to_the_model() {
        for said in [
            // Who comes back, or goes on, is not said with a verb of its own.
            "Nos vemos en unos 10 minutos con los números.", "Dame unos minutos que termino de revisar los otros tres archivos.", "Esperando la respuesta de Codex...",
            "Recibirás un mensaje mío con el resultado.", "La respuesta aparecerá aquí en cuanto llegue.", "AETHER te avisará aquí cuando termine.", "Aquí me quedo atento.",
            "Still monitoring.", "Expect a summary from me shortly.", "Reading through the remaining logs now, results coming up soon.",
            // Work it is about to do, with nobody to do it.
            "Voy a revisar si el agente sigue vivo.", "I'll check on both of them periodically.", "Ahora mismo los estoy corrigiendo.", "Sigo investigando por qué falla el segundo nodo.",
            // It may be a plan as well.
            "Si hay conflictos, los resuelvo a mano.", "I'll merge it if the tests pass.", "Con /watch t-abc te aviso cuando ese agente termine.",
            // What it asks may be about something else, or about that.
            "Te aviso cuando termine. ¿Quieres que revise la otra rama?", "The agent is still running. I'll let you know when it finishes. Want me to check on it?",
            "Te aviso cuando termine. ¿Empiezo con la otra rama?", "I'll let you know when it finishes. Should I start on the docs?", "Lo lanzo y te aviso cuando termine. ¿Te parece?",
        ] {
            assert_eq!(promise(said), Some(Doubtful), "{said}");
        }
    }

    #[test]
    fn what_waits_for_the_user_or_is_told_now_or_is_not_its_own_word_is_no_promise() {
        for said in [
            // It is the user's turn.
            "Avísame cuando termines y sigo.", "Cuando me escribas, lo reviso.", "Dime cuándo quieres que siga.", "Let me know when you're ready.",
            "Cuando me confirmes, lo publico.", "Lo reviso en cuanto me pases el log.", "Si quieres, te aviso cuando termine.", "Si te parece, lo lanzo y te aviso.",
            "En cuanto tenga tu OK, lo lanzo.", "Confirma la tarjeta y te aviso cuando termine.", "Escríbeme cuando termine y lo reviso.",
            "Quedo pendiente de tu confirmación.", "Quedo a la espera de confirmación.", "Quedo atento a lo que me digas.", "Espero tu respuesta.",
            "Once you confirm, I'll launch it.", "I'll wait for your go-ahead.", "Write to me when it finishes and I'll check it.", "Say yes and I'll start it.",
            "Con tu confirmación lo lanzo y te aviso cuando termine.", "Una vez aprobada la tarjeta, lo lanzo.", "Pega aquí el log y te digo.",
            "Te aviso cuando termine, si quieres.", "Quedo pendiente de tu aviso.", "Aquí te espero.",
            // Told now, or already done.
            "Te aviso que esto borra la carpeta.", "Te aviso de que hay cambios sin guardar.", "Te avisé antes.", "Ya te lo pasé.", "**Aviso:** cuando termine se borra la carpeta.",
            "Te paso el resumen:", "Te cuento qué pasa si falla.", "En cuanto a los agentes, te paso su estado.", "Te paso los errores cuando falla el build:",
            "Te dejo los pasos para cuando termine.", "Espero que te sirva.",
            // It says no.
            "No puedo avisarte.", "No quedo vigilando.", "No te aviso solo.", "No voy a estar pendiente.", "I won't be able to let you know.", "I'm not waiting for anything.",
            // Somebody else's words or work.
            "```\nte aviso cuando termine\n```", "Dijo: «te aviso cuando termine».", "> te aviso cuando termine", "El script te avisa cuando termina.",
            "El agente avisará al terminar.", "El agente se quedó esperando.", "The script will let you know when it finishes.", "El siguiente paso es revisar la rama cuando termine.",
            // An offer.
            "¿Quieres que te avise cuando termine?", "Puedo avisarte si quieres.", "¿Te aviso?", "¿Te aviso cuando termine?",
            // A plan that waits for their yes.
            "Cuando termine, reviso su rama. ¿Lo lanzo?", "Lo lanzo y te aviso cuando termine. Dime si te parece bien.", "Cuando termine la compilación, corro las pruebas y te aviso.\n\n**¿Procedo?**",
            "Lo dejo en la VM y te aviso al terminar. ¿Quieres que lo haga?", "I'll let you know when it finishes. Shall I start?",
            // Answers that are fine as they are.
            "Falló porque el chat 12 no tiene fecha. ¿Lo corrijo?", "No tengo nada pendiente: pídeme el resultado cuando quieras.", "Dejé una espera de 30 min.",
            "No estoy esperando nada: escríbeme cuando termine y te digo qué falló.", note(false),
            // Active-agent status lines reporting another agent waiting for permission.
            "- Esperando permiso para ejecutar git push.",
            "- Waiting for permission to edit src/main.rs.",
        ].into_iter().flat_map(spellings) {
            assert_eq!(promise(&said), None, "{said}");
        }
    }

    #[test]
    fn a_question_about_something_else_leaves_the_promise_standing() {
        for said in [
            "Te aviso cuando termine. ¿Quieres que revise otra cosa mientras?", "Quedo pendiente del resultado. ¿Seguimos mientras tanto con la otra rama?",
            "En cuanto llegue el error real, te lo paso. ¿Te ayudo con algo más?", "I'll let you know when it finishes. Want me to look at something else meanwhile?",
            "Quedo pendiente del resultado. Mientras tanto, ¿seguimos con la otra rama?",
        ].into_iter().flat_map(spellings) {
            assert_eq!(promise(&said), Some(Clear), "{said}");
        }
    }

    /// What the user tries by hand, and what always happens.
    #[test]
    fn advice_and_what_always_happens_are_no_promise() {
        for said in [
            "Si vuelve a fallar, reviso el lockfile.", "Si eso falla, te digo qué probar.", "Cuando el build termina, copio el resultado a la carpeta.",
            "Ejecuta `npm install` otra vez. Si vuelve a fallar, te paso los pasos para limpiar la caché.", "Run `npm install` again. If it fails again, I'll tell you what to check next.",
            "Ejecuta `npm install`. Cuando acabe, seguimos con la base de datos.", "Borra la caché y recarga. Si aún así no carga, te mando un script que la limpia entera.",
            "If nothing shows up, I'll tell you where to look next.", "Primero compilo, luego paso las pruebas y, si todo sale bien, integro la rama.",
            // Ordinary text, where some words only look like the ones of a promise.
            "Cuando la ruta sigue escrita en el mensaje, revisa también ese texto.", "El comando manual conserva su confirmación.", "Comparé las dos librerías y generé el informe.",
            "Lo mismo ocurre si no hay un motor disponible.", "Missing or malformed files fail closed.", "The build is still running on the VM.", "I won't be told when it ends.",
        ] {
            assert_eq!(promise(said), None, "{said}");
        }
    }

    #[test]
    fn a_server_that_is_up_keeps_only_what_is_promised_of_it() {
        for (said, kept) in [
            ("Te aviso si se cae.", true), ("Si falla algo, te aviso.", true), ("Te aviso si se cae el servidor.", true),
            // Whatever else the answer names.
            ("La rama carrito ya responde en localhost:5173. Te aviso si se detiene.", true), ("Las pruebas pasaron y el agente terminó. Te aviso si se cae el servidor.", true),
            ("The build took 12 s and it is up. I'll let you know if it goes down.", true),
            ("Te aviso cuando el agente conteste.", false), ("Te aviso cuando termine.", false), ("En cuanto llegue el error real, te lo paso.", false),
            ("El agente sigue trabajando. Te aviso si falla.", false), ("El servidor está arriba y las pruebas siguen. Te aviso si pasa algo.", false),
            ("The server is up. I'll let you know if the tests fail.", false), (note(true), true),
        ] {
            assert_eq!(kept_by_a_server(said), kept, "{said}");
        }
    }

    #[test]
    fn an_accent_tells_what_happened_or_is_asked_from_what_is_promised() {
        for said in [
            "La rama quedó pendiente de revisar.", "Cuando el agente terminó, revisamos su rama.", "No dice cuándo termina, así que lo reviso ahora.", "Sí que te paso el resumen.",
        ] {
            assert_eq!(promise(said), None, "{said}");
        }
    }

    #[test]
    fn an_answer_that_never_ends_a_sentence_is_read_all_the_same() {
        assert_eq!(promise(&"te aviso cuando termine y ".repeat(4_000)), Some(Clear));
        assert_eq!(promise(&"la rama compila y ".repeat(4_000)), None);
    }

    #[test]
    fn a_step_with_nothing_to_add_says_just_that() {
        assert!(["OK", "ok.", "**OK**\n", " `OK` ", ""].into_iter().all(adds_nothing));
        assert!(!["OK, dejé una espera de 30 min.", "No espero nada."].into_iter().any(adds_nothing));
    }

    #[test]
    fn what_the_model_and_the_user_are_told_is_short() {
        for up in [false, true] {
            let (nudge, note) = (nudge(up), note(up));
            assert!(nudge.contains("wait_for") && nudge.contains(NOTHING) && nudge.chars().count() <= 750, "{}", nudge.chars().count());
            assert!(!note.contains('\n') && note.chars().count() <= 160, "{}", note.chars().count());
        }
    }
}
