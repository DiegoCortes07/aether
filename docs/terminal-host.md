# Host de terminales

Agent Radar puede ejecutar CLIs interactivas reales (Gentle Shell, Claude Code, Codex y OpenCode) dentro de terminales embebidas.
Esas terminales deben seguir ejecutándose cuando Radar se cierra, así que Radar no es su dueño:
viven en un proceso aparte y sin ventana, el **host de terminales**. Radar es solo un cliente.

```
aether-tui (cliente Rust)  --TCP 127.0.0.1, token-->  terminal host  --ConPTY-->  cmd.exe / pwsh -> agente ...
 TerminalClient (RPC JSON)                             sessions, scrollback,       (Linux: pty --> bash / zsh -> agente ...)
 eventos output/exit/list                               job objects (Linux: grupos de procesos)
```

Código: `src-tauri/src/terminal/` (`host.rs`, `client.rs`, `protocol.rs`, `console.rs`, `mirror.rs`, `gentle_extension.rs`, `gentle_profiles.rs`, `launch_models.rs`, `worktree_target.rs`, `sys/` con `win.rs` y `unix.rs`, `base64.rs`).

Este documento describe Windows y Linux x64. Donde no se dice otra cosa, vale para ambos; las diferencias de Linux están en cada sección y reunidas en [Consolas en Linux](#consolas-en-linux-bash-y-zsh).

## Versión de protocolo y host antiguo

El cliente valida `PROTOCOL_VERSION` tanto en `host.json` como en la respuesta de `hello` antes de reutilizar un host en ejecución:

- **Versión coincidente**: se conecta normalmente.
- **Versión distinta sin terminales activas** (`list` con 0 sesiones vivas, cliente normal): pide al host antiguo `shutdown` de forma limpia (el propio host rechaza con `busy` si alguna sesión arrancó en el medio) y lanza un host nuevo con la versión actual.
- **Versión anterior que el cliente todavía entiende** (de `MIN_HOST_PROTOCOL` a `PROTOCOL_VERSION - 1`) **con terminales activas** (o vista `existing`): el cliente **se une** al host para que esas terminales sigan a la vista y se puedan abrir, escribir y cerrar (`list`, `attach`, `write`, `kill`…). **Nunca las mata ni cierra el host**, y **no inicia nada nuevo en él**: `spawn` y `spawn_launch` devuelven `host_outdated` con la versión del host y cuántas terminales siguen activas. Cuando la última termina o se cierra, el siguiente inicio le pide `shutdown` y lanza un host nuevo. `term_host_running` también da `true` para ese host.
- **Versión que el cliente no entiende** (posterior a la suya, o anterior a `MIN_HOST_PROTOCOL`) con terminales activas: no se conecta ni lo cierra; toda operación devuelve `host_outdated` con el aviso de incompatibilidad y el número de terminales activas.

`MIN_HOST_PROTOCOL` es 1 porque la v2 no cambió ningún mensaje: solo empezó a comprobar la versión. Negarse a conectar con un host v1 ocupado (2026-11-25) dejaba sus terminales fuera de la lista y sin forma de cerrarlas desde AETHER, mientras cada inicio pedía cerrarlas. Un cambio que sí rompa los mensajes sube `MIN_HOST_PROTOCOL` junto con `PROTOCOL_VERSION`.

## Entrega de la tarea inicial

La entrega no espera un glifo de prompt: el `tail` del host es una transcripción en el
orden de llegada de los bytes, no una pantalla, y cada programa dibuja la suya. Escribe el
texto una sola vez, comprueba que aparece, pulsa Enter y observa qué hizo ese Enter
(`src-tauri/src/aether/first_task.rs`).

**Antes de escribir** (consulta con backoff acotado, 20–500 ms, hasta 60 s):

- la terminal sigue viva y su dueño (`ExpectedOwner`) es el del lanzamiento;
- hay salida visible y al menos 1,5 s de silencio (el tiempo desde `spawn` sin salida no cuenta);
- no hay una pregunta en pantalla ni un permiso pendiente en el feed. Las palabras de estado
  del propio programa no son preguntas: el pie de Claude Code dice «bypass permissions on»
  y Pi «Permissions: NORMAL» en una pantalla que espera una tarea;
- un programa que declara su estado se toma por su palabra: Gentle Shell debe haber mostrado
  «waiting for input». Si en 20 s no lo dice (otra versión, otro tema), su silencio vale como
  en los demás programas, para que la tarea no quede sin entregar;
- con perfil solicitado, el host rechaza la escritura (`profile_unconfirmed`) hasta el ACK.

**Texto y Enter.** Ambos pasan por `write_guarded` con el mismo `ExpectedOwner`; no se relajan
los límites de workspace. La tarea pasa por `clean_message` (una sola línea) y se escribe una sola
vez. **Enter solo se pulsa cuando el texto aparece en una entrada**: una línea nueva de la
transcripción que muestra el inicio de la tarea (se toleran espacios y algún carácter perdidos:
los programas que repintan solo las celdas que cambian dejan fuera de la transcripción lo que ya
estaba en pantalla) o el marcador con que la entrada pliega un pegado largo («[Pasted text …]»,
«[Pasted Content …]», «[paste #…]»). Una pantalla que cambia de otro modo es lo que hace un
diálogo al ocupar la terminal, y Enter ahí lo contestaría: así aceptó una prueba en vivo el
«Update now» de Codex. El eco se espera hasta 45 s (un Gentle Shell que aún arranca lo muestra
tarde) y Enter va 300 ms después: pegado al texto puede leerse como parte de un pegado.

| Entre el texto y Enter | Resultado | Qué se dice |
| --- | --- | --- |
| Aparece una pregunta (el eco de la tarea no cuenta: «arregla el login» no es el agente pidiendo iniciar sesión) | no se pulsa Enter | «parece estar preguntándote algo y no pulsé Enter» |
| El texto no aparece en 45 s | no se pulsa Enter | «no apareció en su entrada y no pulsé Enter» |
| La entrega se detiene («parar todo», un turno cancelado) | no se pulsa Enter | «la entrega se detuvo antes de pulsar Enter» |

En los tres casos la fila de auditoría queda `failed`. La vigilancia de una misión empieza con el
primer Enter aceptado.

**Qué hizo el Enter** (hasta 45 s):

| Observado | Resultado | Qué se dice |
| --- | --- | --- |
| Eventos del propio agente en el feed posteriores al tecleo | recibido | «la recibió: su actividad ya aparece en el radar» |
| La terminal sigue escribiendo 1,5 s seguidos | recibido | «su terminal se puso a trabajar tras el envío» |
| «Startup is still in progress» (Pi/Gentle Shell arrancando: el texto queda en su editor) | rechazado | se pulsa Enter otra vez cuando calla |
| Nada: silencio 3 s, al menos 6 s tras el Enter | enviado | «Texto enviado a la terminal; aún no hay prueba de ejecución» |

Solo se repite Enter tras un rechazo que el propio programa declaró (como máximo 8 pulsaciones);
el texto no se vuelve a escribir nunca. Un segundo rechazo puede no imprimir nada nuevo, así que
tras un rechazo declarado una terminal callada y sin señal de trabajo recibe otro Enter. Si el
arranque no termina a tiempo se avisa de que el texto quedó en el editor y la fila de auditoría
queda `failed`. Ningún resultado afirma trabajo terminado.

**Reintentos de escritura.** Tras enlazar sesiones, la lista TUI se refresca una sola vez para no
devolver el dueño anterior. Un `not_found` del primer envío de texto se rechaza en el host antes
de acceder al escritor: solo para un dueño nativo permite una nueva observación y un único
reintento si el mismo host/programa/cwd/instante de lanzamiento ahora tiene vínculo de sesión y
ningún otro run. La identidad recuperada queda fijada; el intento rechazado queda auditado como
fallido y el recuperado registra su dueño real. La misma regla vale para Enter: si el feed enlazó
el lanzamiento nativo entre el texto y Enter, el host rechaza al dueño anterior sin escribir y ese
Enter se repite una vez como el dueño enlazado del mismo lanzamiento, nunca como otro programa.
Un timeout/error de E/S al escribir el texto, o cualquier otro Enter fallido, es ambiguo: se
informa y no se repite.

**Comprobado en real** (2026-11-18, host propio, entrega de producción): Gentle Shell 4.8.0
respondió la tarea (también en un arranque lento, de ~30 s, donde rechazó el primer Enter y
tomó el segundo) y Claude Code 2.1 la ejecutó. Codex 0.169.1 la recibió mientras no tuvo aviso
de actualización; con el aviso «Update available» en pantalla la entrega no escribe nada y lo
dice. La prueba es `first_task_live` (ignorada por defecto: arranca un agente y gasta un prompt):
`AETHER_LIVE_AGENT=gentle-shell cargo test --lib -- --ignored --nocapture first_task_live`.

**Límites.** El modo Vim de Gentle Shell arranca en INSERT; una terminal que alguien dejó en
NORMAL interpreta el texto como órdenes, y eso no se detecta. `looks_like_question` es una lista
de frases: una pregunta redactada de otro modo no se reconoce antes de escribir (el permiso
pendiente del feed sí), y el texto tecleado en un menú numerado puede elegir una opción si la
tarea contiene dígitos; lo que no puede pasar es que Enter la confirme. Un programa cuya
transcripción pierda más de una sexta parte del inicio de la tarea deja la entrega en «no
apareció en su entrada»: se avisa y no se envía.

Las peticiones previas del usuario conservan en el prompt el mismo límite de 2000
caracteres con que se admitieron (12 turnos recientes; resúmenes de AETHER: 800).
Una pregunta intermedia sobre profiles no borra una tarea disponible: «lánzalo con
las tareas anteriores» puede referirse a ella, sin sustituir la confirmación nativa.
Un profile recomendado, uno solicitado y un enlace activo confirmado son evidencias
distintas; sin enlace observado no se afirma qué profile está activo.

## Abrir una consola

En Terminales, elige **Consola**, selecciona o escribe la carpeta del proyecto y pulsa **Abrir consola**. Es la opción predeterminada cuando PowerShell está disponible; si no, siguen disponibles los lanzamientos directos instalados. Dentro de PowerShell, usa Tab para el menú de completado de `cd` y otros comandos (PSReadLine); la predicción del historial depende de la versión instalada.

Escribe `claude`, `codex`, `agy` u `opencode` para ejecutar el agente en esa misma consola, no en otro proceso duplicado. El host observa marcadores de inicio y fin emitidos por las funciones envolventes de PowerShell. Una tarjeta solo se vincula si existe una coincidencia única del agente, posterior al inicio, en la misma carpeta cuando se conoce y sin otro vínculo; ante ambigüedad no se vincula. Al finalizar, termina el vínculo y la consola deja de presentarse como un agente activo. Alias, rutas directas a ejecutables y otras invocaciones que eviten las funciones envolventes pueden no producir marcadores ni vínculo.

Los lanzamientos nativos sin ID de sesión prefijado (por ejemplo Codex) también
pueden enlazarse con el correlador compartido: se exige un inicio de sesión nuevo,
carpeta coincidente y relación uno-a-uno entre terminal y sesión. Ante ambigüedad
no se enlaza. El host no permite que dos terminales reclamen la misma identidad;
un `ExpectedOwner` anterior al enlace deja de autorizar escrituras.

## Consolas en Linux (Bash y Zsh)

En Linux la consola es tu propio shell, no PowerShell. Se toma de `$SHELL` cuando es una ruta absoluta y ejecutable de `bash` o `zsh`; con cualquier otra cosa (`fish`, `pwsh`, `dash`…) o sin `$SHELL`, se usa `/bin/bash` y, si no existe, `/bin/sh` **sin marcas** (los agentes se ejecutan, pero no se detectan). `fish` y `pwsh` no están soportados como consola alojada.

Las marcas son las mismas que en Windows: unas funciones envolventes llamadas `claude`, `codex`, `opencode` y `agy` escriben el título de la ventana `ESC ] 0 ; radar|start|<agente>|<carpeta> BEL` (OSC 0), ejecutan el programa real con `command` y escriben `radar|end|<agente>` al terminar, sea cual sea el código de salida. El detector del host no tiene rama Unix. `gentle-shell` no se envuelve: su detección llega por sus propios archivos de sesión.

Los archivos de arranque los escribe Aether en `<base>/shell` (la carpeta `terminal-host` del estado, o `AGENT_RADAR_TERMINAL_DIR`) con modo `0600` en una carpeta `0700`; solo se reescriben si su contenido cambia y no se interpola ninguna ruta ni variable en ellos:

- **Bash** arranca como `bash --rcfile <base>/shell/bashrc -i`; ese archivo carga primero tu `~/.bashrc` y después define las funciones.
- **Zsh** arranca como `zsh -i` con `ZDOTDIR=<base>/shell/zsh`. Su `.zshenv` lee el tuyo (desde tu propio `ZDOTDIR`, guardado en `AETHER_USER_ZDOTDIR`) y su `.zshrc` te devuelve `ZDOTDIR`, lee tu `.zshrc` y define las funciones.

Ambos son shells interactivos **sin inicio de sesión**: no se leen `.bash_profile`, `.profile`, `.zprofile` ni `.zlogin`, como hace un emulador de terminal. `AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE=1` omite también tus archivos `.bashrc` y `.zshrc`, igual que omite el perfil de PowerShell en Windows.

Un alias o la ruta directa a un ejecutable evitan las funciones y no producen marcas (también en Windows).

## Terminal dentro de Aether TUI

Selecciona la fila alojada en Radar y pulsa **o** en modo navegación. Se usa el
ID exacto del host con `list`/`resize`/`attach`; no se vuelve a ejecutar `spawn`.
La terminal se abre en un panel dentro de la pantalla de Aether: la instantánea
y la salida en vivo pasan por un modelo de pantalla (`vt100`) y el chat de AETHER
sigue a su lado, recibiendo eventos. El tamaño del host se ajusta al del panel al
abrir y cada vez que el panel cambia. **Ctrl+]** separa la vista y vuelve a Radar;
**Ctrl+C** se envía al proceso hijo. Con el prefijo **Ctrl+B**, `n`/`p` cambian
la pestaña a otra terminal alojada y `%` muestra una segunda al lado: cada cambio
separa (`detach`) la que se deja y adjunta (`attach`) la otra, sin detener
ninguna. El historial propio del panel (5000 filas, rueda o `Ctrl+B [`) y la
selección para copiar son locales: no piden nada al host. Al abrir de nuevo se
recibe otra instantánea del mismo ID. Mientras la vista está abierta, la consulta de posición del cursor
del hijo (`ESC [ 6 n`) la responde el panel. Separar, cerrar la vista o cerrar
Aether no mata el proceso. Durante medio segundo tras enviar una tecla, un pegado o la rueda al hijo, el
panel busca su respuesta cada 4 ms en vez de cada 30 ms, así que el eco se dibuja en cuanto llega. El marco
del panel lleva en el título un punto del color del estado (vivo, finalizado, desconectada) y el nombre;
mientras se lee el historial, una marca ámbar en su borde derecho indica a qué altura se está, y un panel
sin las teclas deja ver atenuado el cursor de su hijo. El chat sigue usando su ruta de mensajes confirmados y
protegidos para escribir a agentes; la vista solo envía lo que tecleas tú.

**O** (Shift+o) abre la misma terminal en el modo directo de antes, a pantalla
completa, descrito a continuación. Estas dos teclas son las de la interfaz
clásica: con «Riel · Órbita», la predeterminada, **Enter** abre la terminal del
agente seleccionado y `o` u `O` abren su detalle; el modo directo no tiene tecla
allí.

La vista directa sale de la pantalla alternativa de Aether sin borrar la pantalla principal
ni su historial. Si el hijo no usa pantalla alternativa ni captura de ratón, el
scroll y la selección son los nativos del emulador, según su configuración. Si
usa pantalla alternativa, el historial y su navegación dependen del programa hijo.
Si solicita seguimiento DEC 1000/1002/1003, se reenvían clics/rueda, arrastre o
movimiento según el modo, en formato SGR si activa 1006 y en formato legacy en
caso contrario. Se respetan las desactivaciones del hijo; no se fuerza captura en
cada actualización. El formato legacy no representa coordenadas mayores que 223;
otras codificaciones de ratón no están soportadas. Aether no transforma rueda en
flechas ni mueve el borrador/historial del chat. El emulador puede tener su propia
traducción de rueda a flechas en pantalla alternativa sin captura. PageUp/PageDown,
flechas, Home/End e Insert/Delete conservan Shift/Alt/Ctrl; las flechas sin
modificadores respetan también el modo de cursor de aplicación. Separar restaura
la pantalla alternativa, captura y cursor de Aether incluso tras captura del hijo.
La reproducción del anillo de bytes al reabrir puede duplicar texto en el historial
nativo; no se reconstruye una pantalla. Las pruebas verifican bytes y modos, no
una captura visual ni la ergonomía real del emulador.

La vista no crea un host si falta y presenta errores/desconexión o salida real
sin inventar actividad. Las colas están limitadas: si se llenan se separa la vista
con aviso; abrir de nuevo recupera el historial todavía retenido por el host.
No es un archivo ilimitado ni un emulador de pantalla adicional. Solo la vista
posee stdout mientras está abierta; las llamadas al host ocurren en un worker.

## Ciclo de vida

- El host es el mismo ejecutable iniciado como `aether-tui.exe --terminal-host` (`aether-tui --terminal-host` en Linux). `src-tauri/src/bin/aether-tui.rs`
  llama a `agent_radar_lib::dispatch_helper` antes de iniciar la TUI o cualquier vigilante, así que el host nunca abre una interfaz.
- `aether-tui` inicia el host de forma perezosa al realizar la primera operación de terminal. Primero copia su propio
  ejecutable a `<base>\bin\agent-radar-host-<hash>.exe` (se reutiliza si ya existe)
  e inicia esa copia, de modo que reconstruir o reemplazar `aether-tui.exe` nunca falla porque un
  host esté en ejecución. Las copias antiguas se borran cuando ningún host se ejecuta desde ellas.
- La copia se inicia con `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP |
  CREATE_BREAKAWAY_FROM_JOB` (se reintenta sin breakaway cuando el job en el que corre Radar lo
  prohíbe), sin handles heredados y sin consola.
- Cerrar `aether-tui` solo desconecta al cliente (`TerminalClient::close`). Nunca mata las sesiones ni el host.
- En Linux la copia (`agent-radar-host-<hash>`, sin `.exe`, modo `0755`) se inicia con `setsid`, sin entrada ni salida estándar y sin `breakaway`; si el sistema la rechaza por «text file busy» (`ETXTBSY`), el inicio se reintenta.
- Una sola instancia por directorio base: un mutex con nombre (`Local\agent-radar-terminal-host-<hash>`)
  hace que un segundo host salga de inmediato; en Linux es un bloqueo de archivo (`<runtime_dir>/*.lock`, modo `0600`, que el kernel libera al terminar el proceso). Los clientes usan entonces el que está en ejecución mediante `host.json`.
- El host sale tras **60 s** sin ninguna sesión en ejecución ni cliente conectado, o con
  `shutdown` (rechazado con `busy` mientras alguna sesión se ejecute). Elimina `host.json` al salir.
- Una caída del host o un reinicio termina todas las sesiones (suposición A3).

## Archivos

`<base>` es `%LOCALAPPDATA%\agent-radar\terminal-host` en Windows y `$XDG_STATE_HOME/aether/terminal-host` (por defecto `~/.local/state/aether/terminal-host`) en Linux; se puede cambiar con `AGENT_RADAR_TERMINAL_DIR`.

| Archivo | Contenido |
|---------|-----------|
| `host.json` | `{pid, port, token, version}`; se escribe de forma atómica (archivo temporal + renombrado) |
| `bin\agent-radar-host-*.exe` | la copia del ejecutable desde la que corre el host (`bin/agent-radar-host-*` en Linux) |
| `shell/` | solo en Linux: los archivos de arranque de Bash y Zsh |

## Protocolo (C1)

Un objeto JSON por línea sobre TCP. Las solicitudes llevan `rid`; las respuestas lo repiten:
`{"rid":1,"ok":true,"result":...}` o `{"rid":1,"ok":false,"error":{"code","message"}}`.
Los eventos llevan `ev` en su lugar. Los bytes de la terminal van en base64 (alfabeto estándar, con relleno).

| Op | Campos | Resultado |
|----|--------|-----------|
| `hello` | `token` | `{pid, version, build}`; debe ser el primer frame. `build` es el digest de `src/terminal` de la compilación del host (`HOST_BUILD_ID`; un host anterior no lo envía). Antes de un `spawn_launch`, un cliente de otra compilación pide `shutdown` a ese host y arranca el suyo; si el host sigue con terminales vivas, un lanzamiento de Gentle Shell con perfil o modelo se rechaza con `host_stale` (ver `docs/aether-gentle-shell-profiles.md`) |
| `programs` | | `[{id, label, available, canResume}]`; `canResume` indica que `spawn` acepta `resume` para ese programa (un host anterior no lo envía: se lee como `false`) |
| `list` | | `[{id, program, title, cwd, linkedSessionId, startedMs, alive, exitCode}]` |
| `spawn` | `program, cwd, cols?, rows?, title?, resume?` | `{id, linkedSessionId}`; si se omiten las dimensiones, por defecto 120x32; las dimensiones explícitas deben ser enteros entre 2 y 1000. `resume` es el id de una sesión existente que el programa debe continuar (ver Modelo de seguridad); debe ser una cadena (`null` equivale a omitirlo) |
| `write` | `id, data` (base64) | Entrada cruda de la vista, sin guardia |
| `write_guarded` | `id, data, expectedOwner` | Escritura de tarjeta: comprueba sesión y, para consola, `runId` antes de enviar bytes |
| `resize` | `id, cols, rows` (2..1000) | |
| `kill` | `id` | termina todo el árbol de procesos; la sesión sigue listada como finalizada |
| `attach` | `id` | evento `snapshot{id, data}` (historial de pantalla), luego eventos `output{id, data}` |
| `detach` | `id` | |
| `tail` | `id, lines` (<= 400) | `{lines: [...]}`: texto sin ANSI |
| `forget` | `id` | descarta una sesión finalizada y su historial de pantalla (error `alive` si sigue en ejecución) |
| `shutdown` | | el host sale si no hay sesiones en ejecución (`busy` en otro caso); una vez aceptado, los nuevos spawns se rechazan con `busy` |

Cada ejecución de consola nueva lleva un `runId` opaco. La tarjeta exige ese campo y envía `expectedOwner` con `sessionId` y `runId`;
para una terminal directa envía `sessionId`. El host valida y escribe bajo el bloqueo que actualiza las ejecuciones. El op separado
hace que un host anterior rechace la solicitud en vez de ignorar la guardia; no hay degradación silenciosa. La vista xterm mantiene
`write` sin guardia. La atomicidad cubre solo el estado observado por el host, no una transición del proceso aún no observada ni la
aceptación del texto por el proceso.

### Acuse local de perfil Gentle Shell

Los lanzamientos con perfil validan todas las rutas y crean un handoff con `launchId` (el mismo UUID nativo
del host), `sessionId`, `profile`, `createdMs` y `modelProfiles` normalizado. La extensión consume el handoff
y publica atómicamente `%LOCALAPPDATA%/agent-radar/launch/<sessionId>.ack.json`, versión 1, con esas
identidades, hora, `state: bound|failed` y las rutas solo si confirmó el registro mediante lectura de la rama.
Se usa este archivo estrecho porque el transporte PTY existente no transporta eventos de extensiones;
stdout sigue siendo datos no confiables, nunca instrucciones ni un acuse interpretable.

Antes del primer `write_guarded`, el host exige el acuse exacto bajo el mismo bloqueo de propietario.
Rechaza archivos no regulares, mayores de 1 MiB, JSON inválido, identidades/rutas diferentes, fallos,
fechas anteriores al handoff o más de 5 s futuras, y acuses publicados más de 60 s después del lanzamiento.
La primera escritura guardada puede llegar más tarde: un acuse publicado a tiempo la confirma. La confirmación
queda en memoria para esa terminal; no cambia las guardias de identidad ni autoriza otro lanzamiento.
Sin confirmación devuelve `profile_unconfirmed` sin enviar bytes; no mata ni oculta la terminal.
El `write` humano sin guardia sigue disponible para inspección y preguntas de confianza.
El acuse acredita un registro de enlace de sesión, no ejecución del proveedor, del agente o sus subagentes;
no evita modificaciones posteriores del perfil desde la propia sesión ni ataques de otro proceso del mismo usuario.

Eventos: `snapshot{id, data}`, `output{id, data}`, `exit{id, code}` y
`sessions{sessions}` (la lista completa, tras cada spawn, salida y forget).

Códigos de error: `bad_request`, `unknown_program`, `program_missing`, `bad_cwd`, `not_found`,
`limit`, `spawn_failed`, `profile_unconfirmed` (perfil solicitado sin acuse válido; tarea retenida), `exited`, `alive`, `busy`, `io`, `bad_resume` (el id de `resume` no es válido) y
`resume_unsupported` (el programa no permite continuar sesiones, p. ej. `test-shell`); el cliente añade `unavailable`,
`timeout`, `disconnected`, `internal`. Los mensajes son cadenas cortas y fijas, en español, nunca salida del SO ni
del proceso hijo.

## Modelo de seguridad

- Escucha solo en `127.0.0.1:<puerto aleatorio>`.
- Se escribe un token aleatorio de 32 bytes (RNG del sistema, en hex) en `host.json`, que vive en el
  perfil del usuario. El primer frame debe ser `hello` con ese token (comparación en tiempo constante);
  cualquier otra cosa (token incorrecto, otra op, JSON inválido, tamaño excesivo, 5 s sin un frame) cierra
  el socket sin respuesta.
- Los frames de más de 1 MiB, o cualquier frame mal formado, cierran la conexión.
- En Linux, el host es un proceso del usuario: la carpeta de estado y `host.json` son del usuario, y el token funciona igual que en Windows.
- Los programas son una lista permitida que se resuelve dentro del host. La interfaz envía un id de programa, nunca una
  ruta ni argumentos:
  - `shell` -> Windows PowerShell con PSReadLine y las funciones envolventes de los agentes (Bash o Zsh con las mismas funciones en Linux, ver [Consolas en Linux](#consolas-en-linux-bash-y-zsh)); no admite `resume`.
  - `gentle-shell` -> `%SystemRoot%\System32\cmd.exe /d /c "%LOCALAPPDATA%\gentle-shell\bin\gentle-shell.cmd" -- --session-id <uuid v4>`;
    el uuid lo genera el host y se devuelve como `linkedSessionId`.
  - `claude` -> `claude.exe`; `codex` -> `codex.exe` o `codex.cmd`; `opencode` -> `opencode.exe` u `opencode.cmd`. El host los busca él
    mismo en los directorios de `PATH` **de su propio entorno** (sin `where` ni shell), solo en entradas absolutas
    `X:\...` (nunca el directorio de trabajo ni entradas relativas o UNC), probando los nombres en ese orden en cada
    directorio; `available` es `true` cuando se encontró alguno. Un `.cmd` se ejecuta como
    `cmd.exe /d /c <ruta del .cmd> <args>` (igual que Gentle Shell; se omiten rutas `.cmd` con `& | < > ^ % ! "`) y un `.exe` directamente.
    Sin `resume`, Claude Code recibe `--session-id <uuid v4>` y ese mismo UUID se publica como `linkedSessionId` desde el primer snapshot; sus hooks conservan ese id sin prefijo. Así la terminal y el historial observado comparten identidad antes del primer evento. Los otros CLIs no reciben argumentos adicionales y `linkedSessionId` es `null` (el id de sesión no se conoce de antemano).
  - `resume` (estos programas y Gentle Shell): `claude --resume <id>`, `codex resume <id>`, `opencode --session <id>`,
    `gentle-shell -- --session-id <id>`. Con `resume`, `linkedSessionId` es ese id. Los flags se comprobaron con
    `--help` de cada CLI (Pi documenta `--session-id` como «id exacto de sesión del proyecto, se crea si falta», así que
    continúa la sesión cuando existe en esa carpeta y, si no, crea una nueva con ese id). `test-shell` rechaza `resume` (`resume_unsupported`).
  - **Inyección de argumentos por `resume`**: el id es el único texto de quien llama que llega al argv, y se valida en el
    host (`validate_resume_id`) antes de buscar el ejecutable: de 8 a 128 caracteres de `[A-Za-z0-9._-]`, sin empezar por
    `-` ni `.` (no puede leerse como opción) y sin `..`. Espacios, comillas, `& | % ^ < > ; ( ) $`, saltos de línea,
    NUL, barras y caracteres no ASCII se rechazan con `bad_resume`, de modo que `cmd.exe /c` no ve ningún metacarácter.
    Un `resume` que no sea una cadena se rechaza con `bad_request`.
  - **Linux:** `claude`, `codex` y `opencode` se buscan por su nombre sin extensión (un archivo con algún bit de ejecución) en los directorios de `PATH` del host que sean rutas absolutas `/...` (nunca entradas vacías, relativas, entrecomilladas ni sin expandir como `~` o `$HOME`); no hay `cmd.exe` y no se interpreta ningún metacarácter, salvo que un NUL es inválido. `gentle-shell` es el primero que haya en `PATH` o, si no, `~/.local/bin/gentle-shell`; los perfiles de Gentle Shell se leen de `$XDG_CONFIG_HOME/gentle-shell/gentle-ai/profiles.json` (o `~/.config/...`).
  - `test-shell` -> `cmd.exe /d /q /k`, solo cuando el entorno **del host** tiene
    `AGENT_RADAR_TERMINAL_ALLOW_TEST_SHELL=1` (pruebas).
- `cwd` debe ser una ruta absoluta `X:\...` a un directorio existente en una unidad local. Se rechazan UNC,
  `\\?\`, `\\.\`, `\??\`, rutas relativas a la unidad, archivos y unidades de red asignadas.
  En Linux debe ser una ruta absoluta `/...` (de 1024 bytes como máximo, sin NUL) a un directorio existente que no esté en un sistema de archivos de red (NFS, CIFS o SMB); se rechazan las rutas relativas y los archivos.
- Los procesos hijos heredan el entorno del host más `TERM=xterm-256color` y `COLORTERM=truecolor`.

## Sesiones y límites

| Límite | Valor |
|--------|-------|
| sesiones en ejecución | sin límite de cantidad |
| sesiones finalizadas conservadas | 16, se descartan primero las más antiguas al crear una sesión y cada vez que una termina; las sesiones vivas nunca se podan |
| historial de pantalla por sesión | 1 MiB de bytes crudos (anillo) |
| frame de solicitud | 1 MiB (los frames del host pueden llegar a ~1,4 MiB: un snapshot completo) |
| agrupación de salida | como máximo 16 ms o 64 KiB por evento `output`; la salida que llega tras 16 ms sin enviar nada (el eco de una tecla, un prompt) sale en cuanto se lee, sin esperar al siguiente volcado |
| clientes | 32; un cliente cuya cola de 512 frames se llena se desconecta |

- El árbol de procesos de cada sesión corre en su propio job object (`KILL_ON_JOB_CLOSE`), asignado
  justo después del spawn; `kill` termina el job (código de salida 1). Cuando el programa sale por
  su cuenta, también se termina todo lo que dejó en el job.
- En Linux cada sesión es un líder de sesión (`setsid`) y un shell interactivo pone cada trabajo en su propio grupo: `kill` envía `SIGKILL` al grupo del líder y a los demás procesos de su sesión (que se leen de `/proc`), de modo que un trabajo en segundo plano (`cmd &`) no sobrevive a la consola ni mantiene abierta la pty. El propietario del hijo lo recoge (`wait`), así que no quedan zombis. Cuando el programa sale por su cuenta, también se termina lo que dejó en su grupo.
- Consultas de posición del cursor (`ESC[6n`): ConPTY envía una al inicio y se bloquea hasta que se
  responde. El host siempre responde esa consulta de arranque (`ESC[1;1R`) y la quita del
  flujo, de modo que nunca se responde dos veces. Las consultas posteriores las responde el host solo
  mientras no haya ningún cliente acoplado; si lo hay, responde la terminal acoplada (xterm.js).
  Los snapshots nunca contienen `ESC[6n`, así que reproducir el historial de pantalla no puede inyectar respuestas.
- `tail` es una transcripción de mejor esfuerzo, no una emulación de pantalla: se descartan las secuencias de escape,
  `\r` reinicia una línea, los movimientos absolutos del cursor inician una línea nueva y las secuencias de líneas en blanco se colapsan.

## Lado de Radar (C2)

`TerminalClient` (en `AppState`, más un `TerminalState` administrado para los comandos) se conecta al host o
lo inicia en el primer uso, correlaciona las respuestas por `rid` (5 s de tiempo de espera, 15 s para `spawn`),
se reconecta de forma transparente (reiniciando el host si murió) y vuelve a acoplar las sesiones que
vigilaba. Un hilo lector reenvía los eventos como eventos de Tauri:

| Evento de Tauri | Payload |
|-----------------|---------|
| `term-output` | `{id, data, snapshot}`: base64; `snapshot: true` significa reiniciar antes la vista |
| `term-exit` | `{id, code}` |
| `term-list` | la lista completa de sesiones |

Comandos: `term_programs`, `term_list`, `term_spawn{program, cwd, title?, cols?, rows?, resume?}`,
`term_write{id, data, expectedOwner?}`, `term_resize{id, cols, rows}`, `term_kill{id}`, `term_forget{id}`,
`term_attach{id}`, `term_detach{id}`, `term_tail{id, lines?}`. Los errores son `{code, message}`.
Los llamadores de Rust (el asistente) usan `TerminalClient::tail(id, lines)`.

Hay dos comandos más en `lib.rs`:

| Comando | Resultado |
|---------|-----------|
| `term_host_running` | `true` cuando este cliente está conectado, o un hello autenticado con token coincide con el PID de `host.json` y trae una versión de protocolo que este cliente entiende (plazo total de 300 ms). Un puerto en escucha no relacionado no basta. Nunca inicia un host. |
| `term_sessions` | Igual que `term_list`, y le pide al vigilante de Pi que reproduzca el historial anterior de cada sesión vinculada (ver abajo). La interfaz lista a través de este. |

Reproducción del historial: una sesión de Gentle Shell que siguió ejecutándose mientras Radar estaba cerrado tiene un archivo de sesión
más antiguo que el vigilante de Pi, que entonces solo sigue las líneas nuevas. Cada lista de sesiones que Radar
obtiene (`term_sessions` y cada evento `term-list`) pasa los `linkedSessionId` a
`PiWatcher::replay_history`, que emite una vez las líneas anteriores de cada archivo. Los archivos vinculados se
siguen aunque hayan estado inactivos más allá de la ventana ordinaria de descubrimiento de 30 minutos, y se
retienen mientras estén vinculados para que el límite de retención por inactividad no provoque una reproducción duplicada del historial.
Los archivos obsoletos no alojados siguen excluidos.

Gancho del asistente: `Assistant::set_terminal_tail` devuelve las últimas 200 líneas (unidas con `\n`) de
la sesión alojada cuyo `linkedSessionId` coincide con la sesión consultada, eligiendo primero una en ejecución, y si no,
la última finalizada. Solo consulta a un host que ya está en ejecución y nunca inicia uno.

El lado de la interfaz (dock, vista de la terminal, acción de la tarjeta) se describe en
[Tarjetas de sesión y terminales](session-cards.md).

## Variables de entorno

| Variable | Efecto |
|----------|--------|
| `AGENT_RADAR_TERMINAL_DIR` | directorio base (el cliente siempre la define para el host que inicia) |
| `AGENT_RADAR_TERMINAL_ALLOW_TEST_SHELL=1` | habilita `test-shell` en el host |
| `PATH` (del host) | de dónde salen `claude`, `codex` y `opencode`; las pruebas lo fijan a una carpeta con shims falsos |
| `AGENT_RADAR_TERMINAL_IDLE_MS` | tiempo de inactividad del host en ms (por defecto 60000) |
| `AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE=1` | la consola no lee el perfil de PowerShell (Windows) ni tu `.bashrc` / `.zshrc` (Linux) |
| `SHELL` (del host, solo Linux) | elige Bash o Zsh para la consola; cualquier otro valor cae en `/bin/bash` |

## Pruebas

```powershell
# En Windows usa scripts/verify.mjs para configurar TEMP fuera de AppData:
node scripts/verify.mjs full -- --lib terminal
node scripts/verify.mjs full -- --test terminal_host
```

En Linux no hace falta preparar `TEMP`; usa un `PATH` fijo en WSL2 y deja `zsh` instalado (las pruebas de la consola Zsh imprimen SKIP sin él):

```sh
cargo test --test terminal_host --test tui_process --test verify_fake_agent
cargo test --lib -- terminal::
```

Una prueba de integración pone un `codex.cmd` falso en el `PATH` del host (nunca se inicia un CLI real) y comprueba el argv
con `resume`, el vínculo `linkedSessionId` y el rechazo de ids inválidos.

Las pruebas de integración definen `AGENT_RADAR_TERMINAL_DIR` como una carpeta nueva `%TEMP%\radar-term-it-*`,
habilitan `test-shell` y usan un tiempo de inactividad de 2 s. Cubren spawn, salida, cambio de tamaño,
soltar al cliente y reconectar (la sesión sigue viva, el snapshot conserva la salida anterior),
`tail`, `kill` terminando a un nieto, el evento `exit`, `forget`, la salida por inactividad, el inicio de un segundo host
que reutiliza el que está en ejecución, y el rechazo del token. Nunca inician Gentle Shell y nunca
tocan el `%LOCALAPPDATA%\agent-radar\terminal-host` real.

## Límites conocidos

- Una caída del host o un reinicio termina todas las sesiones; Radar las muestra como desaparecidas tras reconectarse.
- Los procesos iniciados en el instante entre el spawn y la asignación al job podrían escapar del job
  (el programa no se crea suspendido); si el job no se puede crear o asignar, `kill`
  recurre a terminar solo el proceso superior.
- Un host en ejecución sigue sirviendo su propia compilación después de actualizar Radar; la compilación nueva se usa
  cuando ese host sale (sin sesiones, por tiempo de inactividad).
- Si Windows prohíbe salir del job de Radar, el host comparte el destino de ese job.

Límites conocidos en Linux:

- Un descendiente que abandona su grupo de procesos y su sesión a propósito (`setsid`, `setpgid`) escapa a `kill`; no hay un objeto del kernel equivalente al job de Windows ni terminación automática de las sesiones si el propio host muere (los procesos que reciben `SIGHUP` al cerrarse la pty terminan, pero no se garantiza).
- `gentle-shell` no se envuelve con marcas OSC 0; el preludio y el detector conocen cuatro agentes: `claude`, `codex`, `opencode` y `agy`.
- Un `compinit` del sistema puede escribir `.zcompdump` en la carpeta `ZDOTDIR` de Aether (`<base>/shell/zsh`).
- Un observador terminado con `SIGKILL` deja su socket hasta que el siguiente propietario lo reemplaza; un observador ocupado se lee como `Rejected` en lugar de `Busy` porque un socket encola al segundo cliente (mismo reintento).
- Cada host de prueba deja un archivo `*.lock` en la carpeta de runtime.
- La ubicación de los perfiles de Gentle Shell en Linux (`$XDG_CONFIG_HOME/gentle-shell/gentle-ai/profiles.json`) es una suposición sin confirmar contra una instalación real de Gentle Shell en Linux.
