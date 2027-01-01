//! Reads a command the way its shell will: which programs it runs, with which arguments. Only what stands as a program
//! counts; a word inside quotes, a message or a pattern is text. It reads what a model writes in good faith and is no
//! sandbox: what runs is contained by `verify::exec`.
use super::loss::{reaching, temporary};
use crate::aether::git_tools::read_only_args;
use crate::assistant::{lookups::secretish, policy};
use std::path::{Component, Path, PathBuf};

#[cfg(test)]
mod tests;

/// The shell a text is written for. What `cmd /c` runs is read as PowerShell's: close enough for the names of programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shell { Power, Posix }

impl Shell {
    pub(super) const HERE: Self = if cfg!(windows) { Self::Power } else { Self::Posix };

    /// The one of a `terminal` that a provider has of its own, when it is known: Claude's Bash is one of Unix also on Windows.
    pub(super) fn of(terminal: &str) -> Option<Self> { (terminal == "Bash").then_some(Self::Posix) }

    fn names_things(self, word: &str) -> bool { if self == Self::Power { NAMING } else { NAMING_POSIX }.contains(&word) }
}

/// A word as its program gets it. `quoted`: part of it stood in quotes, so it is text before anything else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Word { pub(super) text: String, pub(super) quoted: bool }

impl Word {
    fn bare(text: &str) -> Self { Self { text: text.to_owned(), quoted: false } }
    /// An option is never written in quotes by a model; a text that begins with a dash may be.
    pub(super) fn option(&self) -> bool { self.text.starts_with('-') && self.text.len() > 1 }
    pub(super) fn is(&self, text: &str) -> bool { self.text.eq_ignore_ascii_case(text) }
}

/// One command of the text.
#[derive(Clone, Debug, Default)]
pub(super) struct Step {
    /// Its program in lower case, without folder or `.exe`; empty for a value, `=` for a variable that is set.
    pub(super) name: String,
    /// A directly executed script can share its basename with another file.
    pub(super) invoked: Option<String>,
    pub(super) args: Vec<Word>,
    /// The files it reads with `<` and writes with `>`.
    pub(super) reads: Vec<String>,
    pub(super) writes: Vec<String>,
    /// The steps whose output reaches it: before it in the pipe, or nested in its arguments.
    pub(super) from: Vec<usize>,
    /// It runs on another machine or in a container, not here.
    pub(super) away: bool,
    /// The folder it works in, from the one where the line starts: where a `cd` before it or its own `git -C` goes.
    pub(super) at: PathBuf,
}

impl Step {
    pub(super) fn has(&self, options: &[&str]) -> bool { self.args.iter().any(|arg| options.iter().any(|o| arg.is(o))) }

    /// What follows one of `options`, also as `--option=value`.
    pub(super) fn value(&self, options: &[&str]) -> Option<&str> {
        self.args.iter().enumerate().find_map(|(at, arg)| options.iter().find_map(|option| {
            if arg.is(option) { return self.args.get(at + 1).map(|next| next.text.as_str()); }
            arg.text.split_once('=').filter(|(name, _)| name.eq_ignore_ascii_case(option)).map(|(_, value)| value)
        }))
    }

    /// The code an interpreter is given in its own line (`node -e "…"`).
    pub(super) fn code(&self) -> Option<&str> {
        let options: &[&str] = match self.name.as_str() {
            "node" | "nodejs" | "bun" | "tsx" => &["-e", "--eval", "-p", "--print", "-pe"],
            "python" | "python3" | "py" | "pythonw" | "pypy" | "pypy3" => &["-c"],
            "perl" | "ruby" => return self.args.iter().position(|w| w.option() && !w.text.starts_with("--") && w.text.ends_with('e')).and_then(|at| self.args.get(at + 1)).map(|w| w.text.as_str()),
            "lua" | "rscript" | "osascript" => &["-e"],
            "php" => &["-r"],
            "deno" => &["eval"],
            _ => return None,
        };
        self.value(options)
    }

    /// The subcommand of Git and what follows it, whatever options of Git's own come first.
    pub(super) fn git(&self) -> Option<(&str, &[Word])> {
        if self.name != "git" { return None; }
        let mut at = 0;
        while let Some(arg) = self.args.get(at) {
            if !arg.option() { return Some((&arg.text, &self.args[at + 1..])); }
            at += if GIT_TAKES.contains(&arg.text.as_str()) { 2 } else { 1 };
        }
        None
    }

    /// Where a command of Git says that it works: `git -C <folder>`.
    fn sent_to(&self) -> Vec<&str> {
        let (mut found, mut at) = (Vec::new(), 0);
        while let Some(arg) = self.args.get(at).filter(|w| self.name == "git" && w.option()) {
            if arg.text == "-C" { found.extend(self.args.get(at + 1).map(|w| w.text.as_str())); }
            at += if GIT_TAKES.contains(&arg.text.as_str()) { 2 } else { 1 };
        }
        found
    }

    /// Its words of Git after the options that change nothing of what it says: the pager and, with `anywhere`, the folder
    /// it looks at.
    fn git_words(&self, anywhere: bool) -> Option<Vec<String>> {
        let mut at = 0;
        loop {
            at += match self.args.get(at)?.text.as_str() { "--no-pager" | "-P" => 1, "-C" if anywhere => 2, _ => break };
        }
        Some(self.args[at..].iter().map(|w| w.text.clone()).collect())
    }

    /// It looks at another machine, with the session of the user.
    fn looks_elsewhere(&self) -> bool {
        self.args.iter().any(|w| w.text.starts_with(r"\\") || w.text.starts_with("//")) || self.has(&["-computername", "-cn", "-cimsession"])
            || matches!(self.name.as_str(), "tasklist" | "systeminfo") && self.has(&["/s"])
    }

    /// `node --version`: all it does is say which one it is.
    fn says_its_version(&self) -> bool {
        TOOLS.contains(&self.name.as_str()) && matches!(self.args.as_slice(), [word] if matches!(word.text.as_str(), "--version" | "-V") || word.text == "-v" && TOOLS[..5].contains(&self.name.as_str()))
    }

    fn writes_a_file(&self) -> bool {
        self.writes.iter().any(|to| !["$null", "nul", "/dev/null"].iter().any(|nothing| to.eq_ignore_ascii_case(nothing)))
    }

    /// `$file.IsReadOnly = $false`: it sets something of a thing, not a variable.
    fn sets_a_property(&self) -> bool { self.name == "=" && self.args.first().is_some_and(|w| w.text.contains('.')) }

    /// Where a program that copies leaves the copy.
    pub(super) fn copied_to(&self) -> Option<&str> {
        let slashed = matches!(self.name.as_str(), "robocopy" | "xcopy");
        let pattern = |at: usize| at.checked_sub(1).is_some_and(|before| ["-filter", "-include", "-exclude"].iter().any(|o| self.args[before].is(o)));
        let mut words = self.args.iter().enumerate().filter(|(at, w)| !w.option() && !(slashed && w.text.starts_with('/')) && !pattern(*at)).map(|(_, w)| w.text.as_str());
        self.value(&["-destination"]).or_else(|| if slashed { words.nth(1) } else { words.next_back() })
    }
}

/// The options of Git's own that take a value.
const GIT_TAKES: &[&str] = &["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path"];
/// Programs that end a process, and the tools and verbs of Aether that close a terminal.
const ENDERS: &[&str] = &[
    "kill", "killall", "pkill", "taskkill", "tskill", "stop-process", "spps", "kill-port", "fkill", "fkill-cli", "pskill", "pskill64", "xkill", "terminateprocess",
    "stop_agent", "delete_agent", "restart_agent", "forget_terminal", "term_kill", "term_forget", "term_restart",
];
const CLOSES: &[&str] = &["stop", "delete", "forget", "close", "restart"];

/// Programs that only start another one, and the options of theirs that take a value.
const LAUNCHERS: &[(&str, &[&str])] = &[
    ("sudo", &["-u", "-g", "-p", "-h", "-C"]), ("doas", &["-u", "-C"]), ("env", &["-u", "-C"]), ("nohup", &[]), ("time", &["-f", "-o"]),
    ("exec", &["-a"]), ("command", &[]), ("builtin", &[]), ("setsid", &[]), ("nice", &["-n"]), ("stdbuf", &["-i", "-o", "-e"]), ("winpty", &[]),
    ("xargs", &["-I", "-n", "-P", "-L", "-d", "-s", "-E", "-a"]), ("call", &[]), (".", &[]), ("timeout", &["-k", "-s"]), ("shx", &[]),
];
/// Programs that fetch a package and run it, and the word before its name when there is one.
const PACKAGES: &[(&str, &[&str])] = &[
    ("npx", &[""]), ("pnpx", &[""]), ("bunx", &[""]), ("uvx", &[""]), ("npm", &["exec", "x"]), ("pnpm", &["dlx", "exec"]), ("yarn", &["dlx", "exec"]),
    ("bun", &["x"]), ("pipx", &["run"]),
];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];

/// What begins a sentence of the shell and is no program: after the first ones comes a command, the others name things.
const BEFORE: &[&str] = &["if", "elseif", "elif", "else", "then", "while", "until", "do", "try", "finally", "return", "throw", "!", "begin", "process", "end", "fi", "done", "esac", "trap"];
const NAMING: &[&str] = &["for", "foreach", "function", "filter", "param", "class", "enum", "using", "catch", "switch", "exit", "break", "continue"];
const NAMING_POSIX: &[&str] = &["for", "select", "case", "function", "exit", "break", "continue", "export", "local", "set", "unset", "alias"];
/// Programs that run their block once for each thing that reaches them.
const BLOCKS: &[&str] = &["foreach-object", "%", "foreach", "where-object", "where", "?"];

/// Methods of a value that only give another value.
const PLAIN_METHODS: &[&str] = &[
    "tostring", "trim", "trimstart", "trimend", "split", "replace", "substring", "contains", "startswith", "endswith", "tolower", "toupper", "padleft",
    "padright", "indexof", "adddays", "addhours", "addminutes", "gettype", "equals", "join", "format", "isnullorempty", "round", "floor", "ceiling", "max", "min", "abs",
];

/// Methods of the programs of .NET that fetch from an address or send to it.
const OF_THE_WEB: &[&str] = &["downloadstring", "downloaddata", "downloadfile", "uploadstring", "uploaddata", "uploadfile", "uploadvalues", "getstringasync", "getbytearrayasync", "postasync", "putasync"];

/// Members that do something to each thing of a pipe (`… | % Stop`). Any other that is given nothing is a property.
const DOES: &[&str] = &[
    "stop", "start", "restart", "pause", "continue", "close", "dispose", "create", "createtext", "openwrite", "encrypt", "decrypt", "enable", "disable", "remove", "save", "clear", "reset",
    "install", "uninstall", "reboot", "shutdown",
];
/// Options with which a program that looks writes a file, changes the PC or runs another program.
const ACTS_WITH: &[(&str, &[&str])] = &[
    ("ipconfig", &["/release", "/release6", "/renew", "/renew6", "/flushdns", "/registerdns", "/setclassid"]), ("sort", &["-o", "--output", "/o", "/output"]), ("tree", &["-o"]), ("rg", &["--pre"]),
    ("find", &["-fprint", "-fprint0", "-fprintf", "-fls"]), ("date", &["-s", "--set"]), ("ss", &["-K", "--kill"]),
    ("nvidia-smi", &["-r", "--gpu-reset", "-pm", "-pl", "--power-limit", "-c", "--compute-mode", "-e", "-p", "-ac", "-lgc", "-mig"]),
];

/// What looks at the PC or at names, and what picks or orders what another wrote.
const LOOKS: &[&str] = &[
    "get-process", "gps", "ps", "tasklist", "get-service", "gsv", "get-ciminstance", "gcim", "get-wmiobject", "gwmi", "get-counter", "get-computerinfo",
    "systeminfo", "hostname", "whoami", "ver", "get-date", "date", "uptime", "get-host", "get-command", "gcm", "which", "where.exe", "get-nettcpconnection",
    "get-netadapter", "get-netipaddress", "get-netipconfiguration", "netstat", "ipconfig", "ss", "lsof", "df", "du", "free", "get-volume", "get-psdrive",
    "get-disk", "get-physicaldisk", "get-itemproperty", "get-winevent", "get-scheduledtask", "uname", "id", "stat", "file", "realpath", "basename", "dirname", "get-location", "pwd", "gl", "get-childitem", "gci", "ls", "dir", "tree", "get-item", "gi", "test-path", "resolve-path",
    "split-path", "join-path", "get-filehash", "nvidia-smi", "start-sleep", "sleep", "cd", "chdir", "set-location", "sl", "push-location", "pushd", "pop-location", "popd", "find",
];
/// What people ask the version of; of the first ones also with `-v`, which for others means something else.
const TOOLS: &[&str] = &[
    "node", "npm", "pnpm", "yarn", "bun", "deno", "python", "python3", "py", "pip", "cargo", "rustc", "rustup", "java", "dotnet", "gcc", "clang", "cmake", "make", "docker", "php", "ruby", "perl",
    "ffmpeg", "gcloud", "claude", "codex",
];
/// Where the next commands work.
const GOES: &[&str] = &["cd", "chdir", "set-location", "sl", "push-location", "pushd"];
/// What shows something to the user in a window of theirs, and what is only shown.
const OPENS: &[&str] = &["open", "xdg-open", "explorer", "code", "cursor", "notepad"];
const SHOWN: &[&str] = &[".html", ".htm", ".pdf", ".md", ".txt", ".csv", ".log", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".docx", ".xlsx", ".pptx", ".mp4"];
const PICKS: &[&str] = &[
    "select-object", "select", "sort-object", "sort", "where-object", "where", "?", "foreach-object", "%", "foreach", "measure-object", "measure",
    "group-object", "group", "format-table", "ft", "format-list", "fl", "format-wide", "fw", "out-string", "out-host", "oh", "out-null", "write-output",
    "write-host", "write", "echo", "printf", "true", "false", "convertto-json", "convertfrom-json", "convertto-csv", "convertfrom-csv", "compare-object", "tail",
    "head", "cut", "uniq", "tr", "column", "jq", "test", "[", "[[", ":", "read",
];
/// What shows what a file says.
const SHOWS: &[&str] = &["get-content", "gc", "cat", "type", "more", "less", "select-string", "sls", "findstr", "grep", "rg", "wc", "tail", "head"];
/// What moves, writes or packs files, and what talks to another machine: none builds, tests or serves the project.
const HANDLES: &[&str] = &[
    "copy-item", "cp", "copy", "cpi", "move-item", "mv", "move", "mi", "rename-item", "ren", "rni", "new-item", "ni", "mkdir", "md", "touch", "remove-item",
    "rm", "del", "erase", "rd", "rmdir", "ri", "set-content", "sc", "add-content", "ac", "clear-content", "clc", "out-file", "tee-object", "tee", "robocopy",
    "xcopy", "expand-archive", "compress-archive", "tar", "zip", "unzip", "7z", "ssh", "scp", "sftp", "rsync", "curl", "wget", "invoke-webrequest", "iwr",
    "invoke-restmethod", "irm", "gcloud", "gsutil", "az", "aws", "gh",
];

const COPIES: &[&str] = &["copy-item", "cp", "copy", "cpi", "robocopy", "xcopy", "scp", "rsync"];

/// A whole text, as the steps it takes.
#[derive(Debug, Default)]
pub(super) struct Line {
    pub(super) steps: Vec<Step>,
    /// A method that may do anything is called (`$file.Delete()`): its name does not say what it does.
    calls: bool,
    /// Part of it is written in code nobody can read (`powershell -EncodedCommand`).
    pub(super) encoded: bool,
    /// The shell it was read for cannot read it: a quote never ends, or PowerShell has no such thing.
    foreign: bool,
    deep: usize,
    /// How many tables of PowerShell (`@{ … }`) what is being read stands in.
    tables: usize,
    /// What the line itself says that its variables hold; nothing when only running it would tell.
    held: Vec<(usize, String, Option<Vec<String>>)>,
    case_sensitive: bool,
    /// It has functions of its own, and what they are given may have the name of another variable.
    functions: bool,
}

/// Most texts inside one another that are read; deeper is nobody's command.
const DEEPEST: usize = 10;
/// Most values of a text with variables, and the longest one.
const VALUES: usize = 50;
const VALUE_CHARS: usize = 1_024;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum To { #[default] Args, Reads, Writes }

/// The command being read.
#[derive(Default)]
struct Open {
    words: Vec<Word>,
    word: Option<Word>,
    to: To,
    /// `&` of PowerShell: a text in quotes is the program to run.
    called: bool,
    nested: Vec<usize>,
    reads: Vec<String>,
    writes: Vec<String>,
    /// The lines given to it with `<<`.
    given: Option<String>,
}

impl Open {
    fn add(&mut self, text: &str) { self.word.get_or_insert_with(Word::default).text.push_str(text); }
    fn push(&mut self, c: char) { self.word.get_or_insert_with(Word::default).text.push(c); }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else { return };
        match std::mem::take(&mut self.to) {
            To::Args => self.words.push(word),
            To::Reads => self.reads.push(word.text),
            To::Writes => self.writes.push(word.text),
        }
    }

    fn blank(&self) -> bool { self.word.is_none() && self.words.is_empty() && self.nested.is_empty() && self.reads.is_empty() && self.writes.is_empty() }

    /// Its first word as it stands, unless it is text.
    fn first(&self) -> Option<String> { self.words.first().or(self.word.as_ref()).filter(|w| !w.quoted).map(|w| w.text.to_lowercase()) }

    /// The variable before a `=` of PowerShell (`$x =`, `$x +=`, `[int]$x =`), and whether what follows is all it will hold.
    fn variable(&self) -> Option<(String, bool)> {
        let (name, sign) = match (self.words.as_slice(), &self.word) {
            ([], Some(word)) => (word, None),
            ([name], sign) => (name, sign.as_ref()),
            _ => return None,
        };
        if name.quoted || sign.is_some_and(|s| !matches!(s.text.as_str(), "+" | "-" | "*" | "/" | "%" | "??")) { return None; }
        let text = name.text.trim_end_matches(['+', '-', '*', '/']);
        let at = if text.starts_with('$') { 0 } else { text.find("]$").filter(|_| text.starts_with('['))? + 1 };
        Some((text[at..].to_owned(), sign.is_none() && text.len() == name.text.len()))
    }
}

/// To PowerShell a text, a number, a variable, a type, a list or a table is a value, no program.
fn is_value(word: &Word) -> bool {
    let number = |text: &str| text.starts_with(|c: char| c.is_ascii_digit()) && !text.trim_end_matches(['k', 'm', 'g', 'b', 'K', 'M', 'G', 'B']).contains(char::is_alphabetic);
    // `$_.Length/1MB` divides.
    let text = word.text.rsplit_once('/').filter(|(_, by)| number(by.split(',').next().unwrap_or_default())).map_or(word.text.as_str(), |(of, _)| of);
    word.quoted || text.contains('=') || number(text)
        || text != "." && !text.contains(['/', '\\']) && text.starts_with(['$', '-', '[', '.', ',', '!', '+', '*', '@'])
}

/// Which argument of a program that fetches packages is the one it runs.
fn package(step: &Step) -> Option<usize> {
    let (_, verbs) = PACKAGES.iter().find(|(manager, _)| *manager == step.name)?;
    let mut at = usize::from(!verbs[0].is_empty());
    if at == 1 && !verbs.contains(&step.args.first()?.text.as_str()) { return None; }
    while let Some(word) = step.args.get(at).filter(|w| w.option()) { at += if matches!(word.text.as_str(), "-p" | "--package" | "--from") { 2 } else { 1 }; }
    (at < step.args.len()).then_some(at)
}

/// The member that `… | ForEach-Object Delete` calls or shows, and what it is given.
fn member(step: &Step) -> Option<(String, Vec<&str>)> {
    if !matches!(step.name.as_str(), "foreach-object" | "%" | "foreach") { return None; }
    let named = |word: &Word| { let name = word.text.to_lowercase(); name.len() > 3 && "-membername".starts_with(&name) };
    let mut words = step.args.iter().filter(|w| !named(w) && !w.is("-argumentlist") && !w.is("-args"));
    let name = words.next().filter(|w| !w.option())?.text.to_lowercase();
    Some((name, words.map(|w| w.text.as_str()).collect()))
}

/// A program by its name alone: `C:\tools\Kill.exe` is `kill`.
pub(super) fn program(text: &str) -> String {
    // What another command answers.
    if text.starts_with("$(") { return "$(".into(); }
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text).to_lowercase();
    [".exe", ".cmd", ".bat", ".com"].iter().find_map(|end| name.strip_suffix(end)).filter(|name| *name != "where").map_or_else(|| name.clone(), str::to_owned)
}

fn is_a_shell(name: &str) -> bool { SHELLS.contains(&name) || matches!(name, "powershell" | "pwsh" | "cmd") }

/// `<<EOF … EOF`, which PowerShell does not have: the text is for a shell of Unix, like the one some providers run.
fn has_a_document(command: &str) -> bool {
    command.match_indices("<<").any(|(at, _)| {
        let end = command[at + 2..].trim_start_matches(['-', ' ', '\'', '"', '\\']).split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or_default();
        !end.is_empty() && command[at..].lines().skip(1).any(|line| line.trim() == end)
    })
}

impl Line {
    /// `shell`: the one it is written for, when that is known.
    pub(super) fn read(command: &str, shell: Option<Shell>) -> Self {
        let line = Self::written_for(command, shell.unwrap_or(if has_a_document(command) { Shell::Posix } else { Shell::HERE }));
        if shell.is_some() || !line.foreign { return line; }
        // What PowerShell cannot read is for a shell of Unix, like the one some providers run.
        Some(Self::written_for(command, Shell::Posix)).filter(|other| !other.foreign).unwrap_or(line)
    }

    pub(super) fn written_for(command: &str, shell: Shell) -> Self {
        let mut line = Self { case_sensitive: shell == Shell::Posix, ..Self::default() };
        line.nested(command, shell, false, &[]);
        line.walk();
        line
    }

    /// `text` with what the line itself says that its variables hold, once for each thing. A variable that only running it
    /// would tell stays as it is.
    pub(super) fn said(&self, text: &str, before_step: usize) -> Vec<String> {
        let whole = || vec![text.to_owned()];
        let Some((before, rest)) = text.split_once('$').filter(|_| !self.functions && text.len() <= VALUE_CHARS && text.matches('$').count() <= 16) else { return whole() };
        let inside = rest.strip_prefix('{').unwrap_or(rest);
        let name = &inside[..inside.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(inside.len())];
        let after = &inside[name.len()..];
        // `${name}`. `$made.FullName` is the path of a folder that was made, and any other member something else.
        let after = if inside.len() < rest.len() { after.strip_prefix('}') } else if after.to_ascii_lowercase().starts_with(".fullname") { Some(&after[".fullname".len()..]) }
            else { Some(after).filter(|after| !after.starts_with(['.', '[', ':'])) };
        // Later assignments cannot tell us what an earlier command used.
        let given = self.held.iter().filter(|(at, held, _)| {
            *at < before_step && if self.case_sensitive { held == name } else { held.eq_ignore_ascii_case(name) }
        }).map(|(_, _, values)| values.clone()).collect::<Option<Vec<_>>>().unwrap_or_default().concat();
        let (values, after) = after.filter(|_| !given.is_empty()).map_or_else(|| (vec!["$".to_owned()], rest), |after| (given, after));
        let ends = self.said(after, before_step);
        if values.len() * ends.len() > VALUES || values.iter().chain(&ends).any(|one| one.len() > VALUE_CHARS) { return whole(); }
        values.iter().flat_map(|value| ends.iter().map(move |end| format!("{before}{value}{end}"))).collect()
    }

    /// `text` when its variables hold one thing each.
    fn one(&self, text: &str, before_step: usize) -> String {
        match self.said(text, before_step).as_mut_slice() { [one] => std::mem::take(one), _ => text.to_owned() }
    }

    /// The texts that the last of `steps` gives, when the line itself says them. The others must be part of it.
    pub(super) fn gives(&self, steps: &[usize]) -> Option<Vec<String>> {
        let (last, others) = steps.split_last()?;
        let step = &self.steps[*last];
        let parts = reaching(self, step);
        if !others.iter().all(|at| parts.contains(at)) { return None; }
        let sign = |w: &Word| !w.quoted && matches!(w.text.as_str(), "+" | "@");
        let sum = step.args.iter().any(|w| sign(w) && w.text == "+");
        match step.name.as_str() {
            "mktemp" => (step.has(&["-t"]) || step.args.iter().all(|w| w.option() && !w.text.contains('='))).then(|| vec!["/tmp/mktemp".into()]),
            "" if !sum => {
                let mut words = step.args.iter().filter(|w| !sign(w)).collect::<Vec<_>>();
                if let [word] = words.as_slice() { if word.text.starts_with("$(") && word.text.ends_with(')') { return self.gives(&step.from); } }
                // `@('a', 'b')`: the list is inside.
                let list = words.is_empty() && parts.iter().all(|at| self.steps[*at].name.is_empty());
                if list { words = parts.iter().flat_map(|at| &self.steps[*at].args).filter(|w| !sign(w)).collect(); }
                let plain = |w: &&Word| w.quoted || !(w.option() || w.text.starts_with(['[', '.', '!', '*', '?']));
                let told = list || parts.is_empty() || words.iter().any(|w| w.text.contains("$("));
                if words.is_empty() || !told || !words.iter().all(plain) { return None; }
                Some(words.iter().flat_map(|w| w.text.split(',')).map(str::trim).filter(|text| !text.is_empty()).flat_map(|text| self.said(text, *last)).collect())
            }
            // What is made of a temporary folder and something else is in that folder, unless it climbs out.
            "" | "join-path" | "new-item" | "ni" => {
                let text = |w: &Word| if w.text.to_lowercase().ends_with("::gettemppath") { "$env:TEMP".to_owned() } else { self.one(&w.text, *last) };
                let words = parts.iter().map(|at| &self.steps[*at]).filter(|s| matches!(s.name.as_str(), "" | "join-path")).chain([step]).flat_map(|s| &s.args);
                let mut texts = words.filter(|w| w.quoted || !(w.option() || sign(w))).map(text).collect::<Vec<_>>();
                let first = texts.iter().position(|text| temporary(text));
                if let Some(at) = first { let first = texts.remove(at); texts.insert(0, first); }
                (first.is_some() || step.name == "join-path" && parts.is_empty() && texts.len() == 2).then(|| vec![texts.join("/")])
            }
            _ => None,
        }
    }

    /// A variable gets what `from` gives; `whole`: that is all it will hold.
    fn set(&mut self, name: &str, from: Vec<usize>, whole: bool, away: bool) -> usize {
        let holds = Some(&from).filter(|_| whole).and_then(|from| self.gives(from));
        let name = name.trim_start_matches('$');
        self.steps.push(Step { name: "=".into(), args: vec![Word::bare(&format!("${}", name.to_lowercase()))], from, away, ..Step::default() });
        // `$script:x` is `$x`.
        self.held.push((self.steps.len() - 1, name.rsplit(':').next().unwrap_or_default().to_owned(), holds));
        self.steps.len() - 1
    }

    /// Gives each step the folder it works in.
    fn walk(&mut self) {
        let go = |at: &Path, to: &str| absolute(to).map_or_else(|| at.join(to), PathBuf::from);
        let (mut at, mut left) = (PathBuf::new(), Vec::new());
        let mut steps = std::mem::take(&mut self.steps);
        for (index, step) in steps.iter_mut().enumerate().filter(|(_, step)| !step.away) {
            step.at = step.sent_to().into_iter().fold(at.clone(), |at, to| go(&at, &self.one(to, index)));
            let name = step.name.as_str();
            if matches!(name, "push-location" | "pushd") { left.push(at.clone()); }
            if matches!(name, "pop-location" | "popd") { at = left.pop().unwrap_or_default(); }
            else if let Some(to) = step.args.iter().find(|w| GOES.contains(&name) && !(w.option() || w.text == "-" || w.is("/d"))) { at = go(&at, &self.one(&to.text, index)); }
        }
        self.steps = steps;
    }

    fn nested(&mut self, text: &str, shell: Shell, away: bool, fed: &[usize]) -> Vec<usize> {
        // PowerShell takes the quotes of a word processor for its own.
        let text: Vec<char> = text.chars().map(|c| match c {
            '“' | '”' | '„' if shell == Shell::Power => '"',
            '‘' | '’' | '‚' | '‛' if shell == Shell::Power => '\'',
            c => c,
        }).collect();
        self.text(&text, 0, None, shell, away, fed).1
    }

    /// Reads from `at` to `until`, or to the end. Returns where it stopped and the steps it found. `fed`: the steps whose
    /// output each of its sentences receives (`… | ForEach-Object { here }`).
    fn text(&mut self, text: &[char], mut at: usize, until: Option<char>, shell: Shell, away: bool, fed: &[usize]) -> (usize, Vec<usize>) {
        if self.deep >= DEEPEST { return (text.len(), Vec::new()); }
        self.deep += 1;
        let power = shell == Shell::Power;
        let (mut all, mut stage, mut open, mut piped) = (Vec::new(), fed.to_vec(), Open::default(), false);
        // The variable this sentence sets, whether it is all it will hold, and where in `all` its value begins.
        let mut set: Option<(String, bool, usize)> = None;
        let mut documents: Vec<String> = Vec::new();
        macro_rules! end_command { () => { self.close(std::mem::take(&mut open), &mut stage, &mut all, shell, away) } }
        macro_rules! end_pipe { () => {{
            end_command!();
            if let Some((name, whole, from)) = set.take() { all.push(self.set(&name, all[from..].to_vec(), whole, away)); }
        }} }
        macro_rules! end_sentence { () => {{ end_pipe!(); stage = fed.to_vec(); piped = false; }} }
        while let Some(&c) = text.get(at) {
            if Some(c) == until { break; }
            at += 1;
            let next = text.get(at).copied();
            match c {
                '\n' => {
                    for end in documents.drain(..) {
                        let (after, body) = document(text, at, &end);
                        at = after;
                        open.given.get_or_insert_with(String::new).push_str(&body);
                    }
                    // After a pipe the sentence goes on in the next line, and one that begins with a pipe goes on with the one before.
                    if power && goes_on(&text[at..]) { open.end_word(); } else if !(piped && open.blank()) { end_sentence!(); }
                }
                c if c.is_whitespace() => open.end_word(),
                '#' if open.word.is_none() => while text.get(at).is_some_and(|c| *c != '\n') { at += 1; },
                '<' if power && next == Some('#') => {
                    while at < text.len() && !text[at..].starts_with(&['#', '>']) { at += 1; }
                    at = (at + 2).min(text.len());
                }
                '`' if power => match next {
                    Some('\r' | '\n') => {
                        open.end_word();
                        at += if text[at..].starts_with(&['\r', '\n']) { 2 } else { 1 };
                    }
                    Some(c) => { open.push(c); at += 1; }
                    None => {}
                },
                '\\' if !power => match next {
                    Some('\n') => at += 1,
                    Some(c) => { open.push(c); at += 1; }
                    None => {}
                },
                '\'' => {
                    let word = open.word.get_or_insert_with(Word::default);
                    word.quoted = true;
                    let mut ends = false;
                    while let Some(&c) = text.get(at).filter(|_| !ends) {
                        at += 1;
                        if c != '\'' { word.text.push(c); } else if power && text.get(at) == Some(&'\'') { word.text.push(c); at += 1; } else { ends = true; }
                    }
                    self.foreign |= !ends;
                }
                '"' => at = self.quoted(text, at, true, shell, away, &mut open),
                // The text of several lines of PowerShell.
                '@' if power && matches!(next, Some('\'' | '"')) && text.get(at + 1).is_some_and(|c| matches!(c, '\r' | '\n')) => {
                    let close = ['\n', next.unwrap_or('"'), '@'];
                    let from = at + 1;
                    let end = (from..text.len()).find(|i| text[*i..].starts_with(&close)).unwrap_or(text.len());
                    if next == Some('"') { self.quoted(&text[..end], from, false, shell, away, &mut open); } else {
                        let word = open.word.get_or_insert_with(Word::default);
                        word.text.extend(&text[from..end]);
                        word.quoted = true;
                    }
                    at = (end + close.len()).min(text.len());
                }
                '`' => {
                    let (to, inside) = self.text(text, at, Some('`'), shell, away, &[]);
                    open.add("$()");
                    all.extend(&inside);
                    open.nested.extend(inside);
                    at = to + 1;
                }
                // A sum runs nothing.
                '$' if !power && text[at..].starts_with(&['(', '(']) => {
                    let end = (at..text.len()).find(|i| text[*i..].starts_with(&[')', ')'])).map_or(text.len(), |i| i + 2);
                    open.add(&text[at - 1..end].iter().collect::<String>());
                    at = end;
                }
                '$' if next == Some('(') => at = self.expansion(text, at, shell, away, &mut open, &mut all),
                '$' if next == Some('{') => {
                    let end = (at..text.len()).find(|i| text[*i] == '}').unwrap_or(text.len().saturating_sub(1));
                    open.add(&text[at - 1..=end].iter().collect::<String>());
                    at = end + 1;
                }
                '(' => {
                    let called = open.word.as_ref().filter(|w| power && !w.quoted).and_then(|w| w.text.rsplit_once(['.', ':'])).map(|(of, method)| {
                        (of.to_lowercase(), method.to_lowercase(), text[at..].iter().take_while(|c| !matches!(c, ')' | '\n')).collect::<String>())
                    });
                    let condition = open.first().is_some_and(|first| BEFORE.contains(&first.as_str()) || shell.names_things(&first) && !piped);
                    open.end_word();
                    let (to, inside) = self.text(text, at, Some(')'), shell, away, &[]);
                    all.extend(&inside);
                    if let Some((of, method, given)) = called {
                        let made = self.method(&of, &method, &given, away, [stage.as_slice(), &open.nested, &inside].concat());
                        all.extend(&made);
                        open.nested.extend(made);
                    }
                    if !condition { open.nested.extend(inside); }
                    at = to + 1;
                }
                '{' if power => {
                    let first = open.first().unwrap_or_default();
                    // The block of a pipe works on what reaches it; that of an `if` stands by itself.
                    let each = BLOCKS.contains(&first.as_str()) && (piped || first != "foreach");
                    let apart = !each && (BEFORE.contains(&first.as_str()) || shell.names_things(&first));
                    let table = usize::from(open.word.as_ref().is_some_and(|w| w.text.ends_with('@')));
                    open.end_word();
                    let fed = if each { stage.clone() } else { Vec::new() };
                    self.tables += table;
                    let (to, inside) = self.text(text, at, Some('}'), shell, away, &fed);
                    self.tables -= table;
                    all.extend(&inside);
                    if !apart { open.nested.extend(inside); }
                    at = to + 1;
                }
                '{' if open.word.is_none() && next.is_none_or(char::is_whitespace) => end_command!(),
                '}' if power || (open.word.is_none() && open.words.is_empty()) => end_command!(),
                ')' => end_command!(),
                ';' => end_sentence!(),
                '|' if next == Some('|') => { at += 1; end_sentence!(); }
                '|' => {
                    if next == Some('&') { at += 1; }
                    end_command!();
                    piped = true;
                }
                '&' if next == Some('&') => { at += 1; end_sentence!(); }
                '&' if next == Some('>') => {
                    at += if text.get(at + 1) == Some(&'>') { 2 } else { 1 };
                    open.end_word();
                    open.to = To::Writes;
                }
                '&' if power && open.blank() => open.called = true,
                '&' => end_sentence!(),
                '>' => {
                    // `2>` and `*>`: the sign before the arrow belongs to it.
                    if open.word.as_ref().is_some_and(|w| !w.quoted && matches!(w.text.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "*")) { open.word = None; }
                    open.end_word();
                    while matches!(text.get(at), Some('>' | '|')) { at += 1; }
                    if text.get(at) == Some(&'&') {
                        at += 1;
                        while text.get(at).is_some_and(|c| c.is_ascii_digit() || *c == '-') { at += 1; }
                    } else { open.to = To::Writes; }
                }
                '<' if !power && next == Some('(') => {
                    open.end_word();
                    let (to, inside) = self.text(text, at + 1, Some(')'), shell, away, &[]);
                    all.extend(&inside);
                    open.nested.extend(inside);
                    at = to + 1;
                }
                '<' if !power && text[at..].starts_with(&['<', '<']) => { open.end_word(); at += 2; }
                '<' if !power && next == Some('<') => {
                    open.end_word();
                    at += 1;
                    let line = text[at..].iter().take_while(|c| !matches!(c, '\n' | ';' | '|' | '&' | '>' | ')')).collect::<String>();
                    let end = line.trim_start_matches('-').split_whitespace().next().unwrap_or_default();
                    if let Some(shown) = line.find(end).filter(|_| !end.is_empty()) { at += line[..shown + end.len()].chars().count(); }
                    documents.push(end.trim_matches(['\'', '"', '\\']).to_owned());
                }
                '<' => { open.end_word(); open.to = To::Reads; }
                '=' if power && open.variable().is_some() => {
                    set = open.variable().map(|(name, whole)| (name, whole, all.len()));
                    open = Open::default();
                }
                c => open.push(c),
            }
        }
        end_pipe!();
        self.deep -= 1;
        (at, all)
    }

    /// `$( … )`: what it runs is read, and its text stays in the word.
    fn expansion(&mut self, text: &[char], at: usize, shell: Shell, away: bool, open: &mut Open, all: &mut Vec<usize>) -> usize {
        let (to, inside) = self.text(text, at + 1, Some(')'), shell, away, &[]);
        open.add(&text[at - 1..(to + 1).min(text.len())].iter().collect::<String>());
        all.extend(&inside);
        open.nested.extend(inside);
        to + 1
    }

    /// The text in double quotes from `at`, which may run commands of its own. `closes`: a quote ends it.
    fn quoted(&mut self, text: &[char], mut at: usize, closes: bool, shell: Shell, away: bool, open: &mut Open) -> usize {
        let power = shell == Shell::Power;
        open.word.get_or_insert_with(Word::default).quoted = true;
        while let Some(&c) = text.get(at) {
            at += 1;
            let next = text.get(at).copied();
            match c {
                '"' if closes && power && next == Some('"') => { open.push('"'); at += 1; }
                '"' if closes => return at,
                '`' if power => if let Some(c) = next { open.push(match c { 'n' | 'r' => '\n', 't' => '\t', c => c }); at += 1; },
                '\\' if !power && matches!(next, Some('"' | '\\' | '$' | '`')) => { open.push(next.unwrap_or('\\')); at += 1; }
                '$' if next == Some('(') => { let mut inside = Vec::new(); at = self.expansion(text, at, shell, away, open, &mut inside); }
                '`' => {
                    let (to, inside) = self.text(text, at, Some('`'), shell, away, &[]);
                    open.add("$()");
                    open.nested.extend(inside);
                    at = to + 1;
                }
                c => open.push(c),
            }
        }
        self.foreign |= closes;
        at
    }

    /// `.Kill()` ends a process, `.Delete($true)` a folder, `.DownloadString()` fetches and `[scriptblock]::Create()` makes
    /// code of a text; of any other only the plain ones are known. `of`: what it is called on, which `from` gives when it is
    /// no name. `given`: its arguments as they stand.
    fn method(&mut self, of: &str, method: &str, given: &str, away: bool, mut from: Vec<usize>) -> Vec<usize> {
        let (name, args) = match method {
            "kill" | "terminate" | "terminateprocess" | "closemainwindow" => ("stop-process", Vec::new()),
            "delete" => {
                let whole = of.contains("directory") || given.trim_start().to_lowercase().starts_with("$true") || given.trim() == "1";
                ("remove-item", whole.then_some("-recurse").into_iter().chain(Some(of).filter(|of| of.starts_with('$'))).map(Word::bare).collect())
            }
            "create" if of.contains("scriptblock") => ("invoke-expression", Vec::new()),
            method if OF_THE_WEB.contains(&method) => {
                let mut args = given.split(',').map(|text| Word::bare(text.trim().trim_matches(['\'', '"']))).collect::<Vec<_>>();
                // The file where it leaves what it fetched is not sent.
                if method == "downloadfile" && args.len() > 1 { args.insert(1, Word::bare("-OutFile")); from.clear(); }
                ("invoke-webrequest", args)
            }
            method if PLAIN_METHODS.contains(&method) => return Vec::new(),
            _ => { self.calls = true; return Vec::new(); }
        };
        self.calls = true;
        self.add(Step { name: name.into(), args, from, away, ..Step::default() })
    }

    /// The command read so far, as the steps it takes, added to its pipe and to its text.
    fn close(&mut self, mut open: Open, stage: &mut Vec<usize>, all: &mut Vec<usize>, shell: Shell, away: bool) {
        open.end_word();
        let mut from = stage.clone();
        from.extend(&open.nested);
        stage.extend(&open.nested);
        let mut words = open.words;
        // `@{ Name = what gives it }`: that runs too.
        if self.tables > 0 {
            let given = words.first().and_then(|w| w.text.split_once('=')).map(|(_, given)| given.to_owned());
            if words.get(1).is_some_and(|w| !w.quoted && w.text == "=") { words.drain(..2); }
            else if let Some(given) = given { if given.is_empty() { words.remove(0); } else { words[0].text = given; } }
        }
        // What the shell says for itself is no program: `if`, `then`, `NAME=value program`.
        let mut settings: Vec<(String, Vec<Word>)> = Vec::new();
        while let Some(first) = words.first() {
            let sets = |word: &Word| word.text.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            let setting = shell == Shell::Posix && sets(first);
            self.foreign |= shell == Shell::Power && self.tables == 0 && sets(first) && words.get(1).is_some_and(|w| sets(w) || !w.quoted && w.text.starts_with(|c: char| c.is_ascii_alphabetic() || "./~".contains(c)))
                || shell == Shell::Power && first.quoted && !open.called && words.len() > 1 && is_a_shell(&program(&first.text));
            if first.quoted && !setting { break; }
            let lower = first.text.to_lowercase();
            if setting {
                let mut word = words.remove(0);
                let value = word.text.split_off(word.text.find('=').unwrap_or_default() + 1);
                settings.push((word.text.trim_end_matches('=').to_owned(), vec![Word { text: value, quoted: word.quoted }]));
            }
            // `export NAME=value`.
            else if shell == Shell::Posix && matches!(lower.as_str(), "export" | "local") && words[1..].iter().any(sets) { words.remove(0); words.retain(sets); }
            // The one of Unix is given a text to run at the end.
            else if BEFORE.contains(&lower.as_str()) && !(shell == Shell::Posix && lower == "trap") { words.remove(0); }
            // `foreach` and `where` also name programs of a pipe.
            else if shell.names_things(&lower) && (stage.is_empty() || lower != "foreach") {
                // `for one in a b`.
                if shell == Shell::Posix && lower == "for" && words.get(2).is_some_and(|w| w.is("in")) { settings.push((words[1].text.clone(), words.split_off(3))); }
                self.functions |= shell == Shell::Power && matches!(lower.as_str(), "function" | "filter" | "param");
                words.clear();
            }
            else { break; }
        }
        for (name, values) in settings {
            // Before a program it is only for that one.
            let whole = words.is_empty();
            let from = if whole { self.add(Step { args: values, from: open.nested.clone(), away, ..Step::default() }) } else { open.nested.clone() };
            if from.is_empty() { continue; }
            all.extend(from.iter().filter(|_| whole));
            all.push(self.set(&name, from, whole, away));
        }
        // `foreach ($one in Get-ChildItem)`: what gives the values runs too.
        let each = (shell == Shell::Power && words.len() > 2 && words[0].text.starts_with('$') && !words[1].quoted && words[1].is("in")).then(|| words.drain(..2).next()).flatten();
        let redirects = !(open.reads.is_empty() && open.writes.is_empty());
        if words.is_empty() && !redirects { return; }
        let first = if words.is_empty() { Word::default() } else { words.remove(0) };
        let value = shell == Shell::Power && !open.called && (words.first().is_some_and(|w| !w.quoted && w.text == "=") || is_value(&first));
        let name = if value { String::new() } else { program(&first.text) };
        let invoked = (!value && first.text.contains(['/', '\\'])).then(|| first.text.clone());
        if value { words.insert(0, first); }
        // `while read -r name`: what it gets, nobody knows here.
        if name == "read" { self.held.extend(words.iter().filter(|w| !w.option()).map(|w| (self.steps.len(), w.text.clone(), None))); }
        let made = self.start(Step { name, invoked, args: words, reads: open.reads, writes: open.writes, from, away, ..Step::default() }, shell, open.given);
        if let Some(one) = each { all.push(self.set(&one.text, made.clone(), true, away)); }
        stage.extend(&made);
        all.extend(made);
    }

    /// Adds `step`, or what it starts when starting another program is all it does.
    fn start(&mut self, mut step: Step, shell: Shell, given: Option<String>) -> Vec<usize> {
        if self.deep >= DEEPEST { return Vec::new(); }
        let name = step.name.clone();
        if let Some(at) = package(&step) {
            // `rimraf@5`, `@scope/tool@latest`.
            let word = &mut step.args[at].text;
            if let Some(version) = word.char_indices().skip(1).find(|(_, c)| *c == '@').map(|(at, _)| at) { word.truncate(version); }
            return self.again(step, at, shell, given);
        }
        let arg = |at: usize| step.args.get(at);
        if let Some((_, valued)) = LAUNCHERS.iter().find(|(launcher, _)| *launcher == name) {
            let mut at = 0;
            while let Some(word) = arg(at).filter(|w| w.option() || name == "env" && w.text.contains('=')) { at += if valued.contains(&word.text.as_str()) { 2 } else { 1 }; }
            // `timeout 20 npm test`; the one of Windows (`timeout /t 5`) only waits.
            if name == "timeout" { at = if arg(at).is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit())) { at + 1 } else { step.args.len() }; }
            return self.again(step, at, shell, given);
        }
        // `Start-Process npm -WorkingDirectory C:\b`: the folder is named too.
        if matches!(name.as_str(), "start-process" | "saps" | "start" | "powershell" | "pwsh" | "wsl") {
            let folder = step.args.iter().position(|w| { let lower = w.text.to_lowercase(); matches!(lower.as_str(), "-wd" | "--cd") || lower.len() > 3 && "-workingdirectory".starts_with(&lower) });
            if let Some(to) = folder.and_then(|at| step.args.get(at + 1)).cloned() { self.steps.push(Step { args: vec![to], away: step.away, ..Step::default() }); }
        }
        let joined = |from: usize| step.args[from.min(step.args.len())..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        // The same, where each word goes on being one: `wsl bash -c 'two words'`. PowerShell runs a quoted one with `&`.
        let kept = |from: usize, shell: Shell| {
            let words = step.args.get(from..).unwrap_or_default();
            words.iter().enumerate().map(|(at, word)| match shell {
                _ if words.len() == 1 || !word.text.contains(char::is_whitespace) => word.text.clone(),
                Shell::Power => format!("{}'{}'", if at == 0 { "& " } else { "" }, word.text.replace('\'', "''")),
                Shell::Posix => format!("'{}'", word.text.replace('\'', r"'\''")),
            }).collect::<Vec<_>>().join(" ")
        };
        // A text that is code: read for the shell it goes to, and on which machine.
        let code: Option<(String, Shell, bool)> = match name.as_str() {
            "start-process" | "saps" | "start" => {
                let mut words = Vec::new();
                let mut skip = false;
                for word in &step.args {
                    let lower = word.text.to_lowercase();
                    if std::mem::take(&mut skip) || matches!(lower.as_str(), "-filepath" | "-argumentlist" | "-args" | "-wait" | "-passthru" | "-nonewwindow" | "/b" | "/wait" | "/min" | "") { continue; }
                    if matches!(lower.as_str(), "-workingdirectory" | "-windowstyle" | "-verb" | "-redirectstandardoutput" | "-redirectstandarderror" | "-redirectstandardinput" | "-credential") { skip = true; continue; }
                    words.extend(word.text.split(',').filter(|part| !part.is_empty()).map(Word::bare));
                }
                // A page or a document opens in the window of the user that shows it.
                if words.first().is_some_and(|w| w.text.contains("://") || SHOWN.iter().any(|end| w.text.to_lowercase().ends_with(end))) {
                    return self.add(Step { name: "open".into(), args: words, ..step });
                }
                if words.is_empty() { None } else { return self.again(Step { args: words, ..step }, 0, shell, given); }
            }
            "cmd" => step.args.iter().position(|w| w.is("/c") || w.is("/k")).map(|at| (kept(at + 1, Shell::Power), Shell::Power, step.away)),
            "powershell" | "pwsh" => {
                let mut at = 0;
                loop {
                    let Some(lower) = arg(at).map(|w| w.text.to_lowercase()) else { break None };
                    let short = |long: &str, least: usize| lower.len() >= least && long.starts_with(lower.as_str());
                    if short("-command", 2) { break Some((joined(at + 1), Shell::Power, step.away)); }
                    if short("-encodedcommand", 2) && !short("-executionpolicy", 3) || lower == "-ec" { self.encoded = true; break None; }
                    if short("-file", 2) { break None; }
                    if !lower.starts_with('-') { break if name == "pwsh" { None } else { Some((joined(at), Shell::Power, step.away)) }; }
                    at += if ["-executionpolicy", "-ep", "-version", "-windowstyle", "-inputformat", "-outputformat", "-workingdirectory", "-wd", "-configurationname"]
                        .iter().any(|long| lower.len() >= 2 && long.starts_with(lower.as_str())) { 2 } else { 1 };
                }
            }
            "invoke-expression" | "iex" => Some((joined(usize::from(step.has(&["-command"]))), shell, step.away)),
            "eval" => Some((joined(0), shell, step.away)),
            "trap" => arg(0).filter(|w| !matches!(w.text.as_str(), "" | "-")).map(|w| (w.text.clone(), shell, step.away)),
            shell_name if SHELLS.contains(&shell_name) => match step.args.iter().position(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains('c')) {
                Some(at) => arg(at + 1).map(|w| (w.text.clone(), Shell::Posix, step.away)),
                None => given.clone().map(|text| (text, Shell::Posix, step.away)),
            },
            "wsl" if !step.has(&["--unregister"]) => {
                let mut at = 0;
                while let Some(word) = arg(at).filter(|w| w.option()) { at += if matches!(word.text.as_str(), "-d" | "-u" | "--distribution" | "--user" | "--cd") { 2 } else { 1 }; }
                (at < step.args.len()).then(|| (kept(at, Shell::Posix), Shell::Posix, step.away))
            }
            "ssh" | "plink" => {
                let mut at = 0;
                while let Some(word) = arg(at).filter(|w| w.option()) { at += if word.text.len() == 2 && "bcDEeFIiJLlmOoPpQRSWw".contains(&word.text[1..]) { 2 } else { 1 }; }
                (at + 1 < step.args.len()).then(|| (joined(at + 1), Shell::Posix, true)).or_else(|| given.clone().map(|text| (text, Shell::Posix, true)))
            }
            "gcloud" => step.value(&["--command"]).map(|command| (command.to_owned(), Shell::Posix, true)),
            "docker" | "podman" if arg(0).is_some_and(|w| w.is("exec")) => {
                let mut at = 1;
                while let Some(word) = arg(at).filter(|w| w.option()) { at += if matches!(word.text.as_str(), "-e" | "--env" | "-u" | "--user" | "-w" | "--workdir") { 2 } else { 1 }; }
                let words = step.args.get(at + 1..).unwrap_or_default().to_vec();
                let inner = (!words.is_empty()).then(|| self.again(Step { args: words, away: true, ..Step::default() }, 0, Shell::Posix, None)).unwrap_or_default();
                let mut made = self.add(step);
                made.extend(inner);
                return made;
            }
            // `find . -name x -exec rm {} ;` and `-delete`: what goes is named by where it looks.
            "find" if step.args.iter().any(|w| matches!(w.text.as_str(), "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir")) => {
                let from = step.args.iter().take_while(|w| !w.option()).cloned().collect::<Vec<_>>();
                let mut inner = match step.args.iter().position(|w| w.text.starts_with("-exec") || w.text.starts_with("-ok")) {
                    Some(at) => step.args[at + 1..].iter().take_while(|w| w.text != ";" && w.text != "+").cloned().collect(),
                    None => vec![Word::bare("rm")],
                };
                if inner.first().is_some_and(|w| program(&w.text) == "rm") { inner.push(Word::bare("-r")); inner.extend(from); }
                inner.retain(|w| w.text != "{}");
                let mut made = self.again(Step { args: inner, away: step.away, ..Step::default() }, 0, shell, None);
                made.extend(self.add(Step { args: Vec::new(), ..step }));
                return made;
            }
            "foreach-object" | "%" | "foreach" => {
                let Some((member, given)) = member(&step) else { return self.add(step) };
                if matches!(member.as_str(), "kill" | "terminate" | "closemainwindow" | "delete") { self.method("", &member, &given.join(" "), step.away, step.from.clone()); }
                else if DOES.contains(&member.as_str()) || !given.is_empty() && !PLAIN_METHODS.contains(&member.as_str()) { self.calls = true; }
                None
            }
            _ => {
                let Some(code) = step.code().map(started_by).filter(|commands| !commands.is_empty()) else { return self.add(step) };
                let mut made = code.iter().flat_map(|command| self.nested(command, Shell::Posix, step.away, &[])).collect::<Vec<_>>();
                made.extend(self.add(step));
                return made;
            }
        };
        let Some((text, shell, away)) = code else { return self.add(step) };
        let mut made = self.nested(&text, shell, away, &step.from);
        // What carries the text to another machine also sends what reaches it. Code that only the shell will know is not
        // what was read here: then the program that runs it counts too.
        let unknown = matches!(name.as_str(), "iex" | "invoke-expression" | "eval") || text.contains("$(") || text.trim_start().starts_with('$') || matches!(text.trim(), "" | "-");
        if unknown || matches!(name.as_str(), "ssh" | "plink" | "gcloud") { made.extend(self.add(step)); }
        else if !(step.reads.is_empty() && step.writes.is_empty()) { made.extend(self.add(Step { name: String::new(), args: Vec::new(), ..step })); }
        made
    }

    fn add(&mut self, step: Step) -> Vec<usize> {
        self.steps.push(step);
        vec![self.steps.len() - 1]
    }

    /// `step` once its launcher is gone: the program is its argument `at`.
    fn again(&mut self, mut step: Step, at: usize, shell: Shell, given: Option<String>) -> Vec<usize> {
        if at >= step.args.len() { return self.add(step); }
        let mut words = step.args.split_off(at);
        let invoked = words.remove(0).text;
        step.name = program(&invoked);
        step.invoked = invoked.contains(['/', '\\']).then_some(invoked);
        step.args = words;
        self.deep += 1;
        let made = self.start(step, shell, given);
        self.deep -= 1;
        made
    }

    /// What runs on this PC.
    fn here(&self) -> impl Iterator<Item = &Step> { self.steps.iter().filter(|step| !step.away) }

    /// The machine or the container of what does not run here, as the line names it.
    pub(super) fn machines(&self) -> String {
        let words = self.here().filter(|step| matches!(step.name.as_str(), "ssh" | "plink" | "gcloud" | "docker" | "podman")).flat_map(|step| &step.args).map(|w| w.text.as_str());
        words.filter(|text| !text.contains(char::is_whitespace)).collect::<Vec<_>>().join(" ")
    }

    /// It ends a process or closes a terminal of Aether's, which have tools of their own.
    pub(super) fn ends_processes(&self) -> bool {
        self.here().any(|step| {
            let says = |word: &str| step.args.iter().any(|arg| arg.text.to_ascii_lowercase().contains(word));
            match step.name.as_str() {
                name if ENDERS.contains(&name) => true,
                "fuser" => step.args.iter().any(|arg| arg.text.starts_with('-') && arg.text.contains('k')),
                "wmic" => says("terminate") || says("process") && says("delete"),
                "invoke-cimmethod" | "icim" | "invoke-wmimethod" | "iwmi" => says("terminate"),
                "remove-ciminstance" | "rcim" | "remove-wmiobject" | "rwmi" => says("win32_process")
                    || step.from.iter().any(|at| self.steps[*at].args.iter().any(|arg| arg.text.to_ascii_lowercase().contains("win32_process"))),
                "aether" | "agent-radar" => step.args.iter().any(|arg| CLOSES.iter().chain(ENDERS).any(|word| arg.is(word))),
                _ => step.code().is_some_and(|code| {
                    let code = code.to_ascii_lowercase();
                    ["kill(", "killpg(", "taskkill", "terminate(", "terminateprocess"].iter().any(|word| code.contains(word))
                }),
            }
        })
    }

    /// The one Git command it is, as its exact arguments; `None` when the shell would change a word of it or do more.
    pub(super) fn git_alone(&self) -> Option<(String, Vec<String>)> {
        let [step] = self.steps.as_slice() else { return None };
        let whole = step.from.is_empty() && step.reads.is_empty() && step.writes.is_empty() && !step.away && !self.calls && !self.encoded;
        let literal = |word: &Word| !word.text.contains('$') && (cfg!(windows) || word.quoted || !word.text.contains(['*', '?', '[', '{', '~']));
        if step.name != "git" || !whole || !step.args.iter().all(literal) { return None; }
        let mut words = step.git_words(false)?;
        Some((words.remove(0), words))
    }

    /// Looking at this PC is all it does: nothing of it may change anything, and no file of credentials is shown.
    pub(super) fn only_looks(&self) -> bool {
        let is = |step: &Step, list: &[&str]| list.contains(&step.name.as_str());
        let shows = self.steps.iter().any(|step| is(step, SHOWS));
        !self.calls && !self.encoded && !self.steps.is_empty() && self.steps.iter().all(|step| {
            if step.away || step.writes_a_file() || !step.reads.is_empty() || step.sets_a_property() || step.looks_elsewhere() { return false; }
            if shows && step.args.iter().flat_map(|w| w.text.split(',')).any(credential_file) { return false; }
            match step.name.as_str() {
                "" | "=" => true,
                // A variable may hold an option that writes.
                "git" => step.git_words(true).is_some_and(|words| !words.iter().any(|w| w.contains('$')) && (words == ["--version"] || read_only_args(&words[0], &words[1..]).is_ok())),
                "gh" => github_reads(step),
                _ => (is(step, SHOWS) || is(step, LOOKS) || is(step, PICKS)) && !acts(step) || step.says_its_version(),
            }
        })
    }

    /// Git that touches neither the files nor the index of its folder, or what only looks: fine beside an agent at work.
    pub(super) fn spares_the_folder(&self) -> bool {
        if self.only_looks() { return true; }
        !self.calls && !self.encoded && !self.steps.is_empty() && self.steps.iter().all(|step| {
            if step.away { return true; }
            if step.writes_a_file() || step.sets_a_property() { return false; }
            if step.name.is_empty() || step.name == "=" || [PICKS, LOOKS, OPENS].iter().any(|list| list.contains(&step.name.as_str())) && !acts(step) || step.says_its_version() { return true; }
            // What carries a command to another machine.
            if matches!(step.name.as_str(), "ssh" | "plink") || step.name == "gcloud" && step.has(&["ssh"]) { return true; }
            if step.name == "gh" { return !github_touches_files(step); }
            let Some((sub, args)) = step.git() else { return false };
            let texts = args.iter().map(|w| w.text.clone()).collect::<Vec<_>>();
            matches!(sub, "fetch" | "push" | "branch" | "tag" | "remote" | "ls-remote") || read_only_args(sub, &texts).is_ok()
                || sub == "worktree" && matches!(texts.first().map(String::as_str), Some("add" | "list"))
        })
    }

    /// Nothing of it builds, tests or serves on this PC: programs known for something else, or work of another machine.
    pub(super) fn builds_nothing_here(&self) -> bool {
        !self.calls && !self.encoded && !self.steps.is_empty() && self.here().all(|step| {
            let name = step.name.as_str();
            name.is_empty() || name == "=" || name == "git" || [LOOKS, PICKS, SHOWS, HANDLES, OPENS].iter().any(|list| list.contains(&name)) || step.says_its_version()
        })
    }

    /// The folders and files it names on this PC and those it works in, where the rules of those folders hold, when it
    /// starts in `from`. Without one, what is relative says no place. `changed`: only those it may change, and those it goes
    /// to work in.
    pub(super) fn places(&self, changed: bool, from: &Path) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for step in self.here() {
            let name = step.name.as_str();
            let looks = changed && !GOES.contains(&name) && (LOOKS.contains(&name) || SHOWS.contains(&name));
            let mut words: Vec<&str> = if looks { Vec::new() }
                else if changed && COPIES.contains(&name) { step.copied_to().into_iter().collect() }
                else { step.args.iter().map(|w| w.text.as_str()).collect() };
            words.extend(step.writes.iter().map(String::as_str));
            if !changed { words.extend(step.reads.iter().map(String::as_str)); }
            let (at, own) = (from.join(&step.at), step.at.to_string_lossy());
            let works = if looks || own.is_empty() { None } else { absolute(&own).or_else(|| near(from, &own)) };
            // A word of Git's that is no path is a name of its own: a subcommand, a branch.
            let named = |text: &str| absolute(text).or_else(|| if name != "git" || text == ".." || text.contains(['/', '\\']) { near(&at, text) } else { None });
            for place in works.into_iter().chain(words.into_iter().flat_map(|text| text.split([',', ';', '=', '"', '\''])).map(str::trim).filter_map(named)) {
                if !found.contains(&place) { found.push(place); }
            }
        }
        found
    }
}

/// It looks as a rule, but not the way it is called here.
fn acts(step: &Step) -> bool {
    let with = |option: &str| step.args.iter().any(|w| w.is(option) || w.text.split_once('=').is_some_and(|(name, _)| name.eq_ignore_ascii_case(option)));
    ACTS_WITH.iter().any(|(name, options)| step.name == *name && options.iter().any(|option| with(option))) || step.name == "uniq" && step.args.iter().filter(|w| !w.option()).count() > 1
}

/// `text` as a path from `at`; none when it is an option or an address, or when `at` is no place.
fn near(at: &Path, text: &str) -> Option<String> {
    let other = text.is_empty() || text.len() > 1_024 || text.starts_with(['-', '$', '%', '@']) || text.starts_with("//") || text.starts_with(r"\\") || text.contains([':', '<', '>', '|', '\n']);
    let whole = at.join(text);
    (!other && whole.is_absolute()).then(|| plain(&whole).to_string_lossy().into_owned())
}

/// `path` without its `.` and `..`.
pub(super) fn plain(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut plain, part| {
        match part { Component::CurDir => {} Component::ParentDir => { plain.pop(); } part => plain.push(part) }
        plain
    })
}

/// An absolute path as it stands on this PC, with the user's own folder in the place of its names.
pub(super) fn absolute(text: &str) -> Option<String> {
    // A drive as WSL and Git Bash write it: `/mnt/c/Users`, `/c/Users`.
    let unix = text.strip_prefix("/mnt").unwrap_or(text);
    if cfg!(windows) && unix.len() > 3 && matches!(unix.as_bytes(), [b'/', drive, b'/', ..] if drive.is_ascii_alphabetic()) { return Some(format!("{}:{}", &unix[1..2], &unix[2..])); }
    for name in ["~", "$HOME", "${HOME}", "$env:USERPROFILE", "${env:USERPROFILE}", "%USERPROFILE%"] {
        let Some(rest) = text.get(..name.len()).filter(|start| start.eq_ignore_ascii_case(name)).map(|_| &text[name.len()..]) else { continue };
        if rest.is_empty() || rest.starts_with(['/', '\\']) { return std::env::home_dir().map(|home| format!("{}{rest}", home.to_string_lossy())); }
    }
    let b = text.as_bytes();
    let drive = b.len() > 2 && b[1] == b':' && b[0].is_ascii_alphabetic() && matches!(b[2], b'/' | b'\\');
    (drive || cfg!(unix) && text.starts_with('/') && text.len() > 1).then(|| text.to_owned())
}

/// The next line that says something begins with a pipe.
fn goes_on(mut text: &[char]) -> bool {
    loop {
        text = &text[text.iter().take_while(|c| c.is_whitespace()).count()..];
        if text.first() != Some(&'#') { return text.first() == Some(&'|') && text.get(1) != Some(&'|'); }
        text = &text[text.iter().take_while(|c| **c != '\n').count()..];
    }
}

/// The commands that the code of an interpreter starts, as texts in quotes: `'git status'`, `['git', 'status']`.
fn started_by(code: &str) -> Vec<String> {
    if !(policy::runs_text(code) || code.contains("subprocess") || code.contains("child_process")) { return Vec::new(); }
    let (mut found, mut rest, mut first) = (Vec::<String>::new(), code, true);
    while let Some(from) = rest.find(['\'', '"', '`']) {
        let inside = &rest[from + 1..];
        let Some(to) = inside.find(&rest[from..=from]) else { break };
        let (between, text) = (&rest[..from], &inside[..to]);
        match found.last_mut().filter(|_| !first && between.contains(',') && between.chars().all(|c| matches!(c, ',' | '[' | ' '))) {
            Some(command) => { command.push(' '); command.push_str(text); }
            None => found.push(text.to_owned()),
        }
        (rest, first) = (&inside[to + 1..], false);
    }
    found.retain(|command| command.trim().contains(' '));
    found
}

/// The lines of a `<<` text, up to the one that is `end` alone, and where they stop.
fn document(text: &[char], from: usize, end: &str) -> (usize, String) {
    let (mut at, mut body) = (from, String::new());
    while at < text.len() {
        let line = text[at..].iter().take_while(|c| **c != '\n').collect::<String>();
        at = (at + line.chars().count() + 1).min(text.len());
        if line.trim() == end { break; }
        body.push_str(&line);
        body.push('\n');
    }
    (at, body)
}

/// Names a file that holds credentials. The examples a project publishes, public keys and the tokens of a style sheet do not.
pub(super) fn credential_file(text: &str) -> bool {
    if text.contains("://") { return false; }
    let text = text.trim_matches(|c: char| matches!(c, '"' | '\'' | '@' | '<' | '(' | ')' | ',')).trim_end_matches(['/', '\\', '*']);
    let parts = || text.split(['/', '\\']).map(str::to_lowercase);
    let Some(name) = parts().next_back().filter(|name| !name.is_empty()) else { return false };
    if [".example", ".sample", ".template", ".dist", ".pub", ".css", ".scss", ".less"].iter().any(|end| name.ends_with(end)) || name == "known_hosts" || name.contains(char::is_whitespace) { return false; }
    let keys = |part: &str| matches!(part, ".ssh" | ".aws" | ".gnupg" | ".azure" | ".kube" | ".docker" | ".password-store");
    secretish(&name) && (name.contains('.') || name.starts_with("id_") || name.contains("kubeconfig")) || keys(&name) || name != "config" && parts().any(|part| keys(&part))
}

fn github_words(step: &Step) -> Vec<String> { step.args.iter().filter(|w| !w.option()).take(2).map(|w| w.text.to_lowercase()).collect() }

fn github_reads(step: &Step) -> bool {
    let words = github_words(step);
    matches!(words.iter().map(String::as_str).collect::<Vec<_>>()[..],
        ["run" | "pr" | "issue" | "release" | "workflow" | "repo", "list" | "view" | "status" | "checks" | "diff" | "watch"] | ["auth", "status"] | ["search" | "status", ..])
}

/// What of `gh` changes the files or the branch of the folder it runs in.
fn github_touches_files(step: &Step) -> bool {
    let words = github_words(step);
    matches!(words.iter().map(String::as_str).collect::<Vec<_>>()[..], ["pr" | "issue", "checkout" | "develop"] | ["repo", "sync" | "clone" | "fork" | "create"] | ["release" | "run", "download"])
        || step.has(&["-d", "--delete-branch"])
}
