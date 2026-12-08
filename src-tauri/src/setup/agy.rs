//! `aether-tui --agy-quota [status|install|uninstall|refresh]`: the Antigravity quota reading, turned on only by the user.
//!
//! `install` points `agy`'s status line (`statusLine.command` in its `settings.json`) at Aether's hook
//! (`agy_statusline`), after showing the change and asking. `agy` has one status line command per user, so the one
//! the user had is recorded next to the reading and the hook keeps running it; without one, the built-in status
//! line stays (`stack_with_default`) and the hook prints nothing. `uninstall` puts back exactly what was there. Both
//! copy `settings.json` to `settings.json.aether-backup-<UTC time>` first and write through a temporary file.
//! `status` only reads. `refresh` is the on-demand `agy usage --json` (`agy_usage::OnDemand`), off unless allowed.
//! As in `claude`, `serde_json` keeps no key order: the written file has its keys sorted (the backup keeps the text).
use super::{claude, ui, Ask, Prompter};
use crate::agy_statusline::{self, Loaded, HOOK_FILE, HOOK_NAME, READING_FILE};
use crate::agy_usage::{self, AgyCli, Answer, OnDemand};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub(crate) const USAGE: &str = "uso: aether-tui --agy-quota [status|install|uninstall|refresh]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action { Status, Install, Uninstall, Refresh }

impl Action {
    /// No argument is `status`.
    pub(crate) fn parse(arg: Option<&str>) -> Option<Self> {
        match arg {
            None | Some("status") => Some(Self::Status),
            Some("install") => Some(Self::Install),
            Some("uninstall") => Some(Self::Uninstall),
            Some("refresh") => Some(Self::Refresh),
            Some(_) => None,
        }
    }

    /// Whether it asks before writing, and so needs an interactive terminal.
    pub(crate) fn asks(self) -> bool { matches!(self, Self::Install | Self::Uninstall) }
}

/// Every place the command reads or writes. `system()` is the real machine; tests build their own.
pub(crate) struct Paths {
    /// `agy`'s `settings.json`.
    pub settings: PathBuf,
    /// Aether's data folder: the reading and the record of what the hook chains to.
    pub data: PathBuf,
    /// The hook binary, when there is one next to this executable.
    pub hook: Option<PathBuf>,
    /// Whether an on-demand `agy usage` may run (`agy_usage::on_demand_allowed`).
    pub on_demand: bool,
    pub now_ms: u64,
}

impl Paths {
    pub(crate) fn system() -> Option<Self> {
        let settings = crate::agy_watcher::default_roots().first()?.parent()?.join("settings.json");
        let hook = std::env::current_exe().ok()
            .and_then(|exe| Some(exe.parent()?.join(crate::platform_paths::exe(HOOK_NAME))))
            .filter(|hook| hook.is_file());
        Some(Self {
            settings,
            data: crate::platform_paths::data_root()?,
            hook,
            on_demand: agy_usage::on_demand_allowed(&|name| std::env::var(name).ok()),
            now_ms: crate::collector::now_ms(),
        })
    }
}

/// The status line command for the hook, for the shell `agy` runs it with: `'<path>'` for `sh -c` (a single quote in
/// the path becomes `'\''`); for `cmd /c` the bare path, quoted only when it has a space. `cmd` drops the outer
/// quotes of a line that holds a character such as `@` (the npm folder is `@diegocortes07`), so a path that needs
/// no quotes gets none.
pub(crate) fn hook_command(hook: &Path, posix: bool) -> String {
    let path = hook.display().to_string();
    if posix {
        format!("'{}'", path.replace('\'', r"'\''"))
    } else if path.contains(char::is_whitespace) {
        format!("\"{path}\"")
    } else {
        path
    }
}

fn is_hook(line: &Map<String, Value>) -> bool {
    line.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(HOOK_NAME))
}

fn status_line(current: &Value) -> Result<Option<&Map<String, Value>>, String> {
    match current.get("statusLine") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(line)) => Ok(Some(line)),
        Some(_) => Err("la clave `statusLine` del archivo no es un objeto; no se modifica".into()),
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Install {
    /// The hook already runs, with this very command.
    Already,
    Apply {
        merged: Value,
        /// What `HOOK_FILE` records: the command the hook chains to and the status line to put back.
        record: Value,
        /// The user's own command the hook keeps running, when they had one that was on.
        chain: Option<String>,
    },
}

/// What installing would write. `record` is the earlier `HOOK_FILE`, kept when the hook is already there (a new path
/// after an update), so what the user had before the first install is never lost.
pub(crate) fn plan_install(current: &Value, command: &str, record: Option<&Value>, now_ms: u64) -> Result<Install, String> {
    let line = status_line(current)?;
    let mut merged = current.clone();
    let root = merged.as_object_mut().ok_or("la raíz del archivo no es un objeto JSON")?;
    if let Some(ours) = line.filter(|l| is_hook(l)) {
        if ours.get("command").and_then(Value::as_str) == Some(command) && agy_statusline::installed(current) { return Ok(Install::Already); }
        let mut line = ours.clone();
        line.insert("command".into(), json!(command));
        line.remove("enabled");
        root.insert("statusLine".into(), Value::Object(line));
        let record = record.cloned().unwrap_or_else(|| json!({ "schema": 1, "installed_ms": now_ms, "chain": null, "previous": null }));
        let chain = record.get("chain").and_then(Value::as_str).map(str::to_owned);
        return Ok(Install::Apply { merged, record, chain });
    }
    // A command that was running is kept running by the hook; one that was off, or none, is only remembered.
    let running = line.filter(|l| l.get("enabled").and_then(Value::as_bool) != Some(false));
    let chain = running.and_then(|l| l.get("command")).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
    let mut new_line = match (&chain, running) {
        // The user's line keeps its own settings (padding, stacking); only who runs first changes.
        (Some(_), Some(theirs)) => theirs.clone(),
        // Nothing of the user's is shown: the built-in status line stays, with the hook's (empty) output under it.
        _ => Map::from_iter([("stack_with_default".to_owned(), json!(true))]),
    };
    new_line.insert("type".into(), json!("command"));
    new_line.insert("command".into(), json!(command));
    root.insert("statusLine".into(), Value::Object(new_line));
    let record = json!({ "schema": 1, "installed_ms": now_ms, "chain": chain, "previous": line.map(|l| Value::Object(l.clone())) });
    Ok(Install::Apply { merged, record, chain })
}

#[derive(Debug, PartialEq)]
pub(crate) enum Uninstall {
    /// No status line, or one that is not Aether's: nothing of Aether to remove.
    NotInstalled,
    Apply { merged: Value },
}

/// What uninstalling would write: the status line `record` remembers, or none when there was none.
pub(crate) fn plan_uninstall(current: &Value, record: Option<&Value>) -> Result<Uninstall, String> {
    if !status_line(current)?.is_some_and(is_hook) { return Ok(Uninstall::NotInstalled); }
    let mut merged = current.clone();
    let root = merged.as_object_mut().ok_or("la raíz del archivo no es un objeto JSON")?;
    match record.and_then(|r| r.get("previous")).filter(|p| p.is_object()) {
        Some(previous) => { root.insert("statusLine".into(), previous.clone()); }
        None => { root.remove("statusLine"); }
    }
    Ok(Uninstall::Apply { merged })
}

/// `settings.json` as bytes and as JSON; a missing file is an empty object. `Err` is what to tell the user.
fn read_settings(path: &Path) -> Result<(Option<Vec<u8>>, Value), String> {
    let original = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("No se pudo leer {} ({}). No se tocó.", path.display(), e.kind())),
    };
    let current = match &original {
        Some(bytes) => claude::parse_settings(&String::from_utf8_lossy(bytes)).map_err(|why| format!("{} {why}. No se tocó.", path.display()))?,
        None => json!({}),
    };
    Ok((original, current))
}

fn read_record(data: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(data.join(HOOK_FILE)).ok()?).ok()
}

fn write_record(data: &Path, record: &Value) -> std::io::Result<()> {
    std::fs::create_dir_all(data)?;
    let tmp = data.join(format!("{HOOK_FILE}.tmp"));
    let result = std::fs::write(&tmp, record.to_string()).and_then(|()| std::fs::rename(&tmp, data.join(HOOK_FILE)));
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

/// Backs the file up (when there is one) and writes `merged`; the note names the backup. `Err` is what to tell the user.
fn write_settings(paths: &Paths, original: Option<&[u8]>, merged: &Value) -> Result<String, String> {
    let path = &paths.settings;
    let mut note = String::new();
    if let Some(bytes) = original {
        let backup = claude::back_up(path, bytes, paths.now_ms)
            .map_err(|e| format!("No se pudo crear la copia de seguridad ({}); no se tocó {}.", e.kind(), path.display()))?;
        note = format!(" Copia de seguridad: {}.", backup.display());
    }
    claude::write_atomically(path, &format!("{}\n", claude::pretty(merged)))
        .map_err(|e| format!("No se pudo escribir {} ({}); el archivo original sigue intacto.{note}", path.display(), e.kind()))?;
    Ok(note)
}

fn span(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "menos de un minuto".to_owned(),
        m if m < 60 => format!("{m} min"),
        m if m < 2_880 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{} d {} h", m / 1_440, m % 1_440 / 60),
    }
}

/// The reading as lines: its source and age, then one line per window.
fn reading_lines(reading: &agy_statusline::Reading, now_ms: u64) -> Vec<String> {
    let usage = reading.plan_usage();
    let age = now_ms.saturating_sub(usage.updated_ms);
    let stale = if age > crate::notify::QUOTA_FRESH_MS { " (obsoleta)" } else { "" };
    let plan = usage.plan.as_deref().map(|p| format!(" · plan {p}")).unwrap_or_default();
    let mut lines = vec![format!("Lectura: {} · hace {}{stale}{plan}", usage.source, span(age))];
    if usage.windows.is_empty() { lines.push("  sin cuotas en uso".to_owned()); }
    for w in &usage.windows {
        let reset = match w.resets_at {
            Some(at) if at > now_ms => format!(" · reinicia en {}", span(at - now_ms)),
            Some(_) => " · reiniciado".to_owned(),
            None => String::new(),
        };
        lines.push(format!("  {}: {:.0}% restante{reset}", w.label, (100.0 - w.used_percent).clamp(0.0, 100.0)));
    }
    lines
}

fn status(p: &mut dyn Prompter, paths: &Paths) -> i32 {
    ui::info(p, &format!("Archivo de agy: {}", paths.settings.display()));
    match read_settings(&paths.settings) {
        Ok((_, current)) if agy_statusline::installed(&current) => ui::ok(p, "La línea de estado de agy ejecuta el hook de Aether."),
        Ok(_) => ui::info(p, "El hook de Aether no está instalado (`aether-tui --agy-quota install`)."),
        Err(why) => ui::warn(p, &why),
    }
    match &paths.hook {
        Some(hook) => ui::info(p, &format!("Hook: {}", hook.display())),
        None => ui::warn(p, &format!("No se encontró {} junto a este ejecutable.", crate::platform_paths::exe(HOOK_NAME))),
    }
    if let Some(chain) = read_record(&paths.data).and_then(|r| r.get("chain").and_then(Value::as_str).map(str::to_owned)) {
        ui::info(p, &format!("Tu línea de estado sigue ejecutándose detrás del hook: {chain}"));
    }
    match agy_statusline::load(&paths.data.join(READING_FILE)) {
        Loaded::Reading(reading) => for line in reading_lines(&reading, paths.now_ms) { ui::info(p, &line); },
        Loaded::Missing => ui::info(p, "Sin lectura todavía: agy la escribe mientras hay una sesión interactiva abierta."),
        Loaded::Unreadable => ui::warn(p, "La lectura guardada no se pudo interpretar."),
    }
    ui::info(p, if paths.on_demand { "Lectura bajo demanda (`refresh`): permitida." } else { "Lectura bajo demanda (`refresh`): apagada." });
    0
}

fn install(p: &mut dyn Prompter, paths: &Paths) -> Ask<i32> {
    let Some(hook) = &paths.hook else {
        ui::warn(p, &format!("No se encontró {} junto a este ejecutable; no se instala nada.", crate::platform_paths::exe(HOOK_NAME)));
        return Ok(1);
    };
    if !paths.settings.parent().is_some_and(Path::is_dir) {
        ui::warn(p, &format!("No existe la carpeta de agy ({}); instala y abre agy primero.", paths.settings.parent().unwrap_or(Path::new("")).display()));
        return Ok(1);
    }
    let (original, current) = match read_settings(&paths.settings) {
        Ok(read) => read,
        Err(why) => { ui::warn(p, &why); return Ok(1); }
    };
    let command = hook_command(hook, !cfg!(windows));
    let (merged, record, chain) = match plan_install(&current, &command, read_record(&paths.data).as_ref(), paths.now_ms) {
        Ok(Install::Already) => { ui::ok(p, "El hook de Aether ya está instalado: no hay nada que cambiar."); return Ok(0); }
        Ok(Install::Apply { merged, record, chain }) => (merged, record, chain),
        Err(why) => { ui::warn(p, &format!("No se tocó {}: {why}.", paths.settings.display())); return Ok(1); }
    };
    ui::info(p, &format!("Archivo: {}{}", paths.settings.display(), if original.is_some() { "" } else { " (no existe todavía)" }));
    ui::info(p, "Se cambiará solo la línea de estado de agy:");
    ui::block(p, &format!("statusLine.command → {command}"));
    match &chain {
        Some(chain) => ui::info(p, &format!("Tu línea de estado actual sigue mostrándose; el hook la ejecuta: {chain}")),
        None => ui::info(p, "No tienes una línea de estado propia: la integrada de agy se mantiene (stack_with_default)."),
    }
    ui::info(p, "El hook guarda solo la cuota y el plan (nunca tu cuenta ni tus carpetas). Se deshace con `aether-tui --agy-quota uninstall`.");
    if !p.yes_no(&format!("¿Aplicar el cambio a {}?", paths.settings.display()), false)? {
        ui::info(p, "No se cambió nada.");
        return Ok(0);
    }
    // The record first: from the moment `agy` runs the hook, it already knows what to chain to.
    if let Err(e) = write_record(&paths.data, &record) {
        ui::warn(p, &format!("No se pudo guardar el registro del hook ({}); no se tocó {}.", e.kind(), paths.settings.display()));
        return Ok(1);
    }
    match write_settings(paths, original.as_deref(), &merged) {
        Ok(note) => { ui::ok(p, &format!("Hook instalado en {}.{note}", paths.settings.display())); Ok(0) }
        Err(why) => { ui::warn(p, &why); Ok(1) }
    }
}

fn uninstall(p: &mut dyn Prompter, paths: &Paths) -> Ask<i32> {
    let (original, current) = match read_settings(&paths.settings) {
        Ok(read) => read,
        Err(why) => { ui::warn(p, &why); return Ok(1); }
    };
    let record = read_record(&paths.data);
    let merged = match plan_uninstall(&current, record.as_ref()) {
        Ok(Uninstall::NotInstalled) => { ui::info(p, "La línea de estado de agy no es la de Aether: no hay nada que quitar."); return Ok(0); }
        Ok(Uninstall::Apply { merged }) => merged,
        Err(why) => { ui::warn(p, &format!("No se tocó {}: {why}.", paths.settings.display())); return Ok(1); }
    };
    match merged.get("statusLine").and_then(|l| l.get("command")).and_then(Value::as_str) {
        Some(command) => ui::info(p, &format!("Se restaurará tu línea de estado: {command}")),
        None if merged.get("statusLine").is_some() => ui::info(p, "Se restaurará tu configuración de línea de estado anterior."),
        None => ui::info(p, "Se quitará la línea de estado de Aether; agy vuelve a su línea integrada."),
    }
    if !p.yes_no(&format!("¿Aplicar el cambio a {}?", paths.settings.display()), false)? {
        ui::info(p, "No se cambió nada.");
        return Ok(0);
    }
    match write_settings(paths, original.as_deref(), &merged) {
        Ok(note) => {
            // The hook no longer runs: its record and its last reading go with it.
            for file in [HOOK_FILE, READING_FILE] { let _ = std::fs::remove_file(paths.data.join(file)); }
            ui::ok(p, &format!("Hook quitado de {}.{note}", paths.settings.display()));
            Ok(0)
        }
        Err(why) => { ui::warn(p, &why); Ok(1) }
    }
}

/// The on-demand read through `runner` (the real one is `AgyCli`).
pub(crate) fn refresh_with<R: agy_usage::Runner>(p: &mut dyn Prompter, paths: &Paths, on_demand: &OnDemand<R>) -> i32 {
    match on_demand.request(paths.now_ms) {
        Answer::Cached(reading) => {
            ui::info(p, "Hay una lectura de menos de 5 minutos; no se ejecutó agy.");
            for line in reading_lines(&reading, paths.now_ms) { ui::info(p, &line); }
            0
        }
        Answer::Fresh(reading) => {
            ui::ok(p, "Se ejecutó `agy usage --json` una vez.");
            for line in reading_lines(&reading, paths.now_ms) { ui::info(p, &line); }
            0
        }
        Answer::Refused => {
            ui::warn(p, "La lectura bajo demanda está apagada: `agy usage` puede abrir una ventana de terminal (docs/agy-gui-probe-windows.md).");
            ui::info(p, &format!("La lectura normal llega sola por la línea de estado. Para permitir esta consulta bajo tu responsabilidad: {}=1.", agy_usage::ON_DEMAND_ENV));
            1
        }
        Answer::Failed(failure) => {
            ui::warn(p, &format!("`agy usage --json` no dio una lectura ({failure:?}). Requiere agy 1.5.22 o posterior, con sesión iniciada."));
            1
        }
    }
}

/// Runs one action; the exit code. Only `install` and `uninstall` ask, and only they write `settings.json`.
pub(crate) fn run(p: &mut dyn Prompter, paths: &Paths, action: Action) -> Ask<i32> {
    match action {
        Action::Status => Ok(status(p, paths)),
        Action::Install => install(p, paths),
        Action::Uninstall => uninstall(p, paths),
        Action::Refresh => Ok(refresh_with(p, paths, &OnDemand::new(AgyCli, paths.data.clone(), paths.on_demand))),
    }
}

#[cfg(test)]
mod tests;
