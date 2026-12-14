# Reading an Aether conversation

**Alt+K** jumps up to your previous question. **Alt+J** jumps down to the next one.
They work in the radar and in the normal chat input. The first line of your message
goes to the top of the panel when there is room. The jumps stop at either end.

These are the same directions as the radar's K and J. Windows Terminal already uses
[Alt+arrow keys to switch panes](https://learn.microsoft.com/en-us/windows/terminal/panes).
Up and Down still browse input history, Ctrl+Up and Ctrl+Down scroll by line, and
Ctrl+End returns to the live end. Jumping never replaces or sends your draft.

## Read the conclusion first

Click a **▸** title to read the detail below it. Click **▾** to close it.
With the input focused, **Alt+S** moves the underline from title to title.
**Alt+O** toggles the underlined section, or the first visible title if none
is selected. **Ctrl+O** still controls tool activity. None of these asks the
model to regenerate text.

Only final replies with Markdown headings are candidates. The introduction
stays visible, as does the first section if the answer starts with a heading.
Short notes, code fences, confirmation cards, errors, and sections marked
as conclusions, questions or warnings are not folded. A long streamed reply
you were already reading stays expanded when it finishes.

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

Your messages are right-aligned, compact bubbles. When a local send time is available,
the header shows `TÚ · HH:MM`; it never substitutes a guessed time. Long messages
show their first three wrapped rows and an exact `Mostrar N líneas más` count. Expanding
the fold does not change the message sent to Aether.

Finished answers keep readable Markdown. A response header includes its model and
effort only when the turn actually reported them, and a response duration only when
it was measured. A `Fuentes consultadas` section is an independent fold whose label
counts the references; open it to read the full citations. A source fold stays separate
from tool activity, so opening it never opens tool details.

Quoted context appears inside the user bubble behind a violet rail. The raw quoted
text remains part of the sent message, so copying, history, search and citation use
the original content.
