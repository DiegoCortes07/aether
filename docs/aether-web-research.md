# Buscar en internet desde el chat

Escribe la pregunta pública en un mensaje independiente. **No tienes que aceptar una tarjeta ni responder «sí».** AETHER usa la búsqueda nativa del proveedor del chat y muestra su respuesta en ese mismo turno.

- «Investiga el calendario de eclipses».
- «Ve si hay una hackatón de Fly.io».
- «Detállame los últimos avances del telescopio Webb».
- «¿Cuál es la última versión de Node.js?».
- «Busca en internet: volcanes activos de Chile».

Si una frase ambigua se queda en el chat, escribe **«Busca en internet…»** y nombra el tema. Si no quieres consultar la web, indícalo en la pregunta: «¿Quién es Jane Goodall sin consultar internet?».

## Quién recibe la pregunta

Comprueba el [proveedor](aether-providers.md) con `/provider` **antes** de escribir. Con `auto` cuenta el motor efectivo de ese turno. La búsqueda usa su modelo y su cuenta; puede consumir cuota o generar cargos.

| Proveedor seleccionado | Herramienta nativa |
|---|---|
| `openai` (Codex CLI) | [Búsqueda en vivo](https://developers.openai.com/codex/config-basic/) en una ejecución efímera, sin las herramientas locales del chat. |
| `claude` (Claude Code) | [CLI restringida](https://code.claude.com/docs/en/cli-reference) a una llamada a `WebSearch`. |
| `openai-api` | [Responses con `web_search`](https://developers.openai.com/api/docs/guides/tools-web-search/), sin guardar la respuesta en la API (`store: false`). |
| `anthropic-api` | [Messages con búsqueda web](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool), con un uso y sin ejecución de código. |

AGY, OpenCode, DeepSeek, el motor local y las demás API compatibles no ofrecen esta búsqueda aislada en AETHER. Si falta la capacidad, selecciona un proveedor compatible y vuelve a preguntar. Si la consulta falla, **no se reintenta con otro proveedor**. Escribir el nombre de otro motor no cambia el destinatario. El chat ya no usa Exa ni Tavily.

## Qué se comparte

- La búsqueda recibe la pregunta escrita, no el historial, los archivos, las capturas, la memoria ni las salidas de herramientas. No incluyas secretos ni datos privados. La pregunta debe ser breve (hasta 400 bytes una vez preparado el tema).
- Puedes terminar con un enlace HTTPS público sencillo. En «Investiga sobre https://fly.io/hackmas/» el enlace aporta `fly.io hackmas`; AETHER no abre la URL. No se admiten credenciales, direcciones IP, destinos internos, parámetros ni rutas de varios niveles.
- «Búscalo» sin tema pide que lo nombres: AETHER no reconstruye una consulta a partir de mensajes privados. Para profundizar, escribe una nueva pregunta completa. Un «sí», un número o una instrucción del modelo no inician búsquedas.
- La voz, los adjuntos, el modo plan y `AETHER_OFFLINE=1` no habilitan la búsqueda. Las tareas locales como «Investiga por qué fallan nuestras pruebas» siguen en el chat. Separa el trabajo local de las preguntas públicas.
- La auditoría de la operación registra el destino y el resultado, no la consulta ni los extractos. El historial del chat sigue mostrando la conversación. Cancelar no retira lo que ya recibió el proveedor.

## Fuentes y otras acciones

Los enlaces proceden de los resultados estructurados de la herramienta, no del texto generado. Si el proveedor confirma la búsqueda pero no devuelve enlaces verificables, la respuesta lo indica. Contrasta los datos importantes con las fuentes originales.

«Envíale el mensaje a Codex, luego investiga sobre https://fly.io/hackmas/» conserva **la confirmación del mensaje**. Solo después de enviarlo se consulta la parte pública, sin reenviar el mensaje al buscador. Cancelar, dejar pendiente el envío o cambiar de proveedor o modelo no autoriza esa consulta posterior.

Para que investigue un agente dentro de su tarea, consulta [búsqueda delegada](aether-agent-web-search.md). Sus permisos no cambian. La búsqueda del chat tampoco es una herramienta del [servidor MCP de AETHER](aether-native-tools.md).

Código: [límite entre chat y búsqueda](../src-tauri/src/aether/research.rs), [fuentes y privacidad](../src-tauri/src/web_research.rs), [Codex](../src-tauri/src/assistant_codex/web_search.rs), [Claude Code](../src-tauri/src/assistant_claude/web_search.rs) y [API directas](../src-tauri/src/web_research/direct.rs).
