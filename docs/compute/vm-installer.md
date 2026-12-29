# Preparar una VM con un archivo y una línea

Una VM Linux queda lista para compilar y para usar agentes con un archivo que se ejecuta en ella y una línea que se pega en Aether. Sustituye a los pasos de [preparación manual](manual-setup.md), que siguen disponibles.

## Pasos

1. En Google Cloud, crea la VM con **Debian 13**. Para compilar Aether hacen falta 16 GB de memoria y 45 GB libres; con menos, la máquina solo ejecuta agentes.
2. En Aether escribe `/equipos instalador`. Guarda `aether-vm.sh` en Descargas y dice dónde quedó.
3. En la consola de Google pulsa **SSH** en la VM, sube el archivo con **SUBIR ARCHIVO** y ejecuta:

   ```text
   sudo bash aether-vm.sh
   ```

   Pregunta qué agentes quieres usar y abre el inicio de sesión de los que instala. OpenCode solo se añade si ya está instalado y tú confirmas que esa cuenta tiene la sesión deseada; entonces debes indicar su modelo exacto `proveedor/modelo`. Si lo omites, esa cuenta no podrá usar OpenCode. Las sesiones quedan en la VM; Aether no las ve ni las copia.
4. Copia la línea `aether-vm1:…:fin` que aparece al final y pégala sola en el chat de Aether, aunque ocupe varios renglones. Al enviarla autorizas la conexión y el acceso al proyecto.

El mismo comando se puede repetir cuando quieras: conserva cuentas, sesiones y trabajos, y solo añade lo que falta. Repítelo cuando Aether avise de que el programa de la máquina es de otra versión, o para añadir un agente.

Antes de cambiar el sistema, el instalador comprueba las cuentas reservadas `aether-agent` y `aether-build`. Si alguna ya existe y administra la máquina, se detiene sin modificarla.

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

La VM dice a qué hora se apaga y Aether lo usa en lugar de la [declaración manual](spending.md) de Google. Los trabajos terminan como tarde 5 minutos antes. Si queda poco tiempo no se envían: hacen falta 45 minutos para compilar, 30 para un agente y 20 para enviar código; detén la VM e iníciala para que el plazo vuelva a empezar.

Google cobra mientras la VM está encendida, y el disco y la IP reservada siempre. Aether no consulta la facturación.

## Más de una máquina u otro proyecto

`/equipos instalador nuevo` crea otro archivo, con claves propias, para otra VM. Para permitir otro proyecto en la misma VM, elige ese proyecto, escribe `/equipos instalador` y ejecuta el archivo nuevo en ella.

## Comprobado

El 2026-12-28, en una Debian 13 limpia con systemd 257: instalación completa desde cero, repetición, servicio de actualización y sonda de las tres cuentas. Los agentes se instalaron de verdad y sus sesiones se simularon.
