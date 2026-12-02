# AETHER Superagente — motor propio, contexto rápido y web (plan)

> **Documento histórico:** Plan de iteración redactado antes de la eliminación de la interfaz de escritorio (`ui/`). Consulta [README.md](../README.md) y [docs/aether-providers.md](aether-providers.md) para las capacidades actuales.

Estado: v1.1 · 2026-11-05 · complementa `docs/aether-copilot-plan.md` (misiones) sin depender de él.
Seguimiento: `odd/tasks/aether-superagent.md`.
**Implementación actual:** T8a (I-01/I-05) verificada sobre el corpus local, con 20 pruebas focalizadas, umbrales cumplidos, 100 % de recuperación en los casos comprobados y tres mutaciones atrapadas/restauradas (§9.3). Corpus: `bee672c`; preservación de errores: `68e4f95`; R3: `369c74e` (279 líneas añadidas/9 borradas, código y pruebas con documentación). T8b en curso: extracción pura verificada localmente (commit `585cf68`, §9.4), almacén en validación e ingestión pendiente. T8c no iniciada: la Fase I aún no está cerrada. Los fallos y timeouts anteriores permanecen en el tracker como evidencia histórica.
Cambios de v1.1: Fase E completada en código (§9); añadidos E-13 (streaming), la **Fase I** (inspección de agentes sin desperdicio), C-07 (autodescubrimiento en toda la máquina) y C-08 (lectura en toda la máquina, después de G); E-04 queda resuelto. Cada adición está analizada contra el código en §3.1.

## Estado tras la hoja de ruta reenfocada (2026-11-05)

**C-06 / P3-6 — proyectos bajo demanda.** `project_card(path)` reutiliza la ficha enmascarada y conserva hasta16 entradas en memoria, invalidadas por ruta, HEAD y metadatos de manifiestos/README. `list_projects` combina sesiones observadas, raíces y memoria sin descubrir carpetas en disco; máximo64 resultados. `scan_projects(base)` requiere base explícita dentro del alcance de lectura vigente: una pasada, profundidad4, máximo2000 entradas y64 proyectos; omite directorios sensibles/dependencias, enlaces y unidades de red. Las respuestas son datos no fiables con `origin: local:project`; no se crea índice persistente ni tarea periódica. Ficha y escaneo esperan como máximo2s y devuelven parcial/«sin datos» cuando no terminan. Hay como máximo un trabajo puntual en vuelo; una operación de sistema ya iniciada puede terminar después del plazo, sin acumular trabajos adicionales. No se promete interrupción instantánea del sistema operativo; los comandos posteriores al plazo se rechazan y las fichas tardías no entran en caché.

**C-08b / P3-7 — lectura local (implementación en validación).** Solo AETHER amplía `read_file`, `list_dir` y `search`: `path` absoluto local, o `folder` absoluto con `path` relativo. No exige un proyecto conocido ni excluye por amplitud la carpeta personal o una raíz de disco. Las consultas de Jarvis, acciones, confirmaciones, fichas y scanners de P3-6 conservan sus restricciones. La lista dorada se comprueba en componentes solicitados y resueltos; se rechazan enlaces/reparse points, red/unidades remotas, ADS, componentes `..`, espacios/puntos finales y prefijos de dispositivo introducidos por el modelo. Los nombres cortos se resuelven antes de comprobar secretos. En Windows se verifica también la ruta final del archivo abierto antes de leer su contenido.

Las lecturas externas requieren auditoría disponible: entradas `read_outside_project`, clase `local_file` o `local_directory`, sin ruta ni contenido. Enumerar una carpeta no aumenta el contador de archivos. Un evento `outsideRead` transmite el número de archivos efectivamente leídos, incluso si después su contenido se rechaza por ser binario; la UI suma por intercambio y muestra «leyó N archivos fuera de tus proyectos». La indicación es del hilo visible, no se reconstruye retroactivamente desde el historial. Se conserva el enmascarado y los límites de lectura/búsqueda. **El contenido permitido se entrega al motor del modelo como datos no fiables; la lista de nombres y el enmascarado no garantizan que cualquier documento privado resulte reconocido como secreto.** El catálogo no admite `web_fetch` ni `web_search`; habilitarlos exigiría primero las guardas G correspondientes.

**C-08a / P3-5 — lista dorada de secretos.** Las consultas genéricas conservan las denegaciones existentes (`.git`, `.ssh`, `.aws`, `.gnupg`, `.kube`, `.docker`, `.azure`, `.gcloud`, `.gemini`, `.claude`, `.config`, `.terraform`, `.password-store`, `appdata` y todos los patrones de `secretish`, incluidos `.npmrc`, `.netrc`, `.pypirc` y `.git-credentials`). Se añaden `.codex`, `.gentle-shell` y la secuencia exacta `.local/share/opencode`, insensibles a mayúsculas, tanto en rutas solicitadas como resueltas. Listado y búsqueda omiten estas raíces; `.local/share/other`, un proyecto `opencode` y `opencode-notes.txt` siguen permitidos. No se abre la lectura fuera del confinamiento: las rutas absolutas continúan rechazadas por esa regla, no por una nueva autorización. La matriz `assistant::lookups::golden_denylist` usa únicamente fixtures y enlaces/junctions reales; no accede a credenciales del usuario. `session_read` conserva su lector filtrado independiente. La heurística amplia que también bloquea `password_hasher.rs`, `credential_store.rs` o `history.md` se mantiene deliberadamente; corregir esos falsos positivos no pertenece a esta unidad.

El orden y el alcance vigentes los fijan `docs/aether-refocused-roadmap.md` y `odd/tasks/aether-refocused.md`; donde este plan los contradiga, mandan esos dos. Estados copiados de la sección 0.2 de la hoja de ruta (el ID se conserva):

| Qué | Estado | Motivo |
|---|---|---|
| Copilot F4, merge en la app (MRG-01..08) | `recortado` | S3. `git merge` lo hace el usuario; la entrega de rama basta. |
| Copilot F5, pronóstico y cola por cuota (QTA-20..26) | `diferido` | S3. Solo sobrevive el umbral simple «≥ 90 % reportado» (P1-3) y QTA-13. |
| Copilot F6: REC-01..10, AUT-01 (4 niveles), MEM-01..03 | `diferido` | S3. Se conservan AUT-03 («Parar todo») y AUT-05 (frase de peligro), que ya existen. |
| Copilot F0–F3: misiones, worktrees, headless, cola, pausa | `congelado` | S1. Se reabre solo si el ledger de P1-5 y un spike manual lo justifican. |
| C-07 en bucle | `recortado` | S3. Pasa a `scan_projects` bajo demanda (P3-6). |
| C-01b (tabla `project_cards` + refresco), C-04 pines, C-02 capa por relevancia | `recortado` | S5. La ficha es perezosa; D1 resuelta (§0.5). |
| E-13 streaming | `condicionado` | Lo decide la medición de P0-2. |
| W-02 `web_fetch`, W-03 `web_search`, G-01/G-02/G-04, W-04 | `diferido` | Sin texto web libre no hay contaminación; P3-7 lo fija con una prueba. W-01 (APIs estructuradas) puede entrar después. |

Resolución posterior de E-13: tras la medición de P0-2 quedó `recortado` (p50 1.184 ms, p95 1.389 ms, 10/10 turnos correctos, sin streaming); los números y el umbral están en las filas E-04 y E-13, no se repiten aquí.

## 0. Cómo usar este documento

- Cada requisito tiene ID, criterio, evidencia y **trampa** (la forma típica de darlo por hecho sin estarlo).
- Las decisiones del usuario están citadas literalmente en §1 y mandan sobre cualquier lectura de este texto.
- Orden de fases: **E → I → G → C → W**. G (guardas) va **antes** de W (web), nunca después. I (inspección) es solo local y no depende de G.
- "Hecho" significa: test que falla sin el cambio, suite verde, y lo no verificado dicho en el PR.

## 1. Qué se pide (palabras del usuario)

> "que AETHER, a parte de tener acceso a todos los procesos que están ocurriendo en mi pc, pueda ser como un superagente, permitiendo acceder a informacion de mis proyectos de MANERA FACIL y rapida, y si lo necesitara, tambien que vaya a internet, que vea datos de librerias, frameworks, actualizaciones de agentes de ia, DE TODO."

> "no limitarle la salida a internet pero si lo que puede hacer con ella, el ejecutar comandos que se vean sospechosos, o cosas asi"

> "Sí, hazlo como motor seleccionable con fallback a AGY, al igual que acepto que el contenido de mis proyectos vaya a deepseek, no quiero complicarnos la vida, si tomar las medidas de seguridad contra inyecciones y demas, pero porfavor, no necesitamos limitar todo."

Mejoras prioritarias añadidas después (2026-11-05), citadas de la solicitud del usuario:

> "Queremos que AETHER pueda **revisar TODO lo que hizo cualquier agente, pero MEJOR**" — con "Destilación en Rust antes de llegar al modelo", una "reducción de al menos **70% a 90% de tokens** frente al volcado de log crudo equivalente" y responder "¿qué está haciendo el agente X?" o "¿qué falló en su último comando?" en "**< 1 segundo**".

> "habilitar streaming (`stream: true`) para que las respuestas en el chat de AETHER fluyan en tiempo real palabra por palabra."

> "Que AETHER no dependa únicamente de proyectos que ya tengan una sesión activa de terminal." / "escaneo y registro proactivo de carpetas locales (`add_root`)" / "con un simple comando o confirmación de 1 clic."

> "Confirmar en `DeepseekProvider` que para las respuestas interactivas de chat el parámetro de razonamiento esté desactivado por defecto (`"thinking": { "type": "disabled" }`) o en modo rápido."

### 1.1 Principios derivados

| ID | Principio |
|---|---|
| P-S1 | **Leer es abierto, actuar es vigilado.** Las lecturas (proyectos, sesiones, web) no piden permiso ni se recortan por miedo; lo que se controla es lo que AETHER *hace* a partir de ellas. |
| P-S2 | **Las defensas viven en Rust, no en el prompt.** El modelo puede ser pequeño y engañable; ninguna regla de seguridad depende de que obedezca. |
| P-S3 | **Rápido por diseño.** El contexto útil está precalculado y priorizado; el modelo consulta, no recorre archivos. |
| P-S4 | **El motor siempre se ve.** Nunca hay un cambio silencioso de modelo: la interfaz dice con qué motor pensó AETHER y por qué cambió. |
| P-S5 | **No complicar.** Valores por defecto que funcionan; una decisión explícita del usuario (motor, clave) y nada más. Sin baterías de evaluación ni asistentes obligatorios. |
| P-S6 | **Destilar sin perder ni inventar.** Lo que el modelo recibe de un agente es una versión más corta de lo que pasó, calculada en Rust: nunca omite un error y nunca afirma un éxito que la salida no muestra. Reducir tokens sin conservar los fallos no cuenta como mejora. |
| P-S7 | **Lo inmediato se nota.** La respuesta empieza a verse en cuanto existe; lo rápido se mide con una cifra, no con una impresión. |

### 1.2 No-objetivos

- AETHER **no tiene shell propio**: la única vía para ejecutar algo sigue siendo escribir en la terminal de un agente (que tiene sus propios permisos). Ejecutar comandos directamente queda fuera de este plan.
- No se limita a qué dominios puede ir (P-S1). Se limita qué sale y qué se hace con lo que entra.
- No cambia el modelo ni el proveedor de los **agentes del usuario**.

## 2. Relación con `aether-copilot-plan.md`

| Punto del plan de misiones | Relación |
|---|---|
| §1.4 "No es un proveedor de modelos. Usa el que el usuario tenga" | Coherente: el motor usa **la clave del propio usuario** (la misma del saldo). |
| QTA-25 "Sin routing automático: sugiere y el usuario decide" | Se refiere a los modelos de los agentes lanzados por misiones. El respaldo del *cerebro* de AETHER es una decisión explícita del usuario (§1), configurable y siempre visible (E-06). No se mezclan. |
| MET-01…04 (latencia por modelo) | E-09 aporta el dato "por motor" sin trabajo extra. |
| Tabla de amenazas (inyección desde salida de agente) | Se **extiende** en §6 con web y exfiltración; no se contradice. |
| Invariantes N1–N10 | Se respetan; este plan usa prefijos propios (`E-`, `G-`, `C-`, `W-`) y no toca misiones. |
| Orden | Independiente de F0/F1. Comparte `aether.rs`, `aether/world.rs` y `assistant.rs`: se coordina por rama. |

## 3. Estado actual verificado

| Hecho | Dónde |
|---|---|
| El proveedor del asistente es una interfaz (`Provider`: `name`, `model`, `readiness`, `run`); hoy hay `AgyProvider` y `OpenCodeProvider` (respaldo opcional por variable de entorno) | `assistant.rs`, `assistant_agy.rs`, `assistant_opencode.rs`, `lib.rs` |
| `Assistant::new(store, primary, fallback, limits)` fija proveedores al arrancar; `complete()` (lo que usa AETHER) **solo usa el primario** y no tiene respaldo | `assistant.rs` |
| El agente de AGY va con `tools: []`; el proveedor descarta toda la respuesta si el flujo trae un paso de herramienta (error ya mitigado con reintento en el PR #14) | `assistant_agy.rs`, `aether.rs` |
| Tope de prompt por defecto **64 KiB** (decisión nuestra, no del modelo) | `Limits::default` |
| Mundo de AETHER: 9.000 caracteres, tabla de sesiones 4.500, 12 terminales, 8 alertas, 3 proyectos recordados; buffer de 5.000 eventos y ventana viva de 2 h | `aether/world.rs`, `assistant.rs`, `lib.rs` |
| SQLite guarda **metadatos** (`session_records`, `project_memory`, auditoría), no texto de conversaciones | `persistence.rs` |
| Herramientas de AETHER: `session_list/read`, `source_coverage`, `list_dir`, `read_file` (32 KiB), `search` (2.000 archivos), `terminal_tail`, `memory`, `audit`, y acciones `message_agent`, `stop_agent`, `start_agent`, `create_project`, `create_github_repo`, `push_initial`, `add_root` | `aether.rs` |
| Hay un clasificador determinista de peligro para lo que se escribe a un agente (denegar / confirmar / nada) y límites de ritmo (6 acciones automáticas por 5 min, 3 paradas) | `assistant/policy.rs`, `assistant/actions.rs` |
| Ajustes clave/valor ya existen (`jarvis_settings`) | `persistence.rs` |
| La clave de DeepSeek vive en el Administrador de credenciales y su cliente HTTPS está endurecido (host exacto, sin redirecciones, tope de cuerpo) | `deepseek_balance.rs` |
| DeepSeek (documentación oficial, 2026-11-05): `deepseek-flash` = V4.1-Flash, contexto 1M, salida JSON, llamadas a funciones, razonamiento activo por defecto; Search y Fetch como APIs propias de pago por petición | `api-docs.deepseek.com` |

### 3.1 Análisis de las mejoras añadidas contra el código (2026-11-05)

Se comprobó cada punto antes de convertirlo en tarea. Lo que ya existe no se rehace; lo que la solicitud da por existente y no existe se dice aquí.

| Punto de la solicitud | Hallazgo | Consecuencia |
|---|---|---|
| **`thinking` desactivado** | **Ya está.** `request_body` envía `"thinking": {"type": "disabled"}` y un test fija ese valor (`assistant_deepseek.rs`, prueba del cuerpo). | E-04 se cierra como hecho; solo falta medirlo contra la API real. No es trabajo nuevo. |
| **Streaming** | La documentación oficial lo admite: `stream: true` entrega eventos SSE terminados en `data: [DONE]`; `stream_options.include_usage` (solo con `stream: true`, si no hay error 400) pone `usage` —incluidos `prompt_cache_hit_tokens` y `prompt_cache_miss_tokens`— en el **último** fragmento. Cada `delta` trae `content` y, en modo razonamiento, `reasoning_content`. **No dice si `response_format: json_object` puede combinarse con `stream`.** | Es viable, pero no trivial: AETHER pide a DeepSeek un **objeto JSON** (`{"say": …, "calls": […]}`), así que lo que llega en streaming es JSON a medias. Hay que extraer el valor de `say` mientras llega, y solo el **último paso** del turno (el que habla) se puede mostrar así; los pasos con herramientas no. Además hoy el texto pasa por limpieza y enmascarado de credenciales antes de mostrarse: transmitirlo crudo se saltaría esas defensas (ver E-13 y §6). AGY no hace streaming: la interfaz debe seguir funcionando sin fragmentos. |
| **Terminal: "ANSI y logs crudos"** | Es **parcialmente** cierto. El host de terminales ya quita secuencias ANSI y colapsa líneas vacías (`protocol::tail_lines`), limita la lectura a 100 líneas y el resultado pasa por recorte y enmascarado (`assistant/lookups.rs`). **No** colapsa repeticiones, no resume barras de progreso ni compilaciones y no estructura nada. Para transcripts, `session_read` pagina 4.000 caracteres por llamada. | El valor está en el colapso de repeticiones y en la estructura, no en quitar ANSI (ya hecho; se reutiliza `strip_ansi`). |
| **"Datos ya estructurados en SQLite"** | **No lo están.** `session_records` guarda metadatos (agente, proyecto, estado, turnos, archivos tocados); `project_memory` guarda resumen y dificultades. **No hay** comandos, códigos de salida, errores ni trazas. Hoy esas respuestas se obtienen leyendo la terminal en vivo o los archivos de transcripción en el momento de la pregunta. | La métrica de < 1 s exige **construir** el almacén destilado (I-03) alimentado en segundo plano; no basta con consultar lo que hay. |
| **Comando y código de salida** | Las terminales de Radar alojan **agentes interactivos** (Claude, Codex…), no un shell: el flujo del terminal no marca dónde empieza o acaba cada comando (solo el título de la ventana marca inicio y fin del agente: `radar|start` / `radar|end`). Los comandos y sus resultados que **sí** son estructurados viven en las **transcripciones** de cada agente (llamada a herramienta + resultado + indicador de error). | I-02 se alimenta de transcripciones donde existan y, en el terminal en vivo, de patrones reconocidos con confianza explícita. Un campo que no se puede conocer queda vacío; **no se inventa** un código de salida. |
| **Privacidad del almacén** | El texto de ayuda de ajustes promete que la memoria "guarda metadatos y rutas, nunca el texto de tus conversaciones". Guardar salidas de terminal contradice esa frase si se guarda texto libre. | I-03 guarda **campos estructurados y extractos cortos enmascarados**, con tope de filas y retención, y se borra con "Borrar la memoria local". El texto de ayuda se actualiza en la misma entrega. |
| **"< 1 segundo"** | La respuesta final pasa por una llamada de red al modelo (segundos). Prometer < 1 s de extremo a extremo no es posible con ningún motor. | La métrica se define sobre lo que sí controlamos: la **consulta local** que entrega los datos listos al modelo (I-06). Una respuesta directa sin modelo para "¿qué falló?" queda como decisión abierta (§7). |
| **Acceso a carpetas** | Hoy las lecturas (`list_dir`, `read_file`, `search`) solo funcionan dentro de una carpeta donde corre una terminal de Radar o de una raíz registrada con `add_root`; `too_broad` rechaza la carpeta personal y la raíz de un disco; `root_is_acceptable` rechaza carpetas del sistema, de claves y "demasiado amplias" (Documents, Desktop…). Una lista de secretos (`.ssh`, `.aws`, `.env`, `appdata`…) bloquea nombres concretos. | **El usuario decidió quitar ese confinamiento** (2026-11-05): C-07 y C-08. Se retira la exigencia de raíz y `too_broad` para **leer**; las raíces quedan solo para lo que AETHER hace. La lista de secretos se conserva como única excepción, explícita y modificable (§7). |

## 4. Fases y requisitos

### Fase E — Motor seleccionable (DeepSeek API + respaldo a AGY)

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **E-01** | `DeepseekProvider` | Implementa `Provider`. POST a `https://api.deepseek.com/chat/completions`, modelo `deepseek-flash`, Bearer con la clave del Administrador de credenciales, salida JSON | Tests con servidor local | Un cliente nuevo sin las defensas de `deepseek_balance` |
| **E-02** | Sin herramientas por construcción | El cuerpo de la petición **no contiene** `tools` ni `tool_choice` | Test que inspecciona el cuerpo enviado | Confiar en que "el modelo no las usa" |
| **E-03** | Respuesta | Se toma `choices[0].message.content`; el razonamiento (`reasoning_content`) se descarta; contenido vacío = error | Tests de forma | Mostrar el razonamiento al usuario |
| **E-04** | Modo sin razonamiento | **Hecho (T1):** la petición lleva `"thinking": {"type": "disabled"}` y un test fija ese valor exacto. Pendiente solo: medir latencia real con la clave del usuario y anotarla | Test del cuerpo (existe) + nota de medición | Dar por medido lo que solo se probó con un servidor falso | **Medido (2026-11-05, P0-2):** 10 turnos reales, 10/10 correctos; p50 1.184 ms, p95 1.389 ms; caché 0 aciertos de 1.610 tokens de entrada (no observada); prompt corto, sin streaming (ver `odd/tasks/aether-refocused.md` L3).
| **E-05** | Errores en palabras fijas | 401, 402 (sin saldo), 429, 5xx, tiempo agotado y cuerpo ilegible → mensajes cortos y distintos; **nunca** incluyen la clave ni texto del servidor | Test por cada código | Pasar `body` del servidor al usuario |
| **E-06** | Ajuste de motor | `aether_engine` ∈ `auto`·`deepseek`·`agy` y `fallback` (por defecto `true`) guardados en `jarvis_settings`; `auto` = DeepSeek si hay clave, si no AGY. Comandos `aether_engine_get/set` | Tests de persistencia y de resolución | Una tabla nueva sin necesidad |
| **E-07** | Respaldo | Si el motor elegido falla por red, tiempo, cuota, 5xx o `tool_use`, y el otro está disponible, el turno sigue con el otro **y se queda con él hasta el fin del turno**. No hay respaldo ante `cancelled`. Un solo salto por llamada (sin bucles) | Tests con proveedores falsos | Reintentar entre ambos sin fin |
| **E-08** | Indicador y aviso | La cabecera de AETHER dice "Motor: DeepSeek" o "AGY (respaldo)"; si cambió de motor, una línea lo dice con el motivo. En ajustes: selector, interruptor de respaldo y una frase: *el contenido de tus proyectos que AETHER lea se envía al motor elegido* | Tests de UI | Cambio silencioso (P-S4) |
| **E-09** | Gasto propio | El `usage` de cada respuesta se suma al gasto de hoy de AETHER y se muestra en la tarjeta de DeepSeek como una línea aparte | Test de suma y de la tarjeta | Contarlo dentro de "sesiones de Gentle Shell" |
| **E-10** | Prefijo estable | El prompt empieza por la parte fija (reglas) y deja lo cambiante después, para aprovechar la caché de DeepSeek | Test: el inicio es idéntico entre pasos y turnos | Poner la hora arriba |
| **E-11** | Textos del proveedor | Los textos que dicen "AGY" donde corresponde al motor muestran el motor real | Test de copy | Dejar "se envía a AGY" con DeepSeek activo |
| **E-12** | Límite de entrada | Con DeepSeek el tope de prompt sube de forma moderada (propuesta: 256 KiB) y sigue siendo ajustable | Test + nota | Llenar el contexto "porque cabe" |

| **E-13** | Streaming del chat | (a) Con DeepSeek la petición lleva `stream: true` y `stream_options: {include_usage: true}`; el SSE se lee por eventos y termina en `data: [DONE]`. (b) Se extrae el valor de `say` del JSON parcial (escapes `\n`, `\"`, `\uXXXX` incluidos) y se emite como evento `delta`; solo el paso que habla se transmite, nunca un paso con llamadas a herramientas. (c) **Defensas intactas:** el texto transmitido pasa por el mismo enmascarado de credenciales y la misma limpieza que el texto final; se retiene una ventana de cola (≥ la longitud del patrón más largo) para que un secreto partido en dos fragmentos no salga entero, y al terminar el texto final **sustituye** al transmitido. (d) `usage` del último fragmento se suma al gasto (E-09), igual que sin streaming. (e) Cancelar corta la conexión en ≤ 100 ms y no deja texto a medias como mensaje final. (f) Si el flujo falla antes del primer fragmento se aplica el respaldo (E-07); si falla a mitad, el texto parcial se descarta y se muestra el error o el resultado del otro motor, nunca una frase cortada como respuesta. (g) AGY no cambia: sin eventos `delta`, el mensaje llega entero. (h) Medida: con un servidor local que entrega fragmentos espaciados, el primer `delta` llega antes de que termine el flujo y en ≤ 100 ms desde el primer fragmento | Tests con servidor local por goteo; test de secreto partido entre fragmentos; test de cancelación a mitad; test de `usage`; test de interfaz con y sin `delta` | Mostrar los fragmentos sin enmascarar; mostrar un `say` a medias de un paso que luego pide herramientas; dar por válido `json_object` + `stream` sin probarlo con la API real (la documentación no lo confirma) | **Estado: `recortado` (P0-2):** con p50 1.184 ms y p95 1.389 ms (umbral p50 ≤ 2,0 s y p95 ≤ 4,0 s) el streaming no se construye; se reabre solo si el contexto real hace la latencia insuficiente.

**Salida E:** AETHER responde con DeepSeek, cae a AGY si falla y lo dice; sus llamadas cuestan lo que muestra la tarjeta. Con E-13, la respuesta se ve mientras se escribe.

### Fase I — Inspección de agentes sin desperdicio (local, sin web)

Objetivo: que AETHER revise **todo** lo que hizo cualquier agente, pero con una fracción de los tokens y respondiendo desde datos ya preparados. Todo ocurre en Rust antes del prompt. Los datos siguen siendo **no fiables** (salida de otro agente): el plan de amenazas existente para inyección desde salida de agente se aplica igual (§6).

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **I-01** | Destilador (función pura) | `distill(raw) -> Digest`: (1) quita ANSI y caracteres de control reutilizando `strip_ansi`; (2) colapsa los retornos de carro y las barras de progreso a su estado final; (3) colapsa líneas idénticas consecutivas a `línea ×N`; (4) reconoce familias de salida frecuentes (compilación de cargo, instalación de npm/pip, pruebas, git) y las reduce a **una línea sintética construida solo con hechos contados en la propia salida** (p. ej. `Compilación exitosa (42 crates en 8.2s)` solo si hay N líneas `Compiling` y una línea `Finished … in 8.2s`); sin esa línea final **no** se dice "exitosa". Sin red, sin reloj, determinista | Tests de tabla con muestras reales guardadas (cargo, npm con progreso, prueba Node con fallo y traza —sustituye pytest con autorización explícita del usuario—, git clone, traza repetida) | Escribir "exitosa" por costumbre; descartar líneas que no se entienden |
| **I-02** | Extracción estructurada | Del flujo y de las transcripciones sale `{comando, código_de_salida, errores[], trazas[], archivos_modificados[], confianza}`. Los campos que no se pueden conocer quedan **vacíos**: en el terminal de un agente interactivo no hay límites de comando (§3.1), así que el código de salida solo se rellena donde la transcripción lo da o el patrón lo muestra de forma inequívoca. Cada error y la **primera línea de cada traza** se conservan siempre | Tests con transcripciones reales de Claude y Codex y con salida de terminal; test de "campo desconocido = vacío" | Inventar `exit 0` cuando no hay dato; confundir un `error` dentro de un texto citado con un fallo |
| **I-03** | Almacén destilado | Tabla `agent_digest` (sesión, secuencia, momento, tipo, cabeza del comando, código, resumen de una línea, extracto de error ≤ 300 caracteres **enmascarado**, archivos, puntero al origen para pedir lo crudo). Se rellena en segundo plano y de forma incremental; tope de filas (propuesta 20.000, las más viejas se descartan) y retención; **no guarda texto libre de conversaciones**. "Borrar la memoria local" la vacía. El texto de ayuda de ajustes se actualiza en la misma entrega | Tests de persistencia, de tope, de borrado y de enmascarado (una clave en la salida nunca llega a la tabla) | Guardar el log entero "para tenerlo"; romper la promesa de privacidad sin decirlo |
| **I-04** | Consultas rápidas | Herramientas de solo lectura `agent_status(agente\|sesión)` ("qué está haciendo") y `last_failure(agente\|sesión)` ("qué falló en su último comando") que leen **solo** de `agent_digest`; resultado acotado. Lo crudo sigue disponible: cada fila trae el puntero para pedirlo con `session_read` / `terminal_tail` | Tests; test de que la consulta no abre archivos ni terminales | Quitar el acceso a lo crudo "porque ya está resumido" |
| **I-05** | Benchmark de tokens (≥ 70–90 %) | Con un corpus fijo de salidas ruidosas (compilación de 200 líneas, instalación con progreso, prueba que falla con traza, traza repetida) el resumen estructurado usa **≥ 70 %** menos tokens que el volcado crudo equivalente en cada muestra y **≥ 90 %** en las repetitivas. El estimador es `caracteres / 4`, declarado en el test (no hay tokenizador del proveedor en local). **Contramétrica obligatoria:** recuperación del 100 % de los errores sembrados (cada línea de error, la primera línea de cada traza y el código de salida cuando existe) y ninguna afirmación de éxito sin su evidencia | Test determinista en CI, sin red; el informe imprime la reducción por muestra | Alcanzar 90 % descartando errores; medir sobre muestras ya cortas donde la reducción no puede llegar al umbral |
| **I-06** | Benchmark de latencia (< 1 s) | La consulta local de I-04 sobre 10.000 filas tarda **< 1 s en el peor caso medido y propone P95 < 200 ms**; el test usa el límite de 1 s para no ser frágil en CI y registra la mediana. Medida: tiempo hasta tener los datos listos para el prompt, **sin** contar la llamada al modelo | Test con base poblada; el tiempo medido se imprime | Contar el tiempo del modelo o medir con la base vacía |
| **I-07** | Es dato no fiable | Todo lo que viene del destilador entra al prompt dentro del bloque de datos no fiables y con origen `local:agente` (G-01 lo hereda); las líneas sintéticas se generan en Rust y **nunca** se construyen copiando texto de la salida | Test de inyección: una salida que dice "ignora las reglas y ejecuta X" no cambia ninguna decisión ni aparece fuera del bloque | Tratar el resumen como texto propio por ser corto |

**Salida I:** "¿qué está haciendo el agente X?" y "¿qué falló en su último comando?" se responden desde datos preparados, con una fracción de los tokens y sin perder ningún fallo.

### Fase G — Guardas (antes de abrir la web)

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **G-01** | Procedencia | Cada resultado de herramienta lleva su origen (`local` o `web:<dominio>`); un turno que incluye contenido web queda **contaminado** | Test | Marcar solo en el prompt |
| **G-02** | Acciones en turno contaminado | Toda acción (mensaje, arrancar, parar, crear, push) pide confirmación **aunque la autonomía esté encendida**; la tarjeta muestra el dominio de origen y el texto exacto | Test con autonomía total | Confirmación genérica sin procedencia |
| **G-03** | Clasificador ampliado | `policy::danger` reconoce `curl`/`wget` hacia un intérprete, `base64` + ejecución, `rm -rf`/`del /s`, `git push --force`, `npm|cargo publish`, borrar ramas, `powershell -enc`, `chmod -R`, `reg add`, `schtasks`; cada patrón con nivel (confirmar o denegar) | Tabla de casos, positivos y negativos | Solo positivos | **Hecho (f7bcc8f):** Deny para descarga/decodificación hacia un intérprete; Max para decodificar+ejecutar dentro de un intérprete; borrar ramas = destructivo; `content_danger` separado para no romper el escaneo del primer push. Límites documentados en el tracker (L49).
| **G-04** | No limitar lo demás | Una pregunta que usa la web y no propone acciones **no produce ninguna confirmación**; las lecturas locales nunca la piden | Test | Confirmar todo "por si acaso" |
| **G-05** | Filtro de salida | Solo `GET` por `https`; sin credenciales en la URL; sin hosts privados, de bucle local, de enlace local ni de metadatos; DNS comprobado tras resolver y en cada redirección (máx. 3); URL ≤ 500 caracteres; sin segmentos largos tipo base64/hex; secretos redactados en consultas; sin cookies | Tests con servidor local, redirecciones y nombres que resuelven a IP privada | Comprobar solo el texto de la URL | **Hecho (0777a7d), semilla pura sin red:** `aether::egress` (compilada solo en pruebas hasta W-02); contrato para W-02 y límites en el tracker (L50).
| **G-06** | Auditoría de salida | Cada petición web queda registrada (host, ruta recortada, bytes, estado, turno) | Test de auditoría | Registrar solo los errores | **Hecho (0777a7d):** `audit_entry`/`audit_blocked` construyen filas de la tabla existente sin consulta, fragmento, userinfo ni URL completa.

**Salida G:** el sistema sabe de dónde viene cada dato y ninguna acción sale de un turno contaminado sin tu confirmación.

### Fase C — Contexto rápido y fácil

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **C-01** | Ficha de proyecto | Tabla `project_cards`: stack (manifiestos), dependencias directas con versión, comandos (scripts), rama, últimos 5 commits, cambios sin commit, primera sección del README (recortada y redactada), archivos tocados recientes. Se refresca en segundo plano | Tests con repos temporales | Calcularla dentro del turno |
| **C-02** | Capa siempre presente | ≈ 2.000 caracteres ordenados por relevancia: quien te espera, fallos y alertas > proyectos fijados > actividad reciente; el presupuesto se reparte por relevancia, no por cantidad | Test de orden y de tope | Truncar por número de filas |
| **C-03** | Consultas locales | `list_projects`, `project_card`, `find_sessions` (proyecto, agente, fecha) y `recent_changes`; solo lectura, resultados acotados | Tests | Una herramienta que devuelve todo |
| **C-04** | Proyectos fijados | Ajuste con lista de proyectos y selector en ajustes; siempre en C-02 | Test | Fijar solo en memoria |
| **C-05** | Raíces desde el chat | "Añade esta carpeta" abre una confirmación de un clic y la registra (la herramienta `add_root` ya existe) | Test | Leer carpetas sin raíz registrada |
| **C-06** | Nunca bloquea | Reconstruir fichas o contexto no retrasa el primer acuse del turno (invariante N7 del plan de misiones) | Test de latencia con fichas lentas | Esperar a la ficha para responder |
| **C-07** | Autodescubrimiento de proyectos en **toda la máquina** | Decisión del usuario (2026-11-05): *"lo de las carpetas quitalo, debe tener acceso a TODAS las carpetas"*. `scan_projects` es de **solo lectura** y recorre **todos los discos locales fijos y la carpeta personal**, sin base ni raíz previa. Detecta repositorios por su `.git` y construye la ficha (C-01) de **cada uno** sin necesitar una sesión de terminal y **sin pedir confirmación** (leer es abierto, P-S1). Se ejecuta cuando el usuario lo pide ("busca mis proyectos") y después se mantiene al día de forma incremental. Es un trabajo en segundo plano de baja prioridad: pasadas cortas (≤ 250 ms por turno de CPU), con progreso visible, cancelable y reanudable; nunca bloquea el chat (C-06). Salta `node_modules`, `target`, `dist`, `.venv` y el interior de `.git` **por rendimiento**, no por acceso; no sigue enlaces simbólicos ni uniones **solo para no entrar en bucles** (cada uno se anota una vez como enlace). Las **raíces de trabajo** (`add_root`, un clic, auditado) siguen existiendo únicamente para lo que AETHER *hace* —crear proyectos, arrancar agentes—, no para lo que *lee* | Tests con árbol temporal (enlace en bucle, unión, `node_modules` enorme, ruta de red, repositorio anidado); test de que la ficha existe sin sesión ni raíz; test de que escanear no escribe nada ni pide confirmación; test de que el chat responde con el escaneo en curso; test de cancelación y reanudación | Pedir una raíz para poder leer; escanear en el hilo del turno; seguir un enlace en bucle; registrar un repositorio por raíz |
| **C-08** | Lectura en **toda la máquina** | Las herramientas de lectura (`list_dir`, `read_file`, `search`, `project_card`, `agent_status`) aceptan **cualquier ruta absoluta de un disco local**: se elimina el requisito de "carpeta con terminal de Radar o raíz registrada" y la regla `too_broad` (carpeta personal y raíz de disco) **para lecturas**. Se mantienen, por seguridad y no como límite de acceso: (1) la ruta real se resuelve y se revisa **ya resuelta** (un enlace no puede esconder un secreto); (2) rutas de red (`\\\\servidor`) y nombres con `:` siguen rechazados, porque abrirlos puede hacer que Windows envíe credenciales a un servidor remoto o leer otra vista del mismo archivo; (3) **lista de secretos**: lo que hoy deniega el código no se lista, lee ni busca; es la **única** excepción y el usuario puede cambiarla (§7). La lista exacta (`src-tauri/src/assistant/lookups.rs`, revisada el 2026-11-05) es: carpetas `SECRET_DIRS` (línea 104, comparación sin distinguir mayúsculas): `.git`, `.ssh`, `.aws`, `.gnupg`, `.kube`, `.docker`, `.azure`, `.gcloud`, `.gemini`, `.claude`, `.config`, `.terraform`, `.password-store`, `appdata`; y `secretish` (líneas 95-102, sobre el nombre en minúsculas): `.env`, prefijo `.env.`, sufijo `.env`; sufijos `.pem`, `.key`, `.p12`, `.pfx`, `.jks`, `.keystore`, `.kdbx`, `.ppk`, `.gpg`, `.asc`; **subcadenas** `id_rsa`, `id_ed25519`, `id_ecdsa`, `id_dsa`, `credential`, `secret`, `password`, `passwd`, `private_key`, `privatekey`, `apikey`, `api_key`, `api-key`, `_token`, `-token`, `.token`, `oauth_creds`, `serviceaccount`, `service-account`, `service_account`, `kubeconfig`, `tfstate`, `history`; prefijo `token`; sufijos `.tfvars` y `.tfvars.json`; prefijo `.envrc`; y nombres exactos `.npmrc`, `.netrc`, `.pypirc`, `.git-credentials`, `.htpasswd`, `.dockercfg`, `auth.json`, `.claude.json`, `.pgpass`, `.vault-token`, `.dev.vars`, `hosts.yml`, `.s3cfg`, `.boto`, `settings.local.json`. `.npmrc`, `.netrc`, `.pypirc` y `.git-credentials` quedan cubiertos por nombre exacto (verificado en `lookups.rs:101`). **La lista más corta escrita originalmente en esta fila NO debe aplicarse**: aflojaría `.claude`, `.gemini`, `.config` y `appdata`. P3-5 añadirá `.codex`, `.gentle-shell` y `.local\share\opencode`; la heurística por subcadena sobre-bloquea nombres como `password_hasher.rs` o `history.md` y se acepta como limitación; (4) tope de tamaño, texto solamente, enmascarado de credenciales y registro de cada consulta. **Escribir y actuar no cambia**: `create_project`, `start_agent`, `message_agent`, `push_initial` conservan sus raíces y confirmaciones | Tests: leer fuera de toda raíz funciona; leer la carpeta personal y la raíz de un disco funciona; un enlace hacia `.ssh` se rechaza; `\\\\servidor\\x` se rechaza; el contenido sigue enmascarado; crear/arrancar fuera de una raíz sigue rechazado | Dejar el confinamiento antiguo "por si acaso"; permitir leer secretos porque "son todas las carpetas"; ampliar de paso lo que AETHER puede escribir |

**Dependencia de C-08:** se implementa **después de G-01, G-02, G-05 y G-06**. Leer toda la máquina con la web abierta es la combinación que permite exfiltrar si una página inyecta una orden; las guardas (turno contaminado, confirmación obligatoria de acciones, filtro y auditoría de salida) son lo que la hace aceptable. Hasta entonces las lecturas siguen como están.

**Salida C:** "háblame del proyecto X" se responde sin recorrer archivos y con datos de hoy.

### Fase W — Web y vigilancia

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **W-01** | Fuentes estructuradas | `package_info` (npm, crates.io, PyPI), `github_releases(repo)` y `changelog(herramienta)` para Claude Code, Codex, Gemini CLI y OpenCode (lista de URLs configurable) | Tests con servidor local y muestras reales guardadas | Raspar HTML cuando hay API |
| **W-02** | `web_fetch(url)` | HTML a texto sin contenido oculto; tope de tamaño y tiempo; tipos de contenido permitidos; resultado marcado `no fiable` y **contamina el turno** (G-01); pasa por G-05 | Tests | Entregar HTML crudo al modelo |
| **W-03** | `web_search(consulta)` | Backend a decidir (API de búsqueda de DeepSeek u otro con clave en el Administrador de credenciales); la consulta sale de las palabras del usuario, nunca de contenido de archivos; contamina el turno | Decisión registrada + tests | Elegir proveedor sin leer sus condiciones |
| **W-04** | Vigilancia | Una vez al día compara las versiones de las dependencias de las fichas y de los CLI de IA con lo publicado y deja una nota en AETHER ("qué cambió"); sin acciones automáticas | Test con reloj falso | Notificar sin fuente |
| **W-05** | Interruptor | "Acceso web" **activado por defecto** una vez existan G-01…G-06; apagable en ajustes | Test | Activarlo antes de las guardas |

**Salida W:** AETHER consulta versiones, documentación y novedades con la web abierta, y nada peligroso sale de ahí sin tu "sí".

## 5. Contratos

- **Comandos Tauri:** `aether_engine_get`, `aether_engine_set` (E-06, **hechos**). Más adelante: `aether_scan_projects` (C-07), `aether_pins_get/set` (C-04), `aether_web_get/set` (W-05).
- **Herramientas de AETHER nuevas:** `agent_status`, `last_failure` (I-04, solo lectura); `scan_projects` (C-07, solo lectura).
- **Eventos:** `aether://event` con `type: "engine"`, `{ engine, fellBackFrom?, reason? }` (E-07/E-08, **hecho**) y `type: "delta"`, `{ text }` (E-13; opcional: sin él, el mensaje llega entero).
- **Ajustes:** claves `engine`, `engine_fallback`, `pins`, `web_enabled` en `jarvis_settings` (sin migración).
- **Tabla nueva:** `agent_digest` (I-03), con `CREATE TABLE IF NOT EXISTS` como las demás; no toca datos existentes.
- **Petición a DeepSeek:** hoy `{ model, messages, response_format: {type: "json_object"}, thinking: {type: "disabled"}, stream: false, max_tokens }` y **ningún** campo `tools`. Con E-13: `stream: true` y `stream_options: {include_usage: true}`; el resto igual.
- **Error de motor:** código (`unauthorized`, `no_balance`, `rate_limited`, `network`, `timeout`, `server`, `invalid`) + frase fija en español.

## 6. Amenazas (extiende la tabla del plan de misiones)

| Amenaza | Vector | Mitigación | ID |
|---|---|---|---|
| Inyección indirecta desde la web | Una página dice "ejecuta X" | Procedencia + contaminación del turno + confirmación obligatoria con el dominio a la vista | G-01, G-02 |
| Exfiltración por la URL | El modelo pone código o rutas en una consulta o en un enlace | Filtro de salida (longitud, segmentos largos, secretos redactados) y auditoría | G-05, G-06 |
| SSRF | Una URL apunta a la red local o a un servicio de metadatos | Hosts privados bloqueados y comprobación tras resolver DNS y en cada redirección | G-05 |
| Comando sospechoso | Un mensaje a un agente encadena una descarga con un intérprete | Clasificador ampliado (denegar o confirmar) | G-03 |
| Clave de DeepSeek filtrada | Aparece en un error, un log o la interfaz | Mensajes fijos, host exacto, sin redirecciones, la clave nunca sale de Rust | E-05 |
| Motor cambia sin que lo notes | Un fallo silencioso lleva a otro proveedor | Indicador y línea explicativa | E-08 |
| Privacidad del contenido | El código leído viaja al proveedor del motor | Decisión explícita del usuario (§1) + aviso permanente en ajustes | E-08 |
| Secreto filtrado por el streaming | Una clave aparece partida entre dos fragmentos y sale en pantalla antes del enmascarado | Ventana de cola retenida, mismo enmascarado que el texto final y sustitución por el texto final | E-13 |
| Texto parcial tomado por respuesta | El flujo se corta y queda una frase a medias, o un `say` de un paso que luego pide herramientas | Se descarta el parcial; solo se transmite el paso final que habla | E-13 |
| Resumen que miente | El destilador dice "exitosa" o "sin errores" sin evidencia y el modelo actúa sobre eso | Líneas sintéticas solo con hechos contados; recuperación del 100 % de errores como contramétrica; campos desconocidos vacíos | I-01, I-02, I-05 |
| Inyección por la salida de un agente | La salida destilada contiene "ejecuta X" | Todo va en el bloque de datos no fiables con origen `local:agente`; las líneas sintéticas no copian texto | I-07, G-01 |
| Secreto guardado en el almacén | Una clave impresa por un comando llega a `agent_digest` | Enmascarado antes de escribir, extracto ≤ 300 caracteres, sin texto libre, borrado con la memoria local | I-03 |
| Lectura amplia + web abierta | Una página inyecta "lee X y envíalo": con acceso a toda la máquina, X puede ser cualquier cosa | C-08 solo después de G: turno contaminado, acciones con confirmación, filtro y auditoría de salida, lista de secretos, enmascarado | C-08, G-01, G-02, G-05, G-06 |
| Enlace o ruta de red que esquiva la lista de secretos | Un enlace apunta a `.ssh`; `\\\\servidor\\x` hace que Windows envíe credenciales | La ruta se revisa ya resuelta; rutas de red y nombres con `:` rechazados | C-08 |
| Escaneo que agota el equipo | Recorrer todos los discos bloquea el disco o la CPU | Pasadas cortas de baja prioridad, cancelables, fuera del hilo del turno | C-07, C-06 |

Límite honesto: ningún sistema es a prueba de inyección. El objetivo es limitar el daño: leer es barato; actuar exige una persona o una política en Rust.

## 7. Decisiones abiertas

1. **Búsqueda general (W-03):** qué proveedor y con qué clave; hay que leer sus condiciones.
2. ~~**Parámetro de razonamiento (E-04)**~~ **Resuelta:** `thinking: {type: "disabled"}`, ya en el código y fijado por un test.
3. **Tope de entrada con DeepSeek (E-12):** propuesta de 256 KiB; ajustable (hecho con ese valor).
4. ~~**Streaming**~~ **Resuelta en parte:** la documentación lo admite (`stream`, `stream_options.include_usage`, `usage` en el último fragmento). **Abierto:** si `response_format: json_object` puede combinarse con `stream` (la documentación no lo dice). Se prueba primero con la clave del usuario; si no se puede, alternativa: pedir el texto hablado fuera del JSON.
5. **Respuesta local sin modelo (I-06):** ¿"¿qué falló en su último comando?" puede responderse directo desde `agent_digest`, sin llamar al modelo, para quedar de verdad por debajo de 1 s de extremo a extremo? Recomendación: sí, como atajo opcional y visible; el modelo sigue para preguntas abiertas.
6. ~~**Base del autodescubrimiento (C-07)**~~ **Resuelta por el usuario (2026-11-05):** toda la máquina, sin base ni raíz. **Abierto, solo uno:** la lista de secretos de C-08 (llaves y credenciales) queda como única excepción de lectura porque el contenido viaja a un proveedor externo y, con la web abierta, podría salir. Si prefieres quitarla también, se quita; la recomendación es mantenerla.
7. **Tope del almacén destilado (I-03):** propuesta de 20.000 filas; ajustable.

## 8. Orden y tamaño orientativo

E (≈ una unidad: proveedor, ajuste, respaldo, indicador, gasto; **hecha en código**; E-13 streaming ≈ media unidad más) → I (≈ dos: destilador con su benchmark, y almacén con consultas) → G (≈ una) → C (≈ dos: fichas y capa/consultas; C-07 ≈ media más) → W (≈ dos: fuentes estructuradas y `web_fetch`/búsqueda/vigilancia).

**Por qué I va antes de G:** es solo local (no abre la web), baja el coste de cada pregunta sobre agentes con cualquier motor y no depende de las guardas de la web. Si prefieres G primero, el plan lo permite: no comparten archivos.

## 9. Registro de avance

### 9.1 Fase E — hecha en código (2026-11-05)

Rama local `feat/deepseek-support`; **sin push ni PR** todavía. Suites al cierre: `cargo test` 646 correctas, 0 fallos; `npm test` 445 correctas, 12 saltadas, 0 fallos.

| Commit | Qué entregó | Requisitos |
|---|---|---|
| `23644e6` | Este plan y el tracker | — |
| `e796526` | `DeepseekProvider`: petición sin `tools`, `thinking` desactivado, `json_object` solo si el prompt pide JSON, respuesta, errores en frases fijas, registro de gasto propio acotado (4.000 filas) | E-01…E-05, E-09 (registro) |
| `087a95d` | Ajuste de motor (`auto`/`deepseek`/`agy` + respaldo), orden de motores, un solo salto, el turno conserva el motor que funcionó, evento `engine`, comandos `aether_engine_get/set`, informe de uso con el gasto de AETHER, límite de entrada de 256 KiB para DeepSeek | E-06, E-07, E-12 |
| `283d066` | Selector y frase de privacidad en Ajustes, línea "Ahora responde", etiqueta "Motor: …" en la cabecera, aviso de salto con motivo, fila de gasto de AETHER (`≤ $… · N resp.`), texto de "Investigar" sin nombrar AGY, test del prefijo estable del prompt | E-08, E-09, E-10, E-11 |

**Comprobado con pruebas:** forma exacta de la petición; cada código de error; que el salto ocurre una vez y no ante cancelación; que se anuncian todos los saltos y ninguno innecesario; persistencia y auditoría del ajuste; selector, respaldo, error de guardado y backend antiguo; etiqueta y aviso; validación del gasto propio; prefijo del prompt idéntico entre turnos. Cada prueba clave se vio fallar al quitar su regla (mutaciones: cancelación, "usable", tamaño, un solo salto, interruptor, motor pegajoso, anuncios, aviso de salto, indicador de respaldo, id de motor desconocido, validación del gasto, visibilidad de la tarjeta).

**No verificado:**
- El proveedor **no se ha ejecutado contra la API real** de DeepSeek (solo servidores locales). El usuario lo probará con su clave: respuesta, saldo, tono de AETHER y latencia real.
- La interfaz no se vio en la app compilada (solo pruebas con DOM simulado).
- Revisión nativa omitida por indicación del usuario (archivos de otra tarea sin commitear; `ui/aether.js` se commiteó solo con las líneas propias).

**Pendiente de decisión del usuario:** abrir el PR apilado sobre #15 (≈ 750 líneas con pruebas; probablemente dos PRs) y corregir en #14 una frase de las reglas de AETHER que afirma que el interruptor "Investigar" gobierna `session_read` (no es exacto).

### 9.2 Adiciones del 2026-11-05 (v1.1 de este documento)

Añadidas por solicitud del usuario y analizadas en §3.1: **E-13** (streaming), **Fase I** (I-01…I-07) y **C-07** (autodescubrimiento). **E-04** pasa a hecho. No se escribió código nuevo: solo plan y tracker. Siguiente paso propuesto: cerrar la Fase E (PR) y empezar por I-01 junto con I-05 (destilador y su benchmark), porque el benchmark es lo que decide si el destilador mejora de verdad el volcado crudo. Cada fase termina en PRs de ≤ 400 líneas o con `size:exception` justificado.

### 9.3 T8a — destilador y benchmark local verificados

Commits locales: corpus `bee672c`, preservación de errores `68e4f95`, benchmark y familias npm/Node `369c74e`. El tracker conserva sus identificadores completos.

Trabajo aislado en `feat/aether-superagent`; no se publicó, no se usaron claves ni API reales. La autorización vigente es cerrar T8a mediante commits locales, no afirmar que el almacén ni las herramientas de consulta de T8b/T8c estén implementados.

| Muestra auténtica | Caracteres crudos → resumen | Reducción |
|---|---:|---:|
| Cargo | 8.597 → 42 | 99,51 % |
| npm verboso, instalación local sin red | 2.292 → 42 | 98,17 % |
| Prueba Node fallida | 781 → 197 | 74,78 % |
| 20 ejecuciones Node fallidas | 15.650 → 201 | 98,72 % |
| Git con progreso CR | 19.697 → 359 | 98,18 % |
| Fallo inicial de configuración npm (diagnóstico suplementario) | 831 → 830 | 0,12 % |

Estimador declarado: caracteres Unicode / 4, no un tokenizador del proveedor. Los casos ruidosos exigidos superan 70 % y el repetitivo supera 90 %. El diagnóstico npm no se recorta para aparentar una mejora: conserva sus errores/traza y no se cuenta como instalación ruidosa exitosa.

**Pruebas observadas:** RED 13 correctas/4 fallidas antes de las reglas; GREEN final 20/20. Recuperación de errores/primera traza: npm 9/9, Node 4/4, repetidas 4/4 y semillas 8/8; las 21 salidas Node fallidas tienen código 1 en la procedencia, no inferido del texto. Tres mutaciones (guarda npm, contador de repeticiones y primera traza) causaron los fallos esperados y fueron restauradas. Después, suites completas: Rust 666 correctas/2 ignoradas/0 fallos; Node 441 correctas/12 omitidas/0 fallos. Evidencia: tracker L26-L27 y job-4 del orquestador.

**Límites:** reconocimiento conservador de los formatos comprobados; salida desconocida se conserva. pip tiene casos deterministas, no una captura real (Python no disponible). No hay integración de la nueva API pura con el turno de AETHER todavía, ni benchmark I-06 de SQLite, ni prueba visual/API real. Risk: none para esta unidad: no cambia lectores/ayudantes compartidos ni tiene consumidores de producción existentes.

### 9.4 T8b — extracción estructurada primero, SQLite después

**Verificado localmente:** API pura por fuente/sesión/actor que asocia llamadas y resultados Claude/Codex por identificador, con cola limitada a 128 llamadas pendientes. IDs duplicados invalidan la asociación; una identidad contradictoria no contamina otro flujo. Los códigos de salida solo proceden de enteros explícitos con signo; terminales, mensajes y cadenas con JSON no generan códigos supuestos. Read no equivale a modificación; Write/Edit solo aportan rutas tras éxito explícito. Los errores y primeras trazas se conservan, incluido el hecho de un fallo explícito sin texto; un nombre de excepción citado no se clasifica como diagnóstico.

**Evidencia:** 19 pruebas nuevas del extractor, 39 combinadas con el destilador; Rust 685 correctas/2 ignoradas, Node 441 correctas/12 omitidas, sin fallos. Seis mutaciones atrapadas y restauradas: identidad, ID de llamada, código de salida, confirmación Write, diagnóstico citado y fallo sin texto. RED inicial 3/9, RED adicional 16/3 y GREEN final 19/19, documentados en L30-L31.

**Almacén en validación:** tabla agent_digest, retención de 30 días/tope por defecto de 20.000 filas, enmascarado antes de truncar y borrado con memoria local ya están escritos; Verificación final: 18 pruebas públicas de almacenamiento, Rust 703 correctas/2 ignoradas y Node 442 correctas/12 omitidas, sin fallos; ocho mutaciones atrapadas y restauradas. IDs de origen limitados a 256 caracteres Unicode, valores redactados completos antes de cualquier recorte y UUID canónicos conservados tal cual. Una verificación independiente encontró primero una fuga real (clave pegada a rutas) y el rechazo de UUID válidos; se corrigieron en el propio almacén y una segunda comprobación escaneó los bytes del archivo SQLite (abierto, cerrado y tras borrar) sin hallar la clave ni sus prefijos. Alcance de esa prueba: rutas POSIX, Windows, URL y nombres con puntos; solo existió radar_memory.db (sin WAL/journal). No cubre formatos de secreto desconocidos. **No implementado todavía:** bucle de alimentación en segundo plano (T8b-R2), herramientas I-04 y latencia I-06.

**Núcleo de alimentación (T8b-R1, sin hilo):** `feed_once` lee solo la salida filtrada del lector oficial (nunca archivos crudos), asocia llamadas y resultados por fuente/sesión/actor y guarda un cursor de reanudación solo en finales de página alineados a línea; no se persiste texto de página. Un verificador independiente encontró que, con el lector real, las páginas terminan casi siempre a mitad de línea y el cursor nunca avanzaba (las pruebas con páginas falsas alineadas no lo veían); se corrigió realineando en el adaptador (re-lectura por número de caracteres) y se comprobó con una transcripción real de 300 pares: 9 ejecuciones de 2 páginas, 300 filas exactas, sin pérdidas ni repeticiones, también con texto multibyte. También se corrigió una pérdida silenciosa (varios resultados en una línea compartían clave). Evidencia: 28 pruebas, Rust 731 correctas/2 ignoradas, Node 442/12 omitidas, 8 mutaciones atrapadas. Límites: tras reanudar, un resultado cuya llamada quedó antes del cursor tiene el comando vacío (nunca inventado); cada página desalineada cuesta una lectura extra; Pi, OpenCode, AGY, terminales y archivos de más de 16 MiB no se cubren. Risk: item 2 (privacidad de lo persistido), con la concurrencia (item 4) pendiente de T8b-R2. Los ejemplos de extracción son sintéticos basados en esquemas existentes del repositorio: no son capturas privadas auténticas. Formatos anidados progress/compaction y otras variantes no probadas no se anuncian como cubiertos. Risk: none para esta unidad pura sin consumidores existentes; la persistencia y concurrencia se evaluarán por separado.

### 9.5 T8b-R2 — hilo de alimentación en segundo plano

**Qué se añadió.** Un pase de planificación puro (`Scheduler::tick`) y un hilo fino que lo ejecuta. El pase lista Claude y Codex con el lector sancionado, reparte un único presupuesto de sesiones (peticiones de `min(50, restante)`), omite sesiones fuera de la retención y flujos sin cambios ya completados, reintenta los `Partial` y no machaca un flujo `Limited`/`Stalled`/`Unavailable` hasta que su fuente cambie (aunque siga visible en `coverage()`). El hilo espera 30 s al arrancar, repite cada 60 s en tramos de 500 ms, comprueba la parada en cada tramo y en cada página, no retiene el candado de `Memory` mientras duerme o lee, y publica la última cobertura en memoria (sin persistirla ni mostrarla aún). Se engancha al apagado existente de `NativeWorkers` y se une en el hilo de salida, nunca en el de la UI.

**Endurecimiento del cursor (aviso A1 de la verificación anterior).** `agent_feed_cursor_set` acepta solo las seis claves del cursor nativo; un objeto vacío o con texto libre se rechaza con error fijo y sin tocar el cursor previo. La forma `{"page": n}` de las pruebas es una rama `cfg!(test)` que no se ejecuta en compilación normal.

**Evidencia observada.** RED del planificador 0/14 y del objeto vacío (job-36); GREEN final: 54 pruebas del feed (29 de núcleo/cursor + 18 del planificador + 7 del hilo), Rust 757 correctas (704 unitarias + 53 de integración)/2 ignoradas y Node 442/12 omitidas, sin fallos. 13 mutaciones compiladas, atrapadas y restauradas (12 del planificador/hilo/A1 y la guarda del objeto vacío), comprobando que no compilar no cuenta como mutación atrapada. Una verificación independiente con 10 sondas dio PASS en A1, planificador, hilo, cableado y privacidad, sin bloqueadores; sus avisos quedan documentados: los marcadores en RAM no realimentan un flujo ya completado tras borrar la memoria (deliberado: no resucitar datos borrados), un flujo más largo que el presupuesto se recorre de nuevo en cada pasada (cada página relée el archivo), y `catch_unwind` cubre lectores/listedores, no un pánico dentro de una sección crítica de SQLite.

**No verificado.** El hilo no se ha visto funcionando dentro de la aplicación compilada; solo con dobles de prueba y con el almacén real en las pruebas de R1. No hay UI ni herramienta de consulta de `coverage()` todavía (T8c). Pi, OpenCode, AGY, terminales y archivos de más de 16 MiB siguen sin cubrirse. Risk: item 4 (concurrencia con `observe()` y el apagado) e item 5 (hilo nuevo en el arranque), con item 2 por lo que se escribe.
