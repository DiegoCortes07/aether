# Continuar en otra máquina con Codex

Usa una [cuenta de agente de confianza](agent.md), distinta de la usada para compilar. Este modo envía **una tarea nueva**, no una sesión de terminal, una conversación ni credenciales. El equipo debe tener acceso al commit exacto y a su propia sesión de Codex. El usuario que opera la VM controla su facturación y la apaga; Compute no puede garantizar ni limitar lo que cobra el proveedor de modelos.

## Preparar y confirmar

1. Selecciona el proyecto en el radar o escribe la carpeta después del comando, por ejemplo `/llevar @"C:\trabajo\app" taller codex -- Revisa el parser de fechas y añade pruebas`.
2. También puedes usar `/llevar taller codex <SHA completo> -- <resumen>` para elegir otro commit guardado. Sin SHA se exige un HEAD limpio. No se envían archivos al preparar esta propuesta. El resumen se conserva en el historial local de Compute, incluidas sus copias de seguridad: no incluyas secretos ni transcripciones. Se admiten hasta 4096 bytes en una línea. Los filtros de riesgo son preventivos, no una garantía de que no haya secretos.
3. Revisa el proyecto y el commit, el equipo y su huella, el usuario de Linux, la referencia de identidad de SSH, la cuenta declarada, la versión y el modelo. El modelo podrá leer el código y trabajar en su propia copia. **No confirmes** si la cuenta, el acceso a la red del modelo o el coste de la VM no están autorizados. La sonda no entra en la cuenta ni verifica el saldo.
4. Solo si coincide todo, usa la orden que muestra la tarjeta: `/llevar confirmar <id> <huella> <usuario> <alias-de-sesión> sin-pago`. La propuesta vence a los 15 minutos. Si cambia la identidad o el permiso, crea una nueva. No hay alternativa automática ni ejecución en el PC.

## Si se agota la cuota

Esperar es la opción predeterminada. No se cambia de cuenta, no se reanuda el proceso y no se crea otro intento. Si quieres guardar lo que alcanzó a hacer, revisa `/llevar ver <id>`. Solo una espera por cuota confirmada muestra **`/llevar suspender <id> pausa-…`**. La huella de lanzamiento no sirve. Suspender pide al nodo cerrar ese intento con un paquete parcial; no es lo mismo que cancelar.

El PC registra la autorización **antes** de enviarla. El nodo exige el código de salida original y comprueba que el servicio ya no está activo antes de sellar. La suspensión se registra como trabajo incompleto, nunca como éxito. Si la respuesta se pierde o el nodo no es compatible, usa `/llevar actualizar <id>`: no deduzcas que se guardó el trabajo. Sin confirmación no se puede recoger. Un aviso de actividad no sustituye al recibo. Si pediste cancelar, no se autoriza la recogida parcial. Una suspensión confirmada permite [pedir el manifiesto del trabajo parcial](results.md#trabajo-parcial-tras-agotar-la-cuota) con `/llevar parcial <id>`.

## Al volver

- `/ausencia` muestra el último estado guardado (por proyecto o, sin selección, en este PC). No consulta el servidor ni envía avisos externos.
- [`/ausencia informe`](briefing.md) agrupa las tareas de Codex que requieren atención al volver, sin conectarse.
- [`/ausencia avisos`](notices.md) muestra esperas por cuota, pérdidas de contacto y resultados. Solo `visto <número>` los marca como leídos.
- [`/llevar actividad <id>`](agent-events.md) muestra los sucesos locales ordenados. Añade `actualizar` para traer los nuevos desde el nodo de ese intento sin modificar su estado.
- `/llevar ver <id>` muestra la tarjeta local. `/llevar actualizar <id>` consulta únicamente el equipo de esa tarea usando la identidad aprobada. No inicia una sesión nueva.
- La tarea tiene un límite de cuatro horas. Si el PC se desconecta, manda el supervisor del equipo. El vencimiento del plazo en el reloj del PC **no** confirma una parada.
- Una señal explícita de cuota deja la tarea en espera, sin reintento ni sustitución de modelo, sesión o cuenta. Si el nodo no respondió, se muestra «no se sabe». No repitas el lanzamiento: consulta el mismo identificador.
- `/llevar cancelar <id> <huella>` anula la propuesta o pide la parada de esa tarea. Espera la confirmación. Sirve también para cerrar una espera por cuota. Para volver a trabajar, prepara otro resumen y confirma otra vez.
- Que Codex haya terminado no certifica que el código sea correcto ni integra sus cambios. Los registros del agente permanecen en la cuenta remota.

## Al volver

Una vez que el nodo confirma el cierre correcto, `/llevar archivos <id>` comprueba lo guardado en el PC sin consultar al equipo. Si falta la oferta, `/llevar resultado <id>` solicita una oferta de los cambios. Revisa la base y el tamaño antes de autorizar `/llevar recoger <id> <huella del paquete>`. La [recogida reanudable](results.md) comprueba el paquete en una cuarentena local, sin modificar el proyecto.
