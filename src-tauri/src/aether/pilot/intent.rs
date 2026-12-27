//! Whether an ordinary message of the chat asks for the desktop: «abre spotify y pon mi lista», «usa mi computador para…».
//!
//! Whoever writes here is often a developer, and «agrega soporte para usar el mouse» is about their code. So it takes only an
//! order at the beginning of the message that can hardly mean anything else; the rest is for the chat's model, which has a tool
//! for it (`TOOL`). It leads to a card the user answers, and a no gives the words back to the chat (`Aether::pilot_chat`).
use crate::voice::text::normalize;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wish {
    /// The control itself, with nothing to do yet: «usa mi computador».
    Open,
    /// Something to do, in the user's own words. `sure`: it names the computer, the mouse or a program to open, so after a task
    /// that was already allowed it needs no other card. «Manda un mensaje por slack» can still be about a script.
    Do { sure: bool },
}

/// Longer than this it is a text about something, not an order.
const CHARS: usize = 1_200;

const COURTESY: &[&str] = &[
    "aether", "eter", "oye", "hey", "hola", "por favor", "porfa", "porfavor", "please", "ahora", "ya", "me puedes", "puedes", "podrias", "podes",
    "quiero que", "necesito que", "quiero", "necesito", "me gustaria que", "a ver", "bueno", "ok", "dale", "me",
    // A comma was one: «aether, abre…».
    "y",
];
/// A message that begins so asks about something; it does not ask to do it.
const QUESTIONS: &[&str] = &["como", "que", "cual", "cuales", "cuando", "cuanto", "cuanta", "donde", "por que", "para que", "quien", "explica", "explicame", "sabes", "what", "how", "why"];
const REFUSALS: &[&str] = &["no uses", "no utilices", "no controles", "no toques", "no muevas", "no abras", "sin usar", "sin tocar", "deja de"];

const USE: &[&str] = &["usa", "usar", "uses", "use", "utiliza", "utilizar", "utilices", "controla", "controlar", "controles", "maneja", "manejar", "manejes", "opera", "operar", "toma", "tomar", "tomes"];
const START: &[&str] = &["inicia", "iniciar", "inicies", "activa", "activar", "actives", "abre", "abrir", "enciende", "prende", "empieza", "lanza"];
/// How the way of doing something is said at the end of it: «entra a mi correo con computer use».
const WITH: &[&str] = &["con", "mediante", "usando", "utilizando"];
const FILLERS: &[&str] = &["el", "la", "los", "mi", "mis", "tu", "un", "control", "de", "del", "al", "este", "modo"];
const MACHINE: &[&str] = &["computador", "computadora", "compu", "pc", "ordenador", "notebook", "laptop"];
/// Every program has something to do with these: only «usa el mouse para…» is about the user's own.
const DEVICES: &[&str] = &["mouse", "raton", "teclado"];
/// These are also a folder, a view of the code or a group of people: only the user's own ones count.
const MINE: &[&str] = &["escritorio", "pantalla", "equipo"];

const HANDS: &[&str] = &["haz clic", "haz click", "haz doble clic", "haz doble click", "da clic", "da click", "dale clic", "dale click", "clickea", "cliquea", "mueve el mouse", "mueve el raton", "mueve el cursor"];
/// How far a «haz scroll» goes. «Haz scroll infinito» is a feature.
const FAR: &[&str] = &["hasta", "hacia", "abajo", "arriba", "un", "mas", "al", "en", "y", "para", "por", "porfa"];
const OPEN: &[&str] = &["abre", "abri", "abreme", "abres", "abrir", "abrirme", "abras", "inicia", "lanza", "cierra", "cierres", "cerrar", "open", "launch"];
const TELL: &[&str] = &[
    "pon", "ponme", "pone", "pongas", "reproduce", "manda", "mandale", "mandes", "envia", "enviale", "envies", "responde", "respondele", "respondas", "contesta", "contestale", "contestes",
    "escribe", "escribele", "escribas", "poner", "ponerme", "reproducir", "mandar", "mandarle", "enviar", "enviarle", "responder", "responderle", "contestar", "contestarle", "escribir", "escribirle",
];
/// «Entra a whatsapp», «ve a youtube».
const GO: &[&str] = &["entra", "entres", "entrar", "ve", "vayas", "ir", "anda"];
/// Looking for something is the chat's own work, on the web too («búscame a Ana en LinkedIn»): only in a browser the user names
/// is it theirs.
const FIND: &[&str] = &["busca", "buscame", "busques", "buscar"];
const BROWSERS: &[&str] = &["chrome", "edge", "firefox", "brave", "opera"];
const ACTIONS: &[&str] = &["haz", "hagas", "entra", "entres", "entrar", "busca", "busques", "buscar", "ve", "vayas", "instala", "instales", "cambia", "cambies", "ordena", "ordenes", "arrastra", "copia"];
const ARTICLES: &[&str] = &["el", "la", "los", "las", "mi", "un", "una", "the"];
/// Named interactive shells, not arbitrary developer or IDE terminals.
const TERMINALS: &[&str] = &[
    "terminal", "windows terminal", "terminal de windows", "terminal de powershell", "terminal de cmd",
    "consola", "consola de comandos", "consola de powershell", "console",
    "powershell", "windows powershell", "pwsh", "cmd", "simbolo del sistema", "command prompt",
];
/// What may come after the name of a program: another thing to do with it.
const JOINERS: &[&str] = &["y", "e", "para", "en", "con", "luego", "despues", "and", "then", "por", "porfa", "ahora"];

/// Programs and sites that are used with the mouse and that nobody confuses with a part of a project.
const EVERYDAY: &[&str] = &[
    "spotify", "whatsapp", "wsp", "wasap", "wpp", "telegram", "discord", "slack", "teams", "zoom", "outlook", "gmail", "youtube", "netflix", "instagram", "facebook", "tiktok", "twitter", "linkedin", "twitch",
    "word", "excel", "powerpoint", "chrome", "edge", "firefox", "brave", "opera", "paint", "calculadora", "bloc de notas", "notepad", "steam", "photoshop", "canva", "figma", "obs", "vlc",
    "explorador de archivos", "configuracion de windows", "navegador",
];
/// Those of them that are also a part of what a developer writes, or something to try it in: «abre el navegador y prueba el
/// login». They get a card also after a task.
const COMMON: &[&str] = &["navegador", "calculadora", "word", "edge", "zoom", "teams", "opera"];
/// Parts of any program, although the Start menu finds something for each: «panel» is the Control Panel. `installed` is not
/// asked about them.
const PARTS: &[&str] = &[
    "panel", "editor", "monitor", "chat", "cliente", "code", "ajustes", "configuracion", "menu", "ventana", "proyecto", "archivo", "archivos", "carpeta", "documentacion", "log", "logs", "notas", "servidor", "sesion", "vista",
    "pagina", "pantalla", "modo", "tarjeta", "formulario", "tabla", "lista", "web", "app", "aplicacion", "herramientas", "opciones", "ayuda", "inicio", "administrador", "visor", "consulta", "conexion",
];
/// A message with one of these is about a program somebody writes, or about something that has to happen by itself.
const MAKING: &[&str] = &[
    "bug", "bot", "boton", "icono", "componente", "modal", "footer", "header", "funcion", "metodo", "clase", "codigo", "script", "scripts", "macro", "lector", "libreria", "modulo", "test", "tests", "e2e", "mock",
    "aftereach", "beforeeach", "ci", "pipeline", "deploy", "build", "backend", "frontend", "endpoint", "api", "webhook", "webhooks", "sdk", "integracion", "soporte", "notificacion", "notificaciones", "evento", "eventos",
    "commit", "commits", "repo", "repositorio", "rama", "branch", "pr", "issue", "headless", "playwright", "selenium", "cypress", "puppeteer", "rust", "python", "javascript", "typescript", "react", "css", "html",
    "cuando", "automatico", "automatica", "automaticamente",
];
/// What Aether's own orders are about, anywhere in the name and whatever is installed: «lanza un agente en notas».
const OURS: &[&str] = &["agente", "agentes", "mision", "misiones", "worktree", "worktrees", "sesion", "sesiones", "conversacion", "conversaciones", "terminal", "terminales", "proyecto", "proyectos", "archivo", "archivos", "logs", "radar"];
/// Aether opens these itself, or never operates them.
const ITS_OWN: &[&str] = &["aether", "claude", "codex", "opencode", "agy", "antigravity", "gentle", "gentle shell", "terminal", "powershell", "cmd", "consola", "wsl", "bash", "git", "node", "python"];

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

/// The computer, the mouse or the control itself after a verb or a «con»: where that ends.
fn machine(words: &[&str], computer_use_only: bool) -> Option<usize> {
    let noun = words.iter().take_while(|w| FILLERS.contains(w)).count();
    let rest = &words[noun..];
    if starts(rest, "computer use") > 0 { return Some(noun + 2); }
    let thing = *rest.first().filter(|_| !computer_use_only)?;
    let mine = words[..noun].iter().any(|w| matches!(*w, "mi" | "control"));
    // «usa el mouse para…», «usa el mouse y…»; «usa el mouse event de react» is something else.
    let alone = rest.get(1).is_none_or(|next| matches!(*next, "para" | "y" | "ahora" | "por" | "porfa"));
    // «toma la pc como ejemplo».
    let example = rest.get(1) == Some(&"como");
    (MACHINE.contains(&thing) && !example || mine && MINE.contains(&thing) || DEVICES.contains(&thing) && alone).then_some(noun + 1)
}

/// Whether the message ends by saying that it is done with the computer: «…con computer use», «…usando el mouse».
fn with_the_computer(words: &[&str]) -> bool {
    (1..words.len()).any(|at| WITH.contains(&words[at]) && machine(&words[at + 1..], words[at] == "con").is_some_and(|end| essence(&words[at + 1 + end..]).is_empty()))
}

/// The program an order opens: the longest name that exists and that ends where the order goes on to something else. Whether
/// that name can be nothing else: the Start menu finds a program for many an ordinary word.
fn opens(words: &[&str], installed: &dyn Fn(&str) -> bool) -> Option<bool> {
    let name = match words { [first, rest @ ..] if ARTICLES.contains(first) => rest, words => words };
    (1..=name.len().min(5)).rev().find_map(|n| {
        let what = name[..n].join(" ");
        let what = what.as_str();
        if name.get(n).is_some_and(|next| !JOINERS.contains(next)) || ITS_OWN.contains(&what) || name[..n].iter().any(|w| OURS.contains(w)) { return None; }
        if EVERYDAY.contains(&what) { return Some(!COMMON.contains(&what)); }
        (what.chars().count() >= 3 && !PARTS.contains(&what) && installed(what)).then_some(false)
    })
}

/// A shell at the start of an order. Return the rest even when it rules out the desktop: a fuzzy Start
/// menu match must not turn «la terminal de mi agente» or «la consola del navegador» into an app.
fn after_shell<'a, 'b>(words: &'b [&'a str]) -> Option<&'b [&'a str]> {
    let name = match words { [first, rest @ ..] if ARTICLES.contains(first) || *first == "a" => rest, _ => words };
    let name = match name { ["nueva" | "nuevo" | "new", rest @ ..] => rest, _ => name };
    let n = starts_any(name, TERMINALS);
    if n == 0 { return None; }
    Some(match &name[n..] { ["nueva" | "nuevo" | "exe", rest @ ..] => rest, rest => rest })
}

/// Whether the message names one of these programs as the place where to do it: «por whatsapp», «en word».
fn in_one_of(programs: &[&str], words: &[&str]) -> bool {
    (0..words.len()).any(|at| matches!(words[at], "en" | "por" | "desde" | "a") && {
        let name = match &words[at + 1..] { [first, rest @ ..] if ARTICLES.contains(first) => rest, words => words };
        starts_any(name, programs) > 0
    })
}

/// Whether an order goes into an everyday program: «entra a whatsapp».
fn goes_into(words: &[&str]) -> bool {
    let name = match words { ["a" | "al" | "en", rest @ ..] => rest, _ => return false };
    let name = match name { [first, rest @ ..] if ARTICLES.contains(first) => rest, words => words };
    starts_any(name, EVERYDAY) > 0
}

/// `installed` tells whether this computer has a program of that name. It is asked only about what follows an «abre».
pub(super) fn of(text: &str, installed: &dyn Fn(&str) -> bool) -> Option<Wish> {
    if text.chars().count() > CHARS || text.contains("```") { return None; }
    let plain = normalize(&text.replace([',', ';'], " y "));
    let all: Vec<&str> = plain.split_whitespace().collect();
    let words = essence(&all);
    if words.is_empty() || starts_any(words, QUESTIONS) > 0 { return None; }
    if (0..words.len()).any(|at| starts_any(&words[at..], REFUSALS) > 0) { return None; }

    let first = words[0];
    // «Usar el mouse en la tabla rompe el scroll»: an infinitive is an order only after a «quiero» or a «puedes».
    if words.len() == all.len() && ["ar", "er", "ir", "arme", "irme", "arle", "irle", "erle"].iter().any(|end| first.ends_with(end)) { return None; }
    let about_code = |w: &&str| MAKING.contains(w);
    let making = words.iter().any(about_code) || words.windows(2).any(|w| w[0] == "al" && w[1].len() >= 6 && ["ar", "er", "ir", "arse", "erse", "irse"].iter().any(|end| w[1].ends_with(end)));
    let order = |word: &str| [OPEN, TELL, ACTIONS, GO, FIND, USE].iter().any(|verbs| verbs.contains(&word));
    if USE.contains(&first) || START.contains(&first) {
        if let Some(end) = machine(&words[1..], !USE.contains(&first)) {
            let rest = essence(&words[1 + end..]);
            return if rest.is_empty() { Some(Wish::Open) } else { (!making).then_some(Wish::Do { sure: true }) };
        }
    }
    // «Con computer use, abre spotify».
    if WITH.contains(&first) {
        let rest = machine(&words[1..], first == "con").map(|end| essence(&words[1 + end..]))?;
        return (!making && rest.first().is_some_and(|word| order(word))).then_some(Wish::Do { sure: true });
    }
    let scrolls = starts(words, "haz scroll") > 0 && words.get(2).is_none_or(|next| FAR.contains(next)) && !making;
    if scrolls { return Some(Wish::Do { sure: true }); }
    // What is under the mouse may well be a «boton», but not something that happens «cuando».
    if starts_any(words, HANDS) > 0 && !words.contains(&"cuando") { return Some(Wish::Do { sure: !words.iter().filter(|w| !matches!(**w, "boton" | "icono")).any(about_code) }); }
    if OPEN.contains(&first) || USE.contains(&first) || first == "ejecuta" {
        if let Some(rest) = after_shell(&words[1..]) {
            // A command after «abre una terminal y ejecuta…» can itself name code, a script or tests.
            let run = matches!(rest, ["y" | "para" | "and" | "then", "ejecuta" | "ejecutar" | "corre" | "correr" | "run", ..]);
            let own = rest.iter().any(|w| matches!(*w, "agente" | "agentes" | "aether" | "worktree" | "vscode" | "codex" | "claude" | "opencode"));
            let direct = rest.first().is_none_or(|word| JOINERS.contains(word) && !matches!(*word, "en" | "con"))
                || starts_any(rest, &["en mi pc", "en mi computador", "en el escritorio", "en la carpeta", "con computer use"]) > 0;
            if matches!(first, "cierra" | "cierres" | "cerrar") || own || !direct || making && !run { return None; }
            return Some(Wish::Do { sure: false });
        }
    }
    if making { return None; }
    if OPEN.contains(&first) { if let Some(sure) = opens(&words[1..], installed) { return Some(Wish::Do { sure }); } }
    let orders = order(first);
    let here = (0..words.len()).any(|at| starts(&words[at..], "en mi") > 0 && words.get(at + 2).is_some_and(|w| MACHINE.contains(w) || *w == "pantalla") && words.get(at + 3) != Some(&"de"));
    if orders && with_the_computer(words) { return Some(Wish::Do { sure: true }); }
    (orders && here || GO.contains(&first) && goes_into(&words[1..]) || TELL.contains(&first) && in_one_of(EVERYDAY, &words[1..]) || FIND.contains(&first) && in_one_of(BROWSERS, &words[1..])).then_some(Wish::Do { sure: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like the Start menu of any computer: besides the names of its programs, it finds something for many a common word.
    fn wish(text: &str) -> Option<Wish> {
        of(text, &|name| ["visual studio code", "steam", "notas", "python", "panel", "editor", "monitor", "chat", "code", "cliente", "ajustes", "configuracion", "recortes", "grabadora", "camara"].contains(&name))
    }

    #[test]
    fn an_order_for_the_desktop_is_understood_in_ones_own_words() {
        for text in [
            "abre spotify", "Abre Spotify y pon mi lista de favoritos", "aether, por favor abre la calculadora", "oye aether abreme youtube",
            "quiero que abras whatsapp y le escribas a Ana que llego tarde", "puedes abrir el bloc de notas?", "abre visual studio code en el proyecto nuevo",
            "usa mi computador para buscar un vuelo a Lima", "utiliza el mouse y cierra esa ventana", "controla mi pc y ordena las fotos", "toma el control de mi pantalla y sigue tu",
            "busca una foto del perro en mi computador usando el mouse", "entra a mi correo con computer use", "haz clic en aceptar", "haz scroll hasta el final",
            "pon musica en spotify", "mandale un mensaje a Ana por WhatsApp", "escribe en word una carta", "cambia el fondo en mi pc", "quiero usar el computer use para llenar un formulario",
            "quiero que me abras spotify", "me abres spotify", "podrias abrirme spotify", "puedes mandar un mensaje por whatsapp", "puedes poner musica en spotify", "entra a whatsapp y mandale un mensaje a ana",
            "abre el whatsapp y escribele a mi mama", "abre chrome y busca vuelos a lima", "usa mi compu para pagar la luz", "ponme una cancion en youtube", "maneja mi pc y abre spotify", "quiero que uses mi pc para abrir spotify",
            "abre la configuracion de windows", "cierra spotify", "haz clic en el boton aceptar", "haz scroll", "haz scroll un poco mas abajo", "busca un hotel usando el mouse", "responde en word los comentarios",
            "abre wsp y mandale un mensaje a mi mama", "anda a youtube", "busca vuelos a santiago en chrome", "con el computer use abre spotify", "usando computer use, abre spotify", "abre la calculadora y suma 12 + 30",
        ] { assert!(matches!(wish(text), Some(Wish::Do { .. })), "{text}: {:?}", wish(text)); }
    }

    #[test]
    fn an_explicit_shell_open_is_a_desktop_order_without_an_installed_app_match() {
        for text in [
            "abre una terminal", "abre PowerShell", "abre cmd", "abre el símbolo del sistema",
            "abre una consola y ejecuta el comando", "open a terminal", "launch pwsh",
            "abre una nueva terminal", "abre la terminal de Windows", "abre una terminal nueva y ejecuta dir",
            "por favor abre Windows PowerShell", "inicia cmd.exe", "usa la terminal para listar las carpetas",
            "abre PowerShell y ejecuta python --version", "abre una terminal y corre los tests",
            "ejecuta PowerShell", "abre la consola de PowerShell", "abre una terminal en la carpeta Descargas",
        ] {
            assert_eq!(wish(text), Some(Wish::Do { sure: false }), "{text}");
        }
    }

    #[test]
    fn shell_mentions_alone_do_not_turn_questions_or_ide_requests_into_desktop_orders() {
        for text in [
            "cómo abro una terminal", "abre la terminal integrada en vscode", "necesito una consola para desarrollar",
            "abre la terminal del agente", "abre la terminal en VS Code", "lanza una terminal para el agente",
            "abre PowerShell en el test e2e", "usa la consola del navegador", "no abras cmd", "cierra la terminal",
            "abre el navegador en el test e2e", "abre spotify cuando llegue un mensaje",
        ] {
            assert_eq!(wish(text), None, "{text}");
        }
    }

    /// What may go on without another card after a task: nothing that could be about a program somebody is writing.
    #[test]
    fn only_what_names_the_computer_or_a_program_like_no_other_is_sure() {
        for text in ["abre spotify", "cierra whatsapp", "usa el mouse para cerrar esa ventana", "haz clic en aceptar", "haz clic en el boton aceptar", "entra a mi correo con computer use"] { assert_eq!(wish(text), Some(Wish::Do { sure: true }), "{text}"); }
        for text in ["mandale un mensaje a Ana por WhatsApp", "pon musica en spotify", "entra a youtube", "abre el navegador y prueba el login", "abre la calculadora y cambia el color de los numeros", "abre la grabadora", "abre visual studio code",
            "haz clic en la fila y que el evento llegue al backend"] { assert_eq!(wish(text), Some(Wish::Do { sure: false }), "{text}"); }
    }

    /// Whatever this computer has installed.
    #[test]
    fn what_aether_opens_itself_is_never_a_program() {
        for text in [
            "lanza un agente", "lanza 3 agentes, uno en A, otro en B y otro en C", "lanza un agente en notas", "inicia un agente que investigue el manual", "cierra el agente de app-web y el de app-movil", "lanza una misión con gentle shell",
            "inicia un worktree y un agente", "cierra las sesiones de los usuarios inactivos", "abre una conversación", "abre los logs en 3 terminales", "abre otro archivo", "abre Radar",
        ] { assert_eq!(of(text, &|_| true), None, "{text}"); }
    }

    #[test]
    fn a_search_on_the_web_stays_in_the_chat() {
        for text in [
            "búscame a Ana Pérez en LinkedIn", "¿puedes buscarme en LinkedIn a Ana Pérez?", "busca en internet el clima de Lima", "quiero salir a internet y ver quién es Ana Pérez", "mira en Google qué es Rust",
            "busca en youtube un curso de rust", "averigua en la web sobre Ana Pérez", "busca en facebook la pagina del municipio",
        ] { assert_eq!(wish(text), None, "{text}"); }
    }

    #[test]
    fn what_a_developer_asks_of_their_code_stays_in_the_chat() {
        for text in [
            "agrega soporte para usar el mouse en la lista", "haz que se pueda usar el teclado para moverse por el menu", "arregla el bug al usar el mouse en la tabla", "maneja el teclado en el componente modal",
            "haz scroll automatico cuando llegue un mensaje nuevo", "haz scroll infinito en la lista", "haz scroll al final del chat cuando llega un mensaje", "cierra el navegador en el afterEach de los tests",
            "abre el navegador en el test e2e", "escribe un script que suba videos a youtube", "envia las notificaciones por telegram desde el backend", "manda el resultado por slack con un webhook",
            "manda un mensaje por slack cuando falle el ci", "pon un boton para compartir en whatsapp", "pon el icono de whatsapp en el footer", "escribe un bot en discord que responda", "escribe una macro en excel",
            "escribe un lector de archivos en excel con rust", "permite usar el teclado en la vista de agentes", "que se pueda manejar con el mouse", "no se puede usar el mouse en el chat, arreglalo",
            "el usuario debe poder controlar la pc con la voz", "cuando uso el mouse el panel parpadea", "quita la opcion de usar el raton", "abre el panel", "abre el editor", "abre el monitor", "abre el log", "abre los tests",
            "abre el chat", "abre las notas del release", "abre la documentacion", "abre el proyecto en vscode", "abre la calculadora de costos", "cierra el modal con escape", "cierra la ventana", "cierra el servidor",
            "cierra todo", "inicia el servidor", "lanza el build", "inicia el backend", "abre el puerto 3000", "abre un issue en github", "pon soporte para pegar en excel", "maneja el mouse con crossterm",
            "usa el teclado virtual en el formulario", "toma la pc como ejemplo", "usa el mouse event de react", "los eventos de teclado no funcionan, usa el teclado global", "usar el mouse en la tabla rompe el scroll",
            "arregla el bug con computer use", "agrega un comando para usar computer use en opencode", "abrir spotify deberia ser mas rapido",
            "envia un correo por gmail al terminar el proceso", "cambia el color en mi pantalla de login", "con computer use no anda bien el scroll", "abre git", "inicia node", "el mouse no funciona en la lista",
            "usa mi pc como runner de ci", "necesito usar el mouse en la lista", "arregla que al dar clic se cierra", "activa computer use en los tests",
            "abre el chat y revisa por que no hace scroll", "abre el panel con una animacion", "abre los ajustes y agrega una opcion de tema", "abre la configuracion y cambia el puerto por defecto", "abre el cliente y prueba el login",
        ] { assert_eq!(wish(text), None, "{text}"); }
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
            "", "hola", "abre el archivo main.rs", "abre la terminal de Codex", "abre claude en este proyecto", "abre codex", "abre notas de la reunion", "abre un PR", "abre la mision de ayer",
            "como uso computer use?", "que es computer use", "¿qué puede hacer con mi computador?", "no uses mi computador", "arregla el bug del computer use", "agrega pruebas al computer use",
            "usa el escritorio como carpeta de salida", "usa la pantalla de inicio de sesion como ejemplo", "crea un archivo en mi escritorio", "usa python para el script",
            "escribe un script en python", "escribe una prueba para el parser", "pon el boton en azul", "busca el error en el log", "manda el prompt al agente", "revisa mi equipo de agentes",
            "sigue con la tarea", "lanza las pruebas", "inicia el agente de ayer", "cierra la mision",
        ] { assert_eq!(wish(text), None, "{text}"); }
        assert_eq!(wish(&"usa mi computador ".repeat(100)), None, "a long text is not an order");
    }
}
