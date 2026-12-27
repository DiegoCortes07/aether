# OpenAI API: chat con clave propia

Usa `openai-api` para facturar las llamadas a tu cuenta de API. Si lo que tienes es una sesión de Codex, elige `/provider openai` y `/login openai`. Iniciar sesión en Codex no configura esta API.

## Configuración

1. Escribe `/key openai` (también `/key openai-api`). Introduce la clave **solo** en el campo oculto. Como alternativa, define `OPENAI_API_KEY` en el entorno antes de abrir Aether. Una clave guardada en el sistema tiene prioridad.
2. Selecciona `/provider openai-api`. Abre `/model` o configura `AETHER_OPENAI_MODEL` para el arranque. Si no indicas un modelo se usa el del catálogo.
3. Consulta `/effort` si necesitas cambiar el esfuerzo. Por ejemplo, el catálogo de esta versión asigna `low` a `gpt-6.1-sol`. El cliente lo transmite como `reasoning.effort` en Responses y `reasoning_effort` en Chat Completions cuando procede.
4. Prueba con una pregunta sin información sensible. Mira el motor que respondió y `/usage`: el coste estimado necesita tanto tokens como tarifa conocida.

## Qué petición se hace

- **Chat con herramientas nativas:** usa `https://api.openai.com/v1/responses` con `store: false`. Para continuar el mismo turno, Aether incluye el razonamiento cifrado y empareja cada llamada con su resultado. No guarda esa continuación como sesión del proveedor.
- **Chat de texto sin el motor nativo:** usa `https://api.openai.com/v1/chat/completions`. El modelo no puede sustituir las direcciones. Ninguna de las dos rutas crea una sesión de Codex.
- **Investigación:** la [búsqueda nativa](aether-web-research.md) usa Responses en un turno aislado, sin una confirmación adicional ni acceso a las herramientas locales.
- **Imágenes:** comprueba el modelo y el destinatario que muestra [`/vision`](aether-images.md). Una clave válida no garantiza acceso a todos los modelos ni a todas sus funciones.

Si el modelo se rechaza, vuelve a `/model` y comprueba el acceso de esa cuenta. Si cambia el destino del turno, revisa las [alternativas del motor](aether-providers.md). El texto se puede conservar en un [chat identificado de la TUI](portable-conversation.md); no se reanuda mediante un identificador de sesión del proveedor.

Código: [cliente de OpenAI](../src-tauri/src/assistant_openai_api.rs), [configuración](../src-tauri/src/assistant/api.rs), [modelos](../src-tauri/src/assistant/models.rs) y [tarifas](../src-tauri/src/assistant/pricing.rs).
