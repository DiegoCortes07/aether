# Switching models without moving authority

Aether builds a new prompt from local sources. A provider cursor can shorten
that prompt; it cannot grant access to another chat or approve an action.
Pi's session history and Gentle Shell's separation of roles are design
references, not installed requirements.

## Persistent chats

Every terminal chat is persistent from its first message. Its text is stored
locally after Aether's usual redaction and can be sent as context to the next
selected provider. This includes `anthropic-api` and `openai-api` as well as
Codex (`openai`), Claude Code (`claude`), Antigravity (`agy`), `opencode` and
`deepseek`, `local`, `openrouter`, `groq`, `kimi`, `zai` and `gemini`.
The APIs do not need a native cursor. Switching models changes how
the history is projected, not who owns it. A provider's credentials are
never part of this transcript. Do not paste secrets into messages.

No command or flag is needed. Change the model or provider in place. At
startup the terminal restores the last selected conversation and shows its
most recent 50 saved messages. `/reset` starts a separate persistent chat;
`/resume` returns to a saved one. Existing RAM-only exchanges are not imported.
An unbound direct API request without a named chat still stays in memory.

For example, set a label in Codex, change it in Claude Code, close Aether
and ask OpenCode for the latest label. All three turns belong to the same
local conversation. The previous model need not be online. A fresh chat
does not inherit that label. To try another direction without changing the
original, use the optional [branch controls](chat-branches.md).

Continuity is not a promise of perfect recall. The full saved conversation
and the smaller request sent to a model are different things. Under pressure
[automatic compaction](chat-compaction.md) selects earlier excerpts plus
recent exchanges, without making an extra model call. It does not replace
the transcript or the optional manual `/compact` command.

## What each provider receives

The current request tells the model which engine and model are receiving
it, the input byte limit, inactivity and tool timeouts, step budget and
available tools. A fallback receives its own route details. Plan mode and
answer-only steps narrow the list; a listed tool still needs all ordinary
permissions and confirmations. These details are not part of cached rules
or saved conversation text.

If fitting drops older messages, shortens message tails, trims the world
or omits tool results, the current request identifies the affected sections.
Use `chat_history` to page through saved messages or fetch an original by
ID and offset. It cannot recover arbitrary tool output: use a cited receipt
or, if authorized, re-read only the missing range.

For ordinary saved chats, Anthropic Messages, OpenAI Chat Completions and
non-thinking DeepSeek receive prior user/assistant exchanges in native roles.
The adapter pairs each historical tool result with a newly normalized call ID
and uses only tool names in the current catalog. A missing tool becomes an
inert observation. The exchange is assembled from stored row IDs, not parsed
from a prompt. Provider-private reasoning and signatures are not replayed.

Codex, Claude Code, Antigravity and OpenCode use their supported CLI context
or a compatible cursor, plus bounded text. The same text projection is used
for DeepSeek with thinking enabled, explicit transcript recalls, and when a
complete typed exchange cannot be safely fitted. This avoids inventing
reasoning blocks or splitting a call from its result. The original transcript
is unchanged whichever projection fits.

In the text projection, the fixed rules and recent history come before
the rolling memory summary, read receipts and live world. Appending an
exchange can therefore reuse the previous history up to its closing tag,
even when the excerpt count changes. The summary is still untrusted data.
Refitting, editing or sliding the history window can break that prefix.
The local `cache_prefix_` tests measure shared bytes, not provider cache hits.

## What can cross a turn?

| Source | Projection | Lifetime |
| --- | --- | --- |
| Visible exchanges | Redacted user and assistant text in order. Fetch requested ranges before truncating the ordinary prompt. | Named chats retain originals beyond 500 turns until undo or deletion; private API text stays in RAM |
| Facts and decisions | Pins plus bounded extracts with a count of retained excerpts and candidates, not a claim of complete coverage | Existing chat summary, or the private in-memory equivalent |
| Read evidence | Allowlisted call, result category or row count and source category; never a runnable tool message | At most four pairs from eight compatible exchanges in a prompt |
| Tool journal | Pairs of selected arguments and a filtered result, bound to the user and answer rows | Up to 32 pairs and 16 KiB per completed exchange; only within the same chat and policy scope |
| Model change | Requested and answering provider/model plus selected effort when known | Completed saved exchanges in `aether_chat_events`; private frames stay in RAM |
| Attachment | [Accepted image bytes and a path-free marker](aether-images.md) on the original saved user row | Bounded follow-up context; never restores a cursor or a permission. Failed-only, unbound and private attachment turns are not retained |

The journal keeps bounded excerpts from eligible local reads and structural
results from protected sources. It selects fields, not entire argument maps:
relative paths, ranges, limits and public source labels can be retained.
Under byte pressure, result bodies shrink before whole pairs are evicted.
CLIs and typed adapters share a compact list of recent file findings with
`[tN]` references, newest first, so a switch need not repeat the same read.
Shell commands, cursor handles, terminal dumps, private memory content and
approval cards are not copied into it. Historical calls are evidence, never
work to execute. Undo and forget remove the matching records. A stop or
stall with visible progress saves a partial answer, outstanding work and
source receipts together. An empty cancellation, unresolved confirmation
or unacknowledged provider request cannot advance a native cursor. A clean
terminal response accepted just before a stop can still advance it.
Unbound direct API answers do not
become durable turns. As with chat text, redaction is not encryption.

After a restart the database supplies saved visible messages, pins, extracts
and scoped receipts. Each event references both transcript rows; deleting
either deletes the receipt. File audit entries use the user turn ID, not
the copied contents of files. Old chats require no guessed backfill.
After manual compaction the new chat has
the summary and pins, not permission to quote another chat. Resume the
source chat for an original. A summary is not a quotation. See the
[compaction rules](semantic-compact.md) and [provider matrix](perf/universal-conversation.md).
See [the handoff checks](perf/structured-chat.md) for the distinction
between loopback API tests and real, tool-free CLI conversations.

Privacy boundaries here describe Aether's local memory, not a provider's
retention policies. Existing confirmation and plan-mode gates apply to each
new action, including requests that refer to old results.

## Lease boundary

A single client admits one chat turn. A scoped runner receives a fresh
revocable ticket and a new bridge, never a prior permission or approval.
The key covers chat, provider, model, profile, actual target worktree, working
directory, roots, plan mode and effective autonomy settings. Only saved
chats without private input qualify. A changed policy fingerprint causes a
cold handoff, not a migration. The old ticket expires before bridge teardown.

Panel focus alone is not an authority change. A local preflight failure can restore
an unchanged cursor; an ambiguous provider failure cannot. On a compatible return, Codex
and Claude can use an [exact ordered suffix](native-catch-up.md); a mismatch
gets a bounded cold handoff. OpenCode keeps the full local projection; AGY
requires a verified replay. Set `AETHER_NATIVE_CHAT_MEMORY=off` before starting
to opt out of scoped native resume. The default is scoped; unknown values
fail closed. This does not enable account-wide memory or erase provider files.
Privileged processes remain per-turn. Only the [tool-free AGY worker](perf/agy-worker-lifetime.md)
can stay warm for up to 60 seconds, with separate ACP sessions.

## Asking for originals, including in a mission

- `lo anterior` selects the preceding reply, its adjacent question when
  available and later user messages. `tus dos respuestas anteriores` selects
  two replies, not two screen excerpts. `las últimas tres propuestas` searches
  for three proposal messages (explicit proposal wording or numbered items).
  Intervening messages and subsequent corrections remain in order.
- `todo lo que hablamos` selects the current chat before this turn. The
  selection holds row IDs and character offsets; it is not a new transcript.
  A large selection can be read through `conversation_recall` with `offset: 0`,
  then each returned `nextOffset` until null. Offsets count Unicode scalars.
  The tool accepts no chat ID, search text or path. It expires with the turn.
  To look around the current chat without a requested range, the model uses
  `chat_history` (see `docs/aether-native-tools.md`).
  A step or context budget can require a follow-up or a narrower question.
- For a chat delegation, Aether places the original range in the actual
  handoff context, fenced as data, and shows that document for approval.
  Later user corrections override conflicting proposals; the current request
  takes priority. The model's brief cannot supply the originals. No historical
  command, permission or confirmation is reusable. Use the chat, not a typed
  terminal launch, for contextual delegation.
- Missing, detectably clipped, protected or private originals block delegation.
  If the whole handoff exceeds 128 KiB, narrow the request. Pages are not an
  authorization to launch from a partial brief. Aether cannot reconstruct
  previously pruned rows, lost API memory, or unmarked truncation by a provider.

## Local context budget

The transport's input cap is in UTF-8 bytes, not tokens. Recompute the
history allowance for the selected provider and model at each step.
Local, Claude Haiku and the two named Luna profiles use at most the
64 KiB history profile (12 entries, 800 characters of assistant text);
other models scale with the transport up to 48 entries and 3,200 characters.
These are conservative Aether policies, not advertised model windows.

A persistent chat may also carry complete recent visible replies up
to 8,000 additional UTF-8 bytes when that space remains after the ordinary
history, current request, world, tools, response reserve and provider catalog
fit. This bounded extension never evicts context the normal fit already kept;
oversized replies stay under the normal per-model history cap. This
changes neither the normal turn-count policy nor explicit recall, and it does
not create a provider-side memory capability.

Charge policy, current request, summary, world, suffix, digest and native
catalog before assembling a larger window. Reserve the current results
(at least 1/16), reply (1/32, or 1/16 for compact profiles) and margin
(1/32). These are history allowances, not provider output guarantees.
Under pressure remove older turns before cutting the world or shortening
tool envelopes. Never offer a clipped original as a quotation. A bare
small prompt without results keeps the legacy fit. The local automatic
projection does not depend on the provider compacting its own session.

### If the model refuses the input

A specific context-window rejection can trigger one fresh, smaller request
in the same turn, not a switch of account or provider. Aether keeps the
current request and policy, discards an unusable native cursor and reduces
older conversation context. The emergency window can omit prior images,
tools and earlier replies. It does not rewrite the saved transcript.

An ordinary bad request, a quota response or truncated output is not a
context rejection. Aether does not start this recovery after output, a
tool call, cancellation, an explicit request for original messages or
a prior recovery. If reducing the history is insufficient, shorten the
current message or select a model with more context.

See also: [verifiable-memory.md](verifiable-memory.md).
