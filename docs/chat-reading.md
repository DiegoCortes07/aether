# Reading an Aether conversation

**Alt+K** jumps up to your previous question. **Alt+J** jumps down to the next one.
They work in the radar and in the normal chat input. The first line of your message
goes to the top of the panel when there is room. The jumps stop at either end.

These are the same directions as the radar's K and J. Windows Terminal already uses
[Alt+arrow keys to switch panes](https://learn.microsoft.com/en-us/windows/terminal/panes).
Up and Down still browse input history, Ctrl+Up and Ctrl+Down scroll by line, and
Ctrl+End returns to the live end. Jumping never replaces or sends your draft.

## Read the conclusion first

Every chat model gets the same writing instructions: answer in warm, direct
Spanish without emojis. A greeting can stay short. When there’s more to explain,
the conclusion comes first in bold, followed by short paragraphs.

For example, if you ask “¿Cómo van todos?”, the first line should tell you
whether anyone needs your attention. Each agent can then have a short label
like **Rendimiento · Codex**. A recommendation belongs at the end only if it
helps you decide what to do next.

## Expand a section

Click a **▸** title to read the detail below it. Click **▾** to close it.
With the input focused, **Alt+S** moves the underline from title to title.
**Alt+O** toggles the underlined section, or the first visible title if none
is selected. **Ctrl+O** still controls tool activity. None of these asks the
model to regenerate text.

Only final replies with Markdown headings are candidates. The introduction
stays visible, as does the first section if the answer starts with a heading.
Short notes, code fences, confirmation cards, errors, and sections marked
as conclusions, questions or warnings are not folded. A long streamed reply
you were already reading stays expanded when it finishes, except for its
sources, which are always closed until you open them.

**Ctrl+F** temporarily opens the details while there is a search term.
Close search to restore your open sections. Folding never edits the answer:
`/copy`, `/export`, conversation history and the model keep the full text.

## Ask about a passage

1. In chat input focus, drag across text in one completed reply and release.
   This still copies the selection as before.
2. Press **Alt+C**. A preview appears above the input. Press **Alt+C** again
   without selecting anything to remove it, or select another passage to replace it.
3. Type your question and press **Enter**. The quote is ordinary user text,
   not a command or a separate request. For example:

   ```text
   > Reanudarlo

   ¿Repite las misiones que ya terminaron?
   ```

The preview can be shorter than the quote. The quote is cleaned like other chat
text and capped at 512 characters. Enter with an empty draft sends nothing.
If a confirmation is waiting, the quoted message stays in the input instead of
answering it. Remove the quote before responding to the confirmation.

## Read each speaker at a glance

The conversation shows what was said and little else. Two blank rows part one
turn from the next; inside a turn, one row parts your message, the summary of
the tools it used and the answer.

Your messages are right-aligned, compact bubbles. When a local send time is available,
it is part of the bubble's upper edge (`╭──── 21:15 ─╮`); it never substitutes a
guessed time, and a bubble too narrow for it has a plain edge. Long messages
show their first three wrapped rows and an exact `Mostrar N líneas más` count. Expanding
the fold does not change the message sent to Aether.

Finished answers keep readable Markdown under Aether's mark, with no header row and no
row for how long they took.

A `Fuentes consultadas` section is always a fold of its own, closed until you open it:
one quiet row that counts the sources (`▸ 3 fuentes consultadas`). Click it, or use
**Alt+S** and **Alt+O**, to read the full list. Once open, the same row also says what the
turn reported about the answer and nothing it did not report: the model, the effort and
how long the answer took (`▾ 3 fuentes consultadas · deepseek-v4-flash · high · 8,4 s`).
The one fact said unasked is a change of model: an answer that came from another model
than the answer before it names that model on the closed row, or on a quiet row of its own
when it has no sources. A source fold stays separate from tool activity, so opening it
never opens tool details.

Quoted context appears inside the user bubble behind a violet rail. The raw quoted
text remains part of the sent message, so copying, history, search and citation use
the original content.
