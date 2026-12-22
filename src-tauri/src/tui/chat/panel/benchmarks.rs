//! `/benchmarks`: compares the measured answers (`persistence::response_benchmarks`) by model, agent or provider. It reads and
//! prints; nothing here changes or resets a measurement.
//!
//! `/benchmarks [modelos|agentes|proveedores] [24h|7d|30d|todo] [filtro]`, in any order; the last 30 days by model when nothing
//! is said. The filter is a piece of the name of a model, agent, engine, provider, effort, project or mission.
use super::{commands, Panel};
use crate::persistence::response_benchmarks::{compare, By, Outcome, ResponseRow};
use crate::persistence::Memory;
use crate::tui::chat::benchmark_card::BenchmarkCard;
use std::collections::HashMap;

const NO_MEMORY: &str = "La memoria de AETHER no está disponible: /benchmarks no puede leer las mediciones.";
const HOUR_MS: u64 = 3_600_000;

struct Query { by: By, window: Option<(u64, String)>, filter: String }

fn window(word: &str) -> Option<(u64, String)> {
    let word = if word == "hoy" { "24h" } else { word };
    let count: u64 = word.get(..word.len().checked_sub(1)?)?.parse().ok().filter(|n| (1..=9_999).contains(n))?;
    match word.as_bytes().last()? {
        b'h' => Some((count * HOUR_MS, if count == 1 { "última hora".into() } else { format!("últimas {count} h") })),
        b'd' => Some((count * 24 * HOUR_MS, if count == 1 { "último día".into() } else { format!("últimos {count} días") })),
        _ => None,
    }
}

/// `None` when the line starts with a dash: there are no flags, and a filter that matches nothing would hide the mistake.
fn parse(arg: &str) -> Option<Query> {
    let mut query = Query { by: By::Model, window: window("30d"), filter: String::new() };
    for word in arg.to_lowercase().split_whitespace() {
        match word {
            _ if word.starts_with('-') => return None,
            "modelos" | "modelo" => query.by = By::Model,
            "agentes" | "agente" => query.by = By::Program,
            "proveedores" | "proveedor" => query.by = By::Provider,
            "todo" => query.window = None,
            _ => match window(word) {
                Some(w) => query.window = Some(w),
                None => { if !query.filter.is_empty() { query.filter.push(' '); } query.filter.push_str(word); }
            },
        }
    }
    Some(query)
}

/// How a person calls a program or a provider; a model keeps its own name.
fn name(id: &str) -> &str {
    match id {
        "aether" => "AETHER", "claude-code" => "Claude Code", "codex" => "Codex", "gentle-shell" => "Gentle Shell", "opencode" => "OpenCode",
        "antigravity" => "Antigravity", "deepseek" => "DeepSeek", "anthropic" => "Anthropic", "openai" => "OpenAI", "google" => "Google",
        "" => "sin nombre", other => other,
    }
}

fn matches(row: &ResponseRow, filter: &str, missions: &HashMap<String, String>) -> bool {
    let slug = row.mission_id.as_ref().and_then(|id| missions.get(id));
    [Some(&row.model), Some(&row.program), Some(&row.provider), row.engine.as_ref(), row.effort.as_ref(), row.project_key.as_ref(), row.mission_id.as_ref(), slug]
        .into_iter().flatten().any(|field| field.to_lowercase().contains(filter))
        || [&row.program, &row.provider].into_iter().any(|id| name(id).to_lowercase().contains(filter))
}

impl Panel {
    pub(super) fn benchmarks_command(&mut self, arg: &str) {
        let Some(query) = parse(arg) else {
            self.note = Some(commands::direct::usage_note("benchmarks"));
            return;
        };
        let Some(memory) = self.engine.as_ref().and_then(|e| e.live_memory()) else {
            self.note = Some(NO_MEMORY.to_owned());
            return;
        };
        match benchmarks(&memory, &query, crate::collector::now_ms()) {
            Ok(card) => { self.note = None; self.print_benchmarks(card); }
            Err(why) => self.note = Some(why),
        }
    }
}

fn benchmarks(memory: &Memory, query: &Query, now: u64) -> Result<BenchmarkCard, String> {
    let mut rows = memory.benchmark_rows(query.window.as_ref().map_or(0, |(ms, _)| now.saturating_sub(*ms)))?;
    if !query.filter.is_empty() {
        let missions: HashMap<String, String> = memory.mission_briefs().into_iter().map(|b| (b.id, b.slug)).collect();
        rows.retain(|r| matches(r, &query.filter, &missions));
    }
    let when = query.window.as_ref().map_or("desde el principio", |(_, label)| label.as_str());
    let about = if query.filter.is_empty() { String::new() } else { format!(" con «{}»", query.filter) };
    if rows.is_empty() {
        return Err(format!("Sin respuestas medidas{about} ({when}). AETHER mide cada respuesta del chat y de los agentes desde esta versión."));
    }
    let mut groups = compare(&rows, query.by);
    for g in &mut groups { g.label = name(&g.label).to_owned(); }
    let what = match query.by { By::Model => "modelo", By::Program => "agente", By::Provider => "proveedor" };
    let cancelled = rows.iter().filter(|r| r.outcome == Outcome::Cancelled).count();
    let mut title = format!("Benchmarks por {what}{about} · {when} · {}", if rows.len() == 1 { "1 respuesta".into() } else { format!("{} respuestas", rows.len()) });
    if cancelled > 0 { title.push_str(&format!(" ({cancelled} sin terminar)")); }
    Ok(BenchmarkCard { title, what, groups })
}
