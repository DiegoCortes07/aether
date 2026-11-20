# DeepSeek native SSE
Stream DeepSeek content through the existing safe Aether extraction path; preserve complete replies and guards.
Branch: `perf/deepseek-sse`; base: `43156a3` (previous local latency iteration, derived from main `a3d80f9`); local commits only.

## Specs
- S1: "Entendido. No esperes a recopilar más métricas: pasa directamente a la siguiente iteración de alto impacto."
- S2: "Modifica el cliente de DeepSeek en `assistant_deepseek.rs` para que soporte streaming (`stream: true` y consumo de chunks vía SSE)."
- S3: "Conecta el flujo de chunks con el despachador de eventos (`AetherEvent::SayDelta`) para que el texto comience a fluir hacia la UI desde el primer token emitido, eliminando la espera de la respuesta completa en bloque."
- S4: "Mantén los filtros existentes de markup de herramientas (`DSML`) y manejo de errores/cancelación."
- S5: "Añade y ejecuta las pruebas correspondientes verificando que el streaming preserve la respuesta completa y no rompa el protocolo JSON de salida."

## Tasks
- T1 | S1-S2,S4-S5 | parent inline (one dependent behavior, no writer trigger) | done | 38 provider tests passed, 1 live test ignored; transport/tests/docs | commit: 80800cf.
- T2 | S3-S5 | parent inline | done | Early text, final JSON/history, split DSML and fence regression verified | commits: 80800cf, d1e6741.
- T3 | S1-S5 | parent + independent verifier (Risk: items 2 and 4, native-tool boundary and cancellation/channel lifecycle) | done | Scoped verification complete; 9/9 public entry-point comparisons passed against 43156a3. Global baseline failures are not a green suite. | evidence: below.

## Log
### L1 — Original request (verbatim)
Entendido. No esperes a recopilar más métricas: pasa directamente a la siguiente iteración de alto impacto.

    Implementa el streaming nativo (SSE / Server-Sent Events) para DeepSeek en el asistente de Aether:
    1. Modifica el cliente de DeepSeek en `assistant_deepseek.rs` para que soporte streaming (`stream: true` y consumo de chunks vía SSE).
    2. Conecta el flujo de chunks con el despachador de eventos (`AetherEvent::SayDelta`) para que el texto comience a fluir hacia la UI desde el primer token emitido, eliminando la espera de la respuesta completa en bloque.
    3. Mantén los filtros existentes de markup de herramientas (`DSML`) y manejo de errores/cancelación.
    4. Añade y ejecuta las pruebas correspondientes verificando que el streaming preserve la respuesta completa y no rompa el protocolo JSON de salida.

### L2 — Scope and design
- Job-18 RED: four loopback failures, including no early SayDelta. SSE implemented; added explicit split-DSML/retry test. Job-19 failed to compile because an ignored live test also uses the buffered POST helper. Restored that helper/signature without enabling the ignored test; job-21 checks all DeepSeek tests.
- User explicitly bypasses further metric collection. No paid/provider-live requests, credentials, dependencies, publishing or app replacement are needed.
- Existing Provider::run_streaming → engine → Aether::measured_call → SayStreamExtractor → SayDelta already connects the UI; override DeepSeek's buffered default hook. Preserve legacy run/request_body_* nonstreaming behavior for unchanged consumers.
- SSE wire budget and bounded channel; incremental UTF-8-safe SSE framing, content-only callbacks (never reasoning), native tool signals rejected before forwarding that frame, final stop plus DONE required. No spend/diagnostics commit for rejected/cancelled streams.
- Existing DSML extractor remains authoritative; JSON syntax/possible marker prefixes must wait until safe. Previously emitted safe partial text cannot be retracted by this provider if a later error occurs; existing final error/retry behavior stays authoritative.
- Context7 official DeepSeek chat-completions schema: current final choice with finish_reason carries usage before DONE; tolerate legacy usage-only choice-empty frame too. Source: https://api-docs.deepseek.com/api/create-chat-completion/
- Existing broad baseline remains non-green (50 stable failures); previous iteration's old verification limits remain unchanged. Preserve unrelated reports directories and running aether-tui.exe.

### L3 — Verification
- Job-24: protocol 9 passed; provider 38 passed and 1 paid live smoke ignored; full Rust library 3863 passed, 50 failed, 15 ignored. All 50 failed names occur in the pre-change baseline. No live-provider latency gain measured.
- Independent reviewer executed 5 loopback tests, then identified a split Markdown fence leaking the JSON envelope in the draft. Job-23 reproduced it. Job-24 and a source-only independent recheck verified d1e6741. No changes to tool dispatch permissions or UI schema.
- Job-25 compared `say`, `say_with` and `say_scoped` on long, streamed and cancelled fixture responses: both builds succeeded and all nine cases matched stdout, stderr and exit status. This checks compatibility, not live provider latency.
- Risk: item 2 (tool guard), item 3 (shared extractor), item 4 (channel/cancellation). Independent verification and correction recheck complete. No paid requests, publishing, or merge.
