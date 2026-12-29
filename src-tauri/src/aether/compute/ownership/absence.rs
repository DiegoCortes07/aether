//! Passive local-scope summary for `/ausencia`. It intentionally avoids asking
//! the terminal host for a fresh listing: that trait can reconnect or link runs.

#[cfg(test)]
mod tests;

use super::SessionInfo;
use crate::aether::Aether;
use std::path::{Component, Path};

pub(super) fn report(app: &Aether, path: Option<&Path>) -> String {
    // compute_folder has already checked the selected root. Never stat paths
    // from a mission/terminal (including stale, disconnected, or UNC paths).
    let scope = if path.is_some() { "la carpeta seleccionada" } else { "esta ventana" };
    let missions = app.missions.try_lock().ok().map(|missions| {
        missions.iter().filter(|m| !m.discarded && m.merged.is_none() && m.settled.is_none()
            && path.is_none_or(|root| root == m.request.plan.path.as_path())).count()
    });
    let pending = app.pending.try_lock().map(|pending| pending.is_some()).unwrap_or(true);
    let snapshot = app.snapshot.get();
    let known = cached(&snapshot.terminals, path, snapshot.fresh_host_age().map(|age| age.as_secs()));
    render(scope, missions, pending, known)
}

// Bounded, potentially truncated snapshot. An agent link can be historical and
// must not be counted as a running agent. Scope is lexical, not proof of ownership.
fn cached(sessions: &[SessionInfo], path: Option<&Path>, age: Option<u64>) -> Option<(usize, usize, u64)> {
    let seconds = age?;
    let mut terminals = 0;
    let mut hints = 0;
    for s in sessions.iter().filter(|s| s.alive) {
        let cwd = Path::new(&s.cwd);
        if path.is_some_and(|root| !cwd.starts_with(root) || cwd.components().any(|c| c == Component::ParentDir)) {
            continue;
        }
        terminals += 1;
        if !s.agents.is_empty() || s.linked_session_id.as_ref().is_some_and(|id| !id.is_empty()) {
            hints += 1;
        }
    }
    Some((terminals, hints, seconds))
}

fn render(scope: &str, missions: Option<usize>, pending: bool, cached: Option<(usize, usize, u64)>) -> String {
    let known = match missions {
        Some(1) => format!("1 misión local abierta en {scope}; el registro no confirma que el proceso siga vivo."),
        Some(n) => format!("{n} misiones locales abiertas en {scope}; el registro no confirma que el proceso siga vivo."),
        None => format!("Misiones en {scope}: no puedo confirmar el recuento."),
    };
    let terminals = match cached {
        Some((n, hints, age)) => format!("Muestra parcial de hace {age} s: terminales activas observadas: {n}; con indicios de agente: {hints}."),
        None => "Terminales: sin datos recientes.".into(),
    };
    let pending = if pending {
        " Puede haber una acción local pendiente en esta ventana."
    } else { "" };
    format!(
        "Al apagar este PC se detendrán los procesos y agentes locales. Un trabajo remoto ya aceptado podría continuar, sujeto a su permiso y al último estado conocido.\n\
         {known}{pending}\n\
         {terminals} Recuentos incompletos; no se consultó el host.\n\
         /llevar <equipo> <agente> -- <resumen> propone una sesión nueva; no transfiere el proceso activo."
    )
}
