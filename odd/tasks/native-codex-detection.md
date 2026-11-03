# Native Codex session detection
Objective: observe native Codex CLI sessions. Branch: fix/console-scroll-enter. Delivery: one focused work unit (~380 authored lines); no publishing.
Checks: cargo test --manifest-path src-tauri/Cargo.toml; node --test ui/*.test.cjs. Risk: item 4 (new background observer lifecycle).

## Specs
S1. "quiero que arregles otra cosa, actualmente cuando yo inicio una sesion en cualquier proyecto con el agente de CODEX, asi tal cual (codex). La app no lo detecta, puedes arreglar eso?"

## Tasks
T1 | S1 | inline | done | RED: cargo test --manifest-path src-tauri/Cargo.toml --test codex_activity exited 101, missing codex_watcher; commit pending.
T2 | S1 | delegated (context backstop) | done | Passive observer, lifecycle wiring and docs implemented; focused integration tests GREEN: 5 passed; commit pending.
T3 | S1 | inline + independent verification | in_progress | Rust: 272 passed, 2 ignored; UI: 243 passed. Independent focused checks: 5 detection + 1 lifecycle passed; final verdict and native committed-slice review pending.

## Log
L1. User: "quiero que arregles otra cosa, actualmente cuando yo inicio una sesion en cualquier proyecto con el agente de CODEX, asi tal cual (codex). La app no lo detecta, puedes arreglar eso?"
L2. User authorized inspecting C:\Users\diego\.codex\sessions: "claro, tienes todo el permiso del mundo mi amigo". Read-only structural inspection found current .jsonl files, Codex CLI 0.166.0, session_meta id/cwd, turn_context model/effort, response_item messages, event_msg task_started/task_complete. No user conversation text copied.
L4. Public integration test reproduces the missing observer: cargo test --manifest-path src-tauri/Cargo.toml --test codex_activity, exit 101, unresolved import agent_radar_lib::codex_watcher. Runtime context backstop requires handing the implementation unit to a scoped writer.
L5. Writer completed S1 implementation; parent read back all new code/tests/docs and lib.rs wiring. Corrected parent fixture escaping to compare the decoded cwd. Initial malformed Allowed edit surfaces handoff was rejected before execution, then repaired without changing scope. Worker could not run background checks; parent launched full Rust/UI suites. Risk assessment: native unassessable due undeclared untracked files; explicit item 4 escalation requires independent verifier. Review switch is on.
L6. Full cargo test passed (259 unit + 5 Codex integration + 1 native activity + 7 terminal host; 2 pre-existing ignored tests). UI suite: 243 passed, none skipped. Independent verifier reported isolated prebuilt binary runs: Codex 5 passed, lifecycle 1 passed; final verdict pending. No desktop end-to-end acceptance performed. No shared parser/helper behavior changed; lib.rs only adds lifecycle member/start/stop and extends its existing lifecycle test, so no differential CLI check applies.
L3. Implementation assumptions: use session JSONL as passive evidence; seed existing metadata without replaying prior activity; show new session, prompt, model and reply events. Compressed historical files do not represent a live tail. Never infer process exit from silence. Preserve all pre-existing working-tree edits. Python unavailable (exit 49); structural inspection succeeded with Node instead.
