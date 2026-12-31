//! Which quotas the board shows (`/cuotas`): every one by default; `/cuotas quitar <nombre>` hides one and
//! `/cuotas agregar <nombre>` brings it back. The choice is a saved setting, like the interface and the planet's
//! ornaments: it applies from the next frame on to the right column of «Riel · Órbita», its one-line form over the chat
//! and the classic quota panel, and it is kept in the settings file (`{"hidden_quotas": ["codex"]}`) for the next start.
//! Hiding only takes a provider off the screen: its reading, its alerts and what AETHER knows of it are unchanged.
//!
//! The set is one process-wide value read by everything that draws the board, so every frame agrees. Under
//! `cfg(test)` it is per test thread and starts empty, so no test sees another test's choice.

use crate::assistant::registry;

#[cfg(test)]
mod tests;

/// The quotas the board can show, by panel id, with the name it is drawn with and the other words that name it.
/// The direct API spend rows come from the registry (`known`).
const FIXED: [(&str, &str, &[&str]); 5] = [
    ("claude", "Claude", &["claude", "claude code", "anthropic"]),
    ("codex", "Codex", &["codex", "openai"]),
    ("agy", "Antigravity", &["antigravity", "agy", "gemini"]),
    (super::OPENCODE_GO, super::OPENCODE_GO_NAME, &["opencode go", "opencode-go", "opencodego", "go", "opencode"]),
    ("deepseek", "DeepSeek", &["deepseek"]),
];

#[cfg(not(test))]
static HIDDEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
thread_local! {
    static HIDDEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The ids of the quotas the user took off the board.
pub(in crate::tui) fn hidden() -> Vec<String> {
    #[cfg(test)]
    return HIDDEN.with(|h| h.borrow().clone());
    #[cfg(not(test))]
    return HIDDEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
}

fn set(ids: Vec<String>) {
    #[cfg(test)]
    HIDDEN.with(|h| *h.borrow_mut() = ids);
    #[cfg(not(test))]
    {
        *HIDDEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ids;
    }
}

/// At start: the quotas the settings file hides (ids it does not know are kept, so a newer build's choice survives).
pub(in crate::tui) fn load_saved() {
    set(crate::tui::settings::saved_hidden_quotas());
}

/// Every quota the board can show: id, drawn name and the words that name it, in the board's order, one per id.
fn known() -> Vec<(&'static str, &'static str, Vec<String>)> {
    let mut all: Vec<(&'static str, &'static str, Vec<String>)> = FIXED.iter().map(|(id, name, words)| (*id, *name, words.iter().map(|w| (*w).to_owned()).collect())).collect();
    for engine in registry::ENGINES.iter().filter(|e| crate::assistant::pricing::is_priced(e.id)) {
        if !all.iter().any(|(id, _, _)| *id == engine.id) {
            all.push((engine.id, engine.label, vec![engine.id.to_owned(), engine.label.to_owned()]));
        }
    }
    all
}

/// The quota a word names, whatever its case, accents, hyphens and blanks; the fixed providers' words win over a
/// spend row's.
fn named(word: &str) -> Option<(&'static str, &'static str)> {
    let fold = |s: &str| super::super::radar::fold(&s.replace(['-', '_'], " ")).split_whitespace().collect::<Vec<_>>().join(" ");
    let wanted = fold(word);
    if wanted.is_empty() {
        return None;
    }
    known().into_iter().find(|(id, name, words)| fold(id) == wanted || fold(name) == wanted || words.iter().any(|w| fold(w) == wanted)).map(|(id, name, _)| (id, name))
}

/// The names of every quota the board can show, split into shown and hidden.
fn listing() -> (Vec<&'static str>, Vec<&'static str>) {
    let hidden = hidden();
    let (mut shown, mut gone) = (Vec::new(), Vec::new());
    for (id, name, _) in known() {
        if hidden.iter().any(|h| h == id) { gone.push(name) } else { shown.push(name) }
    }
    (shown, gone)
}

/// The names that can be completed after `/cuotas agregar` or `/cuotas quitar`, with whether each is shown now.
pub(in crate::tui) fn choices() -> Vec<(&'static str, bool)> {
    let hidden = hidden();
    known().into_iter().map(|(id, name, _)| (name, !hidden.iter().any(|h| h == id))).collect()
}

const USAGE: &str = "Uso: /cuotas, /cuotas quitar <nombre>, /cuotas agregar <nombre> (también: todas), /cuotas equipos o /cuotas ver.";

fn list(names: &[&str]) -> String {
    if names.is_empty() { "ninguna".to_owned() } else { names.join(", ") }
}

/// Whether a verb of `/cuotas` brings a quota back (`agregar`, `añadir`, `mostrar`) or takes it off (`quitar`,
/// `ocultar`); `None` for any other word.
pub(in crate::tui) fn shows(verb: &str) -> Option<bool> {
    match super::super::radar::fold(verb).as_str() {
        "agregar" | "añadir" | "anadir" | "mostrar" | "add" | "show" => Some(true),
        "quitar" | "ocultar" | "remove" | "hide" => Some(false),
        _ => None,
    }
}

/// Which of the two things the corner of the quotas shows after `/cuotas equipos` (true) or `/cuotas ver` (false);
/// `None` for any other word.
fn turns(word: &str) -> Option<bool> {
    match super::super::radar::fold(word).as_str() {
        "equipos" | "equipo" | "maquinas" => Some(true),
        "ver" | "cuotas" => Some(false),
        _ => None,
    }
}

/// `/cuotas equipos` puts the person's machines in the corner of the quotas and `/cuotas ver` brings the quotas back
/// (`super::fleet`, F8), which no file remembers. `/cuotas` alone says what is shown and what is hidden;
/// `/cuotas quitar <nombre>` (or `ocultar`) takes a quota off the board and `/cuotas agregar <nombre>` (or `mostrar`,
/// `añadir`) brings it back; `todas` names every one. That choice is saved; one that cannot be saved still applies to
/// this session and the sentence says so.
pub(in crate::tui) fn command(arg: &str) -> String {
    let arg = arg.trim();
    if arg.is_empty() {
        let (shown, hidden) = listing();
        return format!("Cuotas en pantalla: {}. Ocultas: {}. Quita una con /cuotas quitar <nombre> o vuelve a mostrarla con /cuotas agregar <nombre>. Con F8 ves tus equipos en su lugar.", list(&shown), list(&hidden));
    }
    if let Some(machines) = turns(arg) {
        super::fleet::show(machines);
        let done = if machines { "Tus equipos están en el sitio de las cuotas. Con F8 o /cuotas ver vuelven las cuotas." }
            else { "Las cuotas vuelven a su sitio. Con F8 o /cuotas equipos ves tus equipos." };
        return if super::fleet::hidden() { format!("{done} Ahora no se ve: muestra la columna derecha con Alt+], sal del inspector con F4 o de concentración con F7.") } else { done.to_owned() };
    }
    let (verb, rest) = arg.split_once(char::is_whitespace).map_or((arg, ""), |(v, r)| (v, r.trim()));
    let Some(show) = shows(verb) else { return USAGE.to_owned() };
    if rest.is_empty() {
        return USAGE.to_owned();
    }
    let mut ids = hidden();
    let done = if super::super::radar::fold(rest) == "todas" {
        if show {
            ids.clear();
            "Todas las cuotas vuelven a estar en pantalla".to_owned()
        } else {
            ids = known().into_iter().map(|(id, _, _)| id.to_owned()).collect();
            "Todas las cuotas quedan ocultas".to_owned()
        }
    } else {
        let Some((id, name)) = named(rest) else {
            let (mut all, hidden) = listing();
            all.extend(hidden);
            return format!("No hay ninguna cuota «{rest}». Puedes nombrar: {}.", all.join(", "));
        };
        let is_hidden = ids.iter().any(|h| h == id);
        if show != is_hidden {
            return format!("{name} ya {} en pantalla.", if show { "está" } else { "no está" });
        }
        if show {
            ids.retain(|h| h != id);
            format!("{name} vuelve a estar en pantalla")
        } else {
            ids.push(id.to_owned());
            format!("{name} queda oculta")
        }
    };
    set(ids.clone());
    match crate::tui::settings::save_hidden_quotas(&ids) {
        Ok(()) => format!("{done}."),
        Err(_) => format!("{done} solo en esta sesión: no se pudo guardar la elección."),
    }
}
