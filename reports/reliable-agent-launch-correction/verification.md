# S1 footer-readiness correction

## Outcome

B1 corrected with deterministic RED/GREEN evidence. S1 remains only partially proven: the exact synthetic Pi default footer and guarded asynchronous delivery pass, but no live provider acceptance/execution proof was performed. Final integration delivery remains blocked by outstanding proof; this report does not classify the parent's 51 full-library failures as preexisting.

Read before edits: `reports/reliable-agent-verification/verification.md` and `odd/tasks/reliable-agent-launch-activity.md` through `## Log`. No injected skill paths. Preserved all initial dirty sources. No commits, full-suite rerun, baseline extraction workaround, independent-verifier retry, provider requests or model/catalog changes.

## Exact changes in this correction batch

- `src-tauri/src/aether.rs`: `first_prompt_ready` now receives the observed hosted program and cwd. Existing final-line readiness behavior remains. For Gentle Shell only, additionally accepts the adjacent terminal suffix `❯`, matching hosted cwd, usage/model line. Windows separators/case normalize for the cwd comparison. Usage must have a finite percentage in 0..100, a positive integer capacity ending in `k`, literal `(auto)` and one model field. Only the immediate final three lines qualify; no backwards glyph search and no arbitrary intervening log lines. Unknown/custom footer formats fail closed.
- `src-tauri/src/aether/direct/tests.rs`: mock host advertises Gentle Shell; three new tests cover the exact synthetic fixture, guarded async task+Enter once, malformed/intervening/bootstrap/wrong-directory/wrong-provider negatives, and permission/ownership/cancellation rejection with zero task writes/audit rows. Async fixture substitutes the runtime hosted cwd for `C:/work/project` and uses slash normalization. Exact independent fixture is also checked unchanged: `❯\r\nC:/work/project\r\n0.0%/200k (auto)` + 71 spaces + `fixture-model`.
- `docs/terminal-host.md`: documents this narrow provider-specific footer exception and its fail-closed limits.
- This directory: durable command logs and this handoff.

## Commands, observed exit codes and totals

All commands ran sequentially in the foreground. `set -o pipefail` preserves Cargo failure through `tee`.

1. `set -o pipefail; cargo test --manifest-path src-tauri/Cargo.toml --lib aether::direct::tests::launch_pi_editor_with_actual_default_footer_receives_task_once 2>&1 | tee reports/reliable-agent-launch-correction/red-footer.log`
   - Exit 101, 0 passed / 1 failed / 0 ignored. Intended RED: no successful task audit after the footer-bearing ready editor. No production fix present at this run.
2. `set -o pipefail; cargo test --manifest-path src-tauri/Cargo.toml --lib aether::direct::tests::launch_ 2>&1 | tee reports/reliable-agent-launch-correction/green-launch.log`
   - Exit 0, 7 passed / 0 failed / 0 ignored. Includes startup rejection, once-only Enter delivery, unknown-banner/permission rejection, cancellation, exact footer structure and guarded footer delivery. No post-implementation correction/retry needed.
3. `set -o pipefail; cargo test --manifest-path src-tauri/Cargo.toml --lib terminal:: 2>&1 | tee reports/reliable-agent-launch-correction/terminal-protections.log`
   - Exit 0, 76 passed / 0 failed / 0 ignored. Includes exact native-owner protections, profile/ACK matching, unsafe profile/input rejection and terminal protocol protections.
4. `set -o pipefail; cargo test --manifest-path src-tauri/Cargo.toml --test terminal_host 2>&1 | tee reports/reliable-agent-launch-correction/terminal-host.log`
   - Exit 0, 8 passed / 0 failed / 0 ignored. Local test-shell only, no real provider tasks. Build emitted an incremental-compilation finalization access-denied note; it did not fail compilation/tests. Existing compiler warnings are retained in the logs.
5. `set -o pipefail; git diff --check -- src-tauri/src/aether.rs src-tauri/src/aether/direct/tests.rs docs/terminal-host.md 2>&1 | tee reports/reliable-agent-launch-correction/diff-check.log; git status --short`
   - Exit 0, no whitespace diagnostics. Status retains pre-existing dirty provider/TUI/docs/task/report files; only the three task source/doc paths above were edited in this batch.

## S1 self-review and remaining proof

- Positive readiness: exact independent default-footer shape now recognized, including through launch, consent when required, existing target ownership, task audit and guarded text/Enter delivery. Success message still explicitly denies evidence of execution/completion.
- Negative readiness: startup-only banner still rejected. An earlier glyph separated from the footer by startup/log output, wrong provider, wrong cwd, unknown footer or NaN usage does not qualify.
- Native protections: existing question/permission wait occurs before readiness; ownership resolution, epoch cancellation, profile ACK/write_guarded checks, audit-before-write and ambiguous-write no-retry paths unchanged. Async footer-specific permission/ownership/cancellation checks produce no task writes/audit rows. Profile/owner terminal protection tests pass; no new write retry introduced.
- Remaining missing proof: live ConPTY/provider prompt acceptance and task execution; baseline/candidate public-output differential; independent-verifier follow-up. No claim that bytes mean execution. Unsupported footer variants may safely time out (e.g. customized layouts or extra footer fields).
- Parent-reported full-library result: `reports/reliable-agent-integration.log`, 3737 passed / 51 failed / 14 ignored. Not rerun in this correction batch and not asserted preexisting. Other S# implementations are unchanged by this batch; this is not whole-feature completion.

## Key Learnings

1. Pi's default footer follows its editor, so the final output line alone is not readiness.
2. A footer exception needs adjacent provider-specific structure and matching hosted identity context, not a historical glyph search.
3. Guarded terminal delivery and successful test-shell transport still do not prove provider acceptance or execution.
