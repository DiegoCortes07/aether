# Aether

**Centro de mando de escritorio y orquestador Jarvis residente para tus agentes de programación con IA.**

Aether es una aplicación de escritorio de alto rendimiento (construida en **Rust** y **Tauri 2**) que unifica, observa y orquesta en tiempo real a tus agentes de programación con IA (**Claude Code**, **OpenAI Codex CLI**, **OpenCode**, **Antigravity CLI** y **Gentle Shell**).

En el centro de la experiencia habita **AETHER**: una entidad de IA inspirada en Jarvis con presencia visual propia, un **modelo de mundo intrínseco en tiempo real** (sabe qué hace cada agente, qué archivos tocaron, qué herramientas fallaron y qué alertas existen sin necesidad de armar contexto a mano), capacidad de control por texto y voz (**Push-to-Talk**), y herramientas autónomas supervisadas para crear workspaces, inicializar repositorios y arrancar agentes con tareas iniciales bajo estrictas políticas de seguridad.

---

## Sesiones de Gentle Shell

Desde **Hilo → Preguntar a AETHER**, escribe tu pregunta: se abre el mismo asistente con el ID de la sesión y sus descendientes conocidos como contexto. Abrirlo no consume una consulta; el modelo recibe la pregunta solo al enviarla. La etiqueta **Sesión** indica el foco; **Consulta general** lo elimina. El foco no garantiza que todos los proveedores tengan un historial Pi consultable.

La opción secundaria **Detalles** permite inspeccionar los registros e instantáneas en vivo; no necesitas abrirla para conversar con AETHER. Usa **Actualizar sesiones**, selecciona un ID y pulsa **Cargar más** para leer el historial disponible por páginas. La selección no envía contenido al modelo. La cobertura en vivo depende de dónde se cargue el observador; sin eventos es desconocida y puede requerir recargar Gentle Shell. Las instantáneas pueden truncarse o perderse; el filtrado de secretos es de mejor esfuerzo. Consulta [el observador](docs/gentle-live.md) para límites y privacidad.

## ¿Qué es Aether?

Cuando trabajas con múltiples agentes de IA en paralelo, las terminales se dispersan, el contexto se fragmenta y pierdes la noción de qué está ejecutando cada modelo, cuánta cuota de tu plan te queda o si algún agente se quedó esperando permisos o en un bucle de errores.

Aether resuelve esto combinando cuatro capacidades clave en un único espacio local:

1. **AETHER (La Entidad Residente / Jarvis):** Una interfaz inmersiva con un universo visual 2D animado en pixel art donde habita AETHER y orbitan los agentes activos de tus proyectos. Con solo hablarle o escribirle, AETHER entiende el estado global del sistema, investiga fallos, arranca nuevos agentes o crea repositorios locales y remotos en GitHub.
2. **Observación Multi-Agente en Tiempo Real (Vista Hilo):** Una línea de tiempo unificada que captura de forma pasiva y sin proxies lo que cada agente envía, piensa, ejecuta y responde, reflejando el árbol jerárquico completo de subagentes y herramientas.
3. **Monitor de Cuotas y Límites de Suscripción:** Seguimiento en vivo de las ventanas de uso de 5 horas y semanales (Claude Code y Codex), con alertas tempranas si tu ritmo actual consumirá la cuota antes de que se reinicie la ventana.
4. **Host de Terminales Alojadas Persistentes (ConPTY):** Terminales Windows integradas cuyos procesos sobreviven si cierras o recargas la interfaz gráfica de Aether, detectando automáticamente qué agentes se ejecutan en su interior.

---

## Capacidades Principales

### 1. AETHER: Tu Asistente Global y Orquestador

AETHER cuenta con su propia pantalla en la aplicación (`data-view="aether"`), diseñada como una interfaz viva:

- **Universo Visual y Galaxia Pixel-Art:** Un lienzo 2D con nebulosa púrpura, estrellas titilantes y órbitas dinámicas. En el centro reside la entidad AETHER; a su alrededor orbitan los agentes activos de tu equipo identificados por sus colores de marca distintivos.
- **Modelo de Mundo Intrínseco (Zero-Prompt Context):** AETHER mantiene actualizado un resumen de 4-6k caracteres del estado del mundo que se inyecta automáticamente en cada turno de conversación. No tienes que adjuntar archivos ni explicarle qué pasó: AETHER ya sabe quién está activo, en qué repositorio trabaja, qué alertas hay y qué herramientas fallaron recientemente.
- **Control por Voz y Texto:** Barra de interacción conversacional rápida. Soporta interacción por texto y **Push-to-Talk** con síntesis de voz, con detección automática de capacidades del sistema (se desactiva de forma honesta si el WebView2 no dispone de reconocimiento de voz).
- **Acciones y Herramientas Supervisadas:**
  - **Workspaces y Proyectos:** Crea carpetas de proyectos dentro de tus raíces autorizadas (por defecto `Documents/GitHub`) e inicializa repositorios Git (`git init`).
  - **Gestión de GitHub Remoto:** Crea repositorios remotos en GitHub vinculados a tu cuenta mediante tu sesión local autenticada de `gh` CLI (privados por defecto).
  - **Arranque y Control de Agentes:** Inicia agentes (`claude`, `codex`, `opencode`, `agy`, `gentle-shell`) asignándoles una instrucción inicial en el workspace indicado, o detiene sesiones en ejecución.
  - **Investigación Profunda:** Lee archivos, consulta salidas de terminales, inspecciona diferencias de código y recupera dificultades previas guardadas en la memoria del proyecto.
- **Autonomía con Frenos Inviolables:**
  - **Bucle de herramientas acotado:** Máximo 6 pasos por turno de razonamiento para evitar ciclos infinitos.
  - **Interruptores de autonomía:** Interruptor maestro y permisos granulares en el cajón de ajustes (por defecto desactivados).
  - **Confirmaciones en Chat:** Respuestas simples «sí» / «no» evaluadas por el motor nativo en Rust, nunca confiadas a la interpretación del LLM.
  - **Frase de Máxima Seguridad (`AUTORIZO PELIGRO`):** Acciones críticas (como el primer push a GitHub o acciones de alto riesgo) requieren escribir literalmente la frase de seguridad. **Las acciones peligrosas nunca pueden autorizarse por voz.**
  - **Protección de Secretos:** Archivos de credenciales (`.env`, `.git/credentials`, claves SSH, tokens) están bloqueados de raíz tanto para lectura como para escritura.
  - **Auditoría Permanente:** Registro SQLite inmutable que documenta cada acción solicitada, ejecutada o rechazada.

### 2. Observación de Agentes y Vista Hilo

Agent Hilo ofrece una visión consolidada estilo `git log --graph` de la actividad del equipo:

| Agente | Suscripción | Canal de Observación | Capacidades Detectadas |
|---|---|---|---|
| **Claude Code** | Claude Pro | Hooks HTTP locales + transcripciones JSONL | Mensajes, bloques de pensamiento, llamadas a herramientas con duración, árbol completo de subagentes en paralelo y esfuerzo reportado. |
| **OpenAI Codex CLI** | ChatGPT Plus | Detección pasiva en disco (`~/.codex/sessions`) | Sesiones nativas de la CLI, turnos de prompt y respuesta, modelo utilizado y esfuerzo sin requerir hooks. |
| **OpenCode** | Cualquiera | API nativa v2 de sesión/contexto vía CLI | Tokens disponibles, costos reportados y modelo activo. |
| **Antigravity CLI (`agy`)** | Google AI Pro | Transcripciones pasivas JSONL (`~/.gemini/antigravity-cli/brain`) | Prompts, respuestas del planificador, herramientas solicitadas y linaje de subagentes en vivo. |
| **Gentle Shell** | Configurador Pi | Archivos JSONL (`~/.gentle-shell/agent/sessions`) | Linaje recursivo de orquestadores y subagentes que cruza distintos proveedores de modelos. |

- **Jerarquía y Linaje de Subagentes:** Los subagentes se ramifican visualmente del orquestador padre con identidades independientes; los hijos huérfanos se vinculan tan pronto aparece el padre.
- **Control de Densidad:** Secciones colapsables (`Enviado`, `Respuesta`, `Subagentes`, `Archivos tocados`) con botones globales para **Minimizar todo** o **Ampliar todo**. Las respuestas nuevas se muestran abiertas por defecto; se respetan los cierres manuales y el modo **Minimizar todo**.
- **Panel de Atención:** Filtro prioritario que resalta agentes que requieren tu intervención («te necesita»), comandos bloqueados o herramientas con fallos en los últimos 30 minutos.
- **Métricas de Hoy:** Resumen acumulado de turnos, tiempo de trabajo efectivo, herramientas ejecutadas y tasa de éxito desde que se abrió la aplicación.

### 3. Monitor de Cuotas y Límites de Suscripción

El panel de **Uso** y la barra lateral de Hilo ofrecen visibilidad constante sobre tus planes de pago:

- **Ventanas de 5 horas y semanales** para Claude Code y Codex.
- **Previsión de Agotamiento:** Algoritmo que calcula el ritmo de consumo frente al tiempo restante hasta el reinicio de la ventana, alertando en ámbar (70%) o rojo con aviso anticipado (90%) si la cuota se agotará antes de tiempo.
- **Línea de tiempo de 24 horas:** Muestra exactamente a qué hora del día se reinicia cada ventana de cuota.

### 4. Terminales Alojadas Persistentes (ConPTY)

Aether incluye un host de terminales nativo para Windows (`ConPTY`):

- **Persistencia Desacoplada:** El proceso del host de terminales corre separado del frontend; si cierras la ventana de Aether o la reinicias, las tareas de compilación o agentes en la terminal siguen ejecutándose sin interrupción.
- **Detección Automática:** Monitorea y vincula automáticamente las instancias de CLI (como `codex`, `claude` o `agy`) que ejecutes dentro de la consola con su respectiva tarjeta en la interfaz.

---

## Arquitectura y Principios de Diseño

- **Backend en Rust 1.99+ y Tauri 2:** Consumo ultrabajo de memoria en reposo y disco frente a soluciones basadas en Electron.
- **100% Local y Privado:** Ninguna telemetría sale hacia servidores externos. Toda la persistencia (conversaciones de AETHER, memoria por proyecto, auditoría y ajustes de autonomía) reside en una base de datos local SQLite (`%LOCALAPPDATA%\agent-radar`).
- **Blindaje contra Inyección de Prompts:** El modelo del mundo encapsula los datos provenientes de herramientas o procesos externos bajo delimitadores estrictos de datos no confiables. Las decisiones de seguridad y autorizaciones las toma el runtime de Rust, nunca el LLM.
- **Sin Proxies Invasivos:** No intercepta el tráfico de red de tus suscripciones. Se alimenta exclusivamente de hooks declarativos locales, flujos de eventos del sistema y lectura pasiva de archivos.

---

## Requisitos del Sistema

- **Sistema Operativo:** Windows 10 o Windows 11 (64-bit).
- **Herramientas de Compilación:**
  - [Rust 1.99+](https://www.rust-lang.org/)
  - [Node.js 18+](https://nodejs.org/)
  - MSVC Build Tools (Visual Studio C++ Build Tools con Windows SDK)
  - WebView2 Runtime (incluido por defecto en Windows 10/11)
  - `cargo install tauri-cli --locked`

---

## Instalación y Ejecución

### 1. Clonar el Repositorio

```powershell
git clone https://github.com/DiegoCortes07/aether.git
cd aether
```

### 2. Instalar Dependencias del Frontend

```powershell
npm install
```

### 3. Ejecutar en Modo Desarrollo

```powershell
cargo tauri dev
```

La aplicación arrancará con el backend en Rust, abrirá la ventana de escritorio con WebView2 e iniciará el colector local en `127.0.0.1:47821`.

### 4. Compilar el Instalador de Escritorio

```powershell
npm run build:desktop
# o directamente:
cargo tauri build
```

El instalador compilado (`.exe` / `.msi`) se generará en `src-tauri/target/release/bundle/`.

---

## Pruebas y Verificación

La suite de pruebas cubre tanto el motor de Rust (concurrencia, ConPTY, observadores, auditoría y workspace) como la interfaz de usuario:

```powershell
# Ejecutar todas las pruebas unitarias del frontend (Node.js test runner)
npm test

# Ejecutar las pruebas unitarias y de integración de Rust
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## Configuración Opcional de Agentes

### Conectar Claude Code (Hooks HTTP)

Agent Radar y Aether no modifican la configuración de tus herramientas. Para conectar Claude Code de forma óptima:

1. Realiza una copia de seguridad de `~/.claude/settings.json`.
2. Añade el bloque de hooks definido en [docs/claude-code-hooks.json](docs/claude-code-hooks.json).
3. (Opcional para cuotas) Configura la línea de estado con [docs/claude-statusline.json](docs/claude-statusline.json) ejecutando `scripts/claude-statusline.mjs`.

Si Aether está cerrado, los hooks continuarán sin bloquear la ejecución normal de Claude Code (`onFailure: "continue"`).

### Codex CLI, OpenCode y Antigravity

- **Codex CLI:** Cero configuración. Inicia Radar o Aether y ejecuta `codex` normalmente; las sesiones se descubren automáticamente en `~/.codex/sessions`.
- **OpenCode:** Asegúrate de tener la CLI en tu `PATH`. Aether consultará estadísticas locales de forma periódica.
- **Antigravity (`agy`):** Rastrea de forma transparente las transcripciones locales generadas en `~/.gemini/antigravity-cli/brain`.

---

## Documentación Técnica Adicional

Para más detalles sobre la arquitectura interna, protocolos y diseños:

- [docs/aether-design-plan.md](docs/aether-design-plan.md): Especificación y diseño de AETHER como entidad global.
- [docs/aether-copilot-plan.md](docs/aether-copilot-plan.md): Plan de producto e implementación del AETHER copiloto (Radar → Correlaciona → Despacha), con fases, criterios de aceptación y protocolo de verificación.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): Diagramas de flujo y arquitectura del colector y almacén de eventos.
- [docs/terminal-host.md](docs/terminal-host.md): Protocolo ConPTY, aislamiento de procesos y modelo de seguridad del terminal host.
- [docs/thread-hierarchy.md](docs/thread-hierarchy.md): Reglas de linaje y jerarquía de orquestadores y subagentes.
- [design/system.md](design/system.md): Sistema de diseño visual, tokens, tipografías y metáforas de interfaz.
- [odd/tasks/aether.md](odd/tasks/aether.md): Registro de requerimientos y tareas completadas de AETHER.
- [odd/tasks/aether-copilot.md](odd/tasks/aether-copilot.md): Tracker del plan del copiloto, con estado y evidencia por requisito.

---

## Licencia

Distribuido bajo la licencia [ISC](LICENSE).
