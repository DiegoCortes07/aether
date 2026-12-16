# Comparar misiones de AETHER

Una comparación reúne dos misiones que se iniciaron explícitamente como alternativas para la misma tarea. Sirve para revisar lo observado y escoger un siguiente paso; **no integra, descarta ni publica automáticamente** ninguna rama.

Esta página describe **misiones A/B**: cada alternativa es un agente trabajando en un worktree/branch registrado. No es el comparador offline de respuestas de modelos. `scripts/aether-compare.mjs` es otra herramienta: lee archivos JSON/JSONL con respuestas etiquetadas como `aether` y `baseline`, las empareja por pregunta y modelo, y genera métricas; no lanza misiones ni integra ramas.

## Solicitar dos alternativas

Puedes pedir en lenguaje natural «Manda dos agentes para implementar el filtro de fechas y compara sus resultados» o usar `/compare <repo> <modelo-A> <modelo-B> <tarea>`. Opcionalmente, ` | ` separa los criterios de aceptación del texto de tarea. Escoge modelos distintos y revisa la tarjeta común con ambos modelos, criterios y carpetas antes de confirmar. Cada misión tiene su propia rama/worktree, partiendo de la misma base confirmada; los cambios sin commit de tu árbol no se copian.

Si falla el segundo lanzamiento, no presupongas que existen dos resultados: consulta `/missions`. La primera misión queda en su estado. La relación entre candidatas se conserva por sus IDs asociados, no por similitud de títulos o tareas. Consulta **«¿Qué agentes tienen la misma tarea?»**, **«Mis comparaciones»** o `/compare <id-o-slug>` para abrir/refrescar la evidencia de una misión enlazada.

## Qué evidencia presenta

La vista resume el estado de cada misión y una parte acotada de su diff respecto de la base registrada. Donde corresponde, comprueba conflictos con una sonda de lectura; estar detrás de la rama base no es por sí solo un conflicto. Puede mostrar recibo de verificación solo si corresponde al commit actual y el árbol está limpio. La vista llama la atención sobre archivos omitidos o contenido protegido; una sección truncada o no leída no equivale a ausencia de cambios.

El resumen solo permite una preferencia relativa si ambas candidatas están asentadas y limpias y hay una diferencia completa de verificación entre ellas (una pasada completa frente a un fallo completo actual). Esto habla de la evidencia de verificación, no de calidad absoluta. Verificación rápida, antigua, incompleta, fallida al leer, árbol sucio o diff truncado no demuestra ganadora. La comparación se abstiene cuando los datos no permiten distinguir.

Los criterios de aceptación permanecen sin evaluar por la comparación. Un recibo de verificación no prueba que se cumplieron los criterios originales; el punto de extensión para una revisión independiente está ligado al HEAD y texto de aceptación exactos y la vista no lanza esa revisión por sí sola.

## Previsualización visual

Para tareas reconocidas como diseño visual, el handoff pide a cada agente guardar una captura renderizada final en `<mission-id>.preview.png`, junto al archivo de handoff `<mission-id>.md`. AETHER no genera ni ejecuta la previsualización. El visor lee solo esas rutas derivadas de la misión, requiere que exista el handoff, y rechaza capturas antiguas, rutas redirigidas, enlaces inseguros, PNG inválido o tamaño/dimensiones/memoria decodificada fuera de límites. La miniatura Unicode de luminancia es orientativa; si falta o la captura es inválida, la vista lo dice en vez de inventar una imagen.

## Elegir, mejorar o cerrar

1. Inspecciona ambas tareas, diferencias, criterios, capturas y pruebas. Di **«Muéstrame la comparación»** para actualizarla o **«Mis comparaciones»** y **«Ver comparación <id>»** para cambiar el par.
2. **Elegir A**, **Elegir B** o **«Me gusta más el segundo, quédate con ese»** abre la confirmación de merge habitual para una candidata asentada. No se integra hasta que confirmes; la otra misión permanece intacta.
3. **Pedir mejoras** puede proponer un mensaje supervisado a una misión activa; por ejemplo **«Pide mejoras a B: aumenta el contraste del menú»**. Revisa y confirma el mensaje, y luego actualiza la comparación.
4. Tras integrar una alternativa, **«Descarta la otra»** solicita confirmación de eliminación por separado. Las protecciones por agentes activos o worktrees inseguros siguen vigentes. El descarte puede eliminar trabajo no recuperable.

Un resultado histórico no restaura el acceso al worktree antiguo. Revisa el estado en vivo y vuelve a iniciar trabajo si necesitas una nueva comparación. Para instrucciones generales consulta [despacho](aether-dispatch.md), [worktrees](aether-worktrees.md) y [handoffs](aether-handoffs.md).

## Fuentes

- [Vista/solicitud de comparación de misiones](../src-tauri/src/aether/dispatch/tools/comparison.rs), [evidencia y vista previa](../src-tauri/src/aether/comparison/preview.rs)
- [Comparador offline de respuestas](../scripts/aether-compare.mjs)

[Índice de documentación](README.md)
