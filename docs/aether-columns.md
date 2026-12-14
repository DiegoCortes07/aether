# Riel column controls

Riel keeps the conversation central and can save a named three-column preset or custom divider positions. Classic remains independent of these Riel-only settings.

## Quick path

| Control | Result |
| --- | --- |
| Alt+1 | Conversación · 18/64/18 |
| Alt+2 or F7 | Concentración · 0/100/0: only the conversation and its composer, on the whole screen. Again: the columns you had |
| Alt+3 | Supervisión · 28/44/28 |
| Alt+4 | Lectura · 0/75/25 |
| Alt+5 | Desarrollo · 20/55/25 |
| Alt+[ | Collapse or restore the left column |
| Alt+] | Collapse or restore the right column |
| Drag a column divider | Resize the adjacent column; saved when the drag ends |

The minimum central share is 20%. Narrow terminals keep the existing compact fallback and prioritize the chat; a right-side panel that cannot fit moves back to the quota line unless the preset explicitly hides it.

## Integration hooks

- Call layout::columns::load_saved() once during TUI startup.
- layout::rail reads layout::columns::current() in memory, so the render loop does no settings I/O.
- Call layout::columns::handle_key(key) before normal shortcut handling. None means unhandled; a returned io::Result identifies a handled shortcut and persistence failure.
- Keep one layout::columns::DragState in the event loop. On mouse-down call begin(&panels, x); while held call move_to(frame_area, x); on mouse-up call finish() once. Persisting during the drag is intentionally avoided.
- divider_at(&panels, x) is available for a pure hit-test when event code manages drag state itself.

The preference is stored under the optional columns key in tui-settings.json; settings updates merge this key without replacing theme, interface, quota, alias, or future settings.
