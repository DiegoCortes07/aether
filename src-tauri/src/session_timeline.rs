//! A session's transcript as a timeline that can be navigated (odd/tasks/deep-session-audit.md S1, S4).
//!
//! The retained transcripts are long and mostly machine records: a page of raw records from the start of a Claude Code
//! session is harness metadata, not the work. This module reads the records a store already filtered (it never opens a
//! file and never sees an unfiltered byte) and keeps only what an audit asks about, as numbered entries: what the user
//! asked, what the agent said, the commands it ran, the files it edited and what each tool answered.
//!
//! Three readings of the same entries, each bounded by `page_chars` and optionally by a time window:
//! - the index: only the milestones (prompts, edits, tests, failures, commits, worktrees, reports), one line each;
//! - a search: the entries whose text or output holds every word of a query;
//! - the text: the entries themselves, from a given one or from the end.
//!
//! It also says where the session worked. A session records the folder it started in, but an agent that makes a
//! worktree and works there only shows it in its commands (`git worktree add`, `cd <folder> && …`) and in the paths
//! it edits: those are counted per folder, with the branch when a command named it.
use crate::timeutil::parse_iso_ms;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Characters of an entry's one-line head, of the call a result names, and of a body shown among other entries.
const HEAD_CHARS: usize = 220;
const LABEL_CHARS: usize = 90;
const BODY_CHARS: usize = 1200;
const LINE_CHARS: usize = 160;
/// Characters of an index row's text (a prompt keeps its whole head).
const ROW_CHARS: usize = 150;
const MAX_PAGE: usize = 16_384;
const MAX_DIRS: usize = 12;
/// Characters of a reasoning entry's body: a summary of what the agent was weighing, not its whole thought.
const REASONING_CHARS: usize = 2000;

/// Which harness wrote the records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Claude, Codex, Pi, Agy }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Index,
    Text,
}

/// One reading. `from`/`to` are epoch milliseconds, inclusive. `at` is an entry number (the `#n` every row starts
/// with). A non-empty `query` makes it a search whatever the view.
#[derive(Clone, Debug)]
pub struct Request {
    pub view: View,
    pub from: Option<u64>,
    pub to: Option<u64>,
    pub query: Option<String>,
    pub at: Option<usize>,
    /// With `at`: the character of that entry's body to go on from (the `nextChar` of the page before).
    pub at_char: Option<usize>,
    pub tail: bool,
    pub page_chars: usize,
    /// The kinds of milestone an index keeps (`KINDS`); empty keeps them all but the `ASKED_ONLY` ones.
    pub kinds: Vec<String>,
    /// A file whose history is read instead (`file_history`): its name, or its path under the session's folder.
    pub file: Option<String>,
}
impl Default for Request {
    fn default() -> Self { Self { view: View::Index, from: None, to: None, query: None, at: None, at_char: None, tail: false, page_chars: 4000, kinds: Vec::new(), file: None } }
}

/// The longest change one edit of a file history shows, and the words before it.
const FILE_EDIT_CHARS: usize = 2400;
const FILE_WHY_CHARS: usize = 400;
/// What the index calls its rows.
pub const KINDS: [&str; 13] = ["prompt", "report", "edit", "commit", "worktree", "git", "test", "build", "result", "fail", "agent", "notice", "reasoning"];
/// Kinds an index shows only when `kinds` names them: an agent thinks far more often than it reaches a milestone.
const ASKED_ONLY: [&str; 1] = ["reasoning"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Prompt, Say, Reasoning, Command, Edit, Tool, Result, Fail, Notice }
impl Kind {
    fn name(self) -> &'static str {
        match self { Self::Prompt => "prompt", Self::Say => "say", Self::Reasoning => "reasoning", Self::Command => "command", Self::Edit => "edit", Self::Tool => "tool", Self::Result => "result", Self::Fail => "fail", Self::Notice => "notice" }
    }
}

#[derive(Clone)]
struct Entry {
    ts: Option<u64>,
    kind: Kind,
    /// One line: what a row shows.
    head: String,
    /// Everything else (the whole prompt, command or output); empty when the head already says it all.
    body: String,
    /// What the index calls it; `None` keeps it out of the index.
    mark: Option<&'static str>,
}

/// A folder the session ran commands or edited files in.
#[derive(Clone)]
struct Dir { path: String, key: String, branch: Option<String>, created: bool, started: bool, commands: usize, edits: usize, commits: usize, first: Option<u64>, last: Option<u64> }

/// The call a later result answers.
#[derive(Clone)]
struct Call { label: String, mark: Option<&'static str> }

pub struct Timeline { entries: Vec<Entry>, dirs: Vec<Dir> }

impl Timeline {
    /// A dated closing report within the unique turn opened by this confirmed question.
    /// Use the original event times, not the shortened dates rendered in an index page.
    pub(crate) fn reply_to_prompt(&self, marker: &str, sent_ms: u64) -> Option<(usize, String, &str)> {
        let mut matches = self.entries.iter().enumerate().filter(|(_, e)| e.kind == Kind::Prompt
            && e.head.strip_prefix(marker).is_some_and(|rest| rest.starts_with(' ')));
        let (n, prompt) = matches.next()?;
        let received = prompt.ts.filter(|ms| *ms >= sent_ms)?;
        if matches.next().is_some() { return None; }
        let (index, report) = self.entries.iter().enumerate().skip(n + 1)
            .take_while(|(_, e)| e.kind != Kind::Prompt)
            .find(|(_, e)| e.kind == Kind::Say && e.mark == Some("report"))?;
        let at = report.ts.filter(|t| *t >= received)?;
        Some((index, iso(at), &report.head))
    }
}

/// A time the model gave: epoch milliseconds, or ISO-8601 with `Z` or an explicit `±HH:MM` offset (seconds optional,
/// a space instead of `T` accepted). A time with no offset is refused: guessing its zone is how a cut goes wrong.
pub fn parse_ts(v: &Value) -> Result<Option<u64>, String> {
    const HOW: &str = "use ISO-8601 with Z or an explicit offset, e.g. 2026-11-24T01:14:50-03:00";
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => n.as_u64().map(Some).ok_or_else(|| format!("invalid timestamp; {HOW}")),
        Value::String(s) => {
            let s = s.trim().replacen(' ', "T", 1);
            let (local, offset_min) = if let Some(local) = s.strip_suffix('Z').or_else(|| s.strip_suffix('z')) {
                (local.to_owned(), 0i64)
            } else {
                let cut = s.len().checked_sub(6).filter(|i| s.is_char_boundary(*i)).ok_or_else(|| format!("timestamp without an offset; {HOW}"))?;
                let (local, off) = s.split_at(cut);
                let sign = match off.as_bytes()[0] { b'+' => 1, b'-' => -1, _ => return Err(format!("timestamp without an offset; {HOW}")) };
                let (h, m) = off[1..].split_once(':').ok_or_else(|| format!("invalid offset; {HOW}"))?;
                let (h, m): (i64, i64) = (h.parse().map_err(|_| format!("invalid offset; {HOW}"))?, m.parse().map_err(|_| format!("invalid offset; {HOW}"))?);
                if h > 14 || m > 59 { return Err(format!("invalid offset; {HOW}")); }
                (local.to_owned(), sign * (h * 60 + m))
            };
            // `HH:MM` with no seconds is common in a question ("hasta las 01:14").
            let local = if local.split_once('T').is_some_and(|(_, t)| t.matches(':').count() == 1) { format!("{local}:00") } else { local };
            let utc = parse_iso_ms(&format!("{local}Z")).ok_or_else(|| format!("invalid timestamp; {HOW}"))? as i64 - offset_min * 60_000;
            u64::try_from(utc).map(Some).map_err(|_| format!("invalid timestamp; {HOW}"))
        }
        _ => Err(format!("invalid timestamp; {HOW}")),
    }
}

/// `(year, month, day, hour, minute, second)` of an instant, UTC.
fn civil(ms: u64) -> (i64, i64, i64, i64, i64, i64) {
    let secs = (ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + i64::from(m <= 2), m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}
fn iso(ms: u64) -> String {
    let (y, mo, d, h, mi, s) = civil(ms);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}
/// The short stamp of a row: `MM-DD HH:MM:SS` (UTC).
fn stamp(ts: Option<u64>) -> String {
    match ts {
        Some(ms) => { let (_, mo, d, h, mi, s) = civil(ms); format!("{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}") }
        None => "--".into(),
    }
}

/// `s` on one line, whitespace runs collapsed, at most `max` characters.
fn one_line(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for word in s.split_whitespace() {
        let len = word.chars().count() + usize::from(count > 0);
        if count + len > max {
            if count == 0 { out.extend(word.chars().take(max.saturating_sub(1))); }
            out.push('…');
            return out;
        }
        if count > 0 { out.push(' '); }
        out.push_str(word);
        count += len;
    }
    out
}

/// A text or the text parts of a block list (`text`, `input_text`).
fn output_text(v: &Value) -> String {
    if let Some(text) = v.as_str() { return text.to_owned(); }
    v.as_array().map(|parts| parts.iter().filter_map(|p| p["text"].as_str().or_else(|| p.as_str())).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// `text` without its `<tag>…</tag>` blocks (an unclosed one runs to the end).
fn without_blocks(text: &str, tag: &str) -> String {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find(&close) { Some(end) => &rest[start + end + close.len()..], None => "" };
    }
    out.push_str(rest);
    out
}
/// `text` without the opening and closing marks of `tag` (whatever attributes they carry); what they wrap stays.
fn without_tags(text: &str, tag: &str) -> String {
    let mut out = text.to_owned();
    for open in [format!("</{tag}"), format!("<{tag}")] {
        while let Some(start) = out.find(&open) {
            let end = out[start..].find('>').map_or(out.len(), |i| start + i + 1);
            out.replace_range(start..end, "");
        }
    }
    out
}
fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let start = text.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = text[start..].find(&format!("</{tag}>"))?;
    Some(text[start..start + end].trim())
}

/// A folder or file path in one spelling: forward slashes, an MSYS drive (`/c/x`) as `C:/x`, `.` and `..` resolved,
/// relative to `base` when it is not absolute.
fn normalize(base: Option<&str>, path: &str) -> String {
    let p = path.trim().replace('\\', "/");
    let b = p.as_bytes();
    let p = if b.len() >= 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 2 || b[2] == b'/') {
        format!("{}:{}", (b[1] as char).to_ascii_uppercase(), &p[2..])
    } else if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_lowercase() {
        format!("{}{}", (b[0] as char).to_ascii_uppercase(), &p[1..])
    } else { p };
    let absolute = p.starts_with('/') || p.starts_with('~') || p.as_bytes().get(1) == Some(&b':');
    let joined = match base { Some(base) if !absolute => format!("{base}/{p}"), _ => p };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part { "" | "." => {}, ".." => { parts.pop(); }, other => parts.push(other) }
    }
    format!("{}{}", if joined.starts_with('/') { "/" } else { "" }, parts.join("/"))
}
fn base_name(path: &str) -> &str { path.rsplit('/').find(|s| !s.is_empty()).unwrap_or(path) }

/// The next shell word of `s` and what follows it; quotes are taken off. `None` at a separator or the end.
fn token(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start_matches([' ', '\t']);
    let first = s.chars().next()?;
    if first == '"' || first == '\'' {
        let end = s[1..].find(first)?;
        return Some((s[1..1 + end].to_owned(), &s[end + 2..]));
    }
    let end = s.find(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | ')' | '<' | '>')).unwrap_or(s.len());
    (end > 0).then(|| (s[..end].to_owned(), &s[end..]))
}

/// `cd <folder> && rest` (also `;`): the folder and the rest. A lone `cd` has no rest and is left as it is.
fn leading_cd(cmd: &str) -> Option<(String, &str)> {
    let trimmed = cmd.trim_start();
    let after = ["cd ", "pushd ", "Set-Location "].iter().find_map(|p| trimmed.strip_prefix(p))?;
    let (target, rest) = token(after)?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("&&").or_else(|| rest.strip_prefix(';'))?.trim_start();
    (!rest.is_empty()).then_some((target, rest))
}

/// `git -C <folder> sub …` as `git sub …`, with the folder.
fn without_git_c(cmd: &str) -> (String, Option<String>) {
    let Some(at) = cmd.find("git -C ") else { return (cmd.to_owned(), None) };
    match token(&cmd[at + 7..]) {
        Some((folder, rest)) => (format!("{}git{}", &cmd[..at], rest), Some(folder)),
        None => (cmd.to_owned(), None),
    }
}

/// `cmd` without the bodies of its heredocs (`<<'TAG'` … `TAG`): a script typed into a file is not a command that ran.
fn without_heredocs(cmd: &str) -> String {
    let mut out = String::new();
    let mut until: Option<String> = None;
    for line in cmd.lines() {
        if let Some(tag) = &until {
            if line.trim() == tag { until = None; }
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if let Some(at) = line.find("<<") {
            let tag = line[at + 2..].trim_start_matches(['-', '~']).trim_start();
            let tag: String = tag.trim_start_matches(['\'', '"']).chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !tag.is_empty() { until = Some(tag); }
        }
    }
    out.trim_end().to_owned()
}

/// What the index calls a command and where in it that shows; `None` for the everyday ones (listing, reading,
/// searching). Offsets are bytes of `cmd`: ASCII lowercasing keeps them.
fn classify(cmd: &str) -> Option<(&'static str, usize)> {
    const MARKS: [(&str, &[&str]); 5] = [
        ("worktree", &["git worktree add", "git worktree remove"]),
        ("commit", &["git commit"]),
        ("git", &["git merge", "git push", "git rebase", "git reset --hard", "git checkout -b", "git switch -c", "git cherry-pick", "git revert", "git branch -d", "gh pr "]),
        ("test", &["cargo test", "cargo nextest", "npm test", "npm run test", "pnpm test", "yarn test", "pytest", "go test", "node --test", "vitest", "jest ", "scripts/verify.mjs", "dotnet test", "mvn test", "gradle test", "gradlew test", "playwright test"]),
        ("build", &["cargo build", "cargo check", "cargo clippy", "npm run build", "tauri build", "go build", "dotnet build"]),
    ];
    let c = cmd.to_ascii_lowercase();
    let ran = |word: &str| c.match_indices(word).map(|(at, _)| at).find(|at| runs_at(&c, *at));
    MARKS.iter().find_map(|(mark, words)| words.iter().filter_map(|w| ran(w)).min().map(|at| (*mark, at)))
}

/// Whether the words at `at` are a command being run, not text inside another command's arguments (a `sed`
/// expression, a quoted message): nothing stands between them and the last separator but environment assignments and
/// the few programs that only run another.
fn runs_at(cmd: &str, at: usize) -> bool {
    const RUNNERS: [&str; 9] = ["time", "timeout", "npx", "env", "exec", "nice", "node", "command", "export"];
    let before = &cmd[..at];
    let start = before.rfind(|c: char| matches!(c, '&' | ';' | '|' | '(' | '{' | '\n')).map_or(0, |i| i + 1);
    before[start..].split_whitespace().all(|word| word.contains('=') || RUNNERS.contains(&word) || word.bytes().all(|b| b.is_ascii_digit()))
}

/// A path under a temporary folder: a scratch file, not the work.
fn temporary(key: &str) -> bool {
    ["/appdata/local/temp/", "/tmp/", "/temp/", "/scratchpad/", "/var/folders/"].iter().any(|part| key.contains(part)) || key.starts_with("/tmp")
}

/// The folder and branch of `git worktree add [-b branch] <folder> [commit]`. With no `-b` and no commit git names
/// the branch after the folder.
fn worktree_add(cmd: &str) -> Option<(String, Option<String>)> {
    let mut rest = &cmd[cmd.find("git worktree add")? + "git worktree add".len()..];
    let (mut branch, mut path, mut commit) = (None, None::<String>, false);
    while let Some((word, after)) = token(rest) {
        rest = after;
        if word.chars().next().is_some_and(|c| c.is_ascii_digit()) && rest.starts_with('>') { break; }
        match word.as_str() {
            "-b" | "-B" => { let (name, after) = token(rest)?; branch = Some(name); rest = after; }
            "--reason" => { let (_, after) = token(rest)?; rest = after; }
            flag if flag.starts_with('-') => {}
            _ if path.is_none() => path = Some(word),
            _ => { commit = true; break; }
        }
    }
    let path = path?;
    let branch = branch.or_else(|| (!commit).then(|| base_name(&normalize(None, &path)).to_owned()));
    Some((path, branch))
}
fn new_branch(cmd: &str) -> Option<String> {
    ["git checkout -b ", "git switch -c "].iter().find_map(|p| cmd.find(p).and_then(|at| token(&cmd[at + p.len()..])).map(|(name, _)| name))
}

/// The subject of the commit a command makes: the first line of its heredoc message, else of its `-m` text.
fn commit_subject(cmd: &str) -> Option<String> {
    let rest = &cmd[cmd.find("git commit")?..];
    let first_line = |text: &str| text.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| one_line(l, HEAD_CHARS));
    if let Some(at) = rest.find("<<") {
        if let Some(line) = rest[at..].find('\n').and_then(|nl| first_line(&rest[at + nl + 1..])) { return Some(line); }
    }
    [" -m ", " -am ", " --message ", " --message="].iter().find_map(|flag| {
        let at = rest.find(flag)?;
        first_line(&token(&rest[at + flag.len()..])?.0)
    })
}

/// The line of an output that says how it went: the last one that reads like a verdict, else the first of a failure
/// or the last of a success.
fn summary_line(text: &str, failed: bool) -> String {
    // The most telling first: a suite's own verdict, then a tally, then any sign of trouble.
    const SIGNS: [&[&str]; 3] = [&["test result"], &["passed", "failed", "failing", "ℹ fail", "ℹ pass"], &["error", "panicked", "fatal", "not found", "denied", "exception", "fail"]];
    // Lines the harness adds after a command's own output.
    const HARNESS: [&str; 3] = ["shell cwd was reset", "[this command modified", "exit code "];
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty())
        .filter(|l| { let l = l.to_lowercase(); !HARNESS.iter().any(|h| l.starts_with(h)) }).collect();
    let recent: Vec<(&str, String)> = lines.iter().rev().take(80).map(|l| (*l, l.to_lowercase())).collect();
    let verdict = SIGNS.iter().find_map(|signs| recent.iter().find(|(_, low)| signs.iter().any(|s| low.contains(s))).map(|(line, _)| line));
    match verdict.or(if failed { lines.first() } else { lines.last() }) {
        Some(line) => one_line(line, LINE_CHARS),
        None => "(no output)".into(),
    }
}

/// What a tool was called with, in a few words: its path, pattern or query when it has one.
fn argument(input: &Value) -> String {
    for key in ["file_path", "path", "notebook_path", "pattern", "query", "url", "description", "skill", "command", "prompt"] {
        if let Some(text) = input[key].as_str() { return text.to_owned(); }
    }
    match input { Value::Null => String::new(), Value::String(s) => s.clone(), other => other.to_string() }
}
fn edit_body(input: &Value) -> String {
    let pair = [("old_string", "new_string"), ("oldText", "newText")].iter().find_map(|(old, new)| Some((input[*old].as_str()?, input[*new].as_str()?)));
    if let Some((old, new)) = pair { return format!("--- before\n{old}\n+++ after\n{new}"); }
    if let Some(content) = input["content"].as_str() { return content.to_owned(); }
    input.to_string()
}

#[derive(Clone, Default)]
struct Builder { entries: Vec<Entry>, dirs: Vec<Dir>, pending: HashMap<String, Call>, cwd: Option<usize>, last_ts: Option<u64> }
impl Builder {
    /// The known folder `path` is or lies in; a new one when it is in none (`exact`: also when it lies in another).
    fn root(&mut self, path: &str, base: Option<usize>, exact: bool) -> Option<usize> {
        let full = normalize(base.map(|i| self.dirs[i].path.as_str()), path);
        if full.is_empty() { return None; }
        let key = full.to_lowercase();
        let owner = if exact { self.dirs.iter().position(|d| d.key == key) } else { self.owner(&key) };
        if owner.is_some() { return owner; }
        if self.dirs.len() >= MAX_DIRS { return None; }
        self.dirs.push(Dir { path: full, key, branch: None, created: false, started: false, commands: 0, edits: 0, commits: 0, first: None, last: None });
        Some(self.dirs.len() - 1)
    }
    /// The known folder whose path is the longest prefix of `key`.
    fn owner(&self, key: &str) -> Option<usize> {
        self.dirs.iter().enumerate().filter(|(_, d)| key == d.key || key.strip_prefix(d.key.as_str()).is_some_and(|rest| rest.starts_with('/')))
            .max_by_key(|(_, d)| d.key.len()).map(|(i, _)| i)
    }
    /// The folder the harness says the session is in.
    fn enter(&mut self, cwd: &str) {
        let Some(i) = self.root(cwd, None, false) else { return };
        if !self.dirs.iter().any(|d| d.started) { self.dirs[i].started = true; }
        self.cwd = Some(i);
    }
    fn touch(&mut self, dir: Option<usize>, ts: Option<u64>) {
        let (Some(i), Some(ts)) = (dir, ts) else { return };
        let d = &mut self.dirs[i];
        d.first = Some(d.first.map_or(ts, |f| f.min(ts)));
        d.last = Some(d.last.map_or(ts, |l| l.max(ts)));
    }
    /// ` @folder` for work outside the folder the session started in.
    fn at_dir(&self, dir: Option<usize>) -> String {
        match dir.map(|i| &self.dirs[i]) { Some(d) if !d.started => format!(" @{}", base_name(&d.path)), _ => String::new() }
    }
    fn push(&mut self, ts: Option<u64>, kind: Kind, head: String, body: &str, mark: Option<&'static str>) {
        let ts = ts.or(self.last_ts);
        self.last_ts = ts;
        let body = body.trim();
        // A body that only repeats the head is noise.
        let body = if one_line(body, usize::MAX) == head { String::new() } else { body.to_owned() };
        self.entries.push(Entry { ts, kind, head, body, mark });
    }
    fn prompt(&mut self, ts: Option<u64>, text: &str) {
        let text = without_tags(&without_blocks(text, "system-reminder"), "pasted_content");
        if text.trim().is_empty() { return; }
        self.push(ts, Kind::Prompt, one_line(&text, HEAD_CHARS), &text, Some("prompt"));
    }
    fn say(&mut self, ts: Option<u64>, text: &str) {
        if text.trim().is_empty() { return; }
        self.push(ts, Kind::Say, one_line(text, HEAD_CHARS), text, None);
    }
    /// A plain-text thinking or reasoning summary the harness kept. Untrusted data like the rest: masked, without its
    /// Markdown emphasis and bounded. Encrypted or redacted blocks never reach here (the callers read only plain text).
    fn reasoning(&mut self, ts: Option<u64>, text: &str) {
        let clean = crate::assistant::redact(&text.replace("**", ""));
        let clean = clean.trim();
        if clean.is_empty() { return; }
        let body: String = if clean.chars().count() > REASONING_CHARS { clean.chars().take(REASONING_CHARS - 1).chain(['…']).collect() } else { clean.to_owned() };
        self.push(ts, Kind::Reasoning, one_line(&body, HEAD_CHARS), &body, Some("reasoning"));
    }
    fn notice(&mut self, ts: Option<u64>, head: String, body: &str) {
        self.push(ts, Kind::Notice, head, body, Some("notice"));
    }
    fn command(&mut self, ts: Option<u64>, id: Option<&str>, raw: &str, workdir: Option<&str>) {
        if raw.trim().is_empty() { return; }
        let base = workdir.and_then(|w| self.root(w, self.cwd, false)).or(self.cwd);
        let (dir, rest) = match leading_cd(raw) {
            Some((target, rest)) => (self.root(&target, base, false).or(base), rest.to_owned()),
            None => (base, raw.trim().to_owned()),
        };
        let (full, folder) = without_git_c(&rest);
        // What ran, without the text of the files it wrote: only that is classified and shown.
        let rest = without_heredocs(&full);
        let dir = folder.and_then(|f| self.root(&f, dir, false)).or(dir);
        let found = classify(&rest);
        let mark = found.map(|(mark, _)| mark);
        if let Some((path, branch)) = worktree_add(&rest) {
            if let Some(made) = self.root(&path, dir, true) {
                self.dirs[made].created = true;
                if branch.is_some() { self.dirs[made].branch = branch; }
                self.touch(Some(made), ts.or(self.last_ts));
            }
        }
        if let (Some(i), Some(branch)) = (dir, new_branch(&rest)) { self.dirs[i].branch = Some(branch); }
        if let Some(i) = dir {
            self.dirs[i].commands += 1;
            if mark == Some("commit") { self.dirs[i].commits += 1; }
        }
        self.touch(dir, ts.or(self.last_ts));
        // A milestone shows from the words that make it one (`export … && cargo test x` reads `cargo test x`).
        let from = found.map_or(0, |(_, at)| at);
        let shown = (mark == Some("commit")).then(|| commit_subject(&full)).flatten().unwrap_or_else(|| one_line(rest.get(from..).unwrap_or(&rest), HEAD_CHARS));
        let head = format!("{shown}{}", self.at_dir(dir));
        if let Some(id) = id { self.pending.insert(id.to_owned(), Call { label: one_line(&shown, LABEL_CHARS), mark }); }
        self.push(ts, Kind::Command, head, raw, mark);
    }
    fn edit(&mut self, ts: Option<u64>, id: Option<&str>, tool: &str, path: &str, body: &str) {
        let full = normalize(self.cwd.map(|i| self.dirs[i].path.as_str()), path);
        let key = full.to_lowercase();
        let dir = self.owner(&key);
        let shown = match dir.map(|i| &self.dirs[i]) {
            Some(d) if key.len() > d.key.len() => full.get(d.path.len() + 1..).map_or_else(|| full.clone(), str::to_owned),
            _ => full.clone(),
        };
        // A scratch file is in the text and the search, but it is neither a milestone nor work in a folder.
        let scratch = temporary(&key);
        if let (Some(i), false) = (dir, scratch) {
            self.dirs[i].edits += 1;
            self.touch(dir, ts.or(self.last_ts));
        }
        let head = format!("{shown}{}", self.at_dir(dir));
        if let Some(id) = id { self.pending.insert(id.to_owned(), Call { label: one_line(&format!("{tool} {shown}"), LABEL_CHARS), mark: None }); }
        self.push(ts, Kind::Edit, head, body, (!scratch).then_some("edit"));
    }
    fn tool(&mut self, ts: Option<u64>, id: Option<&str>, name: &str, input: &Value) {
        let agent = matches!(name, "Agent" | "Task");
        let head = one_line(&format!("{name} {}", argument(input)), HEAD_CHARS);
        if let Some(id) = id { self.pending.insert(id.to_owned(), Call { label: one_line(&head, LABEL_CHARS), mark: None }); }
        let body = match input { Value::Null => String::new(), Value::String(s) => s.clone(), other => other["prompt"].as_str().map(str::to_owned).unwrap_or_else(|| other.to_string()) };
        self.push(ts, Kind::Tool, head, &body, agent.then_some("agent"));
    }
    fn result(&mut self, ts: Option<u64>, id: Option<&str>, text: &str, failed: bool) {
        let call = id.and_then(|id| self.pending.remove(id));
        let label = call.as_ref().map_or("tool", |c| c.label.as_str());
        // No "ok" for a result that did not fail: a pipeline hides the exit code of a suite, so the line it printed
        // is quoted and left to speak for itself.
        let line = summary_line(text, failed);
        let head = if failed { format!("{label} → FAILED: {line}") } else { format!("{label} → {line}") };
        let checked = call.as_ref().is_some_and(|c| matches!(c.mark, Some("test" | "build")));
        // A search that found nothing also "fails": with no output and no milestone behind it, it is not one.
        let mark = if failed && (checked || line != "(no output)") { Some("fail") } else if checked && !failed { Some("result") } else { None };
        self.push(ts, if failed { Kind::Fail } else { Kind::Result }, head, text, mark);
    }

    fn claude(&mut self, raw: &Value) {
        let Some(kind @ ("user" | "assistant")) = raw["type"].as_str() else { return };
        let ts = raw["timestamp"].as_str().and_then(parse_iso_ms);
        if let Some(cwd) = raw["cwd"].as_str() { self.enter(cwd); }
        let content = &raw["message"]["content"];
        if let (true, Some(text)) = (kind == "user", content.as_str()) { return self.claude_user(raw, ts, text); }
        for block in content.as_array().into_iter().flatten() {
            match (kind, block["type"].as_str()) {
                ("user", Some("text")) => if let Some(text) = block["text"].as_str() { self.claude_user(raw, ts, text); },
                ("user", Some("tool_result")) => self.result(ts, block["tool_use_id"].as_str(), &output_text(&block["content"]), block["is_error"] == true),
                ("assistant", Some("text")) => if let Some(text) = block["text"].as_str() { self.say(ts, text); },
                // Only the plain `thinking` text: `redacted_thinking` and the `signature` are opaque.
                ("assistant", Some("thinking")) => if let Some(text) = block["thinking"].as_str() { self.reasoning(ts, text); },
                ("assistant", Some("tool_use")) => {
                    let (id, input) = (block["id"].as_str(), &block["input"]);
                    match block["name"].as_str().unwrap_or("tool") {
                        "Bash" | "PowerShell" => self.command(ts, id, input["command"].as_str().unwrap_or_default(), None),
                        name @ ("Edit" | "Write" | "MultiEdit" | "NotebookEdit") => match input["file_path"].as_str().or_else(|| input["notebook_path"].as_str()) {
                            Some(path) => self.edit(ts, id, name, path, &edit_body(input)),
                            None => self.tool(ts, id, name, input),
                        },
                        name => self.tool(ts, id, name, input),
                    }
                }
                _ => {}
            }
        }
    }
    /// What the user typed is a prompt. What the harness wrote in the user's name (command echoes, reminders, the
    /// notice that a background task ended, the summary a compaction leaves) is not.
    fn claude_user(&mut self, raw: &Value, ts: Option<u64>, text: &str) {
        if raw["isMeta"] == true { return; }
        let start = text.trim_start();
        if raw["isCompactSummary"] == true { return self.notice(ts, "context compacted: the session continues from a summary of its earlier part".into(), text); }
        if raw["origin"]["kind"] == "task-notification" || start.starts_with("<task-notification>") {
            let what = inside(text, "summary").or_else(|| inside(text, "status")).unwrap_or("a background task reported");
            return self.notice(ts, format!("background task: {}", one_line(what, LINE_CHARS)), text);
        }
        if start.starts_with("[Request interrupted") { return self.notice(ts, "the user interrupted the agent".into(), ""); }
        if ["<local-command", "<command-name>", "<command-message>", "<bash-"].iter().any(|p| start.starts_with(p)) { return; }
        self.prompt(ts, text);
    }

    fn pi(&mut self, raw: &Value) {
        match raw["type"].as_str() {
            Some("message") => {}
            Some("compaction" | "branch_summary") => return self.notice(None, "context compacted: the session continues from a summary of its earlier part".into(), raw["summary"].as_str().unwrap_or_default()),
            _ => return,
        }
        let m = &raw["message"];
        let ts = m["timestamp"].as_u64();
        match m["role"].as_str() {
            Some("user") => self.prompt(ts, &output_text(&m["content"])),
            Some("assistant") => for block in m["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => if let Some(text) = block["text"].as_str() { self.say(ts, text); },
                    // Only the plain `thinking` text, never its `thinkingSignature`; a redacted block carries none.
                    Some("thinking") if block["redacted"] != true => if let Some(text) = block["thinking"].as_str() { self.reasoning(ts, text); },
                    Some("toolCall") => {
                        let (id, args) = (block["id"].as_str(), &block["arguments"]);
                        match block["name"].as_str().unwrap_or("tool") {
                            "bash" => self.command(ts, id, args["command"].as_str().unwrap_or_default(), None),
                            name @ ("edit" | "write") => match args["path"].as_str() {
                                Some(path) => self.edit(ts, id, name, path, &edit_body(args)),
                                None => self.tool(ts, id, name, args),
                            },
                            name => self.tool(ts, id, name, args),
                        }
                    }
                    _ => {}
                }
            },
            Some("toolResult") => self.result(ts, m["toolCallId"].as_str(), &output_text(&m["content"]), m["isError"] == true),
            // A command the user ran themselves with `!`.
            Some("bashExecution") => {
                self.command(ts, Some("!user"), m["command"].as_str().unwrap_or_default(), None);
                self.result(ts, Some("!user"), m["output"].as_str().unwrap_or_default(), m["exitCode"].as_i64().is_some_and(|c| c != 0));
            }
            _ => {}
        }
    }

    fn codex(&mut self, raw: &Value) {
        let ts = raw["timestamp"].as_str().and_then(parse_iso_ms);
        let p = &raw["payload"];
        let id = p["call_id"].as_str();
        match (raw["type"].as_str(), p["type"].as_str()) {
            (Some("session_meta" | "turn_context"), _) => if let Some(cwd) = p["cwd"].as_str() { self.enter(cwd); },
            (Some("event_msg"), Some("user_message")) => self.prompt(ts, p["message"].as_str().unwrap_or_default()),
            (Some("event_msg"), Some("agent_message")) => self.say(ts, p["message"].as_str().unwrap_or_default()),
            // The reasoning item's plain summary (or its plain text); `encrypted_content` is never read. The
            // `agent_reasoning` event repeats the same summary, so it is not a second entry.
            (Some("response_item"), Some("reasoning")) => {
                let parts = |field: &str, kind: &str| p[field].as_array().into_iter().flatten().filter(|s| s["type"] == kind).filter_map(|s| s["text"].as_str()).collect::<Vec<_>>().join("\n\n");
                let summary = parts("summary", "summary_text");
                let text = if summary.trim().is_empty() { parts("content", "reasoning_text") } else { summary };
                self.reasoning(ts, &text);
            }
            (Some("response_item"), Some("function_call")) => {
                let args = p["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
                match p["name"].as_str().unwrap_or("tool") {
                    "shell" | "exec_command" | "shell_command" | "local_shell" => {
                        let command = shell_text(&args["command"]).or_else(|| args["cmd"].as_str().map(str::to_owned)).unwrap_or_default();
                        self.command(ts, id, &command, args["workdir"].as_str().or_else(|| args["cwd"].as_str()));
                    }
                    "apply_patch" => self.patch(ts, id, args["input"].as_str().or_else(|| args["patch"].as_str()).unwrap_or_default()),
                    name => self.tool(ts, id, name, &args),
                }
            }
            (Some("response_item"), Some("custom_tool_call")) => match p["name"].as_str().unwrap_or("tool") {
                "apply_patch" => self.patch(ts, id, p["input"].as_str().unwrap_or_default()),
                name => self.tool(ts, id, name, &p["input"]),
            },
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                let (text, failed) = codex_output(&p["output"]);
                self.result(ts, id, &text, failed);
            }
            _ => {}
        }
    }

    /// Antigravity CLI JSONL transcript records (`brain/<conv>/.system_generated/logs/transcript.jsonl`).
    fn agy(&mut self, raw: &Value) {
        let ts = raw["created_at"].as_str().or_else(|| raw["timestamp"].as_str()).and_then(parse_iso_ms);
        let status = raw["status"].as_str();
        if status.is_some_and(|s| !matches!(s, "DONE" | "ERROR")) { return; }
        match (raw["source"].as_str(), raw["type"].as_str()) {
            (Some("USER_EXPLICIT"), Some("USER_INPUT")) => {
                let text = raw["content"].as_str().unwrap_or_default();
                let inner = inside(text, "USER_REQUEST").unwrap_or(text);
                self.prompt(ts, inner);
            }
            (Some("MODEL"), Some("PLANNER_RESPONSE")) => {
                if let Some(thought) = raw["thinking"].as_str().or_else(|| raw["reasoning"].as_str()) {
                    self.reasoning(ts, thought);
                }
                for tool in raw["tool_calls"].as_array().into_iter().flatten() {
                    let raw_name = tool["name"].as_str().unwrap_or("tool");
                    let name = raw_name.strip_prefix("default_api:").unwrap_or(raw_name);
                    let args = &tool["args"];
                    match name {
                        "run_command" => self.command(ts, None, args["CommandLine"].as_str().unwrap_or_default(), args["Cwd"].as_str()),
                        "edit_file" | "write_file" | "replace_file_content" | "multi_replace_file_content" | "write_to_file" => {
                            match args["Path"].as_str().or_else(|| args["TargetFile"].as_str()) {
                                Some(path) => self.edit(ts, None, name, path, &edit_body(args)),
                                None => self.tool(ts, None, name, args),
                            }
                        }
                        "invoke_subagent" => self.tool(ts, None, "Agent", args),
                        other => self.tool(ts, None, other, args),
                    }
                }
                if let Some(text) = raw["content"].as_str() {
                    self.say(ts, text);
                }
            }
            (Some("MODEL"), Some("GENERIC")) => {
                let text = raw["content"].as_str().unwrap_or_default();
                let failed = status == Some("ERROR");
                if !text.trim().is_empty() || failed {
                    self.result(ts, None, text, failed);
                }
            }
            (Some("SYSTEM"), Some("SYSTEM_MESSAGE")) => {
                let text = raw["content"].as_str().unwrap_or_default();
                if !text.trim().is_empty() {
                    self.notice(ts, one_line(text, LINE_CHARS), text);
                }
            }
            _ => match raw["role"].as_str() {
                Some("user") => if let Some(text) = raw["content"].as_str() { self.prompt(ts, text); },
                Some("assistant") => if let Some(text) = raw["content"].as_str() { self.say(ts, text); },
                _ => {}
            },
        }
    }
    /// One edit per file a patch names.
    fn patch(&mut self, ts: Option<u64>, id: Option<&str>, patch: &str) {
        let files: Vec<&str> = patch.lines().filter_map(|l| ["*** Update File: ", "*** Add File: ", "*** Delete File: "].iter().find_map(|p| l.strip_prefix(p))).map(str::trim).collect();
        if files.is_empty() { return self.tool(ts, id, "apply_patch", &Value::String(patch.to_owned())); }
        for (i, file) in files.iter().enumerate() {
            self.edit(ts, id.filter(|_| i == 0), "apply_patch", file, if i == 0 { patch } else { "" });
        }
    }

    fn mark_reports(entries: &mut [Entry]) {
        // The agent's closing words of a turn (the last thing it said before the user spoke again, or at the end).
        let mut closing = true;
        for entry in entries.iter_mut().rev() {
            match entry.kind {
                Kind::Prompt => closing = true,
                Kind::Say if closing => { entry.mark = Some("report"); closing = false; }
                _ => {}
            }
        }
    }

    fn finish(mut self) -> Timeline {
        Self::mark_reports(&mut self.entries);
        Timeline { entries: self.entries, dirs: self.dirs }
    }

    fn snapshot(&self) -> Timeline {
        let mut entries = self.entries.clone();
        Self::mark_reports(&mut entries);
        Timeline { entries, dirs: self.dirs.clone() }
    }
}

/// Incremental builder for `Timeline` so callers can feed filtered `Value` records directly without
/// serializing/reparsing JSONL or replaying prior lines on append.
#[derive(Clone, Default)]
pub struct TimelineBuilder(Builder);

impl TimelineBuilder {
    pub fn new(start_cwd: Option<&str>) -> Self {
        let mut b = Builder::default();
        if let Some(cwd) = start_cwd { b.enter(cwd); }
        Self(b)
    }

    pub fn push_value(&mut self, format: Format, raw: &Value) {
        match format {
            Format::Claude => self.0.claude(raw),
            Format::Codex => self.0.codex(raw),
            Format::Pi => self.0.pi(raw),
            Format::Agy => self.0.agy(raw),
        }
    }

    pub fn approx_bytes(&self) -> usize {
        let entries: usize = self.0.entries.iter().map(|e| e.head.len() + e.body.len() + 64).sum();
        entries + self.0.dirs.len() * 128 + self.0.pending.len() * 96
    }

    pub fn snapshot(&self) -> Timeline {
        self.0.snapshot()
    }

    pub fn into_timeline(self) -> Timeline {
        self.0.finish()
    }
}

/// A Codex command: text, or an argument list whose last word is the script when it starts with a shell.
fn shell_text(v: &Value) -> Option<String> {
    if let Some(text) = v.as_str() { return Some(text.to_owned()); }
    let words: Vec<&str> = v.as_array()?.iter().filter_map(Value::as_str).collect();
    let shell = words.first().is_some_and(|w| matches!(base_name(&w.replace('\\', "/")).trim_end_matches(".exe"), "bash" | "sh" | "zsh" | "powershell" | "pwsh" | "cmd"));
    if shell && words.len() >= 3 { words.last().map(|w| (*w).to_owned()) } else { (!words.is_empty()).then(|| words.join(" ")) }
}
/// A Codex tool output and whether it failed: its envelope's exit code when it has one, else what its text says.
fn codex_output(v: &Value) -> (String, bool) {
    if let Some(envelope) = v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(Value::is_object) {
        return (output_text(&envelope["output"]), envelope["metadata"]["exit_code"].as_i64().is_some_and(|c| c != 0));
    }
    let text = output_text(v);
    let failed = ["Process exited with code ", "Exit code: "].iter().any(|p| {
        text.find(p).is_some_and(|at| text[at + p.len()..].split(|c: char| !c.is_ascii_digit() && c != '-').next().and_then(|n| n.parse::<i64>().ok()).is_some_and(|c| c != 0))
    });
    (text, failed)
}

impl Timeline {
    /// `filtered` is a store's filtered JSONL, one record a line; `start_cwd` the folder a session header names, for
    /// the formats whose records do not carry it.
    pub fn parse(format: Format, filtered: &str, start_cwd: Option<&str>) -> Self {
        let mut b = TimelineBuilder::new(start_cwd);
        for line in filtered.lines() {
            let Ok(raw) = serde_json::from_str::<Value>(line) else { continue };
            b.push_value(format, &raw);
        }
        b.into_timeline()
    }

    fn row(&self, n: usize, label: &str) -> String {
        let e = &self.entries[n];
        format!("#{n} {} {label} {}", stamp(e.ts), e.head)
    }

    /// The numbers of the entries inside the window, from `at` on. An entry with no time only counts with no window.
    fn inside(&self, req: &Request) -> Vec<usize> {
        let windowed = req.from.is_some() || req.to.is_some();
        (0..self.entries.len()).filter(|n| match self.entries[*n].ts {
            Some(ts) => req.from.is_none_or(|from| ts >= from) && req.to.is_none_or(|to| ts <= to),
            None => !windowed,
        }).collect()
    }

    pub fn page(&self, req: &Request) -> Value {
        let page_chars = req.page_chars.clamp(1, MAX_PAGE);
        let inside = self.inside(req);
        let from = req.at.unwrap_or(0);
        let query = req.query.as_deref().map(str::trim).filter(|q| !q.is_empty());
        let file = req.file.as_deref().map(str::trim).filter(|f| !f.is_empty());
        let mut out = match (query, req.view) {
            _ if file.is_some() => self.file_history(file.unwrap_or_default(), &inside, page_chars),
            (Some(query), _) => self.search(query, &inside, from, page_chars),
            (None, View::Index) => self.index(&inside, from, page_chars, &req.kinds),
            (None, View::Text) => self.text(&inside, req, page_chars),
        };
        out["state"] = json!(if self.entries.is_empty() { "empty" } else { "available" });
        out["times"] = json!("UTC");
        out["entries"] = json!(self.entries.len());
        if req.from.is_some() || req.to.is_some() {
            out["window"] = json!({"fromTs": req.from.map(iso), "toTs": req.to.map(iso), "entries": inside.len()});
        }
        // Where the session worked, once: on the first page of an index or a search.
        if req.at.is_none() && (query.is_some() || req.view == View::Index) { out["session"] = self.facts(); }
        out
    }

    fn facts(&self) -> Value {
        let times: Vec<u64> = self.entries.iter().filter_map(|e| e.ts).collect();
        let dirs: Vec<Value> = self.dirs.iter().filter(|d| d.started || d.created || d.commits + d.edits > 0).map(|d| json!({
            "dir": d.path, "branch": d.branch, "started": d.started, "createdByThisSession": d.created,
            "commands": d.commands, "edits": d.edits, "commits": d.commits, "firstTs": d.first.map(iso), "lastTs": d.last.map(iso),
        })).collect();
        let away = self.dirs.iter().filter(|d| !d.started && (d.created || d.commits + d.edits > 0)).max_by_key(|d| d.commits * 1000 + d.edits);
        let note = away.map(|d| format!(
            "This session worked outside the folder it started in: {}{}. Ask git about that folder and that branch for its commits and state; the folder it started in holds other work too.",
            d.path, d.branch.as_ref().map(|b| format!(" (branch {b})")).unwrap_or_default()));
        json!({
            "firstTs": times.iter().min().copied().map(iso), "lastTs": times.iter().max().copied().map(iso),
            "prompts": self.entries.iter().filter(|e| e.kind == Kind::Prompt).count(),
            "workingDirectories": dirs, "note": note,
        })
    }

    /// The milestones, one row each; consecutive edits of one file are one row.
    fn index<'a>(&'a self, inside: &[usize], from: usize, page_chars: usize, kinds: &[String]) -> Value {
        // A run of edits with no other milestone between them is one row: (its first entry, the entries in it).
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        for &n in inside.iter().filter(|n| self.entries[**n].mark.is_some_and(|mark| if kinds.is_empty() { !ASKED_ONLY.contains(&mark) } else { kinds.iter().any(|k| k == mark) })) {
            match groups.last_mut() {
                Some((first, run)) if self.entries[n].kind == Kind::Edit && self.entries[*first].kind == Kind::Edit => run.push(n),
                _ => groups.push((n, vec![n])),
            }
        }
        let rows = groups.iter().filter(|(n, _)| *n >= from).map(|(n, run)| {
            let e = &self.entries[*n];
            let mark = e.mark.unwrap_or("entry");
            let mut files: Vec<&str> = Vec::new();
            for m in run { if !files.contains(&self.entries[*m].head.as_str()) { files.push(&self.entries[*m].head); } }
            let text = match (run.len(), files.len()) {
                (1, _) => one_line(&e.head, if e.kind == Kind::Prompt { HEAD_CHARS } else { ROW_CHARS }),
                (count, 1) => format!("{} ×{count}", e.head),
                (count, many) => {
                    // The folder is said once when every file is in the same one.
                    let split = |head: &'a str| head.rsplit_once(" @").map_or((head, ""), |(file, dir)| (file, dir));
                    let folder = split(files[0]).1;
                    let shared = !folder.is_empty() && files.iter().all(|f| split(f).1 == folder);
                    let names: Vec<&str> = files.iter().take(4).map(|f| if shared { split(f).0 } else { *f }).collect();
                    format!("{count} edits in {many} files: {}{}{}", names.join(", "), if many > 4 { format!(" +{}", many - 4) } else { String::new() }, if shared { format!(" @{folder}") } else { String::new() })
                }
            };
            (*n, format!("#{n} {} {mark} {text}", stamp(e.ts)))
        });
        let (rows, next) = fill(rows, page_chars);
        json!({"view": "index", "rows": rows, "next": next, "eof": next.is_none(),
            "note": "Milestones only. Each row: #entry, time, kind, text. A result or fail row quotes the line the command printed: it is not a verdict of mine. Read around a row with view=text and at=<entry>; find anything else with query."})
    }

    /// The entries holding every word of `query` (case-insensitive) in their head or body.
    fn search(&self, query: &str, inside: &[usize], from: usize, page_chars: usize) -> Value {
        let terms: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut matches = 0usize;
        let mut hits = Vec::new();
        for &n in inside {
            let e = &self.entries[n];
            let (head, body) = (e.head.to_lowercase(), e.body.to_lowercase());
            if !terms.iter().all(|t| head.contains(t) || body.contains(t)) { continue; }
            matches += 1;
            if n < from { continue; }
            let mut row = self.row(n, e.kind.name());
            // Show the place a word was found when the head does not show it.
            if let Some(at) = terms.iter().filter(|t| !head.contains(t.as_str())).find_map(|t| body.find(t.as_str())) {
                let start = body.floor_char_boundary(at.saturating_sub(100));
                let end = body.ceil_char_boundary((at + 100).min(body.len()));
                // Offsets come from the lowercased body; the original is used only when lowercasing kept its length.
                let source = if e.body.len() == body.len() { &e.body } else { &body };
                row.push_str(&format!(" | …{}…", one_line(&source[source.floor_char_boundary(start)..source.ceil_char_boundary(end)], 180)));
            }
            hits.push((n, row));
        }
        let (rows, next) = fill(hits.into_iter(), page_chars);
        json!({"view": "search", "query": query, "matches": matches, "rows": rows, "next": next, "eof": next.is_none()})
    }

    /// One entry as text: its row and `body_chars` of its body from character `skip`. `whole`: it is the entry the
    /// reading asked for, so what is left of it can be continued; the second value is the character to go on from.
    fn render(&self, n: usize, skip: usize, body_chars: usize, whole: bool) -> (String, Option<usize>) {
        let e = &self.entries[n];
        let mut out = self.row(n, e.kind.name());
        let mut more = None;
        if !e.body.is_empty() {
            let total = e.body.chars().count();
            let skip = skip.min(total);
            if skip > 0 { out.push_str(&format!(" (continued from character {skip})")); }
            out.push('\n');
            out.extend(e.body.chars().skip(skip).take(body_chars));
            let shown = (skip + body_chars).min(total);
            if shown < total && whole {
                more = Some(shown);
                out.push_str(&format!("\n[… {} more characters; continue with at={n} and atChar={shown}]", total - shown));
            } else if shown < total {
                out.push_str(&format!("\n[… {} more characters; read it whole with at={n}]", total - shown));
            }
        }
        out.push('\n');
        (out, more)
    }

    /// The history of one file (S8): its edits oldest first, each with what it changed (the content written, or the text
    /// before and after) and the words the agent wrote just before it, which say why. What no other reader of the folder
    /// has: the file as it is shows the result, this shows how it got there. Over the page, the newest edits keep their
    /// change and the oldest keep only their line.
    fn file_history(&self, file: &str, inside: &[usize], page_chars: usize) -> Value {
        let want = file.replace('\\', "/").to_lowercase();
        let want = want.trim_start_matches("./");
        let names = |head: &str| {
            let path = head.split(" @").next().unwrap_or(head).replace('\\', "/").to_lowercase();
            path == want || path.ends_with(&format!("/{want}"))
        };
        let mut edits: Vec<(usize, Option<usize>)> = Vec::new();
        let mut said: Option<usize> = None;
        for &n in inside {
            match self.entries[n].kind {
                Kind::Say => said = Some(n),
                Kind::Edit if names(&self.entries[n].head) => edits.push((n, said.take())),
                _ => {}
            }
        }
        let clip = |text: &str, max: usize| if text.chars().count() <= max { text.to_owned() } else { format!("{}…", text.chars().take(max - 1).collect::<String>()) };
        let mut parts: Vec<String> = Vec::new();
        let mut used = 0usize;
        for &(n, why) in edits.iter().rev() {
            let line = format!("{}\n", self.row(n, "edit"));
            let why = why.map(|s| { let e = &self.entries[s]; format!("  before it, the agent said: {}\n", clip(if e.body.is_empty() { &e.head } else { &e.body }, FILE_WHY_CHARS)) }).unwrap_or_default();
            let body = &self.entries[n].body;
            let whole = format!("{line}{why}{}\n", clip(body, FILE_EDIT_CHARS));
            let part = if used + whole.chars().count() <= page_chars { whole } else { line };
            if !parts.is_empty() && used + part.chars().count() > page_chars { break; }
            used += part.chars().count();
            parts.push(part);
        }
        parts.reverse();
        json!({"view": "file", "file": file, "edits": edits.len(), "shown": parts.len(), "content": parts.concat()})
    }

    /// The entries themselves, forward from `at` or back from the end (`tail`). The entry `at` names is shown whole:
    /// when it is longer than the page, `nextChar` says where the next page goes on inside it (`at_char`). The others
    /// keep the start of a long body.
    fn text(&self, inside: &[usize], req: &Request, page_chars: usize) -> Value {
        let order: Vec<usize> = inside.iter().copied().filter(|n| req.at.is_none_or(|at| *n >= at)).collect();
        let cap = |n: usize| if req.at == Some(n) { page_chars } else { BODY_CHARS.min(page_chars) };
        let mut parts: Vec<String> = Vec::new();
        let mut used = 0usize;
        if req.tail {
            let mut start = order.len();
            for (i, &n) in order.iter().enumerate().rev() {
                let (part, _) = self.render(n, 0, cap(n), false);
                let len = part.chars().count();
                if !parts.is_empty() && used + len > page_chars { break; }
                used += len;
                parts.push(part);
                start = i;
            }
            parts.reverse();
            return json!({"view": "text", "content": parts.concat(), "next": Value::Null, "eof": true, "skippedEntries": start});
        }
        let (mut next, mut next_char) = (None, None);
        for &n in &order {
            let whole = req.at == Some(n);
            let (part, more) = self.render(n, if whole { req.at_char.unwrap_or(0) } else { 0 }, cap(n), whole);
            let len = part.chars().count();
            if !parts.is_empty() && used + len > page_chars { next = Some(n); break; }
            used += len;
            parts.push(part);
            // The entry asked for did not fit: the next page goes on inside it.
            if more.is_some() { next = Some(n); next_char = more; break; }
        }
        json!({"view": "text", "content": parts.concat(), "next": next, "nextChar": next_char, "eof": next.is_none()})
    }
}

/// Rows until the page is full (always at least one), and the entry the next page starts at.
fn fill(rows: impl Iterator<Item = (usize, String)>, page_chars: usize) -> (Vec<String>, Option<usize>) {
    let (mut out, mut used) = (Vec::new(), 0usize);
    for (n, row) in rows {
        let len = row.chars().count() + 1;
        if !out.is_empty() && used + len > page_chars { return (out, Some(n)); }
        used += len;
        out.push(row);
    }
    (out, None)
}

#[cfg(test)]
mod tests;
