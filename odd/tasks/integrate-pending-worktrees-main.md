# Integrate 4 pending worktrees and planet branch into main via stacked PRs
Objective: Commit, verify, open stacked PRs to `main`, merge all 4 unintegrated worktrees plus `feat/tui-universe-planet-nikolsita` into `main`, and build the release `aether-tui.exe` binary on `main`.
Branch: `main` (`origin` `https://github.com/DiegoCortes07/aether.git`); delivery_strategy=`ask-on-risk`, chain_strategy=`stacked-to-main`; Runner: `cargo test --lib` (`src-tauri`) & `node --test scripts/aether-profile-extension.test.cjs`.

## Specs

- S1. "puedes revisar si tengo la ultima version de aether tui compilada? (para poder utilizarlo con el comando \"aether\" en la cli)" — Ensure `C:\Users\diego\Aether\src-tauri\target\release\aether-tui.exe` is compiled from the integrated `main` branch so the `aether` CLI wrapper runs the newest release binary.
- S2. "quiero que integremos los otros trabajos, pero quiero que me digas cuales de ellos no fueron integrados, y que hacen especificamente esos worktrees" / "si, integra los 4 trabajos, genera los pull request para main, deja todo en main." — Integrate all 4 unintegrated worktrees (`objetivo-en-aether-tui-muestra-las`, `objetivo-corrige-la-reconexion-de`, `objetivo-centrar-el-ciclo-de-desarrollo`, `objetivo-rewrite-all-repository-readmes`) plus `feat/tui-universe-planet-nikolsita` (`7e369ed`, open PR #62) into `main`.
- S3. "opcion 1" — Use `stacked-to-main` PR strategy (`chained-pr` with `size:exception` noted on cohesive slices exceeding 400 lines) and the local authenticated `git` / `gh` CLI session against `origin` (`https://github.com/DiegoCortes07/aether.git`), leaving everything merged in `main`.

## Tasks

- [x] T1. S2–S3. Route: inline (`Aether-worktrees/objetivo-corrige-la-reconexion-de`). Verified and committed two work units: mouse hit-test fix (`1518d88` / `d69084e`, 43 lines) and `vt100` terminal mirror checkpoint (`e58d3e2` / `a7a599d`, 736 lines).
- [x] T2. S2–S3. Route: inline (`Aether-worktrees/objetivo-centrar-el-ciclo-de-desarrollo` [`8297bef` / `88de252`, 135 lines] and `Aether-worktrees/objetivo-rewrite-all-repository-readmes` [`afb9c89` / `7b18d85`, 241 lines]). Verified and committed each work unit.
- [x] T3. S2–S3. Route: inline (`Aether-worktrees/objetivo-en-aether-tui-muestra-las` `e851241`, merged onto `main` at `3724cfb`). Resolved `src-tauri/src/tui/chat/panel/tests.rs` card height conflict (`40` → `60`) and verified `tui::chat::selector`, `tui::terminal_view::attached`, `tui::chat::panel`, `aether::protocol`, and `aether::tests::first_request_includes_idle_project_git_facts`.
- [x] T4. S2–S3. Route: inline. Published and merged the 6 stacked PRs into `main` on `origin`: PR #62 (`c84f5dc`), PR #63 (`6d2eacf`), PR #64 (`e384a6c`), PR #65 (`f711a64`), PR #66 (`a255b1f`), and PR #67 (`46bd93d`).
- [x] T5. S1–S3. Route: inline. Checked out `main` (`46bd93d`) in `C:\Users\diego\Aether` and compiled `cargo build --release --bin aether-tui`.

## Log

- L1 (2026-11-22, user, verbatim): "puedes revisar si tengo la ultima version de aether tui compilada? (para poder utilizarlo con el comando \"aether\" en la cli)"
- L2 (2026-11-22, user, verbatim): "quiero que integremos los otros trabajos, pero quiero que me digas cuales de ellos no fueron integrados, y que hacen especificamente esos worktrees"
- L3 (2026-11-22, user, verbatim): "si, integra los 4 trabajos, genera los pull request para main, deja todo en main."
- L4 (2026-11-22, user, verbatim): "opcion 1"
- L5 (2026-11-22, discovery & forecast). Forecast across the 5 branches ahead of `main` (`cf793a2`): ~3,887 changed lines total. Slice 1: `feat/tui-universe-planet-nikolsita` (`7e369ed`, 382 lines, open PR #62). Slice 2a: `fix/tui-launch-picker-outside-click` (`1518d88`, 43 lines, PR #63). Slice 2b: `feat/terminal-reattach-vt100-mirror` (`e58d3e2`, 736 lines, `size:exception`, PR #64). Slice 3: `feat/chat-selector-and-switchable-terminals` (`3724cfb`, ~2,350 lines, `size:exception`, PR #65). Slice 4: `fix/gentle-shell-profile-5min-window` (`88de252`, 135 lines, PR #66). Slice 5: `docs/rewrite-repository-readmes` (`7b18d85`, 241 lines, PR #67). Expected skill `branch-pr` was absent from `.atl/skill-registry.md`; used loaded `work-unit-commits` and `chained-pr`.
- L6 (2026-11-22, verification & delivery). Verified Node test suite `scripts/aether-profile-extension.test.cjs` (15/15 PASS), `tui::mouse::tests::with_the_launch_picker_open`, `tui::mouse::tests::the_provider_modal_and_the_model_step`, `tui::launch_model::tests`, `terminal::mirror::tests`, `terminal_host` reattach tests (`a_late_attach_after_a_resize_keeps_the_modes_of_the_program`, `a_late_attach_after_the_replay_buffer_wrapped_shows_the_screen_a_continuous_client_has`), `tui::chat::selector::tests`, `tui::terminal_view::attached::tests`, `tui::chat::panel::tests` (4 merged card height assertions), `aether::protocol`, `aether::tests::first_request_includes_idle_project_git_facts`, `aether::dispatch::tools_tests` (81/81 PASS), and `terminal::gentle_extension` (7/7 PASS). Merged PRs #62–#67 sequentially into `main` (`46bd93d`). Risk: none (all changes are the explicitly requested integrations, verified on `main`).
