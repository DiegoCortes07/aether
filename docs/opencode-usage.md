# OpenCode statistics

Open **Usage** or the Thread **Limits** rail. Radar runs this read-only command at
startup, then 60 seconds after each completed attempt:

```text
opencode stats --json --cost --models --days 0 --limit 5
```

The JSON shape was verified locally with OpenCode 2.0.32. No server, configuration
changes, prompts, credential reads, or additional dependencies are needed.

## Read the numbers correctly

- **Today** is the CLI's `--days 0` range; its exact start/end and report timestamp
  are displayed. Totals are independent of the model list, which has at most five
  rows and is not exhaustive. Counters are replaced, never accumulated by Radar.
- Each model retains provider, model ID and variant. Steps are **not API request
  counts**. Input, output, reasoning, cache-read and cache-write tokens stay separate.
- **Reported cost** is the CLI's dollar value, not verified subscription billing.
  A real `$0` or zero counter remains zero; omitted values say **unavailable**.
- **Quota not exposed**: these statistics do not establish subscription consumption,
  remaining allowance, or quota reset times. No quota meter is inferred.
- Waiting, unavailable executable, and collection/parse errors are distinct states.
  A failed refresh removes the previous snapshot rather than presenting stale totals
  as current. Negative, fractional counters and invalid costs are rejected.

## Process safety and verification

Each attempt uses `opencode_process::run`: a 25-second response deadline,
1 MiB combined stdout/stderr cap, null stdin and fixed `cmd.exe /d /s /c` shim
arguments. A suspended child enters a kill-on-close Windows job before resuming.
Success, timeout, output limits and stop terminate descendants, with at most 250 ms
cleanup polling; there are no detached readers, blocking waits or taskkill processes.
Stderr is never returned. Missing shim is unavailable; runner/parse failures are errors.
The app retains the statistics join handle and stops/joins it off the UI thread.
Other platforms currently report unavailable (the runner is Windows-only).

Parser and public UI tests cover zero/missing/invalid data, initial/live updates,
startup races, independent totals and replacement without duplicate model rows.
Synthetic runner tests cover timeout, output caps and descendant cleanup. Rendered
The former desktop interface was removed; live CLI compatibility remains unverified. Native request/reply
observation is separate: see [OpenCode activity](opencode-activity.md) and
[agy activity](agy-activity.md). Antigravity cost and quota remain unavailable.

## Key Learnings

- Aggregate snapshots replace previous totals; activity tokens must not be added again.
- Job ownership, not direct-child exit, determines when descendant cleanup is complete.
