# Control acotado del nodo Linux

Las operaciones locales de control usan un único runner interno que limita el tiempo y los bytes de salida de `systemctl`, `systemd-run`, `loginctl`, `git` y las consultas de versión. El entorno del hijo se limpia y cada llamada recibe solo las variables explícitas que necesita.

## Comportamiento

| Situación | Resultado seguro |
|---|---|
| Vence el plazo o la salida excede el límite | Se termina el grupo de procesos y la operación falla sin exponer texto remoto. |
| `systemctl` devuelve un estado conocido activo | El nodo conserva el resultado activo. |
| `systemctl` devuelve `inactive` o `failed` | El nodo conserva el resultado inactivo existente. |
| Salida inválida, estado desconocido o llamada no exitosa | El estado queda sin resolver; no se libera una plaza ni se infiere que terminó. |

Los comandos de control mantienen sus argumentos y límites funcionales actuales. El helper no reemplaza el aislamiento ni los límites del trabajo de compilación. No se ejecutaron pilotos en esta máquina; la validación Linux manual sigue pendiente.

## Cuenta de agente

También se acotan las consultas del gestor de la cuenta de agente y la lectura de la versión de Codex. La versión debe coincidir exactamente con una única línea de la política aprobada, sin interpretar texto adicional. Una respuesta ambigua de inicio o parada no equivale a una ejecución terminada. La reconciliación sigue dependiendo del intento y de su estado asociado a la identidad registrada.
