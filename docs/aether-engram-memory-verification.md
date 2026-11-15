# AETHER Engram memory: implementation and verification ledger

Implementation is committed on `feat/aether-engram-memory`, based on user-approved `e5e1148`.
**Full suite and binary check pass.** The independent verifier's additional probes/differential remain unexecuted after snippet preparation failed, so the feature is not yet marked delivery-ready. No push or pull request was made.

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
| `eff2cb9` | External verification evidence and remaining blockers |
| `50274e0` | Deterministic watcher-test birth-time boundary and preservation regression |

The latest documentation-only evidence commit is reported separately in the conversation. Production behavior remains as in `bc09baad5093d78b1f08428a303f3997bd8d5019`. Tested candidate `50274e0ee864c356ffabc9bc6169efc63ee1e328` additionally stabilizes a watcher test fixture and adds boundary coverage; production watcher filtering and original assertions are unchanged.

## Final commands actually executed

All parent runs used the worktree's `src-tauri`, jobs3 and `RUST_TEST_THREADS=3`.

| Run / temp location | Command | Exit | Result |
| --- | --- | --- | --- |
| job-4 / worktree-local `.tmp/em-final` | `cargo test --lib` | `101` | 2575 passed, 5 failed, 10 ignored; 126.77s |
| job-4 / same source | `cargo check --bins` | `0` | Passed; compiler warnings emitted |
| job-5 / authorized external `run-N0phIsBz/temp/parent-suite` | `cargo test --lib` | `101` | 2579 passed, 1 failed, 10 ignored; 129.09s |
| job-6 / authorized external root directly | `cargo test --lib` | `101` | 2579 passed, 1 failed, 10 ignored; 122.71s |
| job-7 / authorized external root, corrected fixture | `cargo test --lib` | `0` | **2581 passed, 0 failed, 10 ignored; 127.62s** |
| job-7 / same candidate | `cargo check --bins` | `0` | **Passed**; compiler warnings remain |

Exact stdout, stderr and exits are retained in:

- `.tmp/em-final/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final/cargo-check-bins.{stdout,stderr,exit}.log`
- `.tmp/em-final-external/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final-short/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final-fixed/cargo-test-lib.{stdout,stderr,exit}.log`
- `.tmp/em-final-fixed/cargo-check-bins.{stdout,stderr,exit}.log`

### Resolved watcher fixture failure

`agy_watcher::tests::agy_watcher_sink_no_replay_discovery_partial_privacy_errors`

Before the authorized correction, `src-tauri/src/agy_watcher.rs:603` held **3 events**, but the test expected **8**. At that point this file had no feature diff against `e5e1148`; the earlier varying full-run outcomes alone did not establish the cause.

Discovery treats a newly found transcript as live only when its creation time is at least the watcher's start time. The authorized worker reproduced the exact 3-versus-8 failure by injecting creation=start−1 (9 passed/1 failed), then pinned the fixture's logical clock boundary explicitly. A new before/equal/after regression checks no replay, live appends exactly once, and privacy. All 11 watcher tests passed, followed by the full 2581-test passing run. Original assertions and production filtering were preserved; historical filesystem clock skew remains unproven. The single authorized correction pass was consumed.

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

### Latest independent attempt after watcher correction

Verifier `mwfsghtb-k-s6p2`, candidate `50274e0`, ran five suites in fresh authorized external scratch `run-nOdrJ6aK`: Engram 31 passed/1 ignored, memory 46 passed, chat 25 passed, panel 33 passed, watcher 11 passed. **146 passed, 1 ignored; every command exited 0.** These counts supersede rather than add to the earlier overlapping 135-test run.

Raw logs are `<external root>/run-nOdrJ6aK/logs/focused-*.{stdout,stderr,exit}`. The generic `helpers/prepare.cjs` had already passed syntax and preparation selfchecks, but the verifier's multi-snippet shell command ended inside a heredoc before invoking that helper. Bash exit 0 did not establish success: the final `.rs` file was visibly incomplete. The verifier stopped without injection, custom probes or differential. Failure evidence is `logs/independent-preparation-failure.txt`.

Complete independent drafts `snippets/chat-common.rs`, `aether-common.rs` and `chat-candidate-extra.rs` are preserved. The parent preserved the verifier's full save probe directly as `snippets/save-candidate-complete.rs`, without a shell heredoc, injection or execution. The truncated `save-candidate.rs` remains as failure evidence and must not be applied. Prepared files are not passing proof. A new execution requires explicit authorization; no automatic verifier retry occurred.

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
src-tauri/src/agy_watcher.rs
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

The external path grant remains valid. The watcher failure is resolved and both required final Cargo commands pass. Completion still needs explicit authorization to execute the prepared independent probes and baseline/candidate shared-behavior differential. No further application change or full-suite retry is needed for the current source; the missing comparison cannot be counted as passed.

Risk: item 2 (project boundaries, redaction, write authorization), item 3 (shared confirmation/sanitization preservation), item 4 (health concurrency). This evidence ledger is not a delivery authorization.
