# Jarvis Supervisor Plan for Agent Radar (Informed by Agent Deck Conductor)

## 1. Verdict

| Requirement | Feasibility | Status / Bottleneck | Recommended Phase |
| :--- | :--- | :--- | :--- |
| **R1: Global Awareness** ("what is every agent doing right now?") | **Feasible** | Low risk. Radar already aggregates events in-memory. Needs a global scope, unattributed session grouping, and hierarchical summarization to stay within the character budget. | **Phase 1** |
| **R2: Project Memory** (across restarts) | **Feasible with caveats** | Requires persistence beyond the 5,000 in-memory ring. Requires human decisions on schema, disk retention, and metadata-only vs. sensitive text at rest. | **Phase 3** |
| **R3: Proactive Observations** (alerts without asking) | **Feasible with caveats** | Rule-based / deterministic detection must be separated from LLM generation. Automated LLM background sweeps consume quota and risk hallucinations. Deterministic alerts are safe; LLM evaluations require strict debounce & token caps. | **Phase 2** (Deterministic) & **Phase 3b** (LLM-assisted) |
| **R4: Actions inside Terminals** (send message, stop, resume) | **Feasible with strict constraints** | "Propose-then-approve" only. Radar already hosts ConPTY terminals with guarded writes, but writes are raw PTY injections, not acknowledged commands. Model output must never execute directly. | **Phase 4** |
| **R5: Voice Input / Spoken Output** | **Unknown** | Needs separate feasibility study (WebView2 Speech API availability, audio permissions, local TTS/STT vs cloud API latency and security). Must never bypass human consent on actions. | **Deferred** (Post-Phase 4) |

**Recommended Order**: Observe (Phase 0 & 1) → Deterministic Alert (Phase 2) → Persistent Memory (Phase 3) → Supervised Action (Phase 4). Voice deferred.

---

## 2. Quick Path: Phase 1 Global Observer (8 Steps)

Deliverable: An on-demand, read-only global snapshot query in the Assistant UI with zero model mutation or background polling.

1. **Add `Scope::Global` to the Request Schema** (`src-tauri/src/assistant.rs`): Extend `Request` to accept an empty or `"global"` scope identifier distinct from `project` and `session`.
2. **Build Global Event Buckets**: Aggregate the latest status and active turn across all known sessions from `EventStore`, grouping sessions without a known project under a visible `"Project Unknown / Unattributed"` section.
3. **Format Fixed-Budget Overview**: Render an outline of all live agents (model, effort, state, active tool, recent prompt preview) capped at 12,000 characters before event excerpts.
4. **Enforce Two-Pass Truncation**: Compose the overview first; append recent global turn events up to `MAX_CONTEXT_CHARS` (40,000 characters). If budget is exceeded, drop older turn events while preserving the agent overview table.
5. **Preserve Reference Integrity**: Assign resolvable `e1..eN` reference tags to every retained turn event; strictly validate citations via `validate_answer`.
6. **Preview Without Provider Call**: Wire the frontend Assistant popover to display the full global prompt preview and sha256 context hash before invoking the model.
7. **Refuse Prompt When Over Limit**: Reject requests in Rust if the composed UTF-8 payload exceeds `Limits.input_bytes` (64 KiB default) before spawning the inference subprocess.
8. **UI Acceptance Verification**:
   - `ask({ scope: "global" })` displays all active sessions across Claude, Codex, OpenCode, AGY, and Gentle Shell.
   - Sessions lacking `cwd` appear under `"Project Unknown"`.
   - Modifying a session during preview triggers the `"stale context"` warning.
   - Provider invocation fails closed if the model returns tools or malformed JSON.

---

## 3. Evidence Table

| Claim | Status | Source & Citation |
| :--- | :--- | :--- |
| Radar stores events in an in-memory ring with capacity 5,000 | **VERIFIED** | [src-tauri/src/lib.rs:35](file:///C:/Users/diego/agent-radar/src-tauri/src/lib.rs#L35), `const RING_CAPACITY: usize = 5000;`, [src-tauri/src/store.rs](file:///C:/Users/diego/agent-radar/src-tauri/src/store.rs) |
| Assistant context is capped at 40,000 characters and 150 events | **VERIFIED** | [src-tauri/src/assistant.rs:21-22](file:///C:/Users/diego/agent-radar/src-tauri/src/assistant.rs#L21-L22), `MAX_EVENTS = 150; MAX_CONTEXT_CHARS = 40_000;` |
| `+N/-M` and modified labels are parsed from tool arguments, not filesystem diffs | **VERIFIED** | [src-tauri/src/agy_session.rs:323-355](file:///C:/Users/diego/agent-radar/src-tauri/src/agy_session.rs#L323-L355), [src-tauri/src/pi_session.rs:480-504](file:///C:/Users/diego/agent-radar/src-tauri/src/pi_session.rs#L480-L504), [src-tauri/src/adapters/claude.rs:135-161](file:///C:/Users/diego/agent-radar/src-tauri/src/adapters/claude.rs#L135-L161) |
| AGY planner tool calls are emitted as request messages without completion verification | **VERIFIED** | [src-tauri/src/agy_session.rs:268-285](file:///C:/Users/diego/agent-radar/src-tauri/src/agy_session.rs#L268-L285) |
| Native OpenCode watcher emits idle and user/assistant messages without tool/diff tracking | **VERIFIED** | [src-tauri/src/opencode_watcher.rs](file:///C:/Users/diego/agent-radar/src-tauri/src/opencode_watcher.rs) |
| Assistant inference runs an isolated `agy` subprocess with tools stripped | **VERIFIED** | [src-tauri/src/assistant_agy.rs:18-35](file:///C:/Users/diego/agent-radar/src-tauri/src/assistant_agy.rs#L18-L35), `tools: []`, `excludeDefaultComponents: true` |
| Terminal writes are guarded by alive state and runId/sessionId matching | **VERIFIED** | [src-tauri/src/terminal/host.rs:177-196](file:///C:/Users/diego/agent-radar/src-tauri/src/terminal/host.rs#L177-L196) |
| Conductor sets `permissions.ask` for mutating agent-deck commands when configured | **VERIFIED** | `internal/session/conductor.go:55-80` (`ConductorSettings.PermissionAsk`, commit `2e897f2a62f6dd570628d2021a0994a3a7db1f4f`) |
| Conductor watches all profile sessions including unparented ones via tmux discovery | **VERIFIED** | `cmd/agent-deck/conductor_cmd.go:120-165` (commit `2e897f2a62f6dd570628d2021a0994a3a7db1f4f`) |
| Conductor heartbeat timer guarantees exactly-once inbox delivery without loss | **UNVERIFIED / UNKNOWN** | Pinned repo does not prove atomic transactions or idempotency across crashes; secondary docs claim "no completion missed". |
| Conductor ANSI-stripping token bounding bounds output to strictly 25,000 tokens | **UNVERIFIED / UNKNOWN** | Claimed in docs; bounding logic in Go runtime not validated against all edge cases. Cheapest way to verify: unit test `session output` with 100k ANSI flood. |
| WebView2 Windows SpeechRecognition availability without cloud token | **UNKNOWN** | Cheapest way to verify: execute small script probing `window.webkitSpeechRecognition` inside Tauri webview context. |

---

## 4. Current Radar State and Constraints

1. **In-Memory Volatility**: The core backend ([src-tauri/src/store.rs](file:///C:/Users/diego/agent-radar/src-tauri/src/store.rs)) stores up to 5,000 `AgentEvent` records in RAM. Closing the desktop window or restarting the machine resets all event history. The UI retains only a shallow `askHistory` (up to 30 items per card) in `localStorage`.
2. **Provenance & Authorship Gap**:
   - `AgentEvent` has no provenance grade. Line deltas (`+N/-M`) reflect *requested tool arguments* (e.g., target content length in `edit_file` or `replace_file_content`), not disk diffs.
   - If an agent's edit command fails, errors, or is rejected by permissions, the event may still report the file path and line count under `touched_files_section`.
   - Multi-agent edits in a shared repository root cannot be cleanly attributed without git worktree isolation or VCS hook tracking.
3. **Provider Disparities**:
   - **Claude Code**: High coverage (tool start/end, call IDs, duration, cwd, reported effort, subagent actors).
   - **Pi / Gentle Shell**: Good coverage (toolCall/toolResult, durations, cwd, line counts from args).
   - **AGY**: Emits tool requests; planner does not report explicit tool end/status events.
   - **Codex**: Turn-level text and completion; no granular tool calls or delta tracking in passive watcher.
   - **OpenCode**: Idle status and message text only; no project directory or tool telemetry.
4. **Context Composition Bottleneck**:
   - [src-tauri/src/assistant.rs:591-615](file:///C:/Users/diego/agent-radar/src-tauri/src/assistant.rs#L591-L615) calculates context length in UTF-8 characters (`MAX_CONTEXT_CHARS = 40_000`), but providers enforce limits in bytes (`Limits.input_bytes = 64 KiB`) and tokens.
   - `touched_files_section` is appended *after* event lines are budgeted, which can cause subtle context truncation if file lists are long.
5. **ConPTY Terminal Execution Boundary**:
   - Terminal host ([src-tauri/src/terminal/host.rs](file:///C:/Users/diego/agent-radar/src-tauri/src/terminal/host.rs)) writes raw bytes to the PTY stream. Sending `\n` or `\r` initiates stdin input, but provides no signal whether the underlying shell or agent completed, errored, or paused for confirmation.
   - Radar only controls terminals it spawned or attached to. External terminals cannot be inspected or controlled.

---

## 5. Conductor Study (Agent Deck Lessons)

### What to Adopt (Concepts)
- **Separation of Supervisor Identity from Session State**: The supervisor must maintain an independent session configuration and prompt template, rather than hijacking or masquerading as an active worker session.
- **Hierarchical Supervision (Trunk & Branches)**: Maintain visibility over top-level sessions while indexing nested subagents by actor and call ID.
- **Durable Inbox Pattern**: Ingested notices and alerts should sit in a structured, observable queue that the user or supervisor drains explicitly with clear status stamps.
- **Append-Only Audit Trail**: Every automated finding or suggested action must be recorded in an immutable event log for transparency.

### What NOT to Copy
- **tmux Dependency**: Agent Deck relies heavily on tmux sockets. Radar has its own native ConPTY terminal host (`src-tauri/src/terminal/`) that works cross-platform on Windows without WSL or third-party multiplexers.
- **Policy-as-Security Antipattern**: Natural language instructions in `POLICY.md` (e.g., "if tests fail, run them again") are agent guidance, not enforcement gates. Radar must enforce permission gates in Rust code.
- **Unbounded Auto-Response Loops**: Autonomous conductor-to-child loops can burn API quotas, loop infinitely on compile errors, or create conflicting edits.
- **Shared Profile State**: Conductor notes warn of state collisions when multiple supervisors share a profile directory. Radar's state must remain scoped by instance or workspace ID.

### Licensing Note
Agent Deck is licensed under the MIT License (Copyright (c) 2026 Ashesh Goplani). The plan recommends architectural concepts only. If any template or code snippet is ever adapted, the standard MIT copyright notice must be preserved.

---

## 6. Phased Implementation Plan

```
Phase 0 (Contract) ──► Phase 1 (Observer) ──► Phase 2 (Alerts) ──► Phase 3 (Memory) ──► Phase 4 (Actions)
```

### Phase 0: Evidence & Provenance Contract
- **Goal**: Differentiate raw observation from verified disk facts; prevent misleading supervisor claims.
- **Files Touched**: `src-tauri/src/model.rs`, `src-tauri/src/assistant.rs`, `src-tauri/src/agy_session.rs`, `src-tauri/src/pi_session.rs`.
- **Changes**:
  - Add `Provenance` enum to `AgentEvent`: `ArgumentReported`, `ObservedOutput`, `VerifiedDisk`.
  - Label all tool-derived line counts as `ArgumentReported`.
  - Update `touched_files_section` to display `[MODIFIED? (arg-reported)]` rather than asserting confirmed writes.
- **Dependencies**: None.
- **Quota Impact**: Zero.
- **Acceptance Tests**:
  - Unit test verifying failed tool events do not produce positive modification claims.
  - Rust test verifying byte-size checking before inference dispatch.

### Phase 1: Global Observer (On-Demand, Read-Only)
- **Goal**: Answer "what is every agent doing right now?" across all active CLIs with strict budget caps.
- **Files Touched**: `src-tauri/src/assistant.rs`, `src-tauri/src/lib.rs`, `ui/app.js`, `ui/style.css`.
- **Changes**:
  - Add `Scope::Global` to `Request`.
  - Synthesize a global system summary: table of all running sessions, models, elapsed work time, and current tool.
  - Group sessions lacking project attribution under `"Project Unknown"`.
  - Ensure prompt composition strictly respects `MAX_CONTEXT_CHARS` and `Limits.input_bytes`.
  - Preview displays the complete composed text and hash; stale hashing invalidates prior preview if new events arrive.
- **Dependencies**: None.
- **Quota Impact**: On-demand user queries only.
- **Acceptance Tests**:
  - Querying global assistant returns status of Claude, Codex, AGY, and Gentle Shell simultaneously.
  - Preview hashes update when background agents emit new turns.
  - Context over budget returns descriptive truncation notice without breaking citations.

### Phase 2: Deterministic Snapshot Alerts (No Background LLM Calls)
- **Goal**: Proactively flag anomalies, stalled runs, loops, and file collisions using deterministic algorithms.
- **Files Touched**: `src-tauri/src/store.rs`, `src-tauri/src/lib.rs`, `ui/app.js`, `ui/style.css`.
- **Changes**:
  - Implement pattern detection over in-memory ring:
    - **Collision Warning**: Two concurrent sessions requesting edits on the same file path within 5 minutes.
    - **Loop Detection**: Agent executing the same command with identical failing status $\ge 3$ times.
    - **Stall Detection**: Active tool execution exceeding 10 minutes without output or turn end.
    - **Unattended Permission**: Permission request waiting $> 3$ minutes.
  - Surface alerts in UI top-bar and `.att-wrap` (Attention panel).
- **Dependencies**: None.
- **Quota Impact**: Zero (runs 100% in local Rust backend).
- **Acceptance Tests**:
  - Simulated overlapping edits trigger deterministic collision alert.
  - 3 repeated bash errors trigger loop notice.

### Phase 3: Project Memory Across Restarts
- **Goal**: Persist rolling summaries, learnings, and difficulties across application reboots.
- **Files Touched**: `src-tauri/src/store.rs`, `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs`, new `src-tauri/src/persistence.rs`.
- **Changes**:
  - Embed lightweight local SQLite store (`rusqlite`) or append-only JSONL files under `app_data_dir()`.
  - Save session metadata, turn summaries, and resolved topics on session close / turn end.
  - Strict privacy toggle: Exclude full text and terminal scrollback by default; persist only metadata and structured summaries.
  - Provide UI under Settings to inspect, export, or clear memory database.
- **Dependencies**: Requires user approval for `rusqlite` crate.
- **Quota Impact**: Negligible (writes structured data locally; summary generation only on turn close).
- **Acceptance Tests**:
  - Restarting Radar preserves historical session timeline and project summary.
  - "Clear Memory" button wipes database and resets state cleanly.

### Phase 4: Supervised Actions (Propose-Then-Approve)
- **Goal**: Enable Jarvis to suggest terminal inputs or session stops with explicit user confirmation.
- **Files Touched**: `src-tauri/src/assistant.rs`, `src-tauri/src/terminal/host.rs`, `ui/app.js`.
- **Changes**:
  - Define closed action schema: `DraftMessage(targetSession, text)`, `StopTerminal(terminalId)`, `ResumeSession(sessionId)`.
  - The supervisor LLM emits proposed action in structured JSON.
  - Rust backend validates target ownership, generates a short-lived cryptographically signed token (expiring in 60s), and renders a modal card with exact diff/payload.
  - User click triggers guarded execution (`term_write` with `expected_owner`).
  - Raw unverified execution is strictly prohibited.
- **Dependencies**: None.
- **Quota Impact**: On-demand.
- **Acceptance Tests**:
  - Suggested action cannot execute without UI button click.
  - Token expires after 60s; re-clicking returns error.
  - Target session death before click aborts write.

---

## 7. Risk Register

| Risk | Likelihood | Impact | Mitigation Strategy |
| :--- | :---: | :---: | :--- |
| **Prompt Injection from Monitored Repositories** | High | High | Monitored file text and agent messages are untrusted. Assistant runs in toolless sandbox. Actions require explicit cryptographic token + user click. |
| **False File Modification Claims** | High | Med | Explicit provenance labels in Phase 0. Clearly distinguish requested arguments from confirmed filesystem changes. |
| **Context Window Saturation** | Med | High | Fixed character and byte budgets. Two-pass generation: global summary first, detailed event tail second. Strict byte-check before dispatch. |
| **PTY Injection Desynchronization** | Med | Med | Guarded terminal writes verify `run_id` and alive state. Disallow model from triggering unconfirmed auto-retries. |
| **Runaway Quota Consumption from Proactive Loops** | Med | High | Phase 2 uses 100% deterministic Rust code for alerts. LLM reasoning is only triggered on explicit user request or debounced critical events with daily spend cap. |
| **Data Leakage in Persistent Storage** | Low | High | Metadata-only persistence by default. Sensitive terminal logs and raw prompt transcripts are never written to disk without explicit opt-in. |

---

## 8. Experiments Not Run (Cheapest Verification Paths)

1. **WebView2 Speech Recognition Availability**:
   - *Question*: Does Tauri 2 on Windows support `window.webkitSpeechRecognition` without external API keys?
   - *Cheapest Safe Test*: Open developer console in debug build and evaluate `typeof window.webkitSpeechRecognition !== 'undefined'`.
2. **OpenCode Real Provider Execution**:
   - *Question*: Does the OpenCode fallback provider return valid JSON without crashing on Windows?
   - *Cheapest Safe Test*: Configure dummy environment variable `AGENT_RADAR_ASSISTANT_PROVIDER=opencode` with a local test model and execute one synthetic `ask` query.
3. **Multi-Agent Collision Detection Precision**:
   - *Question*: How frequently do concurrent agents legitimately touch common files (e.g. `Cargo.lock` or `package.json`)?
   - *Cheapest Safe Test*: Write a test script feeding synthetic concurrent events into the Phase 2 collision detector to establish false-positive rates on lockfiles.

---

## 9. Decisions for the Human

1. **Persistence & Disk Scope**:
   - *Question*: Should Radar persist project context to disk across restarts?
   - *Recommendation*: **Approve metadata-only persistence**. Persist agent IDs, model, timestamps, turn hashes, and file lists. Do NOT persist full text messages or terminal scrollback to protect secrets.
2. **Background Inference & Quota**:
   - *Question*: Should Jarvis automatically invoke an LLM in the background when an anomaly occurs?
   - *Recommendation*: **Reject automated background LLM calls initially**. Use deterministic Rust alerts (Phase 2). Only permit background LLM analysis after human explicitly enables an opt-in toggle with a strict daily query budget (e.g., max 10 calls/day).
3. **New Dependencies (SQLite)**:
   - *Question*: Are we permitted to add `rusqlite` to `src-tauri/Cargo.toml` for Phase 3?
   - *Recommendation*: **Approve `rusqlite` with bundled SQLite**. It provides ACID storage, easy migration, and vacuum capabilities without external daemons.
4. **Attribution for Project-Less Agents**:
   - *Question*: How should events from AGY and OpenCode (which lack project paths) be presented?
   - *Recommendation*: Show them under a distinct, prominent `"Project Unknown / Shared"` section in global scope. Do not guess or infer project associations.
5. **Terminal Action Permissions**:
   - *Question*: Should Jarvis be allowed to write to terminal sessions?
   - *Recommendation*: **Approve strictly with Propose-Then-Approve model**. Jarvis outputs a proposal; the user sees the exact text and must click a physical button. No autonomous or voice-activated execution.

---

## 10. Preservation Checklist

Any changes implemented under this plan must preserve existing UI and runtime contracts:
- [x] **Gentle Shell Identity**: Preserve the vibrant rose palette (`--gentle-rose`), blooming rose pixel-art sprite, and `GENTLE AI` branding; do not overwrite with generic agent badges.
- [x] **Child Session Quitar / Restaurar**: Maintain visibility-only hiding for inactive child sessions. Active or waiting subagents must never be hidden.
- [x] **No-Force-Scroll UX**: User scroll position must never be hijacked by background turn updates.
- [x] **Usage Meters**: Maintain segmented CLI meters and reset countdowns for Codex, Claude, and AGY Argon quota.
- [x] **Ask / Say Panel & Card Isolation**: Keep card-level REPL panels strictly scoped to their respective session IDs.
- [x] **Terminal ConPTY Ownership**: Preserve ConPTY ownership verification (`expected_owner`, `run_id`) in `write_guarded`.
- [x] **Consent Gates**: Retain preview context review, sha256 stale-context invalidation, and explicit checkbox consent before any prompt leaves the machine.
