//! `/budget` (C3 T3), on the panel's side: consumption today and this week, and the caps. Every change goes through
//! `Memory::budget_set` / `budget_clear`, which audit it in the same step; the user typed it, so it applies at once.
//!
//! - `/budget` shows what the last 24 h and the last 7 days used (global, the selected session's project and its
//!   mission when the folder is a mission worktree), then every cap with its level and percent.
//! - `/budget set <global|project|mission|mission-tokens> <valor> [--project <ruta>|--mission <id>]`.
//! - `/budget clear <global|project|mission|mission-tokens> [--project <ruta>|--mission <id>]`.
use super::{commands, Panel};
use crate::persistence::budgets::{BudgetCheck, BudgetKind, Level, DAY_MS};
use crate::persistence::usage_ledger::{LedgerScope, Totals};
use crate::persistence::Memory;
use std::sync::Arc;

const NO_MEMORY: &str = "La memoria de AETHER no está disponible: /budget no puede leer ni guardar los topes.";
const WEEK_MS: u64 = 7 * DAY_MS;
/// Caps listed at once; the rest are counted.
const MAX_CAP_LINES: usize = 20;

/// Where a cap applies when the line names it with a flag.
enum Target {
    Selected,
    Project(String),
    Mission(String),
}

enum Parsed {
    Show,
    Set(BudgetKind, f64, Target, String),
    Clear(BudgetKind, Target, String),
}

fn kind_of(word: &str) -> Option<BudgetKind> {
    Some(match word {
        "global" => BudgetKind::GlobalDailyUsd,
        "project" => BudgetKind::ProjectDailyUsd,
        "mission" => BudgetKind::MissionMaxUsd,
        "mission-tokens" => BudgetKind::MissionMaxTokens,
        _ => return None,
    })
}

fn is_tokens(kind: BudgetKind) -> bool { kind == BudgetKind::MissionMaxTokens }

/// A positive finite number; whole for token caps. Anything else is not a cap.
fn value_of(kind: BudgetKind, text: &str) -> Option<f64> {
    let v: f64 = text.parse().ok()?;
    (v.is_finite() && v > 0.0 && (!is_tokens(kind) || v.fract() == 0.0)).then_some(v)
}

/// The words of the line, and the flag that ends it (`--project <ruta>` may hold spaces; `--mission <id>` is one word).
fn parse(arg: &str) -> Option<Parsed> {
    let flag = ["--project", "--mission"].into_iter().filter_map(|f| arg.find(f).map(|at| (at, f))).min();
    let (head, target) = match flag {
        None => (arg.trim(), Target::Selected),
        Some((at, name)) => {
            let value = arg[at + name.len()..].trim().trim_matches('"').trim();
            if value.is_empty() || (name == "--mission" && value.contains(char::is_whitespace)) || value.starts_with("--") { return None; }
            // A project is saved by where the folder really is, the way the ledger and /autonomy look it up.
            let target = if name == "--project" { Target::Project(real(value)) } else { Target::Mission(value.to_owned()) };
            (arg[..at].trim(), target)
        }
    };
    let fits = |kind: BudgetKind| match (&target, kind) {
        (Target::Selected, _) | (Target::Project(_), BudgetKind::ProjectDailyUsd) => true,
        (Target::Mission(_), BudgetKind::MissionMaxUsd | BudgetKind::MissionMaxTokens) => true,
        _ => false,
    };
    let origin = format!("/budget {}", arg.trim());
    let words: Vec<&str> = head.split_whitespace().collect();
    match words.as_slice() {
        [] if matches!(target, Target::Selected) => Some(Parsed::Show),
        ["set", kind, value] => {
            let kind = kind_of(kind).filter(|k| fits(*k))?;
            Some(Parsed::Set(kind, value_of(kind, value)?, target, origin))
        }
        ["clear", kind] => {
            let kind = kind_of(kind).filter(|k| fits(*k))?;
            Some(Parsed::Clear(kind, target, origin))
        }
        _ => None,
    }
}

fn real(folder: &str) -> String {
    crate::aether::workspace::real_path(std::path::Path::new(folder)).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| folder.to_owned())
}

fn usd(v: f64) -> String { format!("US${v:.2}") }

/// «tokens 1200 (entrada 1000, caché 400, salida 200) · cache hit 40 % · costo: US$0.50»; «sin datos de uso» without rows.
fn usage_line(t: &Totals) -> String {
    if t.rows == 0 { return "sin datos de uso".to_owned(); }
    let hit = t.cache_hit_pct().map_or("sin datos".to_owned(), |p| format!("{p} %"));
    let cost = t.cost_words().unwrap_or_else(|| "sin datos".to_owned());
    format!("tokens {} (entrada {}, caché {}, salida {}) · cache hit {hit} · costo: {cost}", t.tokens(), t.input, t.cached, t.output)
}

fn level_word(level: Level) -> &'static str {
    match level { Level::Ok => "ok", Level::Warning => "aviso", Level::Exceeded => "agotado" }
}

fn scope_label(kind: BudgetKind, key: &str) -> String {
    let key = key.replace('\\', "/");
    match kind {
        BudgetKind::GlobalDailyUsd => "global (24 h)".to_owned(),
        BudgetKind::ProjectDailyUsd => format!("proyecto {key} (24 h)"),
        BudgetKind::MissionMaxUsd => format!("misión {key} (USD en total)"),
        BudgetKind::MissionMaxTokens => format!("misión {key} (tokens en total)"),
    }
}

fn cap_text(kind: BudgetKind, cap: f64) -> String {
    if is_tokens(kind) { format!("{} tokens", cap as u64) } else { usd(cap) }
}

fn cap_line(c: &BudgetCheck) -> String {
    let used = match c.spent {
        None => "sin datos de costo".to_owned(),
        Some(s) => {
            let pct = (s / c.cap * 100.0).floor() as u64;
            format!("{}{} ({pct} %)", if c.lower_bound { "al menos " } else { "" }, cap_text(c.kind, s))
        }
    };
    format!("  {}: tope {}, usado {used} — {}", scope_label(c.kind, &c.scope_key), cap_text(c.kind, c.cap), level_word(c.level))
}

impl Panel {
    pub(super) fn budget_command(&mut self, arg: &str, session: Option<&str>) {
        let Some(parsed) = parse(arg) else {
            self.note = Some(commands::direct::usage_note("budget"));
            return;
        };
        let Some(memory) = self.engine.as_ref().and_then(|e| e.live_memory()) else {
            self.note = Some(NO_MEMORY.to_owned());
            return;
        };
        let folder = session.and_then(|row| self.engine.as_ref().and_then(|e| e.session_folder(row)));
        match parsed {
            Parsed::Show => {
                self.note = None;
                let body = Self::budget_table(&memory, folder.as_deref());
                self.print(("Presupuesto".to_owned(), body));
            }
            Parsed::Set(kind, cap, target, origin) => {
                self.note = Some(match Self::budget_key(&memory, kind, target, folder.as_deref()) {
                    Err(why) => why,
                    Ok(key) => match memory.budget_set(kind, key.as_deref(), cap, &origin, crate::collector::now_ms()) {
                        Ok(()) => format!("Tope fijado: {} → {}; se aplica ya.", scope_label(kind, key.as_deref().unwrap_or("")), cap_text(kind, cap)),
                        Err(why) => why,
                    },
                });
            }
            Parsed::Clear(kind, target, origin) => {
                self.note = Some(match Self::budget_key(&memory, kind, target, folder.as_deref()) {
                    Err(why) => why,
                    Ok(key) => {
                        let label = scope_label(kind, key.as_deref().unwrap_or(""));
                        match memory.budget_clear(kind, key.as_deref(), &origin, crate::collector::now_ms()) {
                            Ok(true) => format!("Tope quitado: {label}."),
                            Ok(false) => format!("No había tope para {label}: no cambié nada."),
                            Err(why) => why,
                        }
                    }
                });
            }
        }
    }

    /// The scope key of a cap: the one the line named, else the selected session's project or mission. A scope that
    /// cannot be told is refused in words, never guessed.
    fn budget_key(memory: &Arc<Memory>, kind: BudgetKind, target: Target, folder: Option<&str>) -> Result<Option<String>, String> {
        match (kind, target) {
            (BudgetKind::GlobalDailyUsd, _) => Ok(None),
            (BudgetKind::ProjectDailyUsd, Target::Project(path)) => Ok(Some(path)),
            (BudgetKind::ProjectDailyUsd, _) => folder.map(|f| Some(real(f)))
                .ok_or_else(|| "No sé de qué proyecto hablas: selecciona una sesión con carpeta en Radar o añade --project <ruta>.".to_owned()),
            (_, Target::Mission(id)) => Ok(Some(id)),
            _ => folder.and_then(|f| memory.mission_for_folder(f)).map(Some)
                .ok_or_else(|| "No sé de qué misión hablas: la sesión seleccionada no está en el worktree de una misión; añade --mission <id>.".to_owned()),
        }
    }

    /// The text of bare `/budget`: today and this week per scope, then every cap in force.
    fn budget_table(memory: &Memory, folder: Option<&str>) -> String {
        let now = crate::collector::now_ms();
        let mut scopes = vec![("Global".to_owned(), LedgerScope::Global)];
        let mut lines = vec!["Consumo (hoy = últimas 24 h; semana = últimos 7 días)".to_owned()];
        match folder {
            None => lines.push("Proyecto: sin sesión con carpeta seleccionada (solo se muestra el consumo global)".to_owned()),
            Some(f) => {
                let project = real(f).replace('\\', "/");
                scopes.push((format!("Proyecto {project}"), LedgerScope::Project(project)));
                if let Some(id) = memory.mission_for_folder(f) { scopes.push((format!("Misión {id}"), LedgerScope::Mission(id))); }
            }
        }
        for (name, scope) in &scopes {
            lines.push(name.clone());
            for (label, span) in [("hoy", DAY_MS), ("semana", WEEK_MS)] {
                let line = memory.usage_totals(scope, now.saturating_sub(span)).map_or_else(|why| why, |t| usage_line(&t));
                lines.push(format!("  {label:<7}{line}"));
            }
        }
        match memory.budget_overview(now) {
            Err(why) => lines.push(why),
            Ok(checks) if checks.is_empty() => lines.push("Topes: ninguno. Fija uno con /budget set global 10, /budget set project 5, /budget set mission 2.50 o /budget set mission-tokens 200000.".to_owned()),
            Ok(checks) => {
                lines.push("Topes en vigor:".to_owned());
                lines.extend(checks.iter().take(MAX_CAP_LINES).map(cap_line));
                if checks.len() > MAX_CAP_LINES { lines.push(format!("  … y {} más", checks.len() - MAX_CAP_LINES)); }
            }
        }
        lines.join("\n")
    }
}
