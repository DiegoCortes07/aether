# CLI nativa con herramientas de Aether

El chat normal ya ofrece la terminal del proveedor y las herramientas de Aether cuando hay un proyecto identificado. No hay que ejecutar ningún comando para activarlas.

`aether-tui --cli` es una alternativa para quien prefiera la interfaz original del proveedor. Le añade el servidor MCP local **de solo lectura** de Aether. No inicia un chat de Aether, no comparte su contexto ni concede permisos de ese chat. La CLI conserva sus propias capacidades de escritura y ejecución según sus permisos.

## Uso

```text
aether-tui --cli <claude|codex|agy|opencode> --root <carpeta-local-absoluta-existente>
```

La carpeta se valida con las mismas reglas locales de Aether. El proceso interactivo arranca allí y el servidor MCP recibe esa misma raíz. Aether no crea la carpeta.

## Integración por CLI

| CLI | Integración temporal |
| --- | --- |
| Claude Code | Archivo MCP privado pasado con `--mcp-config`. |
| Codex | Entradas `mcp_servers.aether` añadidas con `-c`; las rutas se validan antes de crear valores TOML. |
| AGY | `--gemini-dir` temporal con el MCP de Aether y los datos de autenticación existentes copiados por el ayudante de AGY. |
| OpenCode | `OPENCODE_CONFIG_CONTENT` con el servidor MCP local. Si ya existe esa variable, el lanzamiento se rechaza en vez de reemplazarla. |

La configuración privada se mantiene viva mientras la CLI está abierta y se retira al terminar. No se modifican los perfiles ni archivos de configuración del proveedor. Los argumentos existentes de la CLI se conservan. Si hay una opción explícita incompatible para MCP, Aether se niega a continuar en vez de ocultarla.

## Permisos y límites

- Cada proveedor conserva sus permisos, herramientas nativas y políticas habituales; Aether no agrega opciones para omitir aprobaciones ni cambia valores de aprobación.
- El único servidor añadido es el MCP local de Aether, configurado con el ejecutable actual y la raíz solicitada.
- No se lleva al proceso contexto confiable del chat, historial ni autorizaciones de consola. El proveedor opera como una CLI normal.
- Si falta la CLI, la raíz no es válida o no se puede preparar la configuración privada, no se inicia un proceso alternativo.

Este modo no es un sandbox y no limita el acceso del proveedor más allá de sus propias políticas. La raíz de Aether determina el alcance de las herramientas MCP, no todos los archivos a los que el proceso del proveedor podría acceder con los permisos del usuario.
