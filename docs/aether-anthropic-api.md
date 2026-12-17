# Anthropic API: Messages con clave propia

`anthropic-api` usa la API de Anthropic, con su propia facturación. Si prefieres la sesión de Claude Code ya iniciada, usa `/provider claude`. No necesitas instalar Claude Code para usar Messages.

## Configuración

1. Escribe `/key anthropic`. También se admiten `/key anthropic-api` y `/key claude`; los tres guardan una **clave de API**, no una sesión de CLI. Introduce el valor en el campo oculto, nunca como mensaje.
2. Si prefieres una variable de entorno, define `ANTHROPIC_API_KEY` antes de iniciar Aether. Tiene prioridad la clave guardada en el sistema.
3. Selecciona `/provider anthropic-api`. Abre `/model` o indica `AETHER_ANTHROPIC_MODEL` en el entorno. En ausencia de selección se usa el catálogo.
4. Ajusta `/effort` solo si el modelo lo ofrece. En el catálogo de esta versión, Claude Opus 5.5 parte de `medium` y Sonnet 5.5 de `high`. El cliente usa `output_config.effort` cuando corresponde.

## Mensajes, caché y uso

El chat va a `https://api.anthropic.com/v1/messages`. El cliente puede marcar el prefijo estable de reglas para caché efímera. No significa que la petición haya usado caché: consulta las cifras devueltas en `/cost`. Lectura, escritura y generación no tienen por qué costar lo mismo. Un precio desconocido no es un precio de cero.

Si la conexión se corta antes de recibir texto, AETHER reintenta **la misma petición** hasta dos veces, con esperas breves y crecientes. Si ya ejecutó una herramienta, reutiliza el resultado sin repetir la acción. No reintenta después de mostrar texto ni ante errores de autenticación o límites de generación. Puedes cancelar durante la espera.

Comprueba el modelo de [visión](aether-images.md) antes de adjuntar imágenes. Para buscar fuentes, el flujo de [investigación web](aether-web-research.md) requiere su propia petición y autorización; no es una herramienta web abierta en cada turno.

El texto se puede guardar localmente en un [chat identificado](portable-conversation.md). No hay un hilo de Claude Code que puedas reabrir a partir de la clave. Si el motor que responde no coincide con la selección, revisa las [reglas de alternativa](aether-providers.md).

Código: [cliente de Anthropic](../src-tauri/src/assistant_anthropic_api.rs), [configuración](../src-tauri/src/assistant/api.rs), [catálogo](../src-tauri/src/assistant/models.rs) y [tarifas](../src-tauri/src/assistant/pricing.rs).
