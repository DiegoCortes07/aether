# Memoria del chat y recuerdos de Engram

Para saber **qué se decidió**, busca el mensaje o recuerdo de origen. Para saber **si sigue siendo cierto**, contrástalo con la rama, los archivos o la sesión actual. AETHER puede combinar ambas evidencias, pero un recuerdo no sustituye una comprobación ni concede permisos.

| Origen | Qué aporta | Cómo consultarlo |
|---|---|---|
| Conversación local | Mensajes disponibles, hechos fijados, correcciones y recibos de lectura. | Pide los [originales](portable-conversation.md) o recupera un chat guardado con `/resume`. |
| Estado derivado del chat | Tareas, decisiones, restricciones y evidencia relevante para la pregunta. | Se incorpora al [compactar el contexto](chat-compaction.md). La [síntesis con IA](semantic-compact.md) es opcional. |
| Engram | Recuerdos vinculados a la clave exacta de un proyecto. | Selecciona el proyecto y usa `/memory`. No es un índice automático de todas tus conversaciones. |

## Consultar un proyecto

1. Selecciona el proyecto correcto en la TUI. Escribe `/memory`: verás el estado de Engram y, si la carpeta se puede resolver de forma inequívoca, su contexto reciente.
2. Para buscar, escribe por ejemplo `/memory criterio de integración`. La consulta de la TUI solicita hasta cinco resultados.
3. Si solo aparece un candidato por nombre de carpeta, no se lee su contenido. Comprueba la ruta del proyecto y la clave registrada en Engram. Un worktree distinto puede no tener la misma correspondencia.
4. Si un fragmento parece pertinente, pide al asistente la observación completa de ese proyecto. Contrasta las afirmaciones importantes con evidencia actual.

`memory_status` diagnostica disponibilidad y `memory_projects` obtiene metadatos. Solo una correspondencia de directorio exacta, única y no parcial permite a `/memory` consultar `memory_context` o `memory_search`. `memory_observation` requiere un identificador entero positivo y comprueba que la fila pertenezca al mismo proyecto. No hay búsqueda implícita en todos los proyectos.

Si la respuesta de `memory_search` supera el límite de tamaño, Aether repite la misma consulta en el mismo proyecto con menos resultados: hasta tres y, si hace falta, uno. Nunca aumenta el límite solicitado. Si recupera datos, los marca como `partial` y `truncated: true`. Si ni un solo resultado cabe, informa `unavailable`. Esta reducción no se aplica a la lectura de una observación completa.

## Guardar una decisión

Pide expresamente que se guarde un resumen corto. Por ejemplo: «Guarda en la memoria de este proyecto la decisión de mantener las guías de uso en español». Revisa en la tarjeta el proyecto, el tipo, el título y el texto depurado. `memory_save` admite `decision`, `pattern` o `discovery` y una clave de tema opcional.

El asistente propone la operación; **solo una confirmación por teclado del contenido exacto** permite guardarla. No se autoriza por voz, por autonomía ni por una instrucción guardada en el historial. Si una tarjeta muestra información privada o el destino no es correcto, recházala. No incluyas credenciales, conversaciones completas ni registros sin revisar.

## Si no aparece contexto

Aether no instala ni inicia Engram. El adaptador consulta el servicio local en `http://127.0.0.1:7437`. Para otro puerto, `AETHER_ENGRAM_URL` acepta la forma literal `http://127.0.0.1:<puerto>`. Con `AETHER_OFFLINE=1` este adaptador no abre una conexión.

| Indicación | Qué significa |
|---|---|
| Sin carpeta o solo candidatos | Selecciona un proyecto y comprueba su correspondencia. No se eligió una clave por similitud. |
| `offline` o `unavailable` | Se bloqueó la conexión o no hubo respuesta utilizable. No significa que la memoria esté vacía. |
| `partial` | Faltan registros o contenido. Acota la consulta y no presentes el fragmento como una observación completa. |

Código: [comando de proyecto](../src-tauri/src/aether/direct/work.rs), [resolución de carpeta](../src-tauri/src/aether/memory/projects.rs), [confirmación de escritura](../src-tauri/src/aether/memory/save.rs) y [transporte local](../src-tauri/src/engram.rs).
