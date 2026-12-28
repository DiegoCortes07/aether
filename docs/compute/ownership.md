# Evidencia de propiedad local

Compute solo atribuye un checkout a una misión cuando la identidad persistida, el registro Git y la sesión nativa viva coinciden exactamente. Una ruta parecida o un terminal con el mismo directorio no bastan.

## Comprobación antes de avisar

`ownership::owner(app, path, commit)` devuelve una identidad inmutable para comparar después de la confirmación. Comprueba una copia limpia en el HEAD solicitado, la rama y el worktree registrado, una única misión y etapa persistidas, el inicio observado por el watcher y el lanzamiento nativo vivo del mismo terminal. Consulta al host local sin depender de la lista recortada de la interfaz. Un fallo de lectura de las misiones no equivale a una lista vacía. La coincidencia identifica la misión, no prueba la autoría de un commit.

Después de que la persona confirme, el llamador debe repetir la comprobación con el mismo checkout y commit y exigir igualdad completa con el `Owner` ofrecido antes de avisar. Si cambió el commit, terminal, inicio, misión, rama o sesión del host, se debe rechazar y pedir una revisión nueva.

## Comprobación antes de llevar

`ownership::idle(app, path)` permite continuar solo cuando no detecta agente vivo, operación local pendiente ni misión sin resolver en el destino. Si falta una etapa o todavía no hay un inicio PTY observado, la misión podría estar lanzándose o haber fallado; la comprobación se niega en lugar de asumir que está inactiva.

## Límites

Estas funciones son guardas de lectura, no reservas atómicas. El llamador debe ejecutar `idle` lo más cerca posible de la acción y no anunciar éxito si la identidad deja de ser válida. La coordinación que haga atómica una acción frente a otra ventana pertenece a la capa de persistencia y no se infiere de una comprobación de snapshot.

Una respuesta negativa significa «no hay evidencia suficiente»; no significa que la misión o el agente no existan. No se inspeccionan transcripciones ni se inicia, notifica o modifica ningún PTY.

## Resumen local de `/ausencia`

La consulta de ausencia no solicita una lista nueva al host de terminales: esa interfaz puede reconectar o enlazar sesiones. Cuenta misiones abiertas en esta ventana y muestra una **muestra parcial** de terminales ya observadas por Aether (hasta 64 entradas, con antigüedad de hasta 6 segundos). Los registros de agente o vínculos son indicios, no procesos confirmados. Sin una muestra reciente se indica que faltan datos. Con carpeta seleccionada se comparan rutas de forma léxica, sin explorar las de otras sesiones: se busca la misma carpeta de misión y se incluyen las terminales en esa carpeta y sus subcarpetas. Un alias de ruta, otra ventana o una sesión omitida pueden faltar; cero coincidencias no demuestra que no haya agentes.

El texto distingue el apagado del PC (que detiene sus procesos locales) de un trabajo que ya corre en una máquina remota, que podría continuar sujeto a su permiso y al último estado conocido; el resumen no lo verifica. `/llevar <equipo> codex -- <resumen>` propone una sesión nueva en el servidor, no transfiere el proceso activo. Ningún recuento autoriza a apagar el equipo.
