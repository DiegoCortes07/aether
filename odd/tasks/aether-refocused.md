# AETHER hoja de ruta reenfocada: observar y verificar, no despachar
Plan: `docs/aether-refocused-roadmap.md` (v1.0, copia byte a byte del documento aprobado por el usuario el 2026-11-05). Worktree: `C:/Users/diego/agent-radar-worktrees/aether-superagent`, rama `feat/aether-superagent` (HEAD de arranque `bb2dd54`). Espejo Engram: `odd/aether-refocused/tasks`. Sustituye el orden E → I → G → C → W de `odd/tasks/aether-superagent.md`. Entrega: PRs apilados a `main` (solo ramas locales `slice/*` hasta que el usuario ordene el push). Runners: `cargo test` (src-tauri), `npm test`, `npm run smoke:app`.
Base antes de esta hoja de ruta: Rust 806 passed / 2 ignored, Node 442 passed / 12 skipped (L50). Con C-01a sin commit: Rust 852 passed / 2 ignored, Node 442 / 12 (job-90).

## Specs
- S1 "No quiero un despachador masivo de worktrees que me sature la atención revisando diffs interminables."
- S2 "Quiero blindar el verdadero foso: **Radar pasivo neutral + Verificador ciego independiente (`verify-any-session`) + Residencia en segundo plano (System Tray) + Chat contextual.**"
- S3 "Quiero podar de inmediato la sobreingeniería: eliminar el merge en la app (F4), diferir la predicción compleja de cuotas (F5), cancelar el crawler continuo de disco (C-07 en bucle) y posponer la autonomía abstracta (F6)."
- S4 "Notificaciones nativas del sistema operativo solo para los 3 eventos críticos": agente bloqueado requiriendo permiso/input · agente finalizado con veredicto de verificación · alerta roja: agente en bucle o quemando cuota.
- S5 "Ajustar C-08 (lectura de proyectos) para blindar la lista dorada de secretos (`.claude`, `.gemini`, `appdata`, etc.) y hacer que la ficha de proyecto se consulte bajo demanda (perezosa) y no con un crawler permanente."
- Decisiones del usuario (L1, sección 4; no son palabras de la hoja de ruta): D1 se mantiene `world.rs:14` en 9.000 caracteres y C-02 queda recortado; D2 C-08 puede ir antes de W-02 solo con el invariante de P3-7; D3 `scan_projects` solo a petición; autostart desactivado por defecto; aprobadas las tareas añadidas P0-5, P1-5 y P1-6.
- Reglas de ejecución obligatorias: §0.3 del plan (solo el worktree, orden estricto, test primero, unidad ≈ 400 líneas, comandos pesados en segundo plano del padre, componente real, honestidad de datos, el usuario autoriza API real/push/PR/revisión nativa).

## Tasks
Formato: ID (S#) objetivo — ruta — estado — commit. Rutas: `inline` = el padre; `worker` = gentle-ai-worker (solo edición, el padre corre cargo/npm); `verifier` = gentle-ai-verify independiente cuando hay `Risk` numerado.
- P0-1 (S2) Cerrar C-01a `aether::project_card` (Risk 2) — worker + verifier — done / verified (3 pasadas independientes; el enlace simbólico de archivo no se pudo ejecutar, ver L3) — commit d571d59
- P0-2 (S2) Humo real de DeepSeek `live_deepseek_smoke` (Risk none, API real autorizada ≤ 10 peticiones, `max_tokens` ≤ 200) — worker (prueba) + padre (ejecución) — done: p50 1.184 ms, p95 1.389 ms, 10/10, E-13 `recortado` (ver L3) — commit 9ce1434
- P0-3 (S2) `npm run smoke:app`, app compilada con el digest vivo (Risk none) — worker (script) + padre — blocked: el puerto ya está libre, pero lanzar el exe real haría llamadas reales a internet con la clave real del usuario (ver L5); decisión del usuario pendiente; NO se escribió el script — commit pendiente
- P0-4 (S1) Troceado local en ramas `slice/*` con `cherry-pick -x` (Risk none) — inline — done: 12 ramas sin conflictos, `git diff --exit-code HEAD slice/c1` = 0, puntas compiladas, suites completas en E3/I3/I6/G2/C1 (ver L4) — commit n/a (ramas locales; alineación de docs 75694f5)
- P0-5 (S2) Sanear documentación mínima (Risk none) — worker (docs) + inline — done salvo `odd/tasks/aether-copilot.md` (no existe en el worktree; ver L4) — commit 9fa351f
- P1-1 (S2) Bandeja y cerrar-a-bandeja (Risk 4, 5) — worker + verifier — pending (Puerta 0) — commit pendiente
- P1-2 (S2, S4) Notificador nativo, infraestructura (Risk 2, 5) — worker + verifier — pending — commit pendiente
- P1-3 (S4) Los tres eventos críticos (Risk 2) — worker + verifier — pending — commit pendiente
- P1-4 (S2) Resumen «Mientras no estabas» (Risk none) — worker — pending — commit pendiente
- P1-5 (S1) Ledger «me sirvió» (Risk none) — worker — pending — commit pendiente
- P1-6 (S2) CSP estricta y capacidades fijadas (Risk 2) — worker + verifier — pending — commit pendiente
- P2-1 (S2) Fin de turno y línea base (Risk 4) — worker + verifier — pending (Puerta 1) — commit pendiente
- P2-2 (S2) Snapshot silencioso (Risk 2, 3) — worker + verifier — pending — commit pendiente
- P2-3 (S2) Ejecutor de checks acotado (Risk 2, 4) — worker + verifier — pending — commit pendiente
- P2-4 (S2) Integridad del recibo (Risk 2) — worker + verifier — pending — commit pendiente
- P2-5 (S2) Almacén de recibos (Risk 2) — worker + verifier — pending — commit pendiente
- P2-6 (S2) Orquestador y confirmación por proyecto (Risk 2, 4) — worker + verifier — pending — commit pendiente
- P2-7 (S2) Recibo en la UI y herramienta de lectura (Risk 2) — worker + verifier — pending — commit pendiente
- P2-8 (S4) Aviso «terminó» con veredicto (Risk none) — worker — pending — commit pendiente
- P2-9 (S2) Validación independiente y adversarial (Risk 2, 4) — verifier — pending — commit pendiente
- P3-1 (S2) Digest × Gentle Shell / Pi (Risk 2, 4) — worker + verifier — pending (Puerta 2) — commit pendiente
- P3-2 (S2) Digest × OpenCode (Risk 2, 4) — worker + verifier — pending — commit pendiente
- P3-3 (S2) Digest × Antigravity (Risk 2, 4) — worker + verifier — pending — commit pendiente
- P3-4 (S2) Cobertura del digest visible (Risk 3) — worker + verifier — pending — commit pendiente
- P3-5 (S5) Lista dorada de secretos, C-08a (Risk 2, 3) — worker + verifier — pending (Puerta 2) — commit pendiente
- P3-6 (S3, S5) Ficha de proyecto bajo demanda (Risk 2) — worker + verifier — pending — commit pendiente
- P3-7 (S5) Levantar el confinamiento de lectura, C-08b (Risk 2, 3) — worker + verifier — pending — commit pendiente

## Log
- L1 (mensaje original del usuario, literal)
  > Cambio de plan, aprobado por mí (Diego). Léelo completo antes de actuar.
  >
  > ## 1. Qué cambia
  > Tras una auditoría estratégica aprobé una hoja de ruta reenfocada: AETHER gana observando y verificando, no despachando. El plan vigente es `C:\Users\diego\agent-radar\docs\aether-refocused-roadmap.md`. Está en el checkout principal, sin commit: léelo desde esa ruta, solo lectura (es la única excepción a "no tocar el checkout principal"; no edites nada allí). Sustituye el orden E → I → G → C → W y los puntos de control de tu prompt anterior. Las reglas de su §0.3 son obligatorias. El resto de tu prompt anterior sigue vigente (idiomas, rojo→verde, mutación, línea `Risk:`, "no `git add .`", trampas de Windows, cuándo detenerte), con las excepciones de la sección 4.
  >
  > ## 2. Primero, en este orden
  > 1. Lee el documento entero.
  > 2. Comprueba el estado real de `C:\Users\diego\agent-radar-worktrees\aether-superagent`. Espero: HEAD `bb2dd54`, 43 commits sobre `origin/main`, `src-tauri/src/aether/project_card.rs` y `project_card/` sin commit, `aether.rs` modificado. Línea base registrada (L50, antes de C-01a): Rust 806 + 2 ignoradas, Node 442 + 12 omitidas; con C-01a el total de Rust sube, anota el número real.
  > 3. Acuse corto (máx. 8 líneas): qué encontraste, discrepancias con el documento y confirmación del orden. Después sigue sin esperar respuesta, salvo discrepancia bloqueante.
  > 4. Copia el documento byte a byte a `docs/aether-refocused-roadmap.md` del worktree y crea `odd/tasks/aether-refocused.md` según ODD (Specs = §0.1 literal; Tasks = P0-1 … P3-7; Log L1 = este mensaje literal) con su espejo Engram `odd/aether-refocused/tasks`. Commit docs-only (documentación pasiva: sin suites), añadiendo los archivos por nombre.
  >
  > ## 3. Alcance de esta orden
  > Ejecuta solo el **Paso 0 (P0-1 … P0-5)**, en orden, y **detente en la Puerta 0**. No empieces el Paso 1 sin que yo lo diga: cada Puerta pide mi visto bueno. P0-1 va primero: termina la verificación T5a de C-01a y déjalo commiteado; el troceado exige el árbol limpio.
  >
  > ## 4. Decisiones y autorizaciones
  > Decisiones tomadas (aprobé las propuestas de §0.5): D1 se mantiene `world.rs:14` en 9.000 caracteres y C-02 queda recortado; D2 C-08 puede ir antes de W-02 solo con el invariante de P3-7; D3 `scan_projects` solo a petición; autostart desactivado por defecto; aprobadas las tareas añadidas P0-5, P1-5 y P1-6.
  >
  > Autorizaciones explícitas (solo estas; lo demás sigue prohibido):
  > - **P0-2, excepción a la regla 3.2 de tu prompt anterior:** hasta 10 peticiones reales a la API de DeepSeek, solo con `live_deepseek_smoke` (`#[ignore]`, `AETHER_LIVE_DEEPSEEK=1`) y `max_tokens ≤ 200`. La clave la lee el programa por el acceso existente de `deepseek_balance.rs` (Administrador de credenciales): tú no la buscas, no la imprimes ni la copias a ningún archivo, y nunca imprimas cabeceras ni el cuerpo de la petición. Umbrales: p50 ≤ 2,0 s y p95 ≤ 4,0 s ⇒ E-13 pasa a `recortado`; si no se cumplen, no construyas E-13: informa los números. Si tu contrato de worker te impide la llamada real, no lo eludas: dame el comando exacto para correrlo yo y pega la salida.
  > - **Crates del Paso 1 (más adelante):** cuando te dé luz verde al Paso 1 queda autorizada una única descarga de `tauri-plugin-single-instance`, `tauri-plugin-notification` y `tauri-plugin-autostart`, y habilitar la feature `tray-icon` de `tauri`. No antes.
  >
  > Siguen prohibidos sin mi orden: `git push`, PR, merge, `reset --hard`, `rebase -i`, borrar ramas o reescribir historia (P0-4 solo crea ramas locales `slice/*` con `cherry-pick -x`); iniciar revisión nativa de G1/G2 (no he dado consentimiento: si `assess` marca `reviewDue`, regístralo y espera); tocar `target/release-build`; cualquier otra llamada real a modelos o a internet.
  >
  > ## 5. Conflictos conocidos con tu prompt anterior
  > - Regla 3.8 (no implementar el Plan Copiloto): sigue vigente. `verify-any-session` (Paso 2) no es ese plan: no usa worktrees, headless ni briefing.
  > - Regla 3.9 y §1.2 del plan (AETHER no tiene shell propio): desde el Paso 2 la aplicación (no el modelo) ejecuta el check que yo confirme por proyecto, porque lo pedí. Ninguna herramienta del modelo ejecuta nada; `verify_config_set` y `verify_run_now` son comandos de la ventana. Lo reconfirmaré al abrir la Puerta 1.
  > - Si el plan y el código real se contradicen, detente e infórmalo: no elijas por mí.
  >
  > ## 6. Detente antes de la Puerta 0 si
  > - un `cherry-pick` de P0-4 entra en conflicto (no lo resuelvas a ciegas);
  > - el puerto `127.0.0.1:47821` está ocupado porque tengo Aether abierto: pídeme cerrarlo, no lo mates (el permiso de cierre forzado cubre solo actualizar el exe de escritorio);
  > - un test que antes pasaba falla y no entiendes por qué.
  >
  > ## 7. Informe de la Puerta 0
  > En español, corto y verificable: 1) Hecho: P0-1 … P0-5 con su commit. 2) Comprobado: suites antes y después y `npm run smoke:app` (PASS / FAIL / Unavailable). 3) Números de P0-2: p50 y p95, uso de caché y veredicto sobre E-13. 4) Tabla de slices con `git diff --shortstat` por slice y el resultado de `git diff --exit-code HEAD slice/c1`. 5) No verificado, fallos y saltados, tal cual. 6) `Risk:` de cada cambio. 7) Decisiones que necesitas de mí, con tu recomendación (orden de push, consentimiento de revisión nativa de G1/G2).
- L2 (estado de arranque verificado, 2026-11-05) El documento se leyó entero desde el checkout principal (solo lectura) y se copió byte a byte (`cmp` idéntico). Estado real del worktree: HEAD `bb2dd54`, rama `feat/aether-superagent`, 43 commits sobre `origin/main`, diff de árbol 100 archivos +10.933/−49, `src-tauri/src/aether/project_card.rs` y `project_card/` sin commit, `aether.rs` modificado: coincide con el documento. Línea base con C-01a: Rust 852 passed / 2 ignored (sube desde 806 por las 46 pruebas de C-01a), Node 442 / 12 skipped. Discrepancia: el puerto 127.0.0.1:47821 lo tiene `agent-radar.exe` PID 49856 (el Aether del usuario, abierto); bloquea solo P0-3, que se detendrá antes de la Puerta 0 pidiendo al usuario que lo cierre (no se mata). El orden se confirma: arranque docs → P0-1 → P0-2 → P0-3 (bloqueada) → P0-4 → P0-5 → Puerta 0.
- L3 (P0-1 y P0-2, 2026-11-05) P0-1: `aether::project_card` commiteado (d571d59, 55 pruebas, 20 mutaciones válidas atrapadas y restauradas). La verificación T5a halló un bloqueo real (`read_capped` seguía enlaces simbólicos), corregido con `symlink_metadata`; además `name`/`path`/`branch` no se redactaban (redact solo reconoce un secreto si abre el token: `feat/sk-…` se escapaba) y el parser TOML inventaba dependencias con valores de varias líneas. Dos re-chequeos independientes sin bloqueos (1.320 entradas × 165 formas de secreto sin regresión; parser sin pánico, ≤ 43 ms). NO ejecutado: un enlace simbólico de ARCHIVO (error 1314: sin privilegio); la prueba se omite sin él y su mutación sobrevive a propósito; se cubrió con lectura de código y una prueba con junction. Límites documentados: formas de secreto que `redact` no cubre (ya29., SG., líneas partidas), segmentos finales largos con dígitos ahora se enmascaran, una línea `[1]` dentro de un array TOML termina la tabla, TOCTOU entre comprobar y abrir exige escritura en la carpeta. P0-2 (autorizado por el usuario: ≤ 10 peticiones reales, `max_tokens` ≤ 200, solo `live_deepseek_smoke`): UNA ejecución, 10 peticiones, 10/10 correctas (HTTP 200, JSON con `say`, sin `reasoning_content`, petición sin `tools`); latencias 971–1.389 ms; **p50 1.184 ms, p95 1.389 ms** ⇒ cumple la regla (p50 ≤ 2,0 s y p95 ≤ 4,0 s) ⇒ **E-13 pasa a `recortado`**. Uso: caché 0 aciertos / 1.610 fallos / 303 tokens de salida (la caché NO se observó: 161 tokens de entrada por turno y 10 turnos en 12 s). Límites de la medición: prompt corto (no el contexto real de AETHER, de miles de tokens), sin streaming, sin `thinking`; `request_body` fija `max_tokens` 4096 y la prueba lo baja a 200, de modo que no mide la petición de producción tal cual. La clave salió solo del Administrador de credenciales y nunca se imprimió. Nota de proceso: el aviso `reviewDue` de G1/G2 sigue sin atender (sin consentimiento del usuario).
- L4 (P0-4 y P0-5, 2026-11-05) Troceado local en ramas apiladas `slice/*`, creadas desde `origin/main` (tip `a3399e6`, fusión del PR #15) con `git cherry-pick -x`: 12 ramas, CERO conflictos, sin push ni PR. Hallazgo: `origin/main` había avanzado respecto a la base de esta rama (los PRs #9..#15 ya fusionados), y 3 documentos (`docs/adapters.md`, `odd/tasks/aether-experience.md`, `odd/tasks/aether-observation.md`) tenían aquí borradores antiguos de líneas que `main` ya trae en su versión final; el código era idéntico. Para que `git diff --exit-code HEAD slice/c1` diera 0 se añadió el commit aditivo `75694f5` (docs, copia del contenido de `origin/main`; sin reescribir historia) y no se lleva a `c1` porque `c1` ya parte de `main`. Resultado: `git diff --exit-code HEAD slice/c1` sale 0 (también tras P0-5). Compilación: `cargo check --offline --tests` en las 12 puntas (0 errores); suites completas en E3 (Rust 593 / Node 441+12), I3 (650 / 442+12), I6 (720 / 442+12), G2 (806 / 442+12) y C1 (864+3 ignoradas / 442+12), 0 fallos.

  | Slice | Commits (SHAs de `feat/…`) | `git diff --shortstat` frente al slice anterior | Motivo de `size:exception` |
  |---|---|---|---|
  | `slice/e1` | 23644e6, e796526 | 5 archivos, +601/−1 | Plan + proveedor DeepSeek, una unidad con sus pruebas |
  | `slice/e2` | 087a95d | 10 archivos, +656/−11 | Ajuste de motor y respaldo: lógica + pruebas + UI mínima inseparables |
  | `slice/e3` | 283d066, 9b3d96b, 729acef | 10 archivos, +622/−26 | UI del selector + registros de documentación |
  | `slice/i1` | bee672c, 68e4f95, 369c74e, 811a710 | 62 archivos, +2607/−2 | Corpus real capturado (≈2.100 líneas de fixtures) + destilador |
  | `slice/i2` | 585cf68 | 5 archivos, +484/−2 | Extracción estructurada (sin excepción real, ≈480 líneas) |
  | `slice/i3` | e129649, 6002f72 | 7 archivos, +760/−13 | Almacén enmascarado y acotado, con sus pruebas |
  | `slice/i4` | dadd88d, 03e6e85 | 9 archivos, +1145/−4 | Núcleo de alimentación incremental, con lector real |
  | `slice/i5` | cd1bba7, 0711b6c | 10 archivos, +1497/−8 | Hilo de fondo: planificación, cursor y cierre |
  | `slice/i6` | 6cb3f49, 92ddbc0, c8eb5da, 375deb7 | 5 archivos, +736/−11 | Consultas locales + herramientas del modelo |
  | `slice/g1` | f7bcc8f, ad639b7 | 6 archivos, +603/−8 | Clasificador de comandos (G-03), ≈460 líneas son pruebas |
  | `slice/g2` | 0777a7d, dea4b2c | 5 archivos, +1252/−3 | Filtro de salida y auditoría (G-05/G-06), ≈840 líneas son pruebas |
  | `slice/c1` | bb2dd54, 8fdc82f, d571d59, 9ce1434, ab87597, 9fa351f | 11 archivos, +1716/−4 | Hoja de ruta + tracker (docs), ficha de proyecto C-01a (≈1.100 con pruebas), humo real DeepSeek, limpieza de docs. Recomendación: partir en C1a (docs), C1b (ficha) y C1c (humo) si se prefiere revisión más fina |

  Total frente a `origin/main`: 104 archivos, +12.633/−47. Cuerpos de PR (resumen · evidencia):
  - E1 · Plan del motor seleccionable + `DeepseekProvider` (petición sin `tools`, sin razonamiento, errores en frases fijas). Evidencia: 16 pruebas en rojo→verde, 7 mutaciones atrapadas; medición real en P0-2 (C1): 10/10, p50 1.184 ms, p95 1.389 ms.
  - E2 · Ajuste de motor (`auto`/`deepseek`/`agy`), respaldo de un solo salto y límite de entrada. Evidencia: Rust 645 en su momento; mutaciones atrapadas; el turno anuncia cada salto.
  - E3 · Selector en Ajustes, indicador del motor y gasto propio; registros de la Fase E. Evidencia: Node 441+12, Rust 593 en la punta (E3 sin la Fase I).
  - I1 · Corpus auténtico de salidas de herramientas y destilador con benchmark de tokens (Cargo 99,51 %, npm 98,17 %, Node 74,78 %, Node repetido 98,72 %, Git 98,18 %; 100 % de errores sembrados conservados). Evidencia: pruebas del corpus y mutaciones.
  - I2 · Extracción estructurada de evidencia sin códigos de salida inferidos. Evidencia: 19 pruebas, 6 mutaciones, revisión nativa aprobada en su día.
  - I3 · Almacén SQLite enmascarado y acotado (`agent_digest`), borrado con «Borrar la memoria local». Evidencia: 18 pruebas, comprobación independiente de disco/UUID.
  - I4 · Alimentación incremental desde transcripciones filtradas (Claude y Codex) con el lector real. Evidencia: 28 pruebas, verificador independiente PASS, corrección del lector a mitad de línea.
  - I5 · Hilo de fondo con planificación, límite de ritmo, cierre limpio y cobertura veraz. Evidencia: verificador PASS (cursor/planificador/hilo/privacidad); NO probado dentro de la app compilada (P0-3 pendiente).
  - I6 · Consultas locales y herramientas `agent_status`/`last_failure` con la valla I-07. Evidencia: latencia p95 281–474 µs en 10.000 filas, 9 mutaciones, verificador 6/6.
  - G1 · `policy::danger` rechaza o pide confirmación para texto que ejecutaría código no visto, y `content_danger` separado para no romper el escaneo del primer push. Evidencia: 25 mutaciones, 3 pasadas independientes. `reviewDue` alto SIN revisión nativa (falta consentimiento del usuario).
  - G2 · Módulo puro `aether::egress` (solo en pruebas hasta W-02) con filtro de salida y filas de auditoría. Evidencia: 63 pruebas, 31 mutaciones, 4 pasadas independientes con ≈1,25 M de URLs frente al analizador WHATWG. `reviewDue` alto SIN revisión nativa (falta consentimiento).
  - C1 · Ver la fila de la tabla. Evidencia: 55 pruebas de la ficha, 20 mutaciones (la del enlace simbólico de archivo no se pudo ejecutar: sin privilegio), 3 pasadas independientes; humo real de DeepSeek; README ya no afirma «100 % Local».

  Pendiente de decisión del usuario: orden de push y apertura de PRs (T3b sigue a tu decisión); consentimiento para la revisión nativa de G1/G2; qué hacer con `odd/tasks/aether-copilot.md` (existe solo sin seguimiento en el checkout principal y P0-5 pedía encabezarlo; no se tocó); cerrar tu Aether (PID 49856) para ejecutar P0-3.
- L5 (P0-3 bloqueada por seguridad, 2026-11-05) Al empezar P0-3 el puerto 127.0.0.1:47821 lo tenía `agent-radar.exe` PID 49856 (el Aether del usuario); más tarde el proceso ya no existía y el puerto quedó libre (no se mató nada). Antes de lanzar el exe real con un perfil sintético se revisó qué hace al arrancar y NO es seguro con la autorización vigente: (1) `ui/app.js:1331` llama a `get_deepseek_balance` al abrir la ventana y cada 60 s (`:4117`), y `Service::report` (`deepseek_balance.rs`) hace una petición HTTPS real a `api.deepseek.com` con la clave guardada en el Administrador de credenciales, que es por usuario de Windows y no depende de `USERPROFILE`/`LOCALAPPDATA` sintéticos; (2) `lib.rs` arranca `codex_usage` (lanza `codex app-server` con el login del usuario), `agy_usage` y `opencode_usage` (ejecutan sus CLI). La autorización del usuario (L1 §4) prohíbe cualquier llamada real a modelos o internet fuera de `live_deepseek_smoke`, y P0-3 dice que si el humo exige cambiar producción se abre tarea aparte. Opciones para el usuario: (a) tarea P0-3b: un interruptor `AETHER_OFFLINE=1` en `lib.rs` que desactive saldo, uso por CLI y sondeos externos, con prueba primero (recomendada: el humo queda determinista y seguro para siempre; cambia producción, Risk 5); (b) autorizar explícitamente esas llamadas una vez (un GET de saldo con su clave y el arranque de sus CLI), sin cambiar producción; (c) dejar P0-3 como `Unavailable` y confiar en las pruebas con fakes y el lector real (riesgo: el hilo del digest sigue sin probarse en el binario).
- L6 (decisiones del usuario al cerrar la Puerta 0, 2026-11-05, literal) "Aprobado el informe de la Puerta 0. Excelente trabajo de detección con P0-3. Mis decisiones para cerrar la Puerta 0: 1. P0-3: Elijo la Opción (a). Implementa la tarea P0-3b agregando el interruptor AETHER_OFFLINE=1 en lib.rs (con su test correspondiente) para silenciar la consulta periódica de saldo y el arranque de CLIs externos durante la prueba de humo. Luego ejecuta npm run smoke:app. 2. Orden de PRs: Aprobado el orden propuesto (e1 → e2 → e3 ...). Mantén todo en local por ahora, sin hacer git push. 3. Revisión nativa de G1 y G2: Doy mi consentimiento explícito para ejecutar la revisión nativa sobre slice/g1 y slice/g2. 4. aether-copilot.md: Déjalo estar por ahora, no es bloqueante. 5. DeepSeek E-13: No repetir la prueba; E-13 queda definitivamente recortado." Efectos: P0-3b queda autorizada (cambia producción en lib.rs, solo el interruptor y su prueba; Risk 5); la revisión nativa de `slice/g1` y `slice/g2` queda autorizada, pero el sobre de consentimiento de cada inicio se reenvía al usuario tal cual (el consentimiento general no responde por él); E-13 pasa de `recortado` a definitivo; `odd/tasks/aether-copilot.md` queda fuera de alcance.
