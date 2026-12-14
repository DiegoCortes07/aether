# Panel izquierdo de agentes: propuestas para distinguir «qué hace cada uno»

> **Estado: implementado en T2.** El riel usa tarjetas de tres líneas con identidad/modelo disponibles, el apodo estable derivado de la primera tarea observada, y estado/antigüedad legibles; las familias que requieren atención suben sin separar sus subagentes. `Terminados` solo contiene sesiones marcadas como completadas; `Recientes` contiene sesiones realmente observadas en reposo/interrumpidas dentro de la ventana existente. Ambas secciones son plegables por ID estable; el radar clásico conserva su fila. Origen: `odd/tasks/modelos-auto-y-panel-agentes.md` (S6, tarea T5).

## 1. El problema

Con dos o más agentes del mismo programa en un proyecto (2 Claude, 2 agy), las filas del panel izquierdo salen **idénticas**: llevan glifo de estado, icono de marca y el nombre del programa, y nada de lo que cada uno hace. Hoy, para saber cuál es cuál hay que preguntarle a Aether o abrir su terminal.

Así se ve hoy el riel de «Riel · Órbita» (24 columnas, `RAIL_W`, `layout.rs:235`):

```
 aether                    <- proyecto (encabezado tenue)
 ● ✦ Claude                <- ¿cuál de los dos trabaja en qué?
 ◆ ✦ Claude                <- uno espera permiso, pero no sabes cuál es cuál
 ○ ◇ agy
 ○ ◇ agy
```

Causas, en el código:

- La fila de sesión raíz es cursor + glifo + icono + nombre (+ «alias»), más un punto por subagente y las marcas «hecho»/«sin leer» (`roster.rs:625`). El nombre es solo el del programa (`theme::display_name`, `roster.rs:307`); la única diferencia posible es el **alias** que Diego pone a mano a una terminal (`/alias`, `roster.rs:308-311`; `radar.rs:135`).
- El riel «no muestra modelo, ni palabra de estado, ni edad» (`roster.rs:587-591`). Eso queda para el detalle de la selección (`render_peek`, `tui.rs:3354`), que muestra proyecto, modelo, estado, edad, subagentes y el último mensaje, pero **no** la tarea ni la herramienta actual, y solo para la fila seleccionada.
- La fila es una `RadarRow` (`radar.rs:112-139`): id, agente, fuente, proyecto, modelo, estado, edad, herramientas abiertas (solo el número), rol, «sin leer», alias, «hecho». No lleva ni la tarea ni la herramienta.
- Presupuesto de ancho: 24 columnas en total; tras el cursor, el glifo y el icono (`LEFT = 4`, `roster.rs:54`) y la celda final (`END = 1`) quedan unos 18–19 celdas para el nombre. El riel existe solo desde 100 columnas (`RAIL_FROM`, `layout.rs:233`); por debajo se dibuja el radar clásico, más ancho (`roster::roster`).

## 2. Qué observa Radar de cada agente (y dónde vive)

| Dato | Campo / función | Fuente | ¿Llega ya a la fila del riel? |
|---|---|---|---|
| Estado (trabajando, ejecutando herramienta, espera permiso, espera respuesta, reposo, error, interrumpida, terminada) | `RadarRow.state` → `theme::state_glyph` (`theme.rs:129`), `radar::state_word` (`radar.rs:66`) | `assistant::session_rows` (`assistant.rs:694`) | **Sí** (glifo) |
| Actividad reciente | `RadarRow.age_ms` → `roster::age` | `SessionRow.last_ts` | Sí en el dato, **no se dibuja** en el riel |
| Modelo y esfuerzo | `RadarRow.model`; `SessionRow.effort` | eventos `AgentEvent.model/effort` (`model.rs:82-86`) | Modelo sí; esfuerzo no |
| Objetivo / tarea | `SessionRow.prompt` (`assistant.rs:706`); en detalle `detail::Model.prompt` (`detail.rs:140`) vía `last::find_prompt` (`last.rs:76`) | último evento `Kind::Prompt` | **No** (la fila no lo trae). Solo existe si el adaptador capturó texto; si no, hay un prompt «sin texto» |
| Herramienta actual | `agents::Tool {name, detail}` (`agents.rs:579`), `Observed.open` (`agents.rs:642`), `detail::Model.open` (`detail.rs:131`) | eventos `tool.start/tool.end` | **No**: la fila solo sabe `open_tools` (un número) |
| Última acción | `Observed.commands` (`agents.rs:586`), `Activity` (`agents.rs:597`), `detail::Model.commands/files` | eventos de herramienta | No |
| Subagentes | `agents::SubAgent` (rol, modelo, estado, tarea, herramienta abierta; `agents.rs:615`); filas hijas con `RadarRow.role` | `agents::observed` (`agents.rs:653`) | Parcial: un punto de color por subagente (`roster.rs:571`, `625`) |
| Frase «qué hace ahora» | `agents::doing` (`agents.rs:237`): «ejecutando …», «activo, sin herramienta abierta…», «observación perdida…» | `agent_status` | No en el TUI |
| Último mensaje | `detail::Model.message` | `last.rs` | Solo en el detalle |

Lo importante para el diseño:

- **Barato (ya en la fila):** estado, edad, modelo, rol del subagente, alias, nº de herramientas abiertas.
- **Hace falta tubería nueva:** objetivo (`prompt`) y herramienta actual en `RadarRow` (hoy `radar_rows` solo llena lo de `SessionRow`, `radar_rows`, `radar.rs:209`). El detalle ya los calcula para *una* sesión (`detail::Model`); llevarlos a *todas* las filas es el coste real. `agents::observed` se llama hoy para una sola sesión (el comentario de `radar.rs:126-128` lo dice a propósito, para no calcularlo para todo el radar).
- **Frescura:** el estado y la edad se calculan con el reloj de la observación; con el espejo no vivo o el host sin lectura (`host-stale`, `radar.rs:78`) lo observado deja de ser actual. Una línea de actividad debe degradarse a «sin observación actual» y nunca mantener «ejecutando …» como si fuera vigente.
- **Privacidad:** `AgentEvent.detail` es corto y «nunca texto del prompt» (`model.rs:89`); el texto del prompt solo existe con la captura de texto activada. Todo texto pasa por `radar::clean` (sin secuencias de escape).

## 3. Propuestas

Los bocetos usan **24 columnas** (el riel real). Escenario común, proyecto `aether`: dos Claude (uno edita; el otro espera un permiso y tiene un subagente) y dos agy (uno trabaja, otro en reposo).

### Propuesta A — Filas de dos líneas: nombre + «qué hace» en una línea gris

Cada sesión raíz pasa de una a dos filas. La segunda, sangrada bajo el nombre, resume en ≤ 18 celdas **lo más específico que se sepa**, en este orden: herramienta abierta con su detalle (`Edit roster.rs`), si no, el comienzo de la tarea; si no, la palabra de estado.

```
 aether
 ● ✦ Claude
     Edit roster.rs
 ◆ ✦ Claude  ●1
     espera: Bash cargo…
 ● ◇ agy
     Read layout.rs
 ○ ◇ agy
     reposo 12 min
```

- **Cómo distingue:** la segunda línea es distinta casi siempre (archivo o comando distinto); aunque no lo fuera, el estado + la edad lo separan.
- **Pros:** cambio visual simple y fácil de leer de un vistazo; no pide aprender nada; encaja con el árbol y los puntos de subagente actuales; sirve igual en el radar clásico.
- **Contras:** duplica la altura (menos agentes visibles sin desplazar); la línea cambia con cada herramienta → riesgo de parpadeo y de «ruido»; dice *qué toca* (herramienta) más que *para qué* (objetivo).
- **Datos:** `Observed.open[last]` (`agents.rs:579`) → «nombre + detalle»; `SessionRow.prompt` (`assistant.rs:706`) como respaldo; `RadarRow.state/age_ms` para la palabra de estado y la edad.
- **Tubería nueva:** `RadarRow` gana `doing: Option<String>` ya recortada; calcularla para todas las raíces visibles (no las plegadas) reutilizando `agents::observed`, con tope de frecuencia.
- **Sin datos o desfasado:** sin herramienta ni prompt, se muestra solo la palabra de estado y la edad (`sin telemetría`, `host sin observación actual`). Nunca se rellena con un texto inventado. Con observación vieja, `hace 4 min` en lugar del verbo.
- **Accesibilidad:** el estado va en glifo **y** en texto (`espera:`), no solo en color; la herramienta se escribe completa.

### Propuesta B — Apodo automático por agente + chip de actividad en vivo

Cada agente recibe una **etiqueta corta estable** derivada de su objetivo (las 2–3 primeras palabras significativas del primer prompt, o el slug de la misión si lo lanzó Aether) y, a la derecha, un chip de 1–2 celdas con la actividad actual. Se mantiene una sola línea por agente. El alias manual sigue mandando sobre el apodo.

```
 aether
 ● ✦ Claude·tests      ✎
 ◆ ✦ Claude·refactor   ⏸ ●1
 ● ◇ agy·docs          ⌕
 ○ ◇ agy·sin tarea     z
```

Leyenda (en `/leyenda`, `legend.rs`): `✎` edita, `⌕` lee/busca, `⌨` ejecuta comando, `⏸` espera tu permiso, `?` espera tu respuesta, `z` reposo, `✕` error.

- **Cómo distingue:** el apodo es una identidad estable (no cambia con cada herramienta), y el chip da la actividad. Es lo que se recuerda de un día para otro.
- **Pros:** una línea por agente; menos parpadeo (el apodo se fija al ver el primer prompt y no cambia); muy compacto; reutiliza el patrón del alias que Diego ya conoce.
- **Contras:** el apodo es una **heurística** sobre texto libre: puede ser pobre («arregla esto») o confuso; sin captura de texto no hay apodo; el chip es un símbolo más que aprender; dos agentes con el mismo objetivo seguirían pareciéndose (se añade sufijo `·2`).
- **Datos:** `SessionRow.prompt` o `MissionBrief` slug (`mission_session`, `agents.rs:662`) para el apodo; `agents::Tool.name` para el chip (mapa nombre de herramienta → símbolo); `RadarRow.state`.
- **Tubería nueva:** `RadarRow.nick: Option<String>` y `RadarRow.chip: Option<&'static str>`; función pura de apodo con pruebas (limpieza, recorte, sufijo único por proyecto + programa); persistir el apodo mientras viva la sesión para que no cambie.
- **Sin datos o desfasado:** sin prompt, `Claude·sin tarea` o solo `Claude`; chip vacío con observación no actual. No se infiere un objetivo desde el nombre del proyecto ni desde el modelo.
- **Accesibilidad:** el chip es un glifo, pero su significado también está en el detalle y en la leyenda; el color solo refuerza. Hay que comprobar el ancho de `✎ ⌕ ⏸` en terminales con símbolos ambiguos (usar los que `theme.rs` ya usa para estado).

### Propuesta C — Mantener el riel y mostrar una **tarjeta de detalle** bajo la fila enfocada (con subagentes)

El riel no cambia (una línea por agente). Se enriquece lo que ya se dibuja al estar sobre una sesión (`render_peek`, `tui.rs:3354`): se añade, arriba de todo, un bloque «**ahora**» con tarea, herramienta actual y última acción, y la lista de subagentes con su herramienta abierta. Opcionalmente, un atajo (`Tab` de panel) recorre solo los agentes del mismo programa.

```
 aether                      ──────────────────────
 ● ✦ Claude                  ✦ Claude · aether
 ◆ ✦ Claude   ●1             Opus · espera permiso · 2 min
 ● ◇ agy                     Tarea:
 ○ ◇ agy                       «migrar tests a …»
                             Ahora: ◆ Bash
                               cargo test -p aet…
                             Antes: Edit roster.rs
                             ● Explore  Grep …
                             «último mensaje…»
```

(El bloque de la derecha es el hueco que `render_peek` ya ocupa bajo el riel de 24 columnas; se dibuja aquí al lado solo para el boceto.)

- **Cómo distingue:** no distingue *en la lista*; distingue **al enfocar**, con todo el contexto. Para comparar dos agentes hay que moverse entre ellos.
- **Pros:** coste de ancho nulo; es el cambio con menos riesgo (se apoya en `detail::Model`, que ya reúne `prompt`, `open`, `commands`, `files`, `subs`, `message`; `detail.rs:110-141`); no hay parpadeo en la lista; espacio para subagentes con tarea y herramienta.
- **Contras:** no resuelve «de un vistazo»: con 4 filas iguales sigues sin saber cuál mirar; exige tiempo y navegación; la tarjeta compite por alto con la lista cuando hay muchos agentes.
- **Datos:** todos ya están en `detail::Model` (`prompt`, `open`, `commands`, `subs`, `message`), `agents::SubAgent.task/open` (`agents.rs:615`) para los subagentes.
- **Tubería nueva:** ninguna de datos; solo layout y recorte en `render_peek`. Opcional: atajo para ciclar entre homónimos.
- **Sin datos o desfasado:** se reutilizan las frases fijas del detalle: `sin prompts observados` (`last.rs:71`), `sin observación`, `host sin observación actual`; nunca se llena un hueco.
- **Accesibilidad:** todo en texto; el color solo acompaña. Es la opción más legible con lector de pantalla.

## 4. Comparativa

| Criterio | A · dos líneas | B · apodo + chip | C · tarjeta al enfocar |
|---|---|---|---|
| Claridad de un vistazo | Alta (dice herramienta/estado) | Alta si el apodo es bueno; media si no | Baja (hay que seleccionar) |
| Coste de ancho/alto | +1 fila por agente | 0 filas; usa ~8–10 celdas del nombre | 0 en la lista; +alto en la tarjeta |
| Coste de implementación | Medio: datos por fila + dos líneas | Medio-alto: apodo, chip, leyenda, pruebas | Bajo: reutiliza `detail::Model` |
| Dependencia de datos | Herramienta actual (siempre disponible con hooks) y prompt | Prompt con texto (captura activada) | Los mismos que el detalle hoy |
| Riesgo de ruido/parpadeo | Medio-alto (cambia con cada herramienta) | Bajo (apodo fijo; chip pequeño) | Bajo |
| Degradación sin datos | Cae a palabra de estado y edad | Cae a nombre del programa | Frases fijas ya existentes |
| Afecta al radar clásico | Sí (se puede replicar) | Sí | No |

## 5. Recomendación

**Hacerlas en este orden: C como primer paso, luego A con una línea estable, y dejar B para después.**

Razonamiento:

1. **C es la base segura.** No cuesta ancho ni tubería de datos nueva, y añade a la tarjeta lo que hoy falta (tarea y herramienta actual). Ya reduce la necesidad de abrir la terminal.
2. **A es lo que de verdad resuelve «2 Claude parecen iguales»**, porque la diferencia se ve sin interactuar. Para controlar el parpadeo, la segunda línea muestra **la tarea** (estable) cuando existe y la herramienta solo como sufijo/estado, y solo se refresca como mucho cada ~1–2 s (el host ya se sondea cada 250 ms, `docs/aether-tui.md`, «Hosted agents before telemetry»).
3. **B tiene el mejor ahorro de espacio**, pero depende de una heurística de apodos y de captura de texto activada; conviene decidirlo con datos reales de cuántos prompts llegan con texto.

**Primer corte mínimo (solo A reducida, sin apodos ni chips):**

- `RadarRow` gana `doing: Option<String>` (≤ 18 celdas), rellenada solo para sesiones raíz **visibles y no plegadas**.
- Orden de contenido: tarea (primera frase del prompt, si hay texto) → herramienta abierta con su detalle → palabra de estado.
- Solo cuando hay **2 o más raíces del mismo programa en el mismo proyecto** (el caso del problema); si no, el riel queda como hoy. Así no se ensucia el caso común.
- Pruebas: dos Claude y dos agy con datos distintos, sin prompt, sin observación actual y subagente esperando permiso.

## 6. Preguntas abiertas para Diego

1. ¿Prefieres que la segunda línea diga **para qué** (tarea) o **qué hace ahora** (herramienta)? Es la decisión que más cambia A.
2. ¿Aceptas ocupar 2 filas por agente solo cuando hay homónimos, o prefieres dos filas siempre?
3. ¿La captura de texto de prompts está activada normalmente? Sin ella, A y B pierden la tarea y quedan con la herramienta y el estado.
4. ¿Quieres ensanchar el riel (24 → 28–30) si el ancho es lo que limita? Hoy es una constante fija (`layout.rs:235`) y mover esa constante cambia el reparto con el chat.
5. ¿Los apodos automáticos (B) te parecen aceptables aunque sean aproximados, o solo quieres alias manuales?

## 7. Fuentes (evidencia en el código)

- `src-tauri/src/tui/roster.rs:54` (`LEFT`), `:69` (`GAP_Y`), `:243-257` (`Family` y su `label`), `:306-312` (nombre + alias), `:569-582` (puntos de subagente, cursor), `:586-653` (`rail`: filas del riel, una línea por sesión).
- `src-tauri/src/tui/layout.rs:233-241` (`RAIL_FROM = 100`, `RAIL_W = 24`).
- `src-tauri/src/tui.rs:3354-3412` (`render_peek`: lo que muestra la tarjeta bajo el riel).
- `src-tauri/src/tui/radar.rs:66-81` (`state_word`), `:112-139` (`RadarRow`), `:126-128` (rol de subagente solo para la sesión abierta).
- `src-tauri/src/tui/theme.rs:108` (`display_name`), `:129-138` (`state_glyph`).
- `src-tauri/src/tui/detail.rs:110-141` (`detail::Model`: prompt, herramientas abiertas, comandos, archivos, subagentes, mensaje).
- `src-tauri/src/tui/last.rs:71-87` (`find_prompt`, `NO_PROMPT`).
- `src-tauri/src/assistant.rs:694-707` (`SessionRow` con `prompt`), `:731` (`session_rows`).
- `src-tauri/src/aether/agents.rs:237-246` (`doing`), `:579-660` (`Tool`, `Command`, `Activity`, `SubAgent`, `Observed`).
- `src-tauri/src/model.rs:69-121` (`AgentEvent`: `tool`, `detail`, `text`, `actor`), `:16-41` (`Kind`).
- `docs/aether-tui.md` § «Riel · Órbita: the rail» (comportamiento actual del riel) y «Hosted agents before telemetry» (frescura del host).
