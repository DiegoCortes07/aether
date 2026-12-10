# Propuestas de diseño para el chat de AETHER

Fecha: 2026-12-07. Base leída: commit `97b6ca5`.

**Estado:** implementadas las propuestas 1 y 3 a 10 (2026-12-07). La 2, movimiento reducido, se descartó por decisión del usuario, así que las transiciones de la 10 no tienen interruptor. El diagnóstico y los bocetos describen el chat anterior a esos cambios; su aspecto actual está en `docs/aether-tui.md`.

**Alcance de la evidencia:** todo sale de leer el código. No se ejecutó la TUI, no se generó la vista previa HTML y nada se probó en pantalla. Las razones de contraste se calcularon con la fórmula WCAG 2.x sobre los valores RGB del código. Los bocetos son ASCII: muestran estructura, no color.

## Resumen

El chat ya tiene una base visual cuidada: paleta propia, Markdown con color, tarjetas, selector con botones y un reloj de animación limitado a 10 fps. Le falta acabado, no un rediseño. Lo que más aporta, en este orden:

1. **Corregir contrastes.** En el tema `claro`, el título de la tarjeta «terminó su tarea» queda en 1,02:1, casi invisible según el cálculo.
2. **Dar formato a la respuesta mientras llega.** Hoy llega como texto gris con el Markdown crudo y cambia de golpe al terminar.
3. **Mostrar cuánto queda para responder una confirmación.** Caduca a los 60 s y el chat no lo dice.
4. **Ordenar el rastro de herramientas**, con duraciones legibles y columnas alineadas.

Ninguna propuesta necesita dependencias nuevas. La única opcional está marcada en la propuesta 7.

---

## 1. Diagnóstico: lo observado en el código

### 1.1 Qué superficie es «el chat»

El encargo habla de interfaz de escritorio y TUI. En el repositorio solo queda la TUI: `docs/aether-design-plan.md` indica que la interfaz de escritorio fue eliminada, y no hay HTML, CSS ni componentes web de producto. Todo lo que sigue trata de la TUI (Rust, `ratatui` 0.30).

La interfaz por defecto es «Riel · Órbita» (`DEFAULT` en `src-tauri/src/tui/interface.rs`). En ella el chat va en el centro, sin caja, sin estrellas y sin el planeta, que está en la columna derecha. Las propuestas se piensan primero para esa vista y deben funcionar también en la clásica.

### 1.2 Quién pinta cada cosa

| Parte | Archivo y función |
|---|---|
| Composición del panel | `src-tauri/src/tui/chat.rs`, `render` (1779) |
| Qué se dibuja por tipo de entrada | `chat.rs`, `entry_lines` (1415) |
| Mensaje del usuario | `chat.rs`, `user_lines` (849) |
| Respuesta final | `chat.rs`, `answer_body` (1022) y `markdown` (1093) |
| Texto en curso e intermedio | `chat.rs`, `marked` (873) |
| Bloques de código | `chat.rs`, `code_rows` (976) y `code_colours` (933) |
| Herramienta terminada | `chat.rs`, rama `Entry::Tool` (1446) |
| Herramienta en uso y fila viva | `chat.rs`, `tool_line` (1671) y `activity_line` (1643) |
| Tarjeta de confirmación | `chat.rs`, `confirm_lines` (1185) y `part_rows` (1254) |
| Botones de decisión | `src-tauri/src/tui/chat/selector.rs`, `draw` |
| Pendientes | `src-tauri/src/tui/chat/constellation.rs`, `lines` |
| Chat vacío | `src-tauri/src/tui/chat/welcome.rs`, `lines` |
| Estado del turno, scroll y eventos | `src-tauri/src/tui/chat/panel.rs`: `animate` (1620), `poll` (2052), `sync_question` (1991) |
| Cabecera y caja de entrada del riel | `src-tauri/src/tui.rs`: `render_rail` (3118), `render_input_box` (3266), `render_input` (4007) |
| Colores, píldoras y temas | `src-tauri/src/tui/theme.rs` |
| Reloj de animación | `src-tauri/src/tui/motion.rs` |

### 1.3 Lo que ya existe y no hay que duplicar

- **Estados del turno:** `phase` traduce el estado del motor a «Escuchando», «Pensando», «Buscando información», «Ejecutando la acción» o «Escribiendo la respuesta», cada uno con su color.
- **Movimiento:** los spinners de las filas vivas, la estrella de la tarea en curso, el punto de las sesiones que trabajan y las lunas de la órbita. En reposo no se pide ningún fotograma.
- **Markdown:** títulos, listas, citas, reglas, negrita, código en línea y bloques con color básico.
- **Herramientas:** las llamadas de un turno son una sola fila en palabras («▸ 14 pasos · agentes, sesiones, git y más»), plegada desde la primera llamada, así que nada se mueve al terminar el turno. Ctrl+O despliega la actividad en foco: una fila por llamada con su argumento y su tiempo, y las seguidas de la misma herramienta plegadas («`read_file ×9`»). Decisión del 2026-12-09, tras comparar tres prototipos.
- **Confirmaciones:** tarjeta ámbar o rubí, partes separadas (acción, prompt, datos), botones numerados y estados abierta, vencida y cerrada.
- **Navegación:** barra de posición, «↓ N nuevos», búsqueda con Ctrl+F y `/copy [n|código]`.
- **Temas:** `constelación`, `alto-contraste` y `claro`, con pruebas de contraste en `src-tauri/src/tui/theme/tests.rs`.

### 1.4 Problemas observados

| # | Observación | Dónde |
|---|---|---|
| O1 | `GOLD` no está en la tabla `SOURCE` ni es mezcla de dos de sus colores, así que `/theme` no lo adapta. En `claro`, el título de la tarjeta de tarea terminada queda en 1,02:1 sobre su fondo. `GOLD` también se usa en la tarjeta de consumo, el selector de proveedor y el radar. | `theme.rs` (`SOURCE`, `derived`), `chat.rs` `done_lines` (1306) |
| O2 | `theme.rs` dice que `FAINT` es para reglas, «never for words», pero pinta palabras: el pie de fuentes, el cierre de la bienvenida y las ayudas de teclas del riel. Da 2,11:1 sobre la noche y 1,45:1 en `claro`; AA pide 4,5:1. | `chat.rs` `mute_sources_footer` (1034), `welcome.rs` (45), `tui.rs` (3179) |
| O3 | `MUTED` se usa como texto sobre fondos teñidos. Da 3,46:1 en la tarjeta dorada, 3,61:1 en la ámbar y 3,91:1 en la rubí. | `chat.rs` `done_lines`, `confirm_lines` (aviso de vencida), `part_rows` (etiquetas) |
| O4 | No hay ajuste para reducir el movimiento. `Clock::Still` existe, pero el programa siempre usa el reloj vivo fuera de las pruebas. | `motion.rs`, `tui.rs` (1955) |
| O5 | La respuesta en curso usa `marked`: gris, sin Markdown. Al llegar el `Say` final, el borrador se elimina y entra la versión con formato, de modo que cambian a la vez color, altura y saltos de línea. | `chat.rs` `Log::apply` (642), `drop_draft` (568), `entry_lines` |
| O6 | El mismo estado se escribe dos veces: en la píldora superior («pensando…») y en la fila viva («Pensando…»). | `chat.rs` `state_pill` (1744) y `activity_line` (1643) |
| O7 | Las duraciones de las herramientas salen siempre en milisegundos («42318 ms») y a continuación del texto, sin columna común. | `chat.rs`, rama `Entry::Tool` |
| O8 | La pregunta caduca a los 60 s (`QUESTION_MS`, `src-tauri/src/aether.rs`). La Bandeja muestra «caduca en N s» (`src-tauri/src/tui/inbox.rs`, 894); la tarjeta del chat solo avisa cuando ya venció. | `chat.rs` `confirm_lines`, `panel.rs` `Asked` |
| O9 | No hay tablas Markdown: una línea con `\|` se trata como prosa y se reajusta, con lo que pierde las columnas. | `chat.rs` `markdown` (1093) |
| O10 | Una línea de código larga se corta cada `room` celdas sin señal de que continúa. | `chat.rs` `code_rows` (976) |
| O11 | Un error es texto rubí sin jerarquía ni siguiente paso; un aviso es texto gris sin marca. | `chat.rs`, ramas `Entry::Error` (1505) y `Entry::Notice` (1502) |
| O12 | Un mensaje de una sola línea del usuario ocupa dos filas, porque «❯ tú» va en una fila propia. Ningún turno muestra su hora. | `chat.rs` `user_lines` (849) |
| O13 | `✔` (tarea terminada) y `⚠` (confirmación) tienen forma emoji en Unicode, contra la regla de glifos de `theme.rs`. Una consola puede dibujarlos con sus propios colores; falta verlo en una real. | `chat.rs` `done_lines` (1306), `confirm_lines` (1185) |

### 1.5 Restricciones técnicas que condicionan el diseño

- **Las filas se guardan en caché.** `Laid` y `Panel::rendered_rows` evitan recalcular la conversación. Un dato que cambie cada segundo dentro de una entrada anula esa ventaja.
- **La selección de texto depende de las filas.** `Selection::refresh` (`src-tauri/src/tui/selection.rs`) compara las filas completas, con sus estilos. Si una fila anterior al ancla cambia, aunque sea solo de color, la selección se invalida. Por eso **las animaciones deben pintarse sobre el búfer después de maquetar**, nunca dentro de las filas guardadas.
- **Los colores deben ser temáticos.** Cada color nuevo tiene que estar en `SOURCE` o ser mezcla de dos de sus colores.
- **Los glifos ocupan una celda** y no deben tener forma emoji (regla de `theme.rs`).
- **No siempre hay texto en curso.** En la ruta de `src-tauri/src/aether/latency.rs`, los motores de API directa no emiten `SayDelta`. El diseño tiene que verse bien cuando la respuesta llega entera.

---

## 2. Propuestas: ideas nuevas

Dificultad: **baja** es un cambio local de dibujo; **media** toca estado o varias funciones; **alta** requiere un módulo nuevo o cambiar el modelo de datos.

| # | Propuesta | Resuelve | Dificultad | Riesgo |
|---|---|---|---|---|
| 1 | Contraste garantizado en los tres temas | O1, O2, O3, O13 | Baja | Bajo |
| 2 | Ajuste de movimiento reducido | O4 | Media | Bajo |
| 3 | Respuesta con formato mientras llega | O5 | Media | Medio |
| 4 | Cabecera con una sola voz de estado | O6 | Baja | Bajo |
| 5 | Burbuja del usuario compacta, con hora | O12 | Media | Bajo |
| 6 | Rastro de herramientas alineado | O7 | Media | Medio |
| 7 | Código y tablas legibles | O9, O10 | Media | Medio |
| 8 | Confirmación con tiempo visible | O8 | Media | Medio |
| 9 | Errores y avisos con jerarquía | O11 | Baja | Bajo |
| 10 | Transiciones breves de llegada | Pulido | Media | Medio |

### Propuesta 1. Contraste garantizado en los tres temas

**Qué cambia**

- `GOLD` entra en `SOURCE`, con un valor propio en `alto-contraste` y en `claro`.
- Las palabras en `FAINT` pasan a `MUTED`. `FAINT` queda para líneas.
- El texto secundario sobre fondos teñidos pasa de `MUTED` a `NEUTRAL`: 7,17:1 en dorado, 7,47:1 en ámbar y 8,10:1 en rubí.
- `✔` pasa a `✓`, que ya se usa en el detalle y la Bandeja, y `⚠` pasa a `◆`, el glifo de espera de permiso del radar.
- Las pruebas de contraste cubren también los fondos de tarjeta.

**Por qué mejora.** Es texto que hoy cuesta leer, y en `claro` un aviso importante puede no verse.

**Dificultad:** baja. **Riesgo:** bajo. El pie de fuentes se notará algo más; para que siga en segundo plano basta con no darle negrita ni color. La tabla tiene tamaño fijo (34), así que hay que actualizarla en los tres temas a la vez.

**Archivos:** `src-tauri/src/tui/theme.rs`, `src-tauri/src/tui/theme/tests.rs`, `src-tauri/src/tui/chat.rs`, `src-tauri/src/tui/chat/welcome.rs`, `src-tauri/src/tui.rs`.

### Propuesta 2. Ajuste de movimiento reducido

**Qué cambia.** Un comando, por ejemplo `/movimiento reducido` y `/movimiento normal`, guardado como el tema o la interfaz. En modo reducido:

- el spinner es un glifo fijo, y las estrellas y lunas quedan quietas;
- el estado sigue diciéndose con palabras y los segundos siguen avanzando, una vez por segundo;
- las transiciones de la propuesta 10 se omiten.

**Por qué mejora.** Ayuda a quien se marea o se distrae con el movimiento, y sirve en conexiones remotas lentas. Conviene tenerlo antes de añadir cualquier animación.

```text
normal     ✧ ◓ Pensando…  12 s  ·  Ctrl+X para cancelar
reducido   ✧ ● Pensando…  12 s  ·  Ctrl+X para cancelar
```

**Dificultad:** media. Usar `Clock::Still` no basta: `Panel::animate` calcula su fotograma con `turn.started`, no con ese reloj, y `activity` obtiene los segundos a partir del fotograma. Hay que separar «segundos» de «glifo».

**Riesgo:** bajo. El modo normal no cambia.

**Archivos:** `src-tauri/src/tui/motion.rs`, `src-tauri/src/tui/settings.rs`, `src-tauri/src/tui/chat/panel.rs`, `src-tauri/src/tui/chat.rs`, `src-tauri/src/tui/chat/constellation.rs`, `src-tauri/src/tui/commands.rs`, `src-tauri/src/tui.rs`, `docs/aether-tui-commands.md`.

### Propuesta 3. Respuesta con formato mientras llega

**Qué cambia.** El borrador se dibuja con el mismo `markdown` que la respuesta final, en color de texto normal. Un cursor `▌` marca el final mientras llega texto. Los mensajes intermedios ya cerrados siguen en gris, para que no compitan con la respuesta.

**Por qué mejora.** Se puede leer desde la primera línea y desaparece el salto visual del final. Es el momento que más se mira en un chat.

```text
Hoy, mientras llega                     Propuesto, mientras llega

 ✧ ## Resultado                          ✧ Resultado
   Cambié **3 archivos**:                  Cambié 3 archivos:
   - `theme.rs`                            • theme.rs
   - `quo                                  • quo▌

                                         ✧ ◐ Escribiendo la respuesta…  8 s
```

**Detalles a resolver**

- Una marca sin cerrar (`**`, `` ` ``) ya se dibuja literal, porque `markdown` solo aplica estilo si el número de marcas es par. Al llegar el cierre, esa línea cambia. Se puede evitar cerrando la marca de forma provisional solo en la última línea.
- Un bloque de código sin cerrar ya se pinta como código hasta el final.
- El borrador y el mensaje intermedio comparten hoy `is_final: false`. Hay que distinguirlos, por ejemplo con `Log::draft`, e incluir esa diferencia en la clave de `Laid`.
- Los adornos de `accent_prose` y el rótulo «✧ Respuesta» deben aplicarse sin desplazar lo ya leído.

**Dificultad:** media. **Riesgo:** medio por rendimiento: cada fragmento vuelve a maquetar el borrador entero, que puede ser largo. Hay que medir con `src-tauri/src/tui/perf.rs` antes y después; si pesa, se congelan los párrafos cerrados y se recalcula solo el último.

**Archivos:** `src-tauri/src/tui/chat.rs`, `src-tauri/src/tui/chat/tests.rs`, `src-tauri/src/tui/perf.rs`.

### Propuesta 4. Cabecera con una sola voz de estado

**Qué cambia.** En «Riel · Órbita», la fila viva es la única que dice la fase del turno. La fila superior queda para lo que la fila viva no cuenta: pendientes y notas. La píldora «esperando tu respuesta» se mantiene, porque en ese momento no hay fila viva.

**Por qué mejora.** Menos palabras repetidas y una regla clara: arriba, el contexto; abajo, lo que está pasando.

```text
Hoy
 claude · claude-sonnet-5-5 · high                                  PLAN
✦──────────────────────────────────────────────────────────────────────✦
   pensando…  · ✦ Pendientes · 3
   …
 ✧ ◐ Pensando…  12 s  ·  Ctrl+X para cancelar

Propuesto
 claude · claude-sonnet-5-5 · high                                  PLAN
✦──────────────────────────────────────────────────────────────────────✦
 ✦ Pendientes · 3
   …
 ✧ ◐ Pensando…  12 s  ·  Ctrl+X para cancelar
```

**Dificultad:** baja. **Riesgo:** bajo. La fila viva ya permanece visible aunque se suba en el historial. En la vista clásica la píldora acompaña al planeta y puede quedarse.

**Archivos:** `src-tauri/src/tui/chat.rs` (`state_pill`, `render`) y sus pruebas.

### Propuesta 5. Burbuja del usuario compacta, con hora

**Qué cambia.** El texto empieza en la misma fila que `❯` y la hora va a la derecha, en tono secundario. La etiqueta «tú» desaparece: el fondo y `❯` ya identifican al autor. Los mensajes largos conservan la sangría.

**Por qué mejora.** Un mensaje corto pasa de dos filas a una, y la hora ayuda a orientarse en una conversación larga.

```text
Hoy
 ▒ ❯ tú                                                              ▒
 ▒   ¿qué está haciendo el subagente?                                ▒

Propuesto
 ▒ ❯ ¿qué está haciendo el subagente?                          14:32 ▒

 ▒ ❯ revisa el módulo del selector y dime si el modo claro     14:35 ▒
 ▒   conserva el contraste en las tarjetas                           ▒
```

(`▒` representa el fondo `USER_BG`.)

**Dificultad:** media. `Entry::User` solo guarda texto, así que hay que añadirle la hora. `AetherTurn` ya trae `ts`, de modo que los turnos recuperados con `/resume` pueden mostrar la suya.

**Riesgo:** bajo. La hora debe ir en `NEUTRAL`: `MUTED` da 4,11:1 sobre `USER_BG`. En paneles estrechos se omite. Al seleccionar con el ratón, la hora entraría en lo copiado si se arrastra la fila completa.

**Decisión tuya:** quitar «tú» cambia una elección anterior documentada en `docs/aether-tui.md`. Si prefieres conservarla, la hora puede ir en esa misma fila.

**Archivos:** `src-tauri/src/tui/chat.rs`, `src-tauri/src/tui/chat/panel.rs`, `src-tauri/src/tui/chat/tests.rs`, `docs/aether-tui.md`.

### Propuesta 6. Rastro de herramientas alineado

**Qué cambia**

- Cada llamada lleva un glifo de estado: `✓` bien, `✕` falló, `◆` te espera, spinner en curso. La palabra «falló» se conserva, para no depender del color ni del glifo.
- Las duraciones son legibles («840 ms», «4,2 s», «1 min 05 s») y van alineadas a la derecha.
- Una línea fina une las llamadas del mismo turno, y la que está en curso ocupa el último lugar de esa línea.
- Las llamadas correctas no dicen «ok»: el glifo basta.

**Por qué mejora.** Se lee de un vistazo qué hizo, qué falló y qué tardó. La herramienta en curso y la terminada pasan a ser la misma fila en dos momentos.

```text
Hoy
    read_file ×9  src/tui/chat.rs ok · 312 ms
    cargo_test  --lib tui::chat falló · 42318 ms
   ◓ usando  git_diff  main…HEAD …
 ✧ ◐ Ejecutando la acción…  51 s  ·  Ctrl+X para cancelar

Propuesto
   ├ ✓ read_file ×9   src/tui/chat.rs                           312 ms
   ├ ✕ cargo_test     --lib tui::chat                   falló · 42,3 s
   ╰ ◓ git_diff       main…HEAD
 ✧ ◐ Ejecutando la acción…  51 s  ·  Ctrl+X para cancelar
```

**Dificultad:** media. Una fila necesita saber si la sigue otra herramienta; `lay` ya conoce a los vecinos de cada entrada y hace un ajuste parecido para «✧ Respuesta».

**Riesgo:** medio. Muchas pruebas fijan el texto exacto de estas filas. En anchos pequeños debe ceder primero el argumento, luego la línea de unión, y nunca el nombre ni el fallo. No conviene plegar todo el rastro al terminar el turno: movería lo que se está leyendo e invalidaría una selección abierta.

**Archivos:** `src-tauri/src/tui/chat.rs` (`Entry::Tool`, `tool_line`, `lay`, `elapsed`), `src-tauri/src/tui/chat/tests.rs`, `src-tauri/src/tui/chat/panel/tests.rs`, `docs/aether-tui.md` (su descripción de estas filas ya no coincide con el código).

### Propuesta 7. Código y tablas legibles

**Qué cambia**

- **Código:** la primera fila muestra el lenguaje a la izquierda y el número de líneas a la derecha. Una línea cortada lleva `↳` en la columna de la barra en sus continuaciones. En el último bloque de la última respuesta, la cabecera recuerda `/copy código`.
- **Tablas:** `markdown` reconoce una tabla (fila de títulos y fila `---`) y la dibuja con columnas alineadas. Si no cabe, cada fila se muestra como una ficha «título: valor».

**Por qué mejora.** Los modelos responden a menudo con tablas, y hoy se ven como texto con barras. En el código, se distingue un salto real de uno causado por el ancho.

```text
Código
   ▎ rust                                                    4 líneas
   ▎ fn main() {
   ▎     let mensaje = "una línea larga que no cabe en el ancho del
   ↳ panel y continúa aquí";
   ▎ }

Tabla con espacio                       Tabla en un panel estrecho
   Archivo      Cambio      Riesgo         Archivo  theme.rs
   ───────────  ──────────  ──────         Cambio   +1 color
   theme.rs     +1 color    bajo           Riesgo   bajo
   chat.rs      3 ramas     medio          ───────────────
```

**Dificultad:** media; baja si se hace solo la parte de código. Las tablas obligan a que `markdown` mire varias líneas a la vez, porque hoy trabaja línea a línea.

**Riesgo:** medio.

- `markdown` también dibuja el último mensaje del agente en el detalle (`src-tauri/src/tui/detail.rs`, 674): hay que comprobar ambos sitios.
- El ancho se debe medir en celdas, no en caracteres.
- Una tabla a medio llegar (propuesta 3) puede cambiar de ancho con cada fila; conviene fijar las columnas al cerrarse la tabla.
- Contar las líneas exige leer el bloque completo antes de dibujar su cabecera.

**Dependencia opcional:** un resaltador completo, como `syntect`, sería una **dependencia nueva**. No la recomiendo ahora: aumenta el binario y trae temas que habría que traducir a los tres de Aether. El coloreado actual basta.

**Archivos:** `src-tauri/src/tui/chat.rs` (`markdown`, `code_rows`), `src-tauri/src/tui/chat/tests.rs`, y posiblemente un módulo nuevo `src-tauri/src/tui/chat/table.rs`.

### Propuesta 8. Confirmación con tiempo visible

**Qué cambia**

- Mientras hay una pregunta abierta, la fila viva dice «Esperando tu respuesta · caduca en 42 s», con las mismas palabras que la Bandeja.
- Una barra corta se vacía junto al número. En los últimos 10 s el texto pasa a negrita, sin parpadeo.
- El título se separa del cuerpo con una fila en blanco, para que se lea primero qué se va a hacer.
- Una tarjeta ya respondida se atenúa y conserva la respuesta elegida. Una vencida cambia su glifo por `○`.

**Por qué mejora.** Nadie debería descubrir que la pregunta caducó al intentar responderla. Además, la fila sigue visible aunque se haya subido en el historial.

```text
 ▌ ◆ Borrar la rama feat/old
 ▌
 ▌ Se ejecutará git branch -D feat/old en voybus.
 ▌
 ▌  ·      ⋆      ·    ·     ✦      ·
 ▌ ─●─  1  Sí    ─●─  2  No    ─●─  3  Otra respuesta

 ✧ ◆ Esperando tu respuesta  ·  caduca en 42 s  ━━━━━━━╌╌╌
```

**Dificultad:** media. `Asked` ya guarda `asked_at` y `expires_at`. El contador debe ir en la zona de filas vivas de `render`, **no dentro de la tarjeta**, para no invalidar la caché ni la selección cada segundo. El bucle ya despierta cada 250 ms (`TICK`); basta con redibujar cuando cambie el segundo.

**Riesgo:** medio, porque es una superficie de seguridad. El cambio es solo visual: no debe tocar qué teclas responden, la frase de las acciones peligrosas ni el plazo. Quien decide si venció sigue siendo el motor (`question_expires`). La fila nueva resta una fila a la conversación y hay que contarla en `set_view`, para que los clics sigan cayendo en los botones.

**Archivos:** `src-tauri/src/tui/chat.rs` (`render`, `confirm_lines`), `src-tauri/src/tui/chat/panel.rs`, sus pruebas y `docs/aether-tui.md`.

### Propuesta 9. Errores y avisos con jerarquía

**Qué cambia**

- **Error:** una tarjeta con barra rubí. La primera línea va en negrita y el resto, en texto normal. Si hay un mensaje que repetir, añade «`/retry` lo envía otra vez».
- **Aviso:** lleva delante `·`, para que no parezca prosa suelta.

**Por qué mejora.** Un error deja de ser un bloque rojo difícil de leer y dice cuál es el siguiente paso.

```text
Hoy
 ✕ El proveedor no respondió a tiempo
 Se agotaron 120 s de espera.

Propuesto
 ▌ ✕ El proveedor no respondió a tiempo
 ▌   Se agotaron 120 s de espera.
 ▌   /retry lo envía otra vez

 · respondió claude; codex falló: sin cuota
```

**Dificultad:** baja. Se reutiliza el patrón de barra de `done_lines`.

**Riesgo:** bajo. La sugerencia solo debe aparecer en errores de un turno de conversación: `finish_turn` también convierte en `Entry::Error` los fallos de comandos, y ahí `/retry` enviaría otra cosa. Nunca se reintenta solo.

**Archivos:** `src-tauri/src/tui/chat.rs`, `src-tauri/src/tui/chat/panel.rs` (`finish_turn`) y sus pruebas.

### Propuesta 10. Transiciones breves de llegada

**Qué cambia.** Tres transiciones de una sola pasada, todas de color y ninguna de posición:

| Momento | Efecto | Duración |
|---|---|---|
| Termina la respuesta | `✧` pasa de blanco a lavanda | 400 ms |
| Aparece una confirmación | la barra `▌` pasa de tenue a su color | 300 ms |
| Termina la tarea de un agente | el fondo dorado baja de intensidad hasta el habitual | 600 ms |

**Por qué mejora.** El ojo encuentra lo nuevo sin parpadeos ni texto que se mueva.

```text
fotograma     0 ms         100 ms       200 ms       300 ms
barra         ▌ 25 %       ▌ 50 %       ▌ 75 %       ▌ 100 %   (y queda quieta)
texto         visible y legible desde el primer fotograma
```

**Reglas**

- El texto nunca aparece gradualmente: es legible desde el primer fotograma.
- Se usa el reloj existente de 10 fps. Con 3 a 6 fotogramas, el efecto es un asentamiento breve, no un fundido continuo.
- Se pinta sobre el búfer, después de maquetar (véase 1.5).
- No hay transición con movimiento reducido, al recuperar historial con `/resume` ni si la entrada está fuera de la vista.

**Dificultad:** media. `Panel::moving` solo es cierto mientras hay un turno o una línea `!`; hay que prolongarlo hasta que acabe la transición y comprobar que luego vuelve al reposo. Los colores intermedios deben ser mezclas de dos colores de `SOURCE`.

**Riesgo:** medio. El principal es dejar el bucle despierto por error y gastar CPU en reposo; necesita una prueba con `Clock::Fake`. Depende de la propuesta 2.

**Archivos:** `src-tauri/src/tui/motion.rs`, `src-tauri/src/tui/motion/tests.rs`, `src-tauri/src/tui/chat/panel.rs`, `src-tauri/src/tui/chat.rs`.

---

## 3. Cómo se vería junto

Boceto de un turno con las propuestas 4 a 8, en «Riel · Órbita»:

```text
 claude · claude-sonnet-5-5 · high                                  PLAN
✦──────────────────────────────────────────────────────────────────────✦
│ ✦ Pendientes · 2                                                     │
│                                                                      │
│ ▒ ❯ limpia las ramas viejas de voybus                         14:32 ▒│
│                                                                      │
│   ├ ✓ git_branches   voybus                                   120 ms │
│   ╰ ✓ git_log ×3     feat/old                                 410 ms │
│                                                                      │
│ ✧ Respuesta                                                          │
│                                                                      │
│   Hay una rama integrada que se puede borrar:                        │
│                                                                      │
│   Rama        Último commit   Integrada                              │
│   ──────────  ──────────────  ─────────                              │
│   feat/old    hace 41 días    sí                                     │
│                                                                      │
│ ▌ ◆ Borrar la rama feat/old                                          │
│ ▌                                                                    │
│ ▌ Se ejecutará git branch -D feat/old en voybus.                     │
│ ▌                                                                    │
│ ▌ ─●─  1  Sí    ─●─  2  No    ─●─  3  Otra respuesta                 │
│                                                                      │
│ ✧ ◆ Esperando tu respuesta  ·  caduca en 42 s  ━━━━━━━╌╌╌            │
╎ ╭──────────────────────────────────────────────────────────────────╮ ╎
┊ │ ❯ escribe a AETHER                                               │ ┊
· ╰──────────────────────────────────────────────────────────────────╯ ·
```

Los datos son inventados. Para simplificar, el boceto omite la insignia de modo de la caja de entrada, las ayudas de teclas y la franja de estrellas del selector.

## 4. Orden de implementación

| Fase | Propuestas | Por qué en este orden | Cómo se comprueba |
|---|---|---|---|
| **A. Base accesible** | 1, 2 | Corrige defectos y pone el freno de movimiento antes de añadir animaciones | Pruebas de contraste en los tres temas y reloj falso |
| **B. Limpieza rápida** | 4, 9 | Cambios pequeños que se notan enseguida | Pruebas de filas y vista previa HTML |
| **C. El turno en curso** | 3, 6 | Es lo que más se mira; comparten la zona de texto en curso | Pruebas de borrador y de ancho, y `perf.rs` antes y después |
| **D. Decisiones y lectura** | 8, 7, 5 | 8 evita respuestas tardías; 7 y 5 mejoran la lectura | Pruebas de clics en botones, ancho en celdas y `/resume` |
| **E. Pulido** | 10 | Solo tiene sentido con lo anterior estable | El bucle vuelve al reposo y la selección no se invalida |

Cada propuesta puede ser una entrega independiente, salvo la 10, que necesita la 2. Si solo se hicieran tres, elegiría **1, 3 y 8**.

En cada fase conviene:

1. Añadir una escena a la vista previa (`src-tauri/src/tui/preview.rs`) y revisarla en los tres temas.
2. Probar en una consola real, ya que la vista previa HTML no reproduce la fuente ni el refresco del terminal.
3. Comprobar anchos de 42 y 100 columnas, que ya usan varias pruebas del chat.

## 5. Ideas descartadas

- **Limitar el ancho de lectura del chat.** `chat.rs` documenta que el chat usa a propósito todo el ancho.
- **Poner «AETHER» en cada respuesta.** El código recoge la decisión de que el nombre no se repita.
- **Animar el cielo o hacer aparecer el texto letra a letra.** Gasta fotogramas, distrae y retrasa la lectura.
- **Numerar las líneas de código.** Los números entrarían en lo copiado al seleccionar con el ratón.
- **Iconos emoji.** La consola los pinta con sus propios colores y a dos celdas de ancho.

## 6. Decisiones pendientes

1. **Propuesta 5:** ¿se quita la etiqueta «tú» o se conserva con la hora al lado?
2. **Propuesta 2:** ¿qué nombre lleva el comando? Sugiero `/movimiento`, en línea con `/interfaz`.
3. **Letras de color en la prosa:** `accent_prose` colorea hasta cuatro letras sueltas en respuestas largas. Es un adorno intencionado y con pruebas, pero puede parecer un fallo de dibujo. Sugiero revisarlo en pantalla y decidir si se mantiene.

## 7. Archivos leídos

Completos: `src-tauri/src/tui/theme.rs`, `src-tauri/src/tui/motion.rs`, `src-tauri/src/tui/chat/selector.rs`, `src-tauri/src/tui/chat/welcome.rs` y `src-tauri/src/tui/chat/constellation.rs`.

Casi completo: `src-tauri/src/tui/chat.rs`.

Las partes citadas o relacionadas: `src-tauri/src/tui/chat/panel.rs`, `src-tauri/src/tui.rs`, `src-tauri/src/tui/universe.rs`, `src-tauri/src/tui/interface.rs`, `src-tauri/src/tui/layout.rs`, `src-tauri/src/tui/selection.rs`, `src-tauri/src/tui/settings.rs`, `src-tauri/src/tui/inbox.rs`, `src-tauri/src/tui/preview.rs`, `src-tauri/src/tui/chat/tests.rs`, `src-tauri/src/aether/latency.rs`, `src-tauri/src/aether/native_turn.rs`, `docs/aether-tui.md` y `docs/aether-design-plan.md`.

Solo mediante búsquedas de líneas concretas: `src-tauri/src/tui/theme/tests.rs`, `src-tauri/src/tui/perf.rs`, `src-tauri/src/tui/detail.rs`, `src-tauri/src/tui/commands.rs`, `src-tauri/src/aether.rs` y `docs/aether-tui-commands.md`.

No se abrieron: `src-tauri/src/tui/motion/tests.rs` ni `src-tauri/src/tui/chat/panel/tests.rs`, salvo coincidencias de búsqueda. Se citan como archivos que un cambio tendría que actualizar.
