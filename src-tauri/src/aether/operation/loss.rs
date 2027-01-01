//! What a command would lose for good, and whether the words of the order asked for it. The commands are the destructive
//! ones of `assistant::policy`, read as commands and not as words; the order is the user's, as the host bound it, and
//! never the model's text. When in doubt nobody asked: one plain «sí» to the question settles it (`Asked`).
use super::line::{Line, Step, Word};
use crate::assistant::policy::fold;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What { Push, RemoteBranch, Changes, Untracked, Branch, Stash, Worktree, Folder, Data, Disk, Elsewhere }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Loss {
    pub(super) what: What,
    /// What goes, as the command names it; empty when it does not.
    pub(super) target: String,
}

/// What the user was asked about and what they said yes to, while the order is the same one.
#[derive(Default)]
pub(in crate::aether) struct Asked {
    chat: u64,
    /// The order as it was each time: it grows with what they write while its turn runs.
    order: Vec<String>,
    /// The yes they typed, for a turn that has no other order.
    yes: String,
    /// They wrote something else since.
    moved: bool,
    asked: Vec<Loss>,
    settled: Vec<Loss>,
}

fn one_line(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }

impl Asked {
    /// What of `losses` nobody said yes to. It counts as asked from now on.
    pub(super) fn open(&mut self, chat: u64, order: &str, losses: Vec<Loss>) -> Vec<Loss> {
        let order = one_line(order);
        let grown = |known: &String| !self.moved && order.strip_prefix(known.as_str()).is_some_and(|rest| rest.starts_with(' '));
        let same = self.chat == chat && !order.is_empty() && (order == self.yes || self.order.iter().any(|known| *known == order || grown(known)));
        if !same { *self = Self { chat, ..Self::default() }; }
        if order != self.yes && !self.order.contains(&order) { self.order.push(order); }
        let open = losses.into_iter().filter(|loss| !self.settled.contains(loss)).collect::<Vec<_>>();
        for loss in &open { if !self.asked.contains(loss) { self.asked.push(loss.clone()); } }
        open
    }

    /// The user wrote `said`: a yes settles what was asked, and nobody asks it any more.
    pub(super) fn answered(&mut self, said: &str, yes: impl Fn(&Loss) -> bool) {
        let settled = std::mem::take(&mut self.asked).into_iter().filter(|loss| yes(loss)).collect::<Vec<_>>();
        let said = one_line(said);
        self.moved = settled.is_empty();
        // The same words again are another order.
        if self.moved && self.order.contains(&said) { *self = Self::default(); return; }
        self.yes = if self.moved { String::new() } else { said };
        self.settled.extend(settled);
    }
}

/// Folders that a build or an install makes again.
const REBUILT: &[&str] = &["node_modules", "target", "dist", "build", ".next", "__pycache__", "coverage"];
const DELETERS: &[&str] = &["rm", "del", "erase", "rd", "rmdir", "ri", "remove-item", "rimraf"];
const LISTS: &[&str] = &["get-childitem", "gci", "ls", "dir", "get-item", "gi", "find"];
const DATABASES: &[&str] = &["psql", "mysql", "mariadb", "sqlite3", "sqlcmd", "mongosh", "mongo", "redis-cli", "clickhouse-client"];
const EMPTIES: &[&str] = &["drop table", "drop database", "drop schema", "truncate table", "truncate ", "dropdatabase(", "flushall", "flushdb"];

/// Characters of a name in a question. Of a longer path only its last part is said.
const NAME_CHARS: usize = 120;

impl Loss {
    fn new(what: What, target: &str) -> Self { Self { what, target: target.trim_matches(['"', '\'']).to_owned() } }

    fn shown(&self) -> String {
        let last = self.target.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
        let name = if self.target.chars().count() > NAME_CHARS { format!("…/{last}") } else { self.target.clone() };
        format!("«{}»", crate::assistant::clean(&name, NAME_CHARS))
    }

    /// Nobody can be asked about it: the command says it with a variable, or not at all.
    pub(super) fn hidden(&self) -> bool {
        let lower = self.target.to_lowercase();
        self.what == What::Folder && lower.is_empty()
            || lower.match_indices('$').any(|(at, _)| !["env:", "home", "pwd", "userprofile", "tmpdir"].iter().any(|known| lower[at + 1..].trim_start_matches('{').starts_with(known)))
    }
}

/// The questions that settle `losses`, for the user: one for each kind of thing, with the names the command gives.
pub(super) fn questions(losses: &[Loss]) -> String {
    let mut asks: Vec<String> = Vec::new();
    for (at, loss) in losses.iter().enumerate() {
        if losses[..at].iter().any(|before| before.what == loss.what) { continue; }
        let (one, several, none, after) = loss.what.question();
        let same = || losses.iter().filter(|other| other.what == loss.what);
        if same().any(|other| other.target.is_empty()) { asks.push(format!("{none}{after}?")); }
        let names = same().filter(|other| !other.target.is_empty()).map(Loss::shown).collect::<Vec<_>>();
        let Some((last, others)) = names.split_last() else { continue };
        asks.push(if others.is_empty() { format!("{one}{last}{after}?") } else { format!("{several}{} y {last}{after}?", others.join(", ")) });
    }
    format!("{} No se puede deshacer.", asks.join(" "))
}

/// What `line` would lose. `exists`: whether a name is a file or folder there, which tells `git checkout <file>` from a branch.
pub(super) fn of(line: &Line, exists: &dyn Fn(&str) -> bool) -> Vec<Loss> {
    let mut found: Vec<Loss> = Vec::new();
    for step in &line.steps {
        let losses = match step.git() {
            Some((sub, args)) => of_git(sub, args, exists),
            None => of_program(line, step),
        };
        for loss in losses { if !found.contains(&loss) { found.push(loss); } }
    }
    found
}

fn of_git(sub: &str, args: &[Word], exists: &dyn Fn(&str) -> bool) -> Vec<Loss> {
    let after = args.iter().position(|w| w.text == "--");
    let options = &args[..after.unwrap_or(args.len())];
    let long = |names: &[&str]| options.iter().any(|w| names.iter().any(|n| w.text == *n || w.text.strip_prefix(n).is_some_and(|rest| rest.starts_with('='))));
    let short = |letter: char| options.iter().any(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains(letter));
    let names = || args.iter().filter(|w| !w.option() && w.text != "--").map(|w| w.text.as_str());
    let all = |what: What, names: Vec<&str>| if names.is_empty() { vec![Loss::new(what, "")] } else { names.into_iter().map(|n| Loss::new(what, n)).collect() };
    match sub {
        "push" if long(&["--dry-run"]) || short('n') => Vec::new(),
        "push" => {
            let refs = names().skip(1).collect::<Vec<_>>();
            let there = |r: &str| r.trim_start_matches('+').rsplit(':').next().unwrap_or_default().to_owned();
            if long(&["--delete"]) || short('d') { return all(What::RemoteBranch, refs); }
            let mut found = refs.iter().filter(|r| r.starts_with(':')).map(|r| Loss::new(What::RemoteBranch, &r[1..])).collect::<Vec<_>>();
            if long(&["--mirror", "--prune"]) { found.push(Loss::new(What::RemoteBranch, "")); }
            if long(&["--force", "--force-with-lease"]) || short('f') {
                found.push(Loss::new(What::Push, &refs.iter().find(|r| !r.starts_with(':')).map(|r| there(r)).unwrap_or_default()));
            } else { found.extend(refs.iter().filter(|r| r.starts_with('+')).map(|r| Loss::new(What::Push, &there(r)))); }
            found
        }
        "reset" if long(&["--hard"]) => all(What::Changes, Vec::new()),
        "clean" if (long(&["--force"]) || short('f')) && !(long(&["--dry-run"]) || short('n')) => all(What::Untracked, Vec::new()),
        "branch" if short('D') || (long(&["--delete"]) || short('d')) && (long(&["--force"]) || short('f')) => all(What::Branch, names().collect()),
        "checkout" if long(&["--orphan", "--track"]) || short('b') || short('B') => Vec::new(),
        "checkout" => match after {
            Some(at) => args[at + 1..].iter().map(|w| Loss::new(What::Changes, &w.text)).collect(),
            None if long(&["--force"]) || short('f') => all(What::Changes, Vec::new()),
            None => names().filter(|n| *n == "." || exists(n)).map(|n| Loss::new(What::Changes, n)).collect(),
        },
        "switch" if long(&["--force", "--discard-changes"]) || short('f') => all(What::Changes, Vec::new()),
        "restore" if !(long(&["--staged"]) || short('S')) || long(&["--worktree"]) || short('W') => all(What::Changes, names().collect()),
        "rm" if (long(&["--force"]) || short('f')) && !long(&["--cached"]) => all(What::Changes, names().collect()),
        "stash" if matches!(names().next(), Some("drop" | "clear")) => all(What::Stash, Vec::new()),
        "worktree" if names().next() == Some("remove") && (long(&["--force"]) || short('f')) => all(What::Worktree, names().skip(1).collect()),
        _ => Vec::new(),
    }
}

fn of_program(line: &Line, step: &Step) -> Vec<Loss> {
    let lower = |w: &Word| w.text.to_ascii_lowercase();
    let last = || step.args.iter().rev().find(|w| !w.option()).map_or("", |w| w.text.as_str());
    let one = |what: What, target: &str| vec![Loss::new(what, target)];
    match step.name.as_str() {
        name if DELETERS.contains(&name) => deleted(line, step),
        "robocopy" if step.has(&["/mir", "/purge"]) => one(What::Folder, step.args.iter().filter(|w| !w.text.starts_with('/')).nth(1).map_or("", |w| &w.text)),
        "rsync" if step.args.iter().any(|w| w.text.starts_with("--delete")) => one(What::Folder, last()),
        "format" => step.args.iter().find(|w| w.text.len() == 2 && w.text.ends_with(':')).map(|w| Loss::new(What::Disk, &w.text)).into_iter().collect(),
        "dd" => step.args.iter().find_map(|w| w.text.strip_prefix("of=")).filter(|to| *to != "/dev/null").map(|to| Loss::new(What::Disk, to)).into_iter().collect(),
        "cipher" if step.args.iter().any(|w| lower(w).starts_with("/w")) => one(What::Disk, ""),
        "shred" | "wipefs" => one(What::Disk, last()),
        "diskpart" | "format-volume" | "clear-disk" | "initialize-disk" | "remove-partition" => one(What::Disk, ""),
        name if name.starts_with("mkfs") => one(What::Disk, last()),
        "dropdb" => one(What::Data, last()),
        name if DATABASES.contains(&name) => {
            let mut text = step.args.iter().map(|w| w.text.as_str()).collect::<Vec<_>>();
            for at in reaching(line, step) { text.extend(line.steps[at].args.iter().map(|w| w.text.as_str())); }
            let text = fold(&text.join(" "));
            EMPTIES.iter().find_map(|phrase| text.find(phrase).map(|at| &text[at + phrase.len()..])).map(|rest| {
                let name = rest.split_whitespace().find(|w| !matches!(*w, "if" | "exists" | "table")).unwrap_or_default();
                Loss::new(What::Data, name.trim_matches(|c: char| !c.is_alphanumeric() && c != '_'))
            }).into_iter().collect()
        }
        "gh" if step.has(&["repo"]) && step.has(&["delete"]) => one(What::Elsewhere, last()),
        "gcloud" | "az" | "kubectl" if step.has(&["delete"]) => {
            let at = step.args.iter().position(|w| w.is("delete")).unwrap_or_default();
            one(What::Elsewhere, step.args[at + 1..].iter().find(|w| !w.option()).map_or("", |w| w.text.as_str()))
        }
        "aws" if step.args.iter().any(|w| w.text.starts_with("delete-") || w.text.starts_with("terminate-") || w.text == "rb") || step.has(&["rm"]) && step.has(&["--recursive"]) => one(What::Elsewhere, last()),
        "terraform" | "tofu" if step.has(&["destroy"]) => one(What::Elsewhere, ""),
        "docker" | "podman" if step.has(&["volume"]) && (step.has(&["rm"]) || step.has(&["prune"])) || step.has(&["prune"]) && step.has(&["--volumes"]) => one(What::Elsewhere, last()),
        _ => step.code().and_then(|code| ["rmSync(", "rmdirSync(", "rmtree(", "fs.rm(", "rm_rf("].iter().find_map(|call| code.split_once(call))).map(|(_, rest)| {
            let target = rest.trim_start().strip_prefix(['\'', '"', '`']).and_then(|rest| rest.split(['\'', '"', '`']).next()).unwrap_or_default();
            Loss::new(What::Folder, target)
        }).filter(|loss| !rebuilt(&loss.target)).into_iter().collect(),
    }
}

/// Every step whose output reaches `step`, near or far.
pub(super) fn reaching(line: &Line, step: &Step) -> Vec<usize> {
    let (mut found, mut next) = (Vec::new(), step.from.clone());
    while let Some(at) = next.pop() {
        if !found.contains(&at) { found.push(at); next.extend(&line.steps[at].from); }
    }
    found
}

/// What a deleter names: its paths, or those of the list that reaches it. Only a whole folder is a loss here.
fn deleted(line: &Line, step: &Step) -> Vec<Loss> {
    let deep = |step: &Step| step.args.iter().any(|w| {
        let lower = w.text.to_ascii_lowercase();
        lower == "--recursive" || lower == "/s" || lower.len() > 1 && "-recurse".starts_with(lower.as_str())
            || lower.len() <= 5 && lower.starts_with('-') && lower.contains('r') && lower[1..].bytes().all(|b| b"rfvid".contains(&b))
    });
    let names = |step: &Step| {
        let (mut found, mut args) = (Vec::new(), step.args.iter());
        while let Some(word) = args.next() {
            let lower = word.text.to_ascii_lowercase();
            if matches!(lower.as_str(), "-exclude" | "-erroraction" | "-ea" | "-depth" | "-maxdepth" | "-mindepth" | "-type" | "-mtime" | "-credential") { args.next(); continue; }
            if word.option() || lower.len() == 2 && lower.starts_with('/') { continue; }
            found.extend(word.text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned));
        }
        found
    };
    let lists = reaching(line, step).into_iter().map(|at| &line.steps[at]).filter(|from| LISTS.contains(&from.name.as_str())).collect::<Vec<_>>();
    let mut targets = names(step);
    // `$_` is what the list gives.
    targets.retain(|t| !t.starts_with("$_") && !t.to_ascii_lowercase().starts_with("$psitem"));
    let listed = targets.is_empty();
    if listed { targets = lists.iter().flat_map(|list| names(list)).collect(); }
    let recursive = step.name == "rimraf" || deep(step) || lists.iter().any(|list| list.name == "find" || deep(list));
    if !recursive { targets.retain(|t| matches!(t.rsplit(['/', '\\']).next(), Some("*" | "*.*"))); if targets.is_empty() { return Vec::new(); } }
    if targets.is_empty() { return vec![Loss::new(What::Folder, "")]; }
    // A list narrowed to what is rebuilt (`-Filter node_modules`) deletes only that.
    if listed && targets.iter().any(|t| rebuilt(t)) { return Vec::new(); }
    targets.into_iter().filter(|t| !rebuilt(t)).map(|t| Loss::new(What::Folder, &t)).collect()
}

/// Inside a folder that is made again, or in the temporary one of the system, without climbing out of it.
fn rebuilt(target: &str) -> bool {
    let path = target.trim_matches(['"', '\'']).replace('\\', "/").to_lowercase();
    let inside = |rest: &str| !rest.split('/').any(|part| part == "..");
    let temporary = std::env::temp_dir().to_string_lossy().replace('\\', "/").to_lowercase();
    if [temporary.trim_end_matches('/'), "$env:temp", "$env:tmp", "${env:temp}", "%temp%", "%tmp%", "$tmpdir", "${tmpdir}", "/tmp", "/var/tmp"].iter()
        .any(|folder| folder.len() > 3 && path.strip_prefix(folder).is_some_and(|rest| (rest.is_empty() || rest.starts_with('/')) && inside(rest))) { return true; }
    let parts = path.split('/').collect::<Vec<_>>();
    parts.iter().position(|part| REBUILT.contains(part)).is_some_and(|at| inside(&parts[at..].join("/")))
}

/// A word of the order, folded, with what follows it. What stands in quotes is one.
struct Said { text: String, quoted: bool, comma: bool, ends: bool, sentence: usize }

/// The order as words, and which of its sentences are questions.
fn said(order: &str) -> (Vec<Said>, Vec<bool>) {
    let (mut words, mut asks, mut quoted) = (Vec::<Said>::new(), vec![false], false);
    for line in order.lines() {
        for raw in line.split_whitespace() {
            let opens = raw.starts_with(['«', '"', '`', '“']);
            let inside = quoted || opens;
            if opens { quoted = true; }
            if raw.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']).ends_with(['»', '"', '`', '”']) { quoted = false; }
            let sentence = asks.len() - 1;
            if raw.contains(['¿', '?']) { asks[sentence] = true; }
            let end = raw.trim_end_matches(['»', '"', '`', '”', ')', '\'']);
            let text = fold(raw.trim_matches(|c: char| matches!(c, '«' | '»' | '"' | '`' | '“' | '”' | '\'' | '(' | ')' | '¿' | '?' | '¡' | '!' | ',' | ';' | ':')));
            let text = text.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']).to_owned();
            let ends = !inside && end.ends_with(['.', ';', '!', '?']) || raw.ends_with(['?', '!', ';']);
            let comma = raw.ends_with([',', ':']);
            match words.last_mut().filter(|w| inside && !opens && w.quoted && !w.ends) {
                Some(name) if !text.is_empty() => { name.text.push(' '); name.text.push_str(&text); (name.comma, name.ends) = (comma, ends); }
                None if !text.is_empty() => words.push(Said { text, quoted: inside, comma, ends, sentence }),
                _ => {}
            }
            if ends { asks.push(false); }
        }
        if let Some(word) = words.last_mut().filter(|w| !w.ends) { word.ends = true; asks.push(false); }
        quoted = false;
    }
    (words, asks)
}

const NOT: &[&str] = &["no", "sin", "nunca", "jamas", "ni", "not", "never", "don't", "dont", "without", "evita", "evitar", "avoid"];
/// What follows is not to be touched.
const KEPT: &[&str] = &["menos", "salvo", "excepto", "except", "conserva", "conservando", "dejando", "deja", "manten", "manteniendo", "keep", "sin", "without", "no", "not"];
const TURNS: &[&str] = &["pero", "but", "luego", "despues", "then", "aunque"];
const AND: &[&str] = &["y", "e", "o", "and", "or", "ni"];
const OF: &[&str] = &["de", "del", "en", "dentro", "desde", "sobre", "in", "of", "from", "on", "inside"];
const POINTS: &[&str] = &[
    "el", "la", "lo", "los", "las", "mi", "mis", "tu", "tus", "su", "sus", "the", "my", "ese", "esa", "esos", "esas", "este", "esta", "estos", "estas", "eso", "esto",
    "this", "that", "these", "those", "it", "them", "tambien", "also", "un", "una", "unos", "unas", "a", "al", "to", "todo", "toda", "todos", "todas", "all", "everything",
];
/// What tells nothing of which one it is. Any other word beside a thing is its name.
const TELLS: &[&str] = &[
    "viej", "antigu", "tempor", "vaci", "sobr", "sobra", "inutil", "duplic", "gener", "prueb", "test", "remot", "local", "fusion", "merge", "que", "con", "ya", "mas", "enter",
    "complet", "anterior", "ultim", "pasad", "usa", "uso", "hay", "est", "sirv", "por", "para", "como", "ahora", "antes", "hic", "hiz", "hech", "guard", "pendient", "sucia", "sucio",
    "version", "commit", "old", "stale", "unused", "temp", "entire", "whole", "last", "with", "is", "are", "if", "si", "aqui", "ahi", "alli", "here", "there", "please", "favor",
    "actual", "current", "before", "did", "made", "repo", "proyect", "project", "git", "origin", "pc", "bro", "dos", "tres", "two", "three", "se", "me", "han", "fue", "son", "unsaved", "local",
];

/// How a yes begins, and what goes with one and asks for nothing else.
const YES: &[&str] = &[
    "si", "sii", "siii", "sip", "dale", "ok", "okay", "okey", "oka", "vale", "hazlo", "hazla", "hazle", "confirmo", "adelante", "claro", "obvio", "correcto", "exacto", "perfecto",
    "procede", "sigue", "continua", "yes", "yeah", "yep", "sure",
];
const WITH_YES: &[&str] = &[
    "por", "favor", "porfa", "please", "bro", "gracias", "thanks", "ya", "nomas", "pues", "entonces", "seguro", "go", "ahead", "do", "dos", "tres", "ambas", "ambos", "both",
];
/// What joins one more thing to do to a yes, and what makes the whole a condition.
const MORE: &[&str] = &["y", "e", "and"];
const UNLESS: &[&str] = &["si", "if", "cuando", "when", "antes", "before", "primero", "first", "solo", "only", "mejor", "instead", "pero", "but", "otro", "otra"];

const DELETE: &[&str] = &["borr", "elimin", "suprim", "remov", "remuev", "delet", "eras", "wipe", "purg", "quit", "drop$", "destru", "destroy", "tira", "bota"];
const CLEAN: &[&str] = &["limpi", "vaci", "clean", "clear", "depur"];
const DISCARD: &[&str] = &["descart", "desech", "deshac", "deshaz", "deshag", "revert", "reviert", "restaur", "restabl", "reset", "discard", "undo", "restor", "vuelv", "volv", "regres"];
const FORCE: &[&str] = &["forz", "fuerz", "forc", "--force", "sobrescrib", "sobreescrib", "reescrib", "overwrit", "pisa", "machac"];

impl What {
    /// The question about one by its name, about several, about one without a name, and how each of them ends.
    fn question(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Push => ("¿Sobrescribo en el remoto la rama ", "¿Sobrescribo en el remoto las ramas ", "¿Sobrescribo la rama del remoto", ""),
            Self::RemoteBranch => ("¿Borro del remoto la rama ", "¿Borro del remoto las ramas ", "¿Borro ramas del remoto", ""),
            Self::Changes => ("¿Descarto los cambios de ", "¿Descarto los cambios de ", "¿Descarto los cambios de la carpeta", " que no están en un commit"),
            Self::Untracked => ("¿Borro ", "¿Borro ", "¿Borro los archivos que Git no tiene registrados", ""),
            Self::Branch => ("¿Borro la rama ", "¿Borro las ramas ", "¿Borro esas ramas", " con el trabajo que no esté fusionado"),
            Self::Stash => ("¿Borro ", "¿Borro ", "¿Borro lo que está guardado en el stash", ""),
            Self::Worktree => ("¿Borro la copia de trabajo ", "¿Borro las copias de trabajo ", "¿Borro esa copia de trabajo", " con sus cambios sin guardar"),
            Self::Folder => ("¿Borro ", "¿Borro ", "¿Borro esas carpetas", " con todo su contenido"),
            Self::Data => ("¿Borro los datos de ", "¿Borro los datos de ", "¿Borro esos datos", ""),
            Self::Disk => ("¿Borro todo el disco ", "¿Borro todos los discos ", "¿Borro todo ese disco", ""),
            Self::Elsewhere => ("¿Borro ", "¿Borro ", "¿Borro eso", " en la nube o en su servicio"),
        }
    }

    /// The verbs that ask for it and the things it is done to, by how the words begin.
    fn words(self) -> (Vec<&'static str>, &'static [&'static str]) {
        let of = |lists: &[&[&'static str]]| lists.concat();
        match self {
            Self::Push => (of(&[FORCE]), &["push", "sub", "publi", "rama", "branch", "remot", "origin", "histor", "github"]),
            Self::RemoteBranch | Self::Branch => (of(&[DELETE, CLEAN]), &["rama", "branch"]),
            Self::Changes => (of(&[DISCARD, DELETE, CLEAN]), &["cambio", "change", "modific", "edicion"]),
            Self::Untracked => (of(&[DELETE, CLEAN, DISCARD]), &["archivos", "ficheros", "files", "basura", "cambio", "change", "seguimiento", "untracked"]),
            Self::Stash => (of(&[DELETE, CLEAN, DISCARD]), &["stash"]),
            Self::Worktree => (of(&[DELETE, CLEAN, DISCARD]), &["worktree", "copia", "trabajo", "carpeta", "arbol", "folder"]),
            Self::Folder => (of(&[DELETE, CLEAN]), &["carpeta", "folder", "director", "archivos", "ficheros", "files", "cache", "contenid", "content", "proyecto", "repo", "worktree", "copia", "backup", "respaldo", "basura", "descarga", "logs", "artefact", "captura"]),
            Self::Data => (of(&[DELETE, CLEAN, DISCARD]), &["tabla", "table", "base", "database", "db", "bd", "dato", "data", "esquema", "schema", "coleccion", "redis", "cache"]),
            Self::Disk => (of(&[&["formate", "format$"], DELETE, CLEAN]), &["disco", "disk", "particion", "partition", "unidad", "drive", "usb", "pendrive", "volumen"]),
            Self::Elsewhere => (of(&[DELETE]), &["repo", "maquina", "vm", "instancia", "volumen", "servidor", "grupo", "recurso", "bucket", "cluster", "machine", "instance", "volume", "server"]),
        }
    }

    /// The command as somebody would type it in the order itself.
    fn typed(self) -> &'static [&'static str] {
        match self {
            Self::Push => &["push --force", "push -f"],
            Self::RemoteBranch => &["push origin --delete", "push --delete", "push origin :"],
            Self::Changes => &["reset --hard", "git restore", "git checkout --", "git checkout .", "--discard-changes"],
            Self::Untracked => &["git clean"],
            Self::Branch => &["git branch -d", "branch -d"],
            Self::Stash => &["stash drop", "stash clear"],
            Self::Worktree => &["worktree remove"],
            Self::Folder => &["rm -rf", "rm -fr", "rm -r", "remove-item", "rmdir /s", "rd /s", "del /s"],
            Self::Data => &["drop table", "drop database", "truncate table", "flushall"],
            Self::Disk => &["mkfs", "diskpart"],
            Self::Elsewhere => &["terraform destroy", "repo delete"],
        }
    }
}

/// A stem that ends in `$` is the whole word.
fn begins(word: &str, list: &[&str]) -> bool { list.iter().any(|stem| stem.strip_suffix('$').map_or_else(|| word.starts_with(stem), |whole| word == whole)) }

/// «bórrala», «eliminarlos»: the thing went before, in this order or in what was said.
fn points_back(verb: &str) -> bool { verb.len() > 6 && ["lo", "la", "los", "las"].iter().any(|end| verb.ends_with(end)) }

/// A name and not a word: it has a sign or a number inside, or stands in quotes.
fn is_name(word: &Said) -> bool {
    word.quoted || word.text.contains(['-', '_', '.', '/', '\\']) || word.text.contains(|c: char| c.is_ascii_digit()) && word.text.contains(char::is_alphabetic)
}

/// A «no» stands right before the word at `at`.
fn negated(words: &[Said], at: usize) -> bool {
    words[..at].iter().rev().take(4).take_while(|w| w.sentence == words[at].sentence && !w.comma && !TURNS.contains(&w.text.as_str())).any(|w| NOT.contains(&w.text.as_str()))
}

/// The verb at `at` asks for something. «No borres», «el botón que borra», «si borro», «la función de borrar» and «borrado» do not.
fn is_order(words: &[Said], asks: &[bool], at: usize) -> bool {
    let verb = words[at].text.as_str();
    let previous = at.checked_sub(1).map(|i| &words[i]).filter(|w| w.sentence == words[at].sentence).map_or("", |w| w.text.as_str());
    let told = ["ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas", "ando", "iendo", "cion", "ciones", "tion", "ed", "ing", "dor", "dores"].iter().any(|end| verb.ends_with(end));
    let described = verb.ends_with('o') && verb != "undo" && !points_back(verb) || matches!(previous, "that" | "which" | "when" | "if")
        || matches!(previous, "que" | "quien" | "cuando" | "si") && verb.ends_with(['a', 'o', 'n']) || matches!(previous, "de" | "para" | "al" | "por") && verb.ends_with('r');
    // A question is no order, unless it is the polite form of one.
    let polite = || words.iter().any(|w| w.sentence == words[at].sentence && matches!(w.text.as_str(), "puedes" | "podrias" | "podes" | "me" | "can" | "could" | "please" | "favor"));
    !(words[at].quoted || negated(words, at) || told || described) && (!asks[words[at].sentence] || polite())
}

impl Loss {
    /// The name people call the target by: the last part of a path, or of a branch without its short id.
    fn named_by(&self, word: &str) -> bool {
        let whole = fold(&self.target).replace('\\', "/");
        let whole = whole.trim_end_matches(['*', '/', ':']);
        if whole.is_empty() { return false; }
        let (word, last) = (word.replace('\\', "/"), whole.rsplit('/').next().unwrap_or(whole));
        let word = word.trim_end_matches(['*', '/', ':']);
        let plain = last.rsplit_once('-').filter(|(_, id)| id.len() == 6 && id.bytes().all(|b| b.is_ascii_hexdigit())).map_or(last, |(name, _)| name);
        !word.is_empty() && (word == whole || word == last || word == plain || word.ends_with(&format!("/{last}")) || whole.ends_with(&format!("/{word}")))
    }

    /// `answer` says yes to its question: «sí», «dale», «sí, bórrala», «sí, y luego compila». One with a condition, a «no» or
    /// something else to do instead does not.
    pub(super) fn agreed(&self, answer: &str) -> bool {
        let (words, asks) = said(answer);
        let (verbs, things) = self.what.words();
        let plain = |w: &Said| {
            let word = w.text.as_str();
            !NOT.contains(&word) && ([YES, WITH_YES, POINTS, AND].iter().any(|list| list.contains(&word)) || begins(word, &verbs) || begins(word, things) || self.named_by(word))
        };
        let begins_well = words.first().is_some_and(|w| YES.contains(&w.text.as_str()) || begins(&w.text, &verbs) && is_order(&words, &asks, 0));
        let yes = words.iter().take_while(|w| plain(w)).count();
        let adds = || words[..yes].iter().rposition(|w| MORE.contains(&w.text.as_str()))
            .is_some_and(|at| !words[at + 1..].iter().any(|w| [NOT, KEPT, UNLESS].iter().any(|list| list.contains(&w.text.as_str()))));
        begins_well && !asks.contains(&true) && (yes == words.len() || adds())
    }

    /// `text` asks about this one. Near its question it says that something goes and names it, or says what goes when the
    /// command gave no name.
    pub(super) fn named_in(&self, text: &str) -> bool {
        let (words, asks) = said(text);
        let near = |at: &usize| !asks.contains(&true) || asks[words[*at].sentence..].iter().take(3).any(|asks| *asks);
        let near = (0..words.len()).filter(near).collect::<Vec<_>>();
        let goes = |verbs: &[&str]| near.iter().any(|at| begins(&words[*at].text, verbs) && !negated(&words, *at));
        if self.target.is_empty() { return goes(&self.what.words().0); }
        goes(&[DELETE, CLEAN, DISCARD, FORCE].concat()) && near.iter().any(|at| self.named_by(&words[*at].text))
    }

    /// The words of `order` ask for this loss.
    pub(super) fn asked(&self, order: &str) -> bool {
        let (words, asks) = said(order);
        let typed = |at: usize, command: &str| {
            let whole = if words[at].quoted { words[at].text.clone() } else { words[at..].iter().take(command.split(' ').count()).map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ") };
            if words[at].quoted { format!(" {whole}").contains(&format!(" {command}")) } else { whole.starts_with(command) }
        };
        if (0..words.len()).any(|at| !negated(&words, at) && !asks[words[at].sentence] && self.what.typed().iter().any(|command| typed(at, command))) { return true; }
        let (verbs, things) = self.what.words();
        (0..words.len()).filter(|at| begins(&words[*at].text, &verbs)).any(|at| match self.what {
            What::Push => !negated(&words, at) && self.pushed(words.iter().filter(|w| w.sentence == words[at].sentence), things),
            _ => is_order(&words, &asks, at) && self.done_to(&words, at, things),
        })
    }

    /// A sentence that forces something speaks of this push.
    fn pushed<'a>(&self, sentence: impl Iterator<Item = &'a Said>, things: &[&str]) -> bool {
        let sentence = sentence.collect::<Vec<_>>();
        let named = sentence.iter().any(|w| self.named_by(&w.text));
        let other = sentence.windows(2).any(|pair| matches!(pair[0].text.as_str(), "rama" | "branch") && !begins(&pair[1].text, TELLS) && !POINTS.contains(&pair[1].text.as_str()) && !AND.contains(&pair[1].text.as_str()));
        named || !(other && !self.target.is_empty()) && sentence.iter().any(|w| begins(&w.text, things))
    }

    /// One of the things the verb at `at` is done to is the target.
    fn done_to(&self, words: &[Said], at: usize, things: &[&str]) -> bool {
        let verb = &words[at];
        let plain = |w: &Said| !w.quoted && (POINTS.contains(&w.text.as_str()) || OF.contains(&w.text.as_str()) || AND.contains(&w.text.as_str()) || begins(&w.text, TELLS) || w.text.bytes().all(|b| b.is_ascii_digit()));
        let thing = |w: &Said| !w.quoted && begins(&w.text, things);
        let reach = words[at + 1..].iter().take_while(|w| w.sentence == verb.sentence).take_while(|w| !TURNS.contains(&w.text.as_str())).collect::<Vec<_>>();
        let (reach, kept) = reach.split_at(reach.iter().position(|w| KEPT.contains(&w.text.as_str())).unwrap_or(reach.len()));
        if kept.iter().any(|w| self.named_by(&w.text)) { return false; }
        // «a1, b2 y c3»; «y compila» is another order.
        let mut objects: Vec<Vec<&Said>> = vec![Vec::new()];
        for (i, word) in reach.iter().enumerate() {
            let joins = if i == 0 { verb.comma } else { reach[i - 1].comma || AND.contains(&reach[i - 1].text.as_str()) };
            if joins && !(plain(word) || is_name(word) || thing(word) || self.named_by(&word.text)) { break; }
            if joins && i > 0 { objects.push(Vec::new()); }
            objects.last_mut().expect("one at least").push(word);
        }
        // Cleaning is not deleting, unless it says what: «limpia el proyecto» asks for no folder.
        let vague = !matches!(self.what, What::Data | What::Disk | What::Elsewhere) && !begins(&verb.text, CLEAN);
        let whole = matches!(self.what, What::Folder | What::Data | What::Disk) && begins(&verb.text, CLEAN);
        objects.iter().enumerate().any(|(i, object)| {
            // What it is about: the first part that is no «todo lo de…».
            let Some(head) = object.split(|w| OF.contains(&w.text.as_str())).find(|part| part.iter().any(|w| !plain(w))) else {
                if i > 0 || !vague { return false; }
                if object.is_empty() && !points_back(&verb.text) { return false; }
                // «bórrala»: what was named before is the thing.
                let names = |i: &usize| is_name(&words[*i]) || self.named_by(&words[*i].text) || *i > 0 && thing(&words[*i - 1]) && !plain(&words[*i]);
                let mut earlier = (0..at).filter(names).peekable();
                return earlier.peek().is_none() || earlier.any(|i| self.named_by(&words[i].text));
            };
            if head.iter().any(|w| self.named_by(&w.text)) { return true; }
            if !head.iter().any(|w| thing(w)) { return false; }
            let target = fold(&self.target);
            let mut names = object.iter().filter(|w| !plain(w) && !thing(w)).peekable();
            if names.peek().is_none() { return !whole || object.iter().any(|w| thing(w) && target.contains(&w.text)); }
            names.any(|w| self.named_by(&w.text) || w.text.len() >= 4 && target.contains(&w.text))
        })
    }
}
