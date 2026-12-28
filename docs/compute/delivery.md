# Handoff de evidencia de Compute

`/compilar entrega <id>` lee el registro local y presenta un resumen copiable para la validación externa. No consulta GitHub, no inicia trabajos y no autoriza integrar cambios.

El resumen solo se emite cuando coinciden el ID del proyecto y el commit exacto, el checkout actual está limpio, el `origin` normalizado y el controlador protegido coinciden con la ruta guardada, y el intento guardado terminó con recibos validados para Windows x64 y Linux x64. Para cada plataforma muestra el trabajo, el artefacto y su SHA-256, los resultados completos de pruebas/release/dependencias y los cinco archivos con sus huellas y smoke-tests. «Solo formato» no cuenta como smoke-test. Para Linux se exige además la versión máxima de glibc observada en los cinco productos (hasta 2.35). Los recibos anteriores sin este dato sirven para recuperar los archivos, no para acreditar una entrega compatible.

El enlace conocido es el de la ejecución de GitHub Actions. Si el recibo está ausente, el artefacto venció, el estado es incompleto, hay una discrepancia de identidad o el checkout no está limpio, el comando se niega a producir un handoff. El operador debe resolver o explicar esa evidencia faltante fuera de este resumen. Un handoff apoya la evaluación de un candidato externo; no es aprobación ni permiso de integración.
