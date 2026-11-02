# Claude subscription usage

Agent Radar receives Claude quota through `scripts/claude-statusline.mjs`. Unlike
Codex's active `account/rateLimits/read` poller, this is a push integration: starting
Radar alone cannot retrieve Claude limits. A configured status line must run while
Radar's collector is listening. No credentials or external settings are read or
changed by this integration.

## Startup and connection state

The backend exposes `get_claude_usage_status` and emits `claude-usage-status` with:

| `state` | Meaning |
| --- | --- |
| `waitingForStatusline` | No valid status-line object received since Radar started. |
| `connectedWithoutLimits` | Latest object received, but contained no parseable quota windows. |
| `available` | Latest object contained at least one parseable quota window. |

`lastReceivedMs` is null at startup, otherwise the arrival time in epoch milliseconds.
These are observations, not a persistent connection or a guarantee of freshness.
Missing limits do not establish the account's plan, remaining quota, or zero usage.
Claude may not emit limits before an API response, and some accounts/payloads have
no limits. The backend cannot distinguish those reasons from the payload alone.

`get_usage` / `usage-update` remain quota-only. A payload without limits does not
invent a snapshot or erase the last reported one. Its `updatedMs` remains the quota
arrival time, not the connection observation time. Snapshots are in memory only;
a Radar restart returns to waiting until another status-line invocation arrives.

**UI integration:** the Usage popup and Thread Limits rail subscribe to
`claude-usage-status`, then fetch `get_claude_usage_status` for initial state.
They distinguish waiting from received-without-limits even before quota exists.
Reported windows show complementary integer used/remaining percentages (37.5% used
renders as 38% used · 62% left) and the last quota report's local timestamp. Later no-limits observations retain that timestamped snapshot;
expired windows show “window reset” and no remaining percentage. A status-line
configuration by itself is not evidence of connection.

## Forwarding

The bridge posts the raw stdin JSON to `/usage/claude` and waits for the collector's
response, bounded by a 700 ms deadline. Previously it forcibly exited after 120 ms,
even though the request had a 700 ms timeout. Synthetic delayed acknowledgement
reproduces that early exit; it is a delivery race, not proof that every post was lost.
Offline/unresponsive collectors remain silent and exit 0. The script prints the same
available percentage line, and never retries, persists input, or edits settings.
The collector rejects malformed JSON with 400; valid non-object JSON is ignored
with an empty 200 response. Neither changes quota or connection state.

## Checks

- `node --test ui/usage-status.test.cjs` (DOM/Tauri mock; no browser required)
- `node --test scripts/claude-statusline.test.mjs`
- `cargo test --offline --manifest-path src-tauri/Cargo.toml claude_`
- `cargo test --offline --manifest-path src-tauri/Cargo.toml`

All test inputs are synthetic. No live quota or startup entitlement is claimed by
these tests; a live UI check requires Claude to emit a status-line payload.
