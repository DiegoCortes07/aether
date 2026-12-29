# Ocultar y eliminar agentes observados

Esta guía describe cómo revisar y gestionar las sesiones de agentes que AETHER observa, sin confundir esa visibilidad con control sobre el historial nativo del proveedor.

La acción depende de lo que quieras conseguir: **ocultar** retira una sesión de las vistas, pero conserva los datos para poder mostrarla otra vez; **eliminar** olvida los datos de actividad que Radar guardó y, si es una terminal alojada, pide detenerla después de confirmar. Ninguna opción borra los archivos de Claude, Codex, OpenCode, AGY o Gentle Shell.

## Preguntas pendientes de agentes

La vista de actividad y `agent_tree` dan prioridad a las peticiones de permiso vigentes, incluso si no caben todas las sesiones. Una petición observada aparece como `waiting-permission`; una espera inferida de la terminal se indica como posible. Ninguna de las dos concede permiso ni autoriza una acción.

Si un agente espera tu respuesta, el chat muestra la pregunta y un borrador. Radar toma la respuesta marcada en la pantalla actual de la terminal o propone una pregunta neutral. No copia lo que estés escribiendo. Si no hay una terminal vinculada, puedes copiar el texto a la conversación original.

**Responde a #…** rellena el campo de texto. Al enviar el borrador, Radar comprueba de nuevo la sesión y la pregunta y te pide confirmación antes de escribir en la terminal. **Reanuda la sesión …** es otra acción: permite retomar una conversación cerrada con trabajo pendiente y también requiere confirmación.

## Ver la actividad de un subagente

En `aether-tui`, abre **Subagentes**, selecciona un hijo y entra a su ficha. Según lo que la fuente haya comunicado, la ficha resume estado, rol, herramientas abiertas, actividad reciente, archivos, órdenes y mensajes del asistente. No es una transcripción completa ni una prueba de que los cambios indicados se escribieron correctamente. Si aparece «sin actividad observada» o «sin mensajes», significa que Aether no tiene esos eventos en su ventana de captura, no que el proceso no haya hecho nada.

El vínculo de padre/hijo depende del identificador que emite el arnés. Un proveedor puede no emitir el vínculo, una captura puede estar deshabilitada o el evento puede quedar fuera de la retención. Consulte [capacidades de adaptadores](adapters.md) para las diferencias entre los cinco agentes.

## Elegir la acción

| Acción | Qué cambia | Reversible |
|---|---|---|
| Ocultar | Excluye la sesión y sus descendientes de listas y vistas generales; Aether conserva eventos y datos existentes. | Sí, con mostrar/desocultar. |
| Mostrar una sesión oculta | La vuelve a incluir en vistas; no restaura actividad que nunca se capturó. | Sí. |
| Eliminar | Olvida las filas de agente, resúmenes/digests de herramientas y recibos de verificación guardados para la sesión; también la marca oculta. | No recupera esos registros. |
| Detener terminal | Detiene una sesión ejecutada por el host de terminales de Aether. | No se puede deshacer el trabajo o el proceso perdido. |
| Olvidar terminal terminada | Retira de la lista la fila de terminal que ya salió; no es un borrado de transcript. | La fila ya no está en la lista. |

**Antes de eliminar**, confirma que tienes el identificador correcto y acepta la pregunta supervisada. Para una sesión externa, eliminar es solo una operación sobre los datos que Radar conserva: no envía señales al proceso y no borra su historial nativo. Para una terminal alojada, la confirmación precede a detenerla y olvidar la actividad guardada. Si el detenido aún aparece como terminal finalizada, olvídalo por separado desde la vista de terminales. Consulta [Host de terminales](terminal-host.md) para el ciclo de vida de las consolas.

## Operaciones desde AETHER

AETHER dispone de estas herramientas de visibilidad; se pueden pedir por su nombre o describir la acción en el chat. Usa un identificador mostrado por la vista cuando haya nombres ambiguos:

| Herramienta | Uso | Confirmación |
|---|---|---|
| `hide_agent {session}` | Ocultar una sesión ya observada. | No; la operación queda auditada. |
| `unhide_agent {session}` | Volver a mostrar una sesión oculta. | No; la operación queda auditada. |
| `hidden_agents {}` | Listar sesiones ocultas, distinguiendo ocultas de eliminadas. | No; lectura. |
| `delete_agent {session}` | Eliminar lo almacenado sobre una sesión; para una terminal propia también intenta detenerla. | Siempre requiere la pregunta supervisada de AETHER. |

El nombre aceptado puede ser un ID de sesión que aparezca en el árbol/listado o una terminal alojada que esté enlazada a una sesión. AETHER resuelve el objetivo contra las sesiones observadas, registros y terminales existentes; si el nombre es desconocido o ambiguo, no debe adivinarse. Una terminal sin sesión de agente vinculada aún se puede detener desde la vista de terminales, pero no hay una identidad de agente que ocultar.

Un identificador oculto deja de aparecer en listados generales. Las operaciones de lectura que nombran el ID exacto pueden seguir describiendo esa sesión e indicarán que está oculta; sirve para investigar el caso sin volver a colocarla en la vista general. `hidden_agents` permite localizarla para mostrarla de nuevo: dice el agente, el proyecto y, si la tiene, su terminal y si sigue activa. De una sesión eliminada solo queda su identificador.

En la terminal, `/open` y `/unhide` abren la lista de los agentes ocultos. Mostrar una terminal retira todas las marcas que la ocultan: la suya y la de su sesión. `/open` solo devuelve al radar lo que estaba oculto; lo eliminado se recupera con `/unhide`, sin los datos que se borraron.

## Qué se conserva y qué no

Ocultar o eliminar no toca:

- transcripts, rollouts, archivos de configuración ni cachés que pertenezcan a los CLIs;
- el proceso externo o el contenido de su carpeta de trabajo;
- conversaciones y memoria de AETHER no asociadas al registro de actividad de esa sesión;
- registros de auditoría ya escritos.

Eliminar sí olvida el registro de agente y los digests/recibos que Radar conserva para esa sesión; no es una eliminación segura de disco ni un borrado general. Ocultar es el mecanismo para limpiar vistas sin perder esa evidencia local.

## Diagnóstico

- **No encuentro la sesión para ocultarla:** confirma primero que aparece en `session_list`/árbol y usa su ID exacto. El feed aún puede no tener vínculo de agente para una consola sin actividad.
- **La oculté pero volvió:** revisa que estás mirando la misma ID; nombres similares pueden representar sesiones diferentes. El filtro es por identidad de sesión, no por proveedor o carpeta.
- **No reaparece al mostrar:** solo vuelven los eventos/datos que aún existen; no se regeneran los que se descartaron por retención o nunca llegaron.
- **Eliminar una terminal falló:** verifica que es un terminal alojado y que sigue presente. La operación no debería olvidar datos si no pudo detener el proceso controlado.
- **Quiero limpiar el historial del proveedor:** Aether no tiene autoridad para hacerlo. Usa las funciones propias del CLI/proveedor y revisa antes qué archivos elimina.

Implementación relevante: `src-tauri/src/aether/visibility.rs`, `src-tauri/src/aether/visibility_tests.rs`, almacenamiento de eventos y filtros de `src-tauri/src/store/` y `src-tauri/src/persistence/`. Los ejemplos y comandos se refieren a las herramientas de AETHER, no a subcomandos de shell.
