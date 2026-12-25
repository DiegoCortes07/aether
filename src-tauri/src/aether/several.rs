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
    /// Without a number, how many there are at least, once the model spoke of one more.
    known: usize,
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
    /// Some agents, without saying how many.
    pub(super) fn of(family: Option<Family>) -> Self { Self { family, ..Self::default() } }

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

    /// Every target of the call already had its own, where `which` holds for that one.
    fn already(&self, call: &Call, which: impl Fn(usize, &Target, &Target) -> bool) -> bool {
        let targets = targets(call);
        self.one_each() && !self.all && !targets.is_empty() && targets.iter().all(|new| self.attended.iter().enumerate().any(|(i, old)| old.same(new) && which(i, old, new)))
    }

    /// The call is only for targets that already had their own.
    pub(super) fn had(&self, call: &Call) -> bool { self.already(call, |_, _, _| true) }

    /// The same words to the same target.
    pub(super) fn said(&self, call: &Call) -> bool { self.already(call, |_, old, new| old.brief == new.brief) }

    /// The call is for a target that already had its own: the same words again, or any in a later turn.
    pub(super) fn repeats(&self, call: &Call) -> bool { self.already(call, |i, old, new| i < self.before || old.brief == new.brief) }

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

    /// The model's word is enough for what is left: the user did not say how many, or named no agent.
    pub(super) fn is_up_to_the_model(&self) -> bool { self.started() && (self.count.is_none() || self.loose) }

    /// How many calls are known to be left. Without a number, the plural asks for two at least.
    pub(super) fn missing(&self) -> usize {
        if self.all { 0 } else { self.count.unwrap_or(self.known.max(2)).saturating_sub(self.attended.len()) }
    }

    /// The model says that there is one more: «Van dos. ¿Sigo con X?».
    pub(super) fn one_more(&mut self) { if self.started() { self.known = self.attended.len() + 1; } }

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

    /// It was for everybody and the call is for some of them, or for one: the same errand by parts.
    pub(super) fn covers(&self, call: &Call) -> bool {
        self.all && self.family().is_some() && self.family() == Family::of(&call.tool) && parse_scope(call) != Ok(TargetScope::All)
    }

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

/// Whether two launch calls are for the same agent. Its name says it; without one, the same program in the same folder for
/// much the same brief: a launch corrected after a refusal changes some words of it. With `moved` the folder may have
/// been the mistake.
pub(super) fn same_launch(old: &Call, new: &Call, moved: bool) -> bool {
    let (slug, again) = (fold(&old.text("slug")), fold(&new.text("slug")));
    let named = !slug.is_empty() && !again.is_empty();
    let place = |call: &Call| targets(call).into_iter().next().map(|target| target.id).unwrap_or_default();
    let same_place = place(old) == place(new);
    if named && slug == again { return same_place || moved; }
    if !same_place { return moved && !named; }
    let (program, other) = (fold(&old.text("program")), fold(&new.text("program")));
    if !program.is_empty() && !other.is_empty() && program != other { return false; }
    // Another name over the very same brief is no correction of a blocked one: it would be blocked again.
    if named && !moved && ["task", "instruction"].iter().all(|key| old.args.get(key) == new.args.get(key)) { return false; }
    let words = |call: &Call| super::context::work_state::stems(&brief(call));
    let (before, after) = (words(old), words(new));
    let least = before.len().min(after.len());
    least == 0 || before.intersection(&after).count() * 10 >= least * 6
}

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
//
// Several agents are read only where the words leave no doubt. What could be the brief of one agent, a thing of a program
// or an agent to leave alone counts as one, or as none: doing more than the user asked is worse than one question more.

struct Word { start: usize, text: String, raw: String, opens: bool, comma: bool, colon: bool, stop: bool }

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
        words.push(Word { start, text: if quoted || letter { format!("\"{}", fold(core)) } else { fold(core) }, raw: core.to_owned(), opens: raw.starts_with('¿'), comma, colon, stop });
    }
    words
}

fn has(list: &str, word: &str) -> bool { list.split(' ').any(|w| w == word) }

fn any(lists: &[&str], word: &str) -> bool { lists.iter().any(|list| has(list, word)) }

/// The word at `i`, or nothing past the end.
fn at(words: &[Word], i: usize) -> &str { words.get(i).map_or("", |w| w.text.as_str()) }

const AGENT: &str = "agente agent codex claude opencode agy gemini gentle-shell";
const AGENTS: &str = "agentes agents";
/// Agents as well, and things of a program too («sesiones con JWT»): the verb decides.
const MAYBE_AGENT: &str = "mision mission sesion session terminal";
const MAYBE_AGENTS: &str = "misiones missions sesiones sessions terminales terminals";
const PLACE: &str = "proyecto project repo repositorio repository carpeta folder directorio worktree app aplicacion";
const PLACES: &str = "proyectos projects repos repositorios repositories carpetas folders directorios worktrees apps aplicaciones";
/// Where a whole agent works. A program has folders and apps of its own.
const PROJECT: &str = "proyecto project repo repositorio repository";
const PROJECTS: &str = "proyectos projects repos repositorios repositories";

const TO: &str = "a al entre to among between";
const IN: &str = "en in dentro inside into within";
const ON: &str = "sobre on";
const PER: &str = "por per";
const FOR: &str = "para for";
const OF: &str = "de del of";
const AND: &str = "y e and";
const EACH: &str = "cada each every";
const PLURAL: &str = "los las varios varias algunos algunas todos todas otros otras demas resto nuevos nuevas ambos ambas both all several some others rest";
/// Between a verb and its agents these say neither how many nor of what.
const PLAIN: &str = "el la lo the otro otra other another nuevo nueva new mi mis tu tus su sus my your mas more me nos te us solo just";
const ARTICLE: &str = "el la al the";
/// Whose agents or places they are: the ones there already are.
const KNOWN: &str = "el la lo los las al the mi mis tu tus su sus my your ese esa esos esas este esta estos estas this that these those";
/// Several of something: «uno de los botones» is no agent.
const SOME_OF: &str = "los las mis tus sus nuestros nuestras estos estas esos esas aquellos aquellas ellos ellas the these those my your our their them";
const REST: &str = "otros otras demas resto others rest";
const BUT: &str = "menos excepto salvo except";
/// What the name of a target is not made of.
const FILLER: &str = "lo un una uno one an ya hoy ahora now also tambien please porfa porfavor favor mismo misma paralelo parallel respectivamente respectively estos esos these those siguientes following segundo plano background";
/// Said of what is not to be touched, or not yet: «el de la app déjalo», «… que siga», «… todavía no».
const LEFT_ALONE: &str = "no ni nunca not never dejalo dejala dejalos dejalas dejas dejes siga sigan sigue siguen espera esperate todavia aun stay stays";
/// The same of one of them: «…, el segundo lo dejas para mañana».
const SPARED: &str = "dejarlo dejarla dejarlos dejarlas leave keep don't quede queden queda quedan quedarse mantenlo mantenla mantenlos mantenlas manten conserva conservalo conservala respeta respetalo respetala manana despues luego tarde later tomorrow yet still";
const ASKED: &str = "que cual cuales cuanto cuanta cuantos cuantas cuando donde quien quienes como porque hora what which how when where who why whose";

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
    (None, Kind::Wish, "quiero necesito quisiera falta faltan falto faltaron usa want need have get use", "usar uses tener tengas haya hayan"),
    (None, Kind::Any, "haz repite arregla corrige implementa mejora actualiza aplica prueba ejecuta corre do repeat fix improve implement update apply test run",
        "hacer hagas repetir repitas ejecutar ejecutes correr corras arreglar arregles corregir corrijas implementar implementes mejorar mejores actualizar actualices aplicar apliques probar pruebes"),
];

/// These make things of a program as often as agents: «crea sesiones con JWT», «crea dos en la portada».
const MAKES: &str = "crea crear crees genera generar generes create";
const ADDS: &str = "agrega agregar agregues anade anadir anadas suma sumar sumes mete meter metas add";
/// «Corre 3 agentes»: of the verbs for anything, the ones that can start agents.
const RUNS: &str = "haz hacer hagas corre correr corras ejecuta ejecutar ejecutes do run";
/// Nothing but an agent is told to do this: «lanza 3», «mata los otros dos».
const SURE: &str = "lanza lanzar lances relanza relanzar relances despacha despachar despaches launch relaunch dispatch spawn mata matar mates deten detener detengas kill stop";
/// To put agents somewhere, or to put them where a program shows them.
const PUTS: &str = "pon poner pongas mete meter metas coloca colocar coloques deja dejar dejes leave put keep";
/// Where a program shows its agents: «pon los agentes en la barra», «deja 3 agentes por fila».
const ON_SCREEN: &str = "fila filas columna columnas barra menu lista tabla panel pantalla cabecera pie portada color estado orden inicio final vista pestana ventana tarjeta tarjetas selector grupo grupos row rows column columns sidebar bar list table screen header footer home";
/// «Deja 2 agentes en A» puts them there, and «deja los agentes» or «deja el de A» does nothing to them.
const LEAVES: &str = "deja dejar dejes leave keep";
/// Between an order and what it is about: «lanza también 3 agentes», «mata ya los dos».
const MEANWHILE: &str = "tambien ademas ahora ahorita mismo ya also now";
const GOES_ON: &str = "sigue continua seguir sigas continuar continues continue";

const WORKING: &str = "trabajando corriendo working running";
/// What a program keeps or shows is taken away too: «borra las sesiones de la base de datos», «quita los agentes del menú».
const REMOVES: &str = "elimina eliminar elimines borra borrar borres quita quitar quites oculta ocultar ocultes delete remove hide";
const OF_A_PROGRAM: &str = "base bd db database tabla table usuario usuarios user users pantalla pantallas screen menu navegador browser cache redis";

/// Words that can come before an order in its clause.
const OPENERS: &str = "te aun todavia y e and luego despues ahora entonces tambien ademas solo dale ok okay vale bien perfecto listo porfa porfavor favor please then now also just so pues genial bueno claro hoy mejor primero aparte ya igual gracias oye hola but pero yo i we you to por";
const ASKING: &str = "puedes podrias podes pueden podrian quiero quisiera necesito queremos necesitamos debes deberias can could would you let's lets please want need";
const ASKING_THAT: &str = "vamos hay tienes vuelve vuelvas volver quiero necesito quisiera queremos pido gustaria ve want need have like";
const NEVER: &str = "no nunca jamas tampoco sin dont don't never not";

#[derive(Clone, Copy)]
struct Verb {
    /// As it is in `VERBS`, without its pronoun.
    word: &'static str,
    family: Option<Family>,
    kind: Kind,
    /// Only after «puedes», «quiero que»…
    dependent: bool,
    /// Its pronoun says who: «dile», «mátalo», and several with «diles», «mátalos».
    pronoun: bool,
    several: bool,
    /// Its pronoun says what: «hazlo», «actualízalas».
    object: bool,
}

impl Verb {
    /// «Para los agentes».
    const STOP: Self = Self { word: "para", family: Some(Family::End), kind: Kind::Act, dependent: false, pronoun: false, several: false, object: false };

    fn of(word: &str) -> Option<Self> {
        let find = |base: &str| VERBS.iter().find_map(|&(family, kind, order, after)| {
            let listed = |list: &'static str| list.split(' ').find(|verb| *verb == base);
            let (word, dependent) = listed(after).map(|verb| (verb, true)).or_else(|| listed(order).map(|verb| (verb, false)))?;
            Some(Self { word, family, kind, dependent, ..Self::STOP })
        });
        if let Some(verb) = find(word) { return Some(verb); }
        let (verb, pronoun) = ["melos", "selos", "melas", "selas", "melo", "selo", "les", "los", "las", "nos", "me", "le", "lo", "la"].iter()
            .find_map(|end| word.strip_suffix(end).and_then(find).map(|verb| (verb, *end)))?;
        let verb = Self { object: has("lo la los las", pronoun), ..verb };
        match (verb.family, pronoun) {
            // «Dime», «avísame» ask AETHER itself, and «déjalos» leaves them as they are.
            (Some(Family::Message), "me" | "nos" | "melo" | "melos" | "melas") => None,
            (None, "los" | "las" | "lo" | "la") if word.starts_with("deja") => None,
            (Some(Family::Launch | Family::End), "los" | "las") | (Some(Family::Message) | None, "les") => Some(Self { pronoun: true, several: true, ..verb }),
            (Some(Family::Launch | Family::End), "lo" | "la") | (Some(Family::Message), "le") => Some(Self { pronoun: true, ..verb }),
            _ => Some(verb),
        }
    }

    /// Whether «sesiones», «misiones» or «terminales» are agents after it.
    fn is_for_agents(&self) -> bool {
        match self.family { Some(Family::Launch) => !has(MAKES, self.word), family => family.is_some() }
    }

    /// The verb at `i` when the user asks with it: never a past, a description or something not to do.
    fn at(words: &[Word], i: usize) -> Option<Self> {
        let opening = words[..i].iter().all(|w| has(OPENERS, &w.text) && !has(TO, &w.text));
        if words[i].text == "para" {
            // «Para los agentes» stops them; «para los 3 proyectos, …» and «para que» do not.
            let stops = opening && Noun::read(words, i + 1, scope_end(words, i + 1), false).is_some_and(|noun| noun.named);
            return stops.then_some(Self::STOP);
        }
        let (before, next) = (i.checked_sub(1).map(|i| &words[i]), at(words, i + 1));
        // «¿Me lanzas 3 agentes?», «¿cierras el de A?» are polite orders; «¿me avisas?» asks AETHER itself.
        let you = |end: &str| words[i].text.strip_suffix(end).and_then(Self::of).filter(|verb| !verb.dependent && verb.family != Some(Family::Message));
        if before.is_some_and(|w| w.text == "me") && words[..i - 1].iter().all(|w| has(OPENERS, &w.text)) { return you("s").or_else(|| you("es")); }
        if words[i].opens { if let Some(verb) = you("s").or_else(|| you("es")) { return Some(verb); } }
        let verb = Self::of(&words[i].text)?;
        // «Tell me», «ask us»: that is AETHER too.
        if verb.family == Some(Family::Message) && has("me us", next) { return None; }
        let negated = (i.saturating_sub(3)..i).rev().take_while(|&i| !words[i].closes()).any(|i| has(NEVER, &words[i].text));
        let Some(before) = before else { return Some(verb) };
        let earlier = i.checked_sub(2).map_or("", |i| words[i].text.as_str());
        let asked = if verb.dependent {
            // «¿Se pueden lanzar 3 agentes?» only wants to know, and an infinitive in a list describes something.
            opening || before.colon || before.stop || (has(ASKING, &before.text) && earlier != "se") || (has("a que to", &before.text) && has(ASKING_THAT, earlier)) || goes_on(words, i)
        } else {
            // «Aether lanza 3 agentes» is an order at the start and a description anywhere else.
            let called = has("aether radar", &before.text) && words[..i - 1].iter().all(|w| has(OPENERS, &w.text));
            before.closes() || called || has(OPENERS, &before.text) || before.raw.eq_ignore_ascii_case("sí") || (before.text == "si" && (earlier == "ahora" || verb.pronoun)) || leading_place(&words[..i]).is_some()
        };
        (asked && !negated).then_some(verb)
    }
}

/// «¿Puedes lanzar uno en A y cerrar el de B?»: a second order in the same question, and not the end of a brief («… para
/// revisar X y cerrar Y»).
fn goes_on(words: &[Word], i: usize) -> bool {
    let first = |&i: &usize| Verb::of(&words[i].text).is_some_and(|verb| verb.dependent);
    has(AND, &words[i - 1].text) && (0..i - 1).rev().find(first).is_some_and(|first| scope_end(words, first + 1) == i - 1 && Verb::at(words, first).is_some())
}

/// «En los 3 proyectos deja un agente»: the places that come right before the verb.
fn leading_place(words: &[Word]) -> Option<&[Word]> {
    let from = words.iter().position(|w| !has(OPENERS, &w.text) || has(PER, &w.text))?;
    let last = words.last()?;
    (any(&[IN, PER, FOR], &words[from].text) && (last.closes() || any(&[PLACE, PLACES, "uno una one"], &last.text))).then_some(&words[from..])
}

/// «Arreglando el login», «fixing the login»: what an agent is doing.
fn gerund(word: &str) -> bool {
    word.len() > 5 && !has("cuando comando", word) && word.chars().all(char::is_alphabetic) && ["ando", "iendo", "yendo", "ing"].iter().any(|end| word.ends_with(end))
}

/// A verb in the infinitive after «para» or «a»: the brief of the agent starts there.
fn infinitive(word: &str) -> bool {
    if has("cualquier primer tercer ayer lugar taller radar par", word) { return false; }
    let base = ["selos", "selas", "selo", "sela", "los", "las", "les", "nos", "lo", "la", "le", "me", "te", "se"].iter()
        .find_map(|end| word.strip_suffix(end).filter(|base| base.ends_with('r'))).unwrap_or(word);
    has("ver ser dar ir", base) || (base.len() >= 5 && ["ar", "er", "ir"].iter().any(|end| base.ends_with(end)))
}

/// «Avísame», «muéstramelo»: a request to AETHER itself.
fn for_the_user(word: &str) -> bool {
    ["me", "nos", "melo", "mela"].iter().filter_map(|end| word.strip_suffix(end))
        .any(|verb| has("da cuenta ensena muestra trae pasa", verb) || VERBS.iter().any(|(_, _, order, after)| has(order, verb) || has(after, verb)) || backlog::asks_something(verb))
}

const ENGLISH_BRIEF: &str = "review check fix look see test find explore implement improve work do make write build investigate analyze analyse audit verify update add refactor help read run continue finish start keep propose suggest study compare document clean stop commit";

/// Where what the clause says of its agents ends, and their brief or another request starts.
fn scope_end(words: &[Word], from: usize) -> usize {
    for i in from..words.len() {
        let (word, next) = (words[i].text.as_str(), at(words, i + 1));
        let led = i > 0 && !words[i - 1].closes() && any(&[IN, ON, OF, AND, PLAIN, FOR, TO], &words[i - 1].text);
        let ends = match word {
            "que" | "which" | "that" | "who" | "mientras" | "porque" | "pero" | "because" | "while" | "but" | "cuando" | "when" | "si" | "if" | "como" | "segun" | "as" => true,
            "para" | "a" => next == "que" || infinitive(next),
            "to" => has(ENGLISH_BRIEF, next),
            "con" | "with" => has("la el lo los las un una su sus esta este estas estos esa ese instrucciones the this a an his their its these", next),
            _ if has(AND, word) => Verb::of(next).is_some() || backlog::asks_something(next) || for_the_user(next),
            // «…, mata el de B» is another order.
            _ if i > from && words[i - 1].closes() && Verb::of(word).is_some_and(|verb| !verb.dependent && verb.kind != Kind::Any) => true,
            _ => has(BUT, word) || (!led && !has(WORKING, word) && gerund(word)),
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
    /// «Los agentes», «el de la web»: the ones there are.
    known: bool,
    /// «Los otros dos»: the ones left of what they were already asked for.
    rest: bool,
}

impl Noun {
    /// `maybe`: whether «sesiones» and the like are agents here.
    fn read(words: &[Word], from: usize, end: usize, maybe: bool) -> Option<Self> {
        let mut noun = Self::default();
        // Words of something else: «los 3 tests de los agentes» asks for no agent.
        let (mut unknown, mut lost): (Vec<&str>, bool) = (Vec::new(), false);
        for i in from..end {
            let word = words[i].text.as_str();
            let before = if i == from { "" } else { words[i - 1].text.as_str() };
            if has(TO, word) { (noun, unknown, lost) = (Self { known: word == "al", ..Self::default() }, Vec::new(), false); continue; }
            if lost { continue; }
            let many = has(AGENTS, word) || (maybe && has(MAYBE_AGENTS, word));
            // «Inicia sesión» is nobody's agent: a single one needs its article.
            if many || has(AGENT, word) || (maybe && i > from && has(MAYBE_AGENT, word)) {
                // «El proyecto agentes» is a project: what is said of several agents is plural too, but for an English noun.
                let agrees = |w: &&str| w.ends_with('s') || (!word.ends_with("es") && !has(PLACE, w));
                if many && !unknown.iter().all(agrees) { return None; }
                return Some(Self { after: i + 1, named: true, several: noun.several || many, ..noun });
            }
            noun.rest |= has(REST, word) || (noun.known && has("otro otra other", word));
            noun.known |= has(KNOWN, word);
            let singular = has("otro otra another", word).then_some(1);
            if let Some(n) = number(word).or(singular) { lost = !unknown.is_empty(); noun.several |= n > 1; noun.count = Some(n); continue; }
            if any(&[PLURAL, PLAIN, KNOWN], word) { lost = !unknown.is_empty(); noun.several |= has(PLURAL, word); continue; }
            // «Deja corriendo 3 agentes».
            if has(WORKING, word) { continue; }
            if word == "ones" { noun.several = true; continue; }
            // «Los de A y B», «el de A»: only where they are is said.
            if has(OF, word) && unknown.is_empty() && has("los las el la al one ones", before) { return Some(Self { after: i, several: has("los las ones", before), ..noun }); }
            let place = any(&[IN, ON, PER, FOR], word);
            if place && unknown.is_empty() && (noun.several || noun.count.is_some()) { return Some(Self { after: i, ..noun }); }
            lost = place || has(OF, word) || has(AND, word) || !unknown.is_empty();
            unknown.push(word);
        }
        (unknown.is_empty() && (noun.several || noun.count.is_some())).then_some(Self { after: end, ..noun })
    }
}

/// Where the agents go or are, as the clause says it.
#[derive(Default)]
struct Places {
    /// «En cada proyecto», «por repo», «a cada uno».
    each: bool,
    number: Option<usize>,
    /// Several places the work is in: «en los 3 proyectos», «dentro de los proyectos»; never «en la carpeta de proyectos».
    within: bool,
    /// They are projects, where a whole agent works, and not screens, folders or files.
    projects: bool,
    names: Vec<String>,
}

impl Places {
    /// `whose`: «de» says where they are too: «mata el agente de cada proyecto».
    fn read(words: &[Word], whose: bool) -> Self { Self::after(words, whose, false) }

    /// `inside`: the word before them was the «en».
    fn after(words: &[Word], whose: bool, mut inside: bool) -> Self {
        let mut found = Self::default();
        let whole = inside;
        // It stays while only articles and numbers come: what follows is the place itself.
        for i in 0..words.len() {
            let (before, word, next) = (if i == 0 { "" } else { at(words, i - 1) }, at(words, i), at(words, i + 1));
            let led = i == 0 || any(&[IN, ON, PER, TO, FOR], before) || (has(OF, before) && (whose || inside));
            if (has(EACH, word) && led) || (has(PER, word) && has(PLACE, next)) {
                found.each = true;
                found.within |= has(EACH, word) && (inside || i == 0 && whole);
                found.projects |= has(PROJECT, next) || has("uno una one", next);
            }
            // «Los 3 proyectos», «mis 2 mejores repos», «en ambos»; never «en 2 horas» nor «en la entrega 3».
            let kind = if has(PLACES, next) { next } else { at(words, i + 2) };
            let alone = inside && (i == 0 || any(&[IN, PLURAL, "the"], before)) && (next.is_empty() || words[i].closes() || any(&[AND, OF], next));
            // «Uno en A, los otros dos proyectos ya están»: those are not where it goes.
            let lead = (0..i).rev().find(|&i| words[i].closes() || !any(&[PLURAL, KNOWN, REST], at(words, i)));
            let reached = lead.is_none_or(|i| !words[i].closes()) || found.each;
            let number = number(word).filter(|n| *n > 1 && ((has(PLACES, kind) && reached) || alone));
            found.number = found.number.or(number);
            // «The projects folder» is one place.
            let several = has(PROJECTS, word) && !has(PLACE, next);
            found.within |= inside && (number.is_some() || several);
            found.projects |= (inside && several) || (number.is_some() && has(PROJECTS, kind));
            inside = has(IN, word) || (inside && (any(&[PLURAL, PLAIN, KNOWN, EACH], word) || self::number(word).is_some() || (has(OF, word) && has(IN, before))));
        }
        // The list comes after its preposition: «las dependencias en A, B y C», «los agentes de A y B».
        let first = |lists: &[&str]| words.iter().position(|w| any(lists, &w.text));
        let inside = if whole { Some(0) } else { first(&[IN]) };
        found.names = inside.or_else(|| first(&[TO, ON, OF, FOR, PER])).map_or_else(Vec::new, |from| names(&words[from..]));
        found.within |= inside.is_some() && written(&found.names);
        found
    }

    fn or(mut self, other: Self) -> Self {
        self.each |= other.each;
        self.within |= other.within;
        self.projects |= other.projects;
        self.number = self.number.or(other.number);
        if self.names.is_empty() { self.names = other.names; }
        self
    }
}

/// Somebody wrote it as a name: «nube4-bot», «Aether», «api2».
fn proper(name: &str) -> bool { name.contains(|c: char| c.is_uppercase() || c.is_ascii_digit() || "-_\\/".contains(c)) }

/// Written like a folder: «nube4-bot», «api_v2», «C:\web».
fn folder(name: &str) -> bool { name.contains(['-', '_', '\\', '/']) }

fn written(names: &[String]) -> bool { names.iter().any(|name| proper(name)) }

fn coded(names: &[String]) -> bool { !names.is_empty() && names.iter().all(|name| folder(name) && !name.contains(' ') && !inside_one(name)) }

/// A file or a folder of a program, and not where a whole agent goes: «login-form.tsx», «src/lib».
fn inside_one(name: &str) -> bool {
    let whole = name.starts_with(['/', '\\', '~']) || name.get(1..2) == Some(":");
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    (!whole && name.contains(['/', '\\'])) || ((1..=5).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()))
}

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
        let before = parts.last().and_then(|part| part.last()).copied();
        // A name takes nothing after it: «…, olvida los otros», «B lo dejas». After the last one «todos» ends the list.
        if before.is_some() && any(&[PLAIN, PLURAL, EACH], &word.text) {
            if last && any(&[PLURAL, EACH, "solo just"], &word.text) { break; }
            return Vec::new();
        }
        let filler = any(&[FILLER, PLAIN, PLURAL, EACH, IN, ON, PER, FOR, OF, TO, AGENT, AGENTS, MAYBE_AGENT, MAYBE_AGENTS, PLACE, PLACES], &word.text) || number(&word.text).is_some();
        if !filler {
            if before.is_some_and(|before| folder(before) && folder(&word.raw)) { parts.push(Vec::new()); }
            // «A y B déjalo», «A, B ya tiene uno»: something is said of B.
            else if has(LEFT_ALONE, &word.text) || before.is_some_and(|before| proper(before) && !proper(&word.raw)) { return Vec::new(); }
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
/// para B».
fn others(words: &[Word], scope: std::ops::Range<usize>, several: bool) -> (usize, bool) {
    let agent = words[scope.clone()].iter().take(3).any(|w| has(AGENT, &w.text));
    let mut listed = (scope.start + 1..scope.end).filter_map(|i| {
        let word = words[i].text.as_str();
        let more = if has("otro otra another", word) { Some(1) } else { number(word) }?;
        // «… y también otro en B», «… and another one in B».
        let before = i - 1 - usize::from(has("tambien ademas also", at(words, i - 1)));
        let after = i + 1 + usize::from(word == "another" && at(words, i + 1) == "one");
        let (and, next) = (has(AND, at(words, before)), at(words, after));
        let part = has(OF, next) && has(SOME_OF, at(words, after + 1));
        // «Un agente para la portada y una para el perfil»: that one is not an agent.
        let other = agent && has("una otra", word) && !words.get(after + 1).is_some_and(|w| proper(&w.raw));
        let led = has("para en que de con for in to with of a", next) || (more == 1 && has(AGENT, next));
        ((and || words[before].comma) && led && !part && !other).then_some((more, has("uno una one", word), and))
    }).peekable();
    let one = listed.peek().is_some_and(|(_, one, _)| *one);
    let (more, linked) = listed.fold((0, false), |(sum, linked), (more, _, and)| (sum + more, linked || and));
    (more, one && (several || !linked))
}

/// More agents after the brief of the first one, which starts at `end`: «uno que revise X y otro que revise Y», «un agente
/// en A arreglando X y otro en B», «… y uno en B». A brief has its own «otro» («… un menú para la web y otro para la app»), so
/// it has to be the turn of phrase that opened it, or a place of its own where a whole agent goes.
fn beyond(words: &[Word], after: usize, end: usize) -> usize {
    let lead = at(words, end);
    let goes = (after..end).find_map(|i| [IN, TO].into_iter().find(|led| has(led, at(words, i))));
    (end + 1..words.len()).filter(|&i| {
        let other = has("otro otra another", at(words, i));
        if !(other || has("un uno an one", at(words, i))) || !(words[i - 1].comma || has(AND, at(words, i - 1))) { return false; }
        if other && has(AGENT, at(words, i + 1)) { return true; }
        // «Another one in B», «un agente en B».
        let next = i + 1 + usize::from(any(&[AGENT, "one"], at(words, i + 1)));
        let thing = words[end..i].iter().any(|w| has("un una a an", &w.text));
        let same = at(words, next) == lead && (!thing || (infinitive(at(words, next + 1)) && infinitive(at(words, end + 1)) && !words[end + 1..i].iter().any(|w| w.text == lead)));
        // «Un agente arreglando un X y otro haciendo Y», «un agente para arreglar el X y otro que haga Y».
        let brief = match at(words, next) {
            "que" | "that" | "who" => true,
            "para" | "a" => at(words, next + 1) == "que" || infinitive(at(words, next + 1)),
            "to" => has(ENGLISH_BRIEF, at(words, next + 1)),
            word => gerund(word),
        };
        let doing = brief && (!thing || (gerund(lead) && gerund(at(words, next))));
        let name = words[(next + 1).min(words.len())..].iter().find(|w| !any(&[KNOWN, PLACE], &w.text));
        let placed = goes.is_some_and(|goes| has(goes, at(words, next))) && name.is_some_and(|name| folder(&name.raw) || (!thing && proper(&name.raw)));
        (other && (same || doing)) || placed
    }).count()
}

/// Whether the words leave some agent out: «…, el segundo mejor no», «…, que sigue trabajando, déjalo». «Los que no responden»
/// and «porque ya no sirven» only say which ones they are, or why, and «…, y después dime» goes on with something else.
fn spares(words: &[Word]) -> bool {
    let which = |i: usize| has("que porque si pues which that because if", at(words, i)) || (i > 0 && at(words, i) == "ya" && has("que porque", at(words, i - 1)));
    let next = |i: usize| i > 0 && has("despues luego", at(words, i)) && has(AND, at(words, i - 1));
    let state = |i: usize| i > 0 && has("no not sigue siguen", at(words, i)) && which(i - 1);
    (0..words.len()).any(|i| (has(SPARED, at(words, i)) && !next(i)) || (has(LEFT_ALONE, at(words, i)) && !state(i)))
}

/// Whether what the clause says after the agent named after the «de» at `of` is known not to leave it out: the end, another
/// one of the list, another order, what to tell them or why. Never «el de la app, de momento, déjalo».
fn whole_name(words: &[Word], of: usize, verb: Verb) -> bool {
    let Some(mut i) = (of + 1..words.len()).find(|&i| !has(KNOWN, at(words, i))) else { return false };
    if has(PLACE, at(words, i)) && !words[i].closes() && words.get(i + 1).is_some_and(|w| proper(&w.raw)) { i += 1; }
    let comma = words[i].comma;
    // «…, por favor», «… de una vez».
    loop {
        if words[i].colon || words[i].stop { return true; }
        let (next, after) = (at(words, i + 1), at(words, i + 2));
        i += if has("ya ahora hoy tambien porfa porfavor gracias please thanks now too", next) { 1 } else if (next == "por" && after == "favor") || (next == "de" && after == "paso") { 2 } else if next == "de" && after == "una" && at(words, i + 3) == "vez" { 3 } else { break };
    }
    let rest = &words[i + 1..];
    let Some(next) = rest.first().map(|w| w.text.as_str()) else { return true };
    if verb.kind == Kind::Give && any(&["que to if si sobre about", ASKED], next) { return true; }
    let and = usize::from(has(AND, next));
    if and == 1 || comma {
        let from = and + usize::from(has("tambien ademas also a", at(rest, and)) || (and == 1 && has("luego despues then", at(rest, 1))));
        let word = at(rest, from);
        let another = has(ARTICLE, word) && any(&[OF, IN], at(rest, from + 1 + usize::from(has("agente agent one", at(rest, from + 1)))));
        let order = !any(&[LEFT_ALONE, SPARED, "que which that who"], word) && (Verb::of(word).is_some() || backlog::asks_something(word) || for_the_user(word));
        if another || order || (and == 1 && has("ya listo nada", word)) { return true; }
    }
    // «… porque ya acabaron», «…, que ya no sirven»: of both.
    let both = rest.iter().any(|w| has("estan son sirven hacen funcionan responden terminan they are both ambos", &w.text) || ["aron", "ieron", "eron"].iter().any(|end| w.text.ends_with(end)));
    // «… y el de la app para qué es»: that asks about it.
    let asked = has(ASKED, at(rest, 1)) && (rest[1].raw.contains(['é', 'á', 'ó']) || has("es era son fue sirve sirven esta estan is was", at(rest, 2)));
    !spares(rest) && ((has("con with para porque because since", next) && !asked) || (next == "for" && at(rest, 1) != "now") || both)
}

/// «El agente de la web, el de la app y el de datos»: how many more of the ones there are come after the first, whose
/// words end at `after`, or `None` when something else is said of one of them. With commas alone it goes on to something
/// else: «mata el de la web, el de la app ya terminó».
fn known_ones(words: &[Word], after: usize, end: usize, verb: Verb) -> Option<usize> {
    let article = |i: usize| has(ARTICLE, at(words, i));
    let whose = |i: usize| any(&[OF, IN], at(words, i));
    let first = whose(after) && (1..=2).any(|back| after >= back && article(after - back));
    let (mut more, mut linked) = (0, false);
    for i in after + 1..end {
        let of = i + 1 + usize::from(has("agente agent one", at(words, i + 1)));
        // «… y el de B», «… y a la de B».
        let and = has(AND, at(words, i - 1 - usize::from(has(TO, at(words, i - 1)))));
        if !article(i) || !whose(of) || !(and || words[i - 1].comma) { continue; }
        if !first || !whole_name(words, of, verb) { return None; }
        linked |= and;
        more += 1;
    }
    if more > 0 && !linked { return None; }
    Some(more)
}

/// What each verb of the clause asks of agents, with the words that ask it. Empty when it is about something else.
pub(super) fn asks(clause: &str) -> Vec<(String, Asked)> {
    let words = words(clause);
    // An order says more than a wish («necesito 2 agentes: lanza uno en A…»), and both more than a place without agents.
    let (mut found, mut wish, mut loose): (Vec<(usize, Asked)>, _, _) = (Vec::new(), None, None);
    let mut last = 0;
    for i in 0..words.len() {
        // What follows «cosas como:» is an example, and what follows the colon of an order is its brief.
        if i > 0 && words[i - 1].closes() && has("como like ejemplo example", &words[i - 1].text) { break; }
        if !found.is_empty() && words[last..i].iter().any(|w| w.colon) { break; }
        let Some(verb) = Verb::at(&words, i) else { continue };
        let Some(asked) = ask(&words, i, verb) else { continue };
        let start = words[i].start;
        if matches!(&asked, Asked::Several(several) if several.loose) { loose = loose.or(Some((start, asked))); continue; }
        if verb.kind == Kind::Wish { wish = wish.or(Some((start, asked))); continue; }
        if let Some((_, before)) = found.last() {
            // «… y lanza otro», «… y mata el de B»; the same order in other words, or «… y dile que», is not another one.
            let end = scope_end(&words, i + 1);
            let joined = has(AND, &words[i - 1].text) || words[i..end].iter().any(|w| has("otro otra otros otras another other segundo second", &w.text));
            let apart = before.family().zip(asked.family()).is_some_and(|(before, now)| before != now);
            // «Mata el de A y relánzalo» are two, whoever they are.
            let again = (before.family(), asked.family()) == (Some(Family::End), Some(Family::Launch));
            if (verb.pronoun && !again && Noun::read(&words, i + 1, end, true).is_none()) || !(joined || apart) { continue; }
        }
        last = i;
        found.push((start, asked));
    }
    if found.is_empty() { found.extend(wish.or(loose)); }
    if found.is_empty() { return mention(&words).map(|asked| (clause.trim().to_owned(), asked)).into_iter().collect(); }
    let starts: Vec<usize> = found.iter().map(|(start, _)| *start).collect();
    found.into_iter().enumerate().map(|(i, (start, asked))| {
        let (from, to) = (if i == 0 { 0 } else { start }, starts.get(i + 1).copied().unwrap_or(clause.len()));
        let text = clause[from..to].trim().trim_end_matches([',', ';', '.', ':']).trim();
        let text = [" y", " e", " and"].iter().find_map(|end| text.strip_suffix(end)).unwrap_or(text);
        (text.trim_end_matches([',', ' ']).to_owned(), asked)
    }).collect()
}

/// Whether one of the agents is told apart to be spared: «cierra los 2 agentes, el de B mejor no», «deja agentes en los 3
/// proyectos, pero en el de datos no».
fn spares_one(words: &[Word], after: usize, verb: Verb) -> bool {
    const WHICH: &str = "primero segundo tercero ultimo otro otra first second third last other one";
    // «Los que siguen abiertos» only says which ones.
    let from = if at(words, after) == "que" { (after..words.len()).find(|&i| words[i].closes()).map_or(words.len(), |i| i + 1) } else { after };
    let one = |i: usize| has("el la al the ese esa este esta that", at(words, i)) && any(&[OF, IN, WHICH], at(words, i + 1 + usize::from(has(AGENT, at(words, i + 1)))));
    (from..words.len()).any(|i| one(i) && spares(&words[i..])) || (verb.family == Some(Family::End) && from < words.len() && spares(&words[from..]))
}

/// «Pon los agentes en la barra», «agrega 2 agentes por fila»: that is how a program shows them.
fn on_screen(words: &[Word], scope: std::ops::Range<usize>, verb: Verb) -> bool {
    let place = |i: usize| words[i + 1..].iter().find(|w| !any(&[KNOWN, "un una a"], &w.text)).is_some_and(|w| has(ON_SCREEN, &w.text));
    any(&[PUTS, ADDS], verb.word) && scope.end >= words.len() && scope.into_iter().any(|i| any(&[IN, PER, OF, TO, ON], at(words, i)) && place(i))
}

/// Whether the clause says nothing else: «los otros dos, por favor», «las 2 misiones de ayer».
fn no_more(words: &[Word], from: usize) -> bool { words[from..].iter().all(|w| has("porfa porfavor por favor please ya ahora now de ayer anoche antes hoy", &w.text)) }

/// Whether what the clause counts are agents: it names them, or its verb is said of nothing else. Nothing in «pon 2 en la
/// barra», «crea uno para la web y otro para la app» or «reinicia las misiones del juego» says so.
fn of_agents(words: &[Word], scope: std::ops::Range<usize>, verb: Verb, noun: &Noun, counted: bool) -> bool {
    const STATE: &str = "activas abiertas viejas antiguas anteriores previas actuales restantes inactivas colgadas ya ahora porfa porfavor por favor active open old idle now please";
    let (end, last, ending) = (scope.end, at(words, noun.after.wrapping_sub(1)), verb.family == Some(Family::End));
    let maybe = noun.named && any(&[MAYBE_AGENT, MAYBE_AGENTS], last);
    let named = words[scope.clone()].iter().any(|w| any(&[AGENT, AGENTS], &w.text));
    if named || verb.family == Some(Family::Message) || (has(SURE, verb.word) && (counted || !maybe)) { return true; }
    // «Mata todas las sesiones», «cierra las terminales anteriores», and not «detén las misiones del juego».
    let which = at(words, end) == "que" && words[scope].iter().any(|w| has("todas todos all", &w.text));
    let whole = end >= words.len() || any(&[AND, BUT, "porque because"], at(words, end)) || which;
    let open = whole && (has(SURE, verb.word) || has("terminales terminals", last)) && words[noun.after..end].iter().all(|w| has(STATE, &w.text));
    // «Reanuda las 3 sesiones», «faltan los otros dos».
    let left = noun.rest && (verb.kind == Kind::Wish || has(GOES_ON, verb.word) || verb.family == Some(Family::Launch));
    (ending && maybe && open) || (counted && no_more(words, noun.after) && (left || (maybe && !has(REMOVES, verb.word))))
}

/// What agents are sent to do: «quiero que 3 agentes revisen los repos». «Haz que 2 agentes puedan trabajar a la vez» is a
/// job in the program that has them.
const SENT_TO: &str = "revisen prueben testeen arreglen corrijan implementen mejoren investiguen busquen analicen propongan estudien documenten";

/// Past «también», «ahora mismo» or «de una vez», when something else follows.
fn after_adverbs(words: &[Word], from: usize) -> usize {
    let mut i = from;
    loop {
        i += if has(MEANWHILE, at(words, i)) { 1 } else if (at(words, i), at(words, i + 1), at(words, i + 2)) == ("de", "una", "vez") { 3 } else { break };
    }
    if i < words.len() { i } else { from }
}

fn ask(words: &[Word], i: usize, verb: Verb) -> Option<Asked> {
    if at(words, i + 1) == "que" && (verb.kind == Kind::Wish || has("haz hagas hacer", verb.word)) && has(AGENTS, at(words, i + 3)) && has(SENT_TO, at(words, i + 4)) {
        if let Some(count) = number(at(words, i + 2)).filter(|n| *n > 1) { return Some(Asked::Several(Several { count: Some(count), ..Default::default() })); }
    }
    // «Sigue con los otros», «pon a trabajar 3 agentes».
    let next = after_adverbs(words, i + 1);
    let working = at(words, next) == "a" && has("trabajar correr", at(words, next + 1));
    let from = next + if working { 2 } else { usize::from(has(GOES_ON, verb.word) && has("con with", at(words, next))) };
    let end = scope_end(words, from.min(words.len()));
    let there = matches!(verb.family, Some(Family::Message | Family::End));
    let first = leading_place(&words[..i]).map(|words| Places::read(words, there)).unwrap_or_default();
    let object = Places::read(&words[from.min(end)..end], there);
    let given = |lead: &'static str, i: &usize| verb.kind == Kind::Give && verb.family.is_none() && has(lead, &words[*i].text);
    let noun = Noun::read(words, from, end, verb.is_for_agents())
        .filter(|noun| verb.kind != Kind::Any || (noun.named && noun.count > Some(1) && has(RUNS, verb.word)))
        .filter(|noun| {
            let maybe = has(REMOVES, verb.word) || (verb.family == Some(Family::End) && has(MAYBE_AGENTS, at(words, noun.after.wrapping_sub(1))));
            let whose = |i: usize| words[i + 1..].iter().find(|w| !any(&[KNOWN, PLURAL], &w.text)).is_some_and(|w| has(OF_A_PROGRAM, &w.text));
            !maybe || noun.count.is_some() || !(noun.after..end).any(|i| has(OF, &words[i].text) && whose(i))
        })
        // «Reparte las tareas en 3 agentes»: what is split says nothing of them.
        .or_else(|| (from..end).filter(|i| given(IN, i)).find_map(|i| Noun::read(words, i + 1, end, false).filter(|noun| noun.named && noun.count > Some(1))))
        .or_else(|| (from..end).filter(|i| given(TO, i)).find_map(|i| Noun::read(words, i + 1, end, true).filter(|noun| noun.named)));
    let Some(noun) = noun else { return unnamed(words, i, from..end, verb, object.or(first)) };
    let several = noun.several || verb.several;
    // «Un agente, en los 3 proyectos hay…»: after a comma it is about something else, unless the places came before it.
    let near = if noun.several { end } else {
        let comma = (noun.after.saturating_sub(1)..end).find(|&i| words[i].comma).map_or(end, |i| i + 1).max(noun.after);
        if words[noun.after..comma].iter().any(|w| any(&[IN, PER, TO, OF, EACH], &w.text) && !w.comma) { end } else { comma }
    };
    let mut places = Places::read(&words[noun.after..near], there).or(Places::read(&words[from..noun.after], there)).or(first);
    // «… en los 3 proyectos: A, B y C».
    if places.names.is_empty() && end > from && end < words.len() && words[end - 1].colon {
        let stop = (end..words.len()).find(|&i| words[i].stop).map_or(words.len(), |i| i + 1);
        if !(end..stop).any(|i| Verb::at(words, i).is_some() || has("que para con that for with", &words[i].text)) { places.names = names(&words[end..stop]); }
    }
    let known = if several { Some(0) } else { known_ones(words, noun.after, end, verb) };
    // For «un agente en A y B» only names written like names are two places.
    if !several && (known.is_none() || !places.names.iter().all(|name| proper(name))) { places.names.clear(); }
    let named = Some(places.names.len()).filter(|n| *n > 1);
    // «Un agente en mis proyectos» is one: only a number, «cada» or their names give each place its own.
    let spread = places.each || (places.within && (several || places.number.is_some() || named.is_some()));
    if several && spares_one(words, noun.after, verb) { return Some(Asked::One(verb.family)); }
    // «Deja los agentes trabajando», «deja el de A»: they stay as they are.
    if has(LEAVES, verb.word) && noun.known && !spread { return None; }
    let (inside, told_apart) = others(words, from..end, several);
    let more = known.unwrap_or(0) + if several { 0 } else { beyond(words, noun.after, end) };
    let listed = Some(noun.count.unwrap_or(1) + more + if told_apart { 0 } else { inside }).filter(|_| more > 0 || (inside > 0 && !told_apart));
    if !(several || spread || (there && named.is_some()) || listed.is_some()) { return Some(Asked::One(verb.family)); }
    if on_screen(words, noun.after..end, verb) { return None; }
    // «Agrega agentes al juego», «crea agentes de voz»: a thing of the program, unless they say how many or where.
    let vague = noun.named && noun.count.is_none() && !(noun.rest || spread || named.is_some() || words[from..noun.after].iter().any(|w| has("mas more", &w.text)));
    let made = has(MAKES, verb.word) && has(OF, at(words, noun.after)) && !has(AGENT, at(words, noun.after + 1));
    if vague && (made || has(ADDS, verb.word)) { return Some(Asked::One(verb.family)); }
    let counted = noun.count > Some(1) || noun.rest || listed.is_some();
    let sure = places.projects || written(&places.names) || of_agents(words, from..end, verb, &noun, counted);
    // «Quiero los 3»: what the chat was about, whatever that is.
    let loose = !sure && noun.known && noun.count > Some(1) && no_more(words, noun.after);
    if !(sure || loose) { return None; }
    let count = match noun.count.filter(|n| *n > 1) {
        // «2 agentes por proyecto»: two for each, when it is known how many projects there are.
        Some(n) if places.each => places.number.or(named).map(|places| places * n),
        Some(n) => Some(n).max(listed),
        None => places.number.filter(|_| several || spread).max(named).max(listed),
    };
    let twice = noun.count > Some(1) && places.each;
    let apart = (spread || named.is_some()) && !twice && count.is_none_or(|n| places.number.or(named).is_none_or(|places| places == n));
    let told = words[noun.after..].iter().any(|w| has("primero primera primer first uno one", &w.text));
    Some(Asked::Several(Several { family: verb.family, count: count.filter(|n| *n <= MOST), names: places.names, apart, told, loose, ..Default::default() }))
}

/// An order that names no agent: «diles que paren», «dile a A y a B que…», «hazlo en los 3 proyectos».
fn unnamed(words: &[Word], i: usize, scope: std::ops::Range<usize>, verb: Verb, mut places: Places) -> Option<Asked> {
    let (from, end) = (scope.start, scope.end);
    let to = scope.rev().find(|&i| has(TO, &words[i].text) && !has(AND, &words[i.saturating_sub(1)].text) && !words[i - 1].comma);
    let direct = (verb.family == Some(Family::End)).then_some(from);
    let named = to.filter(|_| verb.kind == Kind::Give).or(direct).map_or_else(Vec::new, |from| names(&words[from.min(end)..end]));
    // «Manda un correo a Juan y a Pedro» and «borra a.txt y b.txt» are not about agents.
    let named = if coded(&named) || (verb.family == Some(Family::Message) && written(&named)) { named } else { Vec::new() };
    if verb.pronoun && !verb.several && named.is_empty() { return Some(Asked::One(verb.family)); }
    // «Ábrelas al salir», «créalos»: of what, only the chat says, and only when they say nothing else.
    let theirs = verb.several && (verb.family != Some(Family::Launch) || any(&[SURE, "reanuda reanudar reanudes retoma retomar retomes"], verb.word));
    if verb.several && !theirs && named.is_empty() {
        let alone = (0..words.len()).all(|at| at == i || any(&[OPENERS, "si yes"], self::at(words, at)));
        return alone.then(|| Asked::Several(Several { loose: true, ..Several::of(verb.family) }));
    }
    if theirs || !named.is_empty() {
        return Some(Asked::Several(Several { family: verb.family, count: Some(named.len()).filter(|n| *n > 1), apart: !named.is_empty(), names: named, ..Default::default() }));
    }
    // One job for each project: «actualiza las dependencias en los 3 proyectos». «Una página en HTML y CSS», «en todas las
    // pantallas» and «en mis proyectos» are one job; «hazlo en ambos» is about places the chat already named.
    let said = verb.object || has("lo it this that esto eso igual", at(words, i + 1)) || has("repite repetir repitas repeat", verb.word);
    // «Haz lo mismo con los otros 2», «sigue con los demás proyectos».
    let with = [i + 1, end].into_iter().find(|&at| (said || has(GOES_ON, verb.word)) && has("con with", self::at(words, at)));
    let mut scope = from..end;
    if let Some(with) = with { scope = with + 1..scope_end(words, with + 1); places = Places::after(&words[scope.clone()], false, true); }
    if !coded(&places.names) { places.names.clear(); }
    let rest = places.within && places.projects && words[scope].iter().any(|w| has(REST, &w.text));
    let counted = places.number.is_some() && places.within;
    // «Un resumen por cada proyecto» is one job, and «en cada proyecto» one for each.
    let several = (places.projects && ((places.each && places.within) || counted)) || (counted && said) || (places.names.len() > 1 && places.within) || rest;
    if verb.kind == Kind::Wish || !several { return None; }
    let count = places.number.or(Some(places.names.len()).filter(|n| *n > 1 && !places.each));
    Some(Asked::Several(Several { family: verb.family, count, names: places.names, apart: true, loose: true, ..Default::default() }))
}

/// «¿Y los otros agentes?», «¿y en los otros dos proyectos?»: no verb, the agents alone ask.
fn mention(words: &[Word]) -> Option<Asked> {
    // «Sí, los otros dos».
    let yes = usize::from(words.first().is_some_and(|w| w.closes() && has("si yes", &w.text)));
    let from = (yes..words.len()).find(|&i| !has(OPENERS, &words[i].text))?;
    let several = |count, names, loose| Some(Asked::Several(Several { count, names, loose, ..Default::default() }));
    if let Some(count) = listed_alone(words, from) { return several(count, Vec::new(), false); }
    if words.len() > MENTION_WORDS { return None; }
    let end = scope_end(words, from);
    if has(IN, &words[from].text) {
        let places = Places::read(&words[from..end], false);
        return if end == words.len() && (places.each || places.within) { several(places.number, places.names, true) } else { None };
    }
    let noun = Noun::read(words, from, end, false).or_else(|| Noun::read(words, from, end, true).filter(|noun| noun.rest)).filter(|noun| noun.several)?;
    if words[from..noun.after].iter().any(|w| !any(&[PLURAL, PLAIN, KNOWN, AGENT, AGENTS, MAYBE_AGENTS], &w.text) && number(&w.text).is_none()) { return None; }
    let rest = at(words, noun.after);
    let left = rest == "que" && has("falta faltan quedan", at(words, noun.after + 1));
    if !(left || rest.is_empty() || any(&[OF, IN, ON, FOR, PER, "tambien ya ahora too also now"], rest)) { return None; }
    let places = Places::read(&words[noun.after..end], true);
    let count = match noun.count {
        Some(n) if places.each => places.number.map(|places| places * n),
        said => said.max(places.number).max(Some(places.names.len()).filter(|n| *n > 1)),
    };
    // «Los 3»: of what, the chat says.
    several(count.filter(|n| *n <= MOST), places.names, !(noun.named || noun.rest || left))
}

/// «Un agente en A y otro en B», «un agente por proyecto», when the request says no more: how many, if it is known.
fn listed_alone(words: &[Word], from: usize) -> Option<Option<usize>> {
    let mut i = from + usize::from(number(at(words, from)) == Some(1));
    if !has(AGENT, at(words, i)) { return None; }
    // What comes next is the end, or what they are for.
    let over = |i: usize| i >= words.len() || has("con with para for que that a", at(words, i));
    let project = i + 2 + usize::from(has(EACH, at(words, i + 2)));
    if any(&[IN, PER, FOR], at(words, i + 1)) && has(PROJECT, at(words, project)) { return over(project + 1).then_some(None); }
    for count in 1.. {
        i += 1;
        // The place or the job of this one: «en A», «para el login», and «B» once the list has begun.
        let bare = count > 1 && words.get(i).is_some_and(|w| folder(&w.raw));
        if !bare && !any(&[IN, FOR], at(words, i)) { return None; }
        if !bare { i = (i + 1..words.len()).find(|&i| !any(&[KNOWN, PLURAL, PLACE], at(words, i)))?; }
        let both = has("los las", at(words, i + 1)) && number(at(words, i + 2)).is_some() || has("ambos both", at(words, i + 1));
        if over(i + 1) || (words[i].closes() && both) { return (count > 1).then_some(Some(count)); }
        let and = has(AND, at(words, i + 1));
        if !and && !words[i].comma { return None; }
        i += usize::from(and);
        if has("otro otra another", at(words, i + 1)) { i += 1 + usize::from(has(AGENT, at(words, i + 2))); }
    }
    None
}

/// «Mata todos los agentes y dime cuánto cupo queda»: the order for agents in `before` ends there, and `rest` is for AETHER
/// itself. What follows a colon is the message for the agent: «dile: haz commit y dime cuando acabes».
pub(super) fn is_over(before: &str, rest: &str) -> bool {
    let list = words(before);
    let Some((_, asked)) = asks(before).pop().filter(|(_, asked)| !list.iter().any(|w| w.colon) && !matches!(asked, Asked::Several(several) if several.loose)) else { return false };
    let first = words(rest).into_iter().find(|w| !has(OPENERS, &w.text)).map(|w| w.text).unwrap_or_default();
    // «Pregúntale cómo va y qué falta» is all for the agent; what ends one has no brief.
    for_the_user(&first) || asked.family() == Some(Family::End)
}

/// «Haz commit y mata todos los agentes»: `before` asks nothing of agents, and `rest` starts with an order for them.
pub(super) fn begins_order(before: &str, rest: &str) -> bool {
    let (first, list) = (words(before), words(rest));
    let start = list.iter().position(|w| !has(OPENERS, &w.text)).unwrap_or(0);
    // After «que» or a colon it is what somebody is told to do, or what a program does.
    asks(before).is_empty() && !first.iter().any(|w| w.colon || w.text == "que") && Verb::at(&list[start..], 0).is_some_and(|verb| !verb.pronoun && ask(&list[start..], 0, verb).is_some())
}

/// What the «y» of a polite question adds to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Added {
    /// More of what it already asks: «¿puedes lanzar uno en A y otro en B?».
    More,
    /// Another order: «… y cerrar el de B?».
    Order,
    /// Something to answer: «… y el de B ya terminó?».
    Question,
}

/// What `rest` is after the polite order `before`. It is a question of its own unless its words can be nothing else.
pub(super) fn added(before: &str, rest: &str) -> Added {
    let list = words(rest);
    // «… y ya», «… y nada más».
    if list.iter().all(|w| has("ya listo nada mas punto eso es todo", &w.text)) { return Added::More; }
    let from = (0..list.len()).find(|&i| !has(OPENERS, at(&list, i))).map(|i| i + if at(&list, i) == "de" && at(&list, i + 1) == "paso" { 2 } else { 0 });
    let Some(first) = from.and_then(|i| list.get(i)) else { return Added::Question };
    // «… y ponerme al día?»: that is for AETHER itself.
    if for_the_user(&first.text) { return Added::Question; }
    let rest = &rest[first.start..];
    let counted = matches!(asks(&format!("{before} y {rest}")).first(), Some((_, Asked::Several(_))));
    let orders = asks(before);
    // What closes an agent has no brief to go on with: every verb after it is another order.
    let last = orders.last().and_then(|(_, asked)| asked.family());
    let ends = last == Some(Family::End);
    let orders = !orders.is_empty();
    let (first, rest) = (&words(before)[..], &words(rest)[..]);
    // «… y cerrar el de B es seguro?»: it asks about it.
    let whether = |i: usize| has("es son seria sera hay conviene vale sirve is are", at(rest, i)) || ["está", "están"].contains(&rest[i].raw.to_lowercase().as_str());
    if (1..rest.len()).take_while(|&i| !has("que si para como that if as", at(rest, i))).any(whether) { return Added::Question; }
    let launched = orders && last.is_none_or(|family| family == Family::Launch);
    if stays(rest) || (launched && is_its_errand(rest)) { return Added::More; }
    let Some(verb) = Verb::at(rest, 0) else {
        return if same_kind(first, rest, counted || !orders) { Added::More } else { Added::Question };
    };
    let end = scope_end(rest, 1);
    // Two jobs in the code are for one agent: «¿puedes arreglar el login y agregar sesiones?».
    let job = verb.kind == Kind::Any || has("agregar anadir poner meter colocar sumar", verb.word);
    if job && verb.dependent && !orders { return Added::More; }
    // The brief of the first one may go on: «… para revisar X y cerrar Y?».
    let brief = (2..first.len()).any(|i| {
        let (earlier, lead, word) = (at(first, i - 2), at(first, i - 1), at(first, i));
        let task = lead == "de" && has("tarea encargo mision objetivo plan idea fin", earlier);
        (infinitive(word) && (task || (has("para a", lead) && !has(ASKING_THAT, earlier)))) || (lead == "to" && has(ENGLISH_BRIEF, word))
    });
    let project = orders && has(MAKES, verb.word) && rest[1..end].iter().take(2).any(|w| has(PROJECT, &w.text));
    if !brief && (project || ends || ask(rest, 0, verb).is_some()) { Added::Order } else { Added::Question }
}

/// Where the words for one there is end: «el de B», «el agente de B», «el otro», «los otros dos».
fn known_one(words: &[Word], from: usize) -> Option<usize> {
    const THAT_ONE: &str = "nuevo nueva nuevos nuevas viejo vieja viejos viejas ultimo ultima primero primera segundo segunda tercero tercera actual anterior new old last latest first second";
    if !any(&[ARTICLE, "los las"], at(words, from)) { return None; }
    if any(&[REST, "otro otra other", THAT_ONE], at(words, from + 1)) {
        return Some(from + 2 + usize::from(any(&[AGENT, AGENTS, "one ones"], at(words, from + 2)) || number(at(words, from + 2)).is_some()));
    }
    if at(words, from + 1) == "mas" && has("reciente recientes nuevo nuevos viejo viejos antiguo antiguos", at(words, from + 2)) { return Some(from + 3); }
    let of = from + 1 + usize::from(any(&[AGENT, AGENTS, "one ones"], at(words, from + 1)));
    if !any(&[OF, IN], at(words, of)) { return None; }
    let name = (of + 1..words.len()).find(|&i| !has(KNOWN, at(words, i)))?;
    Some(name + 1 + usize::from(has(PLACE, at(words, name)) && words.get(name + 1).is_some_and(|w| proper(&w.raw))))
}

/// «El de B que siga», «el de B déjalo», «dejar el otro como está», «no tocar el de B»: nothing to do and nothing to answer.
/// Anything else said of it may be a question: «¿… y el de B sigue vivo?», «¿… y conviene que siga el de B?».
fn stays(rest: &[Word]) -> bool {
    const STATE: &str = "trabajando corriendo abierto abierta vivo viva tranquilo tranquila quieto quieta working running open alone alive";
    let quiet = |i: usize| i >= rest.len() || any(&[STATE, "como asi ahi igual as"], at(rest, i));
    if let Some(i) = known_one(rest, 0) {
        let that = i + 1 + usize::from(at(rest, i + 1) == "se");
        return match at(rest, i) {
            "que" => has("siga sigan quede queden", at(rest, that)) && quiet(that + 1),
            "no" => i + 1 == rest.len(),
            word => has("dejalo dejala dejalos dejalas dejarlo dejarla dejarlos dejarlas", word) && quiet(i + 1),
        };
    }
    // «Deja que el de B siga», «que el de B siga», «let the one in B finish».
    if has("deja dejar dejas let que", at(rest, 0)) {
        let one = known_one(rest, 1 + usize::from(at(rest, 1) == "que"));
        if let Some(i) = one.filter(|&i| has("siga sigan termine terminen acabe acaben trabaje trabajen corra corran quede queden finish run work continue keep", at(rest, i))) { return i + 1 >= rest.len() || quiet(i + 1); }
    }
    let no = usize::from(has("no not", at(rest, 0)));
    let done = no == 0 && has("dejar deja dejas conservar conserva conservas mantener manten mantienes respetar respeta respetas leave keep", at(rest, 0));
    let touch = no == 1 && (infinitive(at(rest, 1)) || has("touch close stop kill", at(rest, 1)));
    // «Mantener abierto el de B», «no tocar a el de B», «dejar solo el que está trabajando».
    let of = no + 1 + usize::from(has(STATE, at(rest, no + 1)) || has("solo only just", at(rest, no + 1)) || (has(TO, at(rest, no + 1)) && at(rest, no + 1) != "al"));
    (done || touch) && (known_one(rest, of).is_some_and(quiet) || (has(ARTICLE, at(rest, of)) && at(rest, of + 1) == "que"))
}

/// «… y decirle que revise los tests», «… y ponerlo a revisar», «… and tell it to review»: for the agent just ordered,
/// unless it says who else: «… y decirle al de B que…».
fn is_its_errand(rest: &[Word]) -> bool {
    let first = usize::from(has("le les", at(rest, 0)));
    let word = at(rest, first);
    // «Le dices que…», «le pides…», and not «le alcanza el cupo».
    let gives = |verb: &str| Verb::of(verb).is_some_and(|verb| verb.kind == Kind::Give);
    let to_it = if first == 1 { has("dices digas das pasas", word) || word.strip_suffix('s').is_some_and(gives) }
        else if has("tell ask give have let", word) { has("it them", at(rest, 1)) }
        else { ["le", "les", "lo", "los", "la", "las"].iter().any(|end| word.strip_suffix(end).is_some_and(|verb| infinitive(verb) && (end.starts_with("le") || has("poner dejar", verb)))) };
    to_it && !rest.iter().any(|w| w.text == "al") && !(at(rest, first + 1) == "a" && !infinitive(at(rest, first + 2)))
}

/// Whether `rest` is one more of what the words before the «y» already had: «otro en B», «el de B», «en B», «el buscador».
/// `more`: the reader counts it with the agents of the order, or the order is about something else.
fn same_kind(before: &[Word], rest: &[Word], more: bool) -> bool {
    let word = |i: usize| at(rest, i);
    // The clause ends there, or it only says what that one is for.
    let done = |i: usize, leads: &str| i >= rest.len() || ((any(&[AND, FOR, "con with"], word(i)) || has(leads, word(i))) && (!has(ASKED, word(i + 1)) || (has(FOR, word(i)) && word(i + 1) == "que")));
    let name = |i: usize| rest.get(i).is_some_and(|w| w.text.len() > 1 || proper(&w.raw)) && !any(&[ASKED, LEFT_ALONE], word(i)) && Verb::of(word(i)).is_none();
    let skip = |from: usize| (from..rest.len()).find(|&i| !any(&[KNOWN, PLURAL], word(i)) && number(word(i)).is_none()).unwrap_or(rest.len());
    // «El menú y el buscador»: the same turn of phrase on both sides.
    let article = |w: &Word| any(&[KNOWN, "un una"], &w.text);
    let parallel = [2, 4].iter().any(|&back| before.len() >= back && article(&before[before.len() - back]) && (back == 2 || has(OF, &before[before.len() - 2].text)));
    if has("otro otra another", word(0)) || number(word(0)).is_some() {
        let i = 1 + usize::from(any(&[AGENT, AGENTS, MAYBE_AGENT, MAYBE_AGENTS, "one"], word(1)));
        // «Otro en B», «otro en B para los tests», and not «¿… y otro en B serviría de algo?».
        let after = if has(IN, word(i)) { skip(i + 1) + 1 } else { i };
        if has(OF, word(i)) && has(SOME_OF, word(i + 1)) { return false; }
        let after = after + usize::from(after > i && has(PLACE, word(after - 1)) && rest.get(after).is_some_and(|w| proper(&w.raw)));
        if done(after, "que that who a to de of") || ["ando", "iendo", "ing"].iter().any(|end| word(after).ends_with(end)) { return more; }
    }
    if any(&[IN, FOR, TO, OF, "con with"], word(0)) {
        let i = skip(1);
        let place = has(PLACE, word(i)) && rest.get(i + 1).is_some_and(|w| proper(&w.raw));
        return name(i) && done(i + 1 + usize::from(place), "");
    }
    if rest.first().is_some_and(article) {
        let whose = 1 + usize::from(has("agente agent one", word(1)));
        if any(&[OF, IN], word(whose)) { let i = skip(whose + 1); return more && name(i) && done(i + 1, ""); }
        let i = 1 + usize::from(has("otro otra other", word(1)) && has(PLACE, word(2)));
        return parallel && !any(&[REST, "otro otra other"], word(i)) && name(i) && (rest.len() == i + 1 || (rest.len() == i + 3 && has(OF, word(i + 1)) && name(i + 2)));
    }
    // A name alone: written like one, or the last of a list («en web, móvil y datos»).
    let listed = before.len() > 1 && before[before.len() - 2].comma && rest.len() == 1;
    name(0) && ((proper(&rest[0].raw) && done(1, "")) || listed)
}

#[cfg(test)]
#[path = "several_tests.rs"]
mod tests;
