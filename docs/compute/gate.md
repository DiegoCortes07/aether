# Puerta SSH del nodo Linux

La puerta `gate` limita el protocolo remoto a un comando forzado exacto y a un identificador no secreto del registro. No autentica al controlador, no sustituye las reglas de SSH por cuenta y no cambia el uso local directo ni los procesos de systemd.

## Contrato

El comando forzado debe ser exactamente uno de estos:

```text
/usr/local/bin/aether-node gate --client <64 hex minúsculas> --role build
/usr/local/bin/aether-node gate --client <64 hex minúsculas> --role agent
```

La variable de sesión SSH `SSH_ORIGINAL_COMMAND` debe coincidir byte por byte con `/usr/local/bin/aether-node serve`, sin argumentos. La puerta lee una sola solicitud JSON externa, de hasta `MAX_REQUEST_BYTES` incluidos el sobre y la solicitud interior:

```json
{"gate":1,"registry":"<64 hex minúsculas>","rid":1,"request":"<JSON v1 existente como string>"}
```

El sobre no admite claves desconocidas ni duplicadas. La identidad `registry` debe coincidir con `--client`; la solicitud interior debe tener versión 1 y el mismo `rid`. Después de validar, los bytes de la cadena se entregan sin reconstruirlos a `serve_stdio` (rol `build`) o `agent-serve` (rol `agent`). Un controlador diferente recibe únicamente el error v1 `denied/other_registry`; no se invoca el servicio. Una solicitud malformada o un comando distinto no habilitan el protocolo anterior.

## Límites

- `registry` no es secreto ni autenticación. Conservar una cuenta Linux y una clave SSH distintas por rol, `ForceCommand`, permisos de archivos y política local.
- El comando remoto de SSH no puede seleccionar ni añadir comandos; solo la orden forzada decide qué servicio recibe cada solicitud.
- `serve` y `agent-serve` directos siguen disponibles localmente si no hay señales de una sesión SSH (`SSH_ORIGINAL_COMMAND`, `SSH_CONNECTION` o `SSH_CLIENT`). En una sesión SSH la CLI rechaza ambos comandos directos antes de cargar la política. `agent-exec` y los procesos de systemd conservan su ruta local.
- El rechazo de forma no imprime solicitud, identidad, secreto ni diagnóstico de sistema operativo.
