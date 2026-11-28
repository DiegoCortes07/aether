# Provider fixtures — U0
Implement the capture tool only; source specification: docs/aether-provider-fixtures-plan.md §§2–6, 8–11 (U0 scope).
Branch: aether/ajustar-docs-aether-provider-fixtures-4324ea; delivery: ask-on-risk, local U0 commit; checks: Node tests, verify quick/full. Forecast: 500–800 authored lines; one cohesive U0 slice, no publishing.

## Specs
S1. User authorization: "puedes comenzar a desarrollar?" / "Sí, comenzar U0". Implement only U0 from the source specification; Q1–Q5 recommendations accepted. Do not capture real sessions or modify parsers. U1–U5 remain outside this implementation.
S2. Closure correction: "Propuesta automática y confirmación humana". Propose the most recent candidate; require the human to confirm it is closed. Do not infer closure from mtime or turn-end. Update source plan to state this correction.
S3. U0 acceptance (verbatim): "el script no tiene modo de escritura fuera de `src-tauri/tests/fixtures/<proveedor>/`; con un proveedor desconocido o una raíz inexistente termina con un mensaje claro y sin crear archivos; los tests del script corren en `node scripts/verify.mjs quick` y en `npm test`."
S4. Capture contract: implement §6 and F1–F5, F8–F9 within U0. Preserve JSON byte layout except declared substitutions and trailing whole-line trimming. Record provenance and missing record categories; no dependencies. Limits: 3 files, 400 lines/file, 256 KiB/provider. Check Q6 against parser evidence; path-shaped absolute placeholders, not bare relative cwd. Redaction follows assistant::redact with duplication declared. Tests run solely on temporary synthetic input, never personal installations. Add CLI help/documentation.
S5. Validation: test-first for observable rules, focused Node tests and existing npm tests; independent security verification. Full/quick runner ordinary writes are covered by session standing authorization. No weakened checks, no fixture captures, no pushes.

## Tasks
T1 | S1–S4 | route: gentle-ai-worker (context backstop) | done | Implemented U0; RED exit 1, GREEN 10/10, npm 44/44; parent focused check 10/10 | commit: pending
T2 | S3–S5 | route: parent + gentle-ai-verify | in_progress | Verify, resolve findings, record evidence and local U0 commit | commit: pending

## Log
L1. User: "puedes comenzar a desarrollar?"
L2. User selected "Sí, comenzar U0" (start_u0_recommended), accepting recommended Q1–Q5 and code investigation for Q6.
L3. Read-only exploration found no reliable closed-session marker in inspected readers. User selected "Propuesta automática y confirmación humana" (human_confirms_closed).
L4. Codex project directly retains cwd (codex_watcher.rs:59–63); timeline uses path attribution; preserve absolute path shape. Actual closure is attested by the human, not the tool.
L5. Risk: item 2 (secret redaction and source/output confinement), item 3 (shared runner step selection), item 5 (test runner integration). Independent verifier required. No implementation files changed before this tracking document.
L6. Worker implemented 1,026 authored lines, exceeding forecast as one cohesive capture/security unit; no publishing. Parent reran focused tests: exit 0, 10/10. Worker npm test: exit 0, 44/44. Runner test expectation was added to allowed surfaces as a necessary integration update.
L7. Verifier cannot execute probes until candidate is committed; static review is ongoing. Possible split-argv credential redaction and structured error classification findings await reproduction/correction. U0 is not complete.
L9. First correction batch reproduced all five S4 findings: RED exit 1 (10 passed/6 failed), GREEN 16/16, npm 50/50. Parent repeated corrected focused suite: exit 0, 16/16; git diff --check clean. Quick job-1 exited 1 because it reached Node tests during the correction's RED phase after waiting 232s on another checkout's build semaphore; both Rust checks passed. Rerun quick/full on the settled candidate. No writers remain active.
L8. Parent differential check against baseline 249dd13be2987c80592740045b9eaef62c3f4701: full/build step selection returned identical stdout, stderr and exit 0. Quick running as job-1 with CARGO_NET_OFFLINE=true. Session standing authorization now permits ordinary runner writes; no private material access is authorized.
