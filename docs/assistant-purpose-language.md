# Lenguaje de continuidad de propósito

La continuidad operativa combina dos piezas complementarias:

1. **Controles deterministas sin cuota ni modelo** (`purpose.rs` / `update.rs`): ejecutan localmente las órdenes explícitas de privacidad, borrado, silencio, alcance de proyecto, cierre/pausa y espera explícita (`#etiqueta` o agente seleccionado). Admiten comillas invertidas en línea e identificadores con punto (`auth.rs`, `v2.0`), pero ignoran bloques cercados (` ``` `), citas (`>`) y citas en tercera persona.
2. **Captura estructurada por el modelo (`purpose_record`) y consulta bajo demanda (`purpose_read`)**: en modo normal sobre conversaciones guardadas y no excluidas, el modelo activo registra objetivos, pasos, decisiones (con `rationale` y alternativas `discarded`), preferencias, restricciones, bloqueos, compromisos prospectivos, hechos semánticos/procedimentales, correcciones y dependencias entre propósitos.

| Mensaje | Ruta determinista local |
|---|---|
| «¿Qué nos quedaba pendiente?» / «¿Cómo vamos?» | Índice mínimo + `purpose_read` bajo demanda |
| «Por ahora no quiero seguir con la VM. Centrémonos en el asistente» | Pausa local de la VM y continúa al modelo para el tema nuevo |
| «Dejémoslo para mañana» / «Pausa el objetivo de `auth.rs` v2.0» | Pausa determinista sin gastar cuota |
| «Ese objetivo ya está terminado» / «Esto ya no es necesario» | Cierre determinista (terminado / cancelado) |
| «Olvida el objetivo de…» / «Olvida esa decisión» | Retiro determinista de memoria de trabajo y sus proyecciones |
| «No quiero que me vuelvas a avisar sobre ese tema» / «Vuelve a avisarme» | Silencio / reactivación acotados al objetivo |
| «Esto solamente aplica a este proyecto» | Restricción determinista (`restricted=1`) |
| «No utilices esta conversación como contexto futuro» / «Vuelve a usar esta conversación como contexto» | Exclusión / reactivación hacia adelante |
| «Cuando termine #etiqueta seguimos con esto» | Espera explícita ligada al agente o misión |

### Registro estructurado (`purpose_record`) y disciplina epistémica

`purpose_record` opera en el ámbito fijado por el servidor para el turno actual (nunca acepta `chat`, `project`, `restricted`, `forget`, `mute` ni campos desconocidos). Sus operaciones son `upsert_goal`, `add_entry`, `supersede_entry`, `set_status` y `link_dep`.

- **Una operación por llamada:** guarda el objetivo con `upsert_goal` (`title` y, si corresponde, `status`, sin `summary`). Para asociar una decisión o un bloqueo, espera su `purposeId` y pásalo como `id` en `add_entry` (`entry_type` y `summary`, sin `title` ni `status`). Omite `id` si es una entrada independiente. Para corregirla, usa `supersede_entry` con el `entryId` anterior en `supersedes_id` y el nuevo `summary`.
- **Niveles epistémicos permitidos al modelo:** `user_direct`, `user_confirmed`, `user_preference`, `hypothesis`, `assistant_suggestion` y `agent_claim`. Los niveles `observed_evidence` y `verified_receipt` no son representables por el modelo y quedan reservados al sistema.
- **Límites y protecciones:** rechaza secretos de alta confianza (`PRIVATE KEY`, `BEGIN CERTIFICATE`, `bearer `, `sk-`, `xoxb-`, `api_key=`, `secret=`, `token=`), caracteres de control, texto redactable y frases de autorización (`GRANTS`), mientras permite prosa técnica normal (rutas, backticks, descripciones de bugs que mencionan «password»). Impone un máximo de 6 escrituras por turno, 64 entradas activas por propósito y 256 propósitos activos por familia. No permite añadir entradas a un objetivo cerrado sin reabrirlo explícitamente con `set_status -> active`.
- **Plan Mode y contaminación web:** `purpose_record` nunca entra en `READ_ONLY_TOOLS`; queda bloqueada en modo plan, tras una consulta web (`web_tainted`), en compuertas de solo lectura y en `--mcp-serve`.
- **Revocación automática:** al reemplazar una entrada (`supersede_entry`) o cerrar un propósito/entrada (`completed`, `abandoned`, `superseded`, `lifted`), Aether retira las proyecciones derivadas en otros chats, invalida los cursores activos y limpia la caché portátil.

Si se mezclan `title` y `summary` y se rechazan los argumentos, el error distingue los campos de cada operación sin repetir su contenido.

### Estado general de los agentes

Para «¿cómo van todos los agentes?», Aether distingue el estado visible de una revisión de entregas. Prioriza permisos pendientes de sesiones activas antes de recortar la evidencia a 12 filas y 8.000 bytes. Indica si hay filas omitidas. Un permiso resuelto es una observación, no autorización para otra acción. Cada agente sin actividad de herramientas observada conserva su marca; el aviso de que una petición no prueba un resultado ni un diff prueba autoría se comparte una sola vez.

### Cambiar de chat sin volver a explicar el objetivo

En un chat guardado, inicia un trabajo o toma decisiones con tus propias palabras (incluidos Markdown, código, voz o imágenes guardadas). En otra conversación de la misma familia o con otro proveedor, pregunta **«¿Cómo vamos?»** o **«¿Cómo queda la VM?»**. El modelo consulta `purpose_read` con el ámbito actual sin que nombres el chat original. Para distinguir el origen, pregunta **«¿De dónde sacaste esa información?»**.

El índice `<purpose_index>` muestra como máximo tres referencias breves cuando son pertinentes y no fija un límite a lo consultable. `purpose_read` funciona también en modo plan, dentro del ámbito que Aether fijó para ese turno; no admite nombres de conversaciones, rutas, permisos ni operaciones y no cambia el foco por sí misma.

| Consulta interna del modelo (`purpose_read`) | Resultado |
|---|---|
| `{"view":"pending"}` | Objetivos abiertos, incluidos los aplazados. No incluye decisiones independientes. |
| `{"query":"VM"}` | Datos relativos al tema (incluidos motivos, alternativas descartadas y nivel epistémico), con origen y antigüedad. Sin filtro, `all` incluye recuerdos y objetivos cerrados. |
| `{"view":"closed","cursor":"..."}` | Página siguiente mediante `nextCursor` (o `before=nextBefore`). |
| `{"id":42,"offset":0}` | Detalle de un registro visible. Si no cabe, se continúa por caracteres con `nextOffset`. |

La lista ya incluye la ficha en `items[].detail`. No hace falta pedirla otra vez. Si la ficha no cabe, `readById: true` indica que se puede consultar con su `id` y continuar con `nextOffset`.

En una página vacía, si cabe, `emptyReason` diferencia una memoria sin registros visibles (`no_visible_memory`), una vista sin objetivos pendientes o cerrados (`no_pending` o `no_closed`), una búsqueda sin coincidencias (`no_match`) y el final de una vista (`end_of_view`). Con `scan_continues` sigue habiendo páginas por revisar. Los cursores tienen prioridad sobre esta explicación.

El registro es local y no depende del proveedor. No está disponible para conversaciones sin nombre ni turnos privados. Las decisiones sueltas no cuentan como objetivos abiertos. «Esto solo aplica a este proyecto» restringe el alcance; si no hay un proyecto identificado, queda limitado al chat de origen. El historial original del chat es independiente de este registro.
