# Unified usage + optional direct providers
Phase 1: one provider-agnostic `Usage` (null vs 0) from DeepSeek, Claude, Codex, AGY/ACP into `/cost` and `get_deepseek_usage`; Phase 2: optional direct SSE providers (Anthropic, OpenAI).
Branch: `aether/unified-cache-direct-providers-477dd0` (worktree `unified-cache-direct-providers`); runner: `cargo test --locked --lib` (current baseline evidence is recorded in the Log; do not assume a green suite).

## Specs
- S1: "Unificar Usage (input/output/cache_read/cache_write/cache_miss/elapsed_ms; null vs 0) desde deepseek_usage.rs/assistant_deepseek.rs, mantener get_deepseek_usage, ampliar /cost TUI". Check: one `Usage` type with Option fields; unknown serializes as null, never 0; `get_deepseek_usage` keeps every existing field; `/cost` shows usage of every provider that reported any.
- S2: "extraer caché en assistant_claude.rs, assistant_codex.rs y AGY/ACP (o null)". Check: parsers read provider-reported cache fields; a missing field is null.
- S3: "reuso de sesión solo con tests de aislamiento (cancelación/modelo//reset)". Check: no new session reuse for Claude/Codex (their CLIs stay ephemeral); AGY's existing warm worker gets isolation tests for cancel / model / reset.
- S4: "HTTP directos opcionales (SSE, patrón assistant_deepseek.rs): Anthropic (RULES cache_control ephemeral, append-only) y OpenAI (stream+include_usage, cached_tokens)". Check: opt-in engines, SSE parsed like DeepSeek's, usage mapped to `Usage`.
- S5: "Mantener guards, protocolo JSON {'say','calls'}, contención DSML/tools nativas y CLIs por defecto." Check: request bodies carry no `tools`; native tool attempt discards the answer; defaults unchanged.
- S6: "Selección CLI/API key explícita; nunca guardar prompts, respuestas ni claves." Check: API engines are chosen explicitly and need a key; keys never logged or serialized; usage rows hold counts only.

## Tasks
- T1 | S1 | route: parent + bounded correction writer + independent source verifier | done (scoped tests and differential pass; global limitations in Log) | commits: 5c5584e, cbba10b.
- T2 | S1 | route: parent + bounded correction writer + independent source verifier | done (provider report and /cost checks pass) | commits: cbba10b plus current cost-display slice (hash recorded after commit).
- T3 | S2 | route: bounded writer + independent source verifier | done (conservative counts, unknown preserved) | commit: cfc1a23.
- T4 | S3 | route: bounded writer + independent source verifier | done (public /reset on same warm worker, cancellation and model checks) | commit: cfc1a23.
- T5 | S4-S6 | route: decided after T1-T4 (writers only if disjoint) | Anthropic API provider | pending
- T6 | S4-S6 | route: as T5 | OpenAI API provider | pending

## Log
### L1 — Original user request (verbatim)
Objetivo: 2 fases en orden: 1) Unificar Usage (input/output/cache_read/cache_write/cache_miss/elapsed_ms; null vs 0) desde deepseek_usage.rs/assistant_deepseek.rs, mantener get_deepseek_usage, ampliar /cost TUI; extraer caché en assistant_claude.rs, assistant_codex.rs y AGY/ACP (o null); reuso de sesión solo con tests de aislamiento (cancelación/modelo//reset). 2) HTTP directos opcionales (SSE, patrón assistant_deepseek.rs): Anthropic (RULES cache_control ephemeral, append-only) y OpenAI (stream+include_usage, cached_tokens). | Restricciones: Mantener guards, protocolo JSON {'say','calls'}, contención DSML/tools nativas y CLIs por defecto. Selección CLI/API key explícita; nunca guardar prompts, respuestas ni claves.

### L2 — Reconciled progress and additional request
T1/T2 focused tests: 65 passed, 1 ignored; implementation exists but docs, independent verification and final validation are pending. T3/T4 worker mwp1f6pf-3-buek reports 69 passed, 3 ignored; no commits. T4 covers process restart, not yet explicit conversation /reset. No historical baseline count is a verified current baseline. No RED evidence exists for parent-written T1/T2; do not claim otherwise.
User additionally authorized TUI-only agent launch model selector; tracked separately in odd/tasks/agent-launch-model-selector.md. This does not cancel Usage or authorize phase 2 before phase 1 verification.

### L3 — Corrected accounting and verification evidence
Independent source review mwp3w9wc-9-ecda found missing DeepSeek unified rows, partial-count aggregation errors, cancellation accounting and reset coverage gaps. Worker mwp43vwj-b-bfka reproduced RED135pass/10fail/4ignored, corrected these rules and reported GREEN145pass/0fail/4ignored, current Cargo targets compile with --tests --no-run. Source follow-up mwp4p0gl-d-luev closes original Usage blockers (S1-S3,S5-S6), with 0 independent runtime tests; parent owns execution.
Parent job-5 full library: 3896 passed,50 failed,15 ignored,exit101. Isolated HEAD1b7c3da job-4:3834 passed,79 failed,15 ignored,exit101. Exact failure-name comparison: all50 candidate failures also fail in baseline,0 new failure names; baseline temp-path differences mean no claim that29 extra baseline failures were fixed. Full suite is not green.
Historical bridge compatibility compile job-6 failed linking LNK1181 windows.0.53.0.lib;0 standalone tests executed, documented historical/current hashes separately. No environment maintenance or silent retry. Current Cargo test-target compilation succeeds.
Public-interface differential job-7 is running: base/current stdout,stderr,exit comparison for engine/model/effort configuration, launch validation and provider wrapper behavior. Synthetic scratch only: C:/Users/diego/AppData/Local/Temp/aether-public-differential.JJaDSC. Do not advance phase2 or mark T1-T4 done before evaluating its result and recording local work-unit evidence.

### L4 — Differential result and review slices
Public differential job-7 passed: base/current builds exit0; each execution exit0, stdout9275bytes identical, stderr0bytes identical. Covers public engine/model/effort operations, per-program launch validation, provider readiness/rebuild/streaming/completion/cancel/error forwarding. It is not a real UI or paid API run. Full logs/result at C:/Users/diego/AppData/Local/Temp/aether-public-differential.JJaDSC.
Local review slices (no push/PR): 5c5584e nullable-count domain+tests281 changed lines; cbba10b shared reply/metering/DeepSeek migration333 changed lines; cfc1a23 CLI extraction+warm-worker/reset tests321 changed lines; current /cost slice includes its tests/help. Risk items3/4 for shared contracts/accounting; no new regression in measured public contracts. Existing global50failures, independent-runtime unavailability and standalone-link limitation remain explicitly reported, not converted to passes.
Phase1 scoped outcomes are verified. Phase2 remains unimplemented; keep its original order and optional explicit API selection. Separate TUI selector work remains unstaged and awaits authorized Gentle repository path.
