# Resolución de conflictos al integrar una rama

Una aprobación de `project_process` para `git merge <rama>` incluye la resolución automática de conflictos de texto cuando el proyecto y el proveedor permiten esa capacidad. No hace falta pedir una segunda aprobación para lanzar el subagente: la tarjeta original muestra qué motor/modelo recibirá los hunks.

## Qué ocurre

1. Aether fija los OID de `HEAD` y de la rama local elegida y ejecuta una inspección de Git sin modificar el índice ni el árbol de trabajo.
2. Si la fusión es limpia, continúa por el flujo de merge supervisado que ya existía.
3. Si hay conflictos, Aether envía al subagente sin herramientas solo el archivo, el bloque marcado y hasta tres líneas de contexto a cada lado. El subagente debe proponer una resolución que preserve ambos cambios.
4. Aether arma un commit de dos padres en objetos Git, verifica que solo cambien las rutas conflictivas y que los dos padres sean los OID fijados. Solo entonces el proceso supervisado avanza la rama actual hasta ese commit.

## Límites

- No se envía contenido si las autorizaciones locales del proyecto o la comprobación de agentes activos lo rechazan.
- Solo se admiten archivos regulares de texto UTF-8 pequeños, rutas seguras y marcadores que se puedan verificar contra los dos commits fijados. Binarios, conflictos de tipo o estructura, datos protegidos, cambios concurrentes o respuestas ambiguas fallan cerrados.
- La fusión no hace push, no ejecuta pruebas y no cambia archivos antes de confirmar el resultado. Si no puede resolver con seguridad, informa el problema y deja el checkout sin una fusión parcial.
- La aprobación de la fusión no autoriza otras operaciones ni cambia permisos de Git, del proveedor o del proyecto.
