//! Visual identity of the terminal (T11; S19): agent mascots and brand colours, state glyphs, and the few shared
//! style constants. Render layer only: nothing here changes the text the models produce.
//!
//! Agent key. No second classification is invented: the desktop picks the mascot and hue from the session's agent
//! (`AGENTS` ids claude/codex/opencode/agy/deepseek, ui/app.js:5-11) and lets the source override it, `identityHue`
//! (:295) and the «GENTLE AI» label (:1134, :2593): `source == "gentle-shell"` wears the Gentle Shell rose, any other
//! source keeps the agent's colour. `identity_of(agent, source)` does exactly that with the strings `session_rows`
//! already carries (`SessionRow.agent` is the serialized `Agent`, `SessionRow.source` the event source).
//! The aliases `gemini` (agy) and `openai` (codex) are provider names (the provider modal lists `openai`, `agy`).
//!
//! Choices left open by S19: borders are `Rgb(70, 75, 90)` (consistent with the Rgb selection background and the
//! brand colours, subtler than DarkGray on dark themes); tool names are Magenta (Cyan already means «ejecutando
//! herramienta» and titles). `>` is Cyan plus BOLD (the usual «bright cyan» of a 16-colour terminal).
//!
//! Colours are `Color::Rgb`. crossterm writes them as 24-bit SGR sequences and never down-samples: a terminal
//! without truecolor (legacy 16-colour console) approximates or ignores them by itself, so text stays readable
//! (every colour sits next to the word it decorates) but brand hues may degrade. No detection is added.
//!
//! Width. Several glyphs are two cells wide (🌹 🐋 🤖 ⚡ ⏳); ratatui measures with `unicode-width`, leaves the cell after
//! a wide glyph empty and never splits one at a panel edge, so panels stay aligned. ✳ ✦ ⬡ ⚙ ● ○ ✕ are one cell.
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType};

#[cfg(test)]
mod tests;

/// Mascot and brand colour of one agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) icon: &'static str,
    pub(super) color: Color,
}

pub(super) const BORDER: Color = Color::Rgb(70, 75, 90);
pub(super) const SELECTED_BG: Color = Color::Rgb(30, 38, 52);
pub(super) const TIME: Color = Color::DarkGray;
/// The provider `auto` has no brand.
pub(super) const NEUTRAL: Color = Color::Gray;
/// Quota levels (the desktop's dark `--amber` and `--red`, ui/app.css): 70 % and 90 % used.
pub(super) const AMBER: Color = Color::Rgb(240, 180, 76);
pub(super) const RED: Color = Color::Rgb(255, 138, 128);

const GENTLE_SHELL: &str = "gentle-shell";

/// The identity of an agent or provider key; anything unknown is the cyan robot.
pub(super) fn identity(key: &str) -> Identity {
    let (icon, color) = match key {
        GENTLE_SHELL => ("🌹", Color::Rgb(255, 46, 136)),
        "claude" => ("✳", Color::Rgb(244, 140, 95)),
        "agy" | "gemini" => ("✦", Color::Rgb(188, 150, 255)),
        "codex" | "openai" => ("⬡", Color::Rgb(66, 214, 166)),
        "deepseek" => ("🐋", Color::Rgb(77, 107, 254)),
        "opencode" => ("⚡", Color::Rgb(122, 166, 255)),
        _ => ("🤖", Color::Cyan),
    };
    Identity { icon, color }
}

fn is_gentle_shell(source: Option<&str>) -> bool {
    source == Some(GENTLE_SHELL)
}

/// The identity of a session: its source when that is Gentle Shell (ui/app.js:295), else its agent.
pub(super) fn identity_of(agent: &str, source: Option<&str>) -> Identity {
    identity(if is_gentle_shell(source) { GENTLE_SHELL } else { agent })
}

/// The name drawn next to the icon: `gentle-shell` for a Gentle Shell session, else the agent as it is.
pub(super) fn display_name<'a>(agent: &'a str, source: Option<&str>) -> &'a str {
    if is_gentle_shell(source) { GENTLE_SHELL } else { agent }
}

/// The provider behind a Gentle Shell session (S20): its brand identity and the label drawn next to the icon, the
/// real model when `session_rows` carries one, else the provider's own name. `agent` is `SessionRow.agent`, which for
/// a Gentle Shell (Pi) session is already the provider family (pi_session::agent_for_provider/agent_for_model), and
/// `model` is `SessionRow.model`. The desktop names the model of a card the same way (`aetherSessions`, ui/app.js:2384)
/// but shortens it with `shortModel` (:286, drops `claude-`); S20 asks for the full name, so it is not shortened.
/// An unknown provider wears the robot and still names the model; with neither, the label is «desconocido».
pub(super) fn provider_tag(agent: &str, model: Option<&str>) -> (Identity, String) {
    let who = identity(agent);
    let model = model.map(|m| m.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|m| !m.is_empty());
    let label = match (model, agent.trim()) {
        (Some(m), _) => m,
        (None, "") => "desconocido".to_string(),
        (None, a) => a.to_string(),
    };
    (who, label)
}

/// Glyph and colour of a `session_rows` state (the word is `radar::state_word`).
pub(super) fn state_glyph(state: &str) -> (&'static str, Color) {
    match state {
        "working" => ("●", Color::Green),
        "running-tool" => ("⚙", Color::Cyan),
        "waiting-permission" => ("⏳", Color::Yellow),
        "error" => ("✕", Color::Red),
        _ => ("○", Color::DarkGray),
    }
}

/// A rounded, subtly bordered block with a bold cyan title.
pub(super) fn block(title: &'static str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(Span::styled(title, Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)))
}

/// A key in the shortcut bar.
pub(super) fn key(text: &'static str) -> Span<'static> {
    Span::styled(text, Style::new().fg(Color::Cyan))
}
