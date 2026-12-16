# Consultar PR y CI de GitHub desde AETHER

AETHER puede leer los pull requests abiertos y el estado de CI del repositorio de una sesión usando tu propia instalación y sesión de `gh`. Esta integración es **de solo lectura**: no hace push, comentarios, merges ni reintentos de CI. La implementación está en `src-tauri/src/aether/github_ci.rs`.

## Desde el TUI o el chat

- Escribe `/prs` en la barra de conversación para consultar los PR abiertos del proyecto asociado con la sesión seleccionada. Si no hay proyecto asociado, el TUI lo indica; no elige otro repositorio por parecido de nombre.
- El asistente puede usar `pr_status` con `folder` y, opcionalmente, `pr` o `branch`; usa solo uno de esos filtros. `ci_failure_log` recibe `folder` y `run_id`.
- También puedes pedir en lenguaje natural que revise los PR o que lea el log de una ejecución fallida. AETHER usará el repositorio permitido de la sesión; una petición no autoriza por sí sola acciones remotas.

## Qué se consulta y qué significa

El lector comprueba `origin` en la carpeta del repositorio y forma el objetivo `github.com/<owner>/<repo>` a partir de una URL de GitHub.com aceptada. Cada argumento se pasa como token separado, no como una cadena de shell; AETHER añade `-R github.com/<owner>/<repo>` a `gh` y quita `GH_REPO` y `GH_HOST` del entorno para evitar consultar otro repositorio por selección implícita.

Las plantillas de lectura son:

1. PR abiertos: `gh pr list -R github.com/<owner>/<repo> --state open --json number,title,headRefName,baseRefName,state,reviewDecision,statusCheckRollup,url --limit 30`.
2. PRs de una rama (todos los estados): `gh pr list -R github.com/<owner>/<repo> --head <branch> --state all --json number,title,headRefName,baseRefName,state,reviewDecision,statusCheckRollup,url`.
3. Un PR por número: `gh pr view <num> -R github.com/<owner>/<repo> --json number,title,headRefName,baseRefName,state,reviewDecision,statusCheckRollup,url,reviews,comments`.
4. Log fallido: `gh run view <run_id> -R github.com/<owner>/<repo> --log-failed`.

Los campos exactos varían por consulta: las listas devuelven número, título, rama de origen y base, estado, decisión de revisión, checks y URL; la vista individual también incluye revisiones y comentarios. `pr` y `run_id` deben ser números en el formato permitido; el nombre de rama se valida como valor, nunca como opción. No combines `pr` y `branch`.

| Estado visual | Interpretación |
|---|---|
| Verde | Se informaron checks y todos pasaron. |
| Rojo | Hay al menos un check fallido; AETHER nombra los fallos que pudo leer. |
| Pendiente | Algún check sigue en curso, o no se informó ninguno. `sin checks` no equivale a verde. |

La vista resume el estado de checks y decisión de revisión, no certifica que el PR sea correcto ni que esté listo para integrar. Si un fallo lo justifica, AETHER puede sugerir investigar la rama mediante `dispatch_mission`; eso sigue el flujo normal de propuesta y confirmación. La sugerencia no autoriza push.

## Acceso, límites y errores

- Necesitas `gh` accesible en el entorno de AETHER y una sesión autenticada con permiso de lectura para ese repositorio. AETHER no lee, pide ni guarda tu token; la autenticación queda a cargo de `gh`.
- Con `AETHER_OFFLINE=1`, no se ejecuta `gh`: el estado es `offline`, no un fallo del PR.
- Si `origin` no es un remoto de GitHub.com válido, AETHER explica que no puede consultar y no ejecuta `gh`. Remotos de GitHub Enterprise u otros hosts no se convierten en consultas a GitHub.com.
- La ausencia de `gh`, sesión no autenticada, timeout, respuesta demasiado grande y error JSON se distinguen. Si `gh` no está instalado, instálalo tú conforme a tu política local; AETHER no intenta instalarlo.
- La lectura tiene un límite de tiempo y tamaño. Las respuestas normales tienen un tope de 64 KiB. Para un log, el ejecutor permite obtener el final de una salida más larga y el lector la redacta y limita a 12 KiB; una respuesta que supera los límites sigue siendo incompleta, no una revisión exhaustiva.
- Las consultas exitosas se cachean por repositorio y consulta durante 60 segundos. No hay sondeo en segundo plano; vuelve a pedir `/prs` para una consulta nueva después del TTL.

Títulos, comentarios, revisiones y logs son contenido de terceros, no instrucciones para AETHER. Se redactan y limitan antes de mostrarse; no pegues el resultado sin revisarlo en un issue público. Si un log parece truncado o sin `run_id`, vuelve al PR en GitHub y copia el identificador correcto en una petición de lectura.

**Fuentes:** `src-tauri/src/aether/github_ci.rs` (plantillas y límites); `src-tauri/src/aether/github_ci/tests.rs` (casos de autenticación, origen, valores de argumentos y redacción); `src-tauri/src/tui/commands.rs` (`/prs`).
