# AETHER el Copiloto — tracker

**Objetivo:** convertir Aether en el copiloto residente descrito en `docs/aether-copilot-plan.md`: Radar → Correlaciona → Despacha, con evidencia verificable en cada paso.
**Fuente de verdad:** `docs/aether-copilot-plan.md` (versión 1.1). Este tracker no redefine requisitos: registra estado y evidencia.
**Runner backend:** `cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast`
**Runner UI:** `node --test ui/*.test.cjs` (línea base: 330 tests, 318 pasan, 12 saltados, 0 fallan)
**Regla:** un requisito solo pasa a `verificado` con las condiciones de la sección 0.3 del plan que le aplican (las que no aplican se escriben como `no aplica: <motivo>`). Un check sin evidencia es `en curso`, no `hecho`.

Estados posibles por requisito: `pendiente`, `en curso`, `bloqueado`, `verificado`, `recortado`.

## Estado por fase

| Fase | Nombre | Estado | Verificados | Evidencia | Riesgo principal |
|---|---|---|---|---|---|
| F0 | Decisiones con datos | pendiente | 0/12 | — | Worktrees o headless no viables en Windows |
| F1 | Misión mínima de punta a punta | pendiente | 0/53 | — | Verificación o integridad decorativas |
| F2 | Radar honesto y correlación | pendiente | 0/16 | — | Falsos positivos |
| F3 | Misión completa | pendiente | 0/19 | — | Cola y solapamientos sin evidencia |
| F4 | Merge en la app | pendiente | 0/6 | — | Tocar el árbol del usuario |
| F5 | Cuota y planificación | pendiente | 0/16 | — | Datos inventados |
| F6 | Recuperación y autonomía | pendiente | 0/20 | — | Reintentos ciegos |
| TR | Latencia del turno | pendiente | 0/4 | — | Objetivo ajustado para que pase |

Recortados o fusionados: 18 (ver al final). Total de IDs: 164 (146 activos).

## Decisiones (ADR)

| ID | Decisión | Estado | Resolución o recomendación | Se decide con |
|---|---|---|---|---|
| ADR-01 | Ubicación de los worktrees | decidida, por confirmar | Carpeta hermana `<repo-parent>/<repo-name>-worktrees/<slug>`, configurable | WKT-00..04 |
| ADR-02 | Agente de cada misión | abierta | El usuario elige, Aether sugiere; F1 soporta un solo harness | HDL-01..05 |
| ADR-03 | Allowlist de verificación | abierta | Fija por proyecto y confirmada por el usuario en F1; detección en F3 (VER-08) | Antes de F1 |
| ADR-04 | Merge con git o API | decidida | `git` local en F4; PR como opción futura | — |
| ADR-05 | Leases por glob o archivo | cancelada | Leases recortados; solapamientos con evidencia (OVL) | — |
| ADR-06 | Cuota estimada o solo reportada | abierta | — | Antes de F5 |
| ADR-07 | Autonomía por defecto | abierta | `assisted` o `manual` | Antes de F6 |
| ADR-08 | Nombre del binario y de la base | abierta | Mantener `agent-radar` o renombrar con migración | Antes de F1 |
| ADR-09 | Headless o interactivo | abierta | Headless por defecto, `Interactive` como opción por misión | HDL-01..05 |
| ADR-10 | Prevención de frontera por harness | abierta | `prevención` donde haya prueba, `solo detección` en el resto | HDL-03 |
| ADR-11 | `target/` de Cargo por worktree o compartido | abierta | Compartido por repo, fuera de ambos árboles | WKT-02 |

---

## F0 — Decisiones con datos

**Precondición de HDL:** lanzar un agente real requiere autorización explícita del usuario para cada harness. Sin ella, el requisito queda `bloqueado`.

### WKT — Viabilidad de worktrees

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| WKT-00 | Worktree en Windows en la ubicación de ADR-01, con espacios, rutas largas y git ≥ 2.38 | pendiente | — (git instalado: 2.52.0.windows.1) |
| WKT-01 | Commit base e identidad de git, documentado y probado | pendiente | — |
| WKT-02 | Coste de crear, construir, verificar y limpiar, con `target/` propio y compartido | pendiente | — |
| WKT-03 | Worktree en otra unidad o ruta restringida | pendiente | — |
| WKT-04 | Limpieza con archivos abiertos y estrategia de limpieza diferida | pendiente | — |
| WKT-05 | Inventario de lo que el worktree comparte con el repo | pendiente | — |

### HDL — Modo de ejecución del agente

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| HDL-01 | Inventario headless por harness en `docs/headless-agents.md` | pendiente | — |
| HDL-02 | Modo de permisos en headless y comportamiento ante un permiso no concedido | pendiente | — |
| HDL-03 | Prevención de frontera por invocación, por harness | pendiente | — |
| HDL-04 | Proceso sin PTY en el host persistente, en Job Object, que sobrevive al cierre de la UI | pendiente | — |
| HDL-05 | Diálogos de primera ejecución (confianza, login, actualización) | pendiente | Punto de partida: `deliver_later` ya detecta preguntas de este tipo en modo interactivo (`src-tauri/src/aether.rs`) |
| MET-05 | Arranque de agente hasta primera salida, headless e interactivo | pendiente | — |

**Puerta F0:** `docs/worktree-feasibility.md` y `docs/headless-agents.md` existen y están enlazados aquí; ADR-01, ADR-02, ADR-03, ADR-09, ADR-10 y ADR-11 decididos.

---

## F1 — Misión mínima de punta a punta

### MSN — Entidad, ciclo de vida y UI mínima

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MSN-01 | Tabla `missions` y versión de esquema (`PRAGMA user_version`) | pendiente | Punto de partida: `persistence.rs` no tiene versión de esquema (G-19) |
| MSN-02 | `mission_events` inmutable, en la misma transacción que el estado | pendiente | — |
| MSN-03 | Máquina de estados pura con la tabla completa de §4.2 | pendiente | — |
| MSN-04 | `mission_create` con validación | pendiente | — |
| MSN-05 | Cancelar desde cualquier estado no terminal salvo `review` | pendiente | — |
| MSN-06 | Reconciliación tras reinicio según §4.2 | pendiente | — |
| MSN-07 | Intención → misión `draft` con briefing propuesto | pendiente | — |
| MSN-10 | Estado derivado de evidencia (proceso, snapshot, checks, diff) | pendiente | — |
| MSN-20 | Panel de misiones mínimo | pendiente | — |
| MSN-23 | Estado vacío explicativo | pendiente | — |
| MSN-24 | Accesibilidad: texto por estado y `aria-live` | pendiente | — |

### WKT — Worktree y rama

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| WKT-10 | Worktree por misión en la ubicación de ADR-01, rama `aether/...` y baseline | pendiente | — |
| WKT-11 | Validación de repo y commit; aviso por cambios sin commitear | pendiente | — |
| WKT-12 | Slug seguro para Windows | pendiente | — |
| WKT-13 | Registro y limpieza con la estrategia de WKT-04 | pendiente | — |
| WKT-16 | Copy de aislamiento honesto, incluido el almacén git compartido | pendiente | — |

### BRF — Briefing

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| BRF-01 | `Briefing` versionado con validación | pendiente | — |
| BRF-02 | Al menos un criterio de aceptación verificable | pendiente | — |
| BRF-03 | Frontera de rutas validada contra el repo | pendiente | — |
| BRF-04 | Verificación declarada y en el allowlist de ADR-03 | pendiente | — |
| BRF-05 | Presupuesto; en F1 se aplica `max_duration_s` | pendiente | — |
| BRF-07 | Briefing visible y editable antes de lanzar, versionado | pendiente | — |
| BRF-08 | `AETHER.md` en el worktree, fuera de la entrega | pendiente | Punto de partida: la tarea de `start_agent` admite una línea de 800 caracteres como máximo (hueco G-04 del plan, §3.7) |

### DSP — Despacho sin bloqueo

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| DSP-01 | `mission_start` responde en < 500 ms | pendiente | — |
| DSP-02 | `mission://event` y `mission://output` | pendiente | — |
| DSP-03 | Primer acuse < 2 s | pendiente | — |
| DSP-05 | Ejecución vinculada a la misión y persistida | pendiente | — |
| DSP-07 | Cancelar termina el Job Object; asignación fallida visible | en curso | Punto de partida: Job Object por sesión (`src-tauri/src/terminal/host.rs`, asignación tras el arranque) y `term_kill` lo termina; falta test con proceso hijo y dejar de ocultar la asignación fallida (`Job::new().ok().filter(...)`) |
| DSP-08 | La terminal del usuario no se secuestra | pendiente | — |
| DSP-09 | Ejecución según ADR-09 a través del host persistente | pendiente | — |
| DSP-10 | Prevención de frontera donde HDL-03 la confirmó | pendiente | — |

### VER — Verificación independiente

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| VER-01 | Checks ejecutados por Aether sobre el snapshot | pendiente | — |
| VER-02 | Allowlist de comandos, sin shell libre | pendiente | — |
| VER-03 | Timeout por check | pendiente | — |
| VER-04 | Salida acotada y secretos redactados | pendiente | — |
| VER-05 | Estado `Unavailable` explícito | pendiente | — |
| VER-06 | Verificación reproducible (comando, commit, tree, duración) | pendiente | — |
| VER-09 | Snapshot con el agente detenido y Job Object vacío | pendiente | — |
| VER-10 | Integridad de la verificación (rutas tocadas y conteo de tests) | pendiente | — |

### REV — Revisión, frontera y entrega

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| REV-01 | `mission_diff` estructurado de `commit_base..snapshot` | pendiente | — |
| REV-02 | Frontera comprobada; la violación cierra la puerta | pendiente | — |
| REV-04 | Diff legible por fichero en la UI | pendiente | — |
| REV-05 | Archivos sensibles ocultos por defecto | pendiente | — |
| REV-06 | Resumen honesto, con el caso "tests modificados por el agente" | pendiente | — |
| REV-07 | Aceptación o rechazo registrados con su snapshot | pendiente | — |
| REV-08 | Entrega de rama sin merge ni cambios en el árbol del usuario | pendiente | — |
| REV-09 | Conflicto previsto con `git merge-tree --write-tree` | pendiente | — |
| MRG-06 | Rechazo con estado conocido | pendiente | — |

### ISO — Integridad del almacén git compartido

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| ISO-01 | Refs antes y después, con atribución | pendiente | — |
| ISO-02 | Árbol principal antes y después, con atribución | pendiente | — |
| ISO-03 | `AETHER.md` y `AETHER_REPORT.md` fuera de la entrega | pendiente | — |
| ISO-04 | Config y hooks antes y después | pendiente | — |

### MET — Medición de la misión

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MET-06 | Duraciones por estado derivadas de `mission_events` | pendiente | — |

**Puerta F1:** una misión real llega a `delivered` con todas sus transiciones en `mission_events`; check rojo → `failed`; frontera, hook o ref ajena atribuible cierran la puerta; tests modificados marcados; `AETHER.md` fuera de la rama; árbol y stash del usuario intactos; cancelar y reiniciar no mienten; **uso real**: al menos cinco misiones reales registradas aquí (resultado, motivo, integridad, duraciones).

### Uso real (registro de misiones de F1)

| # | Repo | Misión | Resultado | Integridad marcada | Duraciones (MET-06) | Notas |
|---|---|---|---|---|---|---|

---

## F2 — Radar honesto y correlación

### OBS / RAD — Radar honesto

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| OBS-01 | Inventario de adapters en `docs/adapters.md` contra el criterio del plan | en curso | Punto de partida: la matriz por capacidad existe (Fases 0–3 de `odd/tasks/aether-observation.md`); falta comprobar la columna "qué requiere del usuario" |
| OBS-03 | Alerta `AdapterSilent` con reloj simulado | pendiente | — |
| OBS-05 | Errores de lectura visibles, no sesiones vacías | pendiente | — |
| RAD-01 | Cobertura por harness en runtime, mundo y UI (absorbe OBS-02) | en curso | Punto de partida: `source_coverage` describe capacidades estáticas (`src-tauri/src/aether.rs`); falta estado vivo y UI |
| RAD-02 | Sesiones no observables declaradas | pendiente | — |
| RAD-03 | Sesión nueva en < 5 s | pendiente | — |
| RAD-04 | Estados `working`, `waiting_permission`, `idle`, `stalled`, `done`, `unknown` | pendiente | — |
| RAD-05 | `last_seen_at` y `stale` visible (absorbe OBS-04) | pendiente | — |
| RAD-06 | Alertas con sesión, proyecto, evidencia y acción | pendiente | — |
| RAD-07 | Silencio por sesión con caducidad | pendiente | — |

### COR — Correlación entre sesiones

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| COR-01 | Solapamiento de archivos entre sesiones con evidencia | pendiente | — |
| COR-03 | Subagente bloqueado visible | pendiente | — |
| COR-04 | Cuota sin progreso | pendiente | — |
| COR-05 | "Terminada sin verificar" marcado | pendiente | — |
| COR-06 | Cadena de evidencia en cada alerta | pendiente | — |
| COR-07 | Agrupación sin duplicados | pendiente | — |

**Puerta F2:** cobertura honesta con estado vivo; sesión nueva < 5 s; colisión con evidencia; `AdapterSilent` probado; `sin datos` donde no hay dato.

---

## F3 — Misión completa

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MSN-08 | Límite de misiones y cola visible (absorbe DSP-04) | pendiente | — |
| MSN-09 | Pausar y reanudar | pendiente | — |
| MSN-11 | `blocked` entra y sale con evidencia | pendiente | — |
| MSN-12 | Línea de tiempo de la misión, con rondas y enmiendas | pendiente | — |
| MSN-13 | Misiones en el modelo del mundo | pendiente | — |
| MSN-14 | Reintento como misión enlazada | pendiente | — |
| MSN-21 | Etiqueta `agente · misión` en la escena | en curso | Punto de partida: las sesiones usan `AetherIdentity.label` (`ui/app.js`, T7 `b6a2ef5`); falta la misión |
| BRF-06 | Contratos entre misiones o `[]` explícito | pendiente | — |
| DSP-06 | Escritura dirigida en misiones `Interactive` | pendiente | — |
| VER-07 | Re-verificación al cambiar el árbol | pendiente | — |
| VER-08 | Detección de comandos por ecosistema con confirmación | pendiente | — |
| REV-03 | Escalada de frontera auditada | pendiente | — |
| REV-10 | Ronda de corrección | pendiente | — |
| OVL-01 | Solapamiento declarado (aviso) | pendiente | — |
| OVL-02 | Solapamiento real con `git merge-tree` (absorbe COR-02) | pendiente | — |
| OVL-03 | Override auditado (absorbe LEA-07) | pendiente | — |
| OVL-04 | Alcance documentado (absorbe LEA-08) | pendiente | — |
| WKT-15 | Límite de disco antes de crear | pendiente | — |
| REC-08 | Reconciliación de worktrees y sesiones huérfanas (absorbe WKT-14) | pendiente | — |

**Puerta F3:** dos misiones a la vez y una en cola; pausa y reanudación; `blocked` con evidencia; ronda y reintento dentro del presupuesto; conflictos entre misiones con ficheros; huérfanos detectados.

---

## F4 — Merge en la app

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MRG-01 | Ninguna ruta mergea sin aprobación explícita | pendiente | — |
| MRG-02 | Previsualización con conflictos recalculados | pendiente | — |
| MRG-04 | Estrategia: merge commit o squash | pendiente | — |
| MRG-05 | Post-merge: estado, solapamientos, worktree, auditoría | pendiente | — |
| MRG-07 | Reversión ante merge fallido | pendiente | — |
| MRG-08 | Árbol destino limpio; merge sin árbol si la rama no está activa | pendiente | — |

**Puerta F4:** merge sin aprobación rechazado; árbol sucio rechazado sin tocar nada; previsualización sin efectos; reversión probada.

---

## F5 — Cuota y planificación

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| QTA-00 | Inventario de fuentes en `docs/usage-sources.md` | pendiente | — |
| QTA-01 | Muestras reales comparadas con la app oficial | pendiente | — |
| QTA-10 | Tabla `usage_samples` | pendiente | — |
| QTA-11 | Ingesta por proveedor sin escribir `0` al fallar | pendiente | — |
| QTA-12 | Uso en el modelo del mundo con fuente y confianza | en curso | Punto de partida: `WorldInput.quota` (`src-tauri/src/aether/world.rs`, T8 `2a3a1e4`) y test `quota_provider_reaches_the_world_and_missing_stays_sin_datos`; falta el resumen del histórico |
| QTA-13 | Cabecera sin recortes y con `sin datos` (absorbe QTA-02) | en curso | Punto de partida: `ui/usage-status.test.cjs` ("a quota reading names its source and confidence, and an absent agent is never zero"); falta G-17 (recorte `ANTIG…`), sin verificar en la app viva |
| QTA-14 | Consumo de Aether medido, separado y sumado (absorbe QTA-03) | pendiente | — |
| QTA-15 | Histórico por proveedor y ventana | pendiente | — |
| QTA-16 | Consumo por misión reportado por el harness | pendiente | — |
| QTA-20 | Burn rate con ≥ 3 muestras | pendiente | — |
| QTA-21 | Aviso previo con base del cálculo | pendiente | — |
| QTA-22 | Decisión del usuario registrada | pendiente | — |
| QTA-23 | Cola por cuota con motivo y previsión | pendiente | — |
| QTA-24 | Re-evaluación al resetear la ventana | pendiente | — |
| QTA-25 | Sin routing automático | pendiente | — |
| QTA-26 | Estimación por tipo de misión con confianza | pendiente | — |

**Puerta F5:** dato real o `sin datos`; pronóstico solo con base; el usuario decide; cabecera honesta.

---

## F6 — Recuperación y autonomía

### REC — Protocolo de fracaso

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| REC-01 | Catálogo de fallos en documento y enum | pendiente | — |
| REC-02 | Detector por fallo con evidencia y umbral | pendiente | — |
| REC-03 | Acción por fallo: reintentar, pausar, abortar, escalar | pendiente | — |
| REC-04 | Límite de reintentos y rondas por presupuesto | pendiente | — |
| REC-05 | Escalado con qué pasó, qué se intentó y opciones | pendiente | — |
| REC-06 | Presupuesto de interrupciones y agrupación | pendiente | — |
| REC-09 | Sin misiones `running` zombi | pendiente | — |
| REC-10 | Post-mortem por misión fallida | pendiente | — |

### AUT — Autonomía

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| AUT-01 | Niveles `manual`, `assisted`, `supervised`, `bounded` | pendiente | — |
| AUT-02 | Política visible con ejemplos | pendiente | — |
| AUT-03 | "Parar todo" completo y con copy exacto (absorbe MSN-22) | en curso | Punto de partida: copy sin "Jarvis" (T7 `b6a2ef5`) y test `a_per_turn_cancel_leaves_autonomy_on_while_parar_todo_still_switches_it_off_and_audits_it` (`src-tauri/src/aether/tests.rs`); falta parar misiones |
| AUT-04 | Confirmaciones que caducan se explican y se repiten | pendiente | — |
| AUT-05 | Frase de peligro también en `bounded` | pendiente | — |
| AUT-06 | Auditoría de cada decisión automática | pendiente | — |
| AUT-07 | Revocación en < 1 s | pendiente | — |

### MEM — Memoria de misión

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MEM-01 | Aprendizajes estructurados por proyecto | pendiente | — |
| MEM-02 | Reutilización en briefings nuevos | pendiente | — |
| MEM-03 | Sin prompts, respuestas ni contenido de archivos | pendiente | — |
| MEM-04 | Borrado por proyecto y por misión | en curso | Punto de partida: la memoria de proyecto se borra por proyecto (`memory_forget_project`, T9 `d3658f9`); falta la de misiones |
| MEM-05 | Memoria visible para el usuario | en curso | Punto de partida: memoria de proyecto visible (`memory_projects`, T9); falta la de misiones |

**Puerta F6:** todo fallo con detector y acción; "Parar todo" completo; autonomía con niveles, freno y auditoría; memoria útil y borrable.

---

## TR — Latencia del turno de AETHER

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MET-01 | Métricas de turno: primer feedback, primer token, primera herramienta, fin | pendiente | — |
| MET-02 | Separar por modelo, sesiones y tamaño de historial | pendiente | — |
| MET-03 | Primer acuse < 2 s p95 con ≤ 10 sesiones | pendiente | — |
| MET-04 | Coste de reconstruir el mundo (duración y caracteres) | pendiente | — |

---

## Recortados y fusionados

| ID | Estado | Ahora | Motivo |
|---|---|---|---|
| OBS-02 | recortado | Fusionado en RAD-01 | Mismo requisito |
| OBS-04 | recortado | Fusionado en RAD-05 | Mismo requisito |
| QTA-02 | recortado | Fusionado en QTA-13 | Parte de la UI de uso |
| QTA-03 | recortado | Fusionado en QTA-14 | Mismo requisito |
| MSN-22 | recortado | Fusionado en AUT-03 | Mismo requisito; la parte "Jarvis" ya resuelta en T7 |
| DSP-04 | recortado | Fusionado en MSN-08 | Mismo requisito |
| WKT-14 | recortado | Fusionado en REC-08 | Un único paso de reconciliación |
| MRG-03 | recortado | Sustituido por REV-09 | `git merge --no-commit` toca el árbol y el índice del usuario |
| COR-02 | recortado | Fusionado en OVL-02 | Parte `Touched` de OVL-02 |
| REC-07 | recortado | Fusionado en DSP-07 | Mismo requisito |
| LEA-01 | recortado | — | Sin leases no hay `path_leases`; existe `mission_overlaps` |
| LEA-02 | recortado | Cubierto por OVL-01 | No se reserva nada |
| LEA-03 | recortado | — | Encolar por solapamiento declarado serializa sin evidencia |
| LEA-04 | recortado | — | Sin reservas no hay TTL |
| LEA-05 | recortado | Cubierto por MRG-05 | Cerrar solapamientos al integrar |
| LEA-06 | recortado | — | Sin reservas no hay deadlock |
| LEA-07 | recortado | Fusionado en OVL-03 | Override auditado |
| LEA-08 | recortado | Fusionado en OVL-04 | Alcance documentado |

---

## Log

- L1 (2026-11-04): creado el tracker a partir de `docs/aether-copilot-plan.md` (137 requisitos, 7 fases). Nada implementado todavía; F0 es la siguiente acción.
- L2: petición del usuario, literal: "da lo mismo el tema de los dias, quita por completo referencias a tiempo. pero aplica las correciones al plan, quiero que me dejes todo documentado para luego poder implementarlo. Documenta primero."
- L3: aplicada la revisión de diseño (plan 1.1, §14). Se eliminaron todas las estimaciones de tiempo. Nuevo orden: F0 decisiones → F1 misión mínima de punta a punta → F2 radar → F3 misión completa → F4 merge → F5 cuota → F6 recuperación, más la pista TR. Se corrigió la máquina de estados (`paused`, `delivered`, cancelación, reintento, ronda, fin por código de salida). Se añadieron snapshot e integridad (VER-09, VER-10, ISO-01..04), headless (HDL-01..05, DSP-09) y prevención de frontera (DSP-10). REV-09 sustituye a MRG-03. Los leases pasan a solapamientos (OVL). Se fusionaron los duplicados. §3 se verificó contra el código. 27 IDs nuevos; 18 recortados o fusionados; ningún ID borrado. Solo documentación: no se tocó código.
- L4: siguiente acción: F0. Antes de HDL-01..05 hace falta la autorización del usuario para lanzar cada harness real.
