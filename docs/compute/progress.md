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

## Supervisión acotada de inactividad

Las propuestas de `/compilar full` y `/compilar release` en equipos Linux muestran antes de confirmar los 15 minutos de inactividad y el tope total de 150 minutos. Un nodo anterior puede rechazar el límite: no se reintenta con menos protección. Los intentos antiguos sin límite de inactividad siguen siendo consultables. Esto no cambia las sesiones de Codex ni GitHub Actions.

Solo una receta `full` o `release` con `idleSecs: 900` coincidente en receta y permiso habilita esta protección. El nodo cuenta todos los bytes drenados, incluso después del tope de `output.log`, y consulta `CPUAccounting`, `CPUUsageNSec` y `ActiveState` de la unidad hija exacta mediante el ejecutor de control acotado. No inspecciona procesos por PID ni interpreta silencio como falta de CPU.

La unidad solo se detiene tras 900 segundos con muestras positivas consecutivas de cero bytes nuevos y cero avance de CPU. Un fallo, muestra incompleta o unidad que deja de estar activa reinicia la ventana. Antes de crear un recibo, el nodo reevalúa y exige que systemd confirme que esa unidad quedó inactiva. Solo entonces registra `timed_out` con `exit_code: null`; no lo presenta como prueba fallida ni como compilación exitosa. Una cancelación confirmada por el estado protegido gana la carrera y conserva su resultado `refused`. El límite total de 9000 segundos permanece vigente. Que `systemd-run` salga con cero tras recibir una orden de parada no equivale a superar la receta: si se desconoce el resultado de la parada, no se emite un éxito.

Los detalles de progreso siguen llegando únicamente durante una consulta explícita. El resumen local no muestra bytes de salida, rutas, mensajes de error ni contenido del proyecto. Nodos legados con `idleSecs` ausente en ambos lugares conservan el comportamiento previo; límites ausentes o distintos entre receta y permiso se rechazan.
