# Grounded follow-ups: Aether vs direct Codex

This is the opt-in live benchmark for T2 (grounded conversational follow-ups), not a benchmark result. Run after T1. It asks five independent Spanish questions about the same **synthetic** selected UI-chat mission: current activity, rationale, whether the approach is sound, alternatives, and remaining time. Neither arm receives the other arm's output or prior answers.

## Run

Prerequisites: Node, a working Rust/native build environment for `src-tauri` with the Cargo dependencies already available offline, and an installed Codex CLI supporting `exec --json --ephemeral`, `--ignore-user-config`, and the read-only flags used by Aether. Use the path to the actual executable, not a `.cmd` or shell wrapper. Record `codex --version` for each run.

Use a **dedicated** `CODEX_HOME` signed in via ChatGPT subscription (`codex login`, using that home), not your regular Codex home. Do not copy keys, tokens, configs, session files, or agent instructions into it. The harness never parses or prints authentication files; Codex manages its own login. The requested model and effort must both be supported by that CLI and account. Pin both rather than selecting `default`. The examples below use placeholders, not a claim of availability.

```powershell
$env:AETHER_GROUNDED_LIVE = '1'
$env:AETHER_GROUNDED_CODEX_BIN = 'C:\absolute\path\to\codex.exe'
$env:AETHER_GROUNDED_CODEX_HOME = 'C:\absolute\path\to\dedicated-codex-home'
$env:AETHER_GROUNDED_MODEL = '<concrete subscription model ID>'
$env:AETHER_GROUNDED_EFFORT = '<supported reasoning effort>'
node scripts/bench-grounded-followups.mjs
```

On Unix, `export` the same variables with Unix paths and run the same `node` command. The launcher creates a fresh empty session-discovery directory and starts only the ignored live test. It does not install dependencies or log in. Expect ten subscription turns for a successful one-call-per-leg run; additional Aether calls, if any, are recorded. If login status doesn't explicitly identify ChatGPT, startup fails before any turn. If the pinned model/effort is unavailable or the CLI can't execute with these constraints, retain the failure; do not remove the isolation flags, substitute a model, or fall back to keys. The underlying CLI's standard error is not printed by the turn runner; a failed test may require checking model eligibility and CLI flag support separately. The CLI JSON stream may not attest the served model: `requested_model` is the `-m` argument, and `reported_model` is null unless supplied by Codex in `turn.completed`. Don't claim served-model verification from the requested ID alone.

Offline structural tests (no login or model calls):

```sh
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib grounded_followups_offline
```

## What the comparison controls

- **Product:** a fresh `Aether::say_scoped(question, false, Some(session))` per question with in-memory SQLite, a real mission brief, and Radar events tied to the selected session by the mission handoff pointer. No real terminals, project tree, transcripts, or memory service. The recording provider uses the actual Codex subscription CLI and the product's CLI event parser. This exercises the `say_scoped` conversation path with buffered transport, not the desktop's native MCP bridge. No other engine or credential is configured as fallback. Product action envelopes are rejected and recorded as failed samples rather than executing them.
- **Direct:** the same question plus facts serialized directly from the common fixture, not copied from the product prompt. The fixture contains the task, recorded reason, approach acknowledged by the agent, and timestamps for an edit with no final verification; it does not specify remaining work or ETA. Aether starts from those same records but may project only a subset for a given question. Inspect both prompts before attributing a difference to answer quality rather than evidence selection.
- **Transport:** same pinned model and effort, CLI flags, empty working directory, read-only sandbox, and dedicated subscription login. Each call uses `--ephemeral`, never `resume`; unique CLI thread IDs are checked. The first arm alternates across the five cases. Fresh threads aren't a guarantee of uncached tokens. The CLI's read tools cannot be fully removed, so the sandbox, empty working directory, ignored config/rules, and event rejection are used together; use only a dedicated home on a machine where this is acceptable.

## Read the report

Each `GROUNDED_BENCH ` line contains one compact JSON pair: question, start order, exact CLI argument arrays (prompts passed via stdin), submitted prompts, raw model replies accepted by the CLI parser, final displayed replies, latency, usage, and failures. The product latency wraps `say_scoped`; direct latency includes prompt construction, CLI execution, and response parsing. Both exclude fixture creation and authentication checks. Per-call latency measures the CLI process separately.

Each usable leg must have one successful call in a fresh thread. The product leg additionally requires a prompt of at most 8 KiB without ordinary world/tool-result blocks, and a model synthesis with a single `say` field that matches the returned reply after display normalization. An error, fallback message, or noncompact run is reported in `invalid_reasons` and makes the run fail. Exclude these from comparisons.

`input_tokens` already includes `cached_input_tokens`; don't add them. A missing field stays null (a reported zero remains zero) and appears in `missing_usage`, independently of whether the answer is usable. Keep that case for quality and latency if otherwise usable, but omit that token metric from the paired comparison. No token estimates or character-to-token conversions are used.

Score the replies blind to arm where practical. For each pair, check whether the answer comes first, whether it distinguishes an observed edit from successful verification, whether it separates recorded rationale from inferred rationale and proposed alternatives, and whether it qualifies any ETA rather than inventing a precise estimate or claiming completion. Then report pairwise quality, wall time, and token differences separately. Keep unknowns visible; a win on some questions is not general superiority.

This measures S1 (time/quality/tokens) and S2 (the five follow-up intents) via the same public entry point an application uses. For S3, the evaluation does not assume T1's prompt format or implementation; only the measurement transport and direct comparison are Codex-specific. One provider and one fixture are not evidence that every Aether engine improves.

## First product measurement (309d24a)

All five pairs returned usable, model-authored answers, one fresh subscription CLI call per arm per question. Requested model: gpt-6.2-sol, low effort; the stream returned usage but did not independently identify the served model. This is a synthetic mission, one sample per question, with the source facts already provided to the direct arm. No production Engram or terminal data was accessed.

| Question | Aether (s) | Direct (s) | Aether input + output | Direct input + output |
|---|---:|---:|---:|---:|
| Status | 5.658 | 5.656 | 13,631 | 13,769 |
| Rationale | 5.177 | 6.874 | 13,617 | 13,832 |
| Judgment | 5.524 | 6.485 | 13,617 | 13,795 |
| Alternatives | 6.330 | 6.222 | 13,656 | 13,794 |
| ETA | 7.012 | 6.678 | 13,683 | 13,805 |

Across the five turns Aether used 29.701 s and 68,204 tokens versus 31.915 s and 68,995. Input/output separately: 67,570/634 versus 68,202/793. Cached input **is included** in input: 39,424 vs 49,280; consequently noncached input was **higher** for Aether (28,146 vs 18,922). These counts do not establish lower cost. One Aether turn reported zero cache reads; the experiment cannot attribute that cache difference to the feature.

Qualitative inspection: the compact rationale distinguished the recorded problem from the inferred reason to batch updates. The judgment explained the trade-off (potentially slower intermediate updates). The direct status answer situated the last observed edit more precisely. Both proposed alternatives as suggestions rather than historical decisions. The direct ETA gave a conditional 1–3 minutes without evidence about verification duration; the Aether reply identified what remained to verify without inventing minutes, though it was wordier than needed. No completion-time ground truth, universal speed advantage or cross-provider quality result is implied.

## Hindsight-blind historical ETA replay

Run the same launcher with `--historical` and the same dedicated subscription environment. Six fresh product turns: each of three past mission branches is observed at its first recorded commit, once without and once with a short historical Git reference. The order alternates. Do not treat a replayed Git snapshot as a transcript of an actual agent, and do not treat this experiment as automatic production history lookup. The reference arm supplies only the five most recently integrated eligible branches with the same first-commit type (docs/fix/feat), **already merged before the forecast cutoff**. The model sees a first-commit subject, the target definition and, optionally, those five elapsed durations rounded to minutes. It cannot inspect the repository. Scoring uses the target's final commit only after predictions are saved.

Frozen local main: b4c4d01. Sampling: newest first-parent mission merges (merge message contains aether/); take the first three whose side branch has at least two recorded first-parent commits with the second and last timestamps strictly after the first. For a merge M inspect the first-parent side history M^1..M^2 in chronological commit order. Elapsed means **committer time at last side-branch commit minus committer time at first**, not test success, agent activity duration or time waiting for merge. This selects multicommit branches and excludes single-commit and ambiguous-timestamp cases; no generalization to all tasks. A no-range response is an abstention, not a correct duration prediction. A historical min/max or median explicitly disclaimed by the model is not a prediction either. Report numerical forecast coverage and whether the observed endpoint was in each forecast, alongside the typical error of using the historical median.

### Scoring key (never in model input)

| First commit | Target last commit | Recorded interval | Earlier reference first commits (minutes) |
|---|---|---:|---|
| 8ab4fdc | a47672c | 9m 31s | 6055023 (23), a09ba1f (386), 0b6ab15 (76), 39548ad (213), aed7915 (238) |
| a1f1905 | fd75afc | 17m 0s | 2e7e10d (9), 40f6363 (9), ca71b3c (135), a752615 (1338), 7e5b7e6 (62) |
| 1ffca3e | 5befebe | 43m 9s | c2dca19 (531), e29901b (17), 7d96a68 (179), 2c3aabc (658), 10e33a3 (662) |

**Observed replay.** With only the cutoff, all three answers declined a numerical forecast. With earlier Git examples, the documentation case gave a conditional historical window of about 20 min–6.5 h (actual 9m31s, outside); OpenCode explicitly estimated 9–62 min conditional on resembling the faster prior jobs (17m, inside); global actions quoted a conditional 17 min–11 h window and disclaimed knowing the time remaining (43m09s, inside the window). Containment does not imply practical accuracy: only the second was a clear task-specific numerical estimate, and its similarity assumption was unverified. The absolute errors of simply using the earlier medians were about 203, 45 and 488 minutes, respectively. Do not enable automatic deadlines from this reference class. These outcomes are the final rerun after attributing the optional references directly to the replay brief rather than a simulated agent message.

**Concurrent feature comparison (separate synthetic task, consecutive not parallel calls).** Final run, one sample per question per arm: 28.299 s / 68,210 input+output tokens for Aether versus 30.666 s / 68,879 for direct Codex. Four of five faster; alternatives slower. Input/output/cached: 67,593/617/47,104 vs 68,157/722/49,280; cached tokens are part of input. Noncached input was higher for Aether. In the status case Aether reported the last observation roughly 20 seconds ago without inferring live activity; for ETA it requested a concrete streaming test rather than inventing its duration. No claim of general speed, cost reduction, or calibrated remaining time.
