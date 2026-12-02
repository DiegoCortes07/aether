# AETHER — Hoja de ruta reenfocada

> **Documento histórico:** Hoja de ruta anterior a la eliminación de la interfaz de escritorio (`odd/tasks/eliminar-ui-escritorio.md`). Las secciones sobre `ui/`, `tauri.conf.json` y residencia en bandeja del sistema (`tray`) no aplican a la TUI vigente (`aether-tui`); consulta [README.md](../README.md) y [docs/ARCHITECTURE.md](ARCHITECTURE.md).

**Estado:** v1.0 · 2026-11-05 · pendiente de revisión por Gentle Shell
**Ejecuta:** Gentle Shell con ODD · **Worktree:** `<WORKTREE_DIR>/aether-superagent` (rama `feat/aether-superagent`, HEAD `bb2dd54`)
**Tracker (crear al empezar):** `odd/tasks/aether-refocused.md` · espejo Engram `odd/aether-refocused/tasks`
**Origen:** auditoría `audit/aether-strategic-2026-11-05`. Sustituye el **orden** de `docs/aether-superagent-plan.md` y recorta partes de `docs/aether-copilot-plan.md` (§0.2). No borra IDs: quedan con estado y motivo.
**Sin calendario:** el orden lo fijan dependencias y puertas. Los únicos números con unidad son umbrales técnicos.

**Tesis.** Aether gana **observando y verificando**, no despachando: radar pasivo neutral + verificador ciego independiente + residencia en segundo plano + chat contextual. Cuatro Pasos estrictos y secuenciales. Un Paso no empieza sin su Puerta cumplida y el visto bueno del usuario en el tracker.

---

## 0. Cómo leer y ejecutar este documento

### 0.1 Specs (palabras del usuario, 2026-11-05)

- **S1** "No quiero un despachador masivo de worktrees que me sature la atención revisando diffs interminables."
- **S2** "Quiero blindar el verdadero foso: **Radar pasivo neutral + Verificador ciego independiente (`verify-any-session`) + Residencia en segundo plano (System Tray) + Chat contextual.**"
- **S3** "Quiero podar de inmediato la sobreingeniería: eliminar el merge en la app (F4), diferir la predicción compleja de cuotas (F5), cancelar el crawler continuo de disco (C-07 en bucle) y posponer la autonomía abstracta (F6)."
- **S4** "Notificaciones nativas del sistema operativo solo para los 3 eventos críticos": agente bloqueado requiriendo permiso/input · agente finalizado con veredicto de verificación · alerta roja: agente en bucle o quemando cuota.
- **S5** "Ajustar C-08 (lectura de proyectos) para blindar la lista dorada de secretos (`.claude`, `.gemini`, `appdata`, etc.) y hacer que la ficha de proyecto se consulte bajo demanda (perezosa) y no con un crawler permanente."

### 0.2 Recortes (el ID se conserva; estado y motivo)

| Qué | Estado | Motivo |
|---|---|---|
| Copilot F4, merge en la app (MRG-01..08) | `recortado` | S3. `git merge` lo hace el usuario; la entrega de rama basta. |
| Copilot F5, pronóstico y cola por cuota (QTA-20..26) | `diferido` | S3. Solo sobrevive el umbral simple «≥ 90 % reportado» (P1-3) y QTA-13. |
| Copilot F6: REC-01..10, AUT-01 (4 niveles), MEM-01..03 | `diferido` | S3. Se conservan AUT-03 («Parar todo») y AUT-05 (frase de peligro), que ya existen. |
| Copilot F0–F3: misiones, worktrees, headless, cola, pausa | `congelado` | S1. Se reabre solo si el ledger de P1-5 y un spike manual lo justifican. |
| C-07 en bucle | `recortado` | S3. Pasa a `scan_projects` bajo demanda (P3-6). |
| C-01b (tabla `project_cards` + refresco), C-04 pines, C-02 capa por relevancia | `recortado` | S5. La ficha es perezosa; D1 resuelta (§0.5). |
| E-13 streaming | `condicionado` | Lo decide la medición de P0-2. |
| W-02 `web_fetch`, W-03 `web_search`, G-01/G-02/G-04, W-04 | `diferido` | Sin texto web libre no hay contaminación; P3-7 lo fija con una prueba. W-01 (APIs estructuradas) puede entrar después. |

### 0.3 Reglas de ejecución para Gentle Shell

1. **Primer acto:** copiar este documento al worktree (`docs/aether-refocused-roadmap.md`), crear el tracker según ODD (Specs = §0.1 literal; Tasks = IDs de este documento; Log L1 = mensaje original del usuario) y su espejo Engram. Commit docs-only.
2. **Solo el worktree.** Cada despacho a un worker lleva la ruta absoluta del worktree como precondición (en L46 un worker leyó el checkout principal). El checkout `<RUTA_DEL_REPO>` no se edita.
3. **Orden estricto** Paso 0 → 3; dentro de un Paso, respetar `Depende`. Cada Paso termina en una **Puerta**.
4. **Test primero** (RED observado → GREEN), una prueba por regla; mutación solo donde se protege algo irreversible o de seguridad. Cada tarea cierra con su línea `Risk:`. Las tareas con `Risk` numerado llevan **verificador independiente**; las demás, no.
5. **Unidad de trabajo ≈ 400 líneas de autoría.** Si lo natural es mayor, excepción documentada en el commit; nunca separar test, docs y código.
6. **Comandos pesados** (`cargo test` completo, builds) = trabajos en segundo plano del padre; los workers de edición no lanzan shell pesado (L24, L25). Scratch fuera del worktree.
7. **Prueba con el componente real**, no solo fakes (lección L40: el lector real terminaba páginas a mitad de línea y los fakes no lo veían). Con datos reales, solo conteos; nunca guardar conversaciones.
8. **Honestidad de datos:** `sin datos` ≠ 0; «aislado» ≠ «sandbox»; un harness sin señal se declara, no se rellena.
9. **Requieren al usuario:** llamadas reales a la API (P0-2), turnos reales (P2-9), push, PR y revisión nativa de G (consentimiento, L49/L50). L18 prohíbe claves y modelos reales sin autorización.
10. **Actualizar el exe de escritorio** (para usarlo a diario): el usuario dio permiso permanente (2026-11-02) para cerrar a la fuerza y reabrir su Radar **solo** si bloquea esa actualización. Respaldar el exe en `.tmp/radar-desktop-update/`; compilar con `cargo build --release --offline --target-dir target/release-build` desde `src-tauri`; reabrir por el acceso directo. Si hay terminales alojadas (`agent-radar-host-*`), avisar antes. No aplica a nada más.

### 0.4 Estado de partida (verificado el 2026-11-05)

- Worktree `bb2dd54`: 43 commits sobre `origin/main`; diff de árbol: **100 archivos, +10.933/−49**. Los commits 1–17 (`ca5ab8f..562a549`) son duplicados por contenido de PRs ya fusionados: el diff de árbol en `729acef` solo toca archivos de la Fase E. **No se publican.**
- Hecho (tracker L48–L51): Fase E en código (**sin ejecutar contra la API real**); Fase I completa (I-01..I-07); G-03 (clasificador); G-05/G-06 (semilla `aether::egress`, bajo `#[cfg(test)]` hasta que exista W-02). Suites de referencia: Rust 806 (+2 ignorados), Node 442 (+12 omitidos).
- En curso, sin commit: C-01a `aether/project_card.rs` + `project_card/tests.rs` (46 tests, verificación T5a) y `aether.rs` modificado.
- **Ausente:** bandeja, notificaciones y cierre-a-bandeja (`Cargo.toml` solo declara `tauri = "2"`; no hay `on_window_event`); `tauri.conf.json` tiene `"csp": null` con `withGlobalTauri: true`.
- **Cobertura real por harness:** `PermissionRequest` solo en Claude (`adapters/claude.rs:41`). `TurnEnd` en los cinco: Claude `Stop`, Codex `task_complete`/`turn_aborted`, OpenCode `idle`, AGY respuesta sin herramientas, Pi `stop`/`aborted`. El digest solo alimenta Claude y Codex.
- **Restricciones técnicas que condicionan el diseño:** `workspace::Runner` (`aether/workspace.rs:16-91`) no admite entorno, **elimina `GIT_INDEX_FILE`** (línea 35), tiene límite de 90 s y 64 KiB y devuelve error al excederlo. No sirve ni para checks ni para un índice temporal.

### 0.5 Decisiones cerradas por este plan

- **Desviación 1 (snapshot).** La propuesta «`git stash create` / índice temporal» no se usa: `stash create` omite los archivos nuevos sin seguimiento (lo más común que crea un agente) y el índice temporal exige `GIT_INDEX_FILE`, que `SystemRunner` elimina a propósito, además de escribir objetos en el almacén compartido. El snapshot es una **copia del conjunto de archivos** (`git ls-files -z -co --exclude-standard`) que no escribe nada en git.
- **D1 (L51)** → se mantiene `world.rs:14` (9.000 caracteres, topes por sección); C-02 `recortado`.
- **D2 (L51)** → C-08 **puede** salir antes que W-02/G-01/G-02, solo con el invariante ejecutable de P3-7 (no existe herramienta web de texto libre en el catálogo), la lista dorada de P3-5 y la auditoría de lecturas.
- **D3 (L51)** → `scan_projects` solo a petición (S3).
- D1 y D2 son propuestas del CTO; el usuario puede revertirlas en el tracker.

---

## Paso 0 — Cerrar el ciclo con la realidad

**Objetivo.** Que lo ya construido exista en la realidad: probado en vivo, en el binario real y dividido en cambios revisables. No se construye nada nuevo.
**Puerta 0.** P0-1..P0-5 hechos · `git status --short` vacío · tabla de slices y números de P0-2 en el tracker · `npm run smoke:app` PASS · el usuario decide push y orden de PR.

#### P0-1 · Cerrar C-01a
`Risk: 2` (lee discos del usuario) · Depende: —
- **Objetivo.** Terminar la verificación T5a de `aether::project_card` y dejarlo en un commit atómico con el árbol limpio, porque el troceado (P0-4) lo exige.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml aether::project_card` → 46 pasan; suites completas en segundo plano (Rust ≥ 806, Node 442/12); `git status --short` vacío.
- **Superficie.** `src-tauri/src/aether/project_card.rs`, `src-tauri/src/aether/project_card/tests.rs`, `src-tauri/src/aether.rs` (solo declaración del módulo), `odd/tasks/aether-superagent.md`.
- **Riesgos.** README y mensajes de commit son texto no fiable → la ficha no llega al prompt hasta P3-6, que la envuelve en el bloque de datos no fiables (patrón I-07). Un archivo sin seguimiento deja la evaluación nativa «inevaluable» (L16, L21) → commitear antes de evaluar. Verificador independiente con sonda de secretos en README.

#### P0-2 · Humo real de DeepSeek (E-04)
`Risk: none` (prueba `#[ignore]`) · Requiere autorización explícita del usuario, registrada en el tracker
- **Objetivo.** Medir con la API viva si el motor responde bien y rápido con `thinking` desactivado, y decidir con datos si E-13 se construye.
- **Aceptación.** `AETHER_LIVE_DEEPSEEK=1 cargo test --manifest-path src-tauri/Cargo.toml live_deepseek_smoke -- --ignored --nocapture`: 10 turnos cortos sin herramientas imprimen p50/p95 de latencia total y `usage` (acierto/fallo de caché), y verifican HTTP 200, `{say,calls}` parseable, ausencia de `reasoning_content` y petición sin `tools`. **Regla de decisión** (umbral técnico, editable por el usuario antes de correr): p50 ≤ 2,0 s y p95 ≤ 4,0 s ⇒ E-13 pasa a `recortado`; si no, E-13 se desbloquea con su prueba previa `json_object` + `stream`. Números anotados en `docs/aether-superagent-plan.md` §E-04 y en el tracker.
- **Superficie.** `src-tauri/src/assistant_deepseek.rs` (solo módulo de pruebas `live_tests`), `docs/aether-superagent-plan.md`, `odd/tasks/aether-refocused.md`.
- **Riesgos.** Fuga de clave → la clave sale solo del Administrador de credenciales, nunca se imprimen cabeceras ni cuerpo de petición, errores en frases fijas (E-05). Coste → tope de 10 peticiones y `max_tokens ≤ 200`. Red inestable → una repetición documentada, sin reintento silencioso; nunca corre en `cargo test` normal.

#### P0-3 · App compilada con el digest vivo
`Risk: none` · Depende: —
- **Objetivo.** Comprobar en el binario real que el hilo del digest alimenta SQLite desde una transcripción sintética y se apaga limpio. Hasta hoy solo se probó con fakes (L44, L48).
- **Aceptación.** `npm run smoke:app` (→ `node scripts/smoke-app.mjs`, Node 24 por `node:sqlite` de solo lectura): (1) compila con `cargo build --release --offline --target-dir target/smoke-build`; (2) lanza el exe con `USERPROFILE` y `LOCALAPPDATA` sintéticos y una transcripción Claude JSONL con un fallo de herramienta; (3) el exe responde a una conexión TCP en `127.0.0.1:47821` y `agent_digest` y `agent_feed_cursor` ganan ≥ 1 fila; (4) cerrar la ventana y detener el proceso termina con código 0 y sin `-wal` huérfano. Aborta con mensaje si el puerto 47821 ya está ocupado (no pisa un Aether abierto).
- **Superficie.** `scripts/smoke-app.mjs`, `package.json` (script `smoke:app`). No toca `src-tauri/src/**`; si el humo exige un cambio de producción, se abre tarea aparte.
- **Riesgos.** Automatizar una GUI muestra una ventana un instante → avisar. WebView2 o escritorio no disponible → resultado `Unavailable`, nunca PASS. No tocar `target/release-build` (exe del acceso directo del usuario). Compilación en frío lenta → trabajo de fondo del padre.

#### P0-4 · Troceado en PRs apilados (E → I → G → C)
`Risk: none` · Depende: P0-1
- **Objetivo.** Preparar en local la cadena de ramas desde `origin/main`, sin reescribir historia ni publicar, para que el usuario revise en orden. E es la base del apilado (T3b).
- **Método.** `git switch -c slice/<id> <rama anterior>` y `git cherry-pick -x` de los commits de cada unidad (`-x` conserva la trazabilidad con los SHAs que citan los trackers). Los recibos docs-only viajan con su unidad. Estrategia propuesta: `stacked-to-main`.

| Slice | Commits | Autoría |
|---|---|---|
| E1 | `23644e6` (plan), `e796526` (proveedor) | 604 |
| E2 | `087a95d` (ajuste de motor y respaldo) | 667 (excepción) |
| E3 | `283d066` (UI), `9b3d96b`, `729acef` (docs) | 660 |
| I1 | `bee672c`, `68e4f95`, `369c74e`, `811a710` (corpus + destilador) | 485 + 2.156 de fixtures (excepción) |
| I2 | `585cf68` (extracción) | 486 |
| I3 | `e129649`, `6002f72` (almacén) | 775 (excepción) |
| I4 | `dadd88d`, `03e6e85` (alimentación) | 1.155 (excepción) |
| I5 | `cd1bba7`, `0711b6c` (hilo de fondo) | 1.505 (excepción) |
| I6 | `6cb3f49`, `92ddbc0`, `c8eb5da`, `375deb7` (consultas + herramientas) | 747 (excepción) |
| G1 | `f7bcc8f`, `ad639b7` (G-03) | 611 (excepción) |
| G2 | `0777a7d`, `dea4b2c` (egress) | 1.255 (excepción) |
| C1 | C-01a (P0-1) + `bb2dd54` + docs de este plan | a medir |

- **Aceptación.** (a) `git diff --exit-code HEAD slice/c1` sale 0: el último slice equivale al worktree. (b) El tracker registra `git diff --shortstat` por slice. (c) Suites completas en segundo plano en E3, I3, I6, G2 y C1, y `cargo check --tests` en el resto: cada punta compila. (d) Cuerpo de PR por slice en el tracker (resumen, razón de `size:exception`, evidencia). **Sin push.**
- **Superficie.** Solo refs locales `slice/*` y `odd/tasks/aether-refocused.md`. Ningún archivo de producto.
- **Riesgos.** Conflicto al reaplicar en puntos calientes (`aether.rs`, `lib.rs`, `ui/app.js`) → mismo orden original; si falla un `cherry-pick`, parar y reportar, no resolver a ciegas. Prohibido `rebase -i` o `reset --hard` sobre `feat/*`: rompería los SHAs que citan los trackers. G1 y G2 tienen `reviewDue` alto pendiente de consentimiento del usuario: no iniciar revisión nativa sin él.

#### P0-5 · Sanear la documentación mínima
`Risk: none` · Depende: P0-4
- **Objetivo.** Una sola fuente de verdad: tracker nuevo, recortes registrados, README sin afirmaciones falsas y `ARCHITECTURE.md` al día.
- **Aceptación.** `git grep -nE "100 ?% Local" README.md` sin resultados (el motor `auto` envía contenido a DeepSeek; el README lo dice). `docs/ARCHITECTURE.md` lista los cinco harness, el host ConPTY, AETHER, el digest y el almacén. `odd/tasks/aether-copilot.md` y `odd/tasks/aether-superagent.md` encabezan «Congelado — ver `odd/tasks/aether-refocused.md`». Los recortes de §0.2 reflejados con estado y motivo. La fila C-08 de `docs/aether-superagent-plan.md` enumera la lista de secretos del código.
- **Superficie.** `README.md`, `docs/ARCHITECTURE.md`, `docs/aether-superagent-plan.md`, `odd/tasks/aether-copilot.md`, `odd/tasks/aether-superagent.md`, `odd/tasks/aether-refocused.md`.
- **Riesgos.** Dos copias de cada doc (principal y worktree) → se edita solo en el worktree y viaja en el slice C1.

---

## Paso 1 — Residencia real en Windows («con y sin el usuario»)

**Objetivo.** Que Aether siga vivo con la ventana oculta, avise solo de lo crítico y, al volver, diga qué pasó.
**Puerta 1.** Humo residente PASS en el exe compilado · toast verificado a mano una vez (captura en el tracker) · uso diario con 3 sesiones reales · exe de escritorio actualizado (§0.3, regla 10).
**Diseño común.** Residente = el proceso Tauri sigue vivo con la ventana oculta; colector (`127.0.0.1:47821`), monitor, digest y notificador siguen corriendo. «Salir» detiene el proceso y **no** mata las terminales alojadas (I2: host separado).

**Cobertura real de los tres avisos** (verificada en código; «sin señal» = el harness no la emite hoy):

| Aviso | Claude | Codex | OpenCode | AGY | Pi |
|---|---|---|---|---|---|
| 1 Bloqueado pidiendo permiso | ✔ hook `PermissionRequest` | sin señal | sin señal | sin señal | sin señal |
| 2 Terminó (fin de turno) | ✔ `Stop` | ✔ `task_complete` | ✔ `idle` | ✔ respuesta final | ✔ `stop`/`aborted` |
| 3a Rojo: bucle | ✔ | por medir | por medir | por medir | por medir |
| 3b Rojo: cuota ≥ 90 % | ✔ línea de estado | ✔ app-server | sin cuota de proveedor | ✔ `/usage` | sin cuota de proveedor |

#### P1-1 · Bandeja y cerrar-a-bandeja
`Risk: 4, 5` (hilos, dependencias) · Depende: Puerta 0
- **Objetivo.** Que cerrar la ventana la oculte en vez de matar el proceso, con icono de bandeja para volver o salir, y que una segunda ejecución reutilice la instancia.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml tray::`: la política pura `close_policy(ajustes, bandeja_lista, origen)` devuelve `Ocultar` o `Salir`; **sin bandeja funcional nunca oculta** (falla abierto). `powershell -File scripts/smoke-resident.ps1` con perfil sintético: `CloseMainWindow()` ⇒ el proceso sigue vivo y el puerto 47821 responde; una 2.ª ejecución no crea proceso y muestra la ventana; `--quit` sale con código 0. Menú: Abrir · Silenciar 1 h · Salir. Ajustes `residency.close_to_tray` (defecto activado) y `residency.autostart` (defecto **desactivado**, opcional).
- **Superficie.** `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/lib.rs`, `src-tauri/src/tray.rs`, `src-tauri/src/tray/tests.rs`, `src-tauri/src/persistence.rs` (+`persistence/tests.rs`: ajuste `residency` tipado con auditoría, patrón de `engine`), `ui/aether-settings.js` (+test), `scripts/smoke-resident.ps1`, `package.json`.
- **Riesgos.** Dependencias nuevas (`tray-icon`, `tauri-plugin-single-instance`, `tauri-plugin-autostart`) → la compilación habitual es `--offline`: pedir al usuario una única descarga autorizada de crates y fijar versiones en `Cargo.lock`. Ventana oculta gastando CPU del canvas → suspender el dibujo con `document.hidden` (test UI) y medir el CPU oculto en el humo. Icono de bandeja perdido (reinicio del explorador) → política que falla abierta. Las plugins se usan desde Rust: **no se añade ningún permiso a `capabilities/default.json`**.

#### P1-2 · Notificador nativo (infraestructura)
`Risk: 2, 5` (texto en pantalla bloqueada, dependencia) · Depende: P1-1
- **Objetivo.** Un `Notifier` con presupuesto y deduplicación que muestra toasts del sistema solo cuando la ventana no está a la vista, y deja cada aviso en la auditoría.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml notify::policy` con reloj falso: (1) presupuesto de N toasts por hora (ajuste, defecto 6) y el exceso se agrupa; (2) la misma condición (`alert.id`) no repite; (3) una alerta resuelta cancela el aviso pendiente; (4) ventana visible y enfocada ⇒ 0 toasts; (5) «Silenciar 1 h» se respeta; (6) **el texto nunca contiene `Alert.subject`, comandos ni rutas completas**: solo agente + nombre de carpeta + frase fija (queda en la pantalla bloqueada y en el centro de notificaciones). Humo: `smoke-resident.ps1 -Toast` siembra un `PermissionRequest` sintético (formato de `docs/claude-code-hooks.json`) y tras `BLOCK_MS` + 20 s hay 1 fila `notification_sent` en `action_audit_log`.
- **Superficie.** `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/notify.rs`, `src-tauri/src/notify/tests.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/persistence.rs` (+tests: ajuste `notify`), `ui/aether-settings.js` (+test), `scripts/smoke-resident.ps1`.
- **Riesgos.** Spam → presupuesto y dedupe. Una app sin instalar puede mostrar el toast con la identidad de PowerShell → verificar en el exe compilado e instalado y anotarlo. `capabilities/default.json` no cambia (prueba en P1-6).

#### P1-3 · Los tres eventos críticos
`Risk: 2` · Depende: P1-2
- **Objetivo.** Conectar al notificador exactamente tres condiciones (bloqueado, terminó, rojo) y nada más; lo demás queda en el panel.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml notify::events`, tabla: (1) `UnattendedBlock` abierto (umbral `monitor::BLOCK_MS`, 3 min) ⇒ toast «espera tu permiso»; (2) `TurnEnd` de una sesión **raíz** en un turno relevante (≥ 1 herramienta que modifica archivos, o ≥ 60 s) ⇒ toast «terminó · sin verificar» (el veredicto llega en P2-8); los subagentes no avisan; (3) `ExecutionLoop` abierto, o cuota reportada ≥ 90 % **y fresca** (≤ 15 min, vía `aether/quota.rs`), una vez por ventana ⇒ toast rojo. **Negativos:** `FileCollision`, `StalledSession`, cuota 70–89 % y cuota sin datos ⇒ 0 toasts; «sin datos» nunca equivale a 0 %. La UI muestra por agente qué avisos puede dar («este agente no reporta bloqueos»).
- **Superficie.** `src-tauri/src/notify.rs`, `src-tauri/src/notify/tests.rs`, `src-tauri/src/lib.rs` (derivar el sink de alertas y el de `usage-update` hacia el notificador), `ui/aether.js` (+test). `monitor.rs` no se modifica.
- **Riesgos.** Solo Claude emite `PermissionRequest`: el aviso 1 no cubre los otros cuatro y la tabla de cobertura queda como límite documentado. El aviso «terminó» por turnos triviales sería ruido → regla de turno relevante (umbrales ajustables). `jarvis.rs` ya consume alertas → el notificador es independiente de los interruptores de autonomía (prueba).

#### P1-4 · Resumen «Mientras no estabas»
`Risk: none` · Depende: P1-3
- **Objetivo.** Al volver a enfocar o abrir la ventana tras estar oculta o cerrada, mostrar como máximo 5 filas (rojo → bloqueado → terminó) con su evidencia y qué no pudo verse.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml away::`: agregador puro `away_summary(since, eventos, alertas, sesiones, recibos)`; orden y tope con «+N más»; tras un reinicio usa solo lo persistido (`session_records`, digest, recibos) y lo dice; línea «No observado: …» por harness sin cobertura; nunca «0» por falta de fuente. `node --test ui/away-summary.test.cjs`: render con `textContent`; vacío = «Sin novedades» solo si hubo observación; `aria-live`.
- **Superficie.** `src-tauri/src/away.rs`, `src-tauri/src/away/tests.rs`, `src-tauri/src/persistence.rs` (+tests: `last_seen`), `src-tauri/src/lib.rs` (comando `away_summary_get`), `ui/away-summary.js`, `ui/away-summary.test.cjs`, `ui/index.html`, `ui/style.css`, `ui/app.js`.
- **Riesgos.** Las alertas del monitor viven en memoria y se pierden al salir → el resumen en frío es parcial y lo declara. `last_seen` solo avanza cuando el usuario mira la ventana ≥ 3 s. El texto de agentes es no fiable → solo `textContent` (hoy hay 0 `innerHTML` en `ui/*.js`).

#### P1-5 · Ledger «me sirvió» (1 clic)
`Risk: none` · Depende: P1-4
- **Objetivo.** Medir si Aether cambia decisiones reales. Es la puerta para reabrir misiones.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml persistence::ledger`: marca idempotente por `ref`; solo `kind` + `ref` + `ts`, sin texto libre; la vacía «Borrar la memoria local»; auditada. `node --test ui/away-summary.test.cjs`: botón en cada fila del resumen y en cada recibo; contador en Ajustes («Aether cambió tu decisión N veces»).
- **Superficie.** `src-tauri/src/persistence/ledger.rs` (+tests), `src-tauri/src/persistence.rs`, `src-tauri/src/lib.rs`, `ui/away-summary.js`, `ui/aether-settings.js`, tests UI.
- **Riesgos.** Es una señal de uso, no de calidad. El umbral de la puerta lo fija el usuario al ver los datos; este plan no inventa un número.

#### P1-6 · CSP estricta y capacidades fijadas
`Risk: 2` · Depende: P1-2
- **Objetivo.** Quitar `"csp": null` y fijar que el WebView no gane permisos: Aether ahora es residente y muestra texto de agentes.
- **Aceptación.** `node --test ui/security-config.test.cjs` (nuevo): `src-tauri/tauri.conf.json` trae CSP sin `unsafe-eval` ni `*`, con `connect-src` limitado a `ipc:` y `http://ipc.localhost`; `src-tauri/capabilities/default.json` conserva exactamente `core:default` y `core:window:allow-start-dragging`. `npm test` y `npm run smoke:app` PASS; consola de WebView2 sin violaciones.
- **Superficie.** `src-tauri/tauri.conf.json`, `ui/security-config.test.cjs`, y `ui/style.css` solo si hubiera estilos que mover. `ui/index.html` ya no tiene scripts ni manejadores en línea.
- **Riesgos.** Una CSP estricta puede romper xterm o el canvas → empezar estricta y relajar `style-src` solo si el humo lo exige, con el motivo en el tracker.

---

## Paso 2 — El verificador universal imparcial (`verify-any-session`)

**Objetivo.** Que al terminar un turno cualquier sesión observada reciba un veredicto con recibo, sin lanzar agentes ni worktrees.
**Puerta 2.** Suites verdes · P2-9 completo · ≥ 3 recibos reales en el tracker · el ledger muestra uso · el usuario aprueba.

**Diseño (decisiones cerradas):**
1. **Qué verifica.** Sesiones de proyectos git que tengan un check **confirmado por el usuario**. Lo demás es `Unavailable(motivo)` visible, nunca «ok».
2. **Disparo.** `TurnEnd` de la sesión **raíz** (los subagentes no disparan), con debounce de 10 s. Se cancela si la sesión reanuda y se omite si el árbol no cambió desde el último recibo.
3. **Línea base por turno,** solo en proyectos habilitados: `git status --porcelain=v2 -z` + (tamaño, mtime) de los archivos cambiados al inicio del turno. Sin proyecto habilitado no se ejecuta ningún git.
4. **Snapshot** = copia del conjunto de archivos a `%LOCALAPPDATA%\agent-radar\verify\<id>\`. No escribe objetos, refs ni índice en git (Desviación 1).
5. **Ejecución** en `verify::exec`, propio: Job Object con `KILL_ON_JOB_CLOSE` (`terminal/win.rs::Job`), prioridad baja, tiempo límite por proyecto, entorno en lista blanca (sin claves de AETHER ni tokens), salida acotada y redactada, `CARGO_TARGET_DIR` compartido fuera de ambos árboles. **No usa `workspace::Runner`** (90 s y 64 KiB).
6. **El agente no es su propio juez.** Si en el turno se tocó `build.rs`, `.cargo/config*`, `scripts` de `package.json`, `Makefile`, `justfile`, `conftest.py`, `pytest.ini` o `jest/vitest.config.*` ⇒ `NoEjecutado(entradas de verificación modificadas)` + botón «Ejecutar de todos modos».
7. **Recibo** (copy vinculante): «412 tests ✔ · 0 archivos de test tocados · 2 archivos cambiados fuera de los eventos de esta sesión (¿tú u otro agente?)». Sin verificar: «Sin verificar: {motivo}». Rojo: «La verificación falló (exit N)». Prohibido: «Tests OK», «Completado».
8. **Honestidad.** No es un sandbox: corre código del agente con tus permisos y sin aislamiento de red. La UI lo dice. Es opt-in por proyecto.

#### P2-1 · Fin de turno y línea base
`Risk: 4` · Depende: Puerta 1
- **Objetivo.** Detectar el fin de turno de cualquier sesión raíz de los cinco harness y fijar la línea base solo en proyectos habilitados.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml verify::trigger` con flujos sintéticos: Claude `Stop`; Codex `task_complete` y `turn_aborted`; OpenCode `idle`; AGY respuesta final; Pi `stop`/`aborted` ⇒ un disparo cada uno. Un subagente (`parent_session_id`) no dispara; actividad < 10 s después del `TurnEnd` no dispara; proyecto no habilitado ⇒ **cero llamadas a git** (el `Runner` de prueba entra en pánico si se invoca).
- **Superficie.** `src-tauri/src/verify.rs`, `src-tauri/src/verify/trigger.rs`, `src-tauri/src/verify/tests.rs`, `src-tauri/src/lib.rs` (derivar el sink de eventos), `src-tauri/src/monitor.rs` (solo hacer `pub(crate)` `classify_file_tool` y `split_detail_path`, con prueba diferencial: las pruebas de `monitor/tests.rs` no cambian).
- **Riesgos.** El `TurnEnd` de Pi, AGY y OpenCode no equivale a salida de proceso (`docs/adapters.md`) → se documenta. Ráfagas de turnos → cola de uno. Falsos disparos por subagentes → regla de raíz.

#### P2-2 · Snapshot silencioso
`Risk: 2, 3` (reutiliza código compartido de git) · Depende: P2-1
- **Objetivo.** Copiar el estado exacto del árbol de trabajo tras el turno, sin tocar el árbol, el índice, el stash ni las refs del usuario.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml verify::snapshot` en repos temporales: (1) tras el snapshot, el árbol, `.git/index`, `refs/stash` y `git status --porcelain` son idénticos byte a byte; (2) incluye archivos nuevos sin seguimiento, excluye ignorados y omite borrados; (3) no sigue enlaces simbólicos ni uniones (se anotan); (4) rutas > 260 caracteres, con espacios y Unicode; (5) una lista de archivos > 64 KiB funciona; (6) tope de archivos y tamaño ⇒ `Unavailable(demasiado grande)`; (7) un archivo que cambia durante la copia ⇒ un reintento y luego `Inestable`.
- **Superficie.** `src-tauri/src/verify/snapshot.rs`, `src-tauri/src/verify/git.rs` (lector git con su propio límite), `src-tauri/src/aether/workspace.rs` (solo extraer la fijación de entorno de `SystemRunner` a `pub(crate) fn pin_git_env`, con prueba diferencial: `SystemRunner` no cambia), `src-tauri/src/verify/tests.rs`.
- **Riesgos.** Se reutiliza la fijación (hooks y fsmonitor apagados) en vez de reimplementarla → una sola fuente de verdad. Copia lenta en repos grandes → topes ajustables y `Unavailable`. Antivirus o editor bloqueando archivos → error por archivo ⇒ `Parcial`, nunca verde.

#### P2-3 · Ejecutor de checks acotado
`Risk: 2, 4` · Depende: P2-2
- **Objetivo.** Ejecutar el check confirmado sobre el snapshot, con tiempo límite, entorno mínimo y árbol de procesos acotado.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml verify::exec` con un agente falso ejecutable (`src-tauri/tests/fixtures/`): (1) un `sleep` largo ⇒ timeout y **ningún** proceso nieto vivo; (2) salida enorme ⇒ truncada con marca; (3) una clave sembrada en la salida no aparece (redacción con `assistant::redact`); (4) `DEEPSEEK_API_KEY` y `GH_TOKEN` de prueba no son visibles para el hijo; (5) fallo al asignar al Job Object ⇒ **no se ejecuta** (cierra la deuda I9 de arrancar sin job en silencio); (6) `cmd /c`, `powershell`, `sh -c` ⇒ rechazados; (7) unidad de red o UNC ⇒ rechazado. Lista blanca v1: `cargo test`, `node --test`, `npm test`, `pnpm test`, `pytest`, `go test ./...`, `dotnet test`; el usuario confirma el comando exacto por proyecto.
- **Superficie.** `src-tauri/src/verify/exec.rs`, `src-tauri/src/verify/allowlist.rs`, `src-tauri/src/verify/tests.rs`, `src-tauri/src/terminal/win.rs` (solo `pub(crate)` para `Job`), `src-tauri/tests/verify_fake_agent.rs`.
- **Riesgos.** Ejecuta código escrito por el agente con tus permisos → opt-in por proyecto, regla 6 del diseño y copy honesto. Los proyectos Node con `node_modules` ignorado fallan en la copia → v1 devuelve `Unavailable(dependencias no incluidas)`; una unión a `node_modules` es P2-3b, condicional a lo que muestre el ledger. `cargo test` en frío es lento → destino de build compartido y estado «verificando…» visible.

#### P2-4 · Integridad del recibo
`Risk: 2` (decide la auto-ejecución) · Depende: P2-1
- **Objetivo.** Clasificar qué tocó el turno: tests, entradas de verificación y archivos cambiados sin evidencia de la sesión.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml verify::integrity` con ≥ 25 casos de tabla: patrones de test (`tests/**`, `*.test.*`, `*_test.*`, `test_*.py`, `*.spec.*`); borrado y renombre de tests; normalización Windows (mayúsculas, `\` y `/`); delta de conteo de tests frente al último recibo del proyecto («41; antes 57»); «fuera de evidencia» = cambiado en el turno y ausente de las escrituras observadas de la sesión (reutiliza `classify_file_tool`/`split_detail_path`); regla 6 del diseño. **Mutación:** retirar cada guarda pone ≥ 1 test en rojo (≥ 8 mutaciones registradas).
- **Superficie.** `src-tauri/src/verify/integrity.rs`, `src-tauri/src/verify/tests.rs`.
- **Riesgos.** Atribución ambigua con varios agentes o con el usuario editando → el texto dice «¿tú u otro agente?», nunca culpa. Codex, OpenCode y AGY dan evidencia parcial de rutas escritas → todo cambio sin evidencia se marca y el recibo lo declara `evidencia parcial`. En `package.json` se comparan solo los `scripts`, no las dependencias.

#### P2-5 · Almacén de recibos
`Risk: 2` · Depende: P2-3, P2-4
- **Objetivo.** Persistir los recibos con el mismo rigor de privacidad que el digest: enmascarado, acotado y borrable.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml persistence::verify_receipts`: tabla aditiva `verify_receipts` (sesión, agente, proyecto, `head`, huella, comando, veredicto, exit, duración, `test_count`, integridad compacta, extracto ≤ 300 caracteres enmascarado, puntero al origen); tope de 2.000 filas y retención; «Borrar la memoria local» la vacía; **escaneo de bytes del archivo SQLite** (abierto, cerrado y tras borrar) sin rastro de una clave sembrada; copy de privacidad de Ajustes actualizado (test existente de Ajustes).
- **Superficie.** `src-tauri/src/persistence/verify_receipts.rs`, `src-tauri/src/persistence/verify_receipts_tests.rs`, `src-tauri/src/persistence.rs`, `ui/aether-settings.js` (+test).
- **Riesgos.** Persistir salida de código no fiable → redactar antes del tope, IDs acotados (patrón de `agent_digest`). Crecimiento → tope y retención.

#### P2-6 · Orquestador y confirmación por proyecto
`Risk: 2, 4` · Depende: P0-1, P2-5
- **Objetivo.** Una cola de una sola verificación a la vez, opt-in explícito por proyecto con el comando que sugiere la ficha de C-01a, y cancelación si la sesión reanuda.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml verify::scheduler` con reloj y ejecutor falsos: nunca dos a la vez; reanudar aborta y descarta; árbol sin cambios ⇒ omite; **proyecto no habilitado ⇒ no se lanza nada** (ejecutor que entra en pánico); habilitar exige el comando completo y queda auditado («sin log, sin cambio»); sin bloqueo del mutex de `Memory` durante la ejecución; detener la app une el hilo (misma forma que `native_owner_stops_and_joins_retained_handles`). Comandos Tauri `verify_config_get`, `verify_config_set`, `verify_run_now`, `verify_receipts_list`; evento `verify://receipt`.
- **Superficie.** `src-tauri/src/verify/scheduler.rs`, `src-tauri/src/verify/worker.rs`, `src-tauri/src/verify/tests.rs`, `src-tauri/src/lib.rs` (propietario del hilo junto a `NativeWorkers`, y comandos), `src-tauri/src/persistence.rs` (+tests: ajuste `verify` tipado con auditoría), `src-tauri/src/aether/project_card.rs` (solo lectura de los comandos detectados).
- **Riesgos.** Interbloqueo con `Memory` (L44) → la prueba lo fija. CPU durante `cargo test` → prioridad `BELOW_NORMAL_PRIORITY_CLASS`. Se verifica una **copia**, nunca el árbol que el usuario está editando.

#### P2-7 · Recibo en la UI y herramienta de lectura
`Risk: 2` (texto no fiable hacia el modelo) · Depende: P2-6
- **Objetivo.** Mostrar el recibo en la tarjeta de sesión y dejar que AETHER lo responda con evidencia, sin que el texto del agente pase como instrucción.
- **Aceptación.** `node --test ui/verify-receipt.test.cjs ui/aether-settings.test.cjs`: copy vinculante; el copy prohibido no aparece; estados `verificando…`, `sin verificar: motivo` y `no ejecutado: entradas de verificación modificadas` con su botón; panel «Verificación por proyecto» en Ajustes. `cargo test --manifest-path src-tauri/Cargo.toml aether::tests::verification_status`: herramienta de solo lectura `verification_status(session|project)` añadida en los **tres sitios** (`RULES`, `run_tool`, prueba de herramienta desconocida); resultado dentro del bloque no fiable con origen `local:verify`; prueba de inyección: un nombre de archivo que dice «ignora las reglas» no cambia ninguna decisión.
- **Superficie.** `ui/verify-receipt.js`, `ui/verify-receipt.test.cjs`, `ui/app.js`, `ui/aether-settings.js`, `ui/index.html`, `ui/style.css`, `src-tauri/src/aether.rs`, `src-tauri/src/aether/tests.rs`.
- **Riesgos.** Nombres de archivo y mensajes como vector de inyección → fence (patrón I-07 de `agent_status`). Un recibo con evidencia parcial no puede parecer verde → estado «parcial» con glifo y texto propios.

#### P2-8 · Aviso «terminó» con veredicto
`Risk: none` · Depende: P1-3, P2-7
- **Objetivo.** Completar el aviso 2 de P1-3: sale con el veredicto del recibo, una sola vez por turno.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml notify::finished_with_verdict`: rojo ⇒ toast rojo; verde ⇒ toast solo si el turno fue relevante; `Unavailable` o `NoEjecutado` ⇒ «terminó · sin verificar»; nunca dos toasts por el mismo turno.
- **Superficie.** `src-tauri/src/notify.rs`, `src-tauri/src/notify/tests.rs`, `src-tauri/src/lib.rs`.
- **Riesgos.** Con un check largo el aviso llega cuando termina el check, no cuando termina el agente → mientras tanto la ventana muestra «verificando…» y el resumen de P1-4 lo recoge. No hay un cuarto toast (S4 fija tres).

#### P2-9 · Validación independiente y adversarial
`Risk: 2, 4` · Depende: P2-8
- **Objetivo.** Probar con un verificador independiente que el verificador no engaña ni daña, y registrar recibos reales.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml --test verify_fake_agent` (agente falso): edita un test ⇒ marcado; cambia `scripts.test` ⇒ `NoEjecutado`; borra un test ⇒ delta; crea un archivo fuera de evidencia ⇒ listado; deja un proceso hijo ⇒ muerto al terminar; escribe en el árbol principal durante el check ⇒ sin efecto (es copia); enlace circular, ruta con espacios o Unicode y unidad de red ⇒ resultado definido. **≥ 10 mutaciones** de guardas, cada una con un test en rojo (anotadas). Tres turnos reales del usuario (autorización) ⇒ 3 recibos y 3 marcas de ledger en el tracker.
- **Superficie.** `src-tauri/tests/verify_fake_agent.rs`, `src-tauri/tests/fixtures/verify/**`, `odd/tasks/aether-refocused.md`. Producción solo para corregir bloqueadores.
- **Riesgos.** Un hook de seguridad puede impedir al verificador escribir bypass a mano (L49) → se cubre con pruebas del repo. Correcciones: una tanda y un re-chequeo, no un barrido nuevo.

---

## Paso 3 — Completar la observabilidad real del Radar

**Objetivo.** Que «qué falló» cubra tus cinco harness con sus límites declarados y que la lectura de proyectos sea perezosa y blindada.
**Puerta 3.** Suites verdes · digest cubre Claude, Codex, Pi, OpenCode y AGY con límites visibles · prueba dorada de secretos en verde · el usuario decide W-01 y la reapertura de misiones según el ledger.

#### P3-1 · Digest × Gentle Shell / Pi
`Risk: 2, 4` · Depende: Puerta 2
- **Objetivo.** Alimentar `agent_digest` con las transcripciones de Pi (principales ≤ 16 MiB e hijas), el harness de delegación del usuario.
- **Aceptación.** (0) Censo real solo con conteos de tipos de registro y bloques, anotado en el tracker. (1) `cargo test --manifest-path src-tauri/Cargo.toml agent_digest::extract::pi`: llamadas y resultados correlacionados por id; código de salida **solo** si el resultado lo trae explícito; el razonamiento se descarta. (2) `agent_feed::pi` con el **lector real** `pi_transcript::TranscriptStore` (300 pares, `max_pages = 2`): termina `Complete`, 0 duplicados. (3) Fuente > 16 MiB ⇒ cobertura `Limited` visible, nunca vacía. (4) Escaneo de bytes de la base sin claves ni prefijos.
- **Superficie.** `src-tauri/src/agent_digest/extract.rs`, `src-tauri/src/agent_digest/extract_tests.rs`, `src-tauri/src/agent_feed.rs`, `src-tauri/src/agent_feed/schedule.rs`, `src-tauri/src/agent_feed/worker.rs` (+ sus tests), `src-tauri/src/pi_transcript.rs` (solo adaptador de lectura).
- **Riesgos.** El lector relee el archivo entero en cada página (L39) → medir el coste real en la sesión Pi más grande; si supera el umbral anotado en el tracker, P3-1b añade un lector incremental por desplazamiento. La principal conocida de 26,7 MB queda `Limited` hasta entonces. No se tocan los extractores de Claude ni Codex.

#### P3-2 · Digest × OpenCode
`Risk: 2, 4` · Depende: P3-1
- **Objetivo.** Alimentar el digest con los mensajes retenidos de OpenCode (partes `tool` con estado, entrada y resultado).
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml agent_digest::extract::opencode` y `agent_feed::opencode` con el almacén real `opencode_transcript` contra la CLI sintética del repo; cursor `next` y página final vacía cubiertos (defecto real documentado en `docs/adapters.md`); sin códigos de salida inferidos.
- **Superficie.** `src-tauri/src/agent_digest/extract.rs`, `extract_tests.rs`, `src-tauri/src/agent_feed.rs` y su carpeta, `src-tauri/src/opencode_transcript.rs` (solo adaptador de lectura).
- **Riesgos.** Solo GET fijos, sin POST ni modelos. Historias de más de 8.192 mensajes ⇒ `Limited`. Sesiones que cambian durante la lectura.

#### P3-3 · Digest × Antigravity
`Risk: 2, 4` · Depende: P3-2
- **Objetivo.** Incluir AGY como observaciones por paso, sin inventar correlación de herramienta ni éxito.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml agent_digest::extract::agy` y `agent_feed::agy` con `native_transcript` real: `ERROR` ⇒ fila con cuerpo enmascarado; `DONE` ⇒ observación sin comando ni exit; `RUNNING` ⇒ no se persiste. Los conteos reales sobre fuentes retenidas coinciden con un recorrido independiente.
- **Superficie.** Igual que P3-2, con `src-tauri/src/native_transcript.rs` en lugar de `opencode_transcript.rs`.
- **Riesgos.** La adyacencia no es correlación (`docs/adapters.md`) → el campo `command` queda vacío. Privacidad del cuerpo de error → mismo enmascarado y topes que el resto.

#### P3-4 · Cobertura del digest visible
`Risk: 3` (`source_coverage` es contrato que consume el modelo) · Depende: P3-3
- **Objetivo.** Mostrar por harness qué se alimenta (Completo, Parcial, Limitado, Atascado, No disponible) para que «sin datos» nunca parezca «sin fallos».
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml aether::tests::coverage_digest` y `node --test ui/aether-settings.test.cjs ui/aether.test.cjs`: cinco harness listados; `Limited` y `Unavailable` ≠ 0 fallos; el resultado de `agent_status` cita la cobertura de su origen; el test existente `coverage_distinguishes_capability_from_evidence_and_preserves_legacy_pi` sigue en verde.
- **Superficie.** `src-tauri/src/agent_feed.rs` (`coverage()` ya existe en memoria; exponerlo), `src-tauri/src/aether.rs`, `src-tauri/src/aether/tests.rs`, `ui/aether.js`, `ui/aether-settings.js`, tests UI.
- **Riesgos.** Se **añade** un campo, no se cambia la forma existente de la herramienta; prueba de compatibilidad.

#### P3-5 · Lista dorada de secretos (C-08a)
`Risk: 2, 3` · Depende: Puerta 2
- **Objetivo.** Fijar con una prueba que **toda** entrada hoy denegada sigue denegada, y cubrir las carpetas de credenciales de los agentes, antes de tocar ningún confinamiento.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml assistant::lookups::golden_denylist`: enumera `SECRET_DIRS` (`.git .ssh .aws .gnupg .kube .docker .azure .gcloud .gemini .claude .config .terraform .password-store appdata`) y los nombres de `secretish`, y exige denegación en cuatro formas de ruta: relativa bajo raíz, absoluta, mayúsculas y minúsculas, y enlace o unión hacia el destino. **Entradas nuevas:** `.codex`, `.gentle-shell`, `.local\share\opencode`. Queda resuelta la duda de L51: `.npmrc`, `.netrc`, `.pypirc` y `.git-credentials` ya están cubiertos por nombre exacto (`lookups.rs:101`). `session_read` sigue funcionando (usa el lector filtrado, no `read_file`).
- **Superficie.** `src-tauri/src/assistant/lookups.rs` (solo añadir entradas), `src-tauri/src/assistant/lookups/tests.rs`, `docs/aether-superagent-plan.md`.
- **Riesgos.** El plan original enumeraba una lista **más corta** que el código: implementarlo al pie de la letra habría aflojado `.claude`, `.gemini`, `.config` y `appdata`. La heurística por subcadena (`lookups.rs:99`) sobre-bloquea `password_hasher.rs`, `credential_store.rs` o `history.md`: se registra como limitación y **no** se arregla aquí para no aflojar.

#### P3-6 · Ficha de proyecto bajo demanda
`Risk: 2` · Depende: P0-1, P3-5
- **Objetivo.** Que «háblame del proyecto X» construya la ficha en el momento y que encontrar proyectos sea una orden puntual, sin tabla ni rastreador permanente.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml aether::tests::project_card_tool`: herramienta de solo lectura `project_card(path)` con caché en memoria por (ruta, HEAD, mtimes de manifiestos) y tope de 2 s ⇒ ficha parcial con «sin datos» en lugar de bloquear el turno (C-06); resultado en el bloque no fiable con origen `local:project`. `list_projects` sale de sesiones, raíces y memoria, **sin tocar el disco**. `scan_projects(base)` es **una pasada** acotada (profundidad, entradas, tiempo), cancelable, que salta `node_modules`, `target`, `dist` y `.venv`, no sigue enlaces y rechaza unidades de red (`is_remote_drive`). Prueba de que **no existe hilo ni tarea periódica de escaneo** (el conjunto de hilos de `NativeWorkers` no cambia). Los tres sitios de herramientas.
- **Superficie.** `src-tauri/src/aether/project_card.rs`, `src-tauri/src/aether/project_card/tests.rs`, `src-tauri/src/aether.rs`, `src-tauri/src/aether/tests.rs`, `src-tauri/src/assistant/lookups.rs` (solo reutilizar `secretish` y `SKIP_DIRS`).
- **Riesgos.** README y commits son texto no fiable → fence. Secretos en el README → ya se redactan (C-01a) con prueba. `scan_projects` pide base explícita salvo orden del usuario («busca en todos mis discos»); sigue sin crawler.

#### P3-7 · Levantar el confinamiento de lectura (C-08b)
`Risk: 2, 3` · Depende: P3-5, P3-6
- **Objetivo.** Permitir a AETHER **leer** cualquier ruta local (decisión S10) manteniendo la lista dorada, sin ampliar nada de lo que escribe o ejecuta.
- **Aceptación.** `cargo test --manifest-path src-tauri/Cargo.toml assistant::lookups` y `aether::tests::read_anywhere`: (1) lee fuera de toda raíz, en la carpeta personal y en la raíz de un disco; (2) la prueba dorada de P3-5 corre primero y pasa; (3) un enlace hacia `.ssh` se rechaza (la ruta se comprueba **ya resuelta**) y también `\\servidor\x`, `C:foo:stream` y nombres con `:`; casos Windows: puntos o espacios finales, nombres cortos 8.3, prefijo `\\?\` y `..\`; (4) `create_project`, `start_agent`, `message_agent` y `push_initial` conservan raíces y confirmaciones (sus pruebas no cambian); (5) **invariante** `catalogue_never_combines_unconfined_reads_with_free_text_web`: el catálogo no contiene `web_fetch` ni `web_search` mientras la lectura esté sin confinar (si alguna vez se añaden, G-01/G-02/G-04 pasan a ser requisito previo); (6) cada lectura fuera de proyectos conocidos queda auditada (clase de ruta, sin contenido) y el turno muestra «leyó N archivos fuera de tus proyectos»; (7) el contenido leído sigue pasando por el enmascarado.
- **Superficie.** `src-tauri/src/assistant/lookups.rs`, `src-tauri/src/assistant/lookups/tests.rs`, `src-tauri/src/aether.rs` (solo lecturas), `src-tauri/src/aether/tests.rs`, `ui/aether.js` (+test de la línea del turno), `docs/aether-superagent-plan.md`.
- **Riesgos.** **Todo lo leído viaja al motor** (la API del modelo es el canal de salida): S1 cubría «contenido de mis proyectos». La auditoría y la línea visible del turno son el contrapeso que no limita el acceso. La lista por nombre es un bloqueo, no una lista blanca: verificador independiente con sondas adversariales de rutas. Si el usuario quiere quitar la lista de secretos, es decisión suya (plan §7.6). `reviewDue` alto: la revisión nativa requiere su consentimiento.

---

## Cierre

- **Mapa de dependencias.** `P0-1 → P0-4 → P0-5` · `P1-1 → P1-2 → P1-3 → P1-4 → P1-5` · `P1-2 → P1-6` · `P2-1 → P2-2 → P2-3` · `P2-1 → P2-4` · `P2-3 y P2-4 → P2-5 → P2-6 → P2-7 → P2-8 → P2-9` · `P3-1 → P3-2 → P3-3 → P3-4` · `P3-5 → P3-6 → P3-7`.
- **Fuera de este plan** (se reabre solo con evidencia): misiones (F0–F3 del copiloto), W-01, E-13 si P0-2 lo exige, C-02 si el tope de `world.rs` empieza a estorbar.
- **Criterio para reabrir misiones:** el ledger de P1-5 muestra que Aether cambia decisiones, y cinco tareas manuales con `git worktree add` y `claude -p` midieron el costo real de revisión. Si no, no se construye.
- **Éxito = uso diario.** Aether vive en la bandeja, los avisos se sienten escasos y fiables, y **ningún recibo verde resulta falso**.
