# Síntesis incremental con IA

La [compactación local](chat-compaction.md) funciona sin este ajuste. Activa la síntesis solo si quieres dedicar parte de la cuota del motor a resumir tramos antiguos de chats largos. Está **desactivada por defecto**.

| Comando | Efecto |
|---|---|
| `/synthesis` | Consulta el estado sin pedir un resumen. |
| `/synthesis on` | Permite generar una nueva síntesis cuando haga falta. No la fuerza en ese momento. |
| `/synthesis off` | Desactiva nuevas síntesis. No equivale a borrar la conversación. |
| `/compact` | Operación manual distinta: encarga un resumen para empezar otro chat. |

## Cuándo hay una llamada adicional

Durante la compactación de un chat guardado se puede invocar **una vez por turno** a `deepseek`, `anthropic-api` u `openai-api`, si el motor activo y su proveedor de texto lo permiten. No se delega la síntesis en una CLI que pueda ejecutar herramientas. La presión se calcula sobre el presupuesto de contexto disponible, no sobre tu cuota mensual.

| Ocupación estimada | Material nuevo necesario |
|---|---|
| Menos del 70 % | No se inicia otra síntesis. |
| Desde el 70 % hasta menos del 85 % | Al menos 16 filas **y** 12 000 bytes nuevos. |
| Desde el 85 % hasta menos del 95 % | Al menos 8 filas **y** 6000 bytes nuevos. |
| Desde el 95 % o sin presupuesto | No se inicia otra inferencia. Se prioriza la pregunta actual. |

Los umbrales no garantizan una llamada: además deben caber las fuentes y existir un tramo pendiente. La preparación considera como máximo 400 filas, limita la petición a la mitad de la entrada disponible del proveedor o 48 KiB, lo que sea menor, y acota la espera a 60 segundos como máximo.

## Cómo comprobar el resultado

Las notas deben citar las filas de origen con marcas como `[t12]`. AETHER valida referencias y tamaño, filtra datos sensibles y comprueba que las filas no hayan cambiado mientras esperaba. No se aceptan concesiones de permiso como parte de una síntesis. La validación de una referencia no demuestra que toda conclusión sea correcta: consulta [la evidencia original](verifiable-memory.md).

Si la petición falla, se cancela o se descarta, siguen disponibles los extractos locales y la última síntesis válida aplicable. Un intervalo descartado no se reintenta en cada turno. No hace falta repetir la petición del usuario para mantener la conversación.

Código: [niveles de presión](../src-tauri/src/aether/context/pressure.rs), [generación y validación](../src-tauri/src/aether/context/synthesis.rs) y [uso del resumen](../src-tauri/src/aether/context/compaction.rs).
