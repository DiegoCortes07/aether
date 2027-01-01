//! What a typed message lets an order do, and what the user answers to it. Only their own words count: never a quote, the
//! task of an agent, a pasted document, nor anything a model, an agent or a page says. What is not plainly there is asked.
//!
//! A message is read once, by `Scan`: what each verb hangs from says whether Aether is told to do it, told not to, or neither.
//! `asked` (a new order) and `changes` (one that is going) only add that up.
use super::model::{Asks, Hold, Land, Place, Question, Reply, MOST_AGENTS};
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
    /// What waits for their yes when its turn comes.
    pub holds: Vec<Hold>,
    /// They also want it published. An order does not do that: the chat says so.
    pub push: bool,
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

/// What a message changes in an order that is going. Empty when it says nothing plain about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub land: Option<Land>,
    pub place: Option<Place>,
    pub build: Option<bool>,
    /// `true`: that waits for their yes from now on. `false`: it no longer does.
    pub holds: Vec<(Hold, bool)>,
}

// ---- words -----------------------------------------------------------------------------------------------------------
// Everything here is compared without accents.

/// What a verb is for. The ones after `Push` are any of the others, as the words after them say: «haz un build», «haz push».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Launch, Take, Join, Build, Check, Push, Make, Run, Leave, Publish, Touch }

/// How it is said: «integra», «integras», «integres», «integrar», «merge». Only the first is an order by itself: what the
/// others are depends on what they hang from («quiero que», «no hace falta»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form { Now, You, May, Later, English }

const FORMS: [Form; 5] = [Form::Now, Form::You, Form::May, Form::Later, Form::English];
const VERBS: [(Kind, [&str; 5]); 12] = [
    (Kind::Launch, ["lanza lansa arranca inicia crea pon manda despacha envia abre levanta usa quiero necesito", "lanzas lansas arrancas inicias creas pones mandas despachas envias abres levantas usas",
        "lances lanses lanzes arranques inicies crees pongas mandes despaches envies abras levantes uses", "lanzar lansar arrancar iniciar crear poner mandar despachar enviar abrir levantar usar", "launch start spawn run use want need"]),
    (Kind::Make, ["haz genera arma crea saca abre", "haces generas armas creas sacas abres", "hagas generes armes crees saques abras", "hacer generar armar crear sacar abrir", "do make create open"]),
    (Kind::Run, ["corre pasa ejecuta haz", "corres pasas ejecutas haces", "corras pases ejecutes hagas", "correr pasar ejecutar hacer", "run"]),
    (Kind::Leave, ["deja pon pasa lleva mete manda sube cambia", "dejas pones pasas llevas metes mandas subes cambias", "dejes pongas pases lleves metas mandes subas cambies", "dejar poner pasar llevar meter mandar subir cambiar", "leave put keep"]),
    // «Que quede todo en develop».
    (Kind::Leave, ["", "", "quede queden", "", ""]),
    (Kind::Publish, ["pushea sube publica", "pusheas subes publicas", "pushees subas publiques", "pushear subir publicar pushing", "push publish"]),
    (Kind::Touch, ["", "", "toques muevas", "tocar mover", "touch"]),
    (Kind::Take, ["encargate ocupate hazte encargo", "encargas ocupas", "encargues ocupes hagas", "encargarte ocuparte hacerte", ""]),
    (Kind::Join, ["integra mezcla fusiona mergea junta une incorpora combina", "integras mezclas fusionas mergeas juntas unes incorporas combinas",
        "integres mezcles fusiones mergees juntes incorpores combines", "integrar mezclar fusionar mergear juntar unir incorporar combinar merging", "merge integrate"]),
    (Kind::Build, ["compila recompila buildea", "compilas recompilas buildeas", "compiles recompiles buildees", "compilar recompilar buildear building", "build rebuild compile recompile"]),
    (Kind::Check, ["valida verifica comprueba testea", "validas verificas compruebas testeas", "valides verifiques compruebes testees", "validar verificar comprobar testear testing", ""]),
    // What comes after «antes de» can also be the beginning itself.
    (Kind::Launch, ["", "", "empieces partas comiences", "empezar partir comenzar", "begin"]),
];
const AGENTS: &str = "agente agentes ajente ajentes agent agents";
const MADE: &str = "build builds compilacion recompilacion binario binarios ejecutable ejecutables exe instalador instaladores";
const MERGED: &str = "merge merges fusion integracion";
const PUSHED: &str = "push pushes pr prs pull";
const TESTS: &str = "pruebas tests test suite comprobaciones checks";
/// What «haz un…» makes.
const MAKES: [(Kind, &str); 4] = [(Kind::Build, MADE), (Kind::Join, MERGED), (Kind::Push, PUSHED), (Kind::Check, TESTS)];
/// What is published. Anything else that goes up is something else: «sube el volumen».
const PUBLISHED: &str = "cambio cambios rama ramas todo commit commits codigo github gitlab origin remoto repo nada it them changes branch everything";

/// Where something goes, before the name of a branch: «en develop», «rama destino: develop», «no toques develop».
const INTO: &str = "en a al hacia sobre into to in onto on destino target toques touch";
const ARTICLES: &str = "la el los las lo mi su sus una un the my their its a of de rama ramas branch";
const OR: &str = "o u or y/o y e and ni";
const PLACES: &str = "nube nuve vm cloud google pc compu aqui aca local localmente computador computadora equipo maquina here locally";
/// What an order joins or builds. Anything else after the verb is the matter of some task: «integra Stripe».
const WORK: &str = "eso esto cambio cambios rama ramas trabajo trabajos resultado resultados commit commits codigo parte partes todo todos todas que tres dos cuatro \
    cinco seis agentes agente branches branch changes change work results result all three two everything anything";
const PROGRAM: &str = "eso esto proyecto programa app aplicacion resultado resultados binario binarios ejecutable ejecutables exe instalador codigo todo build \
    version release cambios rama project program result app code changes everything anything";
/// Words that go on with the order after its verb.
const GOES_ON: &str = "altiro inmediatamente en a al hacia sobre cuando y e luego despues si todo todos todas junto juntos aqui aca local localmente con para into to in on when after \
    and then it them everything here locally apenas una solo tambien nada nothing nomas no mas sin hasta antes primero pero mejor mañana manana ya ahora todavia \
    aun porfa por but if once before first until yet tampoco ni only without anything tiro";

const LINKS: &str = "y e and then pero but";
/// «Y luego», «al final»: after them Aether is told again, and not its agent.
const SEQUENCE: &str = "luego despues entonces finalmente then afterwards finally";
/// Words that do not stand between an order and its verb: «bro, mejor integra».
/// Before a colon, these only announce what is asked: «haz lo siguiente:», «tarea:». With any other word what comes is content.
const LEADS: &str = "haz hagas hacer hay quiero quisiera necesito te pido encargo encargos esto estas estos son lo el la los las mis siguiente que es tarea tareas pendientes cosas funcionalidades funciones cambios \
    requisitos pedido objetivo hoy destino rama contexto problema detalle detalles mira a do this following";
const OPENERS: &str = "aether bro hermano amigo compa socio wn weon po oe ey okey urgente importante ojo atencion oye hola hey hi ok okay si dale bueno listo ya porfa porfavor por favor mejor ahora hoy primero solo tambien pues please now \
    just also so eso perfecto genial gracias buenas buenos dias tardes noches ademas simplemente nuevo otra vez igual better final fin actually";
/// Who a verb is about, before it.
const ITS: &str = "me te se lo la los las le les nos you it them us";
const DETERMINERS: &str = "el la los las un una unos unas mi mis tu tus su sus este esta estos estas ese esa esos esas nuestro nuestra cada algun alguna toda otro otra my your the a an this that our each";
const PREPOSITIONS: &str = "en para con de del desde sobre por segun a al sin in for with from to on at";
/// With one of them before the verb, the clause before it was complete: «hay un bug en el login lanza un agente».
const FINITE: &str = "cuesta cuestan gasta gastan demora demoran tarda tardan conviene sirve parece costs takes hay falla fallan esta estan es son tengo tenemos necesito necesitamos quiero queda quedan falta faltan veo vi fallo fallaron is are fails failed";

const NOT: &str = "no sin nunca jamas ni tampoco not dont never without evita evites evitar olvidate prohibido";
const TAKEN_BACK: &str = "no nope not dont never nevermind broma olvidalo mentira cancela cancelalo anula anulalo descarta descartalo";
/// What may stand between a denial and what it denies. With anything else («no olvides integrar») it is not plain.
const BETWEEN: &str = "me te se lo la los las le les nos que de a en hace falta es necesario hay vayas ocurra intentes pongas empieces todavia aun ya mas nunca \
    siquiera need to you have want please el un ningun ninguna any the quiero";
/// «Quiero que integres», «hay que integrar»: what hangs from them is told too.
const WISHES: &str = "quiero quisiera queremos necesito necesitamos gustaria prefiero puedes podrias podras debes deberias hay tienes falta toca vamos necesario preciso \
    obligatorio importante pido encargo want need can could would will lets";
/// «Cómo integrar»: nobody is told to do it.
const AWAY: &str = "dejame dejenme permiteme let como donde cual cuales quien cuanto cuantos porque aunque how where who which why because";
/// «No sé si», «quiero saber si»: what comes after is no condition.
const KNOWS: &str = "verifica revisa mira comprueba fijate saber se sabes sabe dudo duda pregunto seguro segura ver know whether wonder sure";

/// «Cómo va», «qué pasa si»: a question, with or without its marks.
const QUESTIONS: &str = "que cual cuales quien quienes como cuanto cuantos cuando donde what which who how why where when did does is are should";
/// What was said some other time, or by somebody else. «Como te dije» is none of that.
const REPORTS: &str = "launched merged built pushed pedi pediste dije dijiste dijo escribi escribio mandaste propuso propuse quedaste quedamos pregunte contesto respondio llego asked told said wrote";
/// Before a colon, what comes is not theirs: «por ejemplo: lanza…».
const SHOWN: &str = "ejemplo mensaje texto correo prompt plan idea propuesta nota frase dice dicen pone titulo example message says text note";
/// «Con el prompt integra en main», «dile: compila».
const QUOTING: &str = "tarea mision prompt mensaje instruccion instrucciones llamado llamada titulado titulada dile diles dice dicen diga diciendo orden comando tell says said";
/// A question about what was asked some time ago, or about the text itself: nothing of it is for now.
const PAST: &str = "quedo hiciste hizo hecho hicieron hecha listo paso terminaste done";
const SMALL: &str = "en que como ya lo la los las esto eso todo se te me y al final a did you it this is did";

/// What the user does before something goes on.
const ASKS: &str = "preguntame pregunta preguntas preguntes preguntar preguntarme preguntandome avisandome consultandome pidiendome mostrandome consultame consulta consultas consultes consultarme avisame avisa avisas avises avisar avisarme \
    dime dices digas confirmame confirma confirmas confirmes confirmarme muestrame muestras muestres ensename pideme ask asking tell telling show";
const SEES: &str = "ver verlo verla verlos revisar revisarlo revisarla revisarlos mirar mirarlo probar probarlo probarla aprobar aprobarlo see review check";
const SEER: &str = "quiero quisiera necesito prefiero dejame permiteme let want yo voy tengo debo";
const FIRST: &str = "antes primero before first";
/// Of those, the ones that are a question all by themselves: «integra en main, pero pregúntame».
const ALONE: &str = "pregunt consult ask";
/// «Mi ok», «mi visto bueno», «previa confirmación mía».
const YES: &str = "ok okay okey visto aviso permiso confirmacion aprobacion autorizacion revision approval permission";
const WITH: &str = "con previo previa bajo pidiendome tras espera esperas esperes esperar hasta sin wait for with after need necesitas pide pideme pidas pedir requiere";

/// The words of a condition, in this order: what does not matter, what the user does, what goes wrong, what ends.
const POLITE: &str = "puedas puedes quieras quieres posible parezca parece molesta possible";
const MINE: &str = "yo diga digo dijera avise aviso confirme confirmo apruebe apruebo autorice autorizo revise reviso revisar revisarlo pida pido pide pruebe pruebo probar probarlo vea veo \
    ok okay okey visto permiso confirmacion aprobacion i say tell approve confirm review my ready?";
const WRONG: &str = "falla fallan falle fallen fallo error errores conflicto conflictos problema problemas mal rompe rompen rojo fails fail failed conflict conflicts breaks broken";
const ENDS: &str = "terminar acabar finalizar termine terminen terminan termina terminado terminados acabe acaben acaba acabado este esten esta estan listo listos lista listas hecho pase pasen pasa pasan \
    compile compila cierre cierren verde bien finish finished finishes done ready complete passes pass green";
/// With nothing else in it, a condition that ends is about the agents.
const THEIRS: &str = "el la los las lo un de del en y todo todos todas ya haya hayan sale salgan salga quede queden ellos ellas agente agentes pruebas tests build compilacion cambios ramas tarea tareas \
    trabajo trabajos checks suite ci su sus cada uno hagan hicieron tres dos cuatro cinco seis ambos no sin nada ningun ninguno hay they are is it all the everything agents they've have once tests";
const SOME_DAY: &str = "lunes martes miercoles jueves viernes sabado domingo";

fn has(list: &str, word: &str) -> bool { !word.is_empty() && list.split_ascii_whitespace().any(|one| one == word) }

struct Word<'a> {
    /// In lowercase, without accents nor apostrophes.
    text: String,
    raw: &'a str,
    /// Theirs: outside quotes, and not in a line of a list, which is the task of an agent.
    plain: bool,
    /// A pause comes after it, maybe a colon; with `stops`, the sentence ends there.
    ends: bool,
    colon: bool,
    stops: bool,
    /// In a question.
    asks: bool,
}

/// In characters. Nobody types more: that is a paste that the chat did not know, and the model reads it.
const LONGEST: usize = 12_000;

fn read(text: &str) -> Vec<Word<'_>> {
    let text = text.char_indices().nth(LONGEST).map_or(text, |(at, _)| &text[..at]);
    let found = backlog::request_words(text);
    let mut words: Vec<Word<'_>> = Vec::with_capacity(found.len());
    let mut opened = None;
    for (i, &(start, token, plain)) in found.iter().enumerate() {
        let line = text[..start].rfind('\n').map_or(0, |at| at + 1);
        let plain = plain && !is_item(&text[line..]);
        let breaks = text[start + token.len()..found.get(i + 1).map_or(text.len(), |next| next.0)].matches('\n').count();
        // «Un agente (integra en main)» is «un agente: integra en main».
        if token.starts_with(['¿', '¡', '(']) { if let Some(last) = words.last_mut() { last.ends = true; last.colon |= token.starts_with('(') && has(AGENTS, &last.text); } }
        if token.starts_with('¿') { opened = Some(words.len()); }
        let mut rest = token;
        while !rest.is_empty() {
            // «agentes,integra» are two words, and «1,5» is one.
            let cut = rest.char_indices().find(|&(at, c)| matches!(c, ',' | ';') && !rest[at + 1..].starts_with(|c: char| c.is_ascii_digit())).map_or(rest.len(), |(at, _)| at + 1);
            let (piece, others) = rest.split_at(cut);
            rest = others;
            let raw = piece.trim_matches(|c: char| !c.is_alphanumeric());
            if !raw.is_empty() { words.push(Word { text: fold(raw).replace(['\'', '’'], ""), raw, plain, ends: false, colon: false, stops: false, asks: false }); }
            let pause = piece.rsplit(char::is_alphanumeric).next().unwrap_or_default();
            let at = words.len().saturating_sub(1);
            let sentence = words[..at].iter().rposition(|word| word.stops).map_or(0, |at| at + 1);
            let Some(last) = words.last_mut() else { continue };
            let broken = if rest.is_empty() { breaks } else { 0 };
            last.colon |= pause.contains(':');
            last.stops |= pause.contains(['.', ';', '!', '?', '…']) || broken > 1 || broken == 1 && !pause.contains([',', ':']) || rest.is_empty() && i + 1 == found.len();
            last.ends |= last.stops || last.colon || broken > 0 || pause.contains([',', ')', '—', '–']) || raw.is_empty() && pause.starts_with('-');
            if last.stops && (pause.contains('?') || opened.is_some()) {
                let tag = words[..at].iter().rposition(|word| word.ends).map_or(0, |at| at + 1);
                // «…, ¿ok?»: only that is the question, also without its first mark.
                let from = opened.take().unwrap_or(if words[tag..].iter().all(|word| has(TAGS, &word.text)) { tag } else { sentence });
                words[from..].iter_mut().for_each(|word| word.asks = true);
            }
        }
    }
    words
}

const TAGS: &str = "ok okay vale ya si dale te parece bueno listo porfa puedes se puede queda claro cachai bro please right cierto verdad no entendido";

fn is_item(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    matches!(first, "-" | "*" | "•" | "◦" | "▪" | "·") || first.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
}

/// What the verb carries with it: «» in «integra», «los» in «intégralos».
fn stem<'a>(word: &'a str, verbs: &str) -> Option<&'a str> {
    verbs.split_ascii_whitespace().find_map(|verb| word.strip_prefix(verb).filter(|rest| rest.is_empty() || has("lo la los las le les me melo mela melos melas", rest)))
}

fn form(word: &str, forms: &[&str; 5]) -> Option<Form> { FORMS.into_iter().zip(forms).find(|(_, verbs)| stem(word, verbs).is_some()).map(|(form, _)| form) }

fn infinitive(word: &str) -> bool {
    let word = ["lo", "la", "los", "las", "me", "le", "les", "melo", "te", "se"].iter().find_map(|end| word.strip_suffix(end).filter(|rest| rest.ends_with('r'))).unwrap_or(word);
    word.len() > 3 && word.ends_with(['r']) && word[..word.len() - 1].ends_with(['a', 'e', 'i'])
}

/// «Que revisa», and not «que arreglen» nor «que haga»: its next verbs sound like orders, and are not.
fn tells(word: &str) -> bool {
    const NOT_YET: &str = "haga ponga corrija escriba resuelva añada anada lea vea construya incluya convierta traduzca defina permita suba mueva tenga diga venga salga traiga quiera pueda \
        sepa sea vaya cumpla responda atienda aprenda entienda venda rehaga reescriba describa";
    const DOES: &str = "corrige escribe resuelve hace pone lee ve construye incluye convierte traduce define permite sube mueve añade anade es tiene dice quiere puede";
    word.ends_with('a') && !word.ends_with("zca") && !has(NOT_YET, word) || has(DOES, word)
}

fn number(word: &str) -> Option<usize> {
    const NAMES: [&str; 13] = ["", "un uno una one a an", "dos two par couple", "tres three", "cuatro four", "cinco five", "seis six", "siete seven", "ocho eight",
        "nueve nine", "diez ten", "once eleven", "doce twelve docena"];
    word.parse().ok().or_else(|| NAMES.iter().position(|names| has(names, word)))
}

/// The branch with exactly that name. One that only differs in its capitals is that one, unless two do.
fn branch(name: &str, branches: &[String]) -> Option<String> {
    if let Some(same) = branches.iter().find(|branch| *branch == name) { return Some(same.clone()); }
    let close: Vec<&String> = branches.iter().filter(|branch| branch.eq_ignore_ascii_case(name)).collect();
    if let [only] = close[..] { Some(only.clone()) } else { None }
}

// ---- what each verb is told ------------------------------------------------------------------------------------------

/// Whether Aether is told to do something, told not to, or only hears of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told { Yes, No, Unsure }

/// What «integres» and «integrar» hang from: nothing yet, an order that was given («lanza…, los integras»), a wish («quiero
/// que»), a denial («no hace falta que») or something that tells nobody to do it («cómo»).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Voice { Open, Order, Wish, Denied(Told), Away }

impl Voice {
    /// «Y luego», «y que», «cuando terminen»: what comes now is for Aether.
    fn told(self) -> Self { if matches!(self, Self::Open | Self::Order) { Self::Wish } else { self } }
}

/// What an agent does, by the first verb of its task: none («para el login»), «que revisa», «que arregle», «para revisar».
#[derive(Clone, Copy, PartialEq, Eq)]
enum Task { Open, Tells, Does, Later }

#[derive(Debug)]
struct Act {
    kind: Kind,
    told: Told,
    /// Its verb, and where the words about it begin.
    at: usize,
    from: usize,
    /// It waits for their yes, or no longer does.
    hold: Option<bool>,
    /// Only if something goes wrong, so not now.
    gone: bool,
}

/// What a condition is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When { Polite, Ends, Wrong, Mine, Other, /** «Sin preguntarme»: it waits no longer. */ Free, /** «Todavía»: only for what is denied. */ Yet }

#[derive(Debug)]
struct Wait {
    when: When,
    at: usize,
    next: usize,
    /// It comes before what it is about.
    ahead: bool,
    /// It looks back at all that was said: «pregúntame antes».
    all: bool,
    /// «Antes de integrar».
    named: Vec<Kind>,
}

/// A message, read from its beginning to its end.
struct Scan<'a> {
    words: &'a [Word<'a>],
    branches: &'a [String],
    acts: Vec<Act>,
    waits: Vec<Wait>,
    /// What waits for them, or no longer does, without an act of its own.
    named: Vec<(Kind, bool)>,
    /// Where each thing that is said begins: the words about the one before end there.
    cuts: Vec<usize>,
    /// Agents, but not now.
    later: bool,
    /// Nothing of it is for now.
    void: bool,
    /// What comes now allows nothing, to the end of the sentence or of all («ayer te pedí esto:»): it can only take away.
    muted: Option<bool>,
}

impl<'a> Scan<'a> {
    fn new(words: &'a [Word<'a>], branches: &'a [String]) -> Self {
        let mut scan = Self { words, branches, acts: Vec::new(), waits: Vec::new(), named: Vec::new(), cuts: Vec::new(), later: false, void: false, muted: None };
        let mut from = 0;
        while from < words.len() {
            scan.muted = scan.muted.filter(|all| *all);
            let end = scan.sentence_end(from);
            scan.sentence(from, end);
            from = end;
        }
        scan.attach();
        scan
    }

    fn given(&self) -> bool { self.acts.iter().any(|act| act.told == Told::Yes) }

    fn mute(&mut self, all: bool) { self.muted = Some(all || self.muted == Some(true)); }

    fn text(&self, at: usize) -> &str { self.words.get(at).map_or("", |word| word.text.as_str()) }

    /// A whole statement reserving an action for the user is not an instruction to us.
    fn keeps(&self, kind: Kind) -> bool {
        self.words.split_inclusive(|w| w.ends).any(|clause| {
            if clause.iter().any(|w| !w.plain || w.asks) { return false; }
            let text = clause.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            match kind {
                Kind::Join => matches!(text.as_str(), "yo integro" | "integro yo" | "el merge lo hago yo"
                    | "la integracion la hago yo" | "yo hago el merge" | "yo me encargo de integrar"),
                Kind::Build => matches!(text.as_str(), "yo compilo" | "compilo yo" | "la compilacion la hago yo"),
                _ => false,
            }
        })
    }

    fn clause(&self, at: usize) -> usize { self.words[..at].iter().rposition(|word| word.ends).map_or(0, |at| at + 1) }
    fn clause_end(&self, at: usize) -> usize { self.words[at..].iter().position(|word| word.ends).map_or(self.words.len(), |i| at + i + 1) }
    fn sentence_end(&self, at: usize) -> usize { self.words[at..].iter().position(|word| word.stops).map_or(self.words.len(), |i| at + i + 1) }

    /// The first word from `at` on that is not about who.
    fn skip(&self, mut at: usize) -> usize { while has(ITS, self.text(at)) { at += 1; } at }
    /// The one before `at`, past the same.
    fn last(&self, at: usize) -> &str { self.words[..at].iter().rev().map(|word| word.text.as_str()).find(|word| !has(ITS, word)).unwrap_or_default() }

    /// Reads a sentence.
    fn sentence(&mut self, from: usize, end: usize) {
        // An order given before goes on: «Los integras en develop y compilas».
        let mut voice = if self.given() { Voice::Order } else { Voice::Open };
        // `ready`: a verb here hangs from `voice`. `lead`: the first word that could say who does it.
        let (mut task, mut ready, mut lead, mut aside, mut telling) = (None, true, Some(from), false, false);
        // «Quiero lanzar tres agentes que arreglen esto, integrar sus cambios»: the wish goes on after a pause.
        let (mut wanted, mut after_pause, mut shown) = (false, true, false);
        let mut i = from;
        while i < end {
            let words = self.words;
            let (word, text) = (&words[i], words[i].text.as_str());
            let mut next = i + 1;
            let begins = word.asks && (i == from || !words[i - 1].asks);
            if begins || i == from {
                match self.polite(i) {
                    Some(at) => { voice = Voice::Wish; if at > i { i = at; continue; } }
                    None if begins || self.wonders(i) => return self.question(i, end),
                    None => {}
                }
            }
            if (i == from || words[i - 1].ends) && self.shows(i) { self.mute(true); }
            // «Con esta tarea: arregla esto y compila», «3 agentes: arregla esto y compila, integra todo».
            if i > from && words[i - 1].colon && tells(text) && self.acts.last().is_some_and(|act| act.at >= self.clause(i - 1) && act.kind == Kind::Launch) {
                i = self.clause_end(i);
                (ready, lead) = (true, Some(i));
                continue;
            }
            if !word.plain { ready = false; } else if let Some(rest) = self.report(i) { self.cuts.push(i); self.mute(rest); }
            else if self.takes_back(i) { self.void = true; return; }
            else if matches!((text, self.text(i + 1)), ("al", "final") | ("por", "ultimo") | ("after", "that") | ("mientras", "tanto")) || has(SEQUENCE, text) && self.opens(i).is_none() {
                next = i + 1 + usize::from(!has(SEQUENCE, text));
                // «Muéstrame los cambios y luego integra».
                if shown && has(SEQUENCE, text) { self.wait(When::Mine, i, next, true); }
                self.cuts.push(i);
                // «Lanza uno para arreglar el login y luego integrar»: both hang from «para».
                if task != Some(Task::Later) || wanted || !infinitive(self.text(self.skip(next))) {
                    (task, aside, ready, lead) = (None, false, true, Some(next));
                    voice = voice.told();
                }
                // «Integra en develop y luego en main».
                if self.acts.last().is_some_and(|act| act.kind == Kind::Join && act.told == Told::Yes) && self.only_where(next, self.clause_end(next)) {
                    self.acts.push(Act { kind: Kind::Join, told: Told::Yes, at: i, from: next, hold: None, gone: false });
                }
            } else if let Some(about) = self.warns(i, telling) {
                let (named, stop) = self.names(about);
                self.cuts.push(i);
                self.waits.push(Wait { when: When::Mine, at: i, next: stop, ahead: false, all: true, named });
                (next, ready) = (stop.max(next), false);
            } else if let Some(body) = self.opens(i) {
                let knows = has("si if", text) && i > from && has(KNOWS, self.text(i - 1));
                let (when, stop) = self.condition(body, end);
                self.cuts.push(i);
                // «Explícame qué hace cuando integra y compila».
                aside &= i > from && !words[i - 1].ends && !has(LINKS, self.text(i - 1));
                self.later |= (body..stop).any(|at| self.act(at).is_some_and(|(kind, ..)| kind == Kind::Launch));
                // «Un agente que, cuando termine, integra» is all about the agent.
                if task.is_some() && self.text(i - 1) == "que" { (task, ready) = (Some(Task::Tells), false); next = stop; }
                else if knows {
                    // «No sé si compilar» names it; «quiero saber si compila» does not even do that.
                    let doubts = self.denial(i, false).is_some();
                    (voice, aside, ready) = (if doubts { Voice::Denied(Told::Unsure) } else { Voice::Away }, !doubts, doubts);
                } else {
                    // «Avísame cuando termines», «si falla algo me dices» and, in the task of an agent, «si falla» are not about the order.
                    let tells = ready && when != When::Mine && has(ASKS, self.text(self.skip(stop)));
                    let theirs = task.is_some() && when != When::Mine && !(ready && self.act(stop).is_some_and(|(_, form, _)| form != Form::Later));
                    if !(telling || tells || theirs) { self.wait(when, i, stop, ready); }
                    if !theirs || when == When::Ends && (ready || task != Some(Task::Tells)) { task = None; }
                    if stop > i + 1 { self.cuts.push(stop - 1); }
                    (next, lead) = (stop, Some(stop));
                    if task.is_none() { ready = !aside; voice = voice.told(); }
                }
            } else if has(FIRST, text) {
                let stop = self.before(i, voice);
                if stop > i + 1 { self.cuts.extend([i, stop - 1]); (ready, lead) = (true, Some(stop)); }
                next = stop;
            } else if self.asks(i) {
                // «Pide permiso para integrar», «no me preguntes por el build».
                let (named, stop) = if has("para por for to about", self.text(i + 1)) { self.names(i + 2) } else { (Vec::new(), next) };
                let when = self.leave(i, !named.is_empty());
                telling = has(ASKS, text);
                shown |= telling && when != Some(When::Free);
                if !named.is_empty() { next = stop; }
                if let Some(when) = when { self.cuts.push(i); self.wait(when, i, next, false); self.waits.last_mut().unwrap().named = named; }
                ready = false;
            } else if has("todavia aun yet", text) || text == "ahora" && i > 0 && self.text(i - 1) == "por" { self.wait(When::Yet, i, next, false); }
            else if self.some_day(i) { self.wait(When::Other, i, next, ready); lead = lead.map(|_| next); }
            else if let Some(stop) = self.governs(i).filter(|_| !aside) {
                voice = self.denial(i, false).map_or(Voice::Wish, Voice::Denied);
                self.cuts.push(i);
                (next, task, ready, lead, after_pause) = (stop, None, true, Some(stop), false);
            } else if has(AWAY, text) || text == "por" && infinitive(self.text(i + 1)) || text == "a" && self.text(i + 2) == "mejor" { self.cuts.push(i); (voice, aside, ready) = (Voice::Away, true, false); }
            else if text == "que" && ready && self.second_person(i + 1) { (voice, task, aside) = (voice.told(), None, false); }
            else if let Some((opened, stop)) = self.task(i, task) { self.cuts.push(i); (next, task, aside, ready) = (stop, Some(opened), false, false); } else if has("que quien quienes that who which", text) || text == "para" && task.is_none() {
                // «Para el login lanza dos agentes» is told.
                (aside, ready) = (aside || text != "para" || self.text(i + 1) == "que", false);
            } else if has("destino target", text) && !self.acts.last().is_some_and(|act| act.at >= self.clause(i)) && !self.targets(i, self.clause_end(i + 1), false).is_empty() {
                self.cuts.push(i);
                self.acts.push(Act { kind: Kind::Join, told: Told::Yes, at: i, from: i, hold: None, gone: false });
            } else if let Some((kind, form, matter)) = self.act(i) {
                let denied = self.denial(i, form == Form::Now);
                // «Lanza un agente que ayude a revisar esto y compilar la app» is all for the agent.
                let hangs = ready && !aside && (form != Form::Later || task.is_none() || after_pause && matches!(task, Some(Task::Does)) && wanted);
                let told = match form {
                    // «El login no compila», «ya compila» tell how it is, and not what to do.
                    Form::Now if denied.is_some() || i > 0 && self.text(i - 1) == "ya" && !words[i - 1].ends && !carries(text) => None,
                    // «No quiero integrar y compilar» denies both.
                    _ if denied.is_some() => if voice == Voice::Denied(Told::No) { Some(Told::No) } else { denied },
                    Form::Now if kind != Kind::Take && self.content(i) || !aside && task.is_none() && lead.is_some_and(|lead| self.somebody(lead, i)) => { self.cuts.push(i); self.mute(false); None }
                    Form::Now if aside || task == Some(Task::Tells) => None,
                    Form::Now => Some(Told::Yes),
                    _ if !hangs || voice == Voice::Away => None,
                    Form::May | Form::You if voice == Voice::Open => None,
                    Form::English if task.is_some() => None,
                    Form::Later if voice == Voice::Order => None,
                    _ if voice == Voice::Open && self.states(from, i) => None,
                    _ => Some(if let Voice::Denied(told) = voice { told } else { Told::Yes }),
                };
                // «Un script que lanza 3 agentes, integra…» speaks of something else.
                let told = told.or((kind == Kind::Launch).then_some(Told::Unsure));
                if let Some(told) = told.filter(|told| *told != Told::Yes || self.muted.is_none()) {
                    self.cuts.push(i);
                    self.acts.push(Act { kind, told, at: i, from: matter, hold: None, gone: false });
                    if kind == Kind::Launch { wanted = form == Form::Later; self.later |= (i..matter).any(|at| self.some_day(at)); }
                    if told == Told::Yes { if form == Form::Later { voice = Voice::Wish; } else if voice != Voice::Wish { voice = Voice::Order; } }
                    if kind != Kind::Launch { task = None; }
                    next = if kind == Kind::Launch { matter } else { i + 1 };
                }
                (ready, lead) = (false, None);
                if kind == Kind::Take && told.is_some() {
                    while has("cargo de", self.text(next)) { next += 1; }
                    (ready, voice) = (true, if told == Some(Told::Yes) { Voice::Wish } else { Voice::Denied(Told::No) });
                }
            } else if has(LINKS, text) {
                // «Cada uno trabaja en su rama e integra en main», «Juan revisa e integra»: the same one does both.
                ready = true;
                let noun = |at: usize| [DETERMINERS, PREPOSITIONS].iter().any(|list| has(list, self.text(at)) || has(list, self.text(at - 1)));
                let does = |from: usize| (from + 1..i).any(|at| tells(self.text(at)) && if has(DETERMINERS, self.text(from)) { !noun(at) } else { at == from + 1 && !has(DETERMINERS, self.text(at)) });
                if !lead.is_some_and(|lead| does(lead) && self.somebody(lead, i)) { lead = Some(next); }
            }
            else if ![OPENERS, ITS, NOT, "todo"].iter().any(|list| has(list, text)) { ready &= text == "i" && has("want need", self.text(i + 1)); }
            after_pause = words[next - 1].ends || after_pause && ready && !has(LINKS, text);
            if words[next - 1].ends {
                (aside, ready, lead, telling) = (false, true, Some(next), false);
                if task == Some(Task::Open) { task = None; }
            }
            i = next.max(i + 1);
        }
    }

    // ---- who speaks, and of when -------------------------------------------------------------------------------------

    /// «¿Puedes lanzar…?», «¿me lanzas…?», «¿te encargas…?» ask for something, and not about something. Where it begins.
    fn polite(&self, from: usize) -> Option<usize> {
        let mut at = from;
        while self.text(at) != "ya" && self.opens(at).is_none() && (has(OPENERS, self.text(at)) || has(LINKS, self.text(at))) { at += 1; }
        let verb = self.skip(at);
        if has("puedes podrias podras can could would will", self.text(verb)) { return Some(verb + 1 + usize::from(self.text(verb + 1) == "you")); }
        let (kind, form, _) = self.act(verb)?;
        (form == Form::You && ((at..verb).any(|i| has("me nos", self.text(i))) || matches!(kind, Kind::Launch | Kind::Take))).then_some(verb)
    }

    /// Whether a sentence is a question without its marks. «Como te dije» and «que integres» are not.
    fn wonders(&self, at: usize) -> bool {
        // «Por que lanzas…», «para que integras…».
        if has("por para", self.text(at)) && self.text(at + 1) == "que" { return self.text(at) == "por" || self.act(at + 2).is_some_and(|(_, form, _)| form == Form::You); }
        has(QUESTIONS, self.text(at)) && match self.text(at) {
            "que" => !self.second_person(at + 1) && !has("sea quede queden se", self.text(at + 1)),
            "como" => !has("te ya les todo esta estan todos todas", self.text(at + 1)),
            "cuando" | "when" => false,
            _ => true,
        }
    }

    /// A question starts nothing. One about the text itself, or about what was asked some time ago, says that nothing is for now.
    fn question(&mut self, from: usize, end: usize) {
        // «¿Me preguntas antes de integrar?» is a request.
        for at in from..end { if has(FIRST, self.text(at)) { self.before(at, Voice::Open); } }
        let text = (from..end).any(|i| self.text(i) == "significa" || i > 0 && has("mensaje texto prompt correo propuesta message text", self.text(i)) && has("este ese esta esa siguiente this that", self.text(i - 1)));
        let past = (from..end).any(|i| has(PAST, self.text(i))) && (from..end).all(|i| has(PAST, self.text(i)) || has(SMALL, self.text(i)));
        // «Integra en main, ¿o es muy pronto?»
        let doubt = has("o u or", self.text(from)) && !self.only_where(from, end);
        self.void |= text || doubt || past && !self.acts.is_empty();
    }

    /// Whether the clause at `at` only shows what comes after its colon: «por ejemplo:», «Juan me escribió:», «traduce:».
    fn shows(&self, at: usize) -> bool {
        let end = self.clause_end(at);
        self.words[end - 1].colon && !(at..end).any(|i| self.act(i).is_some()) && ((at..end).any(|i| has(SHOWN, self.text(i))) || !self.given()
            && !(has("para for", self.text(at)) || self.text(at) == "en" && end == at + 2 || (at..end).all(|i| [LEADS, OPENERS, LINKS].iter().any(|list| has(list, self.text(i))))))
    }

    /// Whether it is told as something that was said, and whether all that follows is part of it: «ayer te pedí esto: lanza…».
    fn report(&self, at: usize) -> Option<bool> {
        let (word, next, end) = (self.text(at), self.text(at + 1), self.clause_end(at));
        let colon = self.words[end - 1].colon;
        let before = self.last(at);
        let done = word.strip_suffix("ste").is_some_and(|verb| VERBS.iter().any(|(_, forms)| has(forms[0], verb)));
        let said = match word {
            "queria" | "querias" => next == "que" || infinitive(next),
            "dice" | "dicen" => next == "que",
            // «Juan me mandó esto», and not «te mando esto».
            "mando" | "mandaron" | "envio" | "enviaron" | "paso" | "pasaron" => at > 0 && has("me nos", self.text(at - 1)),
            _ => done || has(REPORTS, word),
        };
        // «Como te dije, lanza…», «arregla lo que te pedí».
        if !said || before == "como" || before == "que" && !colon { return None; }
        Some(colon || has("esto eso mensaje texto siguiente this", self.text(end - 1)))
    }

    // ---- conditions --------------------------------------------------------------------------------------------------

    /// Where the words of a condition begin, when one opens at `at`.
    fn opens(&self, at: usize) -> Option<usize> {
        let (word, next, third) = (self.words.get(at)?, self.text(at + 1), self.text(at + 2));
        let from = match word.text.as_str() {
            "cuando" | "apenas" | "hasta" | "when" | "until" | "unless" | "once" => at + 1,
            "after" if next != "that" => at + 1,
            // «Sí, lanza…» is a yes.
            "si" | "if" if !(word.ends || word.raw.to_lowercase().contains('í') || has("dale porfa claro obvio", next) || next == "antes" && at > 0 && self.text(at - 1) == "pero") => at + 1,
            "en" if next == "cuanto" => at + 2,
            "a" if next == "menos" => at + 2,
            "siempre" if next == "que" => at + 1,
            "siempre" if next == "y" && third == "cuando" => at + 3,
            "salvo" | "excepto" if has("que si", next) => at + 2,
            "tan" if next == "pronto" => at + 2 + usize::from(third == "como"),
            "ni" if next == "bien" => at + 2,
            "una" if next == "vez" && (third == "que" || has(ENDS, third) || third.ends_with("ado") || third.ends_with("ido")) => at + 2,
            "despues" | "luego" if next == "de" => at + 2,
            "al" if infinitive(next) => at + 1,
            "as" if next == "soon" => at + 3,
            "espera" if next == "que" => at + 1,
            "espera" if next == "a" && third == "que" => at + 2,
            _ => return None,
        };
        Some(from + usize::from(self.text(from) == "que"))
    }

    /// What a condition is about, and where what depends on it begins.
    fn condition(&self, from: usize, end: usize) -> (When, usize) {
        let (mut stop, mut seen, mut act, own) = (from, false, false, self.skip(from));
        while stop < end {
            let (word, mut main) = (self.text(stop), stop);
            // «Cuando terminen, no integres» denies what comes after it.
            while [ITS, NOT, LINKS].iter().any(|list| has(list, self.text(main))) { main += 1; }
            // The first verb is the one of the condition: «cuando integres en main avísame».
            let verb = |at: usize| self.act(at).map(|(_, form, _)| form);
            let told = match verb(main) { Some(Form::Later) => has("sin without", word) || has(LINKS, word) && !act, Some(Form::May) => verb(own).is_none(), form => form.is_some() };
            if main > own && has(ASKS, self.text(main)) || seen && (told || has("pero but", word)) { break; }
            act |= self.act(stop).is_some();
            seen |= act || [POLITE, MINE, WRONG, ENDS].iter().any(|list| has(list, word));
            stop += 1;
            if self.words[stop - 1].ends { break; }
        }
        let body = &self.words[from..stop];
        let any = |list: &str| body.iter().any(|word| has(list, &word.text));
        // «Cuando terminen de arreglar todo» are the agents; «cuando termine la reunión» is not.
        let theirs = body.iter().take_while(|word| word.text != "de" || !any("terminen terminan acaben acaban")).all(|word| has(ENDS, &word.text) || has(THEIRS, &word.text) || number(&word.text).is_some_and(|many| many > 1));
        let wrong = any(WRONG);
        let pleases = body.windows(2).any(|two| two[0].text == "me" && two[1].text.starts_with("pare"));
        let when = if any(POLITE) && !pleases { When::Polite } else if any(MINE) { When::Mine }
            else if !wrong && !(any(ENDS) && theirs) { When::Other }
            else if wrong != any(NOT) { When::Wrong } else { When::Ends };
        (when, stop)
    }

    fn wait(&mut self, when: When, at: usize, next: usize, ahead: bool) {
        if when != When::Polite { self.waits.push(Wait { when, at, next, ahead, all: false, named: Vec::new() }); }
    }

    /// «Pregúntame antes de integrar»: what waits, and where the words about it end.
    fn before(&mut self, at: usize, voice: Voice) -> usize {
        let (named, stop) = if has("de del que", self.text(at + 1)) || self.text(at) == "before" { self.names(at + 1) } else { (Vec::new(), at + 1) };
        if let Some(free) = self.asker(at, stop, voice) { self.waits.push(Wait { when: if free { When::Free } else { When::Mine }, at, next: stop, ahead: false, all: true, named }); }
        stop
    }

    /// «Mañana», «el lunes», «más tarde», «a las 5», and not «los informes de mañana».
    fn some_day(&self, at: usize) -> bool {
        let before = |far: usize| at.checked_sub(far).map_or("", |i| self.text(i));
        let (word, last) = (self.text(at), before(1));
        match word {
            "las" => last == "a" && self.text(at + 1).starts_with(|c: char| c.is_ascii_digit()),
            "tarde" | "rato" | "momento" => has("mas la esta un otro", last),
            "noche" => has("la esta", last),
            "mañana" | "manana" | "tomorrow" | "tonight" | "later" => !has("de del antes hasta", last) && (last != "para" || has(AGENTS, before(2))),
            _ => has(SOME_DAY, word) && has("el este proximo", last) && !has("de antes hasta para", before(2)),
        }
    }

    /// «Avísame cuando vayas a integrar», «yo te digo cuándo integrar»: where what they want to hear of, or will tell, begins.
    fn warns(&self, at: usize, telling: bool) -> Option<usize> {
        if self.opens(at) != Some(at + 1) { return None; }
        if telling && has("vayas vas", self.text(at + 1)) { return Some((at + 3).min(self.words.len())); }
        (self.text(at) == "cuando" && at > 1 && has("digo aviso confirmo", self.text(at - 1)) && self.text(at - 2) == "te").then_some(at + 1)
    }

    /// What is named from `at` on, and where that ends: «de integrar y de compilar», «el merge».
    fn names(&self, at: usize) -> (Vec<Kind>, usize) {
        let (mut named, mut stop, mut i) = (Vec::new(), at, at);
        loop {
            let word = self.text(i);
            let verb = VERBS.iter().rev().find(|(_, forms)| [2, 3, 4].iter().any(|&form| stem(word, forms[form]).is_some()));
            // «Antes de hacer nada».
            if has("nada algo cualquier cada anything", word) { named.extend([Kind::Launch, Kind::Build, Kind::Join]); stop = i + 1; }
            let kind = match verb {
                Some((Kind::Make | Kind::Run, _)) => None,
                Some((Kind::Touch | Kind::Leave, _)) => Some(Kind::Join),
                Some((Kind::Publish, _)) => Some(Kind::Push),
                Some((kind, _)) => Some(*kind),
                None => MAKES.iter().find(|(_, made)| has(made, word)).map(|(kind, _)| *kind),
            };
            if let Some(kind) = kind { named.push(kind); stop = i + 1; }
            else if verb.is_none() && stop != i + 1 && !has("de del que y e o ni and or the you el la los las lo un una otro", word) { break; }
            i += 1;
        }
        (named, stop)
    }

    /// Whether what goes before something is to ask them or to show them, and then whether it says not to.
    fn asker(&self, at: usize, stop: usize, voice: Voice) -> Option<bool> {
        let range = if stop > at + 1 { self.words[..at].iter().rposition(|word| word.stops).map_or(0, |i| i + 1)..self.sentence_end(at) } else { self.clause(at)..self.clause_end(at) };
        // «Hay que revisar el flujo antes del viernes» is about the work.
        let sees = stop > at + 1 || !has("de del que", self.text(at + 1)) || has("eso esto ello", self.text(at + 2));
        let theirs = |i: usize| has("espera esperes detente frena pausa wait stop hold", self.text(i)) || has(SEES, self.text(i)) && (i.saturating_sub(4)..i).any(|i| has(SEER, self.text(i))) || has("reviso veo miro pruebo apruebo", self.text(i));
        let asks = range.filter(|i| !(at..stop).contains(i)).find(|&i| self.asks(i) || sees && theirs(i))?;
        // «No me preguntes por el build, pero sí antes de integrar».
        Some(match self.text(at.saturating_sub(1)) { "no" => true, "si" => false, _ => self.denial(asks, false) == Some(Told::No) || asks < at && voice == Voice::Denied(Told::No) })
    }

    /// Whether the word at `at` is to ask the user, or their yes: «pregúntame», «mi ok», «previa confirmación», «conmigo».
    fn asks(&self, at: usize) -> bool {
        let (word, last, next) = (self.text(at), at.checked_sub(1).map_or("", |i| self.text(i)), self.text(at + 1));
        has(ASKS, word) || word == "conmigo" || word == "me" && last == "with" || has(YES, word) && (has("mi my", last) || has("mia mio", next) || has(WITH, last) && (self.words[at].ends || has("antes primero para", next)))
    }

    /// What «con mi ok», «sin preguntarme» and «no me preguntes» make of what they are said about. `named`: it says of what.
    fn leave(&self, at: usize, named: bool) -> Option<When> {
        let (from, end, asks) = (self.clause(at), self.clause_end(at), has(ASKS, self.text(at)));
        let not = (from..at).rev().find(|&i| self.denies(i));
        if let Some(without) = not.filter(|&not| has("sin without", self.text(not)) && at - not < 4) {
            // «No integres sin mi ok» and «nada sin preguntarme» wait for it; «integra sin preguntarme» does not.
            let denied = (from..without).chain(at..end).any(|i| self.denies(i) || has("nada nothing", self.text(i)));
            return Some(if denied { When::Mine } else { When::Free });
        }
        let with = (from.max(at.saturating_sub(4))..at).any(|i| has(WITH, self.text(i))) || has("mia mio", self.text(at + 1)) || has("conmigo me", self.text(at));
        let no = not.is_some_and(|not| (not + 1..at).all(|i| [BETWEEN, WITH, "mi my"].iter().any(|list| has(list, self.text(i)))));
        // «Pero pregúntame», and not «pregúntame si te falta algo».
        let begins = (from..at).rev().find(|&i| has(LINKS, self.text(i))).map_or(from, |i| i + 1);
        let stops = (at + 1..end).find(|&i| has(LINKS, self.text(i))).unwrap_or(end);
        let only = |from: usize| (from..stops).all(|i| i == at || [OPENERS, ITS, "siempre todo mas nada"].iter().any(|list| has(list, self.text(i))));
        let question = ALONE.split(' ').any(|ask| self.text(at).starts_with(ask)) && (named || only(if no { at } else { begins }));
        (if asks { question } else { with }).then_some(if no { When::Free } else { When::Mine })
    }

    // ---- what a verb hangs from --------------------------------------------------------------------------------------

    /// Where what hangs from «quiero que», «hay que» or «hace falta» begins.
    fn governs(&self, at: usize) -> Option<usize> {
        let (word, last) = (self.text(at), at.checked_sub(1).map_or("", |i| self.text(i)));
        if !has(WISHES, word) || has("pido encargo", word) && last != "te" { return None; }
        let next = if self.text(at + 1) == "es" { at + 2 } else { self.skip(at + 1) };
        match self.text(next) {
            "que" | "to" => Some(next + 1),
            "a" if word == "vamos" && infinitive(self.text(next + 1)) => Some(next + 1),
            verb => (word != "hay" && infinitive(verb) || has("can could would will lets", word)).then_some(next),
        }
    }

    fn denies(&self, at: usize) -> bool {
        let (word, next) = (self.text(at), self.text(at + 1));
        // «Sigue sin compilar» says how it is.
        has(NOT, word) && !(word == "no" && next == "mas") && !(word == "sin" && at > 0 && has("sigue siguen queda quedo quedaron esta estan termino salio", self.text(at - 1))) || next == "de" && has("nada deja dejes olvida", word) || has("olvida cancela anula salta saltate omite", word) && has("lo la el", next)
    }

    /// Where the words said with the verb at `at` begin: after the last thing that was said, or after a pause.
    fn begins(&self, at: usize) -> usize { self.cuts.iter().rev().find(|&&cut| cut < at).map_or(0, |cut| cut + 1).max(self.clause(at)) }

    /// Whether the verb at `at` is denied: plainly, or with words that may turn it around («no olvides integrar»). `now`: for
    /// «integra», that a denial before a «y» does not reach.
    fn denial(&self, at: usize, now: bool) -> Option<Told> {
        let from = self.begins(at);
        let mut plain = true;
        for i in (from..at).rev() {
            if now && has(LINKS, self.text(i)) { return None; }
            if self.denies(i) { return Some(if plain && !(from..i).any(|i| self.denies(i)) { Told::No } else { Told::Unsure }); }
            plain &= has(BETWEEN, self.text(i));
        }
        None
    }

    /// Whether «que» before `at` is said to Aether: «que integres», «que no me lo compiles», «que me avises».
    fn second_person(&self, mut at: usize) -> bool {
        while has(ITS, self.text(at)) || has(NOT, self.text(at)) || self.text(at) == "todo" { at += 1; }
        has(ASKS, self.text(at)) || self.act(at).is_some_and(|(_, form, _)| matches!(form, Form::May | Form::You))
    }

    /// What the agents do, when the word at `at` begins to say it, and where it goes on.
    fn task(&self, at: usize, task: Option<Task>) -> Option<(Task, usize)> {
        let each = at > 0 && has("uno una otro otra agente agentes one another agent agents", self.text(at - 1));
        if !self.acts.last().is_some_and(|act| act.kind == Kind::Launch) || task.is_some() && !each { return None; }
        let mut next = at + 1;
        while [ITS, NOT, "cada uno todos"].iter().any(|list| has(list, self.text(next))) { next += 1; }
        let next = self.text(next);
        match self.text(at) {
            "que" | "quien" | "quienes" | "that" | "which" | "who" => Some((if tells(next) { Task::Tells } else { Task::Does }, at + 1)),
            "para" if next == "que" => Some((Task::Does, at + 2)),
            "para" | "a" if infinitive(next) => Some((Task::Later, at + 1)),
            "to" => Some((Task::Later, at + 1)),
            "para" => Some((Task::Open, at + 1)),
            _ => None,
        }
    }

    /// Whether «integrar» or «merge» is only talked about, with nothing before that asks for it: «integrar en main es peligroso».
    fn states(&self, from: usize, at: usize) -> bool {
        let Some((kind, form, matter)) = self.act(at) else { return true };
        if form == Form::Later && !(from..at).all(|i| has(OPENERS, self.text(i))) { return true; }
        // «Lanzar 3 agentes e integrar todo cuesta mucho».
        let launch = kind == Kind::Launch;
        let mut rest = (matter..if launch { self.sentence_end(at) } else { self.clause_end(at).max(matter) }).take_while(|&i| self.opens(i).is_none()).map(|i| (i, self.text(i)));
        if launch { return rest.any(|(_, word)| has(FINITE, word)); }
        !rest.all(|(i, word)| self.only_where(i, i + 1) || [WORK, PROGRAM, GOES_ON, LINKS, ITS, MADE, TESTS].iter().any(|list| has(list, word)))
    }

    /// «Lo compila», «un botón de compila», «con el prompt integra en main»: nobody tells it to Aether.
    fn content(&self, at: usize) -> bool {
        let from = self.clause(at);
        let cut = self.cuts.last().map_or(from, |&cut| from.max(cut + 1));
        at > from && [ITS, PREPOSITIONS, "un una unos unas mi mis tu tus su sus cada my your an"].iter().any(|list| has(list, self.text(at - 1))) || (cut..at).any(|i| has(QUOTING, self.text(i)))
    }

    /// Whether the words from `from` on say who does what comes at `at`: «mi script lanza», «en ese flujo el CI integra».
    fn somebody(&self, from: usize, at: usize) -> bool {
        let (mut somebody, mut governed, mut first) = (false, false, true);
        for i in from..at {
            let word = self.text(i);
            if has(FINITE, word) { return false; }
            if [OPENERS, LINKS, NOT, "me te se nos"].iter().any(|list| has(list, word)) { continue; }
            if has(PREPOSITIONS, word) { governed = true; } else if has(DETERMINERS, word) { somebody |= !governed; } else { somebody |= first && !governed; governed = false; }
            first = false;
        }
        somebody
    }

    // ---- acts --------------------------------------------------------------------------------------------------------

    /// What the word at `at` does when what comes after it is the work of an order, how it is said, and where that begins:
    /// «integra todo», not «integra Stripe».
    fn act(&self, at: usize) -> Option<(Kind, Form, usize)> {
        let word = &self.words.get(at)?.text;
        // «Que se integre» is told like «que integres», and «que compile» too once the rest was told.
        let after = || word == "compile" && self.last(at) == "que" && self.acts.last().is_some_and(|act| act.kind == Kind::Join && act.told == Told::Yes);
        let passive = (at > 0 && self.text(at - 1) == "se" || after()).then(|| format!("{word}s"));
        VERBS.iter().find_map(|(kind, forms)| {
            // «El build», «your merge» are nouns.
            let form = form(passive.as_ref().unwrap_or(word), forms).filter(|form| if passive.is_some() { *form == Form::May } else { *form != Form::English || at == 0 || !has(DETERMINERS, self.text(at - 1)) })?;
            let (kind, matter) = self.matter(*kind, at)?;
            Some((kind, form, matter))
        }).or_else(|| {
            // «Sin compilación», «cancela el build».
            let (kind, _) = MAKES.iter().find(|(_, made)| has(made, word))?;
            (self.denial(at, false) == Some(Told::No)).then_some((*kind, Form::Later, at + 1))
        })
    }

    fn matter(&self, kind: Kind, at: usize) -> Option<(Kind, usize)> {
        let (word, next, end) = (self.text(at), self.text(at + 1), self.clause_end(at));
        let noun = |list: &str, far: usize| (at + 1..end.min(at + 1 + far)).find(|&i| has(list, self.text(i)));
        let fits = match kind {
            Kind::Launch => return self.agents(at).map(|(noun, _)| (Kind::Launch, noun + 1)),
            Kind::Make => return MAKES.iter().filter(|(kind, _)| *kind == Kind::Push || !word.starts_with("ab") && word != "open")
                .find_map(|(kind, made)| noun(made, 3).map(|at| (*kind, at + 1))),
            Kind::Run => return noun(TESTS, 4).map(|at| (Kind::Check, at + 1)),
            Kind::Leave => return ((carries(word) || word.starts_with("qued") || noun("nada cambio cambios rama ramas todo commit commits codigo trabajo resultado resultados it them everything", 3).is_some())
                && !self.targets(at + 1, end, false).is_empty()).then_some((Kind::Join, at + 1)),
            // «No toques main».
            Kind::Touch => return (!self.targets(at, end, false).is_empty() && self.denial(at, false) == Some(Told::No)).then_some((Kind::Join, at)),
            Kind::Publish => return (word.starts_with("push") || carries(word) || word.starts_with("public") && self.words[at].ends || noun(PUBLISHED, 4).is_some()).then_some((Kind::Push, at + 1)),
            Kind::Take => word.starts_with("encargate") || word.starts_with("ocupate") || next == "cargo" || at > 0 && self.text(at - 1) == "te" && word.starts_with(['e', 'o']),
            Kind::Join => self.about(at, WORK),
            // «Que luego compile en la nube» is somebody else.
            Kind::Build if word.ends_with("compile") && self.last(at) != "que" => has("in on the it them everything and locally here", next) && self.about(at, PROGRAM),
            Kind::Build => self.about(at, PROGRAM) || self.last_name(at),
            Kind::Check => self.about(at, PROGRAM),
            Kind::Push => false,
        };
        fits.then_some((kind, at + 1))
    }

    /// The agents that a verb asks for, and how many: «tres agentes», and not «el agente del login» nor «la lista de agentes».
    fn agents(&self, at: usize) -> Option<(usize, Option<usize>)> {
        let noun = (at + 1..self.clause_end(at).min(at + 7)).find(|&i| has(AGENTS, self.text(i)) && self.words[i].plain)?;
        let mut between = (at + 1..noun).map(|i| (i, self.text(i)));
        let starts = stem(self.text(at), "lanza lances lanzar lanzas arranca inicia crea despacha launch start spawn").is_some();
        let wishes = has("quiero necesito want need", self.text(at));
        let other = between.any(|(i, word)| match word {
            "de" => !has("par docena grupo equipo total", self.text(i - 1)),
            "los" | "las" | "the" | "estos" | "estas" => !starts,
            _ if number(word).is_some() || has("unos unas varios algunos some otro otros mas", word) => false,
            _ => wishes || has("el ese este mi su que para con en a al y e o del como", word),
        });
        (!other).then(|| (noun, (at + 1..noun).rev().find_map(|i| number(self.text(i)))))
    }

    /// «Un agente que haga esto, otro que haga aquello y otro para lo demás» are three.
    fn hired(&self, act: &Act) -> Option<usize> {
        let (_, said) = self.agents(act.at)?;
        let more = || (act.from..self.words.len()).filter(|&i| self.words[i].plain && has("otro otra another", self.text(i))
            && (self.words[i].ends || has("que para agente con en haga de that to agent for", self.text(i + 1)))).count();
        // «Un agente por cada una» does not say how many.
        if said == Some(1) && (act.from..act.from + 3).any(|i| has("cada each", self.text(i))) { return None; }
        said.map(|said| if said == 1 { 1 + more() } else { said })
    }

    /// Whether what follows the verb at `at` is the work of the agents, and not the matter of some task.
    fn about(&self, at: usize, things: &str) -> bool {
        if self.words[at].ends || carries(self.text(at)) { return true; }
        let (first, counts) = (self.text(at + 1), |word: &str| has(things, word) || word.parse::<usize>().is_ok());
        if has(GOES_ON, first) || first == "de" && self.text(at + 2) == "una" { return true; }
        if !has(ARTICLES, first) && !has("estos estas esos esas ambas ambos", first) { return counts(first); }
        (at + 2..at + 4).any(|i| counts(self.text(i)))
    }

    /// «Compila aether»: one word, which can only be the name of what is built.
    fn last_name(&self, at: usize) -> bool { self.words.get(at + 1).is_some_and(|word| word.ends && !has(ARTICLES, &word.text) && !has("bien mal", &word.text)) }

    /// «En main no», «aquí no»: the denial comes after the name at `at`, with no other one between.
    fn refuses(&self, at: usize) -> bool {
        let last = self.clause_end(at) - 1;
        last > at && self.text(last) == "no" && !(at + 1..last).any(|i| [INTO, LINKS].iter().any(|list| has(list, self.text(i))))
    }

    /// The branches that some words say it goes to, and whether each is denied: «en develop y no en main».
    fn targets(&self, from: usize, to: usize, denied: bool) -> Vec<(Land, bool)> {
        let (mut found, mut at, mut no) = (Vec::new(), from, denied);
        while at < to {
            let word = self.text(at);
            if self.not_there(at) { no = true; } else if word == "sino" { no = false; }
            if !(has(INTO, word) || !found.is_empty() && has(OR, word)) { at += 1; continue; }
            let (mut name, mut own) = (at + 1, false);
            while name < to && has(ARTICLES, self.text(name)) && branch(self.words[name].raw, self.branches).is_none() { own |= has("su una otra", self.text(name)); name += 1; }
            let mains: Vec<&String> = self.branches.iter().filter(|name| matches!(name.as_str(), "main" | "master")).collect();
            let land = match self.words.get(name).filter(|_| name < to) {
                Some(word) if has("aparte nueva separada propia sola ninguna own separate new", &word.text) => Some(Land::Apart),
                Some(word) if word.text == "principal" && mains.len() == 1 => Some(Land::Into(mains[0].clone())),
                word => word.and_then(|word| branch(word.raw, self.branches)).map(Land::Into).or_else(|| (own && self.text(name - 1) == "rama").then_some(Land::Apart)),
            };
            at = if land.is_some() { (name + 1).min(to) } else { at + 1 };
            if let Some(land) = land.map(|land| (land, no || self.refuses(at - 1))).filter(|land| !found.contains(land)) { found.push(land); }
            // «No en main, en develop».
            if self.words[at - 1].ends { no = denied; }
        }
        found
    }

    /// The machine that some words name. There are two: who denies one means the other.
    fn place(&self, from: usize, to: usize, denied: bool) -> Option<Place> {
        let (mut said, mut no) = (["compila".to_owned(), "compila".to_owned()], denied);
        for at in from..to {
            let word = self.text(at);
            if self.denies(at) { no |= self.not_there(at); continue; }
            if word == "sino" { no = false; continue; }
            let name = (at..self.clause_end(at)).find(|&i| has(PLACES, self.text(i))).unwrap_or(at);
            said[usize::from(no || self.refuses(name))].push_str(&format!(" {}", match word { "aca" => "aqui", "compu" => "pc", _ => self.words[at].raw }));
            no = denied || no && !has(PLACES, word);
        }
        let named = |said: &str| match build_location::classify(said) {
            build_location::Destination::Local => Some(Place::Here),
            build_location::Destination::Cloud => Some(Place::Cloud),
            _ => None,
        };
        named(&said[0]).or_else(|| named(&said[1]).map(|place| if place == Place::Here { Place::Cloud } else { Place::Here }))
    }

    /// «Integra en main, mejor no», «olvídalo»: what was said before is taken back. «No, mejor en develop» says more.
    fn takes_back(&self, at: usize) -> bool {
        let end = self.clause_end(at);
        has(TAKEN_BACK, self.text(at)) && self.given()
            && (at + 1..end).all(|i| [TAKEN_BACK, OPENERS, ARTICLES, "eso esto todo nada se sabes mind hagas do todavia aun yet"].iter().any(|list| has(list, self.text(i))))
            && (self.words[end - 1].stops || !self.only_where(end, self.clause_end(end)))
    }

    /// «No en la nube», «ni en main».
    fn not_there(&self, at: usize) -> bool {
        let next = (at + 1..self.clause_end(at)).find(|&i| !has("se lo la quede queden queda sea vaya termine acabe llegue", self.text(i)));
        self.denies(at) && !self.words[at].ends && next.is_some_and(|next| [INTO, PLACES].iter().any(|list| has(list, self.text(next))))
    }

    /// Where the words about an act end: at the next thing that is said, and past a pause only while they go on saying where
    /// («integra todo, en develop»).
    fn tail(&self, act: &Act) -> usize {
        let next = self.cuts.iter().copied().filter(|&cut| cut > act.at && cut >= act.from).min().unwrap_or(self.words.len());
        // «Integra en develop y ya no compiles»: from «y» on it is about the next.
        let link = (act.from..next).rev().find(|&i| ![OPENERS, NOT, ITS].iter().any(|list| has(list, self.text(i))));
        let cut = link.filter(|&i| next < self.words.len() && has(LINKS, self.text(i))).unwrap_or(next);
        let mut to = if act.from > act.at && self.words[act.from - 1].ends { act.from } else { self.clause_end(act.from).min(cut) };
        let mut end = to;
        while end < cut {
            let from = end;
            end = self.clause_end(from).min(cut);
            if !self.only_where(from, end) { break; }
            if (from..end).any(|i| has(PLACES, self.text(i)) || branch(self.words[i].raw, self.branches).is_some()) || !self.targets(from, end, false).is_empty() { to = end; }
        }
        to
    }

    /// «En main solo el login», «la rama de pagos», «todo menos los temas»: an order joins its own work, and all of it. Nothing
    /// moves with a word that is not understood.
    fn part(&self, act: &Act) -> bool {
        let (tail, known) = (self.tail(act), [WORK, INTO, ARTICLES, OR, LINKS, OPENERS, GOES_ON, ITS, THEIRS, ENDS, SOME_DAY, "sino principal dont con sin cuidado romper resolviendo conflictos"]);
        let targets = self.targets(act.from, tail, false);
        let plain = |i: usize| known.iter().any(|list| has(list, self.text(i))) || self.text(i).parse::<usize>().is_ok() || has("ya romper", self.last(i)) || act.hold == Some(false) && has(WITH, self.text(i))
            || branch(self.words[i].raw, self.branches).is_some_and(|name| targets.iter().any(|(land, _)| *land == Land::Into(name.clone())));
        // «En develop y sube el volumen» goes on with something else, unless it is about them: «y yo te digo cuándo».
        let link = (act.from..tail).find(|&i| has("y e and", self.text(i)) && !has(INTO, self.text(i + 1))).unwrap_or(tail);
        // «En develop en vez de main».
        let mut said = (act.from..tail).take_while(|&i| !(has("vez lugar instead", self.text(i)) && has("de of", self.text(i + 1))));
        let moves = act.told == Told::Yes && act.hold != Some(true) && !targets.iter().any(|(land, _)| *land == Land::Apart);
        if moves && !said.all(|i| plain(i) || i > link && !has(MINE, self.text(i)) && !has(WITH, self.text(i))) { return true; }
        let to = self.cuts.iter().copied().filter(|&cut| cut > act.at && cut >= act.from).min().unwrap_or(self.words.len()).min(self.sentence_end(act.at));
        (act.from..to).any(|i| match self.text(i) {
            "solo" | "solamente" | "only" => has(ARTICLES, self.text(i + 1)) && self.text(i + 2) != "vez",
            "menos" | "excepto" | "salvo" | "except" => true,
            "agente" | "agent" => !has("cada each", self.text(i - 1)),
            word => has("primer primero primeros primera primeras segundo tercer tercero ultimo ultimos ultimas first second last", word) && (has(ARTICLES, self.text(i - 1)) || number(self.text(i - 1)).is_some()),
        })
    }

    /// Whether some words only say where: «no, mejor en la nube».
    fn only_where(&self, from: usize, to: usize) -> bool {
        self.words[from..to].iter().all(|word| word.plain && ([PLACES, INTO, ARTICLES, OR, OPENERS].iter().any(|list| has(list, &word.text))
            || has("perdon mentira todavia aun yet digo corrijo quise decir dicho equivoque sorry mean no sino pero este esta otro aparte propia nueva separada se quede queden queda sea vaya termine acabe llegue que bien virtual in this", &word.text) || branch(word.raw, self.branches).is_some()))
    }

    // ---- what waits --------------------------------------------------------------------------------------------------

    /// Gives each condition to the acts it is about.
    fn attach(&mut self) {
        for wait in std::mem::take(&mut self.waits) {
            let launch = |act: &Act| matches!(act.kind, Kind::Launch | Kind::Take);
            let (clause, end) = (self.clause(wait.at), if wait.when == When::Wrong { self.clause_end(wait.next.min(self.words.len() - 1)) } else { self.sentence_end(wait.at) });
            let find = |is: &dyn Fn(&Act) -> bool| -> Vec<usize> { (0..self.acts.len()).filter(|&i| is(&self.acts[i])).collect() };
            // Of the ones it can be about, the nearest: what comes after it, what its clause said, all that was said before, the rest.
            let near = |act: &Act| act.at >= clause && act.at < wait.at;
            let mut about = match wait.when {
                _ if !wait.named.is_empty() => find(&|act| wait.named.contains(&act.kind)),
                When::Yet => find(&|act| act.at >= clause && act.at < self.clause_end(wait.at) && act.told == Told::No),
                _ if wait.ahead => find(&|act| act.at >= wait.next && act.at < end),
                _ if wait.all => Vec::new(),
                _ => Some(find(&|act| near(act) && !launch(act))).filter(|found| !found.is_empty()).unwrap_or_else(|| find(&near)),
            };
            if wait.named.is_empty() && matches!(wait.when, When::Mine | When::Other | When::Free) {
                // «El login falla cuando la clave tiene ñ, lanza un agente» tells how it is, and not when.
                let told = wait.when == When::Other && (clause..wait.at).any(|i| ![OPENERS, LINKS, PREPOSITIONS, DETERMINERS, SOME_DAY, GOES_ON].iter().any(|list| has(list, self.text(i))));
                let tries: [&dyn Fn(&Act) -> bool; 3] = [&|act| act.at < wait.at && !launch(act), &|act| act.at < wait.at, &|act| act.at > wait.at && !told];
                for is in tries { if about.is_empty() { about = find(is); } }
            }
            let waits = match wait.when { When::Mine | When::Other => Some(true), When::Free => Some(false), _ => None };
            for &i in &about {
                let act = &mut self.acts[i];
                match wait.when {
                    _ if launch(act) => self.later |= wait.when != When::Free,
                    When::Yet => act.hold = Some(true),
                    When::Wrong => act.gone = true,
                    When::Ends => if act.told == Told::No && act.kind == Kind::Join { act.told = Told::Unsure; },
                    _ => if act.hold != Some(true) { act.hold = waits; },
                }
            }
            // Nothing else was said of it: «pregúntame antes de integrar». «Cuando vuelva» alone is of nothing.
            let Some(waits) = waits.filter(|_| wait.when != When::Other || !about.is_empty()) else { continue };
            let kinds = if wait.named.is_empty() && about.is_empty() { vec![Kind::Build, Kind::Join] } else { wait.named };
            for kind in kinds {
                // «Avísame antes de subirlo», when nothing is published, is about where it ends.
                let kind = if kind == Kind::Push && waits && about.is_empty() { Kind::Join } else { kind };
                if kind == Kind::Launch { self.later |= waits; } else if !about.iter().any(|&i| self.acts[i].kind == kind) { self.named.push((kind, waits)); }
            }
        }
    }
}

/// «Intégralos», and not «déjame».
fn carries(word: &str) -> bool { VERBS.iter().any(|(_, forms)| forms.iter().any(|verbs| stem(word, verbs).is_some_and(|rest| rest.contains('l') && !has("le les", rest)))) }

// ---- what it lets an order do ----------------------------------------------------------------------------------------

/// What the user tells Aether in `text`, without what they answer to nor what is pasted with it, when the chat could not tell.
fn own(text: &str, branches: &[String]) -> Option<String> {
    const SHOWN: &str = "texto mensaje correo email mail prompt brief plan documento nota log error readme articulo json issue ticket text message document";
    if text.chars().nth(LONGEST).is_some() { return None; }
    // What they answer to, and what was copied from a terminal.
    let text = text.lines().filter(|line| !line.trim_start().starts_with(['>', '›', '❯', '$'])).collect::<Vec<_>>().join("\n");
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let scan = |text: &str| { let words = read(text); let scan = Scan::new(&words, branches); (!scan.acts.is_empty() || !scan.named.is_empty(), scan.muted == Some(true), scan.void) };
    // «Saludos,\nJuan» ends a mail, and not what one tells Aether.
    let signed = lines.windows(2).any(|two| two[0].ends_with(',') && two.iter().all(|line| line.split(' ').count() < 4)
        && has("saludos atte atentamente gracias abrazos best regards thanks", &fold(two[0].split([' ', ',']).next().unwrap_or_default())));
    if signed || scan(&text).2 { return None; }
    // After «con esto:», «Login nuevo. Integra en main» is the task: a line is theirs by how it begins.
    let mut opened = false;
    let said: Vec<bool> = lines.iter().map(|line| {
        let first = if opened { line.split_inclusive(['.', ';']).next().unwrap_or(line) } else { line };
        opened |= line.ends_with(':');
        scan(first).0
    }).collect();
    // «Lee esto», «con este brief», «Juan me escribió:»: what comes after is not theirs. «Todo esto» can be what came before.
    let points = |at: usize| {
        let words: Vec<String> = read(lines[at]).into_iter().map(|word| word.text).collect();
        let cue = lines[at].replace("todo esto", "todo");
        scan(lines[at]).1 || backlog::instruction(&format!("{cue}\nx")) == Some(cue.as_str()) || words.windows(2).any(|two| has("este esta estos estas siguiente this following", &two[0]) && has(SHOWN, &two[1]))
            || !said[at] && words.last().is_some_and(|last| has("esto eso this", last)) && !words.iter().all(|word| has(LEADS, word))
    };
    let pasted = |line: &str| line.starts_with(['#', '|']) || line.len() > 2 && line.chars().all(|c| matches!(c, '-' | '=' | '_' | '*')) || line.starts_with("**") && line.trim_end_matches(':').ends_with("**");
    let end = (0..lines.len()).find_map(|at| if pasted(lines[at]) { Some(at) } else { points(at).then_some(at + 1) }).unwrap_or(lines.len());
    if end < lines.len() { return (end > 0).then(|| lines[..end].join("\n")); }
    // A request with its list of tasks, before or after it.
    if (1..lines.len()).all(|i| said[i] || is_item(lines[i]) || lines[i].ends_with('?')) { return Some(text); }
    // What it is for, and the request below.
    let from = said.iter().rposition(|said| !said).map_or(0, |at| at + 1);
    if !said[0] && from < lines.len() { return Some(lines[from..].join("\n")); }
    // «Lanza dos con esto:», what they do, and maybe the rest of the request.
    if let Some(opens) = lines.iter().position(|line| line.ends_with(':')).filter(|&at| said[at]) { return Some([&lines[..opens], &[lines[opens].trim_end_matches(':')], &lines[from.max(opens + 1)..]].concat().join("\n")); }
    backlog::instruction(&text).map(str::to_owned)
}

/// What a message lets an order do. `None` when it does not ask for one. `branches`: the ones of the project. Without any it
/// only tells whether it is an order: «déjalo en develop» is one before the project is known, and names no branch yet.
pub fn asked(text: &str, branches: &[String]) -> Option<Asked> {
    if branches.is_empty() {
        let found = asked(text, &["develop", "dev", "main", "master"].map(str::to_owned))?;
        return Some(Asked { land: if found.land == Land::Apart { Land::Apart } else { Land::Unsaid }, ..found });
    }
    let own = own(text, branches)?;
    let words = read(&own);
    let said = Scan::new(&words, branches);
    let yes = |kind: Kind| said.acts.iter().find(|act| act.kind == kind && act.told == Told::Yes && !act.gone);
    let (launch, takes) = (yes(Kind::Launch), yes(Kind::Take).is_some());
    if said.void || said.later || launch.is_none() && !takes { return None; }
    // «Lanza tres agentes en la nube» is for another machine, which has its own way.
    if launch.is_some_and(|act| has("en in on", said.text(act.from)) && (act.from..act.from + 3).any(|i| has("nube cloud vm maquina", said.text(i)))) { return None; }

    let waits = |kind: Kind| said.acts.iter().any(|act| act.kind == kind && act.hold == Some(true) && !act.gone) || said.named.contains(&(kind, true));
    let (mut joins, mut apart, mut targets, mut refused) = (said.named.contains(&(Kind::Join, true)), false, Vec::new(), Vec::new());
    let (mut build, mut no_build, mut checks, mut places) = (said.named.contains(&(Kind::Build, true)), false, false, Vec::new());
    for act in said.acts.iter().filter(|act| !act.gone) {
        // «No integres hasta que yo te diga» is a yes that waits.
        let (no, to) = (act.told == Told::No && act.hold != Some(true), said.tail(act));
        match act.kind {
            // Named, and nothing else: where it ends, or where it is built, is asked.
            Kind::Join if act.told == Told::Unsure || said.part(act) => joins = true,
            Kind::Build if act.told == Told::Unsure => build = true,
            Kind::Join => {
                let named = said.targets(act.from, to, no);
                // «No integres en main» says nothing of the other branches.
                apart |= no && !named.iter().any(|(land, _)| matches!(land, Land::Into(_)));
                joins |= !no;
                for (land, denied) in named { let list = if denied { &mut refused } else { &mut targets }; if !list.contains(&land) { list.push(land); } }
            }
            Kind::Build | Kind::Check => {
                let place = said.place(act.from, to, no);
                no_build |= no && act.kind == Kind::Build && place.is_none();
                build |= !no && act.kind == Kind::Build;
                checks |= !no && act.kind == Kind::Check;
                places.extend(place);
            }
            _ => {}
        }
    }
    apart |= said.keeps(Kind::Join);
    no_build |= said.keeps(Kind::Build);
    // «Integra en main. Mejor no toques main».
    targets.retain(|land| !refused.contains(land));
    places.dedup();
    let after = joins || build || checks || !targets.is_empty();
    if launch.is_some() && !after && !takes { return None; }
    let land = match &targets[..] { [only] if !apart => only.clone(), [] if apart => Land::Apart, _ => Land::Unsaid };
    let holds = [(Hold::Check, waits(Kind::Build) || waits(Kind::Check)), (Hold::Land, waits(Kind::Join))];
    Some(Asked {
        agents: launch.and_then(|act| said.hired(act)), land, build: build && !no_build, place: if let [only] = places[..] { Some(only) } else { None }, whole: launch.is_some() && after,
        holds: holds.into_iter().filter(|(_, waits)| *waits).map(|(hold, _)| hold).collect(),
        push: yes(Kind::Push).is_some_and(|act| act.hold != Some(true)) && !said.acts.iter().any(|act| act.kind == Kind::Push && act.told == Told::No),
    })
}

/// What a typed message changes in an order that is already going.
pub fn changes(text: &str, branches: &[String]) -> Changes {
    let mut changes = Changes::default();
    let Some(own) = own(text, branches) else { return changes };
    let words = read(&own);
    let said = Scan::new(&words, branches);
    // «Hazlo con tres agentes» is about new ones, and «cuando los tres agentes terminen» is not.
    let hires = (1..words.len()).any(|i| has(AGENTS, said.text(i)) && number(said.text(i - 1)).is_some() && (i < 2 || !has(ARTICLES, said.text(i - 2))));
    if hires || said.void || said.later && said.named.is_empty() || words.is_empty() || said.acts.iter().any(|act| matches!(act.kind, Kind::Launch | Kind::Take)) { return changes; }
    let (mut lands, mut places, mut holds, mut builds) = (Vec::new(), Vec::new(), said.named.clone(), Vec::new());
    let from = words.iter().position(|word| !has("lo quiero necesito prefiero hazlo usa todo", &word.text)).unwrap_or(0);
    let maybe = words.windows(2).any(|two| two[0].text == "lo" && two[1].text == "mejor");
    if said.acts.is_empty() && !maybe && !words.iter().any(|word| word.asks) && said.only_where(from, words.len()) {
        // «Mejor en la nube», «hazlo en main», «no en main».
        places.extend(said.place(0, words.len(), false));
        lands = said.targets(0, words.len(), false);
    }
    for act in said.acts.iter().filter(|act| !act.gone && act.told != Told::Unsure) {
        if act.kind == Kind::Join && said.part(act) { continue; }
        let (no, to) = (act.told == Told::No, said.tail(act));
        holds.extend(act.hold.map(|waits| (act.kind, waits)));
        // «No compiles todavía» is only a wait.
        if no && act.hold == Some(true) { continue; }
        let rest = || (act.from..to).map(|i| said.text(i));
        // «Integra nomás», «ya puedes integrar en main».
        let go = !no && ((said.begins(act.at)..act.at).any(|i| said.text(i) == "ya") || rest().any(|word| has("nomas ya altiro", word)) || (act.from..to).any(|i| said.text(i) == "no" && said.text(i + 1) == "mas"));
        match act.kind {
            Kind::Join => {
                let named = said.targets(act.from, to, no);
                if named.is_empty() && no { lands.push((Land::Apart, false)); }
                // «Intégralo cuando terminen» is a yes to what was waiting.
                if go || !no && named.is_empty() && rest().all(|word| [WORK, ARTICLES, OPENERS].iter().any(|list| has(list, word))) { holds.push((Kind::Join, false)); }
                lands.extend(named);
            }
            Kind::Build | Kind::Check => {
                let place = said.place(act.from, to, no);
                // «No compiles aquí, compila en la nube» builds.
                if act.kind == Kind::Build { builds.push((!no, place)); }
                places.extend(place);
                if go { holds.push((act.kind, false)); }
            }
            _ => {}
        }
    }
    if said.keeps(Kind::Join) { lands.push((Land::Apart, false)); }
    if said.keeps(Kind::Build) { builds.push((false, None)); }
    // «No en main», and not said where: it asks before it goes anywhere.
    let refused: Vec<Land> = lands.iter().filter(|(land, denied)| *denied && *land != Land::Apart).map(|(land, _)| land.clone()).collect();
    lands.retain(|(land, denied)| !denied && !refused.contains(land));
    if !refused.is_empty() && lands.is_empty() { holds.push((Kind::Join, true)); }
    lands.dedup();
    places.dedup();
    if let [(land, _)] = &lands[..] { changes.land = Some(land.clone()); }
    if let [place] = places[..] { changes.place = Some(place); }
    if !builds.is_empty() { changes.build = Some(builds.iter().any(|(yes, _)| *yes) && !builds.contains(&(false, None))); }
    for (hold, kinds) in [(Hold::Check, [Kind::Build, Kind::Check]), (Hold::Land, [Kind::Join; 2])] {
        let said = |waits: bool| holds.iter().any(|(kind, on)| kinds.contains(kind) && *on == waits);
        if said(true) || said(false) { changes.holds.push((hold, said(true))); }
    }
    changes
}

// ---- answers ---------------------------------------------------------------------------------------------------------

/// Order menus can offer more than three options. A quotation or a question is never a choice.
pub(super) fn choice(text: &str, options: &[String]) -> Option<usize> {
    if text.contains(['?', '¿', '>', '"', '\'', '«', '»', '“', '”', '`', '\n']) { return None; }
    let plain = fold(text.trim());
    let number = plain.strip_prefix("opcion ").or_else(|| plain.strip_prefix("la ")).unwrap_or(&plain);
    if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
        let index = number.parse::<usize>().ok()?.checked_sub(1)?;
        return (index < options.len()).then_some(index);
    }
    crate::aether::protocol::resolve_option_choice(text, options)
}

/// Words that add nothing to an answer.
const FILLER: &str = "si ok okay okey dale ya po bueno listo porfa porfavor por favor gracias bro y en a la el lo las los rama branch que sea mejor entonces compila compilalo \
    compilala dejalo dejala dejalos deja integralo integra ponlo todo opcion hazlo mi este esta tu nomas solo please into to the in on it";
const YEAH: &str = "si sip dale hazlo adelante ya ok okay okey oka vale claro obvio supuesto bueno listo yes yep";
const NO: &str = "no nop nope nunca tampoco not dont";
const APART: &str = "aparte ninguna separada propia su una otra rama en no";
const CLOUD: &str = "nube nuve vm cloud google";
const HERE: &str = "pc compu aqui aca local localmente computador equipo here";
/// Going on without checks and taking along what others did need these words: a yes is not enough.
const CHECKED: &str = "comprobar comprobarlo comprobacion comprobaciones prueba pruebas probar probarlo test tests testear verificar verificarlo validar checks checking testing";
const ALONG: &str = "llevalos llevalas llevatelos llevalo incluyelos incluyelas agregalos sumalos metelos take include bring";
const AGAIN: &str = "intentalo intenta reintenta reintentalo prueba retoma retomalo sigue continua insiste";
const LEFT: &str = "sin sigue dejalo saltalo saltatelo omitelo sacalo descartalo";

/// What a message answers to the questions of an order, each with its own. Empty when it says anything else: then it is a
/// message like any other, and the model reads it.
pub fn answers(text: &str, questions: &[&Question], branches: &[String]) -> Vec<Option<Reply>> {
    let none = || vec![None; questions.len()];
    let mut words = read(text.trim());
    // «Dale no más» is «dale nomás».
    if let [_, .., no, more] = &words[..] { if (no.text.as_str(), more.text.as_str()) == ("no", "mas") { words.truncate(words.len() - 2); } }
    if words.is_empty() || words.len() > 14 || text.contains(['?', '¿', '>']) { return none(); }
    // «Sí, mañana», «develop cuando yo te diga»: not now. A «si» that begins is a yes without its accent.
    let scan = Scan::new(&words, branches);
    let later = |i: usize| scan.some_day(i) || (i > 0 || words[i].text != "si") && scan.opens(i).is_some_and(|from| matches!(scan.condition(from, words.len()).0, When::Mine | When::Other));
    if (0..words.len()).any(later) { return none(); }
    if words.iter().any(|word| !word.plain) { return none(); }
    // «2», «la 2», or the option as it is written: only with one question could it be about that one.
    if let [asked] = questions {
        let same = |words: &[Word]| words.iter().map(|word| word.text.clone()).collect::<Vec<_>>();
        let at = choice(text, &asked.options).or_else(|| asked.options.iter().position(|option| same(&read(option)) == same(&words)));
        if let Some(at) = at { return vec![option(asked, at)]; }
    }
    let mut used = vec![false; words.len()];
    let ready = questions.iter().filter(|asked| asked.asks == Asks::GoAhead).count() == 1;
    let replies: Vec<Option<Reply>> = questions.iter().map(|asked| reply(asked, &words, branches, ready, &mut used)).collect();
    // All of it has to be an answer, or it is about something else.
    let all = words.iter().zip(&used).all(|(word, used)| *used || has(FILLER, &word.text));
    if all && replies.iter().any(Option::is_some) { replies } else { none() }
}

/// What choosing the option at `at` means: what it says, since a question does not always offer the same ones.
fn option(asked: &Question, at: usize) -> Option<Reply> {
    let label = asked.options.get(at)?;
    let says = |list: &str| read(label).iter().any(|word| has(list, &word.text));
    Some(match (asked.asks, at) {
        (Asks::Target, at) if at + 1 < asked.options.len() => Reply::Branch(label.clone()),
        (Asks::Place, _) if says(CLOUD) => Reply::Place(Place::Cloud),
        (Asks::Place, _) if says(HERE) => Reply::Place(Place::Here),
        (Asks::Unchecked, 0) => Reply::Unchecked,
        (Asks::Strays, 0) => Reply::Along,
        (Asks::GoAhead, 0) => Reply::GoAhead,
        (Asks::Target | Asks::Place | Asks::Unchecked | Asks::Strays | Asks::GoAhead, _) => Reply::Apart,
        (Asks::Trouble, 0) => Reply::Again(String::new()),
        (Asks::Trouble, 1) => Reply::Without,
        (Asks::Trouble | Asks::Agent, _) => return None,
    })
}

/// `ready`: only one question asks for a yes. `used`: the words that are part of an answer.
fn reply(asked: &Question, words: &[Word], branches: &[String], ready: bool, used: &mut [bool]) -> Option<Reply> {
    let any = |list: &str| words.iter().any(|word| has(list, &word.text));
    let torn = any(NO) && any("si sip dale hazlo adelante yes");
    let (no, own) = (any(NO), words.windows(2).any(|two| two[0].text == "su" && two[1].text == "rama"));
    let apart = own || any("aparte ninguna separada propia");
    let named: Vec<usize> = (0..words.len()).filter(|&at| branch(words[at].raw, branches).is_some()).collect();
    // «No en develop» and «develop no» name none; «no, en develop» does.
    let denied = |at: usize| words[..at].iter().any(|word| has(NOT, &word.text) && !word.ends) || words[at + 1..].iter().any(|word| has(NO, &word.text));
    let goes = match named[..] { [at] if !denied(at) => branch(words[at].raw, branches).map(Reply::Branch), _ => None };
    let (said, spent) = match asked.asks {
        Asks::Target if !named.is_empty() => (goes?, NO),
        Asks::Target => (apart.then_some(Reply::Apart)?, APART),
        Asks::Place => match (any(CLOUD), any(HERE)) {
            (true, false) if !no => (Reply::Place(Place::Cloud), CLOUD),
            (false, true) if !no => (Reply::Place(Place::Here), HERE),
            (false, false) if named.is_empty() && (no && !torn || own) && asked.options.iter().any(|option| option.contains("rama")) => (Reply::Apart, APART),
            _ => return None,
        },
        // What an agent asked can be answered with anything: the model sees whether the message is about that.
        Asks::Agent => return None,
        Asks::Strays | Asks::Unchecked if torn && !apart && named.is_empty() => return None,
        Asks::GoAhead => match (any(YEAH), no) {
            _ if !named.is_empty() => return None,
            _ if apart => (Reply::Apart, APART),
            (false, true) => (Reply::Apart, NO),
            (true, false) if ready => (Reply::GoAhead, YEAH),
            _ => return None,
        },
        Asks::Strays if !named.is_empty() => (goes?, NO),
        Asks::Strays if apart || no => (Reply::Apart, "no los lleves llevar aparte separada propia su rama"),
        Asks::Strays => (any(ALONG).then_some(Reply::Along)?, "llevalos llevalas llevatelos llevalo incluyelos incluyelas agregalos sumalos metelos take include bring them too tambien todos igual esos commits"),
        Asks::Unchecked => {
            let without = words.windows(2).position(|two| has("sin without", &two[0].text) && has(CHECKED, &two[1].text));
            if !named.is_empty() || no && without.is_some() { return None; }
            if let Some(at) = without { (used[at], used[at + 1]) = (true, true); }
            if apart || no { (Reply::Apart, APART) } else { (without.map(|_| Reply::Unchecked)?, "igual asi sigue continua pero") }
        }
        Asks::Trouble => {
            let from = words.iter().position(|word| !has(YEAH, &word.text))?;
            let (first, next) = (words[from].text.as_str(), words.get(from + 1).map_or("", |word| word.text.as_str()));
            let (about, leaves) = (read(&asked.text), read(asked.options.get(1)?));
            let again = words.len() == from + 2 && matches!((first, next), ("otra", "vez") | ("de", "nuevo"));
            if again || is(first, AGAIN) && !(first == "sigue" && has("sin igual", next)) {
                used.iter_mut().for_each(|word| *word = true);
                // What comes after «inténtalo de nuevo» is for whoever does it.
                let rest = (from + 1..words.len()).find(|&at| !has("de nuevo otra vez una ya por favor porfa", &words[at].text) && (words[at].text != "mas" || at + 1 < words.len()));
                return Some(Reply::Again(rest.map(|at| words[at..].iter().map(|word| word.raw).collect::<Vec<_>>().join(" ")).unwrap_or_default()));
            }
            // «Sigue sin ese», «acéptalo como está»: the option that leaves it, and nothing else.
            if !named.is_empty() || !has(LEFT, first) && leaves[0].text != first { return None; }
            for (i, word) in words.iter().enumerate() { used[i] |= about.iter().chain(&leaves).any(|one| one.text == word.text); }
            (Reply::Without, "sin sigue saltalo saltatelo omitelo sacalo descartalo ese esa eso agente su asi ahi")
        }
    };
    for (i, word) in words.iter().enumerate() { used[i] |= named.contains(&i) || has(spent, &word.text); }
    Some(said)
}

fn is(word: &str, verbs: &str) -> bool { stem(word, verbs).is_some() }

// ---- management ------------------------------------------------------------------------------------------------------

/// What the user does with the orders that are open, said without a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say { Pause, Resume, Cancel, How }

/// Which ones it is about. `Any`: one, without saying which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whom { All, One(String), Any }

const PAUSE: &str = "pausa pausas pauses pausar deten detienes detener frena frenar";
const RESUME: &str = "sigue sigues sigas seguir continua continuas continuar reanuda reanudas reanudes reanudar retoma retomas retomar";
const CANCEL: &str = "cancela cancelas canceles cancelar anula anulas anules anular aborta abortas abortar descarta descartas descartes descartar";
const HOW: &str = "como estado muestrame ver tal que";
/// Of no title in particular.
const COMMON: &str = "arreglar arregla corregir corrige mejorar mejora hacer haz agregar agrega crear crea cambiar cambia revisar revisa poner quitar actualizar implementar nuevo nueva nuevos nuevas \
    encargo encargos tarea tareas proyecto app cosa cosas claro y e o que no si fix add update new and or";

/// A short phrase about the orders themselves, with the ids and the titles of the open ones. Only phrases that name them, so
/// that no other «pausa» or «cancela» is taken from whoever it is for, and that say nothing else.
pub fn say(text: &str, titles: &[(String, String)]) -> Option<(Say, Whom)> {
    const BEFORE: &str = "el los mi mis este ese estos esos todos todo y e por favor porfa bro oye hola aether en como va van vas vamos esta estan quedo es cual estado del de ver muestrame dime dame con que tal quiero \
        necesito puedes podrias me te ya ahora ok dale si bueno mejor entonces";
    let words = read(text.trim());
    let word = |at: usize| words.get(at).map_or("", |word| word.text.as_str());
    if words.is_empty() || words.len() > 14 || text.contains('>') || words.iter().any(|word| has(NOT, &word.text)) { return None; }
    let noun = (0..words.len()).find(|&i| words[i].plain && (has("encargo encargos", word(i)) || word(i) == "lo" && has("de del", word(i + 1))));
    // «Pausa» alone can only be about the one that is open: whoever calls this sees whether that was the matter.
    if noun.is_none() && titles.len() != 1 { return None; }
    let at = noun.unwrap_or(words.len());
    let verb = |i: usize| [(PAUSE, Say::Pause), (RESUME, Say::Resume), (CANCEL, Say::Cancel)].into_iter().find(|(list, _)| is(word(i), list)).map(|(_, say)| say);
    let mut said: Vec<Say> = (0..at).filter_map(verb).collect();
    if said.is_empty() && (0..at).any(|i| has(HOW, word(i))) { said.push(Say::How); }
    let [say] = said[..] else { return None };
    if (0..at).any(|i| !has(BEFORE, word(i)) && verb(i).is_none()) { return None; }
    // «¿Cancela el encargo?» asks; «¿puedes cancelar el encargo?» and «¿cómo va?» do not.
    if words.iter().any(|word| word.asks) && say != Say::How && !(0..at).any(|i| has("puedes podrias me", word(i))) { return None; }
    let (all, whole) = (word(at) == "encargos", (at..words.len()).find(|&i| words[i].ends).unwrap_or(at));
    let rest: Vec<usize> = (at + 1..words.len()).filter(|&i| !has("ya ahora por favor porfa todos todo en marcha bro entero de del la el los las", word(i))).collect();
    if rest.is_empty() { return if word(at) == "lo" { None } else { Some((say, if all { Whom::All } else { Whom::Any })) }; }
    // «Cancela el encargo, claro» names none.
    if all || rest.iter().any(|&i| i > whole) || rest.iter().all(|&i| has(COMMON, word(i))) { return None; }
    let mut fits = titles.iter().filter(|(_, title)| { let title = read(title); rest.iter().all(|&i| title.iter().any(|one| alike(&one.text, word(i)))) });
    match (fits.next(), fits.next()) { (Some((id, _)), None) => Some((say, Whom::One(id.clone()))), _ => None }
}

/// «Tema» and «temas».
fn alike(a: &str, b: &str) -> bool { let (a, b) = if a.len() < b.len() { (a, b) } else { (b, a) }; b.strip_prefix(a).is_some_and(|rest| rest.is_empty() || a.len() > 2 && has("s es", rest)) }

/// The one open order that a message names with words of its title.
pub fn named<'a>(text: &str, titles: &'a [(String, String)]) -> Option<&'a str> {
    let words = read(text);
    let found: Vec<(&str, Vec<String>)> = titles.iter().map(|(id, title)| {
        let named = read(title).into_iter().map(|word| word.text).filter(|one| ![COMMON, DETERMINERS, PREPOSITIONS, AGENTS, ARTICLES].iter().any(|list| has(list, one)))
            .filter(|one| words.iter().any(|word| alike(&word.text, one))).collect();
        (id.as_str(), named)
    }).filter(|(_, named): &(&str, Vec<String>)| !named.is_empty()).collect();
    // «Los ajustes de la cuenta» is not «Ajustes del teclado».
    let mut best = found.iter().filter(|(id, named)| found.iter().all(|(other, less)| other == id || less.len() < named.len() && less.iter().all(|word| named.contains(word))));
    best.next().map(|(id, _)| *id)
}
