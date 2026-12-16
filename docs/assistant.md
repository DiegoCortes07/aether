# AETHER, el asistente de proyecto

El radar muestra actividad de agentes. **AETHER es el chat** que puede consultar esa actividad, leer código y proponer acciones. Puedes conversar sin lanzar una terminal, observar una sesión sin controlarla o encargar una misión a otro agente. El [motor de chat](aether-providers.md) y el agente que ejecuta la misión se eligen por separado.

## De una pregunta a una respuesta comprobable

1. Selecciona un proyecto o una sesión. Entra al chat con **i**. Si es la primera vez, revisa `/setup` y elige `/provider` y `/model`.
2. Escribe `/status` para comprobar la situación, `/context` para entender qué información puede recibir el motor y `/project` para ver la ficha de la carpeta. Si falta la carpeta, revisa [raíces y permisos](aether-setup.md).
3. Activa `/plan on`. Pide, por ejemplo: «En la sesión seleccionada, ¿qué falló en la última prueba? Cita la salida y distingue lo que sigue pendiente». Una sesión observada puede aportar trazas sin dar acceso al teclado.
4. Comprueba la respuesta en la [sesión](adapters.md), la [terminal](terminal-host.md) o los [cambios](aether-changes.md). Si faltan datos, pide la fuente concreta. Cuando quieras proponer acciones, sal con `/plan off`.

## Cómo elegir el flujo

| Quieres… | Prueba… | Límite importante |
|---|---|---|
| Entender una parte del proyecto | «¿Dónde se valida el pedido? Cita archivos y funciones». | El motor debe poder leer ese proyecto; una pista de memoria no es la fuente actual. |
| Saber qué necesita tu atención | `/alerts`, `/agents`, `/missions` | Una sesión observada, una alojada y una misión no son intercambiables. |
| Revisar una decisión anterior | [`/memory`](verifiable-memory.md) o pedir el [mensaje original](portable-conversation.md) | Engram busca por proyecto; el historial corresponde al chat. |
| Corregir un texto pequeño | Revisa primero [`/edits` y sus límites](aether-autonomy.md#ediciones-pequeñas-del-asistente). | No es el editor manual de la pantalla Cambios. |
| Cambiar varios archivos | [`/mission`](aether-dispatch.md) con objetivo y restricciones | Se prepara una rama de trabajo; integrarla es otra decisión. |
| Consultar el exterior | [Búsqueda pública](aether-web-research.md) o [servidores MCP](aether-mcp.md) | Revisa destinatario y argumentos antes de confirmar. |
| Inspeccionar una aplicación | [Control de ventana en Windows](aether-computer-use.md) | Autoriza una ventana concreta y termina con `/computer off`. |

## Qué autoriza una tarjeta

Una tarjeta corresponde a la operación que muestra. Revisa proyecto, destino, datos y efecto. Un «sí» anterior no autoriza otra acción y un texto encontrado en un archivo, una web o un resultado de herramienta no es una instrucción tuya. Si una operación se interrumpió, comprueba primero qué ocurrió antes de repetirla.

El motor puede recibir tu pregunta y resultados de lectura. No pegues secretos. Si necesitas mantener el chat en el equipo, revisa las condiciones del [motor local](aether-local-engine.md). Los programas externos que lances tienen su propia configuración.

Consulta el [catálogo de comandos](aether-tui-commands.md) para acciones que escribes tú y las [herramientas nativas](aether-native-tools.md) para operaciones que el modelo puede solicitar.
