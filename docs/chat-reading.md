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

The chat looks the same whichever model answers. Some models mark their conclusion,
labels and files; others send plain prose. Aether fills in what is missing when it
draws the answer: the conclusion in bold, short labels such as **Siguiente paso:**,
files, branches and commands as code, and one blank row between parts. Only the
drawing changes: `/copy`, `/export` and the saved conversation keep the model's own
text, and the question of an authorization is always shown exactly as it is.

## Expand a section

Click a **▸** title to read the detail below it. Click **▾** to close it.
With the input focused, **Alt+S** moves the underline from title to title.
**Alt+O** toggles the underlined section, or the first visible title if none
is selected. **Ctrl+O** opens the line of work of the turn. None of these asks the
model to regenerate text.

Only final replies with Markdown headings are candidates. The introduction
stays visible, as does the first section if the answer starts with a heading.
Short notes, code fences, confirmation cards, errors, and sections marked
as conclusions, questions or warnings are not folded. A long streamed reply
you were already reading stays expanded when it finishes. Its sources are counted in
the line of the turn and listed once you open it.

**Ctrl+F** temporarily opens the details while there is a search term.
Close search to restore your open sections. Folding never edits the answer:
`/copy`, `/export`, conversation history and the model keep the full text.

## Ask about a passage

1. In chat input focus, drag across text in one completed reply and release.
   This still copies the selection as before.
2. Press **Alt+C**. A preview appears above the input. Press **Ctrl+C** to
   remove the quote without losing your draft. **Alt+C** with nothing selected
   also removes it. To replace it, select another passage and press **Alt+C**.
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

The conversation and the composer use the whole width of the chat and follow it: widen the terminal, drag a
divider or hide a side column and the text wraps again in the new room. **F7** gives the chat the whole screen;
press it again to get the other columns back. For shorter lines, give the side columns more room
(**Alt+3**, or drag a divider).

Your messages are at the right on a surface of their own, with no border. When a local send time is available
it stands beside the first row; it never substitutes a guessed time, and a narrow panel leaves it out. Long messages
show their first three wrapped rows and an exact `Mostrar N líneas más` count. Expanding
the fold does not change the message sent to Aether.

Each turn of Aether's is signed once:

```text
 ✦ Aether  deepseek-v4-flash
 ▸ 3 pasos · agentes, sesiones y git · 3 fuentes · 8,4 s

   Sigue en curso: falta la última prueba.
```

- **The model** is the one the engine reported for that answer. With no report there is only the name.
- **The line under it** is everything that led to the answer: how many calls and about what, how many sources
  the answer cites, how long the turn took and whether a call failed. It says only what was measured or
  reported, and a turn with none of it has no line.
- **Ctrl+O, or a click on the line,** opens it: every call with what it acted on and its time, what Aether
  said on the way, the list of sources and the effort. The same again closes it.
- While Aether works, the last row says what it is doing behind a star that slowly breathes.

## Act on a message

Click a message, or press **Alt+M** to take the newest one in view and then the one before it each time. A lavender
rail marks it and the row over the composer says what can be done with it:

| Action | Key | On |
| --- | --- | --- |
| Copiar | **Alt+Y** | any message, whole |
| Citar | **Alt+C** | an answer: the composer shows the quote |
| Regenerar | **Alt+R** | an answer: new wording, text only, no tools |
| Código | **Alt+Shift+Y** | an answer with a code block: copies the last one |
| Detalles | **Alt+O** | an answer whose turn has a line to open |
| Editar y reenviar | **Alt+E** | your message: back to the composer, which must be empty |

**Esc** or a click elsewhere lets go of it, and so does typing. Dragging over part of an answer still works
on that passage alone.

## Decide with the consequences in view

A card that waits for you says **necesita tu autorización** beside its title and ends with **Si autorizas**:
what really follows from a yes, such as whether code leaves your machine, whether an agent works in its own folder or in
yours, and what `/undo` can or cannot take back. These are facts of the operation, not a guess about what the
agent will do. They change nothing about how you answer or what a yes authorizes. An operation whose own
sentence already says everything has no such block.

Quoted context appears inside your message behind a violet rail. The raw quoted
text remains part of the sent message, so copying, history, search and citation use
the original content.
