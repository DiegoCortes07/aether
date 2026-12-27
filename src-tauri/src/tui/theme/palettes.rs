//! The palettes `/theme` offers: the three original themes, eight from the visual prototype, then four new gradients.
//! Any palette can dress any interface.
//!
//! A palette is two tables. `colours` has one colour for each entry of `theme::SOURCE`, which is how everything the
//! screen draws with the theme's constants is repainted. `tones` is what the scenes of the designs (`tui::scene`: the
//! planet, the horizon, the colony) are painted with: ramps no constant stands for, so they are asked for by name and
//! are already in the theme's own colours.
use super::*;

/// One theme: its name, as `/theme` takes it, what each entry of `SOURCE` becomes and what the scenes are painted with.
pub(super) struct Palette {
    pub(super) name: &'static str,
    pub(super) colours: [Color; 35],
    pub(super) tones: Tones,
    /// Whether the agents wear the colours of `tones.agents` in it, instead of the ones of their brands.
    pub(super) dresses_agents: bool,
}

/// The colours the scenes of the designs are painted with, in the theme in use. `sunk`, `bg` and `plate` are three
/// depths; `line` and `faint` are for rules and marks, never for words; `mute`, `soft` and `text` are three weights of
/// ink; `accent` is the one colour that means «here» and `accent2` the second hue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tui) struct Tones {
    /// A light background: a sky with no stars.
    pub(in crate::tui) light: bool,
    pub(in crate::tui) sunk: Color,
    pub(in crate::tui) bg: Color,
    pub(in crate::tui) plate: Color,
    pub(in crate::tui) line: Color,
    pub(in crate::tui) faint: Color,
    pub(in crate::tui) mute: Color,
    pub(in crate::tui) soft: Color,
    pub(in crate::tui) text: Color,
    pub(in crate::tui) accent: Color,
    pub(in crate::tui) accent2: Color,
    pub(in crate::tui) ok: Color,
    pub(in crate::tui) warn: Color,
    pub(in crate::tui) err: Color,
    /// From its shade to its light.
    pub(in crate::tui) planet: [Color; 5],
    /// Its far side and its near one.
    pub(in crate::tui) ring: [Color; 2],
    /// From the background to the source of the light.
    pub(in crate::tui) sky: [Color; 6],
    /// One for each entry of `BRANDS`.
    pub(in crate::tui) agents: [Color; 6],
}

/// The brand colours of the agents (`identity`), in the order of `Tones::agents`: Claude, Codex, Gentle Shell,
/// Antigravity, OpenCode, DeepSeek.
pub(super) const BRANDS: [Color; 6] = [rgb(244, 140, 95), rgb(66, 214, 166), rgb(255, 46, 136), rgb(187, 150, 255), rgb(122, 166, 255), rgb(77, 107, 254)];

/// The theme with a light background.
pub(super) const LIGHT: &str = "claro";

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

/// `0xrrggbb`.
const fn hex(value: u32) -> Color {
    Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

const fn hexes<const N: usize>(values: [u32; N]) -> [Color; N] {
    let mut out = [Color::Reset; N];
    let mut i = 0;
    while i < N {
        out[i] = hex(values[i]);
        i += 1;
    }
    out
}

/// `a` moved `percent` hundredths of the way towards `b`: `theme::mix` for a table built by the compiler.
const fn blend(a: Color, b: Color, percent: u16) -> Color {
    const fn step(a: u8, b: u8, percent: u16) -> u8 {
        ((a as u16 * (100 - percent) + b as u16 * percent + 50) / 100) as u8
    }
    match a {
        Color::Rgb(ar, ag, ab) => match b {
            Color::Rgb(br, bg, bb) => Color::Rgb(step(ar, br, percent), step(ag, bg, percent), step(ab, bb, percent)),
            _ => a,
        },
        _ => a,
    }
}

/// The ramps of a palette's scenes, from their dark end to their light one.
struct Ramps {
    planet: [u32; 5],
    ring: [u32; 2],
    sky: [u32; 6],
}

/// One of the terminal's own palettes: its table, written out, and scenes whose flat colours are the table's.
const fn written(name: &'static str, light: bool, colours: [Color; 35], ramps: Ramps, agents: [Color; 6]) -> Palette {
    let mut sky = hexes(ramps.sky);
    // The sky starts at the very background it is painted over.
    sky[0] = colours[0];
    let tones = Tones {
        light,
        sunk: colours[19], bg: colours[0], plate: colours[1], line: colours[2], faint: colours[11],
        mute: colours[10], soft: colours[17], text: colours[9], accent: colours[8], accent2: colours[33],
        ok: colours[5], warn: colours[6], err: colours[7],
        planet: hexes(ramps.planet), ring: hexes(ramps.ring), sky, agents,
    };
    Palette { name, colours, tones, dresses_agents: false }
}

/// A palette of the prototype. `ink` is, in its order: sunk, bg, plate, user, line, faint, mute, soft, text, accent,
/// accent2, ok, warn, err. Every entry of `SOURCE` takes the role it has there: whatever says «here» (the halo, the keys,
/// AETHER's own hue) is the one accent, and what is quiet is one of the greys. The words of a warning or an error are a
/// little deeper than the prototype's on a light background, so they read on their own tints too.
const fn dressed(name: &'static str, light: bool, ink: [u32; 14], ramps: Ramps, agents: [u32; 6]) -> Palette {
    let [sunk, bg, plate, user, line, faint, mute, soft, text, accent, accent2, ok, warn, err] = hexes(ink);
    let deep = if light { 10 } else { 0 };
    let (warn_ink, err_ink) = (blend(warn, text, deep), blend(err, text, deep));
    let colours = [
        // CANVAS, SURFACE, BORDER, FOCUS, CYAN, EMERALD, AMBER, RUBY
        bg, plate, line, accent, accent, ok, warn_ink, err_ink,
        // LAVENDER, TEXT, MUTED, FAINT, SELECTED_BG, USER_BG, PILL_BG, TRACK
        accent, text, mute, faint, blend(bg, accent, 14), user, blend(bg, line, 55), line,
        // SHADOW, NEUTRAL, CALM
        sunk, soft, blend(faint, accent, 35),
        // The chat: its code, its chip, warm bold emphasis, inline code, a string and a number
        sunk, blend(soft, text, 50), plate, blend(warn, text, 35), accent2, ok, warn_ink,
        // The three accents of the prose
        blend(accent, soft, 40), blend(accent2, soft, 40), blend(warn, soft, 50),
        // The night, its two star colours, the bright star and the ring
        bg, faint, blend(bg, accent2, 50), blend(text, accent, 15), accent2,
        // GOLD
        blend(warn, text, 35),
    ];
    let tones = Tones {
        light, sunk, bg, plate, line, faint, mute, soft, text, accent, accent2, ok, warn, err,
        planet: hexes(ramps.planet), ring: hexes(ramps.ring), sky: hexes(ramps.sky), agents: hexes(agents),
    };
    Palette { name, colours, tones, dresses_agents: true }
}

const DARK_AGENTS: [u32; 6] = [0xf0936a, 0x52d0a6, 0xff6aa8, 0xb79bff, 0x7fb0ff, 0x8b9dff];
const LIGHT_AGENTS: [u32; 6] = [0xa8431a, 0x00694a, 0xb01259, 0x6338b8, 0x1b56b0, 0x3a4ed0];
const NIGHT_AGENTS: [u32; 6] = [0xffb998, 0x86f2cc, 0xffaed0, 0xdccdff, 0xb4d4ff, 0xc8d0ff];

/// The palettes, the default first. Contrast is pinned for each by `theme/tests.rs`.
pub(super) static PALETTES: [Palette; 15] = [
    written("constelación", false, SOURCE,
        Ramps { planet: [0x2a2058, 0x5a45a0, 0x9078d8, 0xcdb4ff, 0xf0dcd8], ring: [0x965a8c, 0xffafe1], sky: [0x0b0d12, 0x1f1b40, 0x4a3a8c, 0x9a6cc8, 0xffafe1, 0xfff0e6] },
        BRANDS),
    // Black backgrounds, white text, brighter accents and borders.
    written("alto-contraste", false,
        [
            rgb(0, 0, 0), rgb(14, 14, 18), rgb(150, 150, 170), rgb(215, 185, 255), rgb(0, 230, 255), rgb(0, 240, 160), rgb(255, 214, 0), rgb(255, 110, 110),
            rgb(220, 195, 255), rgb(255, 255, 255), rgb(190, 190, 200), rgb(110, 110, 125), rgb(30, 40, 90), rgb(34, 42, 96), rgb(40, 40, 52), rgb(45, 45, 55),
            rgb(0, 0, 0), rgb(225, 225, 235), rgb(160, 140, 220),
            rgb(10, 10, 12), rgb(205, 232, 255), rgb(36, 36, 72), rgb(255, 228, 160), rgb(150, 232, 255), rgb(175, 245, 195), rgb(255, 210, 150), rgb(215, 200, 250),
            rgb(175, 220, 235), rgb(240, 210, 185),
            rgb(0, 0, 0), rgb(95, 155, 195), rgb(205, 125, 175), rgb(255, 255, 255), rgb(255, 175, 225),
            rgb(255, 224, 130),
        ],
        Ramps { planet: [0x2a2058, 0x5a45a0, 0x9078d8, 0xcdb4ff, 0xf0dcd8], ring: [0x965a8c, 0xffafe1], sky: [0x000000, 0x1a1040, 0x4a30a0, 0xa070f0, 0xffafe1, 0xffffff] },
        BRANDS),
    // A light background: near-white canvas and bars, dark text, deep accents.
    written(LIGHT, true,
        [
            rgb(250, 250, 252), rgb(242, 243, 248), rgb(176, 180, 198), rgb(88, 40, 180), rgb(0, 76, 116), rgb(0, 88, 58), rgb(112, 60, 0), rgb(160, 16, 34),
            rgb(84, 40, 172), rgb(18, 20, 32), rgb(84, 90, 110), rgb(204, 208, 220), rgb(230, 235, 250), rgb(221, 228, 247), rgb(232, 235, 244), rgb(225, 228, 236),
            rgb(196, 200, 210), rgb(48, 52, 72), rgb(150, 135, 200),
            rgb(238, 240, 246), rgb(25, 60, 120), rgb(225, 229, 245), rgb(120, 70, 0), rgb(0, 85, 130), rgb(20, 105, 50), rgb(150, 70, 0), rgb(90, 70, 150),
            rgb(30, 95, 120), rgb(130, 80, 40),
            rgb(247, 248, 252), rgb(100, 150, 180), rgb(190, 120, 160), rgb(90, 80, 160), rgb(200, 60, 140),
            rgb(116, 80, 0),
        ],
        Ramps { planet: [0x3c3060, 0x7a68a8, 0xb0a4d8, 0xd8d0f0, 0xffffff], ring: [0xb89ad8, 0xc83c8c], sky: [0xfafafc, 0xe0e2fa, 0xbcb4f2, 0xa184e0, 0xc84a9c, 0x5828b4] },
        // The deep ones `identity_ink` writes with on this theme.
        [rgb(168, 66, 20), rgb(0, 104, 76), rgb(186, 16, 92), rgb(88, 40, 180), rgb(30, 86, 190), rgb(52, 78, 214)]),
    // Aubergine, lavender to act and the ring's pink as a second voice.
    dressed("nebulosa", false,
        [0x0a0712, 0x100c1a, 0x1b162a, 0x2c2345, 0x382f52, 0x5f5480, 0xa49abf, 0xcbc3e0, 0xf7f3ff, 0xbfa6ff, 0xff9fcb, 0x7fdcb0, 0xffc774, 0xff8088],
        Ramps { planet: [0x1e1440, 0x43307f, 0x7b5fc9, 0xb79cf5, 0xf3e6ff], ring: [0x8a4a86, 0xffb3d9], sky: [0x100c1a, 0x2a1a4a, 0x5b3390, 0xb45fc0, 0xff9fcb, 0xfff0e6] },
        DARK_AGENTS),
    // The blue of a closed night and one warm star.
    dressed("medianoche", false,
        [0x060b18, 0x0a1122, 0x131e38, 0x1c2d56, 0x273963, 0x4c6596, 0x93a6ca, 0xbfcde8, 0xf2f6ff, 0x8ab8ff, 0xffd08a, 0x78d8b4, 0xffc46b, 0xff8a8a],
        Ramps { planet: [0x0c1a3c, 0x1f3f7c, 0x3f74c4, 0x86b6f2, 0xeaf5ff], ring: [0x8a6d44, 0xffd9a0], sky: [0x0a1122, 0x12265a, 0x2456a8, 0x5fa0ea, 0xffd9a0, 0xfffaf0] },
        DARK_AGENTS),
    // Almost black, neutral greys and the gold of the corona.
    dressed("eclipse", false,
        [0x000000, 0x0c0c0d, 0x1a1a1b, 0x282725, 0x353431, 0x625f5a, 0xa5a29b, 0xd2cfc8, 0xfdfbf6, 0xf5bd5a, 0xffe2a8, 0xa9cf9a, 0xff9a55, 0xff7b6d],
        Ramps { planet: [0x141311, 0x34302a, 0x6d655a, 0xb5ab9b, 0xf7f1e6], ring: [0x7a5c2c, 0xf5bd5a], sky: [0x0c0c0d, 0x2a1a08, 0x6e440f, 0xc98425, 0xffd07a, 0xfffaf0] },
        [0xe59a78, 0x86c7ae, 0xe58bb0, 0xb9a8e6, 0x93b4e6, 0x9aa6e6]),
    // Polar green over deep water, with a thread of violet.
    dressed("aurora", false,
        [0x031012, 0x06171a, 0x0e272b, 0x14393e, 0x1f454b, 0x44757a, 0x8db4b6, 0xbddad8, 0xf0fbf8, 0x6fe6b8, 0xb3a2ff, 0x9ae88f, 0xf7cf74, 0xff8f87],
        Ramps { planet: [0x06282c, 0x0f5a58, 0x2b9a86, 0x7fe0bd, 0xeffff6], ring: [0x5a4aa8, 0xb3a2ff], sky: [0x06171a, 0x0c3540, 0x2f4a9a, 0x2fae8a, 0x8ff0c0, 0xf4fff8] },
        DARK_AGENTS),
    // Red earth and blue light: on Mars the sunsets are blue.
    dressed("marte", false,
        [0x120908, 0x1b0f0d, 0x2b1915, 0x3d241d, 0x53332a, 0x8a5b4e, 0xc6a193, 0xe5cabf, 0xfff4ed, 0x8fcbe8, 0xff9b6b, 0xa8d39a, 0xffc861, 0xff8475],
        Ramps { planet: [0x3a140c, 0x7c2f1a, 0xbb5a30, 0xe99a63, 0xffe3c4], ring: [0x4f7f96, 0xb6e1f4], sky: [0x1b0f0d, 0x4a2118, 0x8f4a34, 0xc98a72, 0x9fcbe0, 0xf2fbff] },
        DARK_AGENTS),
    // Neither black nor grey: full blue, white ink and a signal's yellow.
    dressed("cobalto", false,
        [0x0f2066, 0x14297a, 0x1d3795, 0x2845ad, 0x3d5ac0, 0x748de2, 0xbccaf8, 0xd9e2fc, 0xffffff, 0xffe45c, 0xff9ec4, 0x8df0c0, 0xffb45c, 0xffb0b0],
        Ramps { planet: [0x0f2066, 0x2c4fc4, 0x6f92f0, 0xb9cdfc, 0xffffff], ring: [0xb89a2c, 0xffe45c], sky: [0x14297a, 0x2a49b4, 0x5f82ee, 0xa9c2ff, 0xffe45c, 0xffffff] },
        NIGHT_AGENTS),
    // Light, as the Moon at noon: cold grey, dark ink and ultramarine.
    dressed("selene", true,
        [0xdee1e8, 0xeceef2, 0xf9fafc, 0xd0d8f1, 0xc0c6d3, 0x959dae, 0x535b6e, 0x363d50, 0x10141f, 0x2b3ec4, 0xa82a73, 0x0b6144, 0x7d4900, 0xab1b2a],
        Ramps { planet: [0x4a5168, 0x7d859c, 0xadb4c6, 0xd3d8e4, 0xffffff], ring: [0x8f9bef, 0x2f43d0], sky: [0xeceef2, 0xdbe0f4, 0xb9c5f7, 0x8ea0f5, 0x5a6eea, 0x2f43d0] },
        LIGHT_AGENTS),
    // Light and warm: the first pink of the day, with plum to act.
    dressed("alba", true,
        [0xecdfe7, 0xf7eff3, 0xfffafc, 0xedd2e3, 0xd9bfce, 0xb08aa0, 0x6d4e62, 0x4c3344, 0x210f1c, 0x902267, 0xb9431f, 0x14603f, 0x824300, 0xa81a34],
        Ramps { planet: [0x6b2c5e, 0xb0527f, 0xe88a90, 0xfbbf9f, 0xfff0dc], ring: [0xd98ab2, 0x9c2670], sky: [0xf7eff3, 0xfbdde0, 0xfcc1b8, 0xf79a9a, 0xd9638f, 0x9c2670] },
        LIGHT_AGENTS),
    // Sea glass, deep teal and a berry note, with a tide of mint through the sky.
    dressed("nácar", true,
        [0xd9e7e2, 0xf0f7f4, 0xfcfffd, 0xdcece7, 0xb5cbc4, 0x86a99f, 0x3e5953, 0x30423e, 0x102423, 0x004e4a, 0x92234e, 0x155d40, 0x784316, 0x942d3d],
        Ramps { planet: [0x17413d, 0x27766d, 0x57aa98, 0x9ed7c6, 0xf4fff9], ring: [0x9c6a8f, 0xb83f72], sky: [0xf0f7f4, 0xd9eee7, 0xa9d9cf, 0x66bdb1, 0x398f8a, 0xa3315c] },
        LIGHT_AGENTS),
    // Sun-warmed ivory, indigo shade and a rust-coloured horizon.
    dressed("duna", true,
        [0xe9dfc9, 0xf6f0e2, 0xfff9ec, 0xebe2d8, 0xc9bda4, 0x9f9279, 0x574d40, 0x453c32, 0x28231f, 0x303d92, 0x8d381d, 0x20583d, 0x794113, 0x932c3d],
        Ramps { planet: [0x3c315c, 0x62508d, 0x9480ba, 0xd5b99b, 0xfff2d5], ring: [0xb56d44, 0xe7a26d], sky: [0xf6f0e2, 0xf0ddba, 0xe7bf8e, 0xc9794d, 0x6d5da1, 0x35469b] },
        LIGHT_AGENTS),
    // Mangrove shade with nectarine light and a cool mint tide.
    dressed("manglar", false,
        [0x04110e, 0x091b16, 0x10271f, 0x18382b, 0x244336, 0x4d7864, 0x91b49f, 0xc4ddcb, 0xf0f8ef, 0xffad74, 0x8ce1bd, 0x79d2a0, 0xe8bd72, 0xff8588],
        Ramps { planet: [0x06251c, 0x14523d, 0x318b61, 0x83c996, 0xe5f5d2], ring: [0x5d9c81, 0x99e0c3], sky: [0x091b16, 0x10362a, 0x17664d, 0x3d9870, 0xffad74, 0xf2ffe9] },
        NIGHT_AGENTS),
    // Plum velvet, coral sparks and an ice-blue edge to the night.
    dressed("prisma", false,
        [0x0e0915, 0x180f20, 0x25152e, 0x35203f, 0x49304f, 0x795f83, 0xb5a0bd, 0xd9c9df, 0xfbf2ff, 0xff8c85, 0x9bdcf5, 0x8dd9b8, 0xffb46c, 0xff858e],
        Ramps { planet: [0x1c102c, 0x542c63, 0x934e8c, 0xd583a8, 0xf5d8e7], ring: [0x8e5980, 0x9bdcf5], sky: [0x180f20, 0x382044, 0x67345f, 0xa34e72, 0xff8c85, 0xc4e9ff] },
        NIGHT_AGENTS),
];
