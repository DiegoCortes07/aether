# Crear archivos con `write_file`

`write_file` crea un archivo de texto nuevo dentro de un proyecto permitido. Para cambiar un archivo existente, usa `edit_file`; `write_file` nunca lo reemplaza.

## Uso

1. Indica la carpeta absoluta del proyecto, la ruta relativa y el contenido completo.
2. Aether revisa la ruta y crea el archivo solo si sigue libre. Si otro proceso la ocupó, no lo sobrescribe.
3. Si falta alguna carpeta dentro del proyecto, también la crea y lo dice.
4. Si el encargo incluía [`check`](aether-autonomy.md#comprobar-la-edición), ejecuta después la prueba.

En un chat supervisado por otro programa se muestra antes una confirmación con el archivo y su contenido, la carpeta debe existir ya y el contenido tiene que caber completo en la tarjeta.

Se rechazan rutas fuera del proyecto, rutas de secretos, enlaces simbólicos, contenido binario, credenciales que parecen reales y contenido de más de 20 MiB. Se aplican los mismos límites que a [las ediciones](aether-autonomy.md#ediciones-pequeñas-del-asistente).

## Deshacer

`/undo` elimina un archivo creado por Aether únicamente si la ruta sigue apuntando al mismo sitio, el contenido sigue igual y el archivo continúa sin seguimiento en Git. Si alguien lo modificó, lo preparó o lo confirmó en Git, Aether conserva el archivo y el intercambio para evitar borrar trabajo ajeno. Las carpetas que creó se quitan si quedan vacías.

Mientras no lo añadas a Git, el archivo que creó Aether figura en el resumen de cambios del chat. Otros archivos tuyos sin seguimiento quedan fuera. Mientras no cambie, Aether puede volver a editarlo. Si Git ya sigue una ruta que falta en el disco, Aether no la crea encima.
