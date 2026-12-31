# Consola nativa de OpenCode en el chat de Aether

En el chat principal compatible, OpenCode recibe su herramienta nativa `shell` junto con las herramientas MCP de Aether. Está disponible de forma predeterminada; no hace falta activar la consola con un comando. Aether comprueba la carpeta y el comando exactos. Durante una petición interactiva activa, el pedido del usuario basta para comandos ordinarios y no se muestra otra tarjeta de Aether. La consola no puede eliminar ni controlar terminales; esas acciones se tramitan mediante las herramientas dedicadas de Aether.

La carpeta de inicio no es una caja de aislamiento: el comando aprobado puede operar fuera de ella. OpenCode no recibe permisos persistentes ni acceso a otras herramientas nativas. La configuración temporal sigue aislada: no se cargan plugins ni perfiles del proyecto, y no se desactivan las protecciones del agente.

Aether correlaciona el anuncio, los parámetros de ejecución, la solicitud de permiso y las actualizaciones de `shell` dentro de la misma sesión. El permiso solo vale para una ejecución; los parámetros cambiados, llamadas no anunciadas y reutilizaciones del mismo identificador se rechazan. Cuando el chat no tiene acceso de consola elegible, `shell` permanece bloqueada.
