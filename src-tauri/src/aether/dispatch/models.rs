//! Which model (or Gentle Shell profile) fits a task, once the program is chosen. Pure: the program, the kind of
//! work and the saved profiles go in, a suggestion comes out. The user's explicit model always wins (ADR-02).
//!
//! The table follows the recommendations the user settled (docs/aether-providers.md, docs/aether-gentle-shell-profiles.md,
//! docs/aether-dispatch.md): Opus designs and orchestrates, Sonnet writes code, Haiku explores cheaply; Astra is the
//! rigorous backend and Terra the cheap coder, Luna explores; Hydrogen (Gemini through agy) is for fast docs and
//! searches. A model is only ever suggested when the static catalog (`assistant::models`) lists it.
use super::router::{fold, Kind};
use crate::assistant::models;
use crate::terminal::gentle_profiles::ProfileInfo;

/// What the work asks of the model, beyond the kind of task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Design, Explore, Docs, Code(Kind) }

const DESIGN: &[&str] = &["arquitectura", "arquitecto", "architecture", "orquesta", "orquestar", "orquestacion", "planifica", "planificar", "estrategia", "especificacion", "spec"];
const EXPLORE: &[&str] = &["explora", "explorar", "exploracion", "explore", "inspecciona", "inspeccionar", "reconocimiento", "mapea", "mapear"];

/// The role of a task: design and exploration words first, otherwise what its kind says.
pub fn role(task: &str, kind: Kind) -> Role {
    let text = fold(task);
    let has = |list: &[&str]| text.split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w));
    if has(DESIGN) { Role::Design } else if has(EXPLORE) { Role::Explore } else if kind == Kind::Docs { Role::Docs } else { Role::Code(kind) }
}

/// A suggestion for the launch: a model, or a Gentle Shell profile, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub model: Option<String>,
    pub profile: Option<String>,
    pub reason: String,
}

fn model(engine: &str, name: &str, why: &str) -> Advice {
    let shown = models::display_name(engine, name).unwrap_or(name);
    Advice { model: Some(name.to_owned()), profile: None, reason: format!("modelo {shown} ({name}): {why}") }
}

/// The profiles to try for a role, best first (docs/aether-gentle-shell-profiles.md, "Catálogo detallado").
fn preferred_profiles(role: Role) -> (&'static [&'static str], &'static str) {
    match role {
        Role::Design => (&["opus-sonnet-deepseek"], "Opus diseña y Sonnet programa, con DeepSeek en las lentes"),
        Role::Explore | Role::Docs => (&["opus-deepseek-fleet", "deepseek-only"], "consulta o exploración larga al coste mínimo"),
        Role::Code(Kind::Backend) => (&["opus-sonnet-deepseek", "astra-deepseek-hybrid"], "backend riguroso: Opus al mando, Sonnet o Astra programan"),
        Role::Code(_) => (&["opus-sonnet-deepseek", "opus-terra-deepseek"], "feature nueva: Opus diseña, Sonnet o Terra programan"),
    }
}

/// The suggestion for `program` and `role`. `profiles` are the saved Gentle Shell profiles (empty when none or unknown).
pub fn advise(program: &str, role: Role, profiles: &[ProfileInfo]) -> Advice {
    match program {
        "claude" => match role {
            Role::Design => model("claude", "claude-opus-5-5", "diseño y orquestación"),
            Role::Explore | Role::Docs => model("claude", "claude-haiku-5-5", "exploración y documentación baratas"),
            Role::Code(_) => model("claude", "claude-sonnet-5-5", "programar"),
        },
        "codex" => match role {
            Role::Design | Role::Code(Kind::Backend) => model("openai", "gpt-6-astra", "backend riguroso y diseño"),
            Role::Explore | Role::Docs => model("openai", "gpt-6-luna", "exploración barata"),
            Role::Code(_) => model("openai", "gpt-6.1-terra", "escribir código barato"),
        },
        "agy" => match role {
            Role::Docs => model("agy", "gemini-4-hydrogen-medium", "documentación y búsquedas rápidas"),
            Role::Explore => model("agy", "gemini-4-hydrogen-low", "exploración rápida"),
            Role::Design | Role::Code(_) => model("agy", "gemini-4-argon-high", "trabajo de código con Gemini"),
        },
        "gentle-shell" => {
            let (wanted, why) = preferred_profiles(role);
            match wanted.iter().find(|w| profiles.iter().any(|p| p.name == **w)) {
                Some(name) => Advice { model: None, profile: Some((*name).to_owned()), reason: format!("perfil {name}: {why}") },
                None if profiles.is_empty() => Advice { model: None, profile: None, reason: "no hay perfiles de Gentle Shell guardados: arranca con el suyo por defecto".into() },
                None => Advice {
                    model: None, profile: None,
                    reason: format!("ninguno de los perfiles recomendados ({}) está guardado; guardados: {}", wanted.join(", "), profiles.iter().take(8).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")),
                },
            }
        }
        _ => Advice { model: None, profile: None, reason: "usa el modelo que ese agente tenga configurado".into() },
    }
}
