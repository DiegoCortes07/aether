# Puerta SSH y continuidad del nodo Linux

La conexión remota usa el sobre v2 para comprobar el registro del controlador, la identidad del disco de estado de **ese rol** y la diferencia de reloj antes de aceptar una petición v1. El protocolo interior build/agent sigue en v1; la puerta no es autenticación ni sustituye las reglas SSH por cuenta.

## Contrato SSH

El comando forzado debe ser exactamente uno de estos:

```text
/usr/local/bin/aether-node gate --client <64 hex minúsculas> --role build
/usr/local/bin/aether-node gate --client <64 hex minúsculas> --role agent
```

En canales sin terminal, `SSH_ORIGINAL_COMMAND` debe coincidir byte por byte con `/usr/local/bin/aether-node serve`, sin argumentos. La puerta lee una solicitud JSON externa, con un límite de 1 MiB que incluye el sobre y la solicitud interior:

```json
{"gate":2,"registry":"<64 hex minúsculas>","rid":1,"request":"<JSON v1 como string>","sent_ms":1798405194000,"state_id":"<64 hex minúsculas>"}
```

`sent_ms` siempre es positivo. `state_id` solo se puede omitir en `hello`; si se envía, debe coincidir. El primer `hello` validado crea una identidad aleatoria privada en el directorio de estado de esa cuenta. Build y agent tienen identidades distintas. Un archivo ausente en otras operaciones, mal formado, enlazado o cambiado se rechaza como `denied/state_changed`; nunca se reconstruye en silencio.

La diferencia absoluta entre el reloj del nodo y `sent_ms` no puede superar 120 000 ms para `hello`, `probe`, `put`, las consultas `preflight`, `agent_preflight`, `storage`, `usage` y `agent_auth_status`, los envíos `agent_auth_start` y `agent_auth_input`, o los arranques. Una diferencia mayor —o reloj no disponible— devuelve `denied/clock_doubtful` antes de trabajo nuevo. Estado, cancelación (`cancel`, `agent_cancel`, `agent_auth_cancel`), sondeo de login (`agent_auth_poll`) y recuperación de resultados pueden seguir consultándose solo si el `state_id` coincide. Un reinicio del sistema no basta por sí solo para declarar perdido un trabajo.

El sobre no admite campos desconocidos ni duplicados; la cabecera interior también rechaza claves duplicadas, incluida `op`. El registro distinto se responde primero con el error v1 `denied/other_registry` y no carga ni ejecuta el servicio. Tras validar, se conservan los bytes originales de la solicitud interior para el despachador v1. Una forma incorrecta no habilita el protocolo anterior.

## Terminal del agente

Solo la clave restringida de un agente con `pty` y `terminal: true` admite una segunda orden exacta, con terminal tanto en la entrada como en la salida:

```text
/usr/local/bin/aether-node attach --client <registro> --state <estado> --run <encargo> --spec <huella>
```

Todos los campos son hexadecimales en minúscula, de 64 caracteres salvo el encargo (32). No se aceptan comillas, espacios extra, rutas, reenvíos ni un intérprete. Se comprueban registro, estado, encargo, autorización, política, arranque de Linux y plazo. No se elige una conversación desde SSH: se recupera del registro del intento.

La capacidad opcional `attach` permite mirar y, tras confirmación escrita en la terminal (`sí` o `si` en una línea aparte), tomar el control de un encargo en marcha o terminado correctamente. La unidad independiente conserva hasta 256 KiB de salida en memoria si se corta la conexión, sin ampliar el plazo aprobado. El estado interno `attended` se comunica como `running` por `agent_status`. La consulta `agent_visit` lleva la identidad de `agent_status` y devuelve `visit` y `state` (running, completed o unavailable). El número de visita en `agent_result` y `agent_recv` es opcional: si se indica, debe coincidir con la visita que produjo ese resultado. Cada visita se sella por separado.

## Límites

- `registry`, `state_id` y `boot_id` son identificadores, no secretos ni autenticación. SSH sigue exigiendo claves restringidas y distintas por rol.
- `boot_id` es un seudónimo de arranque derivado de la identidad del estado; no revela la ruta ni el identificador crudo de Linux.
- Restaurar o reemplazar un disco que no conserva su archivo privado de identidad deja la ejecución incierta: volver a vincular exige intervención explícita; nunca se interpreta como «no empezó».
- `serve` y `agent-serve` directos siguen disponibles localmente si no hay señales de una sesión SSH. `agent-exec` y los trabajadores systemd conservan su ruta local.
- Un rechazo no imprime la solicitud, el identificador del estado ni diagnósticos del sistema operativo.

Esta comparación detecta un directorio nuevo o incompleto, **no** el retroceso a una instantánea antigua que conserve la misma identidad. Tras una restauración, concilia los intentos y permisos de forma independiente antes de considerar trabajo nuevo. Una respuesta perdida o «no encontrado» no autoriza el reenvío.

La ficha de la propuesta muestra un prefijo del identificador de estado. La aprobación vincula el valor completo, no el de arranque. Ante un rechazo tipificado por el registro, el disco o el reloj, solo la respuesta al envío inicial acredita que no se inició. Si el rechazo llega al consultar, cancelar o reanudar un envío, la operación anterior sigue sin confirmarse. Las propuestas y los recibos antiguos sin esta vinculación se pueden leer, pero no se reutilizan para comunicarse con otro estado.
