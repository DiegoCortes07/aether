//! Private user preferences for public web search. API keys are referenced by path, never copied here.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "web-search.json";
const MAX_CONFIG_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    Auto,
    Ask,
    Always,
    Local,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Provider {
    #[default]
    Auto,
    Exa,
    Tavily,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub mode: Mode,
    pub provider: Provider,
    pub key_file: Option<PathBuf>,
}

fn path() -> Option<PathBuf> {
    crate::platform_paths::data_root().map(|root| root.join("web-search").join(FILE_NAME))
}

fn parse(bytes: &[u8]) -> Result<Settings, String> {
    if bytes.len() as u64 > MAX_CONFIG_BYTES { return Err("La configuración web supera el tamaño permitido.".into()); }
    let settings: Settings = serde_json::from_slice(bytes).map_err(|_| "La configuración web no es válida.".to_owned())?;
    validate(&settings)?;
    Ok(settings)
}

fn validate(settings: &Settings) -> Result<(), String> {
    if let Some(file) = &settings.key_file {
        if !safe_key_path(file) { return Err("La ruta de clave debe ser absoluta y local.".into()); }
    }
    Ok(())
}

fn safe_key_path(file: &Path) -> bool {
    file.is_absolute() && !file.to_string_lossy().starts_with(r"\\")
        && !file.components().any(|part| matches!(part, std::path::Component::ParentDir))
}

/// Load bad or unreadable state as local-only so malformed settings cannot enable network access.
pub(crate) fn load() -> Settings {
    if cfg!(test) { return Settings::default(); }
    let Some(path) = path() else { return Settings { mode: Mode::Local, ..Settings::default() }; };
    if std::fs::symlink_metadata(&path).map_or(false, |meta| meta.file_type().is_symlink()) {
        return Settings { mode: Mode::Local, ..Settings::default() };
    }
    let meta = match std::fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(_) => return Settings { mode: Mode::Local, ..Settings::default() },
    };
    if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES { return Settings { mode: Mode::Local, ..Settings::default() }; }
    std::fs::read(path).ok().and_then(|bytes| parse(&bytes).ok())
        .unwrap_or(Settings { mode: Mode::Local, ..Settings::default() })
}

pub(crate) fn save(settings: &Settings) -> Result<(), String> {
    validate(settings)?;
    let file = path().ok_or_else(|| "No se pudo ubicar la carpeta privada de Aether.".to_owned())?;
    let parent = file.parent().ok_or_else(|| "No se pudo guardar la configuración web.".to_owned())?;
    std::fs::create_dir_all(parent).map_err(|_| "No se pudo crear la carpeta de configuración web.".to_owned())?;
    if std::fs::symlink_metadata(&file).map_or(false, |meta| meta.file_type().is_symlink()) {
        return Err("La configuración web no es un archivo local válido.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "No se pudo proteger la carpeta de configuración web.".to_owned())?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(|_| "No se pudo preparar la configuración web.".to_owned())?;
    if bytes.len() > MAX_CONFIG_BYTES as usize { return Err("La configuración web es demasiado larga.".into()); }
    std::fs::write(&file, bytes).map_err(|_| "No se pudo guardar la configuración web.".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| "No se pudo proteger la configuración web.".to_owned())?;
    }
    Ok(())
}

/// A status suitable for chat/UI: no path, key, or provider diagnostics.
pub(crate) fn status() -> String {
    let Some(file) = path() else { return "Búsqueda web local: no hay carpeta de configuración disponible.".into(); };
    if std::fs::symlink_metadata(&file).map_or(false, |meta| meta.file_type().is_symlink()) {
        return "Configuración web inválida; búsqueda desactivada por seguridad.".into();
    }
    let current = match std::fs::metadata(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(_) => return "Configuración web no disponible; búsqueda desactivada por seguridad.".into(),
        Ok(meta) if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES => return "Configuración web inválida; búsqueda desactivada por seguridad.".into(),
        Ok(_) => match std::fs::read(file).ok().and_then(|b| parse(&b).ok()) {
            Some(settings) => settings,
            None => return "Configuración web inválida; búsqueda desactivada por seguridad.".into(),
        },
    };
    if current.mode == Mode::Local { return "Solo local; no se harán búsquedas web.".into(); }
    let tavily_configured = current.key_file.is_some() || std::env::var_os("TAVILY_API_KEY_FILE").is_some()
        || std::env::var_os("TAVILY_API_KEY").is_some_and(|v| !v.is_empty());
    let provider = match current.provider {
        Provider::Exa => "Exa listo",
        Provider::Tavily if tavily_configured => "Tavily configurado; clave pendiente de validación",
        Provider::Tavily => "Tavily sin clave",
        Provider::Auto if tavily_configured => "Tavily preferido; Exa disponible como alternativa",
        Provider::Auto => "Exa listo; Tavily sin clave",
    };
    format!("{} · modo {}", provider, match current.mode {
        Mode::Auto => "automático",
        Mode::Ask => "preguntar",
        Mode::Always => "siempre",
        Mode::Local => "solo local",
    })
}

/// Explicit user action; never called as a side effect of asking about connectivity.
pub(crate) fn test(stop: &std::sync::atomic::AtomicBool) -> Result<String, String> {
    let current = load();
    if current.mode == Mode::Local || crate::offline::enabled() || stop.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("La prueba no se ejecutó: el modo local, AETHER_OFFLINE o la cancelación bloquea la red.".into());
    }
    let engine = crate::web_research::fallback::configured(current.provider);
    engine.execute_telling("prueba pública de conectividad web", stop, &|_| {})
        .map(|_| format!("Conexión con {} correcta; se recibieron fuentes verificables.", engine.label))
        .map_err(|_| format!("No se pudo probar {}. Revisa la clave o la conexión y vuelve a intentar.", engine.label))
}

#[cfg(test)]
#[path = "settings/tests.rs"]
mod tests;
