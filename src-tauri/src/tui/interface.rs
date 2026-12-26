//! Which interface the board draws (bandeja-riel-orbita S7): «Riel · Órbita», the default, the classic one, or one of the
//! three designs of the visual prototype: `órbita` (three seams and a planet), `horizonte` (the edge of a planet that
//! works with AETHER) and `colonia` (a strip of ground where each mission is a dome). The choice is a saved setting, as
//! the planet's ornaments are (`/planet`): `/interfaz <nombre>` switches it from the next frame on and keeps it in the
//! settings file (`{"interface": "clásica"}`) for the next start; with no choice saved, the start draws «Riel · Órbita»
//! (`load_saved`). The Bandeja is not behind it: it opens over all of them.
//!
//! The mode is one process-wide value read by everything that draws or hit-tests the board (`screen_of`), so a frame
//! and the click on it always agree. Under `cfg(test)` it is per test thread and starts classic (a test that wants the
//! rail turns it on, and `load_saved` is what gives the start its default), so no test sees another test's choice.
//!
//! Each design was drawn with a palette of its own, and brings it (`theme::wear`) while the user has not chosen a theme:
//! any theme dresses any interface, and a theme chosen with `/theme` is never changed by `/interfaz`.
use super::theme;

#[cfg(test)]
mod tests;

/// The interfaces, `riel` first: the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Interface {
    Classic,
    #[default]
    Rail,
    Orbit,
    Horizon,
    Colony,
}

impl Interface {
    /// In the order they are offered.
    pub(super) const ALL: [Interface; 5] = [Interface::Rail, Interface::Orbit, Interface::Horizon, Interface::Colony, Interface::Classic];

    /// How the settings file and the notes name it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Interface::Classic => "clásica",
            Interface::Rail => "riel",
            Interface::Orbit => "órbita",
            Interface::Horizon => "horizonte",
            Interface::Colony => "colonia",
        }
    }

    /// What the selector says of it.
    pub(super) fn about(self) -> &'static str {
        match self {
            Interface::Classic => "la interfaz clásica",
            Interface::Rail => "Riel · Órbita",
            Interface::Orbit => "tres columnas sin marcos y un planeta con tus agentes",
            Interface::Horizon => "el chat a todo lo ancho y un planeta que amanece",
            Interface::Colony => "cada misión es una cúpula y las cuotas, depósitos",
        }
    }

    /// The theme it was drawn with.
    fn palette(self) -> &'static str {
        match self {
            Interface::Classic | Interface::Rail => "constelación",
            Interface::Orbit => "nebulosa",
            Interface::Horizon => "medianoche",
            Interface::Colony => "marte",
        }
    }
}

/// The interface of a start with no choice saved.
const DEFAULT: Interface = Interface::Rail;

#[cfg(not(test))]
static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(DEFAULT as u8);

#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::Cell<Interface> = const { std::cell::Cell::new(Interface::Classic) };
}

/// The interface in use.
pub(super) fn current() -> Interface {
    #[cfg(test)]
    return CURRENT.with(std::cell::Cell::get);
    #[cfg(not(test))]
    {
        let saved = CURRENT.load(std::sync::atomic::Ordering::Relaxed);
        Interface::ALL.into_iter().find(|interface| *interface as u8 == saved).unwrap_or(DEFAULT)
    }
}

/// Whether the interface in use is not the classic one: «Riel · Órbita» or one of the designs, which share its keys, its
/// folded projects and its windows.
pub(super) fn rail() -> bool {
    current() != Interface::Classic
}

/// Whether the interface in use is one of the designs of the prototype.
pub(super) fn designed() -> bool {
    design().is_some()
}

/// The design of the prototype in use, `None` with the other interfaces: how the pieces of the conversation are dressed
/// (`chat::Place`).
pub(super) fn design() -> Option<Interface> {
    Some(current()).filter(|interface| matches!(interface, Interface::Orbit | Interface::Horizon | Interface::Colony))
}

/// Uses `interface` from the next frame on (not saved: `command` saves).
pub(super) fn set(interface: Interface) {
    #[cfg(test)]
    CURRENT.with(|cell| cell.set(interface));
    #[cfg(not(test))]
    CURRENT.store(interface as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The interface a word names, whatever the case, accents and blanks: `riel`, `órbita` (`orbita`), `horizonte`,
/// `colonia`, `clásica` (`clasica`, `clásico`). «Riel · Órbita» is the name the rail has always had.
fn named(word: &str) -> Option<Interface> {
    match super::radar::fold(word.trim()).as_str() {
        "riel orbita" | "riel · orbita" => Some(Interface::Rail),
        "clasico" => Some(Interface::Classic),
        word => Interface::ALL.into_iter().find(|interface| super::radar::fold(interface.name()) == word),
    }
}

/// `/interfaz riel, /interfaz órbita … o /interfaz clásica`.
fn offered() -> String {
    let [first @ .., last] = Interface::ALL.map(|interface| format!("/interfaz {}", interface.name()));
    format!("{} o {last}", first.join(", "))
}

/// At start: the interface the settings file names (a saved `clásica` stays classic), «Riel · Órbita» when it names
/// none or something else. Called once the saved theme is loaded: with none, the interface wears its own.
pub(super) fn load_saved() {
    let interface = super::settings::saved_interface().as_deref().and_then(named).unwrap_or(DEFAULT);
    set(interface);
    theme::wear(interface.palette());
}

/// `/interfaz` alone says which one is in use; `/interfaz <nombre>` switches to it and saves it. A choice that cannot be
/// saved still applies to this session and the sentence says so; a word that names none changes nothing.
pub(super) fn command(arg: &str) -> String {
    if arg.trim().is_empty() {
        return format!("Interfaz {}. Cámbiala con {}.", current().name(), offered());
    }
    let Some(interface) = named(arg) else {
        return format!("No hay ninguna interfaz «{}». Hay cinco: {}.", arg.trim(), offered());
    };
    set(interface);
    // Said only when it is news: the palette of a design comes with it.
    let worn = theme::wear(interface.palette()) && designed();
    let what = if worn { format!("{}, con su tema «{}»", interface.name(), interface.palette()) } else { interface.name().to_owned() };
    match super::settings::save_interface(interface.name()) {
        Ok(()) => format!("Interfaz {what}."),
        Err(_) => format!("Interfaz {what} solo en esta sesión: no se pudo guardar la elección."),
    }
}
