# AETHER Superagente — motor propio, contexto rápido y web (plan)

Estado: v1.0 · 2026-11-05 · complementa `docs/aether-copilot-plan.md` (misiones) sin depender de él.
Seguimiento: `odd/tasks/aether-superagent.md`.

## 0. Cómo usar este documento

- Cada requisito tiene ID, criterio, evidencia y **trampa** (la forma típica de darlo por hecho sin estarlo).
- Las decisiones del usuario están citadas literalmente en §1 y mandan sobre cualquier lectura de este texto.
- Orden de fases: **E → G → C → W**. G (guardas) va **antes** de W (web), nunca después.
- "Hecho" significa: test que falla sin el cambio, suite verde, y lo no verificado dicho en el PR.

## 1. Qué se pide (palabras del usuario)

> "que AETHER, a parte de tener acceso a todos los procesos que están ocurriendo en mi pc, pueda ser como un superagente, permitiendo acceder a informacion de mis proyectos de MANERA FACIL y rapida, y si lo necesitara, tambien que vaya a internet, que vea datos de librerias, frameworks, actualizaciones de agentes de ia, DE TODO."

> "no limitarle la salida a internet pero si lo que puede hacer con ella, el ejecutar comandos que se vean sospechosos, o cosas asi"

> "Sí, hazlo como motor seleccionable con fallback a AGY, al igual que acepto que el contenido de mis proyectos vaya a deepseek, no quiero complicarnos la vida, si tomar las medidas de seguridad contra inyecciones y demas, pero porfavor, no necesitamos limitar todo."

### 1.1 Principios derivados

| ID | Principio |
|---|---|
| P-S1 | **Leer es abierto, actuar es vigilado.** Las lecturas (proyectos, sesiones, web) no piden permiso ni se recortan por miedo; lo que se controla es lo que AETHER *hace* a partir de ellas. |
| P-S2 | **Las defensas viven en Rust, no en el prompt.** El modelo puede ser pequeño y engañable; ninguna regla de seguridad depende de que obedezca. |
| P-S3 | **Rápido por diseño.** El contexto útil está precalculado y priorizado; el modelo consulta, no recorre archivos. |
| P-S4 | **El motor siempre se ve.** Nunca hay un cambio silencioso de modelo: la interfaz dice con qué motor pensó AETHER y por qué cambió. |
| P-S5 | **No complicar.** Valores por defecto que funcionan; una decisión explícita del usuario (motor, clave) y nada más. Sin baterías de evaluación ni asistentes obligatorios. |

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

## 4. Fases y requisitos

### Fase E — Motor seleccionable (DeepSeek API + respaldo a AGY)

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **E-01** | `DeepseekProvider` | Implementa `Provider`. POST a `https://api.deepseek.com/chat/completions`, modelo `deepseek-flash`, Bearer con la clave del Administrador de credenciales, salida JSON | Tests con servidor local | Un cliente nuevo sin las defensas de `deepseek_balance` |
| **E-02** | Sin herramientas por construcción | El cuerpo de la petición **no contiene** `tools` ni `tool_choice` | Test que inspecciona el cuerpo enviado | Confiar en que "el modelo no las usa" |
| **E-03** | Respuesta | Se toma `choices[0].message.content`; el razonamiento (`reasoning_content`) se descarta; contenido vacío = error | Tests de forma | Mostrar el razonamiento al usuario |
| **E-04** | Modo sin razonamiento | Se pide el modo rápido si la API lo permite (parámetro a confirmar en la documentación al implementar); si no se puede desactivar, se mide y se anota | Test del cuerpo + nota | Dar por hecho un parámetro sin leerlo |
| **E-05** | Errores en palabras fijas | 401, 402 (sin saldo), 429, 5xx, tiempo agotado y cuerpo ilegible → mensajes cortos y distintos; **nunca** incluyen la clave ni texto del servidor | Test por cada código | Pasar `body` del servidor al usuario |
| **E-06** | Ajuste de motor | `aether_engine` ∈ `auto`·`deepseek`·`agy` y `fallback` (por defecto `true`) guardados en `jarvis_settings`; `auto` = DeepSeek si hay clave, si no AGY. Comandos `aether_engine_get/set` | Tests de persistencia y de resolución | Una tabla nueva sin necesidad |
| **E-07** | Respaldo | Si el motor elegido falla por red, tiempo, cuota, 5xx o `tool_use`, y el otro está disponible, el turno sigue con el otro **y se queda con él hasta el fin del turno**. No hay respaldo ante `cancelled`. Un solo salto por llamada (sin bucles) | Tests con proveedores falsos | Reintentar entre ambos sin fin |
| **E-08** | Indicador y aviso | La cabecera de AETHER dice "Motor: DeepSeek" o "AGY (respaldo)"; si cambió de motor, una línea lo dice con el motivo. En ajustes: selector, interruptor de respaldo y una frase: *el contenido de tus proyectos que AETHER lea se envía al motor elegido* | Tests de UI | Cambio silencioso (P-S4) |
| **E-09** | Gasto propio | El `usage` de cada respuesta se suma al gasto de hoy de AETHER y se muestra en la tarjeta de DeepSeek como una línea aparte | Test de suma y de la tarjeta | Contarlo dentro de "sesiones de Gentle Shell" |
| **E-10** | Prefijo estable | El prompt empieza por la parte fija (reglas) y deja lo cambiante después, para aprovechar la caché de DeepSeek | Test: el inicio es idéntico entre pasos y turnos | Poner la hora arriba |
| **E-11** | Textos del proveedor | Los textos que dicen "AGY" donde corresponde al motor muestran el motor real | Test de copy | Dejar "se envía a AGY" con DeepSeek activo |
| **E-12** | Límite de entrada | Con DeepSeek el tope de prompt sube de forma moderada (propuesta: 256 KiB) y sigue siendo ajustable | Test + nota | Llenar el contexto "porque cabe" |

**Salida E:** AETHER responde con DeepSeek, cae a AGY si falla y lo dice; sus llamadas cuestan lo que muestra la tarjeta.

### Fase G — Guardas (antes de abrir la web)

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **G-01** | Procedencia | Cada resultado de herramienta lleva su origen (`local` o `web:<dominio>`); un turno que incluye contenido web queda **contaminado** | Test | Marcar solo en el prompt |
| **G-02** | Acciones en turno contaminado | Toda acción (mensaje, arrancar, parar, crear, push) pide confirmación **aunque la autonomía esté encendida**; la tarjeta muestra el dominio de origen y el texto exacto | Test con autonomía total | Confirmación genérica sin procedencia |
| **G-03** | Clasificador ampliado | `policy::danger` reconoce `curl`/`wget` hacia un intérprete, `base64` + ejecución, `rm -rf`/`del /s`, `git push --force`, `npm|cargo publish`, borrar ramas, `powershell -enc`, `chmod -R`, `reg add`, `schtasks`; cada patrón con nivel (confirmar o denegar) | Tabla de casos, positivos y negativos | Solo positivos |
| **G-04** | No limitar lo demás | Una pregunta que usa la web y no propone acciones **no produce ninguna confirmación**; las lecturas locales nunca la piden | Test | Confirmar todo "por si acaso" |
| **G-05** | Filtro de salida | Solo `GET` por `https`; sin credenciales en la URL; sin hosts privados, de bucle local, de enlace local ni de metadatos; DNS comprobado tras resolver y en cada redirección (máx. 3); URL ≤ 500 caracteres; sin segmentos largos tipo base64/hex; secretos redactados en consultas; sin cookies | Tests con servidor local, redirecciones y nombres que resuelven a IP privada | Comprobar solo el texto de la URL |
| **G-06** | Auditoría de salida | Cada petición web queda registrada (host, ruta recortada, bytes, estado, turno) | Test de auditoría | Registrar solo los errores |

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

- **Comandos Tauri nuevos:** `aether_engine_get`, `aether_engine_set` (E-06). Más adelante: `aether_pins_get/set` (C-04), `aether_web_get/set` (W-05).
- **Evento nuevo:** `aether://event` con `type: "engine"`, `{ engine, fellBackFrom?, reason? }` (E-07/E-08).
- **Ajustes:** claves `engine`, `engine_fallback`, `pins`, `web_enabled` en `jarvis_settings` (sin migración).
- **Petición a DeepSeek:** `{ model, messages, response_format: {type: "json_object"}, stream: false, … }` y **ningún** campo `tools`.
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

Límite honesto: ningún sistema es a prueba de inyección. El objetivo es limitar el daño: leer es barato; actuar exige una persona o una política en Rust.

## 7. Decisiones abiertas

1. **Búsqueda general (W-03):** qué proveedor y con qué clave; hay que leer sus condiciones.
2. **Parámetro de razonamiento (E-04):** nombre exacto en la API.
3. **Tope de entrada con DeepSeek (E-12):** propuesta de 256 KiB; ajustable.
4. **Streaming:** no confirmado en la documentación; si existe, se evalúa para que AETHER hable mientras escribe (no es requisito).

## 8. Orden y tamaño orientativo

E (≈ una unidad: proveedor, ajuste, respaldo, indicador, gasto) → G (≈ una) → C (≈ dos: fichas y capa/consultas) → W (≈ dos: fuentes estructuradas y `web_fetch`/búsqueda/vigilancia). Cada fase termina en PRs de ≤ 400 líneas o con `size:exception` justificado.
