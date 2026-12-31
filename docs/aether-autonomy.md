# Autonomía, modo automático y confirmaciones

Consulta `/autonomy` para revisar las capacidades y confirmaciones disponibles. Los permisos persistentes y las confirmaciones por acción siguen siendo controles distintos.

| Acción | Efecto |
|---|---|
| `/autonomy` | Muestra la configuración global, la del proyecto seleccionado y el resultado efectivo. |
| `/autonomy preset strict` | Propone apagar las capacidades automáticas. Sin preferencias guardadas, el chat local sí puede proponer cambios; aplicar `strict` también lo desactiva. |
| `/autonomy preset dev` | Propone activar `enabled`, `auto_create`, `auto_spawn` y `edits`. No activa `auto_kill` ni `auto_verify`. |
| `/autonomy set auto_spawn off` | Cambia un interruptor inmediatamente. No espera la respuesta que pide un perfil. |
| `/autonomy stop` | Apaga el interruptor maestro, retira los ajustes por proyecto y cancela la propuesta de perfil pendiente, sin esperar confirmación. No revierte acciones pasadas. |

Cuando un perfil va a cambiar algo, revisa el antes y el después. La siguiente línea escrita es la respuesta: **sí** lo aplica y cualquier otra lo cancela. `custom` describe una combinación de ajustes, no es un perfil que puedas aplicar por nombre.

## Alcance de los interruptores

Usa `/autonomy set <nombre> <on|off>`. Para limitar el ajuste a una carpeta, añade `--project <ruta>` al final de `set` o `preset`, por ejemplo `/autonomy set auto_spawn off --project C:\proyectos\tienda`. La configuración de proyecto más cercana tiene preferencia; cuando no existe, se hereda la global. Con el interruptor maestro global apagado, ningún ajuste local lo anula.

| Nombre | Qué controla |
|---|---|
| `enabled` | Interruptor maestro. Antes de activarlo revisa los demás valores guardados. |
| `auto_spawn` | Automatización de lanzamientos que admiten esta política. |
| `auto_kill` | Automatización de la detención de sesiones aptas. No permite matar cualquier proceso del sistema. |
| `auto_create` | Creación automática cuando la operación y el destino lo permiten. |
| `edits` | Permite proponer creaciones de archivos, ediciones pequeñas y comandos locales desde el chat. |
| `auto_verify` | Se puede guardar, pero ningún flujo ejecuta verificaciones por tenerlo activo. |

Los cambios se guardan y auditan localmente. Revisa el estado efectivo tras un cambio: la política tomada para un turno no equivale a modificar retroactivamente las acciones de ese turno.

## Ediciones pequeñas del asistente

El chat local de terminal permite proponer ediciones y operaciones desde el primer mensaje escrito si no guardaste preferencias de autonomía. No cambia los ajustes globales ni habilita trabajo desatendido. Si ya desactivaste las ediciones, la autonomía o el acceso del proyecto, se respeta tu decisión.

`/edits on` activa **dos** interruptores: `edits` y `enabled`. Deja intactos los demás, incluidos los que ya estuvieran guardados. `/edits off` desactiva solo `edits` y retira confirmaciones pendientes de edición o ejecución asociadas. **No apaga el maestro**. Si necesitas cortar la autonomía en general, usa `/autonomy stop`.

También puedes pedirlo con tus palabras: si dices «arréglalo tú» con las ediciones apagadas, Aether pregunta una vez si las activa. Un «sí» escrito las enciende, igual que `/edits on`, y sigue con lo que pediste. Activarlas no autoriza cambios por adelantado. No se activan por voz.

Usa `edit_file` para un archivo ya seguido por Git y [`write_file`](aether-write-file.md) para crear uno sin sobrescribir. El límite compartido es **un archivo y hasta 20 líneas cambiadas**, sumando añadidas y retiradas. También cuentan los cambios pendientes del asistente en la conversación. No se admite:

- Un archivo con cambios tuyos sin confirmar ni un proyecto con un agente en ejecución.
- Dependencias, archivos de bloqueo, CI, infraestructura, scripts de compilación, instrucciones para agentes, secretos o rutas bajo `.git`.
- Archivos bajo `.aether/`: ahí declaras lo que el asistente ejecuta como verificación, así que solo los cambias tú o una misión.
- Dividir un encargo mayor en varios turnos para sortear el límite.

Consulta `/tools disponibles` para ver qué se ofreció al modelo en el último turno. Con ediciones activas, `/tools` muestra qué herramientas usó. Si la tarea queda fuera de estos límites, solicita una [misión aislada](aether-dispatch.md) en lugar de repetir la edición. El [editor manual](aether-changes.md) es otra vía: ahí eres tú quien modifica y guarda el archivo.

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

Si ya se conoce la prueba, Aether puede incluirla en la propuesta de `edit_file` o `write_file` mediante `check`. Por ejemplo, si pides «corrige el título y pasa la prueba», la tarjeta puede mostrar el cambio y `node --test titulo.test.mjs`. **Un solo sí cubre ambos pasos.** La prueba solo se ejecuta si se aplicó el cambio y siguen vigentes los permisos del proyecto. Quedan dos resultados en la auditoría. Si la prueba falla, el cambio queda **sin verificar**; `/undo` no revierte efectos de los programas.

Sin `check`, la confirmación solo cubre el archivo. Si la prueba se decide después, `run_command` muestra otra propuesta. Una prueba nueva o distinta no hereda autorización.

`run_command` admite estas órdenes. Si el proyecto usa [Cloud Integration con `git-only`](cloud-local-policy.md), no se ejecutan automáticamente después de editar: una petición explícita como «quiero recompilar en local» o «verifica en local» permite proponer **una sola ejecución**. Siempre requiere confirmación escrita, no integra ramas y no sustituye las comprobaciones externas.

| Orden | Qué ejecuta | Límite de tiempo |
|---|---|---|
| `verify.quick`, `verify.full` | Los pasos que el proyecto declara en [`.aether/project.json`](aether-worktrees.md), en orden y hasta el primer fallo. | `timeoutSecs` del archivo, por paso (30 minutos si no lo indica). |
| Un ejecutor de pruebas de la lista | Esa orden. | 10 minutos. |
| `build` (solo para una petición local explícita en `git-only`) | Los pasos de `build.steps` del proyecto, sin ejecutar la configuración de la nube. | `build.timeoutSecs` por paso, o el límite predeterminado. |

Para la verificación declarada por el proyecto:

- **El modelo solo elige el nivel.** Los programas, argumentos, carpetas y variables salen del archivo. También vale la orden escrita tal cual la declara el proyecto, si el nivel tiene un solo paso.
- **La tarjeta enseña todos los pasos**, las variables y el límite antes de que respondas. Si algún paso publica, borra o usa permisos de administrador, pide la frase exacta en lugar de un sí; si descarga y ejecuta código, no se ofrece.
- **Solo corre lo que confirmaste.** Si el archivo cambia mientras la pregunta espera, no se ejecuta nada.
- Los pasos detectados por el tipo de proyecto no cuentan: sin declaración, quedan los ejecutores de la lista.
- Los pasos reciben un entorno reducido, sin tus claves, más las variables de compilación (`CARGO_TARGET_DIR`, `CARGO_BUILD_JOBS`, `RUSTC_WRAPPER`, `SCCACHE_DIR` y las de la cola de compilación) y las que declare el archivo.

La [lista de órdenes admitidas](../src-tauri/src/verify/allowlist.rs) limita programas y argumentos. No entrega una expresión arbitraria a un intérprete. La lista del asistente también contempla `cargo check` y `cargo clippy` sin `--fix`. Incluso estos comandos pueden compilar dependencias, ejecutar código del proyecto o generar archivos. No son equivalentes a una inspección de solo lectura. Una línea `!` tecleada por ti y las [verificaciones de un worktree](aether-worktrees.md) siguen rutas distintas.

## Qué sigue requiriendo atención


Una confirmación solo cubre lo que muestra la tarjeta. Para [guardar en Engram](verifiable-memory.md), ni la voz ni la autonomía sustituyen el consentimiento por teclado. La [búsqueda web](aether-web-research.md) parte de una pregunta pública escrita, sin una segunda confirmación; no autoriza otras acciones. Si el estado tras una interrupción es incierto, inspecciona el resultado antes de volver a intentarlo.

Código: [perfiles e interruptores](../src-tauri/src/persistence/autonomy.rs), [comandos del panel](../src-tauri/src/tui/chat/panel/autonomy.rs), [efecto de `/edits`](../src-tauri/src/aether.rs#L2273) y [contrato de edición](../src-tauri/src/aether.rs#L5831).
