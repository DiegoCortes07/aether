# Transferencia de resultados de Compute

La recepción remota solo enumera los cinco nombres Linux de `scripts/verify.mjs release`. El nodo exige identidad de ejecución, intento, época y hash de especificación coincidentes, política local válida, recibo terminal `ok` y receta fija `release`. Lee exclusivamente desde `runs/<run>/<attempt>/evidence/`; no acepta rutas proporcionadas por el cliente.

Cada respuesta `recv` trae como máximo 640 KiB de bytes codificados, más el tamaño, offset, SHA-256 del fragmento y SHA-256 completo. El cliente verifica cada fragmento antes de añadirlo a un `.part` reanudable, limita cada archivo a 128 MiB y solo publica el nombre final dentro de su directorio privado cuando longitud y hash completos coinciden. Un archivo previo no se reemplaza. La respuesta registra `tested_on: false`: descargar una salida no acredita que se haya ejecutado en el equipo local.

La operación no ejecuta los binarios ni modifica el estado remoto. Transporte interrumpido o resultado no verificable se mantiene como parcial/no disponible; la interfaz superior debe conservar cualquier evidencia ya verificada y pedir confirmación propia antes de iniciar otras acciones.
