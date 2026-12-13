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
