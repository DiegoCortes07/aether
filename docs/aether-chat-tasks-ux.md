# El plan y las tareas del chat de AETHER

Fecha: 2026-12-09. Rama: `aether/mejorar-experiencia-chat-23aa99`. Base leída: `71d5095`.

**Alcance de la evidencia.** Todo lo que sigue sale de leer el código de esta rama y de la documentación del repositorio. No se ejecutó la TUI ni se probó en una consola real: las citas de pantalla son deducciones del render, y los bocetos muestran estructura, no color. Las comparaciones con otros agentes se apoyan en su documentación pública y en sus repositorios (fecha de consulta: 2026-12-09), no en una ejecución conjunta.

**Relación con documentos anteriores.** `docs/chat-design-proposals.md` cubrió el acabado general del chat; `docs/aether-chat-e2e-audit.md` cubrió fallos de punta a punta. Este documento se limita a una cosa: cómo se muestran el plan y las tareas, y por qué hoy no funcionan como el checklist vivo de Claude Code, Codex, OpenCode o Gemini CLI.

---

## Investigación directa en el chat

Aether puede responder en el mismo turno, sin abrir una misión, a peticiones de solo lectura como «Explícame `src/main.rs`», «¿Por qué se tomó la decisión de arquitectura sobre la persistencia?» o «Busca en la documentación local dónde se menciona “reintentos”». También admite peticiones equivalentes en inglés. Si hay más de un destino posible, identifica el proyecto o worktree en la petición.

«Resume la documentación local y las reuniones sobre Estado de Pago» busca la frase completa y resume tanto la documentación como las actas o notas de reunión que encuentre. Si solo encuentra un tipo de fuente, lo indica por separado.

La respuesta se basa en extractos del proyecto seleccionado, con los archivos consultados y, si están disponibles, sus intervalos de líneas. Indica una carpeta relativa como `docs/guias/` o escribe «solo en docs» para limitar la búsqueda, o un archivo como `docs/guia.md` para consultar solo ese archivo. La búsqueda es acotada: no encontrar una coincidencia no demuestra que no exista. Si la ruta no está permitida, falta el archivo o no hay un extracto útil, Aether lo indica en lugar de presentar una explicación como si hubiera leído la fuente. Las peticiones con varios archivos explícitos o con acciones como editar, ejecutar o delegar siguen el flujo habitual; la investigación directa no elige la primera ruta por su cuenta.

Para buscar en la web pública, indícalo por separado (por ejemplo, «Busca en la web novedades de Node.js»). Aether muestra la consulta y su destino antes de enviarla; la búsqueda local no abre esa confirmación ni envía archivos a Tavily.

---

## Cambiar de carpeta en el mismo chat

El chat recuerda el proyecto del que se habla y las preguntas que no nombran otro siguen en él. Para consultar otra carpeta autorizada (una raíz de `/roots` o un proyecto observado) no hace falta abrir una conversación nueva: basta con nombrarla.

- **Nombre completo, dicho con naturalidad:** «revisa dentro de ayudantia de dsm» cambia el chat a `Ayudantias - DSM`. No importan los acentos, los signos, las palabras de enlace («de», «la»…) ni el singular o plural. Un nombre de una sola palabra debe ser esa palabra.
- **Una palabra suelta del nombre:** «¿y en lo de dsm?» no cambia el chat por sí sola. Solo lo hace si esa palabra no está en el nombre de otra carpeta principal y Aether lee de verdad la carpeta en ese turno. Si el mensaje también nombra el proyecto actual («en Aether, mira lo de dsm»), hace falta el nombre completo de la otra.
- **Si hay duda, elige el usuario:** cuando la palabra encaja con varias carpetas («mis ayudantias» con `Ayudantias - DSM` y `Ayudantias - POO`), Aether no adivina ni lee ninguna. El modelo pregunta cuál y ofrece hasta tres como opciones; al elegir una, con su número o un clic, el chat pasa a esa carpeta. Lo mismo ocurre si un chat nuevo no deja claro el proyecto.
- **Dos carpetas en el mismo mensaje:** «deja Aether, revisa la ayudantia de dsm» empieza en la que está escrita tal cual (o en el worktree que reconozcan las reglas de abajo) y pasa a la otra al leerla. Después de ese cambio, el turno ya no lee la primera.
- **Worktrees enlazados y las carpetas que contienen:** conservan reglas más estrictas, que tienen prioridad sobre el nombre hablado: el nombre exacto, dos palabras seguidas de él, la misión o el nombre de su repositorio.

Si el mensaje no nombra ninguna otra carpeta, Aether no lee otro proyecto reconocido y ofrece la otra carpeta como opción; también basta con escribir su nombre. Esto no amplía permisos: solo se eligen carpetas que ya estaban autorizadas.

## Preguntas de seguimiento sobre la sesión seleccionada

Cuando la sesión seleccionada tiene evidencia utilizable, las preguntas breves e independientes como «¿Por qué lo está haciendo así?», «¿Qué otras opciones había?», «¿Te parece una buena forma de resolverlo?», «¿En qué anda el agente?» o «¿Cuánto le falta para terminar?» pueden responderse sin rondas de herramientas. También se admiten formulaciones equivalentes en inglés. Aether envía al motor seleccionado un solo paquete breve y redactado; el respaldo del motor conserva su configuración habitual.

La respuesta distingue lo registrado al iniciar la misión, lo que el agente dijo y la actividad observada. El vínculo se comprueba mediante el puntero al encargo registrado y su worktree, o mediante el vínculo explícito de la terminal con la sesión y la misión en ejecución. No se abre el archivo del encargo ni se consultan otras sesiones, archivos, terminales o memorias de proyecto en esta vía. Una actividad registrada no demuestra que el cambio funcione ni que el trabajo esté terminado. Si no se capturó el motivo, el plan o las comprobaciones, no deben presentarse como verificados. Una estimación expresa trabajo pendiente o, si hay base, un rango condicionado; no deduce una fecha de entrega contando ediciones.

Para explicar el porqué, Aether separa el motivo de lanzamiento de lo que afirma el agente. Prioriza las explicaciones con señales de elección o justificación; si no encuentra ninguna, puede enviar hasta dos afirmaciones recientes y distintas sin credenciales. Así, una nota de progreso no desplaza inmediatamente a la explicación anterior. Una afirmación solo debe tratarse como justificación si su contenido explica el enfoque.

Solo para estado y estimaciones, Aether puede incluir una observación Git de hasta diez segundos de antigüedad si la ruta exacta de la sesión coincide sin ambigüedad con una raíz guardada que sigue autorizada. Ese resumen incluye la hora de captura, el número de entradas de cambio observadas y si la cobertura fue limitada; no incluye rutas, ramas ni commits. No ejecuta Git ni inspecciona el proyecto para responder. Si la observación falta, caducó o la autorización se revocó, responde sin ella. El recuento no incluye el estado de los submódulos y no demuestra qué hizo el agente, cuánto le queda ni si pasaron las pruebas. Para estado y tiempo restante, Aether calcula en segundos la antigüedad del último evento de actividad incluido en la consulta. Si su marca temporal falta o está en el futuro, no indica una antigüedad. La respuesta de estado empieza por la acción observada; la de tiempo restante identifica el próximo hito si no hay base para dar minutos.

«¿Qué dice Engram sobre esta decisión?» no busca por el nombre de la carpeta ni abre una conexión. Si existe un motivo registrado en la misión seleccionada, Aether lo distingue de Engram y pide el nombre exacto del proyecto de Engram y el tema para una consulta separada. Sin una misión vinculada, no reutiliza motivos de otra sesión.

Las preguntas combinadas con acciones, continuaciones, confirmaciones, modo plan o selecciones sin un ámbito claro siguen el flujo habitual con sus permisos intactos. Si el agente sigue esperando una respuesta, el resultado de otra herramienta no cancela esa espera.

---

## 1. Resumen ejecutivo

AETHER no tiene un plan con estados. Tiene una **lista de textos que dice qué queda**, y la reemplaza entera cada vez que el modelo o el backlog la reescriben. Eso produce cuatro síntomas:

1. **En la interfaz por defecto («Riel · Órbita») la lista no se ve.** El riel no dibuja la figura, así que la cabecera mide una fila y solo cabe `✦ Pendientes · N` (`src-tauri/src/tui/universe.rs:283`, `src-tauri/src/tui/chat.rs:2261-2271`). Hay una prueba que lo fija: `without_the_figure_the_phase_is_said_once_by_the_live_row_and_the_header_keeps_the_pending_tasks` comprueba que la fila empieza por `✦ Pendientes · 2` y no contiene ninguna tarea (`src-tauri/src/tui/chat/panel/tests.rs:895-905`).
2. **La primera tarea siempre parece «en curso».** `constellation::lines` pinta la primera como estrella brillante sin mirar si algo corre o si ya terminó (`src-tauri/src/tui/chat/constellation.rs:144-152`).
3. **Al terminar, el plan desaparece sin dejar recibo.** El motor limpia la lista al dar la respuesta final (`src-tauri/src/aether.rs:2953`, `src-tauri/src/aether/native_turn.rs:490`) y la conversación no guarda ninguna entrada de tareas (`Entry` no tiene variante de plan: `src-tauri/src/tui/chat.rs:243-282`).
4. **Las herramientas y confirmaciones conservan el orden y lo pendiente.** Una herramienta de Aether, una confirmación, una selección de modelo/perfil o un aviso de lanzamiento no concluyen una solicitud con partes pendientes, cualquiera sea el motor, modelo o proveedor elegido en Aether (motores nativos MCP, `opencode` incluido, y los turnos que conservan el sobre):
   - **Orden explícito respuesta → acción:** en «dime x cosa, y luego crea un agente para hacer ...», la respuesta se publica de forma visible antes de la tarjeta de lanzamiento/confirmación y el agente solo se inicia una vez tras confirmar, sin repetir la respuesta ni la acción. Si el modelo intenta saltar directo a la acción sin responder primero, el motor rechaza ese intento una vez para que entregue la respuesta antes de abrir la confirmación.
   - **Orden acción → consulta/ideas:** en «deja a un agente desarrollando eso, y dame más ideas de diseño» o en «genera un agente para eso, pero solo UNA CONSULTA, cuando aether crea una mision, que tanto texto le puede pasar? por que siento que es poquisimo», la consulta completa se conserva tras elegir modelo/perfil y confirmar (sin esperar a que termine el agente ni pedir otro mensaje).
   - **Continuación nativa y herramientas de solo lectura:** cuando solo quedan consultas o lecturas pendientes, la continuación se ejecuta con `ToolGate::ReadOnlyOnly` tanto en motores nativos MCP como en envelope: el agente conserva las herramientas de solo lectura para verificar código, docs o estado, pero tiene bloqueadas las acciones mutantes y lanzamientos para evitar repeticiones. Las herramientas que corren sin confirmación también continúan pasos pendientes en ambos flujos.
   - **Descomposición general y pedidos simples:** `backlog.rs` (`decompose_request` y `PlanTracker`) conserva los pasos declarados con `propose_tasks`/`tasks` y, cuando no los hay, detecta consultas, preguntas con o sin «¿» y cláusulas independientes fuera de comillas sin partir pedidos simples («revisar el menú y la barra», tareas entrecomilladas o descripciones de una sola misión).
   - **Rechazo, error, expiración, cancelación y avisos tardíos:** rechazar con «no», fallar o dejar vencer una confirmación impide esa acción (y cualquier acción encolada o dependiente expirada), explica el bloqueo y conserva las consultas o respuestas independientes. Parar todo, activar el modo plan, olvidar o cambiar de conversación detiene todo el trabajo pendiente. Los avisos asíncronos tardíos (entrega, modelo efectivo, segundo plano) se aíslan por conversación y se insertan como avisos de fondo en la TUI sin borrar borradores ni respuestas visibles ni repetir acciones.

La recomendación es adoptar el modelo que ya usan los cuatro agentes de referencia —**lista completa de pasos con estado, un solo paso `in_progress`, completados que permanecen**— y complementarlo con dos cosas que AETHER puede hacer mejor que ellos: **derivar el estado de las llamadas que de verdad se ejecutan** y **guardar un recibo del plan en la conversación**. El trabajo se parte en cuatro fases de implementación; la primera (hacer visible y veraz lo que ya existe) es pequeña y no toca el protocolo.

---

## 2. Cómo se forma hoy la lista

### 2.1 Flujo completo

```text
modelo (envelope)                    modelo (nativo)
  reply.tasks: Vec<String>             propose_tasks(tasks: [String])
        │                                      │
        ▼                                      ▼
  aether.rs:3076                     native_turn.rs:311
  publish_tasks(remaining_steps)     publish_tasks(tasks)
        │                                      │
        └──────────────┬───────────────────────┘
                       ▼
        Aether::publish_tasks (backlog.rs:381)
        live_tasks: Vec<String> (aether.rs:498)
        emite AetherEvent::Tasks { tasks } (aether.rs:145)
                       │
                       ▼
        Panel::poll (panel.rs:2189-2194)
        pending_tasks: Vec<String> (panel.rs:578)
        + mensajes en cola (panel.rs:1909-1911)
                       │
                       ▼
        chat::render (chat.rs:2239-2288)
        constellation::lines / heading
```

Y en paralelo, cuando hay una pregunta abierta:

```text
Backlog (backlog.rs:155)
  calls + overflow + refused + steps
        │ pending_labels() (backlog.rs:203-207)
        ▼
  keep_backlog() (backlog.rs:336-353)
  publish_tasks(labels)
```

### 2.2 Quién produce la lista

| Productor | Qué manda | Dónde |
|---|---|---|
| Modelo, sobre JSON | `tasks` = «trabajo ordenado que queda después de las llamadas de esta respuesta» | `src-tauri/src/aether/protocol.rs:14-16`; se publica en `aether.rs:3076` |
| Modelo, herramienta nativa | `propose_tasks` con una lista de textos; reemplaza la anterior | `src-tauri/src/aether/native_turn.rs:240-250` y `298-313` |
| Backlog de una confirmación | Llamadas encoladas + herramientas rechazadas + pasos restantes | `backlog.rs:203-207`, publicado en `336-353`, `427`, `433` |
| Partidor de peticiones | Cláusulas explícitas de la petición del usuario («primero…, luego…») | `backlog.rs:26`, `120-122` |
| Panel | Añade al final los mensajes escritos mientras el turno corre | `panel.rs:1909-1911` |

### 2.3 Quién la consume y con qué forma

- **Estado del motor:** `live_tasks: Mutex<Vec<String>>`, solo en memoria (`aether.rs:498`). No se guarda en SQLite ni se escribe en el historial.
- **Panel:** `pending_tasks: Vec<String>`; en cada `Tasks` reemplaza la lista entera y marca la cabecera para redibujar (`panel.rs:2189-2194`). La limpia al vencer una pregunta (`panel.rs:2031-2032` y `2054-2055`), al cerrar la conversación (`2227`) y al cambiar de conversación (`2302`).
- **Render:** construye `constellation::Pending { tasks, queued, frame }` (`chat.rs:2244`). `queued` es cuántos de los últimos son mensajes en cola; `frame` es el fotograma del turno, `None` en reposo.
- **Constelación:** `constellation::lines` recibe ancho y alto y dibuja encabezado + una fila por tarea (`constellation.rs:120-170`). La primera es la «tarea en curso»; las siguientes, estrellas pequeñas; un mensaje en cola, estrella hueca (`constellation.rs:144-165`). Lo que no cabe se cuenta con `y N más` (`166-168`).
- **Geometría:** con figura, la cabecera tiene el alto de la figura (grande: 12 filas; `universe.rs:266-280`, `figure.rs:58-59`). Sin figura, una sola fila (`universe.rs:283`). La interfaz por defecto es el riel (`interface.rs:31`), que no dibuja figura.

### 2.4 Lo que la lista sí hace bien

No conviene rehacerlo todo:

- **Vocabulario visual propio y coherente:** estrella brillante, estrella pequeña, hueca para lo que no es trabajo de AETHER. Está documentado y probado (`constellation.rs` y `constellation/tests.rs`).
- **Parpadeo acotado:** solo la tarea en curso, solo mientras corre un turno, con el reloj del turno; en reposo no despierta el bucle (`constellation.rs:33-36`, `chat.rs:792`).
- **Plegado por altura:** con poco espacio se convierte en rama y cuenta el resto (`constellation.rs:25-31`, `140-168`).
- **Separación de mensajes en cola:** no se confunden con pasos del motor (`panel.rs:1909-1911`, `constellation.rs:75-79`).
- **Limpieza de etiquetas:** una línea, sin caracteres de control, recortada (`constellation.rs:112-115`; `backlog.rs:120-124`).

---

## 3. Estado actual: lo que se ve

### 3.1 Riel · Órbita (la interfaz por defecto)

```text
 claude · claude-sonnet-5-5 · high                                  PLAN
✦──────────────────────────────────────────────────────────────────────✦
   pensando…  · ✦ Pendientes · 3
   …
 ✧ ◐ Pensando…  12 s  ·  Ctrl+X para cancelar
```

La cabecera dice cuántas hay, pero **no dice cuáles**. Para saber qué va a hacer AETHER hay que esperar a que lo cuente en prosa o abrir la vista clásica.

### 3.2 Vista clásica (con figura)

```text
✦ Pendientes · 4
✦─ Leer el módulo del selector
│
·─ Escribir las pruebas
│
·─ Actualizar la documentación
┊
◌  revisa también el modo oscuro
```

Es más útil, pero la primera fila es «la tarea en curso» por definición, aunque el turno esté en reposo, aunque esa tarea ya estuviera hecha, y aunque la primera de la lista sea en realidad una llamada encolada o una cláusula de la petición del usuario.

### 3.3 Cuándo cambia la lista

| Momento | Qué pasa con la lista | Evidencia |
|---|---|---|
| El modelo declara `tasks` en un paso | Reemplaza la lista por «lo que queda» | `aether.rs:2889-2892`, `3076` |
| El modelo llama `propose_tasks` | Reemplaza la lista por los pasos dados | `native_turn.rs:298-313` |
| Se abre una confirmación | Se muestran las llamadas en cola y los pasos pendientes, sin contar la acción que espera el OK | `backlog.rs`: `after_ask`, `pending_labels` y `keep_backlog` |
| Se responde y siguen llamadas | Se republica lo que queda (`pending_labels`) | `backlog.rs:427`, `433` |
| Llega la respuesta final | Se vacía | `aether.rs:2953`, `native_turn.rs:490` |
| La pregunta vence | El panel la vacía | `panel.rs:2031-2032`, `2054-2055` |
| Se para el turno | El panel la vacía | `panel.rs:2295-2303` |
| Se cambia de conversación | El panel la vacía | `panel.rs:2302` |

---

## 4. Problemas observados

| # | Observación | Dónde | Impacto |
|---|---|---|---|
| P1 | **En el riel no se ve ninguna tarea, solo el contador.** Sin figura la cabecera mide 1 fila y solo se dibuja `heading(count)` | `universe.rs:283`, `chat.rs:2261-2271`; prueba en `panel/tests.rs:895-905` | El usuario de la interfaz por defecto no tiene checklist |
| P2 | **No hay estados.** La primera tarea es «en curso» siempre; no existen hecha, fallida, cancelada ni bloqueada | `constellation.rs:144-152` | No se puede leer progreso; el primer elemento miente en reposo |
| P3 | **No hay recibo al terminar.** La lista se vacía al responder y no queda entrada en la conversación | `aether.rs:2953`, `native_turn.rs:490`, `chat.rs:243-282` | No se sabe qué se completó; `/resume` y `/export` pierden el plan |
| P4 | **Se mezclan tres vocabularios en una lista:** cláusulas del usuario, pasos del modelo, llamadas `tool: args`, y mensajes de chat | `backlog.rs:203-207`, `panel.rs:1909-1911` | El orden no es el de ejecución y la longitud de las filas es irregular |
| P5 | **Resuelto:** el plan pendiente se conserva al pedir confirmación | `backlog.rs`: `NativePlan` y `resume_backlog` | Las tareas inferidas dependen de que se reconozca una petición independiente |
| P6 | **El plan es una declaración del modelo y puede quedar viejo.** El envelope re-declara «lo que queda» en cada paso; `propose_tasks` no obliga a actualizar después | `protocol.rs:14-16`, `native_turn.rs:298-313` | Estados inventados o desactualizados (el mismo fallo que reportó Codex, §5) |
| P7 | **No hay forma de abrir la lista completa.** No existe `/tasks`, ni tecla, ni modal; el riel solo muestra un contador | `commands.rs:62` (69 comandos, ninguno de tareas) | Las etiquetas largas y los pasos fuera de vista son inaccesibles |
| P8 | **No hay glifos para hecha, fallida, cancelada ni bloqueada.** El estado se reduce a brillante/pequeña/hueca, y el texto pendiente es `MUTED`. `MUTED` sobre `NIGHT` da 4,67:1 (pasa AA por poco); la primera fila es `TEXT`, el resto `MUTED` | `constellation.rs:147`, `theme.rs:63`, `universe.rs:38` | En temas alternativos y con daltonismo el estado no se lee; hace falta forma además de color |
| P9 | **El estado del turno se dice dos veces** (píldora y fila viva) y la lista añade un tercer sitio donde mirar | `chat.rs:2243-2248`; `chat-design-proposals.md` O6 | Ruido visual y tres fuentes de verdad |
| P10 | **Los pasos se recortan a 160 caracteres y a 8 elementos** en el camino del modelo | `backlog.rs:21-22`, `clean_steps` `120-122` | Pasos largos pierden la parte que importa; más de 8 desaparecen sin aviso |
| P11 | **No hay duración ni «siguiente».** La lista no dice cuánto lleva el paso actual ni qué viene después | `constellation.rs` completo | No se puede estimar si conviene esperar |
| P12 | **La lista no sobrevive al reinicio.** `live_tasks` es memoria; el historial guarda turnos `role/text`, sin tareas | `aether.rs:498`; `persistence.rs:378-383` | Un plan largo se pierde al cerrar y no vuelve con `/resume` |

---

## 5. Qué hacen otros agentes

La forma común es la misma en los cuatro: **una herramienta que recibe la lista completa y la reemplaza, con un estado por paso y exactamente un `in_progress`**. La diferencia está en dónde se dibuja y en cuánto se confía en el modelo.

| Agente | Herramienta y forma | Estados | Dónde se ve | Lección |
|---|---|---|---|---|
| **Claude Code** | `TodoWrite` con `content`, `activeForm`, `status`; se envía la lista completa | `pending`, `in_progress`, `completed` | Lista de tareas en la UI, `Ctrl+T` para verla; los completados quedan con ✓ y el activo con su forma verbal | `activeForm` hace que la fila activa se lea como acción; el completado permanece |
| **Codex CLI** | `update_plan` con `step`, `status` y una `explanation` opcional; como máximo un `in_progress` | `pending`, `in_progress`, `completed` | Vista de plan en la TUI; en 0.152 pasó a ser opt-in (`tools.update_plan.enabled`) | El plan solo es tan bueno como la disciplina del modelo: el issue #21327 reporta checklist viejo cuando el trabajo terminó sin `update_plan` |
| **OpenCode** | `todowrite` con `content`, `status`, `priority` y `activeForm` opcional; reemplaza la lista | `pending`, `in_progress`, `completed`, `cancelled` | Panel lateral de todos y vista completa | `cancelled` es un estado de primera clase; no todo lo planeado se hace |
| **Gemini CLI** | `write_todos` con `description` y `status`; reemplaza la lista entera | `pending`, `in_progress`, `completed`, `cancelled`, `blocked` | Indicador sobre la entrada y vista completa con `Ctrl+T`; solo un `in_progress` | `blocked` separa «no puedo» de «no quiero»; el progreso se ve sin abrir nada |

Fuentes consultadas: documentación de `TodoWrite` de Claude Code y sus guías de uso; la guía de prompting de Codex y el issue `openai/codex#21327`; `todowrite.txt` de OpenCode y su documentación de herramientas; `docs/tools/todos.md` y `write-todos.ts` de Gemini CLI. Fecha: 2026-12-09.

**Lo que AETHER ya tiene y ellos no siempre:** un backlog real de llamadas que se ejecutan tras una confirmación, y un render de estados por paso en la vista de pruebas en vivo (`live_test_view.rs:279-287`: `●` corriendo, `○` pendiente, `✓` hecho, `✕` fallido, más barra de progreso). Ese es el precedente interno exacto que conviene reutilizar.

---

## 6. Alternativas

### A. Retocar la constelación sin cambiar el protocolo

**Qué es.** Mantener `Vec<String>`, añadir un contador `done` publicado por el motor y pintar `✓` para el prefijo hecho, `●` para el actual y `·` para el resto. En el riel, dibujar 2-4 filas en vez de una.

**Ventajas.** Cambio pequeño, sin tocar `AetherEvent` ni la herramienta; reutiliza el render y las pruebas actuales. Da el 80 % de la sensación de checklist.

**Límites.** El motor no sabe qué está hecho: el envelope publica «lo que queda», no «lo que había». Solo el backlog podría reconstruir un prefijo. No hay estados de fallo/cancelado, no hay recibo, no hay historial. Sirve como primer corte visual, no como solución.

**Coste:** 1 rebanada. **Riesgo:** bajo.

### B. Tareas con estado de extremo a extremo

**Qué es.** Sustituir `Vec<String>` por `Vec<TaskItem>` con `id`, `label`, `active`, `status`, `origin` y `updated_at`; ampliar `propose_tasks` para aceptar objetos (y seguir aceptando textos); mapear el backlog a los mismos estados; que el panel y el render usen el nuevo tipo. Un solo `in_progress`; los completados permanecen hasta que el turno cierra.

**Ventajas.** Es la forma que ya usan los cuatro agentes; resuelve P2, P4, P5, P6 y P10. Permite progreso `2/5`, duración del paso actual, `blocked`/`cancelled` y un recibo final. El estado puede derivarse de las llamadas ejecutadas, no solo de lo que el modelo dice.

**Límites.** Toca el evento serializado, la herramienta nativa, el backlog, el panel, el render y las pruebas. Hay que decidir la compatibilidad con clientes que lean `tasks` como `string[]`.

**Coste:** 3-4 rebanadas. **Riesgo:** medio (protocolo y pruebas).

### C. Lista derivada solo de las acciones ejecutadas

**Qué es.** No aceptar un plan del modelo: cada llamada encolada o ejecutada es una fila; el estado sale del resultado real (`ToolStart` → en curso, `Tool` ok → hecha, `Tool` error → fallida).

**Ventajas.** Veracidad máxima: la lista no puede mentir porque no hay declaración. Resuelve P6 de raíz y no depende del prompt.

**Límites.** Pierde el plan legible y el «qué viene después»; una llamada `read_file` no es una tarea humana. Mezcla herramientas con intención. Como única solución empeora la experiencia.

**Coste:** 2 rebanadas. **Riesgo:** bajo técnico, alto de producto.

### D. Plan como entrada del historial

**Qué es.** Guardar el plan como una entrada propia de la conversación (`Entry::Plan`) que se actualiza en el sitio, sobrevive al scroll, se guarda con el turno y se puede recuperar con `/resume`. La cabecera queda como resumen compacto (`Plan · 2/5`).

**Ventajas.** Resuelve P3, P7 y P12. Da el recibo que hoy no existe y hace que el plan sea parte de la conversación, no un HUD efímero. Es el complemento natural de B.

**Límites.** `Entry` no se persiste: el historial guarda `AetherTurn { role, text }` (`persistence.rs:378-383`), así que hay que añadir una columna/tabla o guardar un recibo en el texto del turno. La maquetación del log se invalida cuando cambia una fila.

**Coste:** 2-3 rebanadas (la persistencia completa, 1 más). **Riesgo:** medio.

### E. Solo prompt: pedirle al modelo que actualice la lista

**Qué es.** No tocar la UI; añadir al prompt la obligación de llamar a `propose_tasks` al empezar y después de cada paso.

**Ventajas.** Coste casi cero.

**Límites.** Es exactamente el fallo que documenta Codex: el panel queda viejo si el modelo no llama. Sin estados ni render, el usuario sigue viendo un contador. Se puede usar como apoyo de B, nunca como alternativa.

**Coste:** 0,5 rebanadas. **Riesgo:** alto de confianza.

### 6.1 Comparación

| Criterio | A. Retoque | B. Estados | C. Solo acciones | D. Historial | E. Solo prompt |
|---|---|---|---|---|---|
| Veracidad del estado | Baja (prefijo supuesto) | Alta (modelo + evidencia) | Muy alta | Alta | Baja |
| Se ve en el riel | Sí, si se dibuja | Sí | Sí | Sí (resumen) | No |
| Progreso `N/M` | Aproximado | Sí | Sí | Sí | No |
| Completados permanecen | No | Sí (hasta cerrar) | Sí | Sí (`/resume`) | No |
| Fallo / cancelado / bloqueado | No | Sí | Sí | Sí | No |
| Conserva el plan al confirmar | No | Sí (merge) | No aplica | Sí | No |
| Cambia el protocolo | No | Sí | No | Sí (persistencia) | No |
| Depende del modelo | Mucho | Medio | Nada | Medio | Total |
| Esfuerzo | Bajo | Medio | Bajo | Medio | Muy bajo |
| Riesgo | Bajo | Medio | Bajo | Medio | Alto de producto |

### 6.2 Recomendación

**B como columna vertebral, D como memoria, A como primer corte visible y C como red de seguridad.** En concreto:

1. **Corto plazo:** A + la parte de B que no cambia el protocolo (dibujar varias filas en el riel, `✓/●/·`, conservar el plan al abrir una confirmación). Esto ya elimina P1 y P5, y mitiga P2.
2. **Siguiente:** B completo (estados, `active`, `origin`, un solo `in_progress`, backlog mapeado, recibo final). Elimina P4, P6 y P10.
3. **Después:** D (entrada de plan persistida y `/tasks`) y C como capa de veracidad para las llamadas que el modelo no declaró.
4. **Nunca solo E:** el prompt ayuda, pero la UI no puede depender de que el modelo se acuerde.

---

## 7. Diseño recomendado

### 7.1 Modelo de datos

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskItem {
    /// Estable dentro del turno: conserva la fila cuando cambia el estado.
    pub id: String,
    /// Etiqueta imperativa: «Leer el módulo del selector».
    pub label: String,
    /// Etiqueta en presente mientras corre: «Leyendo el módulo del selector».
    pub active: Option<String>,
    pub status: TaskStatus,
    pub origin: TaskOrigin,
    /// Para el recibo y la duración: ms desde que entró en `in_progress`.
    pub started_ms: Option<u64>,
    pub finished_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus { Pending, InProgress, Completed, Failed, Cancelled, Blocked }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOrigin { Plan, QueuedCall, QueuedMessage }
```

Reglas:

- **La lista es la verdad completa del turno**, no «lo que queda». Se reemplaza entera, como en Claude Code y Gemini.
- **Exactamente un `InProgress`** mientras queden pasos. El motor rechaza una lista con dos (error de herramienta, como Gemini) o la corrige a uno.
- **Los `Completed` no se borran al avanzar**; se borran al cerrar el turno, después de mostrar el recibo.
- **`Failed`, `Cancelled` y `Blocked` son estados reales.** No se disfrazan de pendientes.
- **`origin` separa el plan del ruido:** las llamadas encoladas y los mensajes de chat no cuentan en el denominador del plan.
- **Compatibilidad:** `TaskItem` deserializa también desde un `string` (label = texto, status = `Pending`, origin = `Plan`), y `propose_tasks` acepta `["texto", …]` además de objetos. Así los prompts y pruebas actuales siguen funcionando.

### 7.2 De dónde sale cada estado

| Fuente | Cómo llega | Estado |
|---|---|---|
| `propose_tasks` / `reply.tasks` | Declaración del modelo | El que declare; si no declara, `Pending` |
| `AetherEvent::ToolStart` | La llamada empieza | Pasa a `InProgress` la fila del paso que esa llamada ejecuta; si no hay correspondencia declarada, no se toca el plan |
| `AetherEvent::Tool { ok: true }` | La llamada termina bien | `Completed` para el paso que ejecutaba |
| `AetherEvent::Tool { ok: false }` | La llamada falla | `Failed` (no `Completed`) |
| `ToolWaiting` | La llamada se detiene en una pregunta | Sigue `InProgress`; el turno espera |
| Confirmación rechazada / vencida | El usuario no autoriza | `Cancelled` si la pregunta se cierra y el paso no se reanuda; si se reanuda, sigue su curso |
| `Cleared` / stop | Se abandona el turno | `Cancelled` para lo que no se hizo |
| Respuesta final | El turno cierra | `Completed` con `✓?` si el modelo lo declara sin evidencia; `Completed` si hay evidencia; `Pending` si no lo declaró |

**La regla de oro:** la UI nunca inventa un `Completed`. Si el modelo dice «hecho» pero no hubo ninguna llamada ni resultado desde que empezó el paso, se pinta `Completed` con una marca tenue `✓?` y el recibo dice «sin verificar». Si el modelo no dice nada y el paso sigue en curso al llegar la respuesta final, no se marca como hecho: queda `Pending` y el recibo lo nombra. Es preferible un plan incompleto a un plan mentiroso.

### 7.3 Evento y herramienta

- `AetherEvent::Tasks { tasks: Vec<TaskItem> }` (`aether.rs:145`). Se mantiene el nombre del evento y del campo para no romper el console; el serializador añade los campos nuevos.
- `propose_tasks` (`native_turn.rs:240-250`) pasa a:

```json
{
  "tasks": [
    { "id": "1", "label": "Leer el módulo del selector", "active": "Leyendo el módulo del selector", "status": "in_progress" },
    { "id": "2", "label": "Escribir las pruebas", "status": "pending" }
  ]
}
```

  La descripción debe decir: «Reemplaza la lista completa. Marca `completed` solo cuando el paso esté hecho y verificado; mantén exactamente un `in_progress` mientras quede trabajo; usa `cancelled` o `blocked` cuando corresponda.»
- `Backlog::pending_labels` (`backlog.rs:203-207`) pasa a devolver `Vec<TaskItem>` con `origin: QueuedCall`; el paso que se está ejecutando se publica como `InProgress` antes de `dispatch_call` (`backlog.rs:427`) y como `Completed`/`Failed` después (`433`).
- **Merge al abrir una confirmación:** `keep_backlog` (`backlog.rs:336-353`) no reemplaza el plan; fusiona por `id`/etiqueta. El paso que la tarjeta está confirmando queda `InProgress`; las llamadas que quedan detrás, `Pending`; el resto del plan se conserva. En nativo, `after_ask` recibe los pasos que el modelo declaró (hoy recibe `&[]`: `native_turn.rs:471`).

### 7.4 Render

**Riel (por defecto).** Una cabecera y hasta 4 tareas (5 filas como máximo) sobre la conversación, solo mientras haya tareas:

```text
 ✦ Plan · 2/5
 ✓ Leer el módulo del selector                    18 s
 ● Escribir las pruebas                          12 s
 · Actualizar la documentación
 · y 2 más · /tasks
```

- El encabezado lleva el progreso `hechas/total` del plan, sin contar mensajes en cola. Dice `Plan` si la lista la declaró el modelo y `Tareas` si solo son llamadas encoladas. Si hay mensajes, se dice aparte: `· 2 mensajes`.
- Cada fila: glifo + etiqueta. El `active` sustituye a `label` mientras está `InProgress`.
- Si el alto no da para 4 filas, se recorta a 2 y luego a una sola línea: `✦ 2/5 · Escribiendo las pruebas · /tasks`.
- Nunca quita más de lo que deja: el cuerpo de la conversación conserva al menos 3 filas; la lista no crece más de 5 filas ni del 30 % del alto.

**Vista clásica.** La constelación actual se conserva, con estados:

```text
✦ Plan · 1/4
✓  Leer el módulo del selector
│
✦─ Escribir las pruebas
│
·─ Actualizar la documentación
┊
◌  revisa también el modo oscuro
```

- `✓` completado: glifo `✓` (o `✓?` si no hay evidencia), color `MUTED`, sin hilo.
- `✦` (titila) en la constelación y `●` en el riel: en curso, `TEXT`, con hilo `│` hasta el siguiente en la vista clásica.
- `·`: pendiente, `MUTED`.
- `✕`: fallido, `RUBY`; `⊘` o `–`: cancelado, `NEUTRAL`; `⏸`: bloqueado, `AMBER`.
- `◌`: mensaje en cola, con línea punteada; no entra en el progreso.
- El estado se distingue **por forma además de color** (WCAG 1.4.1); `MUTED` sobre `NIGHT` da 4,67:1 y se mantiene para texto secundario, pero el glifo es el que informa.

**Vista completa.** `/tasks` abre un modal con la lista entera, sin recortes, con origen, duración y el paso actual; se cierra con `Esc`. En una fase posterior, `Ctrl+T` como atajo (antes hay que comprobar que el host de terminales no lo reserve; hoy no aparece en la tabla de `keys.rs`, pero la decisión merece su propia prueba).

### 7.5 Recibo al terminar

Al cerrar el turno, antes de vaciar la lista:

- Si todo se completó: una fila quieta en el log: `✦ Plan completado · 5/5 · 42 s`.
- Si quedó algo: `✦ Plan · 3/5 · quedaron: Actualizar la documentación; y 1 más`.
- Si hubo fallos: `✦ Plan · 3/5 · 1 falló: Escribir las pruebas`.

Ese recibo es texto del turno, así que `/resume` y `/export` lo recuperan sin cambiar el esquema de la base, y `/compact` lo lleva al resumen. La persistencia estructurada del plan (para volver a abrirlo interactivo) es la fase 3b y puede esperar.

---

## 8. Plan por fases

### Fase 0 — Este documento

- Entregable: `docs/aether-chat-tasks-ux.md`.
- Criterio: código real citado, alternativas comparadas, recomendación y fases.
- No toca código.

### Fase 1 — Modelo, evento y herramienta (2 rebanadas)

**Cambios**

1. `TaskItem`, `TaskStatus`, `TaskOrigin` en `aether/protocol.rs` o un módulo `aether/tasks.rs`; deserialización tolerante desde `string`.
2. `AetherEvent::Tasks { tasks: Vec<TaskItem> }` (`aether.rs:145`); `live_tasks: Mutex<Vec<TaskItem>>` (`aether.rs:498`); `publish_tasks` (`backlog.rs:381`) con comparación por valor.
3. `propose_tasks` acepta objetos y textos; valida un solo `in_progress`; conserva `id` o lo deriva; publica `Completed` sin borrar.
4. `Backlog::pending_labels` devuelve `TaskItem` con `origin: QueuedCall`; marca el actual `InProgress` antes de ejecutar y `Completed`/`Failed` después (`backlog.rs:203-207`, `427-433`).
5. `keep_backlog` fusiona plan y backlog en vez de reemplazar (`backlog.rs:336-353`); en nativo, pasar los pasos declarados a `after_ask` (`native_turn.rs:471`).
6. `clean_steps` deja de recortar a 8 para el plan (mantener el tope en las llamadas encoladas); el recorte de 160 caracteres se queda solo para la fila, no para el dato.

**Pruebas**

- `native_turn/tests.rs`: `propose_tasks` con objetos, con textos, con dos `in_progress` (error), con `completed` que permanece.
- `backlog_tests.rs`: una confirmación conserva el plan; una llamada ejecutada pasa a `Completed`; una rechazada a `Failed`.
- Serialización: un `TaskItem` viejo (`string`) sigue leyéndose; el JSON nuevo incluye `status` y `origin`.
- `aether/tests.rs` y `dispatch/tools_tests.rs`: los asserts de `pending_tasks()` se adaptan al nuevo tipo sin cambiar la intención.

**Aceptación:** el motor puede publicar un plan de 5 pasos, ejecutar el segundo y publicar `2/5` sin que el modelo vuelva a declarar nada.

### Fase 2 — Pantalla (2 rebanadas)

**Cambios**

1. `Panel::pending_tasks` devuelve `Vec<TaskItem>` y conserva `queue_len` para los mensajes (`panel.rs:1909-1911`).
2. `constellation::Pending` recibe `&[TaskItem]`; `lines` pinta `✓/●/·/✕/⊘/⏸/◌` y el encabezado `Plan · h/t` (`constellation.rs:64-170`).
3. En el riel, `chat::render` dibuja el bloque de 2-4 filas cuando hay figura **y** cuando no (`chat.rs:2246-2282`); sin figura ya no se queda en `heading(count)`.
4. `AetherEvent::Tasks` sigue sin despertar animación por sí solo; el titileo queda para el `InProgress` con turno corriendo (`chat.rs:792`, `constellation.rs:102-110`).
5. `state_pill` no repite lo que ya dice la lista; la fila viva sigue siendo la única que dice la fase (`chat.rs:2243-2248`).

**Pruebas**

- `constellation/tests.rs`: con 5 tareas y una hecha, la primera fila es `✓` y el encabezado dice `1/5`; con una en curso, titila solo esa; un mensaje en cola no suma al denominador; con poco alto se pliega y cuenta.
- `panel/tests.rs`: en riel se ven 3 etiquetas; al abrir una confirmación el plan sigue; al vencer, se limpia; al terminar, queda el recibo.
- `chat/tests.rs`: el bloque no quita al cuerpo más de lo permitido en 80×24 y 120×30.
- Contraste: `theme/tests.rs` para los pares nuevos (`✓` sobre `NIGHT`, `✕` sobre `NIGHT`, `⏸` sobre `NIGHT`).

**Aceptación:** en la interfaz por defecto, con 3 tareas, se leen las 3 etiquetas y el progreso sin abrir nada; al confirmar, la tarea que se confirma sigue visible como en curso.

### Fase 3 — Historial y vista completa (2 rebanadas, 3b opcional)

**3a, sin esquema nuevo**

1. `Entry::Plan { done, total, rows, outcome }` en el log; se actualiza en el sitio mientras el turno corre y se congela al cerrar (`chat.rs:243-282`).
2. Recibo de texto en la respuesta final (§7.5), que ya viaja en `AetherTurn.text` (`persistence.rs:378-383`).
3. `/tasks` como `Entry::Output`/modal de solo lectura con la lista completa; documentarlo en `docs/aether-tui-commands.md`.

**3b, persistencia estructurada (opcional)**

4. Guardar el plan del turno (JSON) junto al turno, en una columna o tabla nueva; al `/resume`, reconstruir `Entry::Plan` con sus estados finales. Solo si 3a se queda corta.

**Pruebas:** `/resume` muestra el recibo; `/export` lo incluye; `/tasks` abre y cierra; el modal no rompe el scroll ni la búsqueda.

**Aceptación:** después de reiniciar, una conversación recuperada dice cómo terminó el plan (y, con 3b, qué plan tenía).

### Fase 4 — Veracidad y pulido (2 rebanadas)

1. **Evidencia:** cada `Completed` guarda la última llamada que lo respaldó (`origin`/`evidence`); sin evidencia, `✓?` y «sin verificar» en el recibo.
2. **Plan viejo:** si pasan N llamadas (p. ej. 6) sin `propose_tasks` y hay un `InProgress`, una nota quieta `plan sin actualizar` y un recordatorio al modelo en el siguiente paso (el mismo patrón de «3 rondas sin `todo_write`» de Claude Code). No se inventa el estado.
3. **Duraciones:** `started_ms`/`finished_ms` para `18 s` en la fila y `42 s` en el recibo; solo si el reloj del turno está disponible.
4. **`activeForm`:** usar `active` en la fila en curso y en la fila viva; el resto, `label`.
5. **Accesibilidad:** glifos distintos por estado, no solo color; `MUTED` 4,67:1 se mantiene para lo secundario; probar `claro` y `alto-contraste`.
6. **Documentación:** actualizar `docs/aether-tui.md` (§ «La constelación de pendientes», línea 3785) y `docs/aether-native-tools.md` (la descripción de `propose_tasks`).

**Aceptación:** un turno que declara 5 pasos, ejecuta 3 y falla 1 muestra `2/5` hechas, un `✕` y un recibo que nombra el fallo; el plan no desaparece al confirmar; al reanudar, se sabe cómo terminó.

---

## 9. Qué no hacer

- **No añadir una segunda cola.** El plan, el backlog y los mensajes en cola son tres cosas distintas; se unen en una sola lista con `origin`, no en tres paneles.
- **No animar todas las filas.** El titileo de una sola celda es una decisión de bajo consumo (`motion.rs`, `constellation.rs:33-36`); una lista animada entera despertaría el bucle y contradice el tope de 10 fps.
- **No crecer la cabecera sin límite.** El chat es la superficie principal; la lista no puede comerse la conversación en 80×24.
- **No confiar solo en el prompt.** El issue de Codex es la prueba: la UI quedaría vieja. El prompt es apoyo, no mecanismo.
- **No marcar `Completed` por intención.** Un check falso es peor que un pendiente honesto.
- **No persistir el plan en el texto del modelo** como única fuente si se quiere reabrir interactivo; el recibo de texto es para el historial, no para el estado vivo.
- **No romper `AetherEvent::Tasks`.** El console y las pruebas lo leen como `{"type":"tasks","tasks":[...]}` (`dispatch/tools_tests.rs:2914-2918`); la compatibilidad desde `string` es obligatoria.

---

## 10. Evidencia que falta (para la fase 1)

Este documento no ejecutó la TUI. Antes de implementar conviene una prueba manual corta, con el motor real, que confirme:

1. Que en el riel la cabecera de una fila es todo lo que se ve (lectura del código: sí; pantalla real: pendiente).
2. Que `propose_tasks` + una confirmación deja la lista vacía en nativo (lectura: `native_turn.rs:471` con `&[]`; pantalla real: pendiente).
3. Que el plan desaparece al llegar la respuesta final y no queda rastro en `/resume` (lectura: `aether.rs:2953`, `persistence.rs:378-383`; pendiente).
4. Que `MUTED` y los glifos se leen en los tres temas y en una consola Windows real (cálculo WCAG: 4,67:1; pendiente de ver).

Con esas cuatro observaciones se cierra la fase 0 y se abre la fase 1 sin sorpresas.

---

## 11. Referencias

**Código de esta rama**

- `src-tauri/src/aether.rs:145` (`Tasks`), `:498` (`live_tasks`), `:2889-2892`, `:2953`, `:3076`; `:1027` (`plan_rules`).
- `src-tauri/src/aether/protocol.rs:4-16` (`Reply.tasks`).
- `src-tauri/src/aether/backlog.rs:21-22`, `:26`, `:120-124`, `:155-174`, `:203-207`, `:336-353`, `:381-387`, `:405-473`.
- `src-tauri/src/aether/native_turn.rs:228-251` (`effect_free_tools`), `:298-313` (`propose_tasks`), `:471`, `:490`.
- `src-tauri/src/tui/chat/constellation.rs:50-170`.
- `src-tauri/src/tui/chat/panel.rs:578`, `:1909-1911`, `:2031-2032`, `:2054-2055`, `:2189-2194`, `:2302`.
- `src-tauri/src/tui/chat.rs:243-282` (`Entry`), `:792`, `:2243-2288`.
- `src-tauri/src/tui/universe.rs:262-285`; `src-tauri/src/tui/interface.rs:31`; `src-tauri/src/tui/universe/figure.rs:58-59`.
- `src-tauri/src/tui/live_test_view.rs:279-287`; `src-tauri/src/live_test.rs:274`, `:285-329`.
- `src-tauri/src/persistence.rs:378-383` (`AetherTurn`).
- `src-tauri/src/tui/chat/panel/tests.rs:895-905`.
- `docs/aether-tui.md:3785-3793`; `docs/chat-design-proposals.md:44`, `:181-191`; `docs/aether-native-tools.md:10`.

**Otros agentes (consultado el 2026-12-09)**

- Claude Code: `TodoWrite` (content/activeForm/status), lista visible y `Ctrl+T`.
- Codex CLI: `update_plan` (step/status, un `in_progress`), vista de plan; opt-in desde 0.152; issue `openai/codex#21327` sobre checklist viejo.
- OpenCode: `todowrite` (pending/in_progress/completed/cancelled, prioridad, `activeForm`), panel lateral.
- Gemini CLI: `write_todos` (pending/in_progress/completed/cancelled/blocked), indicador sobre la entrada y `Ctrl+T`.
