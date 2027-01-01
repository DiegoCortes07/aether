//! What the user's own words say about the jobs of the chat: whether they want to hear back (`FollowUp`), whether they are
//! against what goes on (`against`) and whether they go on with an order already given (`reading`). The host reads them from
//! the request alone: never from a tool argument, a promise the model already made, or a quoted task for an agent.
use crate::aether::{backlog::scan_quotes, context::work_state::fold, edit_distance, open_question};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FollowUp {
    pub(super) reply: bool,
    pub(super) ongoing: bool,
    pub(super) timer: bool,
}

/// What a message is for the orders of its conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// An order, or a question, of its own.
    Own,
    /// «No»: it answers the last question and asks for nothing.
    No,
    /// It only says to go on: «sí», «dale», «sigue con eso».
    GoOn,
    /// It completes what was asked for: «sí, en main», «intégrala», «las dos primeras».
    Adds,
}

const FILLERS: &str = "oye ey hey aether bro perdon disculpa bueno pues entonces eh ah uy ups ahora por favor porfa porfavor please";
const GO: &str = "si dale hazlo hazla hazlos hazlas hacelo adelante confirmo procede prosigue sigue sigan continua continue continuar reanuda \
    retoma retomalo exacto correcto acepto apruebo aprobado yes yep yeah sure proceed go";
const FINE: &str = "ok okay okey oki vale claro listo perfecto genial bien excelente va venga entendido gracias hola buenas buenos thanks great fine good cool";
/// A yes to «¿la integro?» besides `GO`.
const AGREES: &str = "ok okay okey oki vale claro listo perfecto genial bien excelente va venga integra integrala integralas integralo integralos igual igualmente";
/// Words that say nothing else next to a «sigue» or a «vale».
const PADDING: &str = "con eso esto asi ya por favor porfa porfavor bro todo toda lo que el la los las a de trabajo tarea encargo plan mismo muy \
    ambas ambos estabas haciendo trabajando avanzando te quedaste donde ibas tenias pendiente acuerdo entonces ahora me parece dias tardes noches tal muchas \
    ahead on please it that do with so much";
/// What joins a message to the one before it.
const ALSO: &str = "y e pero ademas tambien mejor luego despues and but also plus then";
/// What begins a few words that say how, where or how much, and never what: «en main», «con opus», «solo la primera».
const HOW: &str = "en a con sin desde hacia usando solo solamente todas todos menos in on with without only";
/// They hold the work to change it: «espera, mejor en develop».
const PAUSES: &str = "espera esperate espere wait aguanta momento";
/// Verbs that open an order of their own.
const ORDERS: &str = "abre actualiza agrega anade analiza aplica arma arranca arregla audita avisa avisame baja borra busca calcula cambia carga cierra clona \
    comenta compara compila comprueba construye consulta convierte copia corre corrige crea cuenta cuentame dame define delega descarga despacha despliega \
    dibuja dile dime disena documenta edita ejecuta elimina empieza empuja encarga encargate ensena ensename entra envia escribe explica explicame exporta extrae formatea \
    fusiona genera guarda haz hazme importa imprime informa inicia instala integra investiga junta lanza lee levanta limpia lista llama lleva manda mata mejora mergea mezcla \
    mide migra mira modifica monta mueve muestra muestrame ocupate optimiza ordena organiza pega pide planifica pon ponme prepara programa prueba publica pushea quita recompila \
    redacta refactoriza registra reemplaza reinicia reintenta renombra repara resuelve resume revisa sube sugiere traduce trae transcribe valida verifica visita \
    add analyze apply audit build change check clean clone close commit compare compile configure copy create debug delete deploy describe design \
    document download draft edit explain export find fix format generate get give import improve install integrate launch list look make merge move open \
    plan publish pull push read rebuild refactor remove rename replace restart revert review run save search send show start summarize sync tell test \
    translate update upload verify write";
/// Said of a stopped order, they take it up again.
const RESUMES: &str = "sigue sigan seguir continua continue continuar prosigue reanuda reanudalo retoma retomalo";
/// What goes with a «no» and names nothing: «claro que no», «por ahora no», «esa no». «Beta no» does.
const ONLY_NO: &str = "no que pues eso esto asi esa ese esas esos por ahora ya todavia aun hoy de momento mejor creo supuesto prefiero yo te lo dije digo la verdad \
    en realidad al final nada bro absolutamente definitivamente";
/// The same behind it: «no, todavía», «no, gracias bro».
const AFTER_NO: &str = "no todavia aun hoy ahora por de momento nada mas gracias bro thanks";
/// «Sus cambios», «esas ramas»: what the order before brought.
const ITS: &str = "su sus ese esa esos esas estos estas ambas ambos dichas dichos their those these both";
const BROUGHT: &str = "rama ramas cambio cambios trabajo trabajos commits resultado resultados agente agentes branch branches changes work results agents";
const ARTICLES: &str = "a al el la los las ese esa esos esas este esta estos estas todo todos todas mi mis tu tus dos ambos ambas";
/// What the chat leaves running, as the user names it.
const WORK: &str = "agente agentes integracion integraciones servidor servidores proceso procesos compilacion compilaciones build builds mision misiones \
    tarea tareas trabajo trabajos push publicacion subida despliegue deploy merge fusion prueba pruebas test tests lanzamiento ejecucion comando comandos \
    encargo encargos orden ordenes job jobs vm nube maquina descarga instalacion operacion entrega";
/// Against what goes on whatever comes after them.
const HALT: &str = "cancela cancelar cancelalo cancelala cancelalos cancelalas cancele canceles cancelen cancelas cancelamos cancelemos deten detente detener \
    detenerlo detenerla detenerlos detenerlas detenlo detenla detenlos detenlas detenga detengas detengan detienes detenemos detengamos aborta abortar abortalo \
    abortala abortas frena frenar frenalo frenala frenas aguanta suspende suspendelo suspendela interrumpe interrumpelo olvida olvidar olvidalo olvidala olvidalos \
    olvidalas olvidate olvidas olvides olvidemos paralo parala paralos paralas parale parar pararlo pararla pararlos pararlas pare pares paren paras paramos paremos \
    pausar pausalo pausala stop cancel abort halt pause forget nevermind";
/// Of those, what nobody says of how something is: «el botón cancela» tells it, «cancélalo» orders it.
const HALT_IT: &str = "cancelalo cancelala cancelalos cancelalas detente detenlo detenla detenlos detenlas abortalo abortala frenalo frenala paralo parala paralos \
    paralas olvidalo olvidala olvidalos olvidalas olvidate dejalo dejala";
/// What a «para» or an «espera» may be followed by and still mean «stop».
const HOLD: &[&str] = &["", "ya", "ahora", "ahora mismo", "todo", "todo eso", "todo ya", "eso", "esto", "aqui", "ahi", "un momento", "un momentito",
    "un segundo", "un rato", "un poco", "tantito", "por favor", "porfa", "bro", "por ahora", "de inmediato", "inmediatamente", "enseguida", "de una vez",
    "del todo", "por completo", "hasta aqui", "no", "now", "everything", "that", "it", "a moment", "a second", "please"];
/// After one of these «para» may still stop: «ok para», «dale para». After another yes it says for what: «listo para la integración».
const CALLS: &str = "si dale ok okay okey oki vale claro hola gracias venga";
/// What the user forbids with «no …», said of the work itself.
const ACTS: &str = "sigas continues prosigas hagas integres fusiones mergees mezcles lances compiles publiques subas pushees empujes despliegues envies mandes \
    ejecutes corras empieces comiences inicies arranques avances procedas instales borres elimines toques programes crees quiero necesito \
    seguir continuar hacerlo hacerla integrar integrarla integrarlas integrarlo integrarlos fusionar fusionarla fusionarlas mergear mezclar";
const ACTS_ENGLISH: &str = "do go continue proceed merge integrate build push publish launch start run deploy send";
/// Of those, what brings a branch in, which a schedule does by itself.
const INTEGRATES: &str = "integres fusiones mergees mezcles integrar integrarla integrarlas integrarlo integrarlos fusionar fusionarla fusionarlas mergear mezclar";
/// The steps that take something out of this PC, which nothing that waits does by itself, and the other ones with a name.
const PUBLISHES: &str = "publiques publicar subas subir pushees pushear empujes empujar despliegues desplegar push deploy despliegue publicacion";
const STEPS: &str = "compiles compilar compilacion build lances lanzar ejecutes ejecutar corras correr instales instalar borres borrar elimines eliminar crees crear";
/// After «ya no» it tells how something is: nobody asks to stop.
const STATES: &str = "falla fallan da dan sale salen hay aparece aparecen pasa esta estan es son tiene tengo funciona carga arranca marca muestra responde se";
/// Unless one of these comes next: «ya no es necesario», «ya no tiene sentido», «ya no hay que hacerlo».
const UNNEEDED: &str = "necesario necesaria necesarios necesarias sentido caso que necesidad necesita necesitan requiere ocupa quiere buena urgente importante tiempo";
/// Said after an order, only these stop what goes on: «integra alfa, no hagas push» is how.
const STOPS_LATER: &[&str] = &["cancela", "cancelalo", "cancelala", "cancelalos", "cancelalas", "cancela todo", "cancela eso", "cancela ya", "detente", "detente ya",
    "detenlo", "detenla", "detenlos", "detenlas", "deten todo", "deten eso", "para ya", "para todo", "para eso", "paralo", "parala", "paralos", "paralas", "olvidalo",
    "olvidala", "olvida eso", "no sigas", "no sigas con eso", "no lo hagas", "no la hagas", "ya no", "ya no lo hagas", "mejor no", "stop", "stop it", "cancel it",
    "cancel that", "cancel everything", "forget it", "never mind"];
/// What goes with the words that stop and says nothing else (`says_no_more`).
const AROUND: &str = "no ya mejor es hay se tiene hace hacen falta nada todavia aun hoy manana luego despues aqui ahi al yo avise diga confirme mi aviso \
    confirmacion respuesta momento momentito segundo rato poco minuto un una rama ramas que para pausa alto espera esperate espere deja dejalo dejala dejamos \
    dejemos basta wait leave never mind everything don't dont not now";
/// A wish of theirs, which may bring what stops as an infinitive: «quiero parar», «prefiero que no integres».
const WISHES: [&[&str]; 11] = [&["quiero"], &["quisiera"], &["necesito"], &["vamos", "a"], &["tenemos", "que"], &["debemos"], &["me", "gustaria"],
    &["prefiero", "que"], &["prefiero"], &["preferiria", "que"], &["preferiria"]];
/// What may go before a «no», a «mejor» or a «ya»: «todavía no la integres», «creo que ya no hace falta».
const HEDGES: [&[&str]; 9] = [&["todavia"], &["aun"], &["hoy"], &["de", "momento"], &["el", "momento"], &["al", "final"], &["creo", "que"],
    &["la", "verdad"], &["en", "realidad"]];
/// Longer than this, a message says what it wants by itself.
const SHORT: usize = 12;
/// The same for one that only follows a question of AETHER's.
const REPLY: usize = 8;

fn has(list: &str, word: &str) -> bool { list.split_ascii_whitespace().any(|one| one == word) }

/// `text` folded and without what it quotes, which is somebody else's.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    scan_quotes(text, |_, c, outside| plain.push(if outside { c } else { ' ' }));
    fold(&plain)
}

/// The words of `text`. «Nooo» and «paraaa» are the same ones, said louder.
fn words(text: &str) -> Vec<&str> {
    fn once(word: &str) -> &str {
        let Some(last) = word.chars().last().filter(|last| "aeiou".contains(*last)) else { return word };
        let end = word.trim_end_matches(last).len() + 1;
        if word.len() > end + 1 || word == "noo" { &word[..end] } else { word }
    }
    text.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|word| !word.is_empty()).map(once).collect()
}

/// How many words go before the verb they belong to: «lo», «me lo».
fn pronouns(words: &[&str]) -> usize { words.iter().take_while(|word| has("lo la los las le les me te se nos", word)).count() }

/// `words` from the first one that says something.
fn head<'a, 'w>(words: &'a [&'w str]) -> &'a [&'w str] { &words[words.iter().take_while(|word| has(FILLERS, word)).count()..] }

/// The clauses of `plain`, and whether each is part of a question.
fn clauses(plain: &str) -> impl Iterator<Item = (&str, bool)> {
    plain.split_inclusive(['.', ';', '!', '?', '\n', ',', ':']).flat_map(|part| {
        let asks = part.contains(['¿', '?']);
        part.split(" y ").flat_map(|s| s.split(" e ")).flat_map(|s| s.split(" and ")).map(move |clause| (clause, asks))
    })
}

/// What a request worded as a question or as a wish really asks for: «¿puedes parar?», «quiero que canceles».
fn politely<'a, 'w>(words: &'a [&'w str]) -> Option<&'a [&'w str]> {
    const WAYS: [&[&str]; 15] = [&["puedes"], &["podrias"], &["podes"], &["me", "puedes"], &["me", "podrias"], &["quiero", "que"], &["necesito", "que"],
        &["hay", "que"], &["tienes", "que"], &["debes"], &["can", "you"], &["could", "you"], &["would", "you"], &["will", "you"], &["i", "want", "you", "to"]];
    WAYS.iter().find_map(|way| words.strip_prefix(*way))
}

impl FollowUp {
    pub(super) fn requested(text: &str) -> Self {
        let mut requested = Self::default();
        let plain = plain(text);
        // One message can ask for an agent's reply AND a separate timed reminder.
        for (clause, asks) in clauses(&plain) {
            let words = words(clause);
            // «Cuando terminen integra sus ramas sin hacer push»: a limit to the step does not take it back.
            let words = match words.iter().position(|word| has("no sin nunca don't never not without", word)) {
                Some(at) if words[..at].iter().any(|word| has(ORDERS, word) || points_back(word)) => &words[..at],
                Some(_) => continue,
                None => &words[..],
            };
            let any = |choices: &[&str]| words.iter().any(|word| choices.contains(word));
            if words.is_empty() { continue; }
            let line = format!(" {} ", words.join(" "));
            let says = |phrases: &[&str]| phrases.iter().any(|s| line.contains(s));
            if says(&[" mantenme al tanto ", " mantenme informado ", " mantenme al dia ", " keep me posted ", " keep me updated "]) {
                requested.ongoing = true;
                requested.reply = true;
                continue;
            }
            let notify = any(&["avisame", "notificame", "informame"]) || says(&[" me avisas ", " let me know ", " notify me "]);
            let delay = says(&[" en un rato ", " mas tarde ", " later ", " a las "])
                || any(&["en", "in", "after", "within", "dentro", "espera", "wait"])
                    && any(&["min", "mins", "minuto", "minutos", "minute", "minutes", "hora", "horas", "hour", "hours"]);
            // A timed reminder is not also a request for a message on delivery or completion.
            if delay && (notify || any(&["mira", "revisa", "comprueba", "consulta", "dime", "recuerdame", "espera",
                "check", "remind", "wait"]) || says(&[" vuelve a revisar ", " vuelve a comprobar "])) {
                requested.timer = true;
            }
            // “Inform me” can mean right now. Look for the future event, not just the verb.
            let ends = any(&["termine", "terminen", "acabe", "acaben", "finalice", "finalicen", "responda", "respondan", "conteste", "contesten",
                "falle", "fallen", "llegue", "lleguen"])
                || says(&[" al terminar ", " al acabar ", " al finalizar ", " este listo ", " este lista ", " esten listos ", " esten listas ",
                    " haya terminado ", " hayan terminado ", " haya acabado ", " hayan acabado "]);
            let ends_english = says(&[" finish ", " finishes ", " finished ", " done ", " ready ", " replies ", " reply "]);
            let event = ends || says(&[" al final ", " en cuanto ", " de su respuesta ", " que responde ", " que contesta ",
                " when done ", " when it finishes ", " when the agent finishes ", " when it replies ", " once it ", " upon completion "]);
            // «Integra sus cambios cuando terminen»: the step hangs from their end, so somebody has to come back for it.
            let hangs = ends && says(&[" cuando ", " en cuanto ", " una vez que ", " apenas ", " tan pronto ", " hasta que ", " despues de que ",
                    " luego de que ", " al terminar ", " al acabar ", " al finalizar "])
                || ends_english && says(&[" when they ", " when both ", " when all ", " when the ", " when it ", " once ", " as soon as ", " after they ", " after it ",
                    " after the ", " after both ", " until "]);
            requested.reply |= (event && (notify || any(&["dime", "cuentame"]) || says(&[" tell me "])))
                || hangs && (!asks || politely(head(words)).is_some())
                || matches!(line.trim(), "avisame" | "notificame" | "notify me")
                || says(&[
                    " avisame que dice ", " avisame si ",
                    " espera su respuesta ", " espera a que ", " espera al agente ", " quedate pendiente ",
                    " wait for the agent ", " wait for its reply ", " wait for a reply ",
                ]);
        }
        requested
    }
}

/// How far a clause goes against the work.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    No,
    /// «No hagas push», «no compiles»: a step, by its name.
    Step,
    Work,
}

/// Whether a message may be against what goes on in its conversation: «cancela», «para», «ya no hace falta», «no sigas». Its
/// first clause decides, or a later one that says nothing else. In doubt it is: the price is one question, and of the
/// opposite mistake a step they had stopped. «Para» is also a preposition and «espera» may ask to wait for somebody.
pub(super) fn against(text: &str) -> bool { stops(text).iter().any(|stop| *stop != Stop::No) }

/// What they picked or wrote to answer something, one in each line, is for the order that asked. None when one of them ends
/// it: «cancelar», «no integrar». «No hace falta», «dejarlo así» or «esperar» are a «no» to that alone, «no compilar» says
/// how, «alto» how much, and «para esta tarea» for what.
pub(super) fn answered(text: &str) -> Option<Reading> {
    let mut whole = if text.trim().is_empty() { Reading::GoOn } else { Reading::No };
    for one in text.lines().filter(|one| !one.trim().is_empty()) {
        let plain = plain(one);
        let all = words(&plain);
        let names = |list: &str| all.iter().any(|word| has(list, word));
        let stops = stops(one);
        let works = !stops.is_empty() && stops.iter().all(|stop| *stop == Stop::Work);
        let holds = matches!(head(&all), ["no", "hacer", "nada"]) || matches!(head(&all), ["para", rest @ ..] if HOLD.contains(&rest.join(" ").as_str()));
        if stops.contains(&Stop::Work) && (holds || names(HALT) || all.contains(&"no") && names(ACTS)) { return None; }
        match reading(one, true) {
            Reading::No => {}
            _ if works && !matches!(head(&all), ["alto"] | ["para", ..]) => {}
            Reading::GoOn => if whole == Reading::No { whole = Reading::GoOn },
            Reading::Adds | Reading::Own => whole = Reading::Adds,
        }
    }
    Some(whole)
}

/// The same, when it says nothing more: no order of its own comes of it.
pub(super) fn only_against(text: &str) -> bool {
    let said = stops(text);
    !said.is_empty() && !said.contains(&Stop::No)
}

/// How each clause that says something goes against the work.
fn stops(text: &str) -> Vec<Stop> {
    let plain = plain(text);
    let clauses: Vec<_> = clauses(&plain).map(|(clause, asks)| (words(clause), asks)).filter(|(words, _)| !words.is_empty()).collect();
    // Without its accent «si cancela el usuario, …» is a condition, and «si cancela» alone a yes.
    let accented = words(&text.to_lowercase()).contains(&"sí");
    let (mut said, mut agreed, mut ordered, mut hangs, mut once) = (Vec::new(), false, false, false, false);
    for (all, asks) in &clauses {
        // «No, para», «ok cancela», «sí, pero no hagas push»: the answer goes before what they say.
        let (mut words, mut answer, mut but) = (head(all), "", false);
        loop {
            words = head(match words {
                ["y" | "and", rest @ ..] if !rest.is_empty() => rest,
                ["pero" | "but", rest @ ..] if !rest.is_empty() => { but = true; rest }
                [one, rest @ ..] if !rest.is_empty() && (has(FINE, one) || has(GO, one) && (*one != "si" || accented || clauses.len() == 1)) => { answer = one; rest }
                _ => break,
            });
        }
        if words.iter().all(|word| matches!(*word, "no" | "mira") || has(FINE, word) || has(GO, word)) {
            agreed |= !answer.is_empty() || words.iter().any(|word| has(FINE, word) || has(GO, word));
            continue;
        }
        agreed |= !answer.is_empty();
        let line = words.join(" ");
        // «Listo para la integración», «hazlo para ya»: there it says for what, or for when.
        let what_for = words[0] == "para" && words.len() > 1 && !answer.is_empty() && !has(CALLS, answer) && !(has(FINE, answer) && HOLD.contains(&&line[5..]));
        let condition = answer == "si" && !accented && !says_no_more(words);
        // A yes with a limit to what leaves this PC is no doubt.
        let limit = but && agreed && forbids(words, PUBLISHES, true);
        let orders = gives_an_order(words);
        let stop = if what_for || condition || limit { false }
            else if !said.contains(&Stop::No) { halts(words, *asks) || !*asks && !orders && ends_against(words) }
            // «Si algo falla, detente» says what to do then. «Cuando terminen, no las integres» stops it now.
            else if *asks || hangs || once && !words.contains(&"no") { false }
            else if ordered { STOPS_LATER.contains(&line.as_str()) || words.iter().any(|word| has(INTEGRATES, word)) && halts(words, false) && says_no_more(words) }
            // «… tres opciones: pagar, guardar, cancelar».
            else { !orders && (!(has(HALT, words[0]) && words[0].ends_with('r')) && alone(words) || ends_against(words)) };
        said.push(if !stop { Stop::No } else if forbids(words, PUBLISHES, agreed) || forbids(words, STEPS, agreed) { Stop::Step } else { Stop::Work });
        ordered |= !stop && orders;
        hangs |= all.iter().any(|word| matches!(*word, "if" | "unless")) || !accented && all[..all.len() - 1].contains(&"si");
        once |= all.iter().any(|word| matches!(*word, "cuando" | "hasta" | "when" | "until"));
    }
    said
}

/// A clause that tells to do something: a «no» after it says how.
fn gives_an_order(words: &[&str]) -> bool {
    let Some(first) = words.first() else { return false };
    has(ORDERS, first) || matches!(*first, "quiero" | "necesito" | "quisiera") || politely(words).is_some()
        || (has(HOW, first) || has(ALSO, first) || matches!(*first, "para" | "de" | "primero"))
            && words.windows(2).any(|two| has(ORDERS, two[1]) && !has(ARTICLES, two[0]))
}

/// A clause that stops and says nothing else. Next to what a message tells, «no hagas el menú tan grande» is about that; of
/// «no integres beta», whatever it names, only the work can be meant.
fn alone(words: &[&str]) -> bool {
    let by_name = words.iter().position(|word| has("integres fusiones mergees mezcles lances compiles publiques pushees despliegues", word));
    halts(words, false) && says_no_more(&words[..by_name.unwrap_or(words.len())])
}

fn says_no_more(words: &[&str]) -> bool {
    words.iter().all(|word| [AROUND, UNNEEDED, HALT, ACTS, ACTS_ENGLISH, WORK, ARTICLES, PADDING, FILLERS].iter().any(|list| has(list, word)))
}

/// «La rama está mal no la integres», «me equivoqué cancélalo», «alfa no la integres»: who types without commas says it at the
/// end. «El botón no cancela» and «el agente no para» tell how something is.
fn ends_against(words: &[&str]) -> bool {
    if words.iter().any(|word| matches!(*word, "si" | "if" | "unless")) { return false; }
    (words.len().saturating_sub(SHORT).max(1)..words.len()).any(|at| {
        let orders = match &words[at..] {
            ["no", next, ..] => !has(HALT, next) && !matches!(*next, "para" | "espera" | "deja"),
            ["mejor", "no", ..] => words[at - 1] != "lo",
            ["ya", "no", ..] => true,
            ["cancela" | "deten", rest @ ..] => names_work(rest),
            [one, ..] => has(HALT_IT, one),
            [] => false,
        };
        orders && alone(&words[at..])
    })
}

fn halts(words: &[&str], asks: bool) -> bool {
    // «¿Lo puedes cancelar?», «¿me cancelas eso?».
    let verb = &words[pronouns(words)..];
    let wish = politely(words).or_else(|| politely(verb)).or_else(|| has("cancelas paras detienes frenas abortas olvidas", verb.first()?).then_some(verb));
    // «¿Hay que cancelar?» only asks.
    if asks && (wish.is_none() || matches!(words, ["hay" | "tienes" | "debes", ..])) { return false; }
    let wants = if wish.is_none() { WISHES.iter().find_map(|way| words.strip_prefix(*way)) } else { None };
    // Said like this it has to name the work: «vamos a parar en la versión 2», «no cancela el pedido».
    let mut strict = wants.is_some();
    let mut words = wish.or(wants).unwrap_or(words);
    // «Mejor para», «ya déjalo», «no no para»; «no para de fallar» tells how it goes.
    while let [first, next, ..] = words {
        let hedge = HEDGES.iter().find_map(|way| words.strip_prefix(*way)).filter(|rest| matches!(rest, ["no" | "mejor" | "ya", ..]));
        if let Some(rest) = hedge { words = rest; continue; }
        let no = *first == "no" && (*next == "no" || matches!(*next, "mejor" | "ya" | "para" | "espera" | "deten" | "detente" | "cancela" | "cancelalo" | "deja" | "dejalo"
            | "olvida" | "olvidalo") && words.get(2) != Some(&"de"));
        if !no && (!matches!(*first, "mejor" | "ya") || *next == "no") { break; }
        strict |= no && *next != "no";
        words = &words[1..];
    }
    let (whom, words) = words.split_at(pronouns(words));
    let Some((first, rest)) = words.split_first() else { return false };
    let line = rest.join(" ");
    let starts = |ways: &[&str]| ways.iter().any(|way| line.starts_with(way));
    let holds = HOLD.contains(&line.as_str());
    // «Quiero que te detengas», «mejor lo dejamos ahí»; «la deja lenta» orders nothing.
    if !whom.is_empty() {
        return has(HALT, first) && (holds || names_work(rest))
            || has("dejamos dejemos dejas dejes deje", first) && (holds || starts(&["ahi", "asi", "para ", "por hoy", "por ahora"]));
    }
    match *first {
        "para" | "pausa" | "alto" => holds || *first != "alto" && wants.is_none()
            && (names_work(rest) || line.starts_with("de ") && rest.get(1).is_some_and(|word| word.ends_with('r'))),
        "espera" | "esperate" | "espere" | "esperar" | "esperamos" | "esperemos" | "wait" => holds
            || starts(&["a que yo ", "que yo ", "hasta que yo ", "mi ", "until i ", "for me"])
            || rest.windows(2).any(|two| two[0] == "te" && matches!(two[1], "diga" | "digo" | "avise" | "aviso" | "confirme" | "confirmo" | "de" | "escriba" | "indique")),
        "deja" | "dejalo" | "dejala" | "dejalos" | "dejalas" | "dejar" | "dejarlo" | "dejarla" | "dejes" | "dejemoslo" | "dejemosla" => holds || names_work(rest) && ends_there(rest)
            || matches!(line.as_str(), "asi" | "estar" | "quieto" | "quieta") || starts(&["de ", "para ", "por ahora", "por hoy", "asi ", "eso para ", "eso por ", "eso asi",
                "todo asi", "todo para ", "todo como ", "lo que estas", "lo que estes", "lo que haces", "lo que estabas", "lo que ibas"])
            // «Deja lo de la integración»; «deja lo de la cabecera como está» is about how it looks.
            || starts(&["lo de ", "lo del "]) && rest.len() < 6 && !rest.iter().any(|word| matches!(*word, "como" | "en" | "con")),
        "leave" => matches!(line.as_str(), "it" | "that" | "it there" | "it alone" | "that alone"),
        "basta" => rest.first() != Some(&"con"),
        "ya" => rest.first() == Some(&"no") && (!rest.get(1).is_some_and(|word| has(STATES, word)) || rest.iter().skip(2).take(3).any(|word| has(UNNEEDED, word))),
        "mejor" => rest.first() == Some(&"no"),
        // «No sigas», «no lo hagas», «no hace falta», «no merge».
        "no" => match &rest[pronouns(rest)..] {
            ["hace" | "hacen", "falta", ..] | ["es", "necesario" | "necesaria" | "necesarios" | "necesarias", ..] | ["hacer", "nada", ..] | ["push" | "merge" | "deploy", ..] => true,
            [word, ..] => has(ACTS, word),
            [] => false,
        },
        "never" => line.starts_with("mind"),
        "hold" => starts(&["on", "off"]),
        "don't" | "dont" => rest.first().is_none_or(|word| has(ACTS_ENGLISH, word)),
        "do" => rest.first() == Some(&"not") && rest.get(1).is_none_or(|word| has(ACTS_ENGLISH, word)),
        word => (has(HALT, word) || mistyped(word)) && (!strict || holds || names_work(rest)),
    }
}

/// «Cansela», «canceal», «detnte». «Detecté un error» only tells it.
fn mistyped(word: &str) -> bool {
    let letters = |word: &str| { let mut all: Vec<char> = word.chars().collect(); all.sort_unstable(); all };
    word.chars().count() > 5 && word != "detecte"
        && ["cancela", "cancelalo", "cancelala", "detente", "olvidalo"].iter().any(|one| edit_distance(word, one) < 2 || letters(word) == letters(one))
}

/// «No publiques», «todavía no hagas push», «no hace falta que compiles»: whether all it forbids is one of `steps`, by its
/// name. «No lo publiques» is about the work itself, unless they had just `agreed` to it.
fn forbids(words: &[&str], steps: &str, agreed: bool) -> bool {
    const NEEDLESS: [&[&str]; 5] = [&["hace", "falta"], &["es", "necesario"], &["es", "necesaria"], &["quiero"], &["necesito"]];
    let before = words.iter().take_while(|word| **word != "no").count();
    let Some(rest) = words.get(before + 1..) else { return false };
    let rest = match NEEDLESS.iter().find_map(|way| rest.strip_prefix(*way)) {
        Some(["que", rest @ ..]) => rest,
        Some(rest) => &rest[rest.iter().take_while(|word| has(ARTICLES, word)).count()..],
        None => rest,
    };
    let rest = if agreed { &rest[pronouns(rest)..] } else { rest };
    !words[..before].iter().any(|word| has(HALT, word)) && !rest.iter().any(|word| has(INTEGRATES, word)) && match rest {
        ["hagas" | "hacer", rest @ ..] => rest.iter().any(|word| has(steps, word)),
        [step, ..] => has(steps, step),
        [] => false,
    }
}

/// «… la integración», «… a los agentes»: what it stops, and not what a step is for («para el servidor usa otro puerto»).
fn names_work(rest: &[&str]) -> bool {
    let named = rest.iter().take_while(|word| has(ARTICLES, word)).count();
    named > 0 && rest.get(named).is_some_and(|word| has(WORK, word)) && !rest[named + 1..].iter().any(|word| has(ORDERS, word) || matches!(*word, "usa" | "use"))
}

/// «Deja la integración para mañana» stops it; «deja el servidor encendido» does not.
fn ends_there(rest: &[&str]) -> bool {
    let named = rest.iter().take_while(|word| has(ARTICLES, word)).count();
    rest.get(named + 1).is_none_or(|word| matches!(*word, "para" | "por" | "asi" | "ya" | "ahi"))
}

/// Whether a message only asks, with or without its marks: it does not take the place of the order it is about. A request
/// worded as a question is one («¿puedes integrarlas?»).
pub(super) fn only_asks(text: &str) -> bool {
    let plain = plain(text);
    let mut asked = false;
    for sentence in plain.split_inclusive(['.', '!', ';', '\n', '?']) {
        let (told, question) = match sentence.find('¿') {
            Some(at) => sentence.split_at(at),
            None if sentence.ends_with('?') => ("", sentence),
            None => (sentence, ""),
        };
        let told = words(told);
        let told = head(&told);
        let told = match told { ["dime" | "cuentame" | "sabes" | "explicame", rest @ ..] | ["tell", "me", rest @ ..] => rest, _ => told };
        if !told.is_empty() && !asks_bare(told) { return false; }
        let question = words(question);
        if politely(head(&question)).is_some() { return false; }
        asked |= !told.is_empty() || !question.is_empty();
    }
    asked
}

/// A question without its marks: «como va», «que falta», «ya termino», «estado».
fn asks_bare(words: &[&str]) -> bool {
    open_question::asks(&words.join(" ")) || match words {
        ["estado" | "status" | "progreso" | "novedades"] => true,
        ["que", next, ..] => has("falta faltan paso pasa hora hay tal hiciste hace haces estas esta dice dijo queda sigue significa es son modelo rama ramas errores", next),
        ["ya", next, ..] => has("termino terminaron quedo esta estan acabo acabaron funciona", next),
        ["hay", next, ..] => *next != "que",
        ["what" | "how" | "when" | "who" | "where" | "why" | "which", ..] => true,
        _ => false,
    }
}

/// What `text` is for the orders of its conversation; `asked`: AETHER had just asked something, and a few words that are no
/// order by themselves answer it.
pub(super) fn reading(text: &str, asked: bool) -> Reading {
    let folded = fold(text);
    let all = words(&folded);
    let words = head(&all);
    let question = text.contains(['¿', '?']);
    let denies = !question && words.last() == Some(&"no");
    let only_no = match words {
        // «¿Por qué no?», without its marks.
        _ if matches!(all[..], ["por", "que", ..]) => false,
        ["no" | "nop" | "nope" | "nah" | "nel" | "nada" | "negativo" | "ninguno" | "ninguna" | "nunca", rest @ ..] if rest.iter().all(|word| has(AFTER_NO, word)) => !question,
        _ => denies && words.iter().all(|word| has(ONLY_NO, word) || has(FINE, word)),
    };
    if only_no { return Reading::No; }
    if !question && words.iter().any(|word| has(GO, word) || has(FINE, word))
        && words.iter().all(|word| has(GO, word) || has(FINE, word) || has(PADDING, word)) { return Reading::GoOn; }
    // «No, mejor en develop» corrects it: what counts is what comes after.
    let words = match words { ["no", rest @ ..] => rest, _ => words };
    let Some(first) = words.first() else { return Reading::Own };
    if (*first == "si" && is_yes(&folded, text, words) || *first != "si" && has(GO, first)) && words.len() <= 3 * SHORT { return Reading::Adds; }
    // «Quiero que lances otro» is no answer to what was asked.
    if question || politely(words).is_some() { return Reading::Own; }
    let short = words.len() <= SHORT;
    // «Lanza dos agentes e integra sus cambios» brings them itself.
    let brings = |before: &[&str]| before.iter().skip_while(|word| !has(ORDERS, word)).any(|word| has(BROUGHT, word));
    let its = words.len() <= 2 * SHORT && words.windows(2).position(|two| has(ITS, two[0]) && has(BROUGHT, two[1])).is_some_and(|at| !brings(&words[..at]));
    let orders = words.iter().any(|word| has(ORDERS, word));
    // «Ya lo arreglé, sigue».
    let goes = words.len() <= 2 * SHORT && !has(ORDERS, first) && clauses(&folded).last().is_some_and(|(clause, _)| {
        let last = self::words(clause);
        last.iter().any(|word| has(RESUMES, word)) && last.iter().all(|word| has(GO, word) || has(PADDING, word))
    });
    // «Alfa sí, beta no», «en main no»: a part of it that they take back.
    let adds = its || goes || short && (denies && !has(ORDERS, first) || has(FINE, first) && !orders || points_back(first)
            // «Si está lista, intégrala»; «el botón falla, arréglalo» is about something else.
            || (asked && !has(ORDERS, first) || matches!(*first, "si" | "cuando" | "if" | "when")) && words.iter().any(|word| points_back(word)))
        || has(ALSO, first) && words.len() <= 2 * SHORT
        || words.len() <= REPLY && (asked || has(HOW, first)) && !has(ORDERS, first)
            && !clauses(&folded).next().is_some_and(|(clause, _)| self::words(clause).iter().any(|word| has(ORDERS, word) && *word != "lista"));
    if adds { Reading::Adds } else { Reading::Own }
}

/// Whether it takes up again what they had stopped: «sigue», «continúa con eso». A «sí» only answers what was asked since.
pub(super) fn resumes(text: &str) -> bool {
    let folded = fold(text);
    head(&words(&folded)).iter().take(3).any(|word| has(RESUMES, word))
}

/// «No» and nothing else. Said when AETHER had asked nothing it may be against what goes on; «no, gracias» is not.
pub(super) fn denies(text: &str) -> bool {
    let folded = fold(text);
    let words = words(&folded);
    reading(text, false) == Reading::No && !matches!(words[..], ["nada", "mas"]) && !words.iter().any(|word| matches!(*word, "gracias" | "thanks"))
}

/// Whether their answer lets the step go that the news of a closed order asked about: a yes, or what they choose of it. «No
/// sé», «todavía no» or «qué cambió» do not.
pub(super) fn agrees(text: &str) -> bool {
    let folded = fold(text);
    let all = words(&folded);
    let Some(first) = head(&all).first() else { return false };
    yes_or_no(text) == Some(true) || reading(text, true) == Reading::Adds && !against(text) && (has(GO, first) || has(FINE, first)
        || !all.contains(&"no") && !matches!(*first, "que" | "como" | "cual" | "cuales" | "cuanto" | "cuantos" | "cuantas" | "donde" | "quien" | "por"))
}

/// «Espera, mejor en develop»: they hold it only to change it.
pub(super) fn corrects(text: &str) -> bool {
    let plain = plain(text);
    plain.split_once(',').is_some_and(|(first, rest)| matches!(head(&words(first)), [one] if has(PAUSES, one)) && reading(rest, false) == Reading::Adds)
}

/// Their answer to whether something may be integrated, when it is a yes or a no and nothing else
/// (`Aether::answer_deferred`). An «espera» is neither.
pub(in crate::aether) fn yes_or_no(text: &str) -> Option<bool> {
    let folded = fold(text);
    let all = words(&folded);
    let words = head(&all);
    if text.contains(['¿', '?']) || words.iter().any(|word| has(PAUSES, word)) { return None; }
    // «No compiles» is no answer to that.
    if reading(text, true) == Reading::No || only_against(text) && stops(text).contains(&Stop::Work) { return Some(false); }
    let agrees = |word: &&str| has(GO, word) || has(AGREES, word);
    (words.iter().any(agrees) && words.iter().all(|word| agrees(word) || has(FINE, word) || has(PADDING, word))).then_some(true)
}

/// «Sí, …» and not «si falla, …»: by its accent, by the mark after it or by what it goes with.
fn is_yes(folded: &str, text: &str, words: &[&str]) -> bool {
    let accented = self::words(&text.to_lowercase()).iter().any(|word| *word == "sí");
    let marked = folded.find("si").is_some_and(|at| folded[at + 2..].trim_start_matches(' ').starts_with([',', '.', '!', ';', ':']));
    accented || marked || words.get(1).is_none_or(|next| has(GO, next) || has(FINE, next) || has(ALSO, next) || has(FILLERS, next) || points_back(next))
}

/// «Intégrala», «súbelos»: an order about what they were talking about.
fn points_back(word: &str) -> bool {
    ["selos", "selas", "melos", "melas", "selo", "sela", "melo", "mela", "los", "las", "lo", "la"].iter()
        .filter_map(|end| word.strip_suffix(end)).any(|verb| has(ORDERS, verb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_reply_and_timer_requests_are_both_preserved() {
        for request in [
            "avísame qué dice el agente y revisa el despliegue en un minuto",
            "revisa el despliegue en una hora y avísame qué dice el agente",
        ] {
            let follow = FollowUp::requested(request);
            assert!(follow.reply && follow.timer && !follow.ongoing, "{request}");
        }
    }

    #[test]
    fn an_explicit_current_state_report_is_not_a_future_notification() {
        for request in [
            "Infórmame del estado actual del agente", "Avísame cómo va ahora",
            "Let me know the agent's current status", "Dime cuándo empezó", "¿Qué pasa cuando terminen?",
        ] {
            let follow = FollowUp::requested(request);
            assert!(!follow.reply && !follow.timer && !follow.ongoing, "{request}");
        }
    }

    #[test]
    fn a_task_quote_a_veto_and_a_snapshot_are_not_follow_up_requests() {
        for request in [
            "Dile «avísame cuando termine»", "Lanza la misión sin avisarme. No esperes su respuesta.",
            "Lanza un agente para revisar las mediciones en cinco minutos", "¿Cómo va? Dime qué dice el agente.",
            "Dispatch a worker. Don't wait for the result.", "Lanza dos agentes. No hagas nada cuando terminen.",
            "Dile «integra cuando terminen»", "lanza dos agentes sin esperar a que terminen", "lanza dos agentes sin avisarme cuando terminen", "cuando terminen no integres nada",
            "no me avises cuando terminen",
        ] {
            let follow = FollowUp::requested(request);
            assert!(!follow.timer && !follow.reply, "{request}");
        }
        let follow = FollowUp::requested("Lánzalo y avísame en cinco minutos");
        assert!(follow.timer && !follow.reply);
        let follow = FollowUp::requested("Dispatch it and let me know when it finishes");
        assert!(follow.reply && !follow.timer && !follow.ongoing);
    }

    /// S15: «lanza tres agentes, … integra sus cambios cuando terminen» already asks to come back for them.
    #[test]
    fn a_step_that_hangs_from_the_end_of_the_agents_asks_to_follow_them() {
        for request in [
            "Lanza dos agentes y avísame cuando terminen", "avisame cuando acaben", "Dime cuando estén listos",
            "Lanza tres agentes, que desarrollen estas funcionalidades, integra sus cambios cuando terminen, compila en la nube",
            "cuando terminen, integra las ramas en main", "cuando acaben los dos integra y compila", "lanza dos agentes e intégralos en cuanto acaben",
            "integra alfa y beta una vez que hayan terminado", "Despacha a Codex y a Claude; al terminar compara sus ramas",
            "¿puedes integrarlas cuando terminen?", "Launch two agents and merge their work when they finish", "once both are done, build it",
            "lanza dos agentes y cuando terminen integra sus ramas en main sin hacer push", "integra sus cambios cuando terminen sin recompilar",
            "cuando acaben intégralas en main pero no publiques", "cuando terminen integra las ramas no hagas push", "avísame sin falta cuando acabe",
        ] {
            let follow = FollowUp::requested(request);
            assert!(follow.reply && !follow.timer, "{request}");
        }
    }

    #[test]
    fn words_against_the_work_are_told_from_the_same_words_about_something_else() {
        for text in [
            "cancela", "cancélalo", "cancelalo", "cansela eso", "cancela la integración", "cancela la integracion", "cancelar",
            "para", "¡Para!", "para ya", "para todo", "para eso", "para el agente", "para la integración", "para los agentes", "para de compilar",
            "detente", "detén todo", "deten la integracion", "olvídalo", "olvidalo", "olvida lo de la integración", "olvídate de eso",
            "deja", "déjalo", "dejalo", "deja eso", "déjalo así", "deja de trabajar en eso", "deja la integración para mañana",
            "ya no", "ya no hace falta", "ya no lo hagas", "ya no quiero la rama alfa", "ya déjalo",
            "mejor no", "mejor no lo hagas", "mejor déjalo", "mejor cancela",
            "no sigas", "no sigas con eso", "no hagas nada", "no hagas el push", "no lo hagas", "no la integres todavía", "no compiles", "no quiero que sigas", "no hace falta",
            "espera", "espera un momento", "espera a que te diga", "espera mi confirmación", "espera hasta que te avise", "espera a que yo lo revise", "deja todo como está", "aguanta", "frena", "alto", "basta",
            "stop", "stop the agents", "cancel", "cancel the merge", "wait", "wait a moment", "never mind", "forget it", "don't do it", "do not merge it", "leave it",
            "no, para", "no no para", "no, mejor no", "oye, cancela la integración", "bro, para eso", "ok, cancela", "sí, cancela", "por favor detente",
            "quiero que canceles la integración", "¿puedes cancelar la integración?", "puedes parar",
            "la rama está mal, cancélala", "encontré un error, detente", "cancela eso y crea otro agente", "pero no hagas push",
            // With the answer that goes before and no comma, and the wishes.
            "ok cancela", "ok para", "vale detente", "sí cancela", "si cancela", "listo cancela todo", "dale para", "hola cancela", "gracias, para", "perfecto para ya",
            "quiero cancelar la integración", "quiero parar", "quiero que te detengas", "quiero que lo canceles", "necesito parar esto", "vamos a cancelarlo", "me gustaría cancelar",
            "prefiero que no integres", "prefiero no integrar", "¿lo puedes cancelar?", "¿me lo puedes cancelar?", "¿me cancelas eso?", "¿puedes esperar un momento?",
            "mejor lo dejamos", "mejor lo paramos", "lo dejamos ahí", "dejémoslo para mañana", "deja lo de la integración", "deja lo que estás haciendo", "para de una vez", "detengan todo",
            "ya no es necesario", "ya no es necesaria la integración", "ya no tiene sentido", "ya no hay que hacerlo", "no es necesario", "no merge",
            "todavía no la integres", "aun no lo integres", "de momento no integres", "al final no la integres", "creo que ya no hace falta", "creo que mejor no",
            "nooo para", "paraaa", "cancla", "canceal", "detnte", "ok, no compiles", "sí, no hagas push", "dale, pero no la integres todavía", "sí, pero no compiles",
            // After something that orders nothing, and without commas.
            "la rama alfa está mal, no la integres", "encontré un problema, cancela la integración", "encontré un problema, para la integración", "esto no me gusta, espera",
            "me di cuenta de un error. Para todo.", "ya lo hice yo, no hace falta", "ya lo hice yo, ya no es necesario", "beta tiene un bug, no integres beta", "pensándolo bien, mejor no",
            "se cayó el servidor; no publiques la web", "lo pensé mejor y no quiero que lo hagas", "¿terminó alfa? No la integres todavía", "cuando terminen, no las integres",
            "la rama alfa esta mal no la integres", "encontre un error cancela la integracion", "me equivoque olvidalo", "alfa no la integres", "cuando terminen no las integres",
            "hasta que yo te diga no la integres", "la rama beta ya no hace falta", "revisa la rama alfa, no la integres todavía",
        ] {
            assert!(against(text), "{text}");
        }
        for text in [
            "para el proyecto tienda, crea un agente", "para que funcione, cambia el puerto", "para mañana necesito el informe", "para el servidor usa el puerto 3000",
            "para la web usa React", "espera a que terminen y luego integra", "espera al agente y dime qué dice", "espera su respuesta", "espera a que te responda", "espera 5 minutos y revisa el despliegue",
            "deja el servidor encendido", "déjalo corriendo", "deja los binarios en mi PC", "deja que termine", "déjame ver el plan", "dejalos en main", "deja eso listo",
            "¿cómo va?", "como va", "¿por qué paraste?", "¿se puede cancelar?", "no entiendo el informe", "no sé cuál es la rama", "no pares", "no canceles", "no lo canceles",
            "ya no falla, sigue", "ya terminó", "termina el encargo", "crea un botón para cancelar el pedido", "agrega una opción que diga «cancela»", "dile al agente «para ya»",
            "integra alfa y beta; si falla algo, detente y avísame", "crea un menú: guardar, cancelar", "la compilación se detuvo", "basta con revisar el README",
            "alto contraste para la interfaz", "no para de fallar el test", "no olvides compilar", "don't forget the tests", "wait for the agents",
            "sí", "dale", "sigue", "no", "nada", "no, en develop", "integra alfa en main", "", "   ",
            // A yes with a limit to what leaves this PC.
            "sí, pero no hagas push", "si pero no hagas push", "dale, pero no publiques todavía", "ok, pero todavía no publiques", "vale, pero no subas nada", "hazlo pero no hagas push",
            "sí, pero no hace falta que hagas push", "dale, pero no es necesario publicar", "ok, pero no quiero que subas nada",
            // How to do what the same message orders.
            "integra alfa en main, no hagas push", "integra alfa en main y no compiles", "integra alfa no hagas push", "integra alfa y beta, no integres gamma",
            "sí, integra alfa, no integres beta", "revisa el log, no toques nada", "los agentes terminaron, integra pero no hagas push",
            // What somebody or something does, or is.
            "detecté un error en la rama alfa", "el botón no cancela", "el agente no para", "no cancela el pedido", "el usuario cancela el pedido", "me cancela la compra",
            "la deja lenta", "lo mejor no es eso", "ya no hay errores", "el log está limpio, ya no sale nada", "no compila", "no termina nunca", "no es la rama correcta",
            "el botón falla, no hagas el menú tan grande", "la pantalla muestra tres opciones: pagar, guardar, cancelar", "todo bien, para el despliegue falta la clave",
            "quiero una pantalla nueva. El usuario elige un producto, espera, y luego paga.",
            // For what, for when, and on a condition.
            "listo para la integración", "listo para integrar", "hazlo para ya", "dale para adelante", "sigue sin parar", "si para el agente, avísame", "si cancela el usuario, borra el carrito",
            "si cancela el usuario borra el carrito", "si falla la prueba, no la integres", "si falla no la integres", "¿hay que cancelar la integración?", "¿debes parar?",
            "quiero cancelar pedidos desde la app", "necesito un comando para detener el servidor", "vamos a parar en la versión 2", "lo dejamos en develop",
            "deja lo de la cabecera como está", "no te detengas", "no pares hasta terminar", "no, sigue", "espera a beta", "esperamos a que terminen",
        ] {
            assert!(!against(text), "{text}");
        }
    }

    /// What the news of a closed order asked goes ahead only with one that lets it.
    #[test]
    fn a_step_is_agreed_to_with_a_yes_or_with_what_they_choose() {
        for text in ["sí", "dale bro", "ok", "intégrala", "en develop", "solo alfa", "sí, pero en main no", "las dos primeras", "sí, integrala en main"] { assert!(agrees(text), "{text}"); }
        for text in ["no", "no todavía", "no lo sé", "no gracias bro", "en main no", "gracias", "entendido", "que cambio", "¿cuál?", "nop", "ninguna", "espera", ""] { assert!(!agrees(text), "{text}"); }
    }

    /// The buttons of a question and the answers of a form, one in each line.
    #[test]
    fn an_answer_ends_the_order_that_asked_only_when_it_says_so() {
        for text in ["Cancelar (no compilar)", "Cancelar", "Cancelar todo", "Detener", "Parar", "para", "No integres todavía", "No integrar", "No seguir", "no lo hagas", "No hacer nada",
            "ok, cancela todo", "ya no quiero esto", "cancela la integración y no compiles", "no lo publiques", "Todos\nCancelar", "olvídalo"] {
            assert_eq!(answered(text), None, "{text}");
        }
        for text in ["No", "no", "Ahora no", "Todavía no", "No, gracias", "Mejor no", "No hace falta", "Dejarlo así", "Esperar", "No\nNo hace falta"] {
            assert_eq!(answered(text), Some(Reading::No), "{text}");
        }
        for text in ["Sí", "Sí\nNo", "Adelante", ""] { assert_eq!(answered(text), Some(Reading::GoOn), "{text}"); }
        for text in ["Alto", "Para esta tarea", "Para todos", "No compilar", "no hagas push", "No hace falta que compiles", "No hace falta la compilación", "En la nube", "En main\nNo", "Sí, integrar beta",
            "Integrar las ramas y compilar", "Todos"]
        {
            assert_eq!(answered(text), Some(Reading::Adds), "{text}");
        }
    }

    #[test]
    fn a_message_that_only_stops_is_told_from_one_that_asks_for_something_else_too() {
        for text in ["cancela", "no, para", "cancela la integración", "ya no hace falta, déjalo", "cancela eso y para los agentes"] { assert!(only_against(text), "{text}"); }
        for text in ["cancela eso y crea otro agente", "no sigas, mejor hazlo con opus", "encontré un error, detente", "¿cómo va?", "sí", ""] {
            assert!(!only_against(text), "{text}");
        }
        for text in ["sigue", "continúa con eso", "sí, sigue", "ok continua", "retoma lo de alfa", "Seguir con todo"] { assert!(resumes(text), "{text}"); }
        for text in ["sí", "dale", "hazlo", "resume el informe", "crea un agente y sigue el plan"] { assert!(!resumes(text), "{text}"); }
        for text in ["espera, mejor en develop", "espera, intégralas en develop", "wait, with opus", "aguanta, solo la primera"] {
            assert!(against(text) && corrects(text), "{text}");
        }
        for text in ["espera", "cancela, mejor compila", "no integres, mejor compila", "espera, crea otro agente", "sí, en develop"] { assert!(!corrects(text), "{text}"); }
    }

    #[test]
    fn a_question_is_told_from_an_order_worded_as_one() {
        for text in ["¿cómo va?", "como va", "cómo van los agentes", "¿Qué hora es?", "que falta", "ya terminó?", "ya termino", "estado", "dime cómo va",
            "¿hay errores en el log?", "hay algo nuevo", "¿cómo va main.rs? ¿terminó?", "how is it going", "¿por qué paraste?"] {
            assert!(only_asks(text), "{text}");
        }
        for text in ["integra alfa en main", "¿puedes integrar alfa en main?", "puedes lanzar otro agente?", "Integra alfa en main, ¿vale?", "¿Cómo va? Si terminó, integra alfa.",
            "crea un archivo", "hay que compilar", "can you build it?", "", "que lo haga Claude"] {
            assert!(!only_asks(text), "{text}");
        }
    }

    #[test]
    fn an_answer_is_told_from_an_order_of_its_own() {
        for text in ["sí", "si", "Sí.", "dale", "dale bro", "hazlo", "hazlo ya", "sigue", "sigue con eso", "sigue con lo que estabas haciendo", "continúa", "continua",
            "ok", "vale, sigue", "perfecto, hazlo", "sí, por favor", "go ahead", "adelante", "confirmo", "gracias", "hola", "listo, dale"] {
            for asked in [false, true] { assert_eq!(reading(text, asked), Reading::GoOn, "{text}"); }
        }
        for text in ["no", "No.", "nada", "no gracias", "todavía no", "no, todavía", "claro que no", "por ahora no", "pues no", "esa no", "yo creo que no", "ok, mejor no", "nop", "ninguna"] {
            for asked in [false, true] { assert_eq!(reading(text, asked), Reading::No, "{text}"); }
            assert_eq!(denies(text), text != "no gracias", "{text}");
        }
        for text in ["por que no", "¿por qué no?", "¿no?", "no, esa", "no lo sé", "nada más"] { assert!(!denies(text), "{text}"); }
        // What they take back is a part of it, and the rest stays.
        for text in ["beta no", "alfa sí, beta no", "la segunda no", "en main no", "sí, pero en main no", "no, en main no"] {
            for asked in [false, true] { assert_eq!((reading(text, asked), denies(text)), (Reading::Adds, false), "{text}"); }
        }
        for text in ["integra alfa en main, beta no", "compila en la nube, aquí no"] { assert_eq!(reading(text, false), Reading::Own, "{text}"); }
        for text in ["sí, en main", "si, pero en develop", "sí, y compila en la nube", "si pero en develop", "sí, ¿cuánto tarda?", "dale, integra también beta", "sigue con la rama beta",
            "vale, en develop", "y compila en la nube", "pero en develop", "también la rama beta", "además avísame cuando termine", "mejor en develop",
            "intégrala", "integrala en main", "súbelos", "compílalo en la nube", "ahora intégralas en main", "integra sus cambios en main y compila en la nube", "mergea esas ramas",
            "los agentes terminaron, integra sus cambios en main"] {
            for asked in [false, true] { assert_eq!(reading(text, asked), Reading::Adds, "{text}"); }
        }
        for text in ["en main", "en la nube", "solo la primera", "con opus", "no, en develop", "no, mejor en develop", "en main, y compila en la nube", "todas menos beta", "sin compilar",
            "si la rama está lista, intégrala", "si compila bien súbelo", "cuando terminen intégralas en main", "ya lo arreglé, sigue", "me voy a dormir, sigue trabajando", "ya está configurado, continua con eso"] {
            for asked in [false, true] { assert_eq!(reading(text, asked), Reading::Adds, "{text}"); }
        }
        // Without a question of AETHER's these would be something else.
        for text in ["las dos", "alfa", "feature/ui", "#bb7ecb", "main", "las dos y compila", "no sé", "el segundo"] {
            assert_eq!(reading(text, true), Reading::Adds, "{text}");
            assert_eq!(reading(text, false), Reading::Own, "{text}");
        }
        for text in ["integra alfa en main", "lanza otro agente", "abre spotify", "ok, ahora lanza un agente para revisar el README", "¿cómo va?", "¿y la rama beta?", "quiero que lances otro agente", "crea un archivo notas.txt", "lista los agentes",
            "lanza dos agentes e integra sus ramas en main", "lanza tres agentes, integra sus cambios cuando terminen y compila en la nube", "revisa la rama alfa e integra sus cambios",
            "crea un agente y sigue el plan", "abre el archivo y léelo", "en main crea un archivo", "no entiendo, explica el plan otra vez desde el principio y con más detalle",
            "en el proyecto de la tienda quiero un módulo nuevo de facturación con sus pruebas", "haz la integración", "instala las dependencias"] {
            for asked in [false, true] { assert_eq!(reading(text, asked), Reading::Own, "{text}"); }
        }
    }

    #[test]
    fn a_yes_and_a_no_are_told_from_an_answer_that_says_more() {
        for text in ["sí", "si", "Sí.", "dale", "hazlo", "ok", "vale", "claro", "yes", "adelante", "sigue", "bien", "sí, intégrala", "si integrala", "intégralas",
            "intégrala igualmente", "sí, intégralas igual", "dale, intégralas ya", "perfecto, hazlo", "sí, por favor"] {
            assert_eq!(yes_or_no(text), Some(true), "{text}");
        }
        for text in ["no", "No.", "nada", "todavía no", "mejor no", "cancela", "cancélala", "no la integres", "no lo hagas", "déjalo",
            "ok, mejor no", "la rama alfa esta mal no la integres", "prefiero que no", "nooo", "dale, pero no la integres todavía", "no hace falta que la integres", "no hace falta", "no compiles ni la integres"] {
            assert_eq!(yes_or_no(text), Some(false), "{text}");
        }
        for text in ["", "¿por qué?", "sí, pero en develop", "sí, en main", "intégrala en develop", "no, en develop", "sí, ¿y la otra?", "gracias", "hola", "entendido",
            "espera", "espera un momento", "crea otro agente", "cancela eso y crea otro agente", "si falla, avísame", "alfa sí, beta no",
            "sí, pero no hagas push", "sí, no hagas push", "ok, pero no compiles", "no compiles", "detecté un error en la rama alfa",
            "sí, pero no hace falta que compiles", "sí, pero no la compiles", "dale, pero no hace falta que hagas push", "sí, pero no lo publiques todavía"] {
            assert_eq!(yes_or_no(text), None, "{text}");
        }
    }
}
