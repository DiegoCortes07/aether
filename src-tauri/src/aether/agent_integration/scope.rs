//! Resolve a plain chat request to the one project it actually names.
use super::Aether;
use std::{collections::BTreeMap, path::Path};
use super::super::{deferred_integrate::folder_key, worktree_tools::projects::discover_projects};

pub(super) fn current_project_order(text: &str) -> bool {
    let Some((verb, rest)) = text.split_once(' ') else { return false };
    matches!(verb, "mergea" | "integra" | "fusiona")
        && (matches!(rest, "todos los cambios dejalos en el main" | "todos los cambios dejalos en main"
            | "todos los cambios en main" | "todo en main")
            || named_scope(text).is_some_and(|name| !name.is_empty() && !name.split_whitespace()
                .any(|word| matches!(word, "excepto" | "salvo" | "cuando" | "despues" | "todos"))))
}

fn named_scope(request: &str) -> Option<&str> {
    let (_, rest) = request.split_once(' ')?;
    let named = rest.strip_prefix("todos los cambios de ")?;
    named.strip_suffix(" dejalos en el main").or_else(|| named.strip_suffix(" dejalos en main"))
}

/// A destination belongs to this conversation, not the last turn in another chat.
/// Never substitute a different project if the selected one lost its authorization.
pub(super) fn current_project(aether: &Aether, request: &str) -> Result<String, String> {
    let named = named_scope(request);
    if named.is_none() {
        if let Some(context) = aether.thread.destination(aether.conversation_key().as_ref()) {
            return aether.agent_repository(&context.worktree.to_string_lossy())
                .map(|repo| repo.to_string_lossy().into_owned()).map_err(|why| super::visible(&why));
        }
    }
    let mut candidates = BTreeMap::new();
    for folder in discover_projects(aether) {
        if let Ok(repo) = aether.agent_repository(&folder) {
            candidates.entry(folder_key(&repo)).or_insert_with(|| repo.to_string_lossy().into_owned());
        }
    }
    // An explicit name must match the whole directory, including any spaces.
    let mut matches = candidates.values().filter(|path| named.is_none_or(|name|
        Path::new(path).file_name().and_then(|n| n.to_str()).is_some_and(|n| super::fold(n) == name)));
    if let (Some(only), None) = (matches.next(), matches.next()) { return Ok(only.clone()); }
    Err(ask_for_project(&candidates.values().collect::<Vec<_>>()))
}

fn ask_for_project(paths: &[&String]) -> String {
    if paths.is_empty() {
        return "No pude identificar un proyecto Git permitido para integrar. Nombra la carpeta del proyecto o pide explícitamente integrar todos los proyectos.".into();
    }
    let names = paths.iter().take(12).map(|path| super::visible(Path::new(path.as_str()).file_name().and_then(|name| name.to_str()).unwrap_or(path)))
        .collect::<Vec<_>>().join(", ");
    format!("¿En qué proyecto quieres integrar? Proyectos permitidos: {names}. Escribe «mergea todos los cambios de NOMBRE, déjalos en main» o pide explícitamente integrar todos los proyectos.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_plain_current_project_orders() {
        assert!(current_project_order("mergea todos los cambios dejalos en el main"));
        assert!(!super::super::all_agents_order("mergea todos los cambios dejalos en el main"));
        assert_eq!(named_scope("mergea todos los cambios de alpha beta dejalos en main"), Some("alpha beta"));
        assert!(!current_project_order("mergea todos los cambios de alpha cuando termine dejalos en main"));
        assert!(!super::super::all_agents_order("integra en todos los proyectos sus ramas para dejar todo en main excepto beta"));
        assert!(current_project_order("mergea todos los cambios de alpha dejalos en el main"));
        assert!(!current_project_order("mergea todos los cambios de alpha excepto beta dejalos en el main"));
        assert!(!current_project_order("integra todo lo que hicieron todos los agentes en su respectivo proyecto en main"));
        assert!(!current_project_order("mergea todos los cambios excepto los de beta dejalos en main"));
    }
}
