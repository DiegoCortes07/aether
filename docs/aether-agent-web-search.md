# Pedir investigación web a un agente

Pide el tema y las fuentes en el mensaje inicial. Por ejemplo, **«Investiga sobre la Hackmas de fly.io y cita las bases oficiales»**. Revisa la política web en la tarjeta antes de aprobar la misión. Un plan del modelo, el historial o una cita del repositorio no conceden acceso.

## Qué autoriza la misión

- **Web: sí.** En «preguntar», una solicitud expresa de investigación pública ya autoriza esa tarea. «Siempre» permite consultar sin repetir esa solicitud. No compartas archivos, datos del proyecto ni credenciales.
- **Web: preguntar.** Si no está claro, como en «investiga este módulo», no se abre el puente. Para autorizar una búsqueda, formula una nueva misión con el tema público.
- **Web: no.** «Solo local», una negativa expresa, el modo plan y `AETHER_OFFLINE=1` prevalecen sobre la preferencia de búsqueda. Un encargo restringido a Git no concede acceso web.

## Cómo se entrega la herramienta

En misiones interactivas, Codex recibe su indicador de búsqueda nativa. Claude Code y OpenCode pueden recibir un servidor MCP temporal llamado `aether`. Solo ofrece `web_search` y `web_fetch`: en modo `auto`, AETHER prioriza la búsqueda nativa aislada del motor activo (Codex, Claude Code, AGY, OpenCode, OpenAI API o Anthropic API) y solo cae a Tavily/Exa si la búsqueda nativa no existe o falla; `web_fetch` lee una página HTTPS pública y devuelve evidencia con sus enlaces. No envía la clave de Tavily al agente. Se mantienen las aprobaciones y las demás herramientas del cliente. Si hay una configuración explícita de OpenCode incompatible, AETHER no la reemplaza.

Si no se autoriza la búsqueda, AETHER no abre el puente y desactiva la búsqueda nativa en Codex y las herramientas WebSearch y WebFetch en Claude. OpenCode recibe permisos de denegación para websearch, webfetch y codesearch. No se trata de una sandbox de red para procesos externos. Una CLI que ya está abierta no cambia sus propios permisos retroactivamente. El puente deja de atender al terminar la misión o si AETHER ya no puede autorizar consultas.

Los turnos del **chat** son distintos: solo se permiten las herramientas del catálogo de AETHER. El aislamiento de herramientas propias de la CLI en esos turnos evita ejecutar acciones fuera de los controles del chat. Las misiones interactivas no heredan esa restricción general.

## Si el agente no puede buscar

Otros clientes pueden no tener un adaptador de AETHER. Si no aparece una herramienta autorizada, el agente debe señalar la limitación y no intentar sortearla. Puedes buscar en el [chat de AETHER](aether-web-research.md) y compartir únicamente las fuentes que elijas. Los enlaces no se reenvían automáticamente.

- [Despacho y confirmación de misiones](aether-dispatch.md) · [Contenido del handoff](aether-handoffs.md)
