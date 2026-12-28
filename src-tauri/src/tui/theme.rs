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
//! AAA. Brand colours are fixed by S19 and are not measured here.
//!
//! Agent key. No second classification is invented: the mascot and hue come from the session's agent (ids
//! claude/codex/opencode/agy/deepseek) and the source overrides it: `source == "gentle-shell"` wears the Gentle
//! Shell rose, any other source keeps the agent's colour. `identity_of(agent, source)` does exactly that with the strings `session_rows`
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

mod palettes;
#[cfg(test)]
mod tests;

use palettes::{Accents, Palette, BRANDS, PALETTES};
pub(super) use palettes::Tones;

/// Mascot and brand colour of one agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) icon: &'static str,
    pub(super) color: Color,
}

/// The obsidian canvas under every panel.
pub(super) const CANVAS: Color = Color::Rgb(0x0b, 0x0d, 0x12);
/// The HUD and input bars: one step above the canvas.
pub(super) const SURFACE: Color = Color::Rgb(0x14, 0x17, 0x20);
/// A panel border at rest.
pub(super) const BORDER: Color = Color::Rgb(48, 54, 74);
/// The lavender halo: AETHER while it has the input, the provider modal.
pub(super) const FOCUS: Color = Color::Rgb(188, 150, 255);
/// The bright cyan: the radar's halo in navigation, keys, the selection cursor, «ejecutando herramienta».
pub(super) const CYAN: Color = Color::Rgb(0x56, 0xd4, 0xdd);
pub(super) const EMERALD: Color = Color::Rgb(0x70, 0xd6, 0xa4);
pub(super) const AMBER: Color = Color::Rgb(0xe9, 0xb8, 0x72);
/// A root session that just finished its task: nothing else on the radar is this pale gold (amber is «waiting»).
pub(super) const GOLD: Color = Color::Rgb(255, 214, 120);
pub(super) const RUBY: Color = Color::Rgb(0xf0, 0x80, 0x80);
/// AETHER's own hue.
pub(super) const LAVENDER: Color = Color::Rgb(0xa8, 0x9b, 0xff);
pub(super) const TEXT: Color = Color::Rgb(0xe8, 0xea, 0xf0);
/// Secondary text: labels, ages, hints.
pub(super) const MUTED: Color = Color::Rgb(0x92, 0x9b, 0xad);
/// Rules and dividers; too dark for words.
pub(super) const FAINT: Color = Color::Rgb(64, 72, 98);
/// The selected row.
pub(super) const SELECTED_BG: Color = Color::Rgb(0x1b, 0x26, 0x38);
/// The user's block in the chat.
pub(super) const USER_BG: Color = Color::Rgb(0x19, 0x23, 0x33);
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
        "claude" => ("✻", BRANDS[0]),
        "codex" | "openai" => ("⬡", BRANDS[1]),
        GENTLE_SHELL => ("❀", BRANDS[2]),
        "agy" | "gemini" => ("✦", BRANDS[AGY]),
        "opencode" | "opencode-go" => ("ϟ", BRANDS[4]),
        "deepseek" => ("◈", BRANDS[5]),
        _ => ("◇", Color::Cyan),
    };
    Identity { icon, color }
}

/// Where Antigravity is in `BRANDS`. Its violet is one step away from `FOCUS`, so a palette can tell the agent from the
/// halo; the ones that keep the brands draw both alike, as always.
const AGY: usize = 3;

fn is_gentle_shell(source: Option<&str>) -> bool {
    source == Some(GENTLE_SHELL)
}

/// Keep the source ink until repaint, even on light themes. A cached row or a tint made from an already
/// darkened brand would no longer be recognisable when the user previews the next palette.
pub(super) fn identity_ink(key: &str) -> Color {
    identity(key).color
}

/// The colour of `key` in the theme in use, final: what a scene (`tones`) paints an agent with.
pub(super) fn agent_tone(key: &str) -> Color {
    brand_tone(key).unwrap_or_else(|| tones().accent)
}

/// The same agent drawn and not written: its moon, its dome, its mascot. Only by day is it another tone.
pub(super) fn agent_fill(key: &str) -> Color {
    let tones = tones();
    brand_at(key).map_or(tones.fills.accent, |at| tones.agent_fills[at])
}

/// A plain shell has no agent colour; keep the focus or idle colour of its terminal.
pub(super) fn brand_tone(key: &str) -> Option<Color> {
    brand_at(key).map(|at| tones().agents[at])
}

fn brand_at(key: &str) -> Option<usize> {
    let own = identity(key).color;
    BRANDS.iter().position(|brand| *brand == own)
}

/// The identity of a session: its source when that is Gentle Shell, else its agent.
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
/// `model` is `SessionRow.model`. S20 asks for the full model name, so it is never shortened (no `claude-` is dropped).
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
        "waiting-answer" => ("?", AMBER),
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
    framed(title, if halo == Halo::Idle { NEUTRAL } else { halo.color() }, halo.color())
}

/// A rounded panel with its halo and its title in `ink`: a window about one agent wears that agent's colour.
pub(super) fn panel_in(title: &str, ink: Color) -> Block<'static> {
    framed(title, ink, ink)
}

fn framed(title: &str, title_ink: Color, border: Color) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border))
        .title(Span::styled(format!(" {title} "), Style::new().fg(title_ink).add_modifier(Modifier::BOLD)))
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

// ---------- Themes (terminal-manager S12, `/theme`): the palette is switched at run time ----------
//
// The ~230 uses of the constants above are not rewritten: every frame is drawn with the default palette («constelación»)
// and, once drawn and before the terminal gets it, every cell's colours are taken to the active palette (`repaint`, called
// by the loop's `draw`). A colour of `SOURCE` becomes the palette's colour at the same index. A colour drawn as a mix of
// two of them (`tint` under every pill, `mix` in the chat, the picker's shadow, the quota bars) becomes the same mix of
// their colours in the palette (`derived`), so a pill on the light theme is a light tint, not a dark one. Any other colour
// is kept: the figure's sprites and, inside an attached terminal's pane, the program's own colours (there only the table's
// exact colours change, which are the pane's defaults). Only the two original dark themes keep the bright brands.
// On light themes, check words against the final composite, including gradients. The default palette costs nothing.
//
// The scenes of the designs (`tui::scene`) are the exception: they are painted with the final colours of the theme
// (`tones`), which no table could tell from the default palette's. Each cell they paint is noted (`keep`), and `repaint`
// leaves alone what is still there of them; words, windows and marks drawn over a scene are recoloured as always.
//
// By day (`Tones::day`: the light themes made from their planet) one colour is not enough for everything a cell does
// with it (`Part`): a word takes its ink, a bar (`draws`) a livelier tone of it, the small planet and the name the tones
// of the big planet (`pictured`), and a ground that is a thin blend of an accent is the clean tint the palette has for it
// (`veiled`). Every other theme has one tone for all of it.

/// Every colour the screen is drawn with on purpose, once each, named where it is drawn: the constants of this module,
/// the chat's own (`chat.rs`: its code background, code text, chips, strong text, inline code, code strings and numbers
/// and the three prose accents), and the night sky's (`universe.rs`: the night, two star colours, the bright star and
/// the figure's heart and ring, `RING`; its first star colour is `CALM` and the figure's body and letters are `FOCUS`,
/// already in the table).
const SOURCE: [Color; 35] = {
    use super::{chat, universe};
    [
        CANVAS, SURFACE, BORDER, FOCUS, CYAN, EMERALD, AMBER, RUBY, LAVENDER, TEXT, MUTED, FAINT, SELECTED_BG, USER_BG, PILL_BG, TRACK, SHADOW, NEUTRAL, CALM,
        chat::CODE_BG, chat::CODE, chat::CHIP_BG, chat::STRONG, chat::INLINE_CODE, chat::CODE_STRING, chat::CODE_NUMBER,
        chat::PROSE_ACCENTS[0], chat::PROSE_ACCENTS[1], chat::PROSE_ACCENTS[2],
        universe::NIGHT, universe::STAR_COLORS[1], universe::STAR_COLORS[2], universe::BRIGHT_STAR, universe::RING,
        GOLD,
    ]
};

/// The names `/theme` takes, the default first.
pub(crate) fn theme_names() -> [&'static str; PALETTES.len()] {
    std::array::from_fn(|at| PALETTES[at].name)
}

/// Compare the canonical names in the theme picker without changing the active theme.
pub(super) fn palette_tones(name: &str) -> Option<&'static Tones> {
    PALETTES.iter().find(|p| p.name == name).map(|p| &p.tones)
}

/// What the scenes of the designs are painted with, in the theme in use. Final colours: a cell painted with them is noted
/// with `keep`.
pub(super) fn tones() -> &'static Tones {
    &PALETTES[active()].tones
}

// The palette in use and whether the user chose it: per test thread under `cfg(test)` (tests run in parallel), for the
// process otherwise.
#[cfg(test)]
thread_local! {
    static ACTIVE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CHOSEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(not(test))]
static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(not(test))]
static CHOSEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn chosen() -> bool {
    #[cfg(test)]
    return CHOSEN.with(std::cell::Cell::get);
    #[cfg(not(test))]
    return CHOSEN.load(std::sync::atomic::Ordering::Relaxed);
}

fn choose(own: bool) {
    #[cfg(test)]
    CHOSEN.with(|chosen| chosen.set(own));
    #[cfg(not(test))]
    CHOSEN.store(own, std::sync::atomic::Ordering::Relaxed);
}

fn active() -> usize {
    #[cfg(test)]
    return ACTIVE.with(std::cell::Cell::get);
    #[cfg(not(test))]
    return ACTIVE.load(std::sync::atomic::Ordering::Relaxed);
}

/// Fast check for the default Obsidian theme without constructing `theme_names()`.
pub(in crate::tui) fn is_default() -> bool {
    active() == 0
}

fn activate(index: usize) {
    #[cfg(test)]
    ACTIVE.with(|active| active.set(index));
    #[cfg(not(test))]
    ACTIVE.store(index, std::sync::atomic::Ordering::Relaxed);
}

/// The name of the theme in use.
pub(crate) fn active_theme() -> &'static str {
    PALETTES[active()].name
}

/// The palette a name stands for: case, accents, blanks and underscores do not matter («Alto contraste», «constelacion»).
fn find(name: &str) -> Option<usize> {
    let key = |text: &str| super::radar::fold(text.trim()).replace([' ', '_'], "-");
    let wanted = key(name);
    PALETTES.iter().position(|palette| key(palette.name) == wanted)
}

/// What `set_theme` did: the theme now in use, and whether the choice was saved for the next start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub(crate) name: &'static str,
    pub(crate) saved: bool,
}

impl Applied {
    /// What the chat says about it.
    pub(crate) fn sentence(&self) -> String {
        if self.saved {
            format!("Tema «{}» activado.", self.name)
        } else {
            format!("Tema «{}» activado solo en esta sesión: no se pudo guardar la elección.", self.name)
        }
    }
}

/// `/theme <name>` (terminal-manager S12): the palette of `name` from the next frame on, saved in the settings file for
/// the next start. An unknown name changes nothing and says which names there are; a choice that cannot be saved still
/// applies to this session (`Applied::saved` is false).
pub(crate) fn set_theme(name: &str) -> Result<Applied, String> {
    let Some(index) = find(name) else {
        return Err(format!("No hay ningún tema «{}». Temas: {}.", name.trim(), theme_names().join(", ")));
    };
    activate(index);
    choose(true);
    let saved = super::settings::save_theme(PALETTES[index].name).is_ok();
    Ok(Applied { name: PALETTES[index].name, saved })
}

/// The palette of `name` from the next frame on, saved nowhere: the theme selector shows the row under its cursor and
/// goes back to the theme in use on Esc. False, and nothing changes, for a name no palette has.
pub(crate) fn preview_theme(name: &str) -> bool {
    find(name).map(activate).is_some()
}

/// At start: the theme the settings file names, or the default when there is none or it names no palette.
pub(super) fn load_saved() {
    let saved = super::settings::saved_theme().as_deref().and_then(find);
    choose(saved.is_some());
    activate(saved.unwrap_or(0));
}

/// An interface brings the palette it was drawn with (`Interface::palette`): it is worn while the user has not chosen a
/// theme, and saved nowhere. Whether it is the one on screen now.
pub(super) fn wear(name: &str) -> bool {
    if chosen() { return false; }
    preview_theme(name)
}

/// Most a channel may be off a mix of two table colours for `derived` to take it as that mix (rounding, a mix of a mix).
const TOLERANCE: f32 = 1.25;

fn channels(colour: Color) -> Option<[f32; 3]> {
    let Color::Rgb(r, g, b) = colour else { return None };
    Some([f32::from(r), f32::from(g), f32::from(b)])
}

/// What a cell does with a colour. A palette has one tone for all of it but by day (`Tones::day`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// It writes with it: a word, the stroke of a frame, a mark beside a word.
    Ink,
    /// It draws with it: a bar, a column.
    Fill,
    /// It is a pixel of a picture: a mascot, the small planet, the name (`pictured`).
    Pixel,
    /// It is what a word stands on.
    Ground,
}

impl Part {
    /// Whether by day it takes the livelier tones (`Tones::fills`).
    fn lively(self) -> bool {
        matches!(self, Part::Fill | Part::Pixel)
    }
}

/// The accent a colour of `SOURCE` is, of the ones in `accents`: the halo, the keys and AETHER's own hue are all «here».
fn accent_of(accents: &Accents, source: Color) -> Option<Color> {
    match source {
        FOCUS | CYAN | LAVENDER => Some(accents.accent),
        super::universe::RING => Some(accents.accent2),
        EMERALD => Some(accents.ok),
        AMBER => Some(accents.warn),
        RUBY => Some(accents.err),
        _ => None,
    }
}

/// What the entry `at` of `SOURCE` is in `palette` for `part`. By day what is left to fill of a bar is the pale track of
/// every other one: the tone of a rule is nearly as strong there as the one of a fill.
fn dyed(palette: &Palette, at: usize, part: Part) -> Color {
    let tones = &palette.tones;
    if part.lively() && tones.day.is_some() {
        let own = if SOURCE[at] == FAINT { Some(tones.line) } else { accent_of(&tones.fills, SOURCE[at]) };
        if let Some(own) = own { return own; }
    }
    palette.colours[at]
}

/// How much of `accent` there is in `colour`, when it is a blend of it over the canvas.
fn share_of(accent: Color, colour: Color) -> Option<f32> {
    share_between(CANVAS, accent, colour)
}

/// How far `colour` is on the way from `base` to `to`, when it is a blend of the two: measured along the channel where
/// they are farthest apart, which says it best.
fn share_between(base: Color, to: Color, colour: Color) -> Option<f32> {
    let (c, base, to) = (channels(colour)?, channels(base)?, channels(to)?);
    let widest = (0..3).max_by(|a, b| (to[*a] - base[*a]).abs().total_cmp(&(to[*b] - base[*b]).abs()))?;
    let t = (c[widest] - base[widest]) / (to[widest] - base[widest]);
    (0..3).all(|k| (base[k] + (to[k] - base[k]) * t - c[k]).abs() <= 1.0).then_some(t)
}

/// By day, the ground a thin blend of an accent over the night is: the clean tint `veils` has for that accent, because an
/// ink thinned over a pale ground only dirties it. Past a fifth of the accent its ink (`dye`) comes in, and past a third
/// the blend is a shade of the ink, not a ground.
fn veiled(veils: &Accents, dye: impl Fn(Color) -> Option<Color>, colour: Color) -> Option<Color> {
    // The card of an answered question is half as loud as an open one's; an error is said whole.
    if colour == mix(CANVAS, AMBER, 0.07) { return Some(mix(dye(CANVAS)?, veils.warn, 0.5)); }
    if colour == mix(CANVAS, RUBY, 0.07) { return Some(veils.err); }
    let thin = |accent: Color| share_of(accent, colour).filter(|t| (0.1..=0.35).contains(t));
    // Gold has no tint of its own and is read on this one however fresh the news are: a deeper one would drown it.
    if thin(GOLD).is_some() { return Some(veils.warn); }
    [AMBER, RUBY, EMERALD, CYAN, LAVENDER, FOCUS, super::universe::RING].into_iter().find_map(|accent| {
        let past = (thin(accent)? - 0.21).max(0.0) * 2.0;
        Some(mix(accent_of(veils, accent)?, dye(accent)?, past))
    })
}

/// By day, a pixel of the pictures that are drawn out of the scenes, in the colours of the night. The small planet and its
/// orbit take the tones of the big one (`universe::by_day`); the name goes through the three of the theme, its lit edge
/// too, which at night starts in white and goes half the way (`wordmark_ink`); and a mascot keeps its eyes and has the
/// light and the dark part of the tone its body takes.
fn pictured(palette: &Palette, colour: Color) -> Option<Color> {
    use super::universe::{by_day, BRIGHT_STAR, RING};
    let tones = &palette.tones;
    let day = tones.day.as_ref()?;
    if let Some(own) = by_day(colour, tones) { return Some(own); }
    let edge = || share_between(BRIGHT_STAR, RING, colour).map(|t| t * 2.0);
    if let Some(along) = share_between(LAVENDER, RING, colour).or_else(edge).filter(|t| (0.0..=1.0).contains(t)) {
        return Some(super::scene::ramp(&day.logo, f64::from(along)));
    }
    let (r, g, b) = super::sprite::EYE;
    if colour == Color::Rgb(r, g, b) { return Some(colour); }
    BRANDS.iter().zip(tones.agent_fills).find_map(|(brand, fill)| {
        let at = super::sprite::shades(*brand, false).iter().position(|shade| *shade == colour)?;
        Some(super::sprite::shades(fill, true)[at])
    })
}

/// A colour that is a mix of two colours of `SOURCE`, as the same mix of their colours in `palette` for `part`: the pair
/// it lies nearest to, within `TOLERANCE`. A mix with an accent (a pill's tint, a bar) is found exactly. The dark colours
/// of the canvas sit so close together that a dark mix may be found between another dark pair than the one it was made
/// from; those pairs are dark neighbours in every palette too, so the colour it gets is of the same kind (light on
/// «claro»). By day a thin blend of an accent is a tint of its own unless it writes (`veiled`).
fn derived(palette: &Palette, colour: Color, part: Part) -> Option<Color> {
    // A picture may be made of the table's colours too, and says first what they are in it.
    if part == Part::Pixel {
        let known = || SOURCE.iter().position(|source| *source == colour).map(|at| dyed(palette, at, part));
        if let Some(pixel) = pictured(palette, colour).or_else(known) { return Some(pixel); }
    }
    if let Some(agent) = dressed_brand(palette, colour, part) { return Some(agent); }
    let dye = |source: Color| SOURCE.iter().position(|known| *known == source).map(|at| dyed(palette, at, part));
    let day = palette.tones.day.as_ref();
    let veils = day.filter(|_| part != Part::Ink).map(|day| &day.veils);
    // The name of a code block's language: nearly all of an accent, and by day an accent has no contrast to spare.
    if day.is_some() && colour == mix(super::chat::CODE_BG, LAVENDER, 0.85) { return dye(LAVENDER); }
    // Tints are semantic palette blends. Resolve them from their exact source pair
    // before the approximate pair search, where nearby colors can otherwise win.
    for (base, accent, amount) in [
        (CANVAS, EMERALD, 0.2),
        (CANVAS, AMBER, 0.2),
        (CANVAS, CYAN, 0.2),
        (CANVAS, RUBY, 0.2),
        (CANVAS, LAVENDER, 0.2),
        (CANVAS, NEUTRAL, 0.2),
        (CYAN, CANVAS, 0.5),
    ] {
        if colour == mix(base, accent, amount) {
            let veil = veils.filter(|_| base == CANVAS).and_then(|veils| accent_of(veils, accent));
            return veil.or_else(|| Some(mix(dye(base)?, dye(accent)?, amount)));
        }
    }
    // The confirmation prompt uses the user-message surface in alternate themes.
    if colour == super::chat::PROMPT_BG {
        return Some(palette.colours[SOURCE.iter().position(|c| *c == USER_BG)?]);
    }
    let c = channels(colour)?;
    // Recognize rail gradients before the nearest-pair fallback. Close to the
    // canvas many gray blends overlap; choosing a different pair causes bands.
    for (accent, limit) in [(CYAN, 0.14), (CALM, 0.46)] {
        let a = channels(CANVAS)?;
        let b = channels(accent)?;
        let t = (c[2] - a[2]) / (b[2] - a[2]);
        if (0.0..=limit).contains(&t) && (0..3).all(|i| (a[i] + (b[i] - a[i]) * t - c[i]).abs() <= 1.0) {
            // By day the light on the selected row goes from the accent's clean tint into the background.
            let veil = veils.and_then(|veils| accent_of(veils, accent));
            return match veil {
                Some(veil) => Some(mix(dye(CANVAS)?, veil, t / limit)),
                None => Some(mix(dye(CANVAS)?, dye(accent)?, t)),
            };
        }
    }
    if let Some(ground) = veils.and_then(|veils| veiled(veils, dye, colour)) { return Some(ground); }
    let mut best: Option<(f32, usize, usize, f32)> = None;
    for i in 0..SOURCE.len() {
        for j in i + 1..SOURCE.len() {
            let (Some(a), Some(b)) = (channels(SOURCE[i]), channels(SOURCE[j])) else { continue };
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let length = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if length == 0.0 {
                continue;
            }
            let t = ((c[0] - a[0]) * d[0] + (c[1] - a[1]) * d[1] + (c[2] - a[2]) * d[2]) / length;
            if t <= 0.0 || t >= 1.0 {
                continue;
            }
            let error = (0..3).map(|k| (c[k] - (a[k] + t * d[k])).abs()).fold(0.0, f32::max);
            if error <= TOLERANCE && best.is_none_or(|(least, ..)| error < least) {
                best = Some((error, i, j, t));
            }
        }
    }
    best.map(|(_, i, j, t)| mix(dyed(palette, i, part), dyed(palette, j, part), t))
}

/// An agent's brand colour, or a tint of it over the canvas (a pill's ground, a moon's trail), as `palette` draws that
/// agent. A palette that keeps the brands has nothing to say but for Antigravity's, which is its `FOCUS`. The tints of
/// Antigravity's are the tints of `FOCUS`: they cannot be told apart, but nothing draws with a thinned `FOCUS`, so in a
/// drawing they are the agent's.
fn dressed_brand(palette: &Palette, colour: Color, part: Part) -> Option<Color> {
    let own = if part.lively() { &palette.tones.agent_fills } else { &palette.tones.agents };
    if let Some(at) = BRANDS.iter().position(|brand| *brand == colour) {
        let halo = palette.colours[SOURCE.iter().position(|source| *source == FOCUS)?];
        return if palette.dresses_agents { Some(own[at]) } else { (at == AGY).then_some(halo) };
    }
    if !palette.dresses_agents { return None; }
    let told_apart = |at: usize| at != AGY || (part.lively() && palette.tones.day.is_some());
    BRANDS.iter().enumerate().filter(|(at, _)| told_apart(*at)).find_map(|(at, brand)| {
        // Under a tenth everything is canvas, and any reading of it is as good.
        let t = share_of(*brand, colour).filter(|t| (0.1..1.0).contains(t))?;
        Some(mix(palette.colours[0], own[at], t))
    })
}

/// The contrast of `text` on `on` as the theme called `name` draws them, for the tests of a block that picks its colours.
#[cfg(test)]
pub(super) fn contrast_under(name: &str, text: Color, on: Color) -> f64 {
    tests::contrast(tests::under(name, text), tests::under(name, on))
}

/// `colour` as the theme called `name` draws it, for the tests of a block whose colours must stay in order under every
/// theme (a fade).
#[cfg(test)]
pub(super) fn under(name: &str, colour: Color) -> Color {
    tests::under(name, colour)
}

/// Whether the themes know `colour`: one of `SOURCE`, or a mix of two of them (`derived`). What a colour drawn on
/// purpose must be, so `/theme` recolours it; the tests of a block that picks its own colours check them with this.
#[cfg(test)]
pub(super) fn themed(colour: Color) -> bool {
    SOURCE.contains(&colour) || derived(&PALETTES[0], colour, Part::Ground).is_some()
}

/// What `derived` found, by palette, colour and part.
type Derived = std::collections::HashMap<(usize, Color, Part), Color>;

thread_local! {
    static DERIVED_CACHE: std::cell::RefCell<Derived> = std::cell::RefCell::default();
}

fn derived_in(cache: &mut Derived, index: usize, colour: Color, part: Part) -> Color {
    if let Some(found) = cache.get(&(index, colour, part)) {
        return *found;
    }
    if cache.len() >= 4096 {
        cache.clear();
    }
    let found = derived(&PALETTES[index], colour, part).unwrap_or(colour);
    cache.insert((index, colour, part), found);
    found
}

/// `colour` in palette `index` for `part`: the table's colour at its place, a mix of two of them as that mix, anything
/// else as it is. `exact_only` keeps every colour that is not in the table (inside an attached terminal's pane).
fn remap_with(cache: &mut Derived, index: usize, colour: Color, part: Part, exact_only: bool) -> Color {
    if index == 0 || colour == Color::Reset {
        return colour;
    }
    if part == Part::Pixel {
        return derived_in(cache, index, colour, part);
    }
    if let Some(at) = SOURCE.iter().position(|source| *source == colour) {
        return dyed(&PALETTES[index], at, part);
    }
    if exact_only {
        return colour;
    }
    derived_in(cache, index, colour, part)
}

/// `colour`, one the screen is drawn with, as the theme in use shows it: for what is mixed into a cell that is final.
pub(super) fn drawn(colour: Color) -> Color {
    remap_in(active(), colour, false)
}

fn remap_in(index: usize, colour: Color, exact_only: bool) -> Color {
    if index == 0 || colour == Color::Reset {
        return colour;
    }
    if let Some(at) = SOURCE.iter().position(|source| *source == colour) {
        return PALETTES[index].colours[at];
    }
    if exact_only {
        return colour;
    }
    DERIVED_CACHE.with_borrow_mut(|cache| derived_in(cache, index, colour, Part::Ground))
}

/// What the scenes painted in this frame, cell by cell: the ink and the ground that are final already.
#[derive(Default)]
struct Kept {
    area: ratatui::layout::Rect,
    cells: Vec<(Option<Color>, Option<Color>)>,
    active: bool,
}

impl Kept {
    fn at(&mut self, x: u16, y: u16) -> Option<&mut (Option<Color>, Option<Color>)> {
        if !self.active || !self.area.contains(ratatui::layout::Position::new(x, y)) { return None; }
        let index = usize::from(y - self.area.y) * usize::from(self.area.width) + usize::from(x - self.area.x);
        self.cells.get_mut(index)
    }
}

/// An ink, its ground and whether it draws a shape (`is_shape`).
type Pair = (Color, Color, bool);

thread_local! {
    static KEPT: std::cell::RefCell<Kept> = std::cell::RefCell::default();
    static READABLE_CACHE: std::cell::RefCell<std::collections::HashMap<(usize, Pair), (Color, Color)>> = std::cell::RefCell::default();
}

/// A new frame of `area`: nothing of it is final yet. Retains `cells` capacity across frames.
pub(super) fn begin_frame(area: ratatui::layout::Rect) {
    KEPT.with_borrow_mut(|kept| {
        kept.area = area;
        kept.active = false;
    });
}

/// The cell at `x`, `y` was painted with colours of `tones`: `repaint` leaves alone the ones given that are still there
/// when the frame is done.
pub(super) fn keep(x: u16, y: u16, ink: Option<Color>, ground: Option<Color>) {
    KEPT.with_borrow_mut(|kept| {
        // A frame with no scene costs nothing; reuse prior capacity when a scene writes.
        if !kept.active {
            let len = kept.area.area() as usize;
            if kept.cells.len() != len {
                kept.cells.resize(len, (None, None));
            }
            kept.cells.fill((None, None));
            kept.active = true;
        }
        if let Some(cell) = kept.at(x, y) { *cell = (ink.or(cell.0), ground.or(cell.1)); }
    });
}

/// The colours of the cell at `x`, `y` that are final, of the ones it has now.
pub(super) fn kept(x: u16, y: u16, cell: &ratatui::buffer::Cell) -> (bool, bool) {
    KEPT.with_borrow_mut(|kept| kept.at(x, y).map_or((false, false), |(ink, ground)| (*ink == Some(cell.fg), *ground == Some(cell.bg))))
}

/// WCAG relative luminance. Linearise the 256 possible channel values once, not once per glyph per frame.
fn relative_light(colour: Color) -> Option<f64> {
    let Color::Rgb(r, g, b) = colour else { return None };
    static LINEAR: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    let linear = LINEAR.get_or_init(|| std::array::from_fn(|n| {
        let c = n as f64 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }));
    Some(0.2126 * linear[r as usize] + 0.7152 * linear[g as usize] + 0.0722 * linear[b as usize])
}

/// The contrast a word needs (WCAG AA), and the one that by day is enough for a shape (`is_shape`).
const WORD: f64 = 4.5;
const SHAPE: f64 = 3.0;

/// Whether a glyph is seen and not read: a moon, a star, the icon of an agent (`identity`).
fn is_shape(symbol: &str) -> bool {
    matches!(symbol, "●" | "◉" | "○" | "✦" | "⋆" | "✻" | "⬡" | "❀" | "ϟ" | "◈" | "◇")
}

/// A badge can reverse the two colours and a scene can supply just the background. Only the final pair
/// knows which ink will read, at a contrast of `least`. Preserve the hue first, then try the palette's own dark and
/// light inks.
fn readable_pair(ink: Color, ground: Color, least: f64, t: &Tones) -> (Color, Color) {
    let Some(bg) = relative_light(ground) else { return (ink, ground) };
    let reads = |colour| relative_light(colour).is_some_and(|fg| fg.max(bg) + 0.05 >= least * (fg.min(bg) + 0.05));
    if reads(ink) { return (ink, ground); }
    let deeper = mix(ink, t.text, 0.35);
    // A word too faint for that was dimmed on purpose, and by day it stays the quieter one.
    let quiet = if t.day.is_some() { t.mute } else { t.soft };
    for candidate in [deeper, quiet, t.soft, t.text, t.bg, t.plate] {
        if reads(candidate) { return (candidate, ground); }
    }
    // In the middle of a gradient neither end of a tinted palette may reach AA.
    (t.text, t.bg)
}

/// Exclude blanks and the TUI's line art, half-block pixels and braille. Never brighten a gradient into a rule.
fn carries_text(symbol: &str) -> bool {
    symbol.chars().next().is_some_and(|c| {
        !c.is_whitespace() && !matches!(c, '─'..='▟' | '\u{2800}'..='\u{28ff}' | '·' | '⋅' | '✧' | '∙')
    })
}

/// Whether a cell draws with its ink instead of writing with it, by its glyph and by the colours it has before it is
/// repainted: a bar, a column, a pixel. The stroke of a frame and the mark beside a word are as thin as a letter and take
/// a letter's ink.
fn draws(cell: &ratatui::buffer::Cell) -> bool {
    cell.symbol().chars().next().is_some_and(|glyph| match glyph {
        '━' | '▀'..='▇' => true,
        // The edge of a question, which is as wide as a bar. The ones of a danger and of an error warn in their ink.
        '▌' if cell.fg == AMBER || share_of(AMBER, cell.fg).is_some_and(|t| t > 0.3) => true,
        // A block, or the eighths of one, over the empty part of a bar.
        '█'..='▏' => cell.bg == TRACK,
        // The rule that opens an agent's summary and the frame of its window are its colour, not words.
        '─'..='╿' => BRANDS.contains(&cell.fg),
        _ => false,
    })
}

/// Every cell of a drawn frame in the active palette (see above); inside `raw` (an attached terminal's pane, or nothing)
/// only the table's own colours change. The default palette leaves the frame as it is.
pub(super) fn repaint(buf: &mut ratatui::buffer::Buffer, raw: ratatui::layout::Rect) {
    let index = active();
    if index == 0 {
        KEPT.with_borrow_mut(|kept| kept.active = false);
        return;
    }
    let area = buf.area;
    let width = usize::from(area.width);
    if width == 0 || buf.content.is_empty() {
        KEPT.with_borrow_mut(|kept| kept.active = false);
        return;
    }
    let raw_clip = raw.intersection(area);
    let has_raw = !raw_clip.is_empty();
    let (raw_y0, raw_y1, raw_x0, raw_x1) = if has_raw {
        (
            usize::from(raw_clip.y - area.y),
            usize::from(raw_clip.bottom() - area.y),
            usize::from(raw_clip.x - area.x),
            usize::from(raw_clip.right() - area.x),
        )
    } else {
        (0, 0, 0, 0)
    };
    // Consecutive cells almost always repeat fg/bg; remember the last lookup per `(color, part, exact_only)`.
    let mut last_fg = ((Color::Reset, Part::Ink, false), Color::Reset);
    let mut last_bg = ((Color::Reset, Part::Ground, false), Color::Reset);
    let tones = &PALETTES[index].tones;
    let mut last_pair = None;
    KEPT.with_borrow_mut(|kept| {
        let kept_cells = (kept.active && kept.area == area && kept.cells.len() == buf.content.len()).then_some(kept.cells.as_slice());
        DERIVED_CACHE.with_borrow_mut(|cache| {
            READABLE_CACHE.with_borrow_mut(|readable| {
                for (row_idx, row) in buf.content.chunks_exact_mut(width).enumerate() {
                    let in_raw_row = has_raw && row_idx >= raw_y0 && row_idx < raw_y1;
                    let kept_row = kept_cells.map(|cells| &cells[row_idx * width..(row_idx + 1) * width]);
                    for (col_idx, cell) in row.iter_mut().enumerate() {
                        let exact_only = in_raw_row && col_idx >= raw_x0 && col_idx < raw_x1;
                        let (ink, ground) = kept_row.map_or((None, None), |kr| kr[col_idx]);
                        // Clear and unstyled spans inherit the emulator's colours, often white on black. Resolve
                        // each missing half independently; never impose our light defaults on an attached program.
                        let light = tones.light && !exact_only;
                        if light {
                            if cell.bg == Color::Reset { cell.bg = CANVAS; }
                            cell.fg = match cell.fg {
                                Color::Reset => TEXT,
                                Color::Cyan => CYAN,
                                other => other,
                            };
                        }
                        // By day what is drawn and what is written part ways. A cell of pixels is drawn on both sides,
                        // but half a cell in LAVENDER is one of the columns of a running turn (`chat::breathing_mark`).
                        let by_day = tones.day.is_some() && !exact_only;
                        let drawing = by_day && draws(cell);
                        let pixels = drawing && (cell.symbol() == "▀" || cell.symbol() == "▄" && cell.fg != LAVENDER);
                        if cell.fg != Color::Reset && ink != Some(cell.fg) {
                            let part = if pixels { Part::Pixel } else if drawing { Part::Fill } else { Part::Ink };
                            let asked = (cell.fg, part, exact_only);
                            if asked != last_fg.0 {
                                last_fg = (asked, remap_with(cache, index, asked.0, asked.1, exact_only));
                            }
                            cell.fg = last_fg.1;
                        }
                        if cell.bg != Color::Reset && ground != Some(cell.bg) {
                            let asked = (cell.bg, if pixels { Part::Pixel } else { Part::Ground }, exact_only);
                            if asked != last_bg.0 {
                                last_bg = (asked, remap_with(cache, index, asked.0, asked.1, exact_only));
                            }
                            cell.bg = last_bg.1;
                        }
                        if light && carries_text(cell.symbol()) {
                            let pair: Pair = (cell.fg, cell.bg, by_day && is_shape(cell.symbol()));
                            let resolved = match last_pair {
                                Some((previous, resolved)) if previous == pair => resolved,
                                _ => {
                                    let key = (index, pair);
                                    if let Some(&cached) = readable.get(&key) {
                                        cached
                                    } else {
                                        if readable.len() >= 2048 {
                                            readable.clear();
                                        }
                                        let computed = readable_pair(pair.0, pair.1, if pair.2 { SHAPE } else { WORD }, tones);
                                        readable.insert(key, computed);
                                        computed
                                    }
                                }
                            };
                            last_pair = Some((pair, resolved));
                            (cell.fg, cell.bg) = resolved;
                        }
                    }
                }
            });
        });
        // Only a scene of this very frame counts.
        kept.active = false;
    });
}
