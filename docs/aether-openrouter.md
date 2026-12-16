# OpenRouter, Groq, Kimi, Z.ai y Gemini

Estas cinco rutas usan el cliente compatible con Chat Completions. **Debes seleccionar el motor y proporcionar un modelo.** No hay uno predeterminado, no se eligen con `auto` y no toman la clave de OpenAI.

## Ejemplo con OpenRouter

1. Escribe `/key openrouter` y guarda la clave en el campo oculto, o usa `OPENROUTER_API_KEY` antes de arrancar. Si existen ambas, prevalece la clave guardada en el sistema.
2. Escribe `/provider openrouter`.
3. Escribe `/model proveedor/modelo` sustituyendo el ejemplo por el identificador exacto de tu cuenta. También puedes definir `AETHER_OPENROUTER_MODEL`.
4. Prueba con una pregunta breve. Comprueba el destino y el informe de `/cost`. OpenRouter puede enrutar la petición a un tercero según su propia configuración.

## Sustituir el motor

El nombre de `/provider` es también el alias de `/key`. Para `kimi` también funciona `/key moonshot`. El nombre libre del modelo **no** cambia el servidor ni permite redirigir la credencial.

| Motor | Variable de la clave | Variable del modelo |
|---|---|---|
| `openrouter` | `OPENROUTER_API_KEY` | `AETHER_OPENROUTER_MODEL` |
| `groq` | `GROQ_API_KEY` | `AETHER_GROQ_MODEL` |
| `kimi` | `MOONSHOT_API_KEY` | `AETHER_KIMI_MODEL` |
| `zai` | `ZAI_API_KEY` | `AETHER_ZAI_MODEL` |
| `gemini` | `GEMINI_API_KEY` | `AETHER_GEMINI_MODEL` |

| Destino fijo de chat | Distinción útil |
|---|---|
| `https://openrouter.ai/api/v1/chat/completions` | OpenRouter, no OpenAI directo. |
| `https://api.groq.com/openai/v1/chat/completions` | Groq, con identificador de su catálogo. |
| `https://api.moonshot.ai/v1/chat/completions` | Kimi de Moonshot, no Kimi Code. |
| `https://api.z.ai/api/paas/v4/chat/completions` | API general de Z.ai, no el plan de programación. |
| `https://generativelanguage.googleapis.com/v1beta/openai/chat/completions` | Gemini compatible, no la CLI AGY. |

## Si falta la respuesta o el uso

- Un nombre aceptado por `/model` no demuestra que exista, que esté incluido en el plan o que acepte los campos del cliente.
- El cliente solicita respuesta en flujo y, cuando procede, `stream_options.include_usage`. No todos los servidores informan el uso. No se aplica una tabla local general de tarifas ni se envía un esfuerzo de razonamiento estándar.
- El cliente envía la clave únicamente a la URL fijada para esa ruta y no sigue redirecciones. Un [reintento de chat en otro motor](aether-providers.md) es una operación distinta, con sus propias credenciales.
- El texto de las rutas compatibles es [volátil](portable-conversation.md). Para tu propio servidor en bucle local hay un motor distinto: [`local`](aether-local-engine.md).

Código: [registro de destinos](../src-tauri/src/assistant/registry.rs), [cliente compatible](../src-tauri/src/assistant_compat.rs) y [credenciales](../src-tauri/src/assistant/api.rs).
