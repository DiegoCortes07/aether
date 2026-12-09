# Tarjetas de sesión y terminales

> **Documento histórico:** describe la interfaz de escritorio retirada (Hilo, Columnas y sus tarjetas; ver `odd/tasks/eliminar-ui-escritorio.md`). El único cliente vigente es la TUI `aether-tui`: el radar, el detalle y el chat de AETHER se documentan en [aether-tui.md](aether-tui.md), [aether-tui-commands.md](aether-tui-commands.md) y [README.md](../README.md).

Para iniciar desde una consola, abre Terminales, elige la carpeta y pulsa **Abrir consola**. Tab ofrece completado en PowerShell, por ejemplo para `cd`. Escribe `claude`, `codex`, `agy` u `opencode`: el agente corre dentro de esa consola, sin un proceso duplicado. Radar solo vincula la tarjeta si la coincidencia de agente, inicio y carpeta es única; si es ambigua no la vincula. Cuando el host observa el fin del agente, retira el vínculo y rechaza escrituras protegidas de esa ejecución. Alias o ejecutables invocados directamente pueden saltarse los marcadores y no vincularse. Los lanzamientos directos y **Continuar aquí** siguen disponibles; consulta [Host de terminales](terminal-host.md).

Hilo y Columnas muestran cada sesión de un agente como una **tarjeta**. Se puede preguntar sobre una tarjeta (Preguntar) y,
cuando Radar aloja la terminal de la sesión, abrirla como una terminal real (Terminal) o continuar aquí una sesión
iniciada en otra terminal (Continuar aquí).

## Tarjetas

Una tarjeta por sesión (Claude Code, Codex, OpenCode, Antigravity, Gentle Shell):

| Zona | Contenido |
|------|-----------|
| Encabezado | agente, carpeta del proyecto, modelo y esfuerzo, estado (trabajando, te necesita, inactivo, terminado, fallido), hora, fuente, acciones |
| Enviado | el último prompt; los turnos anteriores se pliegan en «N turnos anteriores» |
| Respuesta | el último turno: mensajes, herramientas, solicitudes de permiso |
| Subagentes | una tarjeta compacta por subagente; se abre en su propia tarjeta completa |
| Archivos | archivos que la sesión escribió (y, por separado, leyó), cuando la fuente informa rutas |

En Hilo, una tarjeta se lee como un `git log --graph`: sus zonas están sobre un único riel vertical del
color del agente (un nodo por zona, Enviado relleno), y cada subagente se bifurca del riel con un codo redondeado.
El estado es un glifo más su palabra, nunca solo color: `…` trabajando, `?` esperándote, `–` inactivo,
`0` terminado, `1` fallido. El glifo lo dibuja CSS a partir de `data-state`, así que el contenido de texto del
estado sigue siendo solo la palabra. Columnas mantiene sus tarjetas compactas sin el riel.
El personaje del encabezado de la tarjeta y del título de cada subagente adopta una pose según el mismo estado (mano levantada
cuando te espera, ojos cerrados cuando está inactivo, sonrisa y destello cuando terminó, ojos rojos y ceño fruncido
cuando falló; los encabezados de Columnas posan para trabajando, esperando e inactivo). Consulta
`design/system.md` (metáforas de código) y el prototipo `design/thread-graph.html`.

Las tarjetas terminadas suben por encima de las que siguen en curso, así que una sesión nueva siempre aparece al final de
la lista; un prompt nuevo devuelve una familia reanudada al final. La vista nunca se mueve sola al aparecer una
tarjeta, ni siquiera cuando ya estabas al final. Columnas muestra las mismas tarjetas en forma compacta, una columna por agente. Un hijo de
Gentle Shell con un padre observado aparece solo dentro de la tarjeta de ese padre, incluso entre proveedores;
los hijos sin padre observado conservan su propia tarjeta.

**Minimizar** pliega el contenido de una tarjeta principal y deja visible su encabezado y estado; **Restaurar** muestra de nuevo la actividad acumulada y los borradores. El proceso sigue ejecutándose. La elección se conserva al recibir eventos y al cambiar entre Hilo y Columnas, pero no después de reiniciar Radar. Es independiente del botón Minimizar de la vista de terminal.

**Quitar** oculta un subagente individual cuando está inactivo y ninguno de sus descendientes trabaja o espera una respuesta.
No borra archivos, eventos ni contadores, y no detiene procesos. La ocultación se conserva al reiniciar; **Restaurar**
recupera las tarjetas quitadas. La nueva actividad en vivo vuelve a mostrar al subagente; el historial anterior no lo hace.
La acción de quitar una sesión principal conserva su comportamiento anterior.

Otras funciones añaden botones al encabezado de las tarjetas mediante `registerCardAction({id, label, when(card), run(card)})`
(también `window.radarCardActions.register`). `card` es
`{key, agent, sessionId, parentSessionId, project, isSub, actor, actorId, source, state, finished}`.

## Preguntar

**Preguntar** abre un panel dentro de la tarjeta vinculado solo a esa sesión (sin selector de proyecto). Ofrece preguntas
predefinidas (Contexto general, ¿Qué está haciendo ahora?, ¿Qué hace este subagente? para subagentes,
¿Qué decisiones tomó y por qué?, ¿Va bien? ¿Hay riesgos?, ¿Qué archivos cambió?)
y una pregunta libre. Los extractos están activados por defecto en el modo tarjeta; no se envía nada hasta que se marca
la casilla de compartir. Consulta [Asistente de proyecto](assistant.md).

Cuando Radar aloja la terminal de la sesión, aparece una casilla **Incluir las últimas líneas de su terminal**.
Si se marca, la solicitud lleva `includeTerminal: true` y el contexto compartido añade hasta
200 líneas de la terminal como texto plano (sin secuencias de escape). La casilla forma parte de la
selección: cambiarla descarta una respuesta que aún se esté generando.

### El panel: preguntar y hablar, con historial

**Preguntar** abre, dentro de la propia tarjeta, un panel con aspecto de REPL (`.sc-zone.sc-ask`; también en las tarjetas
compactas de Columnas). Cerrar (**Cerrar**, `Esc` o el botón **Preguntar** de la tarjeta) lo oculta pero conserva el historial;
volver a abrirlo lo muestra de nuevo.

- **Cabecera**: `Preguntar · N` (N = entradas del historial), el destino (`ask → claude → sesión completa`) y **Ocultar** /
  **Mostrar**, que pliega todo el cuerpo y deja visibles la cabecera y la cuenta. Ocultar no borra nada ni detiene nada.
- **Historial**: cada pregunta o mensaje es una entrada nativa `<details>` (accesible con teclado), la más reciente abajo y
  abierta, las anteriores plegadas y cada una se puede abrir. La línea resumen se lee `▾ ?> ¿Qué está haciendo ahora?   21:48 ·
  modelo` o `▾ >_ ejecuta los tests   21:50 · enviado`. El cuerpo de una respuesta usa líneas con margen:
  `● observado │ …`, `◐ interpretación │ …`, `○ no se sabe │ …`; las referencias son `[e1]` con la etiqueta en el título;
  un error es un bloque de hallazgo. Las entradas nuevas conservan la posición de lectura; el historial se desplaza manualmente. Mientras se espera aparece una línea de trabajo con un cursor `▍` parpadeante (sin
  parpadeo si el sistema pide menos movimiento).
- **Modos** (dos botones con texto): **?> Preguntar** (preguntas predefinidas, la línea `?>`, la casilla de consentimiento y
  «Ver qué se envía», como se describe arriba) y **>_ Hablar**.

#### Hablar

**Hablar** escribe un mensaje en la terminal que Radar aloja para esa sesión, para indicarle algo al agente en ejecución sin
abrir la vista de la terminal. No pasa por Antigravity ni sale del equipo, así que no hay casilla de consentimiento; el panel lo
dice: «Se escribe en la terminal de esta sesión».

- Solo se activa si `hostedFor(sessionId)` está en ejecución. Enviar llama a `term_write` con el id de **esa** terminal y los
  bytes del texto en base64, con la misma codificación UTF-8 que las teclas de la vista de la terminal, y después una segunda
  escritura con el retorno de carro (`\r`). Para reducir que el agente confunda Enter con parte del pegado, mensajes de al menos
  1024 bytes UTF-8 esperan al menos 3 s; además se observa un silencio de 250 ms en la salida (`idleMs`), con un máximo de 4 s
  si hay actividad continua. Sin salida, el límite es 1,2 s para mensajes cortos y 3 s para largos; si el host no informa `idleMs`,
  la pausa es 150 ms o 3 s respectivamente. Esta espera es una **heurística**, no una confirmación de que el agente aceptó el texto:
  algunos agentes pueden tardar más y tratar Enter como salto de línea. La espera de 3 s aún no está demostrada con proveedores reales.
  No se reintenta Enter automáticamente. Antes de cada escritura, incluso Enter y Esc, el host valida bajo el mismo bloqueo el vínculo y,
  en consolas, la identidad única de la ejecución; si ya observó su fin, rechaza la escritura sin enviar bytes. Un host anterior no
  admite estas escrituras protegidas: se rechazan, sin volver a una escritura insegura. La protección solo cubre cambios ya observados por
  el host, no transiciones del proceso que aún no haya observado, y no confirma que el agente haya aceptado el texto. Si falla el envío,
  se conserva el borrador; el texto ya escrito puede permanecer en la terminal, compruébalo antes de volver a enviarlo.
  Un subagente de Claude vive dentro de la sesión de su padre y no tiene terminal propia, así que su tarjeta no puede hablar.
- `Enter` en el campo envía; un texto vacío no envía nada; con un error el texto escrito se conserva y el fallo aparece como
  bloque de hallazgo («No se pudo escribir en la terminal.»).
- **↵ Enter** envía solo `\r` y **Esc** envía solo `\x1b`, útiles para contestar o interrumpir un aviso del agente. Las teclas no
  se guardan en el historial.
- Sin terminal viva aparece «Esta sesión no tiene una terminal de Radar» y, si la tarjeta se puede continuar (exactamente la condición
  de **Continuar aquí**), un botón **Continuar aquí** que ejecuta esa misma acción; si no, solo el aviso.

#### Historial guardado

Cada pregunta y cada mensaje enviado queda en el historial de la tarjeta, también tras cerrar la ventana de Radar: se guarda en
el `localStorage` de la interfaz (clave `askHistory`, un objeto JSON por tarjeta; máximo 30 entradas por tarjeta y 60 tarjetas,
lo más antiguo se descarta). Cada entrada guarda id, tipo, texto, hora y, para una pregunta, la respuesta (con modelo, proveedor y
etiquetas de referencias) o el código de error; para un mensaje, el estado `enviado`. El consentimiento y las solicitudes en
curso son solo de memoria. Todo se vuelve a mostrar como texto plano. Si el almacenamiento no está disponible el panel sigue
funcionando sin conservar nada tras reiniciar.

Para borrarlo: **Borrar historial** (pregunta «¿Borrar el historial de esta tarjeta?» con **Borrar** / **Conservar**) limpia
solo esa tarjeta; también se puede eliminar la clave `askHistory`. El botón **Limpiar** de Radar no lo borra. Consulta
[Asistente de proyecto](assistant.md).

## Terminales

El botón **Terminales** (con el número de terminales en ejecución) abre el dock:

- las sesiones alojadas: título, programa, carpeta (ruta completa al pasar el cursor), estado (`en ejecución` o
  `finalizada (código N)`) y hora de inicio; **Abrir**, **Detener** (pide confirmación antes) y, solo para las
  sesiones finalizadas, **Olvidar** (la quita junto con su historial de pantalla);
- **Crear una terminal nueva** (el formulario está siempre visible al abrir el dock): programa (solo los instalados:
  Gentle Shell, Claude Code, Codex u OpenCode), carpeta (carpetas de proyectos conocidas o una ruta escrita), título
  opcional y el botón **Nueva terminal**. Sin ningún programa instalado el botón queda deshabilitado y un texto explica por qué.
  Los errores del backend (por ejemplo, una carpeta que no es un directorio local) se muestran como texto.

Abrir el dock se comunica con el host de terminales y puede iniciarlo.

### La vista de la terminal

Abrir (desde el dock o una tarjeta) muestra un panel grande con una terminal xterm.js: las teclas, la rueda
del mouse, los colores y los programas a pantalla completa funcionan como en una terminal normal. El encabezado muestra título,
programa, carpeta y estado, y tres botones:

| Botón | Efecto |
|-------|--------|
| Preguntar | abre el panel "Preguntar" de la tarjeta de la sesión vinculada (su tarjeta real cuando existe) |
| Detener | tras confirmar, termina el programa y todo lo que inició |
| Minimizar | oculta el panel y se desacopla; el programa sigue ejecutándose |

Al abrir, Radar se acopla, reproduce el historial de pantalla (hasta 1 MiB), ajusta la terminal al panel y
envía un empujón de tamaño (una fila menos y luego el tamaño real) para que los programas a pantalla completa, como Gentle
Shell, se redibujen. La salida y los reinicios de instantánea se aplican en el orden en que terminan de escribirse, así que la salida
en cola de una vista anterior no puede filtrarse a su reemplazo. Los cambios de acoplamiento se serializan: minimizar
o cambiar de vista la desacopla incluso cuando su solicitud de acoplamiento anterior sigue pendiente.
Cambiar el tamaño de la ventana o del panel cambia el tamaño de la terminal. Cuando el programa termina, el
encabezado muestra `finalizada (código N)` y la entrada se detiene.

### Tarjetas y terminales

Un Gentle Shell iniciado desde Radar recibe un id de sesión elegido por el host (`linkedSessionId`). Su
tarjeta muestra una acción **Terminal**, en ejecución o finalizada. Gentle Shell escribe su archivo de sesión solo después del
primer prompt, así que una terminal nueva no tiene tarjeta hasta entonces: ábrela desde el dock. Claude Code, Codex y
OpenCode iniciados desde el dock no tienen `linkedSessionId` (su id de sesión no se conoce de antemano), así que su tarjeta
no muestra **Terminal**: se abren desde el dock.

### Continuar aquí

Una sesión creada en otra terminal se puede continuar dentro de Radar. La acción **Continuar aquí** abre una terminal
alojada nueva en la carpeta del proyecto de la tarjeta y ejecuta el comando propio de cada CLI para retomar esa sesión
(el host lo construye; la interfaz solo envía el id de la sesión):

| Tarjeta | Programa | Comando |
|---------|----------|---------|
| Claude Code | `claude` | `claude --resume <id>` |
| Codex | `codex` | `codex resume <id>` |
| OpenCode | `opencode` | `opencode --session <id>` |
| Gentle Shell (Pi) | `gentle-shell` | `gentle-shell -- --session-id <id>` |

Aparece solo cuando se cumple todo esto: es una tarjeta de nivel superior (no un subagente), tiene `sessionId` y una
carpeta de proyecto conocida, su agente tiene programa en la tabla (Antigravity no), el id tiene la forma aceptada por el
host (8 a 128 caracteres `A-Za-z0-9._-`), el host informa el programa como instalado y con `canResume`, y la sesión **no**
tiene una terminal alojada en ejecución (en ese caso ya existe **Terminal**; una terminal finalizada no lo impide).
Mientras la lista de programas aún no se ha pedido (Radar no inicia el host por sí solo) la acción se ofrece, y al hacer
clic se consulta el host antes de lanzar nada. La terminal resultante queda vinculada a esa sesión
(`linkedSessionId` = el id), así que la tarjeta pasa a mostrar **Terminal** y **Detener**. Los errores (programa no
instalado, carpeta inválida, host sin soporte) se muestran en el dock.

Si la sesión sigue abierta en la otra terminal, ambas escriben en la misma sesión: cierra la otra antes de continuar.

En una tarjeta de Claude Code, justo después de lanzar la terminal Radar también carga el historial anterior de la
sesión (ver [session-history.md](session-history.md)): el prompt, las respuestas, las herramientas y los subagentes
que ocurrieron antes de que Radar mirara. Si esa carga falla, la terminal sigue abierta; el mensaje se muestra bajo la
barra de mensajes de la tarjeta y en el área de errores del dock.

### Cargar historial

Una tarjeta de nivel superior de Claude Code (hooks, no Gentle Shell) con un id de sesión válido ofrece **Cargar
historial** mientras no se haya cargado en esta ejecución. Trae lo que la sesión hizo antes de que Radar la viera y
muestra bajo la barra de mensajes «Historial cargado (N eventos)» o «No hay historial anterior». Si falla, el botón se
queda para reintentar. Vaciar los eventos (**Borrar**) permite cargarlo otra vez.

## Persistencia

| Evento | Qué ocurre |
|--------|------------|
| Cerrar Radar | Las terminales siguen ejecutándose en el host de terminales. Radar solo se desconecta. |
| Abrir Radar de nuevo | Si hay un host en ejecución, Radar se reconecta, lista sus sesiones, y sus tarjetas vuelven a mostrar su historial anterior. Si no hay ninguno, Radar no inicia uno. |
| Host inactivo | El host termina 60 s después de que terminó la última terminal sin ningún Radar conectado. |
| Caída del host o reinicio | Todas las terminales alojadas terminan. Sus tarjetas quedan como historial; el dock queda vacío. |

El historial reproducido de las tarjetas no reemplaza la actividad en vivo más reciente, no borra una herramienta en ejecución ni incrementa
los contadores de la ejecución actual. Los archivos de sesión inactivos vinculados se incluyen más allá de la ventana ordinaria de descubrimiento.

Límites: sin tope de terminales en ejecución, 16 finalizadas conservadas, 1 MiB de historial de pantalla cada una. Solo se ejecutan
los programas de la lista permitida (Gentle Shell, Claude Code, Codex y OpenCode). Detalles en [Host de terminales](terminal-host.md).

## Qué comprobar en la ventana real

Las pruebas de la interfaz usan un DOM falso y un xterm.js simulado. El renderizado, las fuentes, el foco, copiar y pegar, la entrada
IME y el redibujado tras el empujón de tamaño solo se pueden confirmar en la aplicación en ejecución.
