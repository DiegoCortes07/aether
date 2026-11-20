//! Launch catalogs, not assistant providers. No discovery, credentials, or profile fallback.
use crate::assistant::{actions::launch, models};

#[derive(Clone)]
pub(crate) struct Choice {
    pub id: String,
    /// Exact compatible levels; `None` means compatibility is unknown.
    pub efforts: Option<Vec<&'static str>>,
}

/// Called only after the host says the program can run. `None` is an unavailable catalog.
pub(crate) fn for_program(program: &str) -> Option<Vec<Choice>> {
    // The Gentle Shell launcher performs bootstrap before it forwards --list-models.
    // Until there is a read-only source, do not invoke it or infer choices from profiles.
    let engine = launch::engine_for(program)?;
    Some(models::names(engine).into_iter()
        .filter(|m| *m != "default") // Codex's default is not an exact model.
        .map(|m| Choice { id: m.into(), efforts: Some(models::efforts_for(engine, m)) }).collect())
}

#[cfg(test)]
mod tests;
