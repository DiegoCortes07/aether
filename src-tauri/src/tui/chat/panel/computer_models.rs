//! Local shortcuts to normal provider/model selection, not a separate runtime or permission.
use super::{Panel, BUSY_NOTE};
use crate::aether::mcp_rpc::supports_screenshot;
use crate::assistant::{models, registry};

const USAGE: &str = "Use /computer models or /computer model <key>.";

struct Route {
    key: &'static str,
    engine: &'static str,
    model: &'static str,
}

// See docs/computer-use-modelos.md for vendor references and maintenance checks.
const ROUTES: &[Route] = &[
    Route { key: "flash", engine: "deepseek", model: "deepseek-flash" },
    Route { key: "opus", engine: "anthropic-api", model: "claude-opus-5-5" },
    Route { key: "astra", engine: "openai-api", model: "gpt-6.3-astra" },
];

fn selectable() -> impl Iterator<Item = &'static Route> {
    ROUTES.iter().filter(|route| {
        registry::get(route.engine).is_some_and(|info| info.native)
            && models::is_seeded(route.engine, route.model)
    })
}

impl Panel {
    pub(super) fn computer_model_command(&mut self, arg: &str) {
        let Some(backend) = &self._backend else {
            self.note = Some("Computer Use requires a local Aether session.".into());
            return;
        };
        let mut words = arg.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("models"), None, None) => {
                // Reuse the header snapshot, including chat overrides, without a credential lookup.
                let current = self.engine_label().unwrap_or_else(|| "unknown".into());
                let mut lines = vec![format!("Effective: {current}"), USAGE.into()];
                for Route { key, engine, model } in selectable() {
                    let input = if supports_screenshot(engine, model) { "AX + screenshots" } else { "AX only" };
                    lines.push(format!("{key}: {engine} / {model} · {input}"));
                }
                lines.push("AX = accessibility tree. Screenshots require explicit permission.".into());
                lines.push("Documented routes; account availability not checked.".into());
                lines.push("Selection saves the chat default across sessions and ends Computer Use. Reauthorize separately.".into());
                self.note = None;
                self.print(("Computer Use · models".into(), lines.join("\n")));
            }
            (Some("model"), Some(key), None) => {
                let Some(route) = selectable().find(|route| route.key == key) else {
                    self.note = Some(USAGE.into());
                    return;
                };
                if self.busy() {
                    self.note = Some(BUSY_NOTE.into());
                } else if self.plan_mode() || backend.aether.plan_mode() || self.question_waits() {
                    self.note = Some("Exit plan mode and resolve pending questions first.".into());
                } else if self.set_provider_model(route.engine, route.model) {
                    // The picker clears the chat override, which also revokes the preview and lease.
                    let saved = self.note.take().unwrap_or_default();
                    self.note = Some(format!("Chat default saved; reauthorize Computer Use. {saved}"));
                }
            }
            _ => self.note = Some(USAGE.into()),
        }
    }
}
