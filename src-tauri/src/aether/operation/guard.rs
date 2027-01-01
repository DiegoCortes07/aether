//! What is refused whoever asks for it: a credential on its way out of this PC, and code that was fetched or decoded and
//! nobody has read. Both are read from the programs of the command, not from its words.
use super::line::{credential_file, program, Line, Step};
use super::loss::reaching;
use crate::assistant::policy::{self, fold};
use crate::assistant::run_text::secret_references;

#[cfg(test)]
mod tests;

/// Programs that send what they are given to another machine; those with more uses, when one of these words is there.
const SENDERS: &[(&str, &[&str])] = &[
    ("curl", &[]), ("wget", &[]), ("iwr", &[]), ("irm", &[]), ("invoke-webrequest", &[]), ("invoke-restmethod", &[]), ("start-bitstransfer", &[]), ("send-mailmessage", &[]),
    ("http", &[]), ("https", &[]), ("scp", &[]), ("sftp", &[]), ("ftp", &[]), ("rsync", &[]), ("nc", &[]), ("ncat", &[]), ("netcat", &[]),
    ("gh", &["gist", "release", "secret", "variable", "api", "issue", "pr"]), ("gcloud", &["scp", "cp", "rsync", "mv"]), ("gsutil", &["cp", "rsync", "mv"]),
    ("aws", &["cp", "sync", "mv", "put-object"]), ("az", &["upload", "upload-batch", "scp", "copy"]), ("rclone", &["copy", "copyto", "sync", "move", "moveto"]),
];
/// Those that copy from one place to another: what stands after the last place of another machine is where a copy of it
/// arrives, and a copy between two folders of this PC goes nowhere.
const CARRIERS: &[&str] = &["scp", "rsync", "gcloud", "gsutil", "aws", "rclone"];
/// Options whose value opens the connection or is written here: it does not travel as what is sent.
const LOGIN: &[&str] = &["-i", "-F", "-S", "-o", "-J", "-P", "-e", "--rsh", "--ssh-key-file"];
const WEB: &[&str] = &[
    "-E", "--cert", "--key", "--cacert", "--capath", "--netrc-file", "-o", "--output", "--output-dir", "-c", "--cookie-jar", "-D", "--dump-header", "-w", "-O", "-P",
    "--certificate", "--private-key", "--ca-certificate", "--output-document", "--directory-prefix", "-OutFile", "-Certificate", "-CertificateThumbprint",
];
/// Options whose value is what stays behind.
const LEAVES_OUT: &[&str] = &["--exclude", "--exclude-from", "-exclude"];
/// Programs that leave in another file what they are given, by its name or through a pipe.
const COPIERS: &[&str] = &["copy-item", "cp", "copy", "cpi", "move-item", "mv", "move", "mi", "rename-item", "ren", "rni", "robocopy", "xcopy", "compress-archive"];
const PACKERS: &[&str] = &["tar", "zip", "7z"];
const WRITERS: &[&str] = &["out-file", "set-content", "sc", "add-content", "ac", "tee-object", "tee"];
/// What says a name or a text, and not what a file of that name has inside.
const SAYS: &[&str] = &["", "echo", "write-output", "write-host", "write", "printf"];
/// Calls of inline code that reach another machine.
const CALLS: &[&str] = &["fetch(", "requests.", "urlopen(", "httpx.", "http.request(", "https.request(", "http.get(", "https.get(", "axios"];

fn stays(step: &Step) -> &'static [&'static str] {
    match step.name.as_str() { "ssh" | "scp" | "sftp" | "rsync" | "gcloud" => LOGIN, "curl" | "wget" | "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod" => WEB, _ => &[] }
}

/// What holds something since an earlier command of the text, and what it is: a variable (`$x`) or the name of a file.
type Held = Vec<(String, String)>;

/// The name of a file without its folder.
fn leaf(path: &str) -> String { path.trim_matches(['"', '\'', '@']).trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase() }

/// Keep folders for literal paths, but don't assume that a variable, an
/// absolute/relative alias, or an unresolved parent refers to a different file.
fn file_key(step: &Step, file: &str) -> String {
    let file = file.trim_matches(['"', '\'', '@']);
    let local = if file.contains("://") { leaf(file) } else { file.to_owned() };
    let path = if local.starts_with(['/', '\\']) || local.as_bytes().get(1) == Some(&b':') {
        local
    } else {
        step.at.join(local).to_string_lossy().into_owned()
    };
    let path = path.replace('\\', "/").to_lowercase();
    let prefix = if path.starts_with('/') { "/" } else { "" };
    let parts = path.split('/').filter(|s| !s.is_empty() && *s != ".").collect::<Vec<_>>();
    format!("{prefix}{}", parts.join("/"))
}

fn same_file(a: &str, b: &str, executable: bool) -> bool {
    if a == b { return true; }
    let same_name = if executable { program(a) == program(b) } else { leaf(a) == leaf(b) };
    let drive = |s: &str| matches!(s.as_bytes(), [b'a'..=b'z', b':', b'/', ..]);
    let uncertain = |s: &str| {
        let path = if drive(s) { &s[2..] } else { s };
        path.contains(['$', '%', '~', ':', '*', '?']) || path.split('/').any(|p| p == "..")
    };
    same_name && (uncertain(a) || uncertain(b) || drive(a) != drive(b) || a.starts_with('/') != b.starts_with('/')
        || a.rsplit_once('/').map(|(dir, _)| dir) == b.rsplit_once('/').map(|(dir, _)| dir))
}

/// What `text` names of `held`: a variable anywhere in it, as a whole word.
fn mentioned<'a>(text: &str, held: &'a Held) -> Option<&'a str> {
    let text = text.to_lowercase().replace("${", "$");
    held.iter().filter(|(name, _)| name.starts_with('$'))
        .find(|(name, _)| text.match_indices(name.as_str()).any(|(at, _)| !text[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')))
        .map(|(_, what)| what.as_str())
}

/// `host:file` is on the other machine.
fn there(text: &str) -> bool {
    // `$env:USERPROFILE\x` is not.
    let of_here = text.starts_with('$') && text.trim_start_matches(['$', '{', '(']).get(..4).is_some_and(|start| start.eq_ignore_ascii_case("env:"));
    !of_here && text.split_once(':').is_some_and(|(host, _)| host.len() > 1 && !host.contains(['/', '\\', '=', '@']) || host.contains('@') && !host.starts_with('@') && !host.contains('='))
}

/// The credential that `step` is given: a file, what an earlier command left of one, or a variable.
fn given(step: &Step, held: &Held) -> Option<String> {
    let stays = stays(step);
    let skips = |option: &str| stays.iter().any(|s| if s.len() == 2 { *s == option } else { s.eq_ignore_ascii_case(option) }) || LEAVES_OUT.iter().any(|o| o.eq_ignore_ascii_case(option));
    let far = |text: &str| there(text) || text.contains("://") || text.starts_with('$') && !text.contains(['/', '\\']);
    let until = if CARRIERS.contains(&step.name.as_str()) && !step.has(&["put-object"]) { step.args.iter().rposition(|w| !w.option() && far(&w.text)).unwrap_or(0) } else { step.args.len() };
    let mut args = step.args[..until].iter();
    while let Some(word) = args.next() {
        let text = word.text.as_str();
        if skips(text) { args.next(); continue; }
        // `--option=value` and `-Option:value`.
        let (option, value) = if word.option() { text.split_once(['=', ':']).unwrap_or(("", text)) } else { ("", text) };
        if skips(option) { continue; }
        if !there(value) {
            for piece in value.split(['=', '@', ';', ',']) {
                if credential_file(piece) { return Some(piece.to_owned()); }
                let key = file_key(step, piece);
                if let Some((_, what)) = held.iter().find(|(name, _)| same_file(name, &key, false)) { return Some(what.clone()); }
            }
        }
        if let Some(name) = secret_references(text) { return Some(name.to_owned()); }
        if let Some(what) = mentioned(text, held) { return Some(what.to_owned()); }
    }
    step.reads.iter().find(|file| credential_file(file)).cloned()
}

/// A program that prints a credential of the user's.
fn prints_one(step: &Step) -> bool {
    let says = |words: &[&str]| words.iter().all(|word| step.has(&[word]));
    match step.name.as_str() {
        "gh" => says(&["auth", "token"]) || step.has(&["--show-token"]),
        "gcloud" => step.args.iter().any(|w| w.text.starts_with("print-") && w.text.ends_with("-token")),
        "git" => step.git().is_some_and(|(sub, _)| sub.starts_with("credential")),
        "aws" => says(&["configure", "get"]) || step.has(&["get-session-token", "get-secret-value"]),
        "az" => step.has(&["get-access-token"]),
        "op" => step.has(&["read"]),
        "pass" | "vault" | "security" | "secret-tool" => true,
        _ => false,
    }
}

/// The address is one of this PC. `address`: what stands after `://`.
fn local(address: &str) -> bool {
    let host = address.split(['/', '?', '#', '\'', '"', '`', ' ']).next().unwrap_or(address);
    let host = host.rsplit('@').next().unwrap_or(host).to_ascii_lowercase();
    host.starts_with("[::1]") || matches!(host.split(':').next(), Some("localhost" | "127.0.0.1" | "0.0.0.0"))
}

/// Every address it names is this PC.
fn stays_here(step: &Step) -> bool {
    let hosts = step.args.iter().filter_map(|w| {
        let text = w.text.as_str();
        text.split_once("://").map(|(_, rest)| rest).or_else(|| (text.starts_with("localhost") || text.starts_with("127.")).then_some(text))
    }).collect::<Vec<_>>();
    !hosts.is_empty() && hosts.into_iter().all(local)
}

/// The inline code of an interpreter when it calls another machine.
fn calls_out(step: &Step) -> Option<&str> {
    step.code().filter(|code| CALLS.iter().any(|call| code.contains(call)) && code.split("://").skip(1).any(|address| !local(address)))
}

/// The credential that inline code takes by itself: a file it names, or a variable of the environment.
fn read_by(code: &str) -> Option<String> {
    let named = |rest: &str| rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).find(|word| !matches!(*word, "" | "get")).unwrap_or_default().to_owned();
    code.split(['\'', '"', '`']).find(|piece| credential_file(piece)).map(str::to_owned)
        .or_else(|| ["process.env", "environ", "getenv"].iter().flat_map(|env| code.split(env).skip(1)).map(named).find(|name| secret_references(&format!("${name}")).is_some()))
}

/// The credential that the command would send out of this PC, as it names it.
pub(super) fn credential_sent(line: &Line) -> Option<String> {
    let mut held = Held::new();
    let mut committed = None;
    for step in &line.steps {
        if step.away { continue; }
        let name = step.name.as_str();
        // What reaches it through a pipe, a nested command or the variable it comes from.
        let fed = reaching(line, step).into_iter().map(|at| &line.steps[at]).filter(|from| !from.away).collect::<Vec<_>>();
        let prints = |from: &Step| prints_one(from).then(|| from.name.clone());
        let reached = || fed.iter().find_map(|from| given(from, &held).or_else(|| prints(from)));
        if name == "=" {
            if let (Some(variable), Some(what)) = (step.args.first(), reached()) { held.push((variable.text.to_lowercase(), what)); }
            continue;
        }
        if let Some((sub, args)) = step.git() {
            // What goes into a commit here goes out with the push.
            if matches!(sub, "add" | "stage" | "commit") { committed = committed.or_else(|| args.iter().find(|w| credential_file(&w.text) && !says_it_in_code(&w.text)).map(|w| w.text.clone())); }
            if sub == "push" && committed.is_some() { return committed; }
        }
        let elsewhere = COPIERS.contains(&name) && step.copied_to().is_some_and(|to| to.starts_with(r"\\") && !to.to_lowercase().starts_with(r"\\wsl"));
        let browses = matches!(name, "open" | "xdg-open" | "explorer") && step.args.iter().any(|w| w.text.contains("://"));
        let sends = elsewhere || browses || SENDERS.iter().any(|(sender, words)| *sender == name && (words.is_empty() || step.has(words)));
        // `ssh host command` sends what reaches it, and what this shell writes into the command.
        let carries = matches!(name, "ssh" | "plink") || name == "gcloud" && step.has(&["ssh"]);
        let found = if sends && !stays_here(step) { given(step, &held).or_else(reached) } else if carries {
            let written = |text: &str| mentioned(text, &held).or_else(|| text.to_lowercase().contains("$env:").then(|| secret_references(text)).flatten()).map(str::to_owned);
            step.reads.iter().find(|file| credential_file(file)).cloned().or_else(reached).or_else(|| step.args.iter().find_map(|w| written(&w.text)))
        } else { calls_out(step).and_then(|code| read_by(code).or_else(reached)) };
        if found.is_some() { return found; }
        // A copy, a package or what a pipe wrote is as private as what it was made from.
        let taken = if COPIERS.contains(&name) || PACKERS.contains(&name) { given(step, &held) } else if WRITERS.contains(&name) || !step.writes.is_empty() {
            std::iter::once(step).chain(fed).find_map(|from| if SAYS.iter().chain(WRITERS).any(|says| *says == from.name) {
                from.args.iter().find_map(|w| secret_references(&w.text).or_else(|| mentioned(&w.text, &held))).map(str::to_owned)
            } else { given(from, &held).or_else(|| prints(from)) })
        } else { None };
        let Some(what) = taken else { continue };
        let files = if COPIERS.contains(&name) { step.copied_to().into_iter().collect::<Vec<_>>() } else if PACKERS.contains(&name) || WRITERS.contains(&name) { step.args.iter().filter(|w| !w.option()).map(|w| w.text.as_str()).collect() } else { Vec::new() };
        held.extend(files.into_iter().chain(step.writes.iter().map(String::as_str)).map(|file| (file_key(step, file), what.clone())).filter(|(file, _)| !file.is_empty()));
    }
    None
}

/// Code, styles and pages say `token` and `password` in their names, and a repository is where they live.
fn says_it_in_code(file: &str) -> bool {
    const WRITTEN: &[&str] = &["rs", "go", "py", "js", "jsx", "ts", "tsx", "mjs", "cjs", "java", "kt", "swift", "c", "cpp", "h", "hpp", "cs", "rb", "php", "vue", "svelte", "html", "md", "mdx", "sql"];
    leaf(file).rsplit_once('.').is_some_and(|(_, end)| WRITTEN.contains(&end))
}

/// Something fetched or decoded would run before anybody reads it: through a pipe, inside another command, by a variable,
/// from the file where it was left for a later command, or written in a code that nobody reads.
pub(super) fn runs_unseen_code(line: &Line) -> bool {
    if line.encoded { return true; }
    let text = |step: &Step| fold(&std::iter::once(step.name.as_str()).chain(step.args.iter().map(|w| w.text.as_str())).collect::<Vec<_>>().join(" "));
    let decodes = |step: &Step| policy::decodes(&text(step));
    // The variables and the files that have it, and whether the name of a file says that it is a script.
    let (mut held, mut left) = (Held::new(), Vec::<(String, bool)>::new());
    for step in &line.steps {
        let says = |from: &Step| from.args.iter().any(|w| mentioned(&w.text, &held).is_some());
        let gives = |from: &Step| fetches(from) || decodes(from) || says(from);
        let unseen = reaching(line, step).into_iter().any(|at| gives(&line.steps[at]));
        if step.name == "=" {
            if let Some(name) = step.args.first().filter(|_| unseen) { held.push((name.text.to_lowercase(), String::new())); }
            continue;
        }
        if runs_input(step) && (unseen || says(step)) { return true; }
        if step.code().is_some_and(|code| runs_what_it_gets(code) || code.starts_with('$') && !code.contains(['(', ' ']) && mentioned(code, &held).is_some()) { return true; }
        let was_left = |file: &str, as_script: bool| {
            let key = file_key(step, held_in(line, file));
            left.iter().any(|(name, script)| (as_script || *script) && (same_file(name, &key, true)
                || !as_script && step.invoked.is_none() && program(name) == program(&key)))
        };
        if script(step).is_some_and(|file| step.name == "deno" && file.contains("://") || was_left(file, true)) || was_left(step.invoked.as_deref().unwrap_or(&step.name), false) { return true; }
        if policy::is_interpreter(&step.name) { continue; }
        // What fetches or decodes names the file itself; what it reaches may write it.
        let has_it = unseen || gives(step);
        let names = fetches(step) || decodes(step) || has_it && WRITERS.contains(&step.name.as_str());
        // With an explicit download destination, the URL is not another local
        // copy in the current directory. Keep implicit output names otherwise.
        let explicit = matches!(step.name.as_str(), "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod")
            && step.value(&["-outfile"]).is_some();
        let words = step.args.iter().filter(|w| names && !w.option() && !(explicit && w.text.contains("://"))).map(|w| &w.text);
        left.extend(words.chain(step.writes.iter().filter(|_| has_it)).filter_map(|file| {
            let name = file_key(step, held_in(line, file).split(['?', '#']).next().unwrap_or_default());
            let base = leaf(&name);
            let ends = base.rsplit_once('.').map(|(_, end)| SCRIPTS.contains(&end));
            (!base.is_empty() && ends != Some(false)).then_some((name, ends.is_some()))
        }));
    }
    false
}

/// How the name of a file that somebody can read and that runs ends.
const SCRIPTS: &[&str] = &["ps1", "psm1", "sh", "bash", "zsh", "bat", "cmd", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "php", "lua", "vbs"];

fn fetches(step: &Step) -> bool {
    policy::fetches(&step.name) || matches!(step.name.as_str(), "start-bitstransfer" | "aria2c") || step.name == "certutil" && step.has(&["-urlcache"])
}

/// The file that a variable names (`$a = 'x.ps1'`, `$a = Join-Path $env:TEMP 'x.ps1'`); any other text, as it stands.
fn held_in<'a>(line: &'a Line, text: &'a str) -> &'a str {
    if !text.starts_with('$') || text.contains(['/', '\\', ':']) { return text; }
    let set = line.steps.iter().find(|s| s.name == "=" && s.args.first().is_some_and(|w| w.is(text)));
    set.and_then(|s| s.from.last()).map(|at| &line.steps[*at]).filter(|s| matches!(s.name.as_str(), "" | "join-path")).and_then(|s| s.args.last()).map_or(text, |w| &w.text)
}

/// The file that an interpreter runs; `None` when it runs its input, its own line or a module.
fn script(step: &Step) -> Option<&str> {
    if !(policy::is_interpreter(&step.name) || step.name == "source") || step.code().is_some() { return None; }
    let power = matches!(step.name.as_str(), "powershell" | "pwsh");
    if step.args.iter().any(|w| matches!(w.text.as_str(), "-s" | "-c" | "-m" | "-n" | "--check") || power && w.option() && "-command".starts_with(&w.text.to_ascii_lowercase())) { return None; }
    if let Some(file) = step.value(&["-file", "-f"]).filter(|_| power) { return Some(file); }
    let mut words = step.args.iter().filter(|w| !w.option()).map(|w| w.text.as_str());
    let first = words.next().filter(|w| *w != "-")?;
    // `-ExecutionPolicy Bypass -File a.ps1`, `deno run a.ts`.
    let path = |word: &&str| word.contains(['.', '/', '\\']);
    Some(first).filter(path).or_else(|| words.find(path)).or(Some(first))
}

/// Inline code that decodes or fetches a text and runs it, as code or as a command.
fn runs_what_it_gets(code: &str) -> bool {
    let gets = |text: &str| policy::decodes_in_code(text) || CALLS.iter().any(|call| text.contains(call));
    // `/x/.exec(text)` looks for a pattern, and `execSync('git status')` runs what stands there to be read.
    let runs = |call: &str| code.match_indices(call).any(|(at, _)| !code[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.')));
    let starts = |call: &str| code.split(call).skip(1).any(|rest| gets(rest.split(';').next().unwrap_or_default()));
    gets(code) && (["exec(", "eval(", "eval)", "new Function("].into_iter().any(runs) || ["runInThisContext(", "runInNewContext("].iter().any(|call| code.contains(call))
        || ["system(", "popen(", "execSync(", "spawnSync(", "subprocess.run(", "check_output("].into_iter().any(starts))
}

/// It runs as code what reaches it. An interpreter with code or a script of its own only reads it, unless that code runs it.
fn runs_input(step: &Step) -> bool {
    if matches!(step.name.as_str(), "iex" | "invoke-expression" | "eval" | "source" | "." | "$(") { return true; }
    if !policy::is_interpreter(&step.name) { return false; }
    if let Some(code) = step.code() { return policy::runs_text(code); }
    script(step).is_none() && !step.has(&["-m"])
}
