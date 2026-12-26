# Cloud Integration panel

`/integrations` shows enabled Cloud Integration projects from Aether's local persisted records. It does not poll GitHub or perform work while drawing.

## Quick path

1. Type `/integrations` to open the dedicated project list and its selected-project details.
2. Use Up/Down or `j`/`k` to move between projects; PageUp/PageDown scroll the detail pane. `/integrations show @"C:\path with spaces\repo"` opens directly on one project.
3. Use `s` for platform status, `b` for branches and commit details, or `e` for failure diagnostics and links.
4. Press `r` to request a refresh or `c` to request cancellation for the selected project. Both use the regular Aether chat confirmation and audit path; Esc or `q` closes the view. Reopen it to see newly recorded evidence. From chat, `/integrations refresh @"C:\path with spaces\repo"` and `/integrations cancel @"C:\path with spaces\repo"` use those same confirmations.

The panel shows exact queued branch names, full commit IDs and summaries, checks observed locally and still pending, batch stage, temporary branch, candidate commit, external run and PR identifiers, platform test/build/artifact results, retry/fix counts, configured fixer/reviewer identities, and recorded errors/notices. Missing evidence is labeled pending or not observed; it is never inferred as passing.

Refresh is an explicit remote-read operation and requires confirmation. Cancel is an explicit operation and requires confirmation. The view never edits a project record directly, and an empty or disabled record is not represented as an active project. Quoted roots preserve spaces.

## Keyboard and constrained terminals

Use Tab to complete `/integrations` and Enter to open the snapshot. While open, the panel captures navigation keys; outside the view, existing chat hotkeys are unchanged. On a narrow terminal the list collapses and details use the full width. Enlarge the terminal if the view cannot show details.
