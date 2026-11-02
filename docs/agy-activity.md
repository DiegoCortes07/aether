# Observe Antigravity CLI requests and responses

The passive adapter follows native agy 1.4.12 transcripts. It installs no hooks,
launches no CLI process, and does not copy prompts to disk.

## Integration

`src-tauri/src/lib.rs` now constructs `AgyWatcher::new` with the shared
`event_sink` (EventStore + `agent-event`) and shared text-capture flag (always on).
`NativeWorkers` retains the watcher and `spawn()` handle. ExitRequested signals
`stop()`, then joins all native handles on a background thread before exiting.
Collector binding precedes worker startup so a bind failure starts no workers.
The loop exits after its current bounded poll and at most 500 ms sleep.
`scan()` and `follow_once()` are public synchronous fixture APIs.

Default base: `~/.gemini/antigravity-cli`. Set `AGENT_RADAR_AGY_DIR` to override
that base (not the brain directory). Only
`brain/<conversation>/.system_generated/logs/transcript.jsonl` is discovered;
records cannot supply paths. Existing transcripts begin at EOF, without reading
history. Files discovered later begin at the top only when creation metadata
identifies them as new since startup; otherwise they begin at EOF.

## What appears

| Native evidence | Event |
|---|---|
| USER_EXPLICIT / USER_INPUT / DONE | Prompt |
| MODEL / PLANNER_RESPONSE / DONE | Completed model call, available token counters, response message |
| PLANNER_RESPONSE tool_calls | Message labeled `Tool request: <name> (completion unavailable)` |
| ERROR status | Error metadata, never raw error content |

Every event uses `Agent::Agy`, source `Antigravity CLI`, session `agy:<conversation>`,
and a deterministic step/event ID. Finalized steps are deduplicated with an
8,192-step window; older evicted steps cannot reappear. Do not interpret these
records as streaming generation, final turns, or verified tool completion.
Out-of-order steps below the retained window are ignored.

## Privacy and support limits

Prompt and response text is always included (there is no switch) and is checked on each record and again
before emission. Text is capped at 4,000 characters with the same character-safe
ellipsis convention as Pi. Thinking, tool arguments and GENERIC/SYSTEM_MESSAGE
text are never emitted. Tool names remain visible as capped activity metadata.
No model ID exists in the verified schema; none is inferred or inherited.
Billing costs, subscription quota, tool results and parent-agent links are not
available from this channel. Token counters are not monetary cost or quota.

Discovery inspects at most 4,096 entries per root and follows at most 150 files
per watcher lifetime. Each file poll uses the shared bounded linefeed reader
(4 MiB read, 8 MiB partial buffer); parser lines over 1 MiB are rejected and at
most 100 tool requests are emitted per record. Truncation resets to EOF to avoid
history replay. Same-size replacement is not detectable by the shared cursor;
this adapter targets append-only native transcripts. Creation-time support is
required for reading new files from their beginning. Live external transcripts
were not read during implementation: validation uses synthetic fixtures only.

## Key Learnings

- Native requests/responses satisfy activity observation; aggregate stats do not.
- A planner's tool request proves neither execution nor completion. Message events
  show that evidence without leaving false running jobs.
- S3/S5 activity is implemented here; S3/S4 money and remaining quota are still
  unavailable, not zero. Synthetic integration now exercises native files through
  the shared store/emitter into public Thread rendering; live UI acceptance remains pending.

## Plan quota (`/usage`)

`src-tauri/src/agy_usage.rs` reads the same numbers as typing `/usage` in `agy`. Every 5 minutes (90 s
after a failure) it runs `echo /usage| agy` through the bounded Windows job runner. `agy` answers on
standard input without calling a model and with its own session; Agent Radar never reads or stores any
credential for this.

Each output row is `group<TAB>limit<TAB>NN%<TAB>reset time`, where NN% is what **remains**. They become
meters named `<group> · 5h` or `<group> · weekly` (used = 100 - remaining), ordered Gemini 4 Argon, other
Gemini models, then Claude and GPT models. Rows that cannot be read are skipped, never guessed. Until the
first reading the UI says "Waiting for Antigravity…".

Live check against the installed CLI: `cargo test --lib live_agy -- --ignored --nocapture`.

## Tool requests in the UI

`agy` only records that the model *requested* a tool, never how it ended, so the Rust side emits them as
messages (not tool start/end). The UI shows each run as one line, `run_command ×4 · requested`, instead of a
text-less message; consecutive requests for the same tool merge, and a different tool or a real reply starts a
new line. Nothing implies the tool succeeded or failed.
