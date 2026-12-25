//! Discovery metadata only. Directories stay internal and are never tool output.
use super::*;

/// Most projects the model is shown at once.
pub const MAX_PROJECTS: usize = 50;
/// Most projects read to find the one of a folder: the list itself is already bounded by the size of the answer.
const MAX_READ: usize = 1_000;

#[derive(Debug, Clone, Default)]
pub struct Projects {
    pub items: Vec<ProjectIdentity>,
    pub partial: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ProjectIdentity {
    pub key: String,
    pub directories: Vec<String>,
}

/// Never repair an identity: a repaired key could name another project's memories.
pub(crate) fn safe_key(key: &str) -> bool {
    validate_project(key).is_ok() && key.trim() == key
        && sanitize(key, MAX_PROJECT, false) == key && crate::assistant::redact(key) == key
}

impl Engram {
    pub fn projects(&self) -> Result<Projects, Failure> {
        let value = self.get("/projects", &[])?;
        let rows = value.get("projects").and_then(Value::as_array).ok_or(Failure::Malformed)?;
        let count = value.get("count").and_then(Value::as_u64).ok_or(Failure::Malformed)?;
        let mut result = Projects {
            partial: count != rows.len() as u64,
            truncated: rows.len() > MAX_READ || count > rows.len() as u64,
            ..Projects::default()
        };
        for row in rows.iter().take(MAX_READ) {
            let Some(key) = row.get("name").and_then(Value::as_str).filter(|k| safe_key(k)) else {
                result.partial = true;
                continue;
            };
            // A project nobody worked in from a folder has none: Engram writes `null` or leaves the field out.
            let directories = match row.get("directories") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(dirs)) if dirs.iter().all(Value::is_string) => dirs.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                Some(_) => { result.partial = true; Vec::new() }
            };
            result.items.push(ProjectIdentity { key: key.into(), directories });
        }
        result.partial |= result.truncated;
        Ok(result)
    }
}
