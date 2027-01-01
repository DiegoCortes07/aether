//! Bounded, fail-closed inspection of outgoing Git history before a push or Compute upload.
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::Path,
    rc::Rc,
};
use super::workspace::Runner;
use crate::assistant::policy::{content_danger, Danger};

const ERROR: &str = "no se pudo comprobar de forma segura todo el historial; no se subió nada";
const SECRET: &str = "el historial contiene posibles credenciales o rutas sensibles; no se subió nada";
const MAX_OBJECTS: usize = 512;
const MAX_COMMITS: usize = 256;
/// A send to the VM carries a whole branch, with everything merged into it, and nobody reads it commit by commit.
pub(super) const COMPUTE_COMMITS: usize = 1024;
/// What one Git call may answer; all those of an outgoing inspection may add up to `MAX_TOTAL`.
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL: usize = 2 * MAX_BYTES;
const MORE_PREFIXES: [(&str, usize); 3] = [("npm_", 36), ("GOCSPX-", 28), ("glsa_", 32)];
const PRIVATE_KEY_RULE: &str = "private-key-pem";
/// How a private key starts in base64. Neither public keys nor certificates start like this. In a text it only says
/// where to look, since `opens_private_key` reads the bytes; in a binary it is all there is, so it has to be too long to
/// come up by chance. A backslash is part of it because JSON may write one before a slash.
const KEY_START: &str = concat!(
    // DER, one form for each way of writing its length: a sequence that opens with version 0 or 1 (PKCS#1, PKCS#8, SEC1)
    // or with the algorithm that locks it.
    "(M[A-H].CAQ[A-H]|MI[GH].AgE[AB]|MII[A-Za-z]..IBA[ADQT]|M[A-H].w..Y[JK]KoZIhvcNAQ[Uw]",
    "|MI[GH].M[A-P].GC(SqGSIb3DQEF|iqGSIb3DQEM)|MII[A-Za-z].[DTjz][A-D].Bg(kqhkiG9w0BBQ|oqhkiG9w0BDA)",
    // The magic of OpenSSH.
    "|b3BlbnNzaC1rZXktdjE)[A-Za-z0-9+/\\]{8}",
    // An old PEM locked with a password: the field that names its cipher.
    "|DEK-Info:[^,]*,[0-9A-Fa-f]{16}"
);
/// The same for the packet of OpenPGP. It is too short to prove anything by itself: a picture inside a PDF, which is also
/// base64, may open like this by chance. Not after a dash: that is where the hashes of a lock file are.
const PGP_KEY_START: &str = concat!(
    "(^|[^A-Za-z0-9+/-])((l[Q-Za-f]|x[cd])[A-Za-z0-9+/]{2}B[A-Za-v]",
    "|(l[A-P]|x[Q-Zab])[A-Za-z0-9+/][EFG])[A-Za-z0-9+/\\]{40}"
);

/// Structured, actionable failure from inspecting outgoing commits.
/// Never carries matched secret content — only commit SHAs, file paths, line numbers, limits, and rule names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OutgoingFailure {
    TooManyCommits { limit: usize },
    OutputLimitExceeded { step: &'static str, bytes: usize },
    ShallowRepository,
    SensitivePath { commit: String, path: String },
    /// `line` counts from 1 in the file as the commit leaves it; a binary file has none.
    SecretMatch { commit: String, path: String, line: Option<usize>, rule: &'static str },
    SecretInMessage { commit: String, rule: &'static str },
    InspectionFailed { step: &'static str },
}

impl OutgoingFailure {
    /// Actionable Spanish diagnostic for Compute pack/upload flows.
    pub(crate) fn compute_message(&self, has_base: bool) -> String {
        match self {
            Self::TooManyCommits { limit } if has_base => format!(
                "hay más de {limit} commits sin sincronizar en la VM (límite: {limit}); actualiza el mirror o sincroniza un punto intermedio"
            ),
            Self::TooManyCommits { limit } => format!(
                "la máquina no tiene una base conocida de este proyecto y el historial supera {limit} commits (límite: {limit}); actualiza el mirror en la VM"
            ),
            Self::OutputLimitExceeded { step, bytes } => format!(
                "la inspección de seguridad ({step}) superó el límite de salida ({bytes} bytes)"
            ),
            Self::ShallowRepository => {
                "el repositorio local es un clon superficial (shallow); ejecuta git fetch --unshallow antes de enviarlo".into()
            }
            Self::SensitivePath { commit, path } => format!(
                "el commit {commit} incluye una ruta sensible («{path}»); quítala del historial antes de enviarlo"
            ),
            Self::SecretMatch { commit, path, line, rule } => format!(
                "el commit {commit} contiene un posible secreto en «{path}» ({}regla: {rule}); revísalo o quítalo del historial",
                line_label(*line)
            ),
            Self::SecretInMessage { commit, rule } => format!(
                "el mensaje del commit {commit} coincide con un patrón de secreto (regla: {rule}); reescríbelo antes de enviarlo"
            ),
            Self::InspectionFailed { step } => format!(
                "no se pudo completar la inspección de seguridad de Git ({step})"
            ),
        }
    }

    /// Actionable Spanish diagnostic for `git_tools::publish` (GitHub push).
    /// Preserves the "credenciales o rutas sensibles" wording for credential/path blocks.
    pub(crate) fn publish_message(&self) -> String {
        match self {
            Self::TooManyCommits { limit } => format!(
                "hay más de {limit} commits sin subir; no pude revisarlos todos, súbelos desde tu terminal"
            ),
            Self::OutputLimitExceeded { step, bytes } => format!(
                "la inspección de seguridad ({step}) superó el límite de salida ({bytes} bytes); no subí nada: súbelos desde tu terminal"
            ),
            Self::ShallowRepository => {
                "este repositorio es un clon superficial (shallow); ejecuta git fetch --unshallow antes de subirlo".into()
            }
            Self::SensitivePath { commit, path } => format!(
                "los commits que saldrían contienen posibles credenciales o rutas sensibles (ruta sensible «{path}» en el commit {commit}); no subí nada"
            ),
            Self::SecretMatch { commit, path, line, rule } => format!(
                "los commits que saldrían contienen posibles credenciales o rutas sensibles (regla {rule} en «{path}», {}commit {commit}); no subí nada",
                line_label(*line)
            ),
            Self::SecretInMessage { commit, rule } => format!(
                "los commits que saldrían contienen posibles credenciales o rutas sensibles (regla {rule} en el mensaje del commit {commit}); no subí nada"
            ),
            Self::InspectionFailed { step } => format!(
                "no pude revisar de forma segura los commits que saldrían (falló {step}); no subí nada: súbelos desde tu terminal"
            ),
        }
    }
}

impl fmt::Display for OutgoingFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.compute_message(true))
    }
}

fn line_label(line: Option<usize>) -> String {
    line.map_or_else(String::new, |n| format!("línea {n}, "))
}

fn git(runner: &dyn Runner, dir: &Path, args: &[&str], budget: &mut usize) -> Result<String, String> {
    let args = args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let (code, out) = runner.run("git", &args, dir).map_err(|_| ERROR.to_owned())?;
    if code != 0 || out.len() > 64 * 1024 { return Err(ERROR.into()); }
    *budget = budget.checked_add(out.len()).ok_or(ERROR)?;
    if *budget > MAX_BYTES { return Err(ERROR.into()); }
    Ok(out)
}

fn git_outgoing(
    runner: &dyn Runner,
    dir: &Path,
    step: &'static str,
    args: &[&str],
    budget: &mut usize,
) -> Result<String, OutgoingFailure> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let (code, out) = match runner.run_readonly_git_long(&owned, dir) {
        Ok(res) => res,
        Err(msg) if msg.contains("excedió el límite") => {
            return Err(OutgoingFailure::OutputLimitExceeded { step, bytes: MAX_BYTES });
        }
        Err(_) => return Err(OutgoingFailure::InspectionFailed { step }),
    };
    if code != 0 {
        return Err(OutgoingFailure::InspectionFailed { step });
    }
    if out.len() > MAX_BYTES {
        return Err(OutgoingFailure::OutputLimitExceeded { step, bytes: out.len() });
    }
    let next = budget.saturating_add(out.len());
    if next > MAX_TOTAL {
        return Err(OutgoingFailure::OutputLimitExceeded { step, bytes: next });
    }
    *budget = next;
    Ok(out)
}

fn oid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn short_oid(s: &str) -> String {
    s.chars().take(8).collect()
}

fn sensitive(path: &str) -> bool {
    path.split('/').any(|p| {
        let p = p.to_ascii_lowercase();
        p == ".env" || p.starts_with(".env.") || [".ssh", ".aws", ".gnupg", ".kube", ".azure", ".docker", ".npmrc", ".netrc", ".pypirc", "credentials.json", "auth.json", "id_rsa", "id_ed25519"].contains(&p.as_str())
            || [".pem", ".p12", ".pfx", ".key", ".keystore"].iter().any(|suffix| p.ends_with(suffix))
    })
}

pub(super) fn inspect(runner: &dyn Runner, dir: &Path) -> Result<(String, String), String> {
    let mut budget = 0;
    let head = git(runner, dir, &["rev-parse", "--verify", "HEAD^{commit}"], &mut budget)?;
    let head = head.trim();
    if !oid(head) { return Err(ERROR.into()); }
    let shallow = git(runner, dir, &["rev-parse", "--is-shallow-repository"], &mut budget)?;
    if shallow.trim() != "false" { return Err(ERROR.into()); }
    let branch = git(runner, dir, &["symbolic-ref", "--quiet", "--short", "HEAD"], &mut budget)?;
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') || branch.chars().any(|c| c.is_control() || c.is_whitespace() || c == ':') { return Err(ERROR.into()); }
    let commits = git(runner, dir, &["rev-list", "--max-count=257", head], &mut budget)?;
    let commits: Vec<_> = commits.lines().collect();
    if commits.is_empty() || commits.len() > MAX_COMMITS || commits.iter().any(|v| !oid(v)) || commits[0] != head { return Err(ERROR.into()); }
    for commit in &commits {
        let tree = git(runner, dir, &["ls-tree", "-r", "-z", "--full-tree", commit], &mut budget)?;
        if !tree.is_empty() && !tree.ends_with('\0') { return Err(ERROR.into()); }
        for entry in tree.split_terminator('\0') {
            let (header, path) = entry.split_once('\t').ok_or(ERROR)?;
            let parts: Vec<_> = header.split(' ').collect();
            if parts.len() != 3 || parts[1] != "blob" || !oid(parts[2]) || path.is_empty() { return Err(ERROR.into()); }
            if sensitive(path) { return Err(SECRET.into()); }
        }
    }
    let objects = git(runner, dir, &["rev-list", "--objects", "--no-object-names", head], &mut budget)?;
    let objects: Vec<_> = objects.lines().collect();
    if objects.is_empty() || objects.len() > MAX_OBJECTS || objects.iter().any(|v| !oid(v)) { return Err(ERROR.into()); }
    check_objects(runner, dir, &objects, &mut budget)?;
    Ok((head.to_owned(), branch.to_owned()))
}

/// Every commit message and blob among `objects` is free of credentials (trees carry only names, checked apart).
fn check_objects(runner: &dyn Runner, dir: &Path, objects: &[&str], budget: &mut usize) -> Result<(), String> {
    for object in objects {
        let kind = git(runner, dir, &["cat-file", "-t", object], budget)?;
        match kind.trim() {
            "tree" => {},
            "commit" | "blob" => {
                let content = git(runner, dir, &["cat-file", "-p", object], budget)?;
                // Tree/parent object IDs are not credentials; the policy deliberately masks hashes.
                let checked = if kind.trim() == "commit" {
                    let (headers, message) = content.split_once("\n\n").ok_or(ERROR)?;
                    format!("{}\n\n{}", headers.lines().filter(|line| !line.starts_with("tree ") && !line.starts_with("parent ")).collect::<Vec<_>>().join("\n"), message)
                } else { content };
                if matches!(content_danger(&checked), Danger::Deny(_)) { return Err(SECRET.into()); }
            }
            _ => return Err(ERROR.into()),
        }
    }
    Ok(())
}

/// Known credential formats as one extended regex for `git log -G/--grep`: the token prefixes `redact` masks (at the
/// start of a token, as long as `redact` requires), full 3-part JWTs, a few more token formats, private-key PEM and PGP
/// headers, and URLs that carry a password. Built at run time, so this source file never carries a line the scan would flag.
fn secret_pattern() -> String {
    let mut parts: Vec<String> = crate::assistant::SECRET_PREFIXES
        .iter()
        .filter(|(prefix, _)| *prefix != "eyJ")
        .chain(MORE_PREFIXES.iter())
        .map(|(prefix, min)| {
            format!(
                "(^|[^A-Za-z0-9_-]){prefix}[A-Za-z0-9_-]{{{}}}",
                min.saturating_sub(prefix.len()).max(1)
            )
        })
        .collect();
    // Full 3-part JWT (header.payload.signature), avoiding header-only fixtures like `eyJhbGciOiJIUzI1NiJ9`.
    parts.push("(^|[^A-Za-z0-9_-])eyJ[A-Za-z0-9_-]{8,}\\.eyJ[A-Za-z0-9_-]{8,}\\.[A-Za-z0-9_-]{16,}".to_owned());
    parts.push(format!("-----BEGIN [A-Z ]*{} KEY( BLOCK)?-----", "PRIVATE"));
    // An address with its user and password, not a template (`{}`, `$VAR`, `<pass>`).
    parts.push("[A-Za-z][A-Za-z0-9+.-]*://[^/ :@{}$<>]+:[^/ @{}$<>]{3,}@".to_owned());
    parts.join("|")
}

/// What an added line has to match to be read: a known credential, or how a private key starts. In a binary the match is
/// the verdict, so there it leaves out what only the bytes can confirm.
fn line_pattern(binary: bool) -> String {
    let proof = format!("{}|{KEY_START}", secret_pattern());
    if binary { proof } else { format!("{proof}|{PGP_KEY_START}") }
}

/// What a push of `tips` would send to a remote whose branches point at `known` (odd/tasks/aether-self-sufficient.md
/// S3): the commits reachable from the tips and from none of `known` (ids this clone lacks are ignored, so an empty or
/// unknown remote means the whole history). Fail closed: at most `MAX_COMMITS` leave; none adds or changes a sensitive
/// path (.env, keys, credential files); no added (`+`) line and no commit message carries a credential. The pattern
/// only says where to look: `finding` tells a credential from the text of code that detects them, quotes them in a
/// comment or makes them up in a test. The history cannot be edited, so a false alarm here would stop every later send.
/// Returns how many commits leave, or a user-facing Spanish refusal string.
pub(super) fn inspect_outgoing(runner: &dyn Runner, dir: &Path, tips: &[String], known: &[String]) -> Result<usize, String> {
    inspect_outgoing_detailed(runner, dir, tips, known).map_err(|err| err.publish_message())
}

/// Structured version of `inspect_outgoing` returning typed `OutgoingFailure` diagnostics.
fn inspect_outgoing_detailed(
    runner: &dyn Runner,
    dir: &Path,
    tips: &[String],
    known: &[String],
) -> Result<usize, OutgoingFailure> {
    inspect_up_to(MAX_COMMITS, runner, dir, tips, known)
}

/// The same inspection for what leaves for the VM, up to `COMPUTE_COMMITS`.
pub(super) fn inspect_for_compute(
    runner: &dyn Runner,
    dir: &Path,
    tips: &[String],
    known: &[String],
) -> Result<usize, OutgoingFailure> {
    inspect_up_to(COMPUTE_COMMITS, runner, dir, tips, known)
}

fn inspect_up_to(
    limit: usize,
    runner: &dyn Runner,
    dir: &Path,
    tips: &[String],
    known: &[String],
) -> Result<usize, OutgoingFailure> {
    let mut budget = 0usize;
    if tips.is_empty() || tips.iter().chain(known).any(|t| !oid(t)) {
        return Err(OutgoingFailure::InspectionFailed { step: "validate-refs" });
    }
    let shallow = git_outgoing(runner, dir, "shallow-check", &["rev-parse", "--is-shallow-repository"], &mut budget)?;
    match shallow.trim() {
        "false" => {}
        "true" => return Err(OutgoingFailure::ShallowRepository),
        _ => return Err(OutgoingFailure::InspectionFailed { step: "shallow-check" }),
    }
    let run = |step: &'static str, head: &[&str], budget: &mut usize| -> Result<String, OutgoingFailure> {
        let mut args: Vec<&str> = head.iter().copied().chain(["--ignore-missing"]).chain(tips.iter().map(String::as_str)).collect();
        if !known.is_empty() {
            args.push("--not");
            args.extend(known.iter().map(String::as_str));
        }
        git_outgoing(runner, dir, step, &args, budget)
    };
    let max_count = format!("--max-count={}", limit + 1);
    let commits_raw = run("rev-list", &["rev-list", &max_count], &mut budget)?;
    let commits: Vec<&str> = commits_raw.lines().filter(|l| !l.is_empty()).collect();
    if commits.len() > limit {
        return Err(OutgoingFailure::TooManyCommits { limit });
    }
    if commits.iter().any(|c| !oid(c)) {
        return Err(OutgoingFailure::InspectionFailed { step: "rev-list" });
    }
    if commits.is_empty() {
        return Ok(0);
    }

    // -m: a merge lists its paths against each parent; deleted paths carry no content and are not checked.
    let paths = run(
        "name-only",
        &["-c", "core.quotepath=false", "log", "--format=COMMIT:%H", "--name-only", "-z", "-m", "--no-renames", "--diff-filter=d"],
        &mut budget,
    )?;
    check_sensitive_paths(&paths, commits[0])?;

    // A header without its key may leave, so a key is also looked for by how it starts: it may come in a later commit.
    let lines_arg = format!("-G{}", line_pattern(false));
    let hits = run("secret-scan", &["log", "--format=%H", "--text", "-m", "--no-ext-diff", "--no-textconv", &lines_arg], &mut budget)?;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for line in hits.lines() {
        let sha = line.trim();
        if oid(sha) && seen.insert(sha.to_owned()) {
            candidates.push(sha.to_owned());
        }
    }
    let mut blob_cache: HashMap<(String, String), Rc<str>> = HashMap::new();
    for commit in &candidates {
        inspect_commit_added_lines(runner, dir, commit, &lines_arg, &mut budget, &mut blob_cache)?;
    }

    let message_arg = format!("--grep={}", secret_pattern());
    let msg_hits = run("message-scan", &["log", "--format=%H", "-E", &message_arg], &mut budget)?;
    for commit in msg_hits.lines().map(str::trim).filter(|l| oid(l)) {
        // A message that cannot be read is not known to be clean.
        let rule = match git_outgoing(runner, dir, "message-inspect", &["log", "-1", "--format=%B", commit], &mut budget) {
            Ok(message) => message_finding(&message),
            Err(_) => Some("credential-pattern"),
        };
        if let Some(rule) = rule {
            return Err(OutgoingFailure::SecretInMessage { commit: short_oid(commit), rule });
        }
    }
    Ok(commits.len())
}

fn check_sensitive_paths(paths: &str, fallback_commit: &str) -> Result<(), OutgoingFailure> {
    let mut current_commit = fallback_commit;
    let mut after_commit = false;
    for raw in paths.split('\0') {
        let stripped = if after_commit {
            raw.strip_prefix("\r\n").or_else(|| raw.strip_prefix('\n')).unwrap_or(raw)
        } else {
            raw
        };
        after_commit = false;
        let candidate = stripped.trim_start_matches(['\r', '\n']);
        if let Some(sha) = candidate.strip_prefix("COMMIT:") {
            if oid(sha) {
                current_commit = sha;
                after_commit = true;
                continue;
            }
        }
        for p in stripped.split('\n') {
            let p = p.trim_end_matches('\r');
            if !p.is_empty() && sensitive(p) {
                return Err(OutgoingFailure::SensitivePath {
                    commit: short_oid(current_commit),
                    path: p.to_owned(),
                });
            }
        }
    }
    Ok(())
}

/// The files a commit leaves whose changes match a pattern, binary ones included.
fn matching_files(
    runner: &dyn Runner,
    dir: &Path,
    commit: &str,
    lines_arg: &str,
    budget: &mut usize,
) -> Result<Vec<String>, OutgoingFailure> {
    let listed = git_outgoing(
        runner,
        dir,
        "secret-files",
        &[
            "-c", "core.quotepath=false", "log", "-1", "--format=", "--name-only", "-z",
            "-m", "--no-renames", "--diff-filter=d", "--text", lines_arg, commit,
        ],
        budget,
    )?;
    let mut files: Vec<String> = Vec::new();
    for entry in listed.split(['\0', '\n']) {
        let p = entry.trim_end_matches('\r');
        if !p.is_empty() && !files.iter().any(|existing| existing == p) {
            files.push(p.to_owned());
        }
    }
    Ok(files)
}

fn inspect_commit_added_lines(
    runner: &dyn Runner,
    dir: &Path,
    commit: &str,
    lines_arg: &str,
    budget: &mut usize,
    blob_cache: &mut HashMap<(String, String), Rc<str>>,
) -> Result<(), OutgoingFailure> {
    // First list non-deleted files matching `-G --text` so binary files carrying secrets cannot slip past
    // the text-only patch inspection (even in a mixed commit that also touches a test fixture).
    let matched_files = matching_files(runner, dir, commit, lines_arg, budget)?;
    if matched_files.is_empty() {
        // Every `-G` match in this commit belonged to deleted files (`D`).
        return Ok(());
    }

    let diff = git_outgoing(
        runner,
        dir,
        "secret-diff",
        &[
            "-c", "core.quotepath=false", "log", "-1", "--format=", "-p", "--unified=0",
            "-m", "--no-renames", "--no-ext-diff", "--no-textconv", lines_arg, commit,
        ],
        budget,
    )?;

    let mut inspected_text_paths: HashSet<String> = HashSet::new();
    let mut current_path: Option<String> = None;
    let mut is_new_file = false;
    let mut hunk_start: usize = 0;
    let mut next_line: usize = 0;
    let mut old_rem: usize = 0;
    let mut new_rem: usize = 0;
    let mut hunk_added: Vec<(usize, &str)> = Vec::new();

    for raw_line in diff.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if old_rem > 0 || new_rem > 0 {
            // Strictly inside a hunk body: never match diff headers (`diff --git`, `---`, `+++`, `@@`, `Binary files`).
            if let Some(added) = line.strip_prefix('+') {
                if new_rem > 0 {
                    new_rem -= 1;
                }
                if current_path.is_some() && hunk_start > 0 {
                    hunk_added.push((next_line, added));
                    next_line += 1;
                }
            } else if line.starts_with('-') {
                if old_rem > 0 {
                    old_rem -= 1;
                }
            } else if line.starts_with(' ') {
                old_rem = old_rem.saturating_sub(1);
                new_rem = new_rem.saturating_sub(1);
                if hunk_start > 0 {
                    next_line += 1;
                }
            } else if line.starts_with('\\') {
                // `\ No newline at end of file`: does not consume old_rem/new_rem.
            } else {
                return Err(OutgoingFailure::InspectionFailed { step: "secret-diff" });
            }
            continue;
        }
        if line.starts_with("diff --git ") {
            if let Some(path) = current_path.as_deref() {
                check_hunk_added(runner, dir, commit, path, is_new_file, hunk_start, &hunk_added, budget, blob_cache)?;
            }
            hunk_added.clear();
            current_path = None;
            is_new_file = false;
            hunk_start = 0;
            next_line = 0;
        } else if line == "--- /dev/null" {
            is_new_file = true;
        } else if line.starts_with("--- ") {
            is_new_file = false;
        } else if let Some(path) = line.strip_prefix("+++ b/") {
            if let Some(prev) = current_path.as_deref() {
                check_hunk_added(runner, dir, commit, prev, is_new_file, hunk_start, &hunk_added, budget, blob_cache)?;
            }
            hunk_added.clear();
            // Git closes a name that has spaces with a tab.
            let owned = path.strip_suffix('\t').unwrap_or(path).to_owned();
            inspected_text_paths.insert(owned.clone());
            current_path = Some(owned);
        } else if line == "+++ /dev/null" {
            if let Some(prev) = current_path.as_deref() {
                check_hunk_added(runner, dir, commit, prev, is_new_file, hunk_start, &hunk_added, budget, blob_cache)?;
            }
            hunk_added.clear();
            current_path = None;
        } else if let Some(bin_path) = parse_binary_added_path(line) {
            return Err(OutgoingFailure::SecretMatch {
                commit: short_oid(commit),
                path: bin_path,
                line: None,
                rule: "binary-secret-match",
            });
        } else if line.starts_with("@@ ") {
            if let Some(path) = current_path.as_deref() {
                check_hunk_added(runner, dir, commit, path, is_new_file, hunk_start, &hunk_added, budget, blob_cache)?;
            }
            hunk_added.clear();
            let (old_count, new_start, new_count) = parse_hunk_header(line)
                .ok_or(OutgoingFailure::InspectionFailed { step: "secret-diff" })?;
            old_rem = old_count;
            new_rem = new_count;
            hunk_start = new_start;
            next_line = new_start;
        }
    }
    if let Some(path) = current_path.as_deref() {
        check_hunk_added(runner, dir, commit, path, is_new_file, hunk_start, &hunk_added, budget, blob_cache)?;
    }

    // Any non-deleted file matched by `--text -G` that did not appear as a text diff is a binary: nobody reads its bytes,
    // so whatever proves a credential by itself fails closed.
    let binaries: Vec<String> = matched_files.into_iter().filter(|path| !inspected_text_paths.contains(path)).collect();
    if binaries.is_empty() {
        return Ok(());
    }
    let proven = matching_files(runner, dir, commit, &format!("-G{}", line_pattern(true)), budget)?;
    match binaries.into_iter().find(|path| proven.contains(path)) {
        Some(path) => Err(OutgoingFailure::SecretMatch {
            commit: short_oid(commit),
            path,
            line: None,
            rule: "binary-secret-match",
        }),
        None => Ok(()),
    }
}

fn parse_binary_added_path(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Binary files ")?.strip_suffix(" differ")?;
    let (_, rhs) = rest.split_once(" and ")?;
    rhs.strip_prefix("b/").map(str::to_owned)
}

/// Parses `(old_count, new_start, new_count)` from `@@ -a[,b] +c[,d] @@`.
/// Omitted counts default to `1` per unified diff specification.
fn parse_hunk_header(line: &str) -> Option<(usize, usize, usize)> {
    let header = line.strip_prefix("@@ ")?;
    let end = header.find(" @@")?;
    let range = &header[..end];
    let mut parts = range.split_ascii_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_count = match old_part.split_once(',') {
        Some((_, count)) => count.parse::<usize>().ok()?,
        None => 1,
    };
    let (new_start, new_count) = match new_part.split_once(',') {
        Some((start, count)) => (start.parse::<usize>().ok()?, count.parse::<usize>().ok()?),
        None => (new_part.parse::<usize>().ok()?, 1),
    };
    Some((old_count, new_start, new_count))
}

#[allow(clippy::too_many_arguments)]
fn check_hunk_added(
    runner: &dyn Runner,
    dir: &Path,
    commit: &str,
    path: &str,
    is_new_file: bool,
    hunk_start: usize,
    hunk_added: &[(usize, &str)],
    budget: &mut usize,
    blob_cache: &mut HashMap<(String, String), Rc<str>>,
) -> Result<(), OutgoingFailure> {
    let mut whole = || -> Result<Rc<str>, OutgoingFailure> {
        let key = (commit.to_owned(), path.to_owned());
        if let Some(source) = blob_cache.get(&key) {
            return Ok(source.clone());
        }
        let source: Rc<str> = if is_new_file && hunk_start == 1 {
            // A new file is its only hunk: there is nothing else to read.
            hunk_added.iter().map(|(_, line)| *line).collect::<Vec<_>>().join("\n").into()
        } else {
            // Fail closed if the blob cannot be inspected.
            git_outgoing(runner, dir, "file-context", &["cat-file", "-p", &format!("{commit}:{path}")], budget)?.into()
        };
        blob_cache.insert(key, source.clone());
        Ok(source)
    };
    for &(line, text) in hunk_added {
        if let Some(rule) = finding(path, text, line, &mut whole)? {
            return Err(OutgoingFailure::SecretMatch {
                commit: short_oid(commit),
                path: path.to_owned(),
                line: Some(line),
                rule,
            });
        }
    }
    Ok(())
}

/// The rule that stops line `n` (from 1) of a file, if any. `whole` reads the file as its commit leaves it, and is only
/// asked when the line alone does not settle it.
fn finding(
    path: &str,
    text: &str,
    n: usize,
    whole: &mut dyn FnMut() -> Result<Rc<str>, OutgoingFailure>,
) -> Result<Option<&'static str>, OutgoingFailure> {
    for hit in find_secret_matches(text) {
        let public = match hit.kind {
            HitKind::Name => true,
            HitKind::PemHeader => !comes_with_key(&whole()?, text, n, &hit),
            HitKind::UrlPassword => {
                // What looks like a password with an `@` may be a whole address and the start of the next one.
                let mut earlier = hit.token.match_indices('@').map(|(at, _)| host_of(&hit.token[at + 1..]));
                let example = is_example_login(&text[..hit.end], hit.token, host_of(&text[hit.end..]))
                    && earlier.all(|host| !host.contains('.') || is_example_host(host));
                (example && is_prose(path, text))
                    || ((example || is_synthetic_test_fixture(hit.token)) && in_test_code(path, n, whole)?)
            }
            HitKind::PrefixToken | HitKind::Jwt => is_synthetic_test_fixture(hit.token) && in_test_code(path, n, whole)?,
        };
        if !public {
            return Ok(Some(hit.rule));
        }
    }
    // A key is one without its header too: that may be in another file, or in a commit already sent.
    if opens_private_key(text) && key_starts(whole()?.lines().skip(n.saturating_sub(1))) {
        return Ok(Some(PRIVATE_KEY_RULE));
    }
    Ok(None)
}

/// The rule that stops what `after` adds to a file, when it looks like a real credential. What was already there is not new.
pub(super) fn written_secret(path: &str, before: &str, after: &str) -> Option<&'static str> {
    let source: Rc<str> = after.into();
    let known: HashSet<&str> = before.lines().collect();
    after.lines().enumerate().filter(|(_, line)| !known.contains(line)).find_map(|(i, line)| {
        let whole = &mut || Ok::<Rc<str>, OutgoingFailure>(source.clone());
        match finding(path, line, i + 1, whole) {
            Ok(None) if names_a_credential(line) && !in_test_code(path, i + 1, whole).unwrap_or(false) => Some("assigned-secret"),
            Ok(found) => found,
            Err(_) => Some("unreadable"),
        }
    })
}

/// `db_password = "…"`: a long literal with letters and digits given to a name that says what it is.
fn names_a_credential(line: &str) -> bool {
    line.match_indices(['"', '\'']).any(|(at, quote)| {
        let Some(end) = line[at + 1..].find(quote) else { return false };
        let value = &line[at + 1..at + 1 + end];
        let random = value.len() >= 16 && value.bytes().all(|b| b.is_ascii_graphic() && !b"/$<>{}()".contains(&b))
            && value.bytes().any(|b| b.is_ascii_digit()) && value.bytes().any(|b| b.is_ascii_alphabetic());
        let given = line[..at].trim_end();
        let name = given.trim_end_matches([':', '=', ' ', '"', '\'']);
        if !random || name.len() == given.len() || !given.ends_with([':', '=']) { return false; }
        let name = name.rsplit(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-')).next().unwrap_or_default().to_ascii_lowercase();
        crate::assistant::field_key_is_sensitive(&name) && !["hash", "sha", "digest", "checksum"].iter().any(|word| name.contains(word))
    })
}

/// Why a commit message that matched the pattern cannot leave, if it cannot. It is read as a document, and a match that
/// nothing explains does not leave either.
fn message_finding(message: &str) -> Option<&'static str> {
    let source: Rc<str> = message.into();
    for (i, line) in message.lines().enumerate() {
        if let Ok(Some(rule)) = finding("message.md", line, i + 1, &mut || Ok(source.clone())) {
            return Some(rule);
        }
    }
    message.lines().all(|line| find_secret_matches(line).is_empty()).then_some("credential-pattern")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitKind {
    PrefixToken,
    /// The prefix of a token followed by plain words, like a function called `npm_…`: no service issues that.
    Name,
    Jwt,
    PemHeader,
    UrlPassword,
}

#[derive(Clone, Copy, Debug)]
struct SecretHit<'a> {
    rule: &'static str,
    token: &'a str,
    start: usize,
    end: usize,
    kind: HitKind,
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn rule_for_prefix(prefix: &str) -> &'static str {
    match prefix {
        "sk-" | "sk_" => "api-key-sk",
        "pk_live" => "live-publishable-key",
        "AIza" => "google-api-key",
        "ghp_" | "gho_" | "ghs_" | "ghu_" | "github_pat_" => "github-token",
        "xox" => "slack-token",
        "AKIA" | "ASIA" => "aws-access-key",
        "glpat-" => "gitlab-token",
        "npm_" => "npm-token",
        "GOCSPX-" => "google-oauth-secret",
        "glsa_" => "grafana-token",
        _ => "secret-token",
    }
}

fn find_secret_matches(line: &str) -> Vec<SecretHit<'_>> {
    let mut hits = Vec::new();
    let bytes = line.as_bytes();

    // 1. Token prefixes & full 3-part JWTs.
    let mut i = 0;
    while i < bytes.len() {
        if is_token_char(bytes[i]) && (i == 0 || !is_token_char(bytes[i - 1])) {
            let mut end = i;
            while end < bytes.len() && is_token_char(bytes[end]) {
                end += 1;
            }
            let token = &line[i..end];
            if token.starts_with("eyJ") && token.len() >= 11 && bytes.get(end) == Some(&b'.') {
                let p2_start = end + 1;
                let mut p2_end = p2_start;
                while p2_end < bytes.len() && is_token_char(bytes[p2_end]) {
                    p2_end += 1;
                }
                let p2 = &line[p2_start..p2_end];
                if p2.starts_with("eyJ") && p2.len() >= 11 && bytes.get(p2_end) == Some(&b'.') {
                    let p3_start = p2_end + 1;
                    let mut p3_end = p3_start;
                    while p3_end < bytes.len() && is_token_char(bytes[p3_end]) {
                        p3_end += 1;
                    }
                    if p3_end - p3_start >= 16 {
                        hits.push(SecretHit {
                            rule: "jwt-token",
                            token: &line[i..p3_end],
                            start: i,
                            end: p3_end,
                            kind: HitKind::Jwt,
                        });
                        i = p3_end;
                        continue;
                    }
                }
            }
            for &(prefix, min_len) in crate::assistant::SECRET_PREFIXES
                .iter()
                .filter(|(p, _)| *p != "eyJ")
                .chain(MORE_PREFIXES.iter())
            {
                if token.len() >= min_len && token.starts_with(prefix) {
                    // Keys that start with `sk` can be chosen by hand, so in those plain words prove nothing.
                    let chosen = matches!(prefix, "sk-" | "sk_" | "pk_live");
                    let kind = if !chosen && is_name(&token[prefix.len()..]) { HitKind::Name } else { HitKind::PrefixToken };
                    hits.push(SecretHit {
                        rule: rule_for_prefix(prefix),
                        token,
                        start: i,
                        end,
                        kind,
                    });
                    break;
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }

    // 2. Private-key PEM / PGP headers.
    hits.extend(key_headers(line).into_iter().map(|(start, end)| SecretHit {
        rule: PRIVATE_KEY_RULE,
        token: &line[start..end],
        start,
        end,
        kind: HitKind::PemHeader,
    }));

    // 3. Addresses with a user and a password, ignoring templates (`{}`, `$VAR`, `<pass>`).
    let mut url_from = 0;
    while let Some(rel) = line[url_from..].find("://") {
        let sep = url_from + rel;
        let mut scheme_start = sep;
        while scheme_start > 0 {
            let b = bytes[scheme_start - 1];
            if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-') {
                scheme_start -= 1;
            } else {
                break;
            }
        }
        if scheme_start < sep && bytes[scheme_start].is_ascii_alphabetic() {
            let auth_start = sep + 3;
            let mut auth_end = auth_start;
            while auth_end < bytes.len()
                && !matches!(
                    bytes[auth_end],
                    b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'`' | b'{' | b'}' | b'$' | b'<' | b'>'
                )
            {
                auth_end += 1;
            }
            let auth = &line[auth_start..auth_end];
            // The host starts after the last `@`: a password may hold one.
            if let Some(at_rel) = auth.rfind('@') {
                let userinfo = &auth[..at_rel];
                if let Some((user, pass)) = userinfo.split_once(':') {
                    if !user.is_empty() && pass.len() >= 3 {
                        hits.push(SecretHit {
                            rule: "url-with-password",
                            token: pass,
                            start: scheme_start,
                            end: auth_start + at_rel + 1,
                            kind: HitKind::UrlPassword,
                        });
                    }
                }
            }
        }
        url_from = sep + 3;
    }

    hits
}

/// How far below its header a key may start: an encrypted one has its fields first, and code may add comments or blanks.
const KEY_LINES: usize = 16;
/// From how many characters of base64 that reads as random what follows a header is a key.
const KEY_MATERIAL: usize = 24;
/// No private key is written with fewer letters and digits than this: 32 bytes take 43 characters.
const KEY_SHORTEST: usize = 40;
/// The shortest line a key is wrapped at.
const KEY_WRAP: usize = 24;
/// Shorter than this, a run of base64 may be the name of a type or a function.
const KEY_RUN: usize = 32;
/// No private key needs more characters than this to be told from one line of it.
const KEY_ENOUGH: usize = 256;
/// Counts and alphabets written out: neither a token nor a key has them.
const SEQUENCES: [&str; 3] = ["12345678", "01234567", "abcdefghij"];

/// Where the private-key headers of a line are, PEM or PGP.
fn key_headers(line: &str) -> Vec<(usize, usize)> {
    // In pieces, so this file never carries a header.
    const BEGIN: &str = "-----BEGIN ";
    const KEY: &str = concat!("PRIVATE", " KEY");
    const BLOCK: &str = concat!("PRIVATE", " KEY BLOCK");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(rel) = line[from..].find(BEGIN) {
        let start = from + rel;
        let label_start = start + BEGIN.len();
        from = label_start;
        let Some(label_len) = line[label_start..].find("-----") else { break };
        let label = &line[label_start..label_start + label_len];
        let kind = label.strip_suffix(BLOCK).or_else(|| label.strip_suffix(KEY));
        if kind.is_some_and(|kind| kind.bytes().all(|b| b.is_ascii_uppercase() || b == b' ')) {
            from = label_start + label_len + 5;
            found.push((start, from));
        }
    }
    found
}

/// Whether a private-key header comes with its key. The header alone is public text: code that detects keys, its comments
/// and its tests quote it. What must not leave is the key, which `finding` also looks for by itself, wherever it is. A
/// header that takes its whole line is how a key file starts, so it only leaves as a sample: closed, with no key inside.
fn comes_with_key(source: &str, text: &str, n: usize, header: &SecretHit<'_>) -> bool {
    let (before, rest) = (&text[..header.start], &text[header.end..]);
    let below = || std::iter::once(rest).chain(source.lines().skip(n));
    let own_line = before.trim().is_empty() && rest.trim().is_empty();
    (own_line && !closes_without_key(below())) || key_follows(below())
}

/// Whether the block under a header ends with too little in it to be a key, like the `...` of a sample.
fn closes_without_key<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let mut inside = 0usize;
    for text in lines.take(KEY_LINES + 1) {
        let end = text.find("-----END ");
        inside += text[..end.unwrap_or(text.len())].bytes().filter(u8::is_ascii_alphanumeric).count();
        if end.is_some() || inside >= KEY_SHORTEST {
            return inside < KEY_SHORTEST;
        }
    }
    false
}

/// Whether the first of these lines or the `KEY_LINES` below carry a key: enough base64 that reads as random.
fn key_follows<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let mut material: Vec<String> = Vec::new();
    for text in lines.take(KEY_LINES + 1) {
        // A key ends at its footer, and the next block is judged by its own header.
        let end = ["-----END ", "-----BEGIN "].into_iter().filter_map(|mark| text.find(mark)).min();
        let runs = base64_runs(&text[..end.unwrap_or(text.len())]);
        // Among plain words, what is short is one more name.
        let least = if runs.iter().any(|run| is_plain_word(run)) { KEY_RUN } else { 12 };
        for run in runs {
            // What comes twice is a name, not more of a key.
            if run.len() >= least && reads_as_random(&run) && !material.contains(&run) {
                material.push(run);
            }
        }
        if material.iter().map(String::len).sum::<usize>() >= KEY_MATERIAL {
            return true;
        }
        if end.is_some() {
            return false;
        }
    }
    false
}

/// What follows the cipher in the field that comes right before the key in an old PEM locked with a password.
fn after_key_cipher(line: &str) -> Option<&str> {
    let (_, field) = line.split_once("DEK-Info:")?;
    let (_, rest) = field.split_once(',')?;
    (rest.len() >= 16 && rest.bytes().take(16).all(|b| b.is_ascii_hexdigit())).then_some(rest)
}

/// Whether a private key may start on a line (see `KEY_START`).
fn opens_private_key(line: &str) -> bool {
    after_key_cipher(line).is_some()
        || base64_runs(line).iter().any(|run| run.len() >= KEY_RUN && private_key_size(run).is_some())
}

/// Whether a private key, whole or nearly so, starts on the first of these lines. One line of a long key, as tests write
/// it, opens nothing: three quarters of the key are asked for, or of its first `KEY_ENOUGH` characters.
fn key_starts<'a>(mut lines: impl Iterator<Item = &'a str>) -> bool {
    let Some(first) = lines.next() else { return false };
    if let Some(rest) = after_key_cipher(first) {
        return key_follows(std::iter::once(rest).chain(lines));
    }
    let mut runs = base64_runs(first).into_iter().skip_while(|run| private_key_size(run).is_none());
    let Some(opening) = runs.next() else { return false };
    let need = private_key_size(&opening).unwrap_or(KEY_ENOUGH).min(KEY_ENOUGH) * 3 / 4;
    let mut have = opening.len() + runs.map(|run| run.len()).filter(|len| *len >= KEY_WRAP).sum::<usize>();
    for line in lines {
        let more = base64_runs(line).iter().map(String::len).filter(|len| *len >= KEY_WRAP).sum::<usize>();
        if have >= need || more == 0 {
            break;
        }
        have += more;
    }
    have >= need
}

/// How many characters the private key that starts a run of base64 takes, if one does (see `KEY_START`).
fn private_key_size(run: &str) -> Option<usize> {
    let head = crate::terminal::base64::decode(run.get(..24)?)?;
    if head.starts_with(b"openssh-key-v1") || is_pgp_secret_key(&head) {
        return Some(KEY_ENOUGH);
    }
    let (size, body) = match head.as_slice() {
        [0x30, 0x82, high, low, body @ ..] => (4 + usize::from(u16::from_be_bytes([*high, *low])), body),
        [0x30, 0x81, len, body @ ..] => (3 + usize::from(*len), body),
        [0x30, len, body @ ..] if *len < 0x80 => (2 + usize::from(*len), body),
        _ => return None,
    };
    is_key_der(body).then(|| size.div_ceil(3) * 4)
}

/// Whether what a DER sequence holds is a private key: a version and what PKCS#1, PKCS#8 or SEC1 put after it, or the
/// algorithm of PKCS#5 or PKCS#12 that locks it.
fn is_key_der(body: &[u8]) -> bool {
    matches!(
        body,
        [2, 1, 0, 2 | 0x30, ..]
            | [2, 1, 1, 4 | 0x30, ..]
            | [0x30, _, 6, 9 | 10, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5 | 12, ..]
    )
}

/// Whether these bytes open the OpenPGP packet of a secret key: its tag and its length, then version 4 to 6, a date, an
/// algorithm and how its numbers start: the bits of the first one, the name of a curve, or how long they all are.
fn is_pgp_secret_key(head: &[u8]) -> bool {
    let body = match head {
        [0x94, _, body @ ..] | [0xc5, 0..=191, body @ ..] => body,
        [0x95, _, _, body @ ..] | [0xc5, 192..=223, _, body @ ..] => body,
        _ => return false,
    };
    matches!(
        body,
        [4, _, _, _, _, 1..=3 | 16 | 17 | 20, 2..=64, ..]
            | [4, _, _, _, _, 18 | 19 | 22, 3..=10, 0x2a | 0x2b, ..]
            | [4, _, _, _, _, 25..=28, ..]
            | [5 | 6, _, _, _, _, 1..=3 | 16..=36, 0, 0, ..]
    )
}

/// The runs of base64 of a line, which may be code: quotes and written line breaks (`\n`) end one, but JSON may write
/// `/` as `\/` and `+` as `\u002B`. A link and the fingerprint of a public key are left out: they read as random, and no
/// key is written like them.
fn base64_runs(text: &str) -> Vec<String> {
    let plain = text.replace("\\/", "/").replace("\\u002B", "+");
    plain
        .split("\\n")
        .flat_map(|part| part.split("\\r"))
        .flat_map(|part| part.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | '<' | '>' | '(' | ')')))
        .filter(|word| !word.contains("://") && !word.contains("SHA256:"))
        .flat_map(|word| word.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '/')))
        .filter(|run| !run.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A word of code or prose, such as `const` or `List`.
fn is_plain_word(run: &str) -> bool {
    run.len() >= 4 && run.as_bytes()[0].is_ascii_alphabetic() && run.bytes().skip(1).all(|b| b.is_ascii_lowercase())
}

/// Whether a run of base64 reads as random bytes: both cases and a digit, few slashes (a path has many), and neither
/// JSON in base64 (`eyJ`), a public SSH key (`AAAA`), a count, an alphabet nor a name with whole words in it, such as
/// `Ed25519PrivateKey` or, longer, `ExportEncryptedPkcs8PrivateKeyPem`.
fn reads_as_random(run: &str) -> bool {
    let has_words = if run.len() < KEY_RUN {
        run.as_bytes().windows(4).any(|four| four.iter().all(u8::is_ascii_lowercase))
    } else {
        run.bytes().filter(u8::is_ascii_lowercase).count() * 5 > run.len() * 3
    };
    !has_words
        && run.bytes().any(|b| b.is_ascii_uppercase())
        && run.bytes().any(|b| b.is_ascii_lowercase())
        && run.bytes().any(|b| b.is_ascii_digit())
        && run.bytes().filter(|b| *b == b'/').count() * 16 <= run.len()
        && !["eyJ", "AAAA"].iter().any(|start| run.starts_with(start))
        && !has_sequence(&run.to_ascii_lowercase())
}

fn has_sequence(lower: &str) -> bool {
    SEQUENCES.iter().any(|sequence| lower.contains(sequence))
}

/// Whether `lower` holds at least `min_run` identical consecutive bytes (such as `aaaaaaaa` or `xxxxxxxx`).
/// Only consulted for visibly synthetic test fixtures and localhost URL passwords.
fn has_repeated_run(lower: &str, min_run: usize) -> bool {
    let mut prev = None;
    let mut run = 0usize;
    for b in lower.bytes() {
        if prev == Some(b) {
            run += 1;
        } else {
            prev = Some(b);
            run = 1;
        }
        if run >= min_run {
            return true;
        }
    }
    false
}

/// Lower-case words joined by `_` or `-`: how names are written, and tokens never are.
fn is_name(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b'_' | b'-'))
        && text.split(['_', '-']).filter(|word| !word.is_empty()).count() > 1
}

/// The host at the start of what follows the `@` of an address.
fn host_of(rest: &str) -> &str {
    if rest.starts_with('[') {
        return &rest[..rest.find(']').map_or(rest.len(), |end| end + 1)];
    }
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '_')).unwrap_or(rest.len());
    rest[..end].trim_end_matches('.')
}

/// Whether a host is `name` or a part of it.
fn is_within(host: &str, name: &str) -> bool {
    host.strip_suffix(name).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Whether a host is a name reserved for examples. A machine of the local network may be called just `test`, so the
/// reserved endings only count after a dot.
fn is_example_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["example.com", "example.net", "example.org"].into_iter().any(|name| is_within(&host, name))
        || [".example", ".test", ".invalid"].into_iter().any(|end| host.ends_with(end))
}

/// Whether an address with a password (`login` is all of it up to its `@`) is an example: the password is a placeholder,
/// or the host is a name reserved for examples. This PC is not enough, since a tunnel may end there: its password has to
/// be the user's own name or visibly made up.
fn is_example_login(login: &str, password: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let this_pc = is_within(&host, "localhost")
        || matches!(host.as_str(), "[::1]" | "0.0.0.0")
        || (host.starts_with("127.") && host.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    matches!(
        password.to_lowercase().as_str(),
        "password" | "passwd" | "pass" | "pwd" | "private" | "secret" | "token" | "contraseña" | "clave" | "hunter2" | "changeme"
    ) || is_example_host(&host)
        || (this_pc && (login.ends_with(&format!("//{password}:{password}@")) || is_synthetic_test_fixture(password)))
}

/// Whether a line is prose rather than code: part of a document, or a comment that takes the whole line. A `#` or a `*`
/// needs a blank after it (`#define` and `*url = …` are code), and `--` only opens a comment in some languages.
fn is_prose(path: &str, text: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let line = text.trim_start();
    let written_in = |ends: &[&str]| ends.iter().any(|end| path.ends_with(end));
    let marked = |mark: char| line.starts_with(mark) && line.trim_start_matches(mark).chars().next().is_none_or(char::is_whitespace);
    written_in(&[".md", ".mdx", ".rst", ".adoc"])
        || ["//", "/*", "<!--"].into_iter().any(|mark| line.starts_with(mark))
        || marked('#')
        || marked('*')
        || (line.starts_with("--") && written_in(&[".sql", ".lua", ".hs"]))
}

/// Whether line `n` is test code: any line of a test file, or one inside a `#[cfg(test)]` block of a Rust file.
fn in_test_code(
    path: &str,
    n: usize,
    whole: &mut dyn FnMut() -> Result<Rc<str>, OutgoingFailure>,
) -> Result<bool, OutgoingFailure> {
    Ok(is_test_path(path) || (path.ends_with(".rs") && is_in_cfg_test(&whole()?, n)))
}

/// Whether a token or a password is visibly made up: a count, an alphabet, or a word that says so. Only asked in test
/// code, and for the password of an address of this PC.
fn is_synthetic_test_fixture(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    const MARKERS: [&str; 12] = [
        "1234567890",
        "1234-5678",
        "abcdefghij",
        "999999",
        "000000",
        "dummy",
        "fake",
        "example",
        "abc123",
        "9876543210",
        "synthetic",
        "fixture",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    let compact: String = lower.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    has_sequence(&compact) || has_repeated_run(&compact, 8)
}

fn is_test_path(path: &str) -> bool {
    let norm = path.replace('\\', "/").to_ascii_lowercase();
    let file = norm.rsplit('/').next().unwrap_or(norm.as_str());
    norm == "tests.rs"
        || norm == "test.rs"
        || norm.ends_with("/tests.rs")
        || norm.ends_with("/test.rs")
        || norm.starts_with("tests/")
        || norm.contains("/tests/")
        || file.ends_with("_tests.rs")
        || file.ends_with("_test.rs")
        || file.contains(".test.")
        || file.contains(".spec.")
}

/// Lexes a Rust source file just enough to tell whether 1-based `target_line` lies inside a
/// `#[cfg(test)]` or `#[test]` block, ignoring braces inside comments, strings, raw strings, and chars.
fn is_in_cfg_test(source: &str, target_line: usize) -> bool {
    if target_line == 0 {
        return false;
    }
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut brace_depth = 0usize;
    let mut pending_cfg_test = false;
    let mut cfg_test_depth: Option<usize> = None;
    let mut target_in_test = false;

    while i < bytes.len() && line <= target_line {
        let b = bytes[i];
        if b == b'\n' {
            if line == target_line && cfg_test_depth.is_some() {
                target_in_test = true;
            }
            line += 1;
            i += 1;
            continue;
        }
        // Line comment `//...`
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment `/* ... */`
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut comment_depth = 1usize;
            while i < bytes.len() && comment_depth > 0 {
                if bytes[i] == b'\n' {
                    if line == target_line && cfg_test_depth.is_some() {
                        target_in_test = true;
                    }
                    line += 1;
                    i += 1;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    comment_depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    comment_depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal `r###"..."###` or `br###"..."###` (only at identifier start).
        if let Some(raw_start) = match_raw_string_start(bytes, i) {
            let hashes = raw_start.hashes;
            i = raw_start.body_start;
            while i < bytes.len() {
                if bytes[i] == b'\n' {
                    if line == target_line && cfg_test_depth.is_some() {
                        target_in_test = true;
                    }
                    line += 1;
                    i += 1;
                } else if bytes[i] == b'"'
                    && bytes[i + 1..].len() >= hashes
                    && bytes[i + 1..i + 1 + hashes].iter().all(|&c| c == b'#')
                {
                    i += 1 + hashes;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Regular string literal `"..."`
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\n' {
                    if line == target_line && cfg_test_depth.is_some() {
                        target_in_test = true;
                    }
                    line += 1;
                    i += 1;
                } else if bytes[i] == b'\\' {
                    if bytes.get(i + 1) == Some(&b'\n') {
                        if line == target_line && cfg_test_depth.is_some() {
                            target_in_test = true;
                        }
                        line += 1;
                    }
                    i = i.saturating_add(2);
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Char literal `'x'`, `'\''`, `'\u{...}'` (not a lifetime like `'a`).
        if b == b'\'' {
            if let Some(after_char) = skip_char_literal(bytes, i) {
                i = after_char;
                continue;
            }
            i += 1;
            continue;
        }
        // Outer attribute `#[...]`
        if b == b'#' && bytes.get(i + 1) == Some(&b'[') {
            let start = i + 2;
            let mut j = start;
            let mut bracket_depth = 1usize;
            while j < bytes.len() && bracket_depth > 0 {
                match bytes[j] {
                    b'\n' => {
                        if line == target_line && cfg_test_depth.is_some() {
                            target_in_test = true;
                        }
                        line += 1;
                    }
                    b'[' => bracket_depth += 1,
                    b']' => bracket_depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if bracket_depth == 0 {
                let inner: String = source[start..j - 1].chars().filter(|c| !c.is_whitespace()).collect();
                if is_test_attr(&inner) && cfg_test_depth.is_none() {
                    pending_cfg_test = true;
                }
            }
            i = j;
            continue;
        }
        if b == b'{' {
            if pending_cfg_test && cfg_test_depth.is_none() {
                cfg_test_depth = Some(brace_depth);
                pending_cfg_test = false;
            }
            brace_depth += 1;
            if line == target_line && cfg_test_depth.is_some() {
                target_in_test = true;
            }
            i += 1;
            continue;
        }
        if b == b'}' {
            if line == target_line && cfg_test_depth.is_some() {
                target_in_test = true;
            }
            brace_depth = brace_depth.saturating_sub(1);
            if cfg_test_depth == Some(brace_depth) {
                cfg_test_depth = None;
            }
            i += 1;
            continue;
        }
        if b == b';' && pending_cfg_test {
            // `#[cfg(test)] mod external_tests;` does not open an inline block.
            pending_cfg_test = false;
        }
        if line == target_line && cfg_test_depth.is_some() {
            target_in_test = true;
        }
        i += 1;
    }

    target_in_test || (line == target_line && cfg_test_depth.is_some())
}

fn is_test_attr(compact: &str) -> bool {
    compact == "cfg(test)"
        || compact == "test"
        || (compact.starts_with("cfg(all(")
            && (compact.contains("(test,") || compact.contains(",test,") || compact.contains(",test)")))
}

struct RawStringStart {
    hashes: usize,
    body_start: usize,
}

fn match_raw_string_start(bytes: &[u8], i: usize) -> Option<RawStringStart> {
    if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        return None;
    }
    let after_prefix = if bytes[i] == b'r' {
        i + 1
    } else if bytes[i] == b'b' && bytes.get(i + 1) == Some(&b'r') {
        i + 2
    } else {
        return None;
    };
    let mut j = after_prefix;
    while j < bytes.len() && bytes[j] == b'#' {
        j += 1;
    }
    if bytes.get(j) == Some(&b'"') {
        Some(RawStringStart { hashes: j - after_prefix, body_start: j + 1 })
    } else {
        None
    }
}

fn skip_char_literal(bytes: &[u8], i: usize) -> Option<usize> {
    let next = *bytes.get(i + 1)?;
    if next == b'\\' {
        // Escaped char literal like `'\''`, `'\\'`, `'\n'`, `'\x7f'`, `'\u{1b}'`.
        let mut j = i + 2;
        if j < bytes.len() {
            j += 1;
        }
        let limit = (i + 14).min(bytes.len());
        while j < limit && bytes[j] != b'\n' {
            if bytes[j] == b'\'' {
                return Some(j + 1);
            }
            j += 1;
        }
        None
    } else if next != b'\n' && next != b'\'' {
        // Single-byte ASCII char literal like `'{'`, `'}'`, `'a'`.
        if bytes.get(i + 2) == Some(&b'\'') {
            Some(i + 3)
        } else {
            None
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
