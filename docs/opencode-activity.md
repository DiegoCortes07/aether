# Observe native OpenCode requests and responses

The activity adapter converts the OpenCode 2.0.32 native session/context API into shared Thread events. It does not infer activity from usage statistics, inspect credentials, or contact models. Application wiring and synthetic public Thread checks are implemented; live UI acceptance remains pending.

## Integration

The application declares all native modules and constructs `OpenCodeWatcher::new` with the same `event_sink` and Show text atomic used by existing adapters. `NativeWorkers` retains its `Arc` and `spawn()` handle plus the agy and statistics handles. ExitRequested calls `stop()`, prevents immediate exit, and joins on a background thread before `app.exit`. Drop also signals stop and schedules outstanding joins off the UI thread. Collector binding happens before worker startup; only one watcher per source is started.

`Sink` is the existing collector callback. The capture flag is the existing **Show text** atomic, not a new setting. The adapter checks it when parsing and immediately before **each** sink emission. Turning it off does not retract events already stored by the application.

`opencode_process::run(Command, &AtomicBool, Duration, byte_cap)` is reusable by the stats adapter; the stats adapter now uses that same runner. It returns stdout bytes or a categorical `Failure`, never stderr diagnostics. Existing aggregate stats must remain separate from event-token accumulation; do not add these native message totals to aggregate totals a second time.

## Verified native interface

The parent observed installed 2.0.32 responses for these commands; tests here use only synthetic fixtures:

- `opencode api GET /api/session`: `{data: [{id, time: {created}, ...}], cursor: {...}}`
- `opencode api GET /api/session/<id>/context`: `{data: [{id, type, time, ...}]}`

The CLI owns server discovery, startup, and authentication. The adapter never reads auth files, passwords, configuration, session titles, directories, or system/reasoning text. No external configuration is changed. In Rust there is no Git Bash path conversion. Windows npm requires `cmd.exe /d /s /c` around `opencode.cmd`; only the two fixed GET routes and validated alphanumeric/underscore/hyphen IDs can reach that shim.

| Native record | Thread event | Captured content |
|---|---|---|
| Newly created session seen while connected | `session.start` | No title or location |
| `user` | `prompt` | `text`, only with Show text |
| Completed `assistant` (`time.completed`) | `model.call`, then `message` | Provider/model ID, input/output/cache-read tokens; only `content` parts with `type: text`, gated by Show text |
| `idle` | `turn.end` | No outcome text |
| Reasoning, system, unknown/tool records | None | Always ignored |

Session IDs are `opencode:<native-session-id>`; event IDs also contain the native message ID and fixed event suffix. Token counts occur only on `model.call`, never again on `message`. Assistant partial records emit nothing until completion, including partials present during the initial baseline. Completed records emit once. No tool start/end, subagent hierarchy, error semantics, quota, billing, or request timing is fabricated from unverified fields. Model calls are completion observations, not real-time network request interception.

## Baseline and bounded polling

Startup baselines existing contexts without replay. Sessions discovered later are read from the beginning only if their native creation time is at least the watcher's start time and observation was connected. A failed/malformed session-list response marks all sessions for a fresh baseline. A failed/malformed context marks that session for baseline. Reconnection intentionally drops activity that completed during the gap rather than replaying historical responses. Pending assistant records may still finish after a successful baseline.

| Bound | Policy |
|---|---|
| Session listing | First **32** entries only; cursor pagination deliberately unsupported |
| Context polling | At most **8** contexts per cycle, rotating for fairness |
| Stored identities | **128** sessions, **8192** messages each; saturation ignores new IDs instead of evicting and replaying old ones |
| Response bytes | **2 MiB** combined stdout/stderr per CLI invocation; oversize fails closed |
| CLI duration | **1 second** plus at most **250 ms** direct-child cleanup polling |
| Cycle duration | Check **5-second** budget before each context; one in-flight command may extend it; then **2 seconds** interruptible idle |
| Captured prompt/reply | **4000 Unicode characters**, using the existing adapter truncate convention |

No persistent replay cache is written. Retained identities survive list disappearance but not app restart; restart always baselines again. Very large contexts fail closed; lists beyond the cap, late-discovered sessions, saturated identity maps, slow CLI responses, and disconnected intervals can lose observations. This bounded poller is not a lossless event stream.

## Process safety

The reusable runner currently supports Windows only; other platforms return `Failure::Unsupported`. No Cargo dependency changes are needed. It uses Win32 job objects and the Windows native `NtResumeProcess` entry point:

1. Create a kill-on-close job; spawn the CLI suspended with piped stdout/stderr and null stdin.
2. Assign it to the job before resuming, preventing descendants from escaping before assignment. Fail closed if assignment/resume fails.
3. Poll pipes with `PeekNamedPipe`, reading only available bounded chunks on the same thread. There are no reader threads or output files.
4. On success, error, timeout, oversize, or stop, terminate/close the job, including descendants after direct-child exit. Poll `try_wait` for no more than 250 ms; never call blocking `wait`, `output`, or `taskkill`.

Stop is checked before spawn, before resume, during collection, and before emission. An in-flight native OS spawn/resume operation cannot be cancelled synchronously; subsequent checks terminate its job. CLI nested-job incompatibility fails closed. The synthetic descendant test verifies termination when a direct Node process exits while its descendant holds inherited pipe writers.

## Verification and remaining proof

Standalone harness: `.tmp/opencode-activity/Cargo.toml`, using only existing dependencies and path-including the new modules. With a pre-created Windows-compatible temp directory, run:

```bash
PATH=/c/Users/diego/.cargo/bin:$PATH TEMP=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp TMP=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp TMPDIR=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp cargo test --offline --manifest-path .tmp/opencode-activity/Cargo.toml
```

Tests cover native conversion, privacy, Unicode caps, stable IDs, token non-duplication, baseline/reconnect, completion transitions, list bounds, stop, synthetic shim argument handling, successful subprocess output, nonzero exit, stdout/stderr oversize, timeout, and descendant cleanup. They invoke installed Node/cmd only, not OpenCode or a model.

`src-tauri/tests/native_activity.rs` feeds synthetic native records through public watcher APIs and the production shared sink, asserting identical stored/emitted events, privacy off/on/off, no replay and token deduplication. It writes `.tmp/native-activity/events.json`; run the repository Rust suite before `ui/native-activity.test.cjs`, which delivers those Rust-produced events through the shipped UI's public `agent-event` listener and checks Thread/model/source isolation. No JavaScript activity payloads are fabricated. Live newly created sessions, WebView rendering, installed CLI timing/size compatibility and shutdown under the real host remain unverified. S3/S4 monetary usage and quota are not implemented by this activity adapter; Antigravity is separate work.

## Key Learnings

- OpenCode v2 exposes native request/reply records through session/context, not aggregate `stats`.
- A pending assistant can complete without changing its message ID; baseline identities must retain that transition.
- Killing only the direct CLI process is insufficient: descendants can keep pipes alive after it exits.
