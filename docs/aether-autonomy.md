# Autonomía, modo automático y confirmaciones

En el chat interactivo, tu pedido autoriza los pasos necesarios para cumplirlo. Aether no pide permiso comando por comando. Si falta un dato importante, te pregunta. Solo te pide confirmación para **cerrar o eliminar terminales de agentes o reiniciar un agente activo**. Si indicas varios, confirma el conjunto una sola vez. `/autonomy` muestra los controles guardados; `auto_kill` no anula esta excepción.

| Acción | Efecto |
|---|---|
| `/autonomy` | Empieza por qué puede hacer Aether ahora mismo y qué se lo impide. Después muestra la configuración global, la del proyecto seleccionado y el resultado efectivo. |
| `/autonomy preset strict` | Apaga las capacidades automáticas. Sin preferencias guardadas, el chat local sí puede proponer cambios; aplicar `strict` también lo desactiva. |
| `/autonomy preset dev` | Activa `enabled`, `auto_create`, `auto_spawn` y `edits`. No activa `auto_kill` ni `auto_verify`. |
| `/autonomy set auto_spawn off` | Cambia un interruptor inmediatamente. El primero que guardes parte de lo que el chat ya permitía (`enabled` y `edits` encendidos): no te quita nada. |
| `/autonomy stop` | Apaga el interruptor maestro, retira los ajustes por proyecto y detiene lo que esté en marcha, como «para todo». Te dice qué detuvo. No revierte acciones pasadas. |
| «para todo» | Detiene el turno, los procesos del chat y las integraciones en espera, y pausa encargos y pipelines. No cambia ningún ajuste guardado. |

Al escribir el comando de un perfil, Aether lo aplica, muestra el antes y el después y registra el cambio. El siguiente mensaje vuelve al chat. `custom` describe una combinación de ajustes, no es un perfil que puedas aplicar por nombre.

## Qué puede hacer ahora

`/autonomy`, `/status` y el propio modelo leen las mismas líneas, que salen de los controles reales y no solo de lo guardado: si puede editar y ejecutar, si la carpeta está fuera de las de trabajo, si el proyecto compila fuera de este PC, si se agotó un tope de gasto, si al lanzar un agente eliges tú el modelo y qué sigue preguntando. Cuando algo está cerrado, la línea dice con qué comando se abre.

`auto_spawn`, `auto_create`, `auto_kill` y `auto_verify` no cambian nada en el chat interactivo: lo que pides se hace, y cerrar, borrar o reiniciar un agente siempre pregunta.

## Alcance de los interruptores

Usa `/autonomy set <nombre> <on|off>`. Para limitar el ajuste a una carpeta, añade `--project <ruta>` al final de `set` o `preset`, por ejemplo `/autonomy set auto_spawn off --project C:\proyectos\tienda`. La configuración de proyecto más cercana tiene preferencia; cuando no existe, se hereda la global. Con el interruptor maestro global apagado, ningún ajuste local lo anula.

| Nombre | Qué controla |
|---|---|
| `enabled` | Interruptor maestro. Antes de activarlo revisa los demás valores guardados. |
| `auto_spawn` | Automatización de lanzamientos que admiten esta política. |
| `auto_kill` | Automatización de la detención de sesiones aptas. No permite matar cualquier proceso del sistema. |
| `auto_create` | Creación automática cuando la operación y el destino lo permiten. |
| `edits` | Permite crear, editar, borrar y renombrar archivos, y ejecutar comandos locales, desde el chat. |
| `auto_verify` | Se puede guardar, pero ningún flujo ejecuta verificaciones por tenerlo activo. |

Los cambios se guardan y auditan localmente. Revisa el estado efectivo tras un cambio: la política tomada para un turno no equivale a modificar retroactivamente las acciones de ese turno.

## Ediciones pequeñas del asistente

El chat local de terminal permite proponer ediciones y operaciones desde el primer mensaje escrito, también con imágenes o al responder un formulario, si no guardaste preferencias de autonomía. Un mensaje dictado no. No cambia los ajustes globales ni habilita trabajo desatendido. Si ya desactivaste las ediciones, la autonomía o el acceso del proyecto, se respeta tu decisión.

`/edits on` activa **dos** interruptores: `edits` y `enabled`. Deja intactos los demás, incluidos los que ya estuvieran guardados. `/edits off` desactiva solo `edits` y retira confirmaciones pendientes de edición o ejecución asociadas. **No apaga el maestro**. Si necesitas cortar la autonomía en general, usa `/autonomy stop`.

Si las ediciones están desactivadas, pedir un cambio no activa permisos persistentes. Usa `/edits on` si quieres habilitarlas.

En el chat local, Aether cambia los archivos que pides sin otra confirmación. Usa `edit_file` para editar, borrar o renombrar un archivo y [`write_file`](aether-write-file.md) para crear uno, con sus carpetas.

**El límite es lo que `/undo` puede devolver**: 200 archivos y 20 MiB por petición, sumando todos los proyectos que toque. No hay límite de líneas: el diff impreso puede salir cortado, el cambio nunca. Un solo `/undo` devuelve la petición entera o no toca nada; si alguien cambió uno de esos archivos después, dice cuál.

Algunos archivos piden algo más:

| Archivo | Qué hace Aether |
|---|---|
| Dependencias, archivos de bloqueo, YAML, Docker, scripts de compilación, migraciones | Los cambia y te dice cuáles son. |
| CI, `.aether/`, permisos de las ventanas (`capabilities`), instrucciones para agentes, hooks, `.gitattributes`, `.gitmodules` | Solo si tu mensaje los nombra: por su nombre o por lo que son («la CI», «los hooks»). |
| Un archivo con cambios tuyos sin confirmar | Solo si tu mensaje lo nombra, o si tiene marcas de conflicto y pides resolverlo. Tus cambios siguen ahí y `/undo` vuelve a tu versión. |
| Un archivo tuyo que Git no sigue | Lo edita si lo nombras; no lo borra ni lo renombra. |
| Secretos, `.git`, binarios, rutas fuera del proyecto | Nunca. |

Un «no toques X» vale aunque la frase nombre el archivo, y lo que citas o pegas no cuenta como pedirlo. Si hay un agente trabajando en la carpeta, Aether espera o le manda el cambio a él.

En un chat supervisado por otro programa el límite sigue siendo **un archivo y hasta 20 líneas cambiadas**, con confirmación, sin borrar, renombrar ni crear carpetas; lo demás se delega.

Consulta `/tools disponibles` para ver qué se ofreció al modelo en el último turno. Con ediciones activas, `/tools` muestra qué herramientas usó. Al lanzar un agente, los cambios de Aether que aún no están en un commit se quedan donde están, salvo que elijas revertirlos cuando te lo pregunte. Para un trabajo más grande, pide una [misión aislada](aether-dispatch.md). El [editor manual](aether-changes.md) es otra vía: ahí eres tú quien modifica y guarda el archivo.

### De qué proyecto habla el estado

El estado de autonomía que lee el modelo, y el que muestra `/status` con las ediciones activas, se refiere a **un** proyecto:

- Con una sesión seleccionada en el radar, el de esa sesión. Si no se conoce su carpeta, el estado es de solo lectura; nunca se toma el permiso de otro proyecto.
- Sin sesión seleccionada, el destino de código al que quedó ligada tu pregunta en esta conversación. `/reset` y `/resume` lo olvidan.

Cuando el estado es de solo lectura dice el motivo y cómo salir de él:

| Motivo | Causa | Salida |
|---|---|---|
| `switch_off` | Las ediciones están apagadas. | `/edits on`, o responde «sí» cuando Aether pregunte |
| `no_conversation` | No hay conversación abierta donde registrar el cambio. | Abre una conversación. |
| `project_not_allowed` | No hay proyecto ligado, hay varios posibles, la sesión seleccionada no tiene carpeta conocida o la carpeta está fuera de las raíces de trabajo. El texto dice cuál de las cuatro es. | Selecciona una sesión del proyecto, nombra su carpeta o añádela con `/roots add <ruta>`. |
| `not_git` | La carpeta no es un repositorio Git. | `git init` en esa carpeta. |

Es un aviso, no un permiso: `edit_file`, `write_file` y `run_command` vuelven a pasar por todos los controles.

### Comprobar la edición

Si ya se conoce la prueba, Aether puede incluirla en `edit_file` o `write_file` mediante `check`. Por ejemplo, «corrige el título y pasa la prueba» permite editar y ejecutar `node --test titulo.test.mjs` en la misma petición.

Si la prueba se decide después, Aether puede usar `run_command`. Las restricciones de la carpeta y del proyecto se comprueban de nuevo.

`run_command` admite estas órdenes. Si el proyecto usa [Cloud Integration con `git-only`](cloud-local-policy.md), no se ejecutan automáticamente después de editar: una petición explícita como «quiero recompilar en local» o «verifica en local» permite proponer **una sola ejecución**. Siempre requiere confirmación escrita, no integra ramas y no sustituye las comprobaciones externas.

| Orden | Qué ejecuta | Límite de tiempo |
|---|---|---|
| `verify.quick`, `verify.full` | Los pasos que el proyecto declara en [`.aether/project.json`](aether-worktrees.md), en orden y hasta el primer fallo. | `timeoutSecs` del archivo, por paso (30 minutos si no lo indica). |
| Un ejecutor de pruebas de la lista | Esa orden. | 10 minutos. Si necesita más, pide la misma orden con `run_operation` (hasta 30 minutos) o declara `timeoutSecs` en los pasos `verify.quick` / `verify.full` del proyecto. |
| `build` (solo para una petición local explícita en `git-only`) | Los pasos de `build.steps` del proyecto, sin ejecutar la configuración de la nube. | `build.timeoutSecs` por paso, o el límite predeterminado. |

En el chat interactivo, una comprobación de más de 20 segundos [sigue en marcha como `p1`](aether-chat-processes.md#comandos-y-comprobaciones) y el modelo vuelve solo con el resultado. Las comprobaciones del mismo proyecto esperan entre sí; las de proyectos distintos pueden ejecutarse a la vez.

**Una comprobación que falla no detiene nada en el chat interactivo**: Aether lee el error, lo arregla y vuelve a comprobar. Desde la tercera que falla en la misma petición se le recuerda que cambie de enfoque o que se detenga y te cuente qué probó y qué necesita de ti. En el host supervisado, tres seguidas sin una edición entre medias detienen las ediciones de ese proyecto hasta que una pase. Una comprobación que llega a su límite de tiempo o que detienes no cuenta como fallida: el resultado queda «sin verificar».

Para la verificación declarada por el proyecto:

- **El modelo solo elige el nivel.** Los programas, argumentos, carpetas y variables salen del archivo. También vale la orden escrita tal cual la declara el proyecto, si el nivel tiene un solo paso.
- **La tarjeta enseña todos los pasos**, las variables y el límite antes de que respondas. Si algún paso publica, borra o usa permisos de administrador, pide la frase exacta en lugar de un sí; si descarga y ejecuta código, no se ofrece.
- **Solo corre lo que confirmaste.** Si el archivo cambia mientras la pregunta espera, no se ejecuta nada.
- Los pasos detectados por el tipo de proyecto no cuentan: sin declaración, quedan los ejecutores de la lista.
- Los pasos reciben un entorno reducido, sin tus claves, más las variables de compilación (`CARGO_TARGET_DIR`, `CARGO_BUILD_JOBS`, `RUSTC_WRAPPER`, `SCCACHE_DIR` y las de la cola de compilación) y las que declare el archivo.

La [lista de órdenes admitidas](../src-tauri/src/verify/allowlist.rs) limita programas y argumentos. No entrega una expresión arbitraria a un intérprete. La lista del asistente también contempla `cargo check` y `cargo clippy` sin `--fix`. Incluso estos comandos pueden compilar dependencias, ejecutar código del proyecto o generar archivos. No son equivalentes a una inspección de solo lectura. Una línea `!` tecleada por ti y las [verificaciones de un worktree](aether-worktrees.md) siguen rutas distintas.

## Qué sigue requiriendo atención


Para [guardar en Engram](verifiable-memory.md), pide el guardado explícitamente. El chat aplica los controles de contenido y destino. La [búsqueda web](aether-web-research.md) y los permisos de cada proveedor conservan sus propios límites.

Código: [perfiles e interruptores](../src-tauri/src/persistence/autonomy.rs), [comandos del panel](../src-tauri/src/tui/chat/panel/autonomy.rs), [efecto de `/edits`](../src-tauri/src/aether.rs#L2273) y [contrato de edición](../src-tauri/src/aether.rs#L5831).

Una terminal abierta no basta para bloquear la carpeta si los eventos de su sesión confirman que el agente terminó su turno y está en reposo. Si no se puede determinar qué hace, Aether conserva el bloqueo. Cuando una operación identifica un único agente ocupado y ofrece `wait_for`, la espera solo sirve para ese agente y esa petición.

Los comandos no tienen `/undo`. Si Aether edita un archivo, ejecuta un comando que cambia ese archivo y vuelve a editarlo en la misma petición, la última edición se puede deshacer hasta el contenido dejado por el comando. El permiso no se extiende a modificaciones previas del usuario ni a cambios posteriores que no coincidan con el resultado registrado.
