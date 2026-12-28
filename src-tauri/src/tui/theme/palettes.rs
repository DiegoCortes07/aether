//! The palettes `/theme` offers: the three original themes, eight from the visual prototype, then four new gradients.
//! Any palette can dress any interface.
//!
//! A palette is two tables. `colours` has one colour for each entry of `theme::SOURCE`, which is how everything the
//! screen draws with the theme's constants is repainted. `tones` is what the scenes of the designs (`tui::scene`: the
//! planet, the horizon, the colony) are painted with: ramps no constant stands for, so they are asked for by name and
//! are already in the theme's own colours.
//!
//! Selene, Alba, Nácar and Duna are light and each is made from its planet (`daylight`): the sky behind it is the
//! background, its lit side the cards, its ring the user's messages and its shadow the accent. On a ground that pale an
//! accent dark enough to be read is too dark to draw with, and thinned it is a dirty tint, so they have two tones more
//! of each: `Tones::fills` for bars, domes and mascots, and `Day::veils` for the ground of what is said in it.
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
    /// The accents and the agents where the screen draws with them instead of writing: a bar, a dome, a mascot. The
    /// inks themselves, but in the palettes with a `day`.
    pub(in crate::tui) fills: Accents,
    pub(in crate::tui) agent_fills: [Color; 6],
    /// What only the light palettes made from a planet have.
    pub(in crate::tui) day: Option<Day>,
}

/// One colour for each accent of a palette: «here», the second hue and the three states.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tui) struct Accents {
    pub(in crate::tui) accent: Color,
    pub(in crate::tui) accent2: Color,
    pub(in crate::tui) ok: Color,
    pub(in crate::tui) warn: Color,
    pub(in crate::tui) err: Color,
}

/// The light of a palette made from its planet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tui) struct Day {
    /// The sky round the planet, next to it and further out. After that, the background.
    pub(in crate::tui) halo: [Color; 2],
    /// The name AETHER, from its first letter to its last.
    pub(in crate::tui) logo: [Color; 3],
    /// The ground of what is said in each accent: a pill, a question, an error, the selected row.
    pub(in crate::tui) veils: Accents,
}

/// The brand colours of the agents (`identity`), in the order of `Tones::agents`: Claude, Codex, Gentle Shell,
/// Antigravity, OpenCode, DeepSeek.
pub(super) const BRANDS: [Color; 6] = [rgb(244, 140, 95), rgb(66, 214, 166), rgb(255, 46, 136), rgb(187, 150, 255), rgb(122, 166, 255), rgb(77, 107, 254)];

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
        fills: Accents { accent: colours[8], accent2: colours[33], ok: colours[5], warn: colours[6], err: colours[7] },
        agent_fills: agents, day: None,
    };
    Palette { name, colours, tones, dresses_agents: light }
}

/// A palette of the prototype. `ink` is, in its order: sunk, bg, plate, user, line, faint, mute, soft, text, accent,
/// accent2, ok, warn, err. Every entry of `SOURCE` takes the role it has there: whatever says «here» (the halo, the keys,
/// AETHER's own hue) is the one accent, and what is quiet is one of the greys.
const fn dressed(name: &'static str, light: bool, ink: [u32; 14], ramps: Ramps, agents: [u32; 6]) -> Palette {
    let [sunk, bg, plate, user, line, faint, mute, soft, text, accent, accent2, ok, warn, err] = hexes(ink);
    let colours = [
        // CANVAS, SURFACE, BORDER, FOCUS, CYAN, EMERALD, AMBER, RUBY
        bg, plate, line, accent, accent, ok, warn, err,
        // LAVENDER, TEXT, MUTED, FAINT, SELECTED_BG, USER_BG, PILL_BG, TRACK
        accent, text, mute, faint, blend(bg, accent, 14), user, blend(bg, line, 55), line,
        // SHADOW, NEUTRAL, CALM
        sunk, soft, blend(faint, accent, 35),
        // The chat: its code, its chip, warm bold emphasis, inline code, a string and a number
        sunk, blend(soft, text, 50), plate, blend(warn, text, 35), accent2, ok, warn,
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
        fills: Accents { accent, accent2, ok, warn, err }, agent_fills: hexes(agents), day: None,
    };
    Palette { name, colours, tones, dresses_agents: true }
}

/// What a light palette made from its planet has besides its inks and its ramps. `veils` and `fills` are in the order of
/// the last inks: accent, accent2, ok, warn, err.
struct Light {
    gold: u32,
    veils: [u32; 5],
    fills: [u32; 5],
    halo: [u32; 2],
    logo: [u32; 3],
}

const fn accents(values: [u32; 5]) -> Accents {
    let [accent, accent2, ok, warn, err] = hexes(values);
    Accents { accent, accent2, ok, warn, err }
}

/// A light palette made from its planet: `dressed`, with a gold of its own for strong words and for news, and with the
/// two tones more of each accent (`Tones::fills`, `Day::veils`).
const fn daylight(name: &'static str, ink: [u32; 14], light: Light, ramps: Ramps) -> Palette {
    let mut palette = dressed(name, true, ink, ramps, LIGHT_AGENTS);
    let (gold, veils, fills) = (hex(light.gold), accents(light.veils), accents(light.fills));
    // SELECTED_BG; CALM, which only ever draws; STRONG and GOLD; BRIGHT_STAR, which in the tone of the text would pass
    // for a letter.
    palette.colours[12] = veils.accent;
    palette.colours[18] = fills.accent;
    palette.colours[22] = gold;
    palette.colours[34] = gold;
    palette.colours[32] = palette.tones.accent;
    palette.tones.fills = fills;
    palette.tones.agent_fills = hexes(LIGHT_FILLS);
    palette.tones.day = Some(Day { halo: hexes(light.halo), logo: hexes(light.logo), veils });
    palette
}

const DARK_AGENTS: [u32; 6] = [0xf0936a, 0x52d0a6, 0xff6aa8, 0xb79bff, 0x7fb0ff, 0x8b9dff];
/// The agents by day: what is written in their colour, and what is drawn with it.
const LIGHT_AGENTS: [u32; 6] = [0xbd4500, 0x007c56, 0xd30070, 0x8e32fc, 0x006dc6, 0x4954ff];
const LIGHT_FILLS: [u32; 6] = [0xe35604, 0x009669, 0xfe0788, 0x9d61ff, 0x0085ee, 0x6077ff];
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
    written("claro", true,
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
        // Use the deep brand inks on every surface, including badges and the roster.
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
    // The Moon in the sky of a day: periwinkle blue, ultramarine ink and a rose ring.
    daylight("selene",
        [0xe0e4fb, 0xedf0fd, 0xfcfcff, 0xe8d7ff, 0xc0c7eb, 0x8d96d3, 0x555b8d, 0x343a6c, 0x0e1037, 0x373eff, 0xb700a1, 0x007149, 0xa34700, 0xc60039],
        Light {
            gold: 0x875800, veils: [0xd6deff, 0xf7d8f3, 0xc3f5de, 0xffe5c6, 0xffdcdf], fills: [0x6280ff, 0xe83fcf, 0x009d67, 0xde6715, 0xff3c5b],
            halo: [0x718fff, 0xd4c8ff], logo: [0x3436fe, 0x922bf6, 0xe22ab7],
        },
        Ramps { planet: [0x332492, 0x6461da, 0xb7b6f6, 0xeae8ff, 0xfefdff], ring: [0xffb0ed, 0xb500c1], sky: [0xedf0fd, 0xd3d3ff, 0x9eaeff, 0x6d86ff, 0xe0befa, 0xfffdff] }),
    // The first light of the day: a rose sky, magenta to act and an apricot ring.
    daylight("alba",
        [0xfae0ee, 0xffefee, 0xfffcfa, 0xffdcbb, 0xf3c0c8, 0xde879f, 0x934968, 0x6c294d, 0x320523, 0xbc0077, 0xc52600, 0x00704b, 0xa04900, 0xc6002b],
        Light {
            gold: 0x8b5600, veils: [0xffd3e6, 0xffded5, 0xcef4de, 0xffe8c2, 0xffdada], fills: [0xfc32a5, 0xf35536, 0x009e6c, 0xda6c1f, 0xff4351],
            halo: [0xf68dc1, 0xffcdc4], logo: [0xb500a0, 0xf51f6d, 0xfd8537],
        },
        Ramps { planet: [0x670463, 0xca007f, 0xff7e77, 0xffd1a1, 0xfff9e1], ring: [0xffa566, 0x9e08a8], sky: [0xffefee, 0xffcee4, 0xffa6c1, 0xff8386, 0xffc898, 0xfffcf0] }),
    // Mother-of-pearl: water-green light, deep teal and a berry gleam.
    daylight("nácar",
        [0xd1f0ed, 0xe7f8f6, 0xfafefd, 0xfedeec, 0xa5dad6, 0x5ab2b2, 0x1e6c79, 0x004b59, 0x00242d, 0x006d7d, 0xc50081, 0x007634, 0xa34e00, 0xcc003b],
        Light {
            gold: 0x8b5e00, veils: [0xb9eff1, 0xffddec, 0xc4f6d4, 0xffe8c4, 0xffdcdf], fills: [0x009ab0, 0xf93daa, 0x22a14f, 0xd67128, 0xff455f],
            halo: [0x65d7cc, 0xbbeeea], logo: [0x008092, 0x6572e4, 0xe833ad],
        },
        Ramps { planet: [0x004982, 0x526ac3, 0xd094dd, 0xffd8e9, 0xfffbf5], ring: [0xffcde8, 0xcf2099], sky: [0xe7f8f6, 0xb8eee9, 0x72ddd3, 0x31c7d5, 0xf9caed, 0xfffdfe] }),
    // Sand with a violet shade: ivory light, an orange planet and a rust ring.
    daylight("duna",
        [0xf6e2be, 0xfbf0d9, 0xfffcf4, 0xebd6f9, 0xe8c58f, 0xcf8e52, 0x875059, 0x5a355c, 0x241335, 0x6633f3, 0xb93800, 0x007131, 0x9d4b00, 0xc50032],
        Light {
            gold: 0x865800, veils: [0xe1dafe, 0xffded0, 0xcef4ce, 0xffe4b7, 0xffd8d6], fills: [0x8776ff, 0xec5a29, 0x389c56, 0xd86c15, 0xfc4357],
            halo: [0xa799f1, 0xffc6ce], logo: [0x652ee6, 0xd42281, 0xf4741e],
        },
        Ramps { planet: [0x44206f, 0xa53473, 0xee7233, 0xffc673, 0xfff7dd], ring: [0xdd4115, 0x5325af], sky: [0xfbf0d9, 0xffd8af, 0xffb68a, 0xfe7b63, 0xffd484, 0xfffcf0] }),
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
