# Terminales alojadas por Aether

Usa el host de terminales cuando necesites **abrir una consola interactiva dentro de Aether y volver a ella más tarde**. El host vive aparte de la interfaz: cerrar la TUI desconecta el cliente, pero no cierra por eso las terminales ni los programas que siguen en ellas. Aether controla las sesiones que él creó; observar una terminal externa no concede acceso a su pantalla ni permiso para escribir o detenerla.

## Inicio rápido

1. Escribe `/agents` para ver las sesiones alojadas. Si ya hay una, usa `/open <agente>` con el identificador que muestra la lista. En Riel también puedes pulsar **Enter** sobre el agente; en la vista clásica usa **o**.
2. Para iniciar una nueva, selecciona la carpeta de trabajo y escribe `/new codex`, o indica la carpeta y la tarea, por ejemplo `/new codex @C:\proyectos\tienda Describe la estructura sin modificar archivos`. Sustituye el programa y la ruta por los de tu equipo. Revisa la tarjeta de lanzamiento y confirma solo si son correctos.
3. Comprueba el nombre, la carpeta y la sesión antes de escribir: las teclas llegan al programa activo. Usa **Ctrl+]** para volver a Aether sin detenerlo. Vuelve a adjuntarte con `/open`.
4. Distingue **separar** la vista (el proceso sigue vivo), **detener** la sesión alojada (termina el proceso) y **olvidar** una fila ya terminada (sale de la lista). Ninguna de esas acciones elimina el historial propio de la CLI.

Para usar el programa de forma interactiva necesitas que esté instalado y visible en el entorno del host. Para una orden breve sin terminal persistente, puedes usar el prefijo `!` en el [compositor](aether-tui-commands.md).

El flujo es `aether-tui` → `TerminalClient` → RPC JSON por TCP local con token → proceso host → PTY/ConPTY → consola y CLI. El host sirve varias sesiones; la TUI es un cliente, no el proceso terminal. Implementación: `src-tauri/src/terminal/`.

Si se corta el enlace **local** con el host, deja abierta la vista: Aether vuelve a adjuntarla y recupera la pantalla de la misma sesión. Un fallo temporal al consultar la lista o recibir la captura no significa que el agente terminó. Durante la reconexión no se reenvían teclas ni pedidos de lanzamiento. Revisa la última entrada antes de repetirla: el programa puede haberla recibido aunque se haya perdido la respuesta. **Ctrl+]** sigue separando la vista.

El host reintenta las lecturas y esperas del proceso ante errores transitorios. Esto no mantiene abierta una CLI que decide terminar al perder la conexión con su proveedor. Si ya salió, revisa el estado de la misión y, si la sesión lo admite, pide su [reanudación con confirmación](aether-dispatch.md).

El inicio normal de la interfaz crea o se une al host automáticamente; no ejecutes `--terminal-host` como paso de instalación. El flag interno `aether-tui --terminal-host` inicia el proceso servidor y `aether-tui --observer-stop` detiene el observador, **no** el host. No hay un comando público para administrar el host desde una consola externa: usa las acciones de terminales de la TUI para crear, adjuntar, matar una sesión alojada o olvidar una ya terminada. Al cerrar la interfaz desconectas el cliente; el host se apaga cuando no quedan clientes ni procesos activos y vence su timeout de inactividad.

## Controles del panel y consola

En una terminal adjunta, `Ctrl+B` es el prefijo del panel. `Ctrl+B ?` muestra ayuda; los controles son:

| Teclas | Acción |
|---|---|
| `Ctrl+B c` o `Ctrl+B Tab` | Entrega el foco de teclado al chat. Desde el chat, `Ctrl+B` devuelve el foco a la terminal. |
| `Ctrl+B n` / `Ctrl+B p` | Cambia la terminal enfocada a la siguiente/anterior alojada. |
| `Ctrl+B %` | Divide la vista y adjunta la siguiente terminal; `Ctrl+B o` o flechas alterna el panel enfocado. |
| `Ctrl+B x` | Con dos paneles, cierra el panel enfocado y se separa de esa sesión; con uno solo, se separa de la vista. No mata el proceso. |
| `Ctrl+B [` | Abre el historial local de pantalla; `PageUp`/`PageDown`, `↑`/`↓`, `Home`/`End` recorren; `/` busca y `n` va a la coincidencia anterior; `q` o `Esc` vuelve a la pantalla viva. |
| `Ctrl+B y` | Copia al portapapeles el texto visible del panel. En historial también funciona. |
| `Ctrl+B z` / `Ctrl+B d` | Alterna zoom / se separa de la sesión. |
| `Ctrl+B Ctrl+B` | Envía un `Ctrl+B` literal al proceso hijo. |
| `Ctrl+]` | Separa la vista y vuelve al panel anterior, incluso cuando el foco estaba en el chat. |

La **rueda** y **Ctrl+↑/↓** desplazan la terminal enfocada: su historial si el programa usa la pantalla normal, o el propio programa si ocupa la pantalla completa. `↑`/`↓` solas siempre son del programa (en un agente, sus mensajes enviados).

Sin el prefijo, las demás teclas se envían al proceso hijo (incluido `Ctrl+C`). En pantallas demasiado pequeñas el panel no cambia el tamaño del PTY hasta tener espacio. `Ctrl+B` más una tecla desconocida no la envía al hijo: mira la ayuda `?`.

El host elige el shell interactivo disponible, no una orden shell genérica para reanudar agentes. En Windows usa PowerShell/ConPTY y puede resolver CLIs instalados; en Linux usa Bash o Zsh bajo PTY (si `$SHELL` no apunta a un ejecutable absoluto admitido, prueba Bash y luego `/bin/sh`). `fish` y `pwsh` no forman parte de la selección de consola soportada. Los marcadores de proceso que permiten asociar una sesión usan los wrappers instalados `claude`, `codex`, `opencode` y `agy`; una ruta directa o alias propio puede ejecutar el CLI sin producir ese marcador. Gentle Shell también puede relacionarse por sus archivos de sesión. Esto no impide que trabajes en una consola, pero puede dejar la asociación del radar sin resolver.

Desde una consola puedes consultar/instalar/desinstalar/actualizar la lectura optativa de cuota de AGY con `aether agy-quota status|install|uninstall|refresh` (o `aether-tui --agy-quota status|install|uninstall|refresh`). La instalación modifica la configuración de AGY y solicita confirmación en una consola interactiva; status solo lee/imprime. `refresh` ejecuta `agy usage --json` una vez si defines `AETHER_AGY_USAGE_ON_DEMAND=1` y no hay una lectura reciente (cinco minutos); el sondeo puede abrir una ventana visible. Es una herramienta de cuota, no un modo de iniciar el terminal-host.

## Archivos, entorno y límites

| Elemento | Ubicación/valor | Uso |
|---|---|---|
| Estado del host | Windows: `%LOCALAPPDATA%\agent-radar\terminal-host`; Linux: `$XDG_STATE_HOME/aether/terminal-host` (por defecto `~/.local/state/aether/terminal-host`). | `host.json` contiene PID, puerto, protocolo y token aleatorio. Trátalo como secreto local: no lo copies, publiques ni borres para “reiniciar”. |
| Copia del ejecutable | `bin/agent-radar-host-*` bajo el directorio anterior. | Permite que el host sobreviva al cierre de la TUI; la TUI puede reemplazarlo cuando no tiene procesos activos. |
| Hosts de vistas de la nube | `views/agent-radar-host-*` bajo el mismo directorio, uno por ejecutable. | Cada carpeta tiene su `host.json` y su copia. Al abrir una vista se borran las de ejecutables anteriores cuyo host ya no existe. |
| `AGENT_RADAR_TERMINAL_DIR` | Ruta base alternativa para `host.json`, bloqueo y copias del host. | Configúrala antes de abrir la TUI; cliente y host deben usar la misma ruta. No apuntes dos usuarios/equipos a una carpeta compartida. |
| `AGENT_RADAR_TERMINAL_IDLE_MS` | Milisegundos; predeterminado `60000`. | Ajusta espera para que un host sin clientes ni procesos salga. No mata terminales activas. |
| `AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE=1` | Solo entorno del host. | Arranca el shell sin perfiles del usuario (PowerShell profile, `.bashrc` o archivos Zsh aplicables); puede cambiar `PATH` o comportamiento esperado. |
| `PATH`, `SHELL`, `ZDOTDIR` | Heredados al iniciar Aether/host. | Determinan qué CLI y shell Linux se encuentran y qué archivos de inicio de shell se aplican. |

`AGENT_RADAR_TERMINAL_ALLOW_TEST_SHELL=1` habilita el ejecutable de prueba `test-shell`; es solo para pruebas, no para operación cotidiana. En el host el protocolo v2 sigue aceptando un v1 compatible; un host v1 ocupado puede permitir listar/adjuntar/escribir/detener sus sesiones, pero no lanzar otras. Un protocolo incompatible no se fuerza: conserva el host ocupado y vuelve a abrir un cliente compatible. El servidor escucha solo en `127.0.0.1` con token aleatorio, pero `host.json` sigue siendo material sensible.

El protocolo usa frames JSON de hasta 1 MiB, una cola por cliente de 512 frames y hasta 32 clientes conectados. El scrollback bruto está limitado a 1 MiB por sesión y se retienen como máximo 16 sesiones terminadas; al terminar más procesos se descartan las más antiguas. `tail` acepta hasta 400 líneas. La salida en vivo se agrupa en bloques de hasta 64 KiB / 16 ms. Una cola saturada desconecta al cliente lento; vuelve a adjuntarte para recibir snapshot y salida reciente, pero lo que excedió la retención no se reconstruye. Esas cotas no limitan el historial que el CLI haya guardado en su propio formato.

## Observar, adjuntar y lanzar no son lo mismo

| Acción | Qué ocurre | Qué no implica |
|---|---|---|
| **Observar** una sesión de agente | Los adaptadores de [actividad](adapters.md) leen eventos de fuentes locales y los muestran en el radar. | No adjunta la pantalla del proceso ni permite enviarle teclas. |
| **Adjuntar** un terminal alojado | El cliente recibe un snapshot del scrollback retenido y, luego, la salida en vivo de la sesión que el host conserva. | No crea otro agente, no transfiere la propiedad del proceso y no reanuda automáticamente el turno del agente. |
| **Lanzar** una terminal o un CLI | El host inicia un programa aprobado en el directorio elegido; la TUI puede asociar su sesión al agente observado cuando hay una coincidencia inequívoca. | Una orden enviada no demuestra que el agente la ejecutó ni que acabó su tarea. |
| **Reanudar** un CLI | Un lanzamiento compatible puede pasar un identificador de reanudación validado por el host; cada programa define su propio formato. | No todos los CLIs aceptan reanudación ni se pueden reanudar desde una línea de órdenes arbitraria. Un valor rechazado no debe forzarse. |
| **Reconectar** el cliente | El cliente vuelve a conectar con el host en ejecución y enumera sus sesiones; una vista `existing` solo se une al host ya presente. | No equivale a reiniciar el proceso ni a crear otro host encima de una sesión activa. |

Para reanudar un CLI desde el selector de la TUI, elige la sesión y acción de reanudación que ofrece Aether; no escribas argumentos arbitrarios en un campo de sesión. Las plantillas de lanzamiento actuales usan `claude --resume <id>`, `codex resume <id>`, `opencode --session <id>`, `agy --conversation <id>` y `gentle-shell -- --session-id <id>`. El host valida el identificador (8–128 caracteres de alfabeto limitado) y rechaza reanudar shell, test-shell o un programa que no lo admita. La consola shell no se puede “reanudar” como turno de agente; crea/adjunta la consola que sigue viva o abre una nueva.

Si el cliente o la TUI se cierran, el host y las terminales alojadas pueden continuar. La sesión reaparece al reconectar mientras el host y el proceso sigan vivos. La salida que el usuario no alcanzó a ver está limitada por el anillo/scrollback; no es un registro de duración ilimitada.

### Entrar en la terminal de un encargo de Compute

Abre la terminal asociada al encargo desde su fila. No es una consola remota de uso general. El programa interno `cloud` no aparece en el selector. Solo admite `spawn` con `resume` igual al identificador del encargo (32 dígitos hexadecimales en minúsculas). La vista se abre en un host propio del ejecutable en uso, no en el compartido: ese host ejecuta su binario con `--aether-cloud-terminal <run>`, sin opciones de lanzamiento. Así, la vista entiende el registro que escribió la ventana aunque el host compartido venga de otra compilación.

Dos aperturas del mismo encargo desde la misma carpeta reutilizan la terminal activa. El host comprueba el enlace y la carpeta antes de crear el proceso, incluso si dos clientes lo solicitan a la vez. Si la carpeta no coincide, rechaza la apertura.

El enlace `cloud-<run>` identifica la fila, no concede permiso para escribir. El teclado de la terminal abierta funciona, pero el asistente no puede enviar mensajes ni teclas, y la Bandeja no puede enviar respuestas aunque coincida la pantalla. Las terminales abiertas en un host de otra compilación no impiden abrir esta vista, y no hace falta cerrarlas.

Si la vista no puede abrirse, muestra el motivo y termina con un código propio (10 a 17, en `aether/compute/attach.rs`). El chat espera hasta 5 segundos a que aparezca el agente: solo entonces dice que la terminal está en la lista. Si la vista se cierra antes, da el motivo; si sigue conectando, lo avisa después.

### Reanudar una sesión desde el chat

Pide «retoma la sesión de cloud9» y AETHER continúa esa sesión en una terminal suya (`resume_agent`). La tarjeta dice que la sesión ya existe y que no se inicia un agente nuevo, y muestra la sesión, su última actividad, la carpeta y los permisos. Nada se abre antes de tu «sí»; si son varias sesiones, pregunta por cada una.

| Regla | Qué hace AETHER |
|---|---|
| **No abrirla dos veces** | La rechaza si ya está en una terminal de AETHER, si Claude Code tiene un proceso vivo con ella o, en Windows, si Codex mantiene abierto su archivo. Lo comprueba al preguntar y otra vez al confirmar. |
| **Cuando no se puede saber** | Gentle Shell, Antigravity y OpenCode (y Codex en Linux) no dejan una señal. Si la sesión escribió en los últimos dos minutos, la rechaza; si no, la tarjeta te avisa de que confirmes solo si la cerraste. |
| **Carpeta** | La de trabajo real: si la sesión pasó a un worktree, se continúa en su raíz; si solo entró en una subcarpeta del mismo repositorio, donde se abrió. Si el worktree ya no existe, vuelve a donde se abrió y lo dice. Gentle Shell siempre usa la carpeta original, porque en otra crearía una sesión vacía. |
| **Permisos** | Claude Code y Codex continúan con el último modo que registró la sesión, que la CLI no restaura por sí sola. Puedes pedir que pregunte antes de actuar; AETHER nunca los amplía. Si la sesión no dice su modo, o es uno que la CLI ya no admite, continúa pidiendo permiso. Los demás programas usan su propia configuración. |
| **Host de otra compilación** | Si tiene terminales abiertas y no anuncia la compatibilidad con modos de permisos, no reanuda una sesión de Claude Code o Codex: ignoraría el modo de permisos. |

Las sesiones de subagentes no se reanudan por separado. `/restart` no cambia: reinicia una terminal de AETHER y usa los permisos predeterminados del programa.

## Sistemas y consolas

La implementación documentada cubre **Windows y Linux x64**; no se promete soporte de macOS.

| Sistema | Terminal alojado | Consola habitual | Diferencia relevante |
|---|---|---|---|
| Windows | ConPTY y procesos contenidos con Job Objects | PowerShell; también consolas instaladas que el host reconozca | La ruta de procesos y la consola se resuelven por plataforma; los fallos de ConPTY o del vínculo de sesión aparecen como errores del host. |
| Linux x64 | PTY y grupo de procesos | Bash o Zsh | Señales y grupos de procesos sustituyen a Job Objects. El TUI interpreta las secuencias de terminal para reconstruir la pantalla. |

No conviertas una terminal observada externamente en una terminal alojada: la pantalla/PTY y la captura por transcript son canales distintos. Los nombres `PowerShell`, `Bash` o `Zsh` describen opciones, no garantizan que estén instalados o elegidos en cada equipo.

Una terminal externa puede aparecer en la observación de [adaptadores](adapters.md), pero no está en la lista de sesiones que el host puede adjuntar o detener. Usa `/agents` para comprobar qué terminales están alojadas. El host hereda el entorno que tenía Aether al lanzarlo, por eso actualiza `PATH` antes de iniciar Aether si instalaste un CLI después.

## Ciclo de vida y recuperación

Al volver a abrir AETHER, la lista recupera la barra de una misión si el host confirma que sigue viva la misma terminal, con el mismo programa, inicio y carpeta. La barra sigue la actividad nueva (incluido el inicio y fin de una comprobación). Una alerta tiene prioridad. Si el host no responde o la identidad es ambigua, no se muestra una barra recuperada. Un indicador completo recuperado no es una nueva recomendación para integrar.

Si el host deja de responder, la lista conserva los agentes observados como datos sin confirmar, sin atribuirles avisos de pantalla actuales. Cada consulta distingue una desconexión de una lista vacía confirmada, aunque otra consulta simultánea ya haya recuperado la conexión.

Las misiones anteriores a este registro se reconocen solo si coinciden carpeta e intervalo de lanzamiento y hay una referencia al handoff o un lanzamiento del asistente en el worktree dedicado. Solo se guarda el primer registro de una misión anterior si la sesión enlazada muestra el handoff exacto. El título por sí solo no crea un vínculo permanente. Reabrir no repite la tarea, no escribe en la terminal ni restaura autorizaciones.

La ficha local de cada misión conserva también la identidad de su terminal (id, programa e inicio) y la última etapa observada con su hora. El vigilante actualiza la etapa solo al cambiar. Tras una reapertura, si aparecen eventos nuevos de esa misma misión, AETHER guarda los cambios de etapa en segundo plano y al cerrar normalmente. Así, otra reapertura puede recuperar la etapa aunque esos eventos ya no estén en memoria.

El registro no contiene pantalla, tarea ni credenciales adicionales; se borra junto con la ficha al limpiar la memoria o superar el límite de 64 misiones. Es información de presentación, no una autorización para dirigir la terminal, repetir el encargo o integrar una rama.

**Un host de otra compilación sigue sirviendo para iniciar agentes.** El `hello` de un host v2 informa además `features` (por ejemplo `missionWeb`, `permissions`, `sharedCargoTarget`, `gentleChoices`, `opencodeModel`, `cloudView`), un campo aditivo que los clientes anteriores ignoran. El cliente decide por capacidades y no por igualdad de `HOST_BUILD_ID`: un host de una compilación más nueva que anuncie la capacidad se usa tal cual, y uno de otra compilación solo se sustituye si está inactivo. Nunca se cierran terminales activas.

**El modelo y el esfuerzo elegidos se aplican en cualquier host v2**, también en uno ocupado de otra compilación. La comprobación previa (`preflight_launch`) usa la misma matriz de capacidades que el inicio real: las incompatibilidades que no se pueden degradar (OpenCode, Gentle Shell sin su handoff y los modos de permisos al reanudar) se detectan antes de mostrar el selector de modelo o de confirmar, no después de crear y deshacer un worktree.

Si el host ocupado no anuncia una capacidad degradable, el inicio se adapta sin cerrar sus terminales y el selector lo avisa antes de elegir: sin el directorio de Cargo compartido el agente compila en su propio target, y sin `missionWeb` la CLI no recibe la política web (la tarea sí conserva la instrucción de la política web y el resultado de la misión lo avisa). En ambos reintentos se conservan el modelo, el esfuerzo y el perfil elegidos. Gentle Shell conserva además el perfil, el modelo y el esfuerzo elegidos por su handoff en hosts v2 etiquetados, enviándolos por la misma conexión sin reiniciar el host ni reenviar el inicio si se desconecta.

El host publica información de conexión local bajo el directorio de datos de terminales, negocia `PROTOCOL_VERSION` y conserva la lista de sesiones. El cliente normal crea o conecta al host; un cliente de solo vista (`existing`) nunca inicia un reemplazo. Al desconectarse un cliente, el host y las sesiones siguen activos. Cuando no quedan procesos vivos ni clientes conectados, el host termina después de su intervalo de inactividad.

Si un cliente nuevo encuentra un host de protocolo distinto:

- Con una versión antigua entendida y sesiones activas, puede adjuntarse a ellas, pero no iniciar sesiones nuevas. Espera a que terminen/cierra las sesiones de forma intencional antes de sustituir ese host.
- Con una versión incompatible, no intenta enviar operaciones ni matar sesiones. Mantén el host actual hasta que sus procesos terminen y abre el cliente compatible.
- Sin sesiones vivas, el cliente puede solicitar apagado limpio y reemplazo. Si el host está ocupado, la solicitud se rechaza y preserva los procesos.

No borres manualmente el archivo de identidad del host para «arreglar» una reconexión: puede apuntar a un proceso vivo. Primero comprueba la lista y el estado del host desde Aether. Cierra la sesión de manera explícita solo si sabes que es una sesión alojada y quieres detenerla.

## Seguridad, entrada y almacenamiento

- El servidor escucha en loopback (`127.0.0.1`) y usa un token aleatorio para autenticar el protocolo; no es un endpoint remoto. Los datos de conexión incluyen proceso, puerto, token y versión, así que no compartas ni registres ese archivo.
- Las operaciones de entrada se validan para la sesión/propietario esperados. La escritura condicional `write_if_screen` solo se acepta si la pantalla sigue siendo la misma que el cliente comprobó; si cambió, el host rechaza la acción y no envía los bytes.
- El host retiene un scrollback/anillo acotado para reconstruir la pantalla al adjuntarse. Una salida sin cliente conectado puede no conservarse. El detalle de la terminal puede contener órdenes y rutas; trátalo como dato local sensible.
- **Kill** actúa sobre un proceso que el host alojó y controla. No mata un CLI observado desde archivos. **Forget** solo quita una sesión terminada de la lista; no borra transcripciones ni datos del proveedor.
- Cerrar la ventana de la TUI es desconexión. Para dejar de ejecutar un agente, detén explícitamente su terminal alojada y confirma que la sesión terminó.

El host usa el entorno de proceso para iniciar los CLIs, pero elimina variables de claves API conocidas (`ANTHROPIC_API_KEY` y `OPENAI_API_KEY`) antes de iniciar hijos. Esto no sustituye el control de acceso del usuario ni protege secretos que introduzcas en la consola. El `host.json` y el scrollback pueden revelar rutas, prompts o salida sensible; restringe la carpeta de estado a tu cuenta y elimina sesiones terminadas con la acción de olvidar cuando ya no necesites su buffer. Olvidar no borra datos/transcripciones en el directorio propio del proveedor.

## Teclas y problemas comunes

En el panel de terminales, selecciona la sesión para adjuntarla y usa el prefijo de control que muestra la ayuda del panel (por defecto `Ctrl+B`) para cambiar entre la entrada de terminal y los comandos del panel. La ayuda `?` muestra los controles de la versión instalada. No supongas que una tecla que llega a una terminal será interpretada por Aether.

| Síntoma | Comprobación segura |
|---|---|
| La sesión no aparece | Actualiza la lista de terminales alojados. Si era externa, busca su actividad en el radar: no se puede adjuntar desde esa vista. |
| El TUI se cerró pero el agente sigue trabajando | Reabre Aether y vuelve a adjuntar el mismo terminal; no lances una copia nueva hasta identificar el anterior. |
| `host_outdated` o protocolo incompatible | No intentes forzar escritura ni cerrar el host ocupado. Conserva el cliente compatible, espera al fin de las sesiones y luego actualiza/reabre Aether. |
| `not_found` al adjuntar | Refresca la lista; el proceso pudo salir entre la lista y el attach. No reutilices un ID antiguo para escribir. |
| `screen_changed` al enviar texto | Revisa la pantalla actual y vuelve a decidir. La protección evita que una confirmación o pregunta nueva reciba texto destinado a la pantalla anterior. |
| El scrollback no muestra algo anterior | El búfer es limitado y el host puede descartar lo que no llegó a un cliente. Consulta el historial propio del CLI con [la herramienta de historial](history-cli.md), si el proveedor lo guardó. |
| El comando está visible, pero no se confirma éxito | Lee la salida/código observado. La aparición de una llamada o un texto en pantalla no prueba que el agente completó la tarea. |

La entrega inicial de instrucciones a una terminal, cuando una función la usa, tiene protecciones adicionales de propietario, pregunta visible, eco de entrada y confirmación de perfil; los fallos no pulsan Enter a ciegas. Aun si el mensaje se envió, la confirmación significa entrega observada, no trabajo terminado. Véase [finalización real de una tarea](fin-real-de-tarea.md).

Codex puede mostrar una caja de texto antes de preguntar si confías en la carpeta. Cuando detecta ese arranque en curso, AETHER espera a que termine de cargar antes de escribir la tarea. Si aparece la pregunta, la decisión sigue siendo tuya.

## Referencias de código

- Protocolo y tipos de sesión: `src-tauri/src/terminal/protocol.rs`.
- Cliente y operaciones `list`, `spawn`, `attach`, `write`, `resize`, `kill`, `forget`: `src-tauri/src/terminal/client.rs`.
- Host, ciclo de vida, streaming y control: `src-tauri/src/terminal/host.rs`.
- TUI y panel adjunto: `src-tauri/src/tui/terminal_view/`.
- Diferencias del sistema: `src-tauri/src/terminal/sys/`.
