# Crear archivos con `write_file`

`write_file` crea un archivo de texto nuevo dentro de un proyecto permitido. Para cambiar un archivo existente, usa `edit_file`; `write_file` nunca lo reemplaza.

## Uso

1. Indica la carpeta absoluta del proyecto, la ruta relativa y el contenido completo.
2. Aether revisa la ruta y el alcance de la edición, y muestra una confirmación con el archivo, su contenido y, cuando se incluye `check`, la comprobación exacta.
3. Al confirmar, Aether crea el archivo solo si la ruta sigue libre. Si otro proceso la ocupó, no lo sobrescribe.
4. Si la misma tarjeta incluía [`check`](aether-autonomy.md#comprobar-la-edición), la prueba se ejecuta sin volver a preguntar. Sin ese campo, `run_command` requiere su propia confirmación.

La carpeta debe estar permitida y el padre del archivo debe existir ya dentro del proyecto. Se rechazan rutas fuera del proyecto, rutas de secretos, enlaces simbólicos, contenido binario, secretos detectables y contenido que no cabe completo en la tarjeta de confirmación (o supera 5 MiB). Se aplican los mismos límites de tamaño, archivos, agentes activos y delegación que a las ediciones pequeñas: las tareas grandes se delegan, no se dividen para esquivar el límite.

## Deshacer

`/undo` elimina un archivo creado por Aether únicamente si la ruta sigue apuntando al mismo sitio, el contenido sigue igual y el archivo continúa sin seguimiento en Git. Si alguien lo modificó, lo preparó o lo confirmó en Git, Aether conserva el archivo y el intercambio para evitar borrar trabajo ajeno.

Mientras no lo añadas a Git, el archivo que creó Aether figura en el resumen de cambios del chat. Otros archivos tuyos sin seguimiento quedan fuera. Si la ruta se preparó en Git mientras esperabas para confirmar, Aether no la vuelve a crear.
