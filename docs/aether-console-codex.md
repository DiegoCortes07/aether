# Consola nativa de Codex en el chat de Aether

Al identificar el proyecto del chat, Aether ofrece automáticamente la terminal de consulta de Codex y sus propias herramientas MCP. No hay que activar un modo. Si no hay un proyecto claro, Aether conserva sus herramientas y puede localizar la carpeta o pedir una aclaración.

## Qué puede hacer

- Ejecutar comandos de consulta en la carpeta del proyecto, usando el sandbox `read-only` de Codex.
- Combinar esa capacidad natural con las herramientas de Aether en el mismo turno.
- Reanudar el objetivo en el chat y recibir la salida del comando para continuar el diagnóstico.

## Qué no concede

- No habilita escrituras mediante la consola nativa ni cambia el sandbox a `workspace-write`.
- Cada comando se inicia en la carpeta del proyecto; Aether rechaza eventos cuyo `cwd` informado no coincide exactamente con ella.
- No autoriza ejecutar comandos en carpetas, VM o destinos remotos no solicitados.
- No reutiliza un hilo persistido de Codex en un turno con terminal; ese turno usa una ejecución efímera.

Durante una petición interactiva activa, el pedido del usuario basta para comandos ordinarios de la consola; Aether no añade otra confirmación. La consola no puede eliminar ni controlar terminales: esas acciones se tramitan mediante las herramientas dedicadas de Aether, que conservan sus protecciones. Un rechazo de la consola nativa no se reintenta con más permisos; su motivo llega al modelo con el siguiente resultado de una herramienta de Aether. Mientras un comando aprobado sigue abierto, el reloj de inactividad espera, 10 minutos como máximo.

Las llamadas MCP de Aether siguen disponibles en el mismo chat y mantienen sus propias protecciones. Para modificar archivos se usan `edit_file` y `write_file`. Para una acción general está `run_operation`. No se rebaja el aislamiento de la CLI ni se cambian tus preferencias de Codex.
