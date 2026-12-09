# Historial de una sesión de Claude Code

> **Documento histórico:** describe «Continuar aquí» y «Cargar historial» de las tarjetas de la aplicación de escritorio retirada. El módulo `src-tauri/src/backfill.rs` sigue en el árbol, pero la TUI actual no lo conecta; el historial se consulta con `agent-radar-history` ([history-cli.md](history-cli.md)) y el observador lee las transcripciones en vivo (ver [ARCHITECTURE.md](ARCHITECTURE.md)).

Radar recibe los datos de Claude Code por dos caminos en vivo: los hooks HTTP y el seguimiento del archivo de
transcripción (`~/.claude/projects/<proyecto>/<sesión>.jsonl`), que solo lee lo que se añade **después** de empezar a
mirarlo. Por eso una sesión que ya venía en marcha antes de que Radar la viera (Radar reiniciado, o una sesión que
retomas con **Continuar aquí**, que ejecuta `claude --resume <id>` con el mismo id de sesión) aparecía sin su prompt,
sin las respuestas, sin herramientas y sin subagentes.

`backfill_session` lee esa transcripción una vez y reproduce lo que pasó como los mismos eventos que habría producido el
camino en vivo, cada uno con la hora de su propia línea.

## Cuándo se carga

- **Continuar aquí** en una tarjeta de Claude Code: justo después de iniciar la terminal. Si falla, la terminal queda
  abierta y el mensaje aparece bajo la barra de mensajes de la tarjeta y en el error del dock.
- **Cargar historial** en una tarjeta de nivel superior de Claude Code con un id de sesión válido, mientras no se haya
  cargado en esta ejecución. Muestra «Historial cargado (N eventos)» o «No hay historial anterior».

## Qué se carga

| Evento | De dónde sale |
|--------|---------------|
| Prompt (`prompt`) | líneas `user` con texto (cadena o bloques de texto). Con texto solo si la captura está activa, igual que el hook; mismo recorte y limpieza de `<pasted_content>` |
| Respuesta (`message`) | bloques de texto de las líneas `assistant`, con su modelo |
| Herramienta (`tool.start` + `tool.end`) | un bloque `tool_use` emparejado con su `tool_result`: nombre, detalle corto (`command`, `file_path`, `path`, `pattern`, `url`, `query`), error si `is_error`, duración entre las dos horas |
| Fin de turno (`turn.end`) | uno después de lo último que ocurrió tras cada prompt |
| Subagentes | los archivos `<sesión>/subagents/agent-*.jsonl`, con su id; apertura y cierre en el padre (`subagent.start` / `subagent.end`). Las líneas `isSidechain` del archivo principal siguen las mismas reglas que el seguimiento en vivo |

No se cargan: líneas con hora ilegible (se omiten, nunca se les pone «ahora»), instrucciones inyectadas
(`isMeta`, resúmenes de compactación, `<command-name>`, `<local-command-…>`, `<system-reminder>`, interrupciones), ni
los resultados de herramientas sin prompt. Una llamada a herramienta **sin resultado** se omite: nunca queda una
herramienta «en curso» fantasma.

Los ids de los eventos empiezan por `bf-` y son deterministas (sesión, archivo, línea y bloque), así que repetir la carga
nunca choca con los ids en vivo ni se duplica en la interfaz.

## Límites

| Qué | Límite |
|-----|--------|
| Transcripción principal | los últimos 8 MiB |
| Cada archivo de subagente | los últimos 2 MiB |
| Archivos de subagentes | 50 (los más recientes) |
| Eventos | los 2500 más recientes (la mitad del buffer en memoria de 5000, para no desplazar los eventos en vivo; el módulo admite hasta 5000) |
| Una línea | más de 1 MiB se omite sin analizarla |

Cuando algo se deja fuera por estos límites la respuesta trae `truncated: true` y la tarjeta dice «solo lo más reciente».
La interfaz conserva 300 elementos recientes por agente, así que una sesión muy larga se ve recortada por ese lado.

## Sin duplicados

El comando calcula la hora del evento **más antiguo** que el almacén ya tiene para esa sesión y solo emite los
reproducidos **anteriores** a él (con 2 s de margen, porque la línea de la transcripción y el hook de un mismo prompt
no llevan exactamente la misma hora). Si el almacén no tiene nada de la sesión, se emite todo. Un par herramienta
inicio/fin que quedaría partido por ese corte se descarta entero. Es idempotente: una segunda llamada no añade nada.

Los eventos salen por el mismo camino que los de en vivo (almacén y evento `agent-event`), en orden ascendente de hora.
El comando también empieza a seguir el archivo si aún no se seguía, y la lectura se detiene en el mismo byte desde el
que sigue el seguimiento, para no perder ni duplicar líneas.

## En la interfaz

Los eventos reproducidos llenan la tarjeta y el hilo, pero son pasado:

- No cambian el estado de una sesión: no la ponen «trabajando», no cierran ni abren trabajo en curso de una sesión viva y
  no dejan herramientas pendientes.
- Se ordenan en el hilo por su hora; una sesión sin eventos previos aparece completa (Enviado, Respuesta, herramientas
  y subagentes) y terminada.
- No suman a **Hoy** (turnos, tiempo trabajando, herramientas) ni mueven «desde» si son anteriores al inicio de esta
  ejecución de Radar; los que ocurrieron después sí cuentan.
- No suenan ni notifican.

## Privacidad y seguridad

- Todo ocurre en tu equipo; nada sale de él. El texto del prompt y de las respuestas sigue la misma bandera de captura
  que los hooks, y el contenido de la transcripción nunca se escribe en registros.
- El id se valida con la misma regla que el de «Continuar aquí» (8 a 128 caracteres `A-Za-z0-9._-`, sin `..`, sin
  empezar por `-` ni `.`): no hay forma de pasar una ruta. El archivo se busca solo como
  `<carpeta de proyectos>/<una carpeta>/<id>.jsonl`, mirando únicamente las carpetas inmediatas, sin seguir enlaces
  simbólicos y comprobando la misma regla de ruta permitida que usa el seguimiento. Si no se encuentra, el error es fijo:
  «No se encontró el historial de esta sesión en este equipo».
- Si el mismo id existe en varias carpetas de proyecto se usa la modificada más recientemente.

## Límites conocidos

- Solo Claude Code. Codex, OpenCode, Antigravity y Gentle Shell no se cargan (tienen sus propios lectores).
- Las llamadas a herramientas sin pareja se omiten.
- La etiqueta de un subagente se toma de `querySource` / `attributionAgent` de sus líneas; si el archivo no lo dice se
  muestra «subagent». Las líneas de subagente del archivo principal sin id se agrupan bajo un único subagente
  `sidechain`.
- El formato de la transcripción es interno de Claude Code y puede cambiar entre versiones; las líneas que no
  reconoce se ignoran.
