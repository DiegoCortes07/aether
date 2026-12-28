# Registro del piloto con una VM de Google

Qué se probó de verdad, qué falló y qué hay que corregir. Cada fila indica si es una **observación** en la VM o una **lectura** de código o manuales. El alcance de los pilotos está en [Qué falta comprobar](pilots.md).

**Estado (2026-12-28):** la VM está creada y activa, con la configuración prevista según la ficha de la consola que pegó el usuario. Codex, Claude y Antigravity tienen sesión propia en la VM y cada uno completó una prueba a mano. Aether conecta con la VM por SSH desde Windows y completó un encargo de `/llevar` con Codex: propuesta, envío, resultado y recogida en cuarentena, con el cambio exacto que se pidió. Aún no hay compilación remota. El nodo instalado sale de `68432ac7`, sin publicar en GitHub.

## Pasos

| Paso | Estado |
|---|---|
| 1. Crear la VM y comprobar el aislamiento | **Hecho** el 2026-12-28. VM lista (systemd 257, 8 núcleos, 31 GiB de RAM, 93 GB libres). La sonda corregida solo ve `lo` y sale con 0 |
| 2. Aether de esta rama en el PC, sin tocar los datos del Aether de uso diario | Fusionado `main` (`15244ac9`) en la rama con `257be3a4`; compilación release correcta en Windows (11 min 19 s) y arranque `--compute-smoke` correcto en los cuatro ejecutables, en `src-tauri/target/release` de esta rama. Pruebas sin ejecutar. Falta abrirlo: antes hay que copiar la carpeta de datos (H5) |
| 3. Herramientas, cuenta de compilación, espejo Git y cachés en la VM | Git 2.47.3, Node 24.24.0, npm 11.21.3 y Rust 1.99.1 instalados en `/usr`. Falta la cuenta, el espejo y las cachés |
| 4. Compilar e instalar `aether-node` en la VM | **Hecho** con `68432ac7`: `aether-run` pasa sus 18 pruebas y el nodo las 173 suyas; 20 repeticiones sin fallos. Instalado en `/usr/local/bin/aether-node`, de `root` y con modo 755. Hay que volver a instalarlo antes de la primera compilación, por el cambio de `umask` de H11 |
| 5. Alta con `/equipos`, sonda SSH y permiso del proyecto | **Hecho** el 2026-12-28 para la cuenta de Codex. La sonda reconoce el mismo equipo tras detener e iniciar la VM. Falta la cuenta de compilación |
| 6. Corte y vínculo con `/gasto manual` | **Hecho** el 2026-12-28; se repite en cada encendido (H18) |
| 7. Primera compilación remota | Pendiente |
| 8. Agentes en la VM | Se adelanta a la compilación. Cuentas creadas: una exclusiva para Codex 0.180.0 (se probará con `/llevar`) y otra para abrir a mano Claude 2.1.352 y Antigravity 1.6.4. `bwrap`, el aislamiento que usa Codex, funciona dentro de una unidad con los límites del nodo. Codex: sesión de ChatGPT iniciada con código de dispositivo; `codex exec --sandbox workspace-write`, lanzado a mano, creó el archivo pedido con el modelo `gpt-6.3-astra`. Claude (`claude -p`, con suscripción) y Antigravity (`agy -p`) crearon el mismo archivo desde la otra cuenta. Recorrido de Codex con `/llevar` **hecho** el 2026-12-28: un archivo cambiado, recogido en cuarentena sin tocar la rama, el índice ni el worktree del PC. Faltan una tarea larga, una pausa por cuota y una cancelación |
| 9. Apagar, revisar discos, IP y cargos | Pendiente |

## Máquina elegida

`e2-standard-8`, disco de 100 GB, **Debian 13**, sin cuenta de servicio y con límite de ejecución de 8 horas que la detiene. El nodo exige 40 GiB libres; los núcleos buscan que la compilación quepa en su permiso de 2 h 45 min. No se ha medido ninguno de los dos. Creada el 2026-12-28 en `us-central1-f` con la imagen `debian-13-trixie-v20261215`, sin copias de seguridad. Su IP externa es efímera: hay que reservarla antes del alta en `/equipos`, porque cambiaría al detener la VM y el registro quedaría apuntando a otra dirección.

## Comprobar el aislamiento antes de instalar nada

En Debian 13 instala antes `dbus-user-session` y ejecuta `systemctl --user start dbus.socket`, o abre otra sesión (H6).

Repite la sonda de `SystemdBackend::systemd_persistent`, pero ejecuta `ls /sys/class/net` en lugar de `true` para ver si la red quedó realmente aislada.

```bash
sudo loginctl enable-linger "$USER"; sleep 2
. /etc/os-release; echo "$PRETTY_NAME"; systemctl --version | head -1
nproc; free -g | sed -n 2p; df -h / | tail -1
systemctl --user is-system-running
systemd-run --user --quiet --wait --collect --pipe \
  -p RuntimeMaxSec=2s -p PrivateNetwork=yes -p IPAddressDeny=any -p ProtectHome=tmpfs \
  -p ProtectSystem=strict -p NoNewPrivileges=yes -p PrivateTmp=yes -p PrivateDevices=yes \
  -p KillMode=control-group -p Restart=no -p RestrictAddressFamilies=AF_UNIX \
  -p ProtectProc=invisible -p ProcSubset=pid -p ReadWritePaths=/tmp \
  -p BindReadOnlyPaths=/usr/bin:/usr/bin \
  -p "InaccessiblePaths=-/run/user/$(id -u) /run/dbus/system_bus_socket /run/systemd/private" \
  /usr/bin/ls /sys/class/net; echo "codigo: $?"
```

Se espera `running`, una única interfaz `lo` y `codigo: 0`. Si aparece otra interfaz, systemd ignoró el aislamiento aunque el código sea 0.

## Hallazgos

| # | Hallazgo | Origen | Qué corregir |
|---|---|---|---|
| H1 | Ubuntu 22.04 (systemd 249) no sirve como nodo: su manual dice que `PrivateNetwork` y `ProtectHome` no están soportados en servicios de usuario, y el nodo los exige. Debian 12 solo los admite con `PrivateUsers=` explícito, que el nodo no pasa. Debian 13 y Ubuntu 24.04 lo activan solos. | Lectura: `systemd.exec(5)` de cada versión y `crates/aether-node/src/lib.rs:758` | Indicar las distribuciones admitidas en [node-setup.md](node-setup.md) cuando se observe en la VM. |
| H2 | La sonda ejecuta `/usr/bin/true` y solo mira el código de salida. Si systemd ignora una propiedad sin fallar, `systemd_persistent` podría salir afirmativo sin red privada. `full` lo vuelve a comprobar dentro; `release` y los pasos de npm y Cargo no, aunque siguen limitados a `AF_UNIX`. | Lectura: `lib.rs:743` e `isolation.rs:98` | Valorar que la sonda compruebe el espacio de red, como `__internal-loopback-probe`. |
| H3 | Los binarios deben ser compatibles con glibc 2.35 (la de Ubuntu 22.04), pero el nodo necesita un systemd más nuevo que el de esa versión. Lo compilado en la VM puede no cumplir ese límite. | Lectura: `delivery.rs:96`, `evidence.rs:586` y H1 | Para el piloto basta con que compile. Los binarios de entrega seguirían saliendo de GitHub Actions. |
| H4 | Ubuntu 24.04 restringe con AppArmor los espacios de usuario sin privilegios; probablemente habría que relajarlo con `kernel.apparmor_restrict_unprivileged_userns=0`. | Lectura: informes de Launchpad; sin observar | Preferir Debian 13 mientras no se compruebe. |
| H5 | En Windows la carpeta de datos es fija: sale de la ruta conocida de Roaming AppData y no hay variable para cambiarla. El Aether de esta rama compartiría datos con el instalado. Fuera de Compute, el diff con `main` no añade tablas ni cambia versiones de esquema. | Lectura: `platform_paths.rs:241` y diff con `156275cf` | Al abrirse, detiene el observador de la otra versión y arranca el suyo (`tui/observer.rs:230`). No usar los dos a la vez: cerrar el instalado y copiar la carpeta de datos antes de la primera apertura. |
| H6 | En la imagen `debian-13-trixie-v20261215`, `systemctl --user is-system-running` responde `running`, pero `systemd-run --user` termina con código 1: `Failed to connect to user scope bus via local transport: No such file or directory`. Con `dbus-user-session` instalado y `dbus.socket` iniciado, existe `/run/user/<uid>/bus` y el error desaparece. | **Observación** en la VM, 2026-12-28 | Añadir el paquete a los requisitos de [node-setup.md](node-setup.md): el nodo lanza todo con `systemd-run --user`. |
| H7 | La rama no compilaba en Windows con Rust 1.99.1: `aether-worktrees` daba 8 errores (`implementation of FnMut is not general enough`) en `integrate.rs` e `integrate/batch.rs`, porque dos cierres no declaraban el tipo del evento. | **Observación** en el PC, 2026-12-28 | Corregido con `event: verify::Event<'_>`; ese paquete ya pasa `cargo check`. Pruebas sin ejecutar. |
| H8 | La sonda de aislamiento del nodo fallaba siempre en Debian 13 con código 226: `Failed to set up mount namespacing: /run/user/1000: No such file or directory`. `ProtectHome=tmpfs` ya vacía `/run/user` y después `InaccessiblePaths` pedía ocultar una carpeta que no existe. Cada propiedad funciona sola; el conjunto solo pasa si se quita una de esas dos. La misma lista se usaba en cada paso de compilación. | **Observación** en la VM, 2026-12-28 | Corregido en `isolation::hidden_paths` con el prefijo `-`, que tolera la ausencia y oculta la carpeta si es visible. Comprobado en la VM con `systemd-run`: la sonda pasa, y un supervisor con un paso aislado dentro, como en una compilación, tiene red separada, sin internet, loopback, copia y HOME escribibles, caché de solo lectura, y HOME real y bus ocultos. Falta compilar el nodo y pasar sus pruebas en Linux. |
| H9 | `/llevar` solo admite Codex: el contrato rechaza cualquier otro perfil (`only the codex profile is supported`) y el nodo tiene fijos su orden, su aislamiento y su aviso de cuota. Claude y Antigravity se pueden abrir a mano en la VM, pero Aether no los lanza ni recoge su resultado. Para añadirlos hay que ampliar contrato, nodo y cliente. **Hecho en el código** (2026-12-28): los cuatro agentes pasan las pruebas del nodo en Linux y las del cliente en Windows; falta un encargo real de cada uno en la VM. Antigravity conserva su sesión sin escritorio: al no encontrar almacén de claves (`org.freedesktop.secrets`), avisa y la guarda en un archivo de su cuenta; `agy login --status` la reconoce en una orden posterior (**observación**, 2026-12-28). |
| H10 | `aether-node` no compilaba. Solo existe para Linux y nunca se había compilado allí: faltaba importar `File`, una función devolvía `&str` en lugar de `String` y la puerta SSH usaba su salida después de cederla. Corregido en `c1120983`; comprobado en la VM: el nodo compila. |
| H11 | Debian 13 da a las sesiones `umask 0002`: las carpetas nuevas quedan con escritura para el grupo y el nodo las rechaza (`source path is group/world writable`). El nodo hace bien y protege lo que crea; fallaban 15 pruebas que no fijaban permisos. Al preparar a mano el espejo y las cachés hay que usar `umask 022`; para `~/.config` y la política, `umask 077`. Los servicios de `systemd-run --user` también reciben `0002` (observado). El servicio del agente ya fijaba `0077`; los de compilación no fijaban nada. Ahora el supervisor usa `0077` y cada paso `0022`, el valor habitual de los ejecutores de GitHub. Ese último cambio no se ha compilado ni probado en Linux. |
| H12 | Una prueba de subida falló con `state lock busy`. Causa probable: otra prueba que lanza Git a la vez hereda el candado durante un instante. El nodo atiende una petición por proceso, así que no debería ocurrir en uso real. La prueba reintenta; 20 repeticiones en la VM sin fallos. |
| H13 | `/equipos`, `/compilar`, `/llevar` y `/ausencia` rechazaban la carpeta del proyecto cuando era también una raíz de trabajo: «esa carpeta no está dentro de tus raíces de trabajo». **Observación** en el PC, 2026-12-28. Corregido: se acepta la raíz si es un repositorio Git. |
| H14 | Aether lanza `ssh` con un entorno mínimo que no incluía `ProgramData`. Sin esa variable, el OpenSSH de Windows sale con código 255 y sin mensaje, incluso con `ssh -V`: ninguna sonda desde Windows habría conectado. **Observación** en el PC, 2026-12-28, con OpenSSH 9.5p2 contra un puerto local cerrado. Corregido. |
| H15 | Las líneas de confirmación largas no se pueden copiar y pegar enteras: al copiar una línea partida en pantalla se añaden saltos, que las órdenes rechazan, y un pegado de más de 200 caracteres que empieza por `/` se envía al modelo como mensaje. Hay que escribir `/equipos ` a mano y pegar el resto en una sola línea. **Lectura** de `tui/selection.rs` y `tui/keys.rs`. |
| H16 | La primera compilación remota de este repositorio probablemente falle al preparar la caché. El nodo rechaza cualquier entrada llamada `credentials` (`checkout.rs`), y `windows-sys`, que está en los lockfiles, contiene una carpeta `Credentials`. El nodo ejecuta `cargo fetch --locked --offline` sin `--target`, así que Cargo también pide las dependencias de Windows. **Observación** en el PC, 2026-12-28: entre las 15 363 entradas de su caché de Cargo, `Security/Credentials` de `windows-sys` es el único nombre rechazado. Corregido: ese nombre se admite solo como carpeta de un paquete ya desempaquetado, y su contenido se sigue comprobando. |
| H17 | Con Git 2.41 o posterior en el PC, `/llevar recoger` rechazaba todo resultado con cambios: `index-pack` crea también un archivo `.rev` y la cuarentena solo admite `.pack` e `.idx`. **Corregido** con `--no-rev-index`. Comprobado con Git 2.52 y con las pruebas de recogida; y con un resultado real de la VM. |
| H18 | El corte de `/gasto manual` se cuenta desde que se declara, pero el apagado automático cuenta desde que se enciende la VM. Una VM que llevaba más de cinco horas encendida ya no tenía las 4 h 15 min que exige `/llevar`. Antes de declarar el corte hay que mirar `uptime -s`; detener e iniciar la VM renueva el plazo y conserva permisos e identidad. **Observación**. |
| H19 | Enlazar una VM y lanzar el primer agente exige más de diez órdenes, varias con identificadores largos, y la nota de apagado se repite en cada encendido. El usuario lo encontró demasiado pesado. Además, las órdenes de seguimiento se muestran sin la carpeta, que hay que añadir a mano si no hay un proyecto seleccionado. **Observación**. Simplificado (2026-12-28): [un archivo y una línea](vm-installer.md) preparan y enlazan la VM, y su temporizador sustituye a la nota de apagado. Comprobado en una Debian 13 local; falta repetirlo en la VM de Google. |
