# Handoff de evidencia de Compute

`/compilar entrega <id>` lee el registro local y presenta un resumen copiable para la validación externa. No consulta GitHub, no inicia trabajos y no autoriza integrar cambios.

El resumen solo se emite cuando coinciden el ID del proyecto y el commit exacto, el checkout actual está limpio, el `origin` normalizado y el controlador protegido coinciden con la ruta guardada, y el intento guardado terminó con recibos validados para Windows x64 y Linux x64. Para cada plataforma muestra el trabajo, el artefacto y su SHA-256, los resultados completos de pruebas/release/dependencias y los cinco archivos con sus huellas y smoke-tests. «Solo formato» no cuenta como smoke-test. Para Linux se exige además la versión máxima de glibc observada en los cinco productos (hasta 2.35). Los recibos anteriores sin este dato sirven para recuperar los archivos, no para acreditar una entrega compatible.

El enlace conocido es el de la ejecución de GitHub Actions. Si el recibo está ausente, el recibo marcaba el artefacto como vencido, el estado es incompleto, hay una discrepancia de identidad o el checkout no está limpio, el comando se niega a producir un handoff. El operador debe resolver o explicar esa evidencia faltante fuera de este resumen. Un handoff apoya la evaluación de un candidato externo; no es aprobación ni permiso de integración.

## Revisión de copias locales

`/compilar entrega <id> archivos` añade una observación actual y de solo lectura de las copias privadas de Windows x64 y Linux x64. Sin `archivos`, `/compilar entrega <id>` conserva su comportamiento de resumen histórico. La variante nueva revalida la propuesta y el checkout limpio, vincula cada carpeta al intento guardado y vuelve a calcular el SHA-256 de los cinco ejecutables esperados por plataforma. Si falta un archivo, cambió, aparece un archivo extra o la carpeta no es segura, no se emite el resumen con archivos. Una copia recuperada después del cierre se usa solo si su registro validado está intacto; un registro nuevo corrupto nunca hace que se presente la copia antigua como si fuera actual.

El resultado distingue los recibos históricos de la integridad observada ahora en disco. No cambia el veredicto, no consulta el proveedor y no promete disponibilidad: el campo histórico `expired:false` no garantiza que Actions aún conserve el artefacto. Tampoco autoriza abrir los binarios ni integrar el candidato.

El registro local de una copia tardía valida conjuntamente su cuerpo, huella y columnas de identidad del archivo (ID, SHA-256 y tamaño) antes de reutilizarlo o reemplazar su carpeta. Un desacuerdo detiene la operación y no se repara automáticamente. La huella detecta inconsistencias entre valores guardados, pero no autentica por sí sola una base SQLite que alguien haya modificado.
