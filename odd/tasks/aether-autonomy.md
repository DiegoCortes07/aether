# AETHER bounded autonomy

Objective: Implement AETHER bounded autonomy per `docs/aether-autonomy-prompt.md` (v2): micro edits in-place (T1: 1 tracked file, <= 20 changed lines) gated in Rust, delegating everything else (T3) with a handoff.
Branch: `aether/autonomia-acotada` (created from `main` `a601aae`). Delivery: small commits on the branch; never push, merge, or publish; never stage untracked checkout files (`docs/aether-autonomy-prompt.md`, `odd/tasks/integrate-pending-worktrees-main.md`, `reports/*`).
Test runner: `cargo test --manifest-path src-tauri/Cargo.toml` (strictly one cargo build at a time on 16 GB RAM).

## Specs

- **S0 — Phase 0: Gate, switch, `/edits`, `/status`, and byte-identical prompt (in scope now).**
  - New module `src-tauri/src/aether/edit/`:
    - `mod.rs`: `Tier` (`ReadOnly`, `InPlace`, `Delegate`), `Verdict` (`Allow(Tier)`, `Escalate(Tier, Reason)`, `Refuse(Reason)`), `Reason` (`budget`, `category`, `live_agent`, `verification_failed`, `user_asked`, `switch_off`, `plan_mode`, `project_not_allowed`, `not_git`, `no_conversation`, `path`, `secret`, `binary`, `dirty_tree`, `no_match`, `ambiguous_match`, `no_change`, `changed_since_proposal`, `diff_too_large`), `ImpactLedger` (`files: BTreeMap<PathBuf, usize>`, `failed_checks: u8`), `GateContext` (`project: PathBuf`, `ceiling: Tier`, `ceiling_reason: Option<Reason>`, `live_agents: Vec<String>`, `user_dirty: BTreeSet<PathBuf>`), `Proposal` (`path: PathBuf`, `kind: ProposalKind` (`Edit`, `Create`, `Delete`, `Rename`), `changed_lines: usize`), pure `check(ctx, ledger, proposal) -> Verdict`, monotonic tier-floor check (never downgrade tier), and live-agent detection helper over `&[SessionInfo]` using decision L2-1A.
    - `paths.rs`: write path guards for §3.1 (`Refuse`: out-of-project, `..`, external absolute, UNC, Windows device names `CON`/`NUL`/`PRN`/`AUX`/`COM1..9`/`LPT1..9`, ADS `:`, 8.3 names `~<digit>`, trailing `.` or space, symlinks/junctions escaping project, case-insensitive on Windows, secret dirs `.git`/`.ssh`/`.aws`/`.gnupg`/`.kube`/`.docker`/`.azure`/`.gcloud`/`.gemini`/`.claude`/`.config`/`.terraform`/`.password-store`/`appdata`/`.codex`/`.gentle-shell`, `lookups::secretish`, binary/non-UTF-8 check) and §3.2 (`Escalate(Delegate, category)`: dependencies/lockfiles, CI/infra/`*.yml`/`*.yaml`, migrations/schema, build/config scripts, agent instructions, `.gitattributes`/`.gitmodules`, `vendor/`/`node_modules/`/`target/`/`dist/`/`build/`, generated header `@generated`/`DO NOT EDIT` in first 5 lines). Reuses `assistant::lookups::{resolve, secretish, secret_dir, denied_anywhere, too_broad}`.
    - `tests.rs`: pure gate + path + live-agent tests covering every tier, 20/21 lines, 1/2 files, every §3.1/§3.2 category, every `Reason`, ceiling (`switch_off`, `plan_mode`, `not_git`, `project_not_allowed`, `no_conversation`), no tier downgrade, and `live_agent` semantics per L2-1A.
  - `AutonomySettings.edits: bool` (default `false`) in `src-tauri/src/persistence.rs`, turned off by `effective()` when `enabled == false`, stored in `jarvis_settings` JSON (no `ALTER TABLE`), frozen once per turn in `Aether::say_scoped_with_origin`.
  - `/edits on|off` typed TUI command in `COMMANDS` and `tui/chat/panel.rs`: per decision L2-2A, `/edits on` sets `edits = true` and `enabled = true` without modifying `investigate`, `proactive`, or `auto_*`; `/edits off` sets `edits = false` without modifying `enabled`; audited via `Memory::set_settings` (`autonomy_settings`); invalid/missing args return usage.
  - `/status` in `tui/chat/panel.rs`: unchanged when `effective().edits == false`; when active, adds autonomy line with tier, project, live agents in project, and reason.
  - Prompt byte-identical regression test in `src-tauri/src/aether/tests.rs` verifying `stable_prompt_prefix()` and `build_prompt(...)` are byte-for-byte identical to `main` when `edits == false`.
  - Docs: create `docs/aether-autonomy.md` (Phase 0 contract in Spanish) and update `docs/aether-tui-commands.md` (`/edits`, `/status`).
- **S1 — Phase 1 (deferred; DO NOT START in this session):** `edit_file`, `Op::Edit`, diff card, checkpoint, cumulative ledger, `/undo`, `RULES` block, `aether_edit` / `aether_autonomy_decision` audit, Rust `"sin verificar"` line.
- **S2 — Phase 2 (deferred; DO NOT START in this session):** `run_command` allowlist scope (`cargo check`, `cargo clippy`, no `--fix`), `Op::Run`, `verify::exec::execute`, `verification_failed`, cross-target stub.
- **S3 — Phase 3 (deferred; DO NOT START in this session):** T3 delegation card, external handoff file (`%LOCALAPPDATA%\agent-radar\aether\handoffs\<mission-id>.md`), `aether_turn_tools`, digest, checkpoint revert-or-keep option.
- **S4 — Phase 4 (deferred; DO NOT START in this session):** TUI `Entry::Tool` rich blocks, Ctrl+O, `/tools`, inline diff, `run_command` block, `EDITA` pill, `/diff` without args, expanded `/status` & `/context`.

## §9 Step 1 Verification & Open Checks

All §1 code references confirmed against `main` (`a601aae`):
- `aether.rs`: `RULES` (315), tool catalog (358-408), `READ_ONLY_TOOLS` (412, 28 items), `stable_prompt_prefix` (494), `think` (969, loop 983), `run_tool_recorded` (1333), `Op` (158, 10 variants), `Pending` (222), `ask_op` (1793-1794), `run_op` (1878-1895), `QUESTION_MS` (65), `run_pending` (915), `ConfirmPart` (133-145), `op_summary`/`op_details`/`op_parts` (587-619), `plan` (278, filter 1064, `run_direct` 749), `turn` (283), `conversation_key` (699), per-turn freeze (825, 837), autonomy reload (1520, 1818).
- `protocol.rs`, `context.rs`, `assistant/lookups.rs` + `lookups/local.rs`, `aether/workspace.rs` (90), `verify/{allowlist,exec,runtime}.rs`, `aether/dispatch/tools.rs`, `aether/mediation.rs`, `aether/project_card.rs` (395), `aether/snapshot.rs` (14), `terminal/protocol.rs` (189-206), `tui/{chat,commands,hud,keys}.rs`, `persistence.rs` (293, 317, 554-573), `assistant/policy.rs`, `aether/git_tools.rs` (253), `aether/read_progress.rs`, `Cargo.toml`.

Five open checks from §9 step 1:
1. **Turn continuation after "yes" (§4.3) — DOES NOT CONTINUE (affects Phases 1–2):** `aether.rs:880-913` (`answer_pending` -> `run_pending` -> `run_op` -> `speak_turn(..., true, ...)` -> returns `Some(reply)`). Does not re-enter `think()`. Must design explicit continuation/chaining before Phase 1/2 (`edit_file` -> `run_command`).
2. **`SessionInfo.agents` (§3.2) — CONTRADICTION WITH BRIEF (resolved for Phase 0 by L2-1A):** `terminal/host.rs:193-197` and `terminal/console.rs:28-41` keep up to 24 finished `AgentRun`s in `shell` sessions (`ended_ms: Some(_)`) and clear `agents` to `Vec::new()` for native agent terminals once `linked_session_id.is_some()`. Resolved per L2-1A by reusing `assistant/actions.rs:189-203, 276` semantics.
3. **`AutonomySettings` persistence (§4.7) — JSON IN `jarvis_settings`, NO `ALTER TABLE` (resolved for Phase 0 by L2-2A):** `persistence.rs:554-573` stores JSON under key `'autonomy'` with `#[serde(rename_all = "camelCase", default)]`. Because `effective()` requires `enabled == true` and TUI has no `/autonomy` command, resolved per L2-2A: `/edits on` sets `edits = true` and `enabled = true` without altering other switches; `/edits off` sets `edits = false` only.
4. **Desktop without conversation (§4.4) — CONFIRMED:** `aether.rs:699-701` `conversation_key()` returns `None` unless `bind_conversation` was called (TUI only). Desktop falls to T0 (`no_conversation`).
5. **`verify::exec::execute` with project `target_dir` (§4.5) — SUPPORTED (affects Phase 2):** `verify/exec.rs:56, 212-215, 456` injects `CARGO_TARGET_DIR` and validates only `real_location_problem`; `forbidden` only filters `PATH` (`verify/exec.rs:190-200`).

## Tasks

| ID | Specs | Route | Status | Commit |
|----|-------|-------|--------|--------|
| T0a | S0 (pure `aether::edit` module: gate, path guards, live-agent helper, unit tests) | delegated (`gentle-ai-worker`, context backstop > 150k) | done (RED 0/11 -> GREEN 11/11) | f7986e6 |
| T0b | S0 (`AutonomySettings.edits`, turn freeze, prompt byte-identical test, `/edits on\|off`, `/status`, docs) | delegated (`gentle-ai-worker`, context backstop > 150k) | done (all Phase 0 tests green; see L3) | 308ce53 |
| T1 | S1 (Phase 1: `edit_file`, `Op::Edit`, checkpoint, ledger, `/undo`, `RULES`, audit) | pending (future session) | pending | - |
| T2 | S2 (Phase 2: `run_command` and verification) | pending (future session) | pending | - |
| T3 | S3 (Phase 3: T3 escalation and handoff) | pending (future session) | pending | - |
| T4 | S4 (Phase 4: TUI UX) | pending (future session) | pending | - |

Route evidence: Context backstop (> 150k parent tokens) fired after Step 1 exploration and user decision resolution; T0a and T0b run sequentially (one `cargo` build at a time on 16 GB RAM), each with narrow repository-relative `## Allowed edit surfaces`.

## Log

- **L1 (2026-11-22, user request, verbatim):** "Implementa la autonomía acotada de AETHER en el repo C:\Users\diego\Aether. El encargo completo está en C:\Users\diego\Aether\docs\aether-autonomy-prompt.md (v2). Léelo entero antes de hacer nada: es la especificación y manda sobre cualquier suposición tuya. No lo modifiques. En esta sesión haz solo lo que pide su §9: 1. Lee los documentos y módulos de §1 y escribe un mapa breve de dónde encaja cada pieza. Confirma las referencias de §1 y las cinco comprobaciones abiertas de §9, paso 1. 2. Crea la rama aether/autonomia-acotada y el tracker odd/tasks/aether-autonomy.md con las fases y esas comprobaciones. 3. Implementa la Fase 0 completa (§5) con TDD y déjala en verde con: cargo test --manifest-path src-tauri/Cargo.toml 4. Para y entrégame el resumen con el formato de §10. No empieces la Fase 1."
- **L2 (2026-11-22, user decisions on Phase 0 blockers):**
  - **L2-1A (`live_agent`):** Reuse `assistant::actions::targets` (`actions.rs:189-203, 276`) semantics: `s.alive == false` -> not live; `s.program == PROGRAM_SHELL` -> live if any `r` in `s.agents` has `r.running()` (`ended_ms.is_none()`) and canonical `r.cwd` is inside `project`; `s.program != PROGRAM_SHELL && s.program != PROGRAM_TEST_SHELL` -> live if canonical `s.cwd` is inside `project` even when `s.agents` is empty after feed linking.
  - **L2-2A (`/edits on` vs `enabled`):** `/edits on` saves `edits = true` and `enabled = true` without modifying `investigate`, `proactive`, or `auto_*`; `/edits off` saves `edits = false` without modifying `enabled`. `effective()` still zeroes all fields when `enabled == false` so `stop_all()` continues cutting `edits`.
- **L3 (2026-11-22, Phase 0 verification evidence):**
  - T0a (`f7986e6`): TDD RED 0/11 -> GREEN 11/11 in `aether::edit::tests::*`.
  - T0b (`308ce53`): `persistence::tests::edits_switch_defaults_off_round_trips_and_is_audited` (1/1 ok), `aether::tests::prompt_is_byte_identical_when_edits_is_off_and_contains_no_autonomy_contract` (1/1 ok), `aether::tests::edits_switch_audits_respects_stop_all_and_freezes_per_turn` (1/1 ok), `aether::tests::autonomy_status_line_is_none_when_off_and_reports_tier_project_agents_and_reason_when_on` (1/1 ok), `tui::chat::panel::tests::edits_command_toggles_and_validates_usage_and_status_shows_autonomy_only_when_active` (1/1 ok), `tui::commands::tests::*` (18/18 ok), `cargo test --manifest-path src-tauri/Cargo.toml --bins` (ok).
  - Full suite `cargo test --manifest-path src-tauri/Cargo.toml`: observed 4117 passed / 15 ignored with pre-existing environmental/main failures unrelated to Phase 0: (a) 3 pre-existing `tui::mouse::tests` failures on `main` (`"guarda la clave"` vs `/key` about text, `"gpt-oss-120b-medium"` vs updated `agy` models); (b) in Git Bash on Windows, default `TEMP=/tmp` maps under `AppData\Local\Temp` which fails 50 `root_is_acceptable` tests unless `TEMP` is redirected outside both `AppData` and any git repository (verified all 50 pass when `TEMP` is outside `AppData`).
  - Pending independent `gentle-ai-verify` for `Risk: item 2` (write-path security guards & autonomy gate).
