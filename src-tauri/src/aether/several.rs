//! What a clause of the request asks of agents, and how much of it is done.
//!
//! «Deja agentes en los 3 proyectos» needs three launches and one call attends one of them, so the plan keeps that step
//! until each target had its own call (`Several`). Only the user's words decide: a number inside the brief of an agent
//! («un agente que revise los 3 proyectos») counts nothing. And it authorizes nothing: every call still asks.
use super::context::work_state::fold;
use super::dispatch::global::{parse_scope, TargetScope};
use super::{backlog, clean, Call};

/// A number past this one is not a count of agents to wait for.
const MOST: usize = 12;
/// Where a request without a number («los agentes», «cada proyecto») stops by itself.
const OPEN_MOST: usize = 8;
/// Words without a verb ask for agents only while they are this few: «¿y los otros agentes?».
const MENTION_WORDS: usize = 9;
const NAME_WORDS: usize = 3;

/// What a call does to the agents it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family { Launch, Message, End }

impl Family {
    pub(super) fn of(tool: &str) -> Option<Self> {
        match tool {
            "start_agent" | "dispatch_mission" | "resume_agent" => Some(Self::Launch),
            "message_agent" | "ask_mission_agent" => Some(Self::Message),
            "stop_agent" | "delete_agent" | "hide_agent" => Some(Self::End),
            _ => None,
        }
    }
}

/// What a clause asks of agents. The family is known only when its verb says it («deja» and «manda» do not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Asked { One(Option<Family>), Several(Several) }

impl Asked {
    pub(super) fn family(&self) -> Option<Family> {
        match self { Self::One(family) => *family, Self::Several(several) => several.family }
    }

    pub(super) fn fits(&self, family: Family) -> bool { self.family().is_none_or(|asked| asked == family) }

    /// A new order for the same kind of thing takes the place of an old one.
    pub(super) fn replaces(&self, old: Option<Family>) -> bool { old.is_none_or(|old| self.fits(old)) }
}

/// A step that needs one call per target, and the calls it already had.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Several {
    family: Option<Family>,
    /// How many the user asked for. `None`: «los agentes», «cada proyecto».
    count: Option<usize>,
    /// The targets as the user named them.
    names: Vec<String>,
    /// Each target gets one call, so a second one for the same target is no progress.
    apart: bool,
    /// The words name several places and no agent: «hazlo en los 3 proyectos».
    loose: bool,
    /// They go on with each one («2 agentes, el primero…»), so a later step for one agent is among these.
    told: bool,
    attended: Vec<Target>,
    /// How many of them came before this turn.
    before: usize,
    /// Where a call was refused and none got through later.
    refused: Vec<String>,
    /// One call was for all of them: `target: "all"`, or a single agent with every target in its brief.
    all: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    /// The path, mission or terminal of the call.
    id: String,
    /// What people call it: the folder's name.
    place: String,
    brief: String,
    /// Which of the named targets it is.
    name: Option<usize>,
}

impl Target {
    fn same(&self, other: &Self) -> bool {
        (!self.id.is_empty() && self.id == other.id) || (!self.place.is_empty() && self.place == other.place && (!self.id.contains('/') || !other.id.contains('/')))
    }
}

impl Several {
    pub(super) fn takes(&self, call: &Call) -> bool {
        Family::of(&call.tool).is_some_and(|family| self.family.is_none_or(|own| own == family))
    }

    pub(super) fn is_loose(&self) -> bool { self.loose }

    pub(super) fn tells_each(&self) -> bool { self.told }

    fn one_each(&self) -> bool { self.apart || matches!(self.family, Some(Family::Message | Family::End)) }

    pub(super) fn attend(&mut self, call: &Call) {
        self.family = Family::of(&call.tool).or(self.family);
        let targets = targets(call);
        self.all |= parse_scope(call) == Ok(TargetScope::All);
        for mut target in targets {
            self.refused.retain(|place| *place != target.place);
            if self.one_each() && self.attended.iter().any(|t| t.same(&target)) { continue; }
            target.name = self.name_of(&target);
            // One agent told about every target, in none of them, is how the model read the request.
            self.all |= target.name.is_none() && self.names.len() > 1 && self.names.iter().all(|name| speaks_of(&target.brief, name));
            self.attended.push(target);
        }
    }

    /// The named target a call is for: the one its place says, or the only one its brief speaks of.
    fn name_of(&self, target: &Target) -> Option<usize> {
        let free = |i: &usize| !self.attended.iter().any(|t| t.name == Some(*i));
        let all = 0..self.names.len();
        all.clone().filter(free).filter(|&i| names_place(&self.names[i], &target.place)).max_by_key(|&i| self.names[i].len()).or_else(|| {
            let mut spoken = all.filter(|&i| speaks_of(&target.brief, &self.names[i]));
            spoken.next().filter(|i| spoken.next().is_none() && free(i))
        })
    }

    /// The call is for a target that already had its own: the same words again, or any in a later turn.
    pub(super) fn repeats(&self, call: &Call) -> bool {
        let targets = targets(call);
        self.one_each() && !self.all && !targets.is_empty() && targets.iter().all(|new| self.attended.iter().enumerate()
            .any(|(i, old)| old.same(new) && (i < self.before || old.brief == new.brief)))
    }

    pub(super) fn refuse(&mut self, call: &Call) {
        for target in targets(call) {
            let known = self.attended.iter().any(|t| t.same(&target)) || self.refused.contains(&target.place);
            if !known { self.refused.push(target.place); }
        }
    }

    /// The call was never answered, so its target is to do again. False when it was not one of these.
    pub(super) fn detach(&mut self, call: &Call) -> bool {
        if !self.takes(call) { return false; }
        let mut mine = parse_scope(call) == Ok(TargetScope::All) && self.all;
        for target in targets(call) {
            let Some(at) = self.attended.iter().rposition(|t| t.same(&target) || (t.id == target.id && t.brief == target.brief)) else { continue };
            self.attended.remove(at);
            if at < self.before { self.before -= 1; }
            mine = true;
        }
        if mine { self.all = false; }
        mine
    }

    pub(super) fn started(&self) -> bool { self.all || !self.attended.is_empty() }

    /// Whether the user said how many.
    pub(super) fn counted(&self) -> bool { self.count.is_some() }

    /// How many calls are known to be left. Without a number, the plural asks for two at least.
    pub(super) fn missing(&self) -> usize {
        if self.all { 0 } else { self.count.unwrap_or(2).saturating_sub(self.attended.len()) }
    }

    /// Nothing is left to do for it: all the user counted, or one call for everybody.
    pub(super) fn complete(&self) -> bool {
        self.all || if self.count.is_some() { self.missing() == 0 } else { self.attended.len() >= OPEN_MOST }
    }

    /// Without a number, the calls of one reply are the ones the model found in the request.
    pub(super) fn settled(&self) -> bool {
        self.complete() || (self.count.is_none() && self.attended.len() > self.before + 1 && self.refused.is_empty())
    }

    /// How many are known to be left after others already had theirs.
    pub(super) fn owed(&self) -> usize { if self.started() { self.missing() } else { 0 } }

    /// The model ended its turn on its own: without a number, what it did for two or more is the whole request.
    pub(super) fn closed(&self) -> bool { self.complete() || (self.count.is_none() && self.missing() == 0) }

    pub(super) fn launches_left(&self) -> usize {
        if self.family.is_some_and(|family| family != Family::Launch) || self.complete() { return 0; }
        self.count.map_or(OPEN_MOST, |count| count).saturating_sub(self.attended.len())
    }

    /// A new turn counts its own calls.
    pub(super) fn new_turn(&mut self) { self.before = self.attended.len(); self.refused.clear(); }

    /// «van 1 de 3; faltan: X, Y»: what the user reads next to the step and what the model goes on with.
    pub(super) fn progress(&self) -> String {
        if !self.started() || self.complete() { return String::new(); }
        let done = self.attended.len();
        let head = self.count.map_or_else(|| format!("van {done}"), |count| format!("van {done} de {count}"));
        if self.count == Some(self.names.len()) && self.attended.iter().all(|t| t.name.is_some()) {
            let left: Vec<&str> = (0..self.names.len()).filter(|i| !self.attended.iter().any(|t| t.name == Some(*i))).map(|i| self.names[i].as_str()).collect();
            return format!("{head}; {}: {}", if left.len() == 1 { "falta" } else { "faltan" }, left.join(", "));
        }
        let mut places: Vec<&str> = Vec::new();
        for t in &self.attended { if !t.place.is_empty() && !places.contains(&t.place.as_str()) { places.push(&t.place); } }
        if places.is_empty() { head } else { format!("{head}; ya: {}", places.join(", ")) }
    }
}

/// Every target a call names, one by one.
fn targets(call: &Call) -> Vec<Target> {
    let brief: String = spaced(&brief(call)).chars().take(1_500).collect();
    let one = |target: &str| Target {
        id: fold(target.trim()).replace('\\', "/").trim_end_matches('/').to_owned(), place: place(target), brief: brief.clone(), name: None,
    };
    match parse_scope(call).unwrap_or(TargetScope::Single) {
        TargetScope::All => Vec::new(),
        TargetScope::List(list) => list.iter().map(|target| one(target)).collect(),
        TargetScope::Single => vec![one(&["folder", "repo", "target", "mission", "session"].iter().map(|key| call.text(key)).find(|value| !value.is_empty()).unwrap_or_default())],
    }
}

/// What a call was for, to know it again when it comes in other words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Errand { pub(super) call: String, tool: String, args: serde_json::Value, all: bool, targets: Vec<Target> }

impl Errand {
    /// `text` is the call written out, for the model that has to make it again.
    pub(super) fn of(call: &Call, text: String) -> Self {
        Self { call: text, tool: call.tool.clone(), args: call.args.clone(), all: parse_scope(call) == Ok(TargetScope::All), targets: targets(call) }
    }

    pub(super) fn family(&self) -> Option<Family> { Family::of(&self.tool) }

    /// The same agents and the same brief.
    pub(super) fn exactly(&self, call: &Call) -> bool {
        self.is(call) && targets(call).iter().all(|new| self.targets.iter().any(|old| old.brief == new.brief))
    }

    /// The same call, or one of its kind for the same agents: another model or another brief changes no errand.
    pub(super) fn is(&self, call: &Call) -> bool {
        if self.tool == call.tool && self.args == call.args { return true; }
        let Some(family) = self.family() else {
            // Anything else is known by what it acts on, not by the reason given for it.
            let what = |args: &serde_json::Value| ACTS_ON.map(|key| args.get(key).cloned());
            let mine = what(&self.args);
            return self.tool == call.tool && mine.iter().any(Option::is_some) && mine == what(&call.args);
        };
        if Family::of(&call.tool) != Some(family) { return false; }
        let all = parse_scope(call) == Ok(TargetScope::All);
        if self.all || all { return self.all && all; }
        let theirs = targets(call);
        !theirs.is_empty() && theirs.len() == self.targets.len() && theirs.iter().all(|new| self.targets.iter().any(|old| old.same(new)))
    }
}

/// The arguments that say what a call acts on.
const ACTS_ON: [&str; 12] = ["folder", "repo", "project", "path", "name", "command", "branch", "mission", "target", "id", "server", "tool"];

/// Whether a step the model wrote is about the target of `call`.
pub(super) fn is_about(step: &str, call: &Call) -> bool {
    let step = spaced(step);
    targets(call).iter().any(|target| !target.place.is_empty() && speaks_of(&step, &target.place))
}

/// The last part of a path, or a mission's own name; nothing for an id, which says nothing to anyone.
fn place(target: &str) -> String {
    let last = target.trim().trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("");
    let id = last.starts_with("t-") || (last.len() >= 16 && last.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
    if id { String::new() } else { clean(last, 40) }
}

fn brief(call: &Call) -> String {
    let mut text = [call.text("slug"), call.text("task"), call.text("text")].join(" ");
    if let Some(fields) = call.args.get("instruction").and_then(|v| v.as_object()) {
        for value in fields.values().filter_map(|v| v.as_str()) { text.push(' '); text.push_str(value); }
    }
    text
}

/// Lowercase words without accents or signs: «nube4-Bot» and «nube4 bot» read the same.
fn spaced(text: &str) -> String {
    fold(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn speaks_of(brief: &str, name: &str) -> bool { format!(" {brief} ").contains(&format!(" {} ", spaced(name))) }

fn names_place(name: &str, place: &str) -> bool {
    let (name, place) = (spaced(name), spaced(place));
    if name.is_empty() || place.is_empty() { return false; }
    let joined = name.replace(' ', "");
    // A short name must be a whole word of the place: «a» is inside almost anything.
    speaks_of(&place, &name) || (joined.len() >= 3 && place.replace(' ', "").contains(&joined))
}

// ---- reading the request ----------------------------------------------------------------------------------------------

struct Word { start: usize, text: String, raw: String, comma: bool, colon: bool, stop: bool }

impl Word {
    fn closes(&self) -> bool { self.comma || self.colon || self.stop }
}

fn words(clause: &str) -> Vec<Word> {
    let list = backlog::request_words(clause);
    let mixed = clause.contains(char::is_lowercase);
    let mut words: Vec<Word> = Vec::new();
    for (i, &(start, raw, outside)) in list.iter().enumerate() {
        // A single quoted word is a name; a longer quotation is somebody's text.
        let quoted = raw.starts_with(['«', '"', '“', '`', '\'']) && raw.trim_end_matches([',', '.', ':', ';', '?']).ends_with(['»', '"', '”', '`', '\'']);
        if !outside && !quoted { continue; }
        let core = raw.trim_matches(|c: char| !(c.is_alphanumeric() || matches!(c, '\\' | '/' | '_')));
        let tail = &raw[raw.rfind(core).unwrap_or(0) + core.len()..];
        let newline = list.get(i + 1).is_some_and(|&(next, _, _)| clause[start + raw.len()..next].contains('\n'));
        let (comma, colon, stop) = (tail.contains(',') || newline, tail.contains(':'), tail.contains(['.', ';', '?', '!', '…']));
        if core.is_empty() {
            // A dash on its own closes nothing but the word before it.
            if let Some(last) = words.last_mut() { last.comma |= comma || raw.contains(['-', '–', '—']); last.colon |= colon; last.stop |= stop; }
            continue;
        }
        // «En A y B»: a capital on its own is a name, not the preposition.
        let letter = mixed && i > 0 && core.chars().count() == 1 && core.contains(char::is_uppercase);
        words.push(Word { start, text: if quoted || letter { format!("\"{}", fold(core)) } else { fold(core) }, raw: core.to_owned(), comma, colon, stop });
    }
    words
}

fn has(list: &str, word: &str) -> bool { list.split(' ').any(|w| w == word) }

const AGENT: &str = "agente agent mision mission sesion session terminal codex claude opencode agy gemini gentle-shell";
const AGENTS: &str = "agentes agents misiones missions sesiones sessions terminales terminals";
const PLACE: &str = "proyecto project repo repositorio repository carpeta folder directorio worktree app aplicacion";
const PLACES: &str = "proyectos projects repos repositorios repositories carpetas folders directorios worktrees apps aplicaciones";

const TO: &str = "a al entre to among between";
const IN: &str = "en in dentro on sobre inside into within";
const PER: &str = "por per";
const FOR: &str = "para for";
const OF: &str = "de del of";
const AND: &str = "y e and";
const EACH: &str = "cada each every";
const PLURAL: &str = "los las varios varias algunos algunas todos todas otros otras demas resto nuevos nuevas ambos ambas both all several some others rest";
/// Between a verb and its agents these say neither how many nor of what.
const PLAIN: &str = "el la lo the otro otra other another nuevo nueva new mi mis tu tus su sus my your mas more me nos te us solo just";
const BUT: &str = "menos excepto salvo except";
/// What the name of a target is not made of.
const FILLER: &str = "lo un una uno one an ya hoy ahora now also tambien please porfa favor mismo misma paralelo parallel respectivamente respectively estos esos these those siguientes following segundo plano background";

/// How a verb takes part in a request: it acts on agents, gives them something, wishes for them, or acts on anything.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { Act, Give, Wish, Any }

/// The verbs of a request by what they do to agents: as an order, and as they read after «puedes» or «quiero que».
const VERBS: [(Option<Family>, Kind, &str, &str); 7] = [
    (Some(Family::Launch), Kind::Act, "lanza relanza inicia crea abre arranca despacha levanta genera reanuda retoma reabre reinicia start launch relaunch create spawn dispatch open restart",
        "lanzar lances relanzar relances iniciar inicies crear crees abrir abras arrancar arranques despachar despaches levantar levantes generar generes reanudar reanudes retomar retomes reabrir reabras reiniciar reinicies"),
    (Some(Family::Message), Kind::Give, "di avisa pregunta pide escribe comunica recuerda responde contesta informa tell ask message notify remind",
        "decir digas avisar avises preguntar preguntes pedir pidas escribir escribas comunicar comuniques recordar recuerdes responder respondas contestar contestes informar informes"),
    (Some(Family::End), Kind::Act, "mata deten cierra termina apaga frena elimina borra quita oculta stop kill close end delete remove hide",
        "matar mates detener detengas cerrar cierres terminar termines apagar apagues frenar frenes parar pares eliminar elimines borrar borres quitar quites ocultar ocultes"),
    (None, Kind::Give, "manda envia encarga asigna reparte divide distribuye send assign distribute split divide",
        "mandar mandes enviar envies encargar encargues asignar asignes repartir repartas dividir dividas distribuir distribuyas"),
    (None, Kind::Act, "deja pon mete coloca agrega anade suma sigue continua leave keep put add continue",
        "dejar dejes poner pongas meter metas colocar coloques agregar agregues anadir anadas sumar sumes seguir sigas continuar continues"),
    (None, Kind::Wish, "quiero necesito quisiera falta faltan falto faltaron usa want need have get use", "usar uses tener tengas"),
    (None, Kind::Any, "haz arregla corrige implementa mejora actualiza aplica prueba ejecuta corre do fix improve implement update apply test run",
        "hacer hagas ejecutar ejecutes correr corras arreglar arregles corregir corrijas implementar implementes mejorar mejores actualizar actualices aplicar apliques probar pruebes"),
];

/// Words that can come before an order in its clause.
const OPENERS: &str = "y e and luego despues ahora entonces tambien ademas solo dale ok okay vale bien perfecto listo porfa favor please then now also just so pues genial bueno claro hoy mejor primero aparte ya igual gracias oye hola but pero yo i we you to por";
const ASKING: &str = "puedes podrias podes pueden podrian quiero quisiera necesito queremos necesitamos debes deberias can could would you let's lets please want need";
const ASKING_THAT: &str = "vamos hay tienes vuelve vuelvas volver quiero necesito quisiera queremos pido gustaria ve want need have like";
const NEVER: &str = "no nunca jamas tampoco sin dont don't never not";

#[derive(Clone, Copy)]
struct Verb {
    family: Option<Family>,
    kind: Kind,
    /// Only after «puedes», «quiero que»…
    dependent: bool,
    /// Its pronoun says who: «dile», «mátalo», and several with «diles», «mátalos».
    pronoun: bool,
    several: bool,
}

impl Verb {
    fn of(word: &str) -> Option<Self> {
        let find = |base: &str| VERBS.iter().find_map(|&(family, kind, order, after)| {
            let dependent = has(after, base);
            (dependent || has(order, base)).then_some(Self { family, kind, dependent, pronoun: false, several: false })
        });
        if let Some(verb) = find(word) { return Some(verb); }
        let (verb, pronoun) = ["melos", "selos", "melas", "selas", "melo", "selo", "les", "los", "las", "nos", "me", "le", "lo", "la"].iter()
            .find_map(|end| word.strip_suffix(end).and_then(find).map(|verb| (verb, *end)))?;
        match (verb.family, pronoun) {
            // «Dime», «avísame» ask AETHER itself, and «déjalos» leaves them as they are.
            (Some(Family::Message), "me" | "nos" | "melo" | "melos" | "melas") => None,
            (None, "los" | "las" | "lo" | "la") if word.starts_with("deja") => None,
            (Some(Family::Launch | Family::End), "los" | "las") | (Some(Family::Message) | None, "les") => Some(Self { pronoun: true, several: true, ..verb }),
            (Some(Family::Launch | Family::End), "lo" | "la") | (Some(Family::Message), "le") => Some(Self { pronoun: true, ..verb }),
            _ => Some(verb),
        }
    }

    /// The verb at `at` when the user asks with it: never a past, a description or something not to do.
    fn at(words: &[Word], at: usize) -> Option<Self> {
        let opening = words[..at].iter().all(|w| has(OPENERS, &w.text) && !has(TO, &w.text));
        if words[at].text == "para" {
            // «Para los agentes» stops them; «para los 3 proyectos, …» and «para que» do not.
            let stops = opening && Noun::read(words, at + 1, scope_end(words, at + 1)).is_some_and(|noun| noun.named);
            return stops.then_some(Self { family: Some(Family::End), kind: Kind::Act, dependent: false, pronoun: false, several: false });
        }
        let (before, next) = (at.checked_sub(1).map(|i| &words[i]), words.get(at + 1).map_or("", |w| w.text.as_str()));
        // «¿Me lanzas 3 agentes?» is a polite order; «¿me avisas?» asks AETHER itself.
        if before.is_some_and(|w| w.text == "me") && words[..at - 1].iter().all(|w| has(OPENERS, &w.text)) {
            return words[at].text.strip_suffix('s').and_then(Self::of).filter(|verb| !verb.dependent && verb.family != Some(Family::Message));
        }
        let verb = Self::of(&words[at].text)?;
        // «Tell me», «ask us»: that is AETHER too.
        if verb.family == Some(Family::Message) && has("me us", next) { return None; }
        let negated = (at.saturating_sub(3)..at).rev().take_while(|&i| !words[i].closes()).any(|i| has(NEVER, &words[i].text));
        let Some(before) = before else { return Some(verb) };
        let earlier = at.checked_sub(2).map_or("", |i| words[i].text.as_str());
        let asked = if verb.dependent {
            // «¿Se pueden lanzar 3 agentes?» only wants to know, and an infinitive in a list describes something.
            opening || before.colon || before.stop || (has(ASKING, &before.text) && earlier != "se") || (has("a que to", &before.text) && has(ASKING_THAT, earlier)) || goes_on(words, at)
        } else {
            // «Aether lanza 3 agentes» is an order at the start and a description anywhere else.
            let called = has("aether radar", &before.text) && words[..at - 1].iter().all(|w| has(OPENERS, &w.text));
            before.closes() || called || has(OPENERS, &before.text) || before.raw.eq_ignore_ascii_case("sí") || leading_place(&words[..at]).is_some()
        };
        (asked && !negated).then_some(verb)
    }
}

/// «¿Puedes lanzar uno en A y cerrar el de B?»: a second order in the same question, and not the end of a brief («… para
/// revisar X y cerrar Y»).
fn goes_on(words: &[Word], at: usize) -> bool {
    let first = |&i: &usize| Verb::of(&words[i].text).is_some_and(|verb| verb.dependent);
    has(AND, &words[at - 1].text) && (0..at - 1).rev().find(first).is_some_and(|i| scope_end(words, i + 1) == at - 1 && Verb::at(words, i).is_some())
}

/// «En los 3 proyectos deja un agente»: the places that come right before the verb.
fn leading_place(words: &[Word]) -> Option<&[Word]> {
    let from = words.iter().position(|w| !has(OPENERS, &w.text) || has(PER, &w.text))?;
    let last = words.last()?;
    let led = [IN, PER, FOR].iter().any(|list| has(list, &words[from].text));
    (led && (last.closes() || [PLACE, PLACES, "uno una one"].iter().any(|list| has(list, &last.text)))).then_some(&words[from..])
}

/// A verb in the infinitive after «para» or «a»: the brief of the agent starts there.
fn infinitive(word: &str) -> bool {
    if has("cualquier primer tercer ayer lugar taller radar par", word) { return false; }
    let base = ["selos", "selas", "selo", "sela", "los", "las", "les", "nos", "lo", "la", "le", "me", "te", "se"].iter()
        .find_map(|end| word.strip_suffix(end).filter(|base| base.ends_with('r'))).unwrap_or(word);
    has("ver ser dar ir", base) || (base.len() >= 5 && ["ar", "er", "ir"].iter().any(|end| base.ends_with(end)))
}

const ENGLISH_BRIEF: &str = "review check fix look see test find explore implement improve work do make write build investigate analyze analyse audit verify update add refactor help read run continue finish start keep propose suggest study compare document clean stop";

/// Where what the clause says of its agents ends, and their brief or another request starts.
fn scope_end(words: &[Word], from: usize) -> usize {
    for i in from..words.len() {
        let (word, next) = (words[i].text.as_str(), words.get(i + 1).map_or("", |w| w.text.as_str()));
        let led = i > 0 && !words[i - 1].closes() && [IN, OF, AND, PLAIN, FOR, TO].iter().any(|list| has(list, &words[i - 1].text));
        let ends = match word {
            "que" | "which" | "that" | "who" | "mientras" | "porque" | "pero" | "because" | "while" | "but" | "cuando" | "when" | "si" | "if" | "como" | "segun" | "as" => true,
            "para" | "a" => next == "que" || infinitive(next),
            "to" => has(ENGLISH_BRIEF, next),
            "con" | "with" => has("la el lo los las un una su sus esta este estas estos esa ese instrucciones the this a an his their its these", next),
            _ if has(AND, word) => Verb::of(next).is_some() || backlog::asks_something(next),
            // «…, mata el de B» is another order.
            _ if i > from && words[i - 1].closes() && Verb::of(word).is_some_and(|verb| !verb.dependent && verb.kind != Kind::Any) => true,
            _ => has(BUT, word) || (!led && !has("trabajando corriendo working running", word) && word.len() > 5 && word.chars().all(char::is_alphabetic)
                && ["ando", "iendo", "yendo", "ing"].iter().any(|end| word.ends_with(end))),
        };
        if ends { return i; }
        if words[i].colon || words[i].stop { return i + 1; }
    }
    words.len()
}

fn number(word: &str) -> Option<usize> {
    let n = match word {
        "un" | "una" | "uno" | "one" | "an" => 1,
        "dos" | "two" | "par" | "couple" | "ambos" | "ambas" | "both" => 2,
        "tres" | "three" => 3, "cuatro" | "four" => 4, "cinco" | "five" => 5, "seis" | "six" => 6, "siete" | "seven" => 7,
        "ocho" | "eight" => 8, "nueve" | "nine" => 9, "diez" | "ten" => 10, "once" | "eleven" => 11, "doce" | "twelve" => 12,
        digits => digits.parse().ok()?,
    };
    (1..=MOST).contains(&n).then_some(n)
}

/// The agents a verb speaks of: «los 3 agentes», «un agente», or only «los otros dos».
#[derive(Clone, Copy, Default)]
struct Noun {
    /// Where the words after it start.
    after: usize,
    several: bool,
    count: Option<usize>,
    /// Whether the word for an agent is there.
    named: bool,
    /// «Los agentes»: the ones there are, unless something else says they are new.
    known: bool,
    fresh: bool,
}

impl Noun {
    fn read(words: &[Word], from: usize, end: usize) -> Option<Self> {
        let mut noun = Self::default();
        // Words of something else: «los 3 tests de los agentes» asks for no agent.
        let (mut unknown, mut lost) = (0, false);
        for i in from..end {
            let word = words[i].text.as_str();
            let before = if i == from { "" } else { words[i - 1].text.as_str() };
            if has(TO, word) { (noun, unknown, lost) = (Self::default(), 0, false); continue; }
            if lost { continue; }
            if has(AGENTS, word) || has(AGENT, word) {
                return Some(Self { after: i + 1, named: true, several: noun.several || has(AGENTS, word), ..noun });
            }
            noun.known |= has("los las the", word);
            noun.fresh |= has("otro otra otros otras other others another nuevo nueva nuevos nuevas new varios varias algunos algunas some several demas resto rest", word);
            let singular = has("otro otra another", word).then_some(1);
            if let Some(n) = number(word).or(singular) { lost = unknown > 0; noun.several |= n > 1; noun.count = Some(n); continue; }
            if has(PLURAL, word) || has(PLAIN, word) { lost = unknown > 0; noun.several |= has(PLURAL, word); continue; }
            // «Los de A y B», «el de A»: only where they are is said.
            if has(OF, word) && unknown == 0 && has("los las el la al", before) { return Some(Self { after: i, several: has("los las", before), ..noun }); }
            let place = has(IN, word) || has(PER, word) || has(FOR, word);
            if place && unknown == 0 && (noun.several || noun.count.is_some()) { return Some(Self { after: i, ..noun }); }
            lost = place || has(OF, word) || has(AND, word) || unknown > 0;
            unknown += 1;
        }
        (unknown == 0 && (noun.several || noun.count.is_some())).then_some(Self { after: end, ..noun })
    }
}

#[derive(Default)]
struct Places {
    each: bool,
    number: Option<usize>,
    /// Several places the work is in: «en los 3 proyectos», «dentro de los proyectos».
    within: bool,
    names: Vec<String>,
}

impl Places {
    fn read(words: &[Word]) -> Self {
        let mut found = Self::default();
        let at = |i: usize| words.get(i).map_or("", |w| w.text.as_str());
        let mut within = false;
        for i in 0..words.len() {
            let (before, word, next) = (if i == 0 { "" } else { at(i - 1) }, at(i), at(i + 1));
            within |= has(IN, word);
            let led = [IN, PER, TO, FOR, OF].iter().any(|list| has(list, before));
            found.each |= (has(EACH, word) && (has(PLACE, next) || has(AGENT, next) || led)) || (has(PER, word) && has(PLACE, next));
            // «Los 3 proyectos», «mis 2 mejores repos», «en ambos»; never «en 2 horas» nor «en la entrega 3».
            let counts = has(IN, before) || has(PLURAL, before) || before == "the";
            let number = number(word).filter(|n| *n > 1 && (has(PLACES, next) || has(PLACES, at(i + 2)) || (within && counts && (next.is_empty() || words[i].closes() || has(AND, next) || has(OF, next)))));
            found.number = found.number.or(number);
            found.within |= within && (has(PLACES, word) || number.is_some());
        }
        // The list comes after its preposition: «las dependencias en A, B y C», «los agentes de A y B».
        let first = |lists: &[&str]| words.iter().position(|w| lists.iter().any(|list| has(list, &w.text)));
        found.names = first(&[IN]).or_else(|| first(&[TO, OF, FOR, PER])).map_or_else(Vec::new, |from| names(&words[from..]));
        found.within |= within && written(&found.names);
        found
    }

    fn or(mut self, other: Self) -> Self {
        self.each |= other.each;
        self.within |= other.within;
        self.number = self.number.or(other.number);
        if self.names.is_empty() { self.names = other.names; }
        self
    }
}

/// Names somebody wrote as names: «nube4-bot», «Aether», «api2».
fn written(names: &[String]) -> bool { names.iter().any(|name| name.contains(|c: char| c.is_uppercase() || c.is_ascii_digit() || "-_\\/".contains(c))) }

/// All of them read like folders: «nube4-bot», «api_v2», «C:\web».
fn coded(names: &[String]) -> bool { !names.is_empty() && names.iter().all(|name| name.contains(['-', '_', '\\', '/']) && !name.contains(' ')) }

/// The targets of «A, B y C». All of them or none: a list with something else in it is not a list of targets.
fn names(words: &[Word]) -> Vec<String> {
    let mut parts: Vec<Vec<&str>> = vec![Vec::new()];
    // «Los proyectos del trabajo y del curso» are two groups of projects, not two projects.
    let grouped = words.windows(2).any(|w| has(PLACES, &w[0].text) && has(OF, &w[1].text));
    let mut last = false;
    for word in words {
        if has(AND, &word.text) { parts.push(Vec::new()); last = true; continue; }
        // «… con gpt-6» after the names is about the agents.
        if has("con with usando using", &word.text) { if parts.iter().any(|part| !part.is_empty()) { break; } continue; }
        // «…, olvida los otros»: a name takes nothing after it, so that one is a verb. After the last name the list is over.
        if [PLAIN, PLURAL, EACH].iter().any(|list| has(list, &word.text)) && parts.last().is_some_and(|part| !part.is_empty()) {
            if last { break; }
            return Vec::new();
        }
        let filler = [FILLER, PLAIN, PLURAL, EACH, IN, PER, FOR, OF, TO, AGENT, AGENTS, PLACE, PLACES].iter().any(|list| has(list, &word.text)) || number(&word.text).is_some();
        if !filler {
            let own = |part: &Vec<&str>| part.last().is_some_and(|before| before.contains(['-', '_', '/', '\\'])) && word.raw.contains(['-', '_', '/', '\\']);
            if parts.last().is_some_and(own) { parts.push(Vec::new()); }
            if let Some(part) = parts.last_mut() { part.push(&word.raw); }
        }
        // The one after «y» is the last of its list.
        if word.closes() { if last && parts.last().is_some_and(|part| !part.is_empty()) { break; } parts.push(Vec::new()); }
    }
    parts.retain(|part| !part.is_empty());
    if parts.iter().any(|part| part.len() > NAME_WORDS) { return Vec::new(); }
    let mut names: Vec<String> = Vec::new();
    for name in parts.iter().map(|part| part.join(" ")) {
        if !names.iter().any(|known| spaced(known) == spaced(&name)) { names.push(name); }
    }
    if names.len() < 2 || names.len() > MOST || (grouped && names.len() < 3 && !written(&names)) { Vec::new() } else { names }
}

/// «… y otro para Y», «… y 2 en B»: how many more agents the clause lists, and whether it only tells apart the ones it
/// already counted: «3 agentes, uno en A, otro en B…» or «un agente, uno para los tests», but not «un agente para A y uno
/// para B». `leads` are the words that can follow.
fn others(words: &[Word], leads: &[&str], several: bool) -> (usize, bool) {
    let mut listed = (1..words.len()).filter_map(|i| {
        let (before, word, next) = (&words[i - 1], words[i].text.as_str(), words.get(i + 1).map_or("", |w| w.text.as_str()));
        let more = if has("otro otra another", word) { Some(1) } else { number(word) }?;
        let joined = before.comma || has(AND, &before.text);
        (joined && (leads.contains(&next) || (more == 1 && has(AGENT, next)))).then_some((more, has("uno una one", word), has(AND, &before.text)))
    }).peekable();
    let one = listed.peek().is_some_and(|(_, one, _)| *one);
    let (more, linked) = listed.fold((0, false), |(sum, linked), (more, _, and)| (sum + more, linked || and));
    (more, one && (several || !linked))
}

/// «El agente de la web, el de la app y el de datos»: how many more of the ones there are come after the first, whose
/// words end at `after`. With commas alone it goes on to something else: «mata el de la web, el de la app ya terminó».
fn known_ones(words: &[Word], after: usize) -> usize {
    let one = |i: usize| has("el la al the", &words[i].text) && words.get(i + 1).is_some_and(|w| has(OF, &w.text));
    let first = after >= 2 && has("el la al the", &words[after - 2].text) && words.get(after).is_some_and(|w| has(OF, &w.text));
    let and = |before: &&Word| has(AND, &before.text);
    let listed: Vec<&Word> = (after + 1..words.len()).filter(|&i| one(i)).map(|i| &words[i - 1]).filter(|before| before.comma || and(before)).collect();
    if first && listed.iter().any(and) { listed.len() } else { 0 }
}

/// What each verb of the clause asks of agents, with the words that ask it. Empty when it is about something else.
pub(super) fn asks(clause: &str) -> Vec<(String, Asked)> {
    let words = words(clause);
    // An order says more than a wish («necesito 2 agentes: lanza uno en A…»), and both more than a place without agents.
    let (mut found, mut wish, mut loose): (Vec<(usize, Asked)>, _, _) = (Vec::new(), None, None);
    let mut last = 0;
    for at in 0..words.len() {
        // What follows «cosas como:» is an example, and what follows the colon of an order is its brief.
        if at > 0 && words[at - 1].closes() && has("como like ejemplo example", &words[at - 1].text) { break; }
        if !found.is_empty() && words[last..at].iter().any(|w| w.colon) { break; }
        let Some(verb) = Verb::at(&words, at) else { continue };
        let Some(asked) = ask(&words, at, verb) else { continue };
        let start = words[at].start;
        if matches!(&asked, Asked::Several(several) if several.loose) { loose = loose.or(Some((start, asked))); continue; }
        if verb.kind == Kind::Wish { wish = wish.or(Some((start, asked))); continue; }
        if let Some((_, before)) = found.last() {
            // «… y lanza otro», «… y mata el de B»; the same order in other words, or «… y dile que», is not another one.
            let end = scope_end(&words, at + 1);
            let joined = has(AND, &words[at - 1].text) || words[at..end].iter().any(|w| has("otro otra otros otras another other segundo second", &w.text));
            let apart = before.family().zip(asked.family()).is_some_and(|(before, now)| before != now);
            if (verb.pronoun && Noun::read(&words, at + 1, end).is_none()) || !(joined || apart) { continue; }
        }
        last = at;
        found.push((start, asked));
    }
    if found.is_empty() { found.extend(wish.or(loose)); }
    // «Que 2 agentes prueben la web», and not «¿que 2 agentes la prueban?».
    let wanted = || words.iter().position(|w| !has(OPENERS, &w.text)).filter(|_| !clause.contains('?')).and_then(|at| wished(&words, at));
    if found.is_empty() { return wanted().or_else(|| mention(&words)).map(|asked| (clause.trim().to_owned(), asked)).into_iter().collect(); }
    let starts: Vec<usize> = found.iter().map(|(start, _)| *start).collect();
    found.into_iter().enumerate().map(|(i, (start, asked))| {
        let (from, to) = (if i == 0 { 0 } else { start }, starts.get(i + 1).copied().unwrap_or(clause.len()));
        let text = clause[from..to].trim().trim_end_matches([',', ';', '.', ':']).trim();
        let text = [" y", " e", " and"].iter().find_map(|end| text.strip_suffix(end)).unwrap_or(text);
        (text.trim_end_matches([',', ' ']).to_owned(), asked)
    }).collect()
}

/// «Quiero que 3 agentes revisen…», «haz que 2 agentes…»: `at` is the «que», and the number says it all.
fn wished(words: &[Word], at: usize) -> Option<Asked> {
    if words.get(at)?.raw.to_lowercase() != "que" { return None; }
    let count = Noun::read(words, at + 1, (at + 5).min(words.len())).filter(|noun| noun.named)?.count.filter(|n| *n > 1)?;
    Some(Asked::Several(Several { count: Some(count), ..Default::default() }))
}

fn ask(words: &[Word], at: usize, verb: Verb) -> Option<Asked> {
    if verb.kind == Kind::Wish || has("haz hagas hacer", &words[at].text) { if let Some(asked) = wished(words, at + 1) { return Some(asked); } }
    // «Sigue con los otros».
    let from = at + 1 + usize::from(has("sigue continua seguir sigas continuar continues continue", &words[at].text) && words.get(at + 1).is_some_and(|w| has("con with", &w.text)));
    let end = scope_end(words, from.min(words.len()));
    let first = leading_place(&words[..at]).map(Places::read).unwrap_or_default();
    let object = Places::read(&words[from.min(end)..end]);
    // «Reparte las tareas en 3 agentes»: what is split says nothing of them.
    let among = || (from..end).filter(|&i| verb.kind == Kind::Give && has(IN, &words[i].text)).find_map(|i| Noun::read(words, i + 1, end).filter(|noun| noun.named && noun.count > Some(1)));
    let Some(noun) = Noun::read(words, from, end).filter(|noun| noun.named || verb.kind != Kind::Any).or_else(among) else {
        // «Diles que paren», «dile a A y a B que…»: the pronoun or the names say who.
        let to = (from..end).rev().find(|&i| has(TO, &words[i].text) && !has(AND, &words[i.saturating_sub(1)].text) && !words[i - 1].comma);
        let direct = (verb.family == Some(Family::End)).then_some(from);
        let named = to.filter(|_| verb.kind == Kind::Give).or(direct).map_or_else(Vec::new, |from| names(&words[from..end]));
        // «Manda un correo a Juan y a Pedro» and «borra a.txt y b.txt» are not about agents.
        let named = if coded(&named) || (verb.family == Some(Family::Message) && written(&named)) { named } else { Vec::new() };
        if verb.pronoun && !verb.several && named.is_empty() { return Some(Asked::One(verb.family)); }
        if verb.several || !named.is_empty() {
            return Some(Asked::Several(Several { family: verb.family, count: Some(named.len()).filter(|n| *n > 1), apart: !named.is_empty(), names: named, ..Default::default() }));
        }
        let mut places = object.or(first);
        // «Una página en HTML y CSS» is one job: without agents only names of folders count.
        if !coded(&places.names) { places.within &= places.names.is_empty(); places.names.clear(); }
        if verb.kind == Kind::Wish || !(places.each || places.within) { return None; }
        let count = places.number.or(Some(places.names.len()).filter(|n| *n > 1 && !places.each));
        return Some(Asked::Several(Several { family: verb.family, count, names: places.names, apart: true, loose: true, ..Default::default() }));
    };
    let several = noun.several || verb.several;
    // «Un agente, en los 3 proyectos hay…»: after a comma it is about something else, unless the places came before it.
    let near = if noun.several { end } else {
        let comma = (noun.after.saturating_sub(1)..end).find(|&i| words[i].comma).map_or(end, |i| i + 1).max(noun.after);
        if words[noun.after..comma].iter().any(|w| [IN, PER, TO, OF, EACH].iter().any(|list| has(list, &w.text)) && !w.comma) { end } else { comma }
    };
    let mut places = Places::read(&words[noun.after..near]).or(Places::read(&words[from..noun.after])).or(first);
    // «… en los 3 proyectos: A, B y C».
    if places.names.is_empty() && end > from && end < words.len() && words[end - 1].colon {
        let stop = (end..words.len()).find(|&i| words[i].stop).map_or(words.len(), |i| i + 1);
        if !(end..stop).any(|i| Verb::at(words, i).is_some() || has("que para con that for with", &words[i].text)) { places.names = names(&words[end..stop]); }
    }
    if !several && !written(&places.names) { places.names.clear(); }
    let (inside, told_apart) = others(&words[from..end], &["para", "en", "que", "de", "con", "for", "in", "to", "with", "of", "a"], several);
    let inside = inside + if several { 0 } else { known_ones(&words[..end], noun.after) };
    // Past the brief of the first one only the same turn of phrase lists another: «uno que revise X y otro que revise Y».
    let leads: Vec<&str> = [words.get(end), words.get(noun.after)].into_iter().flatten().map(|w| w.text.as_str()).collect();
    let (beyond, _) = others(&words[end..], &leads, several);
    let listed = if told_apart { 0 } else { inside } + if several { 0 } else { beyond };
    let said = noun.count.filter(|n| *n > 1);
    let listed = Some(noun.count.unwrap_or(1) + listed).filter(|_| listed > 0);
    let named = Some(places.names.len()).filter(|n| *n > 1);
    let told = matches!(verb.family, Some(Family::Message | Family::End)) && named.is_some();
    let spread = places.each || places.within;
    // «Deja los agentes trabajando» leaves them as they are.
    let left = has("deja leave keep dejar dejes", &words[at].text) && noun.several && noun.known && !noun.fresh && !spread && named.is_none();
    if left { return None; }
    if !(several || spread || told || listed.is_some()) { return Some(Asked::One(verb.family)); }
    let count = match said {
        // «2 agentes por proyecto»: two for each, when it is known how many projects there are.
        Some(n) if places.each => places.number.or(named).map(|places| places * n),
        _ => [said, places.number, named, listed].into_iter().flatten().max(),
    };
    let apart = (spread || named.is_some()) && !(said.is_some() && places.each) && count.is_none_or(|n| places.number.or(named).is_none_or(|places| places == n));
    let told = words[noun.after..].iter().any(|w| has("primero primera primer first uno one", &w.text));
    Some(Asked::Several(Several { family: verb.family, count: count.filter(|n| *n <= MOST), names: places.names, apart, told, ..Default::default() }))
}

/// «¿Y los otros agentes?», «¿y en los otros dos proyectos?»: no verb, the agents alone ask.
fn mention(words: &[Word]) -> Option<Asked> {
    let from = words.iter().position(|w| !has(OPENERS, &w.text))?;
    if words.len() > MENTION_WORDS { return None; }
    let end = scope_end(words, from);
    let several = |count, names, loose| Some(Asked::Several(Several { count, names, loose, ..Default::default() }));
    if has(IN, &words[from].text) {
        let places = Places::read(&words[from..end]);
        return if end == words.len() && (places.each || places.within) { several(places.number, places.names, true) } else { None };
    }
    let noun = Noun::read(words, from, end).filter(|noun| noun.several)?;
    if words[from..noun.after].iter().any(|w| ![PLURAL, PLAIN, AGENT, AGENTS].iter().any(|list| has(list, &w.text)) && number(&w.text).is_none()) { return None; }
    let rest = words.get(noun.after).map_or("", |w| w.text.as_str());
    let alone = rest.is_empty() || [OF, IN, FOR, PER].iter().any(|list| has(list, rest)) || has("tambien ya ahora too also now", rest);
    if !alone { return None; }
    let places = Places::read(&words[noun.after..end]);
    let count = match noun.count {
        Some(n) if places.each => places.number.map(|places| places * n),
        said => said.max(places.number).max(Some(places.names.len()).filter(|n| *n > 1)),
    };
    several(count.filter(|n| *n <= MOST), places.names, false)
}

#[cfg(test)]
#[path = "several_tests.rs"]
mod tests;
