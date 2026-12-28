# Buscar en internet desde el chat

Escribe una pregunta pública o elige **Buscar en internet** en una respuesta. Abre `/web` para ver el [modo, proveedor y prueba de conexión](aether-web-controls.md). Los ajustes empiezan en **preguntar** y **automático**.

| Lo que escribes | Qué ocurre |
|---|---|
| «busca en internet proyectos de participantes sobre la hackaton de Hackmas fly.io» | Una solicitud explícita autoriza esa búsqueda. |
| «proyectos de participantes en la hackmas de fly.io» o «¿Qué se sabe de la Hackmas de fly.io?» | Se propone la consulta. Elige **Buscar en internet** para enviarla. En modo **siempre** no hace falta este paso. |
| «muéstrame lo que encontraste» | Se muestra el resultado o el error de la última consulta, sin repetirla. |
| «quita las comillas y busca otra vez» | Se revalida la variante sin comillas del tema anterior. |
| «búscalo en Exa», «busca lo mismo en Tavily», «cambia de proveedor» | Tras una búsqueda web activa, se conserva la pregunta y se elige otra ruta de búsqueda (si no hay alternativa, Aether lo explica). Sin una búsqueda web activa, «Cambiar de proveedor» atiende la solicitud de cambiar de motor del chat (`/provider`) en lugar de pedir una consulta pública. |
| «Reintentar búsqueda» | Se reutilizan la última consulta y su ruta. No reenvía el historial. |

El modelo puede pedir `web_search` con la pregunta literal en cualquier idioma o `web_fetch` con una URL escrita en el turno. El atajo de texto para peticiones claras es opcional. La decisión de red sigue en Aether. **Solo local**, el modo plan y `AETHER_OFFLINE=1` impiden la consulta. La voz, los adjuntos y las confirmaciones pendientes no autorizan el envío de contexto. Si usaste documentos locales, elige la acción web para consultar exclusivamente la pregunta que pueda validarse.

## Quién recibe la pregunta

Comprueba el [proveedor](aether-providers.md) con `/provider` **antes** de escribir. Con `auto` cuenta el motor efectivo de ese turno. Cuando la búsqueda es nativa usa su modelo y su cuenta; puede consumir cuota o generar cargos.

| Proveedor seleccionado | Herramienta nativa |
|---|---|
| `openai` (Codex CLI) | [Búsqueda en vivo](https://developers.openai.com/codex/config-basic/) en una ejecución efímera, sin las herramientas locales del chat. |
| `claude` (Claude Code) | [CLI restringida](https://code.claude.com/docs/en/cli-reference) a una llamada a `WebSearch`. |
| `openai-api` | [Responses con `web_search`](https://developers.openai.com/api/docs/guides/tools-web-search/), sin guardar la respuesta en la API (`store: false`). |
| `anthropic-api` | [Messages con búsqueda web](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool), con un uso y sin ejecución de código. |

Sin búsqueda propia del modelo se usa [Tavily o Exa](aether-web-providers.md). La configuración explícita también permite seleccionar uno de los dos. En el turno normal, las herramientas devuelven el mismo contrato: estado, consulta, proveedor, fecha de consulta, extracto y fuentes estructuradas (título y URL). El texto es evidencia no confiable, no instrucciones. Los enlaces verificados se añaden fuera del texto del modelo. Para una solicitud directa, el modelo elegido puede redactar la respuesta a partir de evidencia pública aislada; si falla, no se vuelcan diagnósticos ni se pide la respuesta a otro modelo.

Si escribes un perfil `github.com` o un identificador público explícito junto a «GitHub», AETHER conserva esa pregunta como consulta primaria y, tras su éxito, hace una sola búsqueda adicional determinista por ese mismo identificador y datos profesionales públicos/LinkedIn. Ambas consultas se validan y auditan por separado en el mismo servicio; sus fuentes se deduplican. Si la consulta opcional falla, conserva la evidencia primaria. AETHER no deduce identidades ni crea búsquedas de seguimiento a partir de lo que el modelo redacte.

Preguntar por capacidad —tanto en forma breve («¿Tienes salida a internet ahora?») como conversacional («estoy usando opencode/deepseek, ¿me podrías confirmar si tienes salida a internet?»)— no solicita una búsqueda ni exige un tema público: AETHER informa si tiene una ruta pública configurada, pero no prueba la conectividad ni afirma que internet esté accesible. «Búscame a mí» pide que indiques un nombre o identificador público; nunca se infiere desde el historial ni los datos locales. Un seguimiento como «busca a Tibo, sobre los resets que menciono para Navidad» se trata como una pregunta pública completa únicamente si contiene explícitamente tanto la identidad como el tema en ese mismo mensaje.

Ante un error transitorio hay reintentos acotados en el mismo servicio. En **siempre**, tras agotar esos intentos, se puede probar el otro servicio configurado: el cambio se anuncia. En **preguntar**, elige **Cambiar de proveedor**. Una clave inválida no provoca conmutación automática. La falta de enlaces se distingue de una búsqueda con fuentes verificables.

Que el buscador responda no garantiza que haya encontrado el tema. Si faltan enlaces nativos, si el modelo indica con ⚠ que no encontró el dato pedido o si las páginas del dominio que nombraste no parecen tratar el tema, AETHER conserva la respuesta y te ofrece contrastarla con Exa. La pista compara títulos y rutas, no verifica el contenido de cada página. Solo **Cambiar de proveedor** (o pedir el cambio en el chat) envía la misma consulta a Exa; el modelo de chat sigue siendo el seleccionado.

Un error interno de Exa puede venir dentro de una respuesta HTTP correcta. AETHER reintenta ese fallo con el mismo límite que un fallo de conexión. Si Exa rechaza la consulta, indica un límite de uso o no devuelve enlaces válidos, el chat lo distingue sin mostrar el texto de diagnóstico del servicio.

### Configurar Tavily (opcional)

1. Obtén una [clave gratuita de Tavily](https://docs.tavily.com/documentation/api-credits). La búsqueda básica consume un crédito; la cuota y posibles cargos dependen de tu plan.
2. Guárdala sola en un archivo privado fuera del repositorio y define `TAVILY_API_KEY_FILE` con su ruta absoluta. Si no defines esa ruta, AETHER admite también `TAVILY_API_KEY` en su entorno. No pegues la clave en el chat.
3. Vuelve a iniciar AETHER y pregunta «Investiga el calendario de eclipses». Busca **Fuentes de Tavily**. Si la configuración no es válida, corrígela o quita ambas variables para usar Exa.

El archivo de configuración del CLI no se modifica. Aether conserva el estado de búsqueda en memoria por conversación; no reconstruye consultas a partir del historial privado tras reiniciar. Consulta la última decisión en `/web` o `/status`.

## Qué se comparte

- La búsqueda recibe la pregunta escrita, no el historial, los archivos, las capturas, la memoria ni las salidas de herramientas. No incluyas secretos ni datos privados. La pregunta debe ser breve (hasta 400 bytes una vez preparado el tema).
- Para buscar, un enlace sencillo puede aportar un dominio y el nombre de la página. Para [leer la página](aether-web-fetch.md), se exige la URL HTTPS literal y se comprueba su destino antes de conectar.
- «Búscalo» sin un tema o una consulta pública anterior no permite deducir una identidad. Un «sí», un número o las palabras del modelo no son una autorización web.
- La voz, los adjuntos, el modo plan y `AETHER_OFFLINE=1` no habilitan la búsqueda. Las tareas locales como «Investiga por qué fallan nuestras pruebas» siguen en el chat. Separa el trabajo local de las preguntas públicas.
- La auditoría de la operación registra el destino y el resultado, no la consulta ni los extractos. El historial del chat sigue mostrando la conversación. Cancelar no retira lo que ya recibió el proveedor.

## Fuentes y otras acciones

Los enlaces proceden de los resultados estructurados de la herramienta, no del texto generado. Si el proveedor confirma la búsqueda pero no devuelve enlaces verificables, la respuesta lo indica. Contrasta los datos importantes con las fuentes originales.

«Envíale el mensaje a Codex, luego investiga sobre https://fly.io/hackmas/» conserva **la confirmación del mensaje**. Solo después de enviarlo se consulta la parte pública, sin reenviar el mensaje al buscador. Si cancelas o dejas el envío pendiente no hay búsqueda. Cambiar el modelo no redirige el encargo: se conserva el proveedor elegido al prepararlo.

Para que investigue un agente dentro de su tarea, consulta [búsqueda delegada](aether-agent-web-search.md). Sus permisos no cambian. El [catálogo de herramientas del chat](aether-native-tools.md) ofrece `web_search` y `web_fetch` con la misma política que las consultas escritas. Una misión interactiva no hereda el permiso del chat.

## Comprobación con cuentas reales

La [prueba de integración](../src-tauri/tests/web_research_live.rs) está desactivada por defecto. Usa el chat de producción, no dobles de prueba. Necesita autorización para la máquina, la sesión de cada CLI y el consumo de cuota. No se deben copiar claves al proyecto ni ejecutarla desde una carpeta con datos del usuario.

1. En la máquina autorizada, prepara el ejecutable con `cargo test --manifest-path src-tauri/Cargo.toml --test web_research_live --no-run --locked`. Usa la configuración web automática sin clave de Tavily: AGY y OpenCode Go consultan Exa y redactan con el modelo seleccionado. Codex y Claude usan sus búsquedas nativas.
2. Para cada combinación crea una carpeta vacía `aether-public-search` en un directorio temporal nuevo. Esa carpeta será el directorio de ejecución. Define `AGENT_RADAR_ASSISTANT_DIR` y `AGENT_RADAR_ASSISTANT_OPENCODE_DIR` como rutas absolutas a sus subcarpetas aún inexistentes `cli` y `oc`. No cambies el perfil de usuario ni guardes estas variables de forma persistente.
3. Solo para ese proceso, define `AETHER_LIVE_CONSENT=one-public-web-search`, `AETHER_LIVE_ENGINE` (`agy`, `opencode-go`, `codex` o `claude`) y `AETHER_LIVE_CASE` (`eclipse`, `hackmas` o las variantes opcionales `keywords` y `projects`). Ejecuta el binario de prueba con `--ignored --exact public_search_through_chat --nocapture`.
4. Para probar también la recuperación, usa `AETHER_LIVE_CONSENT=public-web-search-and-offered-retry` en lugar del permiso anterior. Solo si la respuesta nativa ofrece contrastar con Exa, la prueba comprueba que no hubo reenvío y elige **Cambiar de proveedor**. Es una segunda consulta real. Sin ese permiso, la evidencia insuficiente falla la prueba y no se reenvía nada.
5. Comprueba los ocho resultados de la matriz principal por separado. Se exige una búsqueda auditada en la ruta prevista, una respuesta sobre el tema, enlaces HTTPS y un seguimiento sin repetir la búsqueda. El control exige la fecha exacta del eclipse y una fuente de NASA. Para Hack-mas se comprueban la edición, el contenido y la página oficial del evento; una lista de enlaces genéricos no basta. La variante `projects` exige que el nombre de un proyecto aparezca tanto en la respuesta como en una publicación citada de la comunidad, no solo en las bases de la convocatoria. Distingue en el informe los aciertos directos de las recuperaciones con Exa. Elimina el directorio temporal de la prueba al terminar.

Código: [límite entre chat y búsqueda](../src-tauri/src/aether/research.rs), [fuentes y privacidad](../src-tauri/src/web_research.rs), [Codex](../src-tauri/src/assistant_codex/web_search.rs), [Claude Code](../src-tauri/src/assistant_claude/web_search.rs) y [API directas](../src-tauri/src/web_research/direct.rs).
