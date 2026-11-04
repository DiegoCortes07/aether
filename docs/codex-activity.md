# Actividad nativa de Codex

Inicia Agent Radar y después ejecuta `codex` normalmente en cualquier proyecto. Radar observa pasivamente los archivos de sesión locales; no modifica la configuración de Codex ni necesita hooks.

## Ubicación

Radar sigue `CODEX_HOME/sessions` cuando `CODEX_HOME` está definido; de lo contrario usa `USERPROFILE/.codex/sessions` o `HOME/.codex/sessions`. Si no hay directorio personal, no usa una ruta relativa. `AGENT_RADAR_CODEX_DIR` selecciona directamente otra carpeta de sesiones y tiene prioridad sobre las demás opciones. Una carpeta ausente se vuelve a buscar periódicamente.

## Qué se observa

- Una sesión nueva aparece al recibir sus metadatos, incluso antes del primer prompt. En archivos encontrados durante el inventario inicial, Radar toma el final como punto de partida y no reproduce el historial; los descubiertos después se leen desde el principio.
- Los mensajes nuevos de usuario y asistente se muestran en memoria; los mensajes de razonamiento, sistema y desarrollador no se exponen. Las copias de mensajes en eventos heredados se ignoran para no duplicarlos.
- El contexto aporta modelo y esfuerzo cuando están disponibles. El prompt inicia la actividad de modelo y `task_complete` termina el turno; el silencio no demuestra que el proceso haya salido.
- Las llamadas `custom_tool_call` y `function_call` emiten inicio de herramienta con `call_id` y nombre. Sus resultados `custom_tool_call_output` / `function_call_output` emiten fin correlacionado. Se conserva texto de salida en string o bloques `text` / `input_text`; imágenes y razonamiento se omiten. Argumentos y resultados son resúmenes de hasta 4000 caracteres Unicode, no un API de Historial completo de Codex.
- `apply_patch` puede aportar la primera ruta de un encabezado Add/Update/Delete; indica una ruta solicitada, no una escritura confirmada. Un input libre de `exec` se conserva como texto: nunca se ejecuta ni se interpreta como prueba de autoría sobre archivos. Sin ruta explícita, estado de salida o jerarquía documentada, no hay datos; no inferir éxito, costo cero ni ausencia de hijos.
- `turn_aborted` termina el turno con detalle de interrupción. Ni ese evento ni `task_complete` demuestran que el proceso terminó. Los costos, salida del proceso y jerarquía nativa de hijos siguen sin datos en este canal; los archivos históricos comprimidos `.jsonl.zst` se ignoran.
- La captura se comprueba antes de cada emisión: si se desactiva, ni texto de herramientas ni rutas de su detalle se publican. Al arrancar no se reproduce historia; un resultado cuyo inicio quedó antes del inventario puede conservar `call_id` sin nombre. Hasta 512 llamadas pendientes conservan nombre para correlación.

## Evidencia y límites de cobertura

**Verificado con fuentes reales:** siete rollouts contienen 39 llamadas y 39 resultados; estos últimos incluyen 95 bloques `input_text` y dos `input_image`. Solo se imprimieron cantidades/tipos, no contenido. Esos tipos reales motivaron el parser; no se lanzó un modelo para producir actividad nueva.

**Verificado solo con fixtures sintéticos:** emisión/correlación, ambos formatos de resultado textual, interrupción, límite Unicode, captura desactivada y cambio de captura entre eventos, omisión de imágenes/razonamiento, no reproducción histórica, bytes fuente intactos y no ejecución de rutas. Verificación independiente del límite de captura: 11 tests y typecheck pasaron. No se afirma visualización de extremo a extremo ni lectura histórica completa de Codex.

**No probado:** ejecución nueva real de Codex, subagentes nativos y control de terminal externa. La lectura es pasiva; este cambio no modifica configuración ni permite enviar órdenes.

La búsqueda, el número de archivos seguidos y el tamaño de línea están limitados. Si un archivo deja de seguirse por el límite y después vuelve a descubrirse, puede reproducirse su contenido. Solo se sigue una profundidad acotada de directorios y no se atraviesan enlaces simbólicos, incluidos los de directorios padres. Los registros incompletos esperan al salto de línea; al detectar un truncamiento se omite el contenido de reemplazo ya presente. Como cualquier seguimiento por sondeo, no puede garantizar actividad que aparezca y desaparezca entre lecturas ni detectar todas las sustituciones que alcanzan el tamaño anterior entre sondeos. La lectura inicial de metadatos está limitada a un prefijo del archivo, por lo que archivos grandes o inusuales pueden carecer de contexto hasta que Codex vuelva a escribirlo.
