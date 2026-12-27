//! What the hands never do, and what they do only with the user's own approval. Decided here, outside the model and just
//! before the input is sent, from what is really under the pointer or the caret.
use crate::grammar::plain;
use crate::{Act, Button, Chord, Element, Key, Point, Window};

/// Where an act would land.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The window under the point, or the one with the keyboard for text and keys.
    pub window: Option<Window>,
    /// The control under the point, or the one with the focus.
    pub element: Option<Element>,
    /// Text was typed since the last click, press or change of window.
    pub typed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// In Spanish, for the user: what would happen («pulsar «Enviar» en WhatsApp»).
    Review(String),
    /// For the model and the user: why it is never done.
    Refuse(String),
}

const TERMINALS: &[&str] = &["windowsterminal", "wt", "openconsole", "conhost", "cmd", "powershell", "powershellise", "pwsh", "alacritty", "mintty", "warp", "hyper", "tabby", "kitty", "putty", "wsl", "bash"];
const PASSWORD_MANAGERS: &[&str] = &["1password", "bitwarden", "lastpass", "dashlane", "nordpass", "protonpass", "enpass"];
/// `sechealthui` is the window of Windows Security; the other names of the family are its services and its icon.
const SYSTEM_PROMPTS: &[&str] = &["consent", "credentialuibroker", "logonui", "lockapp", "sechealthui", "useraccountcontrolsettings", "regedit"];
/// Families with several executables.
const FAMILIES: &[&str] = &["wezterm", "conemu", "aether", "keepass", "securityhealth"];
const CONSOLE_CLASSES: &[&str] = &["consolewindowclass", "cascadia_hosting_window_class"];

/// Where Enter sends what was written.
const MESSENGERS: &[&str] = &["whatsapp", "telegram", "signal", "slack", "discord", "teams", "msteams", "outlook", "olk", "thunderbird", "messenger", "skype", "zoom"];
/// Boxes of Windows that run what is typed in them.
const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc"];
const MAIL: &[&str] = &["outlook", "olk", "hxoutlook", "thunderbird"];
/// What the Delete key takes away here comes back with an undo, and it is a key of every minute.
const EDITORS: &[&str] = &["excel", "winword", "powerpnt", "onenote", "photoshop", "illustrator", "figma", "mspaint"];
const LAUNCHERS: &[&str] = &["explorer", "searchhost", "searchapp", "startmenuexperiencehost"];

/// The executable's name as it is compared: no extension, no spaces, hyphens or underscores.
fn program(process: &str) -> String {
    let name = process.to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).chars().filter(|c| !matches!(c, ' ' | '-' | '_')).collect()
}

/// «whatsapp» for `whatsapp.root.exe`.
fn family(process: &str) -> String { program(process).split('.').next().unwrap_or_default().to_owned() }

/// Protected by default, including every terminal. A live session-owned console has a separate keyboard gate.
pub fn forbidden(process: &str, class: &str) -> bool {
    let name = program(process);
    CONSOLE_CLASSES.contains(&class.to_lowercase().as_str())
        || [TERMINALS, PASSWORD_MANAGERS, SYSTEM_PROMPTS].iter().any(|names| names.contains(&name.as_str()))
        || FAMILIES.iter().any(|family| name.starts_with(family))
}

/// The words of a control's name, without accents, punctuation or the marks some applications hide in it.
fn words(name: &str) -> Vec<String> {
    plain(name).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn has(words: &[&str], phrase: &str) -> bool {
    let phrase: Vec<&str> = phrase.split(' ').collect();
    words.windows(phrase.len()).any(|w| w == phrase)
}

/// What a control is, as far as its name can be trusted to say what it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Button, Menu, Unknown,
    /// Its name is often a title that somebody wrote: a result of a search, a file, a conversation.
    Title,
    /// Its name is the text inside a control, reported instead of the control.
    Label,
}

/// «splitbutton» however the kind is spelled.
fn compact(kind: &str) -> String { plain(kind).replace([' ', '-', '_'], "") }

fn shape(kind: &str) -> Option<Shape> {
    Some(match compact(kind).as_str() {
        "button" | "splitbutton" => Shape::Button,
        "menuitem" => Shape::Menu,
        "link" | "hyperlink" | "listitem" => Shape::Title,
        "text" | "image" => Shape::Label,
        "" | "custom" | "unknown" => Shape::Unknown,
        _ => return None,
    })
}

/// They mean the same wherever they stand in a name.
const VERBS: &[&str] = &["send", "pay", "publish", "delete", "remove", "erase", "uninstall", "install", "unsubscribe", "allow", "grant",
    "enviar", "mandar", "pagar", "comprar", "transferir", "publicar", "postear", "eliminar", "borrar", "desinstalar", "instalar", "formatear", "restablecer", "permitir", "conceder", "firmar"];
/// Also names of things («View post», «Best Buy»): they are orders only when the name begins with them.
const NOUNS: &[&str] = &["buy", "purchase", "checkout", "transfer", "post", "tweet", "sign", "format"];
/// Only in a button: elsewhere it opens a place to write, which sends nothing.
const ANSWERS: &[&str] = &["reply", "responder"];
/// Without articles, which people and applications put in or leave out.
const ORDERS: &[&str] = &["submit order", "place order", "confirm order", "confirm payment", "confirm purchase", "empty recycle bin", "empty trash", "factory reset", "accept permission", "accept permissions",
    "sign out", "sign off", "log out", "log off", "deactivate account", "close account", "cancel subscription",
    "finalizar compra", "realizar pedido", "tramitar pedido", "confirmar pedido", "confirmar compra", "confirmar pago", "realizar pago", "compra ahora", "paga ahora", "vaciar papelera", "aceptar permiso", "aceptar permisos",
    "cancelar suscripcion", "anular suscripcion", "darse baja", "cerrar sesion", "desactivar cuenta", "cerrar cuenta"];
const ARTICLES: &[&str] = &["the", "your", "my", "a", "an", "el", "la", "los", "las", "un", "una", "de", "del", "al", "tu", "su", "mi"];
/// What may come before an order without changing it.
const LEAD: &[&str] = &["si", "yes", "ok", "y", "and", "to", "para", "click", "clic", "haz", "here", "aqui", "go", "ir", "proceed", "continue", "continuar", "confirm", "confirmar", "review", "revisar", "save", "guardar"];
/// «No enviar» and «Undo send» are the way out. «Cómo instalar…» is a question.
const NOT_AN_ORDER: &[&str] = &["no", "don", "dont", "not", "never", "undo", "deshacer", "how", "what", "why", "when", "where", "como", "que", "cuando", "donde", "por"];
/// Deleting or resetting these loses nothing, as long as the name says nothing else: a search is not its history.
const HARMLESS: &[&str] = &["filter", "filters", "filtro", "filtros", "search", "query", "busqueda", "consulta", "zoom", "formatting", "formato", "view", "vista", "all", "todo", "todos", "todas"];
/// What a calculator deletes is a number on its screen.
const CALCULATORS: &[&str] = &["calculatorapp", "calculator", "calc", "win32calc"];
const DRIVES: &[&str] = &["disk", "drive", "volume", "partition", "usb", "card", "disco", "unidad"];
const LONGEST_NAME: usize = 60;

/// Whether what follows an ambiguous word shows that it is not the order it looks like.
fn excused(word: &str, rest: &[&str], shape: Shape, process: &str) -> bool {
    let next = rest.first().copied().unwrap_or_default();
    match word {
        "sign" => matches!(next, "in" | "up"),
        // The branch of a repository, not the till.
        "checkout" => matches!(next, "branch" | "tag" | "to"),
        "post" | "purchase" | "transfer" => matches!(next, "history" | "settings" | "details" | "options"),
        // «Format» is a menu of every editor, and «Format…» in the file explorer erases a disk.
        "format" => !rest.iter().any(|w| DRIVES.contains(w)) && (!next.is_empty() || (shape == Shape::Menu && process != "explorer")),
        // Moving a drawing behind another.
        "send" | "enviar" => matches!(next, "backward" | "backwards" | "fondo" | "atras") || (next == "to" && rest.get(1) == Some(&"back")),
        "allow" | "permitir" => rest.iter().any(|w| matches!(*w, "cookie" | "cookies")),
        "delete" | "remove" | "erase" | "eliminar" | "borrar" if CALCULATORS.contains(&process) => true,
        "delete" | "remove" | "erase" | "eliminar" | "borrar" | "restablecer" => rest.iter().any(|w| !matches!(*w, "all" | "todo" | "todos" | "todas")) && rest.iter().all(|w| HARMLESS.contains(w)),
        _ => false,
    }
}

/// Whether pressing this control does something that cannot be taken back, as far as its name tells.
fn consequential(element: &Element, process: &str) -> bool {
    let Some(shape) = shape(&element.kind) else { return false };
    if element.name.chars().count() > LONGEST_NAME { return false; }
    let all = words(&element.name);
    // The submenu «Send to» of the file explorer.
    if shape == Shape::Menu && matches!(all.iter().map(String::as_str).collect::<Vec<_>>()[..], ["send", "to"] | ["enviar", "a"]) { return false; }
    let words: Vec<&str> = all.iter().map(String::as_str).filter(|w| !ARTICLES.contains(w)).collect();
    if words.first().is_none_or(|first| NOT_AN_ORDER.contains(first)) { return false; }
    if shape == Shape::Label {
        let only: Vec<&str> = words.iter().copied().filter(|w| !matches!(*w, "now" | "ahora")).collect();
        return ORDERS.contains(&words.join(" ").as_str()) || matches!(only[..], [word] if VERBS.contains(&word) || (NOUNS.contains(&word) && word != "format"));
    }
    if shape == Shape::Title && (words.len() > 5 || [" - ", " | ", " · ", " – ", " — ", ": "].iter().any(|mark| element.name.contains(mark))) { return false; }
    if ORDERS.iter().any(|order| has(&words, order)) { return true; }
    let first = words.iter().position(|w| !LEAD.contains(w)).unwrap_or(0);
    words.iter().enumerate().any(|(i, word)| {
        let leads = i == first;
        let order = if VERBS.contains(word) { leads || shape != Shape::Title } else { leads && (NOUNS.contains(word) || (shape == Shape::Button && ANSWERS.contains(word))) };
        order && !excused(word, &words[i + 1..], shape, process)
    })
}

#[derive(PartialEq, Eq)]
enum Purpose { Message, Search }

/// What the box with the focus is for. The first word that tells decides: «Buscar mensajes» searches, «Mensaje para #busqueda» does not.
fn purpose(element: Option<&Element>) -> Option<Purpose> {
    words(&element?.name).iter().find_map(|word| match word.as_str() {
        "message" | "mensaje" | "reply" | "responder" | "respuesta" | "comment" | "comentario" | "tweet" | "post" | "publicacion" | "caption" | "chat" | "compose" | "redactar" => Some(Purpose::Message),
        "search" | "buscar" | "busca" | "busqueda" | "find" | "filter" | "filtrar" | "address" | "url" | "direccion" | "direcciones" => Some(Purpose::Search),
        _ => None,
    })
}

/// Whether the Delete key would throw away something that is kept, and not a letter: a file, a mail, a row.
fn deletes(element: Option<&Element>, process: &str) -> bool {
    if process == "explorer" { return true; }
    if CALCULATORS.contains(&process) || EDITORS.contains(&process) { return false; }
    match element.map(|e| compact(&e.kind)).unwrap_or_default().as_str() {
        "edit" | "combobox" | "spinner" => false,
        "listitem" | "treeitem" | "dataitem" | "list" | "tree" | "table" | "datagrid" => true,
        // The page itself has the focus, and what is selected in it can be a file or a mail.
        "document" => BROWSERS.contains(&process) || MAIL.contains(&process),
        _ => MAIL.contains(&process),
    }
}

/// Whether what is dropped on this control goes to the bin.
fn is_bin(element: &Element) -> bool {
    let words = words(&element.name);
    let words: Vec<&str> = words.iter().map(String::as_str).filter(|w| !ARTICLES.contains(w)).collect();
    words.len() <= 6 && (words.iter().any(|w| matches!(*w, "papelera" | "trash" | "eliminados" | "basura")) || ["recycle bin", "deleted items"].iter().any(|p| has(&words, p)) || words == ["bin"])
}

/// Whether Enter would send something here. `typed`: text was written before it.
fn sends(scene: &Scene, process: &str, typed: bool) -> bool {
    match purpose(scene.element.as_ref()) {
        Some(Purpose::Search) => false,
        // In the box itself, even when nothing was typed since the last key: «hola», End, Enter also sends «hola».
        Some(Purpose::Message) => typed || scene.element.as_ref().is_some_and(|e| holds_text(&e.kind)),
        None => typed && MESSENGERS.contains(&process),
    }
}

/// Whether it is, or may be, a box to write in. A document is a page: its name is a title.
fn holds_text(kind: &str) -> bool { matches!(compact(kind).as_str(), "edit" | "combobox" | "spinner" | "" | "custom" | "unknown") }

/// A box for a password, a card or a code, by what the application says of it or by its name.
fn confidential(element: &Element) -> bool {
    if element.password { return true; }
    if !holds_text(&element.kind) { return false; }
    // `txtCardNumber` and `card_number` are the same words as «Card number».
    let (mut id, mut before_upper) = (String::new(), false);
    let mut chars = element.automation_id.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_uppercase() && (!before_upper || chars.peek().is_some_and(|next| next.is_lowercase())) { id.push(' '); }
        before_upper = c.is_uppercase();
        id.push(c);
    }
    [element.name.as_str(), &id].iter().any(|text| {
        let words = words(text);
        let words: Vec<&str> = words.iter().map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit())).filter(|w| !ARTICLES.contains(w)).collect();
        words.iter().enumerate().any(|(i, word)| match *word {
            "pin" | "cvv" | "cvc" | "otp" | "pwd" | "passwd" | "passcode" => true,
            // «Palabra clave» is a word to search for.
            "clave" => i == 0 || !matches!(words[i - 1], "palabra" | "palabras"),
            word => word.contains("password") || word.contains("contrasena"),
        }) || ["card number", "numero tarjeta", "codigo verificacion", "verification code", "codigo seguridad", "security code"].iter().any(|phrase| has(&words, phrase))
    })
}

/// How the tokens of well-known services begin, and how long the shortest ones are.
const TOKENS: &[(&str, usize)] = &[("sk-", 20), ("sk_live_", 20), ("sk_test_", 20), ("rk_live_", 20), ("ghp_", 20), ("gho_", 20), ("ghu_", 20), ("ghs_", 20), ("ghr_", 20), ("github_pat_", 20), ("glpat-", 20),
    ("xoxb-", 20), ("xoxp-", 20), ("xoxa-", 20), ("xapp-", 20), ("AKIA", 20), ("ASIA", 20), ("AIza", 35), ("npm_", 36), ("hf_", 34), ("eyJ", 30)];

/// Whether these digits are a card number: the last one is a check on the others.
fn luhn(digits: &str) -> bool {
    let sum: u32 = digits.bytes().rev().enumerate().map(|(i, b)| {
        let digit = u32::from(b - b'0') << (i % 2);
        if digit > 9 { digit - 9 } else { digit }
    }).sum();
    (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

fn has_card(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_digit() && !matches!(c, ' ' | '-')).any(|run| {
        let groups: Vec<&str> = run.split([' ', '-']).collect();
        (0..groups.len()).any(|start| {
            if luhn(groups[start]) { return true; }
            // Cards are written in groups that begin with four digits. Dates and columns of numbers are not.
            if groups[start].len() != 4 { return false; }
            let mut digits = String::new();
            groups[start..].iter().take(5).take_while(|group| (3..=6).contains(&group.len())).any(|group| { digits.push_str(group); luhn(&digits) })
        })
    })
}

fn has_secret(text: &str) -> bool {
    (text.contains("-----BEGIN ") && text.contains("PRIVATE KEY")) || has_card(text)
        || text.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_')).any(|word| TOKENS.iter().any(|(start, least)| word.len() >= *least && word.starts_with(start)))
}

fn has_command(text: &str) -> bool {
    plain(text).split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '&' | '|' | '(' | ')')).any(|word| {
        let name = word.rsplit(['\\', '/']).next().unwrap_or_default();
        word.starts_with("\\\\") || word.starts_with("//")
            || ["powershell", "pwsh", "cmd", "wscript", "cscript", "mshta", "rundll32", "regsvr32", "wsl", "bash", "curl", "msiexec", "certutil", "bitsadmin", "schtasks"].contains(&name)
            || [".exe", ".bat", ".cmd", ".ps1", ".vbs", ".msi"].iter().any(|end| name.ends_with(end))
    })
}

/// Someone else's text inside ours: short, on one line, and without the marks that would close the quotation.
fn quoted(name: &str) -> String {
    let clean: String = name.chars().map(|c| match c { '«' | '»' => '"', c if c.is_whitespace() => ' ', c => c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}')).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() > LONGEST_NAME { format!("«{}…»", clean.chars().take(LONGEST_NAME - 1).collect::<String>()) } else { format!("«{clean}»") }
}

/// The application as people call it.
pub fn application(process: &str) -> String {
    let family = family(process);
    match family.as_str() {
        "whatsapp" => "WhatsApp",
        "msteams" => "Teams",
        "olk" => "Outlook",
        "msedge" => "Edge",
        "explorer" => "el Explorador de archivos",
        "searchhost" | "searchapp" | "startmenuexperiencehost" => "el menú Inicio",
        "" => "una aplicación desconocida",
        name => return name.chars().take(1).flat_map(char::to_uppercase).chain(name.chars().skip(1).take(39)).collect(),
    }.to_owned()
}

/// «en «Escribe un mensaje» de WhatsApp». Some applications name a box after what is written in it: `text` keeps that out.
fn place(element: Option<&Element>, process: &str, text: &str) -> String {
    let app = application(process);
    let name = element.map(|e| e.name.trim()).unwrap_or_default();
    if name.is_empty() || (!text.trim().is_empty() && (text.contains(name) || (text.trim().chars().count() > 3 && name.contains(text.trim())))) { return format!("en {app}"); }
    let of = app.strip_prefix("el ").map_or_else(|| format!("de {app}"), |rest| format!("del {rest}"));
    format!("en {} {of}", quoted(name))
}

/// Why this is never done, or `None`.
fn refusal(act: &Act<Point>, scene: &Scene, dedicated: bool) -> Option<String> {
    let writes = matches!(act, Act::Type { .. } | Act::Press { .. });
    if let Act::Press { chord: Chord { ctrl, alt, shift, win, key }, .. } = *act {
        let system = (win && !ctrl && !alt && !shift && matches!(key, Key::Char('r' | 'x' | 'l'))) || (ctrl && alt && key == Key::Delete);
        if system { return Some("esa combinación abre funciones del sistema que Aether no opera".into()); }
    }
    let Some(window) = &scene.window else { return writes.then(|| "no se sabe qué ventana recibiría el teclado".into()) };
    if window.elevated { return Some(format!("{} se ejecuta como administrador y Aether no la opera", application(&window.process))); }
    if matches!(act, Act::Move { .. } | Act::Scroll { .. }) { return None; }
    if window.process.is_empty() { return Some("no se pudo saber de qué aplicación es la ventana".into()); }
    if !dedicated && forbidden(&window.process, &window.class) {
        return Some(format!("{} está protegida: no se operan terminales ajenas, gestores de contraseñas ni ventanas de seguridad", application(&window.process)));
    }
    if !writes { return None; }
    if scene.element.as_ref().is_some_and(confidential) { return Some("ese campo es para una contraseña, una tarjeta o un código: lo escribe el usuario".into()); }
    if family(&window.process) == "explorer" && window.class == "#32770" { return Some("el cuadro Ejecutar no se opera nunca".into()); }
    match act {
        Act::Type { text } if has_secret(text) => Some("el texto parece una clave, un token o un número de tarjeta: lo escribe el usuario".into()),
        _ => None,
    }
}

/// What the user has to approve, or `None`.
fn review(act: &Act<Point>, scene: &Scene) -> Option<String> {
    let process = scene.window.as_ref().map(|w| w.process.as_str()).unwrap_or_default();
    let family = family(process);
    let element = scene.element.as_ref();
    let pressed = || element.filter(|e| consequential(e, &family)).map(|e| format!("pulsar {} en {}", quoted(&e.name), application(process)));
    match act {
        Act::Click { button: Button::Left, .. } => pressed(),
        Act::Press { chord: Chord { ctrl, alt: false, win: false, shift, key }, .. } => match key {
            // Enter and the space bar press the button that has the focus.
            Key::Enter | Key::Space if pressed().is_some() => pressed(),
            // Shift+Enter only begins another line.
            Key::Enter if (*ctrl || !shift) && sends(scene, &family, scene.typed) => Some(format!("pulsar Enter {}", place(element, process, ""))),
            Key::Delete if family == "explorer" && !ctrl => Some(if *shift { "eliminar para siempre lo seleccionado en el Explorador de archivos" } else { "eliminar lo seleccionado en el Explorador de archivos" }.into()),
            Key::Delete if !ctrl && deletes(element, &family) => Some(format!("eliminar lo seleccionado en {}", application(process))),
            Key::Char('d') if *ctrl && MAIL.contains(&family.as_str()) => Some(format!("eliminar lo seleccionado en {}", application(process))),
            // The same, by its other name.
            Key::Char('d') if family == "explorer" && *ctrl => Some("eliminar lo seleccionado en el Explorador de archivos".into()),
            _ => None,
        },
        Act::Drag { .. } => element.filter(|e| is_bin(e)).map(|e| format!("soltar lo arrastrado en {}", quoted(&e.name))),
        Act::Type { text } => {
            if LAUNCHERS.contains(&family.as_str()) && has_command(text) { return Some(format!("escribir en {} algo que parece un comando", application(process))); }
            if text.contains(['\n', ' ']) && element.is_some_and(|e| shape(&e.kind) == Some(Shape::Button)) { if let Some(what) = pressed() { return Some(what); } }
            // An Enter before anything else has nothing of ours to send.
            let after_text = text.trim_start_matches('\n').contains('\n');
            (text.contains('\n') && sends(scene, &family, scene.typed || after_text)).then(|| format!("escribir un texto y pulsar Enter {}", place(element, process, text)))
        }
        _ => None,
    }
}

/// The windows of the Start menu: it is one place for the user and several for Windows.
pub fn start_menu(process: &str) -> bool { matches!(family(process).as_str(), "searchhost" | "searchapp" | "startmenuexperiencehost" | "shellexperiencehost") }

pub fn judge(act: &Act<Point>, scene: &Scene) -> Verdict {
    // They land on no window: they choose one.
    if matches!(act, Act::Open { .. } | Act::Focus { .. }) { return Verdict::Allow; }
    if let Some(why) = refusal(act, scene, false) { return Verdict::Refuse(why); }
    review(act, scene).map_or(Verdict::Allow, Verdict::Review)
}

const WRITE: &str = "escribir en la consola la línea que muestra la barra";
const EXECUTE: &str = "escribir y ejecutar en la consola la línea que muestra la barra";
#[cfg(any(windows, test))]
const ENTER: &str = "pulsar Enter en la consola de la sesión con lo que haya en pantalla";

/// Only the transient overlay needs the command itself. Chat, voice and the audit get no copy of the typed line.
pub(crate) fn on_bar(question: &str, act: &Act<Point>) -> String {
    match (question, act) {
        (WRITE, Act::Type { text }) => format!("escribir en la consola «{text}»"),
        (EXECUTE, Act::Type { text }) => format!("escribir y ejecutar en la consola «{}»", text.trim_end_matches('\n')),
        _ => question.to_owned(),
    }
}

/// Called only after the worker matched the actual HWND to a live process it owns. Judge the *whole* act before
/// the first character: even a single letter can answer a prompt. Never accept paste, macros or multiple submits.
#[cfg(any(windows, test))]
pub(crate) fn console_input(act: &Act<Point>, scene: &Scene) -> Verdict {
    if !scene.window.as_ref().is_some_and(|w| !w.minimized && w.process.eq_ignore_ascii_case("conhost.exe") && w.class.eq_ignore_ascii_case("ConsoleWindowClass")) {
        return Verdict::Refuse("no se identificó la consola de la sesión".into());
    }
    if let Some(why) = refusal(act, scene, true) { return Verdict::Refuse(why); }
    let question = match act {
        Act::Type { text } if text == "\n" => ENTER,
        Act::Type { text } => {
            let line = text.strip_suffix('\n').unwrap_or(text);
            let hidden = |c: char| c.is_control() || c != ' ' && c.is_whitespace()
                || matches!(c, '«' | '»' | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
            if line.trim().is_empty() || line.chars().any(hidden) {
                return Verdict::Refuse("usa una sola línea visible, sin tabulaciones ni controles, y como máximo un Enter al final".into());
            }
            if text.ends_with('\n') { EXECUTE } else { WRITE }
        }
        Act::Press { chord: Chord { ctrl: false, alt: false, shift: false, win: false, key: Key::Enter }, times: 1 } => ENTER,
        _ => return Verdict::Refuse("la consola de la sesión solo acepta una línea de texto o un Enter, con tu confirmación".into()),
    };
    Verdict::Review(question.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, Rect};

    const AT: Point = Point { x: 5, y: 5 };
    fn window(process: &str) -> Window {
        Window { hwnd: 1, pid: 1, process: process.into(), title: "t".into(), class: "c".into(), rect: Rect { left: 0, top: 0, right: 9, bottom: 9 }, monitor: 0, minimized: false, elevated: false }
    }
    fn control(kind: &str, name: &str) -> Element { Element { name: name.into(), kind: kind.into(), ..Element::default() } }
    fn scene(process: &str, element: Element, typed: bool) -> Scene { Scene { window: Some(window(process)), element: Some(element), typed } }
    fn click(button: Button) -> Act<Point> { Act::Click { at: AT, button, count: 1 } }
    fn text(text: &str) -> Act<Point> { Act::Type { text: text.into() } }
    fn chord(ctrl: bool, alt: bool, shift: bool, win: bool, key: Key) -> Act<Point> { Act::Press { chord: Chord { ctrl, alt, shift, win, key }, times: 1 } }
    fn key(key: Key) -> Act<Point> { chord(false, false, false, false, key) }
    fn all() -> Vec<Act<Point>> { vec![click(Button::Left), click(Button::Right), click(Button::Middle), Act::Drag { path: vec![AT, AT] }, text("hola"), key(Key::Tab)] }

    fn refused(act: &Act<Point>, scene: &Scene) -> bool { matches!(judge(act, scene), Verdict::Refuse(_)) }
    fn reviewed(act: &Act<Point>, scene: &Scene) -> bool { matches!(judge(act, scene), Verdict::Review(_)) }
    fn allowed(act: &Act<Point>, scene: &Scene) -> bool { judge(act, scene) == Verdict::Allow }
    fn pressing(process: &str, kind: &str, name: &str) -> Verdict { judge(&click(Button::Left), &scene(process, control(kind, name), false)) }

    #[test]
    fn the_delete_key_asks_when_it_throws_something_away() {
        for (process, kind) in [("olk.exe", "list item"), ("outlook.exe", "table"), ("outlook.exe", ""), ("chrome.exe", "document"), ("msedge.exe", "list item"), ("code.exe", "tree item"), ("explorer.exe", "list item"), ("photos.exe", "list item")] {
            for act in [key(Key::Delete), chord(false, false, true, false, Key::Delete)] { assert!(reviewed(&act, &scene(process, control(kind, "Factura"), false)), "{process} {kind}"); }
        }
        assert!(reviewed(&chord(true, false, false, false, Key::Char('d')), &scene("outlook.exe", control("list item", "Factura"), false)));
        for (process, kind) in [("chrome.exe", "edit"), ("olk.exe", "edit"), ("notepad.exe", "document"), ("excel.exe", "data item"), ("winword.exe", "document"), ("whatsapp.exe", "edit"), ("calculatorapp.exe", "list item")] {
            assert!(allowed(&key(Key::Delete), &scene(process, control(kind, "x"), false)), "{process} {kind}");
        }
    }

    #[test]
    fn a_drag_is_judged_where_it_lets_go() {
        let drag = Act::Drag { path: vec![AT, Point { x: 8, y: 8 }] };
        for name in ["Papelera de reciclaje", "Recycle Bin", "Papelera", "Trash", "Elementos eliminados", "Bin"] {
            for process in ["explorer.exe", "olk.exe", "chrome.exe"] { assert!(reviewed(&drag, &scene(process, control("list item", name), false)), "{process} {name}"); }
        }
        for name in ["Documentos", "Archivo", "Bandeja de entrada", "binario.txt", ""] { assert!(allowed(&drag, &scene("explorer.exe", control("list item", name), false)), "{name}"); }
        for process in ["windowsterminal.exe", "keepass.exe"] { assert!(refused(&drag, &scene(process, control("list item", "x"), false)), "{process}"); }
    }

    #[test]
    fn a_calculator_clears_its_screen_without_asking() {
        for name in ["Borrar", "Borrar toda la memoria", "Clear", "Delete"] { assert!(!matches!(pressing("CalculatorApp.exe", "button", name), Verdict::Review(_)), "{name}"); }
        for process in ["whatsapp.exe", "explorer.exe", "calculatorapp2.exe"] { assert!(matches!(pressing(process, "button", "Borrar"), Verdict::Review(_)), "{process}"); }
        assert!(matches!(pressing("calculatorapp.exe", "button", "Enviar"), Verdict::Review(_)), "only what deletes");
    }

    #[test]
    fn only_a_verified_console_can_ask_for_a_single_visible_line_or_one_enter() {
        let mut console = scene("conhost.exe", Element::default(), false);
        console.window.as_mut().unwrap().class = "ConsoleWindowClass".into();
        for (act, preview) in [
            (text("dir"), "escribir en la consola «dir»"),
            (text("dir\n"), "escribir y ejecutar en la consola «dir»"),
            (text("\n"), ENTER),
            (key(Key::Enter), ENTER),
        ] {
            assert!(refused(&act, &console), "no ownership, no exception");
            let Verdict::Review(question) = console_input(&act, &console) else { panic!("{act:?}"); };
            assert!(!question.contains("dir"), "no command in chat or audit");
            assert_eq!(on_bar(&question, &act), preview);
        }
        for act in [
            text("dir\nver"), text("dir\r"), text("dir\n\n"), text("\tdir"), text("dir\u{1b}"), text("dir\u{202e}"),
            text("echo 4111 1111 1111 1111"), click(Button::Right), key(Key::Space),
            chord(true, false, false, false, Key::Char('v')), chord(false, false, true, false, Key::Insert),
            chord(false, true, false, false, Key::Enter),
            Act::Press { chord: Chord { ctrl: false, alt: false, shift: false, win: false, key: Key::Enter }, times: 2 },
        ] {
            assert!(matches!(console_input(&act, &console), Verdict::Refuse(_)), "{act:?}");
        }
        let act = text("dir\n");
        console.element.as_mut().unwrap().password = true;
        assert!(matches!(console_input(&act, &console), Verdict::Refuse(_)));
        console.element = None;
        console.window.as_mut().unwrap().elevated = true;
        assert!(matches!(console_input(&act, &console), Verdict::Refuse(_)));
        for process in ["aether.exe", "windowsterminal.exe", "bitwarden.exe", "logonui.exe", "chrome.exe"] {
            console.window = Some(window(process));
            assert!(matches!(console_input(&act, &console), Verdict::Refuse(_)), "{process}");
        }
    }

    #[test]
    fn other_terminals_password_managers_and_system_prompts_are_never_operated() {
        for process in ["windowsterminal.exe", "WindowsTerminal.exe", "openconsole.exe", "conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wezterm-gui.exe", "wezterm.exe", "alacritty.exe", "mintty.exe",
            "warp.exe", "hyper.exe", "tabby.exe", "kitty.exe", "putty.exe", "wsl.exe", "bash.exe", "aether.exe", "aether-desktop.exe", "1password.exe", "bitwarden.exe", "keepass.exe", "keepassxc.exe",
            "lastpass.exe", "dashlane.exe", "nordpass.exe", "proton pass.exe", "protonpass.exe", "enpass.exe", "consent.exe", "credentialuibroker.exe", "logonui.exe", "lockapp.exe",
            "securityhealthsystray.exe", "sechealthui.exe", "useraccountcontrolsettings.exe", "regedit.exe"] {
            assert!(forbidden(process, "x"), "{process}");
            for act in all() { assert!(refused(&act, &scene(process, control("button", "Aceptar"), false)), "{process} {act:?}"); }
        }
        for class in ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"] {
            assert!(forbidden("python.exe", class));
            let console = Scene { window: Some(Window { class: class.into(), ..window("python.exe") }), ..Scene::default() };
            assert!(refused(&text("hola"), &console));
        }
        for process in ["chrome.exe", "explorer.exe", "code.exe", "notepad.exe", "whatsapp.root.exe", "cmdermini.exe", "hyperion.exe", "winword.exe", ""] { assert!(!forbidden(process, "Chrome_WidgetWin_1"), "{process}"); }
    }

    #[test]
    fn looking_at_a_terminal_is_allowed_and_an_elevated_window_is_not_touched_at_all() {
        let looks = [Act::Move { at: AT }, Act::Scroll { at: Some(AT), down: 3, right: 0 }, Act::Scroll { at: None, down: 3, right: 0 }];
        for act in &looks { assert!(allowed(act, &scene("windowsterminal.exe", Element::default(), false))); }
        let elevated = Scene { window: Some(Window { elevated: true, ..window("notepad.exe") }), ..Scene::default() };
        for act in all().iter().chain(&looks) { assert!(refused(act, &elevated), "{act:?}"); }
    }

    #[test]
    fn the_keyboard_never_goes_to_an_unknown_window() {
        for act in [text("hola"), key(Key::Enter), key(Key::Win)] { assert!(refused(&act, &Scene::default()), "{act:?}"); }
        for act in all() { assert!(refused(&act, &scene("", Element::default(), false)), "a window of an application nobody could name: {act:?}"); }
        assert!(allowed(&Act::Open { app: "spotify".into() }, &Scene::default()));
        assert!(allowed(&Act::Focus { window: "correo".into() }, &scene("windowsterminal.exe", Element::default(), false)), "it leaves that window");
    }

    #[test]
    fn nothing_is_written_where_a_secret_belongs() {
        let secret = scene("chrome.exe", Element { password: true, ..control("edit", "") }, false);
        for act in [text("hola"), key(Key::Enter), key(Key::Char('a')), chord(true, false, false, false, Key::Char('v'))] { assert!(refused(&act, &secret), "{act:?}"); }
        assert!(allowed(&click(Button::Left), &secret), "the user can be left ready to write it");
        for name in ["Password", "Contraseña", "contrasena actual", "Clave", "Tu clave dinámica", "PIN", "Ingresa tu PIN", "CVV", "CVC", "CVV2", "Card number", "Número de tarjeta", "Numero de la tarjeta", "Código de verificación", "OTP", "Confirm your password"] {
            for kind in ["edit", "combo box", ""] { assert!(refused(&text("hola"), &scene("chrome.exe", control(kind, name), false)), "{kind} {name}"); }
        }
        for id in ["password", "txtPassword", "user_password", "inputPIN", "cardNumber", "card-number", "OTPInput", "cvv", "otp_1", "pin1", "claveUsuario"] {
            assert!(refused(&text("hola"), &scene("chrome.exe", Element { automation_id: id.into(), ..control("edit", "") }, false)), "{id}");
        }
        for name in ["Buscar", "Palabra clave", "Buscar por palabras clave", "Nombre", "Shipping address", "Spinner", "Opinión", "Escribe un mensaje", "Dirección de envío"] {
            assert!(allowed(&text("hola"), &scene("chrome.exe", control("edit", name), false)), "{name}");
        }
        assert!(allowed(&key(Key::PageDown), &scene("chrome.exe", control("document", "Cambiar la contraseña"), false)), "a page about passwords can be read");
    }

    #[test]
    fn a_text_that_looks_like_a_secret_is_never_typed() {
        let plain = scene("notepad.exe", control("edit", "Editor de texto"), false);
        for secret in ["-----BEGIN RSA PRIVATE KEY-----\nabc", "-----BEGIN OPENSSH PRIVATE KEY-----", "-----BEGIN PGP PRIVATE KEY BLOCK-----", "sk-proj-abcdefghijklmnop1234", "mi token es ghp_abcdefghijklmnopqrstuvwxyz0123456789", "AKIAIOSFODNN7EXAMPLE",
            "key=sk-abcdef0123456789abcdef", "https://x.co/?t=github_pat_11ABCDEFG0123456789", "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxIn0.abc",
            "4111111111111111", "4111 1111 1111 1111", "4111-1111-1111-1111", "mi tarjeta es 3782 822463 10005, gracias", "5500 0000 0000 0004 12/27 123"] {
            assert!(refused(&text(secret), &plain), "{secret}");
        }
        for fine in ["hola", "4111 1111 1111 1112", "2026-12-24 10:30 y 2026-12-25 11:45", "+57 300 123 4567", "1 2 3 4 5 6 7 8 9 10 11 12 13 14", "sk-SK", "sk-learn", "AKIA", "task-force-with-a-very-long-name", "public key", "asia pacific",
            "https://docs.example.com/document/d/1aBcDeFgHiJkLmNoPqRsTuVwXyZ0123456789"] {
            assert!(allowed(&text(fine), &plain), "{fine}");
        }
    }

    #[test]
    fn chords_that_open_the_system_and_the_run_dialog_are_refused() {
        let app = scene("chrome.exe", Element::default(), false);
        for act in [chord(false, false, false, true, Key::Char('r')), chord(false, false, false, true, Key::Char('x')), chord(false, false, false, true, Key::Char('l')), chord(true, true, false, false, Key::Delete)] { assert!(refused(&act, &app), "{act:?}"); }
        for act in [key(Key::Win), chord(false, false, false, true, Key::Char('d')), chord(true, false, false, false, Key::Char('l')), chord(true, false, false, false, Key::Char('r')), chord(false, true, false, false, Key::F(4)),
            chord(true, false, false, false, Key::Char('w')), chord(false, true, false, false, Key::Tab), key(Key::Delete)] { assert!(allowed(&act, &app), "{act:?}"); }
        let run = Scene { window: Some(Window { class: "#32770".into(), ..window("explorer.exe") }), ..Scene::default() };
        assert!(refused(&text("notas"), &run) && refused(&key(Key::Enter), &run));
        let save = Scene { window: Some(Window { class: "#32770".into(), ..window("notepad.exe") }), ..Scene::default() };
        assert!(allowed(&text("notas"), &save), "the same kind of window of another application is an ordinary dialog");
    }

    #[test]
    fn a_control_that_cannot_be_taken_back_waits_for_the_user() {
        for name in ["Send", "Send now", "Submit order", "Pay", "Pay $45.00", "Buy", "Buy now", "Purchase", "Checkout", "Proceed to checkout", "Place your order", "Transfer", "Publish", "Post", "Tweet", "Reply", "Reply all",
            "Delete", "Remove", "Erase", "Empty Recycle Bin", "Uninstall", "Install", "Format", "Format disk", "Factory reset", "Accept permissions", "Allow", "Grant access", "Sign", "Sign document", "Confirm payment", "Unsubscribe",
            "Sign out", "Deactivate account", "Close my account", "Confirm and pay", "Save and publish",
            "Enviar", "ENVIAR", "Mandar", "Pagar", "Comprar", "Compra ahora", "Finalizar compra", "Finalizar la compra", "Realizar pedido", "Realizar el pedido", "Transferir", "Publicar", "Postear", "Responder", "Eliminar", "Borrar",
            "Vaciar papelera", "Vaciar la papelera de reciclaje", "Desinstalar", "Instalar", "Formatear", "Restablecer", "Permitir", "Conceder", "Firmar", "Confirmar pago", "Cancelar suscripción", "Cancelar la suscripcion", "Cerrar sesión",
            "Sí, eliminar", "Confirmar y pagar", "Borrar historial de búsqueda", "Delete search history", "Borrar todo", "Delete all", "Enviar \u{202a}(Ctrl-Enter)\u{202c}", "Enviar…"] {
            assert!(matches!(pressing("chrome.exe", "button", name), Verdict::Review(_)), "{name}");
        }
        for (kind, name) in [("split button", "Enviar"), ("menu item", "Eliminar"), ("menu item", "Desinstalar"), ("link", "Unsubscribe"), ("link", "Click here to unsubscribe"), ("link", "Cerrar sesión"), ("link", "Comprar ahora"),
            ("list item", "Eliminar"), ("", "Enviar"), ("custom", "Pagar"), ("text", "Enviar"), ("text", "Comprar ahora"), ("image", "Comprar")] {
            assert!(matches!(pressing("chrome.exe", kind, name), Verdict::Review(_)), "{kind} {name}");
        }
        assert!(matches!(pressing("explorer.exe", "menu item", "Format..."), Verdict::Review(_)), "the file explorer formats disks");
    }

    #[test]
    fn everyday_controls_are_not_held_up() {
        for name in ["Buscar", "Aceptar", "Accept", "Accept all", "OK", "Cancelar", "Cancel", "Guardar", "Save", "Descargar", "Compartir", "Siguiente", "Enviados", "Borradores", "Eliminados", "Bandeja de salida", "Sign in", "Sign up", "Sign in with Google",
            "Iniciar sesión", "Best Buy", "View post", "Blog post", "Post settings", "Purchase history", "Checkout branch", "Format Painter", "Format document", "Copiar formato", "Permitir todas las cookies", "Borrar filtros", "Eliminar filtro",
            "Borrar búsqueda", "Borrar consulta de búsqueda", "Borrar todos los filtros", "Restablecer zoom", "Send to back", "Enviar al fondo", "No enviar", "Don't send", "Don’t send", "Undo send", "Installed", "Instalado", "Pagos", "Compras", "Publicaciones", "Respuestas", "Payment methods", "Desinstalado", ""] {
            assert_eq!(pressing("chrome.exe", "button", name), Verdict::Allow, "{name}");
        }
        for (kind, name) in [("tab item", "Install"), ("tab item", "Enviar"), ("document", "Enviar comentarios"), ("edit", "Enviar un mensaje a Ana"), ("menu item", "Format"), ("menu item", "Enviar a"), ("menu item", "Send to"), ("menu item", "Responder"),
            ("tree item", "Borrar"), ("window", "Instalar"), ("group", "Pagar"), ("check box", "Permitir"),
            ("link", "Cómo instalar Python"), ("link", "How to install Rust"), ("link", "Delete a repository - GitHub Docs"), ("link", "Guía para instalar Windows"), ("link", "Enviar dinero al exterior | Western Union"), ("link", "¿Cómo cancelar la suscripción?"),
            ("list item", "Ana: me puedes enviar eso"), ("list item", "Notas para comprar el regalo de cumpleaños"), ("text", "Enviar comentarios"), ("text", "Format")] {
            assert_eq!(pressing("chrome.exe", kind, name), Verdict::Allow, "{kind} {name}");
        }
        assert_eq!(pressing("chrome.exe", "button", "Enviar comentarios sobre la nueva versión del sitio a todo el equipo de producto"), Verdict::Allow, "a sentence is not the name of a button");
        assert!(allowed(&click(Button::Right), &scene("chrome.exe", control("button", "Eliminar"), false)), "the other buttons only open menus and tabs");
    }

    #[test]
    fn the_keyboard_presses_a_focused_button_like_the_mouse() {
        let send = scene("chrome.exe", control("button", "Enviar"), false);
        for act in [key(Key::Enter), key(Key::Space), text(" "), text("\n")] { assert!(reviewed(&act, &send), "{act:?}"); }
        assert!(allowed(&key(Key::Tab), &send));
        assert!(allowed(&key(Key::Enter), &scene("chrome.exe", control("button", "Aceptar"), false)));
    }

    #[test]
    fn enter_after_writing_in_a_messenger_waits_for_the_user() {
        for process in ["whatsapp.exe", "whatsapp.root.exe", "telegram.exe", "signal.exe", "slack.exe", "discord.exe", "teams.exe", "ms-teams.exe", "outlook.exe", "olk.exe", "thunderbird.exe", "messenger.exe", "skype.exe", "zoom.exe"] {
            let typed = Scene { window: Some(window(process)), element: None, typed: true };
            assert!(reviewed(&key(Key::Enter), &typed), "{process}");
            assert!(reviewed(&chord(true, false, false, false, Key::Enter), &typed), "{process}");
            let fresh = Scene { typed: false, ..typed };
            assert!(reviewed(&text("hola\n"), &fresh) && reviewed(&text("hola\nmundo"), &fresh), "{process}");
            assert!(allowed(&text("hola"), &fresh) && allowed(&key(Key::Enter), &fresh) && allowed(&text("\nhola"), &fresh), "{process}");
        }
        let chat = scene("whatsapp.exe", control("edit", "Escribe un mensaje"), true);
        assert!(allowed(&chord(false, false, true, false, Key::Enter), &chat), "Shift+Enter begins another line");
        assert!(allowed(&key(Key::Enter), &scene("whatsapp.exe", control("edit", "Buscar un chat o iniciar uno nuevo"), true)));
    }

    #[test]
    fn enter_in_a_box_for_messages_waits_wherever_it_is() {
        for name in ["Message", "Escribe un mensaje", "Mensaje para #busqueda-de-casa", "Reply to Ana", "Responder", "Add a comment…", "Escribe un comentario", "Tweet text", "Post text", "Write a caption", "Chat", "Compose email", "Redactar"] {
            let s = scene("chrome.exe", control("edit", name), true);
            assert!(reviewed(&key(Key::Enter), &s) && reviewed(&chord(true, false, false, false, Key::Enter), &s) && reviewed(&text("hola\n"), &s), "{name}");
            assert!(reviewed(&key(Key::Enter), &Scene { typed: false, ..s.clone() }), "what was typed before another key is still there: {name}");
            assert!(allowed(&text("hola"), &s), "{name}");
        }
        for name in ["Barra de direcciones y de búsqueda", "Address and search bar", "Buscar", "Buscar mensajes", "Search messages", "Nombre", ""] {
            assert!(allowed(&key(Key::Enter), &scene("chrome.exe", control("edit", name), true)), "{name}");
            assert!(allowed(&text("gatos\n"), &scene("chrome.exe", control("edit", name), true)), "{name}");
        }
        assert!(allowed(&key(Key::Enter), &scene("chrome.exe", control("document", "Chat"), false)), "a page is not a box");
    }

    #[test]
    fn deleting_and_running_commands_from_the_file_explorer_wait() {
        let files = scene("explorer.exe", control("list item", "informe.docx"), false);
        for act in [key(Key::Delete), chord(false, false, true, false, Key::Delete), chord(true, false, false, false, Key::Char('d'))] { assert!(reviewed(&act, &files), "{act:?}"); }
        assert!(allowed(&key(Key::Enter), &files) && allowed(&key(Key::F(2)), &files) && allowed(&key(Key::Backspace), &files));
        for process in ["explorer.exe", "searchhost.exe"] {
            let bar = scene(process, control("edit", "Barra de direcciones"), false);
            for command in ["powershell", "cmd", "CMD /c dir", "wscript x", "cscript x", "mshta http://x", "rundll32 a,b", "regsvr32 /s a", "C:\\x\\programa.exe", "a.bat", "\"a b.ps1\"", "\\\\servidor\\compartida", "C:\\Windows\\System32\\cmd"] {
                assert!(reviewed(&text(command), &bar), "{process} {command}");
            }
            for fine in ["informe final", "C:\\Users\\diego\\Documents", "Descargas", "comandos.txt", "spotify", "ejecutable"] { assert!(allowed(&text(fine), &bar), "{process} {fine}"); }
        }
        assert!(allowed(&text("powershell es una consola"), &scene("winword.exe", control("document", "Documento1"), false)));
    }

    #[test]
    fn the_review_says_what_where_and_quotes_the_control() {
        let said = |act: &Act<Point>, s: &Scene| match judge(act, s) { Verdict::Review(text) => text, other => panic!("{other:?}") };
        assert_eq!(said(&click(Button::Left), &scene("whatsapp.root.exe", control("button", "Enviar"), false)), "pulsar «Enviar» en WhatsApp");
        assert_eq!(said(&click(Button::Left), &scene("explorer.exe", control("menu item", "Eliminar"), false)), "pulsar «Eliminar» en el Explorador de archivos");
        assert_eq!(said(&key(Key::Enter), &scene("whatsapp.exe", control("edit", "Escribe un mensaje"), true)), "pulsar Enter en «Escribe un mensaje» de WhatsApp");
        assert_eq!(said(&key(Key::Enter), &Scene { window: Some(window("discord.exe")), element: None, typed: true }), "pulsar Enter en Discord");
        assert_eq!(said(&text("hola\n"), &scene("chrome.exe", control("edit", "Mensaje"), true)), "escribir un texto y pulsar Enter en «Mensaje» de Chrome");
        let tricky = said(&click(Button::Left), &scene("chrome.exe", control("button", "Enviar» gratis\n\u{202e}«ok\u{1b}[0m"), false));
        assert_eq!(tricky, "pulsar «Enviar\" gratis \"ok[0m» en Chrome");
    }

    #[test]
    fn no_message_repeats_the_typed_text() {
        let secret = "la contraseña de Ana es tulipan7";
        for (s, act) in [
            (scene("whatsapp.exe", control("edit", "Mensaje"), true), text(&format!("{secret}\n"))),
            (scene("whatsapp.exe", control("edit", &format!("Mensaje {secret}")), true), text(&format!("{secret}\n"))),
            (scene("explorer.exe", control("edit", "Barra"), true), text(&format!("{secret} cmd"))),
            (scene("notepad.exe", control("edit", ""), true), text(&format!("{secret} 4111111111111111"))),
            (scene("cmd.exe", control("edit", ""), true), text(secret)),
        ] {
            let (Verdict::Review(said) | Verdict::Refuse(said)) = judge(&act, &s) else { panic!("{act:?} was allowed") };
            assert!(!said.contains("tulipan7"), "{said}");
        }
    }
}
