# Instantáneas privadas de trabajo

`/equipos instantanea` propone un commit local y privado que contiene los cambios sin confirmar del checkout actual. La propuesta no escribe objetos, archivos, refs ni el índice. Muestra todas las rutas y una huella para que puedas revisar exactamente qué aprobar.

## Uso

1. Ejecuta `/equipos instantanea` y revisa cada ruta, acción, modo y la huella.
2. Si el listado es correcto, confirma exactamente esa huella con `/equipos instantanea crear <huella>`.
3. Aether vuelve a leer HEAD, el estado, las rutas, los bytes y los modos antes y después de crear el objeto. Un cambio intermedio invalida la operación con `unstable_tree`; vuelve a revisar la lista. El comando solo funciona desde la raíz del mismo checkout que Compute tiene asociado al proyecto.

El resultado es un SHA de commit con `HEAD` como único padre. No se crea ni mueve una rama, etiqueta o referencia, y no se usa el índice real. El índice temporal está fuera del checkout, bajo el directorio privado de datos de Compute. Los archivos ignorados no se incluyen.

## Límites de seguridad

Se rechazan nombres no portables o sensibles, enlaces simbólicos/reparse, hardlinks, submódulos, LFS, archivos mayores de 10 MiB y capturas sobre 100 MiB o 512 archivos. También se rechazan renombres, conflictos, eliminaciones staged y archivos que aparecen modificados tanto en el índice como en el working tree, porque su interpretación o modo podría ser ambiguo. Las eliminaciones normales del working tree se conservan, incluso cuando también desapareció su carpeta padre.

La instantánea no se publica y no sirve como permiso para Actions. Es un objeto Git local sin referencia: Git puede borrarlo durante una recolección de basura si ninguna operación posterior lo conserva o lo usa a tiempo.

Compute rechaza configuraciones locales con filtros o inclusiones y no entra en submódulos. La exclusión de nombres sensibles no detecta todos los secretos. Revisa el contenido antes de aprobar cualquier envío. Si se interrumpe la creación, pueden quedar objetos sin referencia; no se actualiza la rama.
