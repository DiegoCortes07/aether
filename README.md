# Aether

**Aether reúne en una terminal las sesiones de tus agentes de programación.** Desde el radar puedes ver qué proyecto atiende cada agente, cuál necesita respuesta y qué archivos cambió. Desde el chat de **AETHER**, el asistente integrado, puedes consultar el código, encargar trabajo en ramas aisladas y revisar el resultado antes de integrarlo.

Funciona con **Claude Code, Codex CLI, OpenCode, Antigravity CLI (`agy`) y Gentle Shell**. Puedes observar una sesión externa sin alojarla, abrir una terminal que Aether sí controla o usar solo el chat. No hace falta instalar los cinco agentes.

[Ver la presentación en vídeo](assets/aether-presentacion.mp4) · [Manual por tareas](docs/README.md) · [Comandos y ejemplos](docs/aether-tui-commands.md) · [Arquitectura](docs/ARCHITECTURE.md)

https://github.com/user-attachments/assets/5b6e4d8b-7919-4ce4-852f-79db60187d8c

## Instalación

El proyecto empaqueta **Windows x64** y **Linux x64 con glibc 2.35 o posterior** (incluido WSL2 con una distribución compatible). No hay paquete de esta distribución para macOS, ARM64 o Linux con musl. El producto es una interfaz de terminal (TUI); no necesitas una aplicación gráfica de Tauri.

### Con npm

Usa Node.js 18 o posterior de 64 bits. Comprueba que haya una versión publicada en el registro que utilizas:

```sh
npm view @diegocortes07/aether version
```

Si devuelve una versión, instala el paquete **con sus dependencias opcionales** y abre el asistente:

```sh
npm install -g @diegocortes07/aether
aether --version
aether setup
```

El asistente te ofrece abrir Aether al terminar. Para volver a entrar, ejecuta `aether`. Si npm no encuentra el paquete, usa los [ejecutables de una versión](#sin-npm) o [compila desde el repositorio](#desarrollo-desde-el-código-fuente). Una versión etiquetada en GitHub no significa que se haya publicado en npm.

### Sin npm

En [Releases](https://github.com/DiegoCortes07/aether/releases) busca los **cinco ejecutables de la misma versión**: `aether-tui`, `aether-observer`, `agent-radar-history`, `aether-worktrees` y `aether-agy-statusline`. Descarga los archivos `.exe` para Windows o los que no llevan extensión para Linux. Guárdalos juntos y abre una terminal en esa carpeta.

| Sistema | Primera configuración | Abrir después |
|---|---|---|
| Windows (PowerShell) | `.\aether-tui.exe --setup` | `.\aether-tui.exe` |
| Linux | Primero `chmod +x aether-tui aether-observer agent-radar-history aether-worktrees aether-agy-statusline`; luego `./aether-tui --setup` | `./aether-tui` |

El comando corto `aether` lo instala npm, no los ejecutables sueltos. En la [guía de instalación](docs/installation.md) están las equivalencias, la comprobación de archivos, las actualizaciones y la solución de problemas en Linux, WSL y Windows.

## Primera sesión

1. **Comprueba tu entorno.** Dentro de la interfaz, abre el chat y escribe `/setup`. Muestra el diagnóstico y los pasos disponibles; no repite el asistente interactivo. `?` o **F1** abre la ayuda desde el radar.
2. **Elige quién responde.** Si ya iniciaste sesión en Codex, prueba `/provider openai`; si usas Claude Code, `/provider claude`. Son sesiones de CLI. `openai-api` y `anthropic-api` son alternativas distintas, con clave y facturación propias. Usa `/model` y `/status` para revisar la selección. También puedes [conectar un modelo local](docs/aether-local-engine.md).
3. **Delimita la carpeta.** Consulta `/roots`. Si tu proyecto no está bajo una raíz reconocida, indica una carpeta de proyectos concreta, por ejemplo `/roots add C:\Proyectos` o `/roots add /home/ana/proyectos`. Sustituye la ruta y revisa la confirmación. No autorices tu perfil completo.
4. **Prueba primero una lectura.** Pide: «En el proyecto tienda, ¿dónde se valida un pedido? Cita los archivos y explica qué pruebas lo cubren». Si hay varios destinos, elige el que corresponda.
5. **Propón una misión.** En un repositorio Git con al menos un commit, escribe `/mission tienda Documenta cómo validar un pedido`. Sustituye `tienda` por tu proyecto. En la [pantalla de inicio](docs/launch-picker.md), revisa destino, agente, modelo, carpeta y commit. **Enter sigue** avanza; **Enter lanza** acepta el encargo sin otro «sí».
6. **Revisa el resultado.** Selecciona el agente en el radar y pulsa **h** para leer el encargo. En una misión local, busca el identificador con `/missions` y consulta `/diff <misión>` sin integrar nada. Si elegiste [**Máquina virtual**](docs/compute/launch-location.md), usa [`/nube`](docs/compute/ask.md#cómo-está-la-máquina) para ver los trabajos del proyecto.

Consulta [configuración y permisos iniciales](docs/aether-setup.md) y el [recorrido de la interfaz](docs/aether-tui.md). Si solo quieres ver sesiones, puedes empezar sin configurar un motor de chat.

## Qué puedes hacer

| Objetivo | Por dónde empezar |
|---|---|
| Ver proyectos, agentes, subagentes, actividad, avisos y cuotas | [Cobertura por agente](docs/adapters.md) · [Terminales alojadas](docs/terminal-host.md) · [Historial local](docs/history-cli.md) |
| Elegir motor, modelo y esfuerzo; entender uso y coste | [Motores y credenciales](docs/aether-providers.md) · [Continuidad entre motores](docs/portable-conversation.md) |
| Volver a una conversación, citar una respuesta o probar otra dirección | [Leer el chat](docs/chat-reading.md) · [Ramas de conversación](docs/chat-branches.md) · [Memoria](docs/verifiable-memory.md) |
| Trabajar con otros formatos | [Imágenes y visión](docs/aether-images.md) · [PDF, Word y hojas de cálculo](docs/aether-documents.md) · [Voz en Windows](docs/aether-voz.md) |
| Dejar a varios agentes trabajando hasta que quede integrado, probado y compilado | [Encargos](docs/aether-encargos.md) |
| Lanzar un agente en el PC o en una VM | [Misiones y flujos](docs/aether-dispatch.md) · [Elegir agente, modelo y modo](docs/launch-picker.md) · [Handoff](docs/aether-handoffs.md) |
| Consultar las máquinas virtuales | [`/equipos`: último estado guardado](docs/compute/equipos.md) · [`/nube`: consulta actual](docs/compute/ask.md#cómo-está-la-máquina) · [**F8**: CPU, memoria y disco](docs/compute/ask.md#verlo-en-pantalla) |
| Comparar alternativas o encadenar tareas | [Comparaciones](docs/aether-comparison.md) · [Secuencias de misiones](docs/aether-dispatch.md#encadenar-misiones-con-un-pipeline) |
| Revisar lo que cambió y decidir qué integrar | [Cambios](docs/aether-changes.md) · [Pruebas en vivo](docs/aether-live-test.md) · [Git y worktrees](docs/aether-worktrees.md) · [PR y CI](docs/aether-github-ci.md) |
| Consultar fuentes externas o conectar herramientas | [Investigación web](docs/aether-web-research.md) · [Salida a internet](docs/aether-internet-access.md) · [MCP](docs/aether-mcp.md) · [Control de una ventana](docs/aether-computer-use.md) |
| Entender qué puede hacer el asistente sin preguntar | [Autonomía y aprobaciones](docs/aether-autonomy.md) · [Herramientas nativas](docs/aether-native-tools.md) · [Datos locales](docs/ARCHITECTURE.md#datos-locales) |

### Privacidad y cierre

El radar funciona en tu equipo. **El chat no es necesariamente local**: el motor elegido puede recibir la pregunta, fragmentos de archivos y resultados. Las [búsquedas públicas](docs/aether-web-research.md) usan el proveedor del chat sin otra confirmación. Revisa el destinatario antes de escribir la pregunta o de enviar imágenes y capturas. Introduce las claves con `/key`, no en un mensaje. `AETHER_OFFLINE=1` desactiva rutas de red de Aether; no aísla los procesos externos que tú inicies.

Salir de la TUI con **q** desde el radar no equivale a cerrar todas las terminales ni a detener el observador. Para detener el observador compartido usa `aether stop` o `aether-tui --observer-stop`. Para los trabajos que siguen en marcha, consulta el [ciclo de vida de las terminales](docs/terminal-host.md).

## Desarrollo desde el código fuente

**Si trabajas con agentes en este repositorio**, edita localmente y [encarga las pruebas y la compilación a otra máquina](docs/development.md#validación-en-otra-máquina). El resultado validado queda en `develop`. Los comandos siguientes son para quien prepare un entorno de desarrollo o validación.

Necesitas Git, Rust estable con Cargo, las herramientas nativas de tu sistema y Node.js con npm para los scripts. [Requisitos de Windows y Linux y compilación de los cinco binarios](docs/installation.md#desde-el-repositorio).

```sh
git clone https://github.com/DiegoCortes07/aether.git aether
cd aether
npm ci
cd src-tauri
cargo run --bin aether-tui -- --setup
```

Para iniciar normalmente desde `src-tauri/` usa `cargo run --bin aether-tui`. Es un proyecto Rust: el nombre histórico del directorio no implica un frontend web. El gestor de worktrees también se distribuye como [crate independiente](crates/aether-worktrees/Cargo.toml).

Desde la **raíz** del repositorio:

| Comprobación | Comando |
|---|---|
| Solo pruebas de scripts, sin compilar Rust | `npm test` |
| Revisión rápida de Rust y scripts; puede compilar dependencias | `node scripts/verify.mjs quick` |
| Pruebas de los tres paquetes Rust y scripts | `node scripts/verify.mjs full` |

[Compute: compilar fuera de tu PC y recuperar resultados](docs/compute/README.md) · [Guía de desarrollo, pruebas y empaquetado](docs/development.md) · [Configuración de verificación](.aether/project.json) · [Índice de toda la documentación](docs/README.md)

## Licencia

Creado por **Diego Cortés** ([@DiegoCortes07](https://github.com/DiegoCortes07)). Licencia **ISC**, según el [manifiesto del proyecto](package.json).
