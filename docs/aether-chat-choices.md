# Opciones del chat y briefs de misión

Los botones de una respuesta normal son sugerencias de conversación. Un clic o el número de un botón visible llena el campo de entrada con un borrador editable. No se envía nada hasta que pulses Enter. No cambian el proveedor, no ejecutan comandos, no seleccionan archivos y no sustituyen una confirmación. Una tarjeta de aprobación conserva sus propios botones y reglas.

Para identificar un brief, indica la ruta relativa exacta en la conversación del proyecto, por ejemplo: «El brief es `docs/Mission Brief.md`». Pon entre comillas o acentos graves las rutas con espacios. Radar comprueba que la ruta nombre un archivo Markdown o de texto en el proyecto, sin buscar un archivo con el mismo nombre en otra carpeta. Si no puede verificar un único destino, solicita aclaración.

La opción **Ese archivo es el brief: el agente debe cumplirlo** se vincula a esa ruta, la conversación y la propuesta vigente. El número del botón o un clic elige esa vinculación; escribir su etiqueta no lo hace. Radar muestra la ruta elegida: no tienes que volver a escribirla. Pide explícitamente la misión en ese proyecto (por ejemplo, «Lanza una misión para agregar una prueba» o `/mission <repo> <tarea>`). La selección dura cinco minutos y sirve para un solo turno; un mensaje no relacionado, una cancelación, un cambio de conversación o deshacer el intercambio la invalida.

El botón no inicia agentes, no lee ni reenvía el contenido y no aprueba la misión. Al preparar el despacho, el preflight comprueba el brief elegido incluso si el modelo omite la ruta o propone otra. El contenido del commit se muestra para aprobarlo antes de crear el worktree.
