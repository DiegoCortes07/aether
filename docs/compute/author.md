# Aviso manual a una misión local

`/compilar avisar <id>` prepara una vista previa únicamente cuando Compute puede demostrar fallos nuevos, completos y atribuibles a pruebas frente a una base comparable. La vista previa contiene el texto exacto que se enviaría y nombra la misión local cuyo dueño vigente coincide con el SHA. Confirma por separado que esa misión corresponde a quien hizo el cambio; Aether no lo deduce.

Para autorizar un solo intento, escribe la línea `confirmar` que aparece en la vista previa. La confirmación vence a los diez minutos y se invalida si cambia el recibo, la revisión, el contenido o la identidad de la misión. La reserva queda guardada antes del envío: un error o una confirmación perdida no se reintenta. No se envían logs ni comandos, y no se contacta automáticamente con una misión.

El aviso usa prefijos de commit, proyecto y entorno para identificar el fallo. La autorización conserva las identidades completas. Si Aether está ocupado, hay una pregunta pendiente en la terminal, falta el registro de auditoría o no se puede acreditar una única sesión vigente, no escribe. La escritura emplea el mismo control de dueño y la misma auditoría que los mensajes confirmados.

Un reintento posterior del mismo proyecto, destino, commit, receta y flujo invalida el aviso anterior aunque siga en curso, termine incompleto, falle o no tenga datos comparables. Revisa el recibo más reciente y solicita otra vista previa solo si aún muestra fallos nuevos completos. Una vista previa vieja se revoca al intentar confirmarla; ningún reintento se inicia automáticamente.
