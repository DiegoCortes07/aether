# Consola nativa de Claude Code en el chat

Al identificar un proyecto autorizado, Aether añade automáticamente las herramientas nativas de Claude a las de Aether, sin abrir otra terminal. Cuando no hay un proyecto claro, Claude aún dispone de las herramientas del chat para encontrarlo.

## Qué se habilita

- El directorio de trabajo es exactamente la carpeta identificada para ese turno; no se adjuntan carpetas adicionales.
- Claude recibe `Bash` y `Read` en modo de permisos manual. `--permission-prompt-tool stdio` enruta las solicitudes al control de permisos por stdin/stdout; un ajuste temporal de `--settings` declara `Bash` y `Read` como herramientas que pueden preguntar. No se escribe ese ajuste en el perfil del usuario.
- El protocolo del CLI declara primero el `tool_use` y luego envía `can_use_tool`. Aether comprueba que coincidan el identificador, la herramienta y los argumentos. Las consultas rutinarias reconocidas no necesitan otra confirmación. Si la operación requiere autorización, se muestra en el mismo chat. Después exige el resultado de la llamada autorizada antes de aceptar el resultado final del proveedor.
- Las herramientas MCP de Aether siguen cargadas con su configuración estricta. La consola no sustituye, omite ni amplía las comprobaciones de esas herramientas.
- Una solicitud desconocida, mal formada, repetida, cancelada o fuera de la carpeta autorizada se rechaza. Las rutas se canonicalizan y comparan de forma sensible a mayúsculas en Unix y no sensible a mayúsculas en Windows. El adaptador no reintenta ni convierte una respuesta posterior del CLI en una ejecución autorizada.
- Cada turno con consola empieza una sesión de proveedor nueva: no reanuda ni guarda una sesión de Claude, incluso si el chat tiene un id de reanudación anterior.

## Límites

La autorización de consola no es un sandbox ni cambia los permisos del usuario del sistema operativo. La confirmación se aplica a la operación que Claude presenta; el proveedor conserva sus controles normales. El permiso de una ejecución no se reutiliza y Esc cancela el turno. Una revisión, una llamada nativa sin consola y una sesión no autorizada no heredan ese acceso.
