# Qué se conserva al cerrar Aether

El historial de Compute vive en `compute/runs.db`, bajo la carpeta de datos de Aether. Se abre al usar Compute, no al arrancar el monitor. No reemplaza `radar_memory.db` ni necesita un proceso permanente.

| Estado | Qué se sabe | Qué puedes hacer |
|---|---|---|
| Propuesta | Hay una petición local. No se envió. | Revisar el proyecto, commit, receta y destino. Confirmar antes de su vencimiento o descartarla. |
| Envío sin confirmar | Se reservó el único intento antes de contactar al destino. | Buscar el intento por su identidad. Una búsqueda vacía no prueba que haya fallado. |
| Activa | El destino devolvió un identificador estable. | Consultar o pedir cancelación. La solicitud de cancelación no es el resultado. |
| Sin contacto | Se perdió la respuesta o no hay una prueba concluyente. | Reconciliar el mismo intento. No se reenvía automáticamente. |
| Terminada | Hay un resultado registrado o se descartó una propuesta local. | Consultar la evidencia. Un archivo compilado no implica que se haya probado. |

Las propuestas congelan los bytes de la petición, su vencimiento y los límites. La confirmación queda ligada a esos bytes. Dos ventanas no pueden reclamar la misma propuesta. Un recibo tardío de una revisión anterior no puede reemplazar el resultado ni cambiar de ejecución en el proveedor.

`/compilar lista` conserva los trabajos abiertos y una ventana de los 50 terminados más recientes. Para recuperar trabajos anteriores ligados a un commit, usa `/compilar buscar <SHA completo> [página]`. La búsqueda requiere exactamente 40 caracteres hexadecimales en minúscula, está limitada al proyecto seleccionado y muestra 20 resultados por página, incluidos los intentos sin cerrar y las propuestas vencidas. Copia `/compilar ver <id>` para leer un registro; `buscar` no actualiza ni reintenta nada. El historial local permite consultar el SHA aunque el objeto Git ya no esté presente en el checkout.

## Copias locales

Al usar Compute, Aether puede guardar una copia diaria coherente en `compute/snapshots/`. Conserva siete generaciones y comprueba la integridad antes de publicar cada archivo. No incluye el contenido de los binarios, las claves SSH ni las sesiones de los CLI. No publiques esa carpeta: sí contiene metadatos privados.

Una copia antigua **no prueba que el destino esté detenido**. No reemplaces la base en uso. Antes de reanudar tras perder un equipo hay que recuperar y conciliar los intentos, renovar los permisos y descartar que el propietario anterior siga activo. No hay restauración ni relevo automáticos.

Una versión posterior con columnas opcionales conserva la compatibilidad. Un formato mayor solo permite lectura: actualiza Aether para volver a escribir. Un archivo ajeno provoca un error, no se convierte.
