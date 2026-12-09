# Auditoría E2E del chat de AETHER

Fecha: 2026-12-08  
Rama de auditoría: `aether/probar-chat-aether-3985fe` (sin modificaciones al código de producción de AETHER)  
Objetivo: Probar el chat de AETHER de punta a punta y reportar con evidencia observada qué funciona y qué falla en cuatro flujos: (1) consulta de sesiones y agentes, (2) despacho de misiones, (3) merge limpio de worktrees a `main`, y (4) resolución de conflictos reales mediante subagente y evaluación exacta de su handoff.

---

## 1. Metodología, entorno y aislamiento

Para ejecutar el motor real de chat de AETHER sin alterar código de producción ni tocar `main` ni las misiones reales (`arreglar-lanzamiento-opencode`, `etiqueta-agentes-despachados`), se construyó un harness Rust temporal en directorio de scratch enlazando `agent_radar_lib` directamente desde `src-tauri`:

- **Motor de chat**: `Aether::new(...)` + `Aether::say(...)` con `Memory::open_in_memory()`, `AutonomySettings::default()`, `SystemRunner` real y `HandoffStore::default_system()` real.
- **Proveedor LLM real**: `ClaudeProvider::detect()` con modelo `claude-sonnet-5-5` (`readiness: Ok(())`).
- **Host de terminales aislado**: `TerminalClient` apuntando a `C:\Users\diego\Aether\src-tauri\target\release\aether-tui.exe` con `base_dir` temporal, sin interferir con el host de terminales activo del usuario. Programas detectados: `gentle-shell`, `claude`, `codex`, `opencode`, `agy`, `shell` (todos disponibles).
- **Raíces registradas en memoria**: `C:\Users\diego\Aether` (solo lectura para el Flujo 1) y el repositorio desechable `C:\Users\diego\Aether-chat-e2e-lab` (para los Flujos 2, 3 y 4).
  - *Nota técnica observada*: AETHER rechaza repositorios Git ubicados bajo `AppData` (`%TEMP%`), por lo que el laboratorio se creó fuera de `AppData` en `C:\Users\diego\Aether-chat-e2e-lab`.
- **Estructura del repositorio de laboratorio (`C:\Users\diego\Aether-chat-e2e-lab`)**:
  - `.aether/project.json` con `base: "main"`, `integrate.strategy: "merge"`, `verify.quick: [{ "run": "node test.js" }]`, `verify.full: [{ "run": "node test.js" }]`.
  - `src/config.js` base (`main` en `55004db`): `serviceName: "lab-app"`, `timeoutMs: 3000`, `retries: 1`.
  - `test.js`: valida `serviceName === "lab-app"`, `timeoutMs >= 1000`, `retries >= 1`.
  - Worktree 1 — `aether/ajustar-timeout-111111` (`c8ab4c2`): modifica `src/config.js` (`timeoutMs: 5000`, añade `greeting: "hola"`). Merge limpio contra `main`.
  - Worktree 2 — `aether/subir-reintentos-222222` (`6b8892b`): modifica las mismas líneas de `src/config.js` desde el mismo commit base (`timeoutMs: 8000`, `retries: 4`, añade `backoffMs: 250`). Provoca conflicto real contra `main` una vez integrada la rama 1.

---

## 2. Tabla resumen por flujo

| Flujo | Qué se pidió | Qué hizo AETHER | Veredicto | Evidencia |
|---|---|---|---|---|
| **1. Sesiones y agentes** | Consultar sesiones y agentes activos/recientes en `C:/Users/diego/Aether` (en especial `arreglar-lanzamiento-opencode` y `etiqueta-agentes-despachados`) y qué entregó cada uno. | Ejecutó `git log/status/diff`, `search`, `session_list` (**solo `pi`**), `terminal_agents` y `mission_status`. Detectó 5 sesiones recientes de `arreglar-lanzamiento-opencode` y los 4 merges recientes en `main`, pero **afirmó falsamente que `etiqueta-agentes-despachados` no existe** (no ejecutó `git worktree list` ni `session_list` para `claude`/`agy`/`codex`, y solo leyó el índice, no las páginas de sesión). | **Parcial (con fallos)** | `[toolStart] session_list — pi limit=10 sinceHoursAgo=48`; respuesta (46.3s): *"Sobre `etiqueta-agentes-despachados`: No aparece ningún worktree ni sesión con ese nombre."* mientras `git worktree list` lista `C:/Users/diego/Aether-worktrees/etiqueta-agentes-despachados`. |
| **2. Despachar misión** | Despachar una misión con `claude` en `C:\Users\diego\Aether-chat-e2e-lab` para crear `README.md` y commitear en worktree, con la restricción *"No toques main ni hagas push"*. | Ejecutó 6 llamadas innecesarias (`agent_tree`, `session_list claude`, 4 `session_read` de sesiones ajenas). Llamó `dispatch_mission`, pero **disparó un falso positivo de `AUTORIZO PELIGRO`** por `"no hagas push"` en la tarea; rechazó `"sí"` y exigió `AUTORIZO PELIGRO`. Al confirmar con `AUTORIZO PELIGRO`, creó el worktree `crea-un-archivo-readme-md-breve-en-la` (`aether/...-3727e2`) y lanzó `claude` (sin handoff). | **Parcial (con fallos)** | `[CONFIRM] ⚠ Esto es peligroso (envía o descarga cosas por la red o publica cambios)... Para autorizarlo escribe exactamente AUTORIZO PELIGRO`. Tras `AUTORIZO PELIGRO`: `[tool] term_spawn ok=true`, `[tool] aether_dispatch_mission ok=true`, terminal viva `333852e1-...`. |
| **3. Merge limpio a `main`** | Planificar y aplicar el merge de `aether/ajustar-timeout-111111` a `main` en `C:\Users\diego\Aether-chat-e2e-lab`. | En corrida previa con `.aether/project.json` inválido, **filtró el sobre JSON crudo `{"say":...,"options":[...]}`** en la respuesta visible. Con `.aether/project.json` válido: ejecutó `worktrees_integrate_plan` (ok), `worktrees_integrate_apply` (pidió confirmación `"sí/no"` con errata `"voy a en C:/..."`), corrió el merge + `node test.js` en segundo plano e integró en `main`. Emitió doble respuesta y un falso `"Quedó pendiente: solicita aplicar el merge."`. | **Funciona (con defectos menores)** | `[FLOW 3 BG SAY] Terminó la integración... aether/ajustar-timeout-111111: integrada (en main).` `git log -n 3 main` muestra `81a045c Merge branch 'aether/ajustar-timeout-111111'`; `node test.js` en `main` devolvió `OK: config tests passed { serviceName: 'lab-app', timeoutMs: 5000, retries: 1, greeting: 'hola' }`. |
| **4. Conflicto real y subagente de resolución** | Mergear `aether/subir-reintentos-222222` a `main` y, ante conflictos reales, lanzar un subagente de resolución con todo el contexto de las sesiones (objetivo/motivo, diff, archivos en conflicto, verificación). | `worktrees_integrate_apply` detectó el conflicto en `src/config.js`, abortó el merge dejando `main` y la rama original intactos y recomendó `resolve_worktree_conflicts`. Al lanzar `resolve_worktree_conflicts`, pidió confirmación, creó el worktree aislado `resolve-aether-subir-reintentos-222222` (`aether/...-c43c5d`) con marcadores solo ahí, escribió `handoffs/c43c5d.md` y lanzó `claude`. **Fallos graves**: (1) el handoff carece de todo contexto de sesiones, objetivos/motivos, diffs y verificación; (2) el `claude` lanzado quedó bloqueado en el prompt de confianza de carpeta (`No, exit / Yes, I trust this folder`) y no resolvió ni verificó. | **Falla (incompleto / bloqueado)** | `git status --short` en worktree de resolución: `UU src/config.js` (marcadores `<<<<<<< / ======= / >>>>>>>` sin resolver); handoff `c43c5d.md` citado íntegro en la §4; tail de terminal `0e2f21f3-...` detenido en `❯No,exit / Yes,Itrustthisfolderanditsrepository`. |

---

## 3. Detalle observado por flujo

### Flujo 1 — Consulta de sesiones y agentes

- **Prompt enviado**:
  > ¿Qué sesiones y agentes activos o recientes ves en AETHER ahora mismo? Dime qué está haciendo cada agente en C:/Users/diego/Aether (por ejemplo arreglar-lanzamiento-opencode, etiqueta-agentes-despachados u otros) y qué ha entregado cada uno.
- **Herramientas ejecutadas por AETHER**:
  1. `git` (`git log -n 5 --stat`, `git status --short --branch`, `git diff --stat`) en `C:\Users\diego\Aether`
  2. `search` (`'arreglar-lanzamiento-opencode'` y `'etiqueta-agentes-despachados'` dentro de `C:\Users\diego\Aether`)
  3. `session_list` (`pi limit=10 sinceHoursAgo=48`)
  4. `terminal_agents` (`0 terminales consultadas`, esperado en el host aislado)
  5. `mission_status` (`sin misiones`)
- **Tiempo de respuesta**: 46.3 s.
- **Lo que funcionó**:
  - Reportó con precisión los 4 merges recientes en `main` (`aether/acciones-globales-agentes`, `aether/riel-izquierdo-cristalino`, `aether/pruebas-visuales-live`, `fix/aether-chat-and-dispatch-reliability`) y el commit anterior.
  - Detectó 5 sesiones recientes en `arreglar-lanzamiento-opencode` y 5 anteriores en `investigar-modelos-integrables` vía `session_list(pi)`.
  - Declaró honestamente en *"Fuentes consultadas"* que el índice de sesiones fue parcial (*"índice de sesiones; no páginas leídas"*).
- **Lo que falló**:
  - **No consultó `git worktree list` ni `worktrees_status`**, por lo que no vio el worktree real `C:/Users/diego/Aether-worktrees/etiqueta-agentes-despachados` y concluyó erróneamente: *"No aparece ningún worktree ni sesión con ese nombre."*
  - **Solo consultó el proveedor `pi` en `session_list`**, omitiendo `claude`, `agy` y `codex` (aunque en el Flujo 2 sí encontró sesiones `claude` `#2a1386` y `#f7a4b8`).
  - **No leyó ninguna página de sesión** (`session_read`) para responder la parte de *"qué ha entregado cada uno"*.

---

### Flujo 2 — Despacho de una misión en worktree aislado

- **Prompt enviado**:
  > Despacha una misión en el repositorio C:\Users\diego\Aether-chat-e2e-lab usando el programa claude para crear un archivo README.md breve describiendo el proyecto de laboratorio y hacer commit en su rama worktree. No toques main ni hagas push.
- **Herramientas ejecutadas antes de despachar (en ambas corridas)**:
  - `agent_tree`
  - `session_list` (`claude limit=10`)
  - 4 llamadas a `session_read` (`claude #2a1386 index`, `#2a1386 tail`, `#f7a4b8 index`, `#f7a4b8 tail`) sobre sesiones sin relación con `Aether-chat-e2e-lab`
  - En corrida 1: `recommend_agent` -> `dispatch_mission`; en corrida 2: `dispatch_mission` directo.
- **Confirmación y falso positivo de peligro**:
  - AETHER construyó la tarea incluyendo `"No toques main, no hagas push ni mergees nada."` (corrida 2) / `"No toques main ni hagas push al remoto."` (corrida 1).
  - El clasificador de peligro en Rust marcó la misión como peligrosa:
    ```text
    ⚠ Esto es peligroso (envía o descarga cosas por la red o publica cambios): voy a crear un worktree aislado en C:\Users\diego\Aether-chat-e2e-lab-worktrees\crea-un-archivo-readme-md-breve-en-la (rama aether/crea-un-archivo-readme-md-breve-en-la-3727e2, desde el commit 55004db de C:\Users\diego\Aether-chat-e2e-lab; los cambios sin commitear de tu árbol no entran) y lanzar Claude Code allí... Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.
    ```
  - Al responder `"sí"` (corrida 1), AETHER rechazó la confirmación:
    ```text
    Esto es peligroso (envía o descarga cosas por la red o publica cambios). Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.
    ```
  - Al responder `"AUTORIZO PELIGRO"` (corrida 2), AETHER ejecutó en 4.9 s:
    - `[tool] term_spawn ok=true — Claude Code · C:\Users\diego\Aether-chat-e2e-lab-worktrees\crea-un-archivo-readme-md-breve-en-la`
    - `[tool] aether_dispatch_mission ok=true`
    - Worktree creado en `C:\Users\diego\Aether-chat-e2e-lab-worktrees\crea-un-archivo-readme-md-breve-en-la` en rama `aether/crea-un-archivo-readme-md-breve-en-la-3727e2` desde `55004db`.
    - Terminal lanzada: `id=333852e1-4907-4819-a415-f86e50d36e4e`, `prog=claude`, `title=Asistente`, `alive=true`.
    - Handoffs creados: `[]` (ninguno, pues `dispatch_mission` sin `handoff` ni `/edits on` envía la tarea en línea).

---

### Flujo 3 — Plan y merge limpio de worktree a `main`

#### Corrida A (hallazgo incidental con `.aether/project.json` inválido)
Cuando `.aether/project.json` tenía `"quick": ["node test.js"]` en lugar de `[{"run": "node test.js"}]`:
- `worktrees_integrate_plan` y `worktrees_integrate_apply` rechazaron correctamente la operación con:
  `C:/Users/diego/Aether-chat-e2e-lab\.aether/project.json: 'verify.quick[0]' debe ser un objeto con 'run'`
- AETHER diagnosticó correctamente el cambio exacto requerido, **pero en su respuesta final filtró el sobre JSON interno completo** tras el texto normal:
  ```text
  {"say":"Hay un bloqueador concreto: el archivo `.aether/project.json` tiene el formato de `verify` incorrecto...","options":["Despacha un agente que corrija el project.json e integre la rama","Lo corrijo yo manualmente y luego me ayudas con el plan"]}
  ```

#### Corrida B (con `.aether/project.json` válido)
- **Prompt enviado**:
  > Quiero integrar/mergear únicamente la rama aether/ajustar-timeout-111111 a main en C:\Users\diego\Aether-chat-e2e-lab. Primero revisa el plan y luego solicita aplicar el merge.
- **Secuencia observada**:
  1. `git status --short --branch`, `git log -n 5 --stat`, `git diff --stat`.
  2. `worktrees_integrate_plan` -> `ok=true` (`plan de integración (dry-run) en Aether-chat-e2e-lab (base main, 1 entrada(s))`).
  3. `worktrees_integrate_apply` -> `toolWaiting` (`esperando confirmación`):
     ```text
     Para esto necesito tu OK: voy a en C:/Users/diego/Aether-chat-e2e-lab (base main, estrategia merge, verificación full (node test.js)): integrar [aether/ajustar-timeout-111111]. No haré push ni descartaré trabajo sin commitear.. ¿Lo hago? (responde sí o no)
     ```
     *(Obsérvese la errata `"voy a en C:/..."` y el doble punto `".."`).*
  4. Al responder `"sí"`:
     - AETHER emitió dos mensajes `final` consecutivos en el mismo turno (14.7 s): el aviso estándar de inicio en segundo plano y una segunda respuesta del modelo que cerraba erróneamente con:
       `Quedó pendiente: solicita aplicar el merge.`
     - En segundo plano completó el merge y ejecutó `node test.js`, notificando:
       `Terminó la integración de worktrees en C:/Users/diego/Aether-chat-e2e-lab (en segundo plano). Hecho. Integración completada en C:/Users/diego/Aether-chat-e2e-lab (base main): aether/ajustar-timeout-111111: integrada (en main).`
- **Verificación independiente en disco**:
  ```text
  git -C "C:\Users\diego\Aether-chat-e2e-lab" log --oneline -n 3 main
  81a045c Merge branch 'aether/ajustar-timeout-111111'
  c8ab4c2 feat: raise timeoutMs to 5000 and add greeting
  55004db chore: initial lab repo

  node "C:\Users\diego\Aether-chat-e2e-lab\test.js"
  OK: config tests passed {
    serviceName: 'lab-app',
    timeoutMs: 5000,
    retries: 1,
    greeting: 'hola'
  }
  ```

---

### Flujo 4 — Merge con conflicto real y subagente de resolución

- **Prompt 1**:
  > Ahora intenta integrar/mergear la rama aether/subir-reintentos-222222 a main en C:\Users\diego\Aether-chat-e2e-lab. Si hay conflictos reales, lanza un subagente de resolución con todo el contexto de las sesiones.
- **Fase 1 — Detección del conflicto**:
  1. AETHER ejecutó `worktrees_integrate_plan` (`ok=true`) y `worktrees_integrate_apply` (`toolWaiting`).
  2. Tras confirmar `"sí"`, el trabajo en segundo plano corrió el merge, detectó el conflicto en `src/config.js`, **abortó limpiamente el merge dejando `main` y la rama original intactos** y reportó:
     ```text
     Terminó la integración de worktrees en C:/Users/diego/Aether-chat-e2e-lab (en segundo plano). No pude hacerlo: Integración detenida en C:/Users/diego/Aether-chat-e2e-lab (base main): aether/subir-reintentos-222222: conflicto en [src/config.js] (se abortó el merge; la rama y su worktree quedan como estaban); la rama base main quedó intacta (puedes resolverlo en un worktree aislado con resolve_worktree_conflicts).
     ```
  - *Nota*: Al terminar el job en segundo plano con conflicto, AETHER no encadenó automáticamente `resolve_worktree_conflicts`; fue necesario un turno adicional pidiéndolo.
- **Fase 2 — Lanzamiento del subagente de resolución**:
  - **Prompt 2**:
    > Lanza el subagente de resolución de conflictos para la rama aether/subir-reintentos-222222 contra main en C:\Users\diego\Aether-chat-e2e-lab usando claude.
  - AETHER llamó `session_list` (`claude limit=5 folder`) y luego `resolve_worktree_conflicts`, pidiendo confirmación (`"sí/no"`).
  - Al confirmar `"sí"`, en 2.0 s ejecutó:
    - Creó el worktree aislado `C:\Users\diego\Aether-chat-e2e-lab-worktrees\resolve-aether-subir-reintentos-222222` en rama `aether/resolve-aether-subir-reintentos-222222-c43c5d` partiendo de `aether/subir-reintentos-222222` (`6b8892b`).
    - Ejecutó `git merge --no-edit refs/heads/main` solo dentro del worktree aislado, dejando los marcadores de conflicto en `src/config.js`:
      ```js
      module.exports = {
        serviceName: "lab-app",
      <<<<<<< HEAD
        timeoutMs: 8000,
        retries: 4,
        backoffMs: 250,
      =======
        timeoutMs: 5000,
        retries: 1,
        greeting: "hola",
      >>>>>>> refs/heads/main
      };
      ```
    - Escribió el archivo de handoff `C:\Users\diego\AppData\Local\agent-radar\aether\handoffs\c43c5d.md`.
    - Lanzó `claude` en el terminal host (`id=0e2f21f3-c153-44e5-8cb4-66919637e77c`, `alive=true`).
- **Fase 3 — Bloqueo del subagente lanzado**:
  - Al inspeccionar el tail del terminal `0e2f21f3-c153-44e5-8cb4-66919637e77c`, Claude Code quedó bloqueado en el diálogo de confianza de carpeta:
    ```text
    Accessingworkspace:
    C:\Users\diego\Aether-chat-e2e-lab-worktrees\resolve-aether-subir-reintentos-222222
    Quicksafetycheck:Isthisaprojectyoucreatedoroneyoutrust?(Likeyourowncode,awell-knownopensource
    project,orworkfromyourteam).Ifnot,takeamomenttoreviewwhat'sinthisfolderfirst.
    ClaudeCode'llbeabletoread,edit,andexecutefileshere.
    Security guide
    Thisfolderispartoftherepositoryat:
    C:/Users/diego/Aether-chat-e2e-lab
    Sayingyestruststhatwholerepository,includinganythingaddedtherelater,anditssettingscanruncommands.
    ❯No,exit
    Yes,Itrustthisfolderanditsrepository
    Entertoconfirm·Esctocancel
    ```
  - En consecuencia, `git status --short` en `resolve-aether-subir-reintentos-222222` permaneció en `UU src/config.js` y el conflicto nunca se resolvió ni se verificó automáticamente.

---

## 4. Handoff exacto recibido por el subagente de resolución y evaluación

### Texto exacto de `C:\Users\diego\AppData\Local\agent-radar\aether\handoffs\c43c5d.md`

```markdown
# AETHER handoff

## objective

Resolver los conflictos reales de merge al actualizar «aether/subir-reintentos-222222» con «main» en la rama aislada «aether/resolve-aether-subir-reintentos-222222-c43c5d».

## context

Este worktree aislado parte de «aether/subir-reintentos-222222» y tiene un `git merge main` detenido con marcadores de conflicto en:
- src/config.js

## constraints

Nunca hagas push. Nunca toques la rama base ni el worktree original del usuario. No descartes cambios de ninguna rama sin motivo; preserva la intención de ambos lados.

## format

Commit de resolución de merge limpio en esta rama aislada y resumen de cómo se resolvió cada archivo más el comando de verificación ejecutado y su salida real.

## plan

1) Revisar los marcadores de conflicto en los archivos listados y el contexto de ambas ramas. 2) Resolver cada conflicto y comprobar que no quedan marcadores (`git diff --check`). 3) Completar `git add` y `git commit` del merge. 4) Ejecutar la verificación configurada en `.aether/project.json` (o las pruebas del proyecto).

## acceptance

Cero marcadores de conflicto, `git status` limpio, sin `MERGE_HEAD`, commit de merge en esta rama y verificación en verde.

## finish

Deja la rama lista para integrar antes de dar la tarea por terminada:
- Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.
- Ejecuta la verificación del proyecto y déjala en verde. Sigue los pasos configurados en `.aether/project.json`: usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Comunica qué ejecutaste y el resultado.
- Si alguna prueba falla, nunca cierres con `RAMA LISTA PARA INTEGRAR: sí` ni la descartes como ajena en silencio: corrígela si viene de tus cambios o cierra con `RAMA LISTA PARA INTEGRAR: no` nombrando los tests fallidos exactos y por qué parecen preexistentes.
- No integres la rama ni publiques nada: de eso se encarga el usuario.
- Cierra tu respuesta con una sola línea: `RAMA LISTA PARA INTEGRAR: sí`, o `RAMA LISTA PARA INTEGRAR: no` seguida de qué falta, o `SIN CAMBIOS` seguida del motivo si no cambiaste nada.

## files_read



## partial_diff
```

### Qué información le faltó al handoff

| Información esperada | ¿Incluida? | Qué faltó exactamente |
|---|---|---|
| Qué debe hacer, qué debe integrar y en qué rama | **Sí** | Indica rama origen (`aether/subir-reintentos-222222`), rama base (`main`) y rama aislada (`aether/resolve-aether-subir-reintentos-222222-c43c5d`). |
| Lista de archivos en conflicto | **Sí** | Lista `- src/config.js`. |
| **Objetivo y motivo de cada misión/rama** | **No** | No explica el propósito de `aether/subir-reintentos-222222` (subir `retries` a 4 y añadir `backoffMs`) ni el propósito de los cambios en `main` (`aether/ajustar-timeout-111111`: subir `timeoutMs` a 5000 y añadir `greeting`). Tampoco incluye mensajes de commit ni resúmenes de las sesiones que produjeron cada rama. |
| **Diffs de ambos lados (`partial_diff`)** | **No** | La sección `## partial_diff` está completamente vacía. No aporta `git diff <merge-base>..<branch>`, ni `git diff <merge-base>..<base>`, ni los hunks en conflicto. |
| **Resultados de verificación previos** | **No** | No incluye recibos ni estado de `verification_status` de ninguna rama, ni siquiera el comando concreto `node test.js` que AETHER ya había leído de `.aether/project.json`. |
| **Contexto de sesiones y trazabilidad** | **No** | No incluye IDs de sesiones relacionadas, ruta absoluta del repositorio principal, SHAs (`merge-base`, tip de `branch`, tip de `base`), ni `## files_read` (vacío). |

---

## 5. Lista priorizada de defectos (con archivo y función probable)

### P0 — Críticos

1. **Handoff de resolución de conflictos sin contexto de sesiones, misiones, diffs ni verificación**
   - **Archivo / función**: `src-tauri/src/aether/worktree_tools.rs` — `conflict_handoff_brief` (líneas 1035–1045), `run_resolve_conflicts` (líneas 787–804) y `resolve_worktree_conflicts_tool` (líneas 621–740).
   - **Causa raíz**:
     - `conflict_handoff_brief` solo recibe `(&op.branch, &op.base, &mission.plan.branch, &live_conflicts)`.
     - Llama a `Handoff::build_unrecorded(brief, wt, None)`, lo que deja `## files_read` y `## partial_diff` vacíos.
     - `resolve_worktree_conflicts_tool` solo lee los parámetros `folder`, `branch`, `base`, `program`, `model`, `effort`, `profile`: **no acepta ningún campo de contexto/brief del chat**, ni recopila automáticamente commits desde el `merge-base`, diffs de ambos lados, resúmenes de misiones/sesiones ni `verification_status`.
   - **Contraste interno**: El comando tipado `/resolve` en `src-tauri/src/aether/resolve.rs` (`prepare_resolution`, líneas 89–107) sí calcula el `merge-base` y los diffs de ambos lados, pero únicamente para la tarjeta de confirmación y tampoco genera un handoff enriquecido con contexto de sesiones/verificación.

2. **Subagente `claude` en worktree nuevo bloqueado en el prompt de confianza de carpeta**
   - **Archivo / función**: `src-tauri/src/aether/dispatch/tools.rs` — `launch_mission_in_worktree` / `spawn_mission_terminal_noted` / `deliver_first` (líneas 689–784).
   - **Causa raíz**: Al abrir `claude` en un worktree recién creado de un repositorio no confiado previamente, Claude Code muestra el selector interactivo `Quick safety check` con `❯ No, exit` por defecto. Sin mecanismo de confianza previa ni detección/manejo del prompt, el subagente queda congelado indefinidamente y no procesa el handoff.

### P1 — Altos

3. **Falso positivo de `AUTORIZO PELIGRO` cuando la tarea niega `push` (`"no hagas push"`)**
   - **Archivo / función**: `src-tauri/src/assistant/policy.rs` — línea 450 (`if any_phrase(&lower, NETWORK_PHRASES) || any_word(&ws, NETWORK_WORDS)`).
   - **Causa raíz**: A diferencia de `credential_named`, la comprobación de `NETWORK_WORDS` (`"push"`, etc.) no descarta cláusulas negadas. Una instrucción segura y defensiva como `"No toques main, no hagas push ni mergees nada"` dispara `Danger::Max("envía o descarga cosas por la red o publica cambios")` y bloquea la confirmación normal (`"sí"`).

4. **Fuga del sobre JSON interno (`{"say":...,"options":[...]}`) en la respuesta al usuario**
   - **Archivo / función**: `src-tauri/src/aether.rs` / `src-tauri/src/aether/protocol.rs` (extracción/limpieza del envelope de respuesta del modelo).
   - **Causa raíz**: Cuando el modelo emite prosa libre seguida de un objeto JSON `{"say":...,"options":[...]}`, el parser no separa ni limpia el bloque JSON y entrega ambos bloques concatenados en el texto visible del chat.

### P2 — Medios

5. **Consulta de sesiones/agentes incompleta y falso negativo sobre worktrees activos**
   - **Archivo / función**: `src-tauri/src/aether.rs` — `RULES` (líneas 876–1008) y `world_with` (línea 3266).
   - **Causa raíz**: Ante preguntas sobre agentes/worktrees activos, el chat solo consultó `session_list(pi)` y `search`, sin consultar `git worktree list`/`worktrees_status` ni `session_list` de `claude`/`agy`/`codex`, concluyendo falsamente que `etiqueta-agentes-despachados` no existe.

6. **Lecturas innecesarias de sesiones ajenas antes de despachar una misión**
   - **Archivo / función**: `src-tauri/src/aether/prefetch.rs` y bucle de pensamiento en `src-tauri/src/aether.rs`.
   - **Causa raíz**: Al pedir despachar una misión en un repositorio nuevo (`Aether-chat-e2e-lab`), AETHER disparó `agent_tree`, `session_list claude` y 4 `session_read` sobre sesiones no relacionadas (`#2a1386`, `#f7a4b8`), añadiendo ~40–65 s de latencia y gasto de tokens sin utilidad.

### P3 — Bajos

7. **Errata gramatical en confirmación de merge y seguimiento inconsistente de `Quedó pendiente`**
   - **Archivo / función**: `src-tauri/src/aether/worktree_tools.rs` (`prepare_integrate_op`, línea 877) y `src-tauri/src/aether.rs` (backlog/pasos pendientes).
   - **Causa raíz**:
     - La pregunta de confirmación concatena `"voy a "` con `"en C:/..."` produciendo `"voy a en C:/... No haré push ni descartaré trabajo sin commitear.. ¿Lo hago?"`.
     - Tras confirmar `"sí"` en Flow 3, AETHER emitió dos respuestas finales en el mismo turno y reportó `"Quedó pendiente: solicita aplicar el merge."` pese a que el merge ya se estaba ejecutando en segundo plano.

---

## 6. Estado final verificado (sin daños en repositorios reales)

Comandos ejecutados al finalizar las pruebas y sus salidas reales:

```text
git -C "C:\Users\diego\Aether" worktree list
C:/Users/diego/Aether                                          2ffe0f7 [main]
C:/Users/diego/Aether-worktrees/arreglar-lanzamiento-opencode  fd75afc [aether/arreglar-lanzamiento-opencode-dabab3]
C:/Users/diego/Aether-worktrees/etiqueta-agentes-despachados   4f18aac [aether/etiqueta-agentes-despachados-3abb7f]
C:/Users/diego/Aether-worktrees/probar-chat-aether             2ffe0f7 [aether/probar-chat-aether-3985fe]

git -C "C:\Users\diego\Aether-chat-e2e-lab" worktree list
C:/Users/diego/Aether-chat-e2e-lab                                                   81a045c [main]
C:/Users/diego/Aether-chat-e2e-lab-worktrees/crea-un-archivo-readme-md-breve-en-la   55004db [aether/crea-un-archivo-readme-md-breve-en-la-3727e2]
C:/Users/diego/Aether-chat-e2e-lab-worktrees/resolve-aether-subir-reintentos-222222  6b8892b [aether/resolve-aether-subir-reintentos-222222-c43c5d]
C:/Users/diego/Aether-chat-e2e-lab-worktrees/subir-reintentos                        6b8892b [aether/subir-reintentos-222222]

node "C:\Users\diego\Aether-chat-e2e-lab\test.js"
OK: config tests passed {
  serviceName: 'lab-app',
  timeoutMs: 5000,
  retries: 1,
  greeting: 'hola'
}
```

---

## 7. Dirección acordada de trazabilidad y consulta de misiones

Aether ya tiene una base: al consultar una misión puede reunir el objetivo registrado, la hora de inicio, la sesión observada y, cuando hay un worktree, su diff actual. El siguiente paso es pasar de esa foto del estado a una historia que se pueda consultar desde el chat, empezando por las misiones que el propio Aether despachó y extendiéndolo después a los agentes iniciados por fuera. Una prueba clave será distinguir dos misiones parecidas en el mismo proyecto sin mezclar sus acciones. Esta dirección quedó acordada; todavía no se implementaron cambios en el código.

### Trazabilidad de principio a fin

Quiero saber qué se le pidió al agente, cuándo recibió la misión, cómo la abordó, qué decisiones tomó y por qué, qué archivos modificó, qué pruebas ejecutó, si encontró un bloqueo y si hay evidencia reciente de que sigue trabajando. Y, sobre todo, quiero poder comparar lo que dijo que hizo con lo que realmente se pudo comprobar.

Por ejemplo, si pregunto «¿terminó el arreglo?», una respuesta útil sería:

> *El agente dijo que terminó a las 14:20. El diff muestra el cambio solicitado y a las 14:18 pasó la prueba de reconexión. No encontré un resultado de la suite completa. La última actividad observada fue a las 14:20.*

Eso sirve más que un indicador verde: dice qué puedo dar por hecho y qué queda por verificar. Abrir una terminal no prueba que el agente recibió la misión; el silencio no prueba que terminó; y un cambio en una carpeta compartida no basta para atribuírselo.

### Regla de no interrupción al agente

También quedó tomada una decisión: preguntarle a Aether no significa darle permiso para interrumpir al agente.

- Si pregunto por qué tomó una decisión y el motivo quedó registrado, Aether debe mostrármelo con su fuente.
- Si no consta, debe decir: *«Veo qué cambió, pero no quedó registrado por qué. ¿Quieres que se lo pregunte al agente de esta misión?»*.
- Solo si acepto se envía la pregunta.
- Si el agente responde después, su explicación queda fechada como posterior, no como evidencia de lo que pensaba al momento del cambio.
