# Chat reading hierarchy

The terminal renderer is the source of truth. Presentation never edits stored conversation text, adds ANSI escapes, or invents provenance.

## Final synthesis and activity

- Intermediate thoughts remain muted; tool results stay compact and ordered.
- A final answer following thoughts or tools starts a separate **✧ Respuesta** section, with one blank row before the answer body. No activity entries are hidden.
- The existing Markdown renderer handles headings, paragraphs, lists, quotes, inline code and fenced code. The engine supplies the actual `Fuentes consultadas` section; the UI does not infer sources from tool names.
- Isolated answers retain their compact mark-only layout. Detail views and confirmation banners retain their existing presentation.

## Sparse star notes

Only sufficiently long final prose receives decorative single-letter accents: at most four per answer, separated by roughly 28 eligible words. Lavender dominates, with occasional muted cyan or warm notes. Placement is deterministic for the same text and terminal width; resizing may reflow and redistribute eligible letters.

Only whole ASCII prose tokens with surrounding whitespace are eligible. Unicode combining sequences, emoji, wide characters, code, inline code, technical rows and the sources footer are left untouched. Approval questions are excluded. Colors are span styles, never text changes; the shared Markdown helper used by detail views is not decorated.

## Reproduce the preview

From `src-tauri`, in PowerShell:

```powershell
$env:CARGO_BUILD_JOBS = '3'
cargo test --lib tui::chat:: -- --test-threads=3
$env:AETHER_TUI_PREVIEW = Join-Path $env:TEMP 'aether-grounded-chat.html'
cargo test --lib write_grounded_chat_preview -- --ignored --test-threads=3
```

The HTML uses the existing TestBackend cell exporter. It contains full (120 × 52) and narrow (60 × 64) terminal layouts of the same synthetic multi-step conversation: search, full observation retrieval, radar reading, final findings, limits and explicit source identifiers. Fixture readings are examples, not claims that a real project or memory database was consulted.

Regression checks bound accent density, assert deterministic redraw and exact rendered text preservation, retain background/foreground and stray-star safety checks, and exercise both widths. Existing approval snapshot and shared Markdown tests remain applicable.
