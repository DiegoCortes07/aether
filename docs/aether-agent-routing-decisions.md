# Cómo se recomienda un agente

AETHER propone las **tres mejores opciones** para cada tarea: un agente con un modelo concreto o, en Gentle Shell, un perfil. Es una **recomendación**, no un lanzamiento automático ni un compromiso de disponibilidad. Antes de aceptar, comprueba agente, destino, modelo y perfil en la [pantalla de inicio](launch-picker.md); la sesión no comienza hasta tu Enter.

Las ves en `/recommend <tarea>`, en el chat y en el selector de lanzamiento: la estrella marca lo recomendado de cada agente y «1.º», «2.º» o «3.º», su puesto entre todos.

## Qué decide la recomendación

1. **El tipo de tarea**, por lo que el encargo pide y no por lo que solo cita. Las menciones fuertes de interfaz y revisión pesan más, y un empate favorece interfaz, revisión, refactor y backend, en ese orden. Detalle en [Qué pide y qué cita](#qué-pide-y-qué-cita).
2. **Los resultados públicos de cada modelo** en ese tipo de trabajo, de 0 a 100. Solo compiten los modelos que cada programa lista ahora, así que un modelo nuevo entra sin actualizar AETHER.
3. **La cuota que queda.** Con un 15 % o menos, la opción pierde 35 puntos; sin cuota, sale de las tres salvo que no haya otra. Una lectura ausente ni suma ni resta.
4. **El orden de desempate** de la tabla siguiente, que vale 3 puntos como mucho: decide casi empates, como qué agente ejecuta el mismo modelo.

Si varias versiones de **la misma línea** quedan a 3 puntos o menos de la mejor puntuación de esa línea, AETHER recomienda la más reciente entre ellas. Por ejemplo, si Claude Code ofrece Opus 5.6 y un perfil de Gentle Shell usa Opus 5.5, la preferencia por Gentle Shell no basta para que gane 5.5. Una ventaja mayor por resultados o cuota sí puede justificar la versión anterior. La versión se compara por número, no por el orden del catálogo; no se comparan números de líneas distintas.

De las tres opciones, ninguna repite una línea de modelos y como mucho dos son del mismo fabricante mientras haya otros. La recomendación no cambia tus perfiles guardados ni sustituye un modelo que elegiste explícitamente.

### Qué pide y qué cita

Un encargo de desarrollo suele nombrar documentos sin pedir que se escriban. AETHER lee los verbos que piden algo y sobre qué actúan:

| Encargo | Tipo |
|---|---|
| «desarrolla lo que detalla docs/plan.md» | Desarrollo |
| «arregla el login según el README» | Desarrollo |
| «arregla el login y actualiza el README» | Desarrollo |
| «implementa la pantalla que describe docs/ajustes.md» | Interfaz |
| «actualiza docs/plan.md», «añade una sección al README» | Documentación |
| «documenta cómo implementar un plugin» | Documentación |

- Una ruta, una rama, un título entre comillas y lo que sigue a «según» o «que detalla» no indican documentación, búsqueda, revisión ni refactor.
- Si el encargo pide crear o corregir código, no se clasifica como documentación ni como búsqueda aunque también las pida: manda el trabajo más exigente.
- «Desarrollo» es código sin un área concreta. Usa las medidas y el orden de «General».

La lectura es por reglas de español e inglés, no por un modelo, y puede fallar con frases poco comunes. Si el motivo no describe tu encargo, elige otra opción.

### Qué se mide en cada tarea

Los números son el peso de cada medida, sobre 100. «Ahorro» es lo poco que cuesta cada tarea en Arena Agent; también orienta sobre lo rápido que se gasta la cuota de una suscripción.

| Tarea | Medidas |
|---|---|
| Interfaz | Arena WebDev 60 · Arena Agent 30 · ahorro 10 |
| Backend | Arena Agent 50 · Epoch AI 20 · Arena Coding 15 · ahorro 15 |
| Desarrollo y general | Arena Agent 40 · Arena WebDev 20 · Arena Coding 20 · ahorro 20 |
| Arquitectura y diseño técnico | Epoch AI 50 · Arena Expert 30 · Arena Agent 20 |
| Alto riesgo (concurrencia, datos, seguridad) | Epoch AI 45 · Arena Agent 35 · Arena Expert 20 |
| Revisión | Epoch AI 40 · Arena Expert 30 · Arena Coding 30 |
| Refactor grande | Arena Agent 70 · ahorro 30 |
| Documentación | Arena Writing 60 · ahorro 25 · Arena Agent 15 |
| Búsqueda y exploración | ahorro 65 · Arena Agent 35 |

Se compara el extremo bajo del intervalo de confianza publicado, para que un modelo con pocos votos no gane por suerte. Ninguna de estas tablas mide tu repositorio: son una orientación.

### Modelos sin resultados

- Un modelo recién publicado tarda días en aparecer en las tablas. Mientras tanto toma los resultados de la versión anterior de su línea y la recomendación dice que es una **estimación**.
- De una línea sin ninguna versión medida no se supone nada: aparece arriba en el selector, pero no se recomienda mientras haya otra opción.
- OpenCode usa el modelo que tengas configurado, así que no compite por resultados y queda detrás de los que sí los tienen. Lo mismo le pasa a Gentle Shell sin perfiles guardados.

### Orden de desempate

| Tarea detectada | Orden |
|---|---|
| Interfaz, frontend, UI o TUI | Claude Code → Gentle Shell → AGY → Codex → OpenCode |
| Backend o refactor | Gentle Shell → Claude Code → AGY → Codex → OpenCode |
| Documentación | Claude Code → Gentle Shell → AGY → Codex |
| Búsqueda | Claude Code → AGY |
| Revisión | Gentle Shell → Claude Code → AGY → Codex |
| Desarrollo o general | Claude Code → Gentle Shell → AGY → Codex → OpenCode |

El router omite los programas que el host no puede iniciar. «El ideal no está disponible» significa que la mejor opción no se puede iniciar en este equipo, no que la alternativa sea equivalente. AETHER no instala CLIs ni configura cuentas o permisos.

## De dónde salen los resultados

| Fuente | Qué aporta | Licencia |
|---|---|---|
| [Arena](https://huggingface.co/datasets/lmarena-ai/leaderboard-dataset) (`lmarena-ai/leaderboard-dataset`) | WebDev, Agent (con coste por tarea), Coding, Expert y Writing | CC BY 4.0 |
| [Epoch AI](https://epoch.ai/data/eci_scores.csv), Epoch Capabilities Index | Capacidad general, a partir de muchos benchmarks | CC BY |

AETHER incluye una copia, de modo que recomienda sin red. Si la copia tiene más de 24 horas, pedir una recomendación o abrir un catálogo de Gentle Shell u OpenCode la renueva en segundo plano; nada se consulta en reposo. Las peticiones van a `datasets-server.huggingface.co` y `epoch.ai`, sin clave, y **no llevan tu tarea, tu proyecto ni tu cuenta**. Una tabla que no responde o cambia de formato conserva su última copia y se reintenta al cabo de una hora. La copia renovada se guarda en `model-benchmarks.json`, en la carpeta de estado.

`AETHER_OFFLINE=1` impide estas consultas. Para actualizar la copia incluida, desde `src-tauri`:

```sh
cargo test --lib benchmarks::tests::write_the_snapshot -- --ignored
```

## Los modelos nuevos, arriba

Los selectores de Codex, Claude Code y Antigravity siguen el orden de su propio catálogo, que pone primero lo más nuevo. Gentle Shell y OpenCode publican una lista alfabética: AETHER la ordena por resultados, con las generaciones nuevas por delante de su fabricante. Las API que fechan sus modelos se ordenan del más reciente al más antiguo.

## Proveedor, modelo y esfuerzo

La elección del programa y el modelo son decisiones diferentes. Una selección del modelo debe estar dentro del catálogo expuesto por el programa, excepto OpenCode, cuyo catálogo depende de su propia configuración. El texto de modelo se valida antes de enviarlo al host. Los nombres no válidos o las opciones de esfuerzo no admitidas impiden el lanzamiento; usa el selector y los valores que muestra el proveedor.

Cuando la propuesta incluye varias alternativas, revisa cada pestaña del selector, la tarea común y los modelos concretos; modificar una elección retira la confirmación anterior y exige revisar la nueva propuesta. Una elección explícita del usuario tiene prioridad sobre la sugerencia del router, pero no omite los controles ni la pantalla de inicio. La tarjeta de la misión distingue después el modelo elegido del que se observa en marcha.

## Gentle Shell y perfiles

Un perfil es una entrada guardada de Gentle Shell, no una receta universal de AETHER. El selector consulta los perfiles disponibles en el archivo de configuración actual; solo recomienda/acepta nombres presentes. Cuotas y perfiles visibles pueden cambiar cuando el usuario o Gentle Shell modifica ese archivo. Si la lista está vacía o el JSON no se puede leer, AETHER no inventa un perfil.

La recomendación de perfil considera el tipo de trabajo, los perfiles cargados y lecturas de cuotas que existan. Una cuota ausente no significa cuota disponible. Elige el perfil sugerido solo si aparece y coincide con tu presupuesto y el trabajo; también puedes elegir otro perfil existente o cancelar. Si el host rechaza la selección, revisa la razón y repite el selector después de corregir la configuración: no confundas la recomendación con un cambio ya aplicado.

Para reducir gasto explícitamente, pide que use un perfil económico disponible. No se activa un modo de bajo uso de forma silenciosa ni se garantiza que una cuota alcance para terminar. Los límites de cuota pertenecen al proveedor; revisa su estado fuera de AETHER cuando necesites datos actuales.

## Cuándo revisar una recomendación

- La tarea contiene términos de varias categorías: explica qué resultado priorizas.
- El programa propuesto muestra una alternativa o un modelo desconocido: selecciona una opción visible y confirma su proveedor.
- No aparece la CLi o el perfil: consulta `/setup`, `/profile` o el host; no compartas claves en el encargo.
- Para dos agentes, usa una solicitud de comparación, que les asigna una tarea compartida y requiere revisar ambas opciones por separado.

## Fuentes

- [Tipo de tarea y desempate](../src-tauri/src/aether/dispatch/router.rs), [qué pide y qué cita un encargo](../src-tauri/src/aether/dispatch/intent.rs), [las tres mejores opciones](../src-tauri/src/aether/dispatch/ranking.rs), [pesos por tarea y perfiles por cuota](../src-tauri/src/aether/dispatch/models.rs), [resultados públicos](../src-tauri/src/assistant/benchmarks.rs), [perfiles cargados](../src-tauri/src/terminal/gentle_profiles.rs)
- [Lanzamiento de agentes](aether-dispatch.md) · [perfiles](aether-gentle-shell-profiles.md) · [proveedores](aether-providers.md)

[Índice de documentación](README.md)
