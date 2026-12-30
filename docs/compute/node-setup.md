# Aprovisionamiento manual del nodo Linux

[El instalador](vm-installer.md) hace todo esto con un solo archivo. Aquí se describe qué exige el nodo y por qué.

Este documento configura un trabajador Linux x64 dedicado. No instala servicios ni accede a una máquina remota. El operador provisiona previamente sistema, herramientas, repositorios y caches; el nodo solo ejecuta el SHA local aprobado. El piloto real queda pendiente.

## Cuenta y herramientas

- Usar una cuenta dedicada sin llaves SSH, tokens, credenciales de nube, sesiones de agente ni acceso a datos personales. No reutilizar una cuenta de escritorio.
- Usar una cuenta sin privilegios con `HOME` en `/home/<usuario>` (solo letras y números ASCII, punto, guion o guion bajo). No se acepta `root` ni un usuario con política o estado del agente. El directorio de estado `~/.local/state/aether-node` es privado (`0700`); la política en `~/.config/aether-node/policy.json` es privada (`0600`). No permitir que candidatos cambien esos archivos.
- Proporcionar ejecutables reales en `/usr/bin/git`, `/usr/bin/node`, `/usr/bin/npm`, `/usr/bin/cargo`, `/usr/bin/rustc`, `/usr/bin/env`, `/usr/bin/timeout`, `/usr/bin/loginctl`, `/usr/bin/systemctl` y `/usr/bin/systemd-run`. No depender de `PATH` de usuario, `~/.cargo/bin`, wrappers personales ni variables heredadas.
- Para `full`, el administrador debe instalar el ejecutable **real** en `/usr/local/bin/aether-node`. Se exige el mismo archivo que ejecuta el supervisor; el archivo y todas las carpetas superiores han de pertenecer a root, sin enlaces ni escritura para grupo u otros. El nodo se ejecuta como usuario sin privilegios, nunca como root. Se rechaza una copia en el HOME del usuario de compilación. Dentro de la unidad aislada de usuario, el supervisor coteja los modos, dispositivos e inodos de esas cinco rutas con `/usr/bin/stat` en el gestor de systemd del usuario, que debe confirmar el UID 0 real. No basta un UID sin correspondencia dentro de la unidad.
- También se requiere `/usr/bin/true`; la sonda de sandbox lo ejecuta dentro del gestor systemd.
- En Debian 13, instalar `dbus-user-session`: sin el bus de sesión, `systemd-run --user` no conecta aunque el gestor figure como `running`. Ubuntu 22.04 no sirve: su systemd 249 no admite este aislamiento en servicios de usuario. [Registro del piloto](pilot-google.md).
- Habilitar el gestor systemd del usuario y linger. `probe` realiza una sonda acotada de capacidades con timeout; debe confirmar Linux x64, linger y las propiedades de red privada, cgroup y aislamiento. Si systemd no admite cualquiera, el nodo responde no viable; no se relaja el sandbox.
- El administrador prepara `/var/cache/aether-node` y las entradas de cada proyecto. Padres y entradas deben ser directorios regulares no escribibles por grupo/otros; no se aceptan symlinks, archivos especiales ni nombres de credenciales. En el código desempaquetado de Cargo se admiten las carpetas `credentials` (como `Security/Credentials` de `windows-sys`) y el módulo `src/token` de `winnow-1.0.5` de crates.io con su `mod.rs` regular. Se revisan también sus permisos y todo su contenido. No se admiten archivos llamados `token` ni `credentials`.
- En Debian 13 las sesiones usan `umask 0002`, y el nodo rechaza lo que quede con escritura para el grupo. Ejecutar `umask 022` antes de crear a mano el espejo y las cachés, y `umask 077` antes de crear `~/.config`, `~/.config/aether-node` y la política: esa carpeta debe quedar en `0700` y el archivo en `0600`.

## Espacio de trabajo

Antes de crear un intento, el nodo exige **40 GiB libres** en el volumen que contiene el estado del nodo y los checkouts. La comprobación consulta el espacio disponible del sistema de archivos y falla cerrada si no puede medirlo. El nodo no borra archivos ni amplía discos; el operador debe revisar el volumen y limpiar o ampliarlo manualmente.

El campo `probe.tools` informa la presencia de ejecutables fijos en `/usr/bin`, incluidos `env`, `timeout`, `loginctl`, `systemctl`, `systemd-run` y `true`. Esa lista no acredita versiones ni reemplaza la sonda de viabilidad del gestor systemd. La validación del trabajo compara las cinco versiones de herramientas de `toolchain.json` antes de reservar.

## Fuentes y caches offline

Por cada ID de proyecto de 64 hex minúsculas, aprovisionar exactamente:

```text
/var/cache/aether-node/<project-id>/cargo/registry/
/var/cache/aether-node/<project-id>/cargo/git/
/var/cache/aether-node/<project-id>/npm/
/var/cache/aether-node/<project-id>/toolchain.json
```

Los tres directorios deben existir, ser legibles por la cuenta dedicada y no ser escribibles por grupo/otros. Mantenerlos prellenados y sin `.npmrc`, tokens, credenciales, `config` de Cargo de usuario, enlaces o archivos especiales. No actualizar el cache durante un trabajo. El archivo privado de solo lectura `toolchain.json` guarda exactamente la primera línea de `--version` para cada ejecutable fijo, por ejemplo:

```json
{"git":"git version 2.x.y","node":"v22.x.y","npm":"10.x.y","cargo":"cargo 1.x.y","rustc":"rustc 1.x.y"}
```

El nodo compara estas versiones antes de reservar; si falta una herramienta o cambió una versión, informa la razón y trata el cache como vacío. El nodo monta cada cache solo lectura en un HOME privado de intento y ejecuta `npm ci --ignore-scripts --offline`; Cargo se prepara con `fetch --locked --offline` para los manifiestos `src-tauri`, `aether-desktop`, `aether-run`, `aether-worktrees` y `aether-node`, y todo el trabajo queda `CARGO_NET_OFFLINE=true`. Se conservan y comparan los bytes de los lockfiles antes/después del script.

El operador mantiene una copia bare completa y local por proyecto, propiedad de la cuenta dedicada, en una ruta absoluta estable. Debe contener el SHA autorizado; no se usa un remote. El nodo copia los objetos a un almacén `.git` limpio sin alternates ni hardlinks y hace checkout detached exacto. Rechaza repositorios shallow/promisor, submódulos, symlinks, punteros Git LFS y tipos especiales; no ejecuta hooks ni filtros del origen. El checkout no modifica el bare.

## Aislamiento y evidencia

Cada intento usa HOME, checkout, TEMP/TMP y `evidence` privados. Cada paso monta `/tmp` y `/var/tmp` en tmpfs privados de modo 0700. Para los sockets de prueba, `verify.mjs` comprueba el montaje de `/tmp` y su propietario, o exige el directorio compartido de root con bit de permanencia. Los pasos fijos de npm, Cargo y verificación corren en unidades systemd limitadas por el tiempo restante, con `KillMode=control-group`, `Restart=no`, `BindsTo` del supervisor, `PrivateNetwork=yes`, `IPAddressDeny=any`, `ProtectSystem=strict`, `ProtectHome=tmpfs`, `NoNewPrivileges` y sockets del gestor/SSH inaccesibles. Para las pruebas de terminal, `full` usa `/usr/bin/bwrap` dentro de la unidad aislada para montar un devpts propio, sin exponer las terminales del anfitrión. Antes de npm/Cargo, `full` exige una unidad privada de prueba que use las mismas propiedades de loopback y un rol interno limitado a comprobar namespace distinto, interfaz única `lo` y conexión local; no ejecuta archivos del checkout. Si falla, aborta sin comenzar el build. Solo `verify.mjs full` recibe después `IPAddressAllow=localhost` y AF_INET/AF_INET6 (además de AF_UNIX): varias pruebas enlazan servidores TCP locales. El mismo preflight vuelve a comprobar las garantías inmediatamente antes de iniciar la suite. Esto no concede acceso a interfaces del host ni a destinos externos; npm, Cargo y release conservan AF_UNIX. Solo se exponen como directorios de trabajo escribibles la copia de código, el HOME desechable y el directorio de temporales. La carpeta de evidencia queda fuera de la unidad candidata. El entorno de cada herramienta se limpia explícitamente; no se transmite el entorno del manager. No se ofrece fallback si una propiedad falla.

Para `release`, tras terminar y cerrar el sandbox, el nodo acepta solo archivos regulares no simbólicos desde las rutas release previstas. Si un archivo supera 128 MiB, permanece allí y `recv` indica que excede el límite, sin invalidar la compilación. Las cinco salidas Linux se escriben con modo `0600` directamente en:

```text
~/.local/state/aether-node/runs/<run>/<attempt>/evidence/
```

Nombres exactos: `aether-tui`, `aether-observer`, `agent-radar-history`, `aether-agy-statusline` y `aether-worktrees`. No se sigue ni se acepta una ruta indicada por el trabajo. Cada copia se vuelve a comparar en SHA-256. El supervisor guarda tamaño y huella en `outputs.json` antes de cerrar el intento; el candidato no tiene acceso a ese directorio. El intento requiere las cinco salidas; si falta una o cambia durante la copia, el resultado de build falla. El node usa el SHA de código aprobado como `control_sha` para esta ejecución Linux manual; no es el SHA de control de GitHub Actions.

No hay transferencia automática. Solo `recv` con nombre fijo, posición e identidad coincidente de run/attempt/epoch/spec puede leer estas copias después del éxito. Se necesita una [recogida explícita](transfers.md).

## Concurrencia y cola de compilaciones

El protocolo `hello` mantiene su negociación de versión `v1` (`use: 1, min: 1, max: 1`) y anuncia el soporte de concurrencia mediante `caps`:

- **Agentes concurrentes (`agent_concurrency`)**: el nodo de agentes ya no limita a un único intento abierto. Múltiples agentes pueden trabajar simultáneamente en el mismo proyecto o en proyectos distintos; cada intento conserva su propio checkout, unidad systemd, archivo de eventos, registro y PTY aislados. La recepción de paquetes (`incoming`) admite hasta 8 subidas activas y 512 MiB acumulados con jerarquía de bloqueos separada (metadatos breves → bloqueo por subida → bloqueo por `(proyecto, commit)` al importar a Git), permitiendo que subidas simultáneas del mismo commit converjan sin bloquearse ni corromper el almacén bare.
- **Compilaciones simultáneas y cola FIFO (`build_queue`)**: el nodo de compilación ejecuta hasta **2 compilaciones activas a la vez en total** (entre todos los proyectos de la VM). Si los 2 cupos están ocupados y el cliente envía `queue: true`, los intentos adicionales se materializan y persisten en `~/.local/state/aether-node/queue.json` en orden estricto FIFO (hasta 64 en espera, hasta 6 horas de espera acotadas por `stops_ms - 5 min`). Los clientes antiguos sin `queue: true` siguen recibiendo `worker_busy` (compatibilidad cerrada hacia atrás).
- **Promoción y presupuesto**: cuando una compilación termina, falla, se cancela o se reconcilia inactiva, el nodo promueve automáticamente la cabeza FIFO (al cierre de `exec_attempt`, mediante `ExecStopPost` ejecutando el verbo local `aether-node reconcile-queue`, y en consultas `status`/`start`/`cancel`). Al promoverse se sella un presupuesto de ejecución fresco (`execution-budget.json`) para que la espera en cola no consuma `time_secs` ni invalide la aprobación inicial de 15 minutos, validando el `boot_id` actual y el `ApprovalBinding` original. Si la VM se reinicia (`boot_id` distinto), los trabajos en cola se marcan `lost`.
- **Aislamiento preservado**: únicamente la unidad supervisora de confianza (`aether-node-<run>-1.service`) recibe `ReadWritePaths` sobre `state_dir` para actualizar `queue.json` y promover la siguiente entrada; las unidades candidatas no confiables (`aether-node-job-*`) conservan íntegros `ProtectHome=tmpfs`, red aislada y `BindPaths` limitados a su intento.

## Límites

No se configura SSH ni se habilita red externa, fetch por red, gasto, reemplazo de máquina, ejecución arbitraria, GPU o descarga externa. No se ejecutó una compilación ni una sonda real como parte de este cambio local.
