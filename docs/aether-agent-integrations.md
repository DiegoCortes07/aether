# Integrar el trabajo de los agentes en cada proyecto

Para integrar el trabajo del proyecto actual, escribe **«mergea todos los cambios, déjalos en el main»**. AETHER usa solo ese proyecto si puede identificarlo sin ambigüedad y muestra **una tarjeta** con el repositorio, las ramas y las comprobaciones. Si hay varios proyectos posibles, nombra la carpeta del proyecto; AETHER no ampliará una petición ambigua a todos.

Para integrar todos los proyectos de forma explícita, escribe **«Integra todo lo que hicieron TODOS los agentes en su respectivo proyecto en main»** o **«integra en todos los proyectos sus ramas para dejar todo en main»**. AETHER muestra **una tarjeta** con el orden, los repositorios, las ramas y las comprobaciones. Si prefieres otro alcance, nombra los proyectos y el orden en el chat.

1. Revisa qué entrará en cada `main` y qué quedará fuera. Todavía no se ha fusionado nada.
2. Escribe **sí** para autorizar solo ese plan, incluida la resolución de conflictos que indica la tarjeta, o **no** para cancelarlo. Puedes tomarte el tiempo que necesites mientras siga abierta la pregunta. Una respuesta de voz no puede aprobar la integración.
3. Sigue trabajando. AETHER procesa los proyectos uno a uno en segundo plano, en un subproceso separado por proyecto. Antes de fusionar, vuelve a comprobar las ramas, la base y las verificaciones que autorizaste. Pregunta **«¿Cómo va la integración?»** o **«¿Quedó todo bien con la integración?»** en el mismo chat para consultar el avance o el último informe.

El resultado distingue proyectos completos, parciales, omitidos y con errores. Solo cuenta como completo un proyecto si todas sus ramas pendientes se integraron y pasaron las comprobaciones. Si un proyecto falla, AETHER sigue con los demás que autorizaste: no deshace las integraciones que ya pasaron sus comprobaciones. El informe final se conserva en el registro local de ese chat. Si la aplicación se cerró sin registrar el resultado, no se deduce éxito ni se vuelve a ejecutar la orden.

## Si dos ramas chocan

AETHER conserva la fusión en una copia temporal. Por cada bloque de texto en conflicto, el subagente recibe el nombre del archivo, el bloque y hasta tres líneas de contexto a cada lado. Usa el motor y modelo indicados en la tarjeta, sin cambiar de proveedor. No recibe herramientas ni ejecuta Git: solo propone el texto que sustituirá al bloque.

AETHER comprueba la respuesta y los padres del commit, continúa con las demás ramas y ejecuta la verificación completa **una vez sobre el resultado conjunto**. El chat muestra cuándo interviene el subagente y cuántos bloques resolvió. No hace falta otra confirmación por rama.

Si encuentra datos protegidos, conflictos no textuales, una respuesta ambigua o un cambio en el plan, detiene ese proyecto sin avanzar su `main` e informa del motivo. Lo mismo ocurre si no hay un motor disponible o falla la verificación. Los demás proyectos del plan siguen su curso. El comando manual `resolve_worktree_conflicts` conserva su confirmación independiente.

## Qué entra en el plan

- Proyectos conocidos y repositorios directamente bajo las raíces de trabajo, sin recorrer recursivamente el disco. Un proyecto visto en el historial no concede permiso de escritura fuera de las raíces. Dos worktrees del mismo repositorio cuentan una sola vez.
- Ramas locales pendientes de misiones y de espacios de nombres de agentes: `aether/`, `agent/`, `agents/`, `mission/`, `codex/`, `claude/`, `opencode/` y `gemini/`. Incluye ramas sin worktree. Un prefijo no demuestra quién hizo el commit: revisa la lista antes de aceptar. Para otras ramas, pide explícitamente la integración de ese proyecto y esas ramas.
- Solo se integra en la rama local `main`, con estrategia de fusión y verificación `full` de la base. La fusión se prepara en un worktree temporal incluso si hay una sola rama. `main` solo avanza al commit que pasó las pruebas. Una comprobación ausente o fallida, un conflicto, un agente trabajando o cambios sin commit no autorizan saltarse la protección. Si cambian los commits o el plan, pide otro plan para revisar el nuevo estado.
- No se descartan cambios, ni se borran ramas o worktrees del usuario, ni se hace push. Una publicación requiere su propia autorización.

## Herramientas del chat

`integrate_agent_projects` recibe **una** alternativa: `{"all_projects":true}` solo tras una petición explícita de todos los proyectos, o `{"folders":["ruta absoluta de A","ruta absoluta de B"]}` para el alcance indicado. Una lista vacía, un parámetro desconocido o los dos alcances a la vez no autorizan nada. Si el proyecto actual no se identifica con claridad, pide que el usuario lo nombre; no uses `all_projects` como alternativa. `agent_integration_status` no lleva argumentos y es de solo lectura.

Para esperar a que terminen agentes que siguen trabajando o recompilar después, consulta la [integración programada](aether-worktrees.md).

## Avance encima del chat

Durante una integración, la cabecera muestra el proyecto actual y el siguiente. Al terminar un paso verificado, aparece una marca ✓ y se tacha la tarea. Los pasos parciales, omitidos o fallidos no se tachan. Cuando termina el plan, el informe queda en el chat y [el modelo sigue solo](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo) con lo que pediste.

En otras tareas de varios pasos, la cabecera sigue el plan activo. Si una tarea sale de la lista sin un resultado confirmado, no se marca como hecha.
