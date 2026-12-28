# Diagnóstico de fallos de `/compilar`

Un fallo se muestra enseguida. Aether añade «comprobando si ya fallaba en la base» únicamente si encontró evidencia completa y comparable para esa plataforma. Sin esa evidencia, no etiqueta el fallo: si hay una base publicada identificada, ofrece proponer `/compilar full <SHA-base>` como vista previa; requiere confirmación.

## Repetir en limpio

No se repiten trabajos automáticamente. Si quieres una comprobación deliberada del mismo commit, usa `/compilar full <SHA-completo>` y confirma la propuesta. La repetición usa el SHA explícito en GitHub; no altera tu copia local.

`passed_flaky` es una nota informativa por plataforma, no un nuevo resultado de la ejecución. Solo aparece tras una primera prueba fallida con nombres completos y otra ejecución confirmada que pasa por completo el mismo SHA, proyecto, repositorio, control, receta y entorno observado. No cambia el resultado guardado ni autoriza integración.

Los fallos previos y los nuevos se muestran por plataforma. El texto preparado para un autor, cuando existe una base completa comparable, contiene solo las pruebas nuevas; nunca logs, órdenes ni fallos de infraestructura. Envíalo solo después de la aprobación explícita correspondiente. Si la evidencia está incompleta, los entornos no coinciden o no hay pruebas nuevas, no se prepara ese mensaje.
