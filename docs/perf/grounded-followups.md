# Comparar preguntas de seguimiento con Codex directo

Esta medición optativa compara cinco preguntas independientes sobre una **misión sintética** seleccionada: actividad, motivo de una decisión, valoración del enfoque, alternativas y tiempo restante. Contrasta las respuestas del producto con las de la CLI directa. No mide todas las tareas ni calibra por sí sola estimaciones futuras.

**No forma parte de la verificación rápida.** [El lanzador](../../scripts/bench-grounded-followups.mjs) ejecuta un caso de prueba Rust optativo. Puede compilar y usar una suscripción real. `--offline` limita a Cargo al resolver dependencias: no desconecta al proveedor del ensayo.

## Preparación

Usa esta vía solo con autorización para el equipo, la cuenta, el modelo y el consumo. Revisa primero [el caso y sus datos](../../src-tauri/src/aether/tests/latency_tests/grounded_followups.rs). Necesitas Node, un entorno de Rust con las dependencias disponibles localmente y un ejecutable de Codex compatible con las opciones de aislamiento del ensayo.

- Usa un directorio `CODEX_HOME` **dedicado** con inicio de sesión de suscripción. No copies claves, tokens, configuraciones de trabajo o historiales. El lanzador no instala ni autentica la herramienta.
- Elige un identificador concreto de modelo y un esfuerzo admitido. Registra versiones, revisión de Aether y condiciones de la medición, sin guardar credenciales.
- Si la CLI no confirma el tipo de cuenta o no admite las restricciones, conserva el resultado de fallo. No desactives el aislamiento ni cambies de cuenta o modelo para conseguir una cifra.

Variables que lee el lanzador:

| Variable | Contenido |
|---|---|
| `AETHER_GROUNDED_LIVE` | `1` habilita la ejecución real. Déjala sin definir fuera del ensayo. |
| `AETHER_GROUNDED_CODEX_BIN` | Ruta absoluta al ejecutable, no a un alias del shell. |
| `AETHER_GROUNDED_CODEX_HOME` | Ruta absoluta al directorio dedicado a la prueba. |
| `AETHER_GROUNDED_MODEL` | Identificador del modelo usado en ambos lados. |
| `AETHER_GROUNDED_EFFORT` | Esfuerzo elegido, igual en ambos lados. |

Desde la raíz, `node scripts/bench-grounded-followups.mjs` ejecuta la comparación. Si cada lado responde con una sola llamada, son **diez turnos**. El lanzador aísla el descubrimiento de sesiones y limita el filtro de prueba; no concede acceso al contenido de proyectos adicionales.

## Leer el resultado

Las líneas `GROUNDED_BENCH` contienen pares JSON con pregunta, orden, entradas, respuestas, latencia, consumo y errores. Pueden incluir los argumentos de la CLI y texto completo. Examínalas localmente y comparte solo un resumen revisado.

1. Revisa `invalid_reasons`. Un lado fallido, una respuesta de reserva o una petición distinta a la prevista invalidan la comparación. No conviertas un error rápido en una mejora de latencia.
2. Compara el tiempo total por pregunta y el tiempo de llamada por separado. El tiempo de producto incluye la ruta de chat; el de CLI directa incluye preparar y procesar su solicitud.
3. `input_tokens` ya incluye `cached_input_tokens`. No los sumes. Si falta un valor (`missing_usage`), omite esa métrica de la pareja, sin sustituirla por cero.
4. Revisa si las respuestas distinguen actividad observada de actividad supuesta, reconocen lo que falta y justifican cualquier ETA. Una negativa a inventar el tiempo restante puede ser correcta.

## Repetición histórica

`node scripts/bench-grounded-followups.mjs --historical` selecciona un **ensayo distinto**: tres misiones históricas con dos condiciones por misión. Emplea la misma configuración dedicada. Las respuestas se generan con información disponible en el punto de corte, sin darles el desenlace para puntuarlo después. No compares sus seis turnos como si fueran los pares producto/CLI del ensayo anterior.

Registra cuántas respuestas dieron una estimación numérica, cuántas se abstuvieron, el ancho de los intervalos y su cobertura. Una ventana amplísima que incluye el resultado no es necesariamente una predicción útil.

[Otros ensayos y baterías](aether-native-eval.md) · [Comparar respuestas guardadas](../aether-compare.md) · [Índice](../README.md)
