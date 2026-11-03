# Handoff to Codex: feasibility of a "Jarvis" assistant for Agent Radar

This is a **research task, not an implementation task**. Read this file fully, then `docs/assistant.md`, `docs/session-cards.md`, `docs/terminal-host.md`, `docs/session-history.md` and `docs/ARCHITECTURE.md`. Answer the user in Spanish; the report, code, comments and docs in English.

## Ground rules (do not skip)
- Repo: `C:\Users\diego\agent-radar`, branch `main` (pushed, clean at `bb0b2af` when this was written).
- **Read-only investigation.** Do not change source, tests, config or UI. The only file you may create is the report named under "Deliverable". Do not commit or push. If you want to prototype something, describe it in the report; do not build it.
- Do not launch a model, Gentle Shell, `agy`, OpenCode or a real terminal host against the user's real data to "try it". Any experiment must use synthetic data and a scratch folder in the system temp dir, and must be listed in the report.
- Do not read or print credentials, tokens or the contents of the user's agent histories. Radar's own code and docs are fair game.
- Distinguish **verified** (you ran it or read the code/primary source), **reported** (a secondary source says so) and **unknown**. Give a URL or `path:line` for every material claim. A feasibility answer of "unknown, here is the cheapest way to find out" is a valid answer.

## What the user asked, in their own words
Original (Spanish, verbatim):

> una consulta, crees que podriamos operar la ia (antigravity, el asistente) para poder preguntarle de forma general que estan haciendo todos los procesos ejecutandose? dado que ahora mismo puedo tener a codex, antigravity, claude y opencode ejecutandose, que sea un asistente a nivel de Jarvis, como ironman, que me pueda decir y hablar sobre TODO, ejecutar acciones y demas

> me gustaria un agente que este leyendo el codigo, que podria ser perfectamente gemini, que no lo uso para realmente casi nada, que me vaya diciendo, oye esto es interesante, que tenga la data de TODO sobre los proyectos, sobre que se ha hecho, que se esta trabajando, que dificultades existen.

> quiero que documentes lo que te habia dicho, para dejar a codex investigando que tan factible es tener una ia estilo jarvis que controle y pueda ver todo lo que sucede con las ias y sus trabajos en la app (contexto de proyectos, que estan haciendo, que complicaciones, y que ademas tenga permiso para hacer cosas dentro de estos procesos por via voz (si es posible que me responda via voz tambien), etc)

Restated as requirements to evaluate (do not treat these as approved scope):
- **R1 Global awareness.** One assistant that can answer "what is everything doing right now?" across Claude Code, Codex, OpenCode, Antigravity and Gentle Shell, not one project at a time.
- **R2 Project memory.** It holds the data of *everything* about the projects: what has been done, what is in progress, what difficulties exist.
- **R3 Proactive observer.** An agent that reads the code and tells the user "this is interesting" unprompted. The user suggested Gemini because they barely use it.
- **R4 Actions.** Permission to do things inside those processes (send a message to an agent, stop a terminal, resume a session...).
- **R5 Voice.** Commands by voice and, if possible, spoken answers.

## State of the app today (verified in this repo)
- **Assistant (`src-tauri/src/assistant.rs`, `assistant_agy.rs`, `assistant_opencode.rs`)** is on-demand and read-only. It runs `agy` with an agent file that has `tools: []`, `excludeDefaultComponents: true`, `subagent: false`, `inheritMcp: false`, fails closed if any tool step appears, and strips `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `AGY_ADC_AUTH` from the child environment. Default model `gemini-3.8-flash-low`. One request at a time, 120 s timeout, 64 KiB prompt, 1 MiB output.
- **What it is given**: the user's project description, allow-listed docs (max 6,000 chars each) and up to **150** recent events of **one chosen project**, with credentials masked by pattern and a preview the user must read before anything is sent. Message text is off unless "include excerpts" is ticked. A request carries a hash of the previewed text and is rejected as `stale` if events arrived meanwhile.
- **What it returns**: a JSON object `observed` / `interpretation` / `unavailable`; every cited reference (`e1`, `e2`...) must be one Radar issued; unknown fields are rejected; the UI renders it with `textContent` only.
- **Scopes that already exist**: project scope and **session scope** (a card plus its sub-agents and descendants), plus optional terminal tail (`TerminalTail`, `includeTerminal`). There is **no global scope**.
- **Event store (`src-tauri/src/store.rs`)** keeps **5,000 events in memory**; nothing is persisted. Card ask-history is in the UI's `localStorage` under `askHistory` (30 entries/card, 60 cards).
- **Attribution gap**: Antigravity and OpenCode events carry **no project**, so they are excluded from project context today (`docs/assistant.md`, "Qué se comparte"). Claude and Pi events carry `cwd`.
- **Doing things**: Radar already hosts real terminals (`src-tauri/src/terminal/*`, separate host process, ConPTY, survives Radar closing) and a card message bar ("Hablar") that writes to a hosted terminal through `term_write`. Since `bb0b2af` the Enter goes as its own write 150 ms after the text, because a TUI reads text+Enter arriving together as a paste. Hosted programs are an allow-list (Gentle Shell, Claude Code, Codex, OpenCode). Sessions Radar did not start cannot be written to ("Continuar aquí" resumes them inside Radar).
- **Quota**: Radar already reads Codex rate limits, Claude statusline limits and the Antigravity plan quota from `/usage`. OpenCode quota is not exposed.
- **OpenCode fallback** for the assistant exists behind env vars but its tool denial and a real answer were **never verified with a real model** (`docs/assistant.md`).
- **History**: `backfill_session` can rebuild a Claude Code session's past from its transcript (`docs/session-history.md`).

## What I (the previous assistant) already concluded, to be challenged
Treat these as hypotheses.
1. R1 is the cheap and low-risk part: the data and the safe execution model exist; it needs a global scope and a way to summarize without blowing the prompt budget.
2. R2 needs **persistent storage**; the in-memory store forgets everything on restart. A per-project rolling summary on disk is the missing piece. Open question: metadata only, or also text excerpts (more useful, but sensitive data at rest).
3. R3 should not give the model file tools. Safer: Radar prepares the material (`git log`, `git diff`, changed files, truncated and masked) and the model only reads text. Trigger on events (turn end, commit, repeated failure) with debounce and a daily quota cap, never a polling loop.
4. R4 should be **propose-then-approve**: the model emits a structured action from a closed list (`send_to_session`, `stop_terminal`, `open_card`...), Radar validates and executes it only after an explicit click. The model never gets a shell. Observer (read-only) and actor must be separate agents.
5. **Prompt injection** is the central risk: an assistant that reads other agents' output and can also act can be steered by text inside that output. Human approval for anything that writes or stops is mandatory in my view.
6. R5 voice is a late, optional layer. I did **not** investigate it: whether speech recognition works inside Tauri's WebView2 on Windows, what offline/local options exist, what they cost to ship, and how push-to-talk or a wake word would work are all open.

Secondary-source findings from a quick web pass (unverified, check before relying):
- Gemini CLI has a headless mode (`-p`, `--output-format json|stream-json`). One cheat sheet claims the hosted Gemini CLI is retired on 18 June 2026 for free/AI Pro/Ultra accounts in favour of the Antigravity CLI. Single secondary source: <https://computingforgeeks.com/gemini-cli-cheat-sheet/>.
- Free-tier quota numbers (250 to 1,000 requests/day) conflict between sources: <https://fast.io/resources/gemini-cli-token-limit/>. Do not use them; use what `agy` actually reports.
- Prior art for background code-watching agents exists (VibeCody scans on an interval, default 10 min): <https://turingworks.github.io/vibecody/demos/39-proactive-agent/>. Prompt-injection guidance converges on limiting what the agent can do rather than trusting the model: <https://www.mintmcp.com/blog/prompt-injection-attacks-coding-agents>.

## Questions to answer
For each, state **feasible / feasible with caveats / not feasible / unknown**, the evidence, the cost (new Rust/JS surface, new crates, quota), and the risk.

**A. Global awareness (R1)**
1. What would a global scope need in `build_context` and the request/preview contract? How should 5,000 events across five providers be compressed (per-agent digest, per-session digest, only changes since last ask)?
2. How should events with no project (Antigravity, OpenCode) be attributed? Is there a signal in their transcripts or processes (cwd, window, terminal link) that Radar could use without guessing?
3. Can the existing "observed / interpretation / unavailable" contract carry a cross-agent answer without losing its guarantees?

**B. Memory (R2)**
4. What is the smallest durable store that gives "what was done / in progress / difficulties" per project? Candidates: a rolling markdown/JSON summary per project in `%LOCALAPPDATA%\agent-radar`, SQLite, or the transcripts the agents already keep. Compare cost, privacy, and how it survives a Radar restart.
5. Metadata only vs. excerpts: what exactly would be written to disk, what masking applies, how does the user inspect and delete it?

**C. Observer (R3)**
6. Is `agy` the right engine, or Gemini CLI, or OpenCode, or a direct API? Compare: headless/stream support, ability to run with no tools, auth model (the user pays by subscription, no API keys; Radar must never read or store credentials), quota behaviour, and the account-suspension caveat already noted in `docs/assistant.md`.
7. What does one observation cycle cost in tokens and in quota, and what cap/debounce keeps it from burning the user's plan? Use real numbers from `agy` usage if you can get them from Radar's own quota reader with synthetic input; otherwise say unknown.
8. How is a "finding" represented and de-duplicated so it does not become noise (id, project, evidence refs, severity, dismiss/snooze per project)?

**D. Actions (R4)**
9. Design a closed action list and an approval flow on top of the existing `term_write` / hosted-terminal commands. Which actions are safe to propose, which must never be proposable? What stops a prompt-injected finding from becoming an action?
10. Sessions Radar does not host cannot be written to. Is there any supported way to act on them, or must the answer be "continue it here first"?
11. How should approvals be logged so the user can audit what was done and why?

**E. Voice (R5)**
12. Speech input in a Tauri v2 / WebView2 app on Windows: does the browser `SpeechRecognition` API work there, does it need a network service or keys, what are native alternatives (Windows speech APIs from Rust, a local model such as whisper.cpp or similar), and what would each add to the build? Note the repo builds offline and "do not add crates without asking"; list any new dependency explicitly.
13. Speech output: `speechSynthesis` in WebView2 vs. native Windows TTS vs. a model-based voice. Language: the user speaks Spanish.
14. Activation: push-to-talk global shortcut vs. wake word. What does each need (permissions, always-on microphone, privacy implications)?
15. How should voice interact with approval? A spoken "yes" to a destructive action is a weaker guard than a click; recommend a rule.

**F. Security and privacy (cross-cutting)**
16. Threat model for "reads everything + can act": prompt injection through agent output and repo files, over-sharing to the provider, secrets at rest, local token for the terminal host, voice spoofing. Which existing controls carry over and which are new?
17. What must stay true for the current guarantees in `docs/assistant.md` (no tools, fail closed, preview equals what is sent) to still hold if a global/observer mode is added?

## Deliverable
Create exactly one file: `docs/jarvis-feasibility.md` (English). Structure:
1. **Verdict** (5-10 lines): per requirement R1-R5, feasible / caveats / not feasible / unknown, and the recommended order.
2. **Evidence table**: question number, answer, status (verified / reported / unknown), source (`path:line` or URL).
3. **Proposed architecture**: components, data flow, what is new vs. reused, with the existing Rust/JS modules named.
4. **Risk register**: risk, likelihood, impact, mitigation.
5. **Phased plan** with rough size per phase (files touched, new crates, quota cost) and which phase can ship alone.
6. **Experiments not run**: each with the cheapest safe way to run it and what it would settle.
7. **Decisions the user must make**, as a short list with your recommendation for each. Known ones: (a) metadata only vs. excerpts at rest; (b) which engine for the observer; (c) whether any action may ever run without a click; (d) which voice approach, if any new dependency is acceptable.

Finish your chat reply to the user in Spanish with the verdict and the path of the report. Do not implement anything.
