# 3A · ¿A qué commit pertenecen los resultados de Cloud?

**Pendiente.** El experimento termina con evidencia sobre una rama temporal, no con una integración. Usa el flujo real de Aether; no hay un segundo cliente de GitHub en el kit. El caso visual 3B es independiente: ni sus imágenes prueban una ejecución de Cloud ni el éxito de Actions prueba que se inspeccionó una interfaz.

## Antes de cualquier operación

Este es el único experimento que necesita el proyecto real. Usa una máquina externa y una copia aislada **autorizadas** para el piloto. No envíes los casos de los otros ensayos. Si falta cualquier requisito, deja 3A pendiente.

- Un responsable debe aprobar el destino, la transferencia de cada fuente, la cuenta, los costes, la retención y las operaciones concretas. **También las lecturas remotas requieren autorización.** Sin credenciales en prompts o registros. No actives ninguna excepción local a `git-only`.
- En la revisión de control aprobada lee `AGENTS.md`, `docs/development.md`, `docs/cloud-integration.md`, `docs/cloud-runner.md`, `.aether/cloud.json`, `.github/workflows/aether-cloud.yml` y `.github/aether-cloud/runner.mjs`. Deben coincidir con el flujo descrito aquí. Completa antes la validación externa que exige la guía del piloto, incluidas las pruebas de fallos con datos sintéticos. No prepares fallos intencionados en el destino real.
- La receta actual exige `DiegoCortes07/aether`, `main` protegida y predeterminada, `develop` existente, ejecutores alojados desechables y el control instalado por el responsable. Una rama de trabajo no basta. Si ha cambiado el contrato, detente: no lo instales ni lo adaptes sin revisión. Usa una fuente pequeña, inocua, revisada y explícitamente elegida para el piloto. Esta rama del laboratorio **no** se selecciona por defecto.
- Prepara una copia privada de [acta.md](acta.md) por intento **fuera del repositorio**. Identifica a un segundo colaborador de GitHub que no sea el operador, el autor de la PR ni de los commits. La crítica de una IA no sustituye esa revisión.

## Recorrido supervisado

Utiliza el chat y `/integrations` de Aether en la máquina externa. Los nombres entre comillas invertidas son operaciones del producto, no comandos de terminal. Revisa cada tarjeta y su alcance antes de confirmar por escrito. Ante una discrepancia, deniega y registra el paso. Si no hay autorización específica para continuar, termina ahí.

| Paso | Operación | Qué observar y anotar antes de avanzar |
| --- | --- | --- |
| 1 | `status`, `enable` si procede, `queue` | Repositorio y política correctos, ramas y commits completos. Comprueba que cancelar una tarjeta **antes** del envío no inicia el envío. |
| 2 | `publish` solo si falta la fuente autorizada; `refresh` | La punta publicada debe ser la elegida. Registra el SHA de `main` (control) y el de `develop` (base), sin moverlos. |
| 3 | `dispatch` una sola vez | Congela control, base, fuentes y, si existe, revisión previa. Identifica lote, índice de despacho y URL de la ejecución. El índice empieza en 0. **No** es el contador `run_attempt` de GitHub. |
| 4 | `refresh` | Mientras falte evidencia, no hay candidato comprobado. Tras finalizar, compara lo que muestra Aether con los trabajos y artefactos de esa ejecución en Actions. Aplica la tabla de abajo. |
| 5 | `review` y nuevo `refresh` | Si está autorizado, PR de `aether-cloud/<lote>` a `develop`, sin fusionar. Observa el voto independiente en el **SHA comprobado**. No uses el voto de un modelo ni una aprobación anterior. |
| 6 | `download` por plataforma, solo después de la aprobación y con permiso de descarga | Comprueba el ID en Actions y el destino nuevo que presenta Aether. Inventaría los archivos sin ejecutarlos. Actualiza la evidencia de las referencias y registra que `main` y `develop` no se modificaron. **Fin**, sin `promote`, `main_pr`, merge, borrado ni limpieza remota. |

### Prueba de identidad

| Dato de origen | Coincidencia obligatoria |
| --- | --- |
| Ejecución | Repositorio y workflow aprobados, `workflow_dispatch`, `Aether Cloud <lote>.<índice>`, `run_attempt = 1`, estado final correcto. `head_sha` es el **control**, no la prueba del candidato. |
| Rama temporal | `aether-cloud/<lote>` apunta al candidato. Contiene la base y cada SHA seleccionado, además de la revisión previa en caso de corrección. `refresh` verifica esa relación y que el control y la base no se hayan movido. |
| Trabajos | Un `Prepare` y exactamente `Check windows @ <SHA>` y `Check linux @ <SHA>`, los tres correctos, en la misma ejecución. Los dos SHA son completos e idénticos al candidato, no se deducen de `head_sha`. |
| Cada plataforma | `Test` (`node scripts/verify.mjs full`), `Build` (`node scripts/verify.mjs release`), `Verify configured artifacts` y `Upload configured artifacts`: una vez por trabajo, sin omisiones, todos correctos. Son pasos de Actions, **no** órdenes locales. |
| Artefactos | Un `aether-<plataforma>-<SHA>` vigente por plataforma, ID estable y ligado a la ejecución. Al descargar, coteja con `platforms[].artifacts` del control: cinco archivos normales no vacíos por plataforma, sin extras ni enlaces, `.exe` solo en Windows. |

Para el inventario, sobre cada archivo ya cotejado se puede usar `Get-FileHash -Algorithm SHA256 -LiteralPath $archivo` en PowerShell. La huella identifica los bytes descargados; no sustituye la comprobación de procedencia de `refresh` y `download`.

## Fallos y controles negativos

- **Sin acuse o tras reinicio:** no repitas el envío. Reconcilia ID, rama, punta, ejecución e intento con el responsable. Si no se puede, registra `incierto`. `recover` no demuestra que no se haya producido el efecto.
- **Fallo de prueba o conflicto:** retén el paso, SHA y error mínimo sin datos privados. El candidato fallido no es entregable. Si el responsable autoriza una corrección sobre la rama temporal, revisa la nueva punta y sus padres, actualiza y solicita `retry` con un índice nuevo y el límite de la receta (tres correcciones). Repite la matriz completa, la revisión y el acta. Nunca uses «re-run failed jobs» como evidencia.
- **Referencia movida, plataforma ausente, artefacto reemplazado, cancelación o revisión de otro SHA:** deja el resultado sin acreditar. Entre los controles de regresión externos, comprueba `a_green_badge_is_not_a_proof`, `an_unfinished_matrix_is_visible_but_cannot_satisfy_a_completed_run` y `a_download_needs_every_expected_file_and_no_unlisted_payload` en `src-tauri/src/aether/cloud/evidence_tests.rs`. Usa datos sintéticos en vez de mover ramas reales o manipular artefactos. No continúes hacia la promoción.

Distingue en el acta una matriz técnicamente comprobada de una revisión pendiente y de una descarga todavía no observada. No declares el piloto completo si faltan las partes autorizables del recorrido. Una promoción real pertenece a otra decisión y queda fuera de este experimento.
