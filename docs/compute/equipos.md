# /equipos

**Escribe `/equipos` para consultar el registro local** de las máquinas Linux que ya tienes. Para ver una cuenta concreta, usa `/equipos ver <alias>`. Verás los últimos datos conocidos, no una comprobación en vivo. [Usa `/nube` para consultar las VM o **F8** para verlas junto al radar](ask.md#elegir-cómo-consultar).

Listar, registrar manualmente, consultar, pausar, reanudar, cambiar la clave pública fijada o retirar un registro no contacta con la máquina. El registro no crea recursos ni consulta cuentas o facturación del proveedor. Retirar una VM de Google del registro no la elimina de tu cuenta.

## Guided setup

`/equipos instalador` writes one file to run on the VM, and the line that file prints, pasted in the chat, registers,
probes and grants its accounts at once. See [vm-installer.md](vm-installer.md). The rest of this page is the manual path.

- `/equipos instalador [nuevo]`: write the file for the selected project. It contacts nothing. `nuevo` prepares another
  machine, with its own keys.
- `/equipos conectar <línea>`: conecta con la máquina y permite solo ese proyecto. También puedes enviar la línea sola o con el encabezado «Listo…» del instalador. Se admiten los saltos de línea de la terminal. Citarla o incluirla en una pregunta no autoriza la conexión.

## Manual setup

1. On the Linux VM, install the supported `aether-node` binary at
   `/usr/local/bin/aether-node` and prepare a restricted SSH account (not
   `root`) with a dedicated key. Do not enable agent forwarding. Keep the
   private key local; only enter its absolute path as a reference. The command
   never reads or copies that key.
2. Obtain the VM's `ssh-ed25519` **public host key** from a trusted local
   console or another independently trusted channel. Supply the public key,
   not a private host key. Verify the displayed SHA-256 fingerprint yourself.
3. Register it, for example:

   ```text
   /equipos agregar lab diego 203.0.113.8 22 own ssh-ed25519 AAAAC3... "C:\Users\diego\.ssh\compute_lab"
   ```

   The alias is a policy name, the endpoint is explicit, and the key path may
   contain spaces. Registration does not connect or grant project access.
   For a manually created Google VM, use `google` rather than `own`; after
   pairing, [bind its reviewed operator cutoff](manual-setup.md#google-fijar-un-límite-antes-de-enviar-trabajo)
   before proposing a build, an agent task or a Git transfer.
4. Run `/equipos probar lab` to inspect the exact account, endpoint, key
   fingerprint, and identity-file reference. Only the matching typed
   confirmation sends the v1 `hello` and `probe` requests. Both replies must
   report the same validated persistent-state and boot pseudonyms and clocks
   within two minutes of the locally sent time. A changed persistent-state
   pseudonym is denied rather than adopted; a changed boot pseudonym is shown
   after a successful fresh probe. Probe can activate a compatible pinned
   machine, but never grants an ACL.
   Before that connection, `/equipos preparar lab build` or
   `/equipos preparar lab agent` shows a local, role-specific policy preview
   for the selected project. It does not write configuration, connect, probe,
   grant permission, or prepare a cloud resource. See
   [offline manual setup](manual-setup.md).
5. Read `/equipos ver lab`. To grant a project, first obtain its 64-character
   lowercase hexadecimal project key through the product's project identity
   surface. Use `/equipos permiso lab build conceder` or `agent conceder` and
   send the confirmation line it prints, with the same `@"folder"` prefix if no
   project is selected. The line is long: type `/equipos ` and paste the rest as
   a single line, because a paste over 200 characters that starts with `/` is
   sent to the model as a message.
   The node must have reported that project and matching role. ACL defaults to
   deny, and build/agent roles are exclusive per pinned account.

## Operations

- `/equipos` or `/equipos listar`: list local machines and state, with the last
  known specs and use of each one and how old they are. It asks nobody; `/nube`
  [asks now](ask.md#cómo-está-la-máquina).
- `/equipos <alias>` or `/equipos ver <alias>`: show the same for one account,
  plus trust, pin, probe facts, remote project declarations, role and local
  grants.
- `/equipos preparar <alias> <build|agent>`: render an offline policy preview
  for the selected project. Placeholders are intentionally not ready to use;
  the operator must manually provision and review the separate account.
- `/equipos pausar <alias>` and `/equipos reanudar <alias>`: show a revision- and
  pin-bound confirmation before changing local eligibility.
- `/equipos permiso <alias> <build|agent> <conceder|revocar>`: show the explicit
  project-scoped confirmation. Revocation is retained as a deny record.
- `/equipos pin <alias> ssh-ed25519 <base64> confirmar ...`: explicitly replace
  a changed public host key. This invalidates all grants; verify the new
  fingerprint out of band and probe again before granting access.
- `/equipos baja <alias>`: show a local inventory and the exact pinned command
  `/equipos baja <alias> confirmar <revisión> <huella>`. It includes the last
  verified role, declared projects and local grants, unresolved jobs, confirmed
  agent results, and whether a local key reference exists (never the path).
  Confirmation rejects offered, active or uncertain work for the target and
  rechecks the revision and fingerprint. It retires the local registry only;
  VM/account/billing state, credentials, work directories, mirrors and retained
  files on the host remain uninspected and unchanged. Check those manually.
  If Aether stops after the durable `removing` transition, repeat the exact
  command shown by a fresh preview to finish the local retirement safely.
- [`/equipos perdida <alias> <id completo>`](lost-contact.md): report a lost
  connection for one expired Linux build or agent attempt. The first
  confirmation preserves the hold. Local retirement requires either an actual
  terminal observation or a separate operator attestation of external shutdown.

A host-key rejection blocks the machine. Do not accept a changed key just to
clear the block: independently validate the new public key, then use the
explicit pin-replacement operation. A failed or ambiguous remote response is
reported as unknown and is never automatically retried.

## Identificador y revisión

`/equipos proyecto` devuelve el identificador local de 64 caracteres que el administrador debe permitir en el nodo. Selecciona la sesión del proyecto o antepón `@"ruta absoluta"` después de `/equipos`. No se envía la ruta. La orden de confirmación de un permiso incluye las revisiones del equipo y del permiso. Si la ficha cambió o se revocó el acceso, pide otra vista previa. Una consulta al nodo no equivale a conceder permiso.

## Cuenta dedicada para agentes

La cuenta Linux de compilación no debe tener sesiones, credenciales de modelos ni red. Para un agente hace falta **otra cuenta del sistema** en un equipo de confianza. La sonda de esta última debe declarar `role: agent`, red del modelo habilitada, gasto de máquinas deshabilitado, Git, el nodo y al menos un agente: [Codex, Claude Code, Antigravity, OpenCode o Gentle Shell](agent.md#the-five-agents). De cada uno se guardan el nombre público asignado por el operador a la sesión, la versión y el modelo, nunca las credenciales. El alias es una etiqueta, no demuestra que haya saldo o una sesión válida.

Comprueba esos tres datos en `/equipos ver <alias>` antes de conceder `agent` al proyecto. Si otra sonda describe otra sesión u otro modelo para un agente ya conocido, se retira ese permiso; debes volver a revisar la cuenta y concederlo. Añadir un agente o actualizar su versión no lo retira: cada encargo muestra ambos antes de confirmar. Una sonda no concede permisos ni inicia una conversación. El equipo compara los mismos tres datos al recibir el encargo.

## Enviar código sin publicar ramas

Este paso es **opcional** y distinto de pedir una compilación o tarea. Si el commit ya está disponible en el equipo, no hace falta. Ninguna de estas órdenes publica en GitHub ni crea una rama temporal.

1. Selecciona el proyecto (o usa `/equipos @"C:\trabajo\app" enviar …`). Comprueba por separado el permiso del proyecto para el alias y su rol. El operador del nodo debe permitir la [importación en cuarentena](incoming.md) en la política de esa misma cuenta.
2. `/equipos enviar taller [SHA completo] [desde <SHA-base>]` prepara un [paquete local](pack.md). Si no indicas commit, hace falta un HEAD limpio. Si indicas un SHA, los cambios sin commit no viajan. Usa una base antecesora que el espejo ya tenga para no reenviar todo el historial. Máximo: 1024 commits salientes y 100 MiB.
3. Revisa el destino, su huella, la cuenta y la identidad SSH, el rol, el número de commits, la base, los bytes y el SHA-256. **El historial puede incluir secretos borrados hace tiempo.** La inspección automática no es una garantía. Si dudas, no lo envíes. La propuesta vence en 15 minutos.
4. Solo si lo decides, escribe `/equipos enviar confirmar <id> <huella> <usuario> historial`. El cliente vuelve a crear y comparar el paquete antes del primer contacto. Envía una consulta sin código para comprobar el permiso del nodo antes de transmitir los bloques.
5. `/equipos enviar lista` y `/equipos enviar ver <id>` consultan el historial local. Ante un corte, `/equipos enviar reanudar <id> <huella> <usuario> historial` pregunta primero por los bytes recibidos. La autorización de transferencia vence a los 45 minutos de preparar la propuesta.
6. `/equipos enviar cancelar <id> <huella>` descarta la propuesta o cierra el seguimiento local. No interrumpe otra ventana que esté transmitiendo ni borra copias remotas; el nodo podrá retirar una preparación incompleta vencida.

Tras un acuse final puedes proponer `/compilar` o `/llevar` para el mismo SHA y destino. Cada operación pide su propia confirmación.

Para incluir cambios aún sin commit, empieza por [una instantánea privada](snapshot.md): `/equipos instantanea` desde la raíz del proyecto. Crear ese commit solo guarda objetos en tu Git local. La transferencia sigue necesitando otra propuesta, un permiso por equipo y proyecto y la confirmación del historial exacto. No se publica ninguna rama.
