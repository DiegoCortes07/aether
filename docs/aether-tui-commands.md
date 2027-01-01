# Comandos de AETHER en la terminal

Esta página reúne los **90 comandos** que aparecen en el registro del compositor. Escríbelos en el chat como una línea independiente que empiece por `/`; durante la navegación, `:` abre el mismo modo. Una barra dentro de una frase no inicia un comando. `/help`, `/keys` y la ayuda contextual muestran la lista y los atajos.

## Cómo usar la lista

- **↑/↓** elige una sugerencia; **Tab** o **Enter** sobre un prefijo la completa. Completar un comando que espera argumentos deja un espacio. Enter en una orden ya completa la ejecuta. Un prefijo desconocido no se envía como mensaje de chat.
- Un comando que pide elegir algo abre su lista al escribirlo solo: agentes, misiones, conversaciones, carpetas o modos. **↑/↓** mueve, **/** busca, **Enter** elige y **Esc** cierra. **›** abre otra lista y **…** deja la línea en el compositor para que la termines. Con el argumento escrito, el comando se ejecuta sin abrir nada.
- Cada agente aparece con su nombre, proyecto, estado y referencia corta. Tras un espacio (`/open `), las sugerencias muestran las mismas filas y las encuentran por nombre, proyecto o referencia. **Tab** completa la primera; **Enter** ejecuta lo que escribiste, salvo que hayas bajado a una fila.
- Si no hay nada que elegir, Aether dice por qué y qué puedes hacer.
- `/key` es especial: el secreto se introduce en el cuadro oculto, no como texto visible del comando. No pegues claves en capturas ni en mensajes.
- Las órdenes que muestran **confirmación** solo realizan la acción tras la aceptación. Lee el destino, el alcance y las consecuencias de la tarjeta antes de confirmar. Una consulta o una lista no cambia nada.
- Las sugerencias por prefijo no son necesariamente alias. El código conserva intencionadamente ciertas prioridades de autocompletado para prefijos cortos.

## Actividad del motor

**Paso 2/64** indica que el motor va por la segunda ronda de la consulta. No es una estimación de cuánto falta ni el número de tareas del plan. Una ronda puede usar varias herramientas: es normal ver **5 llamadas** en el segundo paso.

Si el motor solo informa de llamadas (Codex, OpenCode o AGY), verás **Llamadas 2/63** o **Llam. 2/63** con el límite efectivo, no un número de pasos inventado. Una continuación puede tener un presupuesto menor.

La estrella indica si el motor está pensando, ejecutando una herramienta o escribiendo. Si la herramienta sigue activa tras dos segundos, verás **Esperando resultado**. **Esperando tu respuesta** significa que te toca decidir en la tarjeta; no es un fallo.

Mientras Aether trabaja, encima de la estrella aparece **lo que ya hizo y lo que está haciendo**, una fila por acción y sin nombres técnicos. Por ejemplo:

```text
✓ Revisé las ramas y worktrees de aether  1,2 s
✓ Leí 2 archivos · chat.rs · theme.rs
✕ No pude buscar «PlanTracker» en aether
◓ Consultando git log en aether  4 s

✦ Esperando resultado…  Paso 3/64  12 s  Ctrl+X
```

- **✓** terminó, **✕** no se pudo y **◓** sigue en curso. El tiempo es el de esa acción, no el del turno. Si pasa de 15 segundos, la fila añade su límite: `20 s · límite 75 s`.
- Cada fila corresponde a una llamada real. Si no se sabe sobre qué actuó, lo dice en general: «Leí un archivo».
- Quedan a la vista las cinco más recientes. Si hubo más, una línea las cuenta todas: `▸ 9 llamadas · archivos, git y más`.
- Si varias lecturas van a la vez, cada una tiene su fila.
- Al llegar la respuesta, todo se pliega en esa línea.

Una acción larga muestra además **sus partes**, cada una cuando empieza. Al lanzar un agente:

```text
✓ Escribí el encargo del agente
✓ Creé el worktree «menu-accesible»  1,2 s
◓ Abriendo Claude Code en su terminal  3 s
```

- Una búsqueda en la web dice qué busca y con quién. Si el proveedor lo informa, también cuántos resultados llegaron: `Claude Code resume 8 resultados`.
- Un mensaje a varios agentes, o su cierre, dice a cuál le toca: `Escribiendo a Codex en web · 2 de 5`. El resultado de cada uno está en la respuesta. Si detienes el turno a la mitad, los que faltaban quedan como estaban.
- Antes de integrar una misión, dice qué motor revisa sus cambios: `Claude revisa los cambios de «parser»`.
- Integrar worktrees y publicar ramas siguen **en segundo plano** después de tu «sí». Tienen su propia franja con el paso en que van, como `Subiendo menu-accesible · 1/2`, y su resultado queda en el chat. Desde ahí [el modelo sigue solo](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo), sin que escribas.

**Ctrl+O** abre o cierra el detalle, con el nombre de cada herramienta. El símbolo **◆** marca una pregunta pendiente de tu respuesta.

Entre una acción y la siguiente, la última fila dice **a qué modelo se espera y cómo va**:

| Fila | Qué significa |
|---|---|
| `Esperando a Claude Opus 5.5  3 s` | Aether ya le preguntó y aún no dio señales. |
| `Claude Opus 5.5 prepara el siguiente paso  8 s` | Está respondiendo: razona o escribe su próxima acción. Aether no muestra ese razonamiento. |
| `Claude Opus 5.5 no da señales  16 s · límite 90 s` | Empezó y se quedó callado. |

El **límite de 90 s** es tiempo sin señales del modelo, no una cuenta atrás desde que enviaste el mensaje: cada señal lo reinicia. Aparece tras 15 segundos de silencio. Si se cumple, el turno se detiene y conserva lo que ya encontró. **Ctrl+X** cancela el turno en cualquier momento.

Si el turno se corta, **al final del avance** verás la causa y el último contador disponible. Por ejemplo: `Se detuvo: conexión interrumpida · Paso 3/64`. La nota solo aparece en el chat. Si el motor se recupera y responde, no se marca el turno como interrumpido.

### El plan de una petición

Cuando a Aether le quedan **tres trabajos o más**, el chat los dibuja como un plan y marca cada uno según avanza. Con uno o dos no hay plan: si esperan detrás de una pregunta, aparecen como pendientes.

Un paso es trabajo que Aether todavía tiene que hacer. Por eso no propone como pasos:

- la acción que ya está en marcha o que te está preguntando, ni su confirmación;
- esperar, vigilar o avisarte cuando algo termine;
- lo que hará el agente que acabas de lanzar, que ya va en su encargo.

Si un paso del plan te pide confirmación, sigue en su lugar como **atendido** y los demás siguen pendientes. Lanzar un agente tiene su propia pantalla, así que ese paso sale del plan.

Por ejemplo, «deja un agente con el menú» no dibuja ningún plan. Si añades «y después actualiza el README, corre las pruebas y publica la rama», el plan tiene esos tres pasos y ninguno es «lanzar el agente».

## Proveedor y modelo

| Comando | Uso | Efecto y límites |
|---|---|---|
| `/provider` | `/provider <motor>` | Abre selector de motores; **Enter** aplica. Motores: `auto`, `deepseek`, `agy`, `claude`, `openai`, `opencode`, `anthropic-api`, `openai-api`, `local`, `openrouter`, `groq`, `kimi`, `zai`, `gemini`. La disponibilidad depende de claves, CLI y configuración. |
| `/key` | `/key [proveedor]` | Abre un selector o pide la clave en un campo oculto. Usa el [alias del proveedor](aether-providers.md), por ejemplo `anthropic`, `openai`, `deepseek` o `openrouter`. `opencode-go` configura la consulta de cuota. |
| `/login` | `/login openai` | Inicia el flujo de sesión de OpenAI/Codex en el proveedor compatible; no es una clave API. Sigue los pasos que muestra el host. |
| `/model` | `/model <nombre>` | Sin argumentos abre el selector de proveedor y modelo, igual que **m** en el radar. `/models` también lo abre si no tienes un comando propio con ese nombre. Con un nombre, `/model` elige el modelo del motor activo. Algunos motores permiten escribir un nombre manual aunque no se valide; comprueba el selector y el proveedor. |
| `/effort` | `/effort <nivel>` | Elige el nivel de esfuerzo que ofrece el modelo activo; las opciones dependen del motor/modelo. |

## Ayuda y estado

| Comando | Uso | Efecto y límites |
|---|---|---|
| `/help` | `/help` | Muestra comandos y dónde consultar atajos. |
| `/keys` | `/keys` | Abre la misma leyenda de atajos que **?** o **F1**; es una ayuda, no un cambio de configuración. |
| `/status` | `/status` | Resume proveedor, modelo, terminales, misiones y preguntas pendientes observados. |
| `/setup` | `/setup` | Diagnostica el entorno y muestra cómo configurar proveedor, claves y raíces; no completa pasos por ti. |
| `/context` | `/context` | Explica el contexto que recibe el modelo: proveedor, conversación, turnos, sesión y pregunta. |
| `/project` | `/project [carpeta]` | Muestra la ficha del proyecto (stack, ramas, commits y cambios); se puede señalar una carpeta. |
| `/memory` | `/memory [consulta]` | Muestra el estado de Engram y los recuerdos del proyecto seleccionado; la consulta acota qué buscar. |
| `/pipelines` | `/pipelines` | Lista el grafo y estado de pasos de las pipelines de misiones; es de solo lectura. |
| `/prs` | `/prs` | Lista PR abiertos del proyecto y su estado de CI; lectura, no abre ni publica un PR. |
| `/cost` | `/cost` | Muestra tokens, uso de caché y gasto estimado por proveedor y modelo. La estimación depende de datos disponibles y tarifas conocidas. |
| `/usage` | `/usage` | Otra entrada al mismo informe que `/cost`. |
| `/tools` | `/tools` | Con ediciones habilitadas, muestra las herramientas registradas en el turno actual. A partir del primer segundo, `+1 min 21 s` indica cuándo se registró el resultado desde tu mensaje, no cuánto tardó la herramienta. |
| `/tools disponibles` | `/tools disponibles` | Consulta el catálogo del último turno: número, nombres y terminal nativa del proveedor, si la hubo. No cambia permisos. |

## Compute: trabajo fuera del PC

**Para consultar sin enviar trabajo:** `/equipos` lee el registro local, `/nube` consulta las VM y **F8** muestra [el uso de los equipos junto al radar](compute/ask.md#verlo-en-pantalla). Que una máquina no responda no significa que esté apagada.

Para usar tu máquina, [pídelo en el chat](compute/ask.md#pedir-una-tarea): «compila en la nube». Estas órdenes hacen cada paso por separado y no pasan por el modelo. Empieza por el [manual de Compute](compute/README.md). Una propuesta no inicia el trabajo. Para confirmar, usa la línea exacta de la tarjeta después de revisar proyecto, destino y límites. **Nunca pegues claves privadas ni tokens.**

| Orden | Ejemplo | Qué hace |
|---|---|---|
| [`/compilar`](compute/chat.md) | `/compilar full en github` | Prepara pruebas y binarios de Windows y Linux para un commit publicado. Sin argumentos, muestra el historial. No compila en este PC. |
| `/compilar destinos`, [`recursos [id]`](compute/measurements.md) | `/compilar recursos <id>` | Compara equipos para una receta o muestra medidas previas (con ID: ese trabajo; sin ID: este PC). Sin sondeos ni reservas. |
| `/compilar comprobar`, `confirmar` | `/compilar comprobar <id> <huella> <usuario> equipo` | Consulta por SSH los requisitos de una propuesta Linux. No envía código ni aprueba el inicio. |
| `/compilar ver`, `actualizar` | `/compilar actualizar <id>` | `ver` lee del PC. `actualizar` consulta el intento remoto; no lo relanza. |
| [`/compilar recoger`](compute/artifacts.md), [`archivos`](compute/local-files.md) | `/compilar recoger <id> <huella> todos` | Recupera copias de Actions. Usa `windows` o `linux` para una de ellas y `linux` para el nodo. `archivos <id>` verifica lo guardado sin red. |
| `/compilar cancelar`, `cerrar` | `/compilar cancelar <id> <huella>` | Descarta la propuesta o pide parar. Cerrar un resultado incompleto no borra archivos ni repite el trabajo. |
| [`/compilar entrega`](compute/delivery.md), [`avisar`](compute/author.md) | `/compilar entrega <id>` | Resume evidencia de ambas plataformas. `avisar <id>` prepara por separado un aviso a la misión autora. |
| [`/equipos`](compute/equipos.md) | `/equipos preparar taller build` | Alta, sonda, permiso por proyecto, pausa y baja. Sin argumentos, lo último que se supo de cada máquina, sin preguntarles. La vista previa es local. |
| [`/equipos instantanea`](compute/snapshot.md), `enviar` | `/equipos enviar ayuda` | Separa crear una copia privada de autorizar el envío de un historial Git preciso. |
| [`/llevar`](compute/continuity.md) | `/llevar taller codex -- Revisa los tests` | Prepara una sesión nueva con resumen. `ver`, `confirmar`, `actualizar`, `actividad` y `cancelar` actúan sobre esa tarea. |
| [`/llevar resultado`](compute/results.md), `parcial` | `/llevar resultado <id>` | Solicita el manifiesto. `recoger`, `archivos` y `parche` no aplican cambios. Una pausa por cuota permite revisar `suspender` y después `continuar` con nuevo permiso. |
| [`/nube [carpeta]`](compute/ask.md) | `/nube` | Tus máquinas virtuales: si están [encendidas, qué tienen y cuánta CPU, memoria y disco usan](compute/ask.md#cómo-está-la-máquina). También los trabajos de este proyecto en ellas. Solo consulta. |
| [`/ausencia`](compute/briefing.md) | `/ausencia informe` | Compilaciones, transferencias y tareas que requieren atención. `avisos` y `avisos visto <número>` son locales. |
| [`/gasto`](compute/spending.md) | `/gasto manual lista` | Compromisos de VM, simulaciones, topes y recuperación. No administra recursos reales. Para modelos usa `/cost` y `/budget`. |

## Terminales, agentes y misiones

| Comando | Uso | Efecto y límites |
|---|---|---|
| `/agents` | `/agents` | Lista las sesiones del host de terminales. |
| `/tail` | `/tail <agente> [n]` | Muestra las últimas líneas; predeterminado 20, máximo 60. |
| `/send` | `/send <agente> <texto>` | Escribe en la terminal del agente y pulsa Enter. Si esa terminal muestra una pregunta o un permiso suyo, no escribe nada y te lo dice: respóndelo primero con `/open`, `/approve` o `/deny`. |
| `/stop` | `/stop <agente>` | Detiene un agente; pide confirmación. Como `/agents`, `/send` e `/interrupt`, funciona también mientras AETHER trabaja. |
| [`/new`](terminal-host.md) | `/new <programa> [carpeta] [tarea]` | Inicia un agente con tarea opcional, por ejemplo `/new codex`; pide confirmación. El programa debe estar disponible en el host. Usa `@ruta` antes de la tarea para indicar la carpeta. No implica una rama aislada. |
| `/open` | `/open <agente>` | Abre la terminal de un agente. Solo, lista también los que ocultaste (por ejemplo, con `/clear`): elegir uno lo devuelve al radar y abre su terminal. **más ocultos** lleva a los que no tienen terminal. |
| [`/mission`](aether-dispatch.md#flujo-recomendado) | `/mission <repo> <tarea>` | Propone una misión aislada en un repositorio permitido. Revisa el destino y el pie de la [pantalla de inicio](launch-picker.md) antes de aceptar. |
| `/missions` | `/missions` | Lista misiones, envíos y verificaciones. Busca aquí el identificador de la misión. |
| `/diff` | `/diff <misión>` | Consulta los cambios, la verificación o el historial de la misión sin integrarla. |
| `/merge` | `/merge <misión>` | Genera una revisión independiente y pide confirmación para integrar. No hace push. |
| `/resolve` | `/resolve <misión>` | Pide resolver conflictos en segundo plano; requiere confirmación. Resolver no equivale a integrar. |
| `/discard` | `/discard <misión>` | Borra el worktree y la rama de una misión; acción destructiva con confirmación. Verifica la misión seleccionada. |
| `/recommend` | `/recommend <tarea>` | Recomienda las [tres mejores opciones](aether-agent-routing-decisions.md) de agente y modelo, con su motivo, esfuerzo y perfil; no inicia la tarea. |
| `/approve` | `/approve <agente>` | Responde sí al permiso que solicita un agente (la tarjeta también acepta **Enter**); pide confirmación. |
| `/deny` | `/deny <agente>` | Rechaza el permiso pendiente (la tarjeta también acepta **Esc**); pide confirmación. |
| `/deliver` | `/deliver <misión>` | Reintenta escribir la tarea aprobada si no llegó a escribirse; pide confirmación. No aprueba una tarea nueva. |
| `/interrupt` | `/interrupt <agente>` | Interrumpe el trabajo del agente (pulsa Esc en su terminal). Funciona también mientras AETHER trabaja. |
| `/restart` | `/restart <agente>` | Reinicia el agente en su carpeta y reanuda su sesión enlazada cuando el host lo permite; pide confirmación. Para recuperar una misión interrumpida debe seguir siendo la misma sesión. |
| `/forget` | `/forget <agente>` | Olvida una terminal ya terminada y su salida guardada; pide confirmación. No es un modo de parar un agente activo. |
| `/folders` | `/folders` o `/folders forget <carpeta>` | Lista carpetas aprobadas para iniciar agentes sin otra pregunta; `forget` revoca una carpeta aprobada. |
| `/roots` | `/roots` o `/roots add o remove <ruta>` | Lista raíces de trabajo; añadir o quitar solicita confirmación. Revisa la ruta: cambia dónde pueden operar tareas. |
| `/watch` | `/watch [off] [agente]` | Lista o configura avisos al terminar, pedir permiso o quedar inactivo durante esta ejecución; `off <agente>` deja de vigilar esa sesión. Para esperar el informe en un chat guardado, escribe [«avísame cuando termine #etiqueta»](aether-dispatch.md#aviso-explícito-de-una-tarea-pendiente). |
| `/alerts` | `/alerts` | Lista sesiones que necesitan atención por permisos o errores. |
| `/alias` | `/alias <agente> [nombre]` | Renombra una terminal en este equipo; sin nombre, quita el alias. |
| `/worktrees` | `/worktrees [repo]` | Lista worktrees de misiones y del repositorio opcional. |
| `/compare` | `/compare <misión>` o `/compare <repo> <A> <B> <tarea>` | Solo, lista las comparaciones registradas. En la primera forma, muestra comparación de una misión; en la segunda, lanza una comparación A/B de modelos sobre la misma tarea y pide confirmación. |
| `/hide` | `/hide <agente>` | Oculta un agente del radar sin borrar sesión ni salida. |
| `/unhide` | `/unhide <agente>` | Devuelve al radar un agente oculto. Solo, los lista con su proyecto y cuándo los ocultaste; primero, los que siguen activos. |
| `/hidden` | `/hidden` | Lista los agentes ocultos con su nombre, proyecto y estado. |
| `/profile` | `/profile [perfil]` | Lista o elige un perfil de Gentle Shell y el de `/new gentle-shell` en esta sesión. |
| `/integrador` | `/integrador` | Muestra fase y salida enmascarada del integrador. |
| `/stop-integrator` | `/stop-integrator <misión o id>` | Detiene un integrador; pide confirmación. |
| `/integrator-prompt` | `/integrator-prompt <id>` | Abre el aviso de un integrador que espera respuesta. |

La autorización de una operación se confirma en su tarjeta o, si es un inicio que abre la [pantalla de inicio](launch-picker.md), eligiendo en ella; la mera escritura de un comando no salta esa confirmación. Consulta [despacho](aether-dispatch.md), [worktrees](aether-worktrees.md) y [host de terminales](terminal-host.md) para sus límites.

## Conversaciones y contenido

| Comando | Uso | Efecto y límites |
|---|---|---|
| `/reset` | `/reset` | Empieza una conversación nueva; la anterior permanece guardada y puede reabrirse con `/resume`. [Cierra sus peticiones](aether-chat-processes.md#hasta-cuándo-vale-una-petición): lo que siga en marcha termina, sin dar el paso siguiente. Los [encargos](aether-encargos.md) siguen. |
| `/resume` | `/resume` o `/resume <n o id>` | Lista conversaciones guardadas o reabre una por posición o ID. |
| `/rename` | `/rename <título>` | Cambia el título de la conversación actual. |
| `/undo` | `/undo` | Borra de la conversación guardada tu último mensaje y la respuesta de AETHER. No revierte acciones externas que ya ocurrieron. |
| `/compact` | `/compact` | Inicia otra conversación con un resumen del modelo y los hechos fijados (`Fijar: …`). No es un borrado de la conversación anterior. |
| `/export` | `/export [archivo]` | Guarda una conversación como un archivo Markdown nuevo en `exports`; no sobrescribe un archivo existente. |
| `/copy` | `/copy [n o código]` | Copia la respuesta más reciente, la respuesta número `n` o su último bloque de código. El portapapeles puede imponer sus propios límites. |
| `/retry` | `/retry` | Vuelve a enviar el último mensaje. Comprueba que repetir la solicitud no repita una acción que no deseas. |
| `/prompt` | `/prompt [nombre]` o `/prompt guardar <nombre>` | Lista prompts, pone uno en el compositor o guarda el último mensaje como prompt. Los mensajes de API directa no se guardan por esta vía. |
| `/tree` | `/tree [id]` | Muestra conversaciones relacionadas; `/tree <id>` señala una conversación guardada. Vuelve con `/resume <id>`. |
| `/fork` | `/fork` o `/fork <número de mensaje>` | Abre la lista de mensajes, el más reciente primero, o crea una rama que contiene el prefijo hasta ese mensaje. La numeración es del historial guardado, no de las líneas visibles. |
| `/clone` | `/clone` | Crea una nueva conversación con la conversación completa. |

Historial, ramificación y comportamiento de mensajes se explican en [lectura del chat](chat-reading.md) y [ramas](chat-branches.md).

## Apariencia, paneles y archivos

| Comando | Uso | Efecto y límites |
|---|---|---|
| `/theme` | `/theme [nombre]` | Abre selector con vista previa o aplica el tema nombrado; se guarda. Hay quince: `constelación`, `alto-contraste`, `claro`, `nebulosa`, `medianoche`, `eclipse`, `aurora`, `marte`, `cobalto`, `selene`, `alba`, `nácar`, `duna`, `manglar` y `prisma`. |
| `/interfaz` | `/interfaz [riel o órbita o horizonte o colonia o clásica]` | Cambia el diseño de la pantalla; se guarda. Sin un tema elegido, cada diseño trae el suyo. |
| `/cuotas` | `/cuotas`, `/cuotas agregar <nombre>`, `/cuotas quitar <nombre>`, `/cuotas equipos`, `/cuotas ver` | Lista cuotas visibles/ocultas o cambia qué cuotas muestra el panel; selección persistente. También reconoce `añadir`, `mostrar`, `ocultar` y `todas`. `equipos` pone [tus equipos](compute/ask.md#verlo-en-pantalla) en su lugar y `ver` devuelve las cuotas, como **F8**; eso no se guarda. |
| `/planet` | `/planet [corazón o nombre]` | Enciende/apaga el corazón o el planeta nombrado; se guarda. |
| `/changes` | `/changes` | Abre Cambios, también con **c** desde el radar. Véase [aether-changes.md](aether-changes.md). |
| `/adjuntar` | `/adjuntar [ruta]` | Sin ruta abre el selector de imágenes; con ruta adjunta un archivo a la composición. Solo se admiten formatos, cantidades y tamaños compatibles; véase [imágenes](aether-images.md). |
| `/vision` | `/vision [auto o texto o off o ui on o ui off o <motor> [modelo]]` | Elige quién lee imágenes que el modelo de chat no puede ver y activa o desactiva la inspección visual opt-in de la TUI (`/vision ui on|off`, apagada por defecto); la preferencia se guarda. Véase [imágenes](aether-images.md) y [TUI](aether-tui.md#inspección-visual-opcional-de-la-interfaz-vision-ui-onoff). |
| `/live` | `/live [open o close o note o history o show o terminal]` | Controla el panel de pruebas y su historial/notas/terminal observada. El panel no implica por sí solo autorización para iniciar una prueba; véase [pruebas en vivo](aether-live-test.md). |
| `/clear` | `/clear` | Limpia el chat y oculta el radar; no es un borrado de conversaciones guardadas ni detiene agentes. `/open` y `/unhide` los devuelven al radar. |
| `/voz` | `/voz [economico o avanzado o nube o off o silencio]` | Cambia el modo de voz, detiene/silencia o consulta estado según el argumento. La voz inicia con micrófono cerrado. Véase [voz](aether-voz.md). |
| `/edits` | `/edits on` o `/edits off` | Controla las [ediciones pequeñas](aether-autonomy.md#ediciones-pequeñas-del-asistente) (crear, editar, borrar o renombrar hasta 200 archivos por petición, que `/undo` devuelve) y los comandos locales. En el chat de terminal ya puedes pedirlos sin activar nada si no guardaste ajustes. `on` activa también el interruptor maestro; `off` no lo apaga. |
| `/synthesis` | `/synthesis [on o off]` | Consulta el estado de síntesis con IA de la memoria, la activa o la desactiva. `on` consume cuota. |
| `/triage` | `/triage [off o auto o <motor> [modelo]]` | Configura el triaje auxiliar de seguimiento en segundo plano (solo APIs directas sin herramientas o `local`; `off` por defecto, nunca lanza agentes CLI). Véase [despacho](aether-dispatch.md#seguimiento-autónomo-en-5-niveles-conflictos-compute-y-triage). |
| `/autonomy` | `/autonomy [preset o set o stop] [--project <ruta>]` | Consulta/controla autonomía; `stop` la apaga y detiene lo que esté en marcha. El alcance de proyecto debe ser explícito si se usa la opción. |
| `/budget` | `/budget`, `/budget set <ámbito> <valor>` o `/budget clear <ámbito>` | Muestra el consumo de 24 horas y 7 días o cambia los [topes de gasto y de tokens](#presupuestos-y-avisos). |
| `/benchmarks` | `/benchmarks [modelos o agentes o proveedores] [24h o 7d o 30d o todo] [filtro]` | Compara rapidez, coste, tokens y detalle de las respuestas medidas del chat y de los agentes. Véase [benchmarks](aether-benchmarks.md). |
| `/computer` | `/computer [on [30m] o off o pausa o sigue o para o motor [alias] o connect <agente> o <tarea>]` | En Windows 11, Aether usa tu ratón y tu teclado [en tiempo real](aether-desktop.md). También basta pedirlo en el chat con tus palabras y confirmar la tarjeta. Dos palabras o más tras el comando son una tarea. **Esc** dos veces la detiene y **Ctrl+Alt+Shift+Backspace** cierra el control. |
| `/computer window` | `/computer window <pick o HWND> [images] [actions] [click]`, `/computer allow <código>` | Autoriza [una sola ventana](aether-computer-use.md) y confirma cada acción. Revisa la ventana exacta antes de autorizar. |
| `/mcp` | `/mcp [enable o disable o restart <nombre>]` | Consulta servidores MCP y herramientas, o habilita, deshabilita o reinicia un servidor específico. |

## Sintaxis, alias y errores comunes

- `/usage` es el mismo informe que `/cost`; el atajo `:` es un prefijo alternativo para entrar al modo comando, no un comando distinto.
- Para consultar tus VM escribe **`/nube`**. Si escribes `/maquinas` o `/vms`, «¿Querías /nube?» es una sugerencia, no una consulta ejecutada.
- `/cuotas` acepta los verbos equivalentes indicados en su fila; `/key kimi` también admite el nombre de motor `moonshot` según la ayuda del motor. Usa los valores que presenta el selector para evitar nombres no reconocidos.
- La lista filtrada usa prefijos; una coincidencia parcial con varias opciones no ejecuta la primera por sorpresa: selecciona y confirma la fila que quieres.
- Si recibes «Comando desconocido», revisa que la orden vaya al inicio de una línea y que escribiste el nombre completo. Para comandos de agente, incluye todos los argumentos obligatorios y un identificador de sesión o misión válido.
- **Esc** cierra primero ayudas y selectores. En una tarjeta de permiso usa la elección visible, no una orden improvisada.

## Plantillas y comandos propios

En el [directorio de datos de Aether](installation.md) puedes mantener dos tipos de archivos Markdown. La diferencia importante es **si puedes revisar el texto antes de enviarlo**.

| Archivo | Cómo lo usas | Qué ocurre |
|---|---|---|
| `prompts/revision.md` | `/prompt revision` | Copia la plantilla al compositor. Edítala y pulsa **Enter** cuando esté lista. |
| `commands/resumir.md` | `/resumir los cambios de hoy` | Envía el contenido como mensaje de usuario en ese momento. Sustituye cada `$ARGUMENTS` por `los cambios de hoy`. |

Por ejemplo, si `commands/resumir.md` contiene `Resume $ARGUMENTS en tres puntos.`, el mensaje enviado será «Resume los cambios de hoy en tres puntos.». No es un programa de shell. Lee los archivos que incorpores de otras personas: el texto se envía al motor de chat.

- `/prompt` lista plantillas y comandos. `/prompt guardar revision` guarda tu último mensaje apto y nunca sobrescribe una plantilla existente. Si el proveedor aún no está confirmado o el mensaje es de API directa, no se guarda por esta vía.
- El nombre, sin `.md`, debe tener de 1 a 40 caracteres: `a-z`, `0-9`, `_` o `-`. No se aceptan rutas ni nombres de dispositivo como `con` o `nul`. Usa UTF-8 y un máximo de 32 KiB por archivo.
- Edita o elimina el archivo directamente para cambiarlo o quitarlo. Un archivo cuyo nombre coincida con un comando integrado no lo reemplaza.

## Ejecutar una línea de shell con `!`

**En el compositor**, teclea el signo `!` al principio de la línea y pulsa **Enter**. Por ejemplo, `!git status --short` consulta el estado del repositorio. En navegación, la tecla **!** abre la bandeja: primero entra al chat con **i**. Pegar el prefijo o generarlo mediante una plantilla no activa la ejecución directa.

Es una orden tuya, no una petición al asistente. Se ejecuta **inmediatamente**, incluso si el modelo está respondiendo, en la carpeta de la fila seleccionada o, si no hay una, la de Aether. No pasa por la cola ni el diálogo de herramientas. Revisa la selección antes de ejecutar una orden que escriba archivos.

- Windows usa `powershell.exe -NoProfile -NonInteractive -Command`; en otros sistemas se usa `sh -c`. No hay entrada interactiva. Para mantener una consola abierta, usa una [terminal alojada](terminal-host.md).
- Solo puede correr una línea a la vez. **Ctrl+C** la detiene; el límite es de 30 segundos. La salida reúne ambos canales y muestra la carpeta y el resultado. Se conservan las últimas 200 líneas, hasta 16 KiB.
- La orden y su salida no se envían al modelo, no se guardan como turno y `/retry` no las repite. Si quieres analizar el resultado, comparte solo el fragmento necesario.

## Presupuestos y avisos

Consulta `/budget` antes de cambiar nada. Muestra el consumo global, el del proyecto seleccionado y el de la misión si la carpeta corresponde a su worktree. Los importes en USD solo cuentan registros con precio conocido: el gasto real puede ser mayor.

| Ejemplo | Qué cambia |
|---|---|
| `/budget set global 10` | Tope global de 10 USD en las últimas 24 horas. No se reinicia a medianoche. |
| `/budget set project 5 --project "C:\proyectos\tienda"` | Tope de 5 USD en las últimas 24 horas para esa carpeta. |
| `/budget set mission 2.50 --mission abc123` | Tope de 2,50 USD para toda esa misión. |
| `/budget set mission-tokens 200000 --mission abc123` | Tope de entrada y salida para la misión. La entrada en caché no se cuenta dos veces. |
| `/budget clear mission-tokens --mission abc123` | Retira solo el límite de tokens. Los demás topes se mantienen. |

Usa importes positivos con punto decimal y cantidades enteras de tokens. Sustituye la carpeta o el ID del ejemplo; si omites el destino se utiliza la selección cuando se puede resolver. `--project` corresponde a `project`; `--mission`, a cualquiera de los dos ámbitos de misión. `set` y `clear` se registran y aplican en el momento.

Desde el 80 % aparece un aviso y al llegar al 100 % el límite se considera agotado. AETHER lo consulta al decidir nuevos lanzamientos; según el flujo puede retener la tarea o pedir una confirmación puntual. **No es un límite de facturación del proveedor** ni cancela por sí solo una operación en marcha.

## Código fuente relacionado
- [Plantillas](../src-tauri/src/tui/prompts.rs) y [envío](../src-tauri/src/tui/chat/panel/prompt.rs)
- [Shell directo](../src-tauri/src/tui/shell.rs) y [salida del panel](../src-tauri/src/tui/chat/panel/bang.rs)
- [Presupuestos](../src-tauri/src/tui/chat/panel/budget.rs) y [cálculo de topes](../src-tauri/src/persistence/budgets.rs)

- [Registro y texto de ayuda del TUI](../src-tauri/src/tui/commands.rs)
- [Parser de comandos de agentes](../src-tauri/src/tui/commands/direct.rs)
- [Despacho de herramientas](aether-dispatch.md) · [proveedores](aether-providers.md) · [configuración](aether-setup.md)

[Índice de documentación](README.md)
