# Qué ocurre cuando un chat se hace largo

El historial que ves y el contexto que cabe en una llamada no son lo mismo. AETHER acorta la entrada del modelo para reservar espacio a la pregunta y a la respuesta. **La compactación automática no edita la transcripción guardada.**

## Elige según lo que quieras conservar

| Necesidad | Qué hacer | Resultado |
|---|---|---|
| Seguir con el mismo hilo | Continúa escribiendo. | AETHER ajusta la ventana localmente; no requiere por defecto una llamada extra. |
| Empezar con una síntesis deliberada | `/compact` | Pide un resumen al modelo y abre otra conversación con el resumen y los hechos fijados. Consume una llamada. |
| Empezar sin arrastrar el tema | `/reset` | Abre otra conversación sin resumir. |
| Volver al original guardado | `/resume` | Recupera el chat que elijas, no todos los turnos que solo existían en RAM. |
| Probar una alternativa desde un mensaje | [`/fork` o `/clone`](chat-branches.md) | Crea otra rama de conversación sin cambiar la original. |
| Añadir síntesis incremental a la reducción automática | [`/synthesis on`](semantic-compact.md) | Habilita llamadas adicionales solo cuando se cumplen las condiciones. |

## Cómo se decide qué cabe

1. Del presupuesto del motor se reservan espacio de respuesta, margen, herramientas y mensaje actual. La estimación de tokens sirve para decidir el recorte; no es el contador de facturación.
2. Si la ventana se llena o el uso anterior fue elevado, se conservan los mensajes recientes que caben. En una conversación guardada puede adelantarse la preparación del tramo antiguo antes de que desaparezca de la ventana.
3. La parte anterior puede aportar estado de trabajo, evidencia pertinente y un resumen local de extractos de hasta **4096 bytes**. Se identifican como datos parciales, no como instrucciones. Una corrección reciente tiene preferencia.
4. Si no hay espacio para todos los bloques se reduce lo enviado. La solicitud expresa de [originales](portable-conversation.md) sigue un camino distinto para no convertir una cita en un resumen.

Si el modelo pierde un detalle, pide el mensaje exacto o vuelve al chat guardado. Para conservar un dato breve de forma explícita puedes escribir `Fijar: el informe va en docs/`. Fijar un texto no otorga permisos ni verifica que siga vigente.

Código: [presupuesto y extractos](../src-tauri/src/aether/context/compaction.rs), [priorización](../src-tauri/src/aether/context/retrieval.rs) y [estado de trabajo](../src-tauri/src/aether/context/work_state.rs).

## Retomar un tema guardado

En un chat guardado, una petición explícita como «retomemos la VM» puede recuperar extractos y estado anterior que coincidan con ese tema, aunque la conversación haya pasado por otros asuntos. El bloque sigue acotado y distingue lo pendiente, lo reportado como hecho y lo verificado por el usuario; no cambia la transcripción ni autoriza acciones.
