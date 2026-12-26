# Mesa de trabajo autónoma (encargos)

**Un encargo nocturno prepara candidatos para tu revisión. No integra en la base.** Pide el trabajo en el chat, revisa la única tarjeta inicial y confirma por escrito. Puedes cerrar la TUI cuando el proceso independiente confirme el arranque. El equipo debe permanecer encendido. Si se suspende, el reloj del encargo sigue avanzando.

> Ejemplo: «En mi repositorio de notas sobre la rama main, implementa estas dos pistas independientes: buscar por etiqueta y exportar una nota a texto. Usa Codex y Claude, ejecuta node --test, hasta cuatro iteraciones durante la noche. No publiques nada».

El **worktree** es una carpeta de trabajo de Git con rama propia. Las pistas no comparten carpeta ni incorporan entre sí sus commits. El identificador **SHA** fija el commit que se verificó, aunque después se mueva una rama.

## Elige cómo dividir el trabajo

| `kind` | Ejemplo | Resultado |
|---|---|---|
| `objetivo` | «Añade exportación a texto y conserva los acentos» | Una pista G1 con criterios verificables. Si declaras un benchmark, debe demostrar una mejora. |
| `mejora` | «Haz tres pasadas visuales» o «dame tres variantes» | `encadenado` continúa desde el último SHA revisado de V1. En `variantes`, V1, V2 y V3 parten de la misma base. |
| `pistas` | «Una carpeta de trabajo por idea» | F1, F2… independientes. Antes de editar, cada una documenta arquitectura, invariantes, criterios y una prueba o demo reproducible. |
| `descubrimiento` | «Propón hasta tres mejoras de lectura» | El explorador propone pistas P1, P2… con referencias reales. AETHER filtra duplicados, propuestas sin evidencia y rendimiento sin benchmark. |

### Qué estás autorizando

La tarjeta incluye el texto del turno, las ideas o criterios, la rama y su SHA, los ejecutores y sus alternativas, los comandos exactos, el plazo y la reserva de cierre. **Rechaza y pide otro encargo si falta algo**. El contrato nocturno no admite cambios en marcha. Una receta ejecuta código del proyecto, no es un entorno aislado de seguridad. Utiliza un equipo de confianza y revisa los comandos antes de autorizar.

El coordinador es código Rust: no tiene herramientas de chat. Lanza una sesión estructurada por intento, no una terminal interactiva. Se admiten `claude`, `codex`, `agy` y `gentle-shell` con perfil de sesión. Incluye Claude o Codex para las etapas de solo lectura; la crítica con imágenes requiere Codex. La lista es cerrada: AETHER no añade proveedores si se agota la cuota. Una cuota no medible no equivale a gasto cero.

La forma estructurada de `workbench_start` contiene `executors` y `checks`. Aquí tienes un ejemplo de argumentos, no un comando de terminal:

```json
{
  "repo": "C:/proyectos/notas",
  "base_branch": "main",
  "kind": "pistas",
  "mode": "independiente",
  "objective": "Buscar por etiqueta y exportar a texto",
  "plan": ["Buscar por etiqueta", "Exportar una nota a texto"],
  "executors": [{"program":"codex"}, {"program":"claude"}],
  "checks": [["node","--test"]],
  "limits": "toda la noche, 4 iteraciones",
  "attempt_timeout": 1800,
  "reserve_seconds": 900,
  "max_fixes": 2
}
```

- `count` fija el máximo de propuestas, pasadas o variantes. En `pistas` cuenta la lista de ideas. Cada implementación o corrección consume una iteración.
- `deadline_ms` es la hora límite absoluta en milisegundos desde la época Unix. Sin horas declaradas son 10 h. Al entrar en la reserva solo se completan verificaciones y críticas. Un fallo admite hasta dos correcciones, siempre en otro árbol. Si continúa el mismo ejecutor sobre su propia entrega, reanuda su sesión. Nunca se reutiliza una sesión para otra pista, una variante independiente ni la crítica.
- `benchmark` es una lista de argumentos como `["node","bench.mjs"]`. Ejecuta la misma receta en la base y en el candidato. El programa hace el calentamiento, las repeticiones y la agregación; debe imprimir solo JSON, por ejemplo `{"value":100,"metrics":{"rss":10}}`. Menos es mejor. Si la reducción no supera `noise_pct` (5 por defecto) o empeora una métrica secundaria, el resultado es **Experimento sin mejora**.
- `visual` es otra lista de argumentos. El renderizador del proyecto debe escribir un PNG en `AETHER_VISUAL_OUTPUT` con el mismo escenario, tamaño y datos en las dos revisiones. El crítico recibe las dos imágenes, el diff, los criterios y la petición literal. Sin capturas no hay aprobación visual. El [laboratorio](../scripts/overnight-lab/README.md) incluye una prueba web reproducible.
- Declara rendimiento e interfaz en encargos separados. Las recetas aceptan `git status --porcelain`, `git diff --check`, `git rev-parse HEAD`, `cargo build|check|test|bench` con opciones de compilación acotadas, `node --test` o `node [--test] ruta/al/script.cjs` (también `.js` y `.mjs`). No admiten intérpretes de comandos, código en línea ni acciones de publicación. Los procesos locales reciben un entorno limitado, sin tokens heredados ni transporte Git. Esto no aísla el sistema de archivos ni la red: ejecuta solo código de confianza, en un host dedicado si necesitas aislamiento.

### Seguimiento y decisiones

Pide el estado o el informe con el identificador del encargo. La cola procesa los proyectos de forma secuencial. Pausar detiene el intento activo; reanudar exige confirmación escrita. Cancelar termina el encargo. Un lanzamiento sin respuesta queda registrado como incierto y no se repite a ciegas. Si el equipo se reinicia, abre la TUI para reconciliar la cola.

El informe distingue entrega, verificación mecánica y revisión independiente. Un intento posterior fallido no sustituye al último candidato válido. Ningún resultado del agente sustituye a los checks de Git. En los ejemplos sustituye `abc123` por el identificador de tu encargo.

| Escribe | Efecto |
|---|---|
| `/diff abc123:F1` o `/diff abc123:V1@SHA` | Inspecciona una sola pista: el último candidato válido o un SHA completo ya revisado. |
| `/merge abc123:F1,F3` | Solicita confirmación. Comprueba la base, verifica la combinación antes de avanzar la rama local y limpia únicamente árboles integrados sin cambios. Si hay conflictos, no avanza la base. Selecciona juntas las pistas que quieras integrar. Si se interrumpe el registro de la decisión, repite el mismo `/merge` con la selección original: se comprueba el SHA guardado sin duplicar la integración, incluso si después hubo otros commits. Si la base avanzó sin incluir la integración pendiente, `/discard` permite anular esa intención y descartar solo las pistas elegidas, previa confirmación. La rama y los commits ajenos no se modifican. |
| `/discard abc123:F2` | Pide confirmación de eliminación. Conserva el informe y el diario. No fuerza el borrado de carpetas con cambios o de intentos inciertos. |

### Proyectos Cloud y política git-only

`cloud: true` exige un proyecto Cloud ya activado, remoto y receta conocidos y ninguna operación manual pendiente. **No traslada por sí solo el trabajo a otra máquina**. En un proyecto `git-only` el PC local rechaza la ejecución desatendida. Si el administrador habilita un host de compilación independiente, ejecuta allí AETHER con el repositorio autorizado. El identificador exacto `propietario/repositorio` se registra fuera del proyecto: valor de cadena `ExternalBuildRepository` en `HKLM\SOFTWARE\Aether` (Windows) o `/etc/aether/external-build-repository` (Unix, archivo y directorio de root sin escritura de grupo ni de otros).

La concesión permite publicar la fuente `aether/night-…` y despachar y consultar su lote temporal `aether-cloud/<batch>`. Solo vale el SHA probado. En Cloud, `/merge` transfiere **un** lote a revisión humana: no crea la PR ni ejecuta `Promote`. Sigue el [flujo Cloud](cloud-integration.md) para aprobar y entregar. Un descarte requiere verificar las referencias temporales y el recibo; ante dudas se conservan para inspección.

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
