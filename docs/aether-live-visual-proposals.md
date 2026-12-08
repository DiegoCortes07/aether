# Investigación: visualización en tiempo real para `/live` en la TUI de Aether

**Veredicto ejecutivo:** Sí es técnicamente viable ver pruebas visuales de páginas web y TUIs directamente dentro del panel `/live` de `aether-tui` en Windows, **con límites claros de resolución y tasa de refresco**. La recomendación priorizada es una arquitectura progresiva en tres fases: (1) restaurar color `vt100` real en pruebas TUI y añadir telemetría + resaltado de acciones en Chromium; (2) renderizar capturas por paso dentro del panel `" pantalla en vivo "` con protocolos gráficos de terminal (`Sixel` en Windows Terminal ≥ 1.22 / WezTerm / VS Code, `Kitty` donde esté disponible y fallback universal `Halfblocks` TrueColor); y (3) añadir streaming acotado de frames JPEG a 2–4 FPS vía CDP (`Page.startScreencast` / `page.screencast`) con control de contrapresión y redibujo solo cuando cambia el frame.

> **Alcance de este documento:** Solo investigación y propuesta técnica. No modifica código de producto. Cada afirmación indica si está **verificada en el código**, respaldada por **evidencia técnica externa** o marcada como **hipótesis a validar en PoC**.

---

## 1. Resumen de la recomendación

| Prioridad | Capacidad | Qué resuelve | Viabilidad en Windows | Costo estimado |
| :--- | :--- | :--- | :--- | :--- |
| **P0 (Fase 1)** | TUI a color real (`vt100` con estilos) + resaltado de acciones en Chromium + `/live open` para capturas de navegador | Elimina la pantalla plana monocroma en TUI y hace visible qué elemento toca cada paso en el navegador y su última captura | **Alta** (reutiliza `vt100 = "0.18"` y patrones de `terminal_view/pane.rs`) | Bajo |
| **P1 (Fase 2)** | Render de capturas por paso dentro del panel `/live` (`Sixel` / `Kitty` / `Halfblocks` con `ratatui-image`) | Convierte `" pantalla en vivo "` en un visor visual real dentro de la terminal para `Target::Browser` y documentos PNG/JPEG | **Alta con salvaguardas ConPTY** (Sixel en WT ≥ 1.22, fallback Halfblocks en el resto) | Medio |
| **P2 (Fase 3)** | Streaming de frames JPEG en vivo (2–4 FPS) desde Chromium vía CDP con dirty-flag y pausa cuando `/live` está cerrado | Permite ver cargas SPA, animaciones e interacción en tiempo real sin salir de la terminal | **Media-Alta** (limitada a ~2–5 FPS estables en Sixel sobre Windows Terminal) | Medio-Alto |
| **P3 (Fase 4, opcional)** | Interfaces gráficas nativas no web (Electron vía CDP primero; Win32/WPF solo tras PoC de seguridad) | Extiende `/live` más allá de navegador/TUI sin abrir superficie de captura arbitraria del escritorio | **Media** (Electron) / **Baja** (Win32 genérico por seguridad y API WGC) | Alto |

---

## 2. Estado actual del código (verificado)

Todo lo descrito en esta sección fue verificado directamente en el repositorio actual (`src-tauri/src/`, `scripts/live-browser.cjs`, `src-tauri/Cargo.toml`, `docs/aether-live-test.md`).

### 2.1 Arquitectura y límites actuales de `live_test`

| Componente | Ubicación verificada | Comportamiento actual |
| :--- | :--- | :--- |
| Motor y estado global | `src-tauri/src/live_test.rs:20-47,260-342,423-479` | 4 objetivos (`Target::Tui`, `Web`, `Browser`, `Document`) y 10 acciones (`Expect`, `Press`, `HtmlContains`, `Goto`, `Click`, `Fill`, `ExpectText`, `Screenshot`, `Interact`, `Review`). Concurrencia estricta de **1 prueba activa** (`static RUN: Mutex<Option<Run>>`), hilo `"aether-live-test"`, máximo **20 pasos** (`MAX_STEPS = 20`), `Interact` entre `"1"` y `"60"` s. |
| Ejecución secuencial | `src-tauri/src/live_test/engine.rs:4-35` | `Outcome` (`Pending`, `Running`, `Passed`, `Captured(String)`, `KeySent`, `Failed(String)`). `engine::run()` ejecuta todos los pasos en orden sin detenerse tras un fallo. |
| TUI aislada (`pty.rs`) | `src-tauri/src/live_test/pty.rs:10-72,156-200,318-370` | Lanza `aether-tui --live-test-target` en PTY `32×112` (`portable-pty = "0.9"`, `TERM=xterm-256color`, `env_clear()`). Parsea con `vt100::Parser::new(32, 112, 0)`. Incluye handshake ConPTY `\x1b[6n` → `\x1b[1;1R`. **`Frame::text()` (`pty.rs:49-56`) llama a `self.parser.screen().contents()` y filtra a texto plano**, descartando todos los colores y atributos ANSI. |
| Navegador visible (`headed.rs` + `live-browser.cjs`) | `src-tauri/src/live_test/headed.rs:15-54,82-298`; `scripts/live-browser.cjs:11-294` | Lanza Node externo (`AETHER_LIVE_NODE`) + Playwright externo (`AETHER_LIVE_PLAYWRIGHT`) con Chromium visible, `env_clear()`, proxy loopback y cerca de origen estricto (`http://localhost:<puerto>` o `http://127.0.0.1:<puerto>`, sin popups, descargas, Service Workers ni WebSockets). `screenshot` ejecuta `page.screenshot({ ...options, type: 'png' })`, valida `<= 8 MiB` y guarda `live-test-<uuid>.png` (`wx`, `0o600`) en `Memory::live_data_dir()`. El canal Node → Rust solo devuelve códigos de estado de 1 línea (`ok`, `outside`, `closed`, `target_unavailable`, `step_failed`, `text_missing`, `capture_failed`). |
| HTTP básico (`web.rs`) | `src-tauri/src/live_test/web.rs:7-199` | Solo `HtmlContains` sobre `http://127.0.0.1:<puerto>` vía `ureq = "2"` sin JS ni redirecciones (`DEADLINE = 2s`, `MAX_BODY_BYTES = 1 MiB`). `web::open()` abre el navegador del usuario solo con `/live open`. |
| Documento local (`document.rs`) | `src-tauri/src/live_test/document.rs:20-112,115-313,506-576` | Valida extensión (`html`, `md`, `pdf`, `pptx`, `docx`, `png`, `jpg`, `jpeg`), raíz aprobada, ausencia de symlinks/hardlinks y huella SHA-256 (`ring = "0.17"`). No renderiza nada en la TUI; abre aplicación externa solo con `/live open`. |
| Persistencia | `src-tauri/src/persistence/live_journal.rs:8-45,260-267,333-346` | SQLite (`live_test_runs`, `live_test_steps`, `live_test_notes`). Guarda solo metadatos, estados, notas (≤ 20 notas, ≤ 240 chars) y el nombre base `live-test-<uuid>.png`. Nunca persiste pantallas, HTML ni valores de formulario. |

### 2.2 Qué llega hoy a la TUI y cómo se dibuja

```mermaid
flowchart LR
    subgraph "Productores actuales"
        PTY["pty.rs (Target::Tui)<br/>vt100::Parser 32x112"] -->|"Frame::text() (sin color)"| RUN
        BR["headed.rs + live-browser.cjs<br/>(Target::Browser)"] -->|"solo codigo 'ok' + nombre PNG en disco"| RUN
        WEB["web.rs (Target::Web)"] -->|"solo Passed/Failed + URL"| RUN
        DOC["document.rs (Target::Document)"] -->|"solo Passed/Failed"| RUN
    end
    RUN["live_test::RUN<br/>Snapshot { summary, screen, url }"] -->|"Panel::poll() cada 250ms"| VIEW["Viewer::render_full()<br/>live_test_view.rs:228-311"]
    VIEW -->|"Panel izquierdo (36 cols)"| STEPS["Pasos, barra y notas"]
    VIEW -->|"Panel derecho ('pantalla en vivo')"| PANE["Paragraph texto plano<br/>(vacio en Browser/Document)"]
```

Hechos clave verificados en `src-tauri/src/live_test.rs:252-283,358-421` y `src-tauri/src/tui/live_test_view.rs:228-333`:

1. **`Run::screen` solo existe para `Target::Tui`** (`live_test.rs:280`):
   `screen: matches!(plan.target, Target::Tui).then(|| Arc::new(pty::Screen::new()))`.
2. **`live_test::snapshot()` (`live_test.rs:403-421`)** expone únicamente `Snapshot { summary: String, screen: String, url: Option<String> }`, donde `url` se filtra a `Target::Web`.
3. **Para `Target::Browser`**, tanto `snapshot.screen` como `snapshot.url` llegan vacíos/`None`. En consecuencia, `Viewer::render_full()` (`live_test_view.rs:303-309`) dibuja literalmente `"Esta prueba no tiene una pantalla que mostrar aquí."` en todo el panel protagonista `" pantalla en vivo "`.
4. **Las capturas PNG de `Target::Browser` nunca se leen ni se muestran en la TUI**, y `live_test::preview_opener()` (`live_test.rs:358-382`) solo contempla `Target::Document` y `Target::Web`, por lo que ni siquiera `/live open` abre la captura generada.
5. **Stack de renderizado actual (`src-tauri/Cargo.toml:7-36`, `src-tauri/src/tui.rs:107,168`, `tui/guard.rs:26-138`)**:
   - `aether-tui` es el único cliente UI (`Cargo.toml:11` confirma que la app Tauri GUI fue retirada).
   - Usa `ratatui = "0.30"` (`crossterm = "0.29"`), `vt100 = "0.18"`, `portable-pty = "0.9"` y `png = "0.18"` (solo para pegado de portapapeles). No existen hoy `image` ni `ratatui-image`.
   - El loop principal (`run_loop_hosted`, `tui.rs:2172-2177,2388,2407`) hace `panel.poll()` cada `TICK = 250 ms` (4 Hz).
   - `Guard::enter(Console)` activa raw mode, pantalla alterna, cursor oculto, captura de ratón y eventos de foco sobre `CrosstermBackend::new(io::stdout())`.

---

## 3. Limitaciones actuales detectadas

1. **Panel `" pantalla en vivo "` ciego para pruebas web/navegador:** Aunque `headed.rs` ya lanza Chromium y genera PNGs de hasta 8 MiB, nada visual regresa a `live_test::Run` ni a `Viewer`.
2. **Pérdida innecesaria de fidelidad visual en `Target::Tui`:** `vt100::Parser` ya mantiene celdas con colores y estilos, pero `Frame::text()` los aplana a texto plano y `live_test_view.rs:304` pinta todas las filas en `theme::NEUTRAL`.
3. **Sin feedback visual de acciones en curso:** En `live-browser.cjs`, `click`, `fill`, `goto` y `expect_text` no capturan el estado antes/después ni resaltan el elemento objetivo en pantalla; el usuario en la TUI solo ve el cambio de estado `[Running]` → `[Passed]`/`[Failed]`.
4. **Sin streaming ni refresco continuo desde navegador:** El protocolo entre `headed.rs` y `live-browser.cjs` es síncrono petición-respuesta por paso (1 línea por comando en stdin/stdout). No puede emitir frames mientras corre `interact` (1–60 s) ni durante transiciones de una SPA.
5. **Acoplamiento al tick de 250 ms y sin canal push:** `Panel::poll()` sondea `live_test::snapshot()` cada 250 ms (`tui.rs:107`, `panel.rs:2124-2134`). Para capturas por paso basta, pero para streaming requiere separar decodificación/escalado del hilo UI y evitar re-codificar imágenes en cada tick si el frame no cambió.
6. **Sin soporte para GUIs nativas (no web):** `Target` solo cubre `Tui`, `Web`, `Browser` y `Document`. No existe adaptador para ventanas Win32/WPF/Qt/Electron.
7. **Restricciones del navegador temporal que afectan apps modernas:** `live-browser.cjs` bloquea WebSockets (documentado en `docs/aether-live-test.md:15`, lo que afecta HMR de Vite o dashboards en tiempo real) y no fija un viewport determinista en `newContext()`.

---

## 4. Realidad técnica de render visual en terminales Windows

Esta sección sintetiza **evidencia técnica externa** sobre terminales Windows y `ratatui-image`, distinguiendo claramente lo que requiere validación empírica en el equipo destino (**hipótesis**).

### 4.1 Soporte de protocolos gráficos por emulador en Windows

| Terminal en Windows | Sixel | Kitty Graphics | iTerm2 Inline | Halfblocks Unicode (`▀`/`▄` TrueColor) | Notas prácticas |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Windows Terminal (≥ v1.22)** | **Sí** (nativo vía ConPTY/OpenConsole) | No (solicitud abierta upstream) | No | **Sí** | Terminal por defecto en Windows 11. Sixel es la vía nativa de mayor fidelidad hoy. |
| **WezTerm (Windows)** | **Sí** | **Sí** | **Sí** | **Sí** | GPU/OpenGL propio; soporta los tres protocolos de píxeles sin depender de Sixel. |
| **VS Code Integrated Terminal** | **Sí** (opt-in) | Limitado / no estándar | **Sí** (opt-in) | **Sí** | Basado en `xterm.js` (`@xterm/addon-image`); requiere GPU acceleration y `terminal.integrated.enableImages = true`. |
| **Alacritty (oficial)** | No | No | No | **Sí** | Rechaza protocolos gráficos upstream; solo Halfblocks funciona sin forks. |
| **Windows Console Host (`conhost.exe` / `cmd` clásico) o WT < 1.22** | No / inconsistente | No | No | **Sí** (si soporta VT/24-bit) | Emitir secuencias Sixel/Kitty aquí imprime basura de escape en pantalla. |

### 4.2 Riesgos y límites críticos en Windows + Ratatui 0.30

- **Compatibilidad de crates (evidencia externa):** `ratatui-image` v12.0.0 soporta `ratatui = "0.30"` (la versión exacta presente en `src-tauri/Cargo.toml:31`).
- **Trampa de `Picker::from_query_stdio()` en Windows ConPTY (evidencia externa):** `ratatui-image` suele detectar capacidades escribiendo consultas ANSI a `stdout` y leyendo respuestas síncronas por `stdin`. Bajo ConPTY o cuando `crossterm` ya tomó el loop de entrada, esas consultas pueden colgarse, agotar timeout o inyectar secuencias crudas en la entrada. **Mitigación obligatoria:** nunca ejecutar `from_query_stdio()` dentro del loop activo; usar detección por entorno (`WT_SESSION`, `WEZTERM_EXECUTABLE`, `TERM_PROGRAM`) + configuración explícita de usuario + sonda opcional acotada con timeout corto antes de `Guard::enter()`, cayendo siempre a `Halfblocks` ante cualquier duda.
- **Sixel sobre UI en modo inmediato (`ratatui`):** Ratatui redibuja el buffer cada frame. Re-emitir un payload Sixel completo cada 250 ms satura el parser de Windows Terminal, dispara CPU y provoca parpadeo o corrupción de bordes adyacentes. **Mitigación obligatoria:** re-renderizar la capa gráfica solo cuando cambia `(frame_id, area_rect)` y aislar la región de imagen sin superponer widgets dinámicos encima.
- **Límite de legibilidad en terminal:** En un panel derecho típico de ~80×28 celdas:
  - Con **Sixel** (suponiendo celda ~8×16 px): área efectiva ~640×448 px — suficiente para ver layout, colores, estados visuales, modales, gráficos y títulos grandes, pero texto pequeño de 10–12 px de una página 1920×1080 escalada se vuelve borroso.
  - Con **Halfblocks** (`▀`/`▄`): resolución efectiva `80×56` "píxeles" — útil para detectar pantalla en blanco, layout general, colores dominantes y cambios bruscos, **no** para leer texto de la interfaz web.
- **Hipótesis a validar en PoC en Windows real:**
  1. *(Hipótesis)* El rendimiento y ausencia de parpadeo de `ratatui-image` Sixel dentro del layout `Riel · Órbita` (`live_test_view.rs:228-311`) con `EnableMouseCapture` activo en Windows Terminal ≥ 1.22.
  2. *(Hipótesis)* La tasa máxima sostenible de frames Sixel (estimada en 2–5 FPS para ~640×400 px) sin degradar la latencia de escritura en el chat inferior de Aether.
  3. *(Hipótesis)* Si el tamaño de celda reportado por ConPTY/Windows Terminal bajo DPI escalado (125%/150%) mantiene el aspect ratio correcto sin recortes de bordes.

---

## 5. Comparación de opciones de mejora

Se comparan cinco opciones de visualización (superando el mínimo de tres), evaluando viabilidad, costo, fidelidad y límites en Windows.

### 5.1 Matriz comparativa

| Criterio | Opción A: Capturas por paso en terminal (`Sixel`/`Kitty`/`Halfblocks`) | Opción B: Streaming de frames en vivo (CDP Screencast → terminal) | Opción C: TUI `vt100` a color + telemetría estructurada + resaltado en Chromium | Opción D: Ventana compañera / vista previa del navegador + galería local | Opción E: Captura de GUIs nativas de Windows (Win32/WGC/Electron) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **¿Se ve dentro de la terminal?** | **Sí** (imagen por paso/captura) | **Sí** (video/frames 2–4 FPS) | Parcial (solo TUI real; web es texto/metadatos) | **No** (requiere segunda ventana) | Sí si se acopla a Opción A/B |
| **¿Tiempo real?** | Por hitos (tras cada paso) | **Sí** (latencia ~250–600 ms) | Sí para TUI; por paso para web | **Sí** (60 FPS en Chromium nativo) | Depende de la tasa de captura |
| **Fidelidad visual en Windows** | Alta en Sixel/Kitty (~640×450 px); baja en Halfblocks | Media-Alta en Sixel (JPEG comprimido 2–4 FPS); baja en Halfblocks | 100% fiel en TUI; 0% píxeles en web | **100% nativa** (texto pequeño legible, DevTools) | Media en terminal; alta fuera |
| **Compatibilidad Windows** | WT ≥ 1.22 / WezTerm / VS Code (Sixel); universal con Halfblocks | Igual que A, más sensible a CPU/parpadeo en WT Sixel | **100% universal** (incluso `conhost` y SSH) | **100% universal** en escritorio Windows | Solo Windows local (no SSH/WSL headless) |
| **Costo de implementación** | Medio (`ratatui-image`, `image`, protocolo Node→Rust de frames) | Medio-Alto (CDP screencast, backpressure, worker de resize/encode) | **Bajo** (sin nuevos crates gráficos) | Bajo-Medio (layout de ventana + `/live open` para capturas) | **Alto** (WGC/Win32 o CDP Electron + nuevo modelo de seguridad) |
| **Riesgo de estabilidad / seguridad** | Medio (detección ConPTY, memoria de PNGs; mitigable con tope de bytes) | Medio-Alto (saturación de pipe/CPU si no hay ack y throttling) | **Muy bajo** | Bajo (reutiliza cerca de origen de `headed.rs`) | **Alto** en Win32 (riesgo de capturar otras ventanas privadas) |
| **Veredicto** | **Recomendada (Fase 2)** | **Recomendada con límites estrictos (Fase 3)** | **Recomendada como base inmediata (Fase 1)** | **Complemento imprescindible** (no sustituto) | **Diferir** (solo Electron vía CDP tras Fase 3) |

### 5.2 Análisis detallado por opción

#### Opción A — Capturas como imagen dentro de la terminal (`Sixel` / `Kitty` / `iTerm2` + fallback `Halfblocks`)
- **Cómo funciona:** `live-browser.cjs` toma capturas ligeras (JPEG/PNG redimensionado al viewport configurado, p. ej. `960×600` o `1280×800`) automáticamente tras cada paso mutante (`goto`, `click`, `fill`, `expect_text`, `screenshot`) o bajo demanda, y envía los bytes (o la ruta temporal en `live_data_dir`) a `headed.rs`. Un worker en Rust decodifica y prepara el estado de `ratatui-image` fuera del hilo de UI; `Viewer::render_full()` dibuja la imagen en el panel `" pantalla en vivo "` con un encabezado de contexto (URL, paso actual, timestamp, protocolo activo).
- **Por qué encaja bien:** Alinea el costo con lo que realmente necesita una prueba automatizada de hasta 20 pasos: en la mayoría de pasos el usuario quiere ver *cómo quedó la pantalla tras cada acción* y poder inspeccionar el último estado o pasar al paso anterior/siguiente sin parpadeo continuo.
- **Límites en Windows:** En terminales sin Sixel (Alacritty, `conhost`, WT antiguo) degradará a `Halfblocks`, donde la vista sirve como mapa visual pero no para leer tipografía pequeña. Requiere viewport controlado en Chromium (no 4K) para evitar imágenes gigantes y mantener legibilidad.

#### Opción B — Streaming de frames en tiempo real (`CDP Page.startScreencast` / `page.screencast`)
- **Cómo funciona:** `live-browser.cjs` abre una sesión CDP (`context.newCDPSession(page)`) o usa `page.screencast.start()` (disponible en Playwright moderno; **hipótesis:** verificar la versión mínima soportada por la instalación local de `AETHER_LIVE_PLAYWRIGHT`, ya que `docs/aether-live-test.md:17` menciona Playwright ≥ 1.48, mientras CDP `Page.startScreencast` funciona en cualquier Chromium vía `context.newCDPSession`). Emite frames JPEG escalados (`maxWidth: 960, maxHeight: 600, quality: 65, everyNthFrame: 2..3`) y solo envía `Page.screencastFrameAck` cuando Rust absorbió o descartó el frame previo (estrategia *latest-frame-wins* con canal acotado de capacidad 1).
- **Límites críticos en Windows:**
  - **No aspirar a 30–60 FPS en terminal:** En Sixel sobre Windows Terminal, emitir >5–8 FPS produce alta carga de CPU (cuantización a paleta de 256 colores + serialización ASCII Sixel + parsing en OpenConsole) y compite con la fluidez de escribir en el chat de Aether. Un tope de **2–4 FPS** con descarte de frames intermedios da sensación de "tiempo real" para pruebas UI sin ahogar la terminal.
  - **Pausa obligatoria cuando `/live` está oculto:** Si `Viewer.open == false`, no debe codificarse Sixel ni solicitarse streaming activo.
  - **Separación de canal:** El protocolo actual de `headed.rs` usa líneas JSON/texto de máximo 8 KiB (`MAX_LINE = 8192` en `live-browser.cjs:14`). Para frames (30–150 KiB en JPEG) conviene un canal dedicado (p. ej. archivo/pipe binario con framing de longitud o segundo descriptor / socket loopback autenticado) en vez de inflar `MAX_LINE` sin control.

#### Opción C — TUI a color real + telemetría estructurada + resaltado visual en Chromium
- **Cómo funciona:**
  1. En `pty.rs`, exponer las celdas/filas estilizadas de `vt100::Screen` (color fg/bg, negrita, inverso, posición del cursor) hacia `Snapshot`, reutilizando la conversión `vt100` → `ratatui::style::Style` que ya existe en `src-tauri/src/tui/terminal_view/pane.rs`.
  2. En `live-browser.cjs`, antes de ejecutar `click`/`fill`, inyectar un overlay visual efímero en la página (marco de color + etiqueta del paso durante ~250 ms antes de la captura/acción) y devolver metadatos acotados al panel (URL actual, título, tamaño del viewport, texto resumido del paso/elemento y coordenadas del bbox).
- **Límites:** Por sí sola no muestra píxeles web dentro de la terminal, pero multiplica el valor de las Opciones A, B y D: tanto en una captura Sixel como en la ventana de Chromium se ve *exactamente qué botón o campo está tocando la prueba*.

#### Opción D — Vista previa externa del navegador / visor local
- **Cómo funciona:** Aprovecha que `headed.rs` ya abre una ventana real de Chromium visible. Mejoras concretas:
  - Fijar tamaño/posición razonable del viewport de pruebas (p. ej. `1024×720`) para que conviva lado a lado con la terminal.
  - Extender `live_test::preview_opener()` (`live_test.rs:358-382`) para que `/live open` también abra la última captura PNG generada en una prueba `Target::Browser` (o un reporte visual HTML local estático con la línea de tiempo de capturas de la corrida).
- **Límites:** No cumple por sí sola el objetivo de verlo *desde dentro de la terminal*, pero sigue siendo el único camino con nitidez 100% nativa e interacción fluida de ratón/teclado durante `interact`.

#### Opción E — Interfaces gráficas nativas no web (Win32 / WPF / Electron / desktop apps)
- **Evaluación realista:**
  - **Apps basadas en Chromium/Electron** (p. ej. VS Code, apps Electron locales): pueden observarse con casi la misma tubería CDP (`Page.startScreencast` / `Page.captureScreenshot`) si se lanzan explícitamente en modo aislado con debugging loopback autorizado.
  - **Apps nativas genéricas de Windows (Win32/WPF/UWP/Qt):** requieren Windows Graphics Capture (`WGC`) o `PrintWindow`/`DXGI`, detección de HWND, y abren riesgos severos de privacidad/seguridad (captura accidental de ventanas superpuestas, credenciales o notificaciones del sistema) además de no tener automatización declarativa equivalente a Playwright. **No es recomendable incluirlas en las primeras fases.**

---

## 6. Recomendación priorizada

Adoptar una **arquitectura híbrida en 3 fases** (C → A → B, manteniendo D como escape de alta resolución):

1. **Principio de diseño 1 — Degradación elegante sin romper el chat:** El chat de Aether sigue siendo el centro. La capa visual en `/live` nunca debe bloquear el hilo de eventos (`tui.rs`), ni congelar ConPTY con probes síncronos, ni corromper la terminal si el usuario está en `conhost` o Alacritty.
2. **Principio de diseño 2 — Canal visual desacoplado de la bitácora SQLite:** Mantener intacta la invariante de privacidad/almacenamiento actual (`live_journal.rs:8-45`): los frames en vivo viven solo en memoria (ring acotado o último frame + mini-historial en RAM de la corrida activa); en disco solo persisten las capturas autorizadas en `live_data_dir()` con permisos `0o600`.
3. **Principio de diseño 3 — Misma tubería para capturas y streaming:** Construir en Fase 2 el `VisualFrame` + worker de escalado/protocolo `ratatui-image` dentro de `Viewer`, de modo que Fase 3 solo enchufe un productor continuo (CDP `Page.startScreencast`) al mismo consumidor visual.
4. **Principio de diseño 4 — Transparencia de modo visual:** Mostrar en el borde del panel `" pantalla en vivo "` el modo real activo (p. ej. `Sixel · 960×600`, `Halfblocks (fallback)`, `TUI color`) y un atajo/comando claro (`/live open`) cuando el usuario necesite nitidez de píxel completa.

---

## 7. Plan de implementación por fases y criterios de aceptación

### Fase 0 — PoC técnico corto en Windows (validación de hipótesis antes de comprometer arquitectura)

**Objetivo:** Validar las 3 hipótesis críticas en el entorno Windows real (Windows Terminal ≥ 1.22, WezTerm si está instalado, y `conhost`/fallback) sin alterar el flujo de producción de `/live`.

- **Actividades:**
  - Confirmar compatibilidad de `ratatui-image = "12"` con `ratatui = "0.30"` y `crossterm = "0.29"` en `src-tauri`.
  - Probar renderizado de una imagen PNG fija dentro de un `Rect` equivalente al panel derecho de `Viewer::render_full()` (`live_test_view.rs:296-310`) con `EnableMouseCapture` y el tick de `250 ms` activos.
  - Medir CPU, latencia de teclado en el compositor de chat y ausencia de parpadeo a 0 FPS (estático), 2 FPS y 4 FPS en Windows Terminal.
  - Validar detección de capacidades sin `Picker::from_query_stdio()` bloqueante en ConPTY (o con sonda previa a `Guard::enter` con timeout ≤ 150 ms + override por configuración).
- **Criterios de aceptación (Fase 0):**
  - [ ] Existe evidencia medida (FPS efectivos, uso de CPU, comportamiento bajo resize y escritura simultánea) en Windows Terminal y en un entorno fallback sin Sixel.
  - [ ] Cero secuencias de escape crudas visibles en consola no compatible y cero bloqueos al arrancar `aether-tui`.
  - [ ] Decisión documentada sobre el método definitivo de detección de protocolo en Windows.

### Fase 1 — Fidelidad TUI real, telemetría de pasos y apertura de capturas (sin nuevos crates gráficos)

**Objetivo:** Mejorar de inmediato lo observable en `/live` reutilizando lo que ya existe en el repositorio.

- **Archivos impactados previstos:** `src-tauri/src/live_test/pty.rs`, `src-tauri/src/live_test.rs`, `src-tauri/src/live_test/headed.rs`, `scripts/live-browser.cjs`, `src-tauri/src/tui/live_test_view.rs`, `docs/aether-live-test.md`.
- **Cambios previstos:**
  - En `pty.rs` y `live_test.rs`: preservar filas estilizadas de `vt100::Screen` (colores fg/bg y modificadores, filtrando secuencias de control) en `Snapshot` para `Target::Tui`, reutilizando la lógica de mapeo `vt100` → `ratatui` de `tui/terminal_view/pane.rs`.
  - En `live-browser.cjs` y `headed.rs`: devolver metadatos acotados de estado por paso (URL actual dentro del origen aprobado, título recortado, dimensiones del viewport y resultado de acción) y dibujar un resaltado visual temporal en el elemento objetivo antes de `click`/`fill` (solo dentro del Chromium de pruebas, sin alterar el DOM permanentemente).
  - En `live_test.rs` (`preview_opener()`): permitir que `/live open` abra la última captura `live-test-<uuid>.png` de la corrida actual de `Target::Browser` (validada en `live_data_dir()`), manteniendo la misma seguridad de rutas y sin restaurar permisos desde historial.
  - Fijar un viewport determinista por defecto en `newContext()` de `live-browser.cjs` (p. ej. `1024×720`) para capturas consistentes.
- **Criterios de aceptación (Fase 1):**
  - [ ] En `Target::Tui`, `" pantalla en vivo "` muestra colores y estilos reales de la TUI aislada sin filtrar caracteres de control al terminal anfitrión.
  - [ ] En `Target::Browser`, el panel muestra al menos URL actual, título de página, viewport y último elemento/acción ejecutada en lugar de un panel vacío genérico.
  - [ ] Durante `click` y `fill` en Chromium visible, el elemento objetivo se resalta visualmente antes de la interacción.
  - [ ] `/live open` abre la última captura generada en una corrida `Target::Browser` y rechaza corridas sin captura o restauradas del historial.
  - [ ] `node scripts/verify.mjs full` pasa en verde, incluyendo pruebas unitarias de `pty`, `headed`, `live_test_view` y `live-browser.test.cjs`.

### Fase 2 — Visor visual de capturas dentro de la terminal (`Sixel` / `Kitty` / `Halfblocks`)

**Objetivo:** Renderizar visualmente dentro del panel `" pantalla en vivo "` de `aether-tui` las capturas de `Target::Browser` (automáticas por paso y explícitas) y las imágenes locales de `Target::Document` (`png`/`jpg`/`jpeg`).

- **Archivos impactados previstos:** `src-tauri/Cargo.toml`, nuevo submódulo `src-tauri/src/tui/live_test_view/visual.rs` (o equivalente), `src-tauri/src/live_test.rs`, `src-tauri/src/live_test/headed.rs`, `scripts/live-browser.cjs`, `src-tauri/src/tui/live_test_view.rs`, `src-tauri/src/tui/settings.rs`.
- **Cambios previstos:**
  - Añadir `ratatui-image` + `image` (features mínimos: `png`, `jpeg`) y un selector de protocolo seguro en Windows (`auto` / `sixel` / `kitty` / `halfblocks` / `off` configurable en settings).
  - Emitir captura en memoria/archivo temporal ligero tras cada paso completado de `Target::Browser` (con tope de tamaño y timeout acotado, sin bloquear el resultado de la aserción si falla la vista previa).
  - Decodificar y escalar la imagen en un hilo dedicado de fondo para que `Viewer::render_full()` nunca decodifique PNG/JPEG en el hilo de UI; re-codificar el protocolo solo cuando cambie `(frame_seq, rect)`.
  - Mostrar pie de estado en el panel derecho con protocolo activo, resolución, número de paso capturado y atajo para alternar vista visual / texto o abrir con `/live open`.
  - Soportar navegación por las capturas en memoria de la corrida actual (p. ej. paso anterior/siguiente cuando la prueba termina).
- **Criterios de aceptación (Fase 2):**
  - [ ] Al correr una prueba `Target::Browser` con `/live` abierto, el usuario ve la imagen actualizada de la página web dentro de `" pantalla en vivo "` tras cada paso (`goto`, `click`, `fill`, `expect_text`, `screenshot`).
  - [ ] En Windows Terminal ≥ 1.22 renderiza en Sixel con aspect ratio correcto; en un terminal sin soporte gráfico (o con modo `halfblocks`) degrada automáticamente sin texto corrupto ni pánicos.
  - [ ] Si una captura de vista previa falla o tarda demasiado, el paso funcional de la prueba no se marca falsamente como fallido ni se bloquea el hilo del chat.
  - [ ] En `Target::Document` sobre `.png`/`.jpg`/`.jpeg`, el panel muestra vista previa visual respetando las mismas validaciones de raíz y SHA-256 de `document.rs` (sin enviar la imagen al chat ni a SQLite).
  - [ ] Redimensionar la terminal recalcula el `Rect` de imagen limpiamente sin dejar artefactos residuales sobre el chat ni la barra superior.

### Fase 3 — Streaming de frames en vivo a baja frecuencia (2–4 FPS) vía CDP

**Objetivo:** Mostrar evolución continua en tiempo real (cargas SPA, transiciones, ventana `interact` de 1–60 s) dentro del panel `/live`.

- **Archivos impactados previstos:** `scripts/live-browser.cjs`, `src-tauri/src/live_test/headed.rs`, `src-tauri/src/live_test.rs`, `src-tauri/src/tui/live_test_view.rs`, `src-tauri/src/tui/live_test_view/visual.rs`.
- **Cambios previstos:**
  - Incorporar streaming opcional basado en CDP `Page.startScreencast` (`format: 'jpeg'`, `quality: 60..70`, `maxWidth`/`maxHeight` ajustados al panel, `everyNthFrame` adaptativo) con canal binario dedicado de frames y política *latest-frame-wins* (capacidad 1 + `Page.screencastFrameAck` inmediato tras encolar/descartar).
  - Pausa automática del stream cuando `Viewer.open == false` (sin consumo innecesario mientras el usuario solo chatea) y reanudación al abrir `/live`.
  - Límite duro de tasa de render (2–4 FPS por defecto en Sixel; configurable) y presupuesto de bytes por frame (p. ej. ≤ 512 KiB JPEG) para proteger memoria y latencia del chat.
  - Evaluar opción de modo `headless` opt-in para pruebas sin paso `interact`, manteniendo el Chromium visible por defecto cuando el plan incluya `interact` o cuando el usuario pida verlo en ventana real.
- **Criterios de aceptación (Fase 3):**
  - [ ] Durante una carga SPA o un paso `interact`, el panel `/live` actualiza visualmente la pantalla a 2–4 FPS sin congelar la escritura en el input de Aether.
  - [ ] Cerrar el panel con `/live close` detiene el procesamiento/render de frames en ≤ 500 ms sin cancelar la prueba en curso.
  - [ ] Ante pérdida o saturación del canal de frames, la prueba funcional continúa y degrada automáticamente a capturas por paso (Fase 2) con un aviso discreto en el panel.
  - [ ] La memoria del proceso `aether-tui` se mantiene acotada (sin acumulación de buffers de frames) durante una corrida larga con `interact` de 60 s.

### Fase 4 (opcional / futura) — Aplicaciones gráficas locales no web

**Objetivo:** Solo si tras Fase 3 persiste necesidad real de probar apps de escritorio locales fuera del navegador.

- **Prioridad sugerida:**
  1. **Apps Electron locales** lanzadas en sandbox/puerto CDP loopback dedicado (reutilizan la mayor parte de `headed.rs`, `visual.rs` y el modelo de cerca de origen).
  2. **Apps Win32/WPF nativas:** requiere investigación independiente de seguridad (evitar fuga de ventanas ajenas en `Windows.Graphics.Capture`), permisos explícitos por HWND y estrategia de automatización (UI Automation), por lo que **no** debe acoplarse al diseño de Fases 1–3.
- **Criterio de entrada (gate):** Solo iniciar tras validar uso real de Fases 1–3 y definir un modelo de aislamiento equivalente al de `pty.rs` y `headed.rs`.

---

## 8. Registro de evidencia vs. hipótesis

| Afirmación | Clasificación | Fuente |
| :--- | :--- | :--- |
| `Run::screen` solo se inicializa en `Target::Tui`; `Browser` y `Document` dejan `screen` vacío | **Verificado en código** | `src-tauri/src/live_test.rs:280,403-421` |
| `pty.rs` usa `vt100::Parser` (`32×112`) pero `Frame::text()` descarta estilos ANSI | **Verificado en código** | `src-tauri/src/live_test/pty.rs:10-11,49-56,68-72` |
| `headed.rs` + `live-browser.cjs` generan PNG `live-test-<uuid>.png` (≤ 8 MiB) pero solo devuelven códigos de 1 línea y `live_test_view` nunca lee el PNG | **Verificado en código** | `src-tauri/src/live_test/headed.rs:111-119,274-298`; `scripts/live-browser.cjs:232-257`; `src-tauri/src/tui/live_test_view.rs:295-311` |
| `preview_opener()` soporta solo `Target::Document` y `Target::Web`, no `Target::Browser` | **Verificado en código** | `src-tauri/src/live_test.rs:358-382` |
| `aether-tui` usa `ratatui = "0.30"`, `crossterm = "0.29"`, `vt100 = "0.18"`, sin `image`/`ratatui-image` ni frontend Tauri | **Verificado en código** | `src-tauri/Cargo.toml:7-36`; `docs/ARCHITECTURE.md:32` |
| Windows Terminal ≥ 1.22 soporta Sixel nativamente vía ConPTY y no soporta Kitty; WezTerm soporta Sixel y Kitty; Alacritty no soporta protocolos gráficos | **Evidencia técnica externa** | Documentación/issues públicos de Windows Terminal, WezTerm, Alacritty y VS Code (`xterm.js`) |
| `ratatui-image` v12.0.0 soporta `ratatui = "0.30"`; `Picker::from_query_stdio()` puede fallar/bloquear en Windows ConPTY | **Evidencia técnica externa** | `crates.io` / issues públicos de `ratatui-image` |
| CDP `Page.startScreencast` y Playwright `page.screencast` permiten streaming JPEG con control de tamaño, calidad y `everyNthFrame` | **Evidencia técnica externa** | Documentación de Playwright y Chrome DevTools Protocol |
| Tasa estable de 2–4 FPS en Sixel sin parpadeo dentro de `Riel · Órbita` con `EnableMouseCapture` y escalado DPI en Windows | **Hipótesis (validar en Fase 0)** | Requiere medición empírica en Windows Terminal real |
| Disponibilidad de `page.screencast` vs. `context.newCDPSession` en la instalación `AETHER_LIVE_PLAYWRIGHT` del usuario | **Hipótesis (validar en Fase 0/3)** | Depende de la versión exacta de Playwright instalada localmente (≥ 1.48 documentada en `docs/aether-live-test.md:17`) |
