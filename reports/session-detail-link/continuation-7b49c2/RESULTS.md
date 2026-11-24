# Session detail continuation evidence

## Scope and disposition

- S1 implementation retained unchanged: `docs/aether-tui.md`, `src-tauri/src/tui.rs`, `src-tauri/src/tui/detail.rs` (102 insertions, 4 deletions).
- S1 prior observed RED: hosted tests 5 passed / 1 failed because host-only detail had no model. Prior GREEN and this continuation: 6 passed.
- S2 unresolved; no unsafe correlation change, guessed flags, private session reads, or real AGY session launches.
- Source correction rounds in this continuation: 0 of 2. No commits, dependency changes, or parent tracking edits.

## Exact verification commands and results

Commands below were foreground executions. Candidate test commands redirected stdout/stderr to the corresponding `<label>.stdout.log` / `<label>.stderr.log` here and captured Cargo's exit in `<label>.exit` (shell wrapper itself printed summaries).

| Command | Label | Cargo exit | Observed totals |
| --- | --- | --- | --- |
| `cd src-tauri && cargo test --locked --offline tui::tests_hosted` | hosted | 0 | 6 passed |
| `cd src-tauri && cargo test --locked --offline console_link` | correlation | 0 | 8 passed |
| `cd src-tauri && cargo test --locked --offline agy` | agy | 0 | library 69 passed, 2 ignored; integration native_activity 1 passed |
| `cd src-tauri && cargo test --locked --offline terminal::protocol::tests::new_claude_sessions_are_seeded_and_other_cli_launches_are_unchanged` | launch | 0 | 1 passed |
| `cd src-tauri && cargo test --locked --offline terminal::protocol::tests::cli_argv_with_resume_uses_each_programs_own_flag_and_links_the_session` | resume | 0 | 1 passed |
| `cd src-tauri && cargo test --locked --offline` | candidate | 101 | 3727 passed, 50 failed, 14 ignored; integration executables not reached |
| `cd reports/session-detail-link/continuation-7b49c2/baseline/src-tauri && CARGO_TARGET_DIR='C:/Users/diego/Aether/src-tauri/target' cargo test --locked --offline` | baseline/baseline | 101 | 3725 passed, 51 failed, 14 ignored |
| same baseline command after copying candidate's local Cargo config | baseline/baseline-matched | 101 | 3725 passed, 51 failed, 14 ignored |
| `agy --help` | harness output | 0 | Read-only CLI capability evidence below |
| `git diff --check; git diff --stat; git status --short` | harness output | 0 | Source diff unchanged; LF/CRLF warning only |

Baseline extracted by `git archive HEAD | tar -x -C reports/session-detail-link/continuation-7b49c2/baseline`, HEAD `05a3e0e4248fdd32987a2fe0637b54b2e8f8719a`. Baseline has no Git worktree metadata and shares only compiled artifact cache with candidate. The first attempted copy of local `.cargo/config.toml` failed because archive had no `.cargo` directory; baseline still ran. Created that directory and copied the same config before the matched rerun. No tracked baseline source edits.

## Failure classification

`comparison.json` contains all exact failure names. All 50 candidate failures recur on both baseline runs; candidate-only set is empty.

| Baseline-reproduced category | Count | Observed symptom |
| --- | ---: | --- |
| Mission fixture setup | 22 | dispatch_mission setup assertion at direct/tests/mission.rs:13, before merge/discard behavior |
| Direct launch/project | 5 | unexpected confirmation or refused/missing project/worktree data |
| Dispatch autonomy | 1 | expected worktree creation result absent |
| Git observation | 15 | missing fixture branch, warm-up timeout, or Git lane/config gate never reached |
| Workspace guards | 2 | fixture root rejected as system path |
| TUI direct launch/project | 4 | unexpected confirmation or refused project lookup |
| TUI terminal launch | 1 | scripted launch navigation stalled |

Concrete environmental conflict: fixture roots in logs live under AppData/Local/Temp. `aether/workspace.rs:204-211` rejects canonical paths containing `\\appdata`; the workspace tests expect those same fixture roots to be acceptable. This directly explains the two workspace failures. Similar launch/project refusals and Git timeouts are consistent with guard rejection, but individual causal chains were not rerun under relocated TEMP; they are classified as baseline-reproduced, not all claimed to share a proven root cause. No unrelated guard was changed.

Baseline-only test: `tui::chat::panel::tests::a_bang_line_runs_in_its_folder_and_its_output_says_the_exit_code_and_the_folder_never_reaching_aether`. Its expected folder includes the entire long archive path, but rendered output truncates that path with an ellipsis; candidate's shorter original path passes. This is an isolation-path difference, not an S1 regression.

## S2 capability evidence and bounded alternative

- Installed `agy --help`: `--conversation  Resume a previous conversation by ID`; no documented fresh `--session-id` or conversation-ID seeding flag.
- Help also advertises `--log-file` (override CLI log file path), and print-mode JSON output. Neither help entry specifies a machine-readable authenticated conversation-start record for an interactive process.
- `terminal/protocol.rs:630-700` fresh AGY launch sends no conversation argument and publishes no linkedSessionId. Resume passes `--conversation <id>` and publishes the exact existing `agy:<id>`; focused resolver tests pass.
- `agy_session.rs:45-60` derives event identity from the conversation argument as `agy:<conversation>`. `agy_watcher.rs` follows brain/<conversation> transcript paths, with optional workspace from history; this does not identify the host process that created a fresh conversation.
- `console_link.rs` native candidate guards remain unchanged. Missing workspace alone must not be 'fixed' by dropping ownership constraints or by timestamp/same-folder matching.

Required next evidence: an official AGY contract permitting client-minted fresh conversation IDs, or a documented machine-readable launch/process-to-conversation record (for example a host-owned per-process log whose format and ownership can be verified with synthetic fixtures). Until that exists, no safe automatic AGY fresh-session binding is established. Do not pass a guessed UUID to a resume-only flag or silently hide the independent observed row.

Bounded proposal, not implemented: if AGY documents a process-owned conversation-start record, launch with a fresh host-owned log path, validate the exact record and lifecycle, and feed its conversation ID into the existing host link transaction. Likely existing allowed surfaces: terminal/protocol.rs, terminal/host/**, agy_watcher.rs, console_link.rs. Alternatively use the already supported exact resume path for a known conversation; it does not solve fresh-session duplication.

## Tool/setup issues and remaining limits

- Python executable unavailable (exit 49); comparison performed with Node instead.
- First Node comparison used wrong baseline log path (exit 1); corrected to baseline/baseline-matched.stdout.log and comparison succeeded.
- Scratch and raw logs retained under this exact task-owned directory; parent should not stage archive contents.
- These are worker verification observations, not independent verification. Full suite remains failing, though every candidate failure is now baseline-reproduced.
