# Investigar un tema público desde el chat

Escribe una pregunta en un mensaje independiente. No necesitas saber qué herramientas admite tu modelo: AETHER reconoce consultas públicas como estas y te propone la búsqueda antes de pedirle una respuesta al modelo.

- ¿Cuál es la última versión de Node.js?
- ¿Cuánto cuesta el dólar hoy en Chile?
- Búscame a Diego Cortés en LinkedIn.
- Busca información sobre el telescopio Webb.

Las preguntas generales o ambiguas pueden seguir en el chat. Si preguntas «¿Quién es Jane Goodall sin consultar internet?», AETHER no propone una búsqueda. Para pedir una búsqueda sobre **cualquier tema público**, escribe `Busca en internet: …` o `Investiga sobre …`. Si no aparece la tarjeta, no se ha autorizado ninguna consulta.

1. **Revisa la tarjeta.** Comprueba el tema exacto que saldrá del equipo y el destino. Una pregunta del modelo en texto libre no es la tarjeta de autorización.
2. **Decide por teclado.** Escribe **sí** en el plazo de un minuto para confirmar la consulta o **no** para cancelarla. Ni la voz, ni el modo plan, ni la autonomía autorizan la búsqueda. Con `AETHER_OFFLINE=1` no se envía.
3. **Comprueba la respuesta y las fuentes.** Los enlaces salen de los resultados del buscador, no del texto generado por el modelo. Verás hasta cinco por búsqueda y doce sin duplicados al encadenar rondas, con las fuentes de la última consulta primero. Un extracto no equivale a haber leído la página completa.
4. **Encadena búsquedas para profundizar.** Escribe **sigue buscando**, elige una sugerencia (`1`–`3`) o pide otro enfoque, como «búscalo en GitHub». Si el modelo no propone nada, AETHER puede buscar fuentes oficiales, noticias recientes, estudios y análisis sobre el mismo tema. Cada consulta vuelve a la tarjeta para que la confirmes, hasta cinco rondas.

No mezcles el tema con otra tarea local: «Investiga X y revisa mi repo» no es una consulta pública aislada. Envía un tema de hasta **400 bytes UTF-8**, sin URL, rutas, datos del proyecto, credenciales ni referencias a una conversación privada. El filtro es conservador; revisa tú también el texto.

## Elegir quién busca

AETHER resuelve primero el motor efectivo, incluido `auto`. Si dispone de una búsqueda aislada, la usa con su propia cuenta. Si no, usa **Tavily** cuando `TAVILY_API_KEY_FILE` apunta a una ruta absoluta, o **Exa** sin clave como respaldo público por defecto, mostrándolo siempre en la tarjeta antes de enviar nada. También puedes nombrar un adaptador configurado sin cambiar el motor de chat.

| Ejemplo | Operación autorizada |
|---|---|
| `Investiga con Claude Code sobre el telescopio Webb` | Sesión restringida de la CLI con el modelo elegido. Solo una llamada a `WebSearch`, sin servidores MCP, personalizaciones ni persistencia de esa sesión. |
| `Investiga con OpenAI API sobre el telescopio Webb` | Responses con `web_search`, límite de una llamada y `store: false`. No es Chat Completions ni Codex CLI. |
| `Investiga con Anthropic API sobre el telescopio Webb` | Messages con `web_search_20250305`, un uso y sin ejecución de código. |
| `Investiga con Exa sobre el telescopio Webb` | Búsqueda pública sin clave. AETHER prioriza los pasajes que coinciden con la consulta y usa el inicio de la página si no hay coincidencias destacadas. |
| `Investiga con Tavily el calendario de eclipses` | Una búsqueda básica en `https://api.tavily.com/search`. AETHER puede resumir después los extractos recuperados. |

**Codex CLI, AGY, OpenCode, DeepSeek, local y las demás API compatibles** también pueden investigar: AETHER busca con Exa o Tavily y el modelo elegido resume los extractos. El modelo no necesita herramientas web propias. Incluso con un modelo local, confirmar la tarjeta envía el tema al buscador indicado. Para cambiar el destino, responde **no** y pídelo por nombre. La [búsqueda que hace un agente delegado](aether-agent-web-search.md) es un flujo diferente.

## Configurar Tavily y diagnosticar fallos

`TAVILY_API_KEY_FILE` debe contener la **ruta** de un archivo privado que guarde solo la clave, fuera del repositorio y accesible únicamente para tu usuario. Define la variable en el entorno desde el que arrancas Aether. No escribas la clave en la variable de ruta, en un mensaje ni en un archivo de ejemplo. El lanzador retira esa variable del entorno de las CLI de inferencia que gestiona.

| Situación | Acción |
|---|---|
| No aparece la tarjeta | Prueba «Investiga sobre …» o «Busca en internet …» en un mensaje nuevo y con un único tema. |
| Destino no configurado | Comprueba la sesión o la clave del adaptador elegido y que el modelo admita la función. AETHER no lo sustituye por otro a escondidas. |
| Tarjeta vencida o cambió el motor, el modelo o el destino | Pide una consulta nueva. Una autorización anterior no se reutiliza. |
| No hay fuentes suficientes | No des el resultado por verificado. Contrasta publicación, fecha y afirmación en el documento original. |
| El modelo no pudo resumir | AETHER también acepta respuestas en texto normal. Si no hay una respuesta válida, conserva los enlaces y, cuando es posible, muestra un extracto breve bajo cada fuente. No cambia de modelo ni envía otra consulta por su cuenta. |

Solo el tema aprobado se facilita como consulta, sin adjuntar el historial ni archivos del proyecto. La auditoría de la operación registra destino, decisión y resultado, no el secreto ni los extractos. Cancelar antes del envío evita la consulta; no retira lo ya recibido por el proveedor.

Código: [detección y confirmación](../src-tauri/src/aether/research.rs), [Exa](../src-tauri/src/web_research/exa.rs), [Tavily](../src-tauri/src/web_research.rs), [API directas](../src-tauri/src/web_research/direct.rs) y [Claude Code](../src-tauri/src/assistant_claude/web_search.rs).
