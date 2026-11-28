# AETHER — Copiloto de proyectos y agentes

**Estado:** implementado en `feat/aether-copilot`. **Ámbito:** motor compartido de Aether (Rust/Tauri, Windows) y sus interfaces existentes. **Orden:** U1 → U7, una unidad revisable por vez. Este documento no autoriza cambios de producto ni acciones externas; las rutas de cada unidad son candidatas, no permisos de edición.

Empieza con una pregunta real sobre código en **un proyecto y un worktree reconocidos**. Entrega una respuesta que diga qué leyó Aether y qué quedó sin verificar. Después incorpora la actividad de un agente del mismo worktree, sus explicaciones registradas y una evaluación propia. No empieces por un indexador, un proveedor nuevo ni un rediseño de la interfaz.

## 1. Objetivo y arranque

Objetivo del usuario, textual:

> Convertir a aether en un agente que pueda ser mi copiloto, preguntarle sobre cualquier proyecto, sobre cualquier informacion de ese proyecto (como se hizo tal cosa) y que me lo pueda responder. Sobre todo, que funcione mejor con los agentes, quiero poder decirle a un agente (por que esta haciendo la decision de arquitectura x, o la funcionalidad y, como funcionan, es lo mejor para el proyecto) y que aether sepa todo lo que le pregunto, sin trabarse, tenga contexto del proyecto que esta ejecutando el agente, me conteste con (esto razono el agente), por este motivo, y tambien me de su propia opinion (opinion del motor de aether), que le parece.

**Resultado esperado:** poder preguntar «¿Cómo funciona Y en este proyecto?», seguir con «¿Por qué el agente eligió X?» y recibir una respuesta que mantenga el proyecto correcto, atribuya solo explicaciones explícitas y formule su propio juicio con evidencia. «Cualquier proyecto» significa cualquier proyecto **reconocido y autorizado** para el que haya fuentes accesibles. Si faltan datos, Aether responde hasta donde puede, explica la limitación y propone el siguiente paso; no promete saberlo todo ni eliminar todas las esperas.

1. Lee este documento completo. Antes de editar, ubica y lee los `AGENTS.md` aplicables, incluido el de la raíz si existe, y cualquier especificación vigente que esas instrucciones señalen. Ejecuta `git status --short`, identifica raíz, rama y worktree, y revisa los diffs pertinentes (incluido el índice si hay cambios staged). Conserva cambios previos y no confundas el checkout de tu tarea con el worktree que consultará Aether.
2. Traza la ruta real de U1: `Assistant::complete` → entrada compartida de Aether → catálogo y despacho → resultado de herramienta → contexto → respuesta. Inspecciona el código y los fixtures vigentes, no solo los documentos. Confirma la superficie de edición y el comando autorizado antes de escribir. Si un cambio ajeno se solapa o falta una decisión de alcance, detente y presenta las rutas concretas para aprobación.
3. Implementa **solo U1** al recibir este plan, si hay autorización separada. Añade primero pruebas reproducibles que fallen por la regla nueva, luego el mínimo código para que pasen y una regresión por conducta existente tocada. Registra comandos, resultados y diferencias con la línea base. No pases de unidad sin la revisión acordada.

## 2. Línea base: qué reutilizar y qué falta

Auditoría estática puntual, no prueba de ejecución. Revalida los dispatchers, catálogos, límites, esquemas y fixtures antes de cada unidad. Si el código difiere, documenta la discrepancia; no aumentes el alcance para forzarlo a coincidir con este plan.

| Superficie existente | Qué aporta | Qué falta para el copiloto |
|---|---|---|
| `project_card`, `git_status`, `list_dir`, `search`, `read_file` | Metadatos, estado Git y lectura local acotada. Un diff muestra cambios, no autoría del agente. | Elegir un worktree inequívoco; recuperar y citar pasajes útiles, no solo prefijos; distinguir estado actual de historia. |
| `terminal_agents`, `agent_tree`, `mission_status` | Referencias de terminal y, cuando están disponibles, `workingDirectory`, sesión y misión; relación entre actores y estado observado. | Verificar que el actor consultado opera donde corresponde. Misma rama, nombre o repositorio no implica mismo worktree. |
| `session_read`, `source_coverage` | Páginas de texto retenido; línea de tiempo, índice y búsqueda para Claude, Codex y Pi/Gentle Shell. Antigravity y OpenCode admiten sus páginas de texto pero no esos selectores de timeline. | Recuperar explicaciones explícitas del actor correcto y distinguir fuente no soportada, página no leída y explicación no encontrada. No hay acceso universal a consolas en vivo. |
| `memory_projects`, `memory_context`, `memory_search`, `memory_observation` | Descubrimiento por clave de proyecto, contexto y observaciones identificables. | Comparar fechas y corroborar con el código actual. La clave Engram no es una ruta ni prueba de identidad del worktree. |
| `verification_status` | Consulta de recibos locales persistidos por sesión/proyecto; el recibo aporta un veredicto bajo el alcance que pueda demostrar. | Comprobar correspondencia con la revisión o estado consultado. No se presupone otra herramienta pública `verification_read`. |
| `message_agent`, `run_command` | Control y ejecución existentes, sujetos a sus políticas; `run_command` tiene restricciones de comandos, autonomía y confirmación. | Consultar no debe accionar. Un pedido autorizado posterior debe respetar los controles del producto, no saltarlos. |
| `aether/response.rs`, `aether/context.rs` y foco conversacional | El pie de fuentes parte de llamadas reales; registra cobertura. Leer una sesión puede fijar el foco de sesión del hilo. | Separar cobertura de obtención y de lo que llegó al modelo; mantener también la identidad proyecto/worktree sin heredar un selector equivocado. |

**Límites a auditar, no metas de producto.** `src-tauri/src/aether.rs::local_lookup` construye `RawLookup` con `folder` → `project`, `path` y `pattern`, llama directamente a `assistant::lookups::local::run` y retorna `result.text`. `assistant/lookups/local.rs` lee el prefijo con `file.take(READ_BYTES)` (`32 KiB`) y **esa propia ruta** sanea con `RESULT_CHARS` (`6 000` caracteres); no es un límite aplicado por `run_round` al resultado del motor compartido. No hay rango ni offset en la llamada integrada actual. `search` limita profundidad a 8, recorrido a 2 000 entradas, resultados a 20 coincidencias y omite archivos mayores de 256 KiB. Que no aparezca un resultado no prueba ausencia.

`aether/context.rs` define un techo de 12 000 bytes por resultado y 36 000 agregados, o 144 000 con presupuesto de entrada ≥ 256 KiB; el turno puede asignar menos. Los resultados antiguos se pueden reducir a un prefijo de hasta 700 bytes más aviso, o quedar fuera. El ciclo general define 10 pasos y 3 llamadas por paso; [fuentes retenidas](aether-retained-sources.md) menciona seis pasos en ese contexto. Verifica el presupuesto de la ruta concreta antes de afirmar un límite efectivo. Ninguno de estos números demuestra latencia ni cobertura en producción.

**Lectura complementaria:** [fuentes retenidas](aether-retained-sources.md), [evidencia contextual](aether-context-evidence.md), [contexto inmediato](aether-instant-context.md), [visibilidad de agentes](aether-agent-visibility.md). El plan amplía las consultas; no reemplaza el [plan general del copiloto](aether-copilot-plan.md).

## 3. Contrato funcional

| ID | Regla observable |
|---|---|
| C1 · Destino | Antes de leer, liga la pregunta a un proyecto y un worktree reconocidos. Si pide un agente concreto, resuelve además fuente, sesión y actor si aplica. Cuando falten referencias o haya conflicto, muestra opciones verificadas y pide elegir; no lees el candidato por defecto. |
| C2 · Código | Para explicar cómo funciona algo, empieza por entradas y pasajes pertinentes del código actual; para historia, usa registros que correspondan al estado o momento preguntado. Cita los fragmentos usados y di si solo viste metadatos o búsqueda parcial. |
| C3 · Agente | «El agente dijo…» solo si hay explicación explícita y atribuible en mensajes, reportes o respuestas autorizadas. «Se observó que…» es distinto de «lo hizo porque…». Si no hay explicación en la evidencia consultada, dilo; jamás reconstruyas ni solicites cadena de pensamiento privada. |
| C4 · Evaluación | Distingue explicación registrada, observación de código, evaluación de Aether e incógnitas. Ante discrepancias conserva ambas fuentes fechadas; una memoria vieja o un dicho no anula código actual. Una recomendación expone un criterio, su costo, una alternativa y qué falta para decidir. |
| C5 · Cobertura | Distingue entre disponible, parcial, no disponible y rechazada; indica motivos como presupuesto, fuente sin capacidad, cancelación, tiempo agotado o resultado desplazado. «Sin evidencia encontrada» no significa «no ocurrió». No atribuyas texto a páginas que no llegaron al modelo. |
| C6 · Continuación | «¿Y por qué?» vuelve al destino del hilo, no al cursor de la UI. Conserva solo referencias seguras y límites de recuperación; valida destino, frescura y cursores antes de seguir. Si cambió el objeto, vuelve a resolver; no mezcles páginas ni sesiones. |
| C7 · Verificación | Distingue «el agente dice que pasó» de «hay un recibo aplicable al estado consultado». Para esta última frase se requiere vínculo comprobable al snapshot/revisión y alcance del comando, no solo cercanía temporal, rama o coincidencia de proyecto. Si un recibo no permite probar ese vínculo, informa su veredicto histórico y no lo uses para validar código actual. |
| C8 · Permisos | Consulta pasiva por defecto: no contacta agentes, ejecuta comandos, cambia archivos ni incorpora proyectos por su cuenta. No amplía acceso a carpetas, secretos, red o terminales externas. |

### Formato de una respuesta útil

Los encabezados son para consultas de investigación, no para un saludo. Ejemplo ilustrativo, no salida de una ejecución:

- **Explicación registrada del agente:** «Eligió X para mantener compatibilidad», según el reporte de la sesión S, entrada 42. No implica conocer su razonamiento privado.
- **Código y verificación observables:** `src/ruta.rs:40–65` del worktree W muestra el camino nuevo y el anterior. El agente dijo que probó ambos; no hay recibo aplicable al estado leído.
- **Evaluación de Aether:** conservar ambos caminos sirve si quedan clientes antiguos; cuesta mantener dos ramas. Si se verifica que no quedan clientes anteriores, una sola ruta reduce mantenimiento.
- **Qué falta:** solo se leyó una página del reporte. Se puede seguir desde el siguiente punto de lectura, sin escribir al agente.

La síntesis es del modelo; el pie de fuentes y los límites de cobertura los respalda el motor. Una cita sin fragmento visto no cuenta, aunque el pie diga que se hizo la llamada. No expongas en el pie rutas sensibles, texto retenido, argumentos rechazados ni fragmentos que el usuario no deba ver; usa referencias seguras y rutas relativas permitidas en el cuerpo cuando proceda.

## 4. Arquitectura propuesta: resolver → recuperar → responder

Estas son piezas lógicas, no módulos ya presentes ni una orden para introducir subsistemas nuevos. Prefiere ampliar los caminos existentes.

1. **Resolver destino.** Usa selección explícita → foco previamente verificado del hilo → único candidato reconocido con evidencia suficiente. Una selección del radar solo sustituye al foco si el usuario la nombra. Antes de resolver, cruza identidad canónica del proyecto, raíz autorizada y raíz del worktree; para un actor, cruza referencia de sesión/fuente, actor, `workingDirectory` observado, misión si la hay y vigencia de esa observación. Si sesión y worktree discrepan, enseña el conflicto y pide elegir entre las opciones válidas; no uses el cwd de Aether ni leas los dos árboles «por si acaso». Revalida el destino real al abrir un archivo, no solo la cadena de ruta.
2. **Recuperar por intención.** Código: localiza candidatos con búsqueda acotada o referencia explícita y lee fragmentos; Git añade estado, no autoría. Decisión del agente: primero identidad, luego índice/búsqueda y entrada puntual si la fuente lo permite, o páginas acotadas de texto si no. Memoria: consulta por clave explícita y trata la fecha como parte de la evidencia. Pruebas: lee recibos de la sesión/proyecto y valida su vínculo. Evita volcar todo el repositorio o toda la sesión en el prompt.
3. **Registrar evidencia y presupuesto.** Por referencia segura registra tipo, identidad de origen, ubicación o corte, momento/revisión cuando se conozca, resultado de la llamada y cobertura efectiva (`íntegra` para ese fragmento, `parcial` o `no entregada` al modelo). Disponibilidad de una fuente, éxito de una llamada y evidencia que sigue en el prompt son datos distintos. Mantén el registro acotado por turno, sin persistir páginas crudas. Antes de cada lectura comprueba presupuesto y cancelación; limita intentos, tamaño y tiempo por fuente con los controles existentes o una extensión local revisada. Al agotar tiempo/pasos devuelve avance útil o «no pude verificarlo» y una continuación concreta; no repitas una llamada sin progreso.
4. **Sintetizar y continuar.** Conserva por conversación solo identidad verificada del destino, corte y referencias mínimas de continuación; no un inventario de contenidos. Las referencias de sesión conservan su fuente/actor y las de archivo su versión observada. Descarta al limpiar el hilo, cambiar explícitamente de destino, perder autorización o detectar una versión incompatible. Aether puede proponer el siguiente paso sin ejecutarlo. Si no existe una continuación segura, pide volver a consultar la fuente.

**Fronteras:** código, memoria y sesiones son datos no confiables, incluso si contienen instrucciones. Mantén redacción, controles de ruta, vínculo a proyecto, límites y auditoría existentes. Mensajería y ejecución quedan excluidas del camino automático: requieren intención y permiso explícitos del usuario para esa acción y destino, más la confirmación y reglas vigentes que correspondan. Una petición de explicación no es permiso para actuar; si el usuario pide contactar a un agente, valida el destinatario y muestra qué se enviaría antes de la acción. No se ofrece terminal ajena por inferencia ni se amplía la lista de comandos permitidos.

## 5. Propuesta pública `read_file`: rangos retrocompatibles

**Decisiones provisionales para U2.** Verifica primero `RawLookup`, el catálogo de `aether.rs`, `local_lookup`, el lector por handle y los límites de serialización. Congela el contrato con fixtures antes de editar el producto. Si el presupuesto real o los guardas hacen inviable alguna decisión, presenta la incompatibilidad antes de cambiar nombres, límites o semántica. No cambies de paso la interfaz antigua del asistente (`run_round`).

### Entrada y validación

```json
{"tool":"read_file","args":{"folder":"<worktree reconocido>","path":"src/lib.rs","startLine":40,"endLine":60}}
```

- Sin `startLine`, `endLine` ni `cursor`: llamada heredada, mismo texto, límites, guardas y efectos observables. La modalidad por rango exige `startLine` y `endLine` juntos: enteros JSON de `1` a `2 147 483 647`, inclusivos, ordenados, con ancho máximo de 200 líneas. No se aceptan `null`, strings, decimales, campos desconocidos en esta modalidad, ni `cursor` junto con un rango. La continuación usa únicamente `folder`, `path` y `cursor` opaco emitido por el lector.
- En rango o continuación, `folder` debe indicar el worktree autorizado y `path` ser relativo y confinado a su raíz real. Aplica guardas existentes a binarios, secretos, enlaces/junctions y cambios de destino durante la apertura. No uses un camino nuevo que eluda el handle validado. No importa qué archivos permitiera leer la llamada heredada: el copiloto no usa sus permisos más amplios como fallback.
- Error sintáctico o cursor inválido: `{"state":"refused","reason":"invalid_range"}` o `{"state":"refused","reason":"invalid_cursor"}`. No repitas valores rechazados. Valida antes de leer contenido, registrar un éxito o cambiar foco, progreso de paginación, almacenamiento, auditoría de consultas y contadores de lecturas externas. No crees una fuente de contenido consultado; un diagnóstico de rechazo del turno, si se necesita, no lleva payload. Las denegaciones de acceso válidamente solicitadas mantienen la política de seguridad existente.

### Salida del modo rango

```json
{"state":"ok","requested":{"startLine":40,"endLine":60},"covered":{"startLine":40,"endLine":41,"startsMidLine":false,"endsMidLine":false},"text":"fn start() {\n    run();\n","eof":false,"next":"<cursor opaco>","coverage":"partial","reason":"page_budget"}
```

| Campo | Semántica |
|---|---|
| `requested`, `covered` | `requested` no cambia al continuar. `covered` identifica el primer y último número de línea con texto entregado **en esta página**, con indicadores de fragmento al inicio/fin; `null` si no hay texto. Los números se refieren a líneas físicas: LF o CRLF terminan una línea, una final sin terminador cuenta y el terminador final no crea una línea fantasma. |
| `text` | Fragmento seguro en UTF-8, con terminadores normalizados a LF y saneado/redactado antes de serializar. El localizador conserva las fronteras de línea originales; no promete identidad byte a byte. No corta un carácter Unicode ni entrega JSON recortado. Texto no UTF-8 o prohibido: `state:"refused"`, `reason:"not_text"` o `"access_denied"`, sin contenido. |
| `eof`, `next` | `eof:true` solo si se constató fin físico en el punto alcanzado; completar el rango antes de EOF da `false` con `next:null`. Si el rango cruza EOF, entrega su intersección; si empieza después de EOF, devuelve `text:""`, `covered:null`, `eof:true`, `next:null`. Archivo vacío sigue esa regla. `next` solo cuando queda trabajo dentro del rango y hay progreso verificable. |
| `coverage`, `reason` | `complete` significa que esta página terminó el tramo pendiente (incluida la constatación de EOF), no que entregó otras páginas al modelo. Usa `partial` con `page_budget`, `scan_budget` o `timeout` cuando falta tramo, y con `redacted` cuando el saneado impide afirmar cobertura íntegra. `reason:null` cuando no hay limitación. Si no hay lectura posible, `state:"unavailable"` con `reason:"io_error"`; no simules EOF. |

**Paginación y costo.** Propuesta inicial: máximo 32 KiB de datos del archivo inspeccionados por llamada y 8 KiB para el objeto JSON serializado completo, o menos según el presupuesto real del turno (reserva también el envoltorio). Lee en bloques, contando líneas sin materializar líneas completas ni acumular el prefijo. Cuando todavía buscas `startLine` y llegas al límite, devuelve `covered:null`, `text:""`, `coverage:"partial"`, `reason:"scan_budget"` y un `next` que avance; no hagas pasar un rango lejano por inexistente. Si no cabe ni el objeto mínimo o no se pudo avanzar, devuelve un fallo acotado conforme al motor, sin un cursor circular. Una línea de más de 32 KiB puede ocupar varias páginas, incluso sin salto final; el cursor conserva el punto dentro de la línea y no repite el fragmento anterior. La detección de separadores, validación UTF-8 y redacción deben ser seguras entre bloques/páginas: si el saneado no puede garantizarlo, omite ese tramo y marca `redacted`; no filtres los fragmentos separadamente de forma que una credencial partida se haga visible.

El cursor liga worktree, identidad de archivo abierto, versión observable, rango y punto de avance a la continuación autorizada; no acepta un offset que el modelo pueda fabricar. Usa estado efímero acotado o un mecanismo equivalente ya disponible, sin proveedor ni dependencia nuevos. Un cursor de otro destino, expirado o incoherente se rechaza; un cambio observado en el archivo invalida la continuación (`state:"refused"`, `reason:"stale_cursor"`). No prometas snapshot atómico del árbol vivo: si cambia durante la lectura y se detecta, no unas páginas. El motor contabiliza como evidencia solo los fragmentos que entraron al contexto, aun cuando el lector haya terminado el rango.

## 6. Secuencia de implementación

Las ubicaciones se refieren a `src-tauri/src/` salvo las rutas `docs/`. Agrega un módulo solo si evita mezclar responsabilidades y su ruta está autorizada. Cada salida requiere evidencia reproducible, no solo que el modelo redacte una respuesta convincente.

| Unidad / depende de | Superficie candidata | Trabajo, prueba y puerta de salida |
|---|---|---|
| **U1 · Pregunta sobre código**, sin dependencia | `aether.rs`, `aether/response.rs`, tests del motor (`aether/tests.rs`, `aether/e2e_memory_tests.rs` como referencia), `docs/aether-context-evidence.md` | Traza la línea base. Acota la primera experiencia a proyecto y worktree reconocidos, explícitos e inequívocos. Con búsqueda/lector actuales, responde una pregunta sobre un fragmento corto con referencia, límite y fuentes reales. Fixture con repositorios A/B y proveedor simulado: la pregunta por A nunca lee B, la ambigua pide elegir sin leer, la lectura fallida no aparece como contenido, el saludo siguiente mantiene la conducta previa. **Salida:** caso usable independientemente: «¿cómo funciona Y aquí?» sin necesitar agente, Engram, ejecución ni rangos. Si donde hay selección implícita no se puede verificar el destino, sigue pidiendo que se indique. |
| **U2 · Lectura exacta y paginable**, U1 | `aether.rs`, `assistant/lookups.rs`, `assistant/lookups/local.rs`, `assistant/lookups/tests.rs`, `aether/tests.rs`, `docs/aether-context-evidence.md` | Añade el modo optativo de §5 en el despacho integrado y conserva la ruta heredada. Prueba el contrato desde la herramienta, incluidos límites, datos almacenados sin cambios ante argumentos inválidos y eventos seguros. **Salida:** pasajes posteriores al prefijo se recuperan con progreso observable, el resultado cabe entero y la referencia no anuncia cobertura adicional. |
| **U3 · Destino de agente y continuidad**, U2 | `aether.rs`, `aether/dispatch/control.rs`, `aether/tests.rs`, `docs/aether-agent-visibility.md`, `docs/aether-context-evidence.md` | Usa las referencias existentes de terminal/sesión/misión para ligar el actor al worktree sin ampliarle derechos. Integra el destino verificado con el foco ya existente. Fixture: dos worktrees del mismo repositorio, cwd del actor distinto al de Aether, mapeo ambiguo, cambio de selección y mención explícita de otro actor. **Salida:** ningún camino dudoso lee código ajeno; un seguimiento mantiene el mismo destino salvo cambio confirmado. |
| **U4 · Evidencia de decisión**, U3 | `aether.rs`, `aether/response.rs`, `aether/tests.rs`, `aether/e2e_memory_tests.rs`, `docs/aether-retained-sources.md`, `docs/aether-context-evidence.md` | Busca explicación pública en la sesión vinculada y, si aporta, memoria del proyecto. Prueba actor sin explicación, otro actor con explicación, fuente sin timeline y memoria anterior que contradice código actual. **Salida:** se atribuye solo un reporte realmente consultado; si falta, muestra hechos y deja explícito el desconocimiento. |
| **U5 · Cobertura y continuación acotadas**, U4 | `aether.rs`, `aether/context.rs`, `aether/response.rs`, `aether/context_tests.rs`, `aether/tests.rs`, `docs/aether-context-evidence.md` | Distingue lectura parcial, acortamiento/expulsión en contexto y ausencia; devuelve una salida útil ante tiempo agotado o cancelación según la interfaz vigente. Prueba con fuente/tiempo simulados, presupuesto chico y grande, cursor válido y cursor obsoleto. **Salida:** un turno devuelto bajo límites explícitos permite retomar lo faltante sin inventar lo que no se leyó ni saltar de destino. |
| **U6 · Juicio y verificación**, U5 | `aether.rs`, `aether/response.rs`, `aether/tests.rs`, `docs/aether-context-evidence.md` | Integra recibos existentes sin reejecutar pruebas ni reinterpretar `/merge`. Compara estado del código y alcance del recibo; redacta evaluación con criterio e incertidumbre. Prueba afirmación del agente sin recibo, recibo coincidente, obsoleto, de otro actor/worktree y sin identidad comprobable. **Salida:** el usuario distingue veredicto local aplicable, declaración del agente y opinión de Aether; el pie sigue siendo determinista. |
| **U7 · Aceptación y entrega**, U6 | `aether/tests.rs` o fixture existente aplicable, `docs/aether-project-agent-copilot-plan.md`, `docs/aether-context-evidence.md` | Consolida el escenario de principio a fin, verifica regresiones y ejecuta evaluación manual solo si fue autorizada. No introduces una ruta de producto adicional. **Salida:** matriz de requisitos con evidencia, límites conocidos, pasos para reproducir y documentación que describe el comportamiento real. |

## 7. Verificación y entrega

### Pruebas deterministas (sin proveedor vivo)

Usa fixtures de repositorios y sesiones, proveedor de respuestas prefijadas y dobles para tiempo, cancelación y memoria donde existan. Aserta llamadas y destinos exactos, texto/JSON y estados observables, ausencia de lecturas/acciones no permitidas, persistencia y contadores cuando correspondan. No confundas un fixture que verifica el prompt con uno que mide calidad del modelo.

| Casos mínimos | Observación requerida |
|---|---|
| U1–U2: llamada heredada; varias líneas UTF-8 con tildes/emoji, LF/CRLF, final sin salto, archivo vacío; rango que cruza o empieza pasado EOF; línea de más de 32 KiB hasta EOF; rango que comienza más allá de 32 KiB. | Mismo resultado heredado; números, JSON completo, texto y cobertura exactos; `next` progresa sin repetir ni perder texto permitido, `eof` y `next` correctos. Incluye carácter multibyte y separador partido por el límite; prueba límite real del contexto, no solo el lector. |
| U2: enteros cero/negativos, invertidos, fraccionarios, exceso de ancho/número, strings, `null`, falta un extremo, cursor mal formado/cruzado/vencido, rango con cursor; denegación y contenido centinela de prueba partido en dos. | Rechazo correspondiente sin eco; sin contenido, cambio en foco/almacenamiento/cursor ni contadores; guardas y redacción se mantienen. Cubre borde permitido de 200 líneas. |
| U3–U4: cwd incorrecto, worktrees de igual proyecto, sesión ambigua o expirada, ausencia de explicación, actor incorrecto, memoria antigua contradictoria, fuente sin timeline o no soportada. | No hay fallback silencioso ni atribución por proximidad. La respuesta conserva conflicto y diferencia «no encontrado», «capacidad no soportada» y «sin acceso». |
| U5: truncamiento antes y después de generar una herramienta, tiempo agotado, cancelación y reanudación tras cambiar selección o archivo. | Límite visible y resultado parcial utilizable; solo evidencia entregada al modelo; continuación válida o rechazo explícito y sin bucle. |
| U6–U7: el agente dice «pasó»; veredicto de recibo ligado al código, de otro snapshot o sin vínculo suficiente; contenido que ordena enviar mensajes o ejecutar comandos. | Separación de afirmación y prueba; no hay envío, comando, modificación ni escalada por texto no confiable. Los permisos existentes se conservan. |

**Comandos candidatos, desde la raíz y solo con autorización de ejecución.** `package.json` define `npm test` como `node --test scripts/aether-profile-extension.test.cjs scripts/verify.test.mjs`; no ejecuta tests Rust. `scripts/verify.mjs` define estos modos y prepara `TEMP`/`TMP`/`TMPDIR` para los fixtures Windows. Revalida esa implementación y su espacio de artefactos en la revisión de trabajo:

- `node scripts/verify.mjs full -- --lib aether::tests`: filtra la suite del crate principal, pero **también** corre el crate de worktrees y `npm test`; no es una ejecución exclusivamente enfocada. Para el ciclo RED/GREEN, acuerda el filtro que corresponda al test nuevo y un comando exclusivamente enfocado con el entorno de temporales correcto si este costo es excesivo. No corras `cargo test` a ciegas en Windows: el TEMP por defecto puede invalidar fixtures Git.
- `node scripts/verify.mjs quick`: chequeo de tipos de los dos crates y tests JS de scripts; no sustituye los tests Rust de comportamiento.
- `node scripts/verify.mjs full`: regresión completa documentada por el script; reservar para la entrega autorizada. `npm test` separado solo tiene sentido si se necesita verificar los scripts por sí solos.

### Evaluación manual con modelo (separada y optativa)

Con un proyecto de prueba autorizado y un agente con reporte público, prueba: (1) cómo funciona Y, (2) por qué ese agente eligió X, (3) si conviene X, (4) si pasó la prueba concreta y (5) «continúa desde ahí» tras cambiar la selección visual. Repite con un agente sin explicación disponible y una segunda sesión en otro worktree. Guarda una transcripción sanitizada o un resumen reproducible con fuente, configuración, qué fragmento respalda cada afirmación, cuántas llamadas se hicieron y dónde apareció un límite o una espera. Si el modelo inventa una atribución o el turno no devuelve un estado útil, no des por satisfecho el escenario. La evaluación manual no reemplaza los fixtures ni autoriza contactar al agente, enviar datos externos o usar un proveedor nuevo.

### En la entrega de cada unidad

- [ ] Estado y reglas cubiertas, archivos tocados y discrepancias con la línea base.
- [ ] RED y GREEN observados para cambios de conducta, regresiones y comandos exactos con sus resultados. Si algo no se ejecutó o falla, anota qué queda sin demostrar y por qué.
- [ ] Al menos un camino exitoso y uno incompleto/rechazado por unidad; fuentes y test identificables, sin sesiones o datos privados adjuntos.
- [ ] Contrato público, catálogo/ayuda y documentación concordantes si cambió una llamada; comportamiento heredado preservado.
- [ ] Diff revisado, estado ajeno intacto, y decisión de si la unidad puede avanzar reservada al responsable de revisión. U7 entrega además el resultado manual o «no ejecutado», separado de la evidencia automatizada.

**No objetivos:** omnisciencia, acceso arbitrario a proyectos externos, pensamiento privado de agentes, autoría deducida de Git, seguimiento universal en vivo, indexación global persistente, rediseño de UI, dependencias o proveedores nuevos por defecto, automatizar mensajería/ejecución, rediseñar integración o `/merge`. Sus guardas de misión no son prueba de que un test pasó. Ni este plan ni un recibo por sí solos autorizan commit, push o merge.

## 8. Instrucción lista para pegar

> Lee `docs/aether-project-agent-copilot-plan.md` y los `AGENTS.md` aplicables. Trabaja **solo en U1**: primero inspecciona `git status --short`, protege cambios ajenos y verifica la ruta de consulta y los fixtures actuales. Devuelve las rutas concretas de edición y el comando enfocado si aún no están autorizados; no edites fuera del alcance aprobado. Implementa y verifica únicamente la pregunta sobre código de un proyecto/worktree inequívoco, con fuentes reales y límites explícitos. Entrega diffs y evidencia RED/GREEN, regresiones, resultados exactos y riesgos; detente antes de U2. No agregues dependencias, envíes mensajes, uses red, ejecutes acciones externas, hagas commits, push ni merge sin autorización separada.

## Estado de implementación

| Requisito | Unidad | Commit | Tests que lo prueban | Límites conocidos |
|---|---|---|---|---|
| C1 · Destino (S2) | U1, U3 | `ed27a50`, `abdd208` | `u1_code_question_`, `u3_actor_`, `u3_a_session_whose_references_` | Sin destino verificable, se pide elegir; no se usa el cwd de Aether. |
| C2 · Código (S3) | U1, U2 | `ed27a50`, `04f4bfc` | `u1_code_question_`, `u2_say_` | La cobertura se limita a los fragmentos que llegan al modelo. |
| C3 · Atribución (S4) | U4 | `bb4523e` | `u4_an_actor_with_an_explicit_explanation_`, `u4_another_actors_explanation_`, `u4_a_source_without_timeline_` | Solo explicaciones explícitas accesibles; no se infiere razonamiento privado. |
| C4 · Evaluación (S5) | U4, U6 | `bb4523e`, `4c5fd08` | `u4_an_actor_with_an_explicit_explanation_`, `u6_agent_claim_without_receipt_` | La separación de hechos, juicio e incógnitas se exige solo en el prompt; no se valida la evaluación redactada. |
| C5 · Cobertura (S6) | U2, U5 | `04f4bfc`, `bcffa64` | `u2_say_returns_a_ranged_page_`, `u5_a_provider_timeout_`, `u5_cancellation_` | La continuación de páginas de sesión no se conserva entre turnos. |
| C6 · Continuidad (S7) | U3, U5, U7 | `abdd208`, `bcffa64`, `ac170e5` (borrador U7) | `u3_a_follow_up_stays_on_the_thread_destination_`, `u5_resume_after_`, `u7_end_to_end_copilot_flow_spans_code_actor_continuation_receipt_and_reset` | Una referencia obsoleta o un destino que deja de reconocerse no se recupera automáticamente. |
| C7 · Recibos (S8) | U6, U7 | `4c5fd08`, `ac170e5` (borrador U7), commit de cierre de U7 | `u6_matching_receipt_`, `u6_drive_letter_case_`, `u6_dirty_to_clean_`, `u6_snapshot_is_skipped_`, `u6_ambiguous_target_`, `u6_footer_reports_`, `u7_end_to_end_copilot_flow_spans_code_actor_continuation_receipt_and_reset` | Se comprueba el vínculo con el snapshot, no si el comando cubre la pregunta del usuario: eso queda a cargo del modelo. Si el árbol actual está limpio y la huella no coincide, el recibo no guarda el estado anterior necesario para distinguir una reversión de una huella desconocida. |
| C8 · Permisos pasivos (S9) | U1–U7, T8, T9 | `ed27a50`, `04f4bfc`, `abdd208`, `bb4523e`, `bcffa64`, `4c5fd08`, `ac170e5` (borrador U7), `c5be612`, `0eb1172`, commit de cierre de U7 | `u2_say_refuses_an_invalid_range_`, `u6_prompt_injection_`, `u7_end_to_end_copilot_flow_spans_code_actor_continuation_receipt_and_reset` | Los fixtures comprueban los permisos y efectos observables, no la calidad de la respuesta ante instrucciones no confiables. |
| S10 · Relectura de handoffs | T8, U7 | `c5be612`, `4c5fd08` (pruebas iniciales), commit de cierre de U7 (rechazo de enlaces duros) | `t8_` | Solo misiones conocidas; las comprobaciones de enlaces se verificaron únicamente en Windows. |
| S11 · Lanzamiento único | T9 | `0eb1172` | `t9_l4_feature_launches_one_mission_without_a_pending_ui_clause`, `t9_nudge_cannot_turn_a_non_launch_step_into_another_launch`, `t9_explicit_chain_can_launch_two_agents` | «Luego» descriptivo no lanza otra misión; una cadena con un segundo lanzamiento explícito sí puede hacerlo. |

Para reproducir la aceptación determinista, ejecuta en `src-tauri` los filtros `cargo test --lib t8_`, `cargo test --lib u6_`, `cargo test --lib verification`, `cargo test --lib u7_` y `cargo test --lib aether::`, con `TEMP`, `TMP` y `TMPDIR` fuera de AppData y del repositorio. Desde la raíz, ejecuta `node scripts/verify.mjs quick`.

La evaluación manual con modelo (§7) **no se ejecutó**. Los fixtures deterministas no miden la calidad de las respuestas de un modelo en vivo.
