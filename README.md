# Agent Radar

Una aplicación de escritorio que muestra, en tiempo real, lo que hace cada agente de programación con IA de tu equipo:
qué agente está activo, cuándo se ejecutó, qué herramienta o llamada al modelo hizo y cómo terminó.

Agentes objetivo (todos usados mediante **suscripciones**, no claves de API):

| Agente | Suscripción | Canal de observación |
|---|---|---|
| Claude Code | Claude Pro | Hooks + transcripciones locales |
| Codex CLI | ChatGPT Plus | `notify` / hooks / OTel + archivos de sesión locales |
| OpenCode | cualquiera | API nativa v2 de sesión/contexto a través de la CLI instalada |
| Antigravity CLI (`agy`) | Google AI Pro | Transcripciones JSONL nativas, de forma pasiva |
| Gentle AI / Gentle Shell | n/a (configurador / espacio de trabajo Pi) | Visible a través de los agentes que configura |

## Estado

La observación nativa de solicitudes y respuestas está conectada a Hilo junto con los hooks y las sesiones locales.
Las comprobaciones de integración sintéticas pasan; la aceptación en vivo en el escritorio sigue pendiente.
Consulta [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) para el diseño y
[docs/RESEARCH.md](docs/RESEARCH.md) para lo que se sabe (y lo que aún no está verificado) de cada agente.

## Ejecutarla

Requisitos: Rust 1.99+, `cargo install tauri-cli --locked`, MSVC Build Tools, WebView2.

```powershell
cargo tauri dev        # run in development
cargo tauri build      # produce the installer
cd src-tauri; cargo test
```

La aplicación inicia un colector en `127.0.0.1:47821` (solo loopback).

## Conectar Claude Code (opcional)

Agent Radar nunca edita la configuración de tus agentes. Para conectar Claude Code, combina el bloque `hooks`
de [docs/claude-code-hooks.json](docs/claude-code-hooks.json) con
`~/.claude/settings.json` (haz antes una copia de seguridad del archivo). Usa los hooks `type: "http"` de
Claude Code, así que no hace falta ningún script. Si Agent Radar está cerrado, el hook falla sin bloquear y
Claude Code sigue con normalidad (el valor por defecto es `onFailure: "continue"`).

El texto de los prompts nunca se guarda; las filas de herramientas muestran solo el nombre de la herramienta más un detalle breve
(comando de shell o ruta de archivo), truncado a 160 caracteres.

## Gentle Shell (modelos de Codex, Claude y Gemini)

Gentle Shell escribe cada sesión como un archivo JSONL en `~/.gentle-shell/agent/sessions` (y en
`gentle-agents/sessions` para los subagentes). Agent Radar vigila esas carpetas, así que no hay que
instalar ni configurar nada. El proveedor del modelo decide a qué tarjeta va un evento:

| Proveedor en la sesión | Tarjeta |
|---|---|
| `openai-codex` | Codex |
| `claude-bridge` | Claude Code |
| `google` | Antigravity |

Los eventos llevan «via Gentle Shell» en la vista Hilo. La salida de las herramientas nunca se guarda;
el texto del prompt y del asistente se muestra siempre (solo en memoria). Gentle Shell escribe un mensaje del asistente cuando
la respuesta está completa, así que una llamada al modelo aparece como «pensando» desde tu prompt (o el último resultado de
herramienta) hasta que llega la respuesta, y una herramienta aparece en ejecución desde el momento en que se escribe su llamada.
Define `AGENT_RADAR_GENTLE_SHELL_DIR` para vigilar otra carpeta.

## Actividad nativa de Codex

Inicia Radar y ejecuta `codex` en tu proyecto: las sesiones nuevas se detectan pasivamente, sin hooks ni configuración adicional. El historial existente no se reproduce. Se muestran prompts y respuestas nuevos, modelo y esfuerzo cuando están disponibles, y el fin del turno; no se infiere la salida del proceso. Consulta [Actividad de Codex](docs/codex-activity.md) para rutas y límites.

## Actividad nativa de OpenCode y Antigravity

Inicia Radar y usa tus sesiones normales de la CLI; no hace falta ningún lanzador propio ni hooks.
El historial existente se toma como base, no se reproduce. Los prompts nuevos y las respuestas completadas que se observan llegan a
Hilo por el mismo almacén en memoria y el mismo canal `agent-event` que Claude/Codex.
El texto de prompts y respuestas siempre se reenvía; el texto de razonamiento o de sistema, nunca.

- **OpenCode 2.0.32**: consulta periódicamente los registros nativos de sesión/contexto, conservando los IDs de proveedor/modelo y
  los tokens disponibles. Los costos agregados informados quedan aparte y nunca se suman a los totales de actividad.
  Consulta [Actividad de OpenCode](docs/opencode-activity.md) para los límites de sondeo y las pérdidas al reconectar.
- **agy 1.4.12**: sigue las transcripciones nativas en `~/.gemini/antigravity-cli/brain`.
  Muestra prompts, respuestas completadas del planificador y **solicitudes** de herramientas, no finalizaciones de herramientas verificadas.
  Este esquema no tiene IDs de modelo, costos, cuota ni vínculos con el padre; nada de eso se adivina.
  Consulta [Actividad de Antigravity](docs/agy-activity.md) para las sustituciones y los límites.

## Qué suma la pantalla Hilo

- **Agentes** (columna derecha, arriba): una fila pequeña por agente — su lámpara, nombre, palabra de estado y, mientras
  trabaja, la duración de la actividad actual.
- **Uso** (columna derecha): **Claude Code y Codex se muestran siempre**, incluso mientras esperan su
  primera lectura; los demás agentes aparecen cuando informan datos. Cada medidor muestra lo que queda y cuándo
  se reinicia su ventana. Las ventanas cercanas al límite pasan a ámbar desde el 70 % y a rojo con «!» desde el 90 %; la tarjeta
  muestra un pequeño «!» cuando el ritmo actual agotaría una ventana antes de que se reinicie. El botón **Uso**
  del encabezado tiene todos los detalles y las previsiones.
- **Atención** (columna derecha): lo que merece una mirada, lo más reciente primero y con «te necesita» arriba.
  Herramientas que fallaron en los últimos 30 minutos, agentes que te esperan y comandos que siguen en ejecución después de
  2 minutos. Haz clic en uno para saltar a su conversación; una herramienta fallida se despliega para que veas cuál fue.
- **Hoy** (fijado al final de la columna derecha): turnos, tiempo que los agentes pasaron trabajando, herramientas ejecutadas y cuántas
  fallaron, además de cómo se reparte el tiempo de trabajo entre agentes. Los contadores los mantiene la aplicación desde que
  se abrió («desde 00:28»); no se guardan en disco.

## Orquestadores y subagentes

Hilo anida los subagentes de Claude bajo su sesión observada, manteniendo el modelo del orquestador
separado del modelo de cada hijo. Cada hijo tiene una rama etiquetada y plegable (abierta por defecto);
los hijos en paralelo conservan identidades separadas. Es pertenencia a la sesión, no un turno padre adivinado.
Consulta [Jerarquía de Hilo](docs/thread-hierarchy.md) para los límites de la evidencia y las comprobaciones.

- **Claude Code**: los hooks que se disparan dentro de un subagente llevan su id y su tipo, y la aplicación sigue las
  transcripciones del subagente (`<session>/subagents/agent-<id>.jsonl`), así que ves el modelo de cada subagente, su estado
  «pensando» y su texto. Los subagentes en paralelo se distinguen por id.
- **Gentle Shell**: cada sesión bajo `gentle-agents/sessions` es un subagente. Los archivos no nombran
  a su orquestador, así que quedan como ramas separadas etiquetadas **Padre no observado**, identificadas
  por sus propios IDs de sesión. Los hijos de Claude sin raíz observada reciben el mismo aviso.
  Los IDs de hijos de Claude que faltan se etiquetan **Identidad no disponible** y nunca se fusionan con la raíz.
- **Atención** no marca a un subagente que simplemente tarda; los fallos y «te necesita» sí cuentan.

## Uso del plan (límites de 5 horas y semanales)

Abre **Uso** en el encabezado; el panel lateral de Hilo conserva siempre Claude Code y Codex, y añade otros
agentes cuando informan una cuota. Las ventanas cercanas al límite pasan a ámbar desde el 70 % y a rojo con «!» desde el
90 %.

| Fuente | Cómo | Requiere |
|---|---|---|
| **Codex** | Pregunta a tu propio `codex app-server` (`account/rateLimits/read`), una vez por minuto, mediante un único proceso de larga duración que se detiene al cerrar la aplicación. | Nada: usa el inicio de sesión de Codex que ya tienes. |
| **Claude Code** | Claude Code pasa `rate_limits` a un comando de línea de estado. | Opcional, ver abajo. Los límites pueden aparecer después de una respuesta de la API; algunos payloads no traen ninguno. |
| **OpenCode** | `opencode stats --json --cost --models --days 0 --limit 5` local al iniciar y cada minuto: totales diarios, pasos/tokens por modelo y costo informado, no facturación de suscripción. La cuota no se expone. | CLI de OpenCode en el PATH; verificado con 2.0.32. Consulta [Estadísticas de OpenCode](docs/opencode-usage.md). |
| **Antigravity** | Hay actividad pasiva de solicitudes/respuestas; la cuota y el costo siguen sin estar disponibles, no en cero. | Transcripciones nativas de agy; consulta [actividad](docs/agy-activity.md). |

Agent Radar nunca lee ni guarda credenciales. El uso de Codex es el total de la cuenta, así que incluye lo que
envías por Gentle Shell siempre que use la misma cuenta de ChatGPT.

### Conectar el uso de Claude (opcional)

Añade [docs/claude-statusline.json](docs/claude-statusline.json) a `~/.claude/settings.json` (haz antes una copia de seguridad;
ajusta la ruta si moviste el repositorio). Ejecuta `scripts/claude-statusline.mjs`, que reenvía
el JSON de la línea de estado de Claude Code al colector local e imprime una línea corta como
`5h 37% · wk 12%` en Claude Code. Una línea de estado personalizada reemplaza algunas pistas del pie de Claude Code.
El script nunca falla: con Agent Radar cerrado solo imprime la línea.

El popup de Uso y el panel de límites de Hilo distinguen entre esperar una línea de estado y
recibir una sin límites de cuota. La cuota recibida muestra los porcentajes usados/restantes
y la marca de tiempo de su informe; los payloads posteriores sin límites conservan esa instantánea, no una
estimación nueva de la cuota. Iniciar solo Radar no puede obtener los límites de Claude. Consulta
[Uso de Claude](docs/claude-usage.md) para los estados de conexión y las comprobaciones.

## Asistente de proyecto (opcional, bajo demanda)

El botón **Asistente** del encabezado abre un panel que resume un proyecto que elijas, explica qué hicieron
sus agentes recientemente y responde preguntas libres sobre ese contexto. No se envía nada hasta que marcas
un permiso de compartición aparte y pulsas un botón; una vista previa muestra el texto exacto que se compartiría.
Ejecuta la CLI `agy` instalada con tu propia sesión mediante un agente personalizado que **no tiene herramientas**, así que
no puede leer archivos, ejecutar comandos ni cambiar tus proyectos. Las respuestas separan los hechos observados, la
interpretación del modelo y lo que no está disponible, y cada evento o documento citado se comprueba contra lo que
Radar realmente proporcionó. Existe un respaldo opcional con OpenCode, pero permanece desactivado hasta que lo configures.
Consulta [Asistente de proyecto](docs/assistant.md) para las reglas de contexto, los límites y los ajustes.

## Tarjetas de sesión y terminales alojadas

Hilo y Columnas muestran una tarjeta por sesión: lo enviado, la respuesta del agente, sus subagentes
y los archivos que tocó; las tarjetas terminadas bajan. Cada tarjeta tiene **Preguntar**, que abre el Asistente
vinculado a esa sesión con preguntas predefinidas. El botón **Terminales** inicia terminales reales
(primero Gentle Shell) dentro de Radar. Se ejecutan en un host de terminales aparte, así que siguen ejecutándose cuando
Radar se cierra; la tarjeta de una sesión alojada gana una acción **Terminal**, y Preguntar puede incluir las últimas
líneas de su terminal. Consulta [Tarjetas de sesión y terminales](docs/session-cards.md) para el comportamiento y los
límites, y [Host de terminales](docs/terminal-host.md) para el proceso host, el protocolo y el modelo de seguridad.

## Vistas

Cámbialas desde el encabezado; tu elección se recuerda. Hay temas claro y oscuro.

| Vista | Para qué sirve |
|---|---|
| **Hilo** (por defecto) | Una conversación que mezcla a todos los agentes. Lo que dice el modelo va en serif; las herramientas se pliegan en un chip como «4 herramientas · 38 s» (clic para desplegar). El trabajo en ejecución aparece como un chip en vivo con temporizador, una solicitud de permiso como un bloque ámbar, y un panel a la derecha mantiene el estado de cada agente. |
| **Columnas** | Una columna por agente. Serif para lo que dice el modelo, mono para lo que hace, con el elemento en ejecución fijado abajo. Los agentes sin señal se encogen. |
| **Cristal** | Un panel flotante pequeño en su propia ventana: transparente, sin bordes y siempre visible, en la esquina superior derecha. Una píldora muestra un punto por agente y la frase más relevante; al pasar el cursor (o con un clic) se abre la lista completa. Aparece un aviso breve cuando un agente te necesita. «Abrir vista completa» lo cierra y trae de vuelta la ventana principal. |

El aspecto Cristal es una superficie translúcida dibujada por la página. Las ventanas solo pueden difuminar detrás de ventanas rectangulares, así que no hay un desenfoque real del escritorio detrás de la píldora redondeada.

Las fuentes vienen incluidas en `ui/fonts` (Instrument Sans, Source Serif 4, Geist Mono;
todas con licencia SIL Open Font) para que la aplicación funcione sin conexión.

## Lo que ves en vivo

- **En ejecución ahora**: la tarjeta de cada agente lista las herramientas y los subagentes que se están ejecutando, con un
  temporizador de tiempo transcurrido en vivo, además de una línea «pensando» mientras hay una llamada al modelo en curso.
- **Lo que preguntaste y lo que escribe el modelo**: cada turno puede mostrar tu prompt en una línea corta
  (haz clic para leer el texto completo, limitado a 4000 caracteres) y el texto del asistente en cuanto se completa cada
  bloque. No hay interruptor: el texto se muestra siempre. Permanece en memoria y nunca se escribe en disco.
- **Límite**: Claude Code no expone un flujo token a token en las sesiones interactivas, así que el texto
  aparece bloque a bloque (tal como se escribe en su transcripción), no carácter a carácter.
  Un flujo a nivel de tecleo requeriría una terminal embebida (PTY) o el flujo de eventos de OpenCode.

Cómo funciona: los payloads de los hooks traen un `transcript_path`; la aplicación sigue ese archivo mientras crece
(`src-tauri/src/tailer.rs`) y lee las líneas `api-request` (una llamada al modelo comenzó) y los bloques
`text` del asistente. Solo se abren los archivos `.jsonl` bajo `~/.claude/projects` (o `$CLAUDE_CONFIG_DIR/projects`),
porque la ruta viene de un payload que cualquier proceso local podría enviar.

## Restricciones de diseño

- **Aplicación de escritorio** hecha con Tauri 2 (backend en Rust, interfaz web en el WebView2 del sistema). Elegida frente a
  Electron por su menor uso de memoria en reposo y de disco, ya que la aplicación queda abierta todo el día.
  Cadena de herramientas: Rust 1.99+, `tauri-cli` 2.x, MSVC Build Tools, Node para la interfaz.
- **Sin proxy de tráfico.** Los inicios de sesión de suscripción en general no se pueden redirigir a una URL base propia,
  así que la observación se apoya en hooks, flujos de eventos y archivos locales.
- **Solo local.** Ninguna telemetría sale del equipo. El texto de los prompts es opcional.
- **Adaptadores de solo lectura.** La aplicación observa a los agentes; nunca cambia cómo se ejecutan, salvo por
  la instalación opcional de entradas de hooks en sus archivos de configuración (con copia de seguridad).

## Aprendizajes clave

- La actividad nativa y el uso agregado son evidencias distintas; ninguna establece la cuota de la suscripción.
- Las pruebas sintéticas de vigilante en Rust → almacén/emisor compartido → Hilo público cubren la privacidad y el aislamiento;
  no sustituyen la aceptación en vivo con la CLI y el WebView.

## Hoja de ruta

1. MVP: colector + modelo de eventos unificado + interfaz de línea de tiempo en vivo.
2. Adaptadores en este orden: Claude Code, OpenCode, Codex y luego `agy`.
3. Tarjetas de estado por agente (activo / inactivo / esperando permiso), duraciones, uso de tokens cuando esté disponible.
4. Icono de bandeja + notificaciones cuando un agente termina o necesita una respuesta.
5. Historial de sesiones (SQLite).
