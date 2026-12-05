# Línea base de mantenimiento (WU-00)

Medida el 2026-12-05 sobre el commit `db6d0c6` (rama `aether/ejecutar-el-brief-de-mantenimiento-de-eac123`, sin cambios de código respecto a ese commit). Sirve de punto de comparación para las unidades del brief de mantenimiento. Las salidas en bruto quedan en `.tmp/` (ignorado por git) y no se versionan.

**Entorno:** Windows 11 Pro, 16 GB de RAM, 12 hilos. rustc y cargo 1.99.1, cargo-nextest 0.9.152, Node 24.12.0. `CARGO_TARGET_DIR` compartido entre checkouts (`C:\Users\diego\Aether.aether-target`), linker `rust-lld.exe` (`src-tauri/.cargo/config.toml`). Mientras se medía, la máquina tenía otras sesiones abiertas, así que las duraciones son orientativas, no un benchmark.

## Comandos

Se ejecutan desde la raíz del checkout, en bash (Git Bash). En PowerShell son los mismos comandos con `\` en las rutas. Las pruebas necesitan `TEMP`, `TMP` y `TMPDIR` fuera de AppData y fuera de cualquier repositorio. `scripts/verify.mjs` ya los apunta a `..\.aether-test-temp\<checkout>`; en los demás comandos hay que fijar las tres variables con la ruta literal.

```bash
# Antes de cada compilación: el target compartido guarda la ruta de otro checkout en build.rs
touch src-tauri/build.rs

# Compilación con warnings (dos veces, para comprobar que sale lo mismo)
cargo check --manifest-path src-tauri/Cargo.toml --message-format short > .tmp/check.txt 2>&1

# Suite completa del crate principal; el script se detiene en el primer paso que falla
node scripts/verify.mjs full > .tmp/test.txt 2>&1

# Los dos pasos que verify full no llega a ejecutar si cargo test falla
cargo test --manifest-path crates/aether-worktrees/Cargo.toml
npm test

# Tiempos por test (dos ejecuciones), desde src-tauri para usar su linker
cargo install cargo-nextest --locked
cd src-tauri
cargo nextest list --color never > ../.tmp/nextest-list.txt
cargo nextest run --no-fail-fast --color never > ../.tmp/nextest-run1.txt 2>&1
cargo nextest run --no-fail-fast --color never > ../.tmp/nextest-run2.txt 2>&1
```

Los recuentos estáticos se hacen sobre los archivos rastreados (`git ls-files`):

```bash
git ls-files '*.rs' | xargs wc -l                                          # líneas por archivo
git ls-files '*.rs' | xargs grep -nE '#\[ignore'                           # #[ignore]
git ls-files '*.rs' | xargs grep -cE '^\s*#\[(tokio::)?test'               # tests por archivo
git ls-files '*.rs' | xargs grep -l '#\[cfg(test)\]'                       # archivos con cfg(test)
git ls-files '*.rs' | xargs grep -rlE 'struct (Fake|Counting|Held|PausedNative)\w*'   # dobles de test
```

## Métricas

| Métrica | Valor medido | Valor del brief | Nota |
|---|---:|---:|---|
| Archivos `.rs` rastreados | 595 | 645 | 567 en `src-tauri/` |
| Líneas `.rs` | 235.577 | ~232.600 | 12,65 MB |
| Líneas por archivo P50 / P95 / máx. | 241 / 1.131 / 7.635 | — | 39 archivos superan las 1.000 líneas |
| Warnings de `cargo check` | 24 | 24 | uno no estaba en la lista del brief (`engram.rs:24`) |
| Duración de `cargo check` | 51 s y 47 s | ~47 s | incremental, con dependencias en caché |
| Funciones `#[test]` en el código | 5.892 | 5.893 | |
| Tests que ve nextest (crate principal) | 5.510 ejecutados + 28 omitidos | — | 19 binarios |
| Tests que ve `cargo test --lib` | 5.401 pasan, 3 fallan, 26 ignorados | — | |
| Tests por archivo P50 / P95 / máx. | 10 / 51 / 335 | — | 336 archivos con tests |
| Archivos con `#[cfg(test)]` | 222 | 222 | |
| Archivos `*_tests.rs` | 78 | 79 | |
| Archivos en `src-tauri/tests/` | 84 | 15 | incluye fixtures y subcarpetas |
| Atributos `#[ignore]` | 32 | 34 | el recuento de 34 incluía dos comentarios; 3 sin motivo |
| Structs `Fake*`/`Counting*`/`Held*`/`PausedNative*` | 50 en 39 archivos | ~20 módulos | |
| Archivos que usan `tiny_http` | 6 | 3 | también `collector.rs`, `deepseek_balance.rs` y `assistant_deepseek/sse_tests.rs` |
| `[dev-dependencies]` | ninguna | ninguna | `tiny_http` es dependencia de producción |
| Archivo `LICENSE` | no existe | no existe | `package.json` dice ISC; los `Cargo.toml` no declaran licencia |
| Documentos `.md` rastreados en `docs/` | 30 (9.599 líneas) | 70 (~13.000) | el checkout principal tiene 75 entradas en `docs/`, la mayoría sin rastrear |
| Commits / ramas | 1.313 / 228 | 1.312 / 226 | |

### Tiempos de la suite

| Ejecución | Pared | Resultado |
|---|---:|---|
| `node scripts/verify.mjs full` (cargo test, crate principal) | 618 s (466 s de tests) | 5.401 pasan, 3 fallan |
| `cargo test` del crate `aether-worktrees` | 254 s con compilación | 123 pasan, 1 ignorado |
| `npm test` | 6 s | 126 pasan, 3 omitidos |
| `cargo nextest run`, ejecución 1 | 689 s | 5.499 pasan, 11 fallan, 7 lentos, 1 con fuga |
| `cargo nextest run`, ejecución 2 | 610 s | 5.506 pasan, 4 fallan, 11 lentos, 1 con fuga |

Suma del tiempo de todos los tests en nextest: 7.112 s en la ejecución 1 y 6.397 s en la 2. Tests de al menos 1 s: 1.055 y 990. De al menos 5 s: 283 y 262. De al menos 30 s: 26 y 29. Los 50 más lentos suman unos 2.000 s, cerca del 30 % del total.

El gate de PR en Linux no se midió: haría falta consultar las ejecuciones de GitHub Actions, y esta unidad solo trabaja en local.

### Fallos en la base

Ningún archivo cambió, así que todos estos fallos ya estaban en `db6d0c6`.

| Test | verify full | nextest 1 | nextest 2 | Lectura |
|---|---|---|---|---|
| `assistant::lookups::tests::files_and_folders_inside_the_project_can_be_listed_and_read` | falla | falla | falla | Ambiental: la ruta de la carpeta temporal de este worktree es tan larga que la etiqueta se corta con «…» (`tests.rs:65`). |
| `aether::tests::ordinary_project_names_that_look_like_words_for_secrets_still_get_a_card` | falla | falla | pasa | Intermitente bajo carga; ya había fallado así en otras ramas. |
| `aether::tests::the_secret_deny_list_holds_for_every_component_of_a_seen_project_or_a_saved_root` | falla | falla | pasa | Intermitente, misma familia de la tarjeta de proyecto. |
| `aether::tests::a_project_only_seen_in_sessions_gets_a_card_but_scan_is_refused_with_a_fixed_note` | pasa | falla | pasa | Intermitente bajo carga. |
| 5 tests de `aether::tests::e2e_memory_tests::*` | pasan | fallan | pasan | Intermitentes; solo en la ejecución 1. |
| `tui::terminal_view::tests::existing_id_streams_input_detaches_reopens_snapshot_and_observes_exit_without_spawn_or_kill` | pasa | falla | falla | Solo bajo nextest (un proceso por test). |
| `tui::tests::board_tests::the_loop_asks_with_the_held_token_so_a_quiet_mirror_clones_nothing` | pasa | falla | falla | Solo bajo nextest. |
| `tui::tests::keys_typed_without_a_pause_do_not_postpone_the_output_of_the_attached_terminal` | pasa | pasa | falla | Intermitente por tiempos. |

Fuera del fallo de la ruta larga, ninguno falla en las tres ejecuciones. Los dos que fallan solo bajo nextest sugieren estado compartido de proceso que `cargo test` sí comparte y nextest no. Conviene investigarlos antes de adoptar nextest en el gate (WU-16).

## Top 20 archivos más grandes

| # | Archivo | Líneas |
|---|---|---:|
| 1 | `src-tauri/src/aether/tests.rs` | 7635 |
| 2 | `src-tauri/src/tui/tests.rs` | 7129 |
| 3 | `src-tauri/src/aether.rs` | 5535 |
| 4 | `src-tauri/src/tui.rs` | 4211 |
| 5 | `src-tauri/src/tui/chat/panel/tests.rs` | 3445 |
| 6 | `src-tauri/src/aether/dispatch/tools_tests.rs` | 3434 |
| 7 | `src-tauri/src/tui/keys/tests.rs` | 3182 |
| 8 | `src-tauri/src/tui/chat/panel.rs` | 2293 |
| 9 | `src-tauri/src/tui/keys.rs` | 2118 |
| 10 | `src-tauri/src/aether/worktree_tools.rs` | 1961 |
| 11 | `src-tauri/src/terminal/protocol.rs` | 1959 |
| 12 | `src-tauri/src/tui/chat.rs` | 1919 |
| 13 | `src-tauri/src/aether/deferred_integrate/tests.rs` | 1674 |
| 14 | `src-tauri/src/aether/edit/integration_tests.rs` | 1657 |
| 15 | `src-tauri/src/assistant.rs` | 1652 |
| 16 | `src-tauri/src/tui/provider/tests.rs` | 1617 |
| 17 | `src-tauri/src/assistant/engine.rs` | 1480 |
| 18 | `src-tauri/src/tui/provider.rs` | 1477 |
| 19 | `src-tauri/src/persistence.rs` | 1378 |
| 20 | `src-tauri/src/tui/detail.rs` | 1357 |

## Top 50 tests más lentos (nextest, dos ejecuciones)

El nombre es el del test dentro de su binario; los que no llevan módulo son tests de integración de `src-tauri/tests/`.

| # | Test | Media (s) | Run 1 (s) | Run 2 (s) |
|---|---|---:|---:|---:|
| 1 | `a_feed_scoped_store_pages_exactly_like_the_default_store` | 115.8 | 128.3 | 103.3 |
| 2 | `assistant::lookups::tests::u2_a_line_longer_than_32_kib_paginates_to_eof_without_repeating_or_dropping_text` | 113.2 | 132.1 | 94.2 |
| 3 | `aether::direct::tests::mission::resolve_accepts_an_explicitly_declared_side` | 79.2 | 71.0 | 87.4 |
| 4 | `aether::direct::tests::mission::resolve_correction_allows_a_markdown_setext_underline` | 77.9 | 70.5 | 85.3 |
| 5 | `aether::direct::tests::mission::resolve_conflicting_missions_and_merge_verified_resolution` | 76.1 | 70.5 | 81.7 |
| 6 | `native_transcript::incremental_tests::growing_past_the_text_cap_is_limited_like_a_fresh_read` | 66.7 | 78.2 | 55.2 |
| 7 | `aether::direct::tests::mission::resolve_correction_rejects_an_unchanged_duplicate_in_place_of_a_lost_addition` | 62.0 | 55.7 | 68.2 |
| 8 | `aether::direct::tests::mission::resolve_correction_rejects_a_drop_with_no_explanation` | 61.4 | 55.4 | 67.5 |
| 9 | `aether::direct::tests::mission::resolve_correction_rejects_markers_moved_to_another_file` | 61.3 | 55.4 | 67.1 |
| 10 | `aether::direct::tests::mission::resolve_rejects_a_silent_loss_of_one_side` | 59.7 | 53.6 | 65.8 |
| 11 | `aether::direct::tests::mission::resolve_rejects_even_custom_width_conflict_markers` | 56.9 | 53.0 | 60.8 |
| 12 | `aether::direct::tests::mission::resolve_rejects_the_wrong_commit_parents_even_when_all_lines_are_present` | 54.9 | 49.0 | 60.8 |
| 13 | `tui::chat::tests::the_rows_kept_between_frames_are_bounded_without_a_walk_over_the_whole_log` | 54.4 | 61.4 | 47.3 |
| 14 | `aether::direct::tests::mission::resolve_correction_failed_stop_keeps_the_live_terminal_and_repo_reserved_for_retry` | 53.7 | 48.6 | 58.9 |
| 15 | `aether::direct::tests::mission::lab_small_dispatch_reports_an_approved_stop_as_the_users_action_but_not_a_failed_kill` | 47.2 | 40.2 | 54.1 |
| 16 | `aether::direct::tests::mission::merge_refuses_a_source_with_tracked_changes_on_another_branch_or_mid_operation_but_not_for_untracked_files` | 45.5 | 41.1 | 50.0 |
| 17 | `aether::direct::tests::mission::a_merge_whose_branch_or_source_moved_after_the_question_merges_nothing_and_says_so` | 43.1 | 40.6 | 45.7 |
| 18 | `aether::direct::tests::mission::resolve_waits_at_trust_without_writing_and_does_not_cap_missions` | 38.8 | 35.8 | 41.8 |
| 19 | `aether::direct::tests::mission::merge_integrates_exactly_the_commit_the_card_showed_even_when_the_branch_moves_during_the_merge` | 37.9 | 34.8 | 40.9 |
| 20 | `aether::direct::tests::mission::a_spoken_yes_never_merges_or_discards_and_says_so_in_its_own_words` | 34.3 | 30.4 | 38.1 |
| 21 | `claude_session_over_16_mib_of_images_streams_and_builds_timeline` | 33.1 | 35.1 | 31.2 |
| 22 | `aether::dispatch::tools_tests::many_missions_run_at_once_without_a_count_cap` | 30.8 | 25.0 | 36.5 |
| 23 | `aether::direct::tests::mission::merge_says_what_it_will_do_then_merges_no_ff_only_after_the_yes_audited_and_without_the_model` | 30.7 | 30.0 | 31.4 |
| 24 | `aether::direct::tests::mission::resolve_running_status_keeps_chat_free_has_one_card_and_stops_without_touching_either_branch` | 30.3 | 28.2 | 32.4 |
| 25 | `aether::git_tools::publish::tests::credentials_and_sensitive_paths_never_leave_but_ordinary_code_does` | 30.2 | 36.8 | 23.5 |
| 26 | `aether::dispatch::tools_tests::what_the_user_chooses_for_a_gentle_shell_mission_is_what_the_card_says_and_what_launches` | 29.8 | 34.3 | 25.2 |
| 27 | `aether::direct::tests::mission::resolve_correction_hides_a_linked_session_even_without_a_project` | 29.3 | 25.4 | 33.2 |
| 28 | `aether::direct::tests::mission::resolve_internal_agent_is_not_counted_or_targetable` | 28.6 | 25.1 | 32.1 |
| 29 | `a_late_attach_after_the_replay_buffer_wrapped_shows_the_screen_a_continuous_client_has` | 28.1 | 32.1 | 24.0 |
| 30 | `aether::direct::tests::mission::discard_with_nothing_to_lose_takes_a_plain_yes_and_deletes_only_that_missions_worktree_and_branch` | 27.6 | 24.4 | 30.8 |
| 31 | `aether::edit::integration_tests::post_commit_or_manual_user_edit_is_protected_as_dirty_tree_and_never_resurrected_in_ledger` | 27.4 | 33.0 | 21.8 |
| 32 | `aether::direct::tests::mission::discard_cancels_a_waiting_deferred_integration_immediately_while_another_mission_still_runs` | 27.3 | 25.8 | 28.8 |
| 33 | `aether::direct::tests::mission::merge_refuses_an_unknown_mission_a_branch_with_nothing_new_and_uncommitted_work` | 27.3 | 23.6 | 31.0 |
| 34 | `aether::dispatch::tools_tests::missions_whose_task_was_held_back_do_not_hold_a_slot_once_their_terminal_ends` | 26.9 | 21.9 | 31.9 |
| 35 | `aether::direct::tests::mission::discard_waits_for_every_terminal_working_inside_the_worktree_but_not_for_a_folder_next_to_it` | 26.8 | 24.4 | 29.1 |
| 36 | `aether::direct::tests::mission::merge_and_mission_status_ignore_untracked_files_under_a_regenerable_folder_of_the_project` | 26.7 | 24.2 | 29.3 |
| 37 | `a_late_attach_after_a_resize_keeps_the_modes_of_the_program` | 26.5 | 30.0 | 23.0 |
| 38 | `aether::deferred_integrate::tests::e2e_s4_3_preauthorized_confirms_integrates_into_base_and_never_pushes` | 26.4 | 27.3 | 25.6 |
| 39 | `aether::worktree_tools::tests::approving_with_rebuild_runs_build_steps_and_conflict_skips_rebuild` | 26.4 | 29.1 | 23.7 |
| 40 | `aether::direct::tests::mission::a_conflicting_merge_is_aborted_and_leaves_the_repository_exactly_as_it_was` | 26.4 | 25.3 | 27.4 |
| 41 | `aether::direct::tests::authorized_local_instruction_does_not_approve_danger_or_a_permission_prompt` | 25.7 | 25.9 | 25.5 |
| 42 | `aether::direct::tests::mission::a_discard_is_checked_again_after_the_yes_and_never_deletes_what_is_not_the_missions_own` | 25.7 | 24.3 | 27.0 |
| 43 | `tui::tests::up_down_j_k_the_wheel_and_a_click_move_the_effort_cursor_and_nothing_is_saved` | 24.8 | 25.6 | 24.0 |
| 44 | `aether::direct::tests::mission::discard_sees_the_agent_a_restart_started_in_the_missions_worktree` | 24.4 | 22.4 | 26.4 |
| 45 | `aether::direct::tests::mission::a_mission_merged_while_its_agent_ran_is_announced_as_integrated_when_it_ends` | 23.8 | 22.4 | 25.3 |
| 46 | `agent_feed::tests::agent_feed_real_reader_pages_are_line_aligned` | 23.7 | 26.5 | 21.0 |
| 47 | `aether::direct::tests::mission::a_merge_into_a_branch_other_than_main_keeps_gits_own_message` | 23.7 | 22.6 | 24.8 |
| 48 | `aether::git_tools::publish::tests::a_branch_whose_remote_copy_has_other_commits_is_left_out_never_forced` | 23.4 | 29.3 | 17.4 |
| 49 | `aether::direct::tests::authorized_local_instruction_preserves_model_workspace_and_secret_boundaries` | 22.8 | 23.1 | 22.6 |
| 50 | `aether::direct::tests::mission::discard_names_the_gitignored_files_it_deletes_and_one_that_cannot_be_regenerated_needs_the_exact_phrase` | 22.3 | 19.2 | 25.4 |

## Warnings de `cargo check`

| # | Ubicación | Warning |
|---|---|---|
| 1 | `src-tauri/src/engram.rs:24` | unused import: `ProjectIdentity` |
| 2 | `src-tauri/src/aether/pipeline/coordinator.rs:156` | unused variable: `epoch` |
| 3 | `src-tauri/src/native_transcript.rs:456` | type `PrefixHash` is more private than the item `native_transcript::Resumed::hash` |
| 4 | `src-tauri/src/native_transcript.rs:458` | type `PrefixHash` is more private than the item `Stopped::hash` |
| 5 | `src-tauri/src/aether.rs:513` | field `launch_note` is never read |
| 6 | `src-tauri/src/aether.rs:1537` | method `with_checkpoints` is never used |
| 7 | `src-tauri/src/aether/dispatch/models.rs:260` | function `advise` is never used |
| 8 | `src-tauri/src/aether/prefetch.rs:191` | function `terminal_seed` is never used |
| 9 | `src-tauri/src/aether/console_queue.rs:67` | method `try_iter` is never used |
| 10 | `src-tauri/src/aether/launch_selection.rs:487` | method `text` is never used |
| 11 | `src-tauri/src/aether/project_state/adapter.rs:197` | variant `None` is never constructed |
| 12 | `src-tauri/src/assistant/lookups/local.rs:301` | method `len` is never used |
| 13 | `src-tauri/src/assistant/engine.rs:336` | method `set_reviewer` is never used |
| 14 | `src-tauri/src/assistant/api.rs:17` | associated items `from_key_target` and `configure` are never used |
| 15 | `src-tauri/src/tui/chat.rs:381` | associated function `from_history` is never used |
| 16 | `src-tauri/src/tui/chat.rs:1594` | function `total_rows` is never used |
| 17 | `src-tauri/src/tui/chat/panel.rs:112` | field `direct_api` is never read |
| 18 | `src-tauri/src/tui/chat/panel.rs:269` | method `current_turns` is never used |
| 19 | `src-tauri/src/tui/chat/panel.rs:582` | methods `observe_host`, `has_direct_api_model`, `submit`, and `note_done` are never used |
| 20 | `src-tauri/src/tui/chat/panel/conversation.rs:207` | method `show_current` is never used |
| 21 | `src-tauri/src/tui/commands.rs:198` | associated functions `for_line_with` and `for_line_with_hints` are never used |
| 22 | `src-tauri/src/tui/hud.rs:281` | function `status_bar` is never used |
| 23 | `src-tauri/src/tui/keys.rs:1502` | method `take_secret` is never used |
| 24 | `src-tauri/src/tui/quota.rs:181` | method `text` is never used |

## Riesgos observados

- **Carpeta target compartida.** Todos los checkouts compilan en `C:\Users\diego\Aether.aether-target`. Si otro checkout compila ahí, el build script de este puede quedar con su ruta y fallar en los tests de build id. Hay que hacer `touch src-tauri/build.rs` antes de cada medición.
- **Carga de la máquina.** Con 16 GB y otras sesiones abiertas, dos ejecuciones idénticas de nextest variaron 79 s (689 frente a 610) y dieron 11 y 4 fallos. Para comparar antes y después (WU-03) hacen falta varias ejecuciones con la máquina en reposo, o comparar la suma de tiempos por test en vez del tiempo de pared.
- **Diferencias entre nextest y `cargo test`.** Dos tests de `tui` fallan siempre bajo nextest y pasan con `cargo test`. Si nextest entra en el gate (WU-16) sin investigarlos, el gate quedará en rojo.
- **El brief está desfasado en algunos recuentos.** Archivos, documentos, `tiny_http` y dobles de test no coinciden con lo que dice. Lo más relevante para fases posteriores: `tiny_http` es una dependencia de producción legítima porque `collector.rs` sirve HTTP con ella, así que no se puede mover a `dev-dependencies`. Además, los tests de `deepseek_balance.rs` tienen un cuarto servidor `tiny_http` falso que el testkit de WU-05 también puede absorber. Los dobles de test están en 39 archivos, no en ~20.
- **`#[ignore]` sin motivo.** Tres no dicen por qué: `src-tauri/src/agy_usage.rs:179`, `src-tauri/src/assistant_agy/tests.rs:367` y `src-tauri/src/assistant_deepseek/live_tests.rs:112`. Ninguno de los 32 cita una issue.
- **Tests lentos concentrados.** Los cinco tests más lentos superan los 75 s de media cada uno, y siete de los diez primeros son de `aether::direct::tests::mission` (resolución de conflictos entre misiones). Son candidatos naturales al tier e2e o a revisión (WU-11/12).
- **Fugas.** nextest marca como «leaky» (deja un proceso hijo vivo al terminar) un test en cada ejecución: `aether::tests::e2e_memory_tests::unavailable_memory_is_not_reported_as_no_memories_and_sources_reset_next_turn` y `aether::dispatch::tools_tests::terminal_agents_reports_every_agent_and_the_tail_of_the_one_asked_for`.
- **CodeGraph.** Este worktree no tiene `.codegraph/` y el brief prohíbe `codegraph init`, así que la exploración se hace con `rg`.

## Reproducibilidad

La segunda ejecución de `cargo check` dio los mismos 24 warnings, línea por línea. Los recuentos estáticos son deterministas sobre `db6d0c6`. El número de tests de nextest coincide en las dos ejecuciones (5.510 ejecutados y 28 omitidos). La duración total varía alrededor de un 12 % por la carga de la máquina (689 s frente a 610 s de pared; 7.112 s frente a 6.397 s sumando los tests), y los tests individuales lentos hasta un 25 %; 46 de los 50 más lentos coinciden entre las dos ejecuciones, y los 50 de la primera están entre los 100 más lentos de la segunda.
