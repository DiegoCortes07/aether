# Asistente de proyecto

Un asistente bajo demanda dentro de Agent Radar. Resume un proyecto elegido, explica qué han estado
haciendo sus agentes y responde preguntas sobre ese contexto. Primera versión: solo solicitudes manuales, sin
generación por evento.

## Modelo de seguridad

- **Sin herramientas por construcción.** Radar ejecuta `agy` con `--agent radar-summarizer`, un agente en Markdown que
  escribe en su propia carpeta (`%LOCALAPPDATA%\agent-radar\assistant\.agents\agents\radar-summarizer.md`,
  reescrito antes de cada ejecución) con `tools: []`, `excludeDefaultComponents: true`, `subagent: false` y
  `inheritMcp: false`. La restricción es de la CLI, no una frase del prompt. Verificado con datos
  sintéticos en agy 1.4.12: un «ejecuta un comando de shell / lee este archivo» inyectado no produjo ningún paso de herramienta ni archivo,
  y la solicitud al modelo bajó de unos 13k a unos 500 tokens de entrada (sin esquemas de herramientas).
- **Falla cerrado.** Una ejecución solo se acepta si el flujo confirma el agente restringido, no contiene ningún paso
  de herramienta real y termina con un resultado `SUCCESS` y una respuesta no vacía. El código de salida 0 no basta. La
  lista `tools` del evento init es el catálogo de la CLI y se ignora; un paso `step_type: "tool"` es lo que
  cuenta como una llamada real. El agente desconocido, la cuota, el inicio de sesión y las detenciones anticipadas se informan con mensajes
  breves y fijos; el texto del proveedor nunca se retransmite ni se registra. Si el agente restringido no se puede cargar, no se
  envía nada y no hay un respaldo sin restricciones.
- **CLI oficial, tu sesión.** No se lee, copia ni rota ninguna credencial. `GEMINI_API_KEY`,
  `GOOGLE_API_KEY` y `AGY_ADC_AUTH` se quitan del entorno del proceso hijo para que una clave perdida no pueda
  cambiar la facturación en silencio. Los argumentos son fijos; el prompt viaja por stdin como un único mensaje JSON, nunca
  por un shell. Esto no promete protección contra la suspensión de la cuenta: usar la CLI de esta manera es
  decisión tuya.
- **Solo lectura.** Radar nunca escribe en los proyectos observados. Solo lee los documentos de la lista permitida
  de abajo, y solo los que marques.

## Qué se comparte

Dos fuentes, ambas visibles en **Vista previa del contexto compartido** antes de enviar nada:

| Fuente | Contenido |
|---|---|
| Contexto del proyecto | Tu descripción breve y los documentos que marques: solo `README.md`, `package.json`, `Cargo.toml`, `pyproject.toml`, `go.mod`, archivos normales directamente en la carpeta del proyecto, hasta 6.000 caracteres cada uno. |
| Actividad reciente | Los últimos eventos que Radar guarda de ese proyecto (como máximo 150, se conservan los más recientes): hora, agente, final de la sesión, rol, tipo, nombre de la herramienta, modelo, estado, duración. Cada uno tiene una referencia (`e1`, `e2`...) ligada al id del evento original. |

- Elige el proyecto de forma explícita. Los proyectos salen del directorio de trabajo del evento (Claude y Pi). Los eventos de Antigravity
  y OpenCode no traen proyecto, así que no se pueden atribuir y se dejan fuera, no se adivinan. Los
  agentes anidados siguen el proyecto de quien los llamó; una sesión que informa dos proyectos se excluye.
- El texto de los mensajes, los comandos y los nombres de archivo están **desactivados por defecto**; «Incluir extractos breves» añade hasta 200
  caracteres de texto y 160 de detalle por evento. Las credenciales se enmascaran en todo: prefijos de clave
  conocidos, credenciales `Bearer`/`Basic`/`Authorization: token`, `key=value`, `key: value`, `key = value`,
  valores JSON `"password": "x"`, `--password x` / `-u user:pass`, userinfo de URL (`postgres://u:p@host`),
  `?access_token=`, JWT, claves privadas PEM y tokens largos tipo hash o de estilo AWS (lo que también oculta los ids de
  commit de 40 hex). El enmascarado se basa en patrones, así que la vista previa es la verdadera salvaguarda: léela.
- La solicitud lleva el hash del texto previsualizado; si llegan eventos entretanto, se rechaza (`stale`) y
  se previsualiza de nuevo, de modo que lo enviado es lo que viste. Las rutas de proyecto de red (UNC) nunca se sondean en busca de documentos.
- El permiso de compartir es independiente de la captura de texto local, que solo controla lo que Radar muestra en
  este equipo.
- Radar guarda 5.000 eventos en memoria, así que la vista previa indica que **no es el historial completo**.
- Las sesiones del propio motor del asistente de Radar (identificadas por la línea marcadora `[agent-radar-assistant-inference]` y/o por ejecutarse dentro de los directorios propios del asistente) se descartan en la captura en vivo, hooks, backfill, almacenes retenidos y constructor de filas/contexto en todos los motores locales (Claude Code, Codex, AGY y OpenCode), así que el motor de AETHER nunca aparece como agente independiente en el radar, World, `agent_tree`, `session_list` ni `agent_status`, y nunca se resume a sí mismo. Las sesiones reales del usuario en cualquier otra carpeta siguen mostrándose con normalidad.

## Respuestas

El modelo debe devolver un objeto JSON: `observed`, `interpretation`, `unavailable`. Radar lo valida:
se rechazan los campos desconocidos y lo que no sea JSON; cada referencia citada debe ser una que Radar emitió (las inventadas
se descartan y se cuentan); una afirmación «observada» que se queda sin ninguna referencia válida se muestra en la interpretación.
Una respuesta vacía es un error. La interfaz lo muestra todo como texto plano. Los resultados se guardan en caché por proyecto,
contexto, modelo, tipo y pregunta; cualquier evento nuevo cambia el contexto, y **Limpiar** o **Cancelar** descartan o
marcan las respuestas como desactualizadas. La respuesta a una selección anterior se descarta.

## El panel de la tarjeta y su historial

Dentro de una tarjeta, **Preguntar** abre un panel con aspecto de REPL (ver [Tarjetas de sesión](session-cards.md)). Cada
pregunta hecha a Antigravity queda como una entrada del historial de esa tarjeta: `▾ ?> pregunta   hora · modelo`, con las
líneas `● observado │ …`, `◐ interpretación │ …` y `○ no se sabe │ …` (el glifo acompaña siempre al color) y las
referencias como `[e1]` con su etiqueta al pasar el cursor. Un error, o una pregunta cancelada, también queda como entrada.

Qué se guarda y dónde: solo en este equipo, en el `localStorage` de la interfaz de Radar, bajo la clave `askHistory`
(un objeto JSON por tarjeta). Por entrada: id, tipo (`ask` o `say`), el texto de la pregunta o del mensaje, la hora y,
para una pregunta, la respuesta (líneas observadas, interpretadas y no sabidas con sus referencias, el modelo, el proveedor,
las referencias descartadas y las etiquetas de las referencias citadas) o el código de error. Hasta 30 entradas por tarjeta y
60 tarjetas; lo más antiguo se descarta primero. **No** se guarda la casilla de consentimiento, ninguna solicitud en curso ni el
contexto compartido: el consentimiento sigue siendo solo de memoria, y **nada se previsualiza ni se envía** hasta marcar la casilla,
igual que antes. Mostrar el historial nunca llama al proveedor. Si el almacenamiento falla (lleno o no disponible), el panel
sigue funcionando y el historial dura solo esa ejecución.

Cómo borrarlo: **Borrar historial** en el panel (pide confirmación y solo afecta a esa tarjeta) o eliminar la clave `askHistory`
del almacenamiento de la aplicación. **Limpiar** no lo borra: solo vacía la actividad en vivo.

El modo **Hablar** del mismo panel no usa el asistente: escribe en la terminal que Radar aloja para esa sesión, sin enviar
nada a Antigravity (ver [Tarjetas de sesión](session-cards.md)). Sus mensajes también quedan en el historial.

## Límites y ajustes

Una solicitud a la vez (`busy` en otro caso), cancelable. Valores por defecto: prompt de 64 KiB, salida de 1 MiB, 120 s.

| Variable | Significado |
|---|---|
| `AGENT_RADAR_ASSISTANT_MODEL` | Id del modelo de AGY; por defecto `gemini-4-hydrogen-medium` (el sondeo de modelos T22, calificado a ciegas, lo dio como el mejor y sin intentos de herramienta) (consulta `agy models`). Un modelo guardado con `/model` en AETHER tiene prioridad sobre esta variable. |
| `AGENT_RADAR_ASSISTANT_INPUT_KB`, `_OUTPUT_KB`, `_TIMEOUT_SECS` | Límites (4-512, 16-4096, 10-600). |
| `AGENT_RADAR_ASSISTANT_DIR` | Carpeta de trabajo de AGY propiedad de Radar. |

La carpeta de AGY debe ser de confianza para `agy` (cuenta una carpeta superior, como tu carpeta personal); si no, el agente
no se encuentra y el asistente se detiene con esa explicación. Cada ejecución crea una conversación en tu historial de AGY
y gasta un poco de la cuota de tu plan.

## Motor y modelo de AETHER (`/model`)

El motor (`auto`, `claude`, `openai`, `deepseek`, `agy`) y el respaldo se guardan en la fila `engine` de `jarvis_settings`, con un
registro de auditoría por cambio. Esa fila puede llevar además `models`, un objeto opcional y aditivo `{motor: modelo}` que
`/model` escribe en la terminal; una fila antigua sin `models` se carga igual, y un valor de `models` que no sirva solo pierde
esa entrada, nunca reinicia el motor ni el respaldo. En `aether-tui`, `/model default` borra el modelo guardado del motor activo (vuelve el predeterminado). En la terminal, `/model` sin argumento (igual que `m` y `/provider` sin argumento) abre un selector de dos pasos: primero los proveedores con su disponibilidad real y, al elegir uno, otra ventana con TODOS sus modelos; Enter en un modelo guarda proveedor y modelo juntos en un único cambio auditado (`Memory::set_engine_and_model`), y `auto` se guarda al instante porque no tiene modelos propios. Los modelos válidos salen de una tabla semilla (`assistant/models.rs`) combinada con lo que cada proveedor lista hoy (`assistant/discovery.rs`; ver [aether-providers.md](aether-providers.md)); abrir el selector nunca espera a una CLI ni a la red. La semilla: `deepseek-flash` (por defecto) y `deepseek-v4-pro` (verificado en la página de precios de DeepSeek; más caro que flash, y el gasto `≤ $…` de AETHER usa la tarifa pico de cada modelo); para AGY los 18 de `agy models` (`gemini-4-hydrogen-medium` por defecto, `gemini-4-hydrogen-low/high/xhigh`, `gemini-4-neon-*`, `gemini-4-carbon-*`, `gemini-pro-orchestrator-neon`, `claude-opus-5-5-*`, `claude-sonnet-5-5-*`); para Claude `claude-sonnet-5-5` (por defecto), `claude-opus-5-5`, `claude-fable-5-1` y `claude-haiku-5-5` (los alias antiguos `sonnet`, `opus` y `fable` ya no se listan, pero se siguen aceptando al leer una fila guardada y con `/model <nombre>`); para OpenAI `default` (sin `-m`: elige Codex) y los de `codex debug models` con visibilidad `list` (`gpt-6.1-sol`, `gpt-6-astra`, `gpt-6.1-terra`, `gpt-6-sol`, `gpt-6-luna`, `gpt-5.6-sol`, `gpt-5.6-terra`, `gpt-5.6-luna`); `o3` (sin verificar) se quitó y un `o3` guardado se descarta. Para refrescar la tabla: `agy models`, `codex debug models` y `claude --help`, y editar `assistant/models.rs` con sus pruebas. El modelo elegido se usa desde el siguiente turno; un turno en curso
conserva el suyo. Claude (CLI de Claude Code) y OpenAI (CLI de Codex) están habilitados como motores de AETHER y su modelo se elige igual que el de los demás. Cada turno corre en modo «solo respuesta» con tu propia sesión y se descarta si muestra cualquier uso de herramientas; las invocaciones exactas, la fuente de cada flag y el riesgo residual están en [aether-providers.md](aether-providers.md). `auto` nunca los elige.

## Respaldo con OpenCode (opcional)

Desactivado salvo que definas ambos `AGENT_RADAR_ASSISTANT_FALLBACK=opencode` y
`AGENT_RADAR_ASSISTANT_FALLBACK_MODEL=<provider>/<model>`. Radar nunca elige un modelo. Aun así, solo se
usa en una solicitud donde marques «Permitir el respaldo de OpenCode», solo tras un fallo del proveedor, y la
respuesta indica que respondió OpenCode y por qué. El agente se declara con la forma de OpenCode v2 (`agents`, y
entradas `permissions` `{action, resource, effect}` con `*`/`*`/`deny`), el `opencode.exe` nativo se
inicia directamente (el shim `.cmd` de npm pasaría por cmd.exe), y el prompt se envía por stdin.

Verificado aquí: la configuración v2 se lee y normaliza como se espera (`opencode debug config`), y se acepta un mensaje
por stdin. **No verificado**: la denegación de herramientas y una respuesta exitosa con un modelo real, porque el
único modelo gratuito se quedó sin cuota y uno de pago no estaba autorizado. Considera el respaldo como no probado
con un modelo real. Los servidores MCP globales de OpenCode del usuario siguen iniciándose; la regla de denegación cubre su uso.
Usar la misma cuenta de Gemini a través de OpenCode no ayuda cuando la cuota de esa cuenta está agotada.

## Comprobaciones

```
cargo test --lib --offline assistant
cargo test --lib --offline live_agy_assistant -- --ignored --nocapture   # real agy, synthetic data
node scripts/verify.mjs
```

## Aprendizajes clave

- `--json-schema` no se puede combinar con un agente sin herramientas (el modelo busca una herramienta `finish`
  inexistente), así que la forma del JSON se pide en el prompt y se valida de forma estricta.
- AGY ignora un agente personalizado sin `description`; el fallo es explícito (salida 1, «unknown agent»),
  nunca un cambio silencioso al agente por defecto.
- `opencode run` lee su mensaje de stdin cuando no se da ningún argumento y se cuelga si stdin se deja abierto.

## Qué ve AETHER de las sesiones (World)

World incluye un árbol de sesiones: cada sesión viva con su último prompt (enmascarado y acotado), la herramienta en curso, los subagentes que lanzó y su actividad reciente, con los subagentes anidados bajo quien los llamó. El detalle completo está en `aether-retained-sources.md` (“What World carries about sessions”). El interruptor «Investigar por su cuenta» solo controla la búsqueda local y las colas de terminal, no `session_read`/`session_list`.

Si preguntas qué hace un agente, qué hizo, por qué o cuánto le falta, un campo vacío en World no cierra la consulta. AETHER debe contrastar las fuentes disponibles de ese agente y citar la que respalda cada conclusión: por ejemplo, el informe de sesión para el motivo declarado y el diff de Git para el cambio observado. Si puede verificar el cambio pero no el motivo, responde con el cambio y «motivo: sin datos». No convierte una lista de tareas en una estimación de tiempo.

## Documentos: PDF, Word y hojas de cálculo

`read_file` entrega el texto extraído de PDF, `.docx` y hojas de cálculo (`.xlsx`, `.xls`, `.ods`…) con los mismos
controles, enmascarado y paginación que un archivo de texto; los escaneados, los cifrados y los dañados se rechazan con
un motivo claro. Formatos, límites y bibliotecas: [aether-documents.md](aether-documents.md).

## Proyectos: `project_card`, `scan_projects` y `list_projects` (T5 de aether-full-visibility)

Herramientas de solo lectura y a demanda; no hay indexador ni proceso periódico. Todas devuelven datos locales no confiables (`origin: local:project`).

| Herramienta | Qué acepta |
|---|---|
| `list_projects` | Sin argumentos. Raíces guardadas + proyectos vistos en sesiones + proyectos de la memoria. No toca el disco. |
| `project_card(path)` | Cualquier carpeta **dentro de una raíz de trabajo guardada** (aunque no tenga sesión activa) o un proyecto **ya visto** en sesiones o memoria. |
| `scan_projects(base)` | Solo una base **dentro de una raíz guardada**. Una ruta que solo fue «vista» se rechaza con la nota fija «scan_projects solo recorre dentro de las raíces de trabajo guardadas». |

- **Lista dorada estricta.** Se rechaza cualquier ruta en la que **algún componente** (sin distinguir mayúsculas) sea `.claude`, `.gemini`, `appdata`, `.codex`, `.gentle-shell`, `.ssh`, `.git`, `.config` u otro directorio de secretos, (coincidencia exacta del nombre del componente, sin subcadenas: `token-service` o `history-app` son proyectos normales). Se aplica a la ruta escrita, a la ruta canónica y a la raíz que la autoriza, no solo a lo que queda por debajo de la raíz. `..`, enlaces simbólicos y junctions se rechazan; la carpeta personal y la raíz de un disco siguen siendo demasiado amplias. `lookups::resolve` no cambia para `list_dir`/`read_file`/`search`.
- **Contenido de la ficha** (enmascarado y acotado; la ficha entera cabe en 6000 caracteres y se recorta por líneas, README primero): stack, dependencias (40), comandos, rama actual y ramas locales (15, la actual primero con `* `), últimos 5 commits con autor y fecha (`abc1234 2026-11-10 Ana · asunto`), cambios de `git status --porcelain` (20 del total), archivos recientes, y la arquitectura: entradas del primer nivel (30; carpetas primero; sin `node_modules`, `target`, secretos ni enlaces), miembros de workspace (Cargo `[workspace] members`, `workspaces` de package.json, `src-tauri`) y carpetas de código principales con sus hijos directos. No hay recorrido profundo.
- **Sin raíz guardada.** Si no hay ninguna raíz guardada, la raíz por defecto (`~/Documents/GitHub`, `roots()` en `assistant.rs`) cuenta como guardada.
- **Presupuesto.** Cinco procesos `git` por consulta fallida de caché (`rev-parse`, `symbolic-ref`, `log` único con `--name-only`, `status`, `branch`) dentro del límite de 2 s; si se agota la consulta responde `partial` («sin datos»). La caché (16 fichas) se invalida por ruta, HEAD y marcas de manifiestos, de la carpeta, de `.git/HEAD`, `.git/index`, `.git/packed-refs` y `.git/refs/heads`.

## Git del proyecto: `git_status` y `git` (odd/tasks/aether-self-sufficient.md S1-S2)

Para que AETHER vea el estado real de un repositorio sin pedírtelo. Las dos herramientas son de solo lectura: se permiten en modo plan, no dependen del interruptor «Investigar por su cuenta» y aceptan las mismas carpetas que `project_card` (bajo una raíz guardada o un proyecto ya visto en sesiones o memoria, con la misma lista de rutas prohibidas). Corren con el `Runner` de `workspace` (sin shell, 90 s por proceso, 64 KiB de salida, hooks y fsmonitor de git desactivados). La salida va enmascarada y llega al modelo como datos no confiables (`origin: local:git`).

| Herramienta | Qué devuelve |
|---|---|
| `git_status(folder, fetch?)` | Rama actual (o `detached`), upstream y `vsUpstream` {ahead, behind}, rama por defecto (`origin/HEAD`, si no `main`/`master`) y `vsDefault`, `unpushedCommits` (commits de ramas locales que no están en ningún remoto: total + 30), `workingTree` (limpio o no, total + 60 archivos de `git status --porcelain`), remotos (sin credenciales), `unmergedBranches` (ramas locales con commits que la rama por defecto no tiene, con su estado de subida; 30, y la distancia de las 12 más recientes) y `pullRequests` abiertas vía `gh` (`unavailable`, nunca «0», si `gh` falta, no hay sesión o no es GitHub). Con `fetch:true` hace antes `git fetch --all --prune --no-tags`; sin él, ahead/behind usa las refs remotas guardadas y la nota lo dice. Todo cabe en 45 s; si se corta o se cancela, `partial`. |
| `git(folder, args)` | Un comando git de solo lectura: `log`, `show`, `diff`, `status`, `shortlog`, `describe`, `blame` (solo con `-L`, `-w`, `-M`, `-C`, `-e`, `-s`, `--porcelain`…), `rev-list`, `rev-parse`, `merge-base`, `ls-files`, `ls-tree`, `cherry`, `show-ref`, `for-each-ref`, `name-rev`, `count-objects`, `branch`/`tag` solo para listar (patrones con `--list`, filtros como `--merged=<rama>`), `remote` (`-v`, `get-url`), `stash list` (sin más argumentos) y `worktree list`. No hay `grep` (para buscar texto está `search`), `cat-file` (lo cubre `show`) ni `reflog` (tiene `write`). Se rechaza cualquier opción que escriba, ejecute programas, verifique firmas o lea fuera del repositorio (`--output`, `--ext-diff`, `--textconv`, `--no-index`, `--contents`, `--exclude-from`, `--orderfile`/`-O`, `--show-signature`, `--dirty`, `--git-dir`, `--work-tree`…) **también abreviada** (git acepta cualquier prefijo inequívoco, como `--conte=`), los flags cortos agrupados se leen como los lee git (`-pO<archivo>` se rechaza; `-SOpen` es un pickaxe), y toda ruta absoluta o con `..`, también tras `rev:` o en el valor de una opción (`git diff <fuera> <archivo>` pasaría a `--no-index` sin pedirlo). `log`, `show` y `diff` llevan `--no-ext-diff --no-textconv`, `blame` `--no-textconv`, y todos `-c log.showSignature=false`; `log` y `rev-list` sin límite propio llevan `--max-count=200`. Una salida de más de 64 KiB se rechaza pidiendo acotar. |

### Publicar ramas: `publish_branches` (S3)

`publish_branches(folder, branches, pr?, base?, title?, body?)` sube a `origin` las ramas locales que se le nombran (máximo 10) y abre una PR por rama hacia `base` (la rama por defecto si no se dice) con `gh pr create`. Antes de preguntar comprueba todo: que `origin` sea de GitHub (la dirección se enseña y, si cambia antes del «sí», no se sube nada), que cada rama exista y tenga un nombre válido, cuántos commits suyos no están en ningún `origin/*`, si ya tiene una PR abierta, y escanea lo que saldría. Después hace **una sola pregunta**; el «sí» lo pone en marcha **en segundo plano** (ver abajo) y, cuando termina, AETHER dice en el chat el informe completo (rama por rama: subida, rechazada o dejada fuera, y la dirección de cada PR), sin otro turno del modelo. Queda en la auditoría como `aether_git_publish`.

- **Nunca fuerza.** Cada push es `git push --no-verify --no-follow-tags --recurse-submodules=no origin <commit fijado>:refs/heads/<rama>`, del commit que se enseñó, y después configura el upstream si la rama sigue ahí. Una rama cuya copia en `origin` tiene commits que ella no tiene se deja fuera, explicando que hay que traerlos (`git pull --rebase`); si el remoto la rechaza, se dice lo mismo. Los hooks de git no se ejecutan (el `Runner` los fija a `NUL`), y la pregunta lo dice.
- **Directo a la rama por defecto o a la base:** subir la rama por defecto del repositorio (diga lo que diga `base`) o la propia base pide la frase exacta `AUTORIZO PELIGRO`, no un «sí», y no abre PR (los nombres se comparan sin distinguir mayúsculas, como Windows). Todo lo demás pide un «sí». Si `origin` sube a varias direcciones a la vez (`pushurl` múltiple), no se sube nada.
- **Escaneo de lo que sale** (`push_safety::inspect_outgoing`, cuatro procesos git, cerrado ante fallos): se compara con las ramas que `origin` tiene de verdad (`git ls-remote --heads`, no las refs `origin/*` locales, que pueden estar viejas o ser de otro remoto), al preparar la pregunta y **otra vez justo antes de subir**; un remoto vacío o desconocido significa revisar todo el historial. Como mucho 256 commits; ninguno añade o cambia una ruta sensible (`.env`, claves, archivos de credenciales); ninguna línea añadida o quitada (`git log -G`) ni ningún mensaje de commit (`--grep`) lleva un formato de credencial conocido (los prefijos de token que enmascara `redact`, como `ghp_`, `sk-`, `AKIA`, más `npm_`, `GOCSPX-`, `glsa_`; cabeceras PEM y PGP de clave privada; URLs con contraseña, no plantillas como `{}` o `$VAR`). A diferencia del primer push, no pasa `redact` por los blobs enteros: su heurística de «parece un hash» y `token: valor` marcaría casi cualquier código. Por eso no es una auditoría completa (una clave secreta de AWS suelta o un `PASSWORD="…"` no se detectan), y la pregunta lo dice.
- **Carpetas:** las mismas que `git_status` (raíz guardada o proyecto ya visto), comprobadas otra vez al ejecutar. Nunca commitea lo que está sin commitear.
- **Sin `gh`** (o sin sesión) no se pueden abrir PRs: la herramienta lo dice y sugiere `pr:false`, que solo sube.

### Operaciones largas en segundo plano (chat-libre-segundo-plano S1)

Una operación confirmada que puede tardar minutos no ocupa el chat: hoy son `worktrees_integrate_apply` (`aether_worktrees_integrate`, cuya verificación completa puede durar casi una hora) y `publish_branches` (`aether_git_publish`). Las comprobaciones y la fila de auditoría (`pending`) se hacen al recibir el «sí», igual que antes; después la operación corre en un hilo propio y la respuesta al «sí» llega al momento: «Empecé … en segundo plano. … mientras, puedes seguir hablándome y preguntarme lo que quieras. Te aviso aquí cuando termine.»

- **El chat queda libre:** la actividad fijada muestra el destino, las ramas en preparación y el paso actual. Con el chat vacío, **←** abre el detalle; al escribir, mueve el cursor. La sección `## Background operations (running now)` permite responder «¿cómo va?», incluso mientras espera turno de compilación. En un [merge de varias ramas](aether-worktrees.md#verificación-conjunta-en-el-chat), el nivel solicitado se ejecuta una vez sobre el conjunto antes de avanzar la base.
- **Al terminar** AETHER dice en el chat «Terminó … (en segundo plano). Hecho. …» o «… No pude hacerlo: …» con el mismo informe que antes, lo guarda en la conversación en la que se pidió y la fila de auditoría pasa a `ok` o `failed`.
- **Una por destino:** mientras una corre sobre un repositorio, otra sobre el mismo se rechaza («ya hay una operación en segundo plano sobre …; espera a que termine») sin escribir fila de auditoría.
- **No se interrumpe a mitad:** «parar todo» no la detiene; git y la verificación terminan solos. Cerrar la aplicación mientras corre la corta como antes cortaba el turno.

## Memoria + estado del proyecto, de extremo a extremo (T7 de aether-full-visibility)

En un mismo turno AETHER puede llamar `memory_search`/`memory_context` (recuerdos de Engram, `origin:"engram:memory"`, `kind:"memory"`, solo lectura) y `project_card` (estado actual, `origin:"local:project"`). Ambos resultados llegan juntos al siguiente paso del modelo: el recuerdo lleva su propia nota («recuerdos de Engram, no hechos observados… una contradicción se informa al usuario») y la tarjeta es evidencia observada. Si se contradicen, el contrato (RULES) pide informar ambas fuentes sin elegir ganador por antigüedad; el comportamiento del modelo no es comprobable de forma determinista, solo que el texto de la regla viaja en el prompt. Si Engram no responde, el turno sigue con la tarjeta y un resultado de memoria `unavailable`; con `AETHER_OFFLINE=1` no se abre ningún socket.

Pruebas deterministas: `cargo test --lib aether::tests::e2e_memory_tests` (cliente falso, repositorio git temporal). Comprobación en vivo, solo GET contra `engram serve` en `127.0.0.1:7437`:

```
cd src-tauri
cargo test --lib engram::tests::live -- --ignored
cargo test --lib e2e_memory_tests -- --ignored
```
