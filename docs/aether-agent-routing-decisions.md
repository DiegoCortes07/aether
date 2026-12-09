# Agent and model routing: decisions (2026-11-23)

Decided with the user on 2026-11-23. **Status: implemented in the router and the model advice; the router's quota check and the saved `astra-*` profiles remain open.** `src-tauri/src/aether/dispatch/router.rs` and `dispatch/models.rs` now use the chains and profile tables below; `docs/aether-dispatch.md` documents the current behavior. See "Pending tasks".

## Rules (from the user, verbatim intent)

1. **Subscriptions decide everything.** If the subscription for a task's agent is active, that agent is used, no discussion. For example, frontend is always Claude unless its subscription is not active.
2. **Gentle Shell and Claude always come first.** The other CLIs (AGY, Codex, OpenCode) are used only when they are worth it.
3. **Codex is fourth** in every chain.
4. **The default Gentle Shell profile is `opus-sonnet-deepseek`.** Other profiles are chosen by context and by remaining quota.
5. **Low-usage mode only when the user asks for it explicitly.** It keeps the same agent and moves to a cheaper model or profile.
6. **Hybrid work:** agents work in the main tree. If two agents touch the same files, each goes in its own worktree (`~/Aether-worktrees/<name>`, with its own `.codegraph/`). Cargo builds run one at a time (16 GB machine).

## Agent chains per task

An arrow means "if the previous subscription is not active".

| Task | Chain | Gentle Shell profile |
|---|---|---|
| Frontend/UI | Claude (Opus 5.5) → Gentle Shell → AGY (Gemini 4 Neon) → Codex → OpenCode | `opus-sonnet-deepseek` |
| Rust backend | Gentle Shell → Claude (Opus 5.5) → AGY (Neon) → Codex → OpenCode | `opus-sonnet-deepseek`; high risk (concurrency, persisted data, security): `gemini-anthropic-mix` |
| Large refactor | Gentle Shell → Claude (Fable 5.2 / Opus 5.5) → AGY → Codex → OpenCode | long single-thread session: `opus-deepseek-fleet`; many areas needing strong verification: `gemini-anthropic-mix` |
| Docs and presentations | Claude (Opus 5.5 + `pptx` skill) → Gentle Shell → AGY (Neon) → Codex | `opus-deepseek-fleet` |
| Quick search | Claude (Explore + Haiku 5.5 + CodeGraph) → AGY (Hydrogen `low`) | none: starting an orchestrator costs more than the search |
| Diff review | Gentle Shell → Claude (`review-*` agents) → AGY (Neon `xhigh`) → Codex (`codex-auto-review`) | `gemini-anthropic-mix` (judges from two families: Argon/Neon and Opus 5.5) |

When each CLI is worth it:
- **AGY:** when Gentle Shell and Claude are unavailable, or for quick searches. Neon is on par with Opus 5.5 in public benchmarks.
- **Codex:** fourth everywhere; its best fit is review (`codex-auto-review`).
- **OpenCode:** last, and only if the user has a model configured in it (Aether has no OpenCode catalog).

## Gentle Shell profile by available quota

A = Anthropic, O = OpenAI/Codex, G = AGY/Gemini, D = DeepSeek. "Low" means under 15 %, the threshold `quota::remaining_from_brief` already uses. "Repo" rows come from `docs/aether-gentle-shell-profiles.md`; "proposed" rows were agreed in this session.

### Normal work

| Quota available | Profile | Source |
|---|---|---|
| A + D | `opus-sonnet-deepseek` | repo |
| A low + D | `opus-terra-deepseek` | repo |
| A out + O + D | `astra-deepseek-hybrid` | repo |
| A out + O low + D | `sol-deepseek-economy` | repo |
| A, no D | `opus-sonnet-balanced` | proposed |
| A low + O, no D | `opus-terra-economy` | proposed |
| O only | `astra-terra-balanced` | repo |
| D only | `deepseek-only` | repo |
| G only | `gemini-only` | repo |

### High risk and diff review

| Quota available | Profile | Source |
|---|---|---|
| A + G | `gemini-anthropic-mix` | repo |
| A + O, G low | `openai-anthropic-latest` | proposed |
| A + O, no G or D | `opus-sol-cross` | proposed |
| A low + O + G | `gemini-openai-mix` | repo |
| A and O low + G + D | `gemini-deepseek-mix` | repo |

### Long sessions, docs, single-thread refactor

| Quota available | Profile | Source |
|---|---|---|
| A + D | `opus-deepseek-fleet` | proposed |
| A + D, low-usage mode | `deepseek-only` | proposed |

### Low-usage mode (only when asked)

| Quota available | Profile |
|---|---|
| A | `claude-only-balanced` |
| O | `codex-only-balanced` |
| O + D | `sol-deepseek-economy` |
| From `opus-sonnet-deepseek` | `opus-terra-deepseek` |
| From `claude-gemini` | Neon `-medium` |

## Benchmark evidence (web search, 2026-11-23)

Secondary sources, mostly quoting vendor numbers; not checked against official leaderboards.

| Benchmark | Gemini 4 Neon | Opus 5.5 | Fable 5.2 | GPT-6.2 Astra | GPT-6.2 Sol |
|---|---|---|---|---|---|
| Artificial Analysis Coding Agent Index v2.1 | 58.6 | ~58 | 58.5 | 53.5 | — |
| Terminal-Bench 4.1 | 65.2 % | 65.8 % | — | — | 61.5 % |
| Terminal-Bench 4 (tbench.ai, with Codex) | — | — | — | 62.1 % | 61.5 % |
| Terminal-Bench Science | 70.5 % (Google) | — | — | ~77 % (OpenAI) | 68.0 % |

No benchmark found for UI, documents/presentations, DeepSeek Flash or Gentle Shell as a harness. The harness changes results a lot (Neon: 12.8 % vs 39 % on SWE-sweep depending on harness).

Sources: blog.google (Introducing Gemini 4 Neon), artificialanalysis.ai (Coding Agent Index methodology), orcarouter.ai, tbench.ai, the-decoder.com (GPT-6.2 launch), venturebeat.com, claudefa.st, morphllm.com.

## Changes applied on 2026-11-23

- `astra-deepseek-hybrid` and `astra-terra-balanced`: orchestrator moved from `openai-codex/gpt-6-astra` to `openai-codex/gpt-6.2-astra` (list price $8/$40 per MTok vs $10/$50, per `assistant/pricing.rs`). This is a documentation change only; the saved profiles in `profiles.json` and any built-in definition in code still need to be checked.

## Pending tasks

1. ~~`router.rs`: new chains above; Gentle Shell and Claude first, Codex fourth, OpenCode last.~~ Done (`router::order`, one chain per `Kind`).
2. ~~`dispatch/models.rs`: profile by context (`claude-gemini` for high risk and review, `opus-deepseek-fleet` for long sessions); AGY suggests Neon instead of Argon.~~ Done (`preferred_profiles`, `Role::Review`, `Role::HighRisk`, `Role::LongSession`, and the AGY `gemini-4-neon-*` recommendations).
3. **Open:** Router "available" today means "the executable is on PATH" (`src-tauri/src/assistant/actions.rs` `spawnable`, through `terminal/protocol.rs`), not "subscription active". Decide whether to check quota there too.
4. **Open:** Confirm the built-in/saved `astra-*` profiles use `gpt-6.2-astra` where they are defined (`gpt-6-astra` still exists as a separate model).
5. Tests for each change and `docs/aether-dispatch.md`: covered by the router/models test suites; keep them in step with this document.
