# Mesa de trabajo autónoma (encargos)

Un **encargo** es trabajo que AETHER sigue haciendo solo cuando el turno de chat ya terminó: lanza una misión de agente, espera a que termine, revisa lo que dejó, anota pruebas y propuestas de mejora, y lanza la siguiente. Se detiene cuando el encargo está cumplido o cuando llega a los límites que tú elegiste. Está pensado para que puedas irte a dormir: tras tu único «sí» inicial, AETHER no vuelve a pedirte permiso.

Un encargo **no amplía permisos**. Las protecciones de siempre siguen en pie: nunca hace push ni merge (eso sigue siendo una confirmación tuya aparte), solo trabaja en repositorios dentro de tus raíces, «parar todo» lo detiene y el tope de `/budget` lo pausa. El [modo YOLO](#modo-yolo) quita los límites del propio encargo, no estas protecciones.

> **Para desarrollo:** el [laboratorio de iteración nocturna](../scripts/overnight-lab/README.md) prepara tres experimentos externos sobre continuidad, verificación y crítica visual. No añade modos al producto ni acredita aún que se pueda cerrar la terminal durante un encargo.

## Las dos formas de pedirlo

| Forma | `kind` | Cómo se dice | Qué hace AETHER |
|---|---|---|---|
| Mejora abierta | `mejora` | «implementa X, despliega agentes para desarrollar e iterar durante toda la noche; cada vez que terminen, mira el trabajo realizado, piensa si se puede mejorar, si hay algo que agregar o probar, lanza otro agente y déjalo documentado» | Itera mientras haya algo que mejorar, agregar o probar, dentro de los límites. |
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
