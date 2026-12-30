# Chat answer presentation

Bold text uses a warm emphasis color distinct from ordinary prose. In Markdown tables, long values wrap within aligned columns when there is room. Very narrow panels show labeled records instead. Copy and export still use the original message.

Hover a completed reply to copy, quote or regenerate it. Hover actions are temporary: you can open one reply's sources and move straight to another reply. To keep a message selected, click the message itself or use Alt+M. Expand folded sections with **Ampliar** and inspect available sources via **Fuentes y detalles**. Alt+↑ and Alt+↓ move between questions.

AETHER should choose a useful presentation for each answer rather than defaulting to a wall of prose. Keep ordinary facts brief; use a compact comparison table for comparable options, a small labeled text chart for a real measured trend, or an arrow flow for a process. For multiple agents, favor compact `Agent · Task · Status` rows and include a concrete next action when the evidence supports one.

For inventories, checks, requirements, progress and compliance, prefer one row per item with an explicit status. For example, `Elemento | Recibido` and `Constelación de bienvenida | Sí` report receipt, not implementation or verification.

Presentation never changes the answer's evidence or permissions. Do not invent missing values, agent tasks, or states. If a visual would add noise or the data is incomplete, use concise prose and say what is unknown. Keep output readable in a plain terminal: simple Markdown, short labels, and labeled text bars, sparklines or arrows. The TUI renders Markdown agent tables as compact rows with a distinct identity accent for each agent and an accent on known status words; unknown status text stays neutral.

## Recalling a decision across chats

Lead with the current decision or preference. Include the recorded reason and blocker when relevant. Saved chat memory is independent of Engram: if `purpose_read` answers the question, skip unrelated project or file searches. Distinguish a remembered decision from current evidence or permission to act. Explain any limitation that changes the answer, but leave out unrelated service outages, tool names and agent control tags unless asked.

### When the initial context is incomplete

The model gets a **Sources** line on turns with relevant reads. It is built from the current turn, not from a fixed number of tools. Use the shortest applicable route; don't call every source. The current availability notice takes precedence over examples in the shared instructions or a cached schema.

Plan mode applies the same availability checks to its read-only catalog. No attached Engram client means no project-memory route, even though the diagnostic `memory_status` may still be available. Listing a configured route does not assert that the service is online, and never grants permission.

| Missing fact | Where to look |
|---|---|
| What was said in **this** chat? | `chat_history` for saved messages. Browse without arguments or pass a distinctive `query`. Follow `nextBefore` as `before`; for a cut message use its `id` and continue with `offset=nextOffset`. |
| Which original words did this request refer to? | `conversation_recall` only when an original was selected; follow `nextOffset`. Incomplete quotations are not a handoff. |
| What did we decide in another chat? | `purpose_read` for scoped saved decisions, not a transcript browser. Pass `nextCursor` as `cursor` even after an empty page. |
| What does the project remember? | Resolve the exact Engram key with `memory_projects` if needed, then use context, search and the full observation. Do not guess the project from a folder name. |
| What did an agent actually do? | Check capture limits with `source_coverage` if unclear. Use the session ID or find it with `session_list`, inspect `session_read` and check artifacts or verification receipts. |

If a source is unavailable, don't switch to a broader scope to bypass it. Ask for the missing detail only if permitted reads cannot resolve it. Neither an excerpt nor the absence of a hit proves what happened.

**Example:** if a summary mentions a valve but omits the agreed setting, try `chat_history({"query":"válvula"})`. The search treats punctuation literally, ignores case and folds Spanish vowel accents. It examines up to 120 visible saved messages per page and returns at most six matching messages, with one excerpt per message. It searches the full saved text, not just the 600-character preview. It does not search unsaved API messages, other chats or the engine failure log.

- The search starts before the saved question itself, in named and desktop chats. That question can be found by future turns.
- Search results may be `partial` because a message was clipped (`cut`) or some turns were not saved (`notSaved`). Only a non-null `nextBefore` means there are older rows to search.
- If `nextBefore` is present, keep the same query and pass that value as `before` to look further back, even when `turns` is empty.
- To inspect a hit, drop the query. Use `{"id":42}` for the original from the start, or `{"id":42,"offset":815}` if the result actually returned `id=42` and `matchOffset=815`. Offsets count characters, not bytes. Continue with `nextOffset` as needed.
