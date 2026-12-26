# Inspector Órbita

En Riel · Órbita y en el diseño [Órbita](aether-designs.md), el inspector ocupa la columna derecha y cambia según la selección actual. En Horizonte y Colonia, que no tienen esa columna, se abre sobre el chat. **F4** recorre **General → Agente → Memoria → General**. El panel refleja observaciones disponibles: la ausencia de un dato significa «no observado», no un resultado vacío ni una inferencia.

## Vistas

| Vista | Qué muestra | Cómo leer los límites |
|---|---|---|
| **General** | Proyecto seleccionado, misión enlazada cuando existe, observación Git completa más reciente y recuentos de sesiones | Sin relación verificable no se inventan rama, estado limpio ni conteos de misión |
| **Agente** | Sesión seleccionada: prompt observado, modelo, esfuerzo, estado, antigüedad, herramientas abiertas, archivos y deltas, detalles, subagentes y commits registrados | Datos de otra sesión no se combinan; lo no observado queda desconocido |
| **Memoria** | Mensajes de la conversación, cortes de contexto observados, operaciones locales de `/compact`, hechos fijados, secuencia de modelos y tareas pendientes | Una sección vacía no demuestra que el proveedor nunca compactó contexto |

La vista depende del elemento que seleccionaste en el radar y de los eventos que la sesión haya emitido. Si no hay observación de Git o una relación única entre terminal y misión, Órbita no puede completar esos datos. No lee archivos ni pregunta a un proveedor al dibujar el panel.

## Preguntas y permisos

Si una tarjeta indica que el agente espera una respuesta, **Ver pregunta** abre el único pendiente asociado a esa terminal cuando la coincidencia es inequívoca. El clic solo inspecciona la pregunta; no la responde ni autoriza una acción. Si expiró, se descartó o no hay una coincidencia única, abre **Bandeja** con **!** para revisar lo que queda disponible.

En un terminal pequeño, Órbita puede compartir el espacio del chat. Usa [distribuciones de columnas](aether-columns.md) para ajustar la vista, o consulta [lectura de la conversación](chat-reading.md) para los controles del chat.

## Código fuente

- [Paneles de Riel](../src-tauri/src/tui/universe/orbit.rs)
- [Inspector y datos de sesión](../src-tauri/src/tui/detail.rs)
- [Distribución y atajos](aether-columns.md)

[Índice de documentación](README.md)
