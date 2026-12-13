# Comparing missions

Aether can present two missions that were explicitly linked when launched as alternatives for the same task. The comparison is read-only: it helps inspect their work but never merges, discards, or pushes either branch.

## What the comparison shows

Each candidate has a short evidence summary and a bounded patch excerpt. Evidence comes from the mission's registered worktree, the diff from its recorded base, its current tree state, and a verification receipt only when that receipt matches the current commit and is clean. A read-only `git merge-tree` probe checks real conflicts against the mission's recorded source branch; being behind the base alone is not called a conflict. The patch is limited to a few changed files and lines; omitted or protected content is called out rather than represented as an empty diff.

The verdict may state a relative preference only for a settled, clean candidate with a complete full verification pass over another settled, clean candidate with a current complete full-verification failure. This is a comparison of observed verification, not a claim about implementation quality. Quick, stale, dirty, missing, failed-to-read, or truncated evidence cannot support a winner.

## Acceptance remains a separate review

Verification receipts do not establish that the original acceptance criteria were met. The comparison labels criteria as unassessed and includes a typed extension point for an independent review keyed to the exact HEAD and acceptance text. A finding for another commit or request is ignored; the comparison does not launch a reviewer itself. If evidence is incomplete or does not distinguish the candidates, Aether abstains and says why.

## Visual previews

For tasks identified as visual design work, the handoff asks each agent to save a real final rendered screenshot as `<mission-id>.preview.png` beside its `<mission-id>.md` handoff. Aether never generates or executes the preview. The paired terminal view reads only those fixed, mission-derived paths, requires the handoff to exist, and rejects old captures, redirected/reparse paths, multiply-linked files, invalid PNGs, and images beyond conservative byte, dimension, pixel, or decoded-memory limits. It renders a small Unicode luminance thumbnail; missing, stale, invalid, and unsafe files are labeled rather than replaced with illustrative pixels. The preview is informational and does not choose an aesthetic winner.

## Choosing a branch

After both agents stop, Aether shows the focused pair in the same conversation. Say **Muéstrame la comparación** to refresh. To focus a different pair, ask **Mis comparaciones**, then **Ver comparación <id>**. The view uses the stored pair IDs; it never groups similar task titles. Opening historical results does not restore access to a worktree.

Inspect the diffs, previews and evidence before deciding:

- **Elegir A**, **Elegir B** or **Me gusta más el segundo, quédate con ese** opens the normal merge confirmation for a settled candidate. No merge runs until you confirm. The other worktree stays intact.
- **Pedir mejoras** shows how to address a specific live agent. For example, **Pide mejoras a B: aumenta el contraste del menú** proposes a supervised message. Refresh the comparison to inspect new work.
- After integrating one candidate, **Descarta la otra** asks for a separate discard confirmation. Running agents and unsafe deletions still trigger the normal guards. No step pushes changes.
