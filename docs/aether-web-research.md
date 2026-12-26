# Investigar un tema público desde el chat

Escribe una pregunta en un mensaje independiente. No necesitas saber qué herramientas admite tu modelo: AETHER reconoce consultas públicas como estas y te propone la búsqueda antes de pedirle una respuesta al modelo.

- ¿Cuál es la última versión de Node.js?
- ¿Cuánto cuesta el dólar hoy en Chile?
- Búscame a Diego Cortés en LinkedIn.
- Busca información sobre el telescopio Webb.
- Revisa si existe una hackatón de Fly.io.
- Investiga sobre https://fly.io/hackmas/

## Buscar a partir de un enlace

«Revisa si existe una hackaton aqui: https://fly.io/» propone **hackaton fly.io**. «Investiga sobre https://fly.io/hackmas/» propone **fly.io hackmas**. Es una búsqueda de información pública, no una orden para abrir el navegador: Aether no visita el enlace ni controla el escritorio para hacerla.

Puedes pegar un enlace HTTPS público al final de la pregunta o enviarlo solo. Aether admite un dominio y, opcionalmente, un nombre de página corto como `/hackmas/`. No extrae temas de enlaces con usuarios, contraseñas, puertos, direcciones IP, sitios internos, parámetros o fragmentos. Si el enlace no es apto, escribe solo el tema público.

## Enviar un mensaje y después investigar

«Envíale el mensaje a Codex, luego investiga sobre https://fly.io/hackmas/» pide **dos acciones distintas**. Primero revisa el destinatario y el texto. Si autorizas el mensaje y se confirma el envío, verás otra tarjeta con la consulta **fly.io hackmas**. Solo un nuevo «sí» escrito autoriza la búsqueda. Si cancelas el envío, se descarta la continuación. Si no hay ningún agente activo, Aether te lo indica y la tarjeta solo propone buscar.

La consulta se obtiene de la instrucción pública final, no del texto para el agente ni de la conversación. La separación requiere un envío explícito y una segunda petición de búsqueda con enlace público. No se extrae una consulta de citas, archivos, código local ni instrucciones ambiguas. En esos casos escribe el tema público por separado.

## Decir «búscalo» sobre lo que estaban hablando

No hace falta repetir el tema. Después de hablar de algo público, escribe **búscalo**, «búscalo directamente», «haz tú la búsqueda web directa desde el chat», «búscalo en internet», «investígalo», «averígualo y dime qué encuentras», «busca más sobre eso» o «búscalo en GitHub». Si AETHER termina su mensaje ofreciéndose a buscarlo en internet, también basta con **sí**.

El modelo de tu chat lee los últimos mensajes de la conversación y escribe una consulta completa. Por ejemplo, después de hablar de la Steam Deck 2, «búscalo, quiero saber cuánto cuesta» se convierte en «precio de la Steam Deck 2». **La tarjeta muestra ese tema exacto antes de enviar nada**: si no es el que querías, responde **no** y di cuál es.

- El modelo solo recibe esos mensajes, sin archivos, resultados de herramientas ni memoria guardada. La consulta que propone pasa los mismos filtros que una escrita por ti y debe nombrar algo que se dijo en el chat. Si pegaste un texto ajeno, revisa la tarjeta con más cuidado: lo pegado también cuenta como dicho.
- Si hablaban de tu código, tus proyectos o tus agentes, no se propone una búsqueda web: responde el chat normal, o AETHER te lo aclara si pediste internet.
- Si no queda claro qué tema es, AETHER puede proponerte en la tarjeta tu última pregunta pública («¿Qué es …?»). Si no hay ninguna, no envía nada y te da un ejemplo para concretar el tema: «Busca en internet el precio del dólar hoy en Chile».

## Pedir una búsqueda paso a paso

Las preguntas generales o ambiguas pueden seguir en el chat. Si preguntas «¿Quién es Jane Goodall sin consultar internet?», AETHER no propone una búsqueda. Para pedir una búsqueda sobre **cualquier tema público**, escribe `Busca en internet: …` o `Investiga sobre …`. Si no aparece la tarjeta, no se ha autorizado ninguna consulta.

1. **Revisa la tarjeta.** Comprueba el tema exacto que saldrá del equipo y el destino. Una pregunta del modelo en texto libre no es la tarjeta de autorización.
2. **Decide por teclado.** Escribe **sí** para confirmar la consulta o **no** para cancelarla; la pregunta no caduca mientras esta confirmación siga abierta. Ni la voz, ni el modo plan, ni la autonomía autorizan la búsqueda. Con `AETHER_OFFLINE=1` no se envía.
3. **Lee la respuesta.** Empieza por lo que se buscó, dónde y cuántas fuentes se leyeron. Después explica la información: la respuesta directa, los datos concretos (cifras, fechas, precios, versiones), las comparaciones, los desacuerdos entre fuentes y lo que quedó sin responder.
4. **Comprueba las fuentes.** Los enlaces salen de los resultados del buscador, no del texto generado por el modelo: si el modelo escribe una dirección propia, se quita esa frase, paréntesis o celda y se conserva el resto. Puede nombrar el sitio de una fuente («según nodejs.org»), pero no una página de él. Verás hasta ocho por búsqueda y doce sin duplicados al encadenar rondas, con las fuentes de la última consulta primero. AETHER lee hasta 5.000 caracteres de cada página; no equivale a haberla leído completa.
5. **Encadena búsquedas para profundizar.** Escribe **sigue buscando**, elige una sugerencia (`1`–`3`) o pide otro enfoque, como «búscalo en GitHub». Si entretanto la conversación pasó a otro tema, «búscalo» se refiere al nuevo. Si el modelo no propone nada, AETHER puede buscar fuentes oficiales, noticias recientes, estudios y análisis sobre el mismo tema. Cada consulta vuelve a la tarjeta para que la confirmes, hasta cinco rondas.

No mezcles el tema con otra tarea local: «Investiga X y revisa mi repo» no es una consulta pública aislada. La consulta que sale del equipo tiene hasta **400 bytes UTF-8** y no incluye la URL original, rutas locales, datos del proyecto ni credenciales. Revisa siempre el texto de la tarjeta antes de aprobarlo.

## Elegir quién busca

AETHER resuelve primero el motor efectivo, incluido `auto`. Si dispone de una búsqueda aislada, la usa con su propia cuenta. Si no, usa **Tavily** cuando `TAVILY_API_KEY_FILE` apunta a una ruta absoluta, o **Exa** sin clave como respaldo público por defecto, mostrándolo siempre en la tarjeta antes de enviar nada. También puedes nombrar un adaptador configurado sin cambiar el motor de chat.

| Ejemplo | Operación autorizada |
|---|---|
| `Investiga con Claude Code sobre el telescopio Webb` | Sesión restringida de la CLI con el modelo elegido. Solo una llamada a `WebSearch`, sin servidores MCP, personalizaciones ni persistencia de esa sesión. |
| `Investiga con OpenAI API sobre el telescopio Webb` | Responses con `web_search`, límite de una llamada y `store: false`. No es Chat Completions ni Codex CLI. |
| Con Codex CLI seleccionado: `Investiga sobre el telescopio Webb` | Turno `codex exec` efímero y aislado con `web_search="live"`; las demás herramientas quedan desactivadas. Las fuentes se toman solo de los resultados estructurados del buscador nativo. |
| `Investiga con Anthropic API sobre el telescopio Webb` | Messages con `web_search_20250305`, un uso y sin ejecución de código. |
| `Investiga con Exa sobre el telescopio Webb` | Búsqueda pública sin clave. AETHER lee primero los pasajes que coinciden con la consulta y después el texto de la página. |
| `Investiga con Tavily el calendario de eclipses` | Una búsqueda básica (un crédito) en `https://api.tavily.com/search`, con el texto de cada página. AETHER explica después lo que dicen. |

**AGY, OpenCode, DeepSeek, local y las demás API compatibles** también pueden investigar: AETHER busca con Exa o Tavily y el modelo elegido resume los extractos. El modelo no necesita herramientas web propias. Incluso con un modelo local, confirmar la tarjeta envía el tema al buscador indicado. Para cambiar el destino, responde **no** y pídelo por nombre. La [búsqueda que hace un agente delegado](aether-agent-web-search.md) es un flujo diferente.

## Configurar Tavily y diagnosticar fallos

`TAVILY_API_KEY_FILE` debe contener la **ruta** de un archivo privado que guarde solo la clave, fuera del repositorio y accesible únicamente para tu usuario. Define la variable en el entorno desde el que arrancas Aether. No escribas la clave en la variable de ruta, en un mensaje ni en un archivo de ejemplo. El lanzador retira esa variable del entorno de las CLI de inferencia que gestiona.

| Situación | Acción |
|---|---|
| «Búscalo» no entendió el tema | Responde **no** y dilo por su nombre: «Busca en internet …». |
| No aparece la tarjeta | Prueba «Investiga sobre …» o «Busca en internet …» en un mensaje nuevo y con un único tema. |
| Destino no configurado | Comprueba la sesión o la clave del adaptador elegido y que el modelo admita la función. AETHER no lo sustituye por otro a escondidas. |
| Tarjeta vencida o cambió el motor, el modelo o el destino | Pide una consulta nueva. Una autorización anterior no se reutiliza. |
| Exa llegó a su límite gratuito | Espera un momento y repite la búsqueda, o usa Tavily con tu clave. |
| No hay fuentes suficientes | No des el resultado por verificado. Contrasta publicación, fecha y afirmación en el documento original. |
| El modelo no pudo resumir | AETHER también acepta respuestas en texto normal o con un formato imperfecto. Si no hay una respuesta válida, conserva los enlaces y, cuando es posible, muestra bajo cada fuente un extracto de hasta 700 caracteres. No cambia de modelo ni envía otra consulta por su cuenta. |

Solo el tema aprobado sale al buscador, sin adjuntar el historial ni archivos del proyecto. La auditoría de la operación registra destino, decisión y resultado, no el secreto ni los extractos. Cancelar antes del envío evita la consulta; no retira lo ya recibido por el proveedor.

Código: [detección y confirmación](../src-tauri/src/aether/research.rs), [tema tomado de la conversación](../src-tauri/src/aether/research/reference.rs), [texto seguro](../src-tauri/src/web_research/prose.rs), [Exa](../src-tauri/src/web_research/exa.rs), [Tavily](../src-tauri/src/web_research.rs), [API directas](../src-tauri/src/web_research/direct.rs) y [Claude Code](../src-tauri/src/assistant_claude/web_search.rs).
