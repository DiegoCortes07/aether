# Ver y detener procesos del chat

Usa **`/processes`** o, con algo en marcha en el chat, escribe «qué procesos están activos». Si el chat no tiene nada en marcha, esa pregunta es sobre [tu PC](aether-equipo.md). Cada operación en curso tiene un identificador como `p1`, una descripción y el tiempo transcurrido. El identificador pertenece a esta instancia de AETHER, no al sistema operativo.

| Quiero… | Escribo… |
|---|---|
| Ver la lista mientras el chat trabaja | `/processes` |
| Consultar la salida reciente de un proceso local | `/processes p1` |
| Detener exactamente ese trabajo | `/kill p1` o «cancela el proceso p1» |
| Detener un servidor sin recordar su identificador | «mata el servidor»; si hay varios, elige uno de los identificadores que muestra el chat. |
| Quitar una espera del modelo (la respuesta de un agente o unos minutos), que sale en la lista como `espera` | `/kill p3` |

Estos controles no inician una conversación con el modelo, no responden a una confirmación pendiente y no aceptan un PID externo. No uses `/stop`: ese comando es para agentes.

## Lo que ves mientras corre y cuando termina

**Mientras corre**, cada trabajo queda fijo encima del cuadro donde escribes: qué es, dónde corre y su identificador (`PC · p1`), cuánto lleva, la flecha (`▸` / `▾`) y lo último que escribió. No se mueve con la conversación.

- Un clic en él, o **`Ctrl+P`** desde el teclado (sin perder foco ni lo que escribes), muestra sus últimas líneas en vivo y cómo detenerlo (`/kill p1`). Si hay varios, `Ctrl+P` los recorre y los vuelve a cerrar.
- En terminales compactas, el detalle abierto ajusta cuántas líneas de salida muestra para caber en pantalla en lugar de plegarse.
- Con más de tres a la vez se resumen en una línea; un clic o `Ctrl+P` los muestra todos y permite abrir la salida de cualquiera.
- Un servidor que ya responde enseña su dirección. Una espera dice qué espera.
- Todo proceso, comando local o comprobación con identificador (`p1`, `p2`…), además de los trabajos en la nube y las esperas, aparece ahí desde el primer momento. Las llamadas breves sin identificador siguen ocultas por debajo de 3 segundos.

**Al terminar**, deja una ficha en la conversación con el resultado, el tiempo, dónde corrió y el final de su salida.

| Ficha | Qué significa |
|---|---|
| `✓` verde | Terminó bien. Un clic muestra el final de la salida. |
| `✕` roja | Falló. El motivo y el final de la salida ya están a la vista; un clic los cierra. |
| `■` ámbar | La detuviste tú. |
| `?` ámbar | No se pudo confirmar cómo terminó. |

Lo que termina enseguida deja una sola línea. Cada conversación muestra solo sus trabajos.

## Probar un proyecto sin abrir otro agente

El chat usa el motor que ya elegiste. Para leer un archivo o revisar un repositorio, pide la lectura directamente; no necesitas habilitar ediciones ni abrir una terminal. Las lecturas conservan sus límites de acceso. Para desarrollo complejo o si pides expresamente otro agente, sigue disponible la delegación.

1. Escribe «Levanta el servidor de mi tienda con npm run dev» o «Compila el proyecto con cargo build --release». Si hay varios proyectos, indica el nombre o la carpeta.
2. El chat interactivo valida el **comando**, la **carpeta** y el **programa** y los ejecuta como parte de tu pedido. El proyecto debe estar autorizado y permitir la operación.
3. AETHER anuncia el identificador y el PID. Que el proceso haya arrancado no significa que el puerto ya responda: el chat avisa cuando el servidor lo anuncia en su salida («ya responde en http://localhost:3000»). Si no lo anuncia, mírala con `/processes p1`.
4. Al terminar, el chat informa del resultado.

### Seguir con la tarea o dejarlo en marcha

El modelo elige según lo que pides. Si falta una decisión que cambia el resultado, te pregunta.

| | Ejemplo | Qué pasa después |
|---|---|---|
| **Seguir con la tarea** | «Levanta el servidor y dime si falla» | [El modelo sigue solo](#cuando-algo-termina-el-modelo-sigue-solo) cuando el servidor empieza a responder o se cae, o cuando termina la compilación. |
| **Dejarlo en marcha** | «Levanta el servidor y déjalo ahí» | El chat solo muestra su estado: cuándo responde y cómo termina. El modelo no abre ningún turno por él. |

### Comandos admitidos

| Proyecto | Servidor | Compilación |
|---|---|---|
| npm, pnpm, Yarn o Bun | Scripts `dev`, `start`, `serve` y `preview`. Ejemplo: `npm run dev -- --port 5173`. | Script `build` |
| Node.js | `node server.js`, `node server.mjs`, `node app.js`, `node index.js` | — |
| Rust | `cargo run` o `cargo run --release` | `cargo build`, `--release` o `--workspace` |
| Go | `go run .` | `go build`, `go build .`, `go build ./...` |
| .NET | `dotnet run` | `dotnet build`, con `-c Debug` o `-c Release` opcional |
| Archivos estáticos | `python -m http.server 8000` (solo 127.0.0.1) | — |

No se aceptan cadenas de shell, redirecciones ni rutas arbitrarias de ejecutables. Los scripts del proyecto **sí ejecutan código con tus permisos** y deciden qué puertos abrir. Usa solo proyectos de confianza. El servidor estático comparte el contenido de la carpeta: elige una carpeta pública sin secretos.

Solo hay una compilación u operación de Git de fondo por repositorio a la vez. Un servidor y los [comandos sueltos](#comandos-y-comprobaciones) no ocupan ese lugar: mientras el servidor corre puedes compilar o lanzar un agente. El proceso sigue vivo aunque termine el turno. Cerrar AETHER detiene los procesos locales del chat.

## Comandos y comprobaciones

Un [comando](aether-operations.md) o una [comprobación](aether-autonomy.md#comprobar-la-edición) que termina en menos de **20 segundos** le da al modelo su resultado en el mismo turno. Si tarda más, queda en la lista como `operación` o `comprobación`, puedes seguir conversando y [el modelo vuelve solo](#cuando-algo-termina-el-modelo-sigue-solo) cuando acaba. Nunca recibe el resultado dos veces, ni lo pierde si su turno terminó antes que la llamada.

- **Ctrl+X** mientras el modelo espera detiene el comando. Después solo corta el turno: para detenerlo, `/kill p1`.
- **Tiempo máximo:** 30 minutos para `run_operation`, 10 para una comprobación de la lista; `verify.quick` y `verify.full` usan el `timeoutSecs` declarado por el proyecto por paso. Si una comprobación de la lista necesita más tiempo, pide ejecutarla con `run_operation`.
- **Varios a la vez:** los comandos corren juntos. Las comprobaciones del mismo proyecto esperan su turno; las de proyectos distintos pueden correr a la vez.
- **Detener no deshace.** Los cambios que el comando ya hizo se quedan.

## Cuando algo termina, el modelo sigue solo

La respuesta termina, pero el trabajo no: puedes seguir conversando mientras tanto. Cuando el proceso acaba, [su ficha](#lo-que-ves-mientras-corre-y-cuando-termina) aparece en el chat y el modelo abre un turno propio, **sin que escribas**. Lee lo que habías pedido, el resultado y las últimas líneas de la salida; te cuenta qué significa y continúa con lo que dependía de eso. Un fallo no cierra la tarea: busca la causa y propone la corrección. Funciona igual con todos los motores del chat, también OpenCode y DeepSeek.

Tu petición sigue en pie después de su turno, así que no la repites ni vuelves a autorizar cada paso. Por ejemplo, con «fusiona la rama interfaz en main y cuando termine ejecuta la comprobación», Aether la ejecuta al acabar la fusión, aunque entretanto le hayas preguntado otra cosa. Hace lo que dice esa petición y nada más. [Hasta cuándo vale una petición](#hasta-cuándo-vale-una-petición).

Para que agentes, integración y compilación lleguen hasta el final también con la ventana cerrada, pide un [encargo](aether-encargos.md).

Un servidor no necesita acabar: el modelo también vuelve, una sola vez, cuando su salida da una dirección de este equipo o dice que ya escucha. El servidor sigue vivo y, si después se cae, su final abre otro turno.

**Despachar un agente no activa el seguimiento.** Puedes ver su actividad en la interfaz. Si preguntas «¿cómo va?», Aether consulta lo que pediste una vez, sin programar otra revisión. Para recibir noticias más adelante, pide «avísame cuando termine» o «revisa el avance en cinco minutos». «Cuando terminen, integra sus cambios» también lo pide. Esto no cambia las mediciones que le encargaste al propio agente.

Estos son los casos en que el chat puede continuar por sí solo:

| Quedó en marcha… | El modelo vuelve cuando… |
|---|---|
| Un [comando o una comprobación](#comandos-y-comprobaciones) de más de 20 segundos | termina, bien o mal. |
| Una tarea o mensaje **con aviso solicitado** | el agente contesta, pregunta, falla o termina; la espera de respuesta vence a los 120 minutos. |
| Una misión **con seguimiento solicitado**, una comparación, una cadena o un encargo | termina, se detiene o necesita tu respuesta. |
| Un trabajo en la nube | termina; si falló, con el motivo que dio la máquina. |
| Una integración o una publicación | termina, falla o queda bloqueada. Una [integración programada](aether-worktrees.md#integración-diferida), también si necesita tu respuesta. |
| «Avísame cuando termine #etiqueta» | el agente declara que terminó. |
| Una espera del modelo | llegan noticias del agente o se cumple el tiempo, hasta 12 horas. |

**La espera es real.** Pide «dime qué contesta el agente» o «mira el despliegue en diez minutos»: el modelo deja una espera, que verás en `/processes`, y vuelve con lo que llegue. Una promesa del modelo no activa una espera por sí sola, ni se renueva automáticamente al vencer. Cerrar AETHER termina las esperas, y la conversación guarda una línea que lo dice. Un trabajo en la nube sigue en su máquina: al volver, pregunta por él y el modelo lo retoma.

- **Lo tuyo va primero.** El turno espera a que se envíen tus mensajes en cola y a que respondas una confirmación, un cuestionario o el selector de modelo. No se pierde nada, y los botones de la última respuesta siguen disponibles.
- **Una notificación no es una orden.** Ni la salida de un proceso, ni un agente, ni una página pueden ampliar tu petición o conceder permisos. Cerrar, quitar o reiniciar la terminal de un agente sigue pidiendo tu confirmación.
- **Cada petición, en su turno.** Si llegan noticias de dos, el modelo las atiende por separado.
- **Lo que detienes no vuelve.** `/kill p1` o «detén p1» cierran también la espera: de un proceso queda la línea del resultado, sin turno. Lo que [dejas en marcha](#seguir-con-la-tarea-o-dejarlo-en-marcha) tampoco abre turnos.
- **Hay un límite.** Cada petición abre como mucho 12 turnos seguidos sin que escribas. Después solo llegan sus líneas, y el modelo continúa con tu siguiente mensaje.
- **Cada conversación tiene lo suyo.** Si estás en otra, el turno espera a que vuelvas a la que lo pidió. Después de `/compact` sigue en la conversación compactada. La pregunta de una integración programada que ya está lista se hace donde estés; lo que sigue vuelve a la conversación que la pidió.

Con la noticia, el modelo recibe el final de la salida, con las claves reconocibles tapadas: como mucho 40 líneas de un servidor o una compilación. También puede leerla cuando preguntas «¿cómo va el servidor?», aunque lo hayas dejado en marcha, o volver a cualquier parte de ella: AETHER guarda la salida de los últimos 20 trabajos del chat, también después de que terminen, hasta que lo cierras. La salida de Git nunca se le envía.

### Hasta cuándo vale una petición

| Si escribes… | La petición… |
|---|---|
| Una pregunta («¿cómo va?») o una petición sobre otra cosa | sigue en pie. |
| Una respuesta corta: «sí», «dale», «sigue», «en main», «la 2» o las de un cuestionario | sigue, completado con ella. |
| «No» a una pregunta, a una confirmación o en un cuestionario | sigue: solo descartas eso. |
| Un cambio: «espera, mejor en develop» | sigue, con el cambio. |
| Algo en contra: «cancela», «para», «detente», «olvídalo», «déjalo», «ya no», «mejor no», «no sigas», «espera», o un «no» cuando nadie te preguntó nada | se cierra, igual que las demás de esa conversación. |
| «Cancelar» en un botón o en un cuestionario | se cierra solo la que te preguntaba. |
| `/undo`, `/reset` o «parar todo» | se cierra. |

- **Tu respuesta es para quien te preguntó**, aunque antes de escribirla llegue la noticia de otra petición.
- **Ctrl+X** cierra solo la petición del turno que cortas. «Sigue» la retoma.
- **Cerrar una petición no detiene lo que ya estaba en marcha.** Cuando termina, el modelo te cuenta cómo quedó y te pregunta antes de hacer nada más: tu «sí» vale para ese paso, y «sigue» retoma la petición entera. Para detenerlo, usa `/kill`.
- **Ante la duda, se cierra.** Te cuesta una respuesta; lo contrario sería dar un paso que ya no querías.
- **Por voz** puedes cerrar una petición, no completarla.
- Aether recuerda las últimas 16 peticiones de cada conversación mientras está abierto. Al cerrarlo solo conserva las de las integraciones programadas.
- Los [encargos](aether-encargos.md) no dependen de esta tabla: siguen hasta el final o hasta que los pauses o canceles.

## Elegir archivos y crear un commit

Puedes pedirlo en el chat, también en un proyecto `git-only`:

1. «Muéstrame los cambios locales». Elige archivos completos, no carpetas ni comodines.
2. «Prepara solo README.md, src/app.rs y docs/guía.md». Este paso (`git add`) es necesario para archivos nuevos y opcional para archivos ya registrados.
3. «Haz un commit solo de esos tres archivos con el mensaje “fix: corrige el inicio”». El commit usa el contenido de esos archivos y deja fuera los demás, aunque ya estuvieran preparados.

AETHER ejecuta los pasos pedidos sin una confirmación por cada uno. Si el contenido cambia después de preparar una acción, la invalida. AETHER no sustituye una selección parcial de un mismo archivo ni permite rutas de secretos, enlaces o archivos ignorados sin registrar. Ninguno de estos pasos publica cambios.

Selecciona hasta 32 archivos por operación y usa un mensaje de una línea. El chat no ejecuta hooks ni programas de firma. Si Git exige firmar los commits, AETHER no ofrece crear un commit ni fusionar ramas por esta vía.

## Cambiar de rama o traer cambios

Pide «cambia a la rama `feature/ui`» (`git switch feature/ui`) o «trae los cambios de origin» (`git pull`). Para publicar se usa la operación separada de abajo.

- **Cambiar rama:** debe existir ya como rama local. No se crea una rama ni se sigue una coincidencia remota; se exige un árbol limpio y se comprueban el repositorio, la rama y el commit de destino.
- **Traer cambios:** exige un árbol limpio, una rama adjunta y que `origin` use la misma URL HTTPS de `github.com` para fetch y push, sin reglas Git de reescritura de URL. AETHER comprueba la URL, la rama y el `HEAD`. Git recibe `--ff-only`; los conflictos o una historia divergente no se integran.
- Git usa la configuración HTTPS local de Git para esa URL. AETHER no lee ni muestra credenciales y desactiva los prompts interactivos. Si no hay autenticación disponible, el proceso falla sin pedirla.

Un cambio de rama, `HEAD`, árbol de trabajo o destino invalida la operación preparada. No se hace `stash` ni se actualizan submódulos. En `/processes` puedes ver el estado de la operación, pero no la salida de autenticación de Git.

**Si Git usa filtros ejecutables** (`clean`, `smudge` o `process`), el chat no los ejecuta. Aether comprueba la configuración del repositorio, del usuario y del sistema al preparar la operación y al confirmarla.

- Si solo está instalado Git LFS a nivel de usuario o sistema, Aether puede cambiar de rama, preparar archivos o crear un commit cuando las rutas afectadas no requieren filtros. Para cambiar de rama comprueba ambos árboles; para `git add` y `git commit` revisa la selección en HEAD, en el índice y en la carpeta de trabajo. Desactiva los comandos de LFS en la operación, sin modificar la configuración guardada.
- Los filtros ejecutables del repositorio o personalizados siguen bloqueados. Para `git pull` no se conocen de antemano las rutas entrantes, así que se mantienen las restricciones sobre todos los filtros ejecutables y los asistentes de credenciales del propio repositorio.

## Fusionar ramas locales

Para incorporar dos ramas a `main`, pide «Fusiona la rama interfaz y luego la rama informes en main». Si estás en otra rama, incluye en tu pedido el cambio a `main`. El árbol debe estar limpio.

AETHER comprueba las ramas y sus commits antes de cada fusión. Si cambian, descarta el plan anterior. Si Git detecta conflictos de texto compatibles con la resolución automática, Aether [los delega y retoma la fusión](aether-merge-resolution.md). Si no puede resolverlos de forma segura, se detiene antes de cambiar tu carpeta.

La operación manual (`git merge <rama-local>`) permite un avance rápido o un commit de fusión, también en proyectos `git-only`. No publica, no elimina ramas ni ejecuta las pruebas del proyecto. La integración gestionada de misiones y worktrees conserva su propio flujo.

**Si el PC tiene Git LFS instalado:** la instalación por sí sola no impide fusionar dos ramas locales. Aether verifica al preparar y al ejecutar la fusión que los filtros LFS están configurados solo a nivel de usuario o sistema y que ninguna ruta afectada los necesita. Si las ramas divergieron, exige una base común única y reglas de atributos sin cambios, prepara el commit aparte y vuelve a comprobar las rutas del resultado. Solo entonces avanza la rama al commit exacto. No ejecuta los comandos de LFS; si Git necesita uno, la operación falla. Los filtros del repositorio y los filtros ejecutables personalizados siguen bloqueados.

## Publicar ramas

Pide «sube la rama mejoras a origin, sin PR». La publicación sigue revisando el destino, los commits salientes y las rutas sensibles. Una vez iniciada, el chat te da el identificador de la operación. Puedes detenerla durante los pasos de Git; no se muestran las salidas de autenticación.

**Cancelar no equivale a deshacer.** Si Git ya envió cambios o creó una PR, detener el proceso no los retira. Comprueba el estado del remoto antes de repetir la operación.

Si el servidor se inició con `run_operation`, «apaga el servidor» vuelve al chat para identificar el proceso en lugar de suponer que no existe o cerrar cualquier operación. «El puerto 3000 está tomado, libéralo» pide liberar ese puerto. Preguntar qué lo ocupa no es una orden de cierre.

Si pediste cambiar y comprobar, la comprobación puede ir dentro de la edición o en una operación aparte. El chat conserva las herramientas para una comprobación pendiente después de resolver una tarjeta. Una comprobación iniciada no equivale a un resultado favorable: si continúa como proceso, espera su resultado sin repetirla.
