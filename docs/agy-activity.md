# Observe Antigravity CLI requests and responses

The passive adapter follows native agy 1.4.12 transcripts. It installs no hooks,
launches no CLI process, and does not copy prompts to disk.

## Integration

`src-tauri/src/lib.rs` now constructs `AgyWatcher::new` with the shared
`event_sink` (EventStore + `agent-event`) and shared text-capture flag (always on).
`NativeWorkers` retains the watcher and `spawn()` handle. ExitRequested signals
`stop()`, then joins all native handles on a background thread before exiting.
Collector binding precedes worker startup so a bind failure starts no workers.
The loop exits after its current bounded poll and at most 500 ms sleep.
`scan()` and `follow_once()` are public synchronous fixture APIs.

Default base: `~/.gemini/antigravity-cli`. Set `AGENT_RADAR_AGY_DIR` to override
that base (not the brain directory). Only
`brain/<conversation>/.system_generated/logs/transcript.jsonl` is discovered;
records cannot supply paths. The desktop follows existing transcripts from EOF;
its hosted-session replay remains explicit. Headless startup additionally replays
complete records with valid original timestamps within the two-hour visibility
window, not future or undated records. It excludes evidence at or before a known
session end and fails closed if the session lookup fails; when memory is unavailable
it does not replay. This is recent evidence, not proof of a live process. Files
discovered later begin at the top only when creation metadata identifies them as
new since startup; otherwise they begin at EOF.

## What appears

| Native evidence | Event |
|---|---|
| USER_EXPLICIT / USER_INPUT / DONE | Prompt |
| MODEL / PLANNER_RESPONSE / DONE | Completed model call, available token counters, response message |
| PLANNER_RESPONSE tool_calls | Message labeled `Tool request: <name> (completion unavailable)` |
| MODEL / GENERIC / DONE | Observación de paso con estado nativo y correlación de herramienta desconocida |
| MODEL / GENERIC / ERROR | Error existente con cuerpo capturado y correlación desconocida |
| Otros registros ERROR | Metadatos de error; el cuerpo no se captura |

Every event uses `Agent::Agy`, source `Antigravity CLI`, session `agy:<conversation>`,
and a deterministic step/event ID. Finalized steps are deduplicated with an
8,192-step window; older evicted steps cannot reappear. Do not interpret these
records as streaming generation, final turns, or verified tool completion. Los GENERIC RUNNING no se transmiten: se espera DONE o ERROR; estados desconocidos no finalizan el paso. DONE indica el estado del paso nativo, no que una herramienta concreta se ejecutara o tuviera éxito.
Out-of-order steps below the retained window are ignored.

## Privacy and support limits

El indicador compartido de captura se comprueba al parsear y de nuevo antes de emitir. Prompt, respuesta y cuerpo GENERIC se limitan a 4000 caracteres Unicode; pensamiento y metadatos opacos no se emiten. Las peticiones pueden incluir rutas y estadísticas resumidas cuando la captura está activa; una ruta de lectura no demuestra una escritura. Los mensajes de sistema solo se usan para el enlace y prompt de hijo reconocido. Los GENERIC pueden registrar creación de hijos y también producir una observación, sin duplicarla. Los registros ERROR_MESSAGE no tienen cobertura de cuerpo en esta unidad.

El Hilo es un resumen en memoria, no el historial retenido completo: la lectura común de fuentes retenidas sigue pendiente de T6. La correlación de GENERIC con una herramienta es desconocida, incluso si los pasos son adyacentes; no se crean ToolEnd, call_id ni una respuesta del asistente a partir de GENERIC. No se infieren tokens, éxito de herramienta, cambios de archivos ni fin de proceso. La evidencia real agregada de 56 transcripts está en `docs/adapters.md`; la emisión, el control de captura y la UI se verifican aquí solo con fixtures sintéticos, no con un turno nuevo real. Este canal no controla terminales externas.

Discovery inspects at most 4,096 entries per root and retains at most 4,096
discovered paths. It follows up to 150 most recently modified files and parks up to
150 displaced followers so they can resume at their saved cursor when active again.
A forgotten displaced file can re-enter at EOF; its triggering append may be missed.
Each file poll is bounded (4 MiB read, 8 MiB partial buffer), and startup snapshot
reads never cross their initial byte boundary; parser lines over 1 MiB are rejected and at
most 100 tool requests are emitted per record. Truncation resets to EOF to avoid
history replay. Same-size replacement is not detectable by the shared cursor;
this adapter targets append-only native transcripts. Creation-time support is
required for reading new files from their beginning. El parser de producción también se contrastó en solo lectura con tres transcripts retenidos: 563 GENERIC DONE y 18 GENERIC ERROR produjeron las observaciones/errores esperados; 19 RUNNING no se presentaron como completados y los archivos permanecieron idénticos. Solo se imprimieron conteos, nunca cuerpos. Esto no prueba una ejecución nueva en vivo.

## Key Learnings

- Native requests/responses satisfy activity observation; aggregate stats do not.
- A planner's tool request proves neither execution nor completion. Message events
  show that evidence without leaving false running jobs.
- S3/S5 activity is implemented here; S3/S4 money and remaining quota are still
  unavailable, not zero. Synthetic integration now exercises native files through
  the shared store/emitter into public Thread rendering; Chrome headless con la interfaz de producción y eventos Rust sintéticos comprobó cuerpos literales visibles, procedencia, ausencia de ejecución HTML, exclusión de previews de respuesta y deduplicación. No es aceptación de un turno real en WebView2.

## Plan quota (`/usage`)

`src-tauri/src/agy_usage.rs` reads the same numbers as typing `/usage` in `agy`. Every 5 minutes (90 s
after a failure) it runs `echo /usage| agy` through the bounded Windows job runner. `agy` answers on
standard input without calling a model and with its own session; Agent Radar never reads or stores any
credential for this.

Each output row is `group<TAB>limit<TAB>NN%<TAB>reset time`, where NN% is what **remains**. They become
meters named `<group> · 5h` or `<group> · weekly` (used = 100 - remaining), ordered Gemini 4 Argon, other
Gemini models, then Claude and GPT models. Rows that cannot be read are skipped, never guessed. Until the
first reading the UI says "Waiting for Antigravity…".

Live check against the installed CLI: `cargo test --lib live_agy -- --ignored --nocapture`.

## Verificación de esta unidad

Suite del repositorio: 484 tests Rust pasaron (dos canarios reales ignorados), UI301pasados/12omitidos y release compilado. Verificación independiente: 16 tests Rust, uno de interfaz y typecheck; los dos probes adicionales se retuvieron y pasaron también en el repositorio. Cubren captura que cambia al emitir una observación, ventana de 8192 pasos/creación de hijos vieja, límites Unicode y conservación de la fuente. El navegador se probó únicamente con fixtures sintéticos; no se lanzó ningún modelo ni se modificó configuración.

## Tool requests in the UI

Las solicitudes siguen como mensajes, no como inicio o fin de herramienta. La salida GENERIC se muestra aparte como «Observación de paso (sin correlación de herramienta)», con fuente, estado y cuerpo literal; GENERIC ERROR conserva el evento de error. Ninguna de las dos demuestra que una herramienta concreta se ejecutara. Las solicitudes consecutivas de la misma herramienta pueden agruparse; una solicitud no demuestra éxito ni fallo.
