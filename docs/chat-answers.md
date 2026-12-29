# Chat answer presentation

Bold text uses a warm emphasis color distinct from ordinary prose. In Markdown tables, long values wrap within aligned columns when there is room. Very narrow panels show labeled records instead. Copy and export still use the original message.

Hover a completed reply to copy, quote or regenerate it. Hover actions are temporary: you can open one reply's sources and move straight to another reply. To keep a message selected, click the message itself or use Alt+M. Expand folded sections with **Ampliar** and inspect available sources via **Fuentes y detalles**. Alt+↑ and Alt+↓ move between questions.

AETHER should choose a useful presentation for each answer rather than defaulting to a wall of prose. Keep ordinary facts brief; use a compact comparison table for comparable options, a small labeled text chart for a real measured trend, or an arrow flow for a process. For multiple agents, favor compact `Agent · Task · Status` rows and include a concrete next action when the evidence supports one.

For inventories, checks, requirements, progress and compliance, prefer one row per item with an explicit status. For example, `Elemento | Recibido` and `Constelación de bienvenida | Sí` report receipt, not implementation or verification.

Presentation never changes the answer's evidence or permissions. Do not invent missing values, agent tasks, or states. If a visual would add noise or the data is incomplete, use concise prose and say what is unknown. Keep output readable in a plain terminal: simple Markdown, short labels, and labeled text bars, sparklines or arrows. The TUI renders Markdown agent tables as compact rows with a distinct identity accent for each agent and an accent on known status words; unknown status text stays neutral.

## Recalling a decision across chats

Lead with the current decision or preference. Include the recorded reason and blocker when relevant. Saved chat memory is independent of Engram: if `purpose_read` answers the question, skip unrelated project or file searches. Distinguish a remembered decision from current evidence or permission to act. Explain any limitation that changes the answer, but leave out unrelated service outages, tool names and agent control tags unless asked.
