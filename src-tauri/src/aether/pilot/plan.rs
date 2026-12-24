//! A program of the user's own subscription (Antigravity, OpenCode, Claude Code, Codex) as the brain of the desktop loop.
//!
//! Each step is one whole request through that program, with the pictures attached and without tools, the same way the chat
//! uses it. It is slower than a direct API, but it spends the plan the user already pays and needs no key.
use crate::aether::images::ImageInput;
use crate::assistant::{Limits, Provider};
use aether_desktop::driver::{Brain, Reply, Role, Trouble, Turn};
use aether_desktop::Grid;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

const IMAGE: (u32, u32, u8) = (1280, 800, 75);
/// A step that takes longer than this is not control in real time any more.
const PATIENCE: Duration = Duration::from_secs(60);

pub(super) struct PlanBrain { engine: &'static str, provider: Arc<dyn Provider> }

impl PlanBrain {
    /// `provider` already asks for the model of this work.
    pub(super) fn new(engine: &'static str, provider: Arc<dyn Provider>) -> Self { Self { engine, provider } }
}

/// Claude, GPT and DeepSeek answer in pixels of the picture, whoever serves them; the rest were trained with a 0-1000 grid.
fn grid(engine: &str, model: &str) -> Grid {
    if matches!(engine, "claude" | "openai") || ["claude", "gpt", "deepseek"].iter().any(|family| model.contains(family)) { Grid::Pixels } else { Grid::Thousand }
}

/// These programs take one message, not a conversation: everything goes in it, with the pictures the points still refer to.
fn message(system: &str, turns: &[Turn]) -> (String, Vec<ImageInput>) {
    let first = turns.iter().rposition(Turn::whole).unwrap_or(0);
    let (mut text, mut images) = (format!("{system}\n\nThis is the task until now, oldest first. Answer only what comes next.\n"), Vec::new());
    for (i, turn) in turns.iter().enumerate() {
        text.push_str(match turn.role { Role::User => "\n[desktop]\n", Role::Model => "\n[you]\n" });
        text.push_str(&turn.text);
        match &turn.image {
            Some(jpeg) if i >= first => {
                images.push(ImageInput { media_type: "image/jpeg", bytes: jpeg.to_vec() });
                text.push_str(&format!("\n[attached picture {}]", images.len()));
            }
            Some(_) => text.push_str("\n[older frame]"),
            None => {}
        }
        text.push('\n');
    }
    text.push_str("\n[you]\n");
    (text, images)
}

impl Brain for PlanBrain {
    fn name(&self) -> String { format!("{} / {}", self.engine, self.provider.model()) }
    fn grid(&self) -> Grid { grid(self.engine, &self.provider.model()) }
    fn image(&self) -> (u32, u32, u8) { IMAGE }
    fn reply(&self, system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble> {
        let (text, images) = message(system, turns);
        let limits = Limits { timeout: PATIENCE, ..Limits::from_env() };
        match self.provider.run_streaming_with_images(&text, &images, cut, &limits, &mut |delta| on_text(delta)) {
            Ok(reply) => {
                let usage = reply.usage.unwrap_or_default();
                Ok(Reply { text: reply.response, input_tokens: usage.input.unwrap_or(0), output_tokens: usage.output.unwrap_or(0) })
            }
            Err(error) => Err(Trouble { code: error.code.to_owned(), message: error.message }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(role: Role, text: &str, image: Option<u8>) -> Turn { Turn { role, text: text.into(), image: image.map(|byte| Arc::new(vec![byte])) } }

    #[test]
    fn everything_goes_in_one_message_with_only_the_pictures_that_still_count() {
        let turns = [
            turn(Role::User, "goal: abre la calculadora\nimage: monitor 0 now", Some(1)),
            turn(Role::Model, "open calculadora", None),
            turn(Role::User, "did: open calculadora\nimage: monitor 0 now", Some(2)),
            turn(Role::User, "zoom 1 1 5 5: image: what you asked to see", Some(3)),
        ];
        let (text, images) = message("RULES", &turns);
        assert_eq!(images.iter().map(|i| i.bytes[0]).collect::<Vec<_>>(), [2, 3], "the points refer to the last whole one");
        assert!(text.starts_with("RULES") && text.ends_with("[you]\n"));
        let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}: {text}"));
        assert!(at("goal: abre") < at("[older frame]") && at("[older frame]") < at("\n[you]\nopen calculadora"));
        assert!(at("[attached picture 1]") < at("zoom 1 1") && at("zoom 1 1") < at("[attached picture 2]"));
    }

    #[test]
    fn the_grid_is_the_models_whoever_serves_it() {
        for (engine, model, wanted) in [
            ("claude", "claude-haiku-5-5", Grid::Pixels), ("openai", "default", Grid::Pixels), ("agy", "claude-opus-5-5-high", Grid::Pixels), ("opencode", "opencode/gpt-6.1", Grid::Pixels), ("opencode", "opencode-go/deepseek-v4.1-flash", Grid::Pixels),
            ("agy", "gemini-4-neon-high", Grid::Thousand),
        ] { assert_eq!(grid(engine, model), wanted, "{engine} {model}"); }
    }
}
