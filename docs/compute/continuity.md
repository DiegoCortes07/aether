# Continuar en otra máquina con un agente

Usa una [cuenta de agente de confianza](agent.md), distinta de la usada para compilar. `/llevar` envía **una tarea nueva**, no una sesión de terminal, una conversación ni credenciales. El equipo debe tener acceso al commit exacto y a su propia sesión de Codex, Claude Code, Antigravity, OpenCode o Gentle Shell. El usuario que opera la VM controla su facturación y la apaga; Compute no puede garantizar ni limitar lo que cobra el proveedor de modelos.

## Preparar y confirmar

1. Selecciona el proyecto en el radar o escribe la carpeta después del comando, por ejemplo `/llevar @"C:\trabajo\app" taller claude -- Revisa el parser de fechas y añade pruebas`. Elige `codex`, `claude`, `agy` (o `antigravity`), `opencode` o `gentle-shell` (o `gentle`). Si el equipo no tiene listo ese agente, la respuesta dice cuáles sí.
2. También puedes usar `/llevar taller claude <SHA completo> -- <resumen>` para elegir otro commit guardado. Sin SHA se exige un HEAD limpio. No se envían archivos al preparar esta propuesta. El resumen se conserva en el historial local de Compute, incluidas sus copias de seguridad: no incluyas secretos ni transcripciones. Se admiten hasta 4096 bytes en una línea. Los filtros de riesgo son preventivos, no una garantía de que no haya secretos.
3. Puedes consultar antes de confirmar con `/llevar comprobar <id> <huella> <usuario> <alias-de-sesión> sin-pago`. Es una consulta por SSH: se mandan el ID del intento y el proyecto, el SHA y el perfil solicitado (alias, versión y modelo), no el resumen ni su huella. El nodo comprueba la política, systemd, la versión del programa, el commit y si hay otro agente ocupado. No crea una reserva ni inicia un turno. Si falla la comprobación de la clave SSH, se bloquea el equipo. Una respuesta positiva no garantiza que la cuenta tenga acceso o cuota. La consulta no autoriza el envío del encargo.
4. Revisa el proyecto y el commit, el equipo y su huella, el usuario de Linux, la referencia de identidad de SSH, la cuenta declarada, la versión y el modelo. El modelo podrá leer el código y trabajar en su propia copia. **No confirmes** si la cuenta, el acceso a la red del modelo o el coste de la VM no están autorizados. La sonda no entra en la cuenta ni verifica el saldo.
5. Solo si coincide todo, usa la orden que muestra la tarjeta: `/llevar confirmar <id> <huella> <usuario> <alias-de-sesión> sin-pago`. La comprobación no equivale a aprobación ni garantiza que una condición siga vigente; el inicio vuelve a validar la política. La propuesta vence a los 15 minutos. Si cambia la identidad o el permiso, crea una nueva. No hay alternativa automática ni ejecución en el PC.

### Si el nodo rechaza la copia antes de iniciar

La cuenta del agente tiene un límite de 64 MiB por archivo, también mientras prepara Git. Revisa el **almacén de objetos del agente**: un paquete puede superar el límite aunque cada fichero del proyecto sea pequeño. El nodo comprueba también enlaces, tipos, profundidad, entradas y tamaño total. No reescribe el espejo original ni amplía el límite. Corrige la copia dedicada en el equipo antes de preparar otra propuesta. Un rechazo no es una espera por cuota.

## Si se agota la cuota

Esperar es la opción predeterminada. No se cambia de cuenta, no se reanuda el proceso y no se crea otro intento. Si quieres guardar lo que alcanzó a hacer, revisa `/llevar ver <id>`. Solo una espera por cuota confirmada muestra **`/llevar suspender <id> pausa-…`**. La huella de lanzamiento no sirve. Suspender pide al nodo cerrar ese intento con un paquete parcial; no es lo mismo que cancelar.

El PC registra la autorización **antes** de enviarla. El nodo exige el código de salida original y comprueba que el servicio ya no está activo antes de sellar. La suspensión se registra como trabajo incompleto, nunca como éxito. Si la respuesta se pierde o el nodo no es compatible, usa `/llevar actualizar <id>`: no deduzcas que se guardó el trabajo. Sin confirmación no se puede recoger. Un aviso de actividad no sustituye al recibo. Si pediste cancelar, no se autoriza la recogida parcial. Una suspensión confirmada permite [pedir el manifiesto del trabajo parcial](results.md#trabajo-parcial-tras-agotar-la-cuota) con `/llevar parcial <id>`.

## Al volver

- `/ausencia` muestra el último estado guardado (por proyecto o, sin selección, en este PC). No consulta el servidor ni envía avisos externos.
- [`/ausencia informe`](briefing.md) agrupa las tareas de agentes que requieren atención al volver, sin conectarse.
- [`/ausencia avisos`](notices.md) muestra esperas por cuota, pérdidas de contacto y resultados. Solo `visto <número>` los marca como leídos.
- [`/llevar actividad <id>`](agent-events.md) muestra los sucesos locales ordenados. Añade `actualizar` para traer los nuevos desde el nodo de ese intento sin modificar su estado.
- `/llevar ver <id>` muestra la tarjeta local. `/llevar actualizar <id>` consulta únicamente el equipo de esa tarea usando la identidad aprobada. No inicia una sesión nueva.
- La tarea tiene un límite de cuatro horas. Si el PC se desconecta, manda el supervisor del equipo. El vencimiento del plazo en el reloj del PC **no** confirma una parada.
- Una señal explícita de cuota deja la tarea en espera, sin reintento ni sustitución de modelo, sesión o cuenta. Si el nodo no respondió, se muestra «no se sabe». No repitas el lanzamiento: consulta el mismo identificador.
- `/llevar cancelar <id> <huella>` anula la propuesta o pide la parada de esa tarea. Espera la confirmación. Sirve también para cerrar una espera por cuota. Para volver a trabajar, prepara otro resumen y confirma otra vez.
- Que el agente haya terminado no certifica que el código sea correcto ni integra sus cambios. Los registros del agente permanecen en la cuenta remota.

## Revisar el resultado

Una vez que el nodo confirma el cierre correcto, `/llevar archivos <id>` comprueba lo guardado en el PC sin consultar al equipo. Si falta la oferta, `/llevar resultado <id>` solicita una oferta de los cambios. Revisa la base y el tamaño antes de autorizar `/llevar recoger <id> <huella del paquete>`. La [recogida reanudable](results.md) comprueba el paquete en una cuarentena local, sin modificar el proyecto.

## Continuar después de una espera por cuota

**Esperar es la opción predeterminada.** Si quieres cerrar ese intento sin perder lo que ya escribió el agente, revisa la tarjeta de `/llevar ver <id>`:

1. Usa `/llevar suspender <id> <huella de pausa>`. Solo se admite una salida por cuota y el nodo debe confirmar que el proceso dejó de estar activo. Si no recibes respuesta, usa `/llevar actualizar <id>`, no abras otro intento.
2. Pide `/llevar parcial <id>`. Si hubo cambios, recoge el paquete y revisa el [parche privado](results.md). La suspensión queda como trabajo **incompleto**; ni el cierre ni el parche demuestran que esté bien.
3. Si decides usar esos cambios, aplícalos tú en una carpeta adecuada partiendo de la base indicada. Crea un commit o una [instantánea privada](snapshot.md) con esa base como único padre y exactamente los mismos archivos, bytes y modos. Si no hubo cambios, usa el SHA de la base. La aplicación no modifica por ti el proyecto ni sus referencias.
4. El commit elegido debe estar también en la cuenta de agente del nodo. Si falta, el [envío](equipos.md) se autoriza por separado y tiene su propia huella. No hace falta publicar una rama.
5. Escribe `/llevar continuar <id-suspendido> <SHA local completo> -- <nuevo resumen>` con los 32 caracteres del identificador. Es una **propuesta local**: no contacta al equipo ni copia la conversación. Conserva el agente del intento anterior. Revisa de nuevo el destino, la cuenta, el trabajo y el plazo. La orden de confirmación inicia una sesión nueva solo si se mantienen las condiciones.

La continuación exige la misma identidad de servidor, perfil y permiso del proyecto. En Google, también necesita una [revisión vigente de la VM](manual-setup.md). La base de este PC admite una sola continuación confirmada por suspensión, incluso entre ventanas y aunque se pierda la respuesta o luego se cancele la nueva sesión. La tarjeta anterior muestra su identificador. No es un bloqueo global entre instalaciones ni detecta tareas que se vuelvan a redactar como encargos independientes.
