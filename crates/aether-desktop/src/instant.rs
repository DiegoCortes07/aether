//! What needs no model: «baja», «vuelve atras», «abre spotify». Whole phrases only; anything else goes to the model.
use crate::grammar::plain;
use crate::{Act, Chord, Key, Point};

const fn scroll(down: i32) -> Act<Point> { Act::Scroll { at: None, down, right: 0 } }
const fn press(ctrl: bool, alt: bool, shift: bool, key: Key) -> Act<Point> { Act::Press { chord: Chord { ctrl, alt, shift, win: false, key }, times: 1 } }

/// Whole phrases without accents and what they do. Nothing here sends, closes or deletes: that always goes through the model
/// and the review.
static PHRASES: &[(&[&str], Act<Point>)] = &[
    (&["baja", "baja la pagina", "desplaza hacia abajo", "desplazate hacia abajo", "scroll down"], scroll(5)),
    (&["baja un poco", "baja un poquito", "baja un poco mas", "scroll down a bit", "scroll down a little"], scroll(2)),
    (&["baja mas", "baja mucho", "baja bastante", "scroll down more", "scroll down a lot"], scroll(10)),
    (&["sube", "sube la pagina", "desplaza hacia arriba", "desplazate hacia arriba", "scroll up"], scroll(-5)),
    (&["sube un poco", "sube un poquito", "sube un poco mas", "scroll up a bit", "scroll up a little"], scroll(-2)),
    (&["sube mas", "sube mucho", "sube bastante", "scroll up more", "scroll up a lot"], scroll(-10)),
    (&["pagina abajo", "baja una pagina", "page down", "scroll down a page"], press(false, false, false, Key::PageDown)),
    (&["pagina arriba", "sube una pagina", "page up", "scroll up a page"], press(false, false, false, Key::PageUp)),
    (&["al principio", "ve al principio", "sube al principio", "sube del todo", "arriba del todo", "go to the top", "scroll to the top"], press(true, false, false, Key::Home)),
    (&["al final", "ve al final", "baja al final", "baja del todo", "abajo del todo", "go to the bottom", "scroll to the bottom"], press(true, false, false, Key::End)),
    (&["vuelve atras", "atras", "ve atras", "go back", "back"], press(false, true, false, Key::Left)),
    (&["adelante", "ve adelante", "go forward", "forward"], press(false, true, false, Key::Right)),
    (&["nueva pestana", "pestana nueva", "abre una pestana nueva", "abre una nueva pestana", "abre otra pestana", "new tab", "open a new tab"], press(true, false, false, Key::Char('t'))),
    (&["siguiente pestana", "pestana siguiente", "next tab"], press(true, false, false, Key::Tab)),
    (&["pestana anterior", "anterior pestana", "previous tab"], press(true, false, true, Key::Tab)),
    (&["recarga", "recarga la pagina", "actualiza la pagina", "refresca la pagina", "reload", "refresh", "reload the page", "refresh the page"], press(false, false, false, Key::F(5))),
    (&["copia", "copialo", "copy", "copy it"], press(true, false, false, Key::Char('c'))),
    (&["pega", "pegalo", "paste", "paste it"], press(true, false, false, Key::Char('v'))),
    (&["deshaz", "deshazlo", "undo", "undo it"], press(true, false, false, Key::Char('z'))),
    (&["rehaz", "rehazlo", "redo", "redo it"], press(true, false, false, Key::Char('y'))),
    (&["selecciona todo", "select all", "select everything"], press(true, false, false, Key::Char('a'))),
    (&["pantalla completa", "ponlo en pantalla completa", "full screen", "fullscreen"], press(false, false, false, Key::F(11))),
];

/// The longest first: «abre la app X» also begins with «abre».
const OPEN: &[&str] = &["abre la aplicacion de", "abre la aplicacion", "abre la app de", "abre la app", "abre el programa", "abre", "open the application", "open the app", "open"];
const ARTICLES: &[&str] = &["el", "la", "los", "las", "the"];
const COURTESY: &[&str] = &["por favor", "porfavor", "porfa", "aether", "oye", "ey", "hey", "gracias", "please", "thanks"];
/// What joins a second thing to do. A name that really has one of these is still opened, by the model.
const JOINING: &[&str] = &["y", "e", "and", "then", "luego", "despues", "pero", "but", "para", "to"];

/// Ends a sentence or a part of it. «Notepad++» and «C#» keep theirs.
fn stop(c: char) -> bool { matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '¡' | '¿' | '…') }

/// One word, as the user wrote it and as it is compared.
struct Word<'a> { raw: &'a str, bare: &'a str, plain: String }

impl Word<'_> {
    fn ends_a_part(&self) -> bool { self.raw.ends_with(stop) }
}

fn starts(words: &[Word], phrase: &str) -> bool {
    let mut phrase = phrase.split(' ');
    words.iter().zip(phrase.by_ref()).all(|(word, wanted)| word.plain == wanted) && phrase.next().is_none()
}

fn same(words: &[Word], phrase: &str) -> bool { starts(words, phrase) && words.len() == phrase.split(' ').count() }

/// The words without the courtesy around them.
fn essence<'a, 'b>(mut words: &'b [Word<'a>]) -> &'b [Word<'a>] {
    loop {
        let before = words.len();
        for courtesy in COURTESY {
            let length = courtesy.split(' ').count();
            if starts(words, courtesy) { words = &words[length..]; }
            if words.len() >= length && same(&words[words.len() - length..], courtesy) { words = &words[..words.len() - length]; }
        }
        if words.len() == before { return words; }
    }
}

/// The acts of a phrase understood completely, or `None`. `apps` tells whether an application of that name exists.
pub fn plan(phrase: &str, apps: &dyn Fn(&str) -> bool) -> Option<Vec<Act<Point>>> {
    // A fuzzy Start-menu hit on the first line must never swallow the rest of the task.
    if phrase.trim().contains(['\n', '\r', ';']) { return None; }
    let words: Vec<Word> = phrase.split_whitespace().map(|raw| { let bare = raw.trim_matches(stop); Word { raw, bare, plain: plain(bare) } })
        .filter(|word| !word.bare.is_empty()).collect();
    let words = essence(&words);
    let (_, rest) = words.split_last()?;
    if rest.iter().any(Word::ends_a_part) { return None; }
    if let Some((_, act)) = PHRASES.iter().find(|(phrases, _)| phrases.iter().any(|phrase| same(words, phrase))) { return Some(vec![act.clone()]); }
    if words.iter().any(|word| JOINING.contains(&word.plain.as_str())) { return None; }
    OPEN.iter().filter(|verb| starts(words, verb)).find_map(|verb| {
        let name = &words[verb.split(' ').count()..];
        // «abre la calculadora»: the article is not part of the name, except when it is («The Witcher»).
        let short = match name { [first, rest @ ..] if ARTICLES.contains(&first.plain.as_str()) => rest, name => name };
        [name, short].into_iter().map(|name| name.iter().map(|word| word.bare).collect::<Vec<_>>().join(" "))
            .find(|name| !name.is_empty() && apps(name)).map(|app| vec![Act::Open { app }])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str) -> bool { ["spotify", "bloc de notas", "calculadora", "notepad++", "the witcher"].contains(&plain(name).as_str()) }
    fn one(phrase: &str) -> Act<Point> {
        let mut acts = plan(phrase, &installed).unwrap_or_else(|| panic!("{phrase:?} was not understood"));
        assert_eq!(acts.len(), 1);
        acts.remove(0)
    }
    fn opened(phrase: &str) -> String { match one(phrase) { Act::Open { app } => app, other => panic!("{other:?}") } }

    #[test]
    fn a_scroll_goes_as_far_as_the_words_say() {
        assert_eq!(one("baja"), scroll(5));
        assert_eq!(one("baja un poco"), scroll(2));
        assert_eq!(one("baja mas"), scroll(10));
        assert_eq!(one("baja más"), scroll(10));
        assert_eq!(one("sube"), scroll(-5));
        assert_eq!(one("sube un poco"), scroll(-2));
        assert_eq!(one("sube más"), scroll(-10));
        assert_eq!(one("scroll down"), scroll(5));
    }

    #[test]
    fn the_keys_everyone_knows_need_no_model() {
        for (phrase, act) in [
            ("página abajo", press(false, false, false, Key::PageDown)), ("pagina arriba", press(false, false, false, Key::PageUp)),
            ("al principio", press(true, false, false, Key::Home)), ("al final", press(true, false, false, Key::End)),
            ("vuelve atrás", press(false, true, false, Key::Left)), ("atras", press(false, true, false, Key::Left)), ("adelante", press(false, true, false, Key::Right)),
            ("nueva pestaña", press(true, false, false, Key::Char('t'))), ("nueva pestana", press(true, false, false, Key::Char('t'))),
            ("siguiente pestaña", press(true, false, false, Key::Tab)), ("pestaña anterior", press(true, false, true, Key::Tab)),
            ("recarga", press(false, false, false, Key::F(5))), ("copia", press(true, false, false, Key::Char('c'))), ("pega", press(true, false, false, Key::Char('v'))),
            ("deshaz", press(true, false, false, Key::Char('z'))), ("rehaz", press(true, false, false, Key::Char('y'))),
            ("selecciona todo", press(true, false, false, Key::Char('a'))), ("pantalla completa", press(false, false, false, Key::F(11))),
            ("go back", press(false, true, false, Key::Left)), ("select all", press(true, false, false, Key::Char('a'))),
        ] { assert_eq!(one(phrase), act, "{phrase}"); }
    }

    #[test]
    fn courtesy_capitals_accents_and_punctuation_change_nothing() {
        for phrase in ["Baja.", "BAJA", "  baja  ", "¡Baja!", "baja, por favor", "por favor baja", "Aether, baja", "oye aether baja", "Oye, Aether: baja, por favor.", "baja porfa gracias", "please baja"] {
            assert_eq!(one(phrase), scroll(5), "{phrase}");
        }
        assert_eq!(opened("Por favor, abre Spotify."), "Spotify");
    }

    #[test]
    fn an_application_opens_only_when_it_exists() {
        assert_eq!(opened("abre spotify"), "spotify");
        assert_eq!(opened("abre la app Spotify"), "Spotify");
        assert_eq!(opened("abre la app de spotify"), "spotify");
        assert_eq!(opened("abre la aplicación Bloc de notas"), "Bloc de notas");
        assert_eq!(opened("abre el bloc de notas"), "bloc de notas");
        assert_eq!(opened("abre la calculadora"), "calculadora");
        assert_eq!(opened("open the app spotify"), "spotify");
        assert_eq!(opened("abre notepad++"), "notepad++");
        assert_eq!(opened("open the witcher"), "the witcher");
        for phrase in ["abre photoshop", "abre", "abre la", "abre el navegador", "abre la app", "abre spotify premium", "abre youtube en spotify"] { assert_eq!(plan(phrase, &installed), None, "{phrase}"); }
    }

    #[test]
    fn a_second_thing_to_do_goes_to_the_model_even_when_every_name_exists() {
        for phrase in ["abre el navegador y busca gatos", "abre spotify y pon musica", "abre spotify, pon musica", "abre spotify. pon musica", "open spotify and play",
            "baja y haz clic en enviar", "baja hasta el final del articulo", "copia el titulo", "sube el volumen", "baja el volumen", "pega esto en el chat", "deshaz el ultimo pago"] {
            assert_eq!(plan(phrase, &|_| phrase.contains(" y ") || phrase.contains(" and ") || phrase.contains("pon")), None, "{phrase}");
        }
        for phrase in [
            "abre el bloc para escribir la lista", "open notepad to write hello", "abre la terminal\nejecuta dir",
            "abre la calculadora; suma 2 + 2", "abre Spotify después pon la lista",
        ] {
            assert!(plan(phrase, &|_| true).is_none(), "{phrase}");
        }
    }

    #[test]
    fn nothing_that_sends_closes_or_deletes_is_instant() {
        for phrase in ["enter", "envia", "enviar", "cierra", "cierra la ventana", "cierra la pestaña", "borra", "borra todo", "elimina", "corta", "guarda", "si", "ok", "", "   ", "...", "por favor", "aether"] {
            assert_eq!(plan(phrase, &|_| true), None, "{phrase:?}");
        }
        for (phrases, act) in PHRASES {
            assert!(match act {
                Act::Scroll { at: None, .. } => true,
                Act::Press { chord, times: 1 } => !chord.win && !matches!(chord.key, Key::Enter | Key::Delete | Key::Backspace | Key::Space | Key::F(4) | Key::Char('w' | 'x' | 's' | 'd')),
                _ => false,
            }, "{phrases:?}");
        }
    }

    #[test]
    fn no_phrase_is_written_twice_or_with_accents() {
        let mut all: Vec<&str> = PHRASES.iter().flat_map(|(phrases, _)| phrases.iter().copied()).collect();
        assert!(all.iter().all(|phrase| plain(phrase) == *phrase));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
