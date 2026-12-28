# Mediciones guardadas

Las dos consultas leen únicamente el historial. No conectan con el proveedor ni inician trabajos.

## Un trabajo del proyecto

Usa `/compilar recursos <id>` después de recuperar el recibo. En Actions se muestran por separado Windows y Linux, con las duraciones en milisegundos de dependencias, pruebas y release. Si el recibo llegó **después** del cierre y faltaba el original, verás esa procedencia. No se modifica el veredicto.

En recibos con muestras verás la RAM y el disco ocupados **en toda la máquina** (incluidos el sistema y otros procesos), la capacidad, el espacio libre inicial y el mínimo libre observado. Por ejemplo, con 8000 MiB totales y un mínimo de 1300 libres, se observaron hasta 6700 MiB ocupados. No significa que el compilador haya usado 6700 MiB.

Se intenta medir al inicio, cada dos segundos y al terminar cada paso; pueden quedar picos entre muestras. Los datos ausentes, parciales o incompatibles no se rellenan con ceros. El nodo Linux solo informa la duración registrada, cuando existe. Nada de esto determina la aprobación ni recomienda automáticamente el tamaño de una máquina.

## Este PC, sin separar proyectos

`/compilar recursos` muestra la última medición guardada para `quick`, `full` y `build`. Es una consulta de solo lectura: no inicia verificaciones, compilaciones, muestreos ni migraciones de la tabla de mediciones. No necesita seleccionar un proyecto.

El resumen cuenta pasos registrados, suma sus duraciones exactas y muestra fallos/tiempos agotados. El pico se presenta como total real solo cuando cada paso registrado tiene una medida válida. Si hay valores desconocidos, no compatibles, corruptos o una lectura limitada, no se afirma un máximo total; cualquier pico parcial queda identificado como tal.

La tabla no conserva proyecto ni commit. Estas observaciones no predicen rendimiento en otro host, no seleccionan el mejor runner ni dimensionan una VM. Si falta la tabla o su esquema es anterior/incompleto, el comando lo indica sin modificarla.
