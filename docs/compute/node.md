# Nodo Linux acotado

Las políticas y registros locales se abren como archivos privados, regulares y de enlace único, con lectura limitada por descriptor, sin seguir symlinks ni bloquearse en FIFO. Si el tamaño o la identidad del archivo cambia durante la lectura, el nodo falla de forma cerrada; una lectura dudosa nunca autoriza un relanzamiento.

Para SSH configura primero la [orden forzada](gate.md) con el identificador de `/equipos preparar <alias> build`. Detrás de ella, `aether-node serve` procesa una sola petición JSON en stdin y devuelve exactamente una respuesta JSON en stdout. Este primer nodo sirve a una cuenta dedicada de una VM Linux preparada manualmente. Solo acepta proyectos y recetas preautorizados, y solo materializa commits que ya están en un repositorio bare local.

## Preparación manual

1. Crear una cuenta Linux dedicada sin claves SSH de agente, tokens, credenciales de nube ni otras sesiones.
2. Instalar `aether-node`, `/usr/bin/git`, `/usr/bin/node`, `/usr/bin/npm`, `/usr/bin/cargo`, `/usr/bin/rustc` y systemd de usuario. Configurar linger en la VM si el servicio debe sobrevivir al cierre de SSH. El nodo exige Linux x64 y rutas de herramienta fijas.
3. Crear `~/.config/aether-node/policy.json` con modo `0600` en un directorio de modo `0700`. La política enumera IDs de proyecto (64 hex minúsculas), repositorios bare locales absolutos y las recetas `full` y/o `release` permitidas.
4. Preprovisionar, para cada ID, los caches offline y su fingerprint de herramientas descritos en [node-setup.md](node-setup.md). `start` rechaza herramientas o versiones ausentes/cambiadas y caches incompletos.
5. Mantener el repositorio bare disponible localmente. Debe ser completo, no escribible por grupo/otros y no usar alternates. El nodo no ejecuta `fetch`, `push`, SSH ni otro acceso de red para obtener código.

La forma mínima de la política es:

```json
{"version":1,"machine":"vm-linux-01","projects":{"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef":{"sourceBare":"/srv/aether/aether.git","full":true,"release":true}}}
```

El servicio rechaza política, estado, archivos o directorios que no pertenezcan a la cuenta, que sean symlinks o que tengan permisos de grupo/otros. El usuario operador es responsable de que la cuenta sea dedicada y no contenga secretos accesibles al proceso de compilación.

## Protocolo v1

Los ejemplos siguientes son las peticiones interiores. El límite de 1 MiB incluye también la envoltura de `gate` en SSH. Cada invocación `serve` acepta un único documento JSON, máximo 1 MiB, con claves desconocidas rechazadas. Petición y respuesta incluyen `rid`; no se escriben logs o diagnósticos en stdout.

| Operación | Campos adicionales | Respuesta |
|---|---|---|
| `hello` | ninguno | versión `use: 1`, máquina y capacidades |
| `probe` | ninguno | proyectos permitidos; declara `network: false` y `spending: false` |
| `put` | `upload` | [Recepción en cuarentena](incoming.md) solo con `allowImport: true` en ese proyecto, nunca por defecto |
| `recv` | `run`, `attempt`, `epoch`, `spec_sha`, `file`, `offset` | parte de una salida declarada, nunca una ruta libre |
| `start` | `run`, `attempt`, `epoch`, `spec_sha`, `spec`, `approval` | `accepted`, estado actual, o error `denied`, `conflict`, `refused` |
| `status` | `run`, `attempt`, `epoch` | `offered`, `accepted`, `running`, `stopping`, `ended`, `not_found` o `uncertain` |
| `cancel` | `run`, `attempt`, `epoch`, `mode: "stop"`, `grace_s` (1–300) | `stopping`, `refused` o `uncertain` |
| `sources` | `project`, `commits` (de 1 a 64 SHA completos) | cuáles tiene el espejo (`mirror`) y cuáles se recibieron ya (`sent`) |
| `log` | `run`, `attempt`, `epoch`, `spec_sha` | el final del registro de un intento terminado |
| `usage` | ninguno | qué tiene la máquina y cuánto usa ahora |

Todas incluyen `v: 1`. `spec` es un string con los bytes JSON de `aether_run::Run` tal como los congela el cliente. `spec_sha` es SHA-256 hexadecimal minúsculo de los bytes UTF-8 de ese string. `approval` conserva el JSON de `aether_run::Approval`; su `binding` debe coincidir con proyecto, SHA completo de commit, destino, huella de receta y límites del permiso. El cliente calcula `recipeSha` con `aether_run::sha256(&serde_json::to_vec(&run.recipe)?)` para compartir la serialización del contrato.

`run` debe ser 32 hex minúsculas, `commit`/`source_sha` 40 hex minúsculas y `epoch` debe coincidir con el dueño guardado. `project` debe ser un ID permitido de 64 hex minúsculas y `destination` la identidad exacta de la máquina. El nodo admite únicamente `attempt: 1`, sin reintentos, gasto ni efectos externos. El límite de inactividad se admite solo cuando receta y permiso coinciden exactamente en `idleSecs: 900`; el formato legado con ambos valores ausentes conserva el comportamiento anterior.

`sources` responde solo de proyectos permitidos por la política de esa cuenta, y también existe en la cuenta de agente. Tanto un commit de `mirror` como una importación previa verificada de `sent` (misma máquina, rol y proyecto con `allowImport: true`) pueden servir como base incremental de un envío `put`. La respuesta no reserva nada: el inicio vuelve a comprobar el commit.

`log` devuelve como mucho 256 KiB, en líneas completas y sin caracteres de control, y `cut` dice si falta el principio. Es texto del proyecto y de sus herramientas: puede contener cualquier cosa que imprimieran, no prueba el resultado y el cliente lo muestra como cita. Exige la identidad completa del intento, su recibo final y el permiso vigente.

`usage` existe en las dos cuentas y solo lee. Mide la CPU entre dos lecturas de `/proc/stat` separadas 300 ms; el resto sale de `/proc/meminfo`, del volumen donde la cuenta guarda su trabajo, de `/etc/os-release` y del reloj de arranque. Devuelve `machine` y, si se pudieron leer, `os`, `cpus`, `cpu_percent`, `memory_mib`, `memory_free_mib`, `disk_mib`, `disk_free_mib`, `up_ms` y `stops_ms`. Un dato que no se pudo leer falta; nunca es cero. No ejecuta los agentes, así que contesta aunque estén trabajando.

`hello` anuncia las tres capacidades. Un nodo anterior no las tiene y el resto del protocolo no cambia. El cliente no envía `usage` a un nodo que no la anunció.

## Inicio y recuperación

- El run debe pasar `Run::validate` y traer una aprobación vigente sobre los bytes exactos de `spec`.
- La receta debe tener exactamente un paso `cwd: "."`, `run: ["node", "scripts/verify.mjs", "full"]`, `release`, `release-windows` o `deliver`; la política del proyecto debe habilitarla (`deliver` exige `full`, `release` y `releaseWindows` activos a la vez, sin cambiar el esquema de `policy.json`). Cuando `/usr/bin/x86_64-w64-mingw32-gcc` está disponible, `hello` anuncia la capacidad `deliver_dual`.
- La receta `deliver` ejecuta en un único intento, checkout, presupuesto y recibo la secuencia `full_loopback_probe` -> `npm_install` -> `cargo_fetch_0..4` -> `verify_full` -> limpieza segura de `target/debug` -> `verify_release` -> `verify_release_windows`, valida los diez binarios (cinco ELF Linux + cinco PE x64 Windows comprobados con `valid_exe`, fallando si cualquiera falta o supera 128 MiB) y los sella juntos en `evidence/outputs.json` para `storage` y `recv`.
- El origen debe ser un repositorio bare completo, local y dedicado que contenga el SHA completo. Cada copia usa un `.git` nuevo y una revisión fija, sin enlaces duros, ramas, remotos, hooks ni configuración heredados.
- Se reconstruyen los objetos alcanzables desde ese commit, incluidos sus antecesores. Una rama distinta que comparta el mismo paquete Git no debe aparecer ni siquiera como objetos sin referencia. Para un envío incremental se importa del espejo solo el historial de la base aprobada. El nodo descarta la copia privada provisional antes de entregar la carpeta y no modifica el espejo.
- Reserva espacio para la copia provisional y el historial reconstruido a la vez. Este filtro delimita la copia de Git; **no** oculta por sí solo otros archivos que pueda leer la cuenta de Linux.
- Se rechazan alternates, objetos promisor/shallow, enlaces simbólicos, submódulos, entradas especiales y punteros Git LFS. La copia de objetos tiene un tope de 8 GiB y un millón de entradas; no altera el repositorio del operador.
- Se sincronizan `spec.json`, `approval.json`, `owner.json` y checkout en una carpeta provisional antes de publicarla mediante rename. Luego se guarda `launch.json` antes de solicitar la unidad systemd.
- Antes de arrancar se valida la carpeta del intento, la reserva privada de la unidad exacta y la ausencia de estado o recibo anterior. Un enlace roto no equivale a un fichero ausente. El registro de salida se crea una sola vez y no se trunca uno existente. Los ficheros de bloqueo del nodo deben ser privados, regulares y sin enlaces adicionales.
- Repetir el mismo ID, intento y huella consulta el estado. Una huella diferente es `conflict`. Si quedó marca provisional o una reserva de lanzamiento sin prueba del resultado, el nodo responde `conflict`/`uncertain`; no repite automáticamente. Una consulta tampoco comunica un fin sin haber guardado su recibo.
- Cancelar un intento aún no creado persiste `cancelled-<attempt>.json`. Un `start` retrasado para ese intento responde `refused` y no lo lanza.
- `state.json` precede al primer paso. Systemd usa `KillMode=control-group`, `Restart=no`, `BindsTo`/`After` del supervisor, un `RuntimeMaxSec` calculado del permiso, `PrivateNetwork=yes` e `IPAddressDeny=any`. Solo el paso completo de verificación recibe, dentro de ese namespace privado, `IPAddressAllow=localhost` y familias AF_INET/AF_INET6 además de AF_UNIX, porque la suite usa servidores TCP locales. Un rol interno fijo comprueba antes de ejecutar que su namespace difiere del supervisor, que la única interfaz es `lo` y que el loopback funciona; si no puede demostrarlo, no ejecuta la suite. No se habilita red del host ni salida externa. npm, Cargo y la receta release conservan solo AF_UNIX. Los procesos no ven el bus de systemd, SSH, el hogar del operador ni sus variables de entorno. `output.log` se limita al menor `logMb` entre receta y permiso. Una cancelación aplica el `grace_s` limitado al supervisor; systemd termina todo su cgroup. Un estado `deactivating` sigue activo hasta confirmar el final; uno inactivo sin recibo se reconcilia como `lost`; una consulta fallida queda `uncertain`.

## Fuera de alcance

No hay instalación del nodo, servidor SSH, fetch remoto, secretos, CLI arbitrario, acceso libre a archivos, GPU, sustitución de máquina ni gasto. Solo se admiten el envío Git opcional y la recuperación de salidas declaradas. `serve` no ofrece shell. El subcomando interno `exec --run <id> --attempt <n>` solo acepta identidad guardada y aprobación vigente; nunca recibe argv de trabajo. No se hicieron pruebas reales en esta máquina.

El nodo es una herramienta Linux independiente. El plan Linux de comprobación rápida añade su chequeo de tipos; el completo añade sus pruebas. CI de Linux también compila su versión de distribución sin instalarla ni publicarla. No cambia la lista de los cinco programas que recibe el usuario de escritorio.

## Viabilidad de la máquina y límites actuales

`probe` devuelve `role: build`, `machine`, `linux`, `arch`, `systemd_persistent`, `memory_mib`, `tools`, `projects`, `network: false` y `spending: false`. `systemd_persistent` solo es verdadero en Linux x64 cuando loginctl confirma linger, el gestor de usuario responde y systemd-run prueba las propiedades requeridas de red privada, `ProtectHome` e `InaccessiblePaths`. Antes del primer paso de una receta `full`, una unidad privada adicional comprueba `IPAddressAllow=localhost`, las familias de socket y un loopback utilizable usando solo el rol interno de prueba, nunca el código del proyecto. Si esa prueba o las comprobaciones de namespace/interfaz fallan, el trabajo full aborta antes de npm/Cargo o de la suite. No convierte el probe general en permiso de red y no cambia la receta release. `tools` contiene nombres simples en minúsculas y solo comprueba rutas fijas `/usr/bin`; nunca consulta almacenes de credenciales.

El nodo solo es apto para una VM configurada manualmente según [node-setup.md](node-setup.md). No hay transferencia, alta ni acceso remoto automáticos. Las funciones se documentan y prueban con fixtures sin ejecutar trabajos reales; el piloto Linux y la validación de sistema siguen pendientes.

## Identidad y ciclo de vida

Para un intento existente, `status.result` devuelve el run, attempt, epoch y `spec_sha` comprobados contra `owner.json`. Si no existe, `epoch` y `spec_sha` son `null`; un tombstone devuelve su epoch confirmado y `spec_sha: null`. Los recibos terminales tambien deben coincidir con run, attempt, epoch y `spec_sha` del owner persistido; un recibo danado o discordante da `conflict`.

Solo se admite un intento pesado sin recibo terminal por directorio de estado, aunque otro alias/proceso lo solicite. Reservas ambiguas tras reinicio bloquean nuevos trabajos y nunca se relanzan. `cancel` valida el owner o tombstone, persiste `desired: stop` bajo lock y libera el lock antes de llamar a systemd. El supervisor tiene RW solo para su intento y el archivo de lock existente; el intento anidado queda `BindsTo`/`After` del supervisor para detenerse si este desaparece. Al reconciliar una interrupción no basta la parada del supervisor: también se comprueba el servicio principal, la sonda de red de `full`, npm y cada preparación Cargo. Una consulta incierta no libera el intento.

El sondeo de capacidad valida el `spec.json` privado, su SHA, la receta fija y la identidad exacta del nodo antes de aceptar un recibo terminal como prueba de que el cupo quedó libre. Esa prueba de capacidad no exige que el proyecto siga en la política actual: retirar o deshabilitar su receta no debe dejar ocupado el nodo indefinidamente. En cambio, todo `start`, estado, cancelación y recuperación de ese intento conserva sus comprobaciones de autorización vigentes; el recibo nunca reactiva un permiso ni autoriza otro trabajo del proyecto retirado. Si falta el recibo o su identidad no coincide, la reserva sigue bloqueando nuevos intentos.

## Duración observada

Si el ejecutor midió la receta completa con un reloj monótono, el recibo y la consulta de estado incluyen `active_secs` (segundos, redondeados hacia arriba y dentro del permiso). No se cuenta la espera hasta que el PC vuelva a conectarse. Un recibo anterior o un resultado sin medición no aporta una estimación y no se interpreta como cero.

## Presupuesto de compilación

Cada intento de compilación guarda una sola reserva privada ligada a los bytes exactos de `spec`, al intento y al identificador de arranque Linux. La ventana combina el plazo aprobado con `CLOCK_BOOTTIME`, que también avanza mientras la VM está suspendida. El nodo comprueba la reserva al admitir `start`, antes de arrancar el gestor, al ejecutar cada paso y durante la supervisión del proceso, incluso si no hay salida. Repetir una solicitud no renueva el plazo. Un reinicio, reloj inconsistente, reserva ausente o dañada, o vencimiento impide ejecutar o declarar éxito; no se crea una nueva autorización automáticamente. Si vence un paso activo, solo se informa el vencimiento después de confirmar la parada de su unidad exacta; una parada incierta permanece sin éxito y requiere reconciliación. El recibo `permit_elapsed` lleva `exit_code: null` y distingue el plazo absoluto del límite de inactividad (`timed_out`). Ninguno demuestra un fallo de pruebas. Un cliente anterior que no reconozca el nuevo resultado deberá mantenerlo como incierto.

## Progreso durante el trabajo

Una respuesta explícita `status` puede incluir `result.progress` si el intento conserva metadata de la misma identidad. Es opcional y compatible con nodos anteriores. Solo incluye un paso fijo, bytes del registro retenido, si alcanzó el límite y, cuando puede medirse con seguridad, segundos desde la última salida. No incluye salida del proceso, rutas ni errores. La falta de datos no permite declarar inactividad. Con el límite exacto de 900 segundos, solo el nodo puede detener un paso si observa durante todo ese intervalo tanto cero bytes nuevos (aunque el registro ya esté lleno) como CPU sin avance en la unidad systemd hija exacta; un dato desconocido reinicia la ventana. Antes de registrar `timed_out`, vuelve a muestrear y exige confirmar que la unidad terminó. Un paso que sigue usando CPU no se detiene por ser silencioso. El límite de tiempo total y el permiso de 9000 segundos no cambian. Consulta [progreso Linux](progress.md).

Las consultas y operaciones de control del gestor de servicios también son acotadas; un estado inválido o sin respuesta permanece incierto y nunca libera la plaza. Consulta [control Linux](control.md).

Antes del primer proceso de cada receta, el nodo conserva una huella acotada de los archivos regulares del checkout recién materializado, incluidos `.git/HEAD` y `.git/config`. Revalida bytes, identidad y modo ejecutable después de preparar dependencias y al cerrar la verificación. En `release`, las cinco rutas de salida deben estar ausentes antes de verificar; un archivo preexistente, un cambio del código fuente o una ruta insegura invalida la evidencia. Los archivos que se crean durante el trabajo y `.git/index` quedan fuera de esta huella. Deben existir desde el principio los cinco `Cargo.lock` de la receta y el `HEAD` exacto. Límites del inventario de fuentes: 64 MiB por archivo, 512 MiB de contenido en total y 64 MiB de presupuesto de metadatos. Este control no detecta cambios transitorios que se reviertan entre lecturas ni sustituye el aislamiento del proceso.
