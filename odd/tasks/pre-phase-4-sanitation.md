# Pre-Phase 4 sanitation
Four hardening/hygiene units on `main` before `docs/fase-4.md`, strict TDD (RED → GREEN), `cargo test` and `npm test` green.
Commits land directly on `main` as the user requested ("en `main`").

## Specs

S1 (identity alias): "En `src-tauri/src/aether.rs` (`session_tool_budget` y `parse_evidence_args`), aceptar `"gentle-shell"` como alias válido y transparente de `"pi"` (`Source::Pi`) en `session_list`, `session_read`, `agent_status` y `last_failure`."
S2 (prompt/world wording): "En `src-tauri/src/assistant.rs` (`global_overview`) y en `RULES` de `src-tauri/src/aether.rs`, dejar explícito que cualquier sesión con `source = gentle-shell` pertenece al harness Gentle Shell/Pi y debe consultarse siempre con `source: "pi"` (o `"gentle-shell"`), nunca contra el almacén nativo de `codex` o `claude`."
S3 (tests): "Añadir tests unitarios en `src-tauri/src/aether/tests.rs` comprobando que `session_list`, `session_read`, `agent_status` y `last_failure` aceptan `source: "gentle-shell"` y leen de Pi."
S4 (tail read): "En `src-tauri/src/pi_transcript.rs` y `src-tauri/src/aether.rs`, permitir que `session_read` lea los últimos `pageChars` (la cola / actividad más reciente del stream sanitizado, por ejemplo mediante `tail: true` o cuando se consulta la actividad actual sin cursor de paginación inicial, conservando la paginación determinista por `cursor`)."
S5 (tail rules): "Actualizar `RULES` en `src-tauri/src/aether.rs` para que, al consultar qué está haciendo una sesión en curso, AETHER lea la cola reciente (`tail`) y nunca confunda la página inicial (`offset = 0`, `eof = false`) con ausencia de actividad actual."
S6 (tail tests): "Añadir tests TDD con una sesión sintética multipágina verificando que devuelve los registros finales del turno en curso."
S7 (collector guard): "Extraer la validación de origen/loopback/Host/`Content-Type` y lectura acotada (`MAX_BODY + 1` → 413) a un guard común en `src-tauri/src/collector.rs` y aplicarlo a todas las rutas `POST` (`/hooks/pi-live`, `/hooks/claude`, `/usage/claude`), manteniendo `GET /health` accesible en loopback sin `Origin`."
S8 (collector tests): "Añadir tests unitarios en `collector.rs` verificando que `POST /hooks/claude` y `POST /usage/claude` rechazan peticiones con cabecera `Origin`, `Host` distinto, `Content-Type` inválido o cuerpo > `MAX_BODY`."
S9 (CI): "Crear `.github/workflows/ci.yml` que ejecute `npm test` y `cargo test --manifest-path src-tauri/Cargo.toml` en `push` a `main` y `pull_request`."
S10 (duplicate doc): "Eliminar el archivo duplicado con espacio `docs/fase 4.md`, conservando únicamente `docs/fase-4.md` (que incluye la sección 4.5 de sesiones externas zombis)."
S11 (local hygiene): "Limpiar las ramas locales temporales `slice/*` ya integradas y los directorios residuales `ws-drift-*` dentro de `src-tauri/target/`."

## Tasks

- [x] T1 — S1-S3 — inline — commit: 62a38f9
- [x] T2 — S4-S6 — inline — commit: d72d438
- [x] T3 — S7-S8 — inline (Risk item 2, own commit) — commit: cb3e5c8
- [x] T4 — S9-S11 — inline — commit: this commit (S11 is local-only)

## Log

L1: User request (verbatim, abbreviated header): "Antes de iniciar la Fase 4 (`docs/fase-4.md`), necesitamos ejecutar este bloque de saneamiento pre-Fase 4 en `main` con TDD estricto (RED → GREEN) y suites en verde (`cargo test` y `npm test`)" — items 1-4 quoted in S1-S11.
L2: Evidence: `last_failure` currently refuses `pi` (test `coverage_digest_preserves_last_failure_contract`, aether/tests.rs:427). S1 requires accepting `gentle-shell` → Pi there, so that pinned contract changes to accept pi/gentle-shell; opencode/agy stay refused.
L3: Evidence: scripts/claude-statusline.mjs posts with `Content-Type: application/json` to `AGENT_RADAR_URL` (default `http://127.0.0.1:47821`); a user override to `localhost` would be refused by S7's exact Host check (requested behavior, reported as risk).
L4: T1 GREEN (cargo test --lib 1528 passed). Pre-existing load flake: aether::tests::project_card_tool_is_on_demand_cached_and_invalidates_manifests fails ~1/2 full runs (deadline expires -> state partial, no cached field); passes on base and isolated; unrelated to this feature.
L5: T2 GREEN (session_read tail:true, skippedChars; docs/aether-retained-sources.md and docs/gentle-transcripts.md updated). T3 GREEN: cargo test 1535 lib passed + all integration suites; clients scripts/aether-observer.ts, scripts/claude-statusline.mjs and scripts/smoke-app.mjs post to 127.0.0.1 with application/json, so they pass the guard.
L6: S11 evidence: 51 slice/* branches were merged into main (deleted with -d); the other 25 had every commit patch-equivalent in main (`git cherry main <b>` showed no '+'), deleted with -D. Tips saved in odd/handoff/slice-branch-tips-2026-11-07.txt (restore with `git branch <name> <sha>`). 86 empty ws-drift-* dirs removed from src-tauri/target/. npm test: 667 pass, 0 fail, 12 skipped.
