# Arquitectura de Aether

Aether tiene **tres responsabilidades distintas**. El observador recoge actividad, el host mantiene procesos interactivos y la TUI presenta el radar y ejecuta el asistente AETHER. Una sesión que aparece en el radar no necesariamente tiene una terminal controlable. Cerrar la interfaz tampoco implica terminar el trabajo.

Si quieres usar el programa, empieza por [instalación](installation.md) o [primera sesión](aether-setup.md). Esta guía ayuda a localizar una función, seguir sus datos y entender qué comprobar cuando falla.

## Procesos y límites

```text
CLI externas ── registros, hooks y uso ──► observador ── eventos y cuotas ──► TUI
                                                │         canal local        │
                                                ▼                            │
                                          radar_memory.db ◄─────────────────┤
                                                                             │
CLI alojadas ◄── PTY o ConPTY ──► host de terminales ◄── cliente local ──────┤
                                                                             │
                   modelos CLI, API o local ◄── adaptadores ◄── AETHER ◄─────┘
                                                                  │
                                                 herramientas autorizadas
                                                 Git · archivos · MCP · memoria
```

Las flechas muestran flujos principales. Una CLI alojada puede producir también registros que el observador descubre por separado. La aplicación relaciona las identidades cuando hay evidencia; no duplica automáticamente una terminal por cada evento.

| Entrada | Responsabilidad | Código |
|---|---|---|
| `aether` | Lanzador npm. Resuelve plataforma y versión, localiza los binarios y pasa las rutas de los recursos de Claude. | [`aether.js`](../npm/aether/bin/aether.js) |
| `aether-tui` | Cliente de terminal Rust (Ratatui y Crossterm). Procesa argumentos auxiliares antes de ocupar la consola. | [Entrada](../src-tauri/src/bin/aether-tui.rs) · [Despacho](../src-tauri/src/lib.rs) · [Bucle](../src-tauri/src/tui.rs) |
| `aether-observer` / modo `--observer` | Captura compartida sin interfaz, almacenamiento y distribución de eventos. | [CLI](../src-tauri/src/observer/cli.rs) · [Proceso](../src-tauri/src/observer/headless.rs) |
| Modo `--terminal-host` | Dueño de las pseudoterminales, la entrada y la salida de los procesos alojados. | [Host](../src-tauri/src/terminal/host.rs) · [Protocolo](../src-tauri/src/terminal/protocol.rs) |
| `agent-radar-history` | Consulta archivos de sesiones con raíz y fuente explícitas; no arranca el radar ni consulta su base. | [Contrato CLI](../src-tauri/src/history_cli.rs) · [Ejemplos](history-cli.md) |
| `aether-worktrees` | Crate independiente y biblioteca compartida para Git, planes, comprobaciones y coordinación de recursos. | [Crate](../crates/aether-worktrees/) · [CLI](../crates/aether-worktrees/src/cli.rs) |
| `aether-desktop` | Crate del control del escritorio: ojos, manos y bucle, sin saber quién lo usa. [`pilot`](../src-tauri/src/aether/pilot/mod.rs) decide quién y durante cuánto. | [Crate](../crates/aether-desktop/src/lib.rs) · [Guía](aether-desktop.md) |
| `aether-agy-statusline` | Recibe datos de AGY si el usuario conecta la barra. No es un segundo observador. | [Entrada](../src-tauri/src/bin/aether-agy-statusline.rs) · [Cuotas](agy-gui-probe-windows.md) |

`src-tauri/` conserva el nombre histórico, pero [`Cargo.toml`](../src-tauri/Cargo.toml) define la biblioteca Rust `agent_radar_lib` y el binario predeterminado `aether-tui`. No hay que instalar un frontend de escritorio. Los nombres `agent-radar`, `dev.diegocortes.agentradar` y `aether-radar` también aparecen en rutas o credenciales ya existentes: no los sustituyas por `aether` al diagnosticar una instalación.

### Comandos de usuario y procesos auxiliares

En [instalación](installation.md#equivalencias-de-comandos) tienes las equivalencias para `--setup`, `--observer-stop` y `--agy-quota status`. Son distintas de los [comandos del chat](aether-tui-commands.md). El [despachador](../src-tauri/src/lib.rs) también reconoce modos internos que Aether invoca cuando necesita otro proceso:

- `--observer` y `--terminal-host` mantienen servicios locales fuera de la interfaz.
- `--mcp-bridge` y `--mcp-serve` transportan llamadas de herramientas. Para configurar un servidor tuyo usa [`mcp-servers.json`](aether-mcp.md), no estos modos.
- `--pick-images` participa en la selección de adjuntos; `--computer-worker` aísla la interacción con una ventana en Windows.
- `--desktop-worker` es el proceso con las manos del [control del escritorio](aether-desktop.md); `--computer-mcp`, el servidor MCP que lo ofrece a otros agentes.

Estos modos dependen del entorno y del protocolo que prepara el proceso padre. No forman parte de los pasos manuales de inicio.

## Del agente al radar

1. **Inicio.** [El cliente](../src-tauri/src/tui/observer.rs) intenta unirse al observador de la raíz de datos o iniciarlo. Distingue una instancia existente, un nuevo proceso y un fallo de inicio. Si no conecta, no se convierte en un segundo capturador; sigue intentando obtener la vista.
2. **Captura.** Los lectores interpretan formatos locales de Claude, Codex, Pi, AGY y OpenCode. El [recolector HTTP](../src-tauri/src/collector.rs) usa `127.0.0.1:47821` de forma predeterminada: `/hooks/claude` recibe eventos, `/usage/claude` recibe la barra de uso y `/hooks/pi-live` recibe eventos de Gentle Shell cuando el receptor está conectado. Consulta [fuentes y cobertura](adapters.md).
3. **Modelo común.** [`AgentEvent`](../src-tauri/src/model.rs) combina identificador, agente, sesión, padre opcional, proyecto, instante y clase de evento, con modelo, esfuerzo, herramienta, texto o consumo si están disponibles. El identificador de sesión de una CLI no es el del proceso alojado ni el de una misión.
4. **Ventana reciente.** El observador mantiene un [búfer de eventos](../src-tauri/src/store.rs) de 5.000 entradas y un almacén de uso. La TUI refleja los datos por el canal local del observador. Las lagunas de cobertura y los cursores antiguos importan: no hay garantía de transcripción completa. El saldo de DeepSeek tiene su [propia ruta de consulta](../src-tauri/src/deepseek_balance.rs).
5. **Evidencia duradera.** [`Memory::observe`](../src-tauri/src/persistence.rs) recuerda metadatos. [`agent_feed`](../src-tauri/src/agent_feed.rs) incorpora por páginas datos de herramientas acotados y enmascarados. Ni el búfer ni el resumen de actividad sustituyen el historial original. Los errores de persistencia de observación se contabilizan sin bloquear la entrada de eventos.
6. **Presentación.** [El radar](../src-tauri/src/tui/radar.rs), los detalles, la bandeja y el chat consumen esa evidencia de formas distintas. Un fin de turno no es un código de salida ni acredita que se cumplieran los requisitos. [Cómo se interpreta el fin de tarea](fin-real-de-tarea.md).

**Ejemplo de diagnóstico:** si Aether ve al agente y sus herramientas pero no permite escribirle, busca primero si existe una sesión alojada vinculada. Si existe y sigue viva, revisa la conexión al host. Si no existe, el problema no es necesariamente de captura: el agente puede haberse iniciado en otra terminal.

## De la TUI a una respuesta

1. [El manejo de teclas](../src-tauri/src/tui/keys.rs) distingue navegación, escritura, selectores, confirmaciones y terminal adjunta. [Los comandos registrados](../src-tauri/src/tui/commands.rs) los interpreta la TUI; no todos generan una petición a un modelo.
2. [El asistente de la TUI](../src-tauri/src/tui/assistant.rs) conecta el motor con la base compartida, las observaciones y `TerminalClient`. Para el chat necesita una base disponible. La lista de programas iniciables y la lista de sesiones que ya se ejecutan no son lo mismo.
3. [`Aether::say`](../src-tauri/src/aether.rs) recibe el turno. Las rutas locales pueden resolver peticiones directamente. Para una consulta al modelo, el contexto se compone con el destino, la conversación y evidencia pertinente. [`world`](../src-tauri/src/aether/world.rs), [`thread`](../src-tauri/src/aether/thread.rs) y [`portable`](../src-tauri/src/aether/portable.rs) separan lo observado, el proyecto al que se refiere la pregunta y lo que puede viajar al motor.
4. [El registro](../src-tauri/src/assistant/registry.rs) describe los motores y [la selección](../src-tauri/src/assistant/engine.rs) aplica preferencias y disponibilidad. Los módulos `assistant_*` implementan los transportes. El chat puede usar llamadas nativas o interpretar una respuesta estructurada; ambos caminos pasan por los controles de AETHER.
5. [El catálogo nativo](../src-tauri/src/aether/native_tools.rs) se construye con las reglas y capacidades del turno. [El puente MCP](../src-tauri/src/aether/mcp_bridge.rs) comunica una CLI con AETHER; es independiente de los [servidores MCP externos](aether-mcp.md) que Aether abre como cliente. Ni el modelo ni un servidor externo confirman por el usuario.
6. El resultado se muestra en el chat y, si la conversación se guarda, se incorpora al historial con su ámbito. La continuidad de un proveedor no reutiliza una autorización anterior: [el permiso de una invocación](../src-tauri/src/aether/lease.rs) y [el cursor de la sesión](../src-tauri/src/aether/chat_session.rs) tienen vidas diferentes.

Para seguir un turno concreto: [herramientas por tipo](aether-native-tools.md) · [modelos y claves](aether-providers.md) · [permisos](aether-autonomy.md) · [contexto entre motores](portable-conversation.md).

## Del encargo a una rama

| Etapa | Qué conserva o valida Aether | Referencia |
|---|---|---|
| Selección | Repositorio, programa disponible, modelo o perfil, petición y restricciones. | [Enrutamiento](aether-agent-routing-decisions.md) |
| Propuesta | Objetivo, carpeta y alcance. El proyecto de origen aporta una revisión Git; los cambios sin commit no forman parte de esa revisión. | [Despacho](aether-dispatch.md) |
| Lanzamiento | El agente recibe el encargo y su directorio. Para una misión Git se usa un worktree; un lanzamiento directo no tiene ese aislamiento. | [Handoff](aether-handoffs.md) · [Host](terminal-host.md) |
| Seguimiento | Estado del agente, mensajes, cambios y evidencia de verificación. La presencia de una rama no implica que esté lista. | [Cambios](aether-changes.md) · [Comparación](aether-comparison.md) |
| Integración | El plan es distinto de su aplicación. Importan la base, el estado real de los árboles y los conflictos. Publicar es otra operación. | [Worktrees](aether-worktrees.md) · [Coordinador](global-test-coordinator.md) |

Un Git worktree aísla los archivos de trabajo, **no** encierra al agente en una máquina virtual. Las CLI que ejecutes conservan su propio modelo de permisos. Los procesos que ejecutan pruebas de un proyecto ejecutan también el código de ese proyecto.

## Datos locales

[`platform_paths.rs`](../src-tauri/src/platform_paths.rs) calcula estas ubicaciones. En Linux se usa la alternativa indicada cuando la variable XDG no es absoluta, está vacía o falta.

| Área | Windows | Linux |
|---|---|---|
| Datos del usuario | `%APPDATA%\dev.diegocortes.agentradar` | `$XDG_DATA_HOME/aether` o `~/.local/share/aether` |
| Estado de esta máquina | `%LOCALAPPDATA%\agent-radar` | `$XDG_STATE_HOME/aether` o `~/.local/state/aether` |
| Comunicación local del observador | Tubería con nombre y estado local | `$XDG_RUNTIME_DIR/aether` o la carpeta de estado |
| Claves que guardas con `/key` | Administrador de credenciales | Secret Service de la sesión, si está disponible |

Dentro de **datos**:

- `radar_memory.db` contiene tablas para proyectos, sesiones, auditoría, preferencias, conversaciones, ramas de chat, resúmenes, raíces de trabajo, misiones e integraciones en espera. `aether_conversations` identifica las conversaciones de la TUI y `aether_conversation_turns` guarda turnos. La tabla histórica `aether_turns` no es la conversación actual de la TUI.
- `deferred/<id>.lock` indica que una ventana abierta atiende esa integración en espera. El sistema lo libera al cerrarla.
- `tui-settings.json` conserva preferencias de la interfaz. `mcp-servers.json` es la configuración opcional de programas MCP. `prompts/` y `commands/` contienen [plantillas del usuario](aether-tui-commands.md); `exports/` contiene exportaciones y `pastes/` puede contener material pegado.
- El [esquema de persistencia](../src-tauri/src/persistence.rs) separa metadatos observados, evidencia de herramientas e historial de chat. No asumas que la base solo contiene nombres de archivos: lo que envíes al asistente puede aparecer como contenido de conversación.

Dentro de **estado** se encuentran, entre otros, `terminal-host/host.json`, datos de lanzamiento, los encargos en `aether/handoffs/` y el registro de comprobación de actualizaciones del lanzador npm. Las transcripciones de las CLI, los repositorios, sus worktrees y la memoria externa de Engram tienen ubicaciones y ciclos de vida independientes.

**Antes de compartir un diagnóstico**, retira tokens, referencias de cuentas, rutas privadas, texto de conversaciones y nombres de proyectos. No adjuntes la base, el estado del host ni una carpeta de credenciales. Para una copia de seguridad coherente, deja de escribir en la base antes de copiarla y conserva sus archivos auxiliares de SQLite si existen. Desinstalar los binarios no equivale a borrar estas fuentes.

## Dónde trabajar en el repositorio

| Si el cambio toca… | Empieza por… |
|---|---|
| Arranque, primera configuración o claves | [`setup.rs`](../src-tauri/src/setup.rs) y [`setup/`](../src-tauri/src/setup/) |
| Interfaz, controles, accesibilidad de terminal | [`tui/`](../src-tauri/src/tui/) y [comandos](aether-tui-commands.md) |
| Lectores y sesiones | [`adapters/`](../src-tauri/src/adapters/), [`observer/`](../src-tauri/src/observer/), [`session_timeline/`](../src-tauri/src/session_timeline/) |
| Respuestas, continuidad o herramientas | [`assistant/`](../src-tauri/src/assistant/), [`aether/`](../src-tauri/src/aether/), [`mcp/`](../src-tauri/src/mcp/) |
| Imágenes, voz, navegación o pruebas asistidas | [Adjuntos](../src-tauri/src/tui/attachments/) · [Voz](../src-tauri/src/voice/) · [Investigación](../src-tauri/src/web_research/) · [Pruebas en vivo](../src-tauri/src/live_test/) |
| Distribución, automatización o rendimiento | [`npm/`](../npm/), [`scripts/`](../scripts/), [flujos de CI](../.github/workflows/), [guía de desarrollo](development.md) |

Sigue el punto de entrada hasta su consumidor. La presencia de un módulo, una opción guardada o una prueba experimental no prueba que exista una pantalla, un comando o una integración en producción.

[Índice de documentación](README.md)
