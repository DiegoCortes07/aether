//! Which interface the board draws (bandeja-riel-orbita S7): «Riel · Órbita», the default, or the classic one. The choice
//! is a saved setting, as the planet's ornaments are (`/planet`): `/interfaz riel` and `/interfaz clásica` switch it from
//! the next frame on and keep it in the settings file (`{"interface": "clásica"}`) for the next start; with no choice
//! saved, the start draws «Riel · Órbita» (`load_saved`). The Bandeja is not behind it: it opens over both.
//!
//! The mode is one process-wide value read by everything that draws or hit-tests the board (`screen_of`), so a frame
//! and the click on it always agree. Under `cfg(test)` it is per test thread and starts classic (a test that wants the
//! rail turns it on, and `load_saved` is what gives the start its default), so no test sees another test's choice.

#[cfg(test)]
mod tests;

/// The two interfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Interface {
    Classic,
    Rail,
}

impl Interface {
    /// How the settings file and the notes name it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Interface::Classic => "clásica",
            Interface::Rail => "riel",
        }
    }
}

/// The interface of a start with no choice saved.
const DEFAULT: Interface = Interface::Rail;

#[cfg(not(test))]
static RAIL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(matches!(DEFAULT, Interface::Rail));

#[cfg(test)]
thread_local! {
    static RAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The interface in use.
pub(super) fn current() -> Interface {
    #[cfg(test)]
    let rail = RAIL.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let rail = RAIL.load(std::sync::atomic::Ordering::Relaxed);
    if rail {
        Interface::Rail
    } else {
        Interface::Classic
    }
}

/// Whether «Riel · Órbita» is the interface in use.
pub(super) fn rail() -> bool {
    current() == Interface::Rail
}

/// Uses `interface` from the next frame on (not saved: `command` saves).
pub(super) fn set(interface: Interface) {
    let rail = interface == Interface::Rail;
    #[cfg(test)]
    RAIL.with(|cell| cell.set(rail));
    #[cfg(not(test))]
    RAIL.store(rail, std::sync::atomic::Ordering::Relaxed);
}

/// The interface a word names: `riel`, `clásica` (`clasica`, `clásico`), whatever the case, accents and blanks.
fn named(word: &str) -> Option<Interface> {
    match super::radar::fold(word.trim()).as_str() {
        "riel" | "orbita" | "riel orbita" => Some(Interface::Rail),
        "clasica" | "clasico" => Some(Interface::Classic),
        _ => None,
    }
}

/// At start: the interface the settings file names (a saved `clásica` stays classic), «Riel · Órbita» when it names
/// none or something else.
pub(super) fn load_saved() {
    set(super::settings::saved_interface().as_deref().and_then(named).unwrap_or(DEFAULT));
}

/// `/interfaz` alone says which one is in use; `/interfaz riel` or `/interfaz clásica` switches to it and saves it. A
/// choice that cannot be saved still applies to this session and the sentence says so; a word that names neither
/// changes nothing.
pub(super) fn command(arg: &str) -> String {
    if arg.trim().is_empty() {
        return format!("Interfaz {}. Cámbiala con /interfaz riel o /interfaz clásica.", current().name());
    }
    let Some(interface) = named(arg) else {
        return format!("No hay ninguna interfaz «{}». Hay dos: /interfaz riel o /interfaz clásica.", arg.trim());
    };
    set(interface);
    match super::settings::save_interface(interface.name()) {
        Ok(()) => format!("Interfaz {}.", interface.name()),
        Err(_) => format!("Interfaz {} solo en esta sesión: no se pudo guardar la elección.", interface.name()),
    }
}
