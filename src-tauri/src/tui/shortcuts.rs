//! The shortcuts of the terminal in one table (terminal-manager S6, S10): every key the key machine (`keys`) and the
//! terminal view bind, where it works and what it does, in the words of the UI. It only describes: what a key does stays
//! in `keys`. The help window (`help.rs`) lists the whole table, grouped by context; the contextual key bar of the input
//! row (`keybar.rs`) offers a few of its rows per context (`BAR_*`), each with a short word of its own.

#[cfg(test)]
mod tests;

/// Anywhere: navigation, the input, an attached terminal (the picker modal keeps its own keys).
pub(crate) const GLOBAL: &str = "en cualquier sitio";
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
/// The command preview over the input (a line that starts with `/`).
pub(crate) const COMANDO: &str = "sugerencias de comandos";
/// The Ctrl+R search of the message history.
pub(crate) const BUSQUEDA: &str = "búsqueda en el historial";
/// The help window itself (`?` or F1).
pub(crate) const AYUDA: &str = "ayuda";
/// The radar filter while it is typed (`f`).
pub(crate) const FILTRO: &str = "filtro del radar";
/// The Ctrl+F search of the conversation.
pub(crate) const BUSCAR_CHAT: &str = "búsqueda en el chat";
/// The form of the questions AETHER leaves under its answer.
pub(crate) const CUESTIONARIO: &str = "preguntas de AETHER";
/// The suggestions of an `@` word of a message.
pub(crate) const MENCION: &str = "sugerencias de menciones";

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
    row("F1", GLOBAL, "abrir o cerrar esta ayuda (también escribiendo y con una terminal abierta)"),
    row("F2", RADAR_Y_ENTRADA, "con la voz activa (/voz), hablar: abre el micrófono; otra vez, envía lo dicho; durante la respuesta, la interrumpe"),
    row("Esc", RADAR_Y_ENTRADA, "con el micrófono abierto o la voz hablando, cancelar y callar la voz (antes que cualquier otro uso de Esc)"),
    row("Ctrl+1 – 9", GLOBAL, "seleccionar la terminal alojada N: las vivas que lista el radar, numeradas sin huecos como sus pestañas; con una terminal abierta, cambiar el panel a ella"),
    row("q", RADAR, "salir"),
    row("o", RADAR, "abrir la terminal seleccionada en un panel; con Riel, abrir el detalle del agente seleccionado (Esc lo cierra)"),
    row("O", RADAR, "abrir la terminal seleccionada a pantalla completa (modo directo); con Riel, lo mismo que o: el detalle"),
    row("j / k", RADAR, "mover la selección"),
    row("↑ / ↓", RADAR, "mover la selección; al salir de la entrada con Esc, desplazar el chat (j / k vuelven al radar)"),
    row("Enter", RADAR, "sobre un proyecto, plegarlo o desplegarlo; con Riel, sobre un agente, abrir su terminal"),
    row("Espacio / Tab", RADAR, "plegar o desplegar el proyecto"),
    row("i", RADAR, "escribir a AETHER"),
    row("/", RADAR, "escribir un comando"),
    row(":", RADAR, "escribir un comando (alias de /)"),
    row("m", RADAR, "elegir proveedor y modelo (/model o /models)"),
    row("!", RADAR, "Bandeja: lo que te espera (j k moverte, la tecla de cada respuesta, o abrir su terminal, x descartar, u deshacer)"),
    row("c", RADAR, "Cambios: los archivos que modificó cada agente, por agente o por proyecto (→ diff, e editar líneas, Ctrl+S guardar)"),
    row("?", RADAR, "ayuda: la leyenda del radar y todas las teclas"),
    row("f", RADAR, "filtrar el radar por agente, proyecto, título o estado"),
    row("Esc", RADAR, "quitar el filtro del radar"),
    row("> / <", RADAR, "la terminal alojada siguiente o anterior"),
    row("n", RADAR, "nueva terminal: programa y carpeta para /new, o Nube para abrir una sesión; «sí» para tomar el control"),
    row("x", RADAR, "cerrar la terminal alojada seleccionada con /stop (AETHER pide «sí»)"),
    row("R", RADAR, "reiniciar la terminal alojada seleccionada en su carpeta, reanudando su sesión si puede (/restart; AETHER pide «sí»)"),
    row("d", RADAR, "quitar del radar la fila seleccionada: oculta una sesión que Radar solo observa (/hide; /unhide la devuelve, no borra nada), olvida una terminal alojada que ya terminó (/forget; AETHER pide «sí») y cierra una viva (/stop; AETHER pide «sí»)"),
    row("D", RADAR, "limpiar el radar: oculta todas sus filas de una vez, sin preguntar y sin detener ningún proceso (lo mismo que /clear hace con el radar; /open y /unhide las listan y devuelven la que elijas)"),
    row("r", RADAR, "poner nombre a la terminal alojada seleccionada en este equipo; vacío, se lo quita (/alias)"),
    row("h", RADAR, "ver lo que AETHER le envió al agente seleccionado: el handoff de su misión o, si no tiene, la tarea que le escribió"),
    row("y", RADAR, "copiar la última respuesta de AETHER"),
    row("Y", RADAR, "copiar el último bloque de código de la respuesta de AETHER"),
    row("1 – 4", RADAR, "abrir Subagentes, Actividad, Archivos o Mensaje"),
    row("1 / 2 / 3", RADAR, "con un selector abierto y a la vista en el chat: elegir ese botón en vez de abrir la ventana, sin ir al chat («Otra respuesta» y la frase de una peligrosa llevan a la entrada)"),
    row("0", RADAR, "abrir la hoja «Sesión»"),
    row("Home / End", RADAR, "primer o último mensaje del chat"),
    row("Esc", VENTANA, "volver un nivel"),
    row("j / k", VENTANA, "mover dentro de la ventana"),
    row("↑ / ↓", VENTANA, "mover dentro de la ventana"),
    row("PageUp / PageDown", VENTANA, "una página de la ventana"),
    row("Enter", VENTANA, "abrir la ficha del subagente"),
    row("PageUp / PageDown", RADAR_Y_ENTRADA, "desplazar el chat una página"),
    row("Ctrl+↑ / Ctrl+↓", RADAR_Y_ENTRADA, "desplazar el chat unas líneas"),
    row("rueda", ENTRADA, "desplazar el chat, esté donde esté el puntero"),
    row("Ctrl+Home / Ctrl+End", RADAR_Y_ENTRADA, "mensaje más antiguo o más reciente"),
    row("Alt+K / Alt+J", RADAR_Y_ENTRADA, "saltar a tu pregunta anterior o siguiente sin cambiar el borrador"),
    row("Ctrl+X", RADAR_Y_ENTRADA, "cancelar el turno de AETHER (los mensajes en cola se quedan y siguen)"),
    row("Ctrl+C", RADAR_Y_ENTRADA, "borrar la entrada; vacía, cancelar el turno de AETHER; si no, dos veces para salir"),
    row("Ctrl+D", RADAR_Y_ENTRADA, "con la entrada vacía, dos veces para salir"),
    row("Ctrl+F", RADAR_Y_ENTRADA, "buscar en la conversación, también en detalles plegados"),
    row("Ctrl+T", RADAR_Y_ENTRADA, "desplegar o plegar la lista de encargos, arriba a la derecha del chat (también con un clic en ella)"),
    row("Ctrl+P", RADAR_Y_ENTRADA, "desplegar, recorrer o plegar los procesos en marcha fijados sobre la entrada (también con un clic)"),
    row("Alt+S / Alt+O", ENTRADA, "recorrer títulos / abrir o cerrar la sección marcada (también con clic) o los detalles de la respuesta elegida"),
    row("Alt+M", ENTRADA, "elegir un mensaje, y cada vez el anterior (también con un clic en él); Esc lo suelta"),
    row("Alt+C", ENTRADA, "citar la selección o la respuesta elegida; sin ellas, quitar la cita (también con Ctrl+C)"),
    row("Alt+E", ENTRADA, "con un mensaje tuyo elegido y la entrada vacía, traerlo para editarlo y reenviarlo"),
    row("Ctrl+O", ENTRADA, "desplegar o plegar la actividad en foco del chat: cada llamada, sobre qué actuó y cuánto tardó"),
    row("Alt+U", ENTRADA, "desplegar o plegar un mensaje largo tuyo o el encargo de una tarjeta; también puedes pulsar su fila"),
    row("Alt+G", ENTRADA, "saltar al original de la cita en curso o de la última cita enviada"),
    row("Alt+Y", ENTRADA, "copiar entera la respuesta de la selección, o el mensaje elegido; con Mayús, el último código de la respuesta elegida"),
    row("Alt+1…5", RADAR_Y_ENTRADA, "Riel: Conversación, Concentración, Supervisión, Lectura o Desarrollo"),
    row("F7", RADAR_Y_ENTRADA, "Riel: Concentración, solo la conversación, a toda la pantalla; otra vez (o Alt+2), vuelve a las columnas que tenías"),
    row("Alt+[ / Alt+]", RADAR_Y_ENTRADA, "Riel: plegar o restaurar izquierda / derecha; arrastra los separadores para ajustar"),
    row("F8", RADAR_Y_ENTRADA, "en el sitio de las cuotas, ver tus equipos (este PC y tus máquinas: si están encendidos, CPU, memoria y disco); otra vez, las cuotas"),
    row("F4", ENTRADA, "alternar Órbita: general, agente y memoria"),
    row("F6", ENTRADA, "leer código; Tab cambia de bloque, F2 numera, z pliega, F11 amplía, Ctrl+C copia y Esc cierra"),
    row("←", ENTRADA, "con entrada vacía, abrir, recorrer o cerrar la actividad de integración"),
    row("Alt+R", ENTRADA, "con selección o una respuesta elegida, regenerar solo el texto sin herramientas; sin selección, preparar la respuesta de integración en la entrada vacía, sin enviarla"),
    row("clic", RADAR_Y_ENTRADA, "sobre un botón del selector abierto en el chat: elegirlo, como su número (también con una terminal abierta)"),
    row("Enter", ENTRADA, "enviar el mensaje o el comando; con AETHER ocupado, el mensaje queda en cola"),
    row("Esc", ENTRADA, "dejar de escribir (el borrador se guarda): ↑ / ↓ desplazan el chat y j / k mueven el radar"),
    row("Shift+Enter", ENTRADA, "salto de línea"),
    row("Alt+Enter", ENTRADA, "salto de línea"),
    row("Ctrl+J", ENTRADA, "salto de línea"),
    row("\\ + Enter", ENTRADA, "salto de línea"),
    row("↑ / ↓", ENTRADA, "línea anterior o siguiente; en la primera o la última, lo que escribiste antes o después"),
    row("Tab", ENTRADA, "completar el comando sugerido"),
    row("Ctrl+V", ENTRADA, "pegar el portapapeles"),
    row("Alt+V", ENTRADA, "pegar la imagen del portapapeles como [Image #N] (sin imagen, su texto)"),
    row("clic derecho", ENTRADA, "pegar el portapapeles (su texto; si no hay texto, la imagen)"),
    row("arrastrar archivo", ENTRADA, "arrastrar o pegar la ruta de una imagen la adjunta como [Image #N]"),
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
    row("↑", ENTRADA, "con la entrada vacía y mensajes en cola: sacar el último de la cola para editarlo"),
    row("y", ENTRADA, "con la entrada vacía y una pregunta de AETHER abierta: responder «sí» (una peligrosa no: se autoriza con 1 o escribiendo su frase)"),
    row("n", ENTRADA, "con la entrada vacía y una pregunta de AETHER abierta: responder «no» (en mayúscula, o tras elegir «Otra respuesta», «y» y «n» se escriben)"),
    row("1 / 2 / 3", ENTRADA, "con la entrada vacía y un selector abierto y a la vista en el chat: elegir ese botón (una pregunta de AETHER: «Sí», «No», «Otra respuesta»; en una peligrosa «Autorizar», que envía su frase, y «No»; una respuesta con opciones: enviar esa opción)"),
    row("↑ / ↓", COMANDO, "elegir la sugerencia"),
    row("Tab", COMANDO, "completar la sugerencia elegida"),
    row("Enter", COMANDO, "completar una palabra a medias; con el comando completo, ejecutarlo"),
    row("Esc", COMANDO, "ocultar las sugerencias (otra vez, volver al radar)"),
    row("@", ENTRADA, "al empezar una palabra: mencionar una terminal (@t-…), una misión o un archivo del proyecto"),
    row("!", ENTRADA, "escrito al empezar la línea: Enter la ejecuta como comando de shell en la carpeta de la sesión seleccionada (o la de Aether), 30 s como mucho; su salida no va a AETHER"),
    row("Ctrl+C", ENTRADA, "con un comando «!» en curso y la entrada vacía (o desde el radar): detenerlo, antes que el turno de AETHER"),
    row("↑ / ↓", MENCION, "elegir la sugerencia"),
    row("Tab / Enter", MENCION, "completar la mención elegida (va como texto en tu mensaje; otro Enter lo envía)"),
    row("Esc", MENCION, "ocultar las sugerencias de esta palabra"),
    row("Ctrl+R", BUSQUEDA, "la siguiente coincidencia más antigua"),
    row("Enter / →", BUSQUEDA, "poner la coincidencia en la entrada (no envía nada)"),
    row("Esc", BUSQUEDA, "salir sin cambiar el borrador"),
    row("↑ / ↓", CUESTIONARIO, "elegir una respuesta"),
    row("1 – 4", CUESTIONARIO, "elegir esa respuesta, o marcarla si puedes marcar varias"),
    row("Espacio", CUESTIONARIO, "marcar o desmarcar, si puedes marcar varias"),
    row("Enter", CUESTIONARIO, "responder y seguir; en «Enviar», enviar tus respuestas; con las preguntas escondidas, retomarlas"),
    row("← / →", CUESTIONARIO, "volver a una pregunta ya respondida o avanzar"),
    row("letras", CUESTIONARIO, "escribir tu propia respuesta"),
    row("clic", CUESTIONARIO, "sobre una respuesta, una pregunta o una tecla: elegirla, aunque estés escribiendo un mensaje"),
    row("Esc", CUESTIONARIO, "esconder las preguntas y escribir en el chat (si estás escribiendo una respuesta, borrarla)"),
    row("Ctrl+X", CUESTIONARIO, "descartar las preguntas"),
    row("letras", BUSCAR_CHAT, "buscan mientras escribes, sin distinguir mayúsculas; abajo, «N de M»"),
    row("Enter / ↑", BUSCAR_CHAT, "la coincidencia anterior (más antigua)"),
    row("Shift+Enter / ↓", BUSCAR_CHAT, "la coincidencia siguiente (más reciente)"),
    row("Esc / Ctrl+C", BUSCAR_CHAT, "cerrar la búsqueda; la entrada queda como estaba"),
    row("letras", FILTRO, "filtran mientras escribes (sin distinguir mayúsculas ni tildes)"),
    row("Backspace", FILTRO, "borrar la última letra"),
    row("↑ / ↓", FILTRO, "mover la selección entre lo que queda"),
    row("Enter", FILTRO, "mantener el filtro y volver al radar"),
    row("Esc / Ctrl+C", FILTRO, "borrar el filtro y volver al radar"),
    row("j / k", SELECTOR, "mover"),
    row("Enter", SELECTOR, "elegir"),
    row("/", SELECTOR, "buscar entre modelos, perfiles o esfuerzos (Esc borra la búsqueda)"),
    row("Tab / Shift+Tab", SELECTOR, "al iniciar un agente: filtrar por familia o proveedor (opcional)"),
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
    row("Ctrl+↑ / Ctrl+↓", TERMINAL, "desplazar la terminal, como la rueda (↑ / ↓ solas son del programa)"),
    row("arrastrar", TERMINAL, "seleccionar y copiar texto de la terminal"),
    row("clic derecho", TERMINAL, "pegar el portapapeles en la terminal"),
    row("↑ / ↓", AYUDA, "desplazar una línea"),
    row("j / k", AYUDA, "desplazar una línea"),
    row("PageUp / PageDown", AYUDA, "desplazar una página"),
    row("Home / End", AYUDA, "el principio o el final"),
    row("rueda", AYUDA, "desplazar"),
    row("Tab / Shift+Tab", AYUDA, "en un handoff: ir a la sección siguiente o a la anterior (también con un clic en el índice)"),
    row("Esc / q / ?", AYUDA, "cerrar (cualquier otra tecla no hace nada)"),
    row("clic fuera", AYUDA, "cerrar"),
];

/// One key of the contextual key bar (S10): the row of `SHORTCUTS` it offers (`keys` in `context`), the cap the bar draws
/// for it and the word after the cap. A test pins that every hint names a row of the table, so the bar never offers a key
/// the help window does not describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // `context` and `keys` are the link to the table, which only the tests check
pub(crate) struct Hint {
    pub(crate) context: &'static str,
    pub(crate) keys: &'static str,
    pub(crate) cap: &'static str,
    pub(crate) word: &'static str,
}

const fn hint(context: &'static str, keys: &'static str, cap: &'static str, word: &'static str) -> Hint {
    Hint { context, keys, cap, word }
}

/// Navigation: the radar has the keys. The few one starts with, the most useful first (a narrow bar keeps the start);
/// every other key is in the help window `?` opens (tui-remodel S3).
pub(crate) const BAR_RADAR: &[Hint] = &[
    hint(RADAR, "i", "i", "escribir"),
    hint(RADAR, "o", "o", "abrir"),
    hint(RADAR, "n", "n", "nueva"),
    hint(RADAR, "d", "d", "quitar"),
    hint(RADAR, "f", "f", "filtrar"),
    hint(RADAR, "?", "?", "ayuda"),
    hint(RADAR, "q", "q", "salir"),
];
/// Navigation with «Riel · Órbita»: Enter is the terminal of the selected agent and `o` its detail.
pub(crate) const BAR_RIEL: &[Hint] = &[
    hint(RADAR, "i", "i", "escribir"),
    hint(RADAR, "Enter", "Enter", "terminal"),
    hint(RADAR, "o", "o", "detalle"),
    hint(RADAR, "n", "n", "nueva"),
    hint(RADAR, "d", "d", "quitar"),
    hint(RADAR, "f", "f", "filtrar"),
    hint(RADAR, "?", "?", "ayuda"),
    hint(RADAR, "q", "q", "salir"),
];
/// Navigation just out of the input: the arrows read the chat and `j`/`k` are the radar's (keys rule 6).
pub(crate) const BAR_LECTURA: &[Hint] = &[
    hint(RADAR, "i", "i", "escribir"),
    hint(RADAR, "↑ / ↓", "↑ ↓", "chat"),
    hint(RADAR, "j / k", "j k", "radar"),
    hint(RADAR, "?", "?", "ayuda"),
    hint(RADAR, "q", "q", "salir"),
];
/// Navigation with a kept filter on the radar.
pub(crate) const BAR_FILTRADO: &[Hint] = &[
    hint(RADAR, "Esc", "Esc", "quitar"),
    hint(RADAR, "f", "f", "filtro"),
    hint(RADAR, "o", "o", "abrir"),
    hint(RADAR, "i", "i", "escribir"),
    hint(RADAR, "?", "?", "ayuda"),
    hint(RADAR, "q", "q", "salir"),
];
/// The radar filter being typed.
pub(crate) const BAR_FILTRO: &[Hint] = &[
    hint(FILTRO, "Enter", "Enter", "mantener"),
    hint(FILTRO, "Esc / Ctrl+C", "Esc", "borrar"),
    hint(FILTRO, "↑ / ↓", "↑ ↓", "mover"),
];
/// A window of the detail panel is on screen.
pub(crate) const BAR_VENTANA: &[Hint] = &[
    hint(VENTANA, "Esc", "Esc", "volver"),
    hint(VENTANA, "j / k", "j k", "mover"),
    hint(VENTANA, "PageUp / PageDown", "PgUp PgDn", "página"),
    hint(VENTANA, "Enter", "Enter", "ficha"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];
/// Typing to AETHER: how to send, how to leave, and where every other key is (tui-remodel S3).
pub(crate) const BAR_ENTRADA: &[Hint] = &[
    hint(ENTRADA, "Enter", "Enter", "envía"),
    hint(ENTRADA, "Esc", "Esc", "radar"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];
/// The form of AETHER's questions has the keys: it says its own, so here go the ones it does not.
pub(crate) const BAR_CUESTIONARIO: &[Hint] = &[
    hint(CUESTIONARIO, "Ctrl+X", "Ctrl+X", "descartar"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];
/// Typing to AETHER in concentration: only the way back to the other columns.
pub(crate) const BAR_CONCENTRACION: &[Hint] = &[hint(RADAR_Y_ENTRADA, "F7", "F7", "columnas")];
/// A command with the preview of its suggestions.
pub(crate) const BAR_COMANDO: &[Hint] = &[
    hint(COMANDO, "↑ / ↓", "↑ ↓", "elegir"),
    hint(COMANDO, "Tab", "Tab", "completar"),
    hint(COMANDO, "Enter", "Enter", "ejecutar"),
    hint(COMANDO, "Esc", "Esc", "ocultar"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];
/// An `@` word with the preview of its mentions.
pub(crate) const BAR_MENCION: &[Hint] = &[
    hint(MENCION, "↑ / ↓", "↑ ↓", "elegir"),
    hint(MENCION, "Tab / Enter", "Tab", "completar"),
    hint(MENCION, "Esc", "Esc", "ocultar"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];
/// The Ctrl+R search.
pub(crate) const BAR_BUSQUEDA: &[Hint] = &[
    hint(BUSQUEDA, "Ctrl+R", "Ctrl+R", "anterior"),
    hint(BUSQUEDA, "Enter / →", "Enter", "usar"),
    hint(BUSQUEDA, "Esc", "Esc", "salir"),
];
/// The Ctrl+F search of the conversation.
pub(crate) const BAR_BUSCAR_CHAT: &[Hint] = &[
    hint(BUSCAR_CHAT, "Enter / ↑", "Enter", "anterior"),
    hint(BUSCAR_CHAT, "Shift+Enter / ↓", "Shift+Enter", "siguiente"),
    hint(BUSCAR_CHAT, "Esc / Ctrl+C", "Esc", "cerrar"),
];
/// The provider picker and the effort modal.
pub(crate) const BAR_SELECTOR: &[Hint] = &[hint(SELECTOR, "j / k", "j k", "mover"), hint(SELECTOR, "Enter", "Enter", "elegir"), hint(SELECTOR, "Esc / q", "Esc", "cerrar")];
/// The model step of the picker: Esc goes back to the providers there.
pub(crate) const BAR_MODELOS: &[Hint] = &[hint(SELECTOR, "j / k", "j k", "mover"), hint(SELECTOR, "Enter", "Enter", "elegir"), hint(SELECTOR, "Esc / q", "Esc", "volver")];
/// The help window.
pub(crate) const BAR_AYUDA: &[Hint] = &[
    hint(AYUDA, "↑ / ↓", "↑ ↓", "desplazar"),
    hint(AYUDA, "PageUp / PageDown", "PgUp PgDn", "página"),
    hint(AYUDA, "Esc / q / ?", "Esc", "cerrar"),
];
/// The sheet of what AETHER sent an agent, in the place of the help.
pub(crate) const BAR_HANDOFF: &[Hint] = &[
    hint(AYUDA, "↑ / ↓", "↑ ↓", "desplazar"),
    hint(AYUDA, "Tab / Shift+Tab", "Tab", "sección"),
    hint(AYUDA, "PageUp / PageDown", "PgUp PgDn", "página"),
    hint(AYUDA, "Esc / q / ?", "Esc", "cerrar"),
];
/// An attached terminal has the keys (its own status bar says the rest).
pub(crate) const BAR_TERMINAL: &[Hint] = &[
    hint(TERMINAL, "Ctrl+B c / Ctrl+B Tab", "Ctrl+B c", "chat"),
    hint(TERMINAL, "Ctrl+B ?", "Ctrl+B ?", "teclas"),
    hint(TERMINAL, "Ctrl+]", "Ctrl+]", "volver"),
    hint(GLOBAL, "Ctrl+1 – 9", "Ctrl+1–9", "saltar"),
    hint(GLOBAL, "F1", "F1", "ayuda"),
];

/// Every bar, for the tests that pin them to the table.
#[cfg(test)]
pub(crate) const BARS: &[&[Hint]] = &[BAR_RADAR, BAR_RIEL, BAR_LECTURA, BAR_FILTRADO, BAR_FILTRO, BAR_VENTANA, BAR_ENTRADA, BAR_CUESTIONARIO, BAR_CONCENTRACION, BAR_COMANDO, BAR_MENCION, BAR_BUSQUEDA, BAR_BUSCAR_CHAT, BAR_SELECTOR, BAR_MODELOS, BAR_AYUDA, BAR_HANDOFF, BAR_TERMINAL];
