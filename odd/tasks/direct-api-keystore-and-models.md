# Direct API KeyStore (Windows Credential Manager), Model/Effort Selection & TUI/Desktop Key Management
Branch: `feat/direct-api-keystore-and-models`
Scope: Store Anthropic (`anthropic-api`) and OpenAI (`openai-api`) API keys securely in Windows Credential Manager (mirroring DeepSeek), support `/key anthropic` and `/key openai` in TUI and settings drawer in Desktop UI, enable live `/model` and `/effort` selection for direct API engines with defaults `claude-sonnet-5-5` (effort `high`) and `gpt-6.1-sol`, and store the user's provided Anthropic and OpenAI API keys in Windows Credential Manager.

## Specs
- S1: Store Anthropic and OpenAI API keys in Windows Credential Manager under service `aether-radar` (accounts `anthropic-api-key` and `openai-api-key`), using the same `KeyStore` / `OsKeyStore` / `validate_key` safety contract as DeepSeek (never logged, never returned to UI, never in error text, never in SQLite). Process env vars (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) may remain as fallback if no OS credential is saved, while OS credential store works out of the box with no env vars required.
- S2: Support `/model` and `/effort` for `anthropic-api` and `openai-api` using AETHER's verified model/effort catalogs (`CLAUDE` for `anthropic-api`, `OPENAI` non-`default` models for `openai-api`), with defaults:
  - `anthropic-api`: default model `claude-sonnet-5-5`, default effort `high`
  - `openai-api`: default model `gpt-6.1-sol` (with its catalog efforts and default effort)
  - `AETHER_ANTHROPIC_MODEL` / `AETHER_OPENAI_MODEL` env vars still honored as initial default override if set and valid, without blocking `/model` selection or requiring restart.
- S3: Wire `AnthropicApiProvider` and `OpenAiApiProvider` to support dynamic per-turn model and effort (`with_model`, `with_effort`, `effort`), always registered in `Backend::new` (so they are selectable even before keys are set, reporting `key_required` when unconfigured), and apply stored `engine_models` / `engine_efforts` in `Assistant::engine_snapshot`.
- S4: Support `/key anthropic` and `/key openai` (in addition to `/key deepseek`) in TUI using the existing `Secret` buffer, auditing `anthropic_key` / `openai_key` (`set` / `clear`) in SQLite without ever logging key bytes, and allow `/model` and `/effort` commands and picker for `anthropic-api` and `openai-api`.
- S5: Expose Tauri commands (`api_key_status`, `api_key_set`, `api_key_clear` or provider-specific commands) and update Desktop Settings Drawer (`ui/aether-settings.js`) so the user can paste/clear Anthropic and OpenAI API keys (input wiped immediately, never echoed) and see readiness status accurately.
- S6: Save the user's provided Anthropic and OpenAI API keys directly into Windows Credential Manager (`aether-radar` / `anthropic-api-key` and `openai-api-key`) without writing them to any file, commit, log, or Engram memory.
- S7: Update docs (`docs/aether-providers.md`, `docs/aether-anthropic-api.md`, `docs/aether-openai-api.md`) and unit/UI tests; verify with focused and suite tests plus independent verifier (Risk: item 2 security / credentials).

## Tasks
- [x] T1 (S1, S2, S3): Credential store module for direct APIs + `assistant/models.rs` + `assistant/api.rs` + `assistant_anthropic_api.rs` + `assistant_openai_api.rs` + `assistant/engine.rs` + `persistence.rs` + `observer/backend.rs` | route: inline | commit: `f01c7ed`
- [x] T2 (S4): TUI `/key anthropic|openai`, `/model`, `/effort`, provider picker, help text, and TUI tests | route: inline | commit: `b84407a`
- [x] T3 (S5, S7): Tauri commands (`lib.rs`), Desktop Settings Drawer (`ui/aether-settings.js`), UI tests, and docs | route: inline | commit: `b84407a`
- [x] T4 (S6, S7): Store user's Anthropic & OpenAI API keys in Windows Credential Manager, run verification suite + independent verifier + advisory fixes | route: inline + verifier | commit: pending

## Log
- L1 (2026-11-20): User original request: "te envio mis api keys de openai y de claude, para poder utilizar tambien la api key en mis modelos de AETHER>: apikey de claude(anthropic): <REDACTED> api key de openai = <REDACTED>"
- L2 (2026-11-20): User selected workspace `aether` (1), asked whether Option B (Windows Credential Manager + `/model` support) is reliable, then confirmed: "1: si, y los modelos por defecto deben ser sonnet 5.5 high y el otro: gpt 6.1 sol".
- L3 (2026-11-20): Keys stored in Windows Credential Manager (`anthropic-api-key.aether-radar`, `openai-api-key.aether-radar`, verified via `cmdkey /list`). Focused Rust tests (474/474 + 3/3 TUI tests + 11/11 post-advisory tests) and UI tests (92/92) passed. Independent verifier (`pro`) reported 0 blockers across S1-S7 and confirmed zero secret leaks in git/UI/logs. Applied 2 advisory fixes (canonicalize Anthropic aliases in `with_model`, store trimmed validated key in `store_key_for`).
