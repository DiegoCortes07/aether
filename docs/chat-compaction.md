# Automatic chat compaction

Saved chats compact without a command. Before either transport runs, Aether
estimates text tokens from UTF-8 and compares that estimate with the lower
median of up to five recent nonzero input reports for this chat, scope and
answering engine/model. Whole-request usage is compared to the whole window,
not the smaller history allowance. The higher pressure wins; without samples
the local estimate stands. The transport byte cap,
model profile, current request, catalog, reply and safety margins still apply.
The estimate is not the provider's tokenizer or a promise that every prompt fits.

When the session is under pressure, or history reaches the end of its visible
window, Aether keeps the latest complete exchanges and a bounded extract from
the earlier prefix. The first request, selected decisions and instructions,
and scoped read labels can survive. A large imported chat samples both ends
of the older prefix. This is **partial context**: it does not reconstruct every
detail and uses no extra inference. Ask for exact originals when they matter.

The incremental work notebook and cited read findings are local projections,
including on CLI handoffs. A `[tN]` points to the source exchange, not a
claim that the current file still matches the observation. Optional model
synthesis is separate; this projection needs no second model call.

Each chat and policy scope has a separate rolling cache. Live pins stay
separate. Deleting transcript rows invalidates derived state; writing requires
a current user-row anchor so a late completion cannot undo a deletion.
Explicit recalls and short chats keep the existing path, and the transcript
is never rewritten. Manual `/compact` still opens a new summarized chat.

See also: [verifiable-memory.md](verifiable-memory.md).
