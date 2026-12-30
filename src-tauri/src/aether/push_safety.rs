//! Bounded, fail-closed inspection of outgoing Git history before a push or Compute upload.
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::Path,
};
use super::workspace::Runner;
use crate::assistant::policy::{content_danger, Danger};

const ERROR: &str = "no se pudo comprobar de forma segura todo el historial; no se subió nada";
const SECRET: &str = "el historial contiene posibles credenciales o rutas sensibles; no se subió nada";
const MAX_OBJECTS: usize = 512;
const MAX_COMMITS: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MORE_PREFIXES: [(&str, usize); 3] = [("npm_", 36), ("GOCSPX-", 28), ("glsa_", 32)];

/// Structured, actionable failure from inspecting outgoing commits.
/// Never carries matched secret content — only commit SHAs, file paths, limits, and rule names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OutgoingFailure {
    TooManyCommits { limit: usize },
    OutputLimitExceeded { step: &'static str, bytes: usize },
    ShallowRepository,
    SensitivePath { commit: String, path: String },
    SecretMatch { commit: String, path: String, rule: &'static str },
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
            Self::SecretMatch { commit, path, rule } => format!(
                "el commit {commit} contiene un posible secreto en «{path}» (regla: {rule}); revísalo o quítalo del historial"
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
            Self::SecretMatch { commit, path, rule } => format!(
                "los commits que saldrían contienen posibles credenciales o rutas sensibles (regla {rule} en «{path}», commit {commit}); no subí nada"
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
    if next > MAX_BYTES {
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
    // scheme://user:password@host, not a template (`{}`, `$VAR`, `<pass>`).
    parts.push("[A-Za-z][A-Za-z0-9+.-]*://[^/ :@{}$<>]+:[^/ @{}$<>]{3,}@".to_owned());
    parts.join("|")
}

/// What a push of `tips` would send to a remote whose branches point at `known` (odd/tasks/aether-self-sufficient.md
/// S3): the commits reachable from the tips and from none of `known` (ids this clone lacks are ignored, so an empty or
/// unknown remote means the whole history). Fail closed: at most 256 commits leave; none adds or changes a sensitive
/// path (.env, keys, credential files); no added (`+`) line and no commit message carries a known credential format.
/// Returns how many commits leave, or a user-facing Spanish refusal string.
pub(super) fn inspect_outgoing(runner: &dyn Runner, dir: &Path, tips: &[String], known: &[String]) -> Result<usize, String> {
    inspect_outgoing_detailed(runner, dir, tips, known).map_err(|err| err.publish_message())
}

/// Structured version of `inspect_outgoing` returning typed `OutgoingFailure` diagnostics.
pub(super) fn inspect_outgoing_detailed(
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
    let commits_raw = run("rev-list", &["rev-list", "--max-count=257"], &mut budget)?;
    let commits: Vec<&str> = commits_raw.lines().filter(|l| !l.is_empty()).collect();
    if commits.len() > MAX_COMMITS {
        return Err(OutgoingFailure::TooManyCommits { limit: MAX_COMMITS });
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

    let pattern = secret_pattern();
    let lines_arg = format!("-G{pattern}");
    let hits = run("secret-scan", &["log", "--format=%H", "--text", "-m", "--no-ext-diff", "--no-textconv", &lines_arg], &mut budget)?;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for line in hits.lines() {
        let sha = line.trim();
        if oid(sha) && seen.insert(sha.to_owned()) {
            candidates.push(sha.to_owned());
        }
    }
    let mut blob_cache: HashMap<(String, String), String> = HashMap::new();
    for commit in &candidates {
        inspect_commit_added_lines(runner, dir, commit, &lines_arg, &mut budget, &mut blob_cache)?;
    }

    let message_arg = format!("--grep={pattern}");
    let msg_hits = run("message-scan", &["log", "--format=%H", "-E", &message_arg], &mut budget)?;
    if let Some(commit) = msg_hits.lines().map(str::trim).find(|l| oid(l)) {
        let rule = inspect_commit_message_rule(runner, dir, commit, &mut budget);
        return Err(OutgoingFailure::SecretInMessage { commit: short_oid(commit), rule });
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

fn inspect_commit_added_lines(
    runner: &dyn Runner,
    dir: &Path,
    commit: &str,
    lines_arg: &str,
    budget: &mut usize,
    blob_cache: &mut HashMap<(String, String), String>,
) -> Result<(), OutgoingFailure> {
    // First list non-deleted files matching `-G --text` so binary files carrying secrets cannot slip past
    // the text-only patch inspection (even in a mixed commit that also touches a test fixture).
    let matched_files_raw = git_outgoing(
        runner,
        dir,
        "secret-files",
        &[
            "-c", "core.quotepath=false", "log", "-1", "--format=", "--name-only", "-z",
            "-m", "--no-renames", "--diff-filter=d", "--text", lines_arg, commit,
        ],
        budget,
    )?;
    let mut matched_files: Vec<String> = Vec::new();
    for entry in matched_files_raw.split(['\0', '\n']) {
        let p = entry.trim_end_matches('\r');
        if !p.is_empty() && !matched_files.iter().any(|existing| existing == p) {
            matched_files.push(p.to_owned());
        }
    }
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
            let owned = path.to_owned();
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

    // Any non-deleted file matched by `--text -G` that did not appear as a text diff is a binary match: fail closed.
    for path in matched_files {
        if !inspected_text_paths.contains(&path) {
            return Err(OutgoingFailure::SecretMatch {
                commit: short_oid(commit),
                path,
                rule: "binary-secret-match",
            });
        }
    }
    Ok(())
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
    blob_cache: &mut HashMap<(String, String), String>,
) -> Result<(), OutgoingFailure> {
    if hunk_added.is_empty() {
        return Ok(());
    }
    let test_file = is_test_path(path);
    let mut new_file_source: Option<String> = None;

    for (idx, &(line_no, text)) in hunk_added.iter().enumerate() {
        let hits = find_secret_matches(text);
        if hits.is_empty() {
            continue;
        }
        let subsequent = hunk_added.get(idx + 1..).unwrap_or(&[]);
        for hit in hits {
            let exempt_candidate = match hit.kind {
                HitKind::PemHeader => is_benign_pem_literal(text, hit.start, hit.end, subsequent),
                _ => is_synthetic_test_fixture(hit.token),
            };
            if exempt_candidate {
                if test_file {
                    continue;
                }
                if path.ends_with(".rs") {
                    let in_cfg_test = if is_new_file && hunk_start == 1 {
                        let source = new_file_source.get_or_insert_with(|| {
                            hunk_added.iter().map(|(_, l)| *l).collect::<Vec<_>>().join("\n")
                        });
                        is_in_cfg_test(source, line_no)
                    } else {
                        let key = (commit.to_owned(), path.to_owned());
                        if !blob_cache.contains_key(&key) {
                            let spec = format!("{commit}:{path}");
                            // Fail closed if the blob cannot be inspected.
                            let content = git_outgoing(runner, dir, "cfg-test-check", &["cat-file", "-p", &spec], budget)?;
                            blob_cache.insert(key.clone(), content);
                        }
                        blob_cache.get(&key).is_some_and(|src| is_in_cfg_test(src, line_no))
                    };
                    if in_cfg_test {
                        continue;
                    }
                }
            }
            return Err(OutgoingFailure::SecretMatch {
                commit: short_oid(commit),
                path: path.to_owned(),
                rule: hit.rule,
            });
        }
    }
    Ok(())
}

fn inspect_commit_message_rule(
    runner: &dyn Runner,
    dir: &Path,
    commit: &str,
    budget: &mut usize,
) -> &'static str {
    let Ok(message) = git_outgoing(runner, dir, "message-inspect", &["log", "-1", "--format=%B", commit], budget) else {
        return "credential-pattern";
    };
    for line in message.lines() {
        if let Some(hit) = find_secret_matches(line).into_iter().next() {
            return hit.rule;
        }
    }
    "credential-pattern"
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitKind {
    PrefixToken,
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
                    hits.push(SecretHit {
                        rule: rule_for_prefix(prefix),
                        token,
                        start: i,
                        end,
                        kind: HitKind::PrefixToken,
                    });
                    break;
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }

    // 2. Private-key PEM / PGP headers (constructed dynamically so this file never self-matches).
    let begin = "-----BEGIN ";
    let key_word = format!("{} KEY", "PRIVATE");
    let key_block = format!("{key_word} BLOCK");
    let mut search_from = 0;
    while let Some(rel) = line[search_from..].find(begin) {
        let start = search_from + rel;
        let label_start = start + begin.len();
        if let Some(close_rel) = line[label_start..].find("-----") {
            let label = &line[label_start..label_start + close_rel];
            let prefix = label.strip_suffix(&key_block).or_else(|| label.strip_suffix(&key_word));
            if let Some(kind_prefix) = prefix {
                if kind_prefix.bytes().all(|b| b.is_ascii_uppercase() || b == b' ') {
                    let end = label_start + close_rel + 5;
                    hits.push(SecretHit {
                        rule: "private-key-pem",
                        token: &line[start..end],
                        start,
                        end,
                        kind: HitKind::PemHeader,
                    });
                    search_from = end;
                    continue;
                }
            }
        }
        search_from = label_start;
    }

    // 3. Password-bearing URLs (`scheme://user:password@host`), ignoring templates (`{}`, `$VAR`, `<pass>`).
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
            if let Some(at_rel) = auth.find('@') {
                let userinfo = &auth[..at_rel];
                if let Some((user, pass)) = userinfo.split_once(':') {
                    if !user.is_empty() && pass.len() >= 3 && !pass.contains('@') {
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

/// Returns `true` only when a PEM header appears inside a single-line quoted string literal
/// (either header-only like `"-----BEGIN OPENSSH PRIVATE KEY-----"` or a short escaped fixture
/// like `"-----BEGIN PRIVATE KEY-----\nabc"`) with NO real base64 key body, encrypted PEM headers,
/// or multiline PEM block on this line (including after the closing quote) or the next 8 added lines.
/// Caller gates this strictly to test files or `#[cfg(test)]` blocks.
fn is_benign_pem_literal(
    line: &str,
    match_start: usize,
    match_end: usize,
    subsequent_added: &[(usize, &str)],
) -> bool {
    let bytes = line.as_bytes();
    if match_start == 0 {
        return false;
    }
    let quote = bytes[match_start - 1];
    if !matches!(quote, b'"' | b'\'' | b'`') {
        return false;
    }
    let after = &line[match_end..];
    let Some(close_rel) = find_closing_quote(after, quote) else {
        return false;
    };
    let tail_in_literal = &after[..close_rel];
    if !tail_in_literal.is_empty() {
        let Some(escaped_body) = tail_in_literal
            .strip_prefix("\\r\\n")
            .or_else(|| tail_in_literal.strip_prefix("\\n"))
        else {
            return false;
        };
        if has_pem_body_indicator(escaped_body) {
            return false;
        }
    }
    let after_closing_quote = &after[close_rel + 1..];
    if has_pem_body_indicator(after_closing_quote) {
        return false;
    }
    for &(_, next) in subsequent_added.iter().take(8) {
        if has_pem_body_indicator(next) {
            return false;
        }
    }
    true
}

fn has_pem_body_indicator(s: &str) -> bool {
    if has_base64_key_segment(s) {
        return true;
    }
    let upper = s.to_ascii_uppercase();
    upper.contains("PROC-TYPE:") || upper.contains("DEK-INFO:") || upper.contains("-----END ")
}

fn find_closing_quote(s: &str, quote: u8) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && quote != b'`' {
            i = i.saturating_add(2);
            continue;
        }
        if bytes[i] == quote {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn has_base64_key_segment(s: &str) -> bool {
    for chunk in s.split("\\r\\n").flat_map(|part| part.split("\\n")) {
        let mut run = 0usize;
        for b in chunk.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=') {
                run += 1;
                if run >= 24 {
                    return true;
                }
            } else {
                run = 0;
            }
        }
    }
    false
}

/// Obvious low-entropy synthetic placeholders used in unit tests.
/// Only consulted when the line is inside a test file or a Rust `#[cfg(test)]` block.
fn is_synthetic_test_fixture(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    const MARKERS: [&str; 9] = [
        "1234567890",
        "1234-5678",
        "abcdefghij",
        "999999",
        "000000",
        "dummy",
        "fake",
        "example",
        "abc123",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    let compact: String = lower.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    compact.contains("12345678") || compact.contains("01234567") || compact.contains("abcdefghij")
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
