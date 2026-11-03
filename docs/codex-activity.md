# Actividad nativa de Codex

Inicia Agent Radar y después ejecuta `codex` normalmente en cualquier proyecto. Radar observa pasivamente los archivos de sesión locales; no modifica la configuración de Codex ni necesita hooks.

## Ubicación

Radar sigue `CODEX_HOME/sessions` cuando `CODEX_HOME` está definido; de lo contrario usa `USERPROFILE/.codex/sessions` o `HOME/.codex/sessions`. Si no hay directorio personal, no usa una ruta relativa. `AGENT_RADAR_CODEX_DIR` selecciona directamente otra carpeta de sesiones y tiene prioridad sobre las demás opciones. Una carpeta ausente se vuelve a buscar periódicamente.

## Qué se observa

- Una sesión nueva aparece al recibir sus metadatos, incluso antes del primer prompt. En archivos encontrados durante el inventario inicial, Radar toma el final como punto de partida y no reproduce el historial; los descubiertos después se leen desde el principio.
- Los mensajes nuevos de usuario y asistente se muestran en memoria; los mensajes de razonamiento, sistema y desarrollador no se exponen. Las copias de mensajes en eventos heredados se ignoran para no duplicarlos.
- El contexto aporta modelo y esfuerzo cuando están disponibles. El prompt inicia la actividad de modelo y `task_complete` termina el turno; el silencio no demuestra que el proceso haya salido.
- No se muestran herramientas, costos ni finalización del proceso a partir de estos archivos. Los archivos históricos comprimidos `.jsonl.zst` se ignoran.

La búsqueda, el número de archivos seguidos y el tamaño de línea están limitados. Si un archivo deja de seguirse por el límite y después vuelve a descubrirse, puede reproducirse su contenido. Solo se sigue una profundidad acotada de directorios y no se atraviesan enlaces simbólicos, incluidos los de directorios padres. Los registros incompletos esperan al salto de línea; al detectar un truncamiento se omite el contenido de reemplazo ya presente. Como cualquier seguimiento por sondeo, no puede garantizar actividad que aparezca y desaparezca entre lecturas ni detectar todas las sustituciones que alcanzan el tamaño anterior entre sondeos. La lectura inicial de metadatos está limitada a un prefijo del archivo, por lo que archivos grandes o inusuales pueden carecer de contexto hasta que Codex vuelva a escribirlo.
