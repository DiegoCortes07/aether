# Estado de los agentes: latencia del chat

Para **«¿Qué agentes están activos y en qué proyectos?»**, Aether pasó de cinco lecturas y una llamada al modelo a **una llamada al modelo sin lecturas adicionales**. [La IA redacta la respuesta](../assistant.md#consultar-el-estado-con-una-sola-llamada-al-modelo) en ambos casos. En la prueba nueva no se reutilizó ninguna respuesta.

## Comparación con cuotas reales

Medianas de tres turnos por versión y proveedor, el 16 de diciembre de 2026 en Windows. Se midió `Aether::say` hasta tener la respuesta completa, no solo hasta el primer token. La variación compara las medianas sin redondear.

| Configuración | Base `0768136` | Cambio `fd8b403` | Tiempo | Solicitud de Aether, bytes |
|---|---:|---:|---:|---:|
| OpenCode · `opencode-go/deepseek-v4.1-flash` | 12,971 s | 6,320 s | −51,3 % | 69 059 → 924 |
| Codex · `gpt-6.3-astra` (high) | 9,642 s | 6,209 s | −35,6 % | 69 039 → 904 |
| Anthropic API · `claude-haiku-5-5` (medium) | 2,664 s | 2,671 s | +0,3 % | 69 049 → 914 |

**Qué cambió.** Antes, el motor consultó `agent_tree` y cuatro veces `session_read` (índice y tramo final de cada sesión). Ahora envía únicamente las observaciones pertinentes del radar, la pregunta y las instrucciones de síntesis. No pide al modelo que vuelva a investigar. Además, el chat ya no pide al host la lista de terminales cuando la precarga no la necesita.

**Qué respondió la IA.** Las nueve respuestas nuevas identificaron a ambos agentes, sus proyectos, la espera de permiso, el archivo en edición y los dos tiempos. Las nueve de referencia también identificaron proyectos, permiso y archivo, pero no todas nombraron a ambos agentes. Ejemplo de la respuesta de Codex, sin reformular:

> • Gentle Shell (Claude) en Luna esperaba permiso hace 8 segundos.
>
> • Gentle Shell (Codex) en Atlas editaba index.md hace 4 segundos.

**Límite de la evidencia.** Dos respuestas de OpenCode usaron «desde hace» para una observación: su antigüedad no demuestra cuánto lleva el agente en ese estado. Después de medir, se aclaró esa diferencia al modelo y se descartó la vía breve si dos proyectos tienen el mismo nombre visible. En esos casos se conserva el contexto completo. Las cifras con cuota corresponden a `fd8b403`; la corrección posterior se verificó sin red, no con nuevas inferencias reales.

**Bytes no son tokens facturados.** Codex informó 46 463 → 30 897 tokens de entrada y Anthropic 24 343 → 365. OpenCode no los informó. En Anthropic la latencia quedó prácticamente igual: dos de las tres solicitudes de referencia aprovecharon 20 321 tokens en caché y la salida mediana pasó de 369 a 433 tokens. No se controló la caché ni la carga remota. Estas muestras no bastan para predecir tiempos en otra máquina.

## Pregunta que requiere explicación

«Según el último estado observado, ¿qué proyecto requiere mi permiso y por qué? Responde en una frase, sin usar herramientas.» conservó el flujo habitual: una llamada, cero lecturas y una solicitud del mismo tamaño antes y después. Las seis respuestas identificaron Luna y el permiso, aunque no todas respetaron la extensión pedida. Un par por proveedor: OpenCode **5,54 → 7,83 s**, Codex **7,12 → 7,36 s**, Anthropic **3,26 → 1,98 s**. No se observó una mejora general del chat.

## Comprobación repetida sin red

25 pares por pregunta con la corrección de calidad incluida, alternando el orden y reiniciando los datos en cada turno. Milisegundos por turno, percentiles por rango más próximo. El proveedor simulado valida la entrada, la guarda y responde con un texto fijo; los tiempos incluyen ese trabajo, no la red.

| Pregunta | p50 antes → después | p90 antes → después |
|---|---:|---:|
| Agentes activos y proyectos | 18,854 → 4,325 | 27,637 → 5,496 |
| ¿Qué agentes esperan mi permiso? | 17,970 → 4,068 | 25,162 → 5,898 |
| ¿En qué proyectos están trabajando mis agentes? | 18,434 → 3,895 | 21,852 → 4,880 |
| Control con explicación | 15,126 → 15,214 | 17,806 → 18,813 |
| Hola | 14,536 → 14,514 | 18,336 → 17,896 |

Las 75 solicitudes de inventario contenían las observaciones esperadas, sin herramientas. Respecto de `fd8b403`, la única diferencia en esas solicitudes fueron los 100 bytes de la aclaración sobre las observaciones y los datos desconocidos. Los 50 pares de control conservaron el texto simulado y el contenido enviado al modelo, normalizando fechas y el orden de los registros simultáneos.

## Método y datos

- [24 turnos con cuota, por par y orden de ejecución](chat-status-latency.csv). Para recalcular la tabla, filtra `case=status` y toma la mediana de `turn_ms` por `provider` y `commit`. `order` es la posición dentro del par; las celdas vacías indican datos no informados. No se mezclaron los 14 intentos con cuota de los pilotos anteriores con estos resultados.
- En copias aisladas de ambas versiones se usó la misma prueba temporal: memoria nueva, dos sesiones sintéticas de Gentle Shell con trazas separadas, precarga habilitada, respuesta JSON, sin respaldo ni reintentos y una inferencia real por turno. La segunda ronda invirtió el orden de las versiones. No se midieron el pintado de la TUI, el transporte MCP nativo ni sesiones personales.
- Para comprobar el comportamiento **sin cuota** desde `src-tauri`: `cargo test --lib -- aether::tests::status_brief:: first_provider_request_does_not_wait_for_host_discovery`. Estas pruebas comprueban que la respuesta del modelo llega al historial, se excluyen datos ocultos y una observación insuficiente conserva el flujo normal. No repiten las llamadas reales.
