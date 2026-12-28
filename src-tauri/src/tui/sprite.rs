//! Pixel-art mascot of the Detail panel (T12b; S20 item 3): 12×8 sprites, drawn as 12 columns × 4
//! text rows with half blocks. Render layer only: `radar::detail()` text is untouched, the sprite is drawn above it.
//!
//! Source. The sprites are the constants below, cell for cell (`.` empty, `#` body, `e` eye, `a` accent, `m` mouth;
//! the rose uses `r p c g s`).
//!
//! Which sprite. `kind_of(agent, source)`: source `gentle-shell` → rose; else the agent's own sprite when it has one;
//! else `claude`. It knows the provider aliases (`openai` is codex, `gemini` is agy; the S19 `identity` has the same
//! aliases). The Gentle Shell rose is one of the sprites (`ROSE`).
//!
//! Colours. `palette` paints `#` with the identity colour, `a` with `shade(colour, 0.55)` (towards white),
//! `m` with `shade(colour, -0.5)` (towards black) and `e` with `#14181e`; only the base pose is drawn. The colour is
//! the S19 brand colour of the identity (`theme::identity_of`), an unknown agent wears
//! the `claude` sprite in the S19 fallback colour (Cyan, as Rgb(0,255,255) because `shade` needs numbers). The rose
//! keeps its fixed `ROSE_PALETTE`, not the S19 rose Rgb(255,46,136): it is never shaded by
//! hue and the two pinks differ only in tone.
//!
//! Half blocks. Two pixel rows make one text row: `▀` with the top pixel as foreground and the bottom one as
//! background. A transparent pixel has no colour, so: top transparent + bottom opaque → `▄` (foreground = bottom, the
//! background stays the terminal's); top opaque + bottom transparent → `▀` with the foreground alone; both
//! transparent → a space with the default style.
use super::theme;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

pub(super) const COLS: usize = 12;
pub(super) const PIXEL_ROWS: usize = 8;
/// Text rows a sprite takes (two pixel rows each).
#[cfg(test)]
pub(super) const ROWS: u16 = (PIXEL_ROWS / 2) as u16;

pub(super) type Sprite = [&'static str; PIXEL_ROWS];

pub(super) const CLAUDE: Sprite = ["............", "..########..", "..#e####e#..", "############", "############", "..########..", "..#.#..#.#..", "..#.#..#.#.."];
pub(super) const CODEX: Sprite = ["....a..a....", "...######...", ".##########.", ".##e####e##.", ".####mm####.", ".##########.", "..########..", "...##..##..."];
/// Antigravity: a detached halo, two tall eyes and a pair of little thrusters.
pub(super) const AGY: Sprite = [
    "....aaaa....",
    "............",
    "...######...",
    "..########..",
    ".##e####e##.",
    ".##e####e##.",
    "..########..",
    "...aa..aa...",
];
pub(super) const DEEPSEEK: Sprite = ["....a.......", "..#######...", ".##e#######.", ".#########a.", ".##########.", "..########..", "...######...", "..##....##.."];
pub(super) const OPENCODE: Sprite = ["..########..", ".##########.", ".#ee####ee#.", ".#ee####ee#.", ".##########.", ".##mmmmmm##.", ".##########.", "..##....##.."];
pub(super) const ROSE: Sprite = ["...rrrrrr...", "..rppppppr..", ".rppcccpppr.", ".rpccpccppr.", "..rppcpppr..", "...rrrrrr...", ".gg..ss.gg..", "..gggsggg..."];

/// A two-row portrait for Órbita and short previews. The caller passes the same
/// display name as the detail panel, so a source override keeps its identity.
pub(super) fn miniature(name: &str) -> Option<[&'static str; 2]> {
    match name {
        "codex" | "openai" => Some(["⢀⣵⣶⣮⡀", "⠏⣧⠿⣼⠹"]),
        // The inner ten columns of AGY, with the eyes left unlit.
        "agy" | "gemini" => Some(["⢀⣬⣭⣥⡀", "⠻⣼⠿⣧⠟"]),
        "claude" => Some(["⢰⡶⣶⢶⡆", "⢻⢷⠿⡾⡟"]),
        "deepseek" => Some(["⢀⣼⣶⣄⢠", "⠻⣷⠿⠛⠉"]),
        // Leave a curl unlit inside the bloom so the petals read in one colour.
        "gentle-shell" => Some(["⢰⣞⠭⢷⡆", "⠲⣌⣿⣡⠖"]),
        "opencode" | "opencode-go" => Some(["⣾⢛⠛⡛⣷", "⠻⡖⠒⢲⠟"]),
        _ => None,
    }
}

/// The fixed palette of the `ROSE` sprite.
pub(super) const ROSE_PALETTE: [(char, (u8, u8, u8)); 5] = [
    ('r', (0xc2, 0x18, 0x5b)),
    ('p', (0xff, 0x1f, 0x7a)),
    ('c', (0x88, 0x0e, 0x4f)),
    ('g', (0x3f, 0x9d, 0x5a)),
    ('s', (0x2e, 0x7d, 0x46)),
];
/// The eye colour of every sprite.
pub(super) const EYE: (u8, u8, u8) = (0x14, 0x18, 0x1e);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Claude,
    Codex,
    Agy,
    Deepseek,
    Opencode,
    Rose,
}

impl Kind {
    pub(super) fn sprite(self) -> &'static Sprite {
        match self {
            Kind::Claude => &CLAUDE,
            Kind::Codex => &CODEX,
            Kind::Agy => &AGY,
            Kind::Deepseek => &DEEPSEEK,
            Kind::Opencode => &OPENCODE,
            Kind::Rose => &ROSE,
        }
    }
}

/// The sprite of a session, with the provider aliases; unknown agents wear `claude`.
pub(super) fn kind_of(agent: &str, source: Option<&str>) -> Kind {
    if source == Some("gentle-shell") {
        return Kind::Rose;
    }
    match agent {
        "codex" | "openai" => Kind::Codex,
        "agy" | "gemini" => Kind::Agy,
        "deepseek" => Kind::Deepseek,
        "opencode" => Kind::Opencode,
        _ => Kind::Claude,
    }
}

fn rgb_of(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (0, 255, 255), // the S19 fallback robot is Cyan
    }
}

/// Mixes a colour towards white (k > 0) or black (k < 0).
fn shade((r, g, b): (u8, u8, u8), k: f64) -> Color {
    let to = if k >= 0.0 { 255.0 } else { 0.0 };
    let mix = |v: u8| (f64::from(v) + (to - f64::from(v)) * k.abs()).round() as u8;
    Color::Rgb(mix(r), mix(g), mix(b))
}

/// The light and the dark part of a mascot whose body is `tone`. By day the light one is less so: it would be lost on a
/// pale ground.
pub(super) fn shades(tone: Color, day: bool) -> [Color; 2] {
    let base = rgb_of(tone);
    [shade(base, if day { 0.3 } else { 0.55 }), shade(base, -0.5)]
}

/// The colour of one cell value for `kind` whose brand colour is `brand`; `None` is transparent.
pub(super) fn palette(kind: Kind, brand: Color) -> impl Fn(char) -> Option<Color> {
    palette_by(kind, brand, false)
}

/// `palette` in the `shades` of the day or of the night.
pub(super) fn palette_by(kind: Kind, tone: Color, day: bool) -> impl Fn(char) -> Option<Color> {
    let base = rgb_of(tone);
    let [light, dark] = shades(tone, day);
    move |ch| {
        if ch == '.' {
            return None;
        }
        if kind == Kind::Rose {
            return ROSE_PALETTE.iter().find(|(c, _)| *c == ch).map(|(_, (r, g, b))| Color::Rgb(*r, *g, *b));
        }
        Some(match ch {
            'a' => light,
            'm' => dark,
            'e' => Color::Rgb(EYE.0, EYE.1, EYE.2),
            _ => Color::Rgb(base.0, base.1, base.2),
        })
    }
}

/// The mascot of a session, ready to draw: 4 lines of 12 cells.
pub(super) fn mascot(agent: &str, source: Option<&str>) -> Vec<Line<'static>> {
    let kind = kind_of(agent, source);
    sprite_lines(kind.sprite(), palette(kind, theme::identity_of(agent, source).color))
}

/// A sprite as `ROWS` lines of `COLS` half-block cells (see the module docs for the transparency rule).
pub(super) fn sprite_lines(sprite: &Sprite, palette: impl Fn(char) -> Option<Color>) -> Vec<Line<'static>> {
    let pixel = |row: usize, col: usize| sprite[row].chars().nth(col).and_then(&palette);
    (0..PIXEL_ROWS / 2)
        .map(|line| {
            let spans = (0..COLS)
                .map(|col| match (pixel(2 * line, col), pixel(2 * line + 1, col)) {
                    (Some(top), Some(bottom)) => Span::styled("▀", Style::new().fg(top).bg(bottom)),
                    (Some(top), None) => Span::styled("▀", Style::new().fg(top)),
                    (None, Some(bottom)) => Span::styled("▄", Style::new().fg(bottom)),
                    (None, None) => Span::raw(" "),
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}
