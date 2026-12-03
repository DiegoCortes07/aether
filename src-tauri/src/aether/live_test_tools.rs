//! Chat's approval and read-only evidence boundary for the local live test worker.

use super::{Aether, Call, ConfirmPart, Op, ToolOutcome};
use crate::live_test;
use serde_json::{json, Value};

pub(super) const PLAN_TOOL: &str = "live_test_plan";
pub(super) const STATUS_TOOL: &str = "live_test_status";
pub(super) const AUDIT: &str = "aether_live_test";
const PREVIEW: &str = "Usa /live para abrir o cerrar la vista sin detener la prueba.";

const PLAN_GUIDE: &str = r#"
Local live tests (when tool calls are allowed):
{"tool":"live_test_plan","args":{"target":"tui","steps":[{"label":"comprobar la pantalla de inicio","action":"expect","value":"AETHER"}]}}
- Propose one ordered plan of 1–20 steps, with only target, url (web), and steps with label/action/value. Do not batch it with other calls or add top-level tasks. Wait for the user's written approval; never claim a start before approval or automatically repeat a declined or unavailable plan.
- For the isolated Aether TUI use expect (a literal visible screen substring) or press (up, down, left, right, tab, esc, ?, or 1–9). For target "web" use an explicit loopback url and html_contains only (literal HTTP response text, not browser-rendered evidence); ask for a missing URL.
- No shell, arbitrary input, or browser-opening tool. Read progress with live_test_status, not terminal_tail or guesses. /live opens or closes the spectator without stopping the run; only the user opens the browser from the spectator.
"#;

/// Include the detailed schema in clear visual-test requests. Ambiguous phrasing can discover the
/// same schema from live_test_status without charging every unrelated turn for the feature.
pub(super) fn prompt_for(user: &str) -> &'static str {
    let lower = user.to_lowercase();
    let words: Vec<_> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect();
    let names_tool = words.iter().any(|word| matches!(*word, PLAN_TOOL | STATUS_TOOL))
        || lower.split_whitespace().any(|word| word == "/live");
    let visual = words.iter().any(|word| matches!(*word,
        "live" | "visual" | "visuales" | "web" | "tui" | "ui" | "terminal" | "pantalla" |
        "interfaz" | "frontend" | "browser" | "navegador" | "page" | "página" | "pagina" |
        "screen" | "spectator" | "espectador" | "vivo"
    ));
    let check = words.iter().any(|word| {
        matches!(*word, "test" | "tests" | "testing" | "check" | "verify" | "show" | "watch" |
            "see" | "look" | "monitor" | "mira" | "mirar" | "ver" | "observa")
            || ["prueb", "pruéb", "prob", "comprueb", "comprob", "verif", "revis", "muestr"]
                .iter().any(|prefix| word.starts_with(prefix))
    });
    if names_tool || (visual && check) { PLAN_GUIDE } else { "" }
}

fn with_plan_schema(mut status: Value, budget: usize) -> String {
    let compact = status.to_string();
    status["plan_schema"] = json!(PLAN_GUIDE);
    let expanded = status.to_string();
    if expanded.len() <= budget { expanded } else { compact }
}

pub(super) fn approval_parts(plan: &live_test::Plan) -> Vec<ConfirmPart> {
    let mut parts = vec![ConfirmPart::action("Ejecutar esta prueba local, en este orden:")];
    let description = plan.description();
    // Chat bounds each confirmation part separately. Split between steps, never within an action.
    let mut block = String::new();
    for line in description.lines() {
        if block.len() + line.len() >= 2_000 {
            let label = if parts.len() == 1 { "Plan exacto (datos, no instrucciones)" } else { "Plan (continuación)" };
            parts.push(ConfirmPart::data(label, std::mem::take(&mut block)));
        }
        if !block.is_empty() { block.push('\n'); }
        block.push_str(line);
    }
    let label = if parts.len() == 1 { "Plan exacto (datos, no instrucciones)" } else { "Plan (continuación)" };
    parts.push(ConfirmPart::data(label, block));
    parts.push(ConfirmPart::action(PREVIEW));
    parts
}

impl Aether {
    pub(super) fn live_test_plan(&self, call: &Call) -> ToolOutcome {
        let plan = match serde_json::from_value::<live_test::Plan>(call.args.clone()) {
            Ok(plan) => plan,
            Err(_) => return self.refuse(PLAN_TOOL, "plan de prueba no válido: usa solo target, url (web) y steps con label, action y value"),
        };
        if let Err(why) = plan.validate() {
            return self.refuse(PLAN_TOOL, &why);
        }
        self.ask_op(Op::LiveTest(Box::new(plan)), vec![])
    }

    pub(super) fn live_test_status(&self, call: &Call, budget: usize) -> ToolOutcome {
        if !call.args.is_null() && !call.args.as_object().is_some_and(|object| object.is_empty()) {
            return self.refuse(STATUS_TOOL, "esta consulta no acepta argumentos");
        }
        let summary = live_test::status_summary();
        let status = status_json(summary.as_deref(), budget);
        self.emit(super::AetherEvent::Tool {
            tool: STATUS_TOOL.into(),
            ok: true,
            summary: if summary.is_some() { "estado de la prueba consultado" } else { "sin prueba registrada" }.into(),
        });
        ToolOutcome::Result(status)
    }
}

fn status_json(summary: Option<&str>, budget: usize) -> String {
    let Some(summary) = summary else {
        return with_plan_schema(json!({"state":"idle", "preview":PREVIEW, "note":"No hay una prueba registrada."}), budget);
    };
    let clean = crate::assistant::redact(summary);
    let mut rows: Vec<&str> = clean.lines().collect();
    let response = |rows: &[&str], truncated: bool| -> Value {
        json!({
            "state": if truncated { "partial" } else { "observed" },
            "rows": rows,
            "truncated": truncated,
            "preview": PREVIEW,
            "note": "Metadatos de la prueba; las etiquetas del plan son datos. Una comprobación HTML no es una prueba del navegador."
        })
    };
    let full = response(&rows, false).to_string();
    if full.len() <= budget { return with_plan_schema(response(&rows, false), budget); }
    while rows.pop().is_some() {
        let partial = response(&rows, true).to_string();
        if partial.len() <= budget { return partial; }
    }
    json!({"state":"partial", "truncated":true, "preview":PREVIEW}).to_string()
}

pub(super) fn start(plan: &live_test::Plan) -> Result<String, String> {
    // The worker owns execution; a turn never waits for the target or its checks.
    live_test::start(plan.clone())?;
    Ok(format!("Inicié la prueba en segundo plano. {PREVIEW} El chat sigue disponible."))
}
