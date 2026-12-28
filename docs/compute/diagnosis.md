# Diagnóstico de fallos de `/compilar`

Un fallo se muestra enseguida. Aether añade «comprobando si ya fallaba en la base» únicamente si encontró evidencia completa y comparable para esa plataforma. Si el candidato tiene una lista íntegra de fallos y un entorno identificable, pero falta la comparación, puede ofrecer `/compilar full <SHA-base>` como vista previa. Requiere confirmación.

Un código de salida distinto de cero en el paso `full_suite` también puede indicar un error al compilar o preparar las pruebas. Sin nombres completos y evidencia coherente, verás «sin diagnóstico completo»: revisa el recibo y los registros. No se atribuye el problema a una prueba, no se propone gastar cuota comprobando la base y no se avisa al autor. Las señales confirmadas de falta de espacio, memoria o tiempo se muestran por separado como infraestructura.

En el perfil de Compute, cada nombre de prueba incluye la suite, por ejemplo `src_tauri::tests::parse` o `aether_run::tests::parse`. Aunque compartan el resto del nombre, no son el mismo fallo. Se pueden leer recibos antiguos sin ese dato, pero no se comparan con los nuevos ni para atribuir fallos ni para decidir que una repetición pasó.

## Repetir en limpio

No se repiten trabajos automáticamente. Si quieres una comprobación deliberada del mismo commit, usa `/compilar full <SHA-completo>` y confirma la propuesta. La repetición usa el SHA explícito en GitHub; no altera tu copia local.

`passed_flaky` es una nota informativa por plataforma, no un nuevo resultado de la ejecución. Solo aparece tras una primera prueba fallida con nombres completos y otra ejecución confirmada que pasa por completo el mismo SHA, proyecto, repositorio, control, receta y entorno observado. No cambia el resultado guardado ni autoriza integración.

Los fallos previos y los nuevos se muestran por plataforma. El texto preparado para un autor, cuando existe una base completa comparable, contiene solo las pruebas nuevas; nunca logs, órdenes ni fallos de infraestructura. Envíalo solo después de la aprobación explícita correspondiente. Si la evidencia está incompleta, los entornos no coinciden o no hay pruebas nuevas, no se prepara ese mensaje.
