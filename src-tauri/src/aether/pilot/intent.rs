//! Whether an ordinary message of the chat asks for the desktop: «abre spotify y pon mi lista», «usa mi computador para…».
//!
//! It only leads to a card the user answers, so it may be wrong now and then; but a card over a question about code is a nuisance,
//! so it takes only what can hardly mean anything else. The rest is for the chat's model, which has a tool for it (`TOOL`).
use crate::voice::text::normalize;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wish {
    /// The control itself, with nothing to do yet: «usa mi computador».
    Open,
    /// Something to do, in the user's own words.
    Do,
}

/// Longer than this it is a text about something, not an order.
const CHARS: usize = 1_200;

const COURTESY: &[&str] = &[
    "aether", "eter", "oye", "hey", "hola", "por favor", "porfa", "porfavor", "please", "ahora", "ya", "me puedes", "puedes", "podrias", "podes",
    "quiero que", "necesito que", "quiero", "necesito", "me gustaria que", "a ver", "bueno", "ok", "dale",
    // A comma was one: «aether, abre…».
    "y",
];
/// A message that begins so asks about something; it does not ask to do it.
const QUESTIONS: &[&str] = &["como", "que", "cual", "cuales", "cuando", "cuanto", "cuanta", "donde", "por que", "para que", "quien", "explica", "explicame", "sabes", "what", "how", "why"];
const REFUSALS: &[&str] = &["no uses", "no utilices", "no controles", "no toques", "no muevas", "no abras", "sin usar", "sin tocar", "deja de"];

const USE: &[&str] = &["usa", "usar", "uses", "use", "utiliza", "utilizar", "utilices", "controla", "controlar", "controles", "maneja", "manejar", "manejes", "opera", "operar", "toma", "tomar", "tomes"];
const START: &[&str] = &["inicia", "iniciar", "inicies", "activa", "activar", "actives", "abre", "abrir", "enciende", "prende", "empieza", "lanza", "con", "mediante"];
const FILLERS: &[&str] = &["el", "la", "los", "mi", "mis", "tu", "un", "control", "de", "del", "al", "este", "modo"];
const MACHINE: &[&str] = &["computador", "computadora", "compu", "pc", "ordenador", "notebook", "laptop", "mouse", "raton", "teclado"];
/// These are also a folder, a view of the code or a group of people: only the user's own ones count.
const MINE: &[&str] = &["escritorio", "pantalla", "equipo"];

const HANDS: &[&str] = &["haz clic", "haz click", "haz doble clic", "haz doble click", "da clic", "da click", "dale clic", "dale click", "haz scroll", "clickea", "cliquea", "mueve el mouse", "mueve el raton", "mueve el cursor"];
const OPEN: &[&str] = &["abre", "abri", "abreme", "abrir", "abras", "inicia", "lanza", "cierra", "open", "launch"];
const TELL: &[&str] = &[
    "pon", "ponme", "pone", "pongas", "reproduce", "manda", "mandale", "mandes", "envia", "enviale", "envies", "responde", "respondele", "respondas", "contesta", "contestale", "contestes",
    "escribe", "escribele", "escribas",
];
const ACTIONS: &[&str] = &["haz", "hagas", "entra", "entres", "busca", "busques", "ve", "vayas", "instala", "instales", "cambia", "cambies", "ordena", "ordenes", "arrastra", "copia"];
const ARTICLES: &[&str] = &["el", "la", "los", "las", "mi", "un", "una", "the"];
/// What may come after the name of a program: another thing to do with it.
const JOINERS: &[&str] = &["y", "e", "para", "en", "con", "luego", "despues", "and", "then", "por", "porfa", "ahora"];

/// Programs and sites that are used with the mouse and that nobody confuses with a part of a project.
const EVERYDAY: &[&str] = &[
    "spotify", "whatsapp", "telegram", "discord", "slack", "teams", "zoom", "outlook", "gmail", "youtube", "netflix", "instagram", "facebook", "tiktok", "twitter", "linkedin", "twitch",
    "word", "excel", "powerpoint", "chrome", "edge", "firefox", "brave", "opera", "paint", "calculadora", "bloc de notas", "notepad", "steam", "photoshop", "canva", "figma", "obs", "vlc",
    "explorador de archivos", "configuracion de windows", "navegador",
];
/// Aether opens these itself, or never operates them.
const ITS_OWN: &[&str] = &["aether", "claude", "codex", "opencode", "agy", "antigravity", "gentle", "gentle shell", "terminal", "powershell", "cmd", "consola", "wsl", "bash"];

fn starts(words: &[&str], phrase: &str) -> usize {
    let n = phrase.split(' ').count();
    if words.len() >= n && phrase.split(' ').eq(words[..n].iter().copied()) { n } else { 0 }
}
fn starts_any(words: &[&str], phrases: &[&str]) -> usize { phrases.iter().map(|p| starts(words, p)).max().unwrap_or(0) }

/// Without the greeting and the «por favor» before the order.
fn essence<'a, 'b>(mut words: &'b [&'a str]) -> &'b [&'a str] {
    loop {
        let n = starts_any(words, COURTESY);
        if n == 0 { return words; }
        words = &words[n..];
    }
}

/// Where the desktop is named as something to be used, and where that ends.
fn named(words: &[&str]) -> Option<(usize, usize)> {
    (0..words.len()).find_map(|at| {
        let (using, starting) = (USE.contains(&words[at]), START.contains(&words[at]));
        if !using && !starting { return None; }
        let fillers = words[at + 1..].iter().take_while(|w| FILLERS.contains(w)).count();
        let noun = at + 1 + fillers;
        let rest = &words[noun.min(words.len())..];
        if starts(rest, "computer use") > 0 { return Some((at, noun + 2)); }
        let mine = words[at + 1..noun].iter().any(|w| matches!(*w, "mi" | "control"));
        let thing = rest.first().is_some_and(|w| MACHINE.contains(w) || mine && MINE.contains(w));
        (using && thing).then_some((at, noun + 1))
    })
}

/// The program an order opens: the longest name that exists and that ends where the order goes on to something else.
fn opens(words: &[&str], installed: &dyn Fn(&str) -> bool) -> bool {
    let name = match words { [first, rest @ ..] if ARTICLES.contains(first) => rest, words => words };
    (1..=name.len().min(5)).rev().any(|n| {
        let what = name[..n].join(" ");
        name.get(n).is_none_or(|next| JOINERS.contains(next))
            && !ITS_OWN.contains(&what.as_str())
            && (EVERYDAY.contains(&what.as_str()) || what.chars().count() >= 3 && installed(&what))
    })
}

/// Whether the message names an everyday program as the place where to do it: «por whatsapp», «en word».
fn in_a_program(words: &[&str]) -> bool {
    (0..words.len()).any(|at| matches!(words[at], "en" | "por" | "desde" | "a") && {
        let name = match &words[at + 1..] { [first, rest @ ..] if ARTICLES.contains(first) => rest, words => words };
        starts_any(name, EVERYDAY) > 0
    })
}

/// `installed` tells whether this computer has a program of that name. It is asked only about what follows an «abre».
pub(super) fn of(text: &str, installed: &dyn Fn(&str) -> bool) -> Option<Wish> {
    if text.chars().count() > CHARS || text.contains("```") { return None; }
    let plain = normalize(&text.replace([',', ';'], " y "));
    let all: Vec<&str> = plain.split_whitespace().collect();
    let words = essence(&all);
    if words.is_empty() || starts_any(words, QUESTIONS) > 0 { return None; }
    if (0..words.len()).any(|at| starts_any(&words[at..], REFUSALS) > 0) { return None; }

    if let Some((at, end)) = named(words) {
        let rest = essence(&words[end.min(words.len())..]);
        return Some(if at == 0 && rest.is_empty() { Wish::Open } else { Wish::Do });
    }
    let first = words[0];
    let here = (0..words.len()).any(|at| starts(&words[at..], "en mi") > 0 && words.get(at + 2).is_some_and(|w| MACHINE.contains(w) || *w == "pantalla"));
    let does = starts_any(words, HANDS) > 0
        || here && [OPEN, TELL, ACTIONS].iter().any(|verbs| verbs.contains(&first))
        || OPEN.contains(&first) && opens(&words[1..], installed)
        || TELL.contains(&first) && in_a_program(&words[1..]);
    does.then_some(Wish::Do)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(text: &str) -> Option<Wish> { of(text, &|name| ["visual studio code", "steam", "notas", "python"].contains(&name)) }

    #[test]
    fn an_order_for_the_desktop_is_understood_in_ones_own_words() {
        for text in [
            "abre spotify", "Abre Spotify y pon mi lista de favoritos", "aether, por favor abre la calculadora", "oye aether abreme youtube",
            "quiero que abras whatsapp y le escribas a Ana que llego tarde", "puedes abrir el bloc de notas?", "abre visual studio code en el proyecto nuevo",
            "usa mi computador para buscar un vuelo a Lima", "utiliza el mouse y cierra esa ventana", "controla mi pc y ordena las fotos", "toma el control de mi pantalla y sigue tu",
            "busca una foto del perro en mi computador usando el mouse", "entra a mi correo con computer use", "haz clic en aceptar", "haz scroll hasta el final",
            "pon musica en spotify", "mandale un mensaje a Ana por WhatsApp", "escribe en word una carta", "cambia el fondo en mi pc", "quiero usar el computer use para llenar un formulario",
        ] { assert_eq!(wish(text), Some(Wish::Do), "{text}"); }
    }

    #[test]
    fn the_control_alone_is_opened_with_nothing_to_do_yet() {
        for text in ["usa mi computador", "quiero usar el computer use", "inicia computer use", "Activa el computer use por favor", "toma el control de mi pc", "controla mi computadora", "puedes usar mi pc?", "usa el modo computer use ya"] {
            assert_eq!(wish(text), Some(Wish::Open), "{text}");
        }
    }

    #[test]
    fn talk_about_code_and_questions_stay_in_the_chat() {
        for text in [
            "", "hola", "abre el archivo main.rs", "abre una terminal", "abre claude en este proyecto", "abre codex", "abre notas de la reunion", "abre un PR", "abre la mision de ayer",
            "como uso computer use?", "que es computer use", "¿qué puede hacer con mi computador?", "no uses mi computador", "arregla el bug del computer use", "agrega pruebas al computer use",
            "usa el escritorio como carpeta de salida", "usa la pantalla de inicio de sesion como ejemplo", "crea un archivo en mi escritorio", "usa python para el script",
            "escribe un script en python", "escribe una prueba para el parser", "pon el boton en azul", "busca el error en el log", "manda el prompt al agente", "revisa mi equipo de agentes",
            "sigue con la tarea", "lanza las pruebas", "inicia el agente de ayer", "cierra la mision",
        ] { assert_eq!(wish(text), None, "{text}"); }
        assert_eq!(wish(&"usa mi computador ".repeat(100)), None, "a long text is not an order");
    }
}
