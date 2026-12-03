# Supervised live review v2
Objective: durable, actionable review of isolated TUI, loopback SPA and approved local files. Branch: feat/live-test-view (e88d0ee); local Conventional Commits only, no PRs. Run: node scripts/verify.mjs quick + focused Rust/Node suites.
Delivery: exception-ok for total branch size (local only); forecast ~1,200–1,800 authored lines in coherent units.

## Specs
### S1
1. **Bitácora persistente + notas del usuario en vivo:**
- Persistir cada corrida de `live_test` en SQLite (`radar_memory.db`, o tabla dedicada en `persistence`) con su objetivo, pasos, resultados
(pasó/falló/motivo) y timestamp, para que no se pierda al iniciar otra corrida ni al cerrar Aether.
- Permitir anotar hallazgos mientras corre o después de terminar, tanto por comando (`/live note <texto>`) como desde el chat (herramienta de
AETHER para registrar una nota/observación del usuario ligada a la corrida y paso actual).
- Mostrar las notas registradas en el panel `/live` y en el resumen de la corrida.

### S2
2. **Recomendación y puente directo para corregir con un agente:**
- Al cerrar una corrida (o cuando el usuario pida revisar resultados/notas), AETHER debe poder leer el resumen persistido (pasos fallidos + notas
del usuario), **explicar en español simple** qué falló o qué quiere cambiar el usuario, **recomendar la corrección concreta** y ofrecer con
`options` lanzar un agente para corregirlo.
- Si el usuario acepta (o lo pide en el chat), AETHER prepara el encargo de corrección incluyendo automáticamente el objetivo probado, los pasos
fallidos y las notas del usuario, pasando por el flujo normal de recomendación/lanzamiento y confirmación de Radar (sin saltarse guardas de
seguridad).

### S3
3. **Pruebas web reales con navegador visible (Playwright opcional + fallback HTTP):**
- Mantener el adaptador HTTP actual como fallback seguro y rápido, y añadir un modo de **navegador real visible (`headed`)** cuando el objetivo
sea una URL local aprobada (`127.0.0.1:<puerto>` o `localhost:<puerto>`) y el usuario quiera ver e interactuar con una web moderna
(React/Vite/SPA).
- Soportar acciones básicas acotadas en el plan: `goto` (solo dentro del mismo origen loopback aprobado), `click` (por selector o texto), `fill`,
`expect_text` (sobre el DOM renderizado, no solo HTML crudo) y captura de pantalla opcional guardada en la carpeta local de Aether.
- Usar un runner ligero (por ejemplo script Node con Playwright si está instalado en el entorno, o detección limpia); si Playwright/navegador no
está disponible, informar claramente y ofrecer el modo HTTP básico sin romper nada.

### S4
4. **Revisión de documentos y archivos locales:**
- Añadir un objetivo `document` (o `file`) acotado a archivos locales dentro de las raíces aprobadas por Aether (ej. `.html`, `.md`, `.pdf`,
`.pptx`, `.docx`, `.png`, `.jpg`), nunca rutas de credenciales ni fuera de raíces permitidas.
- Permitir abrir el documento con la aplicación predeterminada del sistema operativo mediante `/live open` (Windows y Linux), mientras el usuario
conversa con AETHER en el chat, va registrando notas/cambios deseados (`/live note` o en lenguaje natural) y al final puede mandar un agente a
corregir el documento o su fuente.

### S5
5. **Invariantes y calidad:**
- El chat **nunca** se bloquea; `/live` sigue siendo solo lectura y cerrarlo no cancela la corrida.
- Mantener el código compartido portable entre Windows y Linux (sin acoplamientos innecesarios a Windows ni tocar `linux-port`).
- Aplicar desarrollo guiado por pruebas (tests unitarios + pruebas enfocadas del flujo completo de persistencia, notas, recomendación/handoff a
agente, web y documentos) y dejar `node scripts/verify.mjs quick` y las suites tocadas en verde.
- Actualizar `docs/aether-live-test.md` y `docs/aether-tui-commands.md` con ejemplos claros en español de cómo usar los 3 modos (TUI, web real y
documentos), las notas y el envío a un agente corrector.
- Commits pequeños y limpios con Conventional Commits en `feat/live-test-view`.

## Tasks
- T1 (S1/S5) SQLite journal and note commands — delegated storage, inline runner/UI. Implemented: 9dc97f1, 4ff268f. SQLite 5/5; persistence 226/226.
- T2 (S3/S5) Headed browser and HTTP fallback — delegated browser adapter/tests, inline plan. Implemented: ac0a16c, c8c7ed1. Node 10/10; Rust adapter 3/3; real headed Chrome SPA passed.
- T3 (S4/S5) Approved documents — delegated eligibility/opener, inline plan/UI. Implemented: 8096f00. Windows eligibility/identity/fake-opener tests 5/5.
- T4 (S2/S1/S5) Chat review to normal agent recommendation and confirmation — inline. Implemented: 4dfd342. Mock-host test confirms evidence in both cards, no launch on denial.
- T5 (S5) Spanish usage and verified closeout: fce473d, fdf6672. Final offline quick passed (Rust type checks + 84 JS tests); affected Rust suite 541 passed, 0 failed, 2 ignored; native Windows ConPTY and real headed Chrome separately passed.

## Log
L1 (request, verbatim):
Trabaja sobre esta misma rama (`feat/live-test-view`, partiendo de `e88d0ee`) para llevar el sistema de pruebas en vivo (`/live`) a una v2 realmente
    útil para el usuario en el día a día. Tienes autorización completa para implementar, probar y commitear en esta rama local (sin `git push`, sin PR y
    sin merge a `main`; no modifiques el worktree hermano `linux-port`).

    ### Objetivo
    Que el flujo de pruebas en vivo en Aether sirva no solo para la TUI aislada, sino también para **páginas web reales** y **documentos/archivos
    locales**, **anotando automáticamente hallazgos y notas del usuario** durante la revisión, y permitiendo que **AETHER recomiende qué corregir y
    ofrezca enviar un agente** (`recommend_agent` + `dispatch_mission` / `start_agent`) con todo ese contexto listo.

    ### Decisiones de producto cerradas (no preguntar, implementar directo)
    1. **Bitácora persistente + notas del usuario en vivo:**
       - Persistir cada corrida de `live_test` en SQLite (`radar_memory.db`, o tabla dedicada en `persistence`) con su objetivo, pasos, resultados
       (pasó/falló/motivo) y timestamp, para que no se pierda al iniciar otra corrida ni al cerrar Aether.
       - Permitir anotar hallazgos mientras corre o después de terminar, tanto por comando (`/live note <texto>`) como desde el chat (herramienta de
       AETHER para registrar una nota/observación del usuario ligada a la corrida y paso actual).
       - Mostrar las notas registradas en el panel `/live` y en el resumen de la corrida.

    2. **Recomendación y puente directo para corregir con un agente:**
       - Al cerrar una corrida (o cuando el usuario pida revisar resultados/notas), AETHER debe poder leer el resumen persistido (pasos fallidos + notas
       del usuario), **explicar en español simple** qué falló o qué quiere cambiar el usuario, **recomendar la corrección concreta** y ofrecer con
       `options` lanzar un agente para corregirlo.
       - Si el usuario acepta (o lo pide en el chat), AETHER prepara el encargo de corrección incluyendo automáticamente el objetivo probado, los pasos
       fallidos y las notas del usuario, pasando por el flujo normal de recomendación/lanzamiento y confirmación de Radar (sin saltarse guardas de
       seguridad).

    3. **Pruebas web reales con navegador visible (Playwright opcional + fallback HTTP):**
       - Mantener el adaptador HTTP actual como fallback seguro y rápido, y añadir un modo de **navegador real visible (`headed`)** cuando el objetivo
       sea una URL local aprobada (`127.0.0.1:<puerto>` o `localhost:<puerto>`) y el usuario quiera ver e interactuar con una web moderna
       (React/Vite/SPA).
       - Soportar acciones básicas acotadas en el plan: `goto` (solo dentro del mismo origen loopback aprobado), `click` (por selector o texto), `fill`,
       `expect_text` (sobre el DOM renderizado, no solo HTML crudo) y captura de pantalla opcional guardada en la carpeta local de Aether.
       - Usar un runner ligero (por ejemplo script Node con Playwright si está instalado en el entorno, o detección limpia); si Playwright/navegador no
       está disponible, informar claramente y ofrecer el modo HTTP básico sin romper nada.

    4. **Revisión de documentos y archivos locales:**
       - Añadir un objetivo `document` (o `file`) acotado a archivos locales dentro de las raíces aprobadas por Aether (ej. `.html`, `.md`, `.pdf`,
       `.pptx`, `.docx`, `.png`, `.jpg`), nunca rutas de credenciales ni fuera de raíces permitidas.
       - Permitir abrir el documento con la aplicación predeterminada del sistema operativo mediante `/live open` (Windows y Linux), mientras el usuario
       conversa con AETHER en el chat, va registrando notas/cambios deseados (`/live note` o en lenguaje natural) y al final puede mandar un agente a
       corregir el documento o su fuente.

    5. **Invariantes y calidad:**
       - El chat **nunca** se bloquea; `/live` sigue siendo solo lectura y cerrarlo no cancela la corrida.
       - Mantener el código compartido portable entre Windows y Linux (sin acoplamientos innecesarios a Windows ni tocar `linux-port`).
       - Aplicar desarrollo guiado por pruebas (tests unitarios + pruebas enfocadas del flujo completo de persistencia, notas, recomendación/handoff a
       agente, web y documentos) y dejar `node scripts/verify.mjs quick` y las suites tocadas en verde.
       - Actualizar `docs/aether-live-test.md` y `docs/aether-tui-commands.md` con ejemplos claros en español de cómo usar los 3 modos (TUI, web real y
       documentos), las notas y el envío a un agente corrector.
       - Commits pequeños y limpios con Conventional Commits en `feat/live-test-view`.

    Al finalizar, entrégame un resumen corto en español con: qué quedó funcionando, cómo probar cada modo paso a paso y qué pruebas corrieron en verde.

L2: “te autorizo todo!” authorizes gpt-6.2-sol high in place of the unavailable explorer/writer. Original local-only delivery constraints unchanged. Parallel leaf units own disjoint surfaces; shared files have one integration owner. RDD off by clone. Preserve pre-existing .atl changes.

L3: Release-workflow fixture used LF-only job headings, failing on this CRLF checkout (9/10). bb7e9aa normalizes the fixture text without changing release behavior; 10/10 after fix.
L4: Runtime keeps DB and browser/file opening off the viewer thread. Origin-pinned ephemeral Chromium uses both a loopback transport fence and context interception. Direct document opening uses a process-local checked file binding, never journal authority. Unknown/unfinished activity is not marked successful. RDD remains off at clone scope.
L5: Independent verification of fce473d: scratch Node browser suite 10/10; frozen Windows libtest live_test 42 passed, 2 ignored. No reproduced guard/order blocker. Legacy TUI and HTTP plan validation/description and viewer open/close outputs matched e88d0ee byte-for-byte in the bounded differential. Windows document checks used a fake final opener; no office application was launched.
L6: The broader tests exposed clipped /live help in the command list and typed-command popup. fdf6672 shortens only the popup text; detailed usage stays in documentation. On that frozen source: node scripts/verify.mjs quick passed (84 Node tests plus both Rust crates typechecked). From src-tauri with the wrapper's temp directory: cargo test --offline --lib -- live_test aether::dispatch:: persistence:: tui::commands:: u6_ --test-threads=3 — 541 passed, 0 failed, 2 ignored, 4353 filtered; both original failures passed. Native Windows PTY smoke passed separately before the help-text-only correction. The Chrome smoke exercised a synthetic SPA, screenshot and an ordinary disallowed cross-origin redirect (zero requests at the other server).
L7: No live provider/real correction agent launch, native Linux execution, or full unfiltered libtest run claimed. No remote delivery or sibling-worktree edits. Retain the system-temp test fixtures if host cleanup is denied; they are outside the repository.
