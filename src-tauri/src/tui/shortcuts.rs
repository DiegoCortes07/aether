//! The shortcuts of the terminal in one table (terminal-manager S6, S10): every key the key machine (`keys`) and the
//! terminal view bind, where it works and what it does, in the words of the UI. It only describes: what a key does stays
//! in `keys`. The help screen and the contextual key bar draw from it (T6); until then only the tests read it.
#![cfg_attr(not(test), allow(dead_code))]

#[cfg(test)]
mod tests;

/// The radar has the focus (navigation).
pub(crate) const RADAR: &str = "radar";
/// The input has the focus: what is typed goes to AETHER, or is a command.
pub(crate) const ENTRADA: &str = "entrada";
/// Both of the above, never under a modal.
pub(crate) const RADAR_Y_ENTRADA: &str = "radar y entrada";
/// A window of the detail panel is on screen (navigation focus).
pub(crate) const VENTANA: &str = "ventana";
/// The provider/model picker or the effort modal is open.
pub(crate) const SELECTOR: &str = "selector";
/// A hosted terminal is open (`o`).
pub(crate) const TERMINAL: &str = "terminal";
/// The history mode of an open terminal (`Ctrl+B [`).
pub(crate) const HISTORIAL: &str = "historial de la terminal";

/// One row of the table: the key as the user presses it, where it works, what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shortcut {
    pub(crate) keys: &'static str,
    pub(crate) context: &'static str,
    pub(crate) about: &'static str,
}

const fn row(keys: &'static str, context: &'static str, about: &'static str) -> Shortcut {
    Shortcut { keys, context, about }
}

/// Every shortcut, grouped by context in the order a help screen lists them.
pub(crate) const SHORTCUTS: &[Shortcut] = &[
    row("q", RADAR, "salir"),
    row("o", RADAR, "abrir la terminal seleccionada en un panel"),
    row("O", RADAR, "abrir la terminal seleccionada a pantalla completa (modo directo)"),
    row("j / k", RADAR, "mover la selección"),
    row("↑ / ↓", RADAR, "mover la selección"),
    row("Enter", RADAR, "seleccionar la línea"),
    row("Espacio / Tab", RADAR, "plegar o desplegar el proyecto"),
    row("i", RADAR, "escribir a AETHER"),
    row("/", RADAR, "escribir un comando"),
    row(":", RADAR, "escribir un comando (alias de /)"),
    row("m", RADAR, "elegir proveedor y modelo"),
    row("!", RADAR, "ir al siguiente aviso"),
    row("?", RADAR, "leyenda del cielo"),
    row("y", RADAR, "copiar la última respuesta de AETHER"),
    row("Y", RADAR, "copiar el último bloque de código de la respuesta de AETHER"),
    row("1 – 4", RADAR, "abrir Subagentes, Actividad, Archivos o Mensaje"),
    row("0", RADAR, "abrir la hoja «Sesión»"),
    row("Home / End", RADAR, "primer o último mensaje del chat"),
    row("Esc", VENTANA, "volver un nivel"),
    row("j / k", VENTANA, "mover dentro de la ventana"),
    row("↑ / ↓", VENTANA, "mover dentro de la ventana"),
    row("PageUp / PageDown", VENTANA, "una página de la ventana"),
    row("Enter", VENTANA, "abrir la ficha del subagente"),
    row("PageUp / PageDown", RADAR_Y_ENTRADA, "desplazar el chat una página"),
    row("Ctrl+↑ / Ctrl+↓", RADAR_Y_ENTRADA, "desplazar el chat unas líneas"),
    row("Ctrl+Home / Ctrl+End", RADAR_Y_ENTRADA, "mensaje más antiguo o más reciente"),
    row("Ctrl+X", RADAR_Y_ENTRADA, "cancelar el turno de AETHER"),
    row("Ctrl+C", RADAR_Y_ENTRADA, "borrar la entrada; vacía, cancelar el turno de AETHER; si no, dos veces para salir"),
    row("Ctrl+D", RADAR_Y_ENTRADA, "con la entrada vacía, dos veces para salir"),
    row("Enter", ENTRADA, "enviar el mensaje o el comando"),
    row("Esc", ENTRADA, "volver al radar (el borrador se guarda)"),
    row("Shift+Enter", ENTRADA, "salto de línea"),
    row("Alt+Enter", ENTRADA, "salto de línea"),
    row("Ctrl+J", ENTRADA, "salto de línea"),
    row("\\ + Enter", ENTRADA, "salto de línea"),
    row("↑ / ↓", ENTRADA, "línea anterior o siguiente; en la primera o la última, el historial"),
    row("Tab", ENTRADA, "completar el comando sugerido"),
    row("Ctrl+V", ENTRADA, "pegar el portapapeles"),
    row("Alt+V", ENTRADA, "pegar la imagen del portapapeles como [Image #N] (sin imagen, su texto)"),
    row("clic derecho", ENTRADA, "pegar el portapapeles (su texto; si no hay texto, la imagen)"),
    row("Home / End", ENTRADA, "inicio o final de la línea"),
    row("Ctrl+A / Ctrl+E", ENTRADA, "inicio o final de la línea"),
    row("Ctrl+W", ENTRADA, "borrar la palabra anterior"),
    row("Alt+Backspace", ENTRADA, "borrar la palabra anterior"),
    row("Ctrl+U", ENTRADA, "borrar hasta el inicio de la línea"),
    row("Ctrl+K", ENTRADA, "borrar hasta el final de la línea"),
    row("Ctrl+← / Ctrl+→", ENTRADA, "saltar una palabra"),
    row("Alt+← / Alt+→", ENTRADA, "saltar una palabra"),
    row("Alt+B / Alt+F", ENTRADA, "saltar una palabra"),
    row("Ctrl+Z", ENTRADA, "deshacer la última edición"),
    row("Ctrl+R", ENTRADA, "buscar en el historial de mensajes"),
    row("Ctrl+L", ENTRADA, "limpiar la conversación en pantalla (/clear)"),
    row("j / k", SELECTOR, "mover"),
    row("Enter", SELECTOR, "elegir"),
    row("Esc / q", SELECTOR, "cerrar (o volver a los proveedores)"),
    row("Ctrl+C", SELECTOR, "dos veces para salir"),
    row("Ctrl+]", TERMINAL, "volver sin cerrar la terminal (también desde el chat)"),
    row("Ctrl+C", TERMINAL, "se envía al programa de la terminal"),
    row("clic en AETHER", TERMINAL, "escribir en el chat sin cerrar la terminal (Esc vuelve)"),
    row("Ctrl+B c / Ctrl+B Tab", TERMINAL, "escribir en el chat sin cerrar la terminal"),
    row("Ctrl+B / Esc", TERMINAL, "desde el chat, volver a la terminal (el borrador se guarda)"),
    row("Ctrl+B n / Ctrl+B p", TERMINAL, "pestaña siguiente o anterior: otra terminal alojada"),
    row("Ctrl+B %", TERMINAL, "dividir: otra terminal alojada al lado"),
    row("Ctrl+B o / Ctrl+B flechas", TERMINAL, "cambiar de panel en la vista dividida"),
    row("Ctrl+B x", TERMINAL, "cerrar el panel enfocado (se separa, no se detiene)"),
    row("Ctrl+B z", TERMINAL, "zoom: la terminal ocupa todo; otra vez, vuelve el chat"),
    row("Ctrl+B d", TERMINAL, "volver sin cerrar la terminal"),
    row("Ctrl+B ?", TERMINAL, "mostrar las teclas del prefijo"),
    row("Ctrl+B Ctrl+B", TERMINAL, "enviar Ctrl+B al programa"),
    row("Ctrl+B [", TERMINAL, "modo historial: recorrer lo que la terminal ya mostró"),
    row("Ctrl+B y", TERMINAL, "copiar el texto que muestra la terminal (en el historial, lo que está a la vista)"),
    row("PageUp / PageDown", HISTORIAL, "una página atrás o adelante"),
    row("↑ / ↓", HISTORIAL, "una línea atrás o adelante"),
    row("Home / End", HISTORIAL, "lo más antiguo o la pantalla en vivo"),
    row("/", HISTORIAL, "buscar hacia atrás (Enter busca, Esc cancela)"),
    row("n", HISTORIAL, "la siguiente coincidencia más antigua"),
    row("q / Esc", HISTORIAL, "salir a la pantalla en vivo"),
    row("Ctrl+C", HISTORIAL, "salir a la pantalla en vivo y enviar Ctrl+C al programa"),
    row("rueda", TERMINAL, "el historial de la terminal (si el programa no pidió el ratón; si lo pidió, se le envía)"),
    row("arrastrar", TERMINAL, "seleccionar y copiar texto de la terminal"),
    row("clic derecho", TERMINAL, "pegar el portapapeles en la terminal"),
];
