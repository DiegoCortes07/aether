//! Step 5: Claude Code's `settings.json` (HTTP hooks and status line), merged and never overwritten.
//!
//! The merge is a pure function over `serde_json::Value`: it only adds (a hook the file lacks, a status line when there is none
//! or the user agrees), never removes, and a second run changes nothing. The step around it shows the block, asks, copies the
//! file to `settings.json.aether-backup-<UTC time>` and writes through a temporary file, so an interruption leaves the original.
//! `serde_json` here keeps no key order: the written file has its keys sorted (the backup keeps the original text).
use super::{ui, Ask, Env, Prompter};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The collector endpoint every hook of the template posts to.
pub(crate) const HOOK_URL: &str = "http://127.0.0.1:47821/hooks/claude";

/// Marks a status line as Aether's own, whatever the folder it points into.
const SCRIPT_NAME: &str = "claude-statusline.mjs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusLineChange { Added, AlreadySet, Replaced, ForeignKept, Skipped }

pub(crate) struct Plan {
    pub merged: Value,
    /// Only what the merge adds, in the shape of `settings.json`.
    pub additions: Value,
    /// Hook handlers added (one per event of the template when none was there).
    pub hooks_added: usize,
    pub status_line: StatusLineChange,
}

impl Plan {
    pub(crate) fn changes_anything(&self) -> bool {
        self.hooks_added > 0 || matches!(self.status_line, StatusLineChange::Added | StatusLineChange::Replaced)
    }
}

/// The content of `settings.json`: blank is an empty object; anything that is not a JSON object is refused with a reason
/// (the file text is never echoed).
pub(crate) fn parse_settings(text: &str) -> Result<Value, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() { return Ok(json!({})); }
    match serde_json::from_str::<Value>(text) {
        Ok(v) if v.is_object() => Ok(v),
        Ok(_) => Err("la raíz del archivo no es un objeto JSON".into()),
        Err(e) => Err(format!("no es JSON válido ({e})")),
    }
}

/// The shell command of the status line: `node "<absolute path>"` for Windows, `node '<absolute path>'` for a POSIX shell, where
/// single quotes keep `$`, a backtick, a double quote and a space literal (a single quote in the path becomes `'\''`).
pub(crate) fn status_line_command(script: &Path, posix: bool) -> String {
    if posix { format!("node '{}'", script.display().to_string().replace('\'', r"'\''")) } else { format!("node \"{}\"", script.display()) }
}

/// Claude Code's status line entry for the script, quoted for the shell of this platform.
pub(crate) fn status_line_value(script: &Path) -> Value {
    json!({ "type": "command", "command": status_line_command(script, !cfg!(windows)) })
}

fn is_ours(status_line: &Value) -> bool {
    status_line.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(SCRIPT_NAME))
}

/// Whether `existing` (the groups of one event) already holds `handler`: an HTTP hook is the same when its URL is.
fn has_handler(existing: &[Value], handler: &Value) -> bool {
    let http = |h: &Value| h.get("type").and_then(Value::as_str) == Some("http");
    existing.iter().filter_map(|g| g.get("hooks").and_then(Value::as_array)).flatten().any(|h| {
        if http(h) && http(handler) { h.get("url") == handler.get("url") } else { h == handler }
    })
}

fn template_events(template: &Value) -> Result<&Map<String, Value>, String> {
    template.get("hooks").and_then(Value::as_object).ok_or_else(|| "la plantilla de hooks no tiene un objeto `hooks`".to_owned())
}

pub(crate) fn plan(current: &Value, template: &Value, status_line: Option<&Value>, replace_foreign: bool) -> Result<Plan, String> {
    let events = template_events(template)?;
    let mut merged = current.clone();
    let root = merged.as_object_mut().ok_or("la raíz del archivo no es un objeto JSON")?;
    let current_hooks = match root.get("hooks") {
        None => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err("la clave `hooks` del archivo no es un objeto; no se modifica".into()),
    };
    let mut additions = Map::new();
    let mut added = Map::new();
    let mut hooks_added = 0;
    for (event, groups) in events {
        let existing: &[Value] = match current_hooks.get(event) {
            None => &[],
            Some(Value::Array(a)) => a,
            Some(_) => return Err(format!("`hooks.{event}` del archivo no es una lista; no se modifica")),
        };
        let mut missing = Vec::new();
        for group in groups.as_array().into_iter().flatten() {
            let handlers: Vec<Value> = group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|h| !has_handler(existing, h)).cloned().collect();
            if handlers.is_empty() { continue; }
            hooks_added += handlers.len();
            let mut new_group = group.clone();
            new_group["hooks"] = Value::Array(handlers);
            missing.push(new_group);
        }
        if !missing.is_empty() { added.insert(event.clone(), Value::Array(missing)); }
    }
    if !added.is_empty() {
        let hooks = root.entry("hooks").or_insert_with(|| json!({})).as_object_mut().expect("checked above");
        for (event, groups) in &added {
            let list = hooks.entry(event.clone()).or_insert_with(|| json!([])).as_array_mut().expect("checked above");
            list.extend(groups.as_array().cloned().unwrap_or_default());
        }
        additions.insert("hooks".into(), Value::Object(added));
    }
    let change = match (status_line, current.get("statusLine")) {
        (None, _) => StatusLineChange::Skipped,
        (Some(_), None) => StatusLineChange::Added,
        (Some(want), Some(have)) if have == want => StatusLineChange::AlreadySet,
        (Some(_), Some(have)) if is_ours(have) || replace_foreign => StatusLineChange::Replaced,
        (Some(_), Some(_)) => StatusLineChange::ForeignKept,
    };
    if let (StatusLineChange::Added | StatusLineChange::Replaced, Some(want)) = (change, status_line) {
        root.insert("statusLine".into(), want.clone());
        additions.insert("statusLine".into(), want.clone());
    }
    Ok(Plan { merged, additions: Value::Object(additions), hooks_added, status_line: change })
}

/// (template hooks already present, hooks in the template, a status line is set, it is Aether's)
pub(crate) fn inspect(current: &Value, template: &Value) -> (usize, usize, bool, bool) {
    let events = template_events(template).cloned().unwrap_or_default();
    let (mut present, mut total) = (0, 0);
    for (event, groups) in &events {
        let existing: &[Value] = current.get("hooks").and_then(|h| h.get(event)).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        for handler in groups.as_array().into_iter().flatten().filter_map(|g| g.get("hooks").and_then(Value::as_array)).flatten() {
            total += 1;
            if has_handler(existing, handler) { present += 1; }
        }
    }
    let line = current.get("statusLine");
    (present, total, line.is_some(), line.is_some_and(is_ours))
}

/// `settings.json.aether-backup-YYYYMMDD-HHMMSS`, in UTC.
pub(crate) fn backup_name(now_ms: u64) -> String {
    let secs = now_ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("settings.json.aether-backup-{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `$CLAUDE_CONFIG_DIR/settings.json`, else `<home>/.claude/settings.json`.
pub(crate) fn settings_path(config_dir: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match config_dir.filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("settings.json")),
        None => home.map(|h| h.join(".claude").join("settings.json")),
    }
}

pub(super) fn pretty(value: &Value) -> String { serde_json::to_string_pretty(value).unwrap_or_default() }

/// Copies the file next to itself under the backup name; never overwrites an earlier backup.
pub(super) fn back_up(path: &Path, bytes: &[u8], now_ms: u64) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    for n in 0.. {
        let name = if n == 0 { backup_name(now_ms) } else { format!("{}-{n}", backup_name(now_ms)) };
        let target = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(mut file) => { file.write_all(bytes)?; file.sync_all()?; return Ok(target); }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Writes through a temporary file in the same folder, so a failure or an interruption leaves the original.
pub(super) fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let tmp = path.with_file_name("settings.json.aether-tmp");
    let result = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

/// Where the Claude Code integration stands, for the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Integration { Integrated, Pending, Unknown }

impl Integration {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Integrated => "✓ integrado",
            Self::Pending => "○ pendiente (opcional)",
            Self::Unknown => "· sin comprobar",
        }
    }
}

/// Whether merging the template would change `settings.json` (read only).
pub(crate) fn integration(env: &Env) -> Integration {
    let Some(path) = env.claude_settings.as_deref() else { return Integration::Unknown };
    let current = match std::fs::read(path) {
        Ok(bytes) => parse_settings(&String::from_utf8_lossy(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(_) => return Integration::Unknown,
    };
    let (Ok(current), Ok(template)) = (current, serde_json::from_str::<Value>(&env.hooks_template)) else { return Integration::Unknown };
    let status_line = env.statusline_script.as_deref().map(status_line_value);
    match plan(&current, &template, status_line.as_ref(), false) {
        Ok(plan) if plan.changes_anything() => Integration::Pending,
        Ok(_) => Integration::Integrated,
        Err(_) => Integration::Unknown,
    }
}

pub(crate) fn run(p: &mut dyn Prompter, env: &Env) -> Ask<()> {
    let Some(path) = env.claude_settings.clone() else {
        ui::warn(p, "No se pudo ubicar el settings.json de Claude Code (ni CLAUDE_CONFIG_DIR ni la carpeta de tu perfil); se omite este paso.");
        return Ok(());
    };
    let original = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            ui::warn(p, &format!("No se pudo leer {} ({}). No se tocó.", path.display(), e.kind()));
            return Ok(());
        }
    };
    let current = match original.as_deref().map(String::from_utf8_lossy).map(|t| parse_settings(&t)).unwrap_or_else(|| Ok(json!({}))) {
        Ok(v) => v,
        Err(why) => {
            ui::warn(p, &format!("{} {why}. No se tocó: corrígelo a mano y vuelve a ejecutar el asistente.", path.display()));
            return Ok(());
        }
    };
    let template: Value = match serde_json::from_str(&env.hooks_template) {
        Ok(t) => t,
        Err(_) => {
            ui::warn(p, "La plantilla de hooks no es JSON válido; se omite este paso.");
            return Ok(());
        }
    };
    let status_line = env.statusline_script.as_deref().map(status_line_value);
    let (present, total, has_line, our_line) = inspect(&current, &template);
    ui::info(p, &format!("Archivo: {}{}", path.display(), if original.is_some() { "" } else { " (no existe todavía)" }));
    ui::info(p, &format!(
        "Hooks HTTP de Aether ({HOOK_URL}): {present} de {total} presentes · statusLine: {}",
        match (has_line, our_line) { (false, _) => "no hay", (true, true) => "es el de Aether", (true, false) => "hay uno distinto" },
    ));
    if status_line.is_none() {
        ui::warn(p, "No se encontró claude-statusline.mjs: el statusLine no se configura (solo los hooks).");
    }
    let mut plan = match plan(&current, &template, status_line.as_ref(), false) {
        Ok(plan) => plan,
        Err(why) => {
            ui::warn(p, &format!("No se tocó {}: {why}.", path.display()));
            return Ok(());
        }
    };
    if plan.status_line == StatusLineChange::ForeignKept {
        ui::info(p, "Ya tienes un statusLine propio; Aether no lo cambia sin tu permiso.");
        if p.yes_no("¿Reemplazarlo por el de Aether?", false)? {
            plan = self::plan(&current, &template, status_line.as_ref(), true).expect("planned once already");
        }
    }
    if !plan.changes_anything() {
        ui::ok(p, "La integración con Claude Code ya está configurada: no hay nada que fusionar.");
        return Ok(());
    }
    ui::info(p, "Se añadirá esto, sin borrar ninguna clave ni hook tuyo:");
    if plan.hooks_added > 0 { ui::block(p, &format!("{} hooks HTTP → {HOOK_URL}", plan.hooks_added)); }
    if let Some(line) = plan.additions.get("statusLine").and_then(|l| l.get("command")).and_then(Value::as_str) { ui::block(p, &format!("statusLine → {line}")); }
    if !p.yes_no(&format!("¿Aplicar el cambio a {}?", path.display()), false)? {
        ui::info(p, "No se cambió nada.");
        return Ok(());
    }
    let mut note = String::new();
    if let Some(bytes) = &original {
        match back_up(&path, bytes, env.now_ms) {
            Ok(backup) => note = format!(" Copia de seguridad: {}.", backup.display()),
            Err(e) => {
                ui::warn(p, &format!("No se pudo crear la copia de seguridad ({}); no se tocó {}.", e.kind(), path.display()));
                return Ok(());
            }
        }
    }
    match write_atomically(&path, &format!("{}\n", pretty(&plan.merged))) {
        Ok(()) => ui::ok(p, &format!("Claude Code configurado en {}.{note}", path.display())),
        Err(e) => ui::warn(p, &format!("No se pudo escribir {} ({}); el archivo original sigue intacto.{note}", path.display(), e.kind())),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
