# Tu PC y tus máquinas desde el chat

Pregunta con tus palabras: «¿por qué va lento mi PC?», «cierra ese programa» o «¿qué sesiones tengo en la máquina de Google?».

## Cómo está tu PC

`pc_status` mide durante un segundo y cuenta:

- procesador y memoria;
- cada disco fijo: lo que queda libre y qué parte del tiempo está ocupado. Las unidades de red y las extraíbles no se miran: una que no responde haría esperar a todos;
- los diez programas que más procesador usan y los diez que más memoria. Varios procesos del mismo programa van en una línea;
- para quién trabaja cada uno: Aether, el terminal de un agente, una compilación o un servidor de un chat, o nadie de Aether.

Solo lee. Funciona en cualquier turno, sin proyecto, en un proyecto solo de Git y con las ediciones desactivadas. Da nombres y números; nunca la línea de comandos, las carpetas ni el entorno de un programa, que pueden contener una clave.

Lo que no se puede saber se dice. En Windows, «lee y escribe» cuenta toda la entrada y salida del programa, también la red. Una terminal se reconoce por el momento en que empezó: si dos empezaron a la vez, sale «terminal de un agente», sin nombre.

Si el chat no tiene nada en marcha, «¿qué procesos hay?» pregunta por el PC. `/processes` habla siempre de los trabajos del chat.

## Cerrar un programa

`stop_process` con `pid` y `name` cierra un solo proceso. El nombre tiene que ser el del proceso que tiene ese número en ese momento, y se comprueba otra vez justo antes de cerrarlo.

En el chat interactivo no sale una tarjeta: el permiso es tu petición. Si tus palabras no piden cerrar nada, Aether te pregunta antes, y basta con tu «sí». En el modo supervisado sale la tarjeta de siempre.

No se cierra, lo pida quien lo pida:

| Qué | Por qué |
| --- | --- |
| Aether, sus terminales y sus ayudantes | Perderías lo que tienes abierto |
| Algo dentro del terminal de un agente | Un agente se cierra con `stop_agent`, que siempre pregunta |
| Un programa que contiene a Aether, como tu terminal | Cerrarlo cierra Aether |
| Procesos de otro usuario o que el sistema necesita | Windows o Linux dejarían de funcionar bien |

En Windows el programa termina en el acto: lo que no hayas guardado se pierde. En Linux se le pide primero que cierre y, si en tres segundos sigue ahí, se le obliga.

## Las sesiones de tus máquinas

`session_list` y `session_read` hablan de este PC, y lo dicen si tienes máquinas conectadas, con sus nombres. Para mirar en una, se repite la consulta con `machine`.

Funciona con las máquinas de Google Cloud, por el SSH de `gcloud`. Lee las conversaciones de Claude, Codex, Gentle Shell y Antigravity en tu cuenta y en las que Aether tiene registradas allí, hasta cuatro. Las de OpenCode no se pueden leer.

- **Solo lee.** Lo que se ejecuta allí es siempre el mismo programa, que está en el código de Aether (`sessions.sh`). Solo recibe valores comprobados: la operación, el agente, el identificador de la sesión, dos números y las cuentas. Tus palabras de búsqueda no salen de este PC.
- **No enciende nada.** Si la máquina está apagada, lo dice.
- **No crea claves.** Si `gcloud` nunca se ha conectado desde este PC, pide «prepara la VM».
- La lista sale de las 60 conversaciones más recientes de cada cuenta y muestra 20, o hasta 50 con `limit`. Cada página tiene hasta 40 entradas y empieza por el final; una búsqueda mira 400. De las herramientas solo sale el nombre.
- Las claves se tapan. La dirección de la máquina, el proyecto de Google y el nombre de tu cuenta no llegan al modelo.

Un trabajo enviado desde Aether se lee con el id `cloud-…` que muestra el mundo. Si Aether lo vio en marcha, no hace falta la máquina. Si no, se le piden los pasos que guarda, que no tienen hora.

## Todo lo enviado a la nube

`cloud_machine` con `action="status"` y sin `folder` cuenta los trabajos y las entregas de todos los proyectos, con su fecha: primero lo que está en marcha y después los ocho últimos terminados. Con `sinceHoursAgo` salen hasta 40 de ese tiempo. Con `folder`, solo los de ese proyecto.

Ese registro está en este PC, así que también responde con la máquina apagada. De las carpetas que el chat no puede abrir solo se dice cuántos hay.
