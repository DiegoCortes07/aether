# First latency iteration: measure before changing transport

This iteration starts from main `a3d80f9`, after the context audit and chat reliability
fixes were merged. It adds backend timing observations, not a claimed TTFT speedup.
The next decision is whether to optimize transport, context assembly or tool rounds.

## Read the latest turn

The desktop exposes a read-only `aether_latency` command. Rust clients can call
`Aether::latency()`. The result is `null` before the first admitted chat turn.
Each Aether instance retains only its latest turn; no disk persistence or UI change.

```javascript
const timing = await window.__TAURI__.core.invoke('aether_latency');
```

| Field | Meaning |
|---|---|
| `inProgress` | The admitted `say` call is still running, not a success flag |
| `elapsedMs` | Monotonic elapsed time since admission, frozen when that call exits |
| `firstChunkMs` | First nonempty provider callback, relative to admission; `null` when no callback was observed |
| `firstVisibleEventMs` | First non-whitespace `Say`/`SayDelta` emitted on the turn's thread; not frontend paint or necessarily a successful answer |
| `callChains` | Up to 20 model-call chains: at most ten steps and one native-tool retry per step |

Each chain contains `step`, `retry`, exact `promptBytes`, chain-relative `elapsedMs`
and `firstChunkMs`, final attempted `engine`, `fellBackFrom`, and `providerError`.
A chain includes the engine's configured fallback: its time/chunks must not be
attributed exclusively to the final engine. Native-tool retries are separate
records; their prompt byte count includes the reminder when it fits.
`providerError` is the final provider-chain error code, not an assessment of
subsequent JSON parsing, tool execution or answer quality.

**Unknown is not zero.** A callback can genuinely arrive within the first measured
millisecond (`0`). Buffered providers, including current DeepSeek, leave chunk
measurements `null`; their final `Say` still produces a visible-event milestone.
JSON framing can arrive before `SayStreamExtractor` emits any readable text.
Neither callback time nor event emission is a provider-reported first-token time.

## Preservation and privacy

- No prompt/response text, credentials, project/session identifiers, raw errors or
  model-supplied strings are retained in the observation.
- Empty/busy rejected calls leave the previous observation intact. A new admitted
  call replaces it, including local confirmation responses with zero model calls.
- Background notifications on another thread do not become the active turn's
  first visible event. Concurrent readers can inspect the snapshot during a turn.
- Timing locks are released before provider calls, events, persistence or tools.
  Error/cancel paths finish the observation without changing their existing result.
- No prompt reordering, provider parameters, fallback policy, native-tool guards,
  cancellation behavior, stored history or long-answer retention is changed.

## Reproduce offline

Run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib aether::tests::latency_tests::`.
Scripted providers exercise streaming/buffered replies, reentrant and concurrent
reads, fallback, native-tool retries, cancellation, local-only and rejected turns.
Assertions use event order and monotonic inequalities, not timing-sensitive sleeps.
No paid provider requests or credentials are used.

Observed RED: all five tests failed before instrumentation; GREEN: all five passed.
An independent verifier checked the source and executed the SHA256-validated test
binary once from isolated scratch: five passed, exit 0, empty stderr. The desktop
command registration is source-checked, not exercised in a running desktop app.
The baseline/current differential also passes nine cases: each of `say`,
`say_with` and `say_scoped` with long, streamed and cancelled replies. Exact stdout,
stderr and exit codes match. Native activity tests pass (3); UI tests pass
(756 passed, 12 skipped). The broad Rust suite is not green: baseline 3851/51/15
passed/failed/ignored, candidate 3856/51/15. See the feature logbook for the
failure comparison. Traces reproduced the observer timeout on both base and
candidate: its initial query could precede server readiness; the next ten-second
poll then raced the test deadline. A test-only Status readiness barrier fixes that
fixture (3.02 seconds alone, also passes in the full suite). Production polling,
test deadlines and assertions are unchanged. The last full-suite run instead
reported 50 baseline failures plus a build-ID/source digest mismatch. That digest
check passes after refreshing the test artifact (build script contents unchanged).
No post-refresh full-suite total is claimed; global-green verification remains
blocked by the pre-existing baseline failures. Desktop invocation and real
provider latency/cache improvements have not been measured.

## What to improve next

1. Collect real turn samples for the selected engine; separate provider waiting,
   extraction delay and multiple tool rounds. No numeric improvement is asserted here.
2. If first-visible latency is dominated by buffered DeepSeek completion, add SSE
   streaming with bounded parsing, cancellation, usage accounting and tool guards.
3. If input processing dominates, separate verified stable roots/rules from dynamic
   world evidence at typed boundaries; do not parse rendered text or trim safeguards.
4. Consider ACP session reuse only with evidence and tests for tool isolation and
   cross-turn contamination. Keep the current isolation until then.

See [the original audit](perf-context-audit.md) for measured payload fixtures and
its explicitly partial independent runtime verification; this iteration does not
retroactively clear that limitation.
