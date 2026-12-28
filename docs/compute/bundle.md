# Contrato de devolución de cambios

El resultado de un agente es un **cambio de árbol**, no una orden para fusionar ni una ruta elegida por el agente. La oferta v1 de `aether_run::bundle::Bundle` relaciona `run`, `attempt`, `epoch`, `spec_sha`, `project` y `base` con el encargo exacto. El origen aprobado puede ser un commit privado. No implica que el agente haya pasado pruebas.

- Con cambios: `commit` es un commit de un solo padre (`base`). Se cuenta cada ruta cambiada, sin agrupar renombres. `sha256` y `bytes` identifican el paquete; la lista de nombres se calcula al inspeccionarlo, no se acepta una lista remota como autoridad.
- Sin cambios: se exige `commit == base`, cero archivos, cero bytes y el SHA-256 de la secuencia vacía. Un archivo cortado no cumple el contrato.
- Máximo 512 rutas cambiadas, 10 MiB por archivo y 100 MiB en total. El protocolo usa bloques de hasta 512 KiB. Se rechazan enlaces, nombres no portables, colisiones de mayúsculas, archivos privados conocidos, punteros de Git LFS y claves privadas evidentes. Esta primera versión restringe las rutas cambiadas a ASCII; no intenta adivinar equivalencias de Unicode entre sistemas.
- Validar la oferta no prueba la integridad del paquete ni del árbol. Hay que comprobarlos por separado y dejar el resultado en una cuarentena ajena a las ramas del usuario. Las huellas comprueban identidad, no honestidad del origen. No ejecutar código devuelto automáticamente.
