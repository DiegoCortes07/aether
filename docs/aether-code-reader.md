# Aether code reader

The chat's code reader opens completed fenced code in a focused, scrollable view. It preserves the source exactly for copying and keeps reading controls separate from the conversation's existing shortcuts.

## Quick path

1. Press **F6** on the chat to open the selected code block (or the current block chosen by the host).
2. Use **Tab** / **Shift+Tab** to move between code blocks; **↑/↓** or the mouse wheel moves through lines.
3. Press **Ctrl+C** to copy the exact source without its Markdown fences. Press **Esc** to return to chat.

## Controls

| Key or gesture | Action |
|---|---|
| `F6`, `Tab`, `Shift+Tab` | Cycle to the next or previous completed code block |
| `↑` / `↓`, `j` / `k`, `PageUp` / `PageDown`, `Home` / `End` | Navigate source lines |
| `h` / `l`, `←` / `→` | Scroll wide source horizontally |
| `Shift` + mouse wheel | Scroll wide source horizontally |
| `F2` | Toggle visual line numbers; copied source is unchanged |
| `z` | Fold or unfold the selected nested code region |
| `F11` | Toggle full-screen reading |
| `Ctrl+C` | Copy the exact source bytes between the fences |
| Left click / wheel | Select a line / scroll vertically |
| Right click, `Esc` | Return to chat |

The reader displays real source from completed assistant messages only. It uses the chat's existing lightweight syntax colours, not a language parser or external highlighter. A block's language comes from its Markdown fence; missing language stays unspecified. Folding, numbering and scrolling affect only the view, never the original response or clipboard contents.

## Integration boundary

The chat exposes completed `CodeBlock` values and the reader's `Viewer` state. The outer TUI loop owns opening the reader, modal focus, key/mouse dispatch and forwarding `Event::Copy(source)` through the existing copy request path. The viewer does not submit commands, edit code, or invoke providers.
