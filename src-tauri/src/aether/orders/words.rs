//! What a typed message lets an order do, and what the user answers to it. Only their own words count: never a quote, the
//! task of an agent, a pasted document, nor anything a model, an agent or a page says. What is not plainly there is asked.
use super::model::{Asks, Land, Place, Question, Reply, MOST_AGENTS};
use crate::aether::{backlog, build_location, investigation_intent::fold};

/// Agents that can be started for a message that does not say how many.
pub const UNSAID_AGENTS: usize = 4;

/// What a message asks of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// `None` when they do not say how many.
    pub agents: Option<usize>,
    pub land: Land,
    pub build: bool,
    pub place: Option<Place>,
    /// It asks for agents and for what comes after them, so it is an order and nothing else.
    pub whole: bool,
}

impl Asked {
    /// Why so many agents are not what was asked.
    pub fn refuses(&self, agents: usize) -> Option<String> {
        match self.agents {
            _ if agents == 0 => Some("el encargo necesita al menos un agente".to_owned()),
            _ if agents > MOST_AGENTS => Some(format!("un encargo lleva {MOST_AGENTS} agentes como máximo")),
            Some(asked) if asked != agents => Some(format!("el usuario pidió {asked} agente(s) y el encargo trae {agents}")),
            None if agents > UNSAID_AGENTS => Some(format!("el usuario no dijo cuántos agentes: usa {UNSAID_AGENTS} como máximo")),
            _ => None,
        }
    }
}

// Everything here is compared without accents.
const LAUNCH: &str = "lanza lances lanzar arranca arranques arrancar inicia inicies iniciar crea crees crear pon pongas poner manda mandes mandar \
    despacha despaches despachar envia envies enviar abre abras abrir levanta levantes levantar usa uses usar quiero necesito launch start spawn run use";
const AGENTS: &str = "agente agentes agent agents";
const TAKE: &str = "encargate encargues ocupate ocupes encargarte ocuparte";
const JOIN: &str = "integra mezcla fusiona mergea junta une incorpora combina integres mezcles mergees juntes incorpores combines";
const JOIN_LATER: &str = "integrar integrarlo integrarla integrarlos integrarlas mezclar mezclarlos fusionar fusionarlos mergear mergearlo mergearlos \
    juntar juntarlos unir unirlos unirlas incorporar incorporarlos combinar combinarlos";
const JOIN_ENGLISH: &str = "merge integrate";
const LEAVE: &str = "deja dejes";
const BUILD: &str = "compila recompila buildea compiles recompiles buildees";
const BUILD_LATER: &str = "compilar compilarlo compilarlos recompilar recompilarlo buildear";
const BUILD_ENGLISH: &str = "build compile rebuild recompile";
const MAKE: &str = "haz hagas hazme hacer genera generes generame generar arma armes armame crea creame saca sacame";
const MADE: &str = "build compilacion recompilacion binario binarios ejecutable ejecutables exe instalador instaladores";
const CHECK: &str = "valida verifica comprueba testea valides verifiques compruebes testees";
const RUNS: &str = "corre corras correr pasa pases pasar ejecuta ejecutes ejecutar run";
const TESTS: &str = "pruebas tests test suite comprobaciones checks";
const NOT: &str = "no sin nunca ni tampoco not dont never without";
/// Where something goes, before the name of a branch.
const INTO: &str = "en a hacia sobre into to in onto";
const ARTICLES: &str = "la el los las lo mi su sus una un the my their of de rama ramas branch";
/// What an order joins or builds. Anything else after the verb is the matter of some task: «integra Stripe».
const WORK: &str = "cambio cambios rama ramas trabajo trabajos resultado resultados commit commits codigo parte partes todo todos todas que tres dos cuatro \
    cinco seis agentes agente branches branch changes change work results result all three two everything";
const PROGRAM: &str = "proyecto programa app aplicacion resultado resultados binario binarios ejecutable ejecutables exe instalador codigo todo build \
    version release cambios rama project program result app code changes";
/// Words that go on with the order after its verb.
const GOES_ON: &str = "en a al hacia sobre cuando y e luego despues si todo todos todas junto juntos aqui local localmente con para into to in on when after \
    and then it them everything here locally apenas una solo tambien nada nothing";
const LINKS: &str = "y e luego despues entonces finalmente tambien ademas then and finally also";

fn has(list: &str, word: &str) -> bool { !word.is_empty() && list.split_ascii_whitespace().any(|one| one == word) }

struct Word<'a> {
    /// In lowercase and without accents.
    text: String,
    raw: &'a str,
    /// Outside quotes.
    plain: bool,
    /// A pause comes after it.
    ends: bool,
    /// In a line of a list: the task of an agent.
    item: bool,
}

/// `text` in words, with what a list line says apart.
fn read(text: &str) -> Vec<Word<'_>> {
    let found = backlog::request_words(text);
    let mut words: Vec<Word<'_>> = Vec::with_capacity(found.len());
    for (i, &(start, token, plain)) in found.iter().enumerate() {
        let line = text[..start].rfind('\n').map_or(0, |at| at + 1);
        let after = &text[start + token.len()..found.get(i + 1).map_or(text.len(), |next| next.0)];
        let raw = token.trim_matches(|c: char| !c.is_alphanumeric());
        let ends = token.ends_with([',', ';', '.', ':', '!', '?', ')']) || after.contains('\n') || i + 1 == found.len();
        // «1.», «-»: it only marks the line.
        if raw.is_empty() { if let Some(last) = words.last_mut() { last.ends |= ends || token.starts_with(['—', '–', '-', '·']); } continue; }
        words.push(Word { text: fold(raw), raw, plain, ends, item: is_item(&text[line..]) });
    }
    words
}

fn is_item(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    matches!(first, "-" | "*" | "•" | "◦" | "▪" | "·") || first.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
}

/// Whether `word` is one of the verbs, alone or with who it is about: «integra», «intégralos», «mézclamelos».
fn is_verb(word: &str, verbs: &str) -> bool { stem(word, verbs).is_some() }

/// What the verb carries with it: «» in «integra», «los» in «intégralos».
fn stem<'a>(word: &'a str, verbs: &str) -> Option<&'a str> {
    verbs.split_ascii_whitespace().find_map(|verb| word.strip_prefix(verb).filter(|rest| has("lo la los las me melo mela melos melas", rest) || rest.is_empty()))
}

/// The beginning of the clause `at` is in.
fn clause(words: &[Word], at: usize) -> usize { (0..at).rev().find(|&i| words[i].ends).map_or(0, |i| i + 1) }

fn clause_end(words: &[Word], at: usize) -> usize { (at..words.len()).find(|&i| words[i].ends).map_or(words.len(), |i| i + 1) }

/// Whether the word at `at` tells what an agent does («un agente que revisa y compila»), and not what Aether has to do.
fn of_an_agent(words: &[Word], at: usize) -> bool {
    let from = clause(words, at);
    let Some(that) = (from..at).rev().find(|&i| has("que quien quienes para that which who to", &words[i].text)) else { return false };
    // «Quiero que integres»: the verb itself says who does it.
    if words[at].text.ends_with("es") { return false; }
    let told = (that + 1..at).find(|&i| !has("lo la los las se me le les no ya", &words[i].text));
    match told {
        // «Que compila», «para integrar».
        None => true,
        // «Que revisa y compila» is one and the same agent; «que arreglen esto y compila» is not.
        Some(first) => words[first].text.ends_with('a') || words[first].text.ends_with('r') && words[at].text.ends_with('r') || has("to that which who", &words[that].text),
    }
}

/// How an act is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told { Yes, No }

/// Whether the word at `at` is one of these verbs said to Aether, and whether it is to do it or not to.
fn told(words: &[Word], at: usize, now: &str, later: &str, english: &str, wishes: bool) -> Option<Told> {
    let word = &words[at];
    let (direct, infinitive, foreign) = (is_verb(&word.text, now), has(later, &word.text), has(english, &word.text));
    if !(word.plain && !word.item && (direct || infinitive || foreign)) { return None; }
    let from = clause(words, at);
    if (from.max(at.saturating_sub(3))..at).any(|i| has(NOT, &words[i].text)) { return Some(Told::No); }
    if of_an_agent(words, at) { return None; }
    let before = at.checked_sub(1).filter(|&i| i >= from).map_or("", |i| words[i].text.as_str());
    let starts = before.is_empty() || has(LINKS, before);
    let said = direct || (infinitive && wishes) || (foreign && (starts || is_verb(before, MAKE) || (before == "el" && at >= 2 && is_verb(&words[at - 2].text, MAKE))));
    said.then_some(Told::Yes)
}

/// Whether what follows the verb at `at` is the work of the agents, and not the matter of some task.
fn about(words: &[Word], at: usize, things: &str) -> bool {
    if stem(&words[at].text, &format!("{JOIN} {BUILD} {CHECK} {LEAVE}")).is_some_and(|rest| !rest.is_empty()) || words[at].text.ends_with("los") || words[at].ends { return true; }
    let next = |i: usize| words.get(i).map_or("", |word| word.text.as_str());
    let first = next(at + 1);
    if has(GOES_ON, first) { return true; }
    if !has(ARTICLES, first) && !has("estos estas esos esas ambas ambos", first) { return has(things, first) || first.parse::<usize>().is_ok(); }
    (at + 2..at + 4).any(|i| has(things, next(i)) || next(i).parse::<usize>().is_ok())
}

/// The branch named after the verb at `at`, in its own clause.
fn destination(words: &[Word], at: usize, branches: &[String]) -> Option<Land> {
    // «Rama destino: develop».
    let titled = has("destino target", &words[at].text);
    let end = clause_end(words, if titled { (at + 1).min(words.len() - 1) } else { at });
    for i in at..end {
        if if i == at { !titled } else { !has(INTO, &words[i].text) } { continue; }
        let mut name = i + 1;
        while name < end && has(ARTICLES, &words[name].text) && branch(words[name].raw, branches).is_none() { name += 1; }
        let Some(word) = words.get(name).filter(|_| name < end) else { continue };
        if has("aparte nueva separada propia sola", &word.text) || (has("su propia", &words[name - 1].text) && word.text == "rama") { return Some(Land::Apart); }
        if let Some(found) = branch(word.raw, branches) { return Some(Land::Into(found)); }
        if word.text == "principal" {
            let main: Vec<&String> = branches.iter().filter(|name| matches!(name.as_str(), "main" | "master")).collect();
            if let [only] = main[..] { return Some(Land::Into(only.clone())); }
        }
    }
    // «En su rama» and «en una rama» have no name after them.
    let tail: Vec<&str> = words[at..end].iter().map(|word| word.text.as_str()).collect();
    tail.windows(3).any(|three| matches!(three, ["en", "su" | "una" | "otra", "rama"])).then_some(Land::Apart)
}

/// The branch with exactly that name. One that only differs in its capitals is that one, unless two do.
fn branch(name: &str, branches: &[String]) -> Option<String> {
    if let Some(same) = branches.iter().find(|branch| *branch == name) { return Some(same.clone()); }
    let close: Vec<&String> = branches.iter().filter(|branch| branch.eq_ignore_ascii_case(name)).collect();
    if let [only] = close[..] { Some(only.clone()) } else { None }
}

fn number(word: &str) -> Option<usize> {
    const NAMES: [&str; 13] = ["", "un uno una one a an", "dos two", "tres three", "cuatro four", "cinco five", "seis six", "siete seven", "ocho eight",
        "nueve nine", "diez ten", "once eleven", "doce twelve"];
    word.parse().ok().or_else(|| NAMES.iter().position(|names| has(names, word)))
}

/// Where the agents are asked for, and how many. `Some((at, None))`: agents, without saying how many.
fn launch(words: &[Word]) -> Option<(usize, Option<usize>)> {
    let noun = (0..words.len()).find(|&i| {
        let from = clause(words, i);
        words[i].plain && has(AGENTS, &words[i].text) && (from..i).any(|j| is_verb(&words[j].text, LAUNCH)) && !(from..i).any(|j| has(NOT, &words[j].text))
    })?;
    // «Lanza tres agentes en la nube» is for another machine, which has its own way.
    let near: Vec<&str> = words[noun + 1..(noun + 4).min(words.len())].iter().map(|word| word.text.as_str()).collect();
    if near.first().is_some_and(|next| matches!(*next, "en" | "in" | "on")) && near.iter().any(|word| has("nube cloud vm maquina", word)) { return None; }
    let from = clause(words, noun).max(noun.saturating_sub(4));
    let said = (from..noun).rev().find_map(|i| number(&words[i].text));
    if said != Some(1) { return Some((noun, said)); }
    // «Un agente que haga esto, otro que haga aquello y otro para lo demás».
    let more = (noun + 1..words.len()).filter(|&i| {
        words[i].plain && !words[i].item && has("otro otra another", &words[i].text)
            && words.get(i + 1).is_some_and(|next| has("que para agente con en haga de that to agent for", &next.text) || words[i].raw.ends_with(':') || words[i].ends)
    }).count();
    Some((noun, Some(1 + more)))
}

/// The part of a message that the user tells Aether: all of it when it is a request with a list of tasks, and only the
/// instruction when something is pasted with it.
fn own(text: &str) -> Option<&str> {
    let mut lines = text.trim().lines().map(str::trim).filter(|line| !line.is_empty());
    lines.next()?;
    let mut items = false;
    let request = lines.all(|line| {
        let item = is_item(line);
        items |= item;
        item || read(line).iter().take(5).any(|word| [JOIN, JOIN_ENGLISH, BUILD, BUILD_ENGLISH, CHECK, LEAVE, RUNS].iter().any(|verbs| is_verb(&word.text, verbs)))
    });
    if items && request { Some(text.trim()) } else { backlog::instruction(text) }
}

/// What a message lets an order do. `None` when it does not ask for one. `branches`: the ones of the project.
pub fn asked(text: &str, branches: &[String]) -> Option<Asked> {
    let words = read(own(text)?);
    let launch = launch(&words);
    let takes = (0..words.len()).any(|i| {
        let next = |n: usize| words.get(i + n).map_or("", |word| word.text.as_str());
        words[i].plain && !words[i].item && !(i > 0 && has(NOT, &words[i - 1].text))
            && (has(TAKE, &words[i].text) || (has("hazte hacerte hagas", &words[i].text) && next(1) == "cargo") || (words[i].text == "te" && next(1) == "encargas"))
    });
    if launch.is_none() && !takes { return None; }
    // «Quiero lanzar tres agentes, integrar sus cambios y compilar»: one wish, said the same way all along.
    let wishes = launch.is_some_and(|(noun, _)| (clause(&words, noun)..noun).any(|i| words[i].text.ends_with('r') && is_verb(&words[i].text, LAUNCH)));

    let (mut joins, mut apart, mut targets, mut build, mut no_build, mut checks, mut places) = (false, false, Vec::new(), false, false, false, Vec::new());
    // Each act goes on until the next one.
    let verbs: Vec<usize> = (0..words.len()).filter(|&i| {
        let word = &words[i].text;
        words[i].plain && ([JOIN, BUILD, CHECK, LEAVE].iter().any(|verbs| is_verb(word, verbs)) || [JOIN_LATER, JOIN_ENGLISH, BUILD_LATER, BUILD_ENGLISH].iter().any(|verbs| has(verbs, word)))
    }).collect();
    let place = |from: usize, end: usize| {
        let end = verbs.iter().copied().find(|&next| next > from).unwrap_or(end).min(end);
        let said = words[from + 1..end.max(from + 1)].iter().map(|word| word.raw).collect::<Vec<_>>().join(" ");
        match build_location::classify(&format!("compila {said}")) {
            build_location::Destination::Local => Some(Place::Here),
            build_location::Destination::Cloud => Some(Place::Cloud),
            _ => None,
        }
    };
    for at in 0..words.len() {
        let end = clause_end(&words, at);
        let word = words[at].text.as_str();
        if let Some(told) = told(&words, at, JOIN, JOIN_LATER, JOIN_ENGLISH, wishes).filter(|_| about(&words, at, WORK)) {
            match (told, destination(&words, at, branches)) {
                (Told::Yes, land) => { joins = true; targets.extend(land); }
                // «No integres en main» says nothing of the other branches.
                (Told::No, Some(Land::Into(_))) => {}
                (Told::No, _) => apart = true,
            }
        }
        if let Some(Told::Yes) = told(&words, at, LEAVE, "", "", false) {
            if let Some(land) = destination(&words, at, branches) { joins = true; targets.push(land); }
        }
        if words[at].plain && !words[at].item && has("destino target", word) { targets.extend(destination(&words, at, branches)); }
        let made = (at + 1..(at + 4).min(end)).find(|&i| has(MADE, &words[i].text));
        let makes = made.is_some().then(|| told(&words, at, MAKE, "", "", false)).flatten();
        if let Some(told) = makes.or_else(|| told(&words, at, BUILD, BUILD_LATER, BUILD_ENGLISH, wishes).filter(|_| about(&words, at, PROGRAM) || is_last_name(&words, at))) {
            match told { Told::Yes => { build = true; places.extend(place(made.unwrap_or(at), end)); } Told::No => no_build = true }
        }
        let tests = is_verb(word, RUNS) && (at + 1..(at + 5).min(end)).any(|i| has(TESTS, &words[i].text));
        if let Some(Told::Yes) = told(&words, at, if tests { RUNS } else { CHECK }, "", "", false).filter(|_| tests || about(&words, at, PROGRAM)) {
            checks = true;
            places.extend(place(at, end));
        }
    }
    let after = joins || build || checks || !targets.is_empty();
    if launch.is_some() && !after && !takes { return None; }
    targets.dedup();
    places.dedup();
    let land = match &targets[..] { [only] => only.clone(), [] if apart => Land::Apart, _ => Land::Unsaid };
    Some(Asked {
        agents: launch.and_then(|(_, agents)| agents), land, build: build && !no_build, place: if let [only] = places[..] { Some(only) } else { None },
        whole: launch.is_some() && after,
    })
}

/// «Compila aether»: one word, which can only be the name of what is built.
fn is_last_name(words: &[Word], at: usize) -> bool { !words[at].ends && words.get(at + 1).is_some_and(|word| word.ends && !has(ARTICLES, &word.text)) }

// ---- answers ---------------------------------------------------------------------------------------------------------

/// Words that add nothing to an answer.
const FILLER: &str = "si ok okay dale ya bueno listo porfa porfavor por favor gracias bro y en a la el lo las los rama branch que sea mejor entonces compila compilalo \
    compilala dejalo dejala dejalos deja integralo integra ponlo todo opcion hazlo mi este esta tu nomas solo please into to the in on it";
const AGAIN: &str = "intentalo intenta reintenta reintentalo prueba retoma retomalo sigue continua insiste";
const WITHOUT: &str = "sin saltalo saltatelo omitelo sacalo descartalo fuera";

/// What a message answers to the questions of an order, each with its own. Empty when it says anything else: then it is a
/// message like any other, and the model reads it.
pub fn answers(text: &str, questions: &[&Question], branches: &[String]) -> Vec<Option<Reply>> {
    let none = || vec![None; questions.len()];
    let words = read(text.trim());
    if words.is_empty() || words.len() > 14 || text.contains(['?', '¿']) { return none(); }
    // «2», «la 2», «opción 2»: only with one question could it be about that one.
    if let ([asked], Some(at)) = (questions, crate::aether::protocol::resolve_option_choice(text, &questions[0].options)) {
        return vec![option(asked, at)];
    }
    let mut used = vec![false; words.len()];
    let replies: Vec<Option<Reply>> = questions.iter().map(|asked| reply(asked, &words, branches, &mut used)).collect();
    // All of it has to be an answer, or it is about something else.
    let all = words.iter().zip(&used).all(|(word, used)| *used || has(FILLER, &word.text));
    if all && replies.iter().any(Option::is_some) { replies } else { none() }
}

/// What choosing the option at `at` means.
fn option(asked: &Question, at: usize) -> Option<Reply> {
    Some(match (asked.asks, at) {
        (Asks::Target, at) if at + 1 == asked.options.len() => Reply::Apart,
        (Asks::Target, at) => Reply::Branch(asked.options.get(at)?.clone()),
        (Asks::Place, 0) => Reply::Place(Place::Cloud),
        (Asks::Place, _) => Reply::Place(Place::Here),
        (Asks::Unchecked, 0) => Reply::Unchecked,
        (Asks::Strays, 0) => Reply::Along,
        (Asks::GoAhead, 0) => Reply::GoAhead,
        (Asks::Unchecked | Asks::Strays | Asks::GoAhead, _) => Reply::Apart,
        (Asks::Agent, _) => return None,
        (Asks::Trouble, 0) => Reply::Again(String::new()),
        (Asks::Trouble, 1) => Reply::Without,
        (Asks::Trouble, _) => return None,
    })
}

fn reply(asked: &Question, words: &[Word], branches: &[String], used: &mut [bool]) -> Option<Reply> {
    let mut take = |is: &dyn Fn(&Word) -> bool| { let at = words.iter().position(is); if let Some(at) = at { used[at] = true; } at };
    match asked.asks {
        Asks::Target => {
            if let Some(at) = take(&|word| branch(word.raw, branches).is_some()) {
                // Two names are no answer.
                let named = words.iter().filter(|word| branch(word.raw, branches).is_some()).count();
                return (named == 1 && !words[..at].iter().any(|word| has(NOT, &word.text))).then(|| branch(words[at].raw, branches)).flatten().map(Reply::Branch);
            }
            take(&|word| has("aparte ninguna separada propia", &word.text)).map(|_| {
                for (i, word) in words.iter().enumerate() { if has("una su en otra", &word.text) { used[i] = true; } }
                Reply::Apart
            })
        }
        Asks::Place => {
            if words.iter().any(|word| has(NOT, &word.text)) { return None; }
            let cloud = take(&|word| has("nube nuve vm cloud google", &word.text)).is_some();
            let here = take(&|word| has("pc aqui aca local localmente computador equipo here", &word.text)).is_some();
            match (cloud, here) { (true, false) => Some(Reply::Place(Place::Cloud)), (false, true) => Some(Reply::Place(Place::Here)), _ => None }
        }
        // What an agent asked can be answered with anything: the model sees whether the message is about that.
        Asks::Agent => None,
        Asks::GoAhead => {
            let no = words.iter().any(|word| has(NOT, &word.text));
            let yes = words.iter().any(|word| has("si dale hazlo adelante ya ok", &word.text));
            for (i, word) in words.iter().enumerate() { if has("no si dale hazlo adelante ya ok su rama dejalo ahi", &word.text) { used[i] = true; } }
            match (yes, no) { (true, false) => Some(Reply::GoAhead), (false, true) => Some(Reply::Apart), _ => None }
        }
        Asks::Strays => {
            if let Some(at) = words.iter().position(|word| branch(word.raw, branches).is_some()) { used[at] = true; return branch(words[at].raw, branches).map(Reply::Branch); }
            let no = words.iter().any(|word| has(NOT, &word.text));
            let yes = words.iter().any(|word| has("si dale tambien llevalos todos igual", &word.text));
            for (i, word) in words.iter().enumerate() { if has("no si dale llevalos tambien todos igual commits su rama esos", &word.text) { used[i] = true; } }
            match (yes, no) { (true, false) => Some(Reply::Along), (false, true) => Some(Reply::Apart), _ => None }
        }
        Asks::Unchecked => {
            let no = take(&|word| word.text == "no").is_some();
            if no { for (i, word) in words.iter().enumerate() { if has("su rama", &word.text) { used[i] = true; } } return Some(Reply::Apart); }
            // It is a permission: it needs more than going along.
            let sure = take(&|word| has("si igual dale hazlo", &word.text)).is_some();
            for (i, word) in words.iter().enumerate() { if has("igual sin comprobar comprobarlo pruebas asi", &word.text) { used[i] = true; } }
            sure.then_some(Reply::Unchecked)
        }
        Asks::Trouble => {
            if words[0].text == "sigue" && words.get(1).is_some_and(|word| word.text == "sin") || has(WITHOUT, &words[0].text) || words[0].text == "dejalo" {
                used.iter_mut().for_each(|word| *word = true);
                return Some(Reply::Without);
            }
            // What comes after «inténtalo de nuevo» is for whoever does it.
            if !is_verb(&words[0].text, AGAIN) { return None; }
            used.iter_mut().for_each(|word| *word = true);
            let rest = words.iter().skip(1).position(|word| !has("de nuevo otra vez una mas ya por favor porfa con ello", &word.text)).map(|at| at + 1);
            Some(Reply::Again(rest.map(|at| words[at..].iter().map(|word| word.raw).collect::<Vec<_>>().join(" ")).unwrap_or_default()))
        }
    }
}

// ---- management ------------------------------------------------------------------------------------------------------

/// What the user does with the orders that are open, said without a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say { Pause, Resume, Cancel, How }

/// A short phrase about the orders themselves. `true`: about all of them. Only phrases that name them, so that no other
/// «pausa» or «cancela» is taken from whoever it is for.
pub fn say(text: &str) -> Option<(Say, bool)> {
    let words = read(text.trim());
    if words.is_empty() || words.len() > 8 { return None; }
    let at = words.iter().position(|word| word.plain && has("encargo encargos", &word.text))?;
    let verb = |list: &str| words[..at].iter().any(|word| is_verb(&word.text, list));
    // «No canceles el encargo», «un encargo nuevo», «pausa el encargo y cierra el agente».
    if words.iter().any(|word| has(NOT, &word.text)) { return None; }
    if words[at + 1..].iter().any(|word| !has("ya ahora por favor porfa todos todo en marcha bro entero", &word.text)) { return None; }
    if words[..at].iter().any(|word| !has("el los mi mis este esos estos todos todo ese y por favor porfa como va van vamos cual es estado del de ver muestrame con que tal", &word.text)
        && ![PAUSE, RESUME, CANCEL].iter().any(|list| is_verb(&word.text, list))) { return None; }
    let all = words[at].text == "encargos";
    let say = match (verb(PAUSE), verb(RESUME), verb(CANCEL)) {
        (true, false, false) => Say::Pause,
        (false, true, false) => Say::Resume,
        (false, false, true) => Say::Cancel,
        (false, false, false) if words[..at].iter().any(|word| has("como estado ver muestrame tal", &word.text)) => Say::How,
        _ => return None,
    };
    Some((say, all))
}

const PAUSE: &str = "pausa pausar pausame deten detener frena";
const RESUME: &str = "sigue seguir continua continuar reanuda reanudar retoma retomar";
const CANCEL: &str = "cancela cancelar anula anular termina aborta";
