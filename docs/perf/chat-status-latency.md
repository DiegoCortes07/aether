# Estado de los agentes: latencia del chat

La comparación exige que [el modelo redacte la respuesta](../assistant.md#consultar-el-estado-con-una-sola-llamada-al-modelo) en ambas versiones. No cuenta como mejora el tiempo de producir una lista local sin IA.

## Referencia con cuotas reales

«¿Qué agentes están activos y en qué proyectos?» se probó en Windows el 16 de diciembre de 2026. Se midió el turno completo de `Aether::say`, sin el pintado de la TUI. Dos sesiones sintéticas de Gentle Shell: Codex editaba `index.md` en Atlas y Claude esperaba permiso en Luna.

En la base `0768136`, el motor leyó `agent_tree` y cuatro veces `session_read` (índice y tramo final de cada sesión), antes de una llamada al modelo.

| Configuración | Tiempo de referencia | Tokens de entrada reportados |
|---|---:|---:|
| OpenCode · `opencode-go/deepseek-v4.1-flash` | 9,549 s | No informado |
| Codex · `gpt-6.3-astra` (high) | 8,576 s | 46 463 |
| Anthropic API · `claude-haiku-5-5` (medium) | 2,883 s | 24 343 |

## Comprobación sin cuota

Desde `src-tauri`: `cargo test --lib -- aether::tests::status_brief:: first_provider_request_does_not_wait_for_host_discovery`. Las pruebas usan un proveedor simulado para verificar que el texto del modelo llega al historial, que la petición contiene los datos pertinentes sin herramientas y que la falta de evidencia mantiene el flujo normal. No reproducen los tiempos de red.
