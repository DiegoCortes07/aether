# Aether experience foundations (DeepSeek, hub, diffs, copilot chat)
Branch: feat/deepseek-support (Unit 1). Delivery: ask-on-risk. Runners: `cargo test --lib` (src-tauri), `npm test` (node --test ui/*.test.cjs).
Baseline before changes: cargo 482 pass / 2 ignored; node 318 pass / 12 skipped / 0 fail.

## Specs
- S1 Gentle Shell sessions whose provider is `deepseek` (model `deepseek-*`, `deepseek/*`) appear in Aether like Codex/Claude ones: `Agent::Deepseek`, serialized `"deepseek"`; mapped in `agent_for_provider` and `agent_for_model`; registered in `ui/app.js` `AGENTS` with label "DeepSeek" and colour `#4D6BFE`.
- S2 A DeepSeek JSONL emits events and links to parent/child sessions (pi_watcher candidates).
- S3 Header card for DeepSeek: "Gasto acumulado (ej. `$0.18 USD`)", "Tokens totales (Input / Output)", "Porcentaje de ahorro por Cache Hit". Source: `usage: { input, output, cacheRead, cost }` of each assistant message (real files: `cost` is an object, total in `cost.total`). Period approved by the user: "hoy" (local day), all-time total in the tooltip.
- S4 User asked: "si necesito que implementes cuanto saldo restante de uso queda para deepseek". Remaining balance via DeepSeek `GET /user/balance` (`is_available`, `balance_infos[{currency,total_balance,granted_balance,topped_up_balance}]`). Key source chosen by the user: field in Aether settings, stored in the Windows credential store, sent only to api.deepseek.com, never logged nor shown.
- S5 (Unit 4, not started) AETHER chat redesign.
- S10 (Unit 3) "Extraer la lista de `touched_files` ya recopilada en `session_records` y exponerla de forma visible en la sesión. Al hacer clic en un archivo tocado: 1. Abrir un visor de Diff modal/cajón lateral estilo GitHub (`+verde` para adiciones, `-rojo` para supresiones) con números de línea. 2. Incluir un botón de acción rápida *"Abrir en Editor"* que invoque el editor predeterminado del sistema (ej: `code --goto <path>`)." Assumptions: the visible list is the card's existing "Archivos" zone (built live from tool events, same data the session records keep); events carry only path and +N/-M, never content, so the diff is `git diff HEAD` of that one file in the card's project (staged + unstaged vs HEAD; untracked files shown as all additions). A file already committed shows "sin cambios sin commitear". Read-only: nothing is written and no git hook / fsmonitor / external diff / textconv runs. Editor: VS Code only, found without a shell; else a clear message.
- S6 (Unit 2) "Tablas: Renderizar las tablas Markdown dentro de un contenedor con `overflow-x: auto`, tipografía tabular (`JetBrains Mono` / `Fira Code` a 12px), cabecera sutilmente oscurecida y bordes limpios para que nunca rompan el ancho del contenedor."
- S7 (Unit 2) "Herramientas plegables: Salidas extensas de comandos (`Bash`, `read_file`, `grep`) deben colapsarse por defecto en un chip minimalista: `[Icono] Bash: cargo test ... (4.8s) [✓ Exitoso]` Con un botón sutil para desplegar el log completo con scroll interno." Assumption: Radar events carry only a short `detail` (command / path), never tool output, so "log completo" = the full detail text in a scrollable block; the existing "N herramientas · tiempo" fold chip stays.
- S8 (Unit 2) "Subagentes limpios: ... tarjetas anidadas compactas con su rol, modelo y progreso, expandibles bajo demanda." The nested `thread-child` cards already exist; add progress.
- S9 (Unit 2) "Cuando se detecten 2 o más agentes en el mismo `project`, agruparlos en un contenedor unificado de proyecto. Incluir una barra de pestañas/píldoras compacta en la cabecera del contenedor: `[Claude ●] [Codex ○] [DeepSeek ●]` con badges de estado (activo/pensando/reposo). Al hacer clic en un agente, el hilo visualiza la actividad de ese agente específico sin desordenar la pantalla ni duplicar tarjetas de proyecto." Assumption: "agentes" = distinct agent ids on top-level cards with a known project; a single agent never gets a hub.

## Tasks
- T1 (S1,S2) Rust agent support — inline — done (RED: E0599 no variant Deepseek; GREEN: cargo 486 pass)
- T2 (S1) UI AGENTS + CSS identity — inline — done (RED: 2 node tests dropped event; GREEN: npm 320 pass)
- T3 (S3) Spend meter: Rust reader `deepseek_usage` (since local midnight passed by the UI) + usage card — inline — done (cargo 493, node 324; real files: Rust and independent Node sum agree: 512 calls, $1.1438)
- T4 (S4) Balance: ureq + keyring (Windows Credential Manager), settings field, card line — inline — done (cargo 504, node 335; Risk items 2 and 5; unauthenticated GET /user/balance -> 401; NOT verified with a real key)
- T5 (S6) Markdown tables in renderMarkdown + CSS — inline — done (RED 7/8 failing; GREEN thread-readability 9)
- T6 (S7) Tool rows: status word, clamped detail, scrollable full detail — inline — done (npm test 350 pass; an existing test caught a lost space, fixed and pinned)
- T7 (S8) Sub-agent progress in the compact card — inline — done (RED 3 null progress; npm 353 pass)
- T8 (S9) Project Hub: cluster by project, pills with state badges, select agent — inline — done (RED 8 failing; npm all green)
- T9 (S10) Rust file_diff: safe path resolution, git diff vs HEAD parsed into numbered hunks, commands file_diff + open_in_editor — inline — done (20 tests; mutations on ext-diff/textconv, .git, literal pathspecs caught; real repo: aether.js +3/-2 matches git --stat)
- T10 (S10) UI diff drawer (GitHub-style, line numbers, +green/-red) + clickable files in the Archivos zone + "Abrir en Editor" — inline — done (RED 13 failing; npm 375 pass; visual check in a browser with mocked Tauri)
- T11 Unit 4 — pending

## Log
- L1 (user, 2026-11-04) Mission: "Fundamentos de Experiencia, Soporte DeepSeek y Preparación para el Plan Copiloto v1.1", 6 improvements, Unit 1 = DeepSeek in Rust + UI + usage/cost meter in header.
- L2 (user) "Apruebo el plan de periodo con lo de 'hoy', pero si necesito que implementes cuanto saldo restante de uso queda para deepseek."
- L3 (user) API key source: "Campo en ajustes de Aether".
- Route: all tasks inline (no Writer trigger: units are sequential and small).
- L4 (user) "Respecto a la revisión nativa, omítela para no enredarnos con los archivos de la otra tarea. Yo probaré la clave en la app. Puedes continuar directamente con la Unidad 2 (Project Hub por proyecto, herramientas colapsables, tablas con scroll y subagentes limpios)"
- Native review of Unit 1 (e807319) skipped by the user's explicit decision.
- L5 (user) "Excelente trabajo con la Unidad 2. Las decisiones sobre las herramientas, tablas y el Project Hub son correctas. Procede directamente con la Unidad 3 (visor de diffs de archivos modificados y botón 'Abrir en Editor')."
- Unit 3 independent verification (commits 77ac9d0, ee25503): one blocker, fixed in the next commit. `git diff HEAD` runs `filter.<driver>.clean/process` commands the repository configures (--no-ext-diff/--no-textconv do not stop them); files that select a filter (macros included, via `git check-attr -z`) are no longer diffed. Also hardened from its advisories: tracked non-UTF-8 files, git missing (an error, not "notRepo"), git-ignored untracked files are not read, relative PATH entries are not used to find VS Code, and the commands only accept projects present in observed events. Recheck: the verifier's repro (clean and process variants) is now a test; mutations of each new defence fail a test. Not changed: tracked diffs over ~1000 lines are "tooLarge" (runner output cap of 64 KiB); focus may be lost if the opener card re-rendered.
