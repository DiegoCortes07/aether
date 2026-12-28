//! Offline-only preview of a role-specific node policy.
//! This module does not write config, inspect credentials, or use SSH.

#[cfg(test)]
mod tests;

use super::*;
use rusqlite::params;
use serde_json::{json, Value};

pub(super) fn command(store: &Store, project: Option<&str>, words: &[String]) -> Result<String, String> {
    if words.len() != 3 { return Err("Uso: /equipos preparar <alias> <build|agent>".into()); }
    let role = match words[2].as_str() {
        "build" => machines::Role::Build,
        "agent" => machines::Role::Agent,
        _ => return Err("Rol inválido; usa build o agent.".into()),
    };
    preview(store, project, &words[1], role)
}

pub(super) fn preview(
    store: &Store,
    project: Option<&str>,
    alias: &str,
    role: machines::Role,
) -> Result<String, String> {
    let project = project.filter(|value| project_ok(value))
        .ok_or("Selecciona un proyecto con /equipos preparar; el identificador no se infiere.")?;
    if !machines::alias_ok(alias) { return Err("Alias de equipo inválido.".into()); }
    let machine = machines::get(&store.conn, alias)?.ok_or("Equipo no registrado; prepara solo un alias existente.")?;
    let registered_role = machines::role(&store.conn, alias)?;
    let grant = machines::get_grant(&store.conn, alias, project)?;
    let other_role_history = account_has_other_role(&store.conn, &machine.user, &machine.fingerprint, role)?;
    let opposite_grant = match role {
        machines::Role::Build => grant.agent,
        machines::Role::Agent => grant.build,
    };
    if !role_compatible(role, registered_role, other_role_history, opposite_grant) {
        return Err("Conflicto de rol: el mismo usuario y pin SSH no puede preparar Build y Agent, incluso con otro alias. Usa cuentas Linux dedicadas y revisa /equipos.".into());
    }
    match (machine.state.as_str(), registered_role) {
        ("pairing", None) => {}
        ("active", Some(found)) if found == role => {}
        ("active", Some(_)) => return Err("El rol verificado no coincide; no se prepara una política incompatible.".into()),
        _ => return Err("El equipo no está en estado pairing o active; revisa su estado antes de preparar.".into()),
    }

    let policy = template(alias, project, role);
    let json = serde_json::to_string_pretty(&policy).map_err(|_| "No se pudo serializar la vista de política.")?;
    let role_name = match role { machines::Role::Build => "build", machines::Role::Agent => "agent" };
    let registry = super::super::controller::for_machine(&store.dir, &machine)?;
    let (policy_dir, checklist) = match role {
        machines::Role::Build => (
            "~/.config/aether-node/policy.json",
            "Para compilar, activa solo las recetas que autorices: al menos una entre full y release. Ambas están desactivadas en el ejemplo. Comprueba el aislamiento, las cachés, las herramientas y al menos 40 GiB libres según docs/compute/node-setup.md.",
        ),
        machines::Role::Agent => (
            "~/.config/aether-node-agent/policy.json",
            "Solo en una máquina de confianza. Revisa el permiso de red para el modelo y deja el gasto desactivado. Indica un alias (no un ID de sesión), la ruta y versión exactas de Codex y el modelo. No copies credenciales.",
        ),
    };
    Ok(format!(
        "Vista previa offline · /equipos preparar {alias} {role_name}\n\
         Destino registrado: {}@{}:{} · confianza {:?} · pin {}\n\
         Estado local: {} · rol registrado: {} · proyecto seleccionado: {project}\n\
         No se ha conectado al equipo ni a la nube. La política y los permisos no han cambiado.\n\
         Revisa los campos y sustituye cada valor de ejemplo antes de guardar manualmente `{policy_dir}`; no pegues secretos ni rutas de identidad en esta orden. `sourceBare` debe ser una ruta absoluta al repositorio bare preparado en el equipo para este proyecto.\n\
         JSON de referencia (no está listo para instalar):\n{json}\n\
         SSH restringido: en `authorized_keys`, usa la clave pública propia de esta cuenta con `restrict,command=\"/usr/local/bin/aether-node gate --client {registry} --role {role_name}\"`; la aplicación no instala ni cambia esa línea. El identificador de registro no es una clave ni concede permisos.\n\
         El rol se vincula al usuario y al pin SSH, no al alias ni al proyecto. Compilaciones y agentes requieren cuentas Linux distintas. La importación de código sigue desactivada (allowImport: false).\n\
         {checklist}\n\
         Esta vista no confirma capacidad ni systemd. Usa /equipos probar {alias} para revisar la conexión antes de autorizarla. El permiso del proyecto se concede por separado.",
        machine.user, machine.host, machine.port, machine.trust, machine.fingerprint,
        machine.state, registered_role.map(|value| match value { machines::Role::Build => "build", machines::Role::Agent => "agent" }).unwrap_or("sin confirmar")
    ))
}

fn role_compatible(
    desired: machines::Role,
    registered: Option<machines::Role>,
    account_history_conflict: bool,
    opposite_project_grant: bool,
) -> bool {
    registered.map_or(true, |found| found == desired) && !account_history_conflict && !opposite_project_grant
}

fn account_has_other_role(
    db: &rusqlite::Connection,
    username: &str,
    fingerprint: &str,
    desired: machines::Role,
) -> Result<bool, String> {
    let opposite = match desired { machines::Role::Build => "agent", machines::Role::Agent => "build" };
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_machine_role_history WHERE username=?1 AND fingerprint=?2 AND role=?3)
         OR EXISTS(SELECT 1 FROM compute_machine_roles r JOIN compute_machines m USING(machine_id)
                   WHERE m.username=?1 AND m.fingerprint=?2 AND r.role=?3)",
        params![username, fingerprint, opposite],
        |row| row.get(0),
    ).map_err(|_| "No se pudo confirmar el rol registrado para esta cuenta.".into())
}

fn template(alias: &str, project: &str, role: machines::Role) -> Value {
    let project_policy = match role {
        machines::Role::Build => json!({
            "sourceBare": "<absolute-preprovisioned-bare-repository>",
            "allowImport": false,
            "full": false,
            "release": false
        }),
        machines::Role::Agent => json!({
            "sourceBare": "<absolute-preprovisioned-bare-repository>",
            "allowImport": false
        }),
    };
    let mut projects = serde_json::Map::new();
    projects.insert(project.to_owned(), project_policy);
    match role {
        machines::Role::Build => json!({
            "version": 1,
            "machine": alias,
            "projects": projects
        }),
        machines::Role::Agent => json!({
            "version": 1,
            "machine": alias,
            "sessionAlias": "<operator-label-not-session-id>",
            "codexVersion": "",
            "codexPath": "<absolute-codex-executable>",
            "codexHome": null,
            "model": "",
            "network": true,
            "spending": false,
            "projects": projects
        }),
    }
}
