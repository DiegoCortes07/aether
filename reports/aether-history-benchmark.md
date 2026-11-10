# Aether frente a historial directo y Engram: resultado del piloto

**Aether recuperó los 12 puntos históricos evaluados, igual que la búsqueda directa, con una reducción pequeña de tiempo y costo estimado en esta ejecución. No hay evidencia suficiente para afirmar una ventaja general.** Engram fue la alternativa más rápida y barata, pero su brazo utilizó una CLI que truncaba las observaciones; no representa el potencial completo de sus herramientas nativas.

La CLI de Aether está implementada y sus pruebas pasan. **La entrega sigue incompleta:** dos intentos de verificación independiente fallaron durante la preparación, antes de ejecutar pruebas. No se hicieron commits ni publicación de este trabajo.

## Resultado medido

Tres sesiones concurrentes, mismo modelo efectivo **`openai-codex/gpt-6.1-sol`**, cuatro preguntas, dos sesiones históricas Pi conocidas (4.830.986 bytes), máximo ocho llamadas de recuperación por brazo. Una ejecución por alternativa.

| Métrica | Historial directo | Aether CLI | Engram CLI |
|---|---:|---:|---:|
| Tiempo total, incluida preparación del agente | 127,898 s | 120,369 s | **90,707 s** |
| Desde prompt hasta respuesta final | 110,905 s | 103,266 s | **73,737 s** |
| Costo estimado del modelo, USD | 0,119086 | 0,102592 | **0,054667** |
| Puntos completos respaldados / 12 | **12** | **12** | 4 |
| Puntos parciales / 12 | 0 | 0 | 4 |
| Llamadas de herramienta | 4 | 8 | 4 |
| Llamadas con error | 1 | 2 | 0 |
| Tokens entrada no cacheada | 29.877 | 26.312 | 13.969 |
| Tokens salida | 5.009 | 3.503 | 2.271 |
| Tokens cacheados leídos | 92.416 | 149.376 | 40.192 |
| Tokens totales registrados | 127.302 | 179.191 | 56.432 |

La telemetría marca `totalFromProvider=false`: **son estimaciones del runtime, no importes facturados**. Total estimado de los tres agentes: **USD 0,276344**. No incluye desarrollo, preparación del experimento, evaluación, intentos fallidos de verificación, recopilación histórica ni curación de memoria. Las llamadas pueden contener varios comandos: Engram hizo ocho operaciones de recuperación y una ayuda dentro de cuatro llamadas.

Aether tardó **5,9 % menos en tiempo total** que el acceso directo (6,9 % desde el prompt) y tuvo **13,9 % menos costo estimado**. Utilizó más tokens totales y llamadas; su menor costo depende también de la composición entrada/salida/caché. No se deben extrapolar estos porcentajes ni presentarlos como significativos estadísticamente.

## Qué significa «información veraz» aquí

Se evaluó si las respuestas recuperaban correctamente **lo que las fuentes históricas documentan**, no si un relato de un agente prueba por sí mismo que una función funciona. Los doce objetivos se fijaron antes de ejecutar los brazos. Un punto compuesto solo obtiene crédito completo si aparecen sus componentes; las omisiones parciales se mantienen separadas.

| Punto histórico | Directo | Aether | Engram CLI |
|---|---|---|---|
| Chat fijo a la derecha | Completo | Completo | Parcial: visible, sin posición |
| Solo respuesta final, sin texto intermedio | Completo | Completo | Completo |
| Consola en vivo con alcance por agente/sesión | Completo | Completo | Completo |
| Duplicación por bridge SDK frente a Claude CLI | Completo | Completo | No recuperado |
| Filtro SDK y coincidencia con Gentle activo | Completo | Completo | Completo |
| Cuota al arranque y cada cinco minutos | Completo | Completo | Parcial: cinco minutos |
| 429 con espera hasta treinta minutos | Completo | Completo | Parcial: backoff sin máximo |
| Token solo lectura y sin renovación | Completo | Completo | Parcial: solo lectura |
| URL exacta, sin redirección ni token en logs | Completo | Completo | No recuperado |
| Identidad/cuota: 1651 Rust y 670 UI | Completo | Completo | No recuperado |
| Integración UI: 719 total, 707 pasan, 12 omitidas | Completo | Completo | Completo |
| Pendientes: endpoint real OAuth y resultado CI | Completo | Completo | No recuperado |

No se detectaron contradicciones en las afirmaciones de estos puntos; las ausencias no se contabilizan como alucinaciones. **12/12 no significa que las respuestas contengan toda la información posible.** El agente directo recuperó detalles adicionales, como una comprobación visual y la falta de prueba de escritorio con DeepSeek real. Aether reconoció que no podía detallar todos los campos finales de la consola con las páginas que leyó.

## Evidencia y trazabilidad

- Sesión A: `01a1b910-a52f-775d-a703-9001e112f69f`, mensajes `7ca7c8db` (línea 178) y `f75c655b` (línea 190): cabin-chat, pruebas e integración.
- Sesión B: `01a1b85e-642d-74d9-b85a-0ca3520c2cc1`, mensaje `78f4c575` (línea 338): identidad, cuota y pendientes. El registro de herramienta `a54a2ddf` muestra `cargo exit=0`, `suites passed=1651 failed=0`, UI `pass 670`, `fail 0`, `skipped 12`.
- Las cifras UI de cabin-chat se contrastaron con los resúmenes históricos; no se afirma haber encontrado su salida cruda durante la evaluación.
- Engram: observaciones **341** y **342**, vinculadas respectivamente a B y A. Sus registros completos tienen marcas UTC anteriores al corte; la CLI presentó horas locales sin zona.
- Los tamaños y las fechas de modificación de A/B coinciden antes y después del experimento. Los hashes se calcularon después; no hubo hash previo ni snapshot de archivos.
- Tareas: directo `mw7d28d9-a-aexr`; Aether `mw7d28dd-b-c7ou`; Engram `mw7d28di-c-4iox`.
- Las sesiones de ejecución y hashes de sus trazas, tiempos y tokens están en [aether-history-benchmark-metrics.json](aether-history-benchmark-metrics.json). No se incluyen transcripciones completas.

## Limitación importante del brazo Engram

El agente usó `engram search` y `engram timeline`; recibió fragmentos truncados y no tenía las herramientas nativas de memoria disponibles en su inventario. **No equivale a comparar contra un agente equipado con `mem_get_observation`.**

Después de cerrar los tres brazos, el evaluador llamó a `mem_get_observation(341)` y `(342)`: las observaciones completas sí contienen datos adicionales, incluyendo 1651/670 pruebas y la consulta OAuth real pendiente. Esta comprobación se reporta por separado; no modifica el resultado cronometrado ni constituye un cuarto brazo medido.

También hay una diferencia real de frescura: la observación 342 conserva «Not pushed» de un punto anterior, mientras el cierre posterior de la sesión A documenta integración y push. Eso muestra por qué el historial puede complementar una memoria resumida; no implica que todas las memorias estén desactualizadas.

## Fallos y sesgos del experimento

- Directo: un comando de extracción falló por sintaxis; la primera salida se truncó y el runtime guardó un log temporal que el agente no abrió.
- Aether: una petición excedió el máximo de página y otra usó un cursor incompleto; ambas fallaron y consumieron presupuesto. No se ocultaron ni descontaron del tiempo/costo.
- Engram: un resultado de búsqueda vacío no se trató como fallo ni como ausencia de conocimiento; la principal limitación fue el truncamiento.
- Evaluación posterior: un comando de extracción del evaluador falló por una expresión regular mal escapada; se sustituyó por comprobaciones de cadenas. Es preparación de la evaluación, fuera de los tiempos de los tres agentes.
- Solo dos sesiones Pi, identificadores suministrados y preguntas elegidas por disponibilidad de evidencia. No se midió descubrir el proyecto o la sesión entre todo el historial.
- Los brazos recibieron instrucciones de aislamiento, no un sandbox independiente por herramienta. Las trazas revisadas son consistentes con las rutas asignadas.
- Engram parte de memoria previamente curada; los otros brazos parten de transcripciones. No son el mismo corpus ni el mismo costo previo.
- Cachés y carga concurrente no controladas, una muestra por brazo. No hay p50/p95, intervalo de confianza ni causalidad demostrada.

## Estado de la implementación

`agent-radar-history` reutiliza `TranscriptStore` y `NativeTranscriptStore`: `list`, `read`, cursores y `read --tail` para Pi, con raíz explícita, JSON, límites y advertencias. No arranca Tauri, abre la DB ni modifica historiales. Fuentes soportadas: Pi, Claude, Codex y AGY; OpenCode fuera de esta versión. Uso en [../docs/history-cli.md](../docs/history-cli.md).

**No implementa un índice global por proyecto ni búsqueda semántica.** Los datos usados fueron Pi; las otras fuentes tienen pruebas sintéticas, no resultados comparativos reales.

Comprobaciones observadas:
- Ocho pruebas públicas de CLI aprobadas tras RED/GREEN; Pi: veinte aprobadas y una omitida.
- `cargo build --manifest-path src-tauri/Cargo.toml --bin agent-radar-history`: aprobado.
- Suite Cargo completa después de añadir tail: exit 0, 57 s. Advertencias existentes; prueba Unix de enlaces no ejecutada en Windows.
- El filtro de pruebas `native_transcript` seleccionó cero: no se presenta como cobertura. La suite completa es evidencia separada.
- Dos intentos independientes: **cero pruebas**, fallos de preparación (heredoc y combinación inválida de `node --check -e`); no defectos de código establecidos, pero falta esa prueba obligatoria.
- ASSESS: riesgo de seguridad elevado; evaluación nativa no disponible por selección de archivos sin seguimiento. No se inició revisión nativa ni se afirmó aprobación.

**Risk: item 2 — acceso a historiales sensibles.** Verificación independiente y cierre de entrega pendientes. Rama `feat/aether-history-benchmark`, sin commits ni publicación.

## Conclusión y próximo paso

Aether aporta acceso estructurado a evidencia histórica y recuperación reciente sin depender de notas guardadas. Este piloto muestra utilidad, **no una mejora contundente frente a buscar directamente**. Engram sigue siendo atractivo para recuperar conocimiento resumido rápidamente; este brazo no permite juzgar justamente su cobertura nativa completa.

Para el objetivo de «historial general y rápido», la siguiente decisión de producto sería priorizar búsqueda por proyecto/agente/archivo con procedencia, no sustituir Engram. Antes de entregar la CLI hay que resolver la preparación del verificador y autorizar expresamente una nueva comprobación independiente; no se ha repetido automáticamente.
