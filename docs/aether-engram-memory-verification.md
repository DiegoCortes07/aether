# AETHER Engram memory: implementation and verification ledger

Implementation is committed on `feat/aether-engram-memory`, based on user-approved `e5e1148`.
**Not delivery-ready:** the latest full library suite has one failure in the Antigravity watcher test, and the independent verifier's additional probes/differential remain unexecuted after its helper preparation failed. No push or pull request was made.

## Worktree, authorization and commits

Implementation worktree: `C:/Users/diego/agent-radar-worktrees/aether-engram-memory`.
The principal checkout was not edited. All Cargo commands used `CARGO_BUILD_JOBS=3`.
The human explicitly authorized disposable verification copies and tests only under the external exception `C:/Users/diego/AppData/Local/Temp/aether-engram-verification/`.

| Commit | Work unit |
| --- | --- |
| `7a5d27e` | Full project-bound `memory_observation`, redaction and bounds |
| `bc399d9` | Safe project-key discovery and explicit directory mapping |
| `a713f1d` | Validated, redacted HTTP save transport with prompt capture disabled |
| `42658f4` | Typed, single-use chat confirmation bound to the exact request and client |
| `82dfa6b` | Complete TUI approval display and Markdown/Spanish transcript rejection |
| `bc09baa` | Lazy nonblocking health probe, cached status, idle redraw and provenance guidance |
| `91ff84a` | First complete verification ledger and scratch-authorization blocker |

The latest documentation-only evidence commit is reported separately in the conversation. Source code remains identical to `bc09baad5093d78b1f08428a303f3997bd8d5019`; no code or test assertion was changed during these final verification attempts.

## Final commands actually executed

All parent runs used the worktree's `src-tauri`, jobs3 and `RUST_TEST_THREADS=3`.

| Run / temp location | Command | Exit | Result |
| --- | --- | --- | --- |
| job-4 / worktree-local `.tmp/em-final` | `cargo test --lib` | `101` | 2575 passed, 5 failed, 10 ignored; 126.77s |
| job-4 / same source | `cargo check --bins` | `0` | Passed; compiler warnings emitted |
| job-5 / authorized external `run-N0phIsBz/temp/parent-suite` | `cargo test --lib` | `101` | 2579 passed, 1 failed, 10 ignored; 129.09s |
| job-6 / authorized external root directly | `cargo test --lib` | `101` | 2579 passed, 1 failed, 10 ignored; 122.71s |

Exact stdout, stderr and exits are retained in:

- `.tmp/em-final/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final/cargo-check-bins.{stdout,stderr,exit}.log`
- `.tmp/em-final-external/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final-short/cargo-test-lib.{stdout,stderr,exit}.log`

### Current failure

`agy_watcher::tests::agy_watcher_sink_no_replay_discovery_partial_privacy_errors`

At `src-tauri/src/agy_watcher.rs:603`, the sink held **3 events**, but the test expected **8**. This file has no diff against `e5e1148`. The test passed in earlier full runs, but that does not establish a cause or rule out an interaction.

Read-only exploration found that the expected additional five events come from a newly discovered transcript. Discovery classifies a new file as live only if its filesystem creation time is at least the watcher's start time; otherwise it seeds existing bytes without replaying them. Creation-time precision/availability is a hypothesis, not a reproduced cause. No watcher fix, test weakening or blind rerun was performed after this failure.

### Earlier failures, preserved rather than erased

The worktree-local temp configuration produced five failures: one expected its temp path to be inside AppData; four expected non-repository fixtures but inherited the worktree's Git root. They passed after moving temp outside the repository:

- `aether::workspace::tests::a_working_root_must_be_absolute_local_and_not_the_system_or_the_whole_home`
- `file_diff::tests::a_folder_that_is_not_a_repository_is_said_plainly`
- `verify::baseline_tests::git_failing_to_read_the_head_or_to_compare_is_an_error_not_an_empty_answer`
- `verify::baseline_tests::the_real_reader_says_so_outside_a_repository_and_leaves_the_tree_untouched`
- `verify::runtime_tests::enabling_a_missing_folder_a_file_or_a_folder_without_git_is_refused_and_leaves_no_trace`

The nested external temp path then made `assistant::lookups::tests::files_and_folders_inside_the_project_can_be_listed_and_read` fail: a bounded display label ended in `proj › src…` rather than `proj › src/lib.rs`. Using the already-authorized external root directly resolved that label failure without code/test edits. The latest run instead produced the watcher failure above.

## Independent verification

### Historical preparation stops

1. `mwfewgw7-d-0fh5`: in-place checks conflicted with the verifier's isolated-copy requirement. Zero tests/builds/probes. Static save/status findings were subsequently reproduced and corrected.
2. `mwfp61d7-g-ngsl`: small copies inside the worktree conflicted with the verifier's explicit outside-workspace scratch rule. Zero tests/builds/probes.

The human then explicitly granted the external scratch exception and a new bounded attempt. Fresh `mktemp` directory:

`C:/Users/diego/AppData/Local/Temp/aether-engram-verification/run-N0phIsBz`

Candidate `91ff84a` and baseline `e5e1148` contain about 17 MiB of source each. No `.git`, build tree, forbidden private-material path or symlink was copied. Nested manifests and available capacity were validated before launch.

### Executed independent checks

Verifier `mwfqcpux-h-hbsx` ran sequentially in its isolated candidate with Cargo offline, jobs3, routed temp/cache/target, and no real Engram connection:

| Command | Passed | Ignored | Exit | Log basename |
| --- | --- | --- | --- | --- |
| `cargo test --offline --lib engram::` | 31 | 1 | 0 | `candidate-engram` |
| `cargo test --offline --lib aether::tests::memory_tests` | 46 | 0 | 0 | `candidate-aether-tests-memory_tests` |
| `cargo test --offline --lib tui::chat::tests` | 25 | 0 | 0 | `candidate-tui-chat-tests` |
| `cargo test --offline --lib tui::chat::panel::tests` | 33 | 0 | 0 | `candidate-tui-chat-panel-tests` |

**135 passed, 1 ignored, no failures in these four commands.** Logs are `<external run>/logs/<basename>.{stdout,stderr,exit}`; the parent read and confirmed the actual stdout/exit files.

The verifier's subsequent single independent-probe preparation failed with an unterminated JavaScript template/here-document (`SyntaxError: Unexpected end of input`, exit1), before injecting or executing custom probes. No retry or correction followed.

- Additional independent probes executed: **0**.
- Baseline/candidate shared-consumer differential executed: **0**.
- This is a helper preparation failure, not a reproduced application defect and not another zero-test attempt.
- `probe-preparation.*` is explicitly labelled a transcription of the observed tool failure, not directly captured command output.

The verifier did not issue a completed verification verdict. Missing custom probes/differential cannot be silently counted as passed.

## Focused RED/GREEN evidence

`odd/tasks/aether-engram-memory.md` records expected REDs, intermediate failures and explicitly authorized correction budgets. Relevant final focused results include:

- SAVE: approval 2/2; transport 10/10; `memory_save` 8/8; pure chat 25/25.
- STATUS: status 7/7; idle completion/TTL 1/1; memory 46/46; adapter 31 passed/1 live ignored; pure chat 25/25; panel event preservation 1/1.
- Filter counts overlap and must not be summed as unique tests.
- Logs: `.tmp/em-t3/` and `.tmp/em-t4/`.
- No live Engram `--ignored` test ran and no test wrote to the real Engram database.

## Changed files

Relative to the dedicated worktree:

```text
docs/aether-tui.md
docs/aether-engram-memory-verification.md
odd/tasks/aether-engram-memory.md
src-tauri/src/aether.rs
src-tauri/src/aether/memory.rs
src-tauri/src/aether/memory/projects.rs
src-tauri/src/aether/memory/projects_tests.rs
src-tauri/src/aether/memory/save.rs
src-tauri/src/aether/memory/save_tests.rs
src-tauri/src/aether/memory/status.rs
src-tauri/src/aether/memory/status_tests.rs
src-tauri/src/aether/memory/tests.rs
src-tauri/src/engram.rs
src-tauri/src/engram/projects.rs
src-tauri/src/engram/projects_tests.rs
src-tauri/src/engram/save.rs
src-tauri/src/engram/save_tests.rs
src-tauri/src/engram/tests.rs
src-tauri/src/tui/chat.rs
src-tauri/src/tui/chat/memory_confirmation.rs
src-tauri/src/tui/chat/panel.rs
src-tauri/src/tui/chat/panel/tests.rs
src-tauri/src/tui/chat/tests.rs
src-tauri/src/tui/last.rs
```

## Next decision

The existing external path grant remains valid. Completion still needs a bounded continuation to resolve the watcher failure without weakening unrelated behavior and repair/run the verifier's missing independent probes/differential. No new application corrections or verifier retries were performed under the completed attempt.

Risk: item 2 (project boundaries, redaction, write authorization), item 3 (shared confirmation/sanitization preservation), item 4 (health concurrency). This evidence ledger is not a delivery authorization.
