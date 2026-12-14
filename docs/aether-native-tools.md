# Herramientas nativas de AETHER por MCP

Un turno del chat que responde Claude Code (CLI), Codex (CLI), AGY (`agy acp`), la API de Anthropic, la API de OpenAI o DeepSeek usa de forma predeterminada y exclusiva llamadas nativas a un servidor MCP que corre dentro de AETHER (en lugar del sobre JSON). Si `auto` se resuelve a uno de esos motores, el turno también usa el transporte nativo. No existe interruptor `/native`: el ajuste guardado de versiones previas se ignora al arrancar sin fallar.

## Qué cambia: el transporte

- Antes (sobre JSON): el modelo escribe `{"say": ..., "calls": [...]}`, AETHER ejecuta las llamadas y vuelve a preguntar, paso a paso.
- Ahora (nativo): `aether-tui --mcp-bridge` retransmite entre el CLI y el motor por el IPC autenticado que ya existe; el modelo llama a las herramientas él mismo y responde en prosa. Cada turno usa su propio puente y su propio token, que se liberan al terminar.
- El primer mensaje lleva lo mismo que el sobre: historial, mundo y las lecturas que el prefetch ya hizo; sus fuentes salen en el pie «Fuentes consultadas» de la respuesta.
- `offer_options` y `propose_tasks` son dos herramientas sin efectos (las opciones y los pasos que el usuario ve).
- Los límites del bucle de pasos pasan a ser el número de turnos del modelo (el motor los cuenta) y un tiempo máximo de 180 s por turno.

## Guardas del turno nativo

El bucle del sobre no repite lo que ya hizo en el turno, y el anfitrión nativo tampoco, con los mismos ayudantes (`read_progress`, `failed_git`, `missing_sessions`): una página de `session_read` o un rango de `read_file` ya leídos, un `git` que ya falló en esa carpeta y una sesión que ningún almacén tiene **no se ejecutan** (sin fila de auditoría ni `ToolStart`); el modelo recibe un texto corto («not run: ...», sin error) con las palabras del sobre. Si 3 llamadas seguidas se saltan, el texto añade «no new evidence came back: answer now with what you have», como la síntesis del sobre. Las guardas van después de la parada del usuario y de las herramientas sin efectos, y antes de `dispatch_call`, que sigue siendo la única compuerta: una llamada que actúa nunca se salta. Rige para todos los motores nativos; una llamada saltada es una lectura (no un efecto) y solo puede seguir a una llamada ya ejecutada, así que la regla de no repetir el turno en el sobre no cambia.

Las reglas del turno nativo (`native_tools::turn_rules`, texto fijo) añaden dos líneas: cuando el usuario pide investigar un tema público en la web, la primera y única llamada es `web_research_intent` (Radar pregunta al usuario y arma la búsqueda con sus propias palabras); y en modo plan nunca se dice que un cambio puede ejecutarse sin confirmación: se describe el plan y cada paso que actúa pregunta al usuario.

Una regla de las dos rutas (el sobre y el turno nativo, que mantiene la prosa de `RULES`) ancla lo que se dice de un agente en vivo (T25, S11): antes de afirmar que un agente no trabaja, que terminó o que no corrió pruebas, el modelo mira su sesión (`agent_status`, `session_list` con `folder` o el índice de `session_read`), porque git nunca prueba que un agente esté ausente ni qué pruebas corrió; y un `git log` limitado no es un total (`git_tools` añade `--max-count=200` a `log` y `rev-list` sin límite propio, salvo en `rev-list --count`, que imprime una sola línea y no lleva tope): los commits se cuentan con `git rev-list --count HEAD`.

Lo que el modelo recibe de tu pregunta y de tus turnos anteriores pasa por el filtro de secretos de siempre, con una excepción exacta: un identificador que es, completo, el id de una sesión que AETHER conoce (la lista de Pi, Claude, Codex, Agy u OpenCode, o una sesión viva; también en la forma `pi:<id>`) llega sin tapar, para que el modelo la lea con `session_read` en vez de buscarla con `session_list`. Solo cuenta el id entero (sin distinguir mayúsculas), nunca un prefijo, un sufijo ni algo que solo tenga forma de UUID; un agente oculto, un formato de credencial conocido y cualquier otro texto (resultados de herramientas, mundo, respuestas del asistente, auditoría, registros) se tapan igual que antes. Rige para el sobre y para el turno nativo, y la lista de ids se arma como mucho una vez por cada paso de razonamiento del turno (se reutiliza entre sus mensajes) y solo si el texto tiene un candidato: una caminata por fuente, las fuentes en paralelo y un tope de 2 s en total (si una no responde a tiempo o detienes el turno, sus ids siguen tapados).

## Buscar sesiones sin recorrer la lista

`session_list` acepta, en todas las fuentes, tres filtros opcionales que se aplican antes de paginar (una página filtrada trae hasta `limit` coincidencias y no sale vacía mientras queden más): `query` (de una a ocho palabras, 200 caracteres como máximo; todas deben aparecer, sin distinguir mayúsculas, en el id, la etiqueta o nombre y la carpeta de la sesión), `folder` (una ruta: la propia carpeta o lo que hay dentro; o el nombre de un proyecto) y `sinceHoursAgo` (actualizada en las últimas N horas, de 0 a 720). Un tipo o un tamaño incorrecto se rechaza con una frase fija, y una clave desconocida sigue rechazándose en las fuentes nativas. Sin filtros el resultado es el de siempre. El cursor de una lista filtrada solo continúa esa misma lista.

| Fuente | Qué puede buscar |
|---|---|
| Pi | `query` en id, etiqueta y cwd; `folder` contra el cwd (ruta o nombre de proyecto) |
| Claude | `query` en id, subagente y nombre de la carpeta de proyecto; `folder` contra esa carpeta, que Claude escribe con todo lo que no es letra o dígito convertido en `-` (`C--Users-diego-Aether`), así que una ruta también alcanza a las hermanas que empiezan igual seguidas de `-` |
| Codex, Agy | `query` solo en el id: su índice no guarda carpeta, y un `folder` no encuentra nada y lo avisa en `warnings` |
| OpenCode | `query` en id, título y cwd; `folder` contra el cwd. El proveedor no filtra: se leen hasta 8 páginas suyas hasta hallar una coincidencia; si se agotan sin ninguna, la respuesta conserva `next` y trae el aviso «scanned 8 provider pages without a match; continue with next or narrow the filter» (nunca un vacío sin más) |

Cuando una lectura falla porque ninguna fuente tiene el id, el aviso (el del sobre y el nativo, `missing_sessions::not_run`) apunta a este buscador en vez de a «lista todo». Las descripciones de `session_list` (su línea de catálogo, con un ejemplo de los tres filtros) y `session_read` (la viñeta `- session_read:` de las reglas), que recogen el prompt del sobre, el system prompt nativo y `tools/list`, dicen que, si la pregunta trae un id, se lee directo con `view:"index"` o `query`, sin paginar desde el principio.

## Freno de lectura por sesión y aviso de llamadas restantes

Un turno lee como mucho 3 páginas sueltas de una misma sesión y 8 lecturas dirigidas (`page_brake.rs`; la clave es el id sin prefijo en minúsculas y el actor, sin la fuente —los ids son UUID—, así que `agy:ID`, `ID`, `pi` y `gentle-shell` suman en la misma cuenta y un subagente de Claude con el mismo id cuenta aparte). Cuenta toda `session_read` que devolvió una página y que no es `"view":"index"` ni lleva `query`. Sueltas: `cursor`, `tail`, texto sin `at` (tope 3). Dirigidas: `"view":"text"` con `at`, o `file` (tope 8: una auditoría abre las entradas que señala el índice). Cada clase tiene su contador. Pasado el tope la llamada no se ejecuta y el resultado es el texto fijo `session_read -> not run: the page limit of session <id> was reached this turn (3 loose pages or 8 entries read with "at"); use "view":"index" with "kinds", or "query", or answer with what you have.` (texto, no error). El índice y la búsqueda no cuentan: son el camino recomendado. Una página idéntica a una ya leída sigue siendo el salto de siempre y no cuenta. En el sobre, el primer paso que solo trae saltos del freno aún admite llamadas (para que use el índice; un paso que sí ejecuta algo devuelve ese margen) y el siguiente paso solo de saltos cierra los pasos de herramientas; en el nativo cuenta para la línea «answer now» como los demás saltos. Una llamada que actúa nunca se salta. La frase vive en el texto del salto, no en `RULES`.

Cuando al turno le quedan 3 llamadas o menos, el resultado de cada paso termina con `[AETHER: N calls left this turn: answer with what you have unless one more read is essential.]` (en el sobre cuenta los pasos que aún admiten llamadas, `MAX_STEPS` − 1 − el paso actual, porque el último solo responde: avisa con 3, 2 y 1 y nunca en el último paso ni cuando el turno ya va a cerrar; en el nativo, con 0, «no calls left»). Antes no se añade nada. En el nativo solo se avisa donde el anfitrión conoce el presupuesto real en la misma unidad que cuenta: Codex (CLI), 60 llamadas (`NATIVE_MAX_TURNS` x `CALLS_PER_TURN`). Claude Code (CLI) y las APIs limitan turnos del modelo, y un turno puede traer varias llamadas: el anfitrión no los ve, así que no avisa (un contador de llamadas anunciaría un final que aún no está cerca). El freno por sesión sí vale para todos los motores.

La fila viva del TUI y la traza de la evaluación (`toolStart.summary`) dicen cómo leyó `session_read`/`session_list`, sin contenido: `claude #a1b2c3 index kinds=user`, `claude #a1b2c3 at=12 pageChars=4000`, `pi #a1b2c3 query`, `claude skip=40 limit=20 query folder sinceHoursAgo=48`. `#a1b2c3` son 6 hex del hash del id (nunca el id) y los filtros van por nombre, nunca por valor. Los demás tools no cambian. El motor cuenta además cuántas llamadas saltó por motivo (freno, sesión inexistente, ya leída, git fallido; `Aether::take_skips`) para la evaluación; no cambia ningún prompt, resultado ni evento.

## Qué NO cambia

- **Toda herramienta pasa por la misma compuerta** (`dispatch_call`): modo plan, política, mediación, confirmaciones y registro de auditoría. Nada de esto viaja por MCP ni se decide en el modelo.
- **Las confirmaciones y `AUTORIZO PELIGRO` las escribes tú en el chat.** Una llamada que actúa sigue creando la tarjeta de confirmación y termina el turno; tu «sí», o la frase exacta de un peligro máximo, lo maneja la ruta de confirmación de siempre. El modelo nunca puede aportarlos.
- **Modo plan**: la lista de herramientas se arma por turno y, en modo plan, solo trae las de lectura; si el modo cambia durante el turno, la lista se actualiza en la siguiente llamada. Y `dispatch_call` sigue rechazando todo lo demás.
- **Auditoría**: `action_audit_log` no cambia de lugar. Cada fila lleva la columna `transport` (`envelope` o `mcp`): las acciones hechas por una llamada nativa (y su confirmación posterior) dicen `mcp`; lo que haces con comandos, `envelope`. Cada turno nativo deja además una fila `mcp_bridge_session` (motor, modelo, huella del token; nunca el token).
- **Uso y presupuestos**: un turno nativo cuenta donde cuentan las llamadas del sobre de ese mismo motor, una sola vez. Claude Code y Codex (CLI): el turno completo entra una sola vez en el registro de uso en memoria que leen `/cost` y `/usage`, con la misma entrada (proveedor y modelo configurado) que una llamada del sobre y la suma de lo que reportó la ejecución. Un turno que ya llamó una herramienta y no responde (termina en una pregunta de confirmación, agota el tiempo o el límite de turnos, o falla) cuenta una sola vez con tokens desconocidos y su tiempo, como el paso del sobre que preguntó; detener el turno no cuenta nada, como en el sobre; no escribe fila en el ledger ni gasto por día, igual que el sobre con esos motores. Anthropic API y OpenAI API: cada petición respondida va al registro de uso en memoria, al gasto por día (`api_spend`) y a una fila del ledger, igual que una llamada del sobre; el turno no añade otra fila. DeepSeek: cada petición va a su registro de gasto y al registro de uso en memoria, como las llamadas del sobre (que tampoco dejan fila en el ledger).

## Motores y cómo corre cada uno

El motor se elige explícitamente en `/provider`. El modelo y el esfuerzo son los mismos que el sobre usaría para ese motor.

| Motor | Cómo llama a las herramientas |
| --- | --- |
| `claude` (Claude Code, CLI) | `claude -p` en modo `stream-json` con `--mcp-config` (el puente), `--strict-mcp-config`, `--allowedTools mcp__aether`, `--restricted` y `--tools ""`: el CLI lanza `aether-tui --mcp-bridge`. Sin `--safe-mode` (desactivaría MCP) y sin `--max-turns` (no existe en 2.1.337: el motor cuenta los turnos). |
| `openai` (Codex, CLI) | `codex exec` con el mismo aislamiento del sobre (sandbox de solo lectura, sin config de usuario, funciones de herramientas apagadas) más UN servidor MCP, `aether`, registrado con `-c mcp_servers.aether.*` (comando, argumentos, tiempos) y `default_tools_approval_mode=approve` **solo para ese servidor**. |
| `anthropic-api`, `openai-api` | AETHER es el cliente MCP: el ejecutor conecta al mismo puente (mismo IPC autenticado, mismo token de turno), lista las herramientas, las convierte al formato de la API (`tool_use` o `tool_calls`) y repite petición → llamadas → resultados hasta una respuesta sin llamadas. |
| `deepseek` | Igual que las APIs, por `/chat/completions` con `tools`; usa su registro de gasto y sus reglas de modelo y esfuerzo. Solo con una base permitida. |
| `agy` (Antigravity, CLI ACP) | `agy acp --agent radar-native --include-default-customizations=false --gemini-dir <dir temporal>` con un `config/mcp_config.json` por turno que expone únicamente el servidor `aether` (`aether-tui --mcp-bridge`), sin herramientas integradas ni MCPs del usuario; `session/request_permission` y `session/update` aplican una lista blanca de fallo cerrado solo para `call_mcp_tool` sobre `aether` (detalle en [perf/agy-native-spike.md](perf/agy-native-spike.md)). |
| `auto` | Resuelve al motor efectivo (`deepseek`, `claude`, `openai` o `agy`) y usa siempre el transporte nativo de ese motor. |

**Por qué `approve` en Codex es seguro.** En `codex exec` no hay nadie a quien preguntar: sin aprobación, Codex rechazaría cada llamada MCP. La aprobación se limita al servidor `aether`, cuyo único contenido son las herramientas de AETHER, y ellas pasan por `dispatch_call` (modo plan, política, mediación y confirmaciones del usuario en el chat). El sandbox no se amplía, las funciones de shell y navegador siguen apagadas, y el flujo se lee denegando por defecto: una llamada a cualquier otro servidor o un evento desconocido detiene el CLI.

**Un anfitrión que nunca recibió `tools/list` falla explícitamente.** Todo cliente MCP lista las herramientas al arrancar. Si el turno termina sin que el puente haya recibido esa petición (por ejemplo, una CLI sin soporte MCP, un puente que no arrancó o un token inválido), el turno falla con un error claro y accionable en vez de volver en silencio al sobre JSON.

Claude Code distingue los fallos de transporte reconocibles (por ejemplo, `ECONNRESET` o `socket hang up`) de los errores de autenticación y cuota. Si falla una sesión guardada antes de mostrar texto o llamar herramientas, AETHER prueba una sola vez con un puente nuevo, sin reanudar esa sesión y reconstruyendo el prompt con el historial local. Si ya hubo texto, una herramienta, una pregunta o una detención, no se repite el turno. El diagnóstico final de conexión indica el motor y un siguiente paso; el texto privado del CLI no se muestra ni se confunde con un fallo de configuración del puente.

## Cuando la CLI no recibe las herramientas

Claude Code, Codex y AGY lanzan el propio ejecutable de AETHER como puente (`aether-tui --mcp-bridge`). Los motores por API no lo necesitan: hablan con el puente desde el mismo proceso. Por eso un fallo del ejecutable deja sin respuesta a las CLI y no a las API.

- **Si la compilación desaparece del disco.** En Windows, AETHER sigue abierto aunque alguien borre `target`, pero ninguna CLI puede volver a lanzar ese archivo. Al arrancar se guarda una copia por compilación en la carpeta de datos (`bin/agent-radar-observer-<hash>`, la misma del observador) y el turno la usa solo si el ejecutable en marcha ya no está. Sin copia, el turno lo dice con la ruta antes de lanzar la CLI.
- **Qué dice el error.** Claude Code solo informa un estado del servidor (`failed`, `pending`…), nunca el motivo. El mensaje une ese estado con lo que AETHER sabe de su lado:

| Lo que vio AETHER | Lo que significa |
| --- | --- |
| El ejecutable ya no está en «ruta» | La compilación se borró o se movió: recompila y reinicia |
| El proceso del puente no llegó a conectar | No arrancó o terminó antes |
| Llegó pero no completó la autenticación | El token o el protocolo no coinciden |
| El puente sí conectó | El fallo vino después, en la CLI |

Todo fallo del motor que deja el turno sin respuesta se guarda en `aether_engine_failures`: fecha, chat, pregunta, motor, modelo, código y el motivo que se mostró, sin credenciales. No guarda el prompt ni la salida del proveedor. Se conservan los 200 últimos; borrar un chat borra los suyos.

## Leer el propio chat: `chat_history`

Herramienta de solo lectura, también en modo plan. Lee el chat en el que corre el turno y los últimos fallos del motor. No acepta el nombre de otro chat.

| Argumento | Qué devuelve |
| --- | --- |
| ninguno | Los 30 turnos más recientes (600 caracteres de cada uno; `cut` avisa del recorte) y `engineFailures`, los 10 últimos fallos de todos los chats, con `turn` (la pregunta que quedó sin respuesta) y `thisChat` |
| `before` | La página anterior; se pasa el `nextBefore` recibido hasta que sea `null` |
| `id` | Un turno entero; si no cabe, `nextOffset` da el `offset` de la parte siguiente |

Los mensajes con motores por API solo están en memoria: `notSaved` dice cuántos hay y no muestra su texto. `conversation_recall` sigue siendo la vía para un intervalo que el usuario pide de forma explícita.

## Límites

- Todos los motores de la tabla de arriba (`claude`, `openai`, `agy`, `anthropic-api`, `openai-api` y `deepseek`) usan herramientas nativas siempre, tanto si se eligen explícitamente en `/provider` como cuando `auto` se resuelve a ellos. Las filas compatibles con OpenAI (`local`, `openrouter`, `groq`, `kimi`, `zai` y `gemini`) usan el mismo transporte nativo de API a través de `CompatProvider`/`ApiNativeRunner`; solo se usan si se eligen, nunca desde `auto`.
- **Sin caída oculta al sobre.** Siguen usando el sobre por diseño los turnos de continuación, la continuación de una verificación fallida, una petición explícita de investigar en la web (su tarjeta de confirmación la abre el bucle del sobre) y las preguntas que el prefetch ya responde en una sola llamada. En cambio, si un turno nativo falla (CLI sin MCP, puente que no arranca, token inválido o error del proveedor antes de llamar a herramientas), **no vuelve al sobre JSON por su cuenta**: devuelve un error claro y accionable. Si ya hubo una llamada, no se repite nada y el error se dice en palabras. Detener el turno, el tiempo agotado y el límite de turnos tampoco pasan al sobre.
- Una petición de investigar en la web redactada con soltura («¿Puedes averiguar qué cambió en Node.js?») conserva su tarjeta: en el primer paso, sin prefetch y fuera del modo plan, el modelo ve la herramienta `web_research_intent` (sin argumentos). Solo vale como la primera llamada del turno; la pregunta se arma con el texto que escribió el usuario (el modelo no aporta consulta) y el turno termina en ella, sin cola pendiente. `web_search` sigue rechazada.
- **Una pregunta sobre un agente que nombra un worktree o proyecto** (prefetch, `aether/prefetch.rs`, T20): si ninguna carpeta se resolvió con las palabras del usuario (el foco que el hilo conserva no cuenta: solo lo que el usuario o un actor fijaron) y la pregunta nombra una carpeta que existe, nunca se siembran las sesiones más recientes de *otro* proyecto. Nombrar vale por ruta absoluta (una carpeta git, o dentro de un proyecto reconocido) o por el nombre completo de la carpeta, escrito con guion o guion bajo (`arreglar-la-cadena-de-proveedores-y-el`) o justo después de «worktree», «proyecto», «carpeta», «repo»; una palabra suelta que casualmente es el nombre de una carpeta no cuenta. Los nombres salen de lo que ya hay a mano: los proyectos reconocidos, las carpetas hermanas de esos (donde `git worktree add` deja los worktrees) las carpetas de los eventos observados y, en la primera pregunta (sin proyectos reconocidos todavía), las raíces de trabajo, sus carpetas directas y los worktrees enlazados de esos repositorios (`.git/worktrees/*/gitdir`), todo acotado y sin escanear. Con dos carpetas nombradas a la vez (`multiple_matches`) se siembra cada una (máximo 2). Si una sesión viva tiene su cwd dentro de esa carpeta se siembra esa (índice, final del texto y árbol); si no, se siembra un `session_list` acotado (5) con `{"folder":"<ruta de la carpeta>"}` (la ruta resuelta si el nombre existe, para que el filtro compare por ruta y no por un nombre suelto) para Gentle Shell y Claude (solo el arnés nombrado, si lo hay), la pregunta no se responde con las semillas y el turno conserva sus herramientas (nativo o sobre) para leer la sesión. Una pregunta que no nombra ninguna carpeta conserva exactamente las semillas de siempre.
- El CLI instalado (`claude` 2.1.x) **no tiene `--max-turns`**: el motor cuenta los turnos del modelo en la salida y detiene el CLI al pasar el límite.
- No hay avisos de progreso, recordatorios ni reintentos de formato del bucle del sobre: el turno lo acotan el límite de turnos y el tiempo máximo.
- La tarjeta en memoria de `/usage` (por proveedor) cuenta los turnos nativos de todos los motores nativos, en el mismo almacén que sus llamadas del sobre; el ledger solo recibe lo que el sobre también le deja (las APIs de Anthropic y OpenAI).

## Envelope: llamadas tras marcas nativas filtradas (T22)

En el camino del sobre (motores sin runner nativo listo y turnos que mantienen el sobre por diseño), una respuesta que imprimió marcas de llamada
nativa (`<invoke name=…>` con sus `<parameter>`, DSML, `<tool_call>`) **y** trae un sobre JSON válido con `calls` se ejecuta con
esas llamadas: se ignoran las marcas, `say`, `options` y `tasks` se descartan y las llamadas pasan por la puerta de siempre
(`dispatch_call`, confirmaciones, modo plan). Se aplica a la primera respuesta y al reintento del recordatorio (misma puerta,
sin gastar otra llamada al modelo), no en el último paso (que no admite llamadas). Un sobre con solo `say` junto a marcas se
rechaza como antes (podría describir resultados que nunca se ejecutaron), igual que las marcas solas y el `<invoke name="x">`
suelto.
