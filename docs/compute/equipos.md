# /equipos

`/equipos` is a local, opt-in registry for Linux machines that the user already
owns or has manually created. It does not create cloud resources, inspect
accounts, or contact a machine while listing, adding, viewing, pausing,
resuming, changing a pin, or removing a registry entry. External billing is not
queried; a Google VM remains in the user's Google account.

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
4. Run `/equipos probar lab` to inspect the exact account, endpoint, key
   fingerprint, and identity-file reference. Only the matching typed
   confirmation sends the v1 `hello` and `probe` requests. Probe can activate a
   compatible pinned machine, but never grants an ACL.
5. Read `/equipos ver lab`. To grant a project, first obtain its 64-character
   lowercase hexadecimal project key through the product's project identity
   surface. Use `/equipos permiso lab build conceder` or `agent conceder` and
   type the exact project key, account, endpoint, and pin shown in confirmation.
   The node must have reported that project and matching role. ACL defaults to
   deny, and build/agent roles are exclusive per pinned account.

## Operations

- `/equipos` or `/equipos listar`: list local machines and state.
- `/equipos <alias>` or `/equipos ver <alias>`: show trust, pin, probe facts,
  remote project declarations, role and local grants.
- `/equipos pausar <alias>` and `/equipos reanudar <alias>`: show a revision- and
  pin-bound confirmation before changing local eligibility.
- `/equipos permiso <alias> <build|agent> <conceder|revocar>`: show the explicit
  project-scoped confirmation. Revocation is retained as a deny record.
- `/equipos pin <alias> ssh-ed25519 <base64> confirmar ...`: explicitly replace
  a changed public host key. This invalidates all grants; verify the new
  fingerprint out of band and probe again before granting access.
- `/equipos baja <alias>`: show a confirmation for removing only the local
  registry entry. Removal is refused while an active or uncertain job targets
  that machine. It does not delete the VM, user, or key.

A host-key rejection blocks the machine. Do not accept a changed key just to
clear the block: independently validate the new public key, then use the
explicit pin-replacement operation. A failed or ambiguous remote response is
reported as unknown and is never automatically retried.

## Identificador y revisión

`/equipos proyecto` devuelve el identificador local de 64 caracteres que el administrador debe permitir en el nodo. Selecciona la sesión del proyecto o antepón `@"ruta absoluta"` después de `/equipos`. No se envía la ruta. La orden de confirmación de un permiso incluye las revisiones del equipo y del permiso. Si la ficha cambió o se revocó el acceso, pide otra vista previa. Una consulta al nodo no equivale a conceder permiso.

## Cuenta dedicada para Codex

La cuenta Linux de compilación no debe tener sesiones, credenciales de modelos ni red. Para un agente hace falta **otra cuenta del sistema** en un equipo de confianza. La sonda de esta última debe declarar `role: agent`, red del modelo habilitada, gasto de máquinas deshabilitado, Git, Codex y el nodo. Se guardan el nombre público asignado por el operador a la sesión, la versión de Codex y el modelo, nunca las credenciales. El alias es una etiqueta, no demuestra que haya saldo o una sesión válida.

Comprueba esos tres datos en `/equipos ver <alias>` antes de conceder `agent` al proyecto. Si cambian durante otra sonda, se retira ese permiso; debes volver a revisar la cuenta y concederlo. Una sonda no concede permisos ni inicia una conversación. El equipo compara los mismos tres datos al recibir el encargo.
