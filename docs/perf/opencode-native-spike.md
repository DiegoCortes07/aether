# Spike: OpenCode (`opencode acp`) como motor nativo por MCP

- **Fecha:** 2026-12-15
- **Versión medida:** OpenCode 2.5.1, Windows 11
- **Método:** CLI real contra un modelo y unos servidores MCP falsos en local (sin cuota), con una configuración global hostil en las pruebas de aislamiento
- **Veredicto:** **viable**, con un proceso `opencode acp` por turno y una carpeta de configuración privada

## Por qué `acp` y no `run`

| | `opencode run` | `opencode acp` |
| --- | --- | --- |
| Espera al servidor MCP | 2 s; después responde sin herramientas y sin avisar | Espera a que conecte antes de abrir la sesión (medido con un servidor de 4 s) |
| Relay del turno | En un archivo de configuración | En `session/new` o `session/load`, por stdin |
| Modelo y agente | Argumentos | `session/set_config_option`, con confirmación |

## Aislamiento

| Prueba | Resultado |
| --- | --- |
| Herramientas que ve el modelo | Solo `aether_*` |
| Configuración global hostil (MCP, plugin, instrucciones) | No se carga con `OPENCODE_CONFIG_DIR`; en el control sin aislar, el plugin sí se ejecutó |
| `opencode.json` y `AGENTS.md` hostiles en la carpeta de trabajo | No se cargan con `OPENCODE_CONFIG_PROJECT_DISABLE=1` |
| El modelo inventa `shell`, `write` o `aether_nope` | No se ejecuta («No tool named…») |
| Configuración de una organización (`.well-known/opencode`) | Sigue cargando: `plugin.use` denegado evita sus plugins y su servidor MCP no arranca, pero sus instrucciones llegan al modelo |
| Regla `ask` | Llega como `session/request_permission`; el turno no usa ninguna y la rechaza |

## Lo que OpenCode hace y el ejecutor compensa

| Comportamiento de OpenCode | Qué hace AETHER |
| --- | --- |
| Si el servidor MCP cae o no responde (unos 30 s), abre la sesión con 0 herramientas | No envía la pregunta hasta que el puente sirvió `tools/list` |
| Un modelo desconocido en la configuración se sustituye por otro sin avisar | Fija el modelo en la sesión y exige que vuelva confirmado |
| Una sesión cargada conserva su modo anterior | Fija el modo `radar-native` en cada turno |
| Corta los resultados en unos 30 000 caracteres y guarda una copia en su carpeta | Sube `tool_output`: AETHER ya limita cada resultado |
| Pide un título a un segundo modelo en cada sesión nueva | Desactiva ese agente |
| Con `retry-after: 3600` espera en silencio | Lee `_meta["opencode/retry"]` y termina si el reintento cae fuera del turno |
| Compacta al desbordar la ventana; si falla, devuelve el rechazo del proveedor | Lo clasifica como `context_overflow` y reconstruye una vez con historial reducido |

## Sesiones

- `session/load` de una sesión existente repite su historial como `session/update`. Ese replay es la prueba de memoria: solo entonces se envía el mensaje corto.
- Un id desconocido devuelve `-32602` y el turno abre una sesión nueva con el historial completo.
- `session/cancel` y `session/delete` funcionan a mitad de una herramienta.

## Límites

- `OPENCODE_CONFIG_DIR` también deja fuera los proveedores que el usuario definió: el ejecutor los copia a `opencode.jsonc` (OpenCode no lee `config.json` de esa carpeta como configuración). Un proveedor que dependa de un plugin no está disponible.
- OpenCode añade a las instrucciones su bloque de entorno: modelo, carpeta, plataforma y fecha.
- Las sesiones de chat quedan en la base local de OpenCode, como las de Claude Code y Codex en las suyas.
- El motor no envía imágenes a OpenCode (`vision: false`).
