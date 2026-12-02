# Jarvis Implementation Brief for Claude (Agent Radar / Aether)

> **Documento histórico:** Especificación temprana de Jarvis para la interfaz de escritorio anterior (`ui/`), eliminada posteriormente (`odd/tasks/eliminar-ui-escritorio.md`). Consulta [README.md](../README.md) y [docs/ARCHITECTURE.md](ARCHITECTURE.md) para la implementación actual en `aether-tui`.

## Context & Human Authorizations

The human user has explicitly approved the architecture and granted full authority for the following decisions:
1. **Delegated Authority with Pre-Execution Consent ("Propose-Then-Approve")**:
   - Jarvis has the user's full authorization to execute actions across terminals, sessions, and files, **provided that Jarvis always presents the exact change/command to the human for confirmation first**.
   - Model outputs propose an action; the user clicks to approve; Rust validates ownership and token validity, then executes.
2. **Lightweight Local Persistence Approved**:
   - Approved embedding `rusqlite` (with bundled SQLite) in `src-tauri/Cargo.toml` for rolling session summaries, project memory across restarts, and anomaly audit history.
3. **Execution Topology**:
   - Proceed through implementation in strictly tested, observable phases. Do not break existing contracts.

---

## Phase Breakdown for Implementation

```
Phase 1 (Global Context) ──► Phase 2 (SQLite Memory) ──► Phase 3 (Alerts & Monitoring) ──► Phase 4 (Action Execution)
```

---

### Phase 1: Global Observer Context & Request Schema

**Objective**: Allow Jarvis to answer "what is every agent doing right now?" across Claude Code, Codex, OpenCode, Antigravity CLI, and Gentle Shell simultaneously.

#### Implementation Steps
1. **Extend Request Schema (`src-tauri/src/assistant.rs`)**:
   - Add `scope: Option<String>` to `Request` (supporting `"global"`, `"project"`, or `"session"`).
   - In `build_context_with`: when scope is `"global"`, aggregate recent active turns across all sessions in `EventStore`.
   - For sessions where `cwd` is unknown (e.g. Antigravity or OpenCode), render them under a clear section: `## Project Unknown / Global Sessions`.
2. **Two-Pass Budget Formatting**:
   - Pass 1: Render an executive markdown table of all live sessions (agent, source, model, effort, elapsed time, current tool, last user prompt preview) capped at 12,000 characters.
   - Pass 2: Append recent turn events with citations `[e1..eN]` up to `MAX_CONTEXT_CHARS` (40,000 chars) and verify against `Limits.input_bytes` (64 KiB default).
3. **UI Integration (`ui/app.js` & `ui/index.html`)**:
   - In the Assistant modal (`#assistant-pop`), add a scope selector button group: `[Global | Proyecto | Sesión]`.
   - When set to `Global`, the preview displays all running agents across the system.
   - Maintain the SHA-256 context hash invalidation (`stale` status) if any monitored agent emits a new turn during preview.

#### Acceptance Criteria
- [ ] `ask({ scope: "global" })` includes sessions from all active CLIs in one synthesized prompt.
- [ ] Context stays strictly $\le 64\text{ KiB}$ and $\le 40,000$ characters.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml --lib` passes with new global context tests.
- [ ] `node --test ui/*.test.cjs` passes.

---

### Phase 2: Lightweight Local Persistence (`rusqlite`)

**Objective**: Remember project history, past learnings, difficulties, and session summaries across app restarts.

#### Implementation Steps
1. **Add Dependency (`src-tauri/Cargo.toml`)**:
   ```toml
   rusqlite = { version = "0.31", features = ["bundled"] }
   ```
2. **Create Persistence Module (`src-tauri/src/persistence.rs`)**:
   - Database location: `app_data_dir()/radar_memory.db`.
   - Tables:
     ```sql
     CREATE TABLE IF NOT EXISTS project_memory (
       project_key TEXT PRIMARY KEY,
       summary TEXT NOT NULL,
       learnings TEXT NOT NULL,
       difficulties TEXT NOT NULL,
       updated_at INTEGER NOT NULL
     );

     CREATE TABLE IF NOT EXISTS session_records (
       session_id TEXT PRIMARY KEY,
       parent_session_id TEXT,
       agent TEXT NOT NULL,
       source TEXT NOT NULL,
       project TEXT,
       model TEXT,
       turn_count INTEGER NOT NULL,
       touched_files TEXT, -- JSON array of file paths and deltas
       status TEXT NOT NULL,
       started_at INTEGER NOT NULL,
       closed_at INTEGER
     );

     CREATE TABLE IF NOT EXISTS action_audit_log (
       id TEXT PRIMARY KEY,
       timestamp INTEGER NOT NULL,
       action_kind TEXT NOT NULL,
       target_session TEXT,
       payload TEXT NOT NULL,
       approved_by_user INTEGER NOT NULL,
       execution_status TEXT NOT NULL
     );
     ```
3. **Record Closures (`src-tauri/src/lib.rs`)**:
   - On `turn.end` or session exit, update `session_records` and aggregate touched files.
   - Provide a Tauri command `memory_get_project(project_key)` and `memory_clear()`.
4. **Feed Memory into Context**:
   - In `assistant.rs`, if `project_memory` exists for the requested project (or top projects in global scope), prepend a `## Known Project Memory & Difficulties` section.

#### Acceptance Criteria
- [ ] Restarting the application preserves historical session records and project summaries.
- [ ] Full prompt text and raw terminal dumps are NOT stored in SQLite (only metadata, paths, and structured summaries).
- [ ] Reset/Clear button in Settings wipes SQLite tables cleanly.

---

### Phase 3: Proactive Observation & Anomaly Detection

**Objective**: Detect anomalies, concurrent edit collisions, loops, and unattended blocks without burning LLM tokens.

#### Implementation Steps
1. **Rust Anomaly Engine (`src-tauri/src/monitor.rs`)**:
   - Evaluates the in-memory ring buffer on every ingested event:
     - **File Collision Risk**: Two different sessions request edits on the same file path within 5 minutes.
     - **Execution Loop**: $\ge 3$ consecutive failures of identical tool/command.
     - **Stalled Session**: Active tool call with no output or completion $> 10$ minutes.
     - **Unattended Block**: Permission request waiting $> 3$ minutes.
2. **Emit Real-time Alerts**:
   - Backend emits event `radar://alert` to Tauri webview.
3. **UI Attention Integration (`ui/app.js` & `ui/style.css`)**:
   - Display anomaly cards in `#hud` and the `.att-wrap` Attention panel.
   - Clicking an alert opens the Assistant with pre-filled context explaining the detected issue.

#### Acceptance Criteria
- [ ] Collision warning triggers when two agents touch the same file path.
- [ ] Loop warning triggers on 3 repeated command errors.
- [ ] Detection runs in $0$ LLM tokens (pure Rust logic).

---

### Phase 4: Supervised Actions ("Propose-Then-Approve")

**Objective**: Give Jarvis the full authority to apply changes, send messages, or stop terminals, always gated by a physical user confirmation button.

#### Implementation Steps
1. **Closed Action Schema (`src-tauri/src/assistant.rs`)**:
   - When the user asks Jarvis to perform an action (e.g., *"dile a Claude que pase los tests"* or *"detén la terminal colgada"*), Jarvis replies with a structured JSON action:
     ```json
     {
       "proposal": {
         "title": "Enviar comando a terminal de Claude Code",
         "targetSession": "s-1234",
         "action": "term_write",
         "payload": "npm test\n",
         "explanation": "Ejecutar la suite de tests para validar los cambios solicitados por el usuario."
       }
     }
     ```
2. **Rust Verification & Security Token (`src-tauri/src/assistant/actions.rs`)**:
   - Backend validates that `targetSession` exists, is currently alive, and is hosted by Radar.
   - Generates a single-use token with 60-second expiration: `HMAC(session_id + action + payload + timestamp)`.
3. **UI Confirmation Card (`ui/app.js`)**:
   - Renders a prominent confirmation banner inside the Assistant chat:
     - Explains what Jarvis is about to do.
     - Shows an exact diff / raw payload preview.
     - Displays two buttons: `[Ejecutar Cambio (Autorizar)]` y `[Rechazar]`.
4. **Guarded Execution (`src-tauri/src/terminal/host.rs`)**:
   - Clicking `Autorizar` calls Tauri command `action_execute(token, proposal)`.
   - Backend re-verifies session liveness and run ownership (`write_guarded`), executes the write, records the execution in `action_audit_log`, and invalidates the token.
   - Any modification or expiration of the token fails closed.

#### Acceptance Criteria
- [ ] No action can ever execute without an explicit UI click on `Autorizar`.
- [ ] The token expires after 60 seconds; replaying or re-clicking fails.
- [ ] All approved and rejected actions are permanently recorded in `action_audit_log`.

---

## Invariants & Preservation Checklist

Claude must strictly observe these pre-existing UI and codebase contracts during implementation:
- **Gentle Shell Identity**: Preserve `--gentle-rose` (`#d81b60` / `#ff2e88`), the blooming rose pixel-art sprite, and `GENTLE AI` branding in `ui/style.css` and `ui/app.js` (archivos de escritorio eliminados posteriormente).
- **Child Session Quitar / Restaurar**: Maintain visibility-only hiding for inactive child sessions. Active/waiting subagents must never be hidden.
- **Scroll & DOM Invariants**: Never force-scroll the reader's view on background events; keep `.sc-file` textContent as the clean file path for test compatibility.
- **ConPTY Terminal Boundaries**: Do not attempt to inject into external unhosted processes; writes only apply to Radar-hosted terminals through `write_guarded`.
