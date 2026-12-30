# Continuar una conversación en otro motor

Puedes cambiar de `/provider` o de `/model` a mitad de un chat. AETHER prepara una selección de mensajes para el siguiente turno. **No transfiere una sesión iniciada, credenciales, permisos ni razonamiento privado** del proveedor anterior. Sí puede incluir texto de la conversación: si no quieres compartirlo con el nuevo destino, empieza otro chat con `/reset` antes de preguntar.

## Qué puedes recuperar al volver

| Ruta del turno | Tratamiento del texto |
|---|---|
| Claude Code, Codex, AGY, OpenCode y DeepSeek | Siguen la ruta habitual de los chats locales. `/resume` permite volver a conversaciones guardadas. |
| `anthropic-api` y `openai-api` | Pueden guardar el texto cuando la TUI tiene una conversación identificada y la base local disponible. Sin ese vínculo, el turno es volátil. |
| `local`, `openrouter`, `groq`, `kimi`, `zai` y `gemini` | El texto se mantiene en la memoria del cliente. No cuentes con recuperarlo al reiniciar. |

Un turno visible ahora no prueba que esté guardado. El almacenamiento de [imágenes aceptadas](aether-images.md) y los registros del servicio que recibe el mensaje tienen reglas propias. La tabla describe la transcripción de Aether, no las políticas de terceros.

## Tres vistas de la misma charla

- **Pantalla:** al restaurar un chat, la vista reciente puede limitarse a 50 mensajes. Para [bifurcar o clonar](chat-branches.md), usa la numeración del historial guardado, no cuentes desde el borde de la pantalla.
- **Entrada del modelo:** la proyección común ordena las filas de usuario y AETHER y toma como máximo 48 recientes antes de aplicar el presupuesto. Puede incluir memoria, extractos y evidencia anterior. El límite es de filas, no de intercambios completos. [Cómo se compacta](chat-compaction.md).
- **Texto original solicitado:** se selecciona antes de recortar la ventana. «Lo anterior» apunta a la respuesta previa y su pregunta contigua; «tus dos respuestas anteriores» pide dos respuestas; «todo lo que hablamos» solicita el tramo más amplio disponible hasta el turno actual.

Para recuperar **solo tus palabras**, pide «mi mensaje anterior» o «mis últimos 2 mensajes».
El intervalo no incluye las respuestas intercaladas de AETHER ni el turno en que lo pides.
Si encargas esos mensajes a otro agente, revisa el historial adjunto en la confirmación:
se conserva el orden de tus correcciones y no se trasladan aprobaciones anteriores.

Si no quieres adjuntar el historial, dilo en la petición: «Crea una misión para
revisar README.md sin pasarle todo el historial». Una exclusión no solicita ese
intervalo. Para compartir menos, separa las instrucciones: «No adjuntes todo el
historial. Usa mis dos últimos mensajes». No se construye un intervalo por
descarte («todo el historial excepto mi mensaje anterior»): pide de forma
explícita la parte que sí quieres compartir. Esto controla el adjunto automático;
no borra los mensajes recientes del chat. Revisa también el resumen de la misión:
cuenta la situación y puede citar fragmentos de la charla. Si algo no debe salir de
ella, dilo en la petición. En un chat privado o excluido del contexto futuro, AETHER
pide al modelo que lo cuente sin citas.

Para comprobar una cita, pide el original. La herramienta interna `conversation_recall` empieza en `offset: 0` y avanza por caracteres Unicode según `nextOffset` hasta `null`. `chat_history` sirve para una inspección más amplia. Si los originales no están completos, AETHER no debe afirmar que los recuperó todos ni delegar el conjunto como si estuviera íntegro. Acota la petición si es demasiado extensa. Una corrección posterior prevalece sobre el plan anterior.

## Qué viaja al cambiar de motor

Anthropic Messages y OpenAI Chat Completions pueden recibir mensajes anteriores en sus roles nativos. DeepSeek sin razonamiento extendido puede usar intercambios estructurados cuando están completos y caben. Para CLI, otras modalidades y recuperaciones explícitas puede usarse una proyección de texto. No equivale a importar el historial de una cuenta.

Los recibos de lectura aportan procedencia y resultado, no llamadas ejecutables. Las herramientas antiguas, los identificadores de terminal y las aprobaciones no se reactivan. Una imagen anterior tampoco se convierte en un adjunto nuevo. La [reanudación nativa](native-catch-up.md) puede ahorrar contexto si sigue siendo válida; la [memoria de proyecto](verifiable-memory.md) es independiente.

Código: [proyección](../src-tauri/src/aether/portable.rs), [reglas de persistencia](../src-tauri/src/assistant/engine.rs), [vínculo de sesión](../src-tauri/src/aether/chat_session.rs) y [selección de originales](../src-tauri/src/aether/recall.rs).
