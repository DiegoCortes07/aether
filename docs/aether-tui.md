# Usar AETHER en la terminal

AETHER es una interfaz de texto: el radar selecciona proyectos y sesiones, y el chat permite conversar, inspeccionar el trabajo y abrir herramientas contextuales. Las teclas dependen del foco; si una combinación parece no responder, comprueba si estás en el radar, en el compositor, en un selector o dentro de una terminal alojada.

## Recorrido rápido

1. En el radar, elige una fila con **↑/↓** o **j/k**. En Riel, **Enter** abre la terminal de un agente alojado. Si solo estás observando una sesión externa, puedes consultar su estado pero no tomar su teclado.
2. Pulsa **i** para escribir en el chat. **Enter** envía; **Shift+Enter** añade una línea.
3. Abre la ayuda con **?** o **F1**, o escribe `/help` y `/keys` para consultar comandos y atajos.
4. Sal de un selector con **Esc**. Para salir de la aplicación usa **q** desde el radar; si está activo el diálogo de seguridad de salida, vuelve a confirmarlo dentro del plazo que muestra la interfaz.

## El foco manda

| Dónde estás | Cómo entrar o reconocerlo | Qué hace Enter |
|---|---|---|
| Radar / navegación | Es el foco inicial; la fila resaltada es la selección | Selecciona una carpeta/grupo; en Riel, Enter sobre agente abre su terminal alojada. Una sesión observada sin terminal alojada no se puede abrir así. |
| Compositor | **i**, o al empezar a escribir | Envía el mensaje; una línea que comienza con `/` es un comando |
| Comando | Pulsa `/` (o `:` en navegación) | Ejecuta un comando reconocido |
| Selector o ayuda | **m**, **?**, **F1** o un selector contextual | Elige la fila resaltada; **Esc** lo cierra |
| Terminal alojada | **Enter** sobre una sesión, o **/open** | Las teclas pertenecen al programa hijo salvo el prefijo de control de AETHER |

Una barra `/` en medio del texto es texto normal. Un signo `!` tecleado al inicio del compositor ejecuta una línea local, **no** envía una pregunta al modelo. Las teclas de navegación no escriben en el mensaje, y las flechas del compositor editan el borrador. **Ctrl+F** abre la búsqueda del chat; sus teclas editan la consulta, no el borrador. **Esc** cierra primero la herramienta que tenga foco.

## Radar y terminales

El radar agrupa los agentes por proyecto. Si una misión o los datos de Git vinculan un *worktree* con su repositorio, lo verás bajo el nombre del repositorio. La sesión sigue trabajando en su propia carpeta. Sin ese vínculo, AETHER muestra la carpeta por separado.

Para distinguir dos agentes del mismo proyecto, busca el **encargo** junto a su nombre o debajo de él en Riel. AETHER toma el título del objetivo de la misión o de su nombre corto. Si solo conoce el apodo de la sesión, muestra ese apodo; no atribuye una tarea solo porque dos agentes compartan carpeta. El estado indica qué está haciendo ahora.

Los proyectos y sus agentes conservan el orden cuando cambia su estado. Si un agente pide permiso, entra en reposo o termina, cambia el indicador de estado en su misma fila. En Riel y Órbita, al seleccionar un agente verás el nombre de su proyecto bajo el planeta.

| Tecla (en navegación) | Acción |
|---|---|
| **j/↓**, **k/↑** | Mover la selección |
| **Enter** | En el encabezado, pliega o despliega el proyecto. Sobre un agente, en Riel abre su terminal alojada. En la interfaz clásica selecciona la fila; usa **o** para abrir terminal. Una sesión observada sin terminal alojada no se adjunta con Enter. |
| **Tab** o **Espacio** | Plegar o desplegar un proyecto |
| **f** | Escribir un filtro; **Esc** lo borra |
| **i** | Enfocar el chat |
| **m** | Abrir el selector de proveedor |
| **o** | Abrir la ficha del elemento seleccionado en Riel; en la interfaz clásica abre su terminal |
| **c**, **!**, **?** | Abrir Cambios, Bandeja o ayuda |
| **Ctrl+T** | Desplegar o plegar la [lista de encargos](#lista-de-encargos) |
| **n**, **x**, **r**, **R**, **d**, **D**, **h** | Crear, cerrar, renombrar, reiniciar, quitar del radar, limpiar el radar o entregar la sesión a AETHER |
| **Ctrl+1…Ctrl+9** | Saltar a la terminal alojada correspondiente |
| `<` y `>` | Cambiar a la terminal alojada anterior/siguiente |

La limpieza del radar (**D**) no es lo mismo que quitar una sesión (**d**) ni que cerrar el programa en ejecución (**x**). Revisa el nombre de la acción en la ayuda antes de confirmar. La terminal hija recibe sus propias teclas salvo cuando está activo el prefijo de control descrito en [terminal-host.md](terminal-host.md).

### Bandeja y avisos

En navegación, pulsa **!** para ver lo que requiere atención, empezando por lo más urgente. Usa **j/k** o las flechas para elegir un elemento, **o** para abrir su terminal, **x** para descartar el aviso, **u** para deshacer el último descarte y **Esc** para salir. **x** dentro de la bandeja no detiene la sesión.

Una respuesta a un permiso puede escribir en la terminal de un agente alojado. Usa solo las opciones que Aether ofrece para el diálogo reconocido. Si la pantalla cambió o el agente solo está observado, abre la terminal original y comprueba qué se pregunta. En el chat, `/alerts` lista avisos y `/watch` permite seguir una sesión.

### Qué contexto recibe el chat

Si preguntas por una sesión seleccionada, por su etiqueta (por ejemplo, «¿cómo va el agente #abcd1234?») o por un proyecto observado, Aether prioriza ese trabajo y sus subagentes. En preguntas sin relación con Radar evita copiar al modelo los encargos, comandos y resúmenes de otros proyectos. Las esperas de permiso, las alertas abiertas y los límites de actuación siguen presentes. Para volver al panorama general, pregunta «¿cómo van todos los agentes?» sin una sesión seleccionada.

Esto cambia qué detalles se incluyen de entrada, no lo que se guarda ni lo que Aether tiene permiso para consultar. Que una sesión no aparezca en ese resumen no significa que haya terminado.

## Escribir y corregir mensajes

| En el compositor | Efecto |
|---|---|
| **Shift+Enter**, **Alt+Enter** o **Ctrl+J** | Inserta una línea sin enviar. Si el terminal no distingue esos atajos, **Enter** después de `\` sustituye la barra por el salto. |
| **Ctrl+A / Ctrl+E** | Va al inicio o final de la línea. |
| **Ctrl+← / Ctrl+→**, **Alt+B / Alt+F** | Salta por palabras. |
| **Ctrl+W** o **Alt+Retroceso** | Borra la palabra anterior. |
| **Ctrl+U / Ctrl+K** | Borra hasta el inicio o final de la línea. |
| **Ctrl+Z** | Deshace una edición del borrador. No deshace acciones de un agente. |
| **Ctrl+R** | Busca un mensaje tuyo anterior. Repite para ir más atrás. **Enter** o **→** lo trae sin enviarlo; **Esc** conserva el borrador. |
| **Ctrl+T** | Despliega o pliega la [lista de encargos](#lista-de-encargos). El borrador no cambia. |
| **Ctrl+L** | Equivale a `/clear`. Limpiar la pantalla no elimina el historial guardado. |

Un pegado de tres líneas o más, o de más de 200 caracteres, aparece como una ficha. El cursor la salta como una unidad y **Retroceso** o **Supr** la elimina entera. Al enviar se expande el texto, no solo el rótulo. Para capturas consulta [imágenes y lectores](aether-images.md).

### Mencionar una terminal, misión o archivo

En un mensaje normal, empieza una palabra por `@`. El menú busca en las terminales alojadas (también por alias), las misiones de esta ejecución y los archivos del proyecto seleccionado. Ejemplos: `@t-1a2b`, `@arreglo-login`, `@src/main.rs` y `@"mis notas/pedidos.md"`.

Con el menú visible, **↑/↓** elige, **Tab** o **Enter** completa la referencia sin enviar y **Esc** oculta el menú. La mención es texto dentro de tu mensaje. No adjunta todo el archivo, no escribe al agente y no concede permisos. En Git, los candidatos de archivo proceden de los archivos seguidos; fuera de Git la búsqueda es acotada.

### Cola, decisiones y cancelación

- Antes de autorizar, lee la acción bajo el título y revisa **Si autorizas** cuando aparezca. Para enviar un mensaje o detener varios agentes, **Destinatarios** enumera las sesiones afectadas con su identificador completo. **Omitidos** indica cuáles quedan fuera y por qué. Las opciones están al pie de la tarjeta.
- Si AETHER sigue trabajando, puedes escribirle para corregir o añadir algo: lo lee entre una herramienta y la siguiente, y tu línea pasa de la cola a la conversación con «Leído en este turno.». Si quitas parte de lo que pediste («solo ese, los otros ya no»), no sigue con ella ni la da por pendiente. Lo que ya tenía decidido hacer y no ha empezado espera a que te lea; solo Codex, Antigravity y OpenCode pueden terminarlo antes. Lo que no alcance a leer se envía después, como otro mensaje. Esperan siempre los mensajes con imágenes, los dictados, los de más de 2.000 caracteres, las líneas con `/` o `!` y las respuestas a una pregunta. Con el compositor vacío, **↑** retira el último mensaje pendiente para corregirlo. Una pregunta que espera tu decisión pausa la cola: el siguiente mensaje pendiente no se usa como respuesta.
- Si un mensaje pide varias cosas, AETHER las lleva hasta el final con una confirmación por acción. Si escribes otra cosa en lugar de sí o no, esa pregunta se cierra; cuando la acción se vuelve a proponer, continúa con lo que faltaba. Consulta [cómo pedir varios agentes](aether-dispatch.md#pedir-varios-agentes-en-un-mensaje).
- Si ves un selector, haz clic en una opción o pulsa su número visible (**1**, **2** o **3**) con la entrada vacía. Con texto ya escrito, esos números se añaden al borrador. Una sugerencia del modelo no sustituye una tarjeta de autorización de Aether.
- Si tu petición se puede entender de varias formas, Aether te pregunta antes de empezar. Consulta [Cuando Aether te pregunta](#cuando-aether-te-pregunta).
- **Esc** deja el foco del chat sin cancelar el trabajo. **Ctrl+X** cancela el turno o la confirmación pendiente. Detener la espera no revierte lo que ya se ejecutó.
- Mientras AETHER trabaja también puedes escribir **«para»**, **«detente»**, **«cancela»**, **«alto»** o **«stop»**: corta el turno al instante, como Ctrl+X. Solo cuenta si es todo el mensaje; «para el servidor» es un pedido normal. Tampoco detienen nada una palabra entre comillas ni una opción que elijas, aunque diga «Cancelar». Con «para, usa la otra rama», el turno se corta y la frase entera va a continuación.
- `/agents`, `/send`, `/interrupt` y `/stop` no esperan al turno: funcionan mientras AETHER trabaja y no lo cortan. `/stop` sigue pidiendo confirmación; puedes responder «sí» o «no» sin esperar. Dos mensajes para el mismo agente no se mezclan: el segundo espera a que salga el primero.
- **«Para todo»** («parar todo», «detén todo») sirve en cualquier momento: corta el turno, detiene los procesos del chat, pausa encargos y pipelines, vacía la cola y te dice qué detuvo. Hasta que termina, lo que escribas espera en la cola y un comando que actúe te pide repetirlo. Una integración que ya está en curso termina su paso. Los agentes siguen abiertos en sus terminales: ciérralos con `/stop todos`.
- **Ctrl+C** depende del foco: puede quitar una cita, limpiar el borrador, detener primero una línea de shell en curso o cancelar el turno. Si aparece el aviso de salida, repite **Ctrl+C** antes de dos segundos para confirmar. **Ctrl+D** con la entrada vacía también permite solicitar la salida. Dentro de una terminal adjunta, las teclas pertenecen al programa hijo.

### Cuando Aether te pregunta

Si lo que pides admite varias lecturas con resultados distintos y nada de lo que puede consultar lo aclara, Aether no elige por ti: deja de una a cuatro preguntas bajo su respuesta, encima del compositor. Cuando respondes, sigue con tu petición en la misma conversación.

| Tecla | Qué hace |
|---|---|
| **↑/↓** y **Enter** | Elegir una respuesta y pasar a la siguiente pregunta |
| **1** a **4** | Elegir esa respuesta directamente |
| **Espacio** | Marcar o desmarcar, en las preguntas que admiten varias |
| Cualquier letra | Escribir tu propia respuesta |
| **←/→** | Volver a una pregunta anterior, o avanzar por las ya respondidas |
| **Esc** | Esconder las preguntas para escribir en el chat; **Enter** con la línea vacía las retoma |
| **Ctrl+X** | Descartarlas |

- La primera opción es la que Aether recomienda. **Decide tú** la acepta, y Aether te dirá que la eligió él.
- Con varias preguntas, nada se envía hasta **Enviar respuestas**. Con una sola, **Enter** la envía.
- Si estás escribiendo un mensaje cuando aparecen, las teclas siguen en tu mensaje. Haz clic en las preguntas para responderlas; otro clic fuera de ellas devuelve las teclas a tu mensaje.
- Si envías otro mensaje en vez de responder, las preguntas se cierran y Aether atiende lo que escribiste. Mientras esperan, los mensajes en cola no se envían.
- Responder dice cómo quieres algo, pero no autoriza ninguna acción: cada una conserva su propia tarjeta.
- Las preguntas esperan mientras Aether siga abierto. Si lo cierras, quedan escritas en la conversación y puedes responderlas con un mensaje.

## Chat: lectura, selección y acciones

- La **rueda**, **Ctrl+↑/↓** y **PageUp/PageDown** desplazan la conversación sin modificar el borrador; **Ctrl+Home/End** va al inicio o al extremo en vivo. Los mensajes que enviaste solo se recorren con **↑/↓** en el compositor.
- Arrastra con el ratón para copiar: si empiezas en el chat, incluidos su borde y sus márgenes, solo se copia la conversación; si empiezas en el compositor, solo lo que hay en él.
- Para pegar una tabla como Markdown, selecciona las filas completas de la cuadrícula, incluida la línea bajo los títulos. Se copian con separadores `|` y las líneas de continuación se reúnen en su fila. Si solo quieres un valor, selecciona sus caracteres. En ventanas estrechas que muestran fichas en vez de columnas, se copia el texto visible.
- **Alt+K / Alt+J** salta a la pregunta anterior/siguiente sin enviar ni reemplazar el texto escrito.
- Haz clic en un mensaje para seleccionarlo. **Alt+M** selecciona mensajes visibles en secuencia. La barra de acciones muestra las operaciones permitidas para ese tipo de mensaje; **Esc**, un clic fuera o volver a escribir suelta la selección.
- **Alt+C** cita la selección de texto del mensaje en el borrador; **Ctrl+C** quita esa cita sin perder el borrador. La cita se envía como texto dentro de tu mensaje, no como instrucción separada.
- **Alt+Y** copia el mensaje seleccionado; **Alt+Shift+Y** copia el último bloque de código de la respuesta seleccionada; **Alt+E** lleva tu mensaje seleccionado al compositor cuando este está vacío; **Alt+R** regenera una respuesta seleccionada como texto, sin repetir acciones con herramientas.
- **Ctrl+O** abre o cierra el detalle del turno si la respuesta lo ofrece. **Alt+S** recorre secciones; **Alt+O** pliega o despliega la sección enfocada. **Ctrl+F** busca en la conversación. La búsqueda o el plegado cambian solo la vista.

Guías detalladas: [lectura del chat](chat-reading.md), [ramas](chat-branches.md), [lector de código](aether-code-reader.md) y [adjuntar imágenes](aether-images.md).

### Tareas de Aether

Cuando lo que pides le toma tres pasos o más, Aether los lista antes de empezar y los ves arriba a la derecha del chat, en el recuadro **Tareas de Aether**. También cuando lo hace todo él, sin lanzar agentes.

- El paso en curso va resaltado y los hechos, tachados. El borde de abajo se llena según avanza.
- Aparece desplegado. **Ctrl+T**, o un clic en su primera línea, lo pliega; plegado dice cuántos pasos van y cuál hace ahora.
- **Te necesita**, en ámbar: espera tu respuesta para seguir.
- **En pausa**: su turno terminó y quedaron pasos sin hacer. Escribe «sigue» para continuar. Tu siguiente mensaje cierra la lista.
- Con todos los pasos hechos, se va a los 15 segundos. La lista queda en la conversación.
- Si además hay [encargos](#lista-de-encargos), comparten el recuadro: «Tareas y 2 encargos».

Es el propio modelo quien lista los pasos y dice cuáles terminó: el recuadro muestra su cuenta, no una comprobación. Si trabaja un rato sin lista o sin avanzar, Aether se lo recuerda una vez.

### Lista de encargos

Un encargo es un trabajo que AETHER lleva hasta el final en segundo plano, paso a paso. Mientras haya alguno sin terminar, arriba a la derecha del chat hay un recuadro con cuántos pasos van hechos y qué hace ahora.

- **Ctrl+T**, o un clic en su primera línea, lo despliega y lo pliega. Queda como lo dejes, también la próxima vez que abras AETHER.
- Desplegado, cada paso se tacha al terminar y, mientras un agente trabaja en él, dice cuál es. Con varios encargos ves los pasos del que te necesita o, si ninguno, los del más antiguo sin terminar; un clic en otro muestra los suyos.
- **Te necesita**, en ámbar, avisa de que un encargo espera algo de ti. Lo que te pregunta está en el chat.
- El recuadro solo tapa la esquina: el chat conserva su ancho y sus líneas. Para leer lo que queda debajo, desplaza la conversación; también el primer mensaje puede bajar hasta que se vea.
- Si no cabe entero, cuenta los pasos hechos en una sola línea («✓ 4 hechas»), luego también los que faltan y, al final, deja solo los que están en curso o te necesitan. «…» marca por dónde se corta la lista; el encargo que estabas viendo es lo último que se recorta. En un chat de menos de 44 columnas o 10 filas solo se ve plegado y **Ctrl+T** no lo despliega; si es aún más pequeño, no se ve.
- Se va unos 15 segundos después de que termine el último encargo. El resultado queda contado en el chat.

Las marcas de un paso: `✓` hecho, `◐` en curso, `‖` en pausa, `○` por hacer, `⊘` te necesita y `✕` no se hará.

## Vistas y ajustes de pantalla

- En **Riel · Órbita**, **F4** cambia el panel inspector; **F7** o **Alt+2** concentra la pantalla en el chat y, al repetirlo, restaura las columnas anteriores. Las demás disposiciones y sus divisores están en [aether-columns.md](aether-columns.md); las vistas del inspector, en [aether-orbit.md](aether-orbit.md).
- **F8** alterna el panel de **CUOTAS** y **EQUIPOS**. Desde el radar puedes ver CPU, memoria y disco del PC y de las VM. Si no aparece, sal de concentración con **F7** o muestra la columna derecha con **Alt+]**. En el chat, [`/nube` consulta el estado actual y `/equipos` lee el último estado guardado](compute/ask.md#elegir-cómo-consultar).
- `/interfaz órbita`, `/interfaz horizonte` y `/interfaz colonia` cambian el diseño de la pantalla sin cambiar las teclas; `/theme` cambia los colores de cualquiera. Véase [Diseños y temas](aether-designs.md).
- Los paneles de detalle del radar usan **0–4**. Al cambiar el modo de interfaz se mantienen distintos los ajustes propios de Riel; véase [aether-setup.md](aether-setup.md).
- Para ayuda contextual en pantalla, las vistas muestran sus propios controles. Un atajo solo funciona cuando esa vista y foco están activos.

## Controles por tema

- [Referencia completa de comandos](aether-tui-commands.md): los 90 comandos integrados, sus argumentos y sus efectos.
- [Plantillas y comandos propios](aether-tui-commands.md#plantillas-y-comandos-propios), [límites de gasto](aether-tui-commands.md#presupuestos-y-avisos) y ejecución directa de una línea de shell con `!`.
- [Voz](aether-voz.md), [Cambios](aether-changes.md) y [pruebas en vivo](aether-live-test.md).
- [Terminales alojadas](terminal-host.md), [despacho de agentes](aether-dispatch.md) y [worktrees](aether-worktrees.md).

## Cuando algo no funciona

1. Abre **?** o **F1** y verifica la acción de la tecla en el foco actual.
2. Si estás en una entrada, pulsa **Esc** una vez para cerrar el selector, búsqueda o modo comando antes de usar teclas del radar.
3. Si una terminal alojada está enfocada, las teclas se envían al programa salvo los comandos de control del prefijo. Usa la ayuda de [terminal-host.md](terminal-host.md) para separarlas.
4. Si una opción no aparece, consulta su guía enlazada: algunas funciones dependen del proveedor, del host o del estado actual y no están disponibles en todas las sesiones.

### Preguntar por la interfaz y errores visibles

En cada turno con una superficie reciente de la TUI, AETHER incluye una cabecera mínima `<ui_hint>` (vista actual, si hay error o bloqueo y transición reciente) y permite al modelo consultar el detalle bajo demanda mediante la herramienta de solo lectura `ui_read`, sin depender de palabras clave concretas.

`ui_read` devuelve la última superficie pintada en esa conversación —vista (`Radar`, `mission`, `Changes`, `editor`, `integration status`, `terminal view`, `live test`, `detail sheet`, `inspector agent`, `inspector memory`, `inbox`, `modal`, `code viewer`, `handoff`), foco, estado, bloqueo, controles visibles, diagnósticos del chat (`error`, aviso de cabecera, rechazo de despacho, progreso de integración, opciones o tarjeta de confirmación abierta), antigüedad (`ageMs`) y transiciones recientes— marcada siempre como dato no confiable (`untrusted: true`, `not_authorization: true`). Si no hay datos frescos (más de 30 s), si la selección es ambigua o si pertenece a otra conversación, `ui_read` devuelve `"state": "sin datos"` sin etiquetas para que el modelo pregunte en vez de inventar.

En preguntas directas o deícticas breves («¿ves el error?», «¿Y esto?», «¿por qué no puedo avanzar aquí?»), los avisos y errores visibles del chat se validan contra la revisión pintada del fotograma y se redactan secretos antes de pasar al modelo. Una sesión enfocada en Radar nunca equivale a una autorización ni selecciona un destinatario de acción. Las salidas crudas de terminales adjuntas, el código del editor y otras ventanas del escritorio nunca se incluyen en el modo semántico (`mode: "semantic"`).

### Inspección visual opcional de la interfaz (`/vision ui on|off`)

Desactivada por defecto (`ui_visual_inspect = false`). Si la activas con `/vision ui on`, AETHER puede renderizar su propio búfer de Ratatui en memoria a un PNG efímero (nunca escrito a disco ni a SQLite, sin capturar ventanas externas del sistema operativo) cuando el modelo llama a `ui_read` con `mode: "visual"` (y opcionalmente `compare_previous: true` para calcular celdas cambiadas). Antes de rasterizar, AETHER enmascara las regiones sensibles (terminal adjunta, entrada secreta, editor de Cambios/lector de código y chats excluidos) y redacta credenciales fila por fila, y entrega la imagen al lector configurado en `/vision` (respetando la política local) o como captura de herramienta si el modelo activo la admite. En chats privados/excluidos o con una entrada secreta activa la inspección visual se rechaza siempre. Usa `/vision ui off` para volver a desactivarla.

## Referencias de implementación

- [Teclas de la TUI](../src-tauri/src/tui/keys.rs), [registro de comandos](../src-tauri/src/tui/commands.rs) y [renderizado del chat](../src-tauri/src/tui/chat.rs).
- [Menciones](../src-tauri/src/tui/mention.rs), [bandeja](../src-tauri/src/tui/inbox.rs), [cola y tarjetas](../src-tauri/src/tui/chat/panel.rs), [tareas y encargos](../src-tauri/src/tui/chat/orders.rs), [trabajos en marcha](../src-tauri/src/tui/chat/dock.rs) y [fichas de resultado](../src-tauri/src/tui/chat/receipts.rs).
- [Diseño de la aplicación](ARCHITECTURE.md) y [configuración inicial](aether-setup.md).

[Índice de documentación](README.md)
