//! The language the model acts in: one command per line, run as soon as the line is complete.
use crate::{Act, Button, Chord, Key, Line, Spot};

const MAX_TEXT: usize = 2000;
const MAX_NOTCHES: u32 = 30;
const MAX_TIMES: u32 = 20;
const MAX_WAIT: u32 = 10_000;
/// Notches of a `scroll down` that does not say how far.
const SOME_NOTCHES: u32 = 3;

/// The driver and external agents have exactly the same terminal contract.
pub(crate) const CONSOLES: &str = r"Terminals: open terminal (CMD), open powershell or open pwsh. Check the prompt. Use type COMMAND\n for one user-reviewed line with Enter; verify fresh output, not old results. Never use other terminals or Aether.";

/// Every command, how it is written and what it does. The system prompt and the errors are made from this list alone.
const FORMS: &[(&str, &str)] = &[
    ("click X Y [right|middle|double|triple]", "press and let go on that point"),
    ("move X Y", "point without pressing, for a tooltip or a menu that opens by itself"),
    ("drag X1 Y1 X2 Y2 [X3 Y3]", "press on the first point, pass by the others, let go on the last"),
    ("scroll down|up|left|right N [X Y]", "N wheel notches, 1 to 30, over X Y"),
    ("type TEXT", r"write TEXT as it is where the caret is; \n is Enter, \t is Tab, \\ is one backslash"),
    ("key CHORD [N]", "ctrl+l, ctrl+shift+t, alt+f4, enter, esc, tab, down, pagedown, win; N times, 1 to 20"),
    ("open APP", "start an application, or bring it forward when it is open"),
    ("focus WINDOW", "bring forward the window with that title or application"),
    ("wait MS", "until the screen changes, at most MS milliseconds, 1 to 10000"),
    ("zoom X1 Y1 X2 Y2", "see that region in full detail"),
    ("monitor N", "look at another monitor from now on"),
    ("say TEXT", "a few words for the user; the task goes on"),
    ("ask TEXT", "a question for the user that the task cannot go on without"),
    ("done TEXT", "only after checking every requested result"),
    ("fail TEXT", "the task cannot be finished: why"),
];

/// Lower case and without accents: how names, phrases and keys are compared, since people write them either way.
pub(crate) fn plain(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).filter_map(|c| Some(match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        // An accent written as a character of its own.
        '\u{300}'..='\u{36f}' => return None,
        c => c,
    })).collect()
}

/// Characters that are not text: they would act on whatever receives them, or make a line read as something else.
fn unwritable(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t') || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The start of what the model wrote, safe to repeat in an error.
fn quote(text: &str) -> String {
    let clean: String = text.trim().chars().filter(|c| !unwritable(*c)).collect();
    let short: String = clean.chars().take(40).collect();
    if short.len() < clean.len() { format!("\"{short}…\"") } else { format!("\"{short}\"") }
}

fn usage(word: &str, problem: &str) -> String {
    let form = FORMS.iter().map(|(form, _)| *form).find(|form| form.split(' ').next() == Some(word)).unwrap_or(word);
    format!("{problem}. Write it as: {form}")
}

/// Drops what models put before a command when they write a list.
fn unlisted(text: &str) -> &str {
    let text = text.trim_start();
    if let Some(rest) = ["- ", "* ", "• "].iter().find_map(|mark| text.strip_prefix(mark)) { return rest.trim_start(); }
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match text[digits..].strip_prefix(['.', ')']) {
        Some(rest) if digits > 0 && rest.starts_with(' ') => rest.trim_start(),
        _ => text,
    }
}

/// What is inside a pair of quotes around the whole text, or `None` when they are part of it.
fn unquoted(text: &str) -> Option<&str> {
    let text = text.trim();
    let mark = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = text.strip_prefix(mark)?.strip_suffix(mark)?;
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        // A backslash takes the next character with it, so the closing quote is not one when a backslash comes before.
        if c == mark || (c == '\\' && chars.next().is_none()) { return None; }
    }
    Some(inner)
}

fn unescaped(text: &str, quoted: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = if c != '\\' { None } else {
            match chars.peek() {
                Some('n') => Some('\n'),
                Some('t') => Some('\t'),
                Some('\\') => Some('\\'),
                Some(&mark @ ('"' | '\'')) if quoted => Some(mark),
                _ => None,
            }
        };
        if escaped.is_some() { chars.next(); }
        out.push(escaped.unwrap_or(c));
    }
    out
}

/// What follows the command word when it is free text, as it was written: only the separator that belongs to the command goes.
fn argument(rest: &str) -> Option<&str> {
    if let Some(inner) = rest.strip_prefix('(').and_then(|r| r.trim_end().strip_suffix(')')) { return Some(inner); }
    if let Some(after) = rest.strip_prefix(':') { return Some(after.strip_prefix(' ').unwrap_or(after)); }
    let mut chars = rest.chars();
    match chars.next() {
        None => Some(""),
        Some(c) if c.is_whitespace() => Some(chars.as_str()),
        // «done.» and «done!» are the word alone.
        Some('.' | '!') if chars.as_str().trim().is_empty() => Some(""),
        Some(_) => None,
    }
}

fn free(word: &str, text: &str) -> Result<String, String> {
    let (inner, quoted) = match unquoted(text) { Some(inner) => (inner, true), None => (text, false) };
    // The spaces around what is typed may be meant. Around a name or a message they never are.
    let text = if word == "type" { unescaped(inner, quoted).replace("\r\n", "\n") } else { inner.trim().to_owned() };
    if text.is_empty() && !matches!(word, "done" | "fail") { return Err(usage(word, &format!("{word} needs what comes after it"))); }
    if text.chars().any(unwritable) { return Err("the text has a control character or one that changes the writing direction: leave it out".into()); }
    let length = text.chars().count();
    if length > MAX_TEXT { return Err(format!("the text has {length} characters and the most is {MAX_TEXT}: split it over several lines")); }
    Ok(text)
}

/// A number in the units of the image, whatever its range: only `geometry` knows which one that is.
fn number(word: &str, text: &str) -> Result<f64, String> {
    text.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| usage(word, &format!("{} is not a number", quote(text))))
}

fn whole(word: &str, name: &str, value: f64, low: u32, high: u32) -> Result<u32, String> {
    if value.fract() == 0.0 && (f64::from(low)..=f64::from(high)).contains(&value) { return Ok(value as u32); }
    Err(usage(word, &format!("{name} is a whole number from {low} to {high}, not {value}")))
}

fn spots(word: &str, numbers: &[f64]) -> Result<Vec<Spot>, String> {
    if numbers.is_empty() || !numbers.len().is_multiple_of(2) { return Err(usage(word, "every point needs an X and a Y")); }
    Ok(numbers.as_chunks().0.iter().map(|&[x, y]| Spot { x, y }).collect())
}

fn key(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (!c.is_whitespace() && !c.is_control() && !unwritable(c)).then_some(Key::Char(c));
    }
    let name: String = plain(name).chars().filter(|c| !matches!(c, '_' | '-')).collect();
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) { return (1..=24).contains(&n).then_some(Key::F(n)); }
    Some(match name.as_str() {
        "enter" | "return" | "intro" => Key::Enter,
        "tab" | "tabulador" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "backspace" | "retroceso" => Key::Backspace,
        "delete" | "del" | "supr" | "suprimir" => Key::Delete,
        "insert" | "ins" | "insertar" => Key::Insert,
        "space" | "spacebar" | "espacio" | "barraespaciadora" => Key::Space,
        "up" | "arrowup" | "uparrow" | "arriba" | "flechaarriba" => Key::Up,
        "down" | "arrowdown" | "downarrow" | "abajo" | "flechaabajo" => Key::Down,
        "left" | "arrowleft" | "leftarrow" | "izquierda" | "flechaizquierda" => Key::Left,
        "right" | "arrowright" | "rightarrow" | "derecha" | "flechaderecha" => Key::Right,
        "home" | "inicio" => Key::Home,
        "end" | "fin" => Key::End,
        "pageup" | "pgup" | "repag" => Key::PageUp,
        "pagedown" | "pgdn" | "pgdown" | "avpag" => Key::PageDown,
        "win" | "windows" | "super" | "meta" => Key::Win,
        "plus" | "mas" => Key::Char('+'),
        "minus" | "menos" => Key::Char('-'),
        _ => return None,
    })
}

fn chord(text: &str) -> Option<Chord> {
    let text = text.to_lowercase();
    // «ctrl++» is ctrl with the plus key.
    let (modifiers, last) = match text.strip_suffix('+') {
        Some(rest) if rest.is_empty() || rest.ends_with('+') => (rest, "+"),
        _ => text.rsplit_once('+').unwrap_or(("", &text)),
    };
    let mut chord = Chord { ctrl: false, alt: false, shift: false, win: false, key: key(last)? };
    for name in modifiers.split('+').filter(|name| !name.is_empty()) {
        match plain(name).as_str() {
            "ctrl" | "control" => chord.ctrl = true,
            "alt" => chord.alt = true,
            "shift" | "mayus" | "mayusculas" => chord.shift = true,
            "win" | "windows" | "super" | "meta" => chord.win = true,
            _ => return None,
        }
    }
    Some(chord)
}

fn press(rest: &str) -> Result<Act<Spot>, String> {
    let rest = argument(rest).unwrap_or(rest);
    let rest = unquoted(rest).unwrap_or(rest);
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    // A full stop ends the sentence unless it is the key itself, as in «ctrl+.».
    if let Some(last) = words.last_mut() { if last.len() > 1 && !last.ends_with("+.") { *last = last.trim_end_matches('.'); } }
    let mut times = 1;
    if let [.., before, last] = words[..] {
        // In «ctrl + 5» the number is the key: the plus before it still waits for one.
        let open = before.ends_with('+') && !before.ends_with("++");
        if let (false, Ok(n)) = (open, last.parse::<f64>()) {
            times = whole("key", "N", n, 1, MAX_TIMES)?;
            words.pop();
        }
    }
    // Joined because people write «page down» and «ctrl + l».
    let name = words.concat();
    let chord = chord(&name).ok_or_else(|| usage("key", &format!("{} is not a key or a chord of one key", quote(rest))))?;
    Ok(Act::Press { chord, times: times as u8 })
}

fn pointed(word: &str, rest: &str, extra: &str) -> Result<Line, String> {
    let rest = rest.to_lowercase();
    let words: Vec<&str> = rest.trim_end().trim_end_matches('.').split(|c: char| c.is_whitespace() || "(),;:[]".contains(c))
        .filter(|w| !w.is_empty()).chain((!extra.is_empty()).then_some(extra)).collect();
    let numbers = |words: &[&str]| words.iter().map(|w| number(word, w)).collect::<Result<Vec<f64>, String>>();
    let act = match word {
        "click" => {
            let (mut button, mut count, mut at) = (Button::Left, 1, vec![]);
            for w in words {
                match w {
                    "left" => button = Button::Left,
                    "right" => button = Button::Right,
                    "middle" => button = Button::Middle,
                    "double" => count = 2,
                    "triple" => count = 3,
                    w => at.push(number(word, w)?),
                }
            }
            let [at] = spots(word, &at)?[..] else { return Err(usage(word, "click takes one point")) };
            Act::Click { at, button, count }
        }
        "move" => {
            let [at] = spots(word, &numbers(&words)?)?[..] else { return Err(usage(word, "move takes one point")) };
            Act::Move { at }
        }
        "drag" => {
            let path = spots(word, &numbers(&words)?)?;
            if path.len() < 2 { return Err(usage(word, "drag needs where it starts and where it ends")); }
            Act::Drag { path }
        }
        "scroll" => {
            let (down, right) = match words.first() {
                Some(&"down") => (1, 0),
                Some(&"up") => (-1, 0),
                Some(&"right") => (0, 1),
                Some(&"left") => (0, -1),
                _ => return Err(usage(word, "scroll needs a direction first")),
            };
            let (notches, at) = match numbers(&words[1..])?[..] {
                [] => (SOME_NOTCHES, None),
                [n] => (whole(word, "N", n, 1, MAX_NOTCHES)?, None),
                [n, x, y] => (whole(word, "N", n, 1, MAX_NOTCHES)?, Some(Spot { x, y })),
                _ => return Err(usage(word, "scroll takes how many notches and then, if needed, one point")),
            };
            Act::Scroll { at, down: down * notches as i32, right: right * notches as i32 }
        }
        "wait" => {
            let [ms] = words[..] else { return Err(usage(word, "wait takes how many milliseconds")) };
            return Ok(Line::Wait { ms: whole(word, "MS", number(word, ms.trim_end_matches("ms"))?, 1, MAX_WAIT)? });
        }
        "zoom" => {
            let [from, to] = spots(word, &numbers(&words)?)?[..] else { return Err(usage(word, "zoom takes two opposite corners")) };
            return Ok(Line::Zoom { from, to });
        }
        "monitor" => {
            let [n] = numbers(&words)?[..] else { return Err(usage(word, "monitor takes its number")) };
            return Ok(Line::Monitor { index: whole(word, "N", n, 0, u32::from(u8::MAX))? as u8 });
        }
        _ => return Err(unknown(word)),
    };
    Ok(Line::Act(act))
}

fn unknown(word: &str) -> String {
    let names: Vec<&str> = FORMS.iter().filter_map(|(form, _)| form.split(' ').next()).collect();
    format!("{} is not a command. Write one command per line and nothing else: {}", quote(word), names.join(", "))
}

/// Parses one complete line. `Ok(None)` for a line that means nothing (blank, a code fence). The error is written for the
/// model: what was wrong and the form that works.
pub fn line(text: &str) -> Result<Option<Line>, String> {
    let text = text.trim_end_matches(['\r', '\n']);
    let text = text.trim().strip_prefix('`').and_then(|t| t.strip_suffix('`')).filter(|t| !t.starts_with('`')).unwrap_or(text);
    let text = unlisted(text);
    if text.trim().is_empty() || text.starts_with("```") { return Ok(None); }
    let (word, rest) = text.split_at(text.find(|c: char| !c.is_ascii_alphabetic() && c != '_').unwrap_or(text.len()));
    let word = word.to_ascii_lowercase();
    // The names other computer-use tools taught to models for the same things.
    let (word, extra) = match word.as_str() {
        "left_click" => ("click", ""),
        "right_click" => ("click", "right"),
        "middle_click" => ("click", "middle"),
        "double_click" => ("click", "double"),
        "triple_click" => ("click", "triple"),
        "mouse_move" => ("move", ""),
        "press" => ("key", ""),
        word => (word, ""),
    };
    Ok(Some(match word {
        "" => return Err(unknown(text)),
        "key" => Line::Act(press(rest)?),
        "type" | "open" | "focus" | "say" | "ask" | "done" | "fail" => {
            let text = free(word, argument(rest).ok_or_else(|| unknown(text))?)?;
            match word {
                "type" => Line::Act(Act::Type { text }),
                "open" => Line::Act(Act::Open { app: text }),
                "focus" => Line::Act(Act::Focus { window: text }),
                "say" => Line::Say(text),
                "ask" => Line::Ask(text),
                "done" => Line::Done(text),
                _ => Line::Fail(text),
            }
        }
        word => pointed(word, rest, extra)?,
    }))
}

/// The command list of the system prompt. Every form shown here parses.
pub fn help() -> String {
    FORMS.iter().map(|(form, meaning)| format!("{form}: {meaning}\n")).collect()
}

fn key_name(chord: &Chord) -> String {
    let key = match chord.key {
        Key::Char(c) => c.to_string(),
        Key::F(n) => format!("f{n}"),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Escape => "esc".into(),
        Key::Backspace => "retroceso".into(),
        Key::Delete => "supr".into(),
        Key::Insert => "insert".into(),
        Key::Space => "espacio".into(),
        Key::Up => "arriba".into(),
        Key::Down => "abajo".into(),
        Key::Left => "izquierda".into(),
        Key::Right => "derecha".into(),
        Key::Home => "inicio".into(),
        Key::End => "fin".into(),
        Key::PageUp => "re pág".into(),
        Key::PageDown => "av pág".into(),
        Key::Win => "win".into(),
    };
    let held = [(chord.ctrl, "ctrl+"), (chord.alt, "alt+"), (chord.shift, "mayús+"), (chord.win, "win+")];
    held.iter().filter(|(down, _)| *down).map(|(_, name)| *name).chain([key.as_str()]).collect()
}

/// A few words in Spanish for the user: «clic», «escribe 12 caracteres», «abre spotify». Never the typed text itself.
pub fn describe<P>(act: &Act<P>) -> String {
    let named = |name: &str| if name.chars().count() > 40 { name.chars().take(39).chain(['…']).collect() } else { name.to_owned() };
    match act {
        Act::Click { button, count, .. } => {
            let times = match count { 0 | 1 => "clic", 2 => "doble clic", _ => "triple clic" };
            format!("{times}{}", match button { Button::Left => "", Button::Right => " derecho", Button::Middle => " central" })
        }
        Act::Move { .. } => "mueve el puntero".into(),
        Act::Drag { .. } => "arrastra".into(),
        Act::Scroll { down, right, .. } => match (down.signum(), right.signum()) {
            (1, _) => "baja",
            (-1, _) => "sube",
            (_, -1) => "desplaza a la izquierda",
            _ => "desplaza a la derecha",
        }.into(),
        Act::Type { text } => match text.chars().count() { 1 => "escribe 1 carácter".into(), n => format!("escribe {n} caracteres") },
        // A lone character is writing too, and a password can be written key by key.
        Act::Press { chord: Chord { ctrl: false, alt: false, win: false, key: Key::Char(_), .. }, .. } => "pulsa una tecla".into(),
        Act::Press { chord, times: 0 | 1 } => format!("pulsa {}", key_name(chord)),
        Act::Press { chord, times } => format!("pulsa {} {times} veces", key_name(chord)),
        Act::Open { app } => format!("abre {}", named(app)),
        Act::Focus { window } => format!("pasa a {}", named(window)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(text: &str) -> Act<Spot> {
        match line(text) { Ok(Some(Line::Act(act))) => act, other => panic!("{text:?} gave {other:?}") }
    }
    fn click(x: f64, y: f64, button: Button, count: u8) -> Act<Spot> { Act::Click { at: Spot { x, y }, button, count } }
    fn typed(text: &str) -> String { match act(text) { Act::Type { text } => text, other => panic!("{other:?}") } }
    fn pressed(text: &str) -> (Chord, u8) { match act(text) { Act::Press { chord, times } => (chord, times), other => panic!("{other:?}") } }
    fn plain_key(key: Key) -> Chord { Chord { ctrl: false, alt: false, shift: false, win: false, key } }
    fn error(text: &str) -> String { line(text).expect_err(text) }

    #[test]
    fn a_click_is_a_point_and_at_most_a_button_and_a_count() {
        assert_eq!(act("click 512 340"), click(512.0, 340.0, Button::Left, 1));
        assert_eq!(act("click 512 340 right"), click(512.0, 340.0, Button::Right, 1));
        assert_eq!(act("click 512 340 middle"), click(512.0, 340.0, Button::Middle, 1));
        assert_eq!(act("click 512 340 double"), click(512.0, 340.0, Button::Left, 2));
        assert_eq!(act("click 512 340 triple"), click(512.0, 340.0, Button::Left, 3));
        assert_eq!(act("click 51.5 34.25"), click(51.5, 34.25, Button::Left, 1));
        assert_eq!(act("click -3 9999"), click(-3.0, 9999.0, Button::Left, 1), "the range belongs to the image, not to the language");
    }

    #[test]
    fn what_models_really_write_is_understood() {
        let c = click(512.0, 340.0, Button::Left, 1);
        for text in ["click(512, 340)", "click 512,340", "click  512   340 ", "Click 512 340.", "CLICK 512 340", "- click 512 340", "1. click 512 340",
            "12) click 512 340", "* click 512 340", "  click 512 340\r", "click (512, 340).", "click: 512 340", "`click 512 340`", "left_click 512 340", "click [512, 340]"] {
            assert_eq!(act(text), c, "{text}");
        }
        assert_eq!(act("double_click 5 6"), click(5.0, 6.0, Button::Left, 2));
        assert_eq!(act("right_click(5, 6)"), click(5.0, 6.0, Button::Right, 1));
        assert_eq!(act("press enter"), act("key enter"));
    }

    #[test]
    fn blank_lines_and_code_fences_mean_nothing() {
        for text in ["", "   ", "\r\n", "```", "```text", "  ```"] { assert_eq!(line(text), Ok(None), "{text:?}"); }
    }

    #[test]
    fn a_drag_has_two_points_or_more() {
        let s = |x, y| Spot { x, y };
        assert_eq!(act("drag 1 2 3 4"), Act::Drag { path: vec![s(1.0, 2.0), s(3.0, 4.0)] });
        assert_eq!(act("drag(1, 2, 3, 4, 5, 6)"), Act::Drag { path: vec![s(1.0, 2.0), s(3.0, 4.0), s(5.0, 6.0)] });
        for text in ["drag 1 2", "drag 1 2 3", "drag"] { assert!(error(text).contains("drag X1 Y1 X2 Y2"), "{text}"); }
    }

    #[test]
    fn a_scroll_goes_one_way_a_number_of_notches() {
        assert_eq!(act("scroll down 5"), Act::Scroll { at: None, down: 5, right: 0 });
        assert_eq!(act("scroll up 5"), Act::Scroll { at: None, down: -5, right: 0 });
        assert_eq!(act("scroll left 2"), Act::Scroll { at: None, down: 0, right: -2 });
        assert_eq!(act("scroll right 2 10 20"), Act::Scroll { at: Some(Spot { x: 10.0, y: 20.0 }), down: 0, right: 2 });
        assert_eq!(act("scroll down"), Act::Scroll { at: None, down: 3, right: 0 });
        assert_eq!(act("scroll down 30"), Act::Scroll { at: None, down: 30, right: 0 });
        for text in ["scroll down 0", "scroll down 31", "scroll down 2.5", "scroll down 512 340", "scroll 5", "scroll"] { assert!(line(text).is_err(), "{text}"); }
        assert!(error("scroll down 99").contains("from 1 to 30"));
    }

    #[test]
    fn typed_text_is_literal_to_the_end_of_the_line() {
        assert_eq!(typed("type Hola, ¿qué tal? 1. bien."), "Hola, ¿qué tal? 1. bien.");
        assert_eq!(typed("TYPE Click 5 5"), "Click 5 5");
        assert_eq!(typed("type   sangrado "), "  sangrado ", "one space belongs to the command, the others to the text");
        assert_eq!(typed(r"type a\nb\tc\\n"), "a\nb\tc\\n");
        assert_eq!(typed(r"type C:\Users\diego"), r"C:\Users\diego", "a backslash before any other letter is a backslash");
        assert_eq!(typed("type hola\r\n"), "hola");
        assert_eq!(typed("- type - uno"), "- uno");
        assert_eq!(typed("type: hola"), "hola");
        assert_eq!(typed("type(\"hola\")"), "hola");
        assert_eq!(typed("type 你好 🎉"), "你好 🎉");
    }

    #[test]
    fn quotes_go_only_when_they_wrap_the_whole_text() {
        assert_eq!(typed("type \"hola mundo \""), "hola mundo ");
        assert_eq!(typed("type 'hola'"), "hola");
        assert_eq!(typed("type dijo \"hola\""), "dijo \"hola\"");
        assert_eq!(typed("type \"uno\" y \"dos\""), "\"uno\" y \"dos\"");
        assert_eq!(typed(r#"type "dijo \"hola\"""#), "dijo \"hola\"");
        assert_eq!(typed("type it's"), "it's");
        assert_eq!(typed("type \""), "\"");
        assert_eq!(act("open \"Google Chrome\""), Act::Open { app: "Google Chrome".into() });
    }

    #[test]
    fn text_has_a_limit_and_no_hidden_characters() {
        assert_eq!(typed(&format!("type {}", "ñ".repeat(2000))).chars().count(), 2000);
        assert!(error(&format!("type {}", "ñ".repeat(2001))).contains("2000"));
        for bad in ["\u{1b}[31m", "\u{8}", "\u{0}", "\u{202e}abc", "\u{2066}abc", "a\rb"] {
            for word in ["type", "say", "done", "open", "focus"] { assert!(line(&format!("{word} x{bad}x")).is_err(), "{word} {bad:?}"); }
        }
        assert!(line("type").is_err() && line("say  ").is_err() && line("open").is_err());
    }

    #[test]
    fn chords_are_read_in_any_case_and_language() {
        let c = |ctrl, alt, shift, win, key| Chord { ctrl, alt, shift, win, key };
        assert_eq!(pressed("key ctrl+l"), (c(true, false, false, false, Key::Char('l')), 1));
        assert_eq!(pressed("key Ctrl+Shift+T"), (c(true, false, true, false, Key::Char('t')), 1));
        assert_eq!(pressed("key alt+f4"), (c(false, true, false, false, Key::F(4)), 1));
        assert_eq!(pressed("key win+d"), (c(false, false, false, true, Key::Char('d')), 1));
        assert_eq!(pressed("key ctrl + l"), (c(true, false, false, false, Key::Char('l')), 1));
        assert_eq!(pressed("key mayús+tab"), (c(false, false, true, false, Key::Tab), 1));
        assert_eq!(pressed("key ñ"), (plain_key(Key::Char('ñ')), 1));
        for (name, key) in [("enter", Key::Enter), ("Intro", Key::Enter), ("return", Key::Enter), ("esc", Key::Escape), ("win", Key::Win), ("f5", Key::F(5)), ("F12", Key::F(12)),
            ("pagedown", Key::PageDown), ("page down", Key::PageDown), ("Page_Up", Key::PageUp), ("avpág", Key::PageDown), ("supr", Key::Delete), ("retroceso", Key::Backspace),
            ("flecha abajo", Key::Down), ("arriba", Key::Up), ("inicio", Key::Home), ("fin", Key::End), ("espacio", Key::Space), ("plus", Key::Char('+')), ("minus", Key::Char('-')), ("más", Key::Char('+'))] {
            assert_eq!(pressed(&format!("key {name}")), (plain_key(key), 1), "{name}");
        }
    }

    #[test]
    fn punctuation_can_be_the_key_or_the_end_of_the_sentence() {
        let ctrl = |key| Chord { ctrl: true, ..plain_key(key) };
        assert_eq!(pressed("key enter."), (plain_key(Key::Enter), 1));
        assert_eq!(pressed("key ctrl+."), (ctrl(Key::Char('.')), 1));
        assert_eq!(pressed("key ctrl+,"), (ctrl(Key::Char(',')), 1));
        assert_eq!(pressed("key ctrl++"), (ctrl(Key::Char('+')), 1));
        assert_eq!(pressed("key ctrl++ 3"), (ctrl(Key::Char('+')), 3));
        assert_eq!(pressed("key ctrl+plus 3"), (ctrl(Key::Char('+')), 3));
        assert_eq!(pressed("key ctrl+-"), (ctrl(Key::Char('-')), 1));
        assert_eq!(pressed("key(ctrl+l)"), (ctrl(Key::Char('l')), 1));
        assert_eq!(pressed("key ctrl + 5"), (ctrl(Key::Char('5')), 1));
    }

    #[test]
    fn a_key_is_repeated_up_to_twenty_times() {
        assert_eq!(pressed("key down 5"), (plain_key(Key::Down), 5));
        assert_eq!(pressed("key 5"), (plain_key(Key::Char('5')), 1));
        assert_eq!(pressed("key tab 20").1, 20);
        for text in ["key down 0", "key down 21", "key down down", "key ctrl", "key shift", "key hyper+a", "key f25", "key f0", "key", "key ctrl+k ctrl+s"] { assert!(line(text).is_err(), "{text}"); }
        assert!(error("key down 21").contains("from 1 to 20"));
    }

    #[test]
    fn the_lines_that_are_not_acts() {
        assert_eq!(line("wait 500"), Ok(Some(Line::Wait { ms: 500 })));
        assert_eq!(line("wait 500ms."), Ok(Some(Line::Wait { ms: 500 })));
        assert_eq!(line("wait(10000)"), Ok(Some(Line::Wait { ms: 10_000 })));
        assert_eq!(line("zoom 1 2 3 4"), Ok(Some(Line::Zoom { from: Spot { x: 1.0, y: 2.0 }, to: Spot { x: 3.0, y: 4.0 } })));
        assert_eq!(line("monitor 2"), Ok(Some(Line::Monitor { index: 2 })));
        assert_eq!(line("say Abro el correo."), Ok(Some(Line::Say("Abro el correo.".into()))));
        assert_eq!(line("ask ¿Cuál de los dos?"), Ok(Some(Line::Ask("¿Cuál de los dos?".into()))));
        assert_eq!(line("done Enviado el informe"), Ok(Some(Line::Done("Enviado el informe".into()))));
        assert_eq!(line("Done."), Ok(Some(Line::Done(String::new()))));
        assert_eq!(line("fail no hay sesión"), Ok(Some(Line::Fail("no hay sesión".into()))));
        assert_eq!(line("focus WhatsApp"), Ok(Some(Line::Act(Act::Focus { window: "WhatsApp".into() }))));
        for text in ["wait", "wait 0", "wait 10001", "wait mucho", "zoom 1 2 3", "zoom 1 2", "monitor", "monitor uno", "monitor 300"] { assert!(line(text).is_err(), "{text}"); }
    }

    #[test]
    fn an_error_tells_the_model_what_to_write_instead() {
        assert_eq!(error("click the button"), "\"the\" is not a number. Write it as: click X Y [right|middle|double|triple]");
        assert_eq!(error("click 512"), "every point needs an X and a Y. Write it as: click X Y [right|middle|double|triple]");
        assert!(error("click 1 2 3 4").contains("one point"));
        assert!(error("click nan inf").contains("not a number"));
        for text in ["I will click on the button", "typewriter", "say.hola", "42", "¡listo!", "**click 5 5**"] {
            let e = error(text);
            assert!(e.contains("is not a command") && e.contains("click, move, drag, scroll, type, key"), "{text}: {e}");
        }
        assert!(error(&"x".repeat(5000)).len() < 300, "a long mistake is not sent back whole");
    }

    /// The form with every placeholder filled in: without what is in brackets and with it, and once per alternative.
    fn examples(form: &str) -> Vec<String> {
        let mut forms = vec![form.to_owned()];
        if let Some((start, rest)) = form.split_once(" [") {
            let (optional, end) = rest.split_once(']').unwrap();
            forms = vec![format!("{start}{end}"), format!("{start} {optional}{end}")];
        }
        let mut out = vec![];
        for form in forms {
            let mut lines = vec![String::new()];
            for word in form.split(' ') {
                let options: Vec<&str> = match word {
                    "TEXT" => vec!["hola a todos"], "APP" => vec!["spotify"], "WINDOW" => vec!["Correo"], "CHORD" => vec!["ctrl+l"], "N" => vec!["3"], "MS" => vec!["500"],
                    w if w.starts_with(['X', 'Y']) => vec!["40"],
                    w => w.split('|').collect(),
                };
                lines = lines.iter().flat_map(|line| options.iter().map(move |o| format!("{line} {o}"))).collect();
            }
            out.extend(lines);
        }
        out
    }

    #[test]
    fn every_form_in_the_help_parses() {
        let help = help();
        assert_eq!(help.lines().count(), 15);
        assert!(help.len() < 1400, "it is sent with every request: {}", help.len());
        for shown in help.lines() {
            let (form, _) = shown.split_once(": ").unwrap();
            for example in examples(form) { assert!(matches!(line(&example), Ok(Some(_))), "{example:?} from {form:?}"); }
        }
        assert_eq!(examples("click X Y [right|middle|double|triple]").len(), 5);
        let keys = FORMS.iter().find(|(form, _)| form.starts_with("key")).unwrap().1;
        for name in keys.split(';').next().unwrap().split(", ") { assert!(line(&format!("key {name}")).is_ok(), "{name}"); }
    }

    #[test]
    fn what_the_user_reads_never_has_the_typed_text() {
        assert_eq!(describe(&act("type clave secreta")), "escribe 13 caracteres");
        assert_eq!(describe(&act("type ñ")), "escribe 1 carácter");
        assert_eq!(describe(&act("key x")), "pulsa una tecla");
        assert_eq!(describe(&act("key shift+x")), "pulsa una tecla");
        assert_eq!(describe(&act("key ctrl+shift+t")), "pulsa ctrl+mayús+t");
        assert_eq!(describe(&act("key down 5")), "pulsa abajo 5 veces");
        assert_eq!(describe(&act("click 1 1")), "clic");
        assert_eq!(describe(&act("click 1 1 right")), "clic derecho");
        assert_eq!(describe(&act("click 1 1 double")), "doble clic");
        assert_eq!(describe(&act("move 1 1")), "mueve el puntero");
        assert_eq!(describe(&act("drag 1 1 2 2")), "arrastra");
        assert_eq!(describe(&act("scroll down 3")), "baja");
        assert_eq!(describe(&act("scroll up 3")), "sube");
        assert_eq!(describe(&act("scroll left 3")), "desplaza a la izquierda");
        assert_eq!(describe(&act("open spotify")), "abre spotify");
        assert_eq!(describe(&act("focus Correo")), "pasa a Correo");
        assert!(describe(&act(&format!("open {}", "a".repeat(500)))).chars().count() <= 45);
    }

    #[test]
    fn plain_text_has_no_accents_however_they_were_written() {
        assert_eq!(plain("ÁRBOL Pingüino Año"), "arbol pinguino ano");
        assert_eq!(plain("pa\u{301}gina"), "pagina");
    }
}
