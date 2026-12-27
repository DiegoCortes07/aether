# Qué cuenta como tarea terminada

Un turno puede acabar mientras el proceso sigue abierto o mientras quedan subagentes/procesos en segundo plano. Aether anuncia la tarea terminada solo cuando recibe una **declaración explícita del agente raíz**, sin una pregunta o permiso pendiente y sin espera de trabajo observado. Un `TurnEnd`, una consola en silencio o un código de salida no sustituyen esta declaración.

## Contrato de declaración

En el último renglón de un mensaje del asistente raíz debe aparecer exactamente una de estas marcas:

```text
AETHER:TASK_DONE
RAMA LISTA PARA INTEGRAR: sí
```

La línea no debe ser un ejemplo dentro de un bloque Markdown sin cerrar. La evidencia debe ser un mensaje de asistente con texto capturado que cumpla el contrato. No cuentan prompts, salida de herramientas, mensajes de subagentes ni una línea presente solo en un resumen de actividad. Si el adaptador no entrega el texto con fiabilidad, el evento queda fuera del alcance o el agente no emite la marca, Aether no puede confirmar la finalización.

Codex puede recortar el texto de mensaje al límite de captura: si el mensaje alcanza ese límite, Aether no puede demostrar que la marca fuera el último renglón y no la acepta.

## Por qué “terminó el turno” no es “terminó la tarea”

Los cinco arneses de la [matriz de adaptadores](adapters.md) pueden generar un evento `TurnEnd`, y también puede terminar un turno por interrupción. Ese evento solo marca el límite observado del turno. El CLI puede seguir vivo, el agente puede volver a trabajar y una herramienta puede no haber reportado resultado. La salida de un proceso terminal pertenece a otro ciclo de vida, descrito en [Host de terminales](terminal-host.md).

| Señal | Qué se puede afirmar |
|---|---|
| Declaración reconocida | El agente raíz declara terminada la tarea; no certifica pruebas, exactitud ni autorización para integrar. |
| `TurnEnd` | El turno del proveedor terminó o se interrumpió según su adaptador. |
| Terminal silenciosa o proceso salido | Hubo silencio/salida; por sí solo no demuestra declaración ni éxito de la tarea. |
| Orden o edición observada | Se vio actividad; no prueba por sí sola que el cambio esperado se aplicó o se validó. |
| Espera de hijo o proceso | El turno raíz puede quedar como una pausa/espera, no como finalización. |

## Progreso del roster de misiones

El roster muestra **5/5** en verde y, si hay espacio, **Terminó** cuando la sesión de la misión contiene un informe final del agente principal y la actividad más reciente no lo contradice. Esto indica que el agente terminó su trabajo, **no** que la rama esté lista para integrar. No concede permisos ni da por aprobadas las pruebas pendientes.

Además de `AETHER:TASK_DONE` y `RAMA LISTA PARA INTEGRAR: sí`, el roster reconoce `SIN CAMBIOS` con motivo y `RAMA LISTA PARA INTEGRAR: no` cuando solo queda verificar (por ejemplo, «falta validación externa», «pendiente la verificación completa» o «faltan pruebas y compilación en otra máquina»). Un `no` vacío, un fallo, un bloqueo o una pregunta no son finalización.

La proyección usa la sesión enlazada a la misión y descarta una declaración si luego aparece trabajo, interrupción o error, o si hay herramientas o hijos pendientes. Un fin de sesión limpio posterior no borra un informe final fiable. Un código de salida, silencio o `TurnEnd` por sí solos no prueban finalización. La ambigüedad de una misión activa y una etapa ya lista para integrar se conservan tal como están.

## Esperas, preguntas y trabajo posterior

Aether conserva las preguntas sin responder y solicitudes de permiso pendientes como bloqueos. Una declaración concurrente con un bloqueo no se eleva a finalización. Asimismo, se registra si el turno que terminó lanzó subagentes o procesos en segundo plano; mientras exista trabajo observado, la vista indica qué espera. La actividad posterior del agente raíz cancela una marca pendiente de finalización. La ventana de notificación tampoco es un compromiso permanente: Aether puede cambiar de estado ante nueva actividad o un resultado de verificación fallido.

Los eventos llegan de forma asíncrona y pueden faltar por desconexión o límites del proveedor. Por eso la ausencia de una espera visible no demuestra que no haya más trabajo en una fuente que Aether no observó.

Si una misión desaparece del listado del host, Aether sigue consultando la misma terminal. Ni una lista vacía ni un identificador ambiguo confirman una salida. Cuando la terminal reaparece, la vigilancia continúa. Si vence el plazo de vigilancia (24 horas), el aviso indica ese límite y no recomienda integrar la rama, aunque ya tenga commits y el árbol esté limpio.

Un aviso de silencio tampoco ofrece `/merge` ni desbloquea una integración aplazada. La vigilancia continúa aunque la pantalla no cambie. Si el observador todavía está recuperando eventos, Aether no usa el cierre de un turno anterior como resultado. Cuando se confirma el cierre del turno o la salida del agente, puede avisar aunque el último commit no haya cambiado.

Si el agente declara `RAMA LISTA PARA INTEGRAR: no`, un árbol limpio no contradice ese aviso. Un nuevo encargo o una nueva llamada del agente retira la recomendación anterior de la bandeja; un simple redibujado de la pantalla no.

## Cómo usar el aviso

Trata el aviso como una declaración del agente y verifica el trabajo de forma independiente:

1. Revisa los archivos y el alcance solicitados.
2. Ejecuta las comprobaciones del proyecto apropiadas y registra fallos o pruebas no ejecutadas.
3. Decide por separado si se debe integrar, publicar o cerrar el proceso.

Aether no usa la marca para convertir pruebas no ejecutadas en éxito, no infiere autorización para un commit o merge y no reemplaza el estado de Git. Código: `src-tauri/src/model.rs` (`AgentEvent::declares_task_done`) y `src-tauri/src/tui/finished.rs` (agregación de declaración, bloqueos y esperas).

## Cuando falta una declaración

Si Radar observa el cierre de una sesión raíz reciente (evento de fin o salida comprobada en su terminal) y no encuentra la declaración, busca indicios concretos. Un turno en pausa, el silencio y una consola que sigue ejecutando al agente no bastan. El aviso del chat describe lo observado, no atribuye los cambios al agente ni da por perdida la tarea:

- Muestra el recuento de cambios sin commit y si la rama local tiene commits que no están en `main` o `master`. No consulta la red. Fuera de las raíces, necesita el [permiso de lectura del worktree](aether-worktrees.md); el aviso no lo concede.
- Si la comprobación más reciente de esa sesión y proyecto falló, dice «la última prueba registrada terminó con fallos». No ejecuta pruebas ni asegura que sigan fallando. No copia comandos, archivos ni salidas de la comprobación.
- Sin indicios no hay aviso. Se guarda una sola vez por episodio, incluso si se vuelve a abrir el chat. Un nuevo encargo en la misma sesión puede generar otro.

El borrador **Reanuda la sesión …** usa la referencia corta de World para los identificadores largos. Al enviarlo, Radar comprueba que identifica una única sesión, que se puede reanudar y muestra la tarjeta habitual. No abre la terminal por su cuenta ni convierte un permiso de lectura de Git en permiso para iniciar agentes.
