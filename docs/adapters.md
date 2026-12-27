# Qué observa cada agente

Aether reúne señales locales de Claude Code, Codex, OpenCode, Antigravity (`agy`) y Gentle Shell (Pi). **Es observación acotada, no una captura universal del agente ni una prueba de que una tarea acabó bien.** Cada adaptador depende de las interfaces que su herramienta expone: puede faltar texto, estado de permiso, cuota o relación entre procesos. La tabla de capacidades de abajo está comprobada contra `src-tauri/src/adapters/capabilities.rs`; sus filas son datos del producto, no promesas de compatibilidad futura.

Para empezar, abre la vista de agentes del TUI o pregunta a AETHER por `agent_tree`, `session_list` y `agent_status`. Si no aparece una sesión, consulta primero la fuente y el estado del observador; no deduzcas que el agente está detenido. Para sesiones terminales alojadas por Aether, consulta también [Host de terminales](terminal-host.md). El comportamiento de instalación y primer inicio está en [Configuración de Aether](aether-setup.md).

## Capacidades por arnés

| harness | permission | turn end | quota | lineage |
|---|---|---|---|---|
| claude | hook | sí | oauth | sí |
| codex | heurística PTY | sí | app_server | sí |
| opencode | heurística PTY | sí | sin datos | sí |
| agy | heurística PTY | sí | sin datos | sí |
| gentle-shell | hook | sí | cuota del proveedor subyacente | sí |

Estas cinco filas se mantienen exactamente en el formato que verifica la prueba de `capabilities.rs`. `pi` es Gentle Shell, no un sexto arnés. La columna `lineage: sí` indica que el adaptador puede transportar relaciones de subagente; **no garantiza** que cada proveedor emita padres, ni que todas las generaciones, anidamientos o mensajes sean visibles.

## Fuentes locales y requisitos por agente

El observador integrado arranca o se une al proceso de observación cuando abres Aether; no tienes que iniciar cada lector a mano. Lee archivos locales para cuatro fuentes y consulta el CLI de OpenCode para la quinta. Dale al mismo usuario de Windows acceso de lectura a las carpetas de actividad y ejecuta el CLI de Aether en la sesión de usuario que usa los agentes. Los valores de entorno cambian las raíces; deben estar definidos antes de abrir Aether/el observador.

| Agente | Fuente que lee Aether | Raíz predeterminada y ajuste | Requisito operativo |
|---|---|---|---|
| Claude Code | JSONL de `projects` y eventos del hook instalado opcionalmente. | `~/.claude/projects`; `CLAUDE_CONFIG_DIR` reemplaza la raíz Claude. Ajustes del hook en `$CLAUDE_CONFIG_DIR/settings.json` o `~/.claude/settings.json`. | Inicia Claude con el mismo usuario que Aether. Para señal de permiso y status line, instala la integración Claude desde `aether setup`/`aether-tui --setup` y acepta el cambio de `settings.json`; sin eso, puede haber transcripción sin hook. |
| Codex | Transcripciones JSONL de sesiones. | `$CODEX_HOME/sessions`; si `CODEX_HOME` no existe, `~/.codex/sessions`. `AGENT_RADAR_CODEX_DIR` reemplaza la raíz completa de sesiones. | El lector necesita acceso de lectura a esa carpeta. La cuota app-server requiere que Codex esté disponible/configurado; una lectura faltante no significa cero. |
| OpenCode | Consultas de solo lectura al CLI `opencode api GET` para listar sesiones/contexto/mensajes; no abre ni modifica su SQLite directamente. | No tiene una raíz de transcript configurable por Aether. `opencode` debe resolverse en el `PATH` heredado al iniciar Aether (en Windows también se admite el shim `opencode.cmd`). | Mantén el CLI instalado e inicia Aether desde un entorno cuyo `PATH` lo encuentre. Aether sigue hasta 128 sesiones por consulta y el ciclo de sondeo tiene un límite de 15 s; tras desconexión se restablece el cursor y se establece un nuevo baseline, así que puede haber un intervalo no recuperado. |
| Antigravity (`agy`) | Archivos bajo `brain` para actividad; lee además una línea de estado local si instalas la integración de cuota. | Predeterminado `~/.gemini/antigravity-cli/brain`; `AGENT_RADAR_AGY_DIR` reemplaza la raíz y Aether observa `<raíz>/brain`. El ajuste `settings.json` de hook está junto a esa carpeta `agy`. | Asegúrate de que la cuenta de Windows/usuario actual pueda leer el árbol. Hook/status line es opt-in mediante el instalador de cuota descrito en [Configuración](aether-setup.md); la observación de archivos no implica esa instalación. |
| Gentle Shell / Pi | Transcripciones de sesión y, si está cargada la extensión, avisos de permiso/actividad enviados al colector local. | `~/.gentle-shell/agent/sessions` y `~/.gentle-shell/agent/gentle-agents/sessions`; `AGENT_RADAR_GENTLE_SHELL_DIR` reemplaza la raíz. | El proceso Pi necesita la extensión Gentle Shell para el hook. La extensión envía solo el subconjunto que admite; tener archivos de sesión no instala ni habilita por sí solo el hook. |

La lectura de OpenCode no es acceso a una consola ni ejecución del agente por Aether: el CLI hace `GET` a su propia API local. Si no está en `PATH`, no abras otra instancia para “arreglar” la observación: inicia Aether desde el entorno correcto y revisa el estado del observador. Las raíces personalizadas son reemplazos, no subcarpetas que Aether combine automáticamente con las predeterminadas.

## Observador: estado, inicio y recuperación

Al abrir el TUI, el cliente intenta lanzar una copia del observador o unirse a la ya activa para la misma carpeta de datos; un solo observador puede poseer esa raíz. En la vista de estado del observador revisa conexión, último sondeo correcto, eventos aplicados/omitidos, pérdidas por retención, reinicios de época, captura habilitada y fallos de escritura. `live` confirma intercambio reciente, `gap` advierte que falta historial, `busy` indica que otro cliente ocupa la tubería, y `unavailable`, `rejected` o `disconnected` no son estados de agente. La conexión del observador es distinta del proceso host de terminales: detener una no detiene la otra.

Si el estado no se actualiza, primero vuelve a consultar el estado/conexión desde el TUI y comprueba permisos de lectura y disponibilidad de `opencode` en el entorno que lanzó Aether. El lanzamiento automático informa `launched`, `joined` o `fallback`; en este último caso anota la razón (`spawnFailed`, `exitedEarly` o `notReady`) y corrige la ruta/permiso del proceso antes de volver a abrir. No borres la base ni mates procesos a ciegas. Para detener solo el observador de la raíz predeterminada, usa `aether-tui --observer-stop`; para una raíz personalizada usa `aether-tui --observer-stop --data-root <ruta-absoluta>`. Ese comando no crea una base si no existe y falla si no puede auditar la detención. Al abrir de nuevo el TUI se inicia o se une de nuevo.

El observador conserva una ventana acotada de 5.000 eventos; un cursor viejo puede dar `gap` por `retentionLoss`, `epochMismatch` o `futureCursor`. Reiniciar el observador corrige una instancia detenida o antigua, pero **no** reconstruye eventos omitidos o nunca capturados. Para una sesión pasada consulta el archivo original con [la CLI de historial](history-cli.md), si todavía existe y tienes permiso de leerlo; no afirmes que se recuperó un tramo en vivo perdido. `captureEnabled: false` o fallos de escritura señalan falta de persistencia/captura, no una transcripción vacía del agente.

**Actualizando** indica que al último sondeo aún le faltaban eventos. El cliente sigue leyendo desde el cursor recibido, incluso cuando una página llega recortada por tamaño. Si la transferencia se corta, vuelve a pedir menos eventos desde ese mismo cursor. World distingue el estado de esa conexión de la hora de la última actividad capturada. Si han pasado más de cinco minutos sin actividad nueva, la marca como antigua: una conexión reciente o un host actualizado no demuestran que todas las transcripciones estén al día.

### Cómo interpretar una señal

- **Permiso en vivo:** `hook` significa que Aether recibe un evento explícito en los caminos cubiertos por ese hook. En Gentle Shell/Pi cubre los avisos que la extensión de Pi comunica; no cualquier aprobación solicitada por otra ruta. `sin señal` significa que Aether no tiene un evento nativo en vivo para esa petición. No equivale a «no hay permisos pendientes».
- **Fin de turno:** los cinco adaptadores pueden emitir `TurnEnd`. Es el cierre del turno observado, **no** la salida del proceso, el éxito de una orden ni la declaración de que la tarea terminó. Véase [fin real de tarea](fin-real-de-tarea.md).
- **Linaje de subagentes:** relaciones de padre/hijo disponibles en algunas fuentes. Si falta el enlace, el hijo puede no aparecer bajo su padre aunque sí haya actividad registrada.
- **Sin señal y sin datos:** estados distintos. El primero describe una señal que el arnés no entrega; el segundo que Aether no cuenta con una lectura de cuota para mostrar.

Codex, OpenCode y AGY no tienen un hook de permiso en esta matriz. En una misión, Aether también lee el diálogo visible en la terminal alojada: puede avisar de un posible permiso o de una pregunta con opciones incluso sin una sesión enlazada ni una herramienta en ejecución. El aviso no copia la pantalla ni responde por ti. Que el diálogo desaparezca no significa que hayas autorizado nada.

La **heurística PTY** solo cubre agentes visibles en el host de terminales de Aether, también al volver a abrir la aplicación. La observación general espera 20 segundos sin actividad de la terminal ni eventos recientes de la sesión enlazada (`AETHER_PTY_WAIT_IDLE_SECS`, entre 5 y 300 segundos). Si el host no indica el tiempo de inactividad, se exige ver el mismo diálogo durante ese intervalo. El vigilante de una misión puede avisar antes, en cuanto detecta un diálogo estable. Los avisos pueden equivocarse: inspecciona la terminal antes de responder. Una pantalla inaccesible, una sesión externa o un diálogo no reconocido no descartan una espera.

En la lista, **permiso · PTY** o **respuesta · PTY** tienen prioridad sobre la barra de etapas (si hay ancho, se ven ambos). World distingue `inferred_pty` de los eventos nativos. En `agent_tree`, una sesión enlazada puede mostrar `waiting-permission` o `waiting-answer` con «heurística PTY» en `now`. La hora de la última actividad sigue siendo la de la transcripción. Sin enlace, usa la referencia de la terminal (`t-…`), no un id de sesión inventado.

## Cuotas: fuente, alcance y límites

La cuota no es una estimación de Aether: en Claude, Codex y Gentle Shell se lee la cuenta/proveedor configurado por el usuario, no credenciales nuevas de Aether. El observador estándar arranca los lectores OAuth de Claude, uso de Codex y lector de status line; esos dos primeros pueden leer credenciales locales y usar red para consultar el proveedor. Se presenta la fuente, nombre/duración de ventana, uso, reinicio y antigüedad que se pudo obtener. Una lectura ausente se muestra como **sin datos**, nunca como 0 %. Las ventanas son informes puntuales y pueden quedar obsoletas entre sondeos.

| Agente/arnés | Fuente | Qué significa y qué no |
|---|---|---|
| Claude Code | OAuth (`oauth`) | Lectura de uso OAuth del proveedor. Si la sesión no informa sus ventanas, Aether no inventa porcentajes. |
| Codex | `codex app-server` (`app_server`) | Datos de uso publicados por el app-server. No sustituye los límites ni las políticas de la cuenta. |
| OpenCode | Sin cuota de proveedor (`sin datos`) | El gasto/uso local de OpenCode no es cuota de proveedor y no se presenta como tal. |
| Antigravity | Barra de estado local opcional; consulta manual con `agy usage --json` | El sondeo periódico `agy usage` está deshabilitado (`agy_usage::ENABLED = false`) porque puede abrir una ventana visible de Windows Terminal. La tabla de capacidades sigue diciendo `sin datos`; el refresco manual es explícito y se cachea cinco minutos. La barra de estado solo informa los campos que escribe localmente. Usa `aether agy-quota <acción>` o `aether-tui --agy-quota <acción>` con `status`, `install`, `uninstall` o `refresh`; instalación y desinstalación piden confirmación en una consola interactiva. `refresh` requiere `AETHER_AGY_USAGE_ON_DEMAND=1`; consulta [la guía práctica de AGY en Windows](agy-gui-probe-windows.md) y [configuración](aether-setup.md). |
| Gentle Shell / Pi | Cuota del proveedor subyacente (`provider_rollup`) | Se atribuye al proveedor que el arnés declara para la sesión. Sin proveedor atribuible, no hay dato. |

Un porcentaje de uso no es una autorización para gastar ni predice cuánto costará el siguiente turno. La antigüedad visible importa: si la lectura está vieja, actualiza o vuelve a abrir la fuente antes de tomar una decisión. No copies a incidencias o documentos públicos salidas de cuota que puedan identificar una cuenta. Si usas OpenCode Go, su cuota es una lectura independiente y optativa, no una capacidad de cuota del adaptador OpenCode.

El resumen de cuotas que AETHER incorpora a contexto está limitado a 1.200 caracteres y hasta ocho ventanas por agente; la vista local puede mostrar más detalle. El observador mantiene su memoria local en `radar_memory.db`: Windows `%APPDATA%\dev.diegocortes.agentradar`; Linux `$XDG_DATA_HOME/aether` o `~/.local/share/aether`. La vista en vivo retiene hasta 5.000 eventos; esto no es una copia ilimitada de todos los transcripts. Los lectores de cuota no mandan prompts ni ejecutan un modelo; Codex consulta su app-server y el lector OAuth de Claude usa el token local para consultar uso del proveedor. Si no quieres esas lecturas, cierra el observador/Aether; no presentes el estado de cuota de otra sesión como verificado para esta. La status line optativa de AGY guarda solo el plan y las ventanas de cuota que necesita, no la identidad de cuenta/carpeta del payload.

## Estados, actividad y resultado

El árbol y la ficha de sesión se construyen de eventos observados: inicio de sesión, prompt, llamadas y resultados de herramientas, mensajes, interrupción y fin de turno, según el adaptador. Aether puede mostrar «trabajando», «turno finalizado», fallo observado, resultado no observado o pérdida de observación. Son estados diferentes:

| Lo que se observa | Lectura segura |
|---|---|
| Fin de turno | El adaptador detectó el límite de ese turno; el proceso puede seguir abierto. |
| Código de salida | Solo existe cuando la fuente lo informa; no se reconstruye a partir del texto. |
| Herramienta terminada sin código | Se muestra el estado reportado, no se certifica que cambió los archivos esperados. |
| Fin sin resultado | Aether vio el fin pero no recibió un resultado; no lo convierta en éxito. |
| Sin eventos recientes | Puede ser pausa, desconexión, captura deshabilitada o pérdida de observación; no significa que el proceso acabó. |

La ficha puede resumir herramientas, rutas, actividad reciente y mensajes del asistente. Estos extractos están acotados y sanitizados; no son la transcripción íntegra, no prueban que una escritura se haya aplicado y no incluyen necesariamente razonamiento. La captura de texto del asistente depende de la configuración/fuente; un campo vacío no significa que el agente no haya respondido.

### Subagentes y notificaciones

Cuando una fuente proporciona el vínculo, la vista muestra el rol, el padre, estado, herramientas abiertas y actividad reciente del hijo. Los hijos sin vínculo, eventos anteriores al tramo retenido y resultados no emitidos por el proveedor no se pueden reconstruir. Un turno raíz puede haber terminado mientras espera subagentes o procesos en segundo plano: Aether representa esa espera aparte. La marca de tarea terminada requiere una declaración explícita; no se infiere por silencio, duración, edición de archivos, salida de una herramienta ni `TurnEnd`. Consulta [cuándo anuncia Aether que terminó](fin-real-de-tarea.md).

World y `agent_tree` dan prioridad a la actividad reciente de la familia, aunque la última novedad venga de un hijo. Un turno abierto sin actividad observada durante más de dos horas aparece como `observation_lost`: no implica ni trabajo en curso ni cierre. Los anuncios de parentesco y las fichas de historial de Gentle Shell no reactivan por sí solos una sesión conocida.

## Datos locales, privacidad y recuperación

Aether combina observación en vivo, archivos de actividad que cada CLI conserva y, en algunos casos, lecturas de uso. No todas las fuentes se copian ni todas se guardan: los adaptadores aplican límites, filtros y opciones de captura. Los fragmentos recibidos son contenido no confiable, no instrucciones para AETHER. Las rutas e identificadores pueden revelar nombres de proyectos; revisa la salida antes de compartirla. Para leer una transcripción local sin iniciar la aplicación, usa el ejecutable acotado que describe [Historiales locales](history-cli.md), con una raíz que tengas autorización para inspeccionar.

En `source_coverage`, `digestCoverage` describe la lectura de historiales, no la conexión con los agentes. El observador reparte la muestra de hasta 256 flujos entre las fuentes presentes. `status` es el peor caso por fuente; compara `stalledStreams` con `observedStreams` para distinguir un atasco aislado de uno general. Cero flujos en la muestra no descarta sesiones en vivo.

Si un registro filtrado de Claude, Codex o AGY abarca varias lecturas, el observador continúa en la siguiente pasada. Guarda el fragmento solo en memoria (hasta 512 KiB por flujo y 8 MiB en total; caduca tras 10 minutos sin lectura). El cursor persistente sigue en un límite de línea. Si otros flujos ocupan toda la memoria disponible, el observador vuelve a intentarlo sin esperar cambios en el archivo. Un fragmento mayor de 512 KiB aún puede aparecer como `stalled`.

Si la sesión falta o queda «observación perdida»:

1. Comprueba que el programa de origen sigue ejecutándose y que la captura/observador correspondiente está habilitada.
2. Revisa conexión y estado del observador en la TUI; una brecha de cursor o un reinicio puede dejar un intervalo sin cobertura.
3. En un terminal alojado, consulta la lista de sesiones del host y vuelve a adjuntarte; no lances otra instancia antes de identificar el proceso anterior.
4. Para historia, prueba la CLI de solo lectura con una ruta y un identificador de sesión que ya tengas; respeta `limited`, advertencias y cursores, no repitas con una raíz más amplia sin autorización.
5. Si faltan eventos por un límite del proveedor, desconexión o captura deshabilitada, anótalo como evidencia incompleta. Reiniciar el observador no recupera eventos que nunca llegaron.

Fuentes de implementación: `src-tauri/src/adapters/capabilities.rs`, los adaptadores bajo `src-tauri/src/`, `src-tauri/src/observer/` y `src-tauri/src/terminal/`. La prueba `docs_agree_with_the_table_on_every_harness` comprueba que las cinco filas anteriores coincidan con la tabla de código.
