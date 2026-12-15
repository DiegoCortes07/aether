# Persistent chat branches

Saved terminal chats can fork or clone without changing their source. Both operations create a new conversation ID and reopen the new chat through the same saved-chat path used by `/resume`.

## Quick path

1. Run `/fork` to list the current chat's stored messages with their selection numbers.
2. Run `/fork <number>` to copy the ordered prefix through that message, or `/clone` to copy the whole chat.
3. Run `/tree` to list related conversations; use `/resume <id>` to navigate to one.

`/tree <id>` shows the family of that saved chat. Indented rows identify each parent and the message where the branch began. The message number shown by `/fork` is one-based and identifies the stored message, not a displayed line or an exchange number.

History and persistence are always on; these commands are optional. The numbering includes messages older than the terminal's 50-row view. Chats with private, RAM-only content cannot be copied.

## Isolation guarantees

- The source transcript is unchanged. New turn rows receive new IDs, and a fork excludes every source turn after its selected message.
- Exchange metadata is copied only when both user and answer rows are present in the copied prefix. Session records follow their mapped user turn. Only images in the selected prefix are copied, so they survive independently of their source.
- Pins are retained only when their source turn is in the new transcript. A fork does not inherit an unbounded summary whose cutoff cannot be proven; a whole-chat clone may retain it.
- Provider session cursors, private provider transcripts, permissions, pending actions, and native UI cursor state are never cloned.
- A failed, busy, waiting-question, or invalid selection does not switch the active chat or copy conversation data.
