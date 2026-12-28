# Informe de ausencia de Compute

`/ausencia informe` muestra un resumen breve de encargos locales de Codex que pueden requerir atención. Es una lectura del historial durable de Compute: no contacta equipos, no consulta proveedores, no modifica registros y no relanza trabajo.

El informe agrupa respuestas inciertas (que no deben relanzarse a ciegas), pausas de cuota sin reintento automático, propuestas que todavía no se enviaron, resultados terminados que requieren revisión y otros resultados cerrados. Presenta identificadores exactos para que el operador consulte el mismo encargo con `/llevar actualizar <id>` o `/llevar ver <id>`. Cuando un resultado Codex terminado cumple las comprobaciones locales de recuperación, el informe ofrece `/llevar resultado <id>`; eso identifica un resultado para revisión, no una aceptación del cambio.

El resumen diferencia que Codex terminó de que el operador haya revisado o aceptado su resultado. No presenta texto de la tarea, rutas, host, configuración ni recibos sin confianza. Las marcas temporales son del reloj local y se identifican como tales.

El historial de Codex incluye encargos abiertos sin límite de antigüedad y los 50 últimos finalizados, sin descontar las compilaciones de ese límite. Se muestran hasta tres filas por grupo. El alcance puede ser el proyecto seleccionado o todos los proyectos locales, según el contexto de la llamada.
