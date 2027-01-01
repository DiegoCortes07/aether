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
/// Options whose value opens the connection or is written here: it does not travel as what is sent.
const LOGIN: &[&str] = &["-i", "-F", "-S", "-o", "-J", "-P", "-e", "--rsh", "--ssh-key-file"];
const WEB: &[&str] = &[
    "-E", "--cert", "--key", "--cacert", "--capath", "--netrc-file", "-o", "--output", "--output-dir", "-c", "--cookie-jar", "-D", "--dump-header", "-w", "-O", "-P",
    "--certificate", "--private-key", "--ca-certificate", "--output-document", "--directory-prefix", "-OutFile", "-Certificate", "-CertificateThumbprint",
];

fn stays(step: &Step) -> &'static [&'static str] {
    match step.name.as_str() { "ssh" | "scp" | "sftp" | "rsync" | "gcloud" => LOGIN, "curl" | "wget" | "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod" => WEB, _ => &[] }
}

/// The credential that `step` is given: a file, or a variable that holds one. `tainted`: the variables that took one before.
fn given(step: &Step, tainted: &[String]) -> Option<String> {
    let stays = stays(step);
    let skips = |option: &str| stays.iter().any(|s| if s.len() == 2 { *s == option } else { s.eq_ignore_ascii_case(option) });
    let mut args = step.args.iter();
    while let Some(word) = args.next() {
        let text = word.text.as_str();
        if skips(text) { args.next(); continue; }
        if text.starts_with('-') && text.split_once('=').is_some_and(|(option, _)| skips(option)) { continue; }
        // `host:file` is on the other machine.
        let there = text.split_once(':').is_some_and(|(host, _)| host.len() > 1 && !host.contains(['/', '\\', '=', '@']) || host.contains('@') && !host.starts_with('@') && !host.contains('='));
        if !there || text.contains('$') {
            if let Some(file) = text.split(['=', '@', ';', ',']).find(|piece| !there && credential_file(piece)) { return Some(file.to_owned()); }
        }
        if let Some(name) = secret_references(text) { return Some(name.to_owned()); }
        let lower = text.to_lowercase();
        if let Some(name) = tainted.iter().find(|name| lower.match_indices(name.as_str()).any(|(at, _)| !lower[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))) { return Some(name.clone()); }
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

/// Every address it names is this PC.
fn stays_here(step: &Step) -> bool {
    let hosts = step.args.iter().filter_map(|w| {
        let text = w.text.as_str();
        let host = text.split_once("://").map(|(_, rest)| rest).or_else(|| (text.starts_with("localhost") || text.starts_with("127.")).then_some(text))?;
        let host = host.split(['/', '?', '#']).next().unwrap_or(host);
        Some(host.rsplit('@').next().unwrap_or(host).to_ascii_lowercase())
    }).collect::<Vec<_>>();
    !hosts.is_empty() && hosts.iter().all(|host| host.starts_with("[::1]") || matches!(host.split(':').next(), Some("localhost" | "127.0.0.1" | "0.0.0.0")))
}

/// The credential that the command would send out of this PC, as it names it.
pub(super) fn credential_sent(line: &Line) -> Option<String> {
    let mut tainted: Vec<String> = Vec::new();
    for step in &line.steps {
        if step.away { continue; }
        // What reaches it through a pipe, a nested command or the variable it comes from.
        let reached = || reaching(line, step).into_iter().map(|at| &line.steps[at]).filter(|from| !from.away)
            .find_map(|from| given(from, &tainted).or_else(|| prints_one(from).then(|| from.name.clone())));
        if step.name == "=" {
            if let Some(name) = step.args.first().filter(|_| reached().is_some()) { tainted.push(name.text.to_lowercase()); }
            continue;
        }
        let browses = matches!(step.name.as_str(), "open" | "xdg-open" | "explorer") && step.args.iter().any(|w| w.text.contains("://"));
        let sends = browses || SENDERS.iter().any(|(name, words)| *name == step.name && (words.is_empty() || step.has(words)));
        // `ssh host command` sends only what reaches it.
        let carries = matches!(step.name.as_str(), "ssh" | "plink") || step.name == "gcloud" && step.has(&["ssh"]);
        let found = if sends && !stays_here(step) { given(step, &tainted).or_else(reached) }
            else if carries { step.reads.iter().find(|file| credential_file(file)).cloned().or_else(reached) } else { None };
        if found.is_some() { return found; }
    }
    None
}

/// Something fetched or decoded would run before anybody reads it: through a pipe, inside another command, or decoded to a
/// file that a later command runs.
pub(super) fn runs_unseen_code(line: &Line) -> bool {
    let text = |step: &Step| fold(&std::iter::once(step.name.as_str()).chain(step.args.iter().map(|w| w.text.as_str())).collect::<Vec<_>>().join(" "));
    let decodes = |step: &Step| policy::decodes(&text(step));
    let mut decoded: Vec<String> = Vec::new();
    for step in &line.steps {
        let fed = reaching(line, step).into_iter().map(|at| &line.steps[at]).collect::<Vec<_>>();
        if runs_input(step) && fed.iter().any(|from| policy::fetches(&from.name) || decodes(from)) { return true; }
        let names = || step.args.iter().map(|w| program(&w.text)).chain([step.name.clone()]);
        if names().any(|name| decoded.contains(&name)) && (policy::is_interpreter(&step.name) || decoded.contains(&step.name)) { return true; }
        if decodes(step) || fed.iter().any(|from| decodes(from)) {
            decoded.extend(step.args.iter().map(|w| &w.text).chain(&step.writes).map(|file| program(file)).filter(|file| file.contains('.')));
        }
    }
    false
}

/// It runs as code what reaches it. An interpreter with code or a script of its own only reads it, unless that code runs it.
fn runs_input(step: &Step) -> bool {
    let shell = matches!(step.name.as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "pwsh" | "powershell" | "cmd" | "iex" | "invoke-expression" | "eval" | "source" | "." | "$(");
    if shell { return true; }
    if !policy::is_interpreter(&step.name) { return false; }
    if let Some(code) = step.code() { return policy::runs_text(code); }
    let script = step.args.iter().find(|w| !w.option()).is_some_and(|w| w.text.contains(['.', '/', '\\']));
    !(script || step.has(&["-m"]))
}
