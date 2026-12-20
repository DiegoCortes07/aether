//! What is needed to continue a session an agent CLI keeps in its own store (the `resume_agent` tool): the folder it
//! worked in, the permission mode it ran with, its title, and whether a process still has it open. Read-only, and read
//! from the session's own record, never from what a model says about it.
use serde::Deserialize;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// What a transcript says of the session it holds. `None` is "it does not say".
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The folder it was opened in, and the one it was in at its last record.
    pub opened: Option<String>,
    pub last: Option<String>,
    /// The mode it last ran with, as `terminal::protocol::permission_flags` takes it.
    pub permissions: Option<String>,
    /// What it says of its mode when that is not one its program can be started with.
    pub unknown_mode: Option<String>,
    pub title: Option<String>,
    /// It holds at least one message: an empty session is nothing a CLI can continue.
    pub has_messages: bool,
    /// It is another session's sub-agent.
    pub subagent: bool,
}

impl Facts {
    fn saw_folder(&mut self, cwd: Option<String>) {
        let Some(cwd) = cwd.filter(|c| !c.trim().is_empty()) else { return };
        if self.opened.is_none() { self.opened = Some(cwd.clone()); }
        self.last = Some(cwd);
    }

    fn saw_mode(&mut self, known: Option<String>, raw: String) {
        self.unknown_mode = known.is_none().then_some(raw);
        self.permissions = known;
    }
}

#[derive(Deserialize)]
struct ClaudeLine {
    #[serde(rename = "type", default)]
    kind: String,
    cwd: Option<String>,
    #[serde(rename = "permissionMode")]
    mode: Option<String>,
    #[serde(rename = "aiTitle")]
    title: Option<String>,
    #[serde(rename = "customTitle")]
    named: Option<String>,
}

#[derive(Deserialize)]
struct CodexLine {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    payload: serde_json::Value,
}

/// Claude Code's own names; `default` is how it records the mode its flag calls `manual`.
fn claude_mode(mode: &str) -> Option<String> {
    let mode = if mode == "default" { "manual" } else { mode };
    crate::terminal::protocol::permission_flags("claude", mode).ok().map(|_| mode.to_owned())
}

/// `<approval>/<sandbox>`, when Codex still takes both. The older policies (`untrusted`) asked for more than any it takes now.
fn codex_mode(approval: &str, sandbox: &str) -> Option<String> {
    let mode = format!("{approval}/{sandbox}");
    crate::terminal::protocol::permission_flags("codex", &mode).ok().map(|_| mode)
}

/// Reads a Claude Code or Codex transcript whole, line by line. A line that is not a record (the last one may still be
/// being written) is skipped.
pub fn read_facts(program: &str, path: &Path) -> std::io::Result<Facts> {
    let mut facts = Facts::default();
    let mut reader = BufReader::new(fs::File::open(path)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 { return Ok(facts); }
        if program == "codex" { codex_line(&line, &mut facts) } else { claude_line(&line, &mut facts) }
    }
}

fn claude_line(line: &[u8], facts: &mut Facts) {
    let Ok(record) = serde_json::from_slice::<ClaudeLine>(line) else { return };
    facts.has_messages |= matches!(record.kind.as_str(), "user" | "assistant");
    facts.saw_folder(record.cwd);
    if let Some(mode) = record.mode { facts.saw_mode(claude_mode(&mode), mode); }
    // A name the user gave stays over the ones Claude Code writes by itself.
    if record.named.is_some() { facts.title = record.named; } else if record.kind == "ai-title" && record.title.is_some() { facts.title = record.title; }
}

fn codex_line(line: &[u8], facts: &mut Facts) {
    // Only two kinds of record matter; the others hold the whole conversation.
    let head = &line[..line.len().min(400)];
    let names = |kind: &[u8]| head.windows(kind.len()).any(|w| w == kind);
    if !names(b"session_meta") && !names(b"turn_context") && !names(b"response_item") { return; }
    let Ok(record) = serde_json::from_slice::<CodexLine>(line) else { return };
    let text = |pointer: &str| record.payload.pointer(pointer).and_then(|v| v.as_str()).map(str::to_owned);
    match record.kind.as_str() {
        "session_meta" => {
            facts.saw_folder(text("/cwd"));
            facts.subagent |= record.payload.pointer("/source/subagent").is_some();
        }
        "turn_context" => {
            facts.saw_folder(text("/cwd"));
            // A policy written in another shape is one not known: the one before it no longer holds.
            let said = |key: &str, text: Option<String>| text.or_else(|| record.payload.get(key).filter(|v| !v.is_null()).map(|_| "?".to_owned()));
            let (approval, sandbox) = (said("approval_policy", text("/approval_policy")), said("sandbox_policy", text("/sandbox_policy/type")));
            if approval.is_some() || sandbox.is_some() {
                let (approval, sandbox) = (approval.unwrap_or_else(|| "?".into()), sandbox.unwrap_or_else(|| "?".into()));
                facts.saw_mode(codex_mode(&approval, &sandbox), format!("{approval}/{sandbox}"));
            }
        }
        "response_item" => facts.has_messages = true,
        _ => {}
    }
}

/// The checkout `folder` belongs to: the nearest folder with a `.git` (a folder, or a worktree's file).
fn checkout(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find(|p| p.join(".git").exists()).map(Path::to_path_buf)
}

/// The folder a session is continued in, and the one it had left for when that is not where it last worked.
#[derive(Debug, PartialEq, Eq)]
pub struct Place { pub folder: String, pub gone: Option<String> }

/// Where the session really worked. It was opened in one folder, and its last one may be a subfolder of it (the shell
/// moved: it continues where it was opened) or another checkout, such as a worktree (it continues in that one, at its
/// root). When the checkout it worked in is gone it continues where it was opened, which `Place::gone` says.
pub fn place(opened: Option<&str>, last: Option<&str>) -> Option<Place> {
    let same = |a: &Path, b: &Path| crate::assistant::norm(&a.to_string_lossy()) == crate::assistant::norm(&b.to_string_lossy());
    let opened = opened.or(last)?;
    let last = last.unwrap_or(opened);
    let (from, to) = (Path::new(opened), Path::new(last));
    let within = |inner: &Path, outer: &Path| inner.ancestors().any(|p| same(p, outer));
    let at = |folder: &str| Some(Place { folder: folder.to_owned(), gone: None });
    let (home, worked) = (checkout(from), checkout(to));
    if !to.is_dir() && !same(from, to) {
        // A folder removed inside a worktree that is still there leaves the worktree. Any other checkout found above it
        // only encloses a worktree that is gone: the session did not work there.
        return match worked {
            Some(b) if !home.is_some_and(|a| same(&a, &b)) && !within(from, &b) => at(&b.to_string_lossy()),
            _ => Some(Place { folder: opened.to_owned(), gone: Some(last.to_owned()) }),
        };
    }
    match (home, worked) {
        (Some(a), Some(b)) if same(&a, &b) => at(opened),
        (_, Some(b)) => at(&b.to_string_lossy()),
        (_, None) if within(to, from) => at(opened),
        _ => at(last),
    }
}

/// Whether a process has the session open, as far as this machine can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open { Yes(String), No, Unknown }

/// Where the evidence that a session is open is looked for, kept with the request so it is looked for again at the yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lock {
    ClaudeRegistry { registry: PathBuf, id: String },
    Rollout(PathBuf),
    /// The program leaves nothing to look at.
    Nothing,
}

impl Lock {
    pub fn open(&self) -> Open {
        match self {
            Self::ClaudeRegistry { registry, id } => claude_open(registry, id),
            Self::Rollout(path) => held_open(path),
            Self::Nothing => Open::Unknown,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeProcess { pid: u32, session_id: String, #[serde(default)] proc_start: Option<String> }

/// Claude Code writes `sessions/<pid>.json` beside its `projects` while a session is open. A file left by a crash or a
/// power cut names a process that is gone, or whose number another program took: its start time tells them apart. One
/// that cannot be read (it may be being written) could name this session, so then nothing is known.
pub fn claude_open(registry: &Path, id: &str) -> Open {
    let Ok(files) = fs::read_dir(registry) else { return Open::Unknown };
    let mut unread = false;
    for file in files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")) {
        let Some(process) = fs::read(file.path()).ok().and_then(|raw| serde_json::from_slice::<ClaudeProcess>(&raw).ok()) else { unread = true; continue };
        if process.session_id.eq_ignore_ascii_case(id) && process_is(process.pid, process.proc_start.as_deref()) {
            return Open::Yes(format!("la tiene abierta otro Claude Code (proceso {})", process.pid));
        }
    }
    if unread { Open::Unknown } else { Open::No }
}

/// Whether `pid` runs and is the process that started at `started` (as Claude Code writes it: Windows' creation time).
/// Without a start to compare, a running process counts as the one named.
#[cfg(windows)]
fn process_is(pid: u32, started: Option<&str>) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let zero = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    let mut code = 0u32;
    // SAFETY: the handle is checked before use and closed once; every out pointer is a live local.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        // One it may not look into (another user's, or elevated) does run.
        if process.is_null() { return GetLastError() == ERROR_ACCESS_DENIED; }
        let known = GetExitCodeProcess(process, &mut code) != 0 && GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(process);
        if !known || code != STILL_ACTIVE as u32 { return false; }
    }
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    started.and_then(|s| s.parse::<u64>().ok()).is_none_or(|s| s == created)
}

/// Whether `pid` runs and, where `/proc` says what it runs, is Claude Code.
#[cfg(unix)]
fn process_is(pid: u32, _started: Option<&str>) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists.
    let runs = pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM));
    runs && fs::read(format!("/proc/{pid}/cmdline")).map_or(true, |line| String::from_utf8_lossy(&line).contains("claude"))
}

/// Codex holds its rollout open for as long as the session lives. Windows refuses to open it alone meanwhile; a reader
/// (Radar's own feed among them) holds it only for an instant, so it is asked a few times.
#[cfg(windows)]
pub fn held_open(path: &Path) -> Open {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARING_VIOLATION: i32 = 32;
    for _ in 0..8 {
        match fs::OpenOptions::new().read(true).share_mode(0).open(path) {
            Ok(_) => return Open::No,
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => std::thread::sleep(std::time::Duration::from_millis(60)),
            Err(_) => return Open::Unknown,
        }
    }
    Open::Yes("la tiene abierta otro proceso de Codex".into())
}

/// Nothing says it here: a file can be opened by several processes.
#[cfg(unix)]
pub fn held_open(_path: &Path) -> Open { Open::Unknown }

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("aether-saved-session-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn folder(&self, path: &str) -> String {
            let dir = path.split('/').fold(self.0.clone(), |p, part| p.join(part));
            fs::create_dir_all(&dir).unwrap();
            dir.to_string_lossy().into_owned()
        }
        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, text).unwrap();
            path
        }
    }
    impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn claude_facts_keep_the_first_and_last_folder_and_the_last_mode() {
        let d = Dir::new();
        let path = d.file("s.jsonl", concat!(
            r#"{"type":"permission-mode","permissionMode":"default"}"#, "\n",
            r#"{"type":"user","cwd":"C:\\w\\app","permissionMode":"acceptEdits","message":{"content":"\"cwd\":\"C:\\\\otro\""}}"#, "\n",
            r#"{"type":"ai-title","aiTitle":"Arregla el login"}"#, "\n",
            r#"{"type":"assistant","cwd":"C:\\w\\app\\web"}"#, "\n",
            r#"{"type":"permission-mode","permissionMode":"bypassPermissions"}"#, "\n",
            r#"{"type":"user","cwd":"C:\\w\\sin-termin"#));
        let facts = read_facts("claude", &path).unwrap();
        assert_eq!(facts, Facts {
            opened: Some("C:\\w\\app".into()), last: Some("C:\\w\\app\\web".into()), permissions: Some("bypassPermissions".into()),
            unknown_mode: None, title: Some("Arregla el login".into()), has_messages: true, subagent: false,
        });
    }

    #[test]
    fn the_mode_claude_records_as_default_is_the_flag_manual_and_an_unknown_one_is_said() {
        let d = Dir::new();
        let facts = |mode: &str| read_facts("claude", &d.file("s.jsonl", &format!("{{\"type\":\"user\",\"permissionMode\":\"{mode}\"}}\n"))).unwrap();
        assert_eq!(facts("default").permissions.as_deref(), Some("manual"));
        let odd = facts("--dangerously-skip-permissions");
        assert_eq!((odd.permissions, odd.unknown_mode.as_deref()), (None, Some("--dangerously-skip-permissions")));
        assert!(!read_facts("claude", &d.file("e.jsonl", "{\"type\":\"mode\"}\n")).unwrap().has_messages);
    }

    #[test]
    fn codex_facts_come_from_its_meta_and_its_last_turn() {
        let d = Dir::new();
        let turn = |approval: &str, sandbox: &str| format!(r#"{{"type":"turn_context","payload":{{"cwd":"C:\\w\\tree","approval_policy":"{approval}","sandbox_policy":{{"type":"{sandbox}"}}}}}}"#);
        let text = [r#"{"type":"session_meta","payload":{"cwd":"C:\\w\\app","source":"cli"}}"#.to_owned(), turn("never", "danger-full-access"),
            r#"{"type":"response_item","payload":{"type":"message"}}"#.to_owned(), turn("untrusted", "workspace-write")].join("\n");
        let facts = read_facts("codex", &d.file("r.jsonl", &text)).unwrap();
        assert!(facts.has_messages && !facts.subagent);
        assert_eq!((facts.opened.as_deref(), facts.last.as_deref(), facts.permissions.as_deref()), (Some("C:\\w\\app"), Some("C:\\w\\tree"), None));
        assert_eq!(facts.unknown_mode.as_deref(), Some("untrusted/workspace-write"), "the last turn's, which Codex no longer takes");
        // A policy written as an object does not leave the wider one before it standing.
        let granular = r#"{"type":"turn_context","payload":{"approval_policy":{"granular":{}},"sandbox_policy":{"type":"read-only"}}}"#;
        let facts = read_facts("codex", &d.file("g.jsonl", &[turn("never", "danger-full-access"), granular.to_owned()].join("\n"))).unwrap();
        assert_eq!((facts.permissions, facts.unknown_mode.as_deref()), (None, Some("?/read-only")));
        let facts = read_facts("codex", &d.file("k.jsonl", &turn("on-request", "read-only"))).unwrap();
        assert_eq!(facts.permissions.as_deref(), Some("on-request/read-only"));
        let sub = r#"{"type":"session_meta","payload":{"cwd":"C:\\w","source":{"subagent":{"thread_spawn":{}}}}}"#;
        assert!(read_facts("codex", &d.file("sub.jsonl", sub)).unwrap().subagent);
    }

    #[test]
    fn a_session_continues_in_the_checkout_it_worked_in() {
        let d = Dir::new();
        let (repo, web) = (d.folder("repo"), d.folder("repo/web"));
        d.folder("repo/.git");
        let (tree, deep) = (d.folder("repo-worktrees/fix"), d.folder("repo-worktrees/fix/src"));
        d.file("repo-worktrees/fix/.git", "gitdir: x");
        let nested = d.folder("repo/.claude/worktrees/n");
        d.file("repo/.claude/worktrees/n/.git", "gitdir: x");
        let folder = |opened: &str, last: &str| place(Some(opened), Some(last)).unwrap();
        let at = |folder: &str| Place { folder: folder.into(), gone: None };
        assert_eq!(folder(&repo, &repo), at(&repo));
        assert_eq!(folder(&repo, &web), at(&repo), "the shell moved inside the same checkout");
        assert_eq!(folder(&web, &repo), at(&web), "opened in a subfolder on purpose");
        assert_eq!(folder(&repo, &deep), at(&tree), "its worktree, at its root");
        assert_eq!(folder(&repo, &nested), at(&nested), "a worktree kept inside the repository");
        // The worktree was removed: back to where it was opened, and it says so.
        let gone = d.0.join("repo-worktrees").join("gone").to_string_lossy().into_owned();
        assert_eq!(folder(&repo, &gone), Place { folder: repo.clone(), gone: Some(gone) });
        // The same for one kept inside the repository, and for one enclosed by a repository the session never worked in.
        let inner = Path::new(&repo).join(".claude").join("worktrees").join("gone").to_string_lossy().into_owned();
        assert_eq!(folder(&repo, &inner), Place { folder: repo.clone(), gone: Some(inner) });
        let outer = d.folder("repo/vendor/lib");
        d.folder("repo/vendor/lib/.git");
        let enclosed = Path::new(&repo).join("vendor").join("gone").to_string_lossy().into_owned();
        assert_eq!(folder(&outer, &enclosed), Place { folder: outer.clone(), gone: Some(enclosed) });
        // A folder removed inside a worktree that is still there: the worktree.
        assert_eq!(folder(&repo, &Path::new(&tree).join("old").to_string_lossy()), at(&tree));
        // No checkout at all.
        let (plain, sub, other) = (d.folder("plain"), d.folder("plain/sub"), d.folder("other"));
        assert_eq!(folder(&plain, &sub), at(&plain));
        assert_eq!(folder(&plain, &other), at(&other));
        assert_eq!(place(None, None), None);
    }

    #[test]
    fn claude_is_open_only_while_the_very_process_that_wrote_the_file_runs() {
        let d = Dir::new();
        let registry = PathBuf::from(d.folder("sessions"));
        assert_eq!(claude_open(&d.0.join("none"), "s-1"), Open::Unknown, "a version that keeps no registry");
        let write = |pid: u32, id: &str, start: &str| { d.file("sessions/p.json", &format!(r#"{{"pid":{pid},"sessionId":"{id}"{start}}}"#)); };
        // This test process is alive; what it runs is only known to be Claude Code where `/proc` does not say otherwise.
        if cfg!(windows) {
            write(std::process::id(), "s-1", "");
            assert!(matches!(claude_open(&registry, "s-1"), Open::Yes(why) if why.contains(&std::process::id().to_string())));
            assert_eq!(claude_open(&registry, "s-2"), Open::No, "another session");
            // After a reboot another program has the number: it did not start when the file says.
            write(std::process::id(), "s-1", r#","procStart":"12345""#);
        } else {
            write(u32::MAX, "s-1", "");
        }
        assert_eq!(claude_open(&registry, "s-1"), Open::No);
    }

    #[cfg(windows)]
    #[test]
    fn a_rollout_is_held_while_its_writer_has_it_open() {
        let d = Dir::new();
        let path = d.file("rollout.jsonl", "{}\n");
        assert_eq!(held_open(&path), Open::No);
        let writer = fs::OpenOptions::new().append(true).open(&path).unwrap();
        assert!(matches!(held_open(&path), Open::Yes(_)));
        drop(writer);
        assert_eq!(held_open(&path), Open::No);
    }
}
