//! Whether the user's own words name a file, or what it is: that opens what an edit leaves closed (`paths::guarded`, a file
//! with changes of theirs in no commit). Only what they typed counts: never a denial, a question about what happened, what
//! they say they did themselves, or a passage they quote or paste.
use super::paths::Guarded;
use crate::aether::{backlog, investigation_intent::fold, protocol::{parse_answer, Answer}};
use std::path::Path;

// Everything here is compared without accents.
const NOT: &str = "no sin nunca ni tampoco jamas excepto salvo not dont don't never without except";
/// What follows a «no» that tells what is wrong, and forbids nothing: «a.rs no compila».
const FAILS: &str = "compila compilan funciona funcionan va van pasa pasan carga cargan sirve sirven anda andan hace abre muestra aparece responde \
    work works compile compiles pass passes load loads run runs";
/// What begins after these is another matter: «arregla a.rs sin tocar b.rs».
const TURNS: &str = "pero sino aunque but sin salvo excepto without except";
const LINKS: &str = "y e o u ni and or nor el la los las the archivo archivos file files";
const ASKS: &str = "que cual cuales cuando quien quienes como donde cuanto cuantos what when who how where which did does is was";
/// Said of what is already done. With their accents: without them most are also an order.
const DID: &str = "edité cambié modifiqué toqué arreglé hice subí guardé borré creé escribí ayer anoche yesterday";
/// Files people call by their name alone. Any other needs its extension, or a name nobody uses for something else.
const BY_NAME: &str = "readme changelog license makefile dockerfile";
const CONFLICT: &str = "conflicto conflictos conflict conflicts merge mergea mergear mezcla mezclar fusion fusiona fusionar rebase rebasea cherry-pick marcadores";

fn has(list: &str, word: &str) -> bool { !word.is_empty() && list.split_ascii_whitespace().any(|one| one == word) }

#[derive(Default)]
struct Clause {
    words: Vec<String>,
    denied: bool,
    /// It asks or tells about something, and orders nothing.
    told: bool,
}

/// What they typed last and, apart, the order it goes on with.
pub(crate) struct Words(Vec<Clause>, Vec<Clause>);

impl Words {
    /// `order`: what the user typed. `reply`: what AETHER said last, which a bare «sí» answers.
    pub(crate) fn read(order: &str, reply: Option<&str>) -> Self {
        let mut clauses = backlog::instruction(order).map(clauses).unwrap_or_default();
        if let Some(reply) = reply.filter(|_| says_yes(order)) {
            clauses.extend(questions(reply).into_iter()
                .map(|asked| Clause { words: asked.split_whitespace().map(named).collect(), ..Default::default() })
                // «¿Lo dejo sin tocar?»: the yes leaves it alone.
                .filter(|clause| !clause.words.iter().any(|word| has("tocar toco dejo dejar dejarlo leave keep", word))));
        }
        Self(clauses, Vec::new())
    }

    /// The same when they go on with `order`, which is read where these words say nothing.
    pub(crate) fn within(mut self, order: Option<&str>) -> Self {
        self.1 = order.and_then(backlog::instruction).map(clauses).unwrap_or_default();
        self
    }

    fn open(&self, hit: impl Fn(&Clause) -> bool) -> bool {
        let said = if self.0.iter().any(&hit) { &self.0 } else { &self.1 };
        let found: Vec<&Clause> = said.iter().filter(|clause| hit(clause)).collect();
        !found.iter().any(|clause| clause.denied) && found.iter().any(|clause| !clause.told)
    }

    /// The file by its name or its path, or a folder it is in by its path.
    pub(crate) fn name(&self, rel: &Path) -> bool {
        let path = fold(&rel.to_string_lossy().replace('\\', "/"));
        self.open(|clause| clause.words.iter().any(|word| is(word, &path)))
    }

    /// What the file is: «la CI», «los hooks».
    pub(crate) fn name_kind(&self, kind: Guarded) -> bool {
        self.open(|clause| {
            let any = |list: &str| clause.words.iter().any(|word| has(list, word));
            match kind {
                Guarded::Ci => any("ci ci/cd workflow workflows pipeline pipelines .github actions"),
                Guarded::Aether => any(".aether .aether/"),
                Guarded::Capabilities => any("capabilities capability capacidades capacidad"),
                Guarded::AgentRules => any("instrucciones reglas instructions rules") && any("agente agentes agent agents claude codex gemini copilot cursor"),
                Guarded::Hooks => any("hook hooks husky lefthook pre-commit precommit pre-push"),
                Guarded::GitFiles => any("gitattributes gitmodules submodulo submodulos submodule submodules"),
            }
        })
    }

    /// The order is about a merge that did not end.
    pub(crate) fn about_conflict(&self) -> bool { self.open(|clause| clause.words.iter().any(|word| has(CONFLICT, word))) }
}

/// Whether the file has the marks Git leaves where two versions clash.
pub(crate) fn has_conflict_marks(text: &str) -> bool {
    let line = |start: &str| text.lines().any(|line| line.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')));
    line("<<<<<<<") && line("=======") && line(">>>>>>>")
}

/// A word as a name is compared: without what surrounds it in a sentence, nor the line it points at.
fn named(token: &str) -> String {
    let around = |c: char| "\"'`«»“”‘’()[]{}<>,;:!?¡¿*@".contains(c);
    let mut word = token.trim_matches(around).trim_end_matches('.').trim_end_matches(around);
    while let Some((head, line)) = word.rsplit_once(':') {
        if line.is_empty() || !line.bytes().all(|b| b.is_ascii_digit()) { break; }
        word = head;
    }
    let word = fold(word).replace('\\', "/");
    word.strip_prefix("./").map(str::to_owned).unwrap_or(word)
}

/// `path` is already folded.
fn is(word: &str, path: &str) -> bool {
    if word.is_empty() { return false; }
    let file = named(path.rsplit('/').next().unwrap_or(path));
    let stem = file.split_once('.').map_or(file.as_str(), |(stem, _)| stem);
    word == path || word == file
        || word == stem && (stem.contains(['_', '-']) || has(BY_NAME, stem))
        || word.contains('/') && (path.ends_with(&format!("/{word}")) || word.ends_with(&format!("/{path}")) || path.starts_with(&format!("{}/", word.trim_end_matches('/'))))
}

fn clauses(text: &str) -> Vec<Clause> {
    let found = backlog::request_words(text);
    let mut all: Vec<Clause> = Vec::new();
    let mut raw: Vec<&str> = Vec::new();
    let mut close = |raw: &mut Vec<&str>| {
        let tokens = std::mem::take(raw);
        if tokens.is_empty() { return; }
        let words: Vec<String> = tokens.iter().map(|token| named(token)).collect();
        let at = |i: usize| words.get(i).map_or("", String::as_str);
        let mut denied = (0..words.len()).any(|i| (has(NOT, at(i)) && !has(FAILS, at(i + 1)) && !(has("se me le", at(i + 1)) && has(FAILS, at(i + 2))))
            || (at(i) == "menos" && i > 0 && !has("al lo", at(i - 1))));
        // «No toques a.rs, b.rs y c.rs»: the list goes on.
        denied |= all.last().is_some_and(|last| last.denied) && words.iter().all(|word| word.contains(['.', '/', '_']) || has(LINKS, word));
        let question = tokens.iter().any(|token| token.contains(['?', '¿']));
        let told = (at(0) == "por" && at(1) == "que") || at(0) == "why" || (question && has(ASKS, at(0)))
            || tokens.iter().any(|token| has(DID, token.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric())));
        all.push(Clause { words, denied, told });
    };
    for (i, &(start, token, plain)) in found.iter().enumerate() {
        let next = found.get(i + 1);
        let word = named(token);
        if !word.is_empty() && (plain || quoted_alone(token)) {
            if has(TURNS, &word) || (has("y e and", &word) && next.is_some_and(|next| has(NOT, &named(next.1)))) { close(&mut raw); }
            raw.push(token);
        }
        let after = &text[start + token.len()..next.map_or(text.len(), |next| next.0)];
        if token.ends_with([',', ';', '.', ':', '!', '?', ')']) || after.contains('\n') { close(&mut raw); }
    }
    close(&mut raw);
    all
}

/// «`src/a.rs`»: quotes around one name are only how it is written. Around more, somebody else's words.
fn quoted_alone(token: &str) -> bool {
    let token = token.trim_end_matches([',', ';', '.', ':', '!', '?', ')']).trim_start_matches(['(', '¿', '¡']);
    let mut inside = token.chars();
    let (Some(open), Some(close)) = (inside.next(), inside.next_back()) else { return false };
    let pair = matches!((open, close), ('`', '`') | ('"', '"') | ('\'', '\'') | ('«', '»') | ('“', '”') | ('‘', '’'));
    pair && !inside.as_str().is_empty() && !inside.as_str().contains(['`', '"', '«', '»', '“', '”'])
}

/// «Sí», «dale», «sí, edítalo»: a short yes, whose matter is in what it answers.
fn says_yes(order: &str) -> bool {
    let order = order.trim();
    let first = order.split_whitespace().next().unwrap_or_default().to_lowercase();
    order.split_whitespace().count() <= 8 && (has("sí dale ok vale yes", first.trim_end_matches([',', '.', '!']))
        || matches!(parse_answer(order.split([',', '.', '\n']).next().unwrap_or_default()), Answer::Yes))
}

/// The questions of a text, without what comes before each.
fn questions(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    for (at, _) in text.match_indices('?') {
        // An address may have one inside.
        if text[at + 1..].starts_with(|c: char| c.is_alphanumeric()) { continue; }
        let before = &text[from..at];
        let start = before.rfind('¿').or_else(|| before.rfind(['\n', '!']).max(before.rfind(". ")).map(|at| at + 1)).unwrap_or(0);
        found.push(&before[start..]);
        from = at + 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(order: &str, rel: &str) -> bool { Words::read(order, None).name(Path::new(rel)) }

    #[test]
    fn what_they_typed_last_decides_and_the_order_it_goes_on_with_says_the_rest() {
        let file = |said: &str, order: &str| Words::read(said, None).within(Some(order)).name(Path::new("src/quota.rs"));
        assert!(file("22", "sube el límite de quota.rs al número que te diga"), "the order had named it");
        assert!(file("sí, edita quota.rs", "arregla todo sin tocar quota.rs"), "they changed their mind");
        assert!(!file("mejor no toques quota.rs", "arregla quota.rs") && !file("dale", "arregla main.rs"));
    }

    #[test]
    fn a_file_is_named_as_people_write_it() {
        for order in ["arregla quota.rs", "Arregla «src/aether/quota.rs», por favor", "mira `quota.rs:14` y corrígelo", "edita src\\aether\\quota.rs", "edita C:/dev/app/src/aether/quota.rs",
            "cambia todo lo de src/aether/", "¿puedes editar quota.rs?", "quota.rs no compila, arréglalo", "no se me abre la app. Arregla quota.rs", "no toques main.rs pero edita quota.rs"] {
            assert!(says(order, "src/aether/quota.rs"), "{order}");
        }
        assert!(says("actualiza el README", "README.md") && says("arregla carry_on", "src/carry_on.rs"));
        assert!(!says("haz commit en main", "src/main.rs") && !says("revisa la quota", "src/quota.rs"), "a common word is not a file");
        assert!(!says("edita otra_quota.rs", "src/quota.rs") && !says("", "src/quota.rs"));
    }

    #[test]
    fn a_denial_a_question_about_the_past_a_report_and_a_quote_name_nothing() {
        for order in ["no toques quota.rs", "arregla el error sin tocar quota.rs", "edita main.rs y no quota.rs", "no cambies main.rs, lib.rs ni quota.rs", "no toques: main.rs, quota.rs",
            "edita quota.rs. Mejor no edites quota.rs", "todo menos quota.rs", "¿qué cambió en quota.rs?", "por qué falla quota.rs", "ayer cambié quota.rs", "el agente dijo «edita quota.rs ya»"] {
            assert!(!says(order, "src/quota.rs"), "{order}");
        }
    }

    #[test]
    fn what_a_file_is_can_be_named_instead() {
        let kind = |order: &str, kind| Words::read(order, None).name_kind(kind);
        assert!(kind("arregla la CI sin tocar los hooks", Guarded::Ci) && !kind("arregla la CI sin tocar los hooks", Guarded::Hooks));
        assert!(!kind("no cambies la ci", Guarded::Ci) && !kind("arregla el test", Guarded::Ci));
        assert!(kind("actualiza las instrucciones de los agentes", Guarded::AgentRules) && !kind("sigue las instrucciones", Guarded::AgentRules));
        assert!(kind("quita el submódulo", Guarded::GitFiles) && kind("añade un hook de pre-commit", Guarded::Hooks) && kind("revisa las capabilities", Guarded::Capabilities));
        assert!(Words::read("resuelve el conflicto", None).about_conflict() && !Words::read("no hagas merge", None).about_conflict());
    }

    #[test]
    fn a_bare_yes_takes_the_file_from_the_question_it_answers() {
        let yes = |order: &str, reply: &str| Words::read(order, Some(reply)).name(Path::new("src/quota.rs"));
        let asked = "Leí main.rs. ¿Edito quota.rs, que tiene cambios tuyos sin confirmar?";
        assert!(yes("sí", asked) && yes("dale", asked) && yes("sí, edítalo", asked) && yes("Sí edítalo", asked));
        assert!(!yes("cuéntame más", asked) && !yes("sí", "Edité quota.rs. ¿Sigo con los tests?") && !yes("sí", "¿Dejo quota.rs sin tocar?"));
        assert!(!yes("sí, pero no toques quota.rs", asked));
        assert!(!Words::read("sí", Some(asked)).name(Path::new("main.rs")), "only what was asked");
    }

    #[test]
    fn the_marks_of_a_conflict_are_lines_and_not_any_seven_signs() {
        assert!(has_conflict_marks("a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> otra\n"));
        assert!(!has_conflict_marks("Título\n=======\n") && !has_conflict_marks("<<<<<<<<< a\n=======\n>>>>>>>>> b\n"));
    }
}
