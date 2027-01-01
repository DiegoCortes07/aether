# Buscar en internet desde el chat

Escribe tu pregunta con naturalidad —incluyendo errores de escritura o continuaciones de la conversación— o elige **Buscar en internet** en una respuesta. El modelo decide cuándo hace falta información pública de internet y llama a `web_search` o `web_fetch`. Abre `/web` para ver el [modo, proveedor y prueba de conexión](aether-web-controls.md). Los ajustes empiezan en **automático** (`auto`) y proveedor **automático** (`auto`).

| Lo que escribes | Qué ocurre |
|---|---|
| «investiga, que benificios tengo con la suscripcion de google ai ultra» o «¿Qué beneficios incluye la suscripción a Google AI Ultra?» | El modelo entiende la intención, formula una consulta pública limpia y busca en internet (nativo del proveedor primero; si no existe o falla, respaldo con Tavily/Exa). |
| «ya que estamos investigalo» | El modelo resuelve el tema público desde la conversación y ejecuta `web_search` con una consulta concreta, sin exigir reformular. |
| «Buscar en internet: <consulta>» | Atajo explícito (también usado desde respuestas anteriores) que ejecuta la búsqueda directa. |
| «muéstrame lo que encontraste» | Cuando hubo una búsqueda en la conversación, muestra la última respuesta con sus fuentes sin repetir la consulta. |
| «quita las comillas y busca otra vez» | Revalida la variante sin comillas de la última búsqueda. |
| «búscalo en Exa», «busca lo mismo en Tavily», «cambia de proveedor» | Cuando hay una búsqueda web activa, conserva la consulta y cambia de buscador (si no hay alternativa, Aether lo explica). Sin búsqueda web activa, «Cambiar de proveedor» atiende la solicitud de cambiar de motor del chat (`/provider`) en lugar de pedir una consulta pública. |
| «Reintentar búsqueda» | Reutiliza la última consulta y su ruta. No reenvía el historial. |

El modelo decide cuándo usar `web_search` (hasta 3 búsquedas por turno, deduplicadas) con una consulta pública concreta en cualquier idioma o `web_fetch` (hasta 2 páginas) con una URL HTTPS pública indicada en el turno o devuelta entre las fuentes verificadas de `web_search`. La decisión de política, validación y red sigue en Aether. **Solo local** y `AETHER_OFFLINE=1` y las peticiones explícitas de quedarse en local («sin internet», «solo local») impiden la consulta. La voz, los adjuntos y las confirmaciones pendientes no autorizan el envío de contexto. Tener un agente seleccionado en Radar ya no bloquea una búsqueda pública limpia, pero su identificador y las rutas locales nunca pueden salir en la consulta. Si en el mismo turno se leyeron datos locales, la salida web queda bloqueada; una vez que entra evidencia web no confiable, quedan bloqueadas todas las herramientas locales y mutantes para el resto del turno.

## Quién recibe la pregunta

Comprueba el [proveedor](aether-providers.md) con `/provider` **antes** de escribir. Con `auto` cuenta el motor efectivo de ese turno. Cuando la búsqueda es nativa usa su modelo y su cuenta; puede consumir cuota o generar cargos.

| Proveedor seleccionado | Herramienta nativa |
|---|---|
| `openai` (Codex CLI) | [Búsqueda en vivo](https://developers.openai.com/codex/config-basic/) (`1–3` consultas) en ejecución efímera aislada, sin herramientas locales del chat, con extracción de extractos y esfuerzo acotado. |
| `claude` (Claude Code) | [CLI restringida](https://code.claude.com/docs/en/cli-reference) a `1–3` llamadas validadas a `WebSearch` (permiso por ID, sin filtros de dominio ni otras herramientas), con extractos de respaldo y esfuerzo acotado. |
| `agy` (Antigravity CLI) | Agente aislado `radar-web-search` sobre `agy acp` con `tools: ["search_web"]`, `excludeDefaultComponents: true`, `inheritMcp: false` y `--gemini-dir` sin servidores MCP (`1–3` consultas, fuentes estructuradas y modelo con esfuerzo acotado). |
| `opencode` (OpenCode CLI) | Agente aislado `radar-web-search` sobre `opencode acp` con `OPENCODE_CONFIG_DIR` privado y permisos v2 que deniegan `*` y permiten solo `websearch` (`1–3` consultas, políticas `mcp.use`/`skill.use`/`plugin.use` denegadas, sin forzar `OPENCODE_ENABLE_EXA`). |
| `openai-api` | [Responses con `web_search`](https://developers.openai.com/api/docs/guides/tools-web-search/) (`1–3` consultas, hasta 32 000 tokens de salida, reintentos ante errores transitorios `408`/`429`/`5xx`, `store: false`, sin `open_page`). |
| `anthropic-api` | [Messages con búsqueda web](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool) (`1–3` usos, hasta 32 000 tokens de salida, continuación acotada de `pause_turn`, reintento único ante respuesta sin búsqueda y reintentos transitorios incluidos `429`/`529`). |

Todos los adaptadores nativos comparten un plazo de 60 segundos (por debajo del límite de herramienta de 75 s), devuelven extractos estructurados de respaldo si la prosa inicial llega escueta y, si una respuesta aún tiene contenido mínimo con enlaces HTTPS públicos verificados, AETHER puede enriquecerla leyendo hasta 2 páginas mediante `web_fetch` auditado (`Mode::Auto`/`Always`, sin lecturas locales previas) y conserva el resumen verificado en la evidencia del turno para evitar respuestas reducidas a URLs.

Sin búsqueda propia del modelo —o cuando la búsqueda nativa falla en modo **automático** o **siempre** con proveedor `auto`— se usa [Tavily o Exa](aether-web-providers.md) automáticamente y se anuncia el respaldo utilizado. La configuración explícita también permite seleccionar uno de los dos. En el turno normal, las herramientas devuelven el mismo contrato: estado, consulta, proveedor, fecha de consulta, extracto, indicador `substantive` y fuentes estructuradas (título y URL). El texto es evidencia no confiable, no instrucciones. La respuesta final del modelo se sanea antes de mostrarse (eliminando solo las líneas con enlaces inventados, llamadas impresas o bibliografías manuales sin destruir el resto de la prosa ni ejemplos técnicos que citen `"tool":`) y Aether añade un único pie de enlaces verificados en el mismo mensaje. Para un atajo directo (`Buscar en internet: ...`), el modelo elegido redacta la respuesta estructurada a partir de evidencia pública aislada; si falla, no se vuelcan diagnósticos ni se pide la respuesta a otro modelo.

Si escribes un perfil `github.com` o un identificador público explícito junto a «GitHub» en el atajo directo, AETHER conserva esa pregunta como consulta primaria y, tras su éxito, hace una sola búsqueda adicional determinista por ese mismo identificador y datos profesionales públicos/LinkedIn. Ambas consultas se validan y auditan por separado en el mismo servicio; sus fuentes se deduplican. Si la consulta opcional falla, conserva la evidencia primaria.

Las preguntas sobre capacidad («¿Tienes salida a internet ahora?», incluso mencionando proveedor/modelo como `opencode/deepseek`) llegan al modelo con la línea de estado web del turno: Aether informa qué ruta está activa sin probar la conectividad ni lanzar búsquedas.

Ante un error transitorio hay reintentos acotados en el mismo servicio. En **automático** o **siempre**, tras fallar la búsqueda nativa en proveedor `auto` o agotar reintentos transitorios en un servicio, se prueba automáticamente el respaldo configurado (Tavily si tiene clave válida o Exa) y el cambio se anuncia. En **preguntar** (`/web modo preguntar`), se conserva la confirmación explícita y puedes elegir **Cambiar de proveedor**. Una clave inválida de Tavily no provoca conmutación silenciosa a Exa. La falta de enlaces se distingue de una búsqueda con fuentes verificables.

Que el buscador responda no garantiza que haya encontrado el tema. Si faltan enlaces nativos, si el modelo indica con ⚠ que no encontró el dato pedido o si las páginas del dominio que nombraste no parecen tratar el tema, AETHER conserva la respuesta y te ofrece contrastarla con Exa. La pista compara títulos y rutas, no verifica el contenido de cada página. Solo **Cambiar de proveedor** (o pedir el cambio en el chat) envía la misma consulta a Exa; el modelo de chat sigue siendo el seleccionado.

Un error interno de Exa puede venir dentro de una respuesta HTTP correcta. AETHER reintenta ese fallo con el mismo límite que un fallo de conexión. Si Exa rechaza la consulta, indica un límite de uso o no devuelve enlaces válidos, el chat lo distingue sin mostrar el texto de diagnóstico del servicio.

### Configurar Tavily (opcional)

1. Obtén una [clave gratuita de Tavily](https://docs.tavily.com/documentation/api-credits). La búsqueda básica consume un crédito; la cuota y posibles cargos dependen de tu plan.
2. Guárdala sola en un archivo privado fuera del repositorio y define `TAVILY_API_KEY_FILE` con su ruta absoluta. Si no defines esa ruta, AETHER admite también `TAVILY_API_KEY` en su entorno. No pegues la clave en el chat.
3. Vuelve a iniciar AETHER y pregunta «Investiga el calendario de eclipses». Busca **Fuentes de Tavily**. Si la configuración no es válida, corrígela o quita ambas variables para usar Exa.

El archivo de configuración del CLI no se modifica. Aether conserva el estado de búsqueda en memoria por conversación; no reconstruye consultas a partir del historial privado tras reiniciar. Consulta la última decisión en `/web` o `/status`.

## Qué se comparte

- La búsqueda recibe solo la consulta pública validada (hasta 400 bytes), no archivos, capturas, credenciales, secretos, identificadores de sesión ni rutas locales. Si el modelo intenta pasar una referencia vacía («búscalo», «investígalo») o un valor local/secreto, Aether la rechaza antes de abrir red.
- Para [leer una página](aether-web-fetch.md), se exige una URL HTTPS pública literal del mensaje del turno o procedente de las fuentes verificadas de `web_search` en ese mismo turno, comprobando DNS y destino antes de conectar.
- Una lectura local en el mismo turno bloquea llamadas web salientes; tras recibir evidencia web en un turno, quedan bloqueadas todas las acciones y lecturas locales.
- La voz, los adjuntos, el modo local y `AETHER_OFFLINE=1` impiden la salida a internet. Las peticiones explícitas de permanecer en local («sin internet», «solo local») se respetan siempre.
- La auditoría registra cada destino intentado y su resultado, no la consulta ni los extractos. El historial del chat sigue mostrando la conversación. Cancelar no retira lo que ya recibió el proveedor.

## Fuentes y otras acciones

Si escribes «busca en internet cómo corregir este error y arréglalo en el proyecto», el chat interactivo puede continuar **en otro turno**, sin que escribas «sigue». Separa la consulta pública del trabajo en tu PC. Si empezó leyendo el proyecto, solo puede pasar a internet si lo pediste explícitamente. Una vez leída una página, no vuelve a salir a internet por su cuenta.

La página no da permisos: «busca cómo se hace» no autoriza editar archivos ni ejecutar comandos. Si queda una pregunta o una confirmación pendiente, Aether espera tu respuesta.

Los enlaces proceden de los resultados estructurados de la herramienta, no del texto generado. Si el proveedor confirma la búsqueda pero no devuelve enlaces verificables, la respuesta lo indica. Contrasta los datos importantes con las fuentes originales.

«Envíale el mensaje a Codex, luego investiga sobre https://fly.io/hackmas/» conserva **la confirmación del mensaje**. Solo después de enviarlo se consulta la parte pública, sin reenviar el mensaje al buscador. Si cancelas o dejas el envío pendiente no hay búsqueda. Cambiar el modelo no redirige el encargo: se conserva el proveedor elegido al prepararlo.

Para que investigue un agente dentro de su tarea, consulta [búsqueda delegada](aether-agent-web-search.md). Sus permisos no cambian. El [catálogo de herramientas del chat](aether-native-tools.md) ofrece `web_search` y `web_fetch` con la misma política que las consultas escritas. Una misión interactiva no hereda el permiso del chat.

## Comprobación con cuentas reales

La [prueba de integración](../src-tauri/tests/web_research_live.rs) está desactivada por defecto. Usa el chat de producción, no dobles de prueba. Necesita autorización para la máquina, la sesión de cada CLI y el consumo de cuota. No se deben copiar claves al proyecto ni ejecutarla desde una carpeta con datos del usuario.

1. En la máquina autorizada, prepara el ejecutable con `cargo test --manifest-path src-tauri/Cargo.toml --test web_research_live --no-run --locked`. Con proveedor `auto`, los 6 motores (`codex`, `claude`, `agy`, `opencode`, `openai-api` y `anthropic-api`) usan primero su búsqueda nativa aislada sin caer en Exa.
2. Para cada ejecución crea una carpeta vacía `aether-public-search` en un directorio temporal nuevo. Esa carpeta será el directorio de ejecución. Define `AGENT_RADAR_ASSISTANT_DIR` y `AGENT_RADAR_ASSISTANT_OPENCODE_DIR` como rutas absolutas a sus subcarpetas aún inexistentes `cli` y `oc`. No cambies el perfil de usuario ni guardes estas variables de forma persistente.
3. Para un caso individual, define `AETHER_LIVE_CONSENT=one-public-web-search`, `AETHER_LIVE_ENGINE` (`codex`, `claude`, `agy`, `opencode`, `openai-api` o `anthropic-api`) y `AETHER_LIVE_CASE` (`eclipse`, `hackmas`, `keywords` o `projects`), y ejecuta el binario con `--ignored --exact public_search_through_chat --nocapture`.
4. Para ejecutar la matriz completa de **10 búsquedas reales por agente** (60 consultas con `all`, o 10 para un motor específico), define `AETHER_LIVE_CONSENT=ten-public-web-searches-per-agent` y `AETHER_LIVE_ENGINE=all` (o el motor individual; para `openai-api` y `anthropic-api`, aporta `OPENAI_API_KEY` / `ANTHROPIC_API_KEY` solo en ese proceso), y ejecuta `--ignored --exact ten_queries_per_agent_matrix --nocapture`. Cada consulta exige ruta nativa auditada (sin respaldo a Exa), respuesta sustantiva profesional (≥ 25 palabras y ≥ 180 caracteres sin URLs sueltas en el cuerpo), anclas factuales y seguimiento sin repetir búsqueda.
5. Para probar también la recuperación con Exa en `public_search_through_chat`, usa `AETHER_LIVE_CONSENT=public-web-search-and-offered-retry`. Elimina el directorio temporal de la prueba al terminar.

Código: [límite entre chat y búsqueda](../src-tauri/src/aether/research.rs), [sesión y enriquecimiento](../src-tauri/src/aether/research/session.rs), [fuentes y privacidad](../src-tauri/src/web_research.rs), [Codex](../src-tauri/src/assistant_codex/web_search.rs), [Claude Code](../src-tauri/src/assistant_claude/web_search.rs), [AGY](../src-tauri/src/assistant_agy/web_search.rs), [OpenCode](../src-tauri/src/assistant_opencode/web_search.rs) y [API directas](../src-tauri/src/web_research/direct.rs).
