# Eliminar la UI de escritorio de Aether
Objective: remove the desktop (web/Tauri) UI, decouple what remains from the core and the TUI, add small bounded TUI animations.
Branch: aether/eliminar-la-ui-de-escritorio-de-aether-2db29f · Delivery: single-pr (the user integrates) · Runner: `cargo test --lib` from `src-tauri`, `node scripts/verify.mjs quick|full`.

## Specs

- S1: "Eliminar por completo la interfaz de escritorio (web/Tauri) de Aether" — commit 1 "retirar la UI de escritorio".
- S2: "desacoplarla del núcleo y de la TUI" — commit 2 "desacoplar lo que quede". "No borrar contratos de datos que la TUI o el núcleo necesiten; si el desacoplamiento lo exige, documentarlo."
- S3: "añadir animaciones pequeñas y acotadas dentro de la TUI Rust" — commit 3 "animaciones de la TUI". "animaciones a 10-15 fps como máximo, redibujado parcial de celdas que cambian, sin forzar layout por fotograma."
- S4: Acceptance: "cargo test --manifest-path src-tauri/Cargo.toml --lib ejecutado con resultado observado; node scripts/verify.mjs quick ejecutado con resultado observado; no quedan referencias a la UI de escritorio; tope de fps de las animaciones documentado; commits en la rama del worktree".
- S5: Constraints: "No mergear a main, no hacer push", "No añadir dependencias nuevas sin reportarlas", do not touch `src-tauri/src/aether.rs` (another agent's branch edits it).

## Tasks

- T1 [S1] inline — remove ui/, the `agent-radar` desktop binary, Tauri crates/config/commands/tray/toast surface, desktop-only scripts. Status: done, 8ee5db7.
- T2 [S2] inline + delegated sweep (context backstop) — move surviving helpers out of `lib.rs`, data-root identifier contract without tauri.conf.json, TUI texts/comments, README/CI/verify. Status: done, 369facc + 6a6d155.
- T3 [S3] delegated (context backstop) — TUI animations at 10 fps (`motion::FRAME` 100 ms, `MAX_FPS` 15 compile-time assert), ratatui cell diff. Status: done, see commit 3.

## Log

- L1 (2026-11-26): handoff `2db29f.md` — "Eliminar por completo la interfaz de escritorio (web/Tauri) de Aether y desacoplarla del núcleo y de la TUI, y añadir animaciones pequeñas y acotadas dentro de la TUI Rust." Plan: "1) Inventariar la UI de escritorio y sus acoplamientos. 2) Eliminarla y ajustar solo la configuración de build necesaria. 3) Verificar que el núcleo y la TUI compilan y pasan sus tests. 4) Añadir animaciones pequeñas en la TUI con tope de fps y redibujado parcial. 5) Ejecutar los tests de la TUI y node scripts/verify.mjs quick si existe."
- L2: inventory. Desktop = `ui/` (web page + 50 node tests), `src-tauri/src/main.rs` (bin `agent-radar` → `lib::run()`), `lib.rs` (AppState, ~90 `#[tauri::command]`, setup, exit), `tray.rs`, `notify/surface.rs` (TauriSurface), `terminal/commands.rs`, `tauri.conf.json`, `capabilities/`, `icons/`, `build.rs` (`tauri_build`), Cargo deps `tauri`, `tauri-build`, 3 plugins; scripts `build-desktop.ps1`, `smoke-app*`, `smoke-resident.ps1`, `window-list.ps1`, `aether-preview.*`. Couplings: `tui/root/tests.rs` pins the data-root identifier to `tauri.conf.json`; tests `observer_app_args.rs`/`terminal_host.rs` run the `agent-radar` exe for helper flags (shared `dispatch_helper`, aether-tui does the same); `tui/radar.rs` test uses `crate::hosted_id_for`; TUI chat text says to open the desktop app (the observer already creates the DB, `observer/headless.rs:93`). Core services the desktop alone wired (notifier, away log, verification scheduler via `observer::state`) stay as library code: no production runtime after removal (documented, not deleted).
- L3: decisions. Removed the desktop startup planner/event plumbing in `observer/` (dead after removal). Kept `observer::state` (verification + toasts + monitor + away composition; no production caller now, `#[allow(dead_code)]` with a comment), the `owner`/`unguarded` modes (the control channel refuses them), and every data contract (`aether_turns`, `ResidencySettings`, notify settings, data-root identifier `dev.diegocortes.agentradar`). Sprite parity with `ui/aether-render.js` became literal palette pins. Design prototypes (`scripts/aether-design-*.html`, `design/`) and historical docs (`docs/`, `reports/`, `research_notes/`, `odd/`) are left as records. `src-tauri/src/aether.rs` keeps 6 desktop mentions (another branch owns it).
