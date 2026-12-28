# Progreso seguro de compilaciones Linux

`/compilar actualizar <id>` solicita el estado al nodo aprobado. `/compilar ver <id>` vuelve a mostrar la última consulta local, con su antigüedad. Si se pierde el contacto, el detalle anterior deja de mostrarse. Una consulta explícita de estado puede mostrar qué paso fijo del nodo estaba activo y cuánto registro acotado había guardado. Esto es evidencia informativa, no una predicción de finalización ni un diagnóstico de fallo.

## Datos visibles

| Campo | Significado |
|---|---|
| `step` | Uno de los pasos fijos `full_loopback_probe` (sonda de red privada, sin ejecutar la batería), `npm_install`, `cargo_fetch_0`–`cargo_fetch_4`, `verify_full` o `verify_release`, compatible con la receta. |
| `log_bytes` | Bytes actualmente retenidos en el registro combinado, dentro del límite del permiso. |
| `capped` | El registro alcanzó su límite; después de eso, el silencio no se puede medir con ese archivo. |
| `silence_secs` | Segundos desde la última escritura observada cuando existe salida y el registro no está al límite; en otro caso es desconocido. |

El nodo publica un sidecar privado con la identidad exacta de run, attempt, epoch y spec. Una lectura ausente, no regular, demasiado grande, malformada o con identidad distinta se descarta. El PC vuelve a comprobar identidad y valores permitidos antes de guardar la observación tipada.

## Límites

- Los detalles solo llegan durante una petición explícita de estado. No hay sondeo, temporizador, proceso auxiliar ni cancelación por inactividad.
- El resumen local no muestra bytes de salida, rutas, mensajes de error ni contenido del proyecto.
- Nodos anteriores y registros sin metadata conservan el estado anterior sin detalle; el silencio o un dato desconocido nunca convierten un trabajo en fallido.
