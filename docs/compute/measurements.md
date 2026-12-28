# Historial local de recursos

`/compilar recursos` muestra la última medición guardada para `quick`, `full` y `build`. Es una consulta de solo lectura: no inicia verificaciones, compilaciones, muestreos ni migraciones de la tabla de mediciones. No necesita seleccionar un proyecto.

El resumen cuenta pasos registrados, suma sus duraciones exactas y muestra fallos/tiempos agotados. El pico se presenta como total real solo cuando cada paso registrado tiene una medida válida. Si hay valores desconocidos, no compatibles, corruptos o una lectura limitada, no se afirma un máximo total; cualquier pico parcial queda identificado como tal.

La tabla no conserva proyecto ni commit. Estas observaciones no predicen rendimiento en otro host, no seleccionan el mejor runner ni dimensionan una VM. Si falta la tabla o su esquema es anterior/incompleto, el comando lo indica sin modificarla.
