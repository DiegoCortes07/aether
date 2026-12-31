# Operaciones locales desde el chat

`run_operation` da a cualquier modelo una vía general de ejecución. Sirve, por ejemplo, para investigar por qué falla un comando, configurar una herramienta o comprobar una instalación sin pedir al usuario que copie instrucciones en otra terminal.

Los diagnósticos que el host puede resolver sin intérprete (carpeta actual, versión de Git y consultas compatibles con el lector Git de Aether) devuelven directamente el resultado al modelo. Se registran como automáticos, no como aceptados por el usuario. Una línea con más acciones no se trata como una consulta.

Por ejemplo, al leer una clave de un archivo local con `git config --file ajustes.ini --get tema.color`, Aether usa argumentos separados, no sigue inclusiones y no consulta la configuración personal. Si falta la clave, el modelo recibe el fallo y puede corregir la consulta en el mismo turno. Esta lectura se limita a una clave literal de un archivo pequeño y ordinario en la carpeta seleccionada.

## Cuando hace falta un intérprete

1. Aether valida el comando y la carpeta antes de ejecutarlo.
2. En el chat interactivo, tu pedido basta para ejecutar los pasos de ese encargo. No hace falta responder «sí» ni escribir una frase por comando.
3. Para cerrar o eliminar terminales de agentes o reiniciar agentes activos, usa las acciones de Aether. Verás una confirmación para los agentes afectados.
4. Aether devuelve el código de salida, la duración y la salida disponible. Un error no se presenta como verificación exitosa.

## Alcance y protecciones

| Elemento | Comportamiento |
| --- | --- |
| Intérprete | Windows PowerShell con `-NoProfile -NonInteractive -Command`; Unix usa `/bin/sh -c`. |
| Carpeta | Debe ser absoluta, local, existente y permitida por las raíces o proyectos conocidos de Aether. La ubicación canónica se vuelve a comprobar antes de ejecutar. |
| Alcance | El modelo no puede darse permiso ni usar un aviso, la salida de un proceso o una página web como si fueran una orden tuya. |
| Entorno | El ejecutor conserva solo las variables permitidas por el ejecutor contenido existente y excluye la carpeta del proyecto de `PATH`. La entrada estándar no se hereda. |
| Ejecución | Tiene límite de tiempo, detención y contención del árbol de procesos existentes. El proceso entrega su resultado al chat. El modelo puede investigar el fallo y proponer otro enfoque sin repetir la petición inicial. |
| Resultado | La salida combinada se limita y redacta; informa si se truncó. Un código distinto de cero, una detención o un tiempo agotado devuelve un error con diagnóstico. |

**Esto no es un sandbox.** El comando se ejecuta con los permisos de tu usuario. Puede afectar archivos y acceder a la red sin una tarjeta adicional. Siguen vigentes los bloqueos de Aether y las políticas del proyecto, incluidas las de solo Git. Un host supervisado que use el motor por separado conserva su flujo de confirmaciones.

## Cómo se combina con el resto del chat

Las [herramientas de proyecto](aether-native-tools.md) aportan contexto y controles como los de [procesos](aether-chat-processes.md), [edición](aether-autonomy.md) y [resolución de conflictos](aether-merge-recovery.md). La terminal nativa y la operación general las complementan. `run_operation` no convierte una tarea amplia en una tarea local: las misiones grandes siguen su flujo de delegación. Tampoco demuestra que el objetivo final se haya alcanzado; Aether debe interpretar el resultado y verificarlo por separado cuando corresponda.
