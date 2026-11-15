//! Visual identity of the terminal (T11, T19a; S19, S26): the «Celestial Obsidian» palette, agent mascots and brand
//! colours, state glyphs, and the shared pieces every panel is built from (panel blocks, pills, key caps). Render layer
//! only: nothing here changes the text the models produce.
//!
//! Palette (S26). One obsidian canvas (`CANVAS`) under everything and a slightly lifted `SURFACE` for the two bars (HUD,
//! input). Borders rest on `BORDER` and take a halo, `FOCUS` (lavender) or `CYAN`, on the panel that has the interaction.
//! State accents are `EMERALD`, `AMBER` and `RUBY`; AETHER's own hue is `LAVENDER`. Text is `TEXT`, secondary text
//! (labels, ages, hints) `MUTED`, and `FAINT` is for rules and dividers, never for words.
//!
//! Contrast (WCAG 2.x relative luminance; pinned by `theme/tests.rs`). `TEXT` and `NEUTRAL` are AAA (≥ 7:1) on every
//! background a row can have. `EMERALD`, `AMBER`, `CYAN` and `LAVENDER` are AAA on the canvas, the bars, the night sky
//! and the selected row; `RUBY` is AAA on the canvas and AA (≥ 4.5:1) elsewhere. `MUTED` is the grey S26 names, which is
//! AA (about 4.8:1) on the canvas, not AAA, and falls under AA on a tinted row: it is used for secondary text on the
//! plain backgrounds only, and the selected row uses `NEUTRAL` in its place. A pill is AA at least and a mode badge
//! AAA. Brand colours are the desktop's (S19) and are not measured here.
//!
//! Agent key. No second classification is invented: the desktop picks the mascot and hue from the session's agent
//! (`AGENTS` ids claude/codex/opencode/agy/deepseek, ui/app.js:5-11) and lets the source override it, `identityHue`
//! (:295) and the «GENTLE AI» label (:1134, :2593): `source == "gentle-shell"` wears the Gentle Shell rose, any other
//! source keeps the agent's colour. `identity_of(agent, source)` does exactly that with the strings `session_rows`
//! already carries (`SessionRow.agent` is the serialized `Agent`, `SessionRow.source` the event source).
//! The aliases `gemini` (agy) and `openai` (codex) are provider names (the provider modal lists `openai`, `agy`).
//!
//! Colours are `Color::Rgb`. crossterm writes them as 24-bit SGR sequences and never down-samples: a terminal
//! without truecolor (legacy 16-colour console) approximates or ignores them by itself, so text stays readable
//! (every colour sits next to the word it decorates) but hues, pills and bar tracks may degrade. No detection is added.
//!
//! Width. Every icon and state glyph is one cell wide and a text glyph with no emoji form (tui-constelacion S7): a
//! two-cell emoji is drawn by the console's emoji font in its own colours, whatever the colour asked. Gentle Shell is
//! ❀, DeepSeek ◈, OpenCode ϟ, an unknown agent ◇ and a permission wait ◆, beside ✻ ✦ ⬡ ⚙ ● ○ ✕ ❯ ✧.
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

/// The obsidian canvas under every panel.
pub(super) const CANVAS: Color = Color::Rgb(10, 12, 22);
/// The HUD and input bars: one step above the canvas.
pub(super) const SURFACE: Color = Color::Rgb(14, 16, 30);
/// A panel border at rest.
pub(super) const BORDER: Color = Color::Rgb(48, 54, 74);
/// The lavender halo: AETHER while it has the input, the provider modal.
pub(super) const FOCUS: Color = Color::Rgb(188, 150, 255);
/// The bright cyan: the radar's halo in navigation, keys, the selection cursor, «ejecutando herramienta».
pub(super) const CYAN: Color = Color::Rgb(100, 220, 255);
pub(super) const EMERALD: Color = Color::Rgb(52, 211, 153);
pub(super) const AMBER: Color = Color::Rgb(251, 191, 36);
pub(super) const RUBY: Color = Color::Rgb(248, 113, 113);
/// AETHER's own hue.
pub(super) const LAVENDER: Color = Color::Rgb(196, 167, 255);
pub(super) const TEXT: Color = Color::Rgb(235, 238, 250);
/// Secondary text: labels, ages, hints.
pub(super) const MUTED: Color = Color::Rgb(115, 125, 155);
/// Rules and dividers; too dark for words.
pub(super) const FAINT: Color = Color::Rgb(64, 72, 98);
/// The selected row.
pub(super) const SELECTED_BG: Color = Color::Rgb(26, 32, 54);
/// The user's block in the chat.
pub(super) const USER_BG: Color = Color::Rgb(22, 28, 52);
/// Key caps and neutral pills.
pub(super) const PILL_BG: Color = Color::Rgb(30, 36, 60);
/// The empty part of a bar.
pub(super) const TRACK: Color = Color::Rgb(28, 33, 54);
/// The shadow a floating window casts.
pub(super) const SHADOW: Color = Color::Rgb(3, 4, 9);
/// Quiet but fully readable text: resting titles, labels, secondary text on a tinted row, the provider `auto` (no brand).
pub(super) const NEUTRAL: Color = Color::Rgb(176, 184, 210);
/// A fill that says nothing is wrong (tui-constelacion S1): the dim violet of the night sky's stars. For bars and
/// marks only, never for words.
pub(super) const CALM: Color = Color::Rgb(124, 106, 178);

const GENTLE_SHELL: &str = "gentle-shell";

/// The identity of an agent or provider key; anything unknown is the cyan diamond.
pub(super) fn identity(key: &str) -> Identity {
    let (icon, color) = match key {
        GENTLE_SHELL => ("❀", Color::Rgb(255, 46, 136)),
        "claude" => ("✻", Color::Rgb(244, 140, 95)),
        "agy" | "gemini" => ("✦", Color::Rgb(188, 150, 255)),
        "codex" | "openai" => ("⬡", Color::Rgb(66, 214, 166)),
        "deepseek" => ("◈", Color::Rgb(77, 107, 254)),
        "opencode" => ("ϟ", Color::Rgb(122, 166, 255)),
        _ => ("◇", Color::Cyan),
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
/// An unknown provider wears the unknown diamond and still names the model; with neither, the label is «desconocido».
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
        "working" => ("●", EMERALD),
        "running-tool" => ("⚙", CYAN),
        "waiting-permission" => ("◆", AMBER),
        "error" => ("✕", RUBY),
        _ => ("○", MUTED),
    }
}

/// `a` moved `t` of the way (0–1) towards `b`; named colours are returned as they are.
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (a, b) else { return a };
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0)).round() as u8;
    Color::Rgb(lerp(ar, br), lerp(ag, bg), lerp(ab, bb))
}

/// The deep tint of `accent` a pill sits on: mostly canvas, a little of the hue.
pub(super) fn tint(accent: Color) -> Color {
    mix(CANVAS, accent, 0.2)
}

/// A status pill: ` text ` in `accent` on its own deep tint.
pub(super) fn pill(text: impl Into<String>, accent: Color) -> Span<'static> {
    Span::styled(format!(" {} ", text.into()), Style::new().fg(accent).bg(tint(accent)).add_modifier(Modifier::BOLD))
}

/// A status chip, two joined halves: what is being read (` Observador `) in quiet text on the neutral pill colour, and its
/// reading (` ● conectado `) as a pill in its accent. Every service the bar reports uses it, so they read as one family.
pub(super) fn chip(label: &'static str, reading: &str, accent: Color) -> [Span<'static>; 2] {
    [Span::styled(format!(" {label} "), Style::new().fg(NEUTRAL).bg(PILL_BG)), pill(reading, accent)]
}

/// A mode badge: ` TEXT ` in the canvas colour on solid `accent`.
pub(super) fn badge(text: &'static str, accent: Color) -> Span<'static> {
    Span::styled(format!(" {text} "), Style::new().fg(CANVAS).bg(accent).add_modifier(Modifier::BOLD))
}

/// Which halo a panel wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Halo {
    /// At rest: the subtle border.
    Idle,
    /// The panel the keys move in (the radar, in navigation).
    Cyan,
    /// The panel that takes the text (AETHER, while typing) and floating windows.
    Lavender,
}

impl Halo {
    pub(super) fn color(self) -> Color {
        match self {
            Halo::Idle => BORDER,
            Halo::Cyan => CYAN,
            Halo::Lavender => FOCUS,
        }
    }
}

/// A rounded panel at rest: subtle border, quiet bold title.
pub(super) fn block(title: &str) -> Block<'static> {
    panel(title, Halo::Idle)
}

/// A rounded panel: its border and its title wear the halo's colour (the title is always bold, padded by one cell).
pub(super) fn panel(title: &str, halo: Halo) -> Block<'static> {
    let title_color = if halo == Halo::Idle { NEUTRAL } else { halo.color() };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(halo.color()))
        .title(Span::styled(format!(" {title} "), Style::new().fg(title_color).add_modifier(Modifier::BOLD)))
}

/// A key cap of a shortcut legend: ` key ` in bright cyan on the pill background.
pub(super) fn key(text: &'static str) -> Span<'static> {
    Span::styled(format!(" {text} "), Style::new().fg(CYAN).bg(PILL_BG).add_modifier(Modifier::BOLD))
}

/// The words of a shortcut legend, between its key caps.
pub(super) fn hint(text: &'static str) -> Span<'static> {
    Span::styled(text, Style::new().fg(MUTED))
}

/// The divider between the segments of a bar.
pub(super) fn divider() -> Span<'static> {
    Span::styled(" │ ", Style::new().fg(FAINT))
}
