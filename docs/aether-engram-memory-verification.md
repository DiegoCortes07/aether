# AETHER Engram memory: implementation and verification ledger

Implementation is committed on `feat/aether-engram-memory`, based on the user-approved `e5e1148`.
**Not delivery-ready:** the full library suite has five failures under the worktree-local temporary-directory configuration, and independent execution remains blocked by a scratch-location authorization conflict. No push or pull request was made.

## Worktree and commits

Only implementation worktree: `C:/Users/diego/agent-radar-worktrees/aether-engram-memory`.
The principal checkout was not edited. Every Cargo run used `CARGO_BUILD_JOBS=3`.

| Commit | Work unit |
| --- | --- |
| `7a5d27e` | Full project-bound `memory_observation`, redaction and bounds |
| `bc399d9` | Safe project-key discovery and explicit directory mapping |
| `a713f1d` | Validated, redacted HTTP save transport with prompt capture disabled |
| `42658f4` | Typed, single-use chat confirmation bound to the exact request and client |
| `82dfa6b` | Complete TUI approval display and Markdown/Spanish transcript rejection |
| `bc09baa` | Lazy nonblocking health probe, cached status, idle redraw and provenance guidance |

The final documentation-only ledger commit is reported separately in the conversation; it does not change the tested source candidate `bc09baad5093d78b1f08428a303f3997bd8d5019`.

## Final commands actually executed

Working directory: the worktree's `src-tauri`. `CARGO_BUILD_JOBS=3`, `RUST_TEST_THREADS=3`, and `TEMP`/`TMP`/`TMPDIR` pointed to the worktree's `.tmp/em-final`.

| Command | Exit | Result |
| --- | --- | --- |
| `cargo test --lib` | `101` | 2575 passed, 5 failed, 10 ignored; 126.77 seconds of test execution |
| `cargo check --bins` | `0` | Passed; compiler warnings were emitted |

Exact stdout, stderr and exit codes are preserved locally in:

- `.tmp/em-final/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final/cargo-check-bins.{stdout,stderr,exit}.log`

### Current library failures

| Test | Observed failure |
| --- | --- |
| `aether::workspace::tests::a_working_root_must_be_absolute_local_and_not_the_system_or_the_whole_home` | Assertion: `the temp folder is inside AppData` |
| `file_diff::tests::a_folder_that_is_not_a_repository_is_said_plainly` | Actual `ignored`, expected `notRepo` |
| `verify::baseline_tests::git_failing_to_read_the_head_or_to_compare_is_an_error_not_an_empty_answer` | Assertion: `not a repository` |
| `verify::baseline_tests::the_real_reader_says_so_outside_a_repository_and_leaves_the_tree_untouched` | The fixture inherited the worktree's Git HEAD and tracked documentation change |
| `verify::runtime_tests::enabling_a_missing_folder_a_file_or_a_folder_without_git_is_refused_and_leaves_no_trace` | Expected rejection, but the fixture inherited the parent repository and produced `Ok(VerifyConfig)` |

These observations point to the temporary-directory configuration: fixtures expected to be outside a repository were created below a Git worktree, and a Windows-specific fixture expects AppData. No baseline full-suite run established whether any other cause contributes. No tests were weakened, ignored, or retried after this final failure.

## Focused RED/GREEN evidence

The feature tracker records the initial expected RED results, intermediate compile/fixture failures, corrective budgets and actual passing commands. Relevant final focused results include:

- SAVE correction: approval 2/2; transport 10/10; `memory_save` 8/8; pure chat 25/25.
- STATUS correction: status 7/7; idle completion/TTL 1/1; memory 46/46; adapter 31 passed/1 live ignored; pure chat 25/25; panel event preservation 1/1.
- Counts overlap across filters and must not be summed as unique tests.
- Logs: `.tmp/em-t3/` and `.tmp/em-t4/` (stdout, stderr and exit files).
- No live Engram `--ignored` test was run, and no test wrote to the real Engram database.

## Independent verification: missing proof

Two independent verifier launches stopped during preparation, with **zero tests, zero builds and zero probes**:

1. `mwfewgw7-d-0fh5`: the brief requested in-place checks, conflicting with the verifier's required isolated copies. Static inspection identified candidate issues; those save/status issues were subsequently reproduced and corrected.
2. `mwfp61d7-g-ngsl`: after explicit human authorization for a new attempt, small candidate/baseline copies were prepared inside the worktree. The verifier disclosed an explicit requirement that scratch be **outside** the workspace, which conflicts with the user's worktree-only restriction. No probes ran.

These are preparation failures, not unavailable verification capability or independent passing verdicts. No automatic additional attempt was made. The baseline/candidate shared-behavior differential also remains unrun.

The prepared `.tmp/em-v/` source archives/copies are preserved; no large build tree was copied. A future attempt requires an explicit external scratch grant, for example only `C:/Users/diego/AppData/Local/Temp/aether-engram-verification/`, and explicit authorization for a new bounded verifier attempt and the failed full-suite rerun. This exception must not permit access to the principal checkout, private credentials or the real Engram database.

## Changed files

Paths below are relative to the dedicated worktree:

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

Risk: item 2 (project boundaries, redaction, write authorization), item 3 (shared confirmation/sanitization preservation), item 4 (health-probe concurrency). Independent executable proof remains required; this ledger does not authorize delivery.
