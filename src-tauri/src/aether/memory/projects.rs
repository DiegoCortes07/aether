//! Exact directory evidence is distinct from basename candidates; neither triggers a memory read.
use super::*;

const BAD_DISCOVERY: &str = "memory_projects solo admite folder opcional: ruta explícita sin caracteres invisibles (máximo 1024 caracteres)";
const SELECT: &str = "Selecciona una clave exacta conocida; los candidatos no prueban la correspondencia.";
const EXACT: &str = "Correspondencia por directorio explícito; usa la clave exacta para consultar recuerdos.";

fn folder_path(path: &str) -> Option<String> {
    if path.is_empty() || path.trim() != path || path.chars().count() > 1024
        || engram::sanitize(path, 1024, false) != path { return None; }
    // Lexical separator equivalence only: no filesystem reads, canonicalization or case guessing.
    Some(path.replace('\\', "/").trim_end_matches('/').to_owned())
}

impl Aether {
    pub(in crate::aether) fn memory_projects_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        let result = (|| {
            let args = call.args.as_object().ok_or(BAD_DISCOVERY)?;
            if args.keys().any(|k| k != "folder") { return Err(BAD_DISCOVERY); }
            let folder = args.get("folder").map(|v| v.as_str().and_then(folder_path).ok_or(BAD_DISCOVERY)).transpose()?;
            let client = self.memory_client.lock().unwrap().clone();
            Ok(match client {
                None => unavailable(NO_CLIENT),
                Some(client) => match client.projects() {
                    Ok(projects) => discovery(projects, folder.as_deref(), budget),
                    Err(f) => unavailable(f.message()),
                },
            })
        })();
        let value = result.unwrap_or_else(refused);
        let ok = matches!(value["state"].as_str(), Some("available" | "partial"));
        self.emit(AetherEvent::Tool { tool: call.tool.clone(), ok, summary: "proyectos de memoria consultados".into() });
        ToolOutcome::Result(value.to_string())
    }
}

fn discovery(projects: engram::Projects, folder: Option<&str>, budget: usize) -> Value {
    let mut partial = projects.partial;
    let (mut keys, mut exact, mut candidates) = (Vec::new(), Vec::new(), Vec::new());
    // The folder is looked for in every project; only what is shown is cut.
    for identity in &projects.items {
        if !engram::safe_key(&identity.key) || keys.contains(&identity.key) { partial = true; continue; }
        keys.push(identity.key.clone());
        if let Some(folder) = folder {
            if identity.directories.iter().any(|d| folder_path(d).as_deref() == Some(folder)) {
                exact.push(identity.key.clone());
            } else if folder.rsplit('/').next() == Some(identity.key.as_str()) {
                candidates.push(identity.key.clone());
            }
        }
    }
    partial |= projects.truncated;
    let selected = if !partial && exact.len() == 1 { exact.first().cloned() } else { None };
    let status = if selected.is_some() { "exact" } else if exact.is_empty() && !candidates.is_empty() { "candidate" } else { "select" };
    // The key that was asked for goes first, so no cut takes it.
    if let Some(at) = selected.as_ref().and_then(|key| keys.iter().position(|k| k == key)) { keys[..=at].rotate_right(1); }
    let mut truncated = projects.truncated || keys.len() > engram::MAX_PROJECTS;
    keys.truncate(engram::MAX_PROJECTS);
    // With the exact key found the question is answered, however many other projects are left out of the list.
    let complete = !partial && (selected.is_some() || !truncated);
    let mut v = envelope(if complete { "available" } else { "partial" });
    v["keys"] = json!(keys);
    v["mapping"] = json!({"status":status,"project":selected,"candidates":if exact.is_empty() { candidates } else { exact }});
    v["diagnostic"] = json!(if selected.is_some() { EXACT } else { SELECT });
    v["truncated"] = json!(truncated);
    while super::super::block(&v.to_string(), "tool_results").len() > budget {
        truncated = true;
        v["truncated"] = json!(truncated);
        let keys = v["keys"].as_array_mut().unwrap();
        if selected.is_some() && keys.len() > 1 { keys.pop(); continue; }
        // No mapping may claim completeness or name a key that is no longer in the list.
        let left = keys.pop().is_some();
        v["state"] = json!("partial");
        v["mapping"] = json!({"status":"select","project":null,"candidates":[]});
        v["diagnostic"] = json!(SELECT);
        if !left { break; }
    }
    v
}
