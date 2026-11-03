# Jarvis autonomy (levels 1-3)
Objective: Jarvis investigates on its own (read-only), reacts to monitor alerts on its own, and runs a closed set of safe actions without a click; anything dangerous is blocked or needs maximum permission.
Branch: fix/console-scroll-enter (shared with unrelated uncommitted work, so no commits are made here). Delivery: ask-on-risk. Test runners: `cargo test --manifest-path src-tauri/Cargo.toml` and `node --test ui/*.test.cjs`.

## Specs
- S1. Level 1, investigate alone (read-only): Jarvis may request lookups (read a file, search text, list a folder, read a terminal tail, read project memory, read the audit log) and gets the results in a second round, without the user building the context. Closed set, bounded rounds and sizes, secrets files never read, everything redacted, every lookup shown to the user. Opt-in switch.
- S2. Level 2, proactive: when the monitor opens an alert, Jarvis analyses it alone and leaves a note for the user. Opt-in switch, rate limited, no token burn when off.
- S3. Level 3, acts without a click, ONLY for: "Mensajes simples a agentes", "Iniciar agentes", and "Jarvis debe tener el poder de MATAR terminales, da igual si está o no colgadas." Each kind has its own switch (default off) under a master switch. Simple messages: short, one line, no URL, no shell characters, no dangerous words. Auto actions are rate limited, audited as automatic, and announced to the user.
- S4. Dangerous things: "Bloqueo total para credenciales; permiso máximo para el resto". Anything that would upload or expose credentials is refused even if the user clicks. Destructive, network, git-remote and administrator commands need maximum permission: a warning plus a typed confirmation phrase, never automatic.
- S5. The audit log records every automatic action and every settings change; it is never wiped by the memory reset. Existing guarantees stay: token single use and 60 s for clicked actions, owner-guarded writes, audit written before running, no execution without audit.
- S6. Existing tests keep passing; new behavior is tested through public interfaces. The Gentle Shell identity is untouched.

## Tasks
- [x] T1 (S4, S5) Policy engine (deny / max-confirm / confirm / auto) and typed-phrase max permission. route: inline. Evidence: assistant/policy.rs + tests (7), actions tests for block / phrase, UI phrase box tests. Uncommitted (shared branch).
- [x] T2 (S3, S5) Persisted autonomy settings, commands, UI switches. route: inline. Evidence: persistence AutonomySettings tests (2), UI switches tests (3).
- [x] T3 (S3, S5) Automatic execution of the allowed kinds with rate limit, audit labels and notice. route: inline. Evidence: actions tests (level 3, 5), assistant test, UI auto card test.
- [x] T4 (S1) Read-only lookups loop. route: inline. Evidence: lookups tests (9), assistant investigation tests (3), UI lookups test.
- [x] T5 (S2) Proactive analysis on alerts and Jarvis notes. route: inline. Evidence: jarvis tests (8), UI notes tests (3).
- Verification (observed): cargo test 354 lib + 15 integration pass; node --test ui 306 pass; cargo check --all-targets clean. Independent verifier launched for S3/S4 (security): result recorded below.

## Log
- L1 (user): "yo si haria la 1, 2 y 3, siempre que jarvis no haga cosas que sean explicitamente peligrosas como, subir mis credenciales a algun lugar, cosas extremas, y ademas con eso siempre pediria el maximo permiso"
- L2 (user, answers): sin clic = "Mensajes simples a agentes (Recomendado)", "Iniciar agentes", "Jarvis debe tener el poder de MATAR terminales, da igual si está o no colgadas."; peligroso = "Bloqueo total para credenciales; permiso máximo para el resto (Recomendado)".
- Route declaration: all tasks inline (one understood codebase area, no parallel independent units; a writer would only add reading cost).
- Risk: S3/S4 touch item 2 (security/permissions) and effects on other processes: one independent read-only verifier at the end of the feature.
- L3 (verifier, independent read-only, round 1): 2 blockers (forged-alert text in the question channel; plain approvals counted as simple messages) + should-fix (credential keyword folding, phrase spacing, lookup denylist and root breadth). All fixed in one correction batch.
- L4 (recheck, round 2): both blockers PARTIAL. Remaining: (a) a forged alert naming a real session id still passed the restriction; (b) a "simple" message plus Enter answers an agent's own permission prompt. Second correction: alerts may only send a plain message to their own sessions (never stop/start); nothing is typed alone into a session whose last event is an unanswered permission request (structural, not keyword); no actions asked for on UnattendedBlock alerts; approval words checked without a length cap.
- Residual risk accepted for the user to confirm: a forged alert that names a real, non-waiting session can still make Jarvis send ONE plain message to it (rate limited, audited). Stopping terminals alone only happens for requests from the window, not from alerts.
- Final observed checks: cargo test 364 lib + 15 integration pass, node --test ui 306 pass, cargo check --all-targets clean. Debug build relaunched; radar_memory.db created at %APPDATA%\dev.diegocortes.agentradar.
