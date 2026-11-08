# Claude subscription usage

Agent Radar has two sources for Claude quota. The most recent snapshot of either wins.

1. **OAuth usage endpoint (polled).** From the moment Radar starts, it reads the quota
   with the user's own Claude Code OAuth token. This does not need a Claude session.
2. **Status line (pushed).** `scripts/claude-statusline.mjs` forwards the `rate_limits`
   object Claude Code gives a status line. It only arrives while a configured status
   line runs and Radar's collector is listening.

## OAuth source (`src-tauri/src/claude_oauth_usage.rs`)

This was the user's explicit decision ("Endpoint OAuth de uso"). It supersedes the
earlier rule that Radar never reads Claude credentials (`odd/tasks/agent-radar-mvp.md`
S17), for this read-only purpose only.

- **Credentials.** `$CLAUDE_CONFIG_DIR/.credentials.json` when that variable is set and
  non-empty, else `~/.claude/.credentials.json`. The file is opened read-only, capped at
  64 KiB, and only `claudeAiOauth.accessToken`, `expiresAt` and `subscriptionType` are used.
  The token is never refreshed, written, logged, persisted or emitted; its type has a
  redacted `Debug`, and no status or error text includes it.
- **Request.** `GET https://api.anthropic.com/api/oauth/usage` with `Authorization: Bearer`,
  `anthropic-beta: oauth-2025-04-20`, `User-Agent: claude-code/2.1.0`, `Accept: application/json`;
  10 s timeout, no redirects, capped body. The token is sent to that exact URL only, and
  never when `expiresAt` is in the past.
- **Endpoint stability.** Anthropic does not document this endpoint; it may change or
  disappear. A change shows up as a named status, never as invented numbers.
- **Mapping.** `five_hour` and `seven_day` (`utilization` is percent used, `resets_at` is
  ISO-8601) become the same "5 hours" / "Weekly" windows as the status line. Null or
  malformed windows are skipped, never 0 %. The plan comes from `subscriptionType`.
- **Polling.** Immediately at start, then every 5 minutes. After a 429 the interval doubles
  (10, 20, then 30 minutes at most) and returns to 5 minutes after any other outcome.
  Skipped when Radar runs in offline mode.

A failed poll never erases the last good snapshot and never creates a 0 % reading.

### OAuth statuses

`claude-usage-status` / `get_claude_usage_status` carry an optional `oauth` object
(`{"state": ..., "retryInMins": ...}`, absent until a poll ran or after a status line report):

| `oauth.state` | Meaning |
| --- | --- |
| `ok` | Snapshot read and mapped. |
| `noCredentials` | No credentials file. |
| `credentialsInvalid` | File unreadable, malformed or over 64 KiB. |
| `noOauthToken` | No `claudeAiOauth.accessToken` (API-key account). |
| `tokenExpired` | `expiresAt` is past; open Claude Code to renew it. Nothing is sent. |
| `unauthorized` | HTTP 401/403. |
| `rateLimited` | HTTP 429; `retryInMins` is the backoff. |
| `network` | No answer or another HTTP status. |
| `parseError` | 200 with no usable window. |

A successful poll sets `state` to `available`; failures leave `state` and
`lastReceivedMs` as they were. The UI shows the named status instead of the
"waiting for the status line" hint, and AETHER's quota brief says `sin datos` plus the reason.

## Status line source: startup and connection state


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
a Radar restart returns to waiting until the first OAuth poll or status-line invocation arrives.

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
- `node --test ui/usage.test.cjs`
- `cargo test --offline --manifest-path src-tauri/Cargo.toml claude_`
- `cargo test --offline --manifest-path src-tauri/Cargo.toml`

All test inputs are synthetic (OAuth tests use temp credential files and an injected HTTP
function; the real endpoint and the real credentials file are never touched). No live quota or startup entitlement is claimed by
these tests; a live UI check requires Claude to emit a status-line payload.
