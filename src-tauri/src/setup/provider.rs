//! Step 2: which engine answers, and its model and effort.
//!
//! The choice is saved with `Memory::set_engine_settings` and the model and effort with `set_engine_model` /
//! `set_engine_effort`, the very calls `/provider`, `/model` and `/effort` end in, so the validation and the audit row are theirs.
use super::{ui, Ask, Env, Prompter};
use crate::assistant::availability::{CLI_MISSING, NO_SESSION};
use crate::assistant::{api, engine, models, registry, Provider};
use crate::deepseek_balance::{EnvFallback, KeyStore};
use crate::persistence::{EngineSettings, Memory};
use std::sync::Arc;

pub(crate) const ENGINES: [&str; registry::IDS.len()] = registry::IDS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status { Ready, NeedsLogin, NeedsKey, Missing, NeedsSetup, NotConfigured }

impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Ready => "listo",
            Self::NeedsLogin => "necesita login",
            Self::NeedsKey => "necesita clave",
            Self::Missing => "falta la CLI",
            Self::NeedsSetup => "nada listo todavía",
            Self::NotConfigured => "sin configurar",
        }
    }

    /// `✓` ready, `○` the user can fix it, `·` not there.
    pub(crate) fn icon(self) -> char {
        match self {
            Self::Ready => '✓',
            Self::NeedsLogin | Self::NeedsKey | Self::NotConfigured => '○',
            Self::Missing | Self::NeedsSetup => '·',
        }
    }
}

/// Forwards to a shared store, so `EnvFallback` can wrap the one the `Env` hands out.
struct Shared(Arc<dyn KeyStore>);

impl KeyStore for Shared {
    fn get(&self) -> Result<Option<String>, String> { self.0.get() }
    fn set(&self, key: &str) -> Result<(), String> { self.0.set(key) }
    fn clear(&self) -> Result<(), String> { self.0.clear() }
}

/// DeepSeek's key as the provider reads it: the store first, then a valid `DEEPSEEK_API_KEY` of the process.
fn deepseek_ready(env: &Env) -> bool {
    let var = env.var.clone();
    EnvFallback::new(Shared((env.keys)("deepseek")), move |name| var(name)).get().ok().flatten().is_some()
}

/// A keyless compat engine (`local`) as the process environment configures it: a valid loopback address (unset is the row's default) and a model name.
fn keyless_ready(api: api::Engine, env: &Env) -> bool {
    let var = env.var.clone();
    api.configure(move |name| var(name)).is_ok_and(|p| p.readiness().is_ok())
}

fn api_ready(engine: &str, env: &Env) -> bool {
    let Some(name) = super::auth::env_name(engine) else { return false };
    let stored = (env.keys)(engine).get().ok().flatten().is_some_and(|k| !k.trim().is_empty());
    stored || (env.var)(name).is_some_and(|v| !v.trim().is_empty())
}

pub(crate) fn status(engine: &str, env: &Env) -> Status {
    match (engine, api::Engine::from_id(engine)) {
        ("deepseek", _) => if deepseek_ready(env) { Status::Ready } else { Status::NeedsKey },
        // Keyless: ready when its address is valid and a model is configured, else it needs setting up (never «necesita clave»).
        (_, Some(api)) if !api.keyed() => if keyless_ready(api, env) { Status::Ready } else { Status::NotConfigured },
        (e, Some(_)) => if api_ready(e, env) { Status::Ready } else { Status::NeedsKey },
        _ => {
            let table = engine::capabilities_for(Some(deepseek_ready(env)), &env.host);
            let Some(row) = table.iter().find(|c| c.engine == engine) else { return Status::Missing };
            match (row.ready, row.reason) {
                (Some(true), _) => Status::Ready,
                _ if engine == "auto" => Status::NeedsSetup,
                (_, Some(NO_SESSION)) => Status::NeedsLogin,
                (_, Some(CLI_MISSING)) => Status::Missing,
                _ => Status::Missing,
            }
        }
    }
}

/// No engine can answer yet.
pub(crate) fn none_ready(env: &Env) -> bool {
    !ENGINES.iter().any(|e| status(e, env) == Status::Ready)
}

/// One line of the provider menu: the engine, then its badge (icon and word) in a column of its own; `auto` is the recommended one.
fn menu_row(engine: &str, status: Status) -> String {
    let recommended = if engine == "auto" { "  recomendado" } else { "" };
    format!("{engine:<14} {} {:<18}{recommended}", status.icon(), status.label()).trim_end().to_owned()
}

/// Asks and saves the engine, then optionally its model and effort. Returns the engine that is saved afterwards.
pub(crate) fn run(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Ask<String> {
    let current = memory.engine_settings();
    let options: Vec<String> = ENGINES.iter().map(|e| menu_row(e, status(e, env))).collect();
    let default = ENGINES.iter().position(|e| *e == current.engine).unwrap_or(0);
    let engine = ENGINES[p.choice("¿Qué proveedor responde a AETHER?", &options, default)?];
    if engine == current.engine {
        ui::info(p, &format!("Se mantiene el proveedor «{engine}»."));
    } else {
        match memory.set_engine_settings(&EngineSettings { engine: engine.to_owned(), fallback: current.fallback }, env.now_ms) {
            Ok(()) => ui::ok(p, &format!("Proveedor guardado: «{engine}» (queda en el registro de auditoría).")),
            Err(e) => {
                ui::warn(p, &format!("No se pudo guardar el proveedor: {e}."));
                return Ok(current.engine);
            }
        }
    }
    model_and_effort(memory, p, env, engine)?;
    Ok(engine.to_owned())
}

fn model_and_effort(memory: &Memory, p: &mut dyn Prompter, env: &Env, engine: &str) -> Ask<()> {
    if engine == "auto" { return Ok(()); }
    let (rows, note) = models::selection(engine);
    ui::info(p, &note);
    if rows.is_empty() {
        if models::is_free(engine) { ui::info(p, "Entrada manual: /model <nombre> (sin verificar)."); }
        return Ok(());
    }
    let names: Vec<_> = rows.iter().map(|m| m.name).collect();
    if !p.yes_no(&format!("¿Elegir el modelo de {engine} ahora? (si no, el predeterminado)"), false)? { return Ok(()); }
    let options: Vec<String> = rows.iter().map(|m| format!("{} ({})", m.name, m.display)).collect();
    let saved = memory.engine_models().get(engine).cloned();
    let default = saved.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
    let model = names[p.choice("Modelo", &options, default)?];
    if let Err(e) = memory.set_engine_model(engine, model, env.now_ms) {
        ui::warn(p, &format!("No se pudo guardar el modelo: {e}."));
        return Ok(());
    }
    ui::ok(p, &format!("Modelo guardado: {model}."));
    let efforts = models::efforts_for(engine, model);
    if models::effort_is_in_model(engine) || efforts.is_empty() { return Ok(()); }
    if !p.yes_no("¿Elegir el esfuerzo de pensamiento ahora? (si no, el del modelo)", false)? { return Ok(()); }
    let default = models::default_effort(engine, model).and_then(|d| efforts.iter().position(|e| *e == d)).unwrap_or(0);
    let effort = efforts[p.choice("Esfuerzo", &efforts.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>(), default)?];
    match memory.set_engine_effort(engine, effort, env.now_ms) {
        Ok(()) => ui::ok(p, &format!("Esfuerzo guardado: {effort}.")),
        Err(e) => ui::warn(p, &format!("No se pudo guardar el esfuerzo: {e}.")),
    }
    Ok(())
}
