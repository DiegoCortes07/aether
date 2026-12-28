# Mesa de trabajo autónoma (encargos)

**Un encargo nocturno o por ausencia prepara candidatos para tu revisión. Nunca integra ni publica automáticamente.** Antes de salir o dormir, acuerda con AETHER la configuración de tu ausencia, revisa la única tarjeta inicial (con el reparto de ideas por agente y la huella de aprobación) y confirma por escrito. Puedes cerrar la TUI cuando el proceso independiente confirme el arranque. El equipo debe permanecer encendido. Si se suspende, el reloj de un encargo con plazo fijo sigue avanzando.

El **worktree** es una carpeta de trabajo de Git con rama propia. Las pistas no comparten carpeta ni incorporan entre sí sus commits. El identificador **SHA** fija el commit que se verificó, aunque después se mueva una rama.

## Meta configurable por ausencia

Antes de crear un encargo estructurado, AETHER acuerda contigo estos parámetros sin imponer cantidades predefinidas:

- **Horizonte**: plazo fijo (`horizon: "fixed"`, por ejemplo `durante <H> horas` o `deadline_ms` UTC) o **hasta que yo vuelva** (`horizon: "until_return"`, sin plazo fijo; cierra limpiamente cuando indicas que volviste con `workbench_return` o al agotar los límites elegidos).
- **Agentes elegidos** (`executors`): programas, modelos o perfiles autorizados para implementar y revisar.
- **Cantidad de ideas** (`idea_count`, `max_ideas`, `plan` explícito o `descubrimiento`): puedes encargar funcionalidades concretas o pedir a AETHER que idee propuestas en el momento, respetando siempre el tope acordado.
- **Iteraciones máximas** (`limits` / `max_iterations`): tope de pasadas de agentes permitidas.

La tarjeta de autorización muestra siempre la **tabla de reparto de ideas entre agentes** (`allocation`: pista, agente asignado y crítico previsto) y fija una **huella de aprobación (`approval_sha`)** sobre el contrato completo, la rama base y los límites. Ningún encargo fusiona ni hace push automáticamente.

## Elige cómo dividir el trabajo

| `kind` | Uso | Resultado |
|---|---|---|
| `objetivo` | Un objetivo concreto con criterios verificables | Una pista `G1` con criterios verificables. Si declaras un benchmark, debe demostrar una mejora. |
| `mejora` | Pasadas iterativas o variantes visuales | `encadenado` continúa desde el último SHA revisado de `V1`. En `variantes`, `V1`, `V2`… parten de la misma base. |
| `pistas` | Varias funcionalidades independientes en paralelo lógico | `F1`, `F2`… independientes, cada una en su worktree. Antes de editar, documenta arquitectura, invariantes, criterios y una prueba o demo reproducible. |
| `descubrimiento` | Pedir a AETHER que idee propuestas dentro del tope acordado | El explorador propone pistas `P1`, `P2`… con referencias reales. AETHER filtra duplicados, propuestas sin evidencia y rendimiento sin benchmark. |

### Qué estás autorizando

La tarjeta incluye el texto literal del turno, las ideas o criterios, el horizonte elegido, el tope de ideas e iteraciones, el destino de ejecución, la tabla de reparto de ideas por agente, la huella `approval_sha`, la rama y su SHA, los ejecutores y sus alternativas, los comandos exactos y el contrato JSON congelado. **Rechaza y pide otro encargo si falta algo**. El contrato nocturno no admite cambios en marcha y en la confirmación se revalida `approval_sha`, la base, la política y la vigencia (solo sujeta a plazo cuando `horizon` es `fixed`). Una receta ejecuta código del proyecto, no es un entorno aislado de seguridad. Utiliza un equipo de confianza y revisa los comandos antes de autorizar.

El coordinador es código Rust: no tiene herramientas de chat. Lanza una sesión estructurada por intento, no una terminal interactiva. Se admiten `claude`, `codex`, `agy` y `gentle-shell` con perfil de sesión. Incluye Claude o Codex para las etapas de solo lectura y supervisión; la crítica con imágenes requiere Codex. La lista es cerrada: AETHER no añade proveedores si se agota la cuota. Una cuota no medible no equivale a gasto cero.

La forma estructurada de `workbench_start` contiene `executors` y `checks`. Esquema ilustrativo de argumentos (sustituye `<N>` y `<H>` por los valores que acuerdes; no es un comando de terminal):

```json
{
  "repo": "C:/proyectos/notas",
  "base_branch": "main",
  "kind": "pistas",
  "mode": "independiente",
  "horizon": "until_return",
  "objective": "Buscar por etiqueta y exportar a texto",
  "plan": ["Buscar por etiqueta", "Exportar una nota a texto"],
  "max_ideas": "<N>",
  "executors": [{"program": "codex"}, {"program": "claude"}],
  "allocation": [
    {"track": "F1", "executor": 0, "critic": 1},
    {"track": "F2", "executor": 1, "critic": 0}
  ],
  "execution_target": "local",
  "checks": [["node", "--test"]],
  "limits": "hasta que yo vuelva, <N> iteraciones",
  "attempt_timeout": 1800,
  "reserve_seconds": 900,
  "max_fixes": 2
}
```

- `idea_count`, `max_ideas` y `count` acotan las propuestas, pasadas o variantes acordadas. En `pistas` parten de `plan` y `max_ideas` puede reservar huecos adicionales (`X1`, `X2`…) si permites mejoras propuestas por la supervisión. Cada implementación o corrección consume una iteración.
- `horizon` admite `"fixed"` (por defecto, acotado por `deadline_ms` UTC o las horas elegidas; al entrar en la reserva solo se completan verificaciones y críticas) o `"until_return"` (sin `deadline_ms` fijo; cierra al volver con `workbench_return` o al agotar iteraciones/cuota). Un fallo admite hasta dos correcciones (`max_fixes`), siempre en otro árbol. Si continúa el mismo ejecutor sobre su propia entrega, reanuda su sesión; nunca se reutiliza una sesión para otra pista, una variante independiente ni la crítica.
- `allocation` permite fijar o revisar explícitamente qué agente implementa y qué crítico revisa cada pista; si se omite, AETHER calcula un reparto equilibrado y lo muestra en la tarjeta antes de confirmar.
- `benchmark` es una lista de argumentos como `["node","bench.mjs"]`. Ejecuta la misma receta en la base y en el candidato. El programa hace el calentamiento, las repeticiones y la agregación; debe imprimir solo JSON, por ejemplo `{"value":100,"metrics":{"rss":10}}`. Menos es mejor. Si la reducción no supera `noise_pct` (5 por defecto) o empeora una métrica secundaria, el resultado es **Experimento sin mejora**.
- `visual` es otra lista de argumentos. El renderizador del proyecto debe escribir un PNG en `AETHER_VISUAL_OUTPUT` con el mismo escenario, tamaño y datos en las dos revisiones. El crítico recibe las dos imágenes, el diff, los criterios y la petición literal. Sin capturas no hay aprobación visual. El [laboratorio](../scripts/overnight-lab/README.md) incluye una prueba web reproducible.
- Declara rendimiento e interfaz en encargos separados. Las recetas aceptan `git status --porcelain`, `git diff --check`, `git rev-parse HEAD`, `cargo build|check|test|bench` con opciones de compilación acotadas, `node --test` o `node [--test] ruta/al/script.cjs` (también `.js` y `.mjs`). No admiten intérpretes de comandos, código en línea ni acciones de publicación. Los procesos locales reciben un entorno limitado, sin tokens heredados ni transporte Git. Esto no aísla el sistema de archivos ni la red: ejecuta solo código de confianza, en un host dedicado si necesitas aislamiento.

### Supervisión granular, rondas autónomas y recuperación resiliente

Durante tu ausencia, AETHER sigue tres ejes ortogonales por idea e intento:

1. **Estado del turno (`turn_state`)**: si el agente cerró limpiamente (`finished`), terminó su turno con trabajo pendiente (`ended_with_pending`), se interrumpió (`interrupted`), agotó tiempo (`timed_out`), quedó bloqueado (`blocked`) o incierto (`uncertain`).
2. **Cumplimiento del objetivo (`goal_state`)**: distingue entre `pending`, `in_progress`, `incomplete`, **`implemented_pending_verification`** (*implementada, pendiente de verificación*), `met` (*objetivo cumplido*), `infeasible`, `no_gain` y `blocked`.
3. **Verificación (`verification_state`)**: `unverified`, `partial`, `verified` o `failed`, detallando qué quedó verificado (`verified_items`) y qué falta comprobar (`pending_verifications`).

- Si un agente completa la implementación pero falta una verificación final, AETHER reconoce el estado **implementada, pendiente de verificación**, indica explícitamente qué falta comprobar y sigue evaluando el resultado mediante el crítico (sin cerrarlo en falso ni descartarlo).
- Si un agente cierra su turno con trabajo pendiente (`ended_with_pending`), la idea permanece **incompleta** (`incomplete`) y elegible para nuevas iteraciones.
- **Supervisión autónoma al cierre de cada ronda (`supervise`)**: al finalizar una ronda sobre las pistas abiertas, AETHER retoma por sí solo la supervisión, evalúa cada resultado frente al objetivo original literal, detecta pendientes y mejoras de diseño (`design_improvements`), decide qué corregir, verificar, refinar o cerrar y coordina la siguiente ronda sin que tengas que intervenir. También puede proponer mejoras adicionales pertinentes por iniciativa propia (`X1`, `X2`…) estrictamente dentro de los límites acordados de ideas (`max_ideas`), iteraciones, áreas y cuota.
- **Recuperación reconciliada y clasificación de fallos**: al recuperar intentos interrumpidos, AETHER inspecciona Git (`night_recover_reconciled`) en lugar de asumir éxito ciego: distingue un intento limpio sin cambios (`interrupted_clean`, que no mata `D0` ni bloquea la pista) de trabajo real sin confirmar (`uncertain`, conservando worktree y diagnóstico). Los fallos separan cuota agotada (`quota_exhausted`), proveedor no disponible (`provider_unavailable`), infraestructura transitoria (`transient_infra`), timeout de tarea (`task_timeout`), permisos/autorización (`auth_or_permission`) y fallo de código o verificación (`code_or_check_failure`), de modo que un timeout puntual nunca inhabilita globalmente al ejecutor.

### Regreso del usuario, seguimiento y decisiones por propuesta

Pide el estado (`workbench_status`) o el informe (`workbench_report`) con el identificador del encargo. Cuando vuelvas de una ausencia —especialmente en un encargo `hasta que yo vuelva`— avisa a AETHER (`workbench_return`): deja de programar nuevas iteraciones, cierra limpiamente el encargo en cuanto se asiente cualquier intento activo y devuelve el resumen por propuesta sin integrar nada. La cola procesa los proyectos de forma secuencial. Pausar detiene el intento activo; reanudar exige confirmación escrita. Cancelar termina el encargo. Si el equipo se reinicia, abre la TUI para reconciliar la cola.

El informe de revisión matutina separa para cada propuesta qué se implementó, el estado de turno/objetivo/verificación, qué quedó verificado, qué falta comprobar, los pendientes y las mejoras de diseño detectadas. Un intento posterior fallido no sustituye al último candidato válido, y ningún resultado del agente sustituye a los checks de Git. En los ejemplos sustituye `abc123` por el identificador de tu encargo.

| Escribe | Efecto |
|---|---|
| `/diff abc123:F1` o `/diff abc123:V1@SHA` | Inspecciona una sola pista, tanto candidatos revisados/aceptados como etapas aún no revisadas (`delivered`, `implemented_pending_verification`, `verified`, `partial`, `rejected`, `no_gain`) o un intento incierto con commit registrado. |
| `/merge abc123:F1,F3` | Solicita confirmación. Disponible en encargos finalizados y también en encargos **pausados** sin intentos activos (una vez aceptada alguna pista o registrada una integración, el encargo queda bloqueado para reanudar sobre esa base). Comprueba la base, advierte si quedan verificaciones finales declaradas, verifica la combinación antes de avanzar la rama local y limpia únicamente árboles integrados sin cambios. Si hay conflictos, no avanza la base. Si se interrumpe el registro de la decisión, repite el mismo `/merge` con la selección original: se comprueba el SHA guardado sin duplicar la integración, incluso si después hubo otros commits. Si la base avanzó sin incluir la integración pendiente, `/discard` permite anular esa intención y descartar solo las pistas elegidas, previa confirmación. |
| `/discard abc123:F2` o `/discard abc123:F1,F2` | Pide confirmación de eliminación de una o varias pistas (en encargos finalizados o pausados sin intentos activos). Conserva el informe y el diario. No fuerza el borrado de carpetas con cambios o de intentos inciertos. |

Los selectores interactivos de la TUI para `/diff`, `/merge` y `/discard` también listan las pistas elegibles de encargos nocturnos o por ausencia con su estado de objetivo y verificación.

### Proyectos Cloud, política git-only y costura con Compute 3.1

`cloud: true` exige un proyecto Cloud ya activado, remoto y receta conocidos y ninguna operación manual pendiente. **No traslada por sí solo el trabajo a otra máquina**. En un proyecto `git-only` el PC local rechaza la ejecución desatendida. Si el administrador habilita un host de compilación independiente, ejecuta allí AETHER con el repositorio autorizado. El identificador exacto `propietario/repositorio` se registra fuera del proyecto: valor de cadena `ExternalBuildRepository` en `HKLM\SOFTWARE\Aether` (Windows) o `/etc/aether/external-build-repository` (Unix, archivo y directorio de root sin escritura de grupo ni de otros).

La concesión permite publicar la fuente `aether/night-…` y despachar y consultar su lote temporal `aether-cloud/<batch>`. Solo vale el SHA probado. En Cloud, `/merge` transfiere **un** lote a revisión humana: no crea la PR ni ejecuta `Promote`. Sigue el [flujo Cloud](cloud-integration.md) para aprobar y entregar. Un descarte requiere verificar las referencias temporales y el recibo; ante dudas se conservan para inspección.

El contrato incorpora la costura desacoplada para **Aether Compute 3.1** (`execution_target`, `approval_sha`, `owner`, `epoch`, `FailureClass`, `RetryBudget`). Actualmente solo la ejecución `"local"` está activa; cualquier destino `remote_node` falla en cerrado (*fail-closed*) hasta que Compute 3.1 habilite la delegación autenticada entre máquinas, sin añadir transporte de red, SSH ni permisos nuevos.

---

## Encargos interactivos anteriores

Los encargos sin contrato nocturno conservan las misiones interactivas y sus reglas. No adquieren permisos de ejecución independiente ni de publicación. Las secciones siguientes describen **solo este flujo anterior**.

| Forma | `kind` | Cómo se dice | Qué hace AETHER |
|---|---|---|---|
| Mejora abierta | `mejora` | «implementa X, despliega agentes para desarrollar e iterar durante dos horas; cada vez que terminen, mira el trabajo realizado, piensa si se puede mejorar, si hay algo que agregar o probar, lanza otro agente y déjalo documentado» | Itera mientras haya algo que mejorar, agregar o probar, dentro de los límites. |
| Objetivo concreto | `objetivo` | «quiero dejar trabajando agentes para que hagan una copia de X programa» | Itera hasta que el objetivo está cumplido; entonces termina con un resumen. |

En ambas, AETHER convierte tu petición en un plan de pasos (opcional) y pide **una** confirmación con una tarjeta: el repositorio, la rama base, el objetivo, el plan y la **independencia** que le das (los límites). La tarjeta siempre te dice cómo cambiarla antes de confirmar.

## Los límites (la independencia de AETHER)

Los eliges con tus propias palabras, al pedir el encargo o después («cámbialo a 10 iteraciones»). Lo que no menciones conserva su valor anterior (o el predeterminado).

| Límite | Predeterminado | Cómo decirlo |
|---|---|---|
| Iteraciones (misiones lanzadas) | 5 (máximo 500) | «10 iteraciones», «hasta tres agentes», «sin límite de iteraciones» |
| Áreas | todas: rendimiento, diseño, seguridad, documentación, features, pruebas | «solo rendimiento y documentación», «limítate a diseño», «todas las áreas» |
| Cuota: gasto | sin tope | «no gastes el 20% de las cuotas» (puntos de cada suscripción desde que el encargo la vio por primera vez; si la ventana se reinicia, lo gastado antes sigue contando) |
| Cuota: techo de uso | 80 % | «sin pasarte del 70% de uso en todas mis suscripciones», «máximo 60% de uso» |
| Horas | sin tope | «durante 8 horas», «toda la noche» (10 h), «sin límite de tiempo» |
| Todo a la vez | | «6 iteraciones, solo rendimiento, no gastes el 20% de las cuotas, durante 9 horas» |

Cómo se aplican:

- **Iteraciones y horas** agotadas terminan el encargo con su informe (no es un error).
- **Un área fuera de lo que elegiste** rechaza esa misión; AETHER le dice al modelo por qué y le pide otra dentro de las áreas. Si tampoco acierta la segunda vez, el encargo queda en pausa con el motivo.
- **Un tope de cuota que escribiste nunca lanza a ciegas**: si el uso de la suscripción no se puede leer, o ya pasó el tope, esa misión no sale con ese agente. AETHER prueba con otro programa disponible (claude, codex, agy; OpenCode no informa cuota y con tu tope se rechaza) y, si todos están sobre el tope, **pausa** con la razón («claude va en 90 % de uso y el tope de uso es 80 %»).
- **El techo por defecto (80 %)** solo frena una suscripción cuya lectura lo supera («no pasar del 80 % de uso en las suscripciones que puedo leer (por defecto)»); un agente sin lecturas (OpenCode, o un equipo donde no se lee la cuota) sí se lanza. Si quieres que tampoco se lance a ciegas, escribe tu propio tope («sin pasarte del 80% de uso»).
- **Aviso al confirmar**: si escribiste un tope de cuota y en ese momento no se puede leer la cuota de ninguna suscripción, la tarjeta de inicio (y la de reanudar) añade «Ojo: ahora no puedo leer la cuota de ninguna suscripción; con tu tope de cuota el encargo se pausará en su primer lanzamiento.»
- Cambiar los límites de un encargo en marcha o en pausa pide confirmación (la tarjeta muestra «Antes» y «Después»). En uno que aún espera tu «sí», vuelve a mostrarse la tarjeta de inicio con los límites nuevos.

## Modo YOLO

Dilo con «modo YOLO», «no importa nada», «sin restricciones» o «sin ningún límite». AETHER **no tiene límites propios en ese modo**: ni iteraciones, ni áreas, ni cuota, ni horas. La tarjeta lo dice con todas sus letras antes de que confirmes. Para volver a la normalidad: «sin YOLO» o «modo normal».

Lo que **sigue valiendo** en YOLO (es lo que ya protege a cualquier misión):

- Nunca hace push ni merge.
- Solo trabaja dentro de tus raíces de trabajo (`/roots`).
- «Parar todo» pausa el encargo.
- El tope de `/budget`: si se agota, el encargo se pausa también en YOLO.

## Cómo trabaja

1. Tras tu «sí» el encargo pasa a `running` y el modelo recibe **una llamada acotada** (no un turno de chat; no usa herramientas y no bloquea tu chat): ve el objetivo, tus límites, el plan, las últimas entradas del registro y decide en JSON.
2. La decisión puede traer notas (revisión, prueba, propuesta, nota; con su área), pasos del plan ya hechos y el siguiente paso: **lanzar** una misión (programa, objetivo, área, restricciones, y si continúa desde la rama anterior o parte de la rama base) o **terminar** con un resumen. Lo que se le pide al modelo depende de la forma: en una *mejora abierta* sigue iterando mientras haya algo que mejorar, agregar o probar dentro de los límites; en un *objetivo concreto* prioriza cumplirlo y termina cuando esté cumplido y probado.
3. Rust valida la decisión contra tus límites y la ejecuta. Una respuesta ilegible o rechazada se reintenta una vez con el motivo; si falla otra vez, el encargo queda en pausa con «el modelo no decidió el siguiente paso».
4. Se lanza **una misión a la vez**, siempre en un worktree y una rama **nuevos** (el agente anterior podría seguir dentro de su árbol, así que nunca se comparte). Por defecto la siguiente continúa desde la rama de la anterior (así las mejoras se apilan), siempre que el árbol de la anterior esté limpio; si no lo está, la misión anterior falló o el modelo pide `fresh`, parte de la rama base. El lanzamiento pasa por el mismo camino que cualquier misión (comprobación previa del host de terminales, worktree, agente). A cada agente se le dice en su tarea «No hagas push ni merge.» y se le pide que escriba en el cuerpo de su commit qué hizo, qué probó y qué propondría mejorar. Cada lanzamiento queda en la auditoría como `workbench_mission_launch`.
5. Cuando la misión termina, AETHER lee su worktree real (commits, diff, árbol limpio o con cambios, cómo cerró), lo guarda en el registro y vuelve al paso 1.

## El informe de la mañana

Cada cambio reescribe el informe del encargo en `<carpeta de estado local>/aether/encargos/<id>.md` (en Windows, `%LOCALAPPDATA%\agent-radar\aether\encargos\<id>.md`). Contiene: el objetivo, el estado, la independencia usada, las iteraciones, el resumen final, el plan con sus pasos hechos, las **propuestas de mejora agrupadas por área** (diseño, rendimiento, seguridad, documentación, features y otras), las pruebas y el **registro completo** con la hora relativa de cada lanzamiento, resultado, revisión y pausa. Las notas y los commits se redactan (secretos fuera) y se acotan en tamaño.

También lo lees desde el chat con `workbench_report`, y `workbench_status` resume el estado.

## Cómo te avisa

En cada lanzamiento, resultado, pausa y cierre AETHER escribe un aviso en la conversación donde nació el encargo (queda en su historial) y, si es la conversación abierta, lo muestra al momento como cualquier otro aviso en segundo plano. Las pausas y el cierre mencionan la ruta del informe. Ninguno pide respuesta.

## Pausar, reanudar, cancelar

- **Pausar** (`workbench_pause`): al instante, sin preguntar. Una misión en curso sigue; lo que deje se anota en el registro, pero nadie despierta al modelo hasta reanudar.
- **Reanudar** (`workbench_resume`): pide confirmación (con los límites a la vista) y sigue pidiéndole al modelo el siguiente paso.
- **Cancelar** (`workbench_cancel`): al instante; no se lanza nada más. La misión en curso sigue; `stop_agent` la detiene.
- **Cambiar límites** (`workbench_limits`): con tus palabras, ver arriba.

## «Parar todo» y reinicios

- **«Parar todo»** pausa cada encargo en marcha («detenido por «parar todo»»). Una decisión que el modelo devuelva después ya no lanza nada. Reanudas cuando quieras; si reanudas mientras la decisión antigua aún se estaba calculando, al terminar esa AETHER vuelve a consultar al modelo con el estado actual (se lanza una sola misión).
- **Reinicio de AETHER**: un encargo que tenía una misión en curso, o que estaba decidiendo, queda en pausa («AETHER se reinició con la misión … en curso; revisa su estado y reanuda el encargo»). Cargarlo nunca lanza nada. Al reanudar, AETHER da por perdida la misión que no conoce, lo anota y le pide al modelo el siguiente paso mirando el estado real del repositorio.

## Qué no hace

- No hace push ni merge, ni siquiera en YOLO.
- No lanza fuera de tus raíces ni saltándose `/budget`.
- No pregunta durante el encargo: si algo no se puede decidir (cuota, presupuesto, un fallo al lanzar), pausa y te lo dice.
- No guarda el encargo fuera de la base de datos de AETHER: los encargos y su registro persisten entre reinicios (se conservan los 50 finalizados más recientes).

Código: [reglas puras](../src-tauri/src/aether/workbench.rs), [coordinador](../src-tauri/src/aether/workbench/coordinator.rs), [herramientas](../src-tauri/src/aether/workbench/tools.rs), [persistencia](../src-tauri/src/persistence/workbenches.rs). Catálogo de herramientas: [aether-native-tools.md](aether-native-tools.md#encargos-mesa-de-trabajo-autónoma).
