# Recuperar una fusión con conflictos

Cuando la previsualización local detecta conflictos, AETHER no inicia la fusión ni modifica el índice, el árbol de trabajo o las referencias. El diagnóstico devuelve una lista breve de rutas relativas del repositorio —no el contenido de los archivos— al modelo para que pueda orientar el siguiente paso.

## Qué hacer

1. Revisa las rutas que Git señaló y confirma el objetivo con AETHER.
2. El modelo puede inspeccionar los dos lados y proponer una resolución mediante `run_operation`. Cada comando se muestra y requiere su propia autorización; no se ejecuta por el mero hecho de que la fusión haya fallado.
3. Después de resolver, preparar y confirmar el cambio, verifica el estado del repositorio y los dos padres del commit de fusión. La previsualización inicial no sustituye esta revisión.

Si Git devuelve una ruta que no se puede validar con seguridad, AETHER informa el conflicto sin incluir esa ruta ni detalles del archivo. No intenta adivinar una ruta, mostrar contenido de Git o continuar con la fusión; inspecciona el estado local y decide cómo proceder.

La confirmación del comando sigue siendo específica a ese comando. No autoriza publicar, contactar remotos, ejecutar otro comando ni iniciar una misión externa.
