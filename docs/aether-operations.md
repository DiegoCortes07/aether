# Operaciones locales desde el chat

`run_operation` da a cualquier modelo una vía general de ejecución. Sirve, por ejemplo, para investigar por qué falla un comando, configurar una herramienta o comprobar una instalación sin pedir al usuario que copie instrucciones en otra terminal.

**En el chat interactivo, tu pedido basta** para ejecutar todos sus pasos. No hace falta responder «sí» ni escribir una frase por comando. Aether solo pregunta cuando algo [no tiene vuelta atrás](#lo-que-no-tiene-vuelta-atrás).

## Qué pasa con cada comando

1. Aether revisa el comando y la carpeta. Si no se puede ejecutar, el modelo recibe el motivo y qué puede hacer.
2. Lo pone en marcha como un [proceso del chat](aether-chat-processes.md), con su identificador (`p1`), y espera hasta **20 segundos**.
3. Si termina en ese tiempo, el modelo sigue con el resultado. Si tarda más, sigue en marcha sin retener el turno, y [el modelo vuelve solo](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo) cuando acaba. Para lo que se sabe que tarda, el modelo puede no esperar (`background`).
4. El resultado trae el código de salida, la duración y la salida disponible. Un error no se presenta como éxito: el modelo puede investigarlo y probar otra cosa sin que repitas la petición.

**Ctrl+X** durante la espera detiene el comando. Si ya sigue por su cuenta, solo corta el turno: el comando se detiene con `/kill p1` o al cerrar AETHER, junto con todo lo que haya abierto.

El modelo recibe hasta 12 000 bytes: el principio y el final. AETHER conserva la salida de los últimos 20 trabajos del chat, hasta 1 MiB de cada uno y con las claves tapadas, también después de que terminen. `background_status` lee cualquier parte con `id`, `from_line` y `lines`. Se pierde al cerrar AETHER.

Un comando puede tener varias líneas y hasta 8192 caracteres. Sin carpeta es sobre el PC («¿cuánta memoria queda?»): empieza en una carpeta vacía que se borra al terminar.

## Consultas que no necesitan intérprete

Los diagnósticos que el host puede resolver por sí mismo (carpeta actual, versión de Git y consultas compatibles con el lector Git de Aether) devuelven directamente el resultado al modelo. Se registran como automáticos, no como aceptados por el usuario. Una línea con más acciones no se trata como una consulta.

Por ejemplo, al leer una clave de un archivo local con `git config --file ajustes.ini --get tema.color`, Aether usa argumentos separados, no sigue inclusiones y no consulta la configuración personal. Si falta la clave, el modelo recibe el fallo y puede corregir la consulta en el mismo turno. Esta lectura se limita a una clave literal de un archivo pequeño y ordinario en la carpeta seleccionada.

## Qué pasa según el proyecto

Un comando que solo lee pasa siempre: procesos, archivos, disco, red, Git y `gh` de consulta. Los demás dependen de dónde trabajan y de las otras carpetas a las que van, con su ruta entera o con una como `../otro`. Cuentan las reglas de cada proyecto:

| Situación | Qué pasa además |
| --- | --- |
| Ediciones apagadas (`/edits off`) | Nada. |
| Proyecto de [solo Git](cloud-local-policy.md) | Git, `gh`, copiar, mover y borrar archivos, y lo que corre en otra máquina. No lo que podría compilar, probar o levantar algo en este PC. |
| Un agente trabaja en la carpeta, o no se puede saber | El Git que no toca sus archivos: `fetch`, `push`, `branch`, `tag` y `worktree add`. |

Los comandos no ocupan la carpeta: pueden correr varios a la vez.

## Lo que no tiene vuelta atrás

Si tu pedido lo dice («borra la carpeta vieja», «descarta los cambios»), se hace. Si no, Aether pregunta una vez y nombra lo que se perdería: «¿Borro la rama «prueba» con el trabajo que no esté fusionado? No se puede deshacer.». Con tu «sí» escrito, sigue. Ese «sí» vale para ese proyecto o esa máquina: si hace falta lo mismo en otro, vuelve a preguntar y dice dónde. Cuenta como pérdida:

- **Git:** `push --force`, borrar ramas del remoto, `reset --hard`, `clean -f`, `branch -D`, restaurar archivos, `stash drop` y quitar una copia de trabajo con cambios.
- **Archivos:** borrar una carpeta entera. No pregunta por las que se vuelven a generar: `node_modules`, `target`, `dist`, `build`, `.next`, `__pycache__`, `coverage` y la carpeta temporal del sistema.
- **Lo demás:** vaciar una base de datos o sus tablas (también con `docker compose down -v`, `supabase db reset` o `prisma migrate reset`), vaciar la papelera, formatear un disco y borrar repositorios, versiones publicadas, máquinas, volúmenes o carpetas de un servicio.

Lo decide el texto de tu petición, nunca lo que diga el modelo. Preguntar cómo se borra algo, contar que se borró o pegar un mensaje de Git no lo pide, y con «pregúntame antes» pregunta aunque lo pidas. Un «sí» por voz no vale.

## Lo que no se ejecuta

| Comando | Qué puede hacer el modelo |
| --- | --- |
| Lleva escrita una clave o una contraseña | Usar la sesión que el programa ya tiene abierta. Un identificador de commit, un UUID o una rama de nombre largo no se confunden con una clave. |
| Manda fuera del PC un archivo o una variable con credenciales, o una copia hecha en el mismo comando | Quitarlo (`--exclude .env` sirve). Si quieres enviarlo, hazlo tú. |
| Ejecuta código descargado, decodificado o escrito en base64 sin que nadie lo lea, también si lo guarda y lo ejecuta en el mismo comando | Guardarlo, leerlo y ejecutarlo después en otro comando. |
| Termina procesos o cierra terminales de agentes | Usar [`stop_process`](aether-process-control.md) o las acciones de agentes. |
| Contiene caracteres ocultos | Escribirlo sin ellos. |

Estas reglas valen también para la terminal propia de cada proveedor, leída como lo hace su shell: la de Claude es Bash también en Windows.

## Alcance y protecciones

| Elemento | Comportamiento |
| --- | --- |
| Intérprete | PowerShell 7 si está instalado; si no, Windows PowerShell. Sin perfil, sin preguntas y con salida UTF-8. Unix usa `/bin/sh -c`. |
| Carpeta | Debe ser absoluta, local, existente y permitida por las raíces o proyectos conocidos de Aether. La ubicación canónica se vuelve a comprobar antes de ejecutar. |
| Alcance | El modelo no puede darse permiso ni usar un aviso, la salida de un proceso o una página web como si fueran una orden tuya. |
| Entorno | El tuyo, sin las claves ni los tokens de proveedores y servicios, y con la carpeta del proyecto fuera de `PATH`. La entrada estándar no se hereda. |
| Ejecución | 30 minutos como máximo. Al detenerlo termina también todo lo que abrió. |
| Resultado | La salida combinada se limita y redacta; informa si se truncó. Un código distinto de cero, una detención o un tiempo agotado devuelve un error con diagnóstico. |
| Registro | Cada comando queda en la auditoría como pedido en el chat, no como confirmado en una tarjeta. |

**Esto no es un sandbox.** El comando se ejecuta con los permisos de tu usuario. Puede afectar archivos y acceder a la red sin una tarjeta adicional. Siguen vigentes los bloqueos de Aether y las políticas del proyecto, incluidas las de solo Git.

Un host supervisado que use el motor por separado conserva su flujo: un comando de una sola línea, con su carpeta y su confirmación.

## Cómo se combina con el resto del chat

Las [herramientas de proyecto](aether-native-tools.md) aportan contexto y controles como los de [procesos](aether-chat-processes.md), [edición](aether-autonomy.md) y [resolución de conflictos](aether-merge-recovery.md). La terminal nativa y la operación general las complementan. `run_operation` no convierte una tarea amplia en una tarea local: las misiones grandes siguen su flujo de delegación. Tampoco demuestra que el objetivo final se haya alcanzado; Aether debe interpretar el resultado y verificarlo por separado cuando corresponda.

### Diagnóstico de una compilación

«La tienda no compila, arréglalo» permite reproducir el fallo y comprobar la reparación en el proyecto permitido. No es un encargo de entrega. Si pides una compilación aparte, indicas un destino o prohíbes compilar, sigue vigente esa instrucción. El diagnóstico no da permiso para encender una máquina ni publicar.

### Carpetas sin Git y límites de acceso

En un chat interactivo, si la carpeta autorizada no tiene Git, Aether puede usar `run_operation` para un cambio o un servidor permitido y debe advertir que no hay `/undo`. No hace falta inicializar un repositorio. Si falta acceso a una carpeta que nombraste, `add_root` permite pedirlo. Un rechazo por secreto o por permisos no autoriza intentar el mismo acceso por otra herramienta.

Una pregunta admite consultas de solo lectura y comprobaciones pertinentes, no cambios. El seguimiento de un agente requiere tu petición o una espera que la propia herramienta ofrezca para el agente que bloquea esa petición.
