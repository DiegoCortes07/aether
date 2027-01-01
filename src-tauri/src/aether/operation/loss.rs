//! What a command would lose for good, and whether the words of the order asked for it. The commands are the destructive
//! ones of `assistant::policy`, read as commands and not as words; the order is the user's, as the host bound it, and
//! never the model's text. When in doubt nobody asked: one plain «sí» to the question settles it (`Asked`).
use super::line::{absolute, Line, Step, Word};
use crate::assistant::policy::fold;
use std::path::Path;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What { Push, RemoteBranch, Changes, Untracked, Branch, Stash, Worktree, Folder, Data, Disk, Elsewhere }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Loss {
    pub(super) what: What,
    /// What goes, as the command names it; empty when it does not.
    pub(super) target: String,
    /// The project or the machine where it goes, when `target` alone does not say it.
    pub(super) place: String,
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

    /// The same thing as one of `losses` was asked about in another place.
    pub(super) fn elsewhere(&self, losses: &[Loss]) -> bool {
        losses.iter().any(|loss| self.asked.iter().chain(&self.settled).any(|known| known.place != loss.place && known.what == loss.what && known.target == loss.target))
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
const DELETERS: &[&str] = &["rm", "del", "erase", "rd", "rmdir", "ri", "remove-item", "rimraf", "del-cli"];
const LISTS: &[&str] = &["get-childitem", "gci", "ls", "dir", "get-item", "gi", "find"];
const PICK: &[&str] = &["where-object", "where", "?", "select-object", "select"];
const DATABASES: &[&str] = &["psql", "mysql", "mariadb", "sqlite3", "sqlcmd", "mongosh", "mongo", "redis-cli", "clickhouse-client"];
const EMPTIES: &[&str] = &["drop table", "drop database", "drop schema", "truncate table", "truncate ", "dropdatabase(", "flushall", "flushdb"];

/// Characters of a name in a question. Of a longer path only its last part is said.
const NAME_CHARS: usize = 120;

impl Loss {
    fn new(what: What, target: &str) -> Self { Self { what, target: target.trim_matches(['"', '\'']).to_owned(), place: String::new() } }

    fn shown(&self) -> String {
        let name = if self.target.chars().count() > NAME_CHARS { format!("…/{}", last(&self.target)) } else { self.target.clone() };
        format!("«{}»", crate::assistant::clean(&name, NAME_CHARS))
    }

    /// What nobody can be asked about: the command says what goes, or where, with a variable or not at all.
    pub(super) fn hidden(&self) -> Option<&str> {
        let unknown = |text: &&str| {
            let lower = text.to_lowercase();
            lower.match_indices('$').any(|(at, _)| !["env:", "home", "pwd", "userprofile", "tmpdir"].iter().any(|known| lower[at + 1..].trim_start_matches('{').starts_with(known)))
        };
        if self.what == What::Folder && self.target.is_empty() { return Some(""); }
        [self.target.as_str(), self.place.as_str()].into_iter().find(unknown)
    }
}

/// The last part of a path.
fn last(path: &str) -> &str { path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default() }

/// «a», «b» y «c», each once.
fn joined(names: impl Iterator<Item = String>) -> (String, usize) {
    let mut all: Vec<String> = Vec::new();
    for name in names { if !all.contains(&name) { all.push(name); } }
    let count = all.len();
    (match all.pop() { Some(last) if count > 1 => format!("{} y {last}", all.join(", ")), last => last.unwrap_or_default() }, count)
}

/// The questions that settle `losses`, for the user: one for each kind of thing, with the names the command gives.
/// `elsewhere`: they were asked the same about another place, so each question says its own.
pub(super) fn questions(losses: &[Loss], elsewhere: bool) -> String {
    let mut asks: Vec<String> = Vec::new();
    let (places, known) = joined(losses.iter().filter(|loss| elsewhere && !loss.place.is_empty()).map(|loss| format!("«{}»", crate::assistant::clean(last(&loss.place), NAME_CHARS))));
    if known > 0 { asks.push(format!("En {places}:")); }
    for (at, loss) in losses.iter().enumerate() {
        if losses[..at].iter().any(|before| before.what == loss.what) { continue; }
        let (one, several, none, after) = loss.what.question();
        let same = || losses.iter().filter(|other| other.what == loss.what);
        if same().any(|other| other.target.is_empty()) { asks.push(format!("{none}{after}?")); }
        let (names, count) = joined(same().filter(|other| !other.target.is_empty()).map(Loss::shown));
        if count > 0 { asks.push(format!("{}{names}{after}?", if count > 1 { several } else { one })); }
    }
    format!("{} No se puede deshacer.", asks.join(" "))
}

/// What `line` would lose. `exists`: whether a file or folder is there, which tells `git checkout <file>` from a branch.
/// `project`: the one that holds a folder. Both get paths from where the line starts.
pub(super) fn of(line: &Line, exists: &dyn Fn(&Path) -> bool, project: &dyn Fn(&Path) -> String) -> Vec<Loss> {
    let mut found: Vec<Loss> = Vec::new();
    for (index, step) in line.steps.iter().enumerate() {
        let there = |name: &str| exists(&step.at.join(name)) || exists(Path::new(name));
        let losses = match step.git() {
            Some((sub, args)) => of_git(sub, args, &there),
            None => of_program(line, step),
        };
        // What a variable holds goes by its own name, when the line says it.
        for mut loss in losses.iter().flat_map(|loss| line.said(&loss.target, index).into_iter().map(|target| Loss { target, ..loss.clone() })) {
            if loss.what == What::Folder && step.name != "clear-recyclebin" && remade(&step.at, &loss.target) { continue; }
            // A yes is for the place it was asked about, unless the name says it all: a whole path, a repository of a service.
            let whole = absolute(&loss.target).is_some() || matches!(loss.what, What::Disk | What::Elsewhere) && !loss.target.is_empty();
            let at = step.at.to_string_lossy();
            if step.away { loss.place = line.machines(); } else if !whole { loss.place = if at.contains('$') { at.into_owned() } else { project(&step.at) }; }
            if !found.contains(&loss) { found.push(loss); }
        }
    }
    found
}

fn of_git(sub: &str, args: &[Word], exists: &dyn Fn(&str) -> bool) -> Vec<Loss> {
    let after = args.iter().position(|w| w.text == "--");
    let options = &args[..after.unwrap_or(args.len())];
    let long = |names: &[&str]| options.iter().any(|w| names.iter().any(|n| w.text == *n || w.text.strip_prefix(n).is_some_and(|rest| rest.starts_with('='))));
    let short = |letter: char| options.iter().any(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains(letter));
    // `git restore --source HEAD~1 a.txt` takes a.txt from there.
    let source = |at: usize| sub == "restore" && at > 0 && matches!(args[at - 1].text.as_str(), "-s" | "--source");
    let names = || args.iter().enumerate().filter(|(at, w)| !w.option() && w.text != "--" && !source(*at)).map(|(_, w)| w.text.as_str());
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
    let after = |word: &str| step.args.iter().skip_while(|w| !w.is(word)).skip(1).find(|w| !w.option()).map_or("", |w| w.text.as_str());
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
        "wsl" if step.has(&["--unregister"]) => one(What::Disk, last()),
        "clear-recyclebin" => one(What::Folder, "papelera"),
        name if name.starts_with("mkfs") => one(What::Disk, last()),
        "dropdb" => one(What::Data, last()),
        name if DATABASES.contains(&name) => {
            let mut text = step.args.iter().map(|w| w.text.as_str()).collect::<Vec<_>>();
            for at in reaching(line, step) { text.extend(line.steps[at].args.iter().map(|w| w.text.as_str())); }
            fold(&text.join(" ")).split(';').flat_map(|one| emptied(&one_line(one))).map(|name| Loss::new(What::Data, &name)).collect()
        }
        // What empties the data of a project in one command.
        "docker" | "podman" | "docker-compose" if step.has(&["down"]) && step.has(&["-v", "--volumes"]) => one(What::Data, "docker compose"),
        "supabase" if step.has(&["db"]) && step.has(&["reset"]) => one(What::Data, "supabase"),
        "prisma" if step.has(&["migrate"]) && step.has(&["reset"]) || step.has(&["--force-reset"]) => one(What::Data, "prisma"),
        "php" | "rails" | "rake" | "sequelize" | "sequelize-cli" | "typeorm" if step.has(&["migrate:fresh", "migrate:refresh", "migrate:reset", "db:wipe", "db:drop", "db:reset", "schema:drop"]) => {
            one(What::Data, if step.name == "php" { "artisan" } else { &step.name })
        }
        "python" | "python3" | "py" if step.has(&["flush"]) && step.args[0].text.ends_with("manage.py") => one(What::Data, "manage.py"),
        "gh" if step.has(&["delete"]) && step.has(&["repo", "release", "issue", "gist", "secret", "variable", "codespace"]) => one(What::Elsewhere, after("delete")),
        "gh" if step.has(&["api"]) && (step.has(&["-XDELETE"]) || step.value(&["-X", "--method"]).is_some_and(|method| method.eq_ignore_ascii_case("delete"))) => {
            one(What::Elsewhere, step.args.iter().find(|w| !w.option() && !w.is("api") && !w.is("delete")).map_or("", |w| w.text.as_str()))
        }
        "gcloud" | "gsutil" if step.has(&["rm"]) && (step.has(&["-r", "--recursive"]) || last().ends_with('*')) => one(What::Elsewhere, last()),
        "gcloud" | "az" | "kubectl" if step.has(&["delete"]) => one(What::Elsewhere, after("delete")),
        "aws" if step.args.iter().any(|w| w.text.starts_with("delete-") || w.text.starts_with("terminate-") || w.text == "rb") || step.has(&["rm"]) && step.has(&["--recursive"]) => one(What::Elsewhere, last()),
        "terraform" | "tofu" if step.has(&["destroy"]) => one(What::Elsewhere, ""),
        "docker" | "podman" if step.has(&["volume"]) && (step.has(&["rm"]) || step.has(&["prune"])) || step.has(&["prune"]) && step.has(&["--volumes"]) => one(What::Elsewhere, last()),
        _ => step.code().and_then(|code| {
            let whole: &[&str] = if code.contains("recursive") { &["rmtree(", "rm_rf(", "rmSync(", "rmdirSync(", ".rm(", ".rmdir("] } else { &["rmtree(", "rm_rf("] };
            whole.iter().find_map(|call| code.split_once(call))
        }).map(|(_, rest)| {
            let target = rest.trim_start().strip_prefix(['\'', '"', '`']).and_then(|rest| rest.split(['\'', '"', '`']).next()).unwrap_or_default();
            Loss::new(What::Folder, target)
        }).filter(|loss| !rebuilt(&loss.target)).into_iter().collect(),
    }
}

/// The tables that `one`, a statement for a database, leaves without data.
fn emptied(one: &str) -> Vec<String> {
    let inside = |c: char| c.is_alphanumeric() || c == '_';
    let all = || one.split_once("delete from ").filter(|(_, rest)| !rest.split(|c: char| !inside(c)).any(|w| w == "where"));
    if let Some((_, rest)) = EMPTIES.iter().find_map(|phrase| one.split_once(phrase)).or_else(all) {
        let mut names = Vec::new();
        for word in rest.split_whitespace().filter(|w| !matches!(*w, "if" | "exists" | "table")) {
            names.push(word.trim_matches(|c: char| !inside(c)).to_owned());
            if !word.ends_with(',') { break; }
        }
        return if names.is_empty() { vec![String::new()] } else { names };
    }
    [".drop()", ".deletemany({})"].iter().find_map(|call| one.split_once(call)).and_then(|(before, _)| before.rsplit(|c: char| !inside(c)).next()).map(str::to_owned).into_iter().collect()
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
    if step.args.iter().any(|w| matches!(w.text.to_ascii_lowercase().as_str(), "-whatif" | "-whatif:$true")) { return Vec::new(); }
    let deep = |step: &Step| step.args.iter().any(|w| {
        let lower = w.text.to_ascii_lowercase();
        let lower = lower.strip_suffix(":$true").unwrap_or(&lower);
        lower == "--recursive" || lower == "/s" || lower.len() > 1 && "-recurse".starts_with(lower)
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
    let from = reaching(line, step);
    let mut targets = names(step);
    // `$_` is what the list gives, and `(Get-Item x).FullName` what stands before it.
    targets.retain(|t| !t.starts_with("$_") && !t.to_ascii_lowercase().starts_with("$psitem") && !t.eq_ignore_ascii_case(".fullname"));
    // So is the variable that holds it: `foreach ($f in …)`, `$todo | Remove-Item`.
    let variable = |text: &str| text.starts_with('$').then(|| text.split(['.', '[']).next().unwrap_or(text).to_lowercase());
    let given = if targets.is_empty() { from.iter().filter(|at| line.steps[**at].name.is_empty()).flat_map(|at| names(&line.steps[*at])).collect() } else { targets.clone() };
    let held = given.iter().filter_map(|t| variable(t)).filter_map(|name| {
        let set = line.steps.iter().filter(|s| s.name == "=" && s.args.first().is_some_and(|w| w.text == name)).flat_map(|s| reaching(line, s)).collect::<Vec<_>>();
        set.iter().any(|at| LISTS.contains(&line.steps[*at].name.as_str())).then_some((name, set))
    }).collect::<Vec<_>>();
    targets.retain(|t| !held.iter().any(|(name, _)| variable(t).as_ref() == Some(name)));
    let sources = || from.iter().chain(held.iter().flat_map(|(_, set)| set)).map(|at| &line.steps[*at]);
    let lists = sources().filter(|from| LISTS.contains(&from.name.as_str())).collect::<Vec<_>>();
    let listed = targets.is_empty();
    if listed { targets = lists.iter().flat_map(|list| names(list)).collect(); }
    // `'dist', 'docs' | % { Remove-Item $_ }`: the texts themselves, whatever picks among them.
    if listed && lists.is_empty() {
        let mut given = from.iter().copied().filter(|at| !PICK.contains(&line.steps[*at].name.as_str()) && line.steps[*at].name != "test-path").collect::<Vec<_>>();
        given.sort_unstable();
        targets = line.gives(&given).unwrap_or_default();
    }
    let recursive = matches!(step.name.as_str(), "rimraf" | "del-cli") || deep(step) || lists.iter().any(|list| list.name == "find" || deep(list));
    if !recursive {
        let leaf = |t: &str| t.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        let every = |t: &str| matches!(leaf(t).as_str(), "*" | "*.*");
        // `Get-ChildItem docs | Remove-Item` takes all that docs has, unless something picks among it.
        let whole = listed && lists.iter().any(|list| !matches!(list.name.as_str(), "get-item" | "gi" | "find")) && !targets.iter().any(|t| !every(t) && t.contains(['*', '?']))
            && !sources().any(|s| PICK.contains(&s.name.as_str()));
        if whole && targets.is_empty() { targets.push(".".into()); }
        targets.retain(|t| every(t) || whole && (matches!(leaf(t).as_str(), "." | "..") || !leaf(t).contains('.')));
        if targets.is_empty() { return Vec::new(); }
    }
    if targets.is_empty() { return vec![Loss::new(What::Folder, "")]; }
    // A list narrowed to what is rebuilt (`-Filter node_modules`) deletes only that.
    if listed && !lists.is_empty() && lists.iter().all(|list| list.args.windows(2).any(|pair| pair[0].is("-filter") && rebuilt(&pair[1].text))) { return Vec::new(); }
    targets.into_iter().filter(|t| !rebuilt(t)).map(|t| Loss::new(What::Folder, &t)).collect()
}

/// A path in one way of writing it.
fn even(target: &str) -> String { target.trim_matches(['"', '\'']).replace('\\', "/").to_lowercase() }

fn climbs(path: &str) -> bool { path.split('/').any(|part| part == "..") }

/// In the temporary folder of the system, without climbing out of it.
pub(super) fn temporary(target: &str) -> bool { in_temp(target, true) }

// A temporary root can contain other users' work. Only its children are disposable.
fn in_temp(target: &str, allow_root: bool) -> bool {
    let (path, own) = (even(target), even(&std::env::temp_dir().to_string_lossy()));
    [own.trim_end_matches('/'), "$env:temp", "$env:tmp", "${env:temp}", "%temp%", "%tmp%", "$tmpdir", "${tmpdir}", "${tmpdir:-/tmp}", "/tmp", "/var/tmp"].iter()
        .any(|folder| folder.len() > 3 && path.strip_prefix(folder).is_some_and(|rest| (allow_root && rest.is_empty() || rest.starts_with('/') && rest.split('/').any(|p| !matches!(p, "" | "."))) && !climbs(rest)))
}

/// Inside a folder that is made again, or in the temporary one.
fn rebuilt(target: &str) -> bool {
    let path = even(target);
    let parts = path.split('/').collect::<Vec<_>>();
    in_temp(target, false) || parts.iter().position(|part| REBUILT.contains(part)).is_some_and(|at| !climbs(&parts[at..].join("/")))
}

/// The same, also when it is the folder where the line works that says so.
fn remade(at: &Path, target: &str) -> bool {
    let there = at.to_string_lossy();
    if there.is_empty() || target.is_empty() || absolute(target).is_some() || target.starts_with(['/', '\\', '$', '%', '~']) { return rebuilt(target); }
    let whole = format!("{there}/{target}");
    // The name of a folder that has the whole project in it says nothing of this.
    rebuilt(target) || in_temp(&whole, false) || !(at.is_absolute() || absolute(&there).is_some() || there.starts_with(['/', '\\', '$'])) && rebuilt(&whole)
}

/// A word of the order, folded, with what follows it. What stands in quotes is one.
struct Said { text: String, quoted: bool, comma: bool, colon: bool, ends: bool, sentence: usize }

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
            let (comma, colon) = (raw.ends_with([',', ':']), raw.ends_with(':'));
            match words.last_mut().filter(|w| inside && !opens && w.quoted && !w.ends) {
                Some(name) if !text.is_empty() => { name.text.push(' '); name.text.push_str(&text); (name.comma, name.colon, name.ends) = (comma, colon, ends); }
                None if !text.is_empty() => words.push(Said { text, quoted: inside, comma, colon, ends, sentence }),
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
/// Before a verb they ask or explain instead of ordering it: «dime cómo borrar», «es seguro borrar».
const ASKING: &[&str] = &[
    "como", "cual", "cuales", "cuanto", "cuantos", "cuantas", "donde", "quien", "quienes", "explica", "explicame", "entender", "entiendo", "sabes", "saber", "seguro", "segura", "puedo", "puede",
    "pueden", "podemos", "debo", "deberia", "deberias", "deberiamos", "conviene", "cuidado", "how", "why", "what", "which", "where", "who", "whether", "should", "safe", "explain",
];
/// The word before «borra» that makes it what somebody or something does.
const SOMEBODY: &[&str] = &["that", "which", "when", "if", "it", "this", "el", "the", "eso", "esto", "algo", "alguien", "nadie"];
/// What begins the name of who does it: «el script borra».
const ARTICLES: &[&str] = &["el", "la", "los", "las", "un", "una", "mi", "mis", "tu", "tus", "su", "sus", "este", "esta", "estos", "estas", "ese", "esa", "esos", "esas", "the", "my", "your", "this", "that", "these", "those"];
/// With one of these a name already has its verb, and what follows is an order: «la rama ya está fusionada, borra…».
const STANDS: &[&str] = &["ya", "es", "son", "no", "esta", "estan", "quedo", "hay", "tiene", "puedes", "podrias", "quiero", "necesito", "toca", "falta", "asi", "is", "are", "can", "could"];
/// «Cuando acabe el build borra…»: the name belongs to the condition.
const WHEN: &[&str] = &["cuando", "si", "al", "apenas", "de", "when", "once", "after", "if"];
const PRONOUNS: &[&str] = &["se", "me", "te", "nos", "le", "les", "lo", "la", "los", "las"];
/// What an infinitive hangs from when it asks for something, alone or with a word between: «quiero borrar», «hay que borrar».
const WISHES: &[&str] = &["quiero", "queremos", "quisiera", "necesito", "necesitamos", "mejor", "puedes", "podrias", "podes", "toca", "falta", "intenta", "ya"];
const WISHED_BY: &[(&str, &[&str])] = &[
    ("que", &["hay", "tienes", "tenemos"]), ("a", &["ayudame", "ayudas", "vamos", "procede", "pasa", "vuelve"]), ("de", &["encargate", "ocupate", "termina", "acaba", "trata", "favor"]),
    ("to", &["want", "need", "have", "like", "you", "me"]),
];
/// How a verb ends when it tells: «borrado», «borraste», «deleting».
const TOLD: &[&str] = &[
    "ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas", "ando", "iendo", "cion", "ciones", "tion", "ed", "itten", "ing", "dor", "dores", "aste", "iste", "aron", "ieron", "amos", "imos",
    "aba", "aban", "aria", "arian", "ara", "aran", "i",
];
/// Verbs whose present ends in «e», «deshace», and their wish in «a», «que deshagas». With the others it is the other way round.
const IN_E: &[&str] = &["desha", "revert", "reviert", "vuelv", "volv", "destru", "suprim", "restabl"];
/// «Borré» without its accent, which only after a «que» is a wish, and «it deletes».
const PAST: &[&str] = &["borre", "elimine", "quite", "limpie", "vacie", "descarte", "deseche", "restaure", "purgue", "depure", "resetee", "formatee"];
const DOES: &[&str] = &["deletes", "removes", "erases", "wipes", "purges", "drops", "destroys", "cleans", "clears", "discards", "restores", "resets", "reverts", "undoes", "overwrites", "forces"];
/// Before a colon they tell what somebody said, what was done or what came out.
const SAYS: &[&str] = &[
    "dice", "dicen", "dijo", "dijeron", "dijiste", "sale", "salio", "aparece", "aparecio", "respondio", "contesto", "propone", "sugiere", "recomienda", "muestra", "hice", "hizo", "ejecute", "ejecuto", "corri",
    "corrio", "error", "hint", "says", "said", "got", "ran", "did",
];
/// Verbs that order to run what is written after them, and those that order to push.
const RUN: &[&str] = &[
    "haz$", "hazme$", "hazle$", "hazlo$", "hagas$", "haga$", "hacer$", "corre$", "corras$", "corra$", "correr$", "ejecuta$", "ejecutes$", "ejecutar$", "lanza$", "lances$", "lanzar$", "usa$", "uses$", "usar$",
    "aplica$", "apliques$", "aplicar$", "tira$", "mete$", "dale$", "run$", "do$", "execute$",
];
const PUSHES: &[&str] = &[
    "push$", "pushea", "sube$", "subelo$", "subela$", "subelos$", "subir$", "suba$", "subas$", "empuja", "publica$", "publicalo$", "publiques$", "manda$", "mandalo$", "mandes$", "upload$", "publish$",
];
/// How a push is, and not an order by itself: «un push forzado», «con --force».
const FORCED: &[&str] = &["--force", "force", "forced", "forzado", "forzada", "forzando"];
/// What may stand before a command that is written as the order itself.
const LEADS: &[&str] = &["git", "sudo", "npx", "y", "e", "and", "ahora", "now", "primero", "bro", "por", "favor", "porfa", "please", "ok", "dale", "si", "solo", "just", "tambien", "also"];
/// A question that asks about what was said just before it: «¿Lo hago?», «¿Te parece bien?».
const SHALL_I: &[&str] = &[
    "hago", "haga", "hagamos", "sigo", "siga", "seguimos", "procedo", "proceda", "procedemos", "continuo", "continue", "confirmas", "parece", "bien", "acuerdo", "quieres", "prefieres", "que", "te", "asi", "con",
    "entonces", "doy", "shall", "should", "i", "go", "ahead", "proceed", "do", "ok", "dale", "adelante", "si",
];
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

const DELETE: &[&str] = &["borr", "elimin", "suprim", "remov", "remuev", "delet", "eras", "wipe", "purg", "quit", "drop$", "destru", "destroy", "tira", "bota", "deshazte$", "deshagas$"];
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
            Self::Data => (of(&[DELETE, CLEAN, DISCARD]), &["tabla", "table", "base", "database", "db", "bd", "dato", "data", "esquema", "schema", "coleccion", "redis", "cache", "volumen", "volume"]),
            Self::Disk => (of(&[&["formate", "format$"], DELETE, CLEAN]), &["disco", "disk", "particion", "partition", "unidad", "drive", "usb", "pendrive", "volumen", "distro"]),
            Self::Elsewhere => (of(&[DELETE]), &["repo", "maquina", "vm", "instancia", "volumen", "servidor", "grupo", "recurso", "bucket", "cluster", "machine", "instance", "volume", "server", "release", "issue", "gist", "secret", "variable"]),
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
            Self::Folder => &["rm -rf", "rm -fr", "rm -r", "remove-item", "rmdir /s", "rd /s", "del /s", "rimraf"],
            Self::Data => &["drop table", "drop database", "truncate table", "flushall", "docker compose down -v", "docker compose down --volumes", "supabase db reset", "prisma migrate reset", "php artisan migrate:fresh", "rails db:drop", "rails db:reset"],
            Self::Disk => &["mkfs", "diskpart"],
            Self::Elsewhere => &["terraform destroy", "repo delete", "gh release delete"],
        }
    }
}

/// Things that may have any name. Of the others the target tells which they are: «los logs», «la caché».
const ANY_NAME: &[&str] = &["carpeta", "folder", "director", "archivos", "ficheros", "files", "contenid", "content", "proyecto", "repo", "worktree", "copia"];
/// What the disk calls in English and people in Spanish.
const ON_DISK: &[(&str, &str)] = &[("descarga", "download"), ("escritorio", "desktop"), ("documento", "document"), ("imagen", "picture"), ("respaldo", "backup"), ("captura", "screenshot"), ("artefact", "artifact")];

/// A stem that ends in `$` is the whole word.
fn begins(word: &str, list: &[&str]) -> bool { list.iter().any(|stem| stem.strip_suffix('$').map_or_else(|| word.starts_with(stem), |whole| word == whole)) }

/// «bórrala», «eliminarlos»: the thing went before, in this order or in what was said.
fn points_back(verb: &str) -> bool { bare(verb).len() < verb.len() }

/// The verb without the thing: «borra», «eliminar».
fn bare(verb: &str) -> &str { ["los", "las", "lo", "la"].iter().find_map(|end| verb.strip_suffix(end)).filter(|bare| bare.len() > 2).unwrap_or(verb) }

/// A name and not a word: it has a sign or a number inside, or stands in quotes.
fn is_name(word: &Said) -> bool {
    word.quoted || word.text.contains(['-', '_', '.', '/', '\\']) || word.text.contains(|c: char| c.is_ascii_digit()) && word.text.contains(char::is_alphabetic)
}

/// What stands before the word at `at` in its part of the sentence, which a comma or a «pero» closes.
fn before(words: &[Said], at: usize) -> &[Said] {
    let same = words[..at].iter().rev().take_while(|w| w.sentence == words[at].sentence && !w.comma && !TURNS.contains(&w.text.as_str())).count();
    &words[at - same..at]
}

fn any_of(words: &[Said], list: &[&str]) -> bool { words.iter().any(|w| list.contains(&w.text.as_str())) }

/// A «no» stands right before the word at `at`, or anywhere before the «que» it hangs from: «no es necesario que la borres».
fn negated(words: &[Said], at: usize) -> bool {
    let before = before(words, at);
    let hangs = any_of(&before[before.len().saturating_sub(2)..], &["que"]);
    any_of(&before[if hangs { 0 } else { before.len().saturating_sub(4) }..], NOT)
}

/// An infinitive asks for something when it begins the order or hangs from a wish: «quiero borrar», «hay que compilar, probar y
/// borrar». `before`: what stands before it in its sentence.
fn wished(before: &[Said]) -> bool {
    let back = |n: usize| before.len().checked_sub(n).map_or("", |i| before[i].text.as_str());
    let Some(last) = before.last().filter(|w| !(w.colon || TURNS.contains(&w.text.as_str()))) else { return true };
    if last.comma || AND.contains(&back(1)) {
        return before.iter().rposition(|w| ["ar", "er", "ir"].iter().any(|end| bare(&w.text).ends_with(end))).is_none_or(|first| wished(&before[..first]));
    }
    LEADS.contains(&back(1)) && back(1) != "por" || WISHES.contains(&back(1)) || WISHED_BY.iter().any(|(link, heads)| back(1) == *link && heads.contains(&back(2)))
}

/// It always goes like that: «cuando guardo borra», «cada vez que compilo», «al abrir».
fn is_habit(before: &[Said]) -> bool {
    any_of(before, &["siempre", "cada", "always", "every"]) || before.windows(2).any(|pair| match (pair[0].text.as_str(), pair[1].text.as_str()) {
        ("cuando" | "si" | "que", word) => word.len() > 2 && word.ends_with('o') && !["todo", "eso", "esto", "algo", "listo"].contains(&word),
        ("al", word) => word.ends_with('r') && !["terminar", "acabar", "finalizar"].contains(&word),
        _ => false,
    })
}

/// Somebody else does it: «la app borra», «si el build borra». «En la vm borra» and «si el build pasa borra» are orders.
fn has_subject(before: &[Said]) -> bool {
    let word = |at: usize| before[at].text.as_str();
    (0..before.len().saturating_sub(1)).filter(|at| ARTICLES.contains(&word(*at))).any(|at| {
        let name = &before[at + 1..];
        // «Ya esta fusionada»: there it is a verb.
        let begins = at == 0 || at == 1 && name.len() == 1 && ["si", "cuando", "when", "if"].contains(&word(0)) || !(word(at) == "esta" || WHEN.contains(&word(0)) || any_of(name, AND) || OF.contains(&word(at - 1)) || ["a", "con", "por", "para", "with", "to", "for"].contains(&word(at - 1)));
        begins && !any_of(name, STANDS)
    })
}

/// The verb at `at` asks for something. «No borres», «el botón que borra», «si borro», «la función de borrar», «borrado»,
/// «borraste», «dime cómo borrar» and «la app borra» do not. Most of the time nobody writes the accents nor the question marks.
fn is_order(words: &[Said], asks: &[bool], at: usize) -> bool {
    let (verb, before) = (bare(&words[at].text), before(words, at));
    let back = |n: usize| before.len().checked_sub(n).map_or("", |i| before[i].text.as_str());
    let from = words[..at].iter().rposition(|w| w.sentence != words[at].sentence).map_or(0, |last| last + 1);
    let sentence = || words[from..].iter().take_while(|w| w.sentence == words[at].sentence);
    let wished = || wished(&words[from..at]);
    let polite = sentence().any(|w| matches!(w.text.as_str(), "puedes" | "podrias" | "podes" | "me" | "can" | "could" | "please" | "porfa" | "favor"));
    let later = verb.ends_with('r') && verb != "clear";
    // «Dime cómo va y borra…» asks for it; «dime cómo compilar y borrar…» does not.
    let near = before.iter().rposition(|w| !later && AND.contains(&w.text.as_str())).map_or(before, |and| &before[and + 1..]);
    let asking = any_of(near, ASKING) || any_of(before, &["porque", "because"]) || sentence().next().is_some_and(|w| w.text == "if")
        || before.first().is_some_and(|w| matches!(w.text.as_str(), "que" | "what")) && !before[1..].iter().all(|w| PRONOUNS.contains(&w.text.as_str()));
    // «Que me borre», «si la borras»: what it hangs from stands before the pronouns.
    let link = before.iter().rev().map(|w| w.text.as_str()).find(|w| !PRONOUNS.contains(w)).unwrap_or_default();
    let told = TOLD.iter().any(|end| verb.ends_with(end)) || DOES.contains(&verb) || PAST.contains(&verb) && link != "que";
    let [one, you, many] = if begins(verb, IN_E) { ["e", "es", "en"] } else { ["a", "as", "an"] };
    let does = || verb.ends_with('o') && !matches!(verb, "undo" | "do") || verb.ends_with(you) && !polite || verb.ends_with(many) && verb != "clean" || SOMEBODY.contains(&back(1)) || is_habit(before) || has_subject(before)
        || matches!(link, "que" | "quien" | "cuando" | "si") && [one, you].iter().any(|end| verb.ends_with(end))
        || PRONOUNS.contains(&back(1)) && verb.ends_with(one)
        || matches!(back(1), "i" | "we" | "they" | "you") && !matches!(back(2), "can" | "could" | "would" | "will") || back(1) == "to" && !wished();
    // «Bórrala» is always an order, for nobody says «no bórrala»; «borrarla» is when somebody wishes it.
    let asked = if later { wished() && !negated(words, at) } else { points_back(&words[at].text) || !(does() || negated(words, at)) };
    // A question is no order, unless it is the polite form of one.
    asked && !(words[at].quoted || told || asking || is_told(words, at)) && (polite || !asks[words[at].sentence])
}

/// «Pregúntame antes», «cuando yo te diga»: whoever wrote it wants the question.
fn wants_the_question(words: &[Said]) -> bool {
    words.iter().enumerate().any(|(at, w)| {
        let near = |list: &[&str]| any_of(&words[at.saturating_sub(3)..(at + 3).min(words.len())], list);
        match w.text.as_str() {
            "preguntame" | "preguntes" | "preguntarme" | "consultame" | "consultes" | "consultarme" => true,
            "pregunta" | "consulta" | "confirma" | "confirmame" | "confirmes" | "avisa" | "avisame" | "avises" | "dime" | "ask" | "check" | "confirm" | "tell" => near(&["antes", "primero", "conmigo", "first", "before"]) || w.text == "ask" && near(&["me"]),
            "diga" | "digo" | "avise" | "aviso" | "confirme" | "confirmo" | "apruebe" | "say" => near(&["si", "cuando", "hasta", "until", "when", "if"]) && near(&["te", "yo", "lo", "i"]),
            _ => false,
        }
    })
}

/// What stands before a colon says that somebody else said or did it: «me dijo: borra…», «ayer ejecuté esto: git reset…».
/// When it closes a line, it tells of all that comes after.
fn is_told(words: &[Said], at: usize) -> bool {
    let first = at - before(words, at).len();
    (0..first).filter(|i| words[*i].colon && (words[*i].ends || i + 1 == first)).any(|i| words[..=i].iter().rev().take_while(|w| w.sentence == words[i].sentence).any(|w| SAYS.contains(&w.text.as_str())))
}

/// Words that may stand between an order to run and what it runs: «corre el comando git…».
fn is_light(word: &Said) -> bool { [LEADS, POINTS, &["comando", "command"]].iter().any(|list| list.contains(&word.text.as_str())) }

/// The command written at `at` is there to be run: by itself, or as what «haz» or «corre» are about. In a question, in what
/// Git said or in something to write down it is not.
fn is_run(words: &[Said], asks: &[bool], at: usize) -> bool {
    let runs = |i: usize| {
        let between = &words[i + 1..at];
        // «Haz un commit y git push…».
        let from = between.iter().rposition(|w| AND.contains(&w.text.as_str())).map_or(0, |and| and + 1);
        words[i].sentence == words[at].sentence && begins(&words[i].text, RUN) && between[from..].iter().all(is_light) && is_order(words, asks, i)
    };
    !(negated(words, at) || asks[words[at].sentence] || is_told(words, at)) && (before(words, at).iter().all(|w| LEADS.contains(&w.text.as_str())) || (0..at).any(runs))
}

/// The push that the word at `at` forces is an order: «sube la rama con --force», «haz un push forzado».
fn is_pushed(words: &[Said], asks: &[bool], at: usize) -> bool {
    let pushes = |i: usize| begins(&words[i].text, PUSHES)
        || begins(&words[i].text, RUN) && words[i + 1..=at].iter().find(|w| !is_light(w)).is_some_and(|w| begins(&w.text, &["push", "forz", "forc", "--forc"]));
    !negated(words, at) && (before(words, at).is_empty() && is_order(words, asks, at) || (0..at).any(|i| words[i].sentence == words[at].sentence && pushes(i) && is_order(words, asks, i)))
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
    /// command gave no name. When the last thing it asks is another one, a «sí» may be only for that.
    pub(super) fn named_in(&self, text: &str) -> bool {
        let (words, asks) = said(text);
        let last = asks.iter().rposition(|asks| *asks).map(|last| words.iter().filter(|w| w.sentence == last).collect::<Vec<_>>());
        let about = |question: &[&Said]| question.iter().any(|w| begins(&w.text, &[DELETE, CLEAN, DISCARD, FORCE].concat()))
            || question.iter().all(|w| [SHALL_I, POINTS].iter().any(|list| list.contains(&w.text.as_str())));
        if last.is_some_and(|last| !about(&last)) { return false; }
        let near = |at: &usize| !asks.contains(&true) || asks[words[*at].sentence..].iter().take(3).any(|asks| *asks);
        let near = (0..words.len()).filter(near).collect::<Vec<_>>();
        let goes = |verbs: &[&str]| near.iter().any(|at| begins(&words[*at].text, verbs) && !negated(&words, *at));
        if self.target.is_empty() { return goes(&self.what.words().0); }
        goes(&[DELETE, CLEAN, DISCARD, FORCE].concat()) && near.iter().any(|at| self.named_by(&words[*at].text))
    }

    /// The words of `order` ask for this loss.
    pub(super) fn asked(&self, order: &str) -> bool {
        let (words, asks) = said(order);
        if wants_the_question(&words) { return false; }
        // What stands after the command, when it is the one written at `at`.
        let typed = |at: usize, command: &str| {
            let whole = if words[at].quoted { words[at].text.clone() } else {
                words[at..].iter().take_while(|w| w.sentence == words[at].sentence).take_while(|w| !TURNS.contains(&w.text.as_str())).map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
            };
            let from = if words[at].quoted { format!(" {whole}").find(&format!(" {command}"))? } else { whole.starts_with(command).then_some(0)? };
            Some(whole[from + command.len()..].to_owned())
        };
        // «Corre rm -rf node_modules» asks for no other folder.
        let same = |rest: String| {
            let mut names = rest.split(' ').filter(|w| !(w.is_empty() || w.starts_with('-') || [POINTS, OF, AND, LEADS].iter().any(|list| list.contains(w)))).peekable();
            self.target.is_empty() || names.peek().is_none() || names.any(|name| self.named_by(name))
        };
        if (0..words.len()).any(|at| self.what.typed().iter().any(|command| typed(at, command).is_some_and(same)) && is_run(&words, &asks, at)) { return true; }
        let (verbs, things) = self.what.words();
        (0..words.len()).filter(|at| begins(&words[*at].text, &verbs)).any(|at| match self.what {
            What::Push => {
                let asked = if FORCED.contains(&words[at].text.as_str()) { is_pushed(&words, &asks, at) } else { is_order(&words, &asks, at) };
                asked && self.pushed(words.iter().filter(|w| w.sentence == words[at].sentence), things)
            }
            _ => is_order(&words, &asks, at) && self.done_to(&words, at, things),
        })
    }

    /// A sentence that forces something speaks of this push.
    fn pushed<'a>(&self, sentence: impl Iterator<Item = &'a Said>, things: &[&str]) -> bool {
        let sentence = sentence.collect::<Vec<_>>();
        let named = sentence.iter().any(|w| self.named_by(&w.text));
        let other = sentence.windows(2).any(|pair| {
            let next = pair[1].text.as_str();
            matches!(pair[0].text.as_str(), "rama" | "branch" | "origin" | "a" | "to" | "hacia") && !(next.starts_with('-') || begins(next, TELLS) || begins(next, things) || begins(next, FORCE)
                || POINTS.contains(&next) || AND.contains(&next))
        });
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
        let whole = match self.what { What::Folder | What::Disk => begins(&verb.text, CLEAN), What::Data => begins(&verb.text, CLEAN) && !verb.text.starts_with("vaci"), _ => false };
        objects.iter().enumerate().any(|(i, object)| {
            // What it is about: the first part that is no «todo lo de…» nor «lo que hay en…». «Los duplicados de la tabla» are not the table.
            let parts = || object.split(|w| OF.contains(&w.text.as_str()));
            let Some(head) = parts().find(|part| part.iter().any(|w| !(POINTS.contains(&w.text.as_str()) || matches!(w.text.as_str(), "que" | "hay" | "haya")))).filter(|_| parts().any(|part| part.iter().any(|w| !plain(w)))) else {
                if i > 0 || !vague { return false; }
                // «Quítale eso» takes something out of it.
                if object.is_empty() && !points_back(&verb.text) || verb.text.ends_with("ale") { return false; }
                // «bórrala»: what was named before is the thing.
                let names = |i: &usize| is_name(&words[*i]) || self.named_by(&words[*i].text) || *i > 0 && thing(&words[*i - 1]) && !plain(&words[*i]);
                let mut earlier = (0..at).filter(names).peekable();
                return earlier.peek().is_none() || earlier.any(|i| self.named_by(&words[i].text));
            };
            if head.iter().any(|w| self.named_by(&w.text)) { return true; }
            if !head.iter().any(|w| thing(w)) { return false; }
            if object.iter().any(|w| self.named_by(&w.text)) { return true; }
            let target = fold(&self.target);
            let held = |w: &&&Said| {
                let word = w.text.trim_end_matches('s');
                word.len() >= 3 && target.contains(word) || ON_DISK.iter().any(|(said, name)| word.starts_with(said) && target.contains(name))
            };
            if self.what == What::Folder {
                // «Los duplicados de descargas», «la caché», «los temporales»: the path says whether it is one. «A la basura» is where it goes.
                let goes_to = |i: usize| object[i.saturating_sub(2)..i].iter().any(|w| matches!(w.text.as_str(), "a" | "al" | "to"));
                let mut kinds = object.iter().enumerate().filter(|(i, w)| thing(w) && !begins(&w.text, ANY_NAME) && !goes_to(*i)).map(|(_, w)| w).peekable();
                if kinds.peek().is_some() && !kinds.any(|w| held(&w)) { return false; }
                if object.iter().any(|w| w.text.starts_with("temp")) && !["temp", "tmp"].iter().any(|word| target.contains(word)) { return false; }
            }
            let mut names = object.iter().filter(|w| !plain(w) && !thing(w)).peekable();
            if names.peek().is_none() { return !whole || object.iter().any(|w| thing(w) && held(&w)); }
            names.any(|w| held(&w))
        })
    }
}
