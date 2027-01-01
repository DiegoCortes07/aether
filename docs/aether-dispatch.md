# Despachar agentes y administrar misiones

**Para encargar un cambio en una rama aparte**, escribe en el chat una misión como esta. Sustituye `tienda` por un repositorio permitido con al menos un commit.

```text
/mission tienda Documenta cómo validar un pedido. Incluye un ejemplo válido y otro inválido. No cambies el código.
```

También puedes pedirlo con tus palabras: «Lanza a Codex en tienda para documentar cómo validar un pedido». Si solo quieres [abrir una terminal](terminal-host.md), usa `/new codex`: no presupongas que trabajará en una rama aislada.

Una petición positiva y explícita para crear, iniciar o despachar un agente o una misión se conserva aunque sea pequeña. También se despacha el desarrollo claramente extenso; preguntas, menciones, negaciones y alcance ambiguo no se convierten por sí solos en una misión. En esos casos el modelo decide según la tarea completa.

Las operaciones cotidianas y la reparación de fallos siguen en el chat: para una instalación, configuración, comando general o reparación de un comando se usa la herramienta de operación con sus límites vigentes y sin pedir permiso por cada comando, no se crea una misión solo porque algo falló. Las rutas ya dedicadas —por ejemplo Git, servidores y compilación— siguen usando sus herramientas propias; para [compilar](compute/build-location.md), se prefiere la VM compatible, nunca se cambia de la nube a tu PC en silencio.

## Flujo recomendado

1. **Elige la tarea y el destino.** En la [pantalla de inicio](launch-picker.md), **Este PC** es la opción inicial. Si se ofrece **Máquina virtual**, puedes [enviar la tarea a una VM preparada](compute/launch-location.md). Ejemplo: «Implementa exportar a CSV en el listado de informes; conserva el filtro actual, añade pruebas y no cambies la API». Una misión aislada parte del commit indicado, no de los cambios sin confirmar de tu carpeta.
2. **Elige el agente y sus opciones.** Revisa el modelo, el esfuerzo o el perfil, los adjuntos y los riesgos. En el último paso, **M** o un clic activa o desactiva [`/swarm` en Antigravity y `/ultracode` en Claude Code](launch-picker.md#modos-de-despacho).
3. **Lee el pie y pulsa Enter.** La misión empieza en la revisión que mostró la pantalla; los cambios sin commit de tu checkout no se trasladan al worktree. **Esc** cancela sin iniciar nada.
4. **Comprueba qué recibió y qué hizo.** Observa la sesión (pulsa **h** en el radar para leer el [encargo completo](aether-handoffs.md)), `/missions` y `/diff <misión>`. Para un envío a una VM, consulta [`/nube` y los trabajos del proyecto](compute/ask.md#cómo-está-la-máquina). «Terminó sin error» no prueba que cumplió la tarea.
5. **Decide por separado si integras.** Pide `/merge <misión>` para integrar o `/discard <misión>` para eliminar la rama y el worktree de una misión. Son comandos distintos y ninguno hace push. Publicar ramas requiere un pedido explícito.

## Recomendación y selección

El router clasifica el texto por palabras clave (interfaz, backend, refactorización, documentación, búsqueda o revisión) y propone las tres mejores opciones de agente y modelo entre los programas disponibles. Las ordena por los resultados públicos de cada modelo en ese tipo de trabajo y por la cuota que queda. En [Cómo se recomienda un agente](aether-agent-routing-decisions.md) están las medidas, los pesos y las fuentes.

La recomendación no es una garantía de capacidad: comprueba que el host tiene la CLI, sesión y permisos que necesitas. Un programa que no aparece como disponible no se instala ni se autentica por AETHER.

En el chat de terminal, elegir en la pantalla de inicio es la confirmación. AETHER no convierte una recomendación en una elección silenciosa: **nada se inicia hasta tu Enter**. Un «sí» escrito en el chat vale lo mismo: toma lo que la pantalla tiene marcado y lanza, sin un segundo «sí». Si la tarea tiene un riesgo, hay un presupuesto agotado o queda algo que la pantalla no pudo decir, [revisa la tarjeta](launch-picker.md#cuándo-sigue-preguntando-el-chat) con su «sí» o su `AUTORIZO PELIGRO`; ahí, **cambiar modelo** vuelve a la pantalla. Las autorizaciones de peligro no se sustituyen por un «sí».

En **Este PC**, el selector depende de los programas locales. En **Máquina virtual** puedes elegir un agente que no tengas instalado aquí: que aparezca en la lista no garantiza que haya una cuenta preparada en la VM. Si no hay una apta, Aether no traslada la tarea al PC. En OpenCode, el modelo elegido debe existir en la configuración de OpenCode; Aether no ofrece un catálogo propio para ese programa.

## Carpeta y aislamiento

- Para una misión Git, AETHER registra repositorio, commit base, rama y worktree aislado. Solo el handoff y la revisión registrada son el punto de partida; cambios locales no confirmados no se copian.
- Las carpetas de trabajo permitidas pueden aparecer en el selector como opciones aprobadas. `@ruta` identifica la carpeta opcional de `/new`; la tarjeta indica si se usa un worktree o una carpeta directa.
- El modo carpeta directa se aplica tanto a **carpetas sin Git** como a **repositorios Git que todavía no tienen commits** (donde no es posible crear una rama ni un worktree aislado). En ambos casos, en lugar de rechazar o provocar reintentos, AETHER advierte de la situación real y de que el agente trabajará directamente en la carpeta, permite elegir agente y modelo en la pantalla de inicio, conserva la tarea o handoff original (sin instrucciones de commit en rama) y mantiene la evaluación de riesgo y la confirmación habitual obligatoria. No crea rama/worktree ni produce un diff Git equivalente al aislamiento de una misión Git. Los repositorios Git normales con commits conservan el aislamiento en worktree (y siguen rechazando `isolation: "folder"`); los repositorios *bare* siguen rechazándose.
- Una ruta equivocada, repositorio no permitido o recurso que cambió desde la propuesta puede ser rechazado. Vuelve a seleccionar la carpeta y revisa la tarjeta actual; no des por hecho que el intento se inició.

## Formas de iniciar

| Entrada | Para qué sirve |
|---|---|
| Solicitud en lenguaje natural | Describe objetivo, repo y restricciones; el asistente prepara una propuesta con handoff. |
| `/mission <repo> <tarea>` | Propone una misión Git para ese repositorio y tarea; todavía debes elegir en la pantalla de inicio o aprobar la tarjeta. |
| `/new <programa> [carpeta] [tarea]` | Abre el flujo de lanzamiento de terminal. `@ruta` puede nombrar la carpeta antes de la tarea; no es una misión aislada salvo que la tarjeta indique worktree. |
| `/compare <repo> <modelo-A> <modelo-B> <tarea>` | Prepara dos candidatas para una tarea compartida; permite separar la tarea de los criterios de aceptación con una barra vertical. |
| `/profile [nombre]` | Lista o selecciona un perfil de Gentle Shell; afecta futuros lanzamientos. |

`/mission`, `/new` y `/compare` validan carpeta, programa y modelo antes de lanzar. Si algo falla, corrige el campo señalado. Cada misión mantiene su ID, base, rama y estado. Una misión fallida no acredita ni cancela las demás.

## Seguimiento y recuperación

### Aviso explícito de una tarea pendiente

El seguimiento proactivo enlaza una solicitud con una identidad observada concreta. «Avísame cuando termine Claude» solo se puede asociar cuando hay una única sesión raíz visible de Claude; si hay varias o la fuente no es inequívoca, no se elige una por antigüedad. También se puede indicar una referencia visible (`#etiqueta`) o seleccionar la sesión en Radar cuando la frase dice «este/ese agente». Una selección no sustituye una referencia escrita que no se pudo resolver.

Los informes del agente siguen siendo informes, no verificaciones. Un recibo local de verificación solo se enlaza cuando coincide la sesión, el proyecto y el origen `verify_run`, y contiene hora y commit concretos; el aviso describe ese commit y esa ejecución como evidencia histórica, nunca como estado actual, integración o instalación. Una señal de permiso, bloqueo, fallo o actividad posterior explica qué revisar; no responde permisos ni ejecuta acciones. Las alertas tempranas del monitor siguen sujetas a la opción proactiva existente. Las señales solo se consideran para la identidad y el chat enlazados, y se descartan para sesiones ocultas o carpetas internas. Si la evidencia no conserva el vínculo exacto tras reiniciar, Aether no lo reconstruye por nombre.

En un chat guardado, selecciona la sesión en Radar y escribe **«avísame cuando termine»**. También puedes indicar una etiqueta única, por ejemplo «avísame cuando termine #12345678». AETHER confirma si pudo registrar el aviso. Mencionar una tarea no lo registra. Si el modelo promete avisarte, lo que deja es [una espera](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo), que termina al cerrar AETHER. El aviso final de una misión de este chat [llega solo](#qué-te-cuenta-el-chat-de-una-misión). Para que el modelo siga trabajando con su resultado, pídeselo: «mantenme al tanto» o «cuando terminen, intégralas».

- **Consultar o cancelar:** «¿Qué avisos tengo pendientes?» o «ya no me avises #12345678». El aviso pertenece a ese chat, a la fuente de los eventos y al identificador completo de la sesión. Si dos fuentes usan el mismo identificador, Aether no registra el aviso. Copiar mensajes a otro chat no lo activa. Al deshacer la solicitud, borrar el chat u ocultar al agente, el aviso desaparece.
- **Qué llega solo:** con AETHER abierto y ese chat activo, un informe de cierre reciente del agente principal produce un aviso, aunque estés hablando de otro tema. Si está activa la proactividad, también puede llegar una advertencia previa de bloqueo, inactividad, fallo repetido o conflicto de edición. Una confirmación abierta o un turno en curso aplazan el aviso.
- **Límites:** el seguimiento se conserva al reabrir el chat, pero depende de los eventos que Radar aún pueda observar. No confunde una pausa ni el cierre de una terminal con un trabajo entregado. Si detecta un reinicio, cierra el aviso anterior sin atribuirle el resultado nuevo. No verifica cambios, contesta permisos, ejecuta tareas ni integra ramas.

Es distinto de `/watch`, que sigue el estado de una terminal alojada durante la ejecución actual.

### Seguimiento autónomo en 5 niveles, conflictos, Compute y `/triage`

El seguimiento de objetivos abiertos opera en segundo plano dentro del hilo de vigilancia existente (`Lookout`), sin abrir hilos adicionales ni ejecutar acciones sin confirmación:

- **Cinco niveles de proactividad:** `silent` (solo estado interno), `informative` (se guarda diferido y aparece al retomar o consultar con «¿cómo vamos?»), `relevant` (avisa en reposo si el tema coincide o no estás enfocado en otro objetivo, respetando el límite horario configurado), `blocking` (interrumpe incluso en otro tema usando ranuras de emergencia reservadas: permisos, preguntas, fallos de verificación, colisiones, cambios de decisión que invalidan trabajo en curso o desbloqueos verificados de un objetivo bloqueado) y `critical` (inmediato en reposo: bucles de fallo activo o cortes vencidos de gasto en Compute).
- **Continuidad entre chats y recuperación tras reinicio:** las novedades de objetivos no restringidos llegan aunque hayas abierto otra conversación de la misma familia; los objetivos marcados como `restricted` permanecen estrictamente confinados a su proyecto o chat de origen. Al reiniciar Aether, las novedades acumuladas fuera de línea se agrupan en un único resumen priorizado y se deduplican mediante claves normalizadas para no repetir eventos reinyectados (`bf-`).
- **Avisos de conflictos y Compute (solo lectura):** Aether avisa de posibles colisiones de archivos (`FileCollision`) y de decisiones o cancelaciones que afectan al trabajo en curso. Tener varias misiones en el mismo proyecto no genera un aviso. Aether no detiene agentes automáticamente. Si existe `compute/runs.db`, consulta en modo solo lectura cortes vencidos/próximos y VMs encendidas inactivas (`>= 30 min`) sin crear la base de datos ni abrir SSH.
- **Modelo auxiliar opcional `/triage [off|auto|<motor> [modelo]]`:** apagado por defecto (`off`, enrutamiento puramente determinista). Solo admite APIs de texto directas sin herramientas o `local` (nunca lanza agentes CLI en segundo plano y, si el chat activo usa `local`, jamás envía datos a la nube), con cuotas estrictas (`<= 8 KiB`, `<= 10 s`, máximo 1 llamada cada 60 s y 20/hora) y repliegue silencioso al camino determinista ante cualquier error. También puede actuar como respaldo de `/synthesis` cuando el chat principal usa un motor CLI.

### Pedir varios agentes en un mensaje

Pide todos en la misma frase, por ejemplo «deja agentes en los 3 proyectos» o «lanza un agente en web, otro en móvil y otro en datos»; también como pregunta: «¿puedes lanzar uno en web y otro en móvil?». AETHER los prepara todos, sin que tengas que pedir los que faltan. La pantalla del primero lista también los demás, cada uno con su modelo y su tarea, bajo «También lanza»; si confirmas en la tarjeta, bajo «Con este mismo «sí» también lanzo». Solo entran en esa lista las misiones en su propia rama. Un agente en una carpeta directa, o uno con una tarea de riesgo, tiene su propia pantalla. Di cuántos son o nombra los proyectos: si la frase no lo deja claro, AETHER entiende un solo agente.

| Si respondes | Qué pasa |
|---|---|
| Enter en la pantalla, o «sí» en la tarjeta | Inicia ese agente y los que lista; después sigue con los que quedan aparte. |
| «No» en la tarjeta | Salta solo ese agente y sigue con el siguiente. |
| Esc en la pantalla | Cancela ese agente y los que esperaban detrás. |
| Otra cosa, por ejemplo «con otro modelo» | Cierra la pregunta y no ejecuta nada de lo que esperaba. Cuando AETHER vuelve a proponer ese agente, sigue también con los que faltaban. |
| «Solo ese» u «olvida los otros» | Descarta los que faltaban. |
| «Para», «para todo» o **Ctrl+X** | Detiene el resto. |

Si una pregunta vence, no se inicia nada: vuelve a pedirlo y AETHER retoma lo que faltaba. Lo que quedó de una pregunta cerrada se olvida después de tres mensajes. Lo mismo vale para enviar mensajes a varios agentes y para un pedido con dos partes, como «detén los agentes y luego dime si tengo la última versión».

Si algo del pedido queda sin hacer, la respuesta lo nombra: «Quedó pendiente: … (van 1 de 3; faltan: …)».

Si la guarda de seguridad bloquea uno de los agentes, o su lanzamiento falla, los demás siguen adelante:

- El chat dice cuál no salió y por qué: «No se ejecutó: dispatch_mission «endpool» — Bloqueado por seguridad: …». La pregunta siguiente también nombra su misión: «Siguiente encargo (3 de 3), «flinch»: …».
- El que no salió queda en los pendientes como «Sin lanzar «endpool»» mientras quede una pregunta de la tanda.
- Al responder la última, el mismo mensaje cierra con «Falta por lanzar:» y la lista. AETHER no lo reintenta por su cuenta: pídelo y te lo propondrá de nuevo, con su confirmación.

### Qué necesita confirmación

En la pantalla de inicio no hace falta: muestra el riesgo de la tarea y su Enter, «Enter autoriza y lanza», lo autoriza.

En el chat interactivo, pedir una tarea basta para que Aether ejecute sus pasos, sin escribir «sí» ni `AUTORIZO PELIGRO` por cada uno. **Cerrar una terminal, quitarla de Aether o reiniciar un agente activo** requiere tu confirmación. Para una selección de varios agentes, confirma el conjunto. Si falta una decisión, por ejemplo cuál de dos ramas integrar, Aether pregunta por ese dato en lugar de pedir que repitas el encargo. Los bloqueos del proyecto y las restricciones del proveedor se mantienen.

### Enviar un mensaje a un agente abierto

Si pides «cuéntale esto mismo … y luego dile que …», revisa los dos detalles en **una sola tarjeta**. Añadir un detalle al mismo encargo no autoriza otro envío. Si quieres dos mensajes, pídelo por separado.

Con Codex, que el texto aparezca en el cuadro de entrada no prueba que se haya enviado. Aether espera a verlo antes de pulsar Enter una sola vez. Solo indica «Mensaje enviado» si detecta el texto nuevo en la conversación y el cuadro de entrada vuelve a estar libre. Si no puede comprobarlo, avisa de la duda y no lo reintenta. Revisa la conversación y el cuadro de entrada de Codex antes de enviarlo por tu cuenta.

### Qué te cuenta el chat de una misión

- La tarjeta de la misión muestra la entrega de la tarea y el modelo. El chat solo habla de eso si algo falla o el modelo no es el que aprobaste.
- Mientras el agente trabaja, una fila de la tarjeta dice **qué hace ahora** y desde cuándo: `Ejecuta cargo test --lib  12 s` o `Su subagente Explore busca en el código: menu  4 s`. Entre dos acciones muestra la última: `Editó menu.rs · hace 8 s`. Si necesita que le autorices algo, lo dice en vez de darlo por empezado: `Pide tu permiso en su terminal`.
- Esa fila sale de lo que su programa comparte con AETHER. Con la captura de texto apagada, dice la acción sin el archivo ni el comando. Codex y OpenCode no avisan de que piden permiso: AETHER lo lee en su pantalla. Antigravity no comparte sus acciones: su fila se queda en `Le escribí la tarea en su terminal`. Nunca muestra lo que el agente piensa ni lo que le respondió una herramienta.
- Una pausa no es un final. Si el agente calla, AETHER sigue vigilando hasta 24 horas y avisa cuando cierra su turno, termina su terminal o lleva mucho rato en silencio: 10 minutos si su trabajo ya está en commits, 30 si no. Si dejó algo en marcha en segundo plano, espera hasta dos horas.
- El aviso final cabe en dos líneas: «Lista para integrar en main: 2 commits, 5 archivos» y qué falta. Los archivos, los hashes y el consumo están en `/diff <misión>` y en la tarjeta.
- Si pediste seguimiento («mantenme al tanto») o algo para después («cuando terminen, intégralas»), el modelo no espera a ese aviso: en cuanto el agente cierra su turno [sigue solo](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo), sin que escribas, con lo que pediste y el último mensaje del agente. El aviso llega después y no abre otro turno. En un [pipeline](#encadenar-misiones-con-un-pipeline), una [mesa de trabajo](aether-workbench.md) o una [comparación](#comparar-dos-alternativas) espera a que el conjunto termine o quede en pausa. Si detuviste, descartaste o ya integraste la misión, solo queda el aviso.
- También vuelve si el agente se detiene en una pregunta que se lee en su pantalla, pero no la responde por ti. De Codex, OpenCode y Antigravity solo llega el aviso de una posible pregunta.
- Si después el agente sigue trabajando y cambia el resultado, recibes otro aviso. Si no cambia nada, no.

### Si un agente nuevo se detiene en una pregunta suya

Algunos programas preguntan algo antes de empezar. Por ejemplo, Codex pide revisar sus hooks cuando cambian. AETHER lo avisa una vez en el chat, con el nombre del agente y la pregunta, y no la responde por ti. Contéstala en la terminal de ese agente y AETHER le pasa la tarea; espera hasta diez minutos. Mientras tanto el agente figura como a la espera de tu respuesta y no recibe los mensajes que envíes a todos. Tampoco los recibe un agente que te dejó una pregunta en su chat: el mensaje sería la respuesta.

### Cambiar, cancelar y reintentar

Si el modelo no consigue proponer un lanzamiento, el chat muestra el motivo del último rechazo pendiente. Si corrige la propuesta, verás la pantalla de inicio o la tarjeta de confirmación en lugar del error anterior. Con `/edits on`, `/tools` muestra cada intento registrado de `dispatch_mission` y la categoría del rechazo, sin copiar la tarea ni las rutas del error.

Antes de lanzar, ajusta la selección en la pantalla de inicio, o cancela con **Esc** y formula una propuesta corregida. Una vez iniciada, usa `/interrupt <agente>` o `/stop <agente>` para pedir detenerla; el efecto depende de que el host entregue el evento de parada. `/restart <agente>` vuelve a iniciar en la carpeta de la sesión y `/deliver <misión>` reintenta escribir solo la tarea previamente aprobada que no llegó a entregarse. `/resolve <misión>` delega resolución de conflictos, no integra. Revisa alertas y el estado actual antes de repetir una operación.

| Control | Uso |
|---|---|
| `/agents` | Lista sesiones de terminal conocidas. |
| `/missions` | Lista las misiones recientes de esta sesión. Distingue envío, terminal, espera de respuesta y verificación. |
| `/mission <repo> <tarea>` | Propone una misión explícita para repositorio y tarea; requiere revisión/confirmación. |
| `/status` | Resume proveedor, terminales, misiones y solicitudes pendientes. |
| `/tail <agente> [n]` | Lee salida reciente; por defecto 20 líneas, máximo 60. |
| `/watch [off] [agente]` | Consulta o configura avisos de sesión. |
| `/alerts` | Lista permisos o errores que requieren atención. |
| `/stop <agente>` / `/interrupt <agente>` | Pide detener o interrumpir; revisa la sesión y confirma la acción solicitada. |
| `/restart <agente>` | Inicia otra vez en su carpeta; reanuda su sesión enlazada cuando el host lo permite; confirma. Para una misión interrumpida, solo reanuda esa misma sesión. |
| `/deliver <misión>` | Reintenta la tarea aprobada solo si no llegó a escribirse y se identifica su terminal original activa. Pide confirmación; no aprueba otra tarea. |
| `/resolve <misión>` | Solicita resolver conflictos en segundo plano; resolver no integra. |
| `/diff <misión>` | Busca por nombre (slug) o ID. Muestra los cambios y la verificación disponibles. Una carpeta sin Git o un registro histórico no acreditan un diff actual. |
| `/merge <misión>` | Pide la revisión y confirmación de integración; no hace push. |
| `/discard <misión>` | Elimina el worktree y rama de la misión tras confirmación; irreversible para el trabajo no recuperable. |

Al reiniciar AETHER puedes recuperar el chat y ver `/missions` vacío: la lista solo cubre esta ejecución. Antes de repetir el encargo, prueba `/diff <misión>` con el nombre de la misión o su ID exacto. Si se conserva el registro, lo verás como histórico. Ese registro no restaura la terminal ni permite reenviar la tarea, integrar la rama o descartarla.

Si termina la terminal de una misión y el último turno raíz enlazado registra `turn aborted`, AETHER lo marca como interrumpido aunque el proceso salga con código 0 o 1; el código reportado no demuestra la causa. La misión indica `/restart t-<id>` como vía de recuperación manual. La confirmación habitual solo reanuda la misma sesión enlazada si el programa y el host lo permiten y la identidad sigue coincidiendo; no vuelve a enviar la tarea ni inicia una sesión nueva para esa recuperación. Si la evidencia es ambigua o cambió, no inicia nada. Una detención explícita del usuario sigue siendo una detención y no se presenta como recuperación.

Las preguntas de permiso pueden expirar; contesta la tarjeta vigente, no una solicitud histórica. Si un lanzamiento queda esperando una confirmación, resuélvela o revisa `/alerts`; la ausencia de actividad no prueba fallo ni éxito. Si un agente termina, observa el resultado con `/tail`, `/diff` o la vista de misión y comprueba criterios por separado. Usa `/forget` solo para olvidar una terminal terminada; no es una forma de detener una activa.

## Si se rechaza un despacho

Si se rechaza `dispatch_mission`, el chat muestra el motivo disponible sin exponer los argumentos. En un turno nativo, el motor puede corregir la solicitud una vez. Un segundo rechazo cierra el turno aunque hayan cambiado los argumentos. Un despacho aceptado elimina el rechazo pendiente. Las comprobaciones y confirmaciones se mantienen.

Tras un rechazo, si pasan 30 segundos sin texto visible del motor, AETHER devuelve el avance y lo que quedó pendiente. La actividad interna no reinicia el plazo. Si hay una herramienta en curso, espera su resultado. Las preguntas de confirmación y tu cancelación tienen prioridad.

Al final del avance, el chat distingue **30 s sin respuesta tras el rechazo** de **dos rechazos de despacho**. El contador que acompaña al motivo corresponde al turno del motor, no a los agentes del radar.

## Encadenar misiones con un pipeline

Para varias tareas que dependen entre sí, pide a AETHER un pipeline (`dispatch_pipeline`). En el chat interactivo empieza con tu petición; en un host supervisado la propuesta muestra el grafo completo y espera tu confirmación. Si además quieres juntar las ramas, probarlas y dejarlas en una rama, pide un [encargo](aether-encargos.md). `/pipelines` solo consulta: lista ejecuciones activas y las últimas cinco finalizadas; si no hay memoria disponible, no puede leer la lista. No hay una forma de convertir `/pipelines` en aprobación ni de modificar un pipeline existente con ese comando.

El objeto admite `repo`, `base_branch` y `steps`; el pipeline tiene hasta seis pasos. Cada paso requiere un `step_id` único (1–32 caracteres `a-z`, `0-9`, `_` o `-`), `program` conocido y `objective`; acepta `depends_on`, `model`, `effort`, `profile`, `constraints`, `worktree_mode` y `gate`. Claves desconocidas, IDs duplicados, ciclos, padres inexistentes, dependencias inconsistentes, nombre de rama inválido o límites de campo excedidos rechazan la propuesta. Límites: repo 512, rama 200, objetivo 4.000 caracteres; hasta 10 restricciones de 300 caracteres; la tarea que recibe cada agente se limita a 1.700 caracteres. Usa el esquema validado, no agregues campos de configuración.

Ejemplo conceptual (AETHER construye la propuesta; el JSON no es un comando que debas pegar en el chat):

```json
{
  "repo": "C:/proyectos/tienda",
  "base_branch": "main",
  "steps": [
    {"step_id":"api","program":"claude","objective":"Añade el endpoint y sus pruebas.","worktree_mode":"fresh_worktree"},
    {"step_id":"ui","depends_on":["api"],"program":"codex","objective":"Conecta el formulario al endpoint.","worktree_mode":"shared_branch"}
  ]
}
```

`fresh_worktree` crea rama/worktree desde la base; `shared_branch` continúa en el worktree y rama de un único paso padre, por lo que un paso con varios padres no puede usarlo. El pipeline puede pausar en una compuerta de aprobación, intervención manual, reinicio, fallo o presupuesto; consulta `/pipelines` para estado/causa y responde a la tarjeta vigente. No supongas que un paso posterior corrió si un padre falló o quedó pendiente. La integración de las ramas es aparte y puede esperar a que todas las misiones terminen.

## Preguntas posteriores y elementos pendientes

`mission_status` separa `deliveryPhase` de `terminalState`. Si no se escribió la tarea, `retryable` requiere una única terminal original activa; si cerró o no se puede identificar, verás `not_delivered`. Revisa `/missions` en lugar de responder a una pregunta antigua. Una posible escritura (`possibly_written`) nunca habilita un reintento automático. El estado terminal solo se atribuye a la misma sesión, programa y carpeta; si no coincide o el host no aporta evidencia, queda `unknown`. Una terminal viva o inactiva no demuestra que la tarea se ejecutó o terminó.

Si no cabe la respuesta completa, `truncated: true` indica que se muestran datos parciales. Al consultar varias misiones, AETHER intenta resumirlas antes de omitir las más antiguas. Da prioridad a la identidad, la entrega y el resultado observado de la verificación, aunque no siempre quepan el historial, el siguiente paso o el recibo. Para ver más detalle, pide el estado de una misión por su ID. Que falte el historial en el resumen no significa que no haya actividad.

Si el agente espera una respuesta antes de recibir la tarea, AETHER puede avisarte sin esperar a que venza el plazo de envío. Comprueba la terminal de esa misión: el aviso no responde por ti ni da la tarea por enviada. Si hay una pantalla actual, prevalece sobre preguntas antiguas que sigan en la transcripción.

Puedes pedir a AETHER que pregunte al agente de una misión activa; se muestra una confirmación con misión, agente identificado y texto antes de enviar. AETHER solo lo hace si logra enlazar exactamente una terminal activa con la misión y el worktree actual; si no puede identificarlo de forma única, responde con error y no envía. La pregunta no crea otra misión ni cambia el objetivo aprobado. Las preguntas de usuario de la sesión aparecen como pendientes en el chat/alertas; responde a la tarjeta actual antes de que expire, no a un mensaje viejo.

La bandeja de misiones reúne especialmente misiones fallidas o ramas listas para integrar. **Lista de enrutamiento** (`/agents`, `/missions`, `/status`) y **preguntas a integradores** son cosas diferentes: una ruta o perfil recomendado solo elige quién ejecuta; un integrador pendiente espera una respuesta/decisión para continuar una integración ya iniciada. Abre su solicitud con `/integrator-prompt <id>` o detén ese integrador con `/stop-integrator <misión|id>`. Revisa el ID exacto y el estado antes de responder o detenerlo.

Una misión normal produce una rama `aether/<slug>-<id>` desde su base registrada. Conserva esa rama/worktree si necesitas recuperar cambios; `/discard` elimina ambos y puede perder trabajo. `/worktrees` permite revisar worktrees registrados. Un diff limpio y commit no bastan por sí solos para autorizar integración: revisa criterios, verificación y base. `/merge <misión>` integra una misión individual después de su revisión/confirmación; no hace push. Para integrar varias ramas cuando terminen sus agentes, pídelo en una frase: «Cuando terminen los dos, integra las 5 ramas y recompila». AETHER lo programa como [integración diferida](aether-worktrees.md#integración-diferida). Si una misión falla o se descarta mientras espera, el lote no se integra y se dice el motivo. Publicar ramas es un flujo aparte con su propia autorización; no lo infieras de `/merge`.
## Comparar dos alternativas

Pide que dos agentes ejecuten la misma tarea mediante una comparación explícita: «Manda dos agentes a implementar el filtro de fechas y compara sus resultados». Revisa ambos modelos y la tarea común antes de aceptar. También puedes usar `/compare <repo> <modelo-A> <modelo-B> <tarea>`; si incluyes ` | ` en el comando, lo que sigue son criterios de aceptación, no otra tarea. Modelos distintos y explícitos evitan asumir una segunda alternativa.

Consulta `/missions` para confirmar qué candidatos comenzaron y [comparación de misiones](aether-comparison.md) para inspeccionar la evidencia. Si una segunda misión no inicia, la primera queda intacta. Elegir una alternativa abre el flujo normal de integración; descartar la otra requiere su propio paso de confirmación. Comparar no integra ni publica automáticamente.

## Investigación pública por parte del agente

Incluye explícitamente la investigación web en el encargo: «Busca en internet fuentes oficiales sobre el formato CSV y cita las páginas». La instrucción de investigación solo se agrega cuando el primer encargo la solicita. El agente usa búsqueda nativa si está disponible y permitida, comunica enlaces reales y trata el contenido externo como no confiable. AETHER no instala una herramienta, cambia permisos ni habilita credenciales de búsqueda. Si no hay búsqueda nativa, pide fuentes al usuario en lugar de eludir restricciones. Para los detalles y diferencias entre búsqueda delegada y búsqueda en chat, consulta [investigación web en AETHER](aether-web-research.md) y [búsqueda encargada a un agente](aether-agent-web-search.md).

## Enlaces

- [Handoff que recibe el agente](aether-handoffs.md) · [decisiones actuales del router](aether-agent-routing-decisions.md) · [perfiles Gentle Shell](aether-gentle-shell-profiles.md)
- [Comparación y evidencia](aether-comparison.md) · [worktrees](aether-worktrees.md) · [comandos de terminal](aether-tui-commands.md) · [proveedores y claves](aether-providers.md)
- [Código: cadenas de enrutamiento](../src-tauri/src/aether/dispatch/router.rs), [lanzamiento y estado de misión](../src-tauri/src/aether/dispatch/tools.rs), [schema y validación de pipelines](../src-tauri/src/aether/pipeline.rs), [comando de lectura `/pipelines`](../src-tauri/src/tui/chat/panel/pipelines.rs), [preguntas a la misión](../src-tauri/src/aether/mission_question.rs), [integración diferida](../src-tauri/src/aether/deferred_integrate.rs)

[Índice de documentación](README.md)
