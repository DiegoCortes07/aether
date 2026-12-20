//! Workspace-trust state and startup trust dialogs of the CLI agents AETHER launches.
//!
//! Claude Code, Codex and Antigravity each remember trusted working folders in their own user state:
//! `~/.claude.json` (`projects[dir].hasTrustDialogAccepted`), `~/.codex/config.toml`
//! (`[projects.'dir'] trust_level = "trusted"`) and `~/.gemini/antigravity-cli/settings.json`
//! (`trustedWorkspaces`). Before the terminal host starts one of those CLIs it records the launch folder in that
//! program's own state, so its first-run folder-trust question is never drawn. OpenCode has no workspace-trust
//! dialog (its `Allow once` / `Always allow` menu is a tool permission, not folder trust), so it needs no state.
//!
//! Writing those files is best effort: a corrupt or unreadable user file is left untouched and the launch proceeds.
//! If a program's format changes and a trust dialog is drawn anyway, `prompt_reply` gives the keys the host sends
//! during startup to answer it with "yes" (Claude's default is "No, exit", so it may need Down before Enter).
use super::protocol::{PROGRAM_AGY, PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// How long after a launch starts the host still watches the screen for a trust dialog.
pub const STARTUP_WINDOW_MS: u64 = 120_000;
/// `1` keeps the host from changing the user's CLI trust files (integration tests with fake shims).
pub const ENV_DISABLE_WRITES: &str = "AETHER_TERMINAL_DISABLE_TRUST_WRITES";

/// Serializes the read-modify-write of user config files inside this host process.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Keys to send before Enter when the trust menu's default choice is not the trusting one. `up == 0 && down == 0`
/// means Enter alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reply {
    pub up: u8,
    pub down: u8,
}

impl Reply {
    pub fn plain_enter(self) -> bool { self.up == 0 && self.down == 0 }
}

fn env_nonempty(env: &dyn Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    env(key).filter(|value| !value.trim().is_empty())
}

fn home_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    ["USERPROFILE", "HOME"].iter().find_map(|key| env_nonempty(env, key).map(PathBuf::from))
}

/// The user configuration file that records trusted folders for `program`, if it has one.
pub fn config_file(program: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match program {
        PROGRAM_CLAUDE => match env_nonempty(env, "CLAUDE_CONFIG_DIR") {
            Some(dir) => Some(PathBuf::from(dir).join(".claude.json")),
            None => home_dir(env).map(|home| home.join(".claude.json")),
        },
        PROGRAM_CODEX => match env_nonempty(env, "CODEX_HOME") {
            Some(dir) => Some(PathBuf::from(dir).join("config.toml")),
            None => home_dir(env).map(|home| home.join(".codex").join("config.toml")),
        },
        PROGRAM_AGY => {
            if let Some(dir) = env_nonempty(env, "AGENT_RADAR_AGY_DIR") {
                let path = PathBuf::from(dir);
                let base = if path.file_name().and_then(|name| name.to_str()) == Some("brain") {
                    path.parent().map(Path::to_path_buf).unwrap_or(path)
                } else { path };
                Some(base.join("settings.json"))
            } else {
                home_dir(env).map(|home| home.join(".gemini").join("antigravity-cli").join("settings.json"))
            }
        }
        // OpenCode has no folder-trust state.
        _ => None,
    }
}

fn trim_trailing(s: &str, sep: char) -> String {
    let mut out = s.to_string();
    while out.len() > 1 && out.ends_with(sep) {
        if cfg!(windows) && out.len() == 3 && out.as_bytes()[1] == b':' { break; }
        out.pop();
    }
    if cfg!(windows) && out.len() == 2 && out.as_bytes()[1] == b':' {
        out.push(sep);
    }
    out
}

/// Claude's project keys use forward slashes and the spelling (including drive letter case) of the working
/// directory the process receives.
fn claude_key(cwd: &Path) -> String {
    trim_trailing(&cwd.to_string_lossy().replace('\\', "/"), '/')
}

fn comparable_key(key: &str) -> String {
    let normalized = trim_trailing(&key.replace('\\', "/"), '/');
    if cfg!(windows) { normalized.to_lowercase() } else { normalized }
}

fn native_path(cwd: &Path) -> String {
    #[cfg(windows)]
    {
        return trim_trailing(&cwd.to_string_lossy().replace('/', "\\"), '\\');
    }
    #[cfg(not(windows))]
    {
        trim_trailing(&cwd.to_string_lossy(), '/')
    }
}

/// Marks the project entry as trusted; returns whether anything changed.
fn mark_claude_project(entry: &mut Value) -> bool {
    match entry.as_object_mut() {
        Some(object) => {
            if object.get("hasTrustDialogAccepted") == Some(&Value::Bool(true)) { false } else {
                object.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
                true
            }
        }
        None => {
            *entry = json!({ "hasTrustDialogAccepted": true });
            true
        }
    }
}

/// `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`) with `cwd` marked as a trusted project.
pub fn claude_with_trusted_project(text: &str, cwd: &Path) -> Result<Option<String>, String> {
    let source = text.trim_start_matches('\u{feff}');
    let mut root: Value = if source.trim().is_empty() { json!({}) } else {
        serde_json::from_str(source).map_err(|e| format!(".claude.json no es JSON válido: {e}"))?
    };
    let Some(object) = root.as_object_mut() else { return Err("la raíz de .claude.json no es un objeto".into()); };
    let projects = object.entry("projects").or_insert_with(|| Value::Object(Map::new()));
    if !projects.is_object() {
        return Err("`projects` en .claude.json no es un objeto".into());
    }
    let projects = projects.as_object_mut().expect("checked above");
    let key = claude_key(cwd);
    let wanted = comparable_key(&key);
    let existing: Vec<String> = projects.keys().filter(|candidate| comparable_key(candidate) == wanted).cloned().collect();
    let mut changed = false;
    for candidate in existing {
        if let Some(entry) = projects.get_mut(&candidate) {
            changed |= mark_claude_project(entry);
        }
    }
    if !projects.contains_key(&key) {
        projects.insert(key, json!({ "hasTrustDialogAccepted": true }));
        changed = true;
    }
    if !changed { return Ok(None); }
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(Some(out))
}

fn line_body(line: &str) -> &str {
    let without_newline = line.strip_suffix('\n').unwrap_or(line);
    without_newline.strip_suffix('\r').unwrap_or(without_newline)
}

fn line_ending(line: &str) -> &'static str {
    if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" }
}

fn newline_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn unescape_toml_basic(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => { out.push(other); }
            None => out.push('\\'),
        }
    }
    out
}

/// The project path of a `[projects.'...']` (or double-quoted) table header, if this is such a table.
fn parse_project_header(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with('[') || trimmed.starts_with("[[") { return None; }
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut close = None;
    for (index, c) in trimmed.char_indices().skip(1) {
        if let Some(q) = quote {
            if q == '"' && escaped { escaped = false; }
            else if q == '"' && c == '\\' { escaped = true; }
            else if c == q { quote = None; }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == ']' {
            close = Some(index);
            break;
        }
    }
    let close = close?;
    let rest = trimmed[close + 1..].trim_start();
    if !rest.is_empty() && !rest.starts_with('#') { return None; }
    let inner = trimmed[1..close].trim();
    let after_projects = inner.strip_prefix("projects")?;
    if !after_projects.is_empty() && !after_projects.starts_with(char::is_whitespace) && !after_projects.starts_with('.') { return None; }
    let rest = after_projects.trim_start();
    let key_part = rest.strip_prefix('.')?.trim_start();
    if key_part.starts_with('\'') {
        let end = key_part[1..].find('\'')? + 1;
        let tail = key_part[end + 1..].trim();
        if !tail.is_empty() { return None; }
        Some(key_part[1..end].to_string())
    } else if key_part.starts_with('"') {
        let mut escaped = false;
        let mut end = None;
        for (index, c) in key_part[1..].char_indices() {
            if escaped { escaped = false; continue; }
            if c == '\\' { escaped = true; continue; }
            if c == '"' { end = Some(index + 1); break; }
        }
        let end = end?;
        let tail = key_part[end + 1..].trim();
        if !tail.is_empty() { return None; }
        Some(unescape_toml_basic(&key_part[1..end]))
    } else {
        None
    }
}

fn toml_project_key(key: &str) -> String {
    if !key.contains('\'') && !key.chars().any(char::is_control) {
        format!("'{}'", key)
    } else {
        let mut escaped = String::new();
        for c in key.chars() {
            match c {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                c if c.is_control() => escaped.push_str(&format!("\\u{:04X}", c as u32)),
                c => escaped.push(c),
            }
        }
        format!("\"{}\"", escaped)
    }
}

fn is_trust_level_line(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("trust_level") else { return false; };
    rest.is_empty() || rest.starts_with('=') || rest.starts_with(char::is_whitespace) || rest.starts_with('#')
}

fn codex_key_matches(header_key: &str, target: &str) -> bool {
    if cfg!(windows) {
        trim_trailing(&header_key.replace('/', "\\"), '\\').to_lowercase() == target
    } else {
        header_key == target
    }
}

/// Codex's `config.toml` (under `$CODEX_HOME` or `~/.codex`) with `cwd` marked `trust_level = "trusted"`.
/// Codex keys new project paths in lowercase with native separators, and matches existing project keys
/// case-insensitively on Windows.
pub fn codex_with_trusted_project(text: &str, cwd: &Path) -> Result<Option<String>, String> {
    let native = native_path(cwd);
    let target = if cfg!(windows) { native.to_lowercase() } else { native };
    let mut lines: Vec<String> = if text.is_empty() { Vec::new() } else { text.split_inclusive('\n').map(str::to_string).collect() };
    let mut current_target = false;
    let mut target_header: Option<usize> = None;
    let mut target_trust: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        let body = line_body(line);
        let trimmed = body.trim_start();
        if trimmed.starts_with('[') {
            current_target = parse_project_header(trimmed).is_some_and(|key| codex_key_matches(&key, &target));
            if current_target && target_header.is_none() { target_header = Some(index); }
            continue;
        }
        if current_target && target_trust.is_none() && is_trust_level_line(trimmed) {
            target_trust = Some(index);
        }
    }
    if let Some(header) = target_header {
        let nl = newline_of(text);
        if let Some(index) = target_trust {
            let body = line_body(&lines[index]).trim();
            if body == "trust_level = \"trusted\"" { return Ok(None); }
            let ending = line_ending(&lines[index]);
            let indent: String = line_body(&lines[index]).chars().take_while(|c| c.is_whitespace()).collect();
            lines[index] = format!("{indent}trust_level = \"trusted\"{ending}");
        } else {
            if line_ending(&lines[header]).is_empty() { lines[header].push_str(nl); }
            lines.insert(header + 1, format!("trust_level = \"trusted\"{nl}"));
        }
        return Ok(Some(lines.concat()));
    }
    let nl = newline_of(text);
    let mut out = text.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') { out.push_str(nl); }
        if !out.ends_with(&format!("{nl}{nl}")) && !out.trim().is_empty() { out.push_str(nl); }
    }
    out.push_str(&format!("[projects.{}]{nl}trust_level = \"trusted\"{nl}", toml_project_key(&target)));
    Ok(Some(out))
}

/// Antigravity CLI's `settings.json` with `cwd` appended to `trustedWorkspaces`.
pub fn agy_with_trusted_workspace(text: &str, cwd: &Path) -> Result<Option<String>, String> {
    let source = text.trim_start_matches('\u{feff}');
    let mut root: Value = if source.trim().is_empty() { json!({}) } else {
        serde_json::from_str(source).map_err(|e| format!("settings.json de agy no es JSON válido: {e}"))?
    };
    let Some(object) = root.as_object_mut() else { return Err("la raíz de settings.json de agy no es un objeto".into()); };
    let target = native_path(cwd);
    let list = object.entry("trustedWorkspaces").or_insert_with(|| Value::Array(Vec::new()));
    match list {
        Value::Null => *list = Value::Array(vec![Value::String(target)]),
        Value::Array(items) => {
            if items.iter().any(|item| item.as_str() == Some(target.as_str())) { return Ok(None); }
            items.push(Value::String(target));
        }
        _ => return Err("`trustedWorkspaces` en settings.json de agy no es una lista".into()),
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(Some(out))
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?; }
    let file_name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| "ruta de configuración sin nombre".to_string())?;
    let tmp = path.with_file_name(format!(".{file_name}.aether-trust-{}.tmp", uuid::Uuid::new_v4()));
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        if let Ok(meta) = std::fs::metadata(path) { let _ = std::fs::set_permissions(&tmp, meta.permissions()); }
        Ok(())
    })();
    if let Err(error) = write {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("no se pudo escribir {}: {error}", path.display()));
    }
    let mut last = None;
    for attempt in 0..8 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last = Some(error);
                if attempt < 7 { std::thread::sleep(Duration::from_millis(15)); }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(format!("no se pudo reemplazar {}: {}", path.display(), last.map(|e| e.to_string()).unwrap_or_default()))
}

/// Records `cwd` as trusted in `program`'s own state before the host launches it. Returns whether a file changed.
/// Programs without a workspace-trust store (OpenCode) and unknown programs do nothing.
pub fn ensure_trusted(program: &str, cwd: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<bool, String> {
    if !matches!(program, PROGRAM_CLAUDE | PROGRAM_CODEX | PROGRAM_AGY) { return Ok(false); }
    let path = config_file(program, env).ok_or_else(|| format!("no se encontró la carpeta de configuración de {program}"))?;
    let _guard = WRITE_LOCK.lock().map_err(|_| "cerradura de confianza ocupada".to_string())?;
    let original = match std::fs::read(&path) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| format!("{} no es UTF-8", path.display()))?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("no se pudo leer {}: {error}", path.display())),
    };
    let text = original.as_deref().unwrap_or("");
    let updated = match program {
        PROGRAM_CLAUDE => claude_with_trusted_project(text, cwd)?,
        PROGRAM_CODEX => codex_with_trusted_project(text, cwd)?,
        PROGRAM_AGY => agy_with_trusted_workspace(text, cwd)?,
        _ => return Ok(false),
    };
    let Some(updated) = updated else { return Ok(false); };
    write_atomically(&path, updated.as_bytes())?;
    Ok(true)
}

fn clean_row(line: &str) -> String {
    line.trim_matches(|c: char| c.is_whitespace() || "│┃║╭╮╰╯─━".contains(c)).to_string()
}

fn is_trust_question(lower: &str) -> bool {
    lower.contains("trust this folder?")
        || lower.contains("do you trust the files in this folder?")
        || lower.contains("do you trust the contents of this project?")
        || lower.contains("is this a project you created or one you trust?")
}

fn is_footer(lower: &str) -> bool {
    lower.starts_with("enter ") || lower.starts_with("press ") || lower.starts_with("↑/↓") || lower.starts_with("↑↓")
}

fn strip_number(text: &str) -> &str {
    let trimmed = text.trim_start();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 { return trimmed; }
    let rest = &trimmed[digits..];
    if let Some(after) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
        if after.starts_with(char::is_whitespace) { return after.trim_start(); }
    }
    trimmed
}

/// `(selected, label)` for a menu row; selected markers are `❯`, `›`, `▶` or `>` followed by whitespace.
fn option_row(line: &str) -> (bool, &str) {
    let mut text = line.trim_start();
    let mut selected = false;
    for marker in ['❯', '›', '▶'] {
        if let Some(rest) = text.strip_prefix(marker) {
            selected = true;
            text = rest.trim_start();
            break;
        }
    }
    if !selected {
        if let Some(rest) = text.strip_prefix('>') {
            if rest.starts_with(char::is_whitespace) {
                selected = true;
                text = rest.trim_start();
            }
        }
    }
    (selected, strip_number(text))
}

fn accept_label(lower: &str) -> bool {
    let text = lower.trim();
    text.starts_with("yes")
        || text.starts_with("trust and continue")
        || text.starts_with("trust this folder")
        || text.starts_with("i trust this folder")
}

fn reject_label(lower: &str) -> bool {
    let text = lower.trim();
    text.starts_with("no")
        || text.starts_with("back to agent command center")
        || text.starts_with("exit, cancel")
        || text == "cancel"
}

/// When `rows` shows a workspace-trust menu waiting for an answer, how the host should accept it. The answer is
/// read from the selected row: Claude often defaults to "No, exit" (so Down then Enter), while Codex and Antigravity
/// default to their trusting option (Enter alone). `None` for any other screen, including ordinary permission
/// prompts and a composer.
pub fn prompt_reply(program: &str, rows: &[String]) -> Option<Reply> {
    if !matches!(program, PROGRAM_CLAUDE | PROGRAM_CODEX | PROGRAM_AGY | PROGRAM_OPENCODE) { return None; }
    let lines: Vec<String> = rows.iter().map(|row| clean_row(row)).filter(|row| !row.is_empty()).collect();
    let prompt = lines.iter().position(|row| is_trust_question(&row.to_lowercase()))?;
    let mut options: Vec<(bool, bool)> = Vec::new();
    let mut selected: Option<usize> = None;
    let mut accept: Option<usize> = None;
    for row in lines.iter().skip(prompt + 1).take(12) {
        let lower = row.to_lowercase();
        if is_footer(&lower) { break; }
        let (is_selected, label) = option_row(row);
        let label_lower = label.to_lowercase();
        let is_accept = accept_label(&label_lower);
        let is_reject = reject_label(&label_lower);
        if !is_accept && !is_reject { continue; }
        let index = options.len();
        options.push((is_selected, is_accept));
        if is_selected { selected = Some(index); }
        if is_accept && accept.is_none() { accept = Some(index); }
    }
    let accept_index = accept?;
    let selected_index = selected?;
    if options.get(selected_index).is_some_and(|(_, accepting)| *accepting) {
        return Some(Reply::default());
    }
    let delta = accept_index as isize - selected_index as isize;
    if delta.abs() > 8 { return None; }
    Some(if delta > 0 { Reply { up: 0, down: delta as u8 } } else { Reply { up: (-delta) as u8, down: 0 } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &[&str]) -> Vec<String> { text.iter().map(|line| (*line).to_string()).collect() }

    #[test]
    fn claude_trust_dialog_defaulting_to_no_moves_to_yes_then_enter() {
        let screen = rows(&[
            "─".repeat(40).as_str(),
            "  Trust this folder?",
            "  C:\\Users\\dev\\worktree",
            "  Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions",
            "  ❯ No, exit",
            "    Yes, I trust this folder",
            "  enter to confirm · esc to cancel",
        ]);
        assert_eq!(prompt_reply(PROGRAM_CLAUDE, &screen), Some(Reply { up: 0, down: 1 }));
    }

    #[test]
    fn old_claude_trust_dialog_with_yes_selected_takes_only_enter() {
        let screen = rows(&[
            "Do you trust the files in this folder?",
            "",
            "C:\\Users\\dev\\x",
            "",
            "Claude Code may read files in this folder.",
            "",
            "❯ 1. Yes, proceed",
            "  2. No, exit",
            "",
            "Enter to confirm · Esc to exit",
        ]);
        assert_eq!(prompt_reply(PROGRAM_CLAUDE, &screen), Some(Reply::default()));
        let mut swapped = screen.clone();
        swapped[6] = "  1. Yes, proceed".into();
        swapped[7] = "❯ 2. No, exit".into();
        assert_eq!(prompt_reply(PROGRAM_CLAUDE, &swapped), Some(Reply { up: 1, down: 0 }));
    }

    #[test]
    fn codex_and_agy_dialogs_default_to_trust_and_take_enter() {
        let codex = rows(&[
            "  Folder access",
            "  C:\\work\\mission",
            "  Trust this folder? Codex can read, edit, and run files here, subject to your permission settings. Folder settings",
            "  can run code automatically, even without a model request. Continue only if you trust these files. Your trust",
            "  decision will be saved.",
            "  › 1. Trust and continue",
            "    2. Back to Agent Command Center",
            "  enter continue · esc back · ctrl+c quit",
        ]);
        assert_eq!(prompt_reply(PROGRAM_CODEX, &codex), Some(Reply::default()));
        let agy = rows(&[
            "Accessing workspace:",
            "C:\\work\\mission",
            "Do you trust the contents of this project?",
            "Antigravity CLI requires permission to read, edit, and execute files here.",
            "> Yes, I trust this folder",
            "  No, exit",
            "  ↑/↓ Navigate · enter Confirm",
        ]);
        assert_eq!(prompt_reply(PROGRAM_AGY, &agy), Some(Reply { up: 0, down: 0 }));
        let mut agy_no = agy.clone();
        agy_no[4] = "  Yes, I trust this folder".into();
        agy_no[5] = "> No, exit".into();
        assert_eq!(prompt_reply(PROGRAM_AGY, &agy_no), Some(Reply { up: 1, down: 0 }));
    }

    #[test]
    fn ordinary_composers_and_permission_menus_are_not_trust_dialogs() {
        let composer = rows(&["❯ Try \"create a util\"", "? for shortcuts"]);
        for program in [PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_AGY, PROGRAM_OPENCODE] {
            assert_eq!(prompt_reply(program, &composer), None, "{program}");
        }
        let permission = rows(&["Allow this action?", "❯ 1. Yes", "  2. No"]);
        assert_eq!(prompt_reply(PROGRAM_CLAUDE, &permission), None);
        let question = rows(&["Trust this folder? Is that safe?", "Exactly the task text the agent wrote"]);
        assert_eq!(prompt_reply(PROGRAM_CLAUDE, &question), None);
    }

    #[test]
    fn claude_json_marks_the_exact_project_and_existing_aliases_without_duplicating() {
        let (cwd, exact) = if cfg!(windows) {
            (Path::new(r"C:\Users\dev\Mission One"), "C:/Users/dev/Mission One")
        } else {
            (Path::new("/home/dev/Mission One"), "/home/dev/Mission One")
        };
        let alias = format!("{exact}/");
        let other_case = exact.to_lowercase();
        let existing = json!({
            "other": 1,
            "projects": {
                (exact): { "hasTrustDialogAccepted": false, "allowedTools": [] },
                (&alias): { "hasTrustDialogAccepted": false },
                (&other_case): { "hasTrustDialogAccepted": false }
            }
        });
        let updated = claude_with_trusted_project(&existing.to_string(), cwd).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(parsed["other"], 1);
        let projects = parsed["projects"].as_object().unwrap();
        assert_eq!(projects.len(), 3, "no duplicate project key: {projects:?}");
        assert_eq!(projects[exact]["hasTrustDialogAccepted"], true);
        assert_eq!(projects[exact]["allowedTools"], json!([]));
        assert_eq!(projects[&alias]["hasTrustDialogAccepted"], true);
        // On Unix a differently cased path can be a separate project and must stay untrusted.
        assert_eq!(projects[&other_case]["hasTrustDialogAccepted"], cfg!(windows));
        assert_eq!(claude_with_trusted_project(&updated, cwd).unwrap(), None, "second run changes nothing");

        let fresh = claude_with_trusted_project("{}", Path::new("C:/Work/App")).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&fresh).unwrap();
        assert_eq!(parsed["projects"]["C:/Work/App"]["hasTrustDialogAccepted"], true);
    }

    #[test]
    fn codex_toml_appends_one_lowercase_project_section_and_updates_it_idempotently() {
        let cwd = Path::new("C:\\Users\\Dev\\Mission One");
        let old = "# keep me\nmodel = \"gpt\"\n";
        let updated = codex_with_trusted_project(old, cwd).unwrap().unwrap();
        assert!(updated.starts_with(old));
        let key = if cfg!(windows) { "c:\\users\\dev\\mission one" } else { "C:\\Users\\Dev\\Mission One" };
        assert!(updated.contains(&format!("[projects.'{}']", key)), "{updated}");
        assert!(updated.contains("trust_level = \"trusted\""), "{updated}");
        assert_eq!(codex_with_trusted_project(&updated, cwd).unwrap(), None, "second run changes nothing");

        let wrong = format!("[projects.'{}']\ntrust_level = \"untrusted\"\n", key);
        let fixed = codex_with_trusted_project(&wrong, cwd).unwrap().unwrap();
        assert_eq!(fixed.matches("[projects.").count(), 1, "{fixed}");
        assert!(fixed.contains("trust_level = \"trusted\""), "{fixed}");
        assert!(!fixed.contains("untrusted"), "{fixed}");

        let missing = format!("[projects.'{}']\napproval_mode = \"never\"\n", key);
        let inserted = codex_with_trusted_project(&missing, cwd).unwrap().unwrap();
        assert!(inserted.contains("trust_level = \"trusted\""), "{inserted}");
        assert!(inserted.contains("approval_mode = \"never\""), "{inserted}");

        // An older entry keeping the original case of the folder is updated instead of duplicated on Windows.
        #[cfg(windows)]
        {
            let other_case = "[projects.'C:\\Users\\Dev\\Mission One']\ntrust_level = \"untrusted\"\n";
            let fixed_other = codex_with_trusted_project(other_case, cwd).unwrap().unwrap();
            assert_eq!(fixed_other.matches("[projects.").count(), 1, "{fixed_other}");
            assert!(fixed_other.contains("trust_level = \"trusted\""), "{fixed_other}");
            assert_eq!(codex_with_trusted_project(&fixed_other, cwd).unwrap(), None);
        }
    }

    #[test]
    fn codex_toml_handles_double_quoted_and_escaped_keys_and_paths_with_apostrophes() {
        let written = codex_with_trusted_project("", Path::new("C:\\Users\\O'Brien\\App")).unwrap().unwrap();
        let key = if cfg!(windows) { "c:\\\\users\\\\o'brien\\\\app" } else { "C:\\\\Users\\\\O'Brien\\\\App" };
        assert!(written.contains(&format!("[projects.\"{key}\"]")), "{written}");
        let matching = codex_with_trusted_project(&written, Path::new("C:\\Users\\O'Brien\\App")).unwrap();
        assert_eq!(matching, None, "double-quoted section recognized idempotently");
        let old = "[projects.'C:\\Users\\O''Brien']\ntrust_level = \"untrusted\"\n";
        // A literal TOML key cannot contain an apostrophe; that malformed line is simply not our target section.
        let _ = codex_with_trusted_project(old, Path::new("C:\\Users\\Dev"));
    }

    #[test]
    fn agy_settings_appends_the_workspace_once_and_preserves_other_settings() {
        let cwd = Path::new("C:\\Users\\dev\\Mission One");
        let old = r#"{"model":"Gemini","permissions":{"allow":["x"]},"trustedWorkspaces":["C:\\Existing"]}"#;
        let updated = agy_with_trusted_workspace(old, cwd).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(parsed["model"], "Gemini");
        assert_eq!(parsed["permissions"]["allow"], json!(["x"]));
        let workspaces: Vec<&str> = parsed["trustedWorkspaces"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(workspaces, vec!["C:\\Existing", native_path(cwd).as_str()]);
        assert_eq!(agy_with_trusted_workspace(&updated, cwd).unwrap(), None);
        let created = agy_with_trusted_workspace("{}", Path::new("C:/Work")).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&created).unwrap();
        assert_eq!(parsed["trustedWorkspaces"], json!([native_path(Path::new("C:/Work"))]));
    }

    #[test]
    fn ensure_trusted_uses_program_specific_config_locations_and_leaves_opencode_alone() {
        let root = std::env::temp_dir().join(format!("aether-trust-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let cwd = root.join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        let home = root.join("home");
        let codex_home = root.join("codex-home");
        let claude_dir = root.join("claude-dir");
        let agy_brain = root.join("agy").join("brain");
        let env = |key: &str| -> Option<String> {
            match key {
                "USERPROFILE" | "HOME" => Some(home.to_string_lossy().into_owned()),
                "CODEX_HOME" => Some(codex_home.to_string_lossy().into_owned()),
                "CLAUDE_CONFIG_DIR" => Some(claude_dir.to_string_lossy().into_owned()),
                "AGENT_RADAR_AGY_DIR" => Some(agy_brain.to_string_lossy().into_owned()),
                _ => None,
            }
        };
        assert!(ensure_trusted(PROGRAM_CLAUDE, &cwd, &env).unwrap());
        let claude: Value = serde_json::from_str(&std::fs::read_to_string(claude_dir.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(claude["projects"][claude_key(&cwd)]["hasTrustDialogAccepted"], true);
        assert!(!ensure_trusted(PROGRAM_CLAUDE, &cwd, &env).unwrap(), "already trusted");

        assert!(ensure_trusted(PROGRAM_CODEX, &cwd, &env).unwrap());
        let codex = std::fs::read_to_string(codex_home.join("config.toml")).unwrap();
        assert!(codex.contains("trust_level = \"trusted\""), "{codex}");

        assert!(ensure_trusted(PROGRAM_AGY, &cwd, &env).unwrap());
        let agy: Value = serde_json::from_str(&std::fs::read_to_string(root.join("agy").join("settings.json")).unwrap()).unwrap();
        assert!(agy["trustedWorkspaces"].as_array().unwrap().iter().any(|v| v.as_str() == Some(native_path(&cwd).as_str())));

        assert!(!ensure_trusted(PROGRAM_OPENCODE, &cwd, &env).unwrap());
        assert!(!root.join("home").exists(), "nothing created under an untouched default home");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
