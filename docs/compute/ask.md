# Pedir trabajo a tu máquina desde el chat

**Para saber cómo está tu VM ahora, escribe `/nube` en el chat.** Para consultar lo que ya sabe tu PC sin conectarte, usa `/equipos` sin argumentos. Ninguna de estas consultas inicia un trabajo.

## Elegir cómo consultar

| Si quieres… | Usa | Qué ocurre |
|---|---|---|
| Ver qué máquinas tienes registradas sin usar la red | [`/equipos`](equipos.md) | Lee el último estado guardado. No confirma que la VM siga encendida. |
| Consultar el estado actual y los trabajos del proyecto | [`/nube`](#cómo-está-la-máquina) o `/nube <carpeta>` | Consulta las máquinas vinculadas y, si corresponde, Google. No pasa por el modelo del chat. |
| Vigilar el uso mientras trabajas | [**F8**](#verlo-en-pantalla) o `/cuotas equipos` | Cambia el panel de cuotas por **EQUIPOS** y actualiza las medidas mientras está visible. Vuelve con **F8** o `/cuotas ver`. |
| Ver qué está haciendo un agente concreto | [**n → Nube → Intro**](#entrar-en-la-terminal) desde el radar | Elige la sesión por máquina, identificador y carpeta. La CPU de una VM no indica qué tarea está haciendo cada agente. |

## Pedir una tarea

Con una máquina [preparada](vm-installer.md), describe el resultado que quieres. Para un envío directo desde el chat, Aether elige la cuenta, averigua qué código falta allí y muestra una tarjeta. [Revisa el destino y el commit](#antes-del-sí) antes de responder: un «sí» escrito cubre el envío, el arranque y la recogida del resultado.

| Quiero… | Por ejemplo |
|---|---|
| Que un agente trabaje allí | «lanza a Claude en la nube para que arregle el parser» |
| Compilar | «compila en la nube» |
| Traer los ejecutables de Windows | «compila esta rama en la VM para Windows y tráeme los .exe» |
| Entregar 1 o varias ramas verificadas (Windows + Linux) | «mergea las 3 ramas en main, compila Windows y Linux en la nube; si hay un error que Claude lo arregle y déjame los binarios y el commit en main» |
| Entregar una sola rama con reparación automática | «integra mi rama en main desde la VM, prueba y compila Windows y Linux con hasta 2 reparaciones de Codex» |
| Elegir dónde compilar | «compila el proyecto» |
| Pasar todas las pruebas | «pasa las pruebas en la VM» |
| Ver si la VM está encendida, qué tiene y cuánto usa | **F8** ([en pantalla](#verlo-en-pantalla)), `/nube` ([qué muestra](#cómo-está-la-máquina)) o «¿está encendida mi VM?» |
| Saber cómo va | «cómo va la nube», o `/nube` |
| Ver lo enviado desde todos los proyectos, con sus fechas | «¿qué he mandado a la nube esta semana?» ([qué cuenta](../aether-equipo.md#todo-lo-enviado-a-la-nube)) |
| Leer las sesiones de tus agentes en la VM | «¿qué sesiones hay en mi VM?» ([cómo funciona](../aether-equipo.md#las-sesiones-de-tus-máquinas)) |
| Traer un resultado o saber por qué falló | «trae el resultado de la nube» |
| Traer ahora los cambios de un agente que sigue en uso, también los no confirmados | «trae ahora los cambios del agente de la nube 1234abcd» (sin cerrar la terminal) |
| Ver qué quedó en este PC sin reconectar | «¿Qué trabajos de la VM tengo en este PC?» y luego «¿Dónde están los archivos de la VM 1234abcd?» |
| Pedir una corrección tras un fallo | «Que Codex arregle la compilación de la nube 1234abcd» |
| Abrir de nuevo una terminal | «abre la terminal del agente de la nube», o menciona el id del encargo |
| Parar | «para lo de la nube» |
| Preparar, encender, reconectar o actualizar la máquina (automático con `gcloud` o script) | «prepara la máquina de la nube» / «actualiza la VM con gcloud» |

El modelo atiende las peticiones en lenguaje natural con la herramienta `cloud_machine`. Si prefieres elegir el agente y el modelo antes de enviarlo, consulta la [pantalla de inicio](launch-location.md).

## Cómo está la máquina

`/nube` muestra una ficha por máquina y, debajo, sus cuentas. No enciende ni apaga la VM. **Si solo ves las máquinas**, selecciona el proyecto o indica la ruta completa de su repositorio con `/nube <carpeta>`. Por ejemplo, una ficha puede mostrar:

```text
Máquinas
«aether-lab» · encendida desde hace 5 h 12 min · se apaga sola a las 23:40
Equipo: e2-standard-8 · 8 vCPU · 32 GB de memoria · disco de 100 GB · Debian GNU/Linux 13 (trixie) · us-central1-f
Uso ahora: CPU 12 % · memoria 6,1 de 31,3 GB (19 %) · disco 45 de 98 GB (53 GB libres)
- lab-agente · Claude, Codex · responde
- nube-compila · compila y prueba · responde
```

En este ejemplo, **8 vCPU** es la capacidad contratada y **12 %** es el uso medido. Las dos cuentas pertenecen a la misma VM: una admite agentes y la otra compila y prueba.

Con un proyecto seleccionado, busca el identificador del encargo en **Trabajos de este proyecto** o **Entregas en la nube de este proyecto**. Cada lista incluye los intentos en curso y hasta cuatro finalizados. Si ves «no conoce este proyecto», la cuenta no tiene permiso para él; que responda no basta para enviarle trabajo.

| Dato | Quién lo dice |
|---|---|
| Encendida, apagada o arrancando; tipo, vCPU, memoria y disco contratados; zona | Google, con `gcloud` en este PC. Solo se le pregunta si tienes una máquina registrada como `google` |
| CPU, memoria y disco en uso, sistema y tiempo encendida | La propia máquina, por SSH, en ese momento. El disco es el volumen donde la cuenta guarda su trabajo |

- **Lo que nadie sabe se dice.** Si Google no contesta y la máquina tampoco, no se sabe si está encendida. Un dato que falta no se muestra como cero.
- **Apagada o sin contacto**, se muestra el último uso medido y hace cuánto se midió. Una VM apagada no usa CPU ni memoria, pero su disco puede seguir costando.
- **Encendida sin contestar** es distinto de apagada. Si hay un encargo en curso, [consulta el mismo intento](lost-contact.md) en lugar de lanzarlo otra vez. Si Google le dio otra dirección, «prepara la máquina de la nube» permite volver a vincularla.
- **El uso necesita el programa de la máquina actualizado.** Con uno anterior, la ficha lo avisa: pide «actualiza la VM».
- Las otras VM de ese proyecto de Google solo se nombran. La dirección de la máquina no se muestra ni se da al modelo.

### Verlo en pantalla

**F8** alterna entre **CUOTAS** y **EQUIPOS**. Verás este PC, las máquinas vinculadas y, debajo, las otras VM de ese proyecto de Google. También puedes hacer clic en las pestañas (Riel y Órbita) o en el título del panel (vista clásica).

**¿No ves el panel?** Vuelve al radar, fuera de la terminal de un agente y sin diálogos abiertos. Si estás en modo de concentración, sal con **F7**. Si la columna derecha está oculta, muéstrala con **Alt+]**. Para consultar los datos sin cambiar la distribución, escribe `/nube` en el chat.

```text
CUOTAS  EQUIPOS               F8
▣ Este PC            ● encendido
CPU   ▁▁▂▃▅▇▅▃▂▂▃▂▁▂▃        34%
RAM   ━━━━━━━────────   14/32 GB
Disco ━━━━━━━━━━━──── 352/477 GB
Windows · 16 CPU

▤ aether-lab         ● encendida
CPU   ▁▁▁▁▂▂▁▁▁▁▃▂▁▁▂        12%
RAM   ━━━────────────  6,1/31 GB
Disco ━━━━━━━────────   45/98 GB
e2-standard-8 · 8 vCPU
Debian GNU/Linux 13 (trixie)
desde hace 5 h
```

- **Las barras son lo que está en uso**, al revés que en las cuotas, donde son lo que queda. Desde el 75 % pasan a ámbar y desde el 90 %, a rojo. La CPU se dibuja en el tiempo, con lo más reciente a la derecha.
- **El estado va con su palabra:** `●` encendida, `○` apagada o suspendida, `◐` arrancando o deteniéndose, `◆` encendida sin contestar o con otra dirección, `◌` consultando, `◇` sin respuesta.
- **Una medida antigua se ve apagada** y dice cuándo se tomó. Una máquina apagada no lleva barras.
- **Solo pregunta mientras lo miras.** Este PC se mide cada 2 segundos y las máquinas, cada 20, o cada minuto si no hay ninguna encendida. A Google se le pregunta cada 5 minutos, y antes si una máquina deja de contestar. Al volver a las cuotas, plegar la columna o pasar 30 minutos sin tocar Aether, deja de preguntar.
- Mirar no enciende la máquina ni retrasa la hora a la que se apaga sola. Aether siempre se abre con las cuotas: la elección no se guarda.
- Con poco espacio, cada equipo queda en una línea con su CPU y su memoria. El resto está en `/nube`.

## Antes del «sí»

Si eliges **Máquina virtual** en el [selector de lanzamiento](launch-location.md), **Enter lanza** autoriza ese envío sin otro «sí». Si pides el envío directamente en el chat, Aether muestra la tarjeta de `cloud_machine` antes de enviarlo.

Elegir dónde trabaja el agente no decide [dónde se compila](build-location.md) cuando el agente trabaja en este PC. En ese caso, si no indicas destino, Aether ofrece **Compila en mi PC**, **Compila en la nube (VM)** o **Cancelar (no compilar)**. El agente enviado a la VM ya está en la nube: debe compilar y ejecutar las pruebas pertinentes en su checkout sin preguntar por otro destino. Una respuesta no cambia la política del proyecto ni aprueba operaciones posteriores.

La tarjeta muestra el commit, cuánto código sale de este PC y el límite de tiempo. Si es un agente, también su modelo, su sesión y la tarea completa. Si lleva un [handoff](../aether-handoffs.md#en-la-máquina-virtual), muestra su tamaño y el texto entero que se envía.

- **Solo viajan commits.** Los cambios sin confirmar se quedan en el PC, y la tarjeta lo avisa.
- **Sin nombrar un agente** en un encargo normal se usa el primero que esté listo, en este orden: Gentle Shell, Claude, Antigravity y Codex.
- **OpenCode** se pide por nombre, igual que Antigravity. Prepara su CLI, sesión y modelo en la VM; no se copian cuentas del PC ni se elige OpenCode automáticamente.
- **Compilar** solo funciona en proyectos que traen `scripts/verify.mjs`, como Aether. En un PC Windows, la opción predeterminada del chat es [Windows x64](windows-release.md). Se necesita el nodo actualizado, la receta en el commit y la opción Windows habilitada. Para pedir Linux, indícalo. Si hay cambios sin commit, la compilación Windows se detiene antes de contactar a la VM.
- **Para preparar la tarjeta** se pregunta a la máquina cómo está y qué commits tiene. No se envía código ni se inicia nada. Si hay un envío pendiente en esa cuenta, revisa `/equipos enviar lista` en el proyecto que lo creó antes de pedir otra tarjeta.
- **Un «sí» por voz no sirve.** La autorización por voz no está disponible; no se contacta con nadie.

Después del «sí» se comprueba todo otra vez. Si la máquina, su permiso, la cuenta o el modelo ya no son los de la tarjeta, no se inicia nada. El agente puede haberse actualizado por su cuenta. Si la tarjeta muestra una hora de fin porque la máquina se apaga sola, reiniciarla no amplía esa autorización. Para trabajar hasta más tarde necesitas una tarjeta nueva.

## Mientras trabaja

Sigue en segundo plano y puedes usar el chat. Cerrar Aether no para el trabajo: cuando vuelvas, pregunta cómo va y Aether lo retoma donde estaba.

Si la máquina admite la vista en vivo, el agente aparece en la lista de su proyecto como `Claude @nube`, por ejemplo. Mientras trabaja, Aether consulta el registro aproximadamente cada seis segundos. Muestra mensajes, razonamiento cuando está disponible, órdenes, ediciones, salidas y errores. Son datos de la máquina, no instrucciones ni prueba de que algo salió bien. Cada paso se limita a 6.000 caracteres y se enmascaran los secretos reconocibles.

Si el observador se reinicia, Aether vuelve a leer la actividad. Si hay mucho registro puede faltar parte del final. Con una versión anterior de la máquina siguen funcionando el seguimiento por chat y la recogida, sin vista en vivo.

- Un agente tiene 4 horas como máximo. Una compilación tiene 2 horas y media de ejecución (y hasta 6 horas adicionales de espera si entra en la cola de la VM). Si la VM se apaga antes, terminan 5 minutos antes que ella.
- Con el nodo actualizado (`agent_concurrency` y `build_queue`), pueden trabajar muchos agentes a la vez en la VM —tanto en un mismo proyecto como en proyectos distintos—, cada uno con su checkout aislado en la VM y su propia rama y worktree al volver a este PC. Si hay varias cuentas de agente en la VM, Aether reparte los encargos entre las más libres antes de apilarlos. En compilación, la VM ejecuta hasta **2 compilaciones a la vez en total**; la tercera y siguientes entran en cola FIFO y avanzan automáticamente al liberarse un cupo. Los nodos anteriores conservan el límite de un trabajo por cuenta y un agente por proyecto.
- Si no se confirmó el arranque y la máquina indica explícitamente durante tres minutos que no tiene ese intento, Aether pide cerrarlo para impedir que arranque más tarde. Una respuesta incompleta, un conflicto de identidad o un estado incierto no autorizan una cancelación.
- Si deja de responder durante 30 minutos, Aether deja de esperar y te lo dice. El trabajo queda registrado. Mientras una compilación sigue confirmada `en cola`, su seguimiento continúa sin agotarse por silencio ni perderse.

## Entrar en la terminal

La terminal y el seguimiento automático corresponden a los encargos aprobados desde el chat. Si usaste [`/llevar`](continuity.md), consulta `/llevar actividad <id> actualizar`. No necesitas reinstalar el nodo para consultar un encargo manual.

Desde el radar, pulsa **n → Nube → Intro**. Elige el agente por máquina, identificador y carpeta y pulsa **Intro** para abrir su pestaña. No hace falta que tengas esa CLI instalada en el PC. También puedes seleccionar **agente @máquina** en la lista del proyecto y pulsar Intro si ya tiene una terminal abierta.

Mientras trabaja, la terminal muestra su actividad. Ctrl+C cierra esa vista, no el trabajo. Para continuar tú, pulsa Intro dentro de la vista, escribe **sí** o **si** y pulsa Intro de nuevo. Si el nodo anterior solo ofrece **sí**, usa la tilde hasta que se actualice. Se interrumpe el modo automático y se retoma la conversación en esa máquina. El asistente del chat no puede escribir en ella.

Si se pierde la conexión, verás «Sin contacto» y la hora. Las teclas no se guardan para enviarlas después. Cuando vuelva la red, se recupera la terminal con su salida reciente. Usa **Ctrl+]** para volver al radar sin cerrar la sesión. Para cambiar entre pestañas locales y remotas, pulsa **Ctrl+B** y después **n** (siguiente) o **p** (anterior). Si cerraste Aether, vuelve a **n → Nube** o pide al chat que abra la terminal. El límite de tiempo original sigue vigente, incluso si el agente ya había terminado.

Sal del agente para traer los cambios automáticamente, o pídelos tú cuando quieras sin salir (véase [Traer cambios sin cerrar al agente](#traer-cambios-sin-cerrar-al-agente)). Si ya hubo una entrega y su rama sigue en el mismo commit con la carpeta limpia, se añade otro commit allí. Si alguien la movió o hay archivos locales, se usa otra rama. Si Aether estaba cerrado, pide el resultado de la nube al volver.

Una versión anterior del nodo permite seguir trabajando sin esta vista. Para activarla, actualiza la VM con el [instalador](vm-installer.md) antes del siguiente encargo. No hace falta cerrar las terminales abiertas de una versión anterior de Aether. Si la terminal no puede abrirse, el chat te dice el motivo.

## Traer cambios sin cerrar al agente

Cuando lo decidas, pide en el chat los cambios de un agente que sigue trabajando o cuya terminal está abierta (por ejemplo «trae ahora los cambios del agente de la nube 1234abcd»). Es la misma orden `result` de la herramienta `cloud_machine`: no hay otra acción ni tecla. Aether pide al nodo una copia del momento, incluidos los cambios sin commit. Si hay cambios con respecto a la base, los deja en una rama y una carpeta nuevas, sin unir a nada. Para revisarlos, usa la orden `/diff` que aparece en la respuesta.

- No cierra la terminal ni interrumpe al agente, y no cuenta como final del encargo ni como visita: no escribe los recibos de visita ni del resultado final, de modo que la entrega automática al salir sigue ocurriendo después.
- Cada petición toma una copia nueva. Si el agente modifica archivos durante la captura, el nodo puede rechazarla. Vuelve a pedirla cuando los archivos estén estables.
- Solo se atiende a un agente aprobado por chat para ese proyecto y con terminal autorizada en una máquina activa: no se amplían permisos, y un encargo parado, cerrado o manual no se trae así. Se aplican las mismas comprobaciones del resultado: identidad, huella de cada bloque, cuarentena y listas de secretos.
- Solo se pide cuando tú lo pides. El estado, el aviso de una terminal que se cierra y los seguimientos automáticos nunca solicitan esta copia.
- Necesita un nodo que ofrezca [`agent_snapshot`](agent-result.md#instantánea-de-un-agente-en-uso). Si el nodo es anterior, actualiza la VM con el [instalador](vm-installer.md) y repite la orden. Si el permiso caducó, la captura no está disponible.

## Al terminar

El resultado aparece en el chat que pidió el trabajo y el modelo [sigue solo](../aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo), sin que escribas. Si falló, lee también el final de lo que dejó el trabajo, sin claves reconocibles, y te explica el motivo; si no se pudo leer, te lo dice. Un trabajo que cancelas no abre ningún turno.

Si un agente falla antes de empezar, el motivo solo está en su salida de errores. El nodo la guarda desde esta versión: actualiza la VM con el [instalador](vm-installer.md) para recibirlo.

- **Un agente** deja su trabajo en una rama nueva con carpeta propia: un primer commit sobre el que enviaste, sin unir a nada. `/diff`, `/merge` y `/discard` funcionan igual que con un agente local. Su último mensaje aparece como cita, sin comprobar.
- **Un agente sin cuota** entrega lo que dejó a medias.
- **Una compilación** deja cinco programas de la plataforma elegida en la carpeta de datos de Aether. Para Windows son cinco archivos `.exe` sin firmar, con `aether-tui.exe` como programa principal. El aviso indica la ruta. No se instalan ni ejecutan. Para compilar el trabajo de un agente, pide la compilación desde la carpeta de su rama devuelta: no se mezclan ramas automáticamente.
- **Un fallo** se explica con las líneas del registro que lo muestran, también como cita.

Aether no vuelve a lanzar un trabajo ni lo traslada a este PC o a otra máquina. Si se corta una transferencia, puede reanudarla con la misma autorización y el mismo destino. Solo trae resultados automáticamente de encargos aprobados desde el chat. Los manuales se recogen con `/llevar` o `/compilar`.

## Encontrar una entrega con la VM apagada

Desde la carpeta donde pediste el trabajo, pregunta por las copias locales de la VM. Aether muestra hasta cuatro trabajos recientes del chat. Elige el ID (al menos ocho caracteres) para ver la rama y la carpeta registrada del agente o comparar los programas con las huellas de la descarga. La lista por sí sola no demuestra que se haya descargado nada.

Esta consulta (`cloud_machine` → `files`) no contacta la VM, no reanuda descargas ni ejecuta archivos. Si falta algo, pide **traer** el resultado con su ID para reanudarlo aparte.

## Elegir quién corrige un fallo

Si una compilación o verificación en la VM Linux pedida desde el chat termina con un error, el aviso muestra su ID. Desde tu PC puedes elegir **Codex, Claude, Antigravity, OpenCode o Gentle Shell**. Si no indicas cuál o no está disponible, Aether no elige otro. Usa el ID del aviso o de `/nube` (al menos ocho caracteres) y la misma carpeta, rama y commit. El recibo debe indicar un fallo con código de salida distinto de cero. No se aceptan trabajos manuales, cancelados, vencidos ni interrumpidos sin código de salida.

Revisa la nueva tarjeta antes de confirmar por escrito. El ID del trabajo y el commit se muestran en la tarjeta, no en las instrucciones del agente. La tarea indica la receta y el código de salida. Si reconoce un código de error de Rust o una línea de `scripts/verify.mjs`, añade esa pista, no el registro completo. La cuenta del agente puede necesitar otra transferencia del código y consumir cuota. Los cambios vuelven en una rama aparte: no se integran ni se repite la compilación automáticamente.

## Entrega verificada en la nube (`deliver`)

Para integrar **1 o varias ramas/worktrees** sobre una rama destino elegida (por ejemplo `main`), validar y compilar en la VM para **Windows x64 y Linux x64** sobre el mismo commit, reparar fallos automáticamente hasta un tope acotado (de `0` a `5`, `3` por defecto) con el agente que elijas y traer ambos resultados a este PC con **una sola confirmación escrita**, pídelo directamente en el chat (`cloud_machine` → `deliver`):

- **Varias ramas con auto-reparación:** «Mergea las 3 ramas de los agentes en main, compila Windows y Linux en la nube, si hay conflictos o falla algo que Claude lo arregle (máximo 3 intentos) y déjame los binarios y el commit verificado en main».
- **Una sola rama:** «Integra feat/login en main pasando pruebas y compilación Windows y Linux en la VM, sin limpiar el worktree».
- **Sin nombrar ramas:** «Cuando terminen los agentes, integra sus ramas en main y compila en la nube». Entran las de los agentes que lanzó esa misma petición. Si hay otras, Aether te pregunta cuáles quieres y las nombra: basta con un «sí»; un host supervisado detecta los worktrees listos y muestra en la tarjeta qué ramas y commits entran y cuáles se omiten por estar sucios o en curso.

La tarjeta fija el commit actual de la rama destino, cada rama incluida, las plataformas (`windows`, `linux`), el agente y límite de reparaciones, y si se descargan binarios (`deliver_binaries`), se reemplazan ejecutables locales (`install_binaries`), se integra el commit verificado en `target` (`integrate_target`) y se limpian los worktrees absorbidos (`cleanup_worktrees`). Si tu VM de Google está detenida o con un `aether-node` anterior y `gcloud` CLI está autenticado, la misma tarjeta incluye encenderla y actualizarla quirúrgicamente antes de validar (sin tocar claves SSH ni sesiones). Nunca hace `git push` ni descarta trabajo sin commitear. Si la rama destino cambió localmente mientras corría la VM, el commit verificado se conserva en una rama aparte sin sobrescribir nada.

## Límites

Se envían como mucho 1024 commits y 100 MiB de una vez, sin Git LFS y sin nada que parezca una clave o un archivo privado. Si el proyecto es privado, la copia de la VM empieza vacía y el primer envío lleva todo su historial.

[`/compilar`](chat.md), [`/equipos`](equipos.md) y [`/llevar`](continuity.md) siguen sirviendo para hacer cada paso por separado.
