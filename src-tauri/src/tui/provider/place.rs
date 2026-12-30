//! Where an agent starts: the first step of a launch that the virtual machine can take too. This PC and the virtual
//! machine, one under the other, each with its picture, its name and what it is and comes after Enter. The one under the
//! cursor is lit and has the agent in it; the other one waits, quiet and empty. A window without room for the pictures
//! lists both in two plain rows (`select::line`) that say the same in fewer words.
//!
//! `docs/prototipos/lugar-de-inicio.html` shows both forms, with every agent and in several themes.
use super::super::{select, theme};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// The rows and the cells of a picture: room for the sprite of an agent (`sprite::mascot`).
pub(super) const ROWS: usize = 6;
const COLS: usize = 16;
/// The rows both places take, the free one between them included.
pub(super) const HEIGHT: usize = 2 * ROWS + 1;
/// The cells of a picture before its agent.
const SEAT: usize = 2;
/// The free cells between a picture and its words.
const GAP: usize = 3;
/// The name of the row that starts the agent in the virtual machine.
pub(super) const VM: &str = "vm";

/// One of the places an agent can start in.
pub(super) struct Place {
    /// The name of its row (`ModelRow::name`).
    pub(super) key: &'static str,
    pub(super) name: &'static str,
    /// What it is and what comes next, a line each; `short` says it in one, for a plain row.
    says: [&'static str; 2],
    pub(super) short: &'static str,
    /// The keys of the step while the cursor is on it.
    pub(super) hint: &'static str,
    /// Where the agent works there. `None`: what the request says of this PC (`LaunchFacts::place`).
    pub(super) works: Option<&'static str>,
    picture: [&'static str; ROWS],
    /// The first row of the agent in the picture.
    seat: usize,
    /// The rows the picture gives up at its top when the agent is in it.
    open: usize,
}

pub(super) static PLACES: [Place; 2] = [
    Place {
        key: "local",
        name: "Este PC",
        says: ["Trabaja aquí, en este equipo.", "Ahora eliges el modelo."],
        short: "Aquí mismo. Ahora eliges el modelo.",
        hint: "Enter elige el modelo · Esc cancela",
        works: None,
        picture: [
            " ⣴⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⣦ ",
            " ⣿            ⣿ ",
            " ⣿            ⣿ ",
            " ⣿            ⣿ ",
            " ⣿            ⣿ ",
            "⢤⣿⣶⣶⣶⣶⣖⣒⣒⣲⣶⣶⣶⣶⣿⡤",
        ],
        seat: 1,
        open: 0,
    },
    Place {
        key: VM,
        name: "Máquina virtual",
        says: ["Trabaja en la nube, con el modelo de allí.", "Antes te enseño el encargo y te pido permiso."],
        short: "En la nube. Antes te pido permiso.",
        hint: "Enter pide permiso · Esc cancela",
        works: Some("en la máquina virtual, desde tu último commit; aquí no se crea rama ni carpeta y tus cambios sin commitear no entran"),
        // The agent rides it, over the hollow that its two first rows leave.
        picture: [
            "      ⣀⣀⣀⣀      ",
            "    ⣰⠟⠉  ⠉⠻⣦    ",
            "   ⢰⡏      ⢸⣇⣀⡀ ",
            "⢠⡶⠛⠛⠃      ⠘⠉⠉⠙⣧",
            "⢺⡀             ⣼",
            "⠈⠛⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠞⠁",
        ],
        seat: 0,
        open: 2,
    },
];

/// The cells a row of the window needs for the pictures and everything the places say beside them.
pub(super) fn width() -> usize {
    let said = PLACES.iter().flat_map(|place| [place.name, place.says[0], place.says[1]]).map(select::cells).max().unwrap_or(0);
    select::PAD + COLS + GAP + said + select::EDGE
}

/// The `ROWS` lines of a place with its picture, `width` cells each. `chosen`: the colour of the cursor's mark and the
/// sprite of the agent, for the place under the cursor.
pub(super) fn lines(place: &Place, chosen: Option<(Color, &[Line<'static>])>, width: usize) -> Vec<Line<'static>> {
    let (name, said, dots) = match chosen {
        Some(_) => (Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD), theme::NEUTRAL, theme::NEUTRAL),
        None => (Style::new().fg(theme::NEUTRAL), theme::MUTED, theme::FAINT),
    };
    place.picture.iter().enumerate().map(|(row, picture)| {
        let open = chosen.is_some() && row < place.open;
        let mut cells: Vec<Span> = picture.chars().map(|c| if open { Span::raw(" ") } else { Span::styled(c.to_string(), Style::new().fg(dots)) }).collect();
        // The agent takes the cells it touches: a cell of dots has one ink.
        let agent = chosen.and_then(|(_, sprite)| sprite.get(row.checked_sub(place.seat)?));
        for (col, cell) in agent.into_iter().flat_map(|line| line.spans.iter().enumerate()).filter(|(_, cell)| cell.content != " ") {
            cells[SEAT + col] = cell.clone();
        }
        let mark = match chosen {
            Some((ink, _)) if row == 2 => Span::styled("❯", Style::new().fg(ink).add_modifier(Modifier::BOLD)),
            _ => Span::raw(" "),
        };
        let words = match row {
            1 => Span::styled(place.name, name),
            3 | 4 => Span::styled(place.says[row - 3], Style::new().fg(said)),
            _ => Span::raw(""),
        };
        let rest = width.saturating_sub(select::PAD + COLS + GAP + words.width());
        let spans = [Span::raw(" "), mark, Span::raw(" ")].into_iter().chain(cells).chain([Span::raw(" ".repeat(GAP)), words, Span::raw(" ".repeat(rest))]);
        let line = Line::from(spans.collect::<Vec<_>>());
        if chosen.is_some() { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
    }).collect()
}
