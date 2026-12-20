# Elegir modelo para Computer Use

1. Escribe `/computer models` para ver la selección efectiva del encabezado y las rutas compatibles. Consultar la lista no cambia nada ni comprueba el acceso de tu cuenta.
2. Usa, por ejemplo, `/computer model opus` cuando no haya turnos ni preguntas pendientes y estés fuera del modo plan. **Guarda el proveedor y el modelo predeterminados del chat para futuras sesiones**, no solo para Computer Use. Sustituye la elección temporal de ese proveedor en el chat actual.
3. Comprueba la selección con `/computer models`. El cambio revoca el acceso anterior. Para volver a autorizar una ventana, sigue la [guía de Computer Use](aether-computer-use.md). `/computer off` detiene el acceso, pero no restaura el modelo anterior.

![Lista de modelos en una terminal de prueba, con el modelo actual y el efecto de cambiarlo](computer-use-modelos.png)

## Qué puede recibir cada ruta

AX es el árbol de accesibilidad de la ventana. Las capturas requieren permiso explícito (`images`), incluso en las rutas compatibles. Ninguna selección concede permisos ni configura claves.

| Clave | Ruta directa de Aether | Entrada compatible | Referencia del proveedor |
|---|---|---|---|
| `flash` | `deepseek` / `deepseek-flash` | AX y capturas | [DeepSeek](https://api-docs.deepseek.com/guides/computer_use/): V4.1-Flash-1214 o posterior, no V4-Pro |
| `opus` | `anthropic-api` / `claude-opus-5-5` | AX y capturas | [Anthropic](https://platform.claude.com/docs/en/agents-and-tools/tool-use/computer-use-tool) |
| `astra` | `openai-api` / `gpt-6.3-astra` | Solo AX | [OpenAI](https://developers.openai.com/api/docs/models/gpt-6.3-astra): llamadas a funciones |

Estas referencias no garantizan disponibilidad, versión desplegada ni rendimiento. Aether usa sus herramientas nativas y sus propios controles, no un nuevo protocolo del proveedor.

## Actualizar la lista

Desde `src-tauri/`:

1. Verifica la documentación del proveedor, `native` en `src/assistant/registry.rs` y el identificador exacto en `src/assistant/models.rs`. Si amplías un catálogo, conserva los valores predeterminados y actualiza la lista esperada en `src/assistant/registry/tests.rs`. Comprueba el orden con `cargo test --lib assistant::registry`.
2. Para `openai-api` y `anthropic-api`, comprueba también la tarifa en `src/assistant/pricing.rs`: entrada, caché, salida y umbral de contexto largo. Ejecuta `cargo test --lib assistant::pricing`.
3. Añade una clave única a `ROUTES` en `src/tui/chat/panel/computer_models.rs`. La lista usa `seeded_screenshot` en `src/aether/mcp_rpc.rs`: aplica la misma regla de transporte que `supports_screenshot`, pero solo consulta los modelos incluidos en Aether. No deduzcas la compatibilidad de la capacidad general de visión.
4. Actualiza esta tabla y los casos `computer_model` de `src/tui/chat/panel/tests.rs`. Ejecuta `cargo test --lib computer_model` para comprobar que la lista se lee sin consultar a los proveedores, que el cambio revoca el permiso y que los rechazos conservan la configuración.
