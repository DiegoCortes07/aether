# Configurar servidores MCP

AETHER puede usar herramientas de servidores [MCP](https://modelcontextprotocol.io) que **tú** configuras. Un servidor es un programa externo: sus herramientas entran como `mcp:<servidor>:<herramienta>` y todo lo que dice se trata como dato no fiable. Solo se soporta el transporte **stdio** (el servidor es un subproceso); no hay transporte HTTP todavía.

## Configuración: `<data_root>/mcp-servers.json`

Escribe `/mcp` para localizar el archivo en el [directorio de datos](installation.md). El ejemplo siguiente es para Windows. Sustituye las rutas por una carpeta acotada, revisa el paquete y activa el servidor solo cuando confíes en el ejecutable. `npx.cmd -y` puede descargar y ejecutar un paquete si no está disponible localmente.

El archivo lo editas **tú**. Ninguna herramienta del modelo puede crearlo ni modificarlo; el único comando que escribe en él es el que tecleas tú, `/mcp enable|disable`, y solo cambia `enabled`. `/mcp add` **no está implementado**: edita el archivo a mano.

```json
{
  "servers": {
    "filesystem": {
      "enabled": false,
      "description": "archivos de la carpeta de notas",
      "transport": "stdio",
      "command": "npx.cmd",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "C:/proyectos/notas"],
      "cwd": "C:/proyectos/notas",
      "env": { "LOG_LEVEL": "warn" },
      "inherit_env": ["USERPROFILE", "APPDATA"],
      "read_only_allowlist": ["read_file", "list_directory"],
      "timeout_secs": 30
    }
  }
}
```

| Campo | Significado |
|---|---|
| nombre del servidor | `[a-z0-9_-]{1,32}` |
| `enabled` | por defecto `false`: un servidor está apagado hasta que lo enciendas |
| `description` | para qué sirve, hasta 200 caracteres; es lo único del servidor que va en el contexto de cada turno |
| `transport` | solo `stdio` |
| `command`, `args`, `cwd` | cómo se lanza |
| `env` | variables con valor que **tú** le das |
| `inherit_env` | nombres de variables del equipo que el servidor puede heredar |
| `read_only_allowlist` | herramientas que tú avalas como de solo lectura (nombre exacto) |
| `timeout_secs` | 1 a 300; por defecto 30 |

Para probar el ejemplo una vez adaptado, escribe `/mcp enable filesystem` y luego `/mcp restart filesystem`. Revisa las herramientas detectadas. Si no quieres que siga disponible, escribe `/mcp disable filesystem`. Habilitar el servidor no comprueba que su programa sea seguro.

El análisis es estricto: un campo desconocido, un valor fuera de límites o un JSON roto es un **error visible** (`/mcp` lo muestra) y mientras dure ningún servidor puede iniciarse ni llamarse. Un archivo que no existe significa «sin servidores». El archivo admite hasta 256 KiB y 32 servidores.

El archivo se vuelve a leer antes de cada `mcp_list`, `mcp_describe_tool` y `mcp_call`: un cambio aplica en la siguiente llamada, sin reiniciar. Un servidor que deshabilitas o quitas se detiene; si quitas una herramienta de `read_only_allowlist`, vuelve a pedir confirmación; si el archivo queda inválido, todo se rechaza con el error y los servidores en marcha se detienen.

## Entorno del servidor

El servidor arranca con el entorno **vacío** más: (1) lo mínimo para ejecutar un programa (Windows: `PATH`, `PATHEXT`, `SYSTEMROOT`, `SYSTEMDRIVE`, `WINDIR`, `COMSPEC`, `TEMP`, `TMP`; Unix: `PATH`, `HOME`, `LANG`, `TMPDIR`), (2) las variables del equipo que listes en `inherit_env` y (3) los valores de `env` (que ganan). Las claves de Aether (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, ...) nunca llegan a un servidor salvo que las nombres tú en `inherit_env`.

## Qué puede ejecutar el modelo

- `mcp_list` y `mcp_describe_tool` son de solo lectura. Listan nombres y descripciones cortas; el esquema completo de una herramienta se carga bajo demanda con `mcp_describe_tool` antes de llamarla. Listar las herramientas de un servidor habilitado lo inicia; un servidor deshabilitado o no configurado nunca se inicia. No confundas esta operación del modelo con el comando `/mcp` de la TUI, que solo muestra el estado.
- `mcp_call` es una **mutación**: pide tu confirmación cada vez (tarjeta «Para esto necesito tu OK»), salvo que la herramienta esté en `read_only_allowlist` de ese servidor. Con una entrada `echo`, la coincidencia es por **nombre exacto** (`ECHO`, `ech`, `fake:echo` o `mcp:fake:echo` no coinciden). El `readOnlyHint` que un servidor dice de sí mismo se **ignora** para esto.
- La tarjeta muestra los argumentos tal como se envían (sin redactar: una llamada cuyos argumentos parecen secretos o tokens largos se rechaza con un aviso, porque el enmascaramiento podría hacer que dos llamadas distintas mostraran la misma tarjeta), sin recortar ni colapsar espacios, conservando cada espacio aunque la línea se parta; los caracteres invisibles o de control se escriben como `\u{XXXX}`. Si los argumentos no caben en la tarjeta (2000 caracteres), la llamada se rechaza en vez de mostrarse cortada; si superan 16 KiB se rechazan siempre.
- Una llamada que `policy::danger` clasifica como peligrosa pide escribir exactamente `AUTORIZO PELIGRO`; una prohibida se rechaza. Por voz nunca se acepta un «sí» para una llamada MCP: solo con el teclado.
- **Modo Plan** (`/plan`, Shift+Tab): el catálogo nativo omite `mcp_call`. Si una solicitud llega al despachador MCP, solo puede pasar una herramienta de `read_only_allowlist` de un servidor habilitado y sin indicios de peligro; todo lo demás se rechaza. Activar el modo plan retira la tarjeta MCP que estuviera abierta.

## Resultados no fiables, límites y auditoría

- Todo lo que viene de un servidor (nombres, descripciones, esquemas, resultados) se sanea, se redacta, se acota y se entrega como dato no fiable (`"untrusted": true`) dentro del bloque `<tool_results>`, que un resultado no puede cerrar. Los caracteres invisibles, bidi y de etiqueta se descartan; el contenido que no es texto (imágenes, etc.) se nombra y se omite.
- Las respuestas se truncan al presupuesto de contexto del turno.
- Límites del cliente: líneas de hasta 1 MiB, hasta 20 páginas y 500 herramientas por servidor, `timeout_secs` por petición, arranque acotado.
- Cada llamada escribe una fila `mcp_call` en `action_audit_log` **antes** de ejecutarse (servidor, herramienta, huella y tamaño de los argumentos; nunca los argumentos) y la cierra como `ok`, `auto_ok` (de la allowlist) o `failed`.
- Cada `/mcp enable|disable` escribe una fila `mcp_config` con el valor anterior y el nuevo.
- El subproceso vive contenido (Job de Windows / grupo de procesos en Unix): al cerrar `aether-tui`, o al soltar el motor, todos los procesos MCP terminan.

## Comandos de la TUI

| Comando | Efecto |
|---|---|
| `/mcp` | Lista los servidores: habilitado o deshabilitado, vivo / caído / sin iniciar, número y nombres de sus herramientas, la ruta del archivo y su error si es inválido. No inicia nada. |
| `/mcp enable <nombre>` / `/mcp disable <nombre>` | Guarda `enabled` en el archivo (escritura atómica; se niega si el archivo es inválido o no tiene ese servidor). Deshabilitar detiene el servidor. |
| `/mcp restart <nombre>` | Detiene e inicia un servidor habilitado y dice las herramientas que encontró o el error. |

## Windows

- Usa `npx.cmd`, no `npx`: el servidor se lanza sin intérprete de comandos.
- Los servidores basados en npm suelen necesitar `USERPROFILE` y `APPDATA`: añádelos a `inherit_env`.

Consulta el [catálogo de herramientas nativas](aether-native-tools.md) para distinguir estas llamadas de las herramientas internas de AETHER.
