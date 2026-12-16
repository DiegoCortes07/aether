# Ramas de conversaciones guardadas

Las conversaciones guardadas se pueden ramificar sin modificar la fuente. **`/fork`** copia el prefijo hasta un mensaje; **`/clone`** copia la conversación completa. Cada operación abre un chat con una identidad nueva, reutilizando la ruta que usa `/resume`.

## Crear y volver

1. Ejecuta `/fork` para mostrar los mensajes guardados con números.
2. Ejecuta `/fork <n>` para crear una rama hasta ese mensaje; el número es uno-based y cuenta mensajes del historial, no intercambios ni líneas visibles.
3. Usa `/tree` para ver conversaciones relacionadas, o `/tree <id>` para inspeccionar una familia.
4. Ejecuta `/resume <id>` para volver a una conversación guardada.
5. Para duplicar todo el chat actual, ejecuta `/clone`.

Las filas indentadas de `/tree` identifican la conversación de origen y el mensaje en que comenzó la rama. Para los detalles de comandos, consulta [referencia de comandos](aether-tui-commands.md#conversaciones-y-contenido).

## Límites

- Los mensajes anteriores a las filas visibles del chat siguen incluidos en la numeración de `/fork`.
- Una conversación con contenido privado solo en memoria no se puede copiar mediante estas operaciones.
- Las ramas son opcionales: el historial y el guardado del chat no dependen de crear una rama.
- `/undo` elimina el último mensaje y respuesta de la conversación guardada; no deshace acciones externas que ya se ejecutaron.

## Código fuente

- [Comandos de rama y clonación](../src-tauri/src/tui/commands.rs)
- [Persistencia de conversaciones](../src-tauri/src/persistence/chat_sessions.rs)

[Índice de documentación](README.md)
