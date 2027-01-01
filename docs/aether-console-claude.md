# Consola nativa de Claude Code en el chat

Al identificar un proyecto autorizado, Aether añade automáticamente las herramientas nativas de Claude a las de Aether, sin abrir otra terminal. Cuando no hay un proyecto claro, Claude aún dispone de las herramientas del chat para encontrarlo.

## Qué se habilita

- El directorio de trabajo es exactamente la carpeta identificada para ese turno; no se adjuntan carpetas adicionales.
- Claude recibe `Bash` y `Read` en modo de permisos manual. `--permission-prompt-tool stdio` enruta las solicitudes al control de permisos por stdin/stdout; un ajuste temporal de `--settings` declara `Bash` y `Read` como herramientas que pueden preguntar. No se escribe ese ajuste en el perfil del usuario.
- El protocolo del CLI declara primero el `tool_use` y luego envía `can_use_tool`. Aether comprueba que coincidan el identificador, la herramienta y los argumentos. Durante una petición interactiva activa, el pedido del usuario basta para comandos ordinarios: Aether no añade otra tarjeta de permiso. La consola no puede eliminar ni controlar terminales; esas acciones siguen en las herramientas dedicadas de Aether. Después exige el resultado de la llamada aceptada antes de aceptar el resultado final del proveedor.
- Las herramientas MCP de Aether siguen cargadas con su configuración estricta. La consola no sustituye, omite ni amplía las comprobaciones de esas herramientas.
- Un comando bien formado que Aether no permite (otra carpeta, segundo plano, control de terminales, una compilación con otro destino) recibe una negativa con su motivo y el turno sigue: Claude puede corregirlo o continuar por otro lado. Una solicitud desconocida, mal formada, repetida o sin consola concedida termina el turno, igual que una negativa en el resultado final que Aether no dio.
- Mientras un comando aprobado sigue abierto, el reloj de inactividad de 90 segundos espera, 10 minutos como máximo por comando.
- Las rutas se canonicalizan y comparan de forma sensible a mayúsculas en Unix y no sensible a mayúsculas en Windows. El adaptador no reintenta ni convierte una respuesta posterior del CLI en una ejecución autorizada.
- Cada turno con consola empieza una sesión de proveedor nueva: no reanuda ni guarda una sesión de Claude, incluso si el chat tiene un id de reanudación anterior.

## Límites

La consola no es un sandbox ni cambia los permisos del usuario del sistema operativo. El proveedor conserva sus controles normales. Esc cancela el turno. Una revisión, una llamada nativa sin consola y una sesión no autorizada no heredan ese acceso.
