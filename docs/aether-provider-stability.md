# Aether provider boundaries and output limits

AGY and DeepSeek return text; they do not run Aether tools. Aether may dispatch a valid `{"say":"…","calls":[…]}` object from that text, subject to its own tool registry and confirmation rules.

| Provider | Native tool attempts | Long responses |
| --- | --- | --- |
| AGY | The restricted agent loads no tools or MCP servers. The ACP client refuses provider-initiated RPC requests, rejects native tool updates, and drops the worker on a native attempt. Only chunks from the active session enter the answer. | ACP keeps its existing line framing. Only `end_turn` can complete a reply; `max_tokens` and `max_turn_requests` reject the partial response as `truncated`. |
| DeepSeek | Requests declare no tools. A completion indicating a native function call is rejected even when it also contains valid-looking Aether text. | Non-thinking turns request up to 8,192 output tokens. Thinking turns retain DeepSeek's own budget. Only `stop` can complete a reply; `length` rejects the partial response as `truncated`. |

The local output byte budget defaults to 2 MiB to allow for many small ACP frames, and still honors `AGENT_RADAR_ASSISTANT_OUTPUT_KB`. A provider token limit, a local byte limit, or a timeout can still stop a long answer. AGY can show provisional text while streaming; a failed finish does not make those chunks a completed answer or dispatch their contents. Aether's configured engine fallback is unchanged.

A completed model reply uses the same terminal-safe text for the API, final chat event, and stored history. The final reply retains up to 2 MiB of UTF-8, including any truncation notice; the shorter progress and approval limits are unchanged. Newlines and ordinary spacing inside the reply survive. Terminal escapes and control characters are removed, tabs become spaces, and surrounding whitespace is trimmed.

## Repeated transcript reads

Within one turn, Aether skips a `session_read` if it already retrieved a page for the same source, session, actor, cursor, and tail mode. Failed or unavailable reads do not prevent a corrected call. Changing only `pageChars` does not make a completed page a new read. Advancing cursors and other calls in the same batch still run. If the entire batch is repeats, the next model step must synthesize the evidence already available; calls in that answer are not dispatched. An index, a search and a later entry of one session (`view`, `kinds`, `query`, `at`, `fromTs`, `toTs`) are different reads.

## Git reads that already failed

A folder with no repository in it (typically what a merged or discarded mission leaves under `<repo>-worktrees`) answers `git` and `git_status` with `state: "unavailable"`, `reason: "not_a_repository"`, whether the folder exists, and the real worktrees of the repository next to it. Within one turn Aether does not run a git read again when it already failed for a reason a retry cannot change: any git read of a folder that is no repository or is not allowed, and the same command in a folder where git itself refused it. The model is told why the call was not run; another command in a repository that works still runs. If a whole batch is such repeats, the next step must answer with what it has.

## Tool results that no longer fit

A turn keeps the results of its tool calls in every later step. With an engine of the default 64 KiB input budget that is at most three full results; DeepSeek and the direct API engines take 256 KiB and keep four times as much. When the results still do not fit, the oldest are shortened to their start (which names the call and how it went) before any is dropped whole, and the answer's sources say which of the two happened.

## Verify locally

From `src-tauri`, run `cargo test --lib assistant_agy`, `cargo test --lib assistant_deepseek`, and `cargo test --lib aether::direct`. Fixtures cover native attempts, accepted Aether call envelopes, long replies, truncation signals, and bounded provider and transcript calls. Live provider tests remain ignored.
