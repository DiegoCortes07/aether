# Preparar o actualizar una VM (automático con `gcloud` o con un archivo)

Una VM Linux en Google Cloud queda lista o actualizada para compilar y usar agentes con **una sola confirmación** desde el chat cuando `gcloud` CLI está autenticado en este PC, o manualmente con un archivo (`aether-vm.sh`) y una línea si no usas `gcloud`. Sustituye a los pasos de [preparación manual](manual-setup.md), que siguen disponibles.

## Modo automático con `gcloud` CLI (recomendado)

Si tienes `gcloud` instalado y con sesión activa (`gcloud auth login` y proyecto configurado), pide en el chat **«prepara la máquina de la nube»** o **«actualiza la VM»** (`cloud_machine` → `prepare`, con `mode: "auto"` por omisión cuando `gcloud` está listo):

1. Aether descubre tu VM en Google Cloud (respetando su proyecto y zona reales, sin depender de la zona por omisión de `gcloud`) y compara su estado con el registro local.
2. Muestra **una sola tarjeta de confirmación** (`Máquina virtual (gcloud)`):
   - **Si la VM ya estaba vinculada (actualización quirúrgica):** la enciende si está detenida, sube solo el código de `aether-node`, lo compila como `nobody`, reemplaza `/usr/local/bin/aether-node` atómicamente y, si hace falta para Windows x64, instala MinGW + `rust-std-x86_64-pc-windows-gnu` (de la misma versión de `rustc` instalada) y activa `releaseWindows` en `aether-build`. **No toca claves SSH, `authorized_keys`, `.aether-state-id`, sesiones de agentes ni sus políticas.**
   - **Si la VM aún no está vinculada o las claves fueron rechazadas:** sube `aether-vm.sh`, lo ejecuta con `--windows` (en Windows) y registra automáticamente la línea `aether-vm1:…:fin` sin copiar ni pegar nada.
3. Al terminar, verifica `hello` y `probe` en todas las cuentas registradas e informa las capacidades activas (`deliver_dual`, `release_windows`, `agent_repair`, MinGW y agentes listos).

Además, al lanzar una entrega verificada (`deliver`) sobre una VM de Google detenida o desactualizada, Aether incluye el encendido y la actualización quirúrgica en la **misma tarjeta única** de confirmación.

## Modo manual con archivo y una línea (`mode: "script"` o `/equipos instalador`)

Si no tienes `gcloud` CLI o prefieres hacerlo a mano:

1. En Google Cloud, crea la VM con **Debian 13**. Para compilar Aether hacen falta 16 GB de memoria y 45 GB libres; con menos, la máquina solo ejecuta agentes.
2. En Aether escribe `/equipos instalador` (o pide `prepare` con `mode: "script"`). Guarda `aether-vm.sh` en Descargas y dice dónde quedó.
3. En la consola de Google pulsa **SSH** en la VM, sube el archivo con **SUBIR ARCHIVO** y ejecuta:

   ```text
   sudo bash aether-vm.sh
   ```

   Para activar la compilación de Windows x64 sin preguntas interactivas, añade `--windows`:

   ```text
   sudo bash aether-vm.sh --windows
   ```

   Pregunta qué agentes quieres usar y abre el inicio de sesión de los que instala. OpenCode solo se añade si ya está instalado y tú confirmas que esa cuenta tiene la sesión deseada; entonces debes indicar su modelo exacto `proveedor/modelo`. Si lo omites, esa cuenta no podrá usar OpenCode. Las sesiones quedan en la VM; Aether no las ve ni las copia.
4. Copia la línea `aether-vm1:…:fin` que aparece al final y pégala sola en el chat de Aether, aunque ocupe varios renglones. Al enviarla autorizas la conexión y el acceso al proyecto.

El mismo comando se puede repetir cuando quieras: conserva cuentas, sesiones, ranuras de claves y trabajos, y solo añade lo que falta. Repítelo cuando Aether avise de que el programa de la máquina es de otra versión, o para añadir un agente.

Antes de cambiar el sistema, el instalador comprueba las cuentas reservadas `aether-agent` y `aether-build` (incluyendo la salida de `sudo -n -l -U` en Debian 13). Si alguna ya existe y administra la máquina, se detiene sin modificarla.

## Qué deja en la VM

- `/usr/local/bin/aether-node`, compilado allí con el código que viaja en el archivo. No se descarga de ningún sitio porque no está publicado.
- Node 24 y Rust estables en `/usr`, descargados de sus sitios oficiales y comprobados con su SHA-256.
- Una cuenta para compilar, `aether-build`, sin sesiones ni red durante el trabajo.
- Una cuenta para agentes. Si alguien ya usa uno en la VM con una cuenta sin permisos de administrador, se usa esa (hasta tres). Ninguna cuenta que administre la máquina se usa para agentes.
- OpenCode no se instala ni inicia sesión por el instalador: configura y autentica OpenCode tú en la cuenta de agente, y vuelve a ejecutar el instalador para elegir un modelo explícito. No se supone un proveedor ni un modelo.
- Una clave por cuenta, limitada a hablar con `aether-node` en su función: sin intérprete libre, transferencia libre de archivos ni túneles. Solo la de agentes permite abrir la terminal contenida de un encargo. Quien tenga esa clave puede tomar el control del agente; sus conversaciones se guardan en la VM. La mitad privada no sale del PC, en `compute/compute-ssh-keys/` de la carpeta de datos de Aether.
- Una copia de Git del proyecto y las dependencias para compilar sin red. Se ponen al día cada vez que la VM arranca. Si el proyecto no se puede descargar sin contraseña, la copia empieza vacía y Aether envía el código desde el PC.
- En una VM de Google, un temporizador que la apaga 8 horas después de cada encendido, aunque el PC esté apagado.

## Si Windows rechaza la clave

Aether usa el cliente y el generador de claves de **OpenSSH de Windows**, no los de Git Bash. Los juegos nuevos se crean en una carpeta protegida para el usuario actual, antes de generar la primera clave.

Antes de reutilizar un juego existente, Aether comprueba con OpenSSH que cada clave se pueda usar sin preguntar y corresponda a su parte pública. Si falla una, no genera el instalador ni modifica el juego.

Si OpenSSH indica `UNPROTECTED PRIVATE KEY FILE` o `bad permissions`, no desactives la comprobación. Una clave que pudo quedar accesible para otras cuentas debe sustituirse. Usa `/equipos instalador nuevo` para crear otro juego y pide al administrador que retire las autorizaciones del juego anterior en la VM. Instalar un juego distinto no revoca las claves anteriores. No compartas claves privadas ni las pegues en el chat.

## Qué autoriza la línea

Pegarla registra la máquina, la consulta y permite **ese proyecto** en esas cuentas. No envía código ni inicia trabajos. Lleva la dirección, la clave pública del servidor y los nombres de las cuentas; no lleva secretos, y Aether solo la acepta si las claves las creó este PC.

- Si la VM cambió de dirección, la línea nueva actualiza la ficha y conserva permisos y trabajos abiertos: la clave del servidor y la de la cuenta demuestran que es la misma.
- Si la VM se creó de nuevo, la clave del servidor es otra: los permisos se retiran y se conceden otra vez a la nueva. Con un trabajo sin cerrar no se cambia nada y se indica cómo cerrarlo.

## Apagado automático

La VM dice a qué hora se apaga y Aether lo usa en lugar de la [declaración manual](spending.md) de Google. Los trabajos terminan como tarde 5 minutos antes. Si una propuesta de agente o compilación no cabe antes del apagado, Aether puede ofrecer una sola confirmación concreta para detener e iniciar la VM compartida. La tarjeta muestra proyecto, zona, instancia, cuenta `gcloud`, todos los alias vinculados, el trabajo y el riesgo de interrumpir algo activo o cambiar la IP. No se actúa si la identidad es ambigua o hay un trabajo/envío pendiente. La confirmación autoriza solo el ciclo de energía. Tras comprobar arranque, SSH, pins y plazo nuevo, el trabajo que esperaba continúa si [tu petición del chat sigue en pie](../aether-chat-processes.md#hasta-cuándo-vale-una-petición); si no, Aether te pregunta antes de lanzarlo. El envío Git no ofrece este reinicio automático.

Google cobra mientras la VM está encendida, y el disco y la IP reservada siempre. Aether no consulta la facturación.

## Más de una máquina u otro proyecto

`/equipos instalador nuevo` crea otro archivo, con claves propias, para otra VM. Para permitir otro proyecto en la misma VM, elige ese proyecto, escribe `/equipos instalador` y ejecuta el archivo nuevo en ella.

## Comprobado

El 2026-12-28, en una Debian 13 limpia con systemd 257: instalación completa desde cero, repetición, servicio de actualización y sonda de las tres cuentas. Los agentes se instalaron de verdad y sus sesiones se simularon.
