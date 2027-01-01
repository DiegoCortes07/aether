# Manual de Aether

Aether se usa desde una terminal. El **radar** observa sesiones, el **chat de AETHER** responde y solicita herramientas, y una **misión** encarga trabajo a un agente en un repositorio. Puedes usar las tres funciones o solo la que necesites.

[Presentación](../README.md) · [Instalar](installation.md) · [Primera configuración](aether-setup.md) · [Comandos del chat](aether-tui-commands.md) · [Arquitectura](ARCHITECTURE.md)

## Por dónde empezar

| Quiero… | Recorrido |
|---|---|
| Ver qué hacen mis agentes | [Conectar las fuentes](aether-setup.md#integraciones-de-observación) → [leer el radar](aether-tui.md) → [interpretar el estado](fin-real-de-tarea.md) |
| Consultar código sin modificarlo | [Elegir motor](aether-providers.md) → [seleccionar carpeta](aether-setup.md#autorizar-la-carpeta-adecuada) → [revisar permisos](aether-autonomy.md) |
| Que Aether use mis programas | [Pedirle que use el computador](aether-desktop.md) → [hablarle](aether-voz.md) |
| Lanzar un agente en el PC o en una VM | [Proponer una misión](aether-dispatch.md) → [elegir destino](compute/launch-location.md) → [revisar modelo, opciones y confirmación](launch-picker.md) |
| Consultar mis máquinas sin lanzar trabajo | [`/equipos`: datos guardados](compute/equipos.md) · [`/nube`: estado actual y trabajos](compute/ask.md#cómo-está-la-máquina) · [**F8**: uso de recursos](compute/ask.md#verlo-en-pantalla) |
| Revisar un cambio antes de integrarlo | [Leer el encargo](aether-handoffs.md) → [revisar cambios](aether-changes.md) → [comparar e integrar ramas](aether-worktrees.md) |
| Investigar un problema de instalación | [Identificar el ejecutable](installation.md#equivalencias-de-comandos) → [diagnosticar el entorno](aether-setup.md) → [localizar los datos](ARCHITECTURE.md#datos-locales) |

Los ejemplos que empiezan por `aether` o `aether-tui` se ejecutan en la terminal del sistema. Los [comandos de Aether](aether-tui-commands.md) que empiezan por `/` se escriben **en el chat**. En cambio, [`/swarm` y `/ultracode`](launch-picker.md#modos-de-despacho) son opciones del agente: márcalas en el selector con **M**. Una línea que empieces tecleando `!` en el compositor ejecuta una orden local, no pregunta al modelo.

## Instalar y operar la interfaz

- [Instalar, actualizar o retirar Aether](installation.md): npm, ejecutables de GitHub, Windows, Linux, WSL y código fuente.
- [Primera configuración](aether-setup.md): asistente, sesiones de CLI, raíces, permisos, eventos de Claude Code y cuotas de AGY.
- [Navegación y atajos](aether-tui.md): foco, radar, teclado y salida. [Diseños Órbita, Horizonte y Colonia y sus temas](aether-designs.md), [columnas de Riel](aether-columns.md) e [inspector Órbita](aether-orbit.md).
- [Referencia de comandos](aether-tui-commands.md): incluye [plantillas y comandos propios](aether-tui-commands.md#plantillas-y-comandos-propios) y [presupuestos](aether-tui-commands.md#presupuestos-y-avisos).
- [Leer, buscar y citar mensajes](chat-reading.md), [inspeccionar código](aether-code-reader.md) y [usar voz en Windows](aether-voz.md).

## Observar y controlar agentes

- [Cobertura por agente](adapters.md): fuentes, observador, actividad, subagentes, notificaciones y cuotas. [Cuota de AGY en Windows](agy-gui-probe-windows.md).
- [Terminales alojadas](terminal-host.md): abrir, separar, volver a conectar o detener un proceso. Una sesión externa visible en el radar no da control de su teclado.
- [Consultar una VM](compute/ask.md#elegir-cómo-consultar): distinguir una medición reciente de una guardada, [abrir la terminal de un agente remoto](compute/ask.md#entrar-en-la-terminal) o [recuperar el contacto](compute/lost-contact.md) sin repetir el encargo.
- [Historial desde la línea de comandos](history-cli.md): consultar archivos locales y paginar resultados.
- [Cuándo ha terminado una tarea](fin-real-de-tarea.md) y [cómo ocultar o quitar agentes del radar](aether-agent-visibility.md).

## Configurar el chat y sus herramientas

| Tema | Guías |
|---|---|
| Motor, modelo, esfuerzo, credenciales y gasto | [Todos los motores y el orden de `auto`](aether-providers.md) · [Asistente de proyecto](assistant.md) |
| API con cuenta propia | [Anthropic](aether-anthropic-api.md) · [OpenAI](aether-openai-api.md) · [OpenRouter, Groq, Kimi, Z.ai y Gemini](aether-openrouter.md) |
| Servidor en el equipo | [Motor local compatible](aether-local-engine.md) |
| Datos que recibe el modelo | [Imágenes y lectores](aether-images.md) · [PDF, Word y hojas de cálculo](aether-documents.md) · [Investigación web](aether-web-research.md) · [Salida a internet: diagnóstico y diseño](aether-internet-access.md) |
| Acciones permitidas | [Autonomía y ediciones pequeñas](aether-autonomy.md) · [Catálogo de herramientas nativas](aether-native-tools.md) |
| Integraciones opcionales | [Servidores MCP](aether-mcp.md) · [Control del computador en tiempo real](aether-desktop.md) · [Control de una sola ventana en Windows](aether-computer-use.md) · [Diseño y visión de Computer Use](computer-use-en-aether.md) |

## Historial y memoria

- [Cambiar de motor sin perder el hilo](portable-conversation.md): qué texto se guarda, qué queda en RAM y cómo pedir el original.
- [Ramas de conversación](chat-branches.md): explorar, bifurcar o clonar un chat. No son ramas de Git.
- [Reanudación de sesiones nativas](native-catch-up.md): cuándo se reutiliza contexto de una CLI.
- [Compactación local y manual](chat-compaction.md) frente a [síntesis opcional con IA](semantic-compact.md).
- [Memoria verificable y Engram](verifiable-memory.md): contrastar un recuerdo, consultar por proyecto y guardar una decisión.

## Misiones, cambios e integración

- [Encargos que llegan solos hasta el final](aether-encargos.md): varios agentes, integración, pruebas y compilación, también con la ventana cerrada.
- [Despachar y seguir misiones](aether-dispatch.md): tareas, preguntas de seguimiento, colas, secuencias de pasos y recuperación.
- [Pantalla de inicio](launch-picker.md): opciones por agente, qué autoriza **Enter** y [por qué a veces solo aparece el selector local](compute/launch-location.md#si-no-aparece-máquina-virtual).
- [Cómo se recomienda un agente](aether-agent-routing-decisions.md), [perfiles de Gentle Shell](aether-gentle-shell-profiles.md) y [contenido del encargo o handoff](aether-handoffs.md).
- [Pedir a un agente que investigue en la web](aether-agent-web-search.md) o [comparar dos misiones](aether-comparison.md).
- [Examinar diferencias y editar archivos](aether-changes.md), [observar pruebas en vivo](aether-live-test.md) y [consultar PR y CI de GitHub](aether-github-ci.md).
- [Worktrees y ramas](aether-worktrees.md): consultar el estado, configurar verificaciones y distinguir el plan de integración de su aplicación.

## Verificación y desarrollo

- [Aether Compute](compute/README.md): [pedir en el chat](compute/ask.md) que tu máquina compile o que un agente trabaje en ella, probar en Windows y Linux, y recoger resultados. [Alcance y pilotos pendientes](compute/pilots.md).

- [Arquitectura y datos locales](ARCHITECTURE.md): procesos, flujos, privacidad y mapa de módulos.
- [Trabajar en el repositorio](development.md): entorno, scripts, pruebas, datos de ejemplo y distribución. [Reducir tiempos de compilación](build-speed.md).
- [Verificación focalizada](focused-verification.md) y [coordinación de recursos](global-test-coordinator.md): [panel](coordinator-panel.md) y [perfiles](coordinator-profiles.md).
- [Benchmarks de tus respuestas](aether-benchmarks.md): rapidez, coste, tokens y detalle por modelo, agente y proveedor.
- [Comparar respuestas ya capturadas](aether-compare.md), [evaluar herramientas y rendimiento](perf/aether-native-eval.md) y [comparar preguntas de seguimiento](perf/grounded-followups.md).

**Si solo quieres inspeccionar:** listar un plan no equivale a ejecutarlo. Incluso la verificación llamada `quick` puede compilar según el proyecto. Revisa los pasos configurados antes de iniciar una comprobación.

### Recursos que usa el programa

Los archivos JSON no son propuestas de diseño. [Eventos de Claude](claude-code-hooks.json) y [barra de estado](claude-statusline.json) son plantillas de configuración. Las baterías [nativa](perf/aether-native-battery.json), [en vivo](perf/aether-live-battery.json) y [MCP](perf/aether-mcp-spike-battery.json) contienen casos para las evaluaciones correspondientes. Consulta la guía de cada flujo antes de usarlos.
