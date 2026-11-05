# Aether experience foundations (DeepSeek, hub, diffs, copilot chat)
Branch: feat/deepseek-support (Unit 1). Delivery: ask-on-risk. Runners: `cargo test --lib` (src-tauri), `npm test` (node --test ui/*.test.cjs).
Baseline before changes: cargo 482 pass / 2 ignored; node 318 pass / 12 skipped / 0 fail.

## Specs
- S1 Gentle Shell sessions whose provider is `deepseek` (model `deepseek-*`, `deepseek/*`) appear in Aether like Codex/Claude ones: `Agent::Deepseek`, serialized `"deepseek"`; mapped in `agent_for_provider` and `agent_for_model`; registered in `ui/app.js` `AGENTS` with label "DeepSeek" and colour `#4D6BFE`.
- S2 A DeepSeek JSONL emits events and links to parent/child sessions (pi_watcher candidates).
- S3 Header card for DeepSeek: "Gasto acumulado (ej. `$0.18 USD`)", "Tokens totales (Input / Output)", "Porcentaje de ahorro por Cache Hit". Source: `usage: { input, output, cacheRead, cost }` of each assistant message (real files: `cost` is an object, total in `cost.total`). Period approved by the user: "hoy" (local day), all-time total in the tooltip.
- S4 User asked: "si necesito que implementes cuanto saldo restante de uso queda para deepseek". Remaining balance via DeepSeek `GET /user/balance` (`is_available`, `balance_infos[{currency,total_balance,granted_balance,topped_up_balance}]`). Key source chosen by the user: field in Aether settings, stored in the Windows credential store, sent only to api.deepseek.com, never logged nor shown.
- S5 (Units 2-4, not started) Project Hub, tables/collapsible tools/subagents, diff viewer, AETHER chat redesign.

## Tasks
- T1 (S1,S2) Rust agent support — inline — done (RED: E0599 no variant Deepseek; GREEN: cargo 486 pass)
- T2 (S1) UI AGENTS + CSS identity — inline — done (RED: 2 node tests dropped event; GREEN: npm 320 pass)
- T3 (S3) Spend meter: Rust reader `deepseek_usage` (since local midnight passed by the UI) + usage card — inline — done (cargo 493, node 324; real files: Rust and independent Node sum agree: 512 calls, $1.1438)
- T4 (S4) Balance: ureq + keyring (Windows Credential Manager), settings field, card line — inline — done (cargo 504, node 335; Risk items 2 and 5; unauthenticated GET /user/balance -> 401; NOT verified with a real key)
- T5..T7 Units 2, 3, 4 — pending

## Log
- L1 (user, 2026-11-04) Mission: "Fundamentos de Experiencia, Soporte DeepSeek y Preparación para el Plan Copiloto v1.1", 6 improvements, Unit 1 = DeepSeek in Rust + UI + usage/cost meter in header.
- L2 (user) "Apruebo el plan de periodo con lo de 'hoy', pero si necesito que implementes cuanto saldo restante de uso queda para deepseek."
- L3 (user) API key source: "Campo en ajustes de Aether".
- Route: all tasks inline (no Writer trigger: units are sequential and small).
