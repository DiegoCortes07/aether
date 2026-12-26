//! How the user's words name a recognized folder that is not spelled in them: «ayudantia de dsm» is `Ayudantias - DSM`.
//! Only main folders are named this way. A linked worktree's name is a task phrase («arreglar-el-scroll») and the folders
//! inside it repeat the ones of its repository (`src-tauri`), so everyday words would point to them by chance: those keep
//! their stricter rules (`resolve_code_target`).
use super::investigation_intent::fold;
use super::{label, workspace};
use std::path::{Path, PathBuf};

/// Words that link a name and never identify it.
pub(super) const LINKING: &[&str] = &["de", "del", "la", "las", "el", "los", "en", "y", "a", "un", "una", "por", "para", "con", "sin", "the", "of", "and", "to", "in", "for"];

/// The shortest word that can point to a folder on its own.
const MIN_WORD: usize = 3;

/// The words of a folder's name.
fn name_words(name: &str) -> Vec<String> {
    fold(name).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !LINKING.contains(w)).map(str::to_owned).collect()
}

/// The words the user wrote. One written with a hyphen or underscore stays whole, as an identifier: `agent-radar-history`
/// does not say `agent-radar`.
fn said_words(user: &str) -> Vec<String> {
    fold(user).split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')).map(|w| w.trim_matches(['-', '_']))
        .filter(|w| !w.is_empty() && !LINKING.contains(w)).map(str::to_owned).collect()
}

/// The same word in singular or plural.
fn same(a: &str, b: &str) -> bool {
    let plural = |one: &str, many: &str| one.chars().count() >= MIN_WORD && many.strip_prefix(one).is_some_and(|end| end == "s" || end == "es");
    a == b || plural(a, b) || plural(b, a)
}

/// Neither a linked worktree nor a folder inside one. A `.git` file that leads nowhere is a worktree left behind.
fn is_main(folder: &Path) -> bool { workspace::worktree_project(folder).is_none() && !folder.join(".git").is_file() }

/// Every word of the folder's name said together and in order, whatever the accents, the punctuation, the linking words or
/// singular and plural. A name of one word has to be that word: only its accents are forgiven. `ayudantias-dsm` says the name
/// too; `agent_radar` does not, since that is how code files are named.
fn says_whole_name(said: &[String], folder: &Path) -> bool {
    let name = label(folder);
    let words = name_words(&name);
    let matches = |run: &[String]| run.len() == words.len() && run.iter().zip(&words).all(|(a, b)| same(a, b));
    if words.len() < 2 { return said.contains(&fold(&name)); }
    said.windows(words.len()).any(matches) || said.iter().any(|one| !one.contains('_') && matches(&name_words(one)))
}

/// Other folders the user's words point to, next to the one the turn is bound to.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pointed {
    /// A single matching hint and a successful read can move the conversation there.
    pub(super) named: Vec<PathBuf>,
    /// The words fit all of them alike («mis ayudantias» with two of those): investigate without picking a default.
    pub(super) unsure: Vec<PathBuf>,
}
impl Pointed {
    pub(super) fn is_empty(&self) -> bool { self.named.is_empty() && self.unsure.is_empty() }
}

/// The recognized main folders whose whole name the user said.
pub(super) fn named_whole<'a>(user: &str, recognized: &'a [PathBuf]) -> Vec<&'a PathBuf> {
    let said = said_words(user);
    recognized.iter().filter(|p| says_whole_name(&said, p) && is_main(p)).collect()
}

/// The recognized main folders other than `held` that the user pointed to with one word of their name. A word no other main
/// folder's name has is `named`, still too little to choose a destination by itself: a read of that folder has to agree.
/// Words that several names share leave those folders `unsure`, unless another word told one apart.
pub(super) fn hinted(user: &str, recognized: &[PathBuf], held: &Path) -> Pointed {
    let said = said_words(user);
    let names: Vec<(&PathBuf, Vec<String>)> = recognized.iter().filter(|p| is_main(p)).map(|p| (p, name_words(&label(p)))).collect();
    let held_words = name_words(&label(held));
    let mut pointed = Pointed::default();
    for (folder, name) in names.iter().filter(|(folder, _)| *folder != held) {
        let hits: Vec<&String> = name.iter().filter(|w| w.chars().count() >= MIN_WORD && w.chars().any(char::is_alphabetic)
            && said.iter().any(|s| same(s, w)) && !held_words.iter().any(|h| same(h, w))).collect();
        if hits.is_empty() { continue; }
        let shared = |w: &str| names.iter().any(|(other, theirs)| other != folder && theirs.iter().any(|t| same(t, w)));
        if hits.iter().any(|w| !shared(w)) { pointed.named.push((*folder).clone()); } else { pointed.unsure.push((*folder).clone()); }
    }
    if !pointed.named.is_empty() { pointed.unsure.clear(); }
    pointed
}
