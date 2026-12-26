//! What a list of pending steps may hold.
//!
//! The model lists what it leaves for later (`propose_tasks`, the «tasks» of the envelope) and the user reads it as the
//! plan of their request. Asked for one agent it wrote «Lanzar el agente» and «Avisar cuando termine» next to the very
//! call that launched it (2026-12-26): the first was already waiting for its answer, nobody has to do the second, and both
//! stayed on screen as work to do. Here those steps are told from what is really left.
//!
//! Only what is plain is dropped. A step with anything else in it stays: a line too many costs less than work that nobody
//! remembers.
use super::context::work_state::{fold, stems};
use super::{several, Call, LAUNCH_TOOLS};

/// What only joins a step to the one before it: «2. Luego lanzar…».
const OPENERS: &str = "paso step y e and luego despues ahora primero finalmente entonces then next now first finally";
const FUNCTION: &str = "a al ante de del el la los las lo un una unos unas su sus tu tus mi mis te se le les nos que cuando mientras hasta si ya en con para por como sobre y e o u antes despues luego the an of about to for when until while after before then back it its is are has have on in with your my you and or este esta esten estan ha han haya hayan";
/// Before a noun they say nothing by themselves: «hacer seguimiento», «quedar a la espera».
const LIGHT: &str = "hacer haz dar da realizar quedar mantener permanecer do keep stay";
/// After one of these comes another thing to do: «esperar la respuesta y crear la rama».
const JOINS: &str = "y e o u luego despues entonces para antes mientras and or then to before while so";
/// What comes after one of these is always for later.
const LATER: &str = "luego despues entonces then";

const WAIT: &str = "esperar espera espero esperando aguardar aguarda aguardo wait await waiting awaiting";
/// The user's part: the answer to a card, or a choice of the launch screen.
const ANSWER: &str = "confirmar confirma confirmacion aprobar aprueba aprobacion autorizar autoriza autorizacion elegir elige eleccion seleccionar selecciona seleccion escoger escoge confirm confirmation approve approval authorize authorise authorization choose select pick";
/// AETHER asks by itself before every action that needs it.
const ASK: &str = "pedir pide pido solicitar solicita solicito obtener recibir request get obtain ask receive";
const CONSENT: &str = "confirmacion autorizacion permiso aprobacion visto confirmation authorization permission approval";
const REPORT: &str = "avisar avisa aviso avisare notificar notifica notificare informar informa informare informado reportar reporta comunicar comunica notify inform tell report";
const WATCH: &str = "vigilar vigila supervisar supervisa supervision monitorear monitorea monitorizar monitoriza monitoreo seguir sigue seguimiento watch monitor supervise track follow";

const ENDING: &str = "cuando when terminar termine terminen termina terminan termino terminado acabar acabe acabado finalizar finalice finalizado concluir concluya completar complete completado entregar entregue entregado done finish finishes finished fin final end listo lista ready";
const NEWS: &str = "resultado resultados result results avance avances progreso progress";
const AGENT: &str = "agente agent mision mission claude codex opencode agy gemini gentle antigravity";
const AGENTS: &str = "agentes agents misiones missions";
const PROGRAMS: &str = "claude codex opencode agy gemini gentle antigravity";
/// Of the wait, the launch and its end; next to one of the verbs above they name no other work.
const ABOUT: &str = "usuario usuarios user chat aqui encargo tarea tareas task tasks trabajo trabaje work lanzar lanzo lanzado lanzamiento iniciar inicio arrancar arranque despachar enviar envio launch start ejecucion curso run tarjeta card pantalla screen modelo model esfuerzo effort perfil profile motor engine respuesta answer reply bueno ok plan estado status";
/// The step is about one more than the call: «lanzar el segundo agente».
const ANOTHER: &str = "otro otra otros otras another other others segundo segunda second tercer tercero tercera third siguiente next proximo proxima demas resto rest ultimo ultima last";

/// What a tool does as a step says it.
struct Act {
    tools: &'static str,
    verbs: &'static str,
    /// What it is done to.
    things: &'static str,
    /// What may go with both and names nothing: «un agente nuevo en su worktree».
    plain: &'static str,
    /// The verbs after which the agent may come later, as the one who gets something: «encargar el menú a Claude».
    gives: &'static str,
}

const LAUNCH_PLAIN: &str = "nuevo nueva new worktree worktrees rama branch aislado aislada propio propia separado separada isolated own tarea task trabajo trabajar trabajando work working corriendo running encargo code shell cli terminal sesion modelo model esfuerzo effort elegido elegidos";
const TELLS: &str = "enviar envia envio mandar manda escribir escribe decir dile pedir pide avisar avisa comunicar comunica preguntar pregunta responder responde send tell ask message write reply";
const BRANCHES: &str = "rama ramas branch branches cambio cambios change changes commit commits worktree worktrees trabajo work todo todos todas all";

static ACTS: [Act; 7] = [
    Act {
        tools: "start_agent dispatch_mission resume_agent",
        verbs: "lanzar lanza lanzamiento relanzar iniciar inicia inicio arrancar arranca arranque despachar despacha despacho levantar levanta abrir abre crear crea creacion dejar deja poner pon enviar envia envio mandar manda encargar encarga asignar asigna delegar delega reanudar reanuda launch start spawn dispatch open create send assign delegate resume",
        things: AGENT, plain: LAUNCH_PLAIN, gives: "encargar encarga asignar asigna delegar delega assign delegate",
    },
    Act {
        tools: "message_agent ask_mission_agent",
        verbs: TELLS, things: "mensaje message agente agent mision mission claude codex opencode agy gemini gentle antigravity", plain: "nuevo nueva new tarea task encargo", gives: TELLS,
    },
    Act {
        tools: "stop_agent",
        verbs: "detener deten parar cerrar cierra matar mata terminar termina frenar frena stop close kill end",
        things: "agente agent mision mission sesion session terminal claude codex opencode agy gemini gentle antigravity", plain: "tarea task trabajo work", gives: "",
    },
    Act { tools: "create_project", verbs: "crear crea creacion preparar prepara create set", things: "proyecto project carpeta folder repositorio repo", plain: "nuevo nueva new local git", gives: "" },
    Act { tools: "add_root", verbs: "agregar agrega anadir anade registrar registra autorizar autoriza permitir permite add register allow", things: "carpeta folder raiz root ruta path", plain: "nuevo nueva new trabajo work", gives: "" },
    Act {
        tools: "worktrees_integrate_apply integrate_agent_projects schedule_worktree_integration",
        verbs: "integrar integra integracion fusionar fusiona mergear mergea merge integrate", things: BRANCHES, plain: "agente agentes agent agents mision misiones mission missions main", gives: "",
    },
    Act { tools: "publish_branches push_initial", verbs: "publicar publica subir sube push publish", things: BRANCHES, plain: "agente agentes agent agents mision misiones mission missions github remoto remote origin", gives: "" },
];
/// Verbs of work in a repository that no act above says.
const WORKS: &str = "actualizar revisar corregir arreglar documentar limpiar agregar anadir borrar eliminar quitar generar escribir leer buscar medir comparar probar instalar configurar desplegar preparar";
/// An order in English looks like any other word: only these count, and only after «and».
const ENGLISH: &str = "update review fix document write add remove delete clean run test build check verify merge integrate publish push launch start create open close wait notify report watch commit deploy";
const ARTICLES: &str = "el la los las lo un una unos unas su sus tu tus mi mis este esta estos estas cada todo toda todos todas";
const COUNTS: &str = "dos tres cuatro cinco seis siete ocho varios varias two three four five several";
/// A step that runs something is for a command, and a command is for no other.
const RUNS: &str = "correr corre ejecutar ejecuta probar prueba pasar pasa lanzar lanza compilar compila validar valida verificar verifica comprobar comprueba run launch test build compile validate verify check";

fn has(list: &str, word: &str) -> bool { list.split(' ').any(|w| w == word) }

/// Lowercase words, without accents or signs.
fn words(text: &str) -> Vec<String> {
    fold(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn is_number(word: &str) -> bool { word.chars().all(|c| c.is_ascii_digit()) }

/// The words of a step, without its number nor what joins it to the one before.
fn opened(step: &str) -> Vec<String> { words(step).into_iter().skip_while(|w| has(OPENERS, w) || is_number(w)).collect() }

/// «Avisarte» is «avisar», and «esperarlo», «esperar».
fn bare(word: &str) -> &str {
    ["selo", "sela", "telo", "tela", "los", "las", "les", "nos", "lo", "la", "le", "te", "me", "se"].iter()
        .find_map(|end| word.strip_suffix(end).filter(|base| base.len() > 3 && base.ends_with('r'))).unwrap_or(word)
}

fn is_infinitive(word: &str) -> bool {
    let word = bare(word);
    word.len() > 3 && ["ar", "er", "ir"].iter().any(|end| word.ends_with(end))
}

/// Whether two words are one in another form: «chat» and «chats», or «mejorar», «mejora» and «mejorando».
fn same(a: &str, b: &str) -> bool {
    const ENDS: &str = "r n s a e es as an en ar er ir ndo ando endo ing ed ige egir ija ge ja";
    // Some verbs change their vowel or their spelling: «probar» and «prueba», «publicar» and «publique».
    let plain = |word: &str| bare(word).replace("qu", "c").replace("gue", "ge").replace('z', "c").replace("ue", "o").replace("ie", "e");
    let (a, b) = (plain(a), plain(b));
    let shared: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(c, _)| c.len_utf8()).sum();
    let ends = |word: &str| word.len() == shared || has(ENDS, &word[shared..]);
    a == b || (shared > 2 && ends(&a) && ends(&b))
}

/// A word that ends or answers something, and is no work of its own.
fn idle(word: &str) -> bool {
    let word = bare(word);
    [WAIT, ANSWER, ASK, CONSENT, REPORT, WATCH, ENDING, NEWS].iter().any(|list| has(list, word))
}

fn known(word: &str) -> bool { has(FUNCTION, word) || idle(word) || [ABOUT, AGENT, AGENTS].iter().any(|list| has(list, bare(word))) }

/// Whether a step is nobody's work: to wait, the user's own answer to a card or a choice of the launch screen, to tell how
/// something ended, or to watch over an agent, which AETHER already does.
pub(super) fn is_no_work(step: &str) -> bool {
    let words = opened(step);
    let next = |from: usize| (from..words.len()).find(|&i| !has(FUNCTION, &words[i])).unwrap_or(words.len());
    // «Te aviso», «hacer seguimiento», «quedar a la espera»: the word that says what it is comes after those.
    let first = next(0);
    let from = if words.get(first).is_some_and(|w| has(LIGHT, bare(w))) { next(first + 1) } else { first };
    let Some((verb, rest)) = words[from..].split_first() else { return false };
    let head = bare(verb);
    let says = |list: &str| rest.iter().any(|w| has(list, bare(w)));
    let nothing_else = rest.iter().all(|w| known(w));
    if has(WAIT, head) {
        // Whatever is waited for, unless something else comes with it.
        let text = step.trim_start_matches(|c: char| !c.is_alphabetic()).trim_end_matches(|c: char| !c.is_alphanumeric());
        return nothing_else || !(text.contains([',', ';', ':', '.', '\n', '→', '—', '–', '(', '/', '+']) || says(JOINS));
    }
    if !nothing_else { return false; }
    // «Avisar al agente…» and «informar del resultado a Codex» are messages to send, and how several agents are doing is
    // something to look at.
    let agent_from = |from: usize| rest[from..].iter().find(|w| !has(FUNCTION, w)).is_some_and(|w| has(AGENT, w) || has(AGENTS, w));
    let to_an_agent = (0..rest.len()).any(|i| (has("a al to", &rest[i]) || (i == 0 && rest[i] == "the")) && agent_from(i + 1));
    let to_the_user = rest.iter().all(|w| has(FUNCTION, w) || has("usuario user", w)) || ((head != verb.as_str() || says("usuario user")) && !says(AGENTS));
    (has(ANSWER, head) && !says(ENDING) && !says(NEWS))
        || (has(ASK, head) && says(CONSENT))
        || (has(REPORT, head) && !to_an_agent && (to_the_user || says(ENDING) || (says(NEWS) && !says(AGENTS))))
        || (has(WATCH, head) && !has("con with", rest.first().map_or("", String::as_str))
            && (says(AGENT) || says(AGENTS) || says(NEWS) || says("ejecucion encargo trabajo work")))
}

/// Whether the words of a step are enough to tell whether it is a call of `tool`.
fn is_act(tool: &str) -> bool { ACTS.iter().any(|act| has(act.tools, tool)) }

/// Whether a step says an act: its verb and, right after it, what it is done to. «Crear un commit con los cambios del agente»
/// launches nobody.
fn says(act: &Act, step: &[String]) -> bool {
    let Some((verb, rest)) = step.split_first() else { return false };
    if !has(act.verbs, bare(verb)) { return false; }
    let mut named = rest.iter().filter(|w| !has(FUNCTION, w) && !is_number(w)).peekable();
    named.peek().is_none()
        || named.find(|w| !has(act.plain, w)).is_some_and(|w| has(act.things, w))
        || (has(act.gives, bare(verb)) && rest.windows(2).any(|pair| has("a al to", &pair[0]) && has(act.things, &pair[1])))
}

/// «Lanzar los 3 agentes»: as many calls as agents, and none of them is the step.
fn launches_several(step: &[String]) -> bool {
    let Some((verb, rest)) = step.split_first() else { return false };
    let nameless = |w: &str| [FUNCTION, ANOTHER, COUNTS, LAUNCH_PLAIN].iter().any(|list| has(list, w)) || is_number(w);
    has(ACTS[0].verbs, bare(verb)) && rest.iter().find(|w| !nameless(w)).is_some_and(|w| has(AGENTS, w))
}

/// Where each word of a text begins and ends.
fn spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, c) in text.char_indices().filter(|(_, c)| c.is_alphanumeric()) {
        let after = at + c.len_utf8();
        match spans.last_mut() {
            Some(last) if last.1 == at => last.1 = after,
            _ => spans.push((at, after)),
        }
    }
    spans
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// A step that goes on after one of the acts above, with each of its orders on its own: «Lanzar los 3 agentes» and «Integrar sus
/// ramas». What an agent is asked to do stays with it, unless the step says that it comes later. In doubt it is one step.
pub(super) fn orders_of(step: &str) -> Vec<String> {
    let spans = spans(step);
    let words: Vec<String> = spans.iter().map(|&(from, to)| fold(&step[from..to])).collect();
    let mut from = words.iter().position(|w| !has(OPENERS, w) && !is_number(w)).unwrap_or(words.len());
    let act = ACTS.iter().find(|act| says(act, &words[from..])).or_else(|| launches_several(&words[from..]).then_some(&ACTS[0]));
    let Some(act) = act else { return vec![step.to_owned()] };
    let (mut orders, mut begun, mut own) = (Vec::new(), 0, false);
    for i in from + 1..words.len() {
        let (word, more) = (bare(&words[i]), i + 1 < words.len());
        let english = more && has(ENGLISH, word);
        if !is_infinitive(word) && !english { continue; }
        // What joins it to the order before: «, y luego».
        let joint = (from + 1..i).rev().take_while(|&at| has("y e and", &words[at]) || has(LATER, &words[at])).last().unwrap_or(i);
        if joint == i && !step[spans[i - 1].1..spans[i].0].contains([',', ';', '.']) { own = true; continue; }
        let later = words[joint..i].iter().any(|w| has(LATER, w));
        let known = ACTS.iter().any(|act| has(act.verbs, word)) || [RUNS, WORKS, WAIT, REPORT, WATCH, LIGHT].iter().any(|list| has(list, word));
        let clear = english || known || (more && has(ARTICLES, &words[i + 1]));
        if (own && !later) || joint < from + 2 || !clear || has(act.verbs, word) { continue; }
        orders.push(step[begun..spans[joint - 1].1].to_owned());
        (begun, from, own) = (spans[i].0, i, false);
    }
    orders.push(step[begun..].to_owned());
    orders.iter_mut().skip(1).for_each(|order| *order = capitalized(order));
    orders
}

/// A step without the «y avisar cuando termine» at its end.
fn before_its_notice(step: &[String]) -> &[String] {
    let notice = (1..step.len()).find(|&i| has("y e and", &step[i]) && is_no_work(&step[i + 1..].join(" ")));
    &step[..notice.unwrap_or(step.len())]
}

/// Whether a second order comes after the first: «lanzar el agente y revisar lo que hizo». What follows «para mejorar» is the
/// agent's own, unless the step says that it is for later.
fn goes_on(step: &[String]) -> bool {
    let own = (1..step.len()).find(|&i| has("para a to", &step[i - 1]) && is_infinitive(&step[i])).unwrap_or(step.len());
    let another = |i: usize| (is_infinitive(&step[i]) && (has("y e and", &step[i - 1]) || !has(FUNCTION, &step[i - 1]))) || (step[i - 1] == "and" && has(ENGLISH, &step[i]));
    (1..own).any(another) || (1..step.len().saturating_sub(1)).any(|i| has(LATER, &step[i]))
}

/// Whether a step asks for something else than the calls made with it: a second order, or other agents.
pub(super) fn asks_more(step: &str) -> bool {
    let step = opened(step);
    goes_on(before_its_notice(&step)) || step.iter().any(|w| has(ANOTHER, w))
}

/// The words of the first sentence of what an agent is asked for, up to what it must leave alone. The rest of it is context,
/// limits and what others do.
fn order(text: &str) -> Vec<String> {
    let text = text.trim_start_matches(|c: char| !c.is_alphabetic());
    let ends = |at: usize, sign: char| matches!(sign, '\n' | ';') || (matches!(sign, '.' | '!' | '?') && text[at + 1..].starts_with(char::is_whitespace));
    let end = text.char_indices().find(|&(at, sign)| ends(at, sign)).map_or(text.len(), |(at, _)| at);
    words(&text[..end]).into_iter().take_while(|w| !has("no sin ni excepto salvo not without except", w)).filter(|w| !has(FUNCTION, w)).collect()
}

/// What a call asks an agent for, in each of the places where it may say it.
fn orders(call: &Call) -> Vec<Vec<String>> {
    let objective = |field: &str| call.args.get(field).and_then(|v| v["objective"].as_str()).unwrap_or_default().to_owned();
    [call.text("slug"), call.text("task"), call.text("text"), call.text("question"), objective("handoff"), objective("instruction")]
        .iter().map(|text| order(text)).filter(|order| !order.is_empty()).collect()
}

/// Whether an order says all of `details`, one after the other. A verb goes with what comes right after it: «mejorar el
/// buscador» is not in «mejora el menú y prueba el buscador».
fn tells(order: &[String], details: &[&str], verb: bool) -> bool {
    let (together, rest) = details.split_at(if verb { details.len().min(2) } else { 0 });
    (0..=order.len()).any(|at| {
        let mut said = order[at..].iter();
        together.iter().all(|detail| said.next().is_some_and(|word| same(word, detail))) && rest.iter().all(|detail| said.any(|word| same(word, detail)))
    })
}

/// The names a call gives to what it acts on. The number in a folder's name is not the one of a task.
fn places(call: &Call) -> Vec<String> {
    const NAMES: [&str; 11] = ["folder", "repo", "path", "name", "project", "target", "targets", "mission", "branches", "only", "folders"];
    let texts = |key: &str| -> Vec<String> {
        match call.args.get(key) {
            Some(serde_json::Value::Array(items)) => items.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect(),
            Some(value) => value.as_str().map(str::to_owned).into_iter().collect(),
            None => Vec::new(),
        }
    };
    NAMES.iter().flat_map(|key| texts(key).into_iter().flat_map(move |name| if *key == "path" { words(&name) } else { words(&several::place(&name)) }))
        .filter(|w| !is_number(w)).collect()
}

/// Whether a step is `call` itself: the same act, with nothing in it that the call does not say.
pub(super) fn is_the_call(step: &str, call: &Call) -> bool {
    let Some(act) = ACTS.iter().find(|act| has(act.tools, &call.tool)) else { return false };
    let opened = opened(step);
    let mut step = before_its_notice(&opened);
    // «Crear y lanzar el agente» is a single act.
    while step.len() > 2 && has(act.verbs, bare(&step[0])) && has("y and", &step[1]) && has(act.verbs, bare(&step[2])) { step = &step[2..]; }
    let Some(first) = step.first() else { return false };
    if goes_on(step) || step.iter().any(|w| has(ANOTHER, w)) { return false; }
    // Of a launch the noun may be enough: «Agente en app-web», «El menú de app-web».
    let (launch, acts) = (LAUNCH_TOOLS.contains(&call.tool.as_str()), says(act, step));
    if !acts && !(launch && (has(FUNCTION, first) || has(act.things, first))) { return false; }
    let (orders, places) = (orders(call), places(call));
    let is_place = |w: &str| places.iter().any(|place| place == w);
    // Another program is another call. A launch that names none takes the usual one, so there the step is taken at its word.
    let program = fold(&call.text("program"));
    if step.iter().any(|w| has(PROGRAMS, w) && !(program.contains(w.as_str()) || is_place(w) || (launch && program.is_empty()))) { return false; }
    // «Integrar las 3 ramas» only counts the ones of the call, when it names them.
    let sizes: Vec<String> = call.args.as_object().into_iter().flatten().filter_map(|(_, v)| v.as_array()).map(|items| items.len().to_string()).collect();
    let counts = |w: &str| is_number(w) && orders.is_empty() && (sizes.is_empty() || sizes.iter().any(|size| size == w));
    let details: Vec<usize> = (usize::from(acts)..step.len()).filter(|&i| {
        let w = step[i].as_str();
        !(has(FUNCTION, w) || has(act.things, w) || has(act.plain, w) || is_place(w) || counts(w))
    }).collect();
    let Some(&at) = details.first() else { return acts || step.iter().any(|w| has(act.things, w)) };
    let verb = is_infinitive(&step[at]) || (at > 0 && has("que to", &step[at - 1]));
    let details: Vec<&str> = details.iter().map(|&i| step[i].as_str()).collect();
    orders.iter().any(|order| tells(order, &details, verb))
}

/// Whether a step says the act of `call`, in whatever words it says the rest. Another program is another call.
pub(super) fn is_same_act(step: &str, call: &Call) -> bool {
    let Some(act) = ACTS.iter().find(|act| has(act.tools, &call.tool)) else { return false };
    let (opened, program) = (opened(step), fold(&call.text("program")));
    let step = before_its_notice(&opened);
    says(act, step) && !goes_on(step) && (program.is_empty() || !step.iter().any(|w| has(PROGRAMS, w) && !program.contains(w.as_str())))
}

pub(super) fn runs_something(step: &str) -> bool { opened(step).first().is_some_and(|w| has(RUNS, bare(w))) }

/// Whether a step names the file that a call writes: «Actualizar el README» and `docs/README.md`.
pub(super) fn names_its_file(step: &str, call: &Call) -> bool {
    let path = call.text("path");
    let name = words(path.rsplit(['/', '\\']).next().and_then(|file| file.split('.').next()).unwrap_or_default());
    let step = opened(step);
    name.iter().any(|w| w.len() > 2) && name.iter().all(|w| step.contains(w))
}

/// Whether `call` can be what a step of the model's list asks for. An act of the ones above has to be the one the step says. Any
/// other call goes with the next step, unless that one says one of those acts, or runs something and the call does not.
/// `beside`: the list was written next to the call and leaves it out, so only a step that names its file is that call.
pub(super) fn may_be(step: &str, call: &Call, beside: bool) -> bool {
    if is_act(&call.tool) { return is_the_call(step, call); }
    if ACTS.iter().any(|act| says(act, &opened(step))) { return false; }
    if beside { names_its_file(step, call) } else { runs_something(step) == (call.tool == "run_command") }
}

/// Whether a step goes with the launch of an agent: the brief, the worktree and the screen that the call makes by itself, or
/// the very work that it gives.
pub(super) fn is_part_of(step: &str, call: &Call) -> bool {
    if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return false; }
    let words = opened(step);
    let Some((head, rest)) = words.split_first() else { return false };
    let places = places(call);
    let work: Vec<&str> = words.iter().map(String::as_str).filter(|w| !has(FUNCTION, w) && !places.iter().any(|place| place == w)).collect();
    if work.len() > 1 && orders(call).iter().any(|order| tells(order, &work, true)) { return true; }
    let head = bare(head);
    let made = |w: &String| has("encargo handoff brief instrucciones instructions", w) || (call.tool == "dispatch_mission" && has("worktree rama branch", w));
    // What a brief holds.
    let within = |w: &String| has("objetivo objetivos goal goals contexto context alcance scope criterios criteria restricciones constraints", w);
    let screen = |w: &String| has("pantalla screen selector", w);
    let part = (has("preparar prepara redactar redacta escribir escribe definir define armar arma configurar configura crear crea prepare write define set create", head) && rest.iter().any(made))
        || (has("abrir abre mostrar muestra open show", head) && rest.iter().any(screen));
    part && rest.iter().all(|w| known(w) || made(w) || within(w) || screen(w) || has(LAUNCH_PLAIN, w))
}

/// A passage needs this many words of its own before a brief can tell that it holds it: a few in common prove nothing.
const PASSAGE_STEMS: usize = 8;

/// Everything a call says, without the folders and models it names.
fn said(call: &Call) -> String {
    fn walk(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::String(text) => { out.push(' '); out.push_str(text); }
            serde_json::Value::Array(items) => for item in items { walk(item, out); },
            serde_json::Value::Object(fields) => for field in fields.values() { walk(field, out); },
            _ => {}
        }
    }
    let mut out = String::new();
    for (key, value) in call.args.as_object().into_iter().flatten() {
        if !has("folder repo path target targets model profile", key) { walk(value, &mut out); }
    }
    out
}

/// Whether the brief of a launched agent already says most of a long passage of the request: that work is the agent's now.
pub(super) fn is_given_to(passage: &str, call: &Call) -> bool {
    if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return false; }
    let (asked, given) = (stems(passage), stems(&said(call)));
    asked.len() >= PASSAGE_STEMS && asked.intersection(&given).count() * 10 >= asked.len() * 6
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(tool: &str, args: serde_json::Value) -> Call { Call { tool: tool.into(), args } }

    fn launch(task: &str) -> Call { call("start_agent", json!({"program": "claude", "folder": "C:/repos/app-web", "task": task})) }

    #[test]
    fn waiting_answering_a_card_reporting_and_watching_are_no_steps() {
        for step in [
            "Esperar a que el agente termine", "Esperar", "1. Esperar tu confirmación", "2. Esperar a que compile", "En espera de tu aprobación", "Esperar a que el agente termine y avisarte", "Espera a que acabe el build", "Quedar a la espera del agente",
            "Esperar tu confirmación para lanzar el agente", "Wait for the agent to finish", "Awaiting your approval",
            "Confirmar el lanzamiento", "Confirmar el lanzamiento en la tarjeta", "Confirmar que el agente se lanzó", "Aprobar el plan", "Autorizar el inicio del agente",
            "Elegir agente, modelo y esfuerzo", "Seleccionar el modelo", "Pedir confirmación al usuario", "Obtener tu aprobación",
            "Avisarte cuando termine", "Avisarte cuando esté listo", "Avisarte cuando el agente entregue", "Te aviso cuando haya terminado", "Te avisaré cuando termine", "Avisar al usuario", "Mantenerte informado del avance", "Avisar al usuario cuando el agente termine",
            "Luego informar del resultado", "Informar al usuario del estado del agente", "Reportar avances", "Notify the user when done",
            "Seguir el avance del agente", "Vigilar la misión", "Supervisar el progreso y avisar al terminar", "Hacer seguimiento del agente", "Dar seguimiento a los agentes",
        ] {
            assert!(is_no_work(step), "{step}");
        }
    }

    #[test]
    fn a_step_with_any_work_in_it_stays() {
        for step in [
            "", "Actualizar el README", "Revisar el resultado cuando termine", "Mostrar los resultados de la búsqueda",
            "Esperar tu respuesta y crear la rama de pruebas", "Esperar a que compile; corregir los errores", "Esperar a que termine el agente para integrar su rama",
            "Esperar al agente mientras actualizo el README", "Esperar el build → publicar la rama", "Esperar el build (y corregir lo que falle)",
            "Confirmar que las pruebas pasan", "Confirmar el resultado", "Elegir el modelo de datos", "Elegir la librería de fechas", "Autorizar la carpeta D:/web", "Aprobar el PR 12",
            "Pedir el estado al agente", "Pedir aprobación del PR a otra persona",
            "Avisar al agente de pruebas que pare", "Avisar al agente cuando termine", "Informar del resultado a Codex", "Informar cuando termine a los agentes", "Notificar por correo cuando termine", "Informar el resultado de las pruebas", "Informar del avance de los agentes",
            "Vigilar el CI", "Seguir con la tarea", "Seguir el trabajo de diseño", "Monitorear los registros de producción", "Hacer commit", "Lanzar el agente", "Lanzar el segundo agente",
        ] {
            assert!(!is_no_work(step), "{step}");
        }
    }

    #[test]
    fn two_words_are_the_same_only_in_another_form_of_one() {
        for (a, b) in [("mejorar", "mejora"), ("mejore", "mejora"), ("mejorando", "mejorar"), ("chat", "chats"), ("botones", "boton"), ("interfaces", "interfaz"), ("probar", "prueba"), ("corregir", "corrige"), ("publique", "publicar"), ("analice", "analizar"), ("improving", "improve")] {
            assert!(same(a, b) && same(b, a), "{a} {b}");
        }
        for (a, b) in [("interfaz", "internet"), ("buscador", "buscar"), ("fecha", "ficha"), ("pago", "paga"), ("caso", "casa"), ("login", "logs"), ("menu", "mensaje"), ("1", "10")] {
            assert!(!same(a, b) && !same(b, a), "{a} {b}");
        }
    }

    #[test]
    fn a_step_that_is_the_call_being_made_is_known_by_its_act_and_by_what_it_names() {
        let call_made = launch("Mejora el aspecto visual del chat y muestra el progreso del turno. No toques el buscador.");
        for step in [
            "Lanzar el agente", "1. Lanzar el agente", "Crear un agente nuevo en su worktree", "Lanzamiento del agente", "Iniciar Claude", "Lanzar Claude Code en app-web", "Crear y lanzar el agente", "Launch the agent",
            "Lanzar un agente Claude para mejorar el aspecto visual del chat", "Lanzar un agente que mejore el aspecto del chat", "Encargar el aspecto visual del chat a Claude",
            "Lanzar el agente con el modelo y el esfuerzo elegidos", "Lanzar el agente y avisar cuando termine", "Dejar un agente trabajando en app-web", "Agente en app-web", "El chat de app-web",
        ] {
            assert!(is_the_call(step, &call_made), "{step}");
        }
        for step in [
            "Lanzar otro agente", "Lanzar el segundo agente", "Lanzar un agente Codex", "Lanzar un agente para las pruebas del buscador", "Lanzar un agente para el buscador", "Lanzar un agente para mostrar el chat", "Lanzar un agente en app-movil",
            "Lanzar los agentes", "Crear el proyecto", "Mejorar el aspecto visual del chat", "Revisar el agente", "Lanzar la campaña", "La documentación del chat",
            // More than the launch, or something of what the agent left.
            "Lanzar el agente y revisar su resultado", "Lanzar el agente y luego integrar su rama", "Lanzar el agente, esperar a que termine e integrar su rama", "Crear un commit con los cambios del agente", "Abrir la terminal", "Crear la rama de pruebas", "Enviar el informe al agente",
        ] {
            assert!(!is_the_call(step, &call_made), "{step}");
        }
        // Much in common is not the same work, and only an order that says it all, in its first sentence, tells.
        let menu = launch("Mejora el menú de la tienda móvil y prueba el buscador; deja el carrito como está");
        for step in ["Lanzar un agente para mejorar el buscador de la tienda móvil", "Lanzar un agente para mejorar el buscador", "Lanzar un agente para el carrito"] {
            assert!(!is_the_call(step, &menu), "{step}");
        }
        assert!(is_the_call("Lanzar un agente para mejorar el menú de la tienda", &menu) && is_the_call("Lanzar un agente para el menú", &menu));
        let mission = call("dispatch_mission", json!({"program": "codex", "repo": "C:/repos/app-web", "slug": "menu", "task": "Lee el handoff", "handoff": {"objective": "Corrige el menú lateral"}}));
        assert!(is_the_call("Lanzar la misión para corregir el menú lateral", &mission) && is_the_call("Lanzar a Codex con el menú", &mission) && !is_the_call("Lanzar la misión para corregir el menú superior", &mission));
        // The number of a task tells one from the next, and the one in a folder's name is not it.
        let first = call("start_agent", json!({"program": "claude", "folder": "C:/tmp/3", "task": "paso 1"}));
        assert!(is_the_call("crea un agente Claude para paso 1", &first) && !is_the_call("crea un agente Claude para paso 3", &first));
        assert!(!is_the_call("Lanzar el agente", &call("git_status", json!({}))));
    }

    #[test]
    fn the_other_acts_are_known_the_same_way() {
        let project = call("create_project", json!({"name": "tienda"}));
        assert!(is_the_call("Crear el proyecto tienda", &project) && !is_the_call("Crear el proyecto blog", &project) && !is_the_call("Crear la base de datos", &project));
        assert!(!is_the_call("Crear el proyecto tienda y escribir su README", &project));
        let root = call("add_root", json!({"path": "D:/web"}));
        assert!(is_the_call("Autorizar la carpeta D:/web", &root) && !is_the_call("Autorizar la carpeta D:/datos", &root));
        // A terminal's id names no program: the message for Codex may be the one still to send.
        let message = call("message_agent", json!({"target": "t-1", "text": "Pausa la migración de datos"}));
        assert!(is_the_call("Avisar al agente sobre la migración de datos", &message) && !is_the_call("Avisar a Codex sobre la migración de datos", &message));
        assert!(!is_the_call("Escribir la guía de la migración para el agente", &message));
        let merge = call("worktrees_integrate_apply", json!({"folder": "C:/repos/tienda", "only": ["aether/menu", "aether/login", "aether/pagos"]}));
        for step in ["Integrar las 3 ramas", "Integrar las ramas menu, login y pagos en main", "Integrar los cambios de los agentes"] { assert!(is_the_call(step, &merge), "{step}"); }
        for step in ["Integrar las 4 ramas", "Integrar la pasarela de pagos nueva", "Integrar las ramas y actualizar el CHANGELOG", "Publicar las 3 ramas"] { assert!(!is_the_call(step, &merge), "{step}"); }
        let publish = call("publish_branches", json!({"folder": "C:/repos/tienda", "branches": ["menu"]}));
        assert!(is_the_call("Publicar la rama menu en GitHub", &publish) && !is_the_call("Subir la versión del paquete", &publish) && !is_the_call("Publicar la rama login", &publish));
    }

    /// The model leaves out of its list what it is calling, so the first step is not that call's just for being the first.
    #[test]
    fn a_call_goes_only_with_a_step_that_can_be_it() {
        let act = |tool: &str| call(tool, json!({}));
        for (step, tool, may) in [
            ("Escribir el README", "create_project", false), ("Escribir el README", "start_agent", false), ("Escribir el README", "edit_file", true), ("Escribir el README", "run_command", false),
            ("Correr las pruebas", "run_command", true), ("Lanzar las pruebas", "run_command", true), ("Correr las pruebas", "edit_file", false),
            ("Lanzar el agente", "edit_file", false), ("Lanzar el agente", "run_command", false), ("Publicar la rama", "edit_file", false), ("Subir la versión del paquete", "edit_file", true),
        ] {
            assert_eq!(may_be(step, &act(tool), false), may, "{step} with {tool}");
        }
        // Beside the list, only the file tells that a step is the call.
        for (step, path, may) in [("Actualizar el README", "docs/README.md", true), ("Actualizar el README", "src/lib.rs", false), ("Corregir el menú", "src/a.rs", false), ("Correr las pruebas", "", false)] {
            let tool = if path.is_empty() { "run_command" } else { "edit_file" };
            assert_eq!(may_be(step, &call(tool, json!({"folder": "C:/repos/app-web", "path": path})), true), may, "{step} with {path}");
        }
        // The same act in other words is enough only when nothing else can be it, which is for the plan to tell.
        let search = launch("Arregla la búsqueda de productos");
        assert!(is_same_act("Lanzar un agente para el buscador", &search) && !is_the_call("Lanzar un agente para el buscador", &search));
        for step in ["Lanzar un agente Codex para el buscador", "Lanzar un agente y corregir el menú", "Crear la rama de pruebas", "Publicar la rama"] { assert!(!is_same_act(step, &search), "{step}"); }
    }

    #[test]
    fn what_a_launch_prepares_and_the_work_it_gives_go_with_it() {
        let mission = call("dispatch_mission", json!({"repo": "C:/repos/app-web", "slug": "chat", "task": "Mejora el chat y sus avisos. Otro agente lleva el menú."}));
        for step in ["Preparar el encargo del agente", "Definir el encargo con objetivo, contexto y alcance", "Redactar el handoff", "Crear el worktree y la rama", "Abrir la pantalla de selección", "Mejorar el chat", "Mejorar el chat de app-web"] {
            assert!(is_part_of(step, &mission), "{step}");
        }
        for step in ["Preparar la demo", "Definir el alcance de la entrega", "Crear la rama de la documentación", "Escribir las instrucciones de uso", "Mostrar la pantalla de ajustes", "Actualizar el README", "Mejorar el menú", "Mejorar los avisos", "Chat"] {
            assert!(!is_part_of(step, &mission), "{step}");
        }
        assert!(!is_part_of("Crear el worktree y la rama", &launch("Mejora el chat")), "an agent in a folder gets no worktree");
        assert!(!is_part_of("Preparar el encargo", &call("git_status", json!({}))));
    }

    #[test]
    fn a_step_that_asks_for_more_than_its_calls_is_seen() {
        for step in ["Lanzar los 3 agentes y luego integrar sus ramas", "Lanzar los 3 agentes y revisar lo que hicieron", "Lanzar los 3 agentes, esperar a que terminen e integrar sus ramas", "Lanzar los otros 2 agentes"] { assert!(asks_more(step), "{step}"); }
        for step in ["Lanzar los 3 agentes", "Lanzar los 3 agentes y avisar cuando terminen", "Lanzar 2 agentes para ordenar los imports y limpiar el menú", "Lanzar agentes en app-web, app-movil y app-datos"] { assert!(!asks_more(step), "{step}"); }
    }

    #[test]
    fn a_step_of_several_orders_is_a_step_for_each() {
        for (step, orders) in [
            ("Lanzar los 3 agentes y luego integrar sus ramas", &["Lanzar los 3 agentes", "Integrar sus ramas"][..]),
            ("Lanzar el agente, esperar a que termine e integrar su rama", &["Lanzar el agente", "Esperar a que termine", "Integrar su rama"]),
            ("1. Lanzar el agente y avisarte cuando termine", &["1. Lanzar el agente", "Avisarte cuando termine"]),
            ("Crear el proyecto tienda y escribir su README", &["Crear el proyecto tienda", "Escribir su README"]),
            ("Lanzar un agente para revisar y corregir el login, y luego publicar la rama", &["Lanzar un agente para revisar y corregir el login", "Publicar la rama"]),
            ("Publicar la rama y abrir el PR", &["Publicar la rama", "Abrir el PR"]),
            ("Launch the agent and then update the README", &["Launch the agent", "Update the README"]),
        ] {
            assert_eq!(orders_of(step), orders, "{step}");
        }
        for step in [
            "", "Crear y lanzar el agente", "Lanzar un agente para revisar y corregir el login", "Lanzar agentes en client y server", "Lanzar el agente y dejarlo trabajando",
            "Enviar la guía al agente y pedir que la aplique", "Crear el worktree y la rama", "Corregir el menú y actualizar las pruebas",
        ] {
            assert_eq!(orders_of(step), [step]);
        }
    }

    #[test]
    fn a_long_passage_that_the_brief_repeats_is_the_agents_work() {
        let brief = "Mejorar la experiencia visual del chat. Mientras trabaja no debe mostrar solo una animación y un contador de tiempo: debe mostrar en tiempo real el proceso, de forma profesional, cuando el usuario pide buscar información, enviar un agente o usar el navegador.";
        let passage = "quiero mejorar el aspecto visual del chat mientras trabaja, porque solo muestra la animacion y el contador del tiempo; quiero que muestre informacion profesional del proceso cuando el usuario le pida enviar un agente o buscar informacion";
        assert!(is_given_to(passage, &launch(brief)));
        assert!(!is_given_to(passage, &launch("Corrige el inicio de sesión de la tienda y agrega una prueba de regresión.")));
        assert!(!is_given_to("actualiza la documentación del chat", &launch(brief)), "a short step is never taken for the agent's");
        assert!(!is_given_to(passage, &call("message_agent", json!({"target": "t-1", "text": brief}))));
    }
}
