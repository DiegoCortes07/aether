# Elegir el motor de AETHER

El **motor** responde al chat; el **modelo** es la variante que usa ese motor. Ninguno de los dos decide por sí solo a qué [agente encargas una misión](aether-dispatch.md). Puedes observar cinco clases de agentes sin haber configurado ningún motor.

1. Escribe `/setup` para ver qué falta en el equipo. Una CLI instalada no garantiza una sesión válida.
2. Abre `/provider` para elegir, o escribe el identificador completo: `/provider openai` usa Codex; `/provider openai-api` usa una cuenta de API.
3. Elige `/model` y, si el modelo lo admite, `/effort`. Con un modelo libre, escribe `/model nombre-del-modelo`. Un nombre aceptado localmente puede no estar disponible en tu cuenta.
4. Envía una pregunta corta sin datos sensibles. Comprueba quién respondió y consulta `/cost`. Los cambios de motor se aplican al turno siguiente, no al que está en curso.

## Los 14 identificadores de `/provider`

| Motor | Qué necesitas | Cuándo elegirlo |
|---|---|---|
| `auto` | Alguna de las rutas automáticas listas | Dejar que AETHER elija. Es el valor inicial. |
| `claude` | Claude Code instalado y autenticado | Usar la sesión de la CLI, sin clave de Anthropic API. |
| `openai` | Codex CLI autenticado (`/login openai`) | Usar Codex, no la API directa. |
| `deepseek` | `/key deepseek` o `DEEPSEEK_API_KEY` | Chat y saldo de DeepSeek. El modelo inicial del cliente es `deepseek-flash`. |
| `agy` | Antigravity CLI instalada y configurada | Usar AGY; el esfuerzo forma parte de la elección de modelo. |
| `opencode` | OpenCode con su proveedor configurado | Usar OpenCode sobre ACP con un nombre como `proveedor/modelo`. |
| `anthropic-api` | `/key anthropic` o `ANTHROPIC_API_KEY` | [Messages](aether-anthropic-api.md) con facturación de API. |
| `openai-api` | `/key openai` o `OPENAI_API_KEY` | [Chat Completions](aether-openai-api.md) con facturación de API. |
| `local` | Servidor HTTP en este equipo y modelo | [Procesar el chat localmente](aether-local-engine.md) sin clave ni alternativa en la nube. |
| `openrouter` | `/key openrouter` o `OPENROUTER_API_KEY` | Elegir un modelo por su identificador en OpenRouter. |
| `groq` | `/key groq` o `GROQ_API_KEY` | Elegir un modelo del catálogo de Groq. |
| `kimi` | `/key kimi` o `MOONSHOT_API_KEY` | Usar la API de Moonshot, no Kimi Code. |
| `zai` | `/key zai` o `ZAI_API_KEY` | Usar la API compatible de Z.ai. |
| `gemini` | `/key gemini` o `GEMINI_API_KEY` | Usar la API compatible de Gemini, no AGY. |

La ruta nativa de Codex solo acepta llamadas tipadas al puente MCP de AETHER. En Codex Code Mode, reconoce el encuadre `exec` únicamente cuando sus eventos `started` y `completed` coinciden; el encuadre no autoriza comandos. Las llamadas genéricas, comandos y herramientas de otros servidores siguen bloqueados.

Si Codex (`openai`), AGY u OpenCode fallan **antes de llamar a una herramienta de Aether** (herramienta no admitida en Codex o AGY, o marcado de llamada escrito como texto en AGY u OpenCode), el chat descarta ese borrador y reintenta una vez con el mismo modelo, el historial local y un puente nuevo. No ejecuta la solicitud rechazada ni omite confirmaciones. Si ya hubo una llamada, no repite el turno. Si vuelve a fallar, puedes cambiar de modelo con `/model` o de motor con `/provider`.

Para las últimas cinco filas necesitas además un [modelo y un destino compatibles](aether-openrouter.md). `/key` pide el valor en un campo oculto: no escribas el secreto detrás del alias. Una clave guardada en el almacén del sistema tiene prioridad sobre la variable de entorno. `/key opencode-go` sirve para la consulta de cuota, no para iniciar OpenCode.

## Qué pasa si un motor no responde

En un turno ordinario, `auto` elige **DeepSeek** si está listo. En su defecto usa **AGY** si detecta su CLI. Solo cuando faltan ambos considera las CLI habilitadas y disponibles de **Claude Code** y luego **Codex**. Si no hay ninguna lista, puede acabar intentando AGY y mostrar el error de configuración. No descubre OpenCode, el servidor local ni las demás API por el hecho de que tengan credenciales.

Si Claude Code, OpenCode o AGY se desconectan antes de mostrar texto o usar herramientas, AETHER puede reintentar una vez en una sesión nueva con el historial local. Si ya habían consultado fuentes y solo hicieron lecturas, puede pedir al mismo motor una respuesta final sin herramientas (también cuando el modelo escribió una llamada como texto o, en AGY, cuando intentó una herramienta no permitida tras leer fuentes). Si no logran concluir, distinguen el avance parcial de una respuesta terminada. **No repiten las acciones**: revisa `/tools` antes de volver a pedirlas. En las API directas (`openai-api`, `anthropic-api`, `deepseek`, compatibles y `local`), los cortes silenciosos de transporte antes de emitir texto se reintentan hasta dos veces dentro del corredor de API (sin una segunda reconexión de sesión), todos los motores de API directa comparten el mismo manejo uniforme de desconexiones y avance parcial, un cierre limpio sin texto tras usar herramientas intenta una continuación final solo de texto, y solo se envía parámetro de esfuerzo cuando el modelo declara niveles admitidos.

La alternativa está habilitada por defecto. En un error recuperable puede haber **un segundo destino por llamada**; cancelar no lo activa. Si la alternativa responde, AETHER la prioriza durante el resto del turno.

| Primera elección | Posible alternativa |
|---|---|
| DeepSeek | AGY |
| AGY | DeepSeek si está listo |
| Claude dentro de la cadena automática de CLI | Codex si está listo en esa cadena |
| Claude, Codex u OpenCode elegidos expresamente; API directa o compatible con clave | DeepSeek listo; si no, AGY |
| `local` | Ninguna |

Una revisión de archivos con `auto` puede consultar primero al revisor configurado. Los datos procedentes de una ventana no se reenvían a otro proveedor para reintentar. La [lectura de imágenes](aether-images.md) puede tener otro destinatario. La [búsqueda web](aether-web-research.md) prioriza la herramienta nativa del proveedor efectivo. Si no existe, la consulta pública va a Tavily si hay una clave configurada o a Exa sin clave, sin cambiar el motor del chat. No escribas información privada en una consulta pública.

## Cuota, gasto y continuidad

- `/cuotas` controla qué cuentas aparecen en el panel. Una cuota de suscripción no equivale al gasto por petición de una API.
- `/cost` y `/usage` abren el mismo informe. DeepSeek lleva su propio registro; Anthropic y OpenAI API usan tarifas locales para modelos conocidos. Un importe ausente significa **desconocido**, no cero. La cuenta del proveedor determina el cobro real.
- `/budget` permite consultar y configurar [presupuestos](aether-tui-commands.md). La estimación depende del uso que devuelva el proveedor.
- Ver el turno en pantalla no garantiza su conservación. Antes de cambiar de motor o cerrar, revisa [qué se guarda por conversación](portable-conversation.md).

Fuentes: [registro](../src-tauri/src/assistant/registry.rs), [orden y alternativas](../src-tauri/src/assistant/engine.rs), [configuración de API](../src-tauri/src/assistant/api.rs), [DeepSeek](../src-tauri/src/assistant_deepseek.rs) y [tarifas](../src-tauri/src/assistant/pricing.rs).
