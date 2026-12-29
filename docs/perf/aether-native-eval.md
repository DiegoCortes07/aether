# Evaluar respuestas, herramientas y rendimiento

Elige el experimento según la pregunta. Para revisar un informe que ya tienes **no necesitas volver a llamar a un modelo**. Las mediciones dependen de la plataforma, el estado de caché, la cuenta, el modelo y el contenido. Por eso esta página documenta los procedimientos, no clasificaciones de proveedores ni promesas de velocidad.

## Qué ejecuta cada herramienta

| Quiero comparar… | Entrada | Efectos |
|---|---|---|
| Dos respuestas ya guardadas | [`aether-compare.mjs`](../../scripts/aether-compare.mjs) y [guía del formato](../aether-compare.md) | Lee JSON/JSONL local y calcula diferencias; no consulta modelos. |
| Abrir una conversación frente a reutilizarla | [`universal-conversation-bench.mjs`](../../scripts/universal-conversation-bench.mjs) | Usa un proceso Node que simula el protocolo. El RSS informado corresponde al proceso padre; no es una medición de Codex real. |
| Comportamiento y espera del coordinador | [`coordinator-bench.mjs`](../../scripts/coordinator-bench.mjs) | Requiere la ruta al binario `aether-worktrees`. Inicia procesos locales y usa estado temporal. No cambies el perfil global para repetir la medición. |
| Datos de perfiles de Gentle Shell | [`profile-benchmarks.cjs`](../../scripts/profile-benchmarks.cjs) | Lee perfiles y tareas locales y escribe resultados. Examina las rutas y el contenido privado antes de ejecutarlo. |
| AETHER y Codex directo sobre un mismo seguimiento | [Protocolo de preguntas de seguimiento](grounded-followups.md) | Llama a una cuenta real mediante un test optativo; puede compilar y gastar cuota. |
| Herramientas nativas frente a llamadas estructuradas | [`eval_live.rs`](../../src-tauri/src/aether/eval_live.rs) | Prueba ignorada por defecto con herramientas y proveedores reales. Necesita autorización y presupuesto propios. |
| Cómo encuentra cada modelo un dato que no aparece en la pregunta | [Descubrimiento de fuentes](aether-source-discovery.md) | Casos sintéticos de historial, originales, acuerdos guardados y memoria de proyecto. Los controles sin proveedor no comparan modelos reales. |

Estas pruebas no deciden si integrar una misión A/B: para eso consulta [comparación de misiones](../aether-comparison.md).

## Medición sin proveedor

Para comparar la apertura en frío con la reutilización de un proceso simulado, desde la raíz:

```sh
node scripts/universal-conversation-bench.mjs
```

Lee por separado `cold` y `reused`, el tamaño de muestra y sus percentiles. El [respondedor local](../../src-tauri/src/aether/pilots/codex.cjs) no acredita disponibilidad, precisión, límites de servicio, coste ni ahorro en una cuenta externa.

Hay mediciones específicas en el código de prueba. Antes de ejecutarlas verifica las condiciones de plataforma y el efecto del caso: **Cargo puede compilar incluso con `--offline`** y algunas mediciones crean terminales o repositorios temporales.

| Pregunta | Dónde está el caso |
|---|---|
| ¿Cuánto cuesta adjuntar o cambiar una terminal con actividad? | [`hosted_latency::measure`](../../src-tauri/src/tui/perf/hosted_latency.rs) |
| ¿Qué ocurre en la ruta de despacho o integración desde el chat? | [Latencia de misiones](../../src-tauri/src/tui/perf/mission_latency.rs) |
| ¿Cómo escala una actualización de texto en curso? | [`streamed_piece`](../../src-tauri/src/tui/perf.rs) |
| ¿Qué resultados caben en el presupuesto de contexto? | [`fit_many_tool_results`](../../src-tauri/src/aether/context_tests.rs) |
| ¿Cuánto cambia el trabajo al reanudar exactamente el mismo hilo? | [Medición de continuidad de Codex](../../src-tauri/src/assistant_codex_native/tests/metering.rs) |

Para comparar versiones usa la misma entrada, directorio de trabajo, perfil y número de repeticiones. Distingue el tiempo de construir el binario del tiempo de interacción. Registra mediana, cola de latencia, cancelaciones, fallos y datos que falten.

## Evaluación con cuenta real

**Solo con el consentimiento del titular**, en una carpeta de prueba que se pueda mostrar al proveedor. No lo uses como verificación rápida. El caso `eval_live_answers_a_battery_with_one_claude_model` está marcado como ignorado. Puede consultar archivos y sesiones, iniciar agentes según sus opciones y generar respuestas y trazas sensibles. No actives indiscriminadamente todos los casos ignorados.

### Entradas disponibles

| Archivo | Contenido | Uso |
|---|---|---|
| [`aether-live-battery.json`](aether-live-battery.json) | 6 preguntas con identificador, tipo, objetivo y comprobación | Casos acotados para el asistente |
| [`aether-native-battery.json`](aether-native-battery.json) | 15 preguntas con criterios de comprobación | Comparación de ruta nativa y respuesta estructurada |
| [`aether-mcp-spike-battery.json`](aether-mcp-spike-battery.json) | 8 objetos con `question` | Entrada sencilla de preguntas; no contiene la rúbrica del modo nativo |

Lee las preguntas antes de autorizar. Algunos casos presuponen sesiones, proyectos o evidencia que no estarán disponibles en otro equipo. No confundas una negativa razonable por falta de datos con una prueba fallida de compilación.

### Parámetros del caso

- `AETHER_EVAL_BATTERY` y `AETHER_EVAL_OUT` son obligatorios: archivo de preguntas y destino del JSONL. Usa rutas absolutas y un directorio privado fuera de la copia. La traza puede contener información que no deba publicarse.
- `AETHER_EVAL_CWD` delimita la raíz de trabajo. Si no se especifica, puede usarse el repositorio. `AETHER_EVAL_ONLY` selecciona preguntas desde 1, por ejemplo `1-3` o `2,5`.
- `AETHER_EVAL_ENGINE`, `AETHER_EVAL_MODEL` y `AETHER_EVAL_EFFORT` seleccionan la ruta; registra qué modelo respondió realmente. No interpretes un resultado de reserva como éxito del motor solicitado.
- `AETHER_EVAL_NATIVE=1` compara ambos transportes. La lista `NATIVE_EVAL_ENGINES` del **evaluador** comprende `claude`, `openai`, `agy`, `anthropic-api` y `deepseek`. No equivale al [catálogo completo del chat](../aether-providers.md).
- `AETHER_EVAL_NATIVE_RUNS` indica repeticiones por lado (dos por defecto); `AETHER_EVAL_NATIVE_SEED` fija la semilla. `AETHER_EVAL_MAX_INPUT_TOKENS` controla el presupuesto de entrada medido por ese ensayo, no el gasto total de la cuenta.

Después de configurar y autorizar el caso, su filtro específico desde `src-tauri/` es:

```sh
cargo test --lib eval_live_answers_a_battery_with_one_claude_model -- --ignored --nocapture --test-threads=1
```

No compartas archivos en bruto. Al interpretar los resultados, identifica la ruta que se ejecutó, datos disponibles y herramientas llamadas; contrasta las respuestas con los criterios sin saber qué lado las generó. Si faltan métricas, anota «sin datos». Un recuento alto de palabras o una latencia baja no equivale a una respuesta correcta.

[Desarrollo](../development.md) · [Verificación focalizada](../focused-verification.md) · [Índice](../README.md)
