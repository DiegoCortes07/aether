# Avisos locales de Compute

`/ausencia avisos` abre una bandeja local y ordenada de hechos importantes de Compute. Consultarla no contacta máquinas ni proveedores y no marca nada como leído.

## Uso rápido

1. Ejecuta `/ausencia avisos` para ver hasta veinte avisos pendientes.
2. Revisa las filas que aparecieron y, si corresponde, copia el número final visible en `/ausencia avisos visto <número>`.
3. Vuelve a consultar para ver los avisos posteriores o la siguiente página.

Los avisos se conservan en `runs.db`. Cada fila incluye el proyecto y la orden para ver la tarea. La marca «visto» se aplica a las filas mostradas hasta ese número en la vista general o el proyecto seleccionado. Una fila leída no vuelve a aparecer en la otra vista. Un aviso nuevo que llega después de la página no se marca por accidente.

## Qué significa cada aviso

La bandeja usa frases fijas basadas en estados tipados del registro. Una espera por cuota del agente Codex aparece como espera, no como finalización; una espera repetida no duplica el aviso. Un trabajo incierto se describe como pendiente de revisar. Los registros incompletos se indican explícitamente como no validados, nunca como éxito.

No se muestran texto de tareas, registros, recibos, rutas, credenciales ni contenido recibido de otra máquina. Los avisos son una copia local breve; no ejecutan órdenes, no reintentan trabajos y no envían alertas externas.

## Límites

- La bandeja contiene hasta veinte filas por página, en orden de creación durable.
- Leer no consume avisos. Solo `visto <número visible>` mueve el cursor.
- El número de aviso es una secuencia local del registro, no un identificador remoto.
- La espera por cuota solo se registra cuando un recibo tipado informa `state=waiting` y `reason=quota`; no se deduce de texto, tiempos ni registros.
- Si la base de datos pertenece a una versión posterior, sus avisos permanecen sin cambios.
