use super::*;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

struct Term;
impl Terminals for Term {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(vec![SessionInfo { id: "gs1".into(), program: "gentle-shell".into(), title: "x".into(), cwd: "C:\\w".into(), linked_session_id: Some("r1".into()), started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![] }])
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::io()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Err(TermError::io()) }
    fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![format!("output of {id}"), "api_key=sk-abcdefghijklmnopqrstuvwx".into(), "\u{1b}[31mred\u{1b}[0m".into()]) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::io()) }
}

struct Project { root: PathBuf, outside: PathBuf }
impl Project {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("agent-radar-lookups-{}", uuid::Uuid::new_v4()));
        let root = base.join("proj");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/dep")).unwrap();
        std::fs::write(root.join("README.md"), "# Demo\nsee NEEDLE_TOKEN here\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn main() {}\n// needle_token again\n").unwrap();
        std::fs::write(root.join(".env"), "SECRET_VALUE=hunter2\n").unwrap();
        std::fs::write(root.join("prod.env"), "NEEDLE_TOKEN=abc\n").unwrap();
        std::fs::write(root.join("server.pem"), "NEEDLE_TOKEN pem\n").unwrap();
        std::fs::write(root.join("my_secrets.txt"), "NEEDLE_TOKEN secrets\n").unwrap();
        std::fs::write(root.join(".git/config"), "NEEDLE_TOKEN git\n").unwrap();
        std::fs::write(root.join("node_modules/dep/index.js"), "NEEDLE_TOKEN dep\n").unwrap();
        std::fs::write(root.join("image.bin"), [0u8, 1, 2, 3, 78, 69, 69, 68, 76, 69]).unwrap();
        std::fs::write(base.join("outside.txt"), "NEEDLE_TOKEN outside\n").unwrap();
        Self { outside: base.join("outside.txt"), root }
    }
    fn name(&self) -> String { self.root.to_string_lossy().into_owned() }
}
impl Drop for Project { fn drop(&mut self) { let _ = std::fs::remove_dir_all(self.root.parent().unwrap()); } }

fn lookup(kind: &str, project: &str, path: &str) -> RawLookup {
    RawLookup { kind: kind.into(), project: project.into(), path: path.into(), ..Default::default() }
}

fn env<'a>(p: &Project, term: Option<&'a dyn Terminals>, memory: Option<&'a Memory>) -> LookupEnv<'a> {
    LookupEnv { folders: vec![p.name()], roots: vec![], terminals: term, memory }
}

fn one(env: &LookupEnv, l: RawLookup) -> (String, LookupLog) {
    let (text, mut logs) = run_round(&[l], env);
    (text, logs.remove(0))
}

#[test]
fn files_and_folders_inside_the_project_can_be_listed_and_read() {
    let p = Project::new();
    let e = env(&p, None, None);
    let (text, log) = one(&e, lookup("list_dir", &p.name(), ""));
    assert!(log.ok, "{log:?}");
    assert!(text.contains("README.md") && text.contains("src/") && text.contains("node_modules/"));
    for hidden in [".env", "prod.env", "server.pem", "my_secrets.txt", ".git"] {
        assert!(!text.lines().any(|l| l.trim_end_matches('/') == hidden), "{hidden} must not be listed:\n{text}");
    }
    let (text, log) = one(&e, lookup("read_file", &p.name(), "src/lib.rs"));
    assert!(log.ok && text.contains("fn main()"));
    // The verification temp path includes the worktree name. Only the log label is bounded.
    assert_eq!(log.what, clean(&format!("{} › src/lib.rs", p.name()), 160));
    assert!(log.chars > 10);
    let (text, _) = one(&e, lookup("read_file", &p.name(), "./README.md"));
    assert!(text.contains("# Demo"));
}

#[test]
fn secret_files_and_folders_are_refused_by_name_whatever_the_model_says() {
    let p = Project::new();
    let e = env(&p, None, None);
    for path in [".env", "prod.env", "server.pem", "my_secrets.txt", ".git/config", "src/../.env", ".GIT/config"] {
        let (text, log) = one(&e, lookup("read_file", &p.name(), path));
        assert!(!log.ok, "{path}");
        assert!(!text.contains("hunter2") && !text.contains("NEEDLE_TOKEN"), "{path}: {text}");
    }
    assert!(!one(&e, lookup("list_dir", &p.name(), ".git")).1.ok);
}

#[test]
fn paths_cannot_leave_the_folder_or_name_another_one() {
    let p = Project::new();
    let e = env(&p, None, None);
    let outside = p.outside.to_string_lossy().into_owned();
    for path in ["../outside.txt", "src/../../outside.txt", &outside, "C:\\Windows\\win.ini", "/etc/passwd", "\\\\server\\share\\x"] {
        let (text, log) = one(&e, lookup("read_file", &p.name(), path));
        assert!(!log.ok, "{path}");
        assert!(!text.contains("NEEDLE_TOKEN outside"), "{path}");
    }
    let other = std::env::temp_dir().to_string_lossy().into_owned();
    let (_, log) = one(&e, lookup("read_file", &other, "anything"));
    assert!(!log.ok && log.note.contains("no está disponible"), "a folder that was not offered");
    assert!(!one(&e, lookup("list_dir", "", "")).1.ok);
}

#[cfg(unix)]
#[test]
fn a_link_that_points_outside_is_not_followed() {
    let p = Project::new();
    std::os::unix::fs::symlink(&p.outside, p.root.join("link.txt")).unwrap();
    let e = env(&p, None, None);
    assert!(!one(&e, lookup("read_file", &p.name(), "link.txt")).1.ok);
}

#[test]
fn binary_files_are_not_read_and_large_ones_are_cut_and_credentials_in_text_are_masked() {
    let p = Project::new();
    let e = env(&p, None, None);
    let (_, log) = one(&e, lookup("read_file", &p.name(), "image.bin"));
    assert!(!log.ok && log.note.contains("texto"));
    std::fs::write(p.root.join("big.txt"), "x".repeat(50_000)).unwrap();
    let (text, log) = one(&e, lookup("read_file", &p.name(), "big.txt"));
    assert!(log.ok && log.chars <= RESULT_CHARS + 20 && text.contains("[recortado]"));
    std::fs::write(p.root.join("notes.txt"), "export API_KEY=sk-abcdefghijklmnopqrstuvwx\n\u{1b}[31mcolor\u{1b}[0m\n").unwrap();
    let (text, _) = one(&e, lookup("read_file", &p.name(), "notes.txt"));
    assert!(!text.contains("sk-abcdefghijklmnop") && !text.contains('\u{1b}'), "{text}");
}

#[test]
fn search_finds_text_in_ordinary_files_only_and_reports_where() {
    let p = Project::new();
    let e = env(&p, None, None);
    let mut l = lookup("search", &p.name(), "");
    l.pattern = "Needle_Token".into();
    let (text, log) = one(&e, l.clone());
    assert!(log.ok);
    assert!(text.contains("README.md:2:") && text.contains("src/lib.rs:2:"), "{text}");
    for never in ["prod.env", "server.pem", "my_secrets.txt", ".git", "node_modules", "outside", "image.bin"] {
        assert!(!text.contains(never), "{never} was searched:\n{text}");
    }
    l.pattern = "ab".into();
    assert!(!one(&e, l.clone()).1.ok, "too short");
    l.pattern = "zzzz_not_there".into();
    assert!(one(&e, l.clone()).0.contains("sin coincidencias"));
    l.pattern = "x".repeat(101);
    assert!(!one(&e, l).1.ok, "too long");
    // A search can also be narrowed to a subfolder, but never out of the project.
    let mut sub = lookup("search", &p.name(), "src");
    sub.pattern = "needle".into();
    let (text, _) = one(&e, sub);
    assert!(text.contains("src/lib.rs") && !text.contains("README"));
}

#[test]
fn terminal_tail_and_memory_and_audit_are_read_only_views_of_what_radar_knows() {
    let p = Project::new();
    let mem = Memory::open_in_memory().unwrap();
    let key = p.name();
    mem.observe(&{ let mut e = crate::model::AgentEvent::new(crate::model::Agent::Claude, "s", 5, crate::model::Kind::TurnEnd); e.project = Some(key.clone()); e });
    mem.audit_insert(&crate::persistence::AuditEntry { id: "a".into(), timestamp: 9, action_kind: "term_write".into(), target_session: None, payload: "SECRET PAYLOAD".into(), approved_by_user: true, execution_status: "ok".into() }).unwrap();
    let t = Term;
    let e = env(&p, Some(&t), Some(&mem));
    let mut tail = lookup("terminal_tail", "", "");
    tail.target = "t-gs1".into();
    let (text, log) = one(&e, tail.clone());
    assert!(log.ok && text.contains("output of gs1"));
    assert!(!text.contains("sk-abcdefghijklmnop") && !text.contains('\u{1b}'), "{text}");
    tail.target = "t-ghost".into();
    assert!(!one(&e, tail).1.ok);
    let (text, log) = one(&e, lookup("memory", &key, ""));
    assert!(log.ok && text.contains("1 sessions recorded"), "{text}");
    assert!(!one(&e, lookup("memory", "C:\\other", "")).1.ok, "only offered folders");
    let (text, log) = one(&e, lookup("audit", "", ""));
    assert!(log.ok && text.contains("term_write sin clic".replace("sin clic", "autorizada").as_str()) && !text.contains("SECRET PAYLOAD"), "the audit view carries kinds and outcomes, not payloads: {text}");
    // Without the pieces they need, they refuse instead of failing.
    let bare = env(&p, None, None);
    assert!(!one(&bare, lookup("audit", "", "")).1.ok);
    assert!(!one(&bare, lookup("memory", &key, "")).1.ok);
}

#[test]
fn only_known_kinds_and_a_few_lookups_per_round_run_and_each_is_reported() {
    let p = Project::new();
    let e = env(&p, None, None);
    let many: Vec<RawLookup> = (0..6).map(|_| lookup("read_file", &p.name(), "README.md")).collect();
    let (text, logs) = run_round(&many, &e);
    assert_eq!(logs.len(), MAX_LOOKUPS_PER_ROUND);
    assert_eq!(text.matches("### lookup").count(), MAX_LOOKUPS_PER_ROUND);
    for bad in ["write_file", "run", "", "READ_FILE"] {
        let (text, logs) = run_round(&[lookup(bad, &p.name(), "README.md")], &e);
        assert!(!logs[0].ok && text.contains("refused"), "{bad:?}");
    }
}

#[test]
fn a_round_that_would_be_too_long_drops_the_extra_results() {
    let p = Project::new();
    for i in 0..3 { std::fs::write(p.root.join(format!("f{i}.txt")), "y".repeat(RESULT_CHARS)).unwrap(); }
    let e = env(&p, None, None);
    let l: Vec<RawLookup> = (0..3).map(|i| lookup("read_file", &p.name(), &format!("f{i}.txt"))).collect();
    let (text, logs) = run_round(&l, &e);
    assert!(text.chars().count() <= ROUND_CHARS + 600, "{}", text.chars().count());
    assert_eq!(logs.iter().filter(|l| l.ok).count(), 2);
    assert!(logs[2].note.contains("demasiado larga"));
}

#[test]
fn lookups_are_read_from_a_reply_leniently_and_the_context_lists_only_what_is_offered() {
    let reply = "```json\n{\"lookups\":[{\"kind\":\"read_file\",\"project\":\"/w/p\",\"path\":\"a.rs\",\"extra\":1},{\"kind\":\"audit\"}]}\n```";
    let l = extract_lookups(reply);
    assert_eq!((l.len(), l[0].kind.as_str(), l[0].path.as_str(), l[1].kind.as_str()), (2, "read_file", "a.rs", "audit"));
    assert!(extract_lookups("{\"observed\":[]}").is_empty() && extract_lookups("nope").is_empty());
    let list = Term.list().unwrap();
    let text = context_section(&["C:\\w\\p".to_owned()], &list);
    assert!(text.contains("- C:\\w\\p") && text.contains("- t-gs1"), "{text}");
    assert!(context_section(&[], &[]).contains("(none: no Radar terminal is open in a known folder)"));
}

#[test]
fn lookup_context_prioritizes_recent_refs_and_reports_incomplete_lists() {
    let template = Term.list().unwrap().remove(0);
    let list: Vec<_> = (0..40).map(|i| SessionInfo {
        id: format!("s{i:02}"), started_ms: i, ..template.clone()
    }).collect();
    let folders: Vec<_> = (0..40).map(|i| format!("C:\\repo-{i:02}")).collect();
    let text = context_section(&folders, &list);
    assert!(text.contains("- t-s39\n") && text.contains("- t-s08\n") && !text.contains("- t-s07\n"), "{text}");
    assert!(text.contains("terminals omitted: 8"), "{text}");
    assert!(text.contains("- C:\\repo-31\n") && text.contains("folders omitted: 8"), "{text}");

    let text = context_section(&["界".repeat(4_000)], &list);
    assert!(text.contains("folders omitted: 1") && !text.contains('界'), "{text}");
    assert!(text.contains("- t-s39\n") && text.chars().count() <= super::super::actions::SECTION_CHARS);
}

#[test]
fn more_secret_names_are_refused_and_a_name_with_a_stream_marker_is_not_followed() {
    let p = Project::new();
    let names = [".envrc", "prod.tfvars", "terraform.tfstate", "kubeconfig", "oauth_creds.json", "serviceAccountKey.json", "token.txt", "my_api_key.txt", ".pgpass", ".claude.json", ".bash_history", "deploy-token.json"];
    for n in names { std::fs::write(p.root.join(n), "NEEDLE_TOKEN hidden\n").unwrap(); }
    std::fs::create_dir_all(p.root.join(".config")).unwrap();
    std::fs::write(p.root.join(".config/x.txt"), "NEEDLE_TOKEN cfg\n").unwrap();
    let e = env(&p, None, None);
    for n in names.iter().chain([".config/x.txt", ".env::$DATA", "README.md:hidden"].iter()) {
        let (text, log) = one(&e, lookup("read_file", &p.name(), n));
        assert!(!log.ok, "{n}");
        assert!(!text.contains("NEEDLE_TOKEN hidden") && !text.contains("NEEDLE_TOKEN cfg"), "{n}");
    }
    let (listing, _) = one(&e, lookup("list_dir", &p.name(), ""));
    let (found, _) = one(&e, { let mut l = lookup("search", &p.name(), ""); l.pattern = "needle_token".into(); l });
    for n in names { assert!(!listing.lines().any(|l| l == n), "{n} listed"); }
    assert!(!found.contains("hidden") && !found.contains("cfg"), "{found}");
    assert!(one(&e, lookup("read_file", &p.name(), "README.md")).1.ok);
}

#[test]
fn source_identifiers_do_not_exempt_credentials_or_disguised_backups() {
    let p = Project::new();
    let e = env(&p, None, None);
    let code = ["history.rs", "chat_history.rs", "history_window.rs", "secret.rs", "secret_service.rs",
        "tokenizer.rs", "token_count.rs", "tokenizer.ts", "password_reset.py", "secret_scanner.rs", "credential_parser.ts"];
    let private = ["credentials.ts", "private_key.js", "prod.secrets.js", "secrets.py", ".env.ts", ".env.ts.bak",
        "credentials.ts.bak", "Access_Token.json", "token_dump.txt", "secret_store.json", "clientSecret.json",
        ".python_history", "auth.json", "token.json.old", "settings.local.json", "config/secret.json", "tokenizer_secrets.js"];
    std::fs::create_dir(p.root.join("config")).unwrap();
    for n in code {
        std::fs::write(p.root.join(n), "// module_marker source\n").unwrap();
        assert!(one(&e, lookup("read_file", &p.name(), n)).1.ok, "{n} is ordinary source");
    }
    for n in private {
        std::fs::write(p.root.join(n), "module_marker hidden\n").unwrap();
        let (text, log) = one(&e, lookup("read_file", &p.name(), n));
        assert!(!log.ok && !text.contains("module_marker hidden"), "{n}: {text}");
    }
    let (listing, _) = one(&e, lookup("list_dir", &p.name(), ""));
    let (found, _) = one(&e, RawLookup { pattern: "module_marker".into(), ..lookup("search", &p.name(), "") });
    for n in code { assert!(listing.contains(n) && found.contains(n), "{n}: {listing} {found}"); }
    assert!(!found.contains("module_marker hidden"), "{found}");
}

#[test]
fn a_source_like_directory_does_not_exempt_its_children_from_the_secret_guard() {
    let p = Project::new();
    let folder = "credential_parser.ts";
    let path = "credential_parser.ts/payload.txt";
    let canary = "DIRECTORY_CANARY_739";
    std::fs::create_dir(p.root.join(folder)).unwrap();
    std::fs::write(p.root.join(path), canary).unwrap();
    let e = env(&p, None, None);
    let roots = [p.name()];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(p.root.join(path), p.root.join("alias.txt")).unwrap();
        let (text, log) = one(&e, lookup("read_file", &p.name(), "alias.txt"));
        assert!(!log.ok && log.chars == 0 && !text.contains(canary), "{text}");
    }
    for query in [lookup("read_file", &p.name(), path), lookup("list_dir", &p.name(), folder)] {
        let local = local::run(&query, &roots, None, RESULT_CHARS);
        assert!(!local.ok && !local.text.contains(canary));
        let (text, log) = one(&e, query);
        assert!(!log.ok && log.chars == 0 && !text.contains(canary), "{text}");
    }
    for query in [lookup("list_dir", &p.name(), ""), RawLookup { pattern: "directory_canary".into(), ..lookup("search", &p.name(), "") }] {
        let local = local::run(&query, &roots, None, RESULT_CHARS);
        assert!(local.ok && !local.text.contains(folder) && !local.text.contains(canary), "{}", local.text);
        let (text, log) = one(&e, query);
        assert!(log.ok && !text.contains(folder) && !text.contains(canary), "{text}");
    }
}

#[test]
fn recursive_lookup_search_skips_reports_case_insensitively_but_direct_reads_work() {
    let p = Project::new();
    for dir in ["reports", "Reports"] {
        std::fs::create_dir_all(p.root.join(dir)).unwrap();
        std::fs::write(p.root.join(dir).join("old.log"), "REPORT_NEEDLE historical\n").unwrap();
    }
    std::fs::write(p.root.join("history.rs"), "REPORT_NEEDLE source\n").unwrap();
    let e = env(&p, None, None);
    let mut search = lookup("search", &p.name(), "");
    search.pattern = "REPORT_NEEDLE".into();
    let local = local::run(&search, &[p.name()], None, RESULT_CHARS);
    let (found, _) = one(&e, search);
    assert!(found.contains("history.rs"), "{found}");
    assert!(!found.contains("reports/") && !found.contains("Reports/"), "{found}");
    assert!(local.ok && local.text.contains("history.rs"), "{}", local.text);
    assert!(!local.text.contains("reports/") && !local.text.contains("Reports/"), "{}", local.text);
    for dir in ["reports", "Reports"] {
        let (text, log) = one(&e, lookup("read_file", &p.name(), &format!("{dir}/old.log")));
        assert!(log.ok && text.contains("REPORT_NEEDLE historical"), "{dir}: {text}");
    }
}

#[test]
fn a_folder_that_holds_much_more_than_one_project_is_not_a_lookup_root() {
    let p = Project::new();
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap();
    let broad = LookupEnv { folders: vec![home.to_string_lossy().into_owned()], terminals: None, memory: None, roots: vec![] };
    let (_, log) = one(&broad, lookup("list_dir", &home.to_string_lossy(), ""));
    assert!(!log.ok && log.note.contains("demasiado amplia"), "{log:?}");
    let root = LookupEnv { folders: vec![p.root.ancestors().last().unwrap().to_string_lossy().into_owned()], terminals: None, memory: None, roots: vec![] };
    let drive = p.root.ancestors().last().unwrap().to_string_lossy().into_owned();
    assert!(!one(&root, lookup("list_dir", &drive, "")).1.ok, "a drive root");
    let above = home.parent().map(|x| x.to_string_lossy().into_owned());
    if let Some(above) = above {
        let e = LookupEnv { folders: vec![above.clone()], terminals: None, memory: None, roots: vec![] };
        assert!(!one(&e, lookup("list_dir", &above, "")).1.ok, "a folder above home");
    }
    // A project inside home is fine.
    assert!(one(&env(&p, None, None), lookup("list_dir", &p.name(), "")).1.ok);
}

#[test]
fn a_folder_named_by_the_model_inside_a_root_is_checked_below_the_root_too() {
    let p = Project::new();
    std::fs::create_dir_all(p.root.join("app/.git")).unwrap();
    std::fs::write(p.root.join("app/.git/config"), "NEEDLE_TOKEN git config\n").unwrap();
    std::fs::write(p.root.join("app/readme.txt"), "fine\n").unwrap();
    let base = p.root.parent().unwrap().to_string_lossy().into_owned();
    let e = LookupEnv { folders: vec![], roots: vec![base.clone()], terminals: None, memory: None };
    let ok = one(&e, lookup("read_file", &format!("{base}/proj/app"), "readme.txt"));
    assert!(ok.1.ok, "{:?}", ok.1);
    let sneaky = one(&e, lookup("read_file", &format!("{base}/proj/app/.git"), "config"));
    assert!(!sneaky.1.ok && !sneaky.0.contains("NEEDLE_TOKEN"), "{:?}", sneaky);
    let listing = one(&e, lookup("list_dir", &format!("{base}/proj/app/.git"), ""));
    assert!(!listing.1.ok);
}

/// A path spelled with a drive letter as the platform spells it: `C:/w/x` is `/w/x` on Unix, where `C:` would be a folder name.
fn native(path: &str) -> String { if cfg!(windows) { path.to_owned() } else { path.replacen("C:/", "/", 1) } }

#[test]
fn the_strict_deny_list_checks_every_component_of_a_path_case_insensitively() {
    for denied in ["C:/w/.claude/proj", "C:/w/AppData/Local/x", "C:/w/APPDATA", "/h/.Gemini/p", "C:/w/.codex", "C:/w/.gentle-shell/x", "/h/.ssh", "C:/w/.claude./p", "C:/w/.CLAUDE /p", "C:/w/.git/modules/x", "C:/w/a:stream"] {
        assert!(denied_anywhere(Path::new(&native(denied))), "{denied}");
    }
    for fine in ["C:/w/GitHub/agent-radar", "/home/me/code/app", "C:/w/.tmp/x", "C:/w/src-tauri"] {
        assert!(!denied_anywhere(Path::new(&native(fine))), "{fine}");
    }
}

#[test]
fn the_strict_deny_list_matches_whole_components_not_ordinary_project_names() {
    for fine in ["C:/code/token-service", "C:/code/history-app", "C:/code/my-secret-santa", "C:/code/password-manager", "C:/code/auth-token",
        "C:/code/api-key-rotator", "C:/code/tokenizer", "C:/code/credentials", "C:/code/terraform-tfstate-tools", "/h/kubeconfig-gen"] {
        assert!(!denied_anywhere(Path::new(&native(fine))), "{fine}");
    }
    for denied in ["C:/code/.claude/p", "C:/code/x/.gemini", "C:/code/AppData", "C:/code/.claude./p"] {
        assert!(denied_anywhere(Path::new(&native(denied))), "{denied}");
    }
}

/// A document whose line 40 is one long paragraph that names someone far from its start, after more text than one
/// read returns.
fn long_document(p: &Project) {
    let mut text = String::new();
    for i in 1..=39 { text.push_str(&format!("Renglón {i}: {}\n", "texto de relleno del documento ".repeat(6))); }
    text.push_str(&format!("INICIO {} la encargada es Nicole Fuentes porque firma los estados de pago. FIN\n", "antecedentes del proceso; ".repeat(12)));
    for i in 41..=60 { text.push_str(&format!("Renglón {i}: cierre.\n")); }
    std::fs::write(p.root.join("doc.md"), text).unwrap();
}

#[test]
fn a_search_fragment_holds_the_match_wherever_it_sits_in_the_line() {
    let p = Project::new();
    long_document(&p);
    let e = env(&p, None, None);
    let mut l = lookup("search", &p.name(), "");
    l.pattern = "NICOLE".into();
    let (text, log) = one(&e, l);
    assert!(log.ok && text.contains("doc.md:40: …"), "{text}");
    assert!(text.contains("la encargada es Nicole Fuentes porque firma los estados de pago. FIN"), "{text}");
    assert!(!text.contains("INICIO"), "a long line is cut around the match, not from its start: {text}");
    // A short line is shown whole, as before; a credential beside the match stays masked.
    assert_eq!(fragment("  see NEEDLE_TOKEN here ", "needle_token"), "see NEEDLE_TOKEN here");
    let masked = fragment(&format!("{} api_key=sk-abcdefghijklmnopqrstuvwx junto a nicole {}", "a ".repeat(200), "b ".repeat(200)), "nicole");
    assert!(masked.contains("junto a nicole") && !masked.contains("sk-abcdefghijklmnop") && masked.chars().count() <= FRAGMENT_CHARS + 2, "{masked}");
}

#[test]
fn read_file_takes_a_line_or_an_offset_and_a_cut_page_names_how_to_continue() {
    let p = Project::new();
    long_document(&p);
    let e = env(&p, None, None);
    let ask = |extra: &str| extract_lookups(&format!(r#"{{"lookups":[{{"kind":"read_file","project":{},"path":"doc.md"{extra}}}]}}"#, serde_json::json!(p.name()))).remove(0);
    let (first, log) = one(&e, ask(""));
    assert!(log.ok && log.chars <= RESULT_CHARS && first.contains("Renglón 1:") && !first.contains("Nicole"), "{first}");
    assert!(first.contains("[recortado]") && first.contains("\"offset\": "), "{first}");
    for line in [r#","line":40"#, r#","line":"40""#] {
        let (text, log) = one(&e, ask(line));
        assert!(log.ok && text.contains("INICIO") && text.contains("Nicole Fuentes") && text.contains("FIN"), "{text}");
        assert!(text.contains("Renglón 39:") && text.contains("de 60") && !text.contains("Renglón 1:"), "{text}");
    }
    let offset: usize = first.split_once("\"offset\": ").unwrap().1.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap();
    let (next, _) = one(&e, ask(&format!(r#","offset":{offset}"#)));
    let last_of_first = first.lines().rev().find(|l| l.starts_with("Renglón")).unwrap();
    let first_of_next = next.lines().find(|l| l.starts_with("Renglón")).unwrap();
    let number = |l: &str| l["Renglón ".len()..].split(':').next().unwrap().parse::<usize>().unwrap();
    assert_eq!(number(first_of_next), number(last_of_first) + 1, "the next page starts where the first one stopped");
    let (past, log) = one(&e, ask(r#","line":61"#));
    assert!(!log.ok && past.contains("60 líneas"), "{past}");
    // A wrong type for the new fields does not lose the lookup: it reads from the start.
    assert!(one(&e, ask(r#","line":null,"offset":"x""#)).0.contains("Renglón 1:"));
}

// ---- U2: exact, paginated `read_file` (ranges and cursors) --------------------------------------------------------
use serde_json::{json, Value};

struct U2 { base: PathBuf, root: PathBuf, cursors: local::Cursors, memory: Memory }
impl U2 {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("agent-radar-u2-{}", uuid::Uuid::new_v4()));
        let root = base.join("proj");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(base.join("outside.txt"), "OUTSIDE_MARKER\n").unwrap();
        Self { base, root, cursors: local::Cursors::default(), memory: Memory::open_in_memory().unwrap() }
    }
    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) { std::fs::write(self.root.join(name), bytes).unwrap(); }
    fn known(&self) -> Vec<String> { vec![self.root.to_string_lossy().into_owned()] }
    fn raw(&self, args: Value, budget: usize) -> String { local::run_ranged(&args, &self.known(), budget, &self.cursors, Some(&self.memory)).json }
    fn raw_with_scan_limit(&self, args: Value, budget: usize, max_scan_bytes: usize) -> String {
        local::run_ranged_with_scan_limit(&args, &self.known(), budget, &self.cursors, Some(&self.memory), max_scan_bytes).json
    }
    fn call(&self, args: Value) -> Value { serde_json::from_str(&self.raw(args, 8192)).expect("valid JSON") }
    fn range(&self, path: &str, start: u32, end: u32) -> Value {
        self.call(json!({"folder": self.root, "path": path, "startLine": start, "endLine": end}))
    }
    fn range_with_scan_limit(&self, path: &str, start: u32, end: u32, max_scan_bytes: usize) -> Value {
        serde_json::from_str(&self.raw_with_scan_limit(json!({"folder": self.root, "path": path, "startLine": start, "endLine": end}), 8192, max_scan_bytes)).expect("valid JSON")
    }
    fn next(&self, path: &str, cursor: &str) -> Value { self.call(json!({"folder": self.root, "path": path, "cursor": cursor})) }
    fn next_with_scan_limit(&self, path: &str, cursor: &str, max_scan_bytes: usize) -> Value {
        serde_json::from_str(&self.raw_with_scan_limit(json!({"folder": self.root, "path": path, "cursor": cursor}), 8192, max_scan_bytes)).expect("valid JSON")
    }
    /// Every page of one range, following `next` until it is null.
    fn pages(&self, path: &str, start: u32, end: u32, budget: usize) -> Vec<Value> {
        self.pages_with_scan_limit(path, start, end, budget, local::MAX_SCAN_BYTES)
    }
    fn pages_with_scan_limit(&self, path: &str, start: u32, end: u32, budget: usize, max_scan_bytes: usize) -> Vec<Value> {
        let mut out = vec![serde_json::from_str::<Value>(&self.raw_with_scan_limit(json!({"folder": self.root, "path": path, "startLine": start, "endLine": end}), budget, max_scan_bytes)).unwrap()];
        while let Some(cursor) = out.last().unwrap()["next"].as_str().map(str::to_owned) {
            assert!(out.len() < 400, "pagination does not end");
            out.push(serde_json::from_str(&self.raw_with_scan_limit(json!({"folder": self.root, "path": path, "cursor": cursor}), budget, max_scan_bytes)).unwrap());
        }
        out
    }
    fn audits(&self) -> usize { self.memory.audit_list(1000).len() }
}
impl Drop for U2 { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.base); } }
fn u2_text(pages: &[Value]) -> String { pages.iter().map(|p| p["text"].as_str().unwrap()).collect() }

#[test]
fn u2_legacy_read_file_without_range_keys_is_unchanged() {
    let p = Project::new();
    for args in [json!({"folder":"x","path":"README.md"}), json!({"folder":"x","path":"README.md","startline":3}), json!({})] {
        assert!(!local::is_ranged(&args), "{args}");
    }
    for key in ["startLine", "endLine", "cursor"] { assert!(local::is_ranged(&json!({ key: null })), "{key}"); }
    let memory = Memory::open_in_memory().unwrap();
    let out = local::run(&lookup("read_file", &p.name(), "README.md"), &[p.name()], Some(&memory), RESULT_CHARS);
    assert!(out.ok, "{}", out.text);
    assert!(out.text.starts_with("### lookup 1 (read_file ") && out.text.ends_with(")\n# Demo\nsee NEEDLE_TOKEN here\n\n\n"), "{:?}", out.text);
}

#[test]
fn u2_lines_utf8_lf_crlf_and_final_line_without_newline() {
    let u = U2::new();
    u.put("mixed.txt", "á é\n😀 ñ\r\ntercera\n");
    let all = u.range("mixed.txt", 1, 3);
    assert_eq!(all, json!({"state":"ok","requested":{"startLine":1,"endLine":3},
        "covered":{"startLine":1,"endLine":3,"startsMidLine":false,"endsMidLine":false},
        "text":"á é\n😀 ñ\ntercera\n","eof":true,"next":null,"coverage":"complete","reason":null}));
    let before_eof = u.range("mixed.txt", 2, 2);
    assert_eq!(before_eof["text"], "😀 ñ\n");
    assert_eq!((before_eof["covered"]["startLine"].as_u64(), before_eof["covered"]["endLine"].as_u64()), (Some(2), Some(2)));
    assert_eq!((&before_eof["eof"], &before_eof["next"], &before_eof["coverage"], &before_eof["reason"]), (&json!(false), &Value::Null, &json!("complete"), &Value::Null));
    u.put("tail.txt", "uno\ndos");
    let tail = u.range("tail.txt", 1, 9);
    assert_eq!((tail["text"].as_str(), tail["covered"]["endLine"].as_u64(), &tail["eof"], &tail["next"]), (Some("uno\ndos"), Some(2), &json!(true), &Value::Null));
    assert_eq!(u.range("tail.txt", 2, 2)["text"], "dos");
    u.put("blank.txt", "a\n\nb\n");
    assert_eq!(u.range("blank.txt", 2, 2)["text"], "\n");
    assert_eq!(u.range("blank.txt", 4, 4)["covered"], Value::Null, "the trailing terminator makes no phantom line");
}

#[test]
fn u2_empty_file_and_ranges_past_eof_are_complete_and_empty() {
    let u = U2::new();
    u.put("empty.txt", "");
    u.put("two.txt", "a\nb\n");
    for (path, start) in [("empty.txt", 1), ("two.txt", 3), ("two.txt", 999)] {
        assert_eq!(u.range(path, start, start + 5), json!({"state":"ok","requested":{"startLine":start,"endLine":start + 5},
            "covered":null,"text":"","eof":true,"next":null,"coverage":"complete","reason":null}), "{path} {start}");
    }
    let crossing = u.range("two.txt", 2, 50);
    assert_eq!((crossing["text"].as_str(), crossing["covered"]["startLine"].as_u64(), crossing["covered"]["endLine"].as_u64()), (Some("b\n"), Some(2), Some(2)));
    assert_eq!((&crossing["eof"], &crossing["next"], &crossing["coverage"], &crossing["reason"]), (&json!(true), &Value::Null, &json!("complete"), &Value::Null));
}

#[test]
fn u2_width_200_is_accepted_and_201_refused() {
    let u = U2::new();
    u.put("many.txt", (1..=400).map(|n| format!("l{n}\n")).collect::<String>());
    let ok = u.range("many.txt", 10, 209);
    assert_eq!((ok["state"].as_str(), ok["covered"]["startLine"].as_u64(), ok["covered"]["endLine"].as_u64(), ok["coverage"].as_str()), (Some("ok"), Some(10), Some(209), Some("complete")));
    assert!(ok["text"].as_str().unwrap().starts_with("l10\n") && ok["text"].as_str().unwrap().ends_with("l209\n"));
    assert_eq!(u.raw(json!({"folder":u.root,"path":"many.txt","startLine":10,"endLine":210}), 8192), r#"{"state":"refused","reason":"invalid_range"}"#);
    assert_eq!(u.range("many.txt", 2_147_483_647, 2_147_483_647)["covered"], Value::Null, "the numeric edge is valid and past EOF");
}

/// A long line of text that is not hash-like, with multibyte letters and a CRLF.
fn u2_long(pad: usize) -> (String, String) {
    let line: String = format!("{}{}", "é".repeat(pad) + " ", (0..9000).map(|n| format!("áé😀w{n} ")).collect::<String>());
    (format!("{line}\r\nsegunda\n"), format!("{line}\nsegunda\n"))
}

#[test]
fn u2_a_line_longer_than_32_kib_paginates_to_eof_without_repeating_or_dropping_text() {
    let u = U2::new();
    for pad in (0..40).chain([8190, 8191, 8192, 8193, 8194, 31_743, 31_744, 31_745]) {
        let (raw, expected) = u2_long(pad);
        assert!(raw.len() > 32 * 1024);
        u.put("long.txt", &raw);
        let pages = u.pages("long.txt", 1, 2, 8192);
        assert!(pages.len() >= 5, "pad {pad}: {} pages", pages.len());
        assert_eq!(u2_text(&pages), expected, "pad {pad}");
        let last = pages.last().unwrap();
        assert_eq!((&last["eof"], &last["next"], &last["coverage"], &last["reason"]), (&json!(true), &Value::Null, &json!("complete"), &Value::Null), "pad {pad}");
        assert_eq!(pages[0]["covered"]["startsMidLine"], false);
        assert_eq!(pages[0]["covered"]["endsMidLine"], true);
        assert_eq!(pages[0]["reason"], "page_budget");
        assert_eq!(pages[1]["covered"]["startsMidLine"], true);
        assert!(pages.iter().all(|p| p["requested"] == json!({"startLine":1,"endLine":2})));
        assert!(pages.iter().all(|p| p.to_string().len() <= 8192 + 128 && p["text"].as_str().unwrap().len() < 8192));
    }
}

#[test]
fn u2_an_unbroken_line_is_never_cut_into_pieces_that_hide_a_credential() {
    let u = U2::new();
    u.put("blob.txt", "é".repeat(40_000));
    let pages = u.pages("blob.txt", 1, 1, 8192);
    assert_eq!(u2_text(&pages), "é".repeat(40_000), "text that cannot be a credential is delivered whole");
    u.put("hash.txt", format!("{}\n", "a1".repeat(30_000)));
    let pages = u.pages("hash.txt", 1, 1, 8192);
    assert!(!u2_text(&pages).contains("a1a1a1a1"), "hash-like pieces must not appear");
    assert!(pages.iter().any(|p| p["reason"] == "redacted"));
    assert_eq!(pages.last().unwrap()["eof"], true);
}

#[test]
fn u2_a_range_after_32_kib_succeeds_in_one_call_without_scan_budget() {
    let u = U2::new();
    u.put("big.txt", (1..=1000).map(|n| format!("line {n:04} {}\n", "w".repeat(88))).collect::<String>());
    let page = u.range("big.txt", 700, 701);
    assert_eq!(page["text"].as_str().unwrap(), format!("line 0700 {}\nline 0701 {}\n", "w".repeat(88), "w".repeat(88)), "{page}");
    assert_eq!((page["covered"]["startLine"].as_u64(), page["covered"]["endLine"].as_u64(), page["covered"]["startsMidLine"].as_bool(), page["covered"]["endsMidLine"].as_bool()), (Some(700), Some(701), Some(false), Some(false)));
    assert_eq!((&page["next"], &page["eof"], page["coverage"].as_str(), &page["reason"]), (&Value::Null, &json!(false), Some("complete"), &Value::Null), "{page}");

    // A range whose startLine falls just before a 31 KiB chunk boundary still returns the full range in one call.
    let boundary = u.range("big.txt", 318, 322);
    let expected_boundary: String = (318..=322).map(|n| format!("line {n:04} {}\n", "w".repeat(88))).collect();
    assert_eq!(boundary["text"].as_str().unwrap(), expected_boundary, "{boundary}");
    assert_eq!((&boundary["next"], boundary["coverage"].as_str(), &boundary["reason"]), (&Value::Null, Some("complete"), &Value::Null), "{boundary}");

    // Redaction context (BEHIND = 512 bytes) before startLine is preserved across streamed chunks.
    let mut with_secret: String = (1..=698).map(|n| format!("line {n:04} {}\n", "w".repeat(88))).collect();
    with_secret.push_str("password:\nSUPERSECRET_LINE_700\nafter\n");
    u.put("cred_late.txt", &with_secret);
    let late = u.range("cred_late.txt", 700, 700);
    assert!(!late["text"].as_str().unwrap().contains("SUPERSECRET_LINE_700"), "{late}");
    assert!(late["text"].as_str().unwrap().contains("[redacted]"), "{late}");
    assert_eq!((late["coverage"].as_str(), late["reason"].as_str(), &late["next"]), (Some("partial"), Some("redacted"), &Value::Null), "{late}");

    // A >32 KiB unbroken run on line 1 must not falsely mask line 2 after the newline delimiter.
    u.put("long_line1.txt", format!("{}\nplain line two\n", "a1".repeat(20_000)));
    let line2 = u.range("long_line1.txt", 2, 2);
    assert_eq!(line2["text"].as_str(), Some("plain line two\n"), "{line2}");
    assert_eq!((line2["coverage"].as_str(), &line2["reason"], &line2["next"]), (Some("complete"), &Value::Null, &Value::Null), "{line2}");

    // Binary NUL bytes in a later chunk still reject the file as not_text during stream-scanning.
    let mut bad = vec![b'a'; 35 * 1024];
    bad[33 * 1024] = 0;
    u.put("late_nul.txt", &bad);
    assert_eq!(u.raw(json!({"folder": u.root, "path": "late_nul.txt", "startLine": 2, "endLine": 2}), 8192), r#"{"state":"refused","reason":"not_text"}"#);
}

#[test]
fn u2_invalid_ranges_are_refused_without_echo_audit_or_cursor_changes() {
    let u = U2::new();
    u.put("a.txt", "one\ntwo\nthree\n");
    let folder = u.root.to_string_lossy().into_owned();
    let secret = "REJECTED_VALUE_77";
    let cases = vec![
        json!({"folder":folder,"path":"a.txt","startLine":0,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":-4,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":3,"endLine":1}),
        json!({"folder":folder,"path":"a.txt","startLine":1.5,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":1.0,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":1,"endLine":2_147_483_648u64}),
        json!({"folder":folder,"path":"a.txt","startLine":2_147_483_648u64,"endLine":2_147_483_648u64}),
        json!({"folder":folder,"path":"a.txt","startLine":secret,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":"2","endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":null,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":true,"endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":1}),
        json!({"folder":folder,"path":"a.txt","endLine":3}),
        json!({"folder":folder,"path":"a.txt","startLine":1,"endLine":3,"extra":secret}),
        json!({"folder":folder,"path":"a.txt","startLine":1,"endLine":3,"cursor":secret}),
        json!({"folder":folder,"path":"a.txt","startLine":1,"endLine":300}),
        json!({"folder":folder,"startLine":1,"endLine":3}),
        json!({"folder":folder,"path":7,"startLine":1,"endLine":3}),
    ];
    for args in cases {
        let out = u.raw(args.clone(), 8192);
        assert_eq!(out, r#"{"state":"refused","reason":"invalid_range"}"#, "{args}");
        assert!(!out.contains(secret) && !out.contains("a.txt"));
    }
    assert_eq!((u.audits(), u.cursors.len()), (0, 0), "validation failures leave no trace");
}

#[test]
fn u2_invalid_cursors_are_refused_and_cross_target_expired_and_stale_are_distinguished() {
    let u = U2::new();
    u.put("long.txt", u2_long(0).1);
    u.put("other.txt", "otro\n");
    let folder = u.root.to_string_lossy().into_owned();
    let invalid = r#"{"state":"refused","reason":"invalid_cursor"}"#;
    let unknown = format!("c-{}", "ab".repeat(16));
    for args in [
        json!({"folder":folder,"path":"long.txt","cursor":""}), json!({"folder":folder,"path":"long.txt","cursor":"REJECTED_VALUE_77"}),
        json!({"folder":folder,"path":"long.txt","cursor":unknown}), json!({"folder":folder,"path":"long.txt","cursor":5}),
        json!({"folder":folder,"path":"long.txt","cursor":null}), json!({"folder":folder,"path":"long.txt","cursor":unknown,"extra":1}),
    ] {
        let out = u.raw(args.clone(), 8192);
        assert_eq!(out, invalid, "{args}");
        assert!(!out.contains("REJECTED_VALUE_77"));
    }
    assert_eq!((u.audits(), u.cursors.len()), (0, 0));
    let first = u.range("long.txt", 1, 2);
    let cursor = first["next"].as_str().unwrap().to_owned();
    let (audits, held) = (u.audits(), u.cursors.len());
    assert_eq!(u.raw(json!({"folder":folder,"path":"other.txt","cursor":cursor}), 8192), invalid, "cursor of another file");
    assert_eq!(u.raw(json!({"folder":folder,"path":"long.txt","cursor":cursor,"startLine":1,"endLine":2}), 8192), r#"{"state":"refused","reason":"invalid_range"}"#);
    assert_eq!((u.audits(), u.cursors.len()), (audits, held), "refusals change neither audit nor cursors");
    assert_eq!(u.next("long.txt", &cursor)["state"], "ok", "a refused try does not consume the cursor");
    // Stale: the file changed after the cursor was issued.
    let (audits, held) = (u.audits(), u.cursors.len());
    u.put("long.txt", format!("{}!", u2_long(0).1));
    assert_eq!(u.raw(json!({"folder":folder,"path":"long.txt","cursor":cursor}), 8192), r#"{"state":"refused","reason":"stale_cursor"}"#);
    assert_eq!((u.audits(), u.cursors.len()), (audits, held), "a stale cursor changes neither audit nor cursors");
    // Expired: the bounded store forgets the oldest cursors.
    u.put("long.txt", u2_long(0).1);
    let old = u.range("long.txt", 1, 2)["next"].as_str().unwrap().to_owned();
    for _ in 0..70 { u.range("long.txt", 1, 2); }
    assert!(u.cursors.len() <= 64, "{}", u.cursors.len());
    assert_eq!(u.raw(json!({"folder":folder,"path":"long.txt","cursor":old}), 8192), invalid);
}

#[test]
fn u2_secret_binary_missing_and_unconfined_paths_return_no_content() {
    let u = U2::new();
    u.put("my_secrets.txt", "TOKEN=SECRET_FILE_MARKER\n");
    u.put("bin.dat", [b'a', 0, b'b', b'\n']);
    u.put("latin.txt", [b'o', b'k', 0xff, 0xfe, b'\n']);
    std::fs::create_dir_all(u.root.join("dir")).unwrap();
    let denied = r#"{"state":"refused","reason":"access_denied"}"#;
    let folder = u.root.to_string_lossy().into_owned();
    let outside = u.base.to_string_lossy().into_owned();
    for (folder_arg, path) in [(folder.clone(), "my_secrets.txt".to_owned()), (folder.clone(), "../outside.txt".to_owned()), (folder.clone(), u.base.join("outside.txt").to_string_lossy().into_owned()),
        (outside.clone(), "outside.txt".to_owned()), ("relative/dir".to_owned(), "a.txt".to_owned()), (folder.clone(), ".git/config".to_owned())] {
        let out = u.raw(json!({"folder":folder_arg,"path":path,"startLine":1,"endLine":2}), 8192);
        assert_eq!(out, denied, "{folder_arg} {path}");
    }
    assert_eq!(u.raw(json!({"folder":folder,"path":"bin.dat","startLine":1,"endLine":2}), 8192), r#"{"state":"refused","reason":"not_text"}"#);
    assert_eq!(u.raw(json!({"folder":folder,"path":"latin.txt","startLine":1,"endLine":2}), 8192), r#"{"state":"refused","reason":"not_text"}"#);
    assert_eq!(u.raw(json!({"folder":folder,"path":"dir","startLine":1,"endLine":2}), 8192), r#"{"state":"refused","reason":"not_text"}"#);
    assert_eq!(u.raw(json!({"folder":folder,"path":"missing.txt","startLine":1,"endLine":2}), 8192), r#"{"state":"unavailable","reason":"io_error"}"#);
}

#[test]
fn u2_a_valid_read_keeps_the_lookup_audit_and_never_counts_as_an_outside_read() {
    let u = U2::new();
    u.put("a.txt", "one\n");
    assert_eq!(u.audits(), 0);
    assert_eq!(u.range("a.txt", 1, 1)["text"], "one\n");
    let rows = u.memory.audit_list(10);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].action_kind.as_str(), rows[0].execution_status.as_str()), ("lookup", "ok"));
    assert!(rows[0].target_session.as_deref().is_some_and(|t| t.starts_with("read_file ")));
    u.put("my_secrets.txt", "x\n");
    u.range("my_secrets.txt", 1, 1);
    assert!(u.memory.audit_list(10).iter().all(|r| r.action_kind == "lookup"), "no read_outside_project row");
}

#[test]
fn u2_a_credential_split_across_a_page_boundary_is_never_delivered() {
    let u = U2::new();
    let secret = "ghp_ZXCVBNMASDFGHJKLQWERTYUIOP0123456789";
    for pad in (8000..8250).step_by(5) {
        let body = format!("{}{secret} tail\npassword: hunter2SENTINEL end\n", "ab ".repeat(pad / 3));
        u.put("cred.txt", &body);
        let pages = u.pages("cred.txt", 1, 3, 8192);
        let text = u2_text(&pages);
        for leak in ["ZXCVBNMASD", "RTYUIOP0123", "hunter2SENT", "0123456789"] { assert!(!text.contains(leak), "pad {pad}: {leak} leaked"); }
        assert!(text.contains("[redacted]") && text.contains("tail"), "pad {pad}");
        assert!(pages.iter().any(|p| p["reason"] == "redacted"), "pad {pad}: redaction must be reported");
        assert!(pages.iter().all(|p| p["coverage"] == "partial" || !p["text"].as_str().unwrap().contains("[redacted]")));
    }
}

#[test]
fn u2_the_json_always_fits_the_caller_budget_and_a_tiny_budget_fails_boundedly() {
    let u = U2::new();
    let expected = (1..=200).map(|n| format!("línea {n} con 😀 y \"comillas\" y \\barras\n")).collect::<String>();
    u.put("many.txt", &expected);
    for budget in [700, 1500, 4000] {
        let pages = u.pages("many.txt", 1, 200, budget);
        assert!(pages.len() > 1);
        for page in &pages { assert!(page.to_string().len() <= budget + 40, "budget {budget}"); }
        let raw = u.raw(json!({"folder":u.root,"path":"many.txt","startLine":1,"endLine":200}), budget);
        assert!(raw.len() <= budget, "{} > {budget}", raw.len());
        assert_eq!(u2_text(&pages), expected);
    }
    assert_eq!(u.raw(json!({"folder":u.root,"path":"many.txt","startLine":1,"endLine":200}), 60), r#"{"state":"unavailable","reason":"page_budget"}"#);
}

#[test]
fn u2_pem_private_key_longer_than_context_window_is_never_leaked_in_single_streamed_call() {
    let u = U2::new();
    let body = (0..40).map(|n| format!("{}{n:02}\n", "MIIEowIBAAKCAQEA".repeat(4))).collect::<String>();
    let filler = format!("{}\n", "lorem ipsum ".repeat(21)).repeat(119);
    u.put("notes.txt", format!("start\n{filler}-----BEGIN RSA PRIVATE KEY-----\n{body}SHORT_PEM_TAIL\n-----END RSA PRIVATE KEY-----\nafter_pem_marker\n"));
    let pages = u.pages("notes.txt", 150, 200, 8192);
    assert_eq!(pages.len(), 1, "reading past 32 KiB within 2 MiB completes in one call: {pages:?}");
    let text = u2_text(&pages);
    assert!(!text.contains("SHORT_PEM_TAIL") && !text.contains("MIIEow") && !text.contains("END RSA PRIVATE KEY"), "{text}");
    assert!(text.contains("after_pem_marker"));
    let last = pages.last().unwrap();
    assert_eq!((last["coverage"].as_str(), last["reason"].as_str()), (Some("partial"), Some("redacted")));
}

#[test]
fn u2_crossing_max_scan_bytes_emits_scan_budget_cursor_and_redacts_pem_across_pages() {
    let u = U2::new();
    u.put("big.txt", (1..=1000).map(|n| format!("line {n:04} {}\n", "w".repeat(88))).collect::<String>());
    for limit in [local::SCAN_BYTES, 64 * 1024] {
        let first = u.range_with_scan_limit("big.txt", 700, 701, limit);
        assert_eq!((&first["covered"], first["text"].as_str(), &first["eof"], first["coverage"].as_str(), first["reason"].as_str()), (&Value::Null, Some(""), &json!(false), Some("partial"), Some("scan_budget")), "limit {limit}: {first}");
        assert!(first["next"].as_str().is_some_and(|c| !c.is_empty()));
        assert_eq!(first["requested"], json!({"startLine":700,"endLine":701}));
        let mut page = first;
        let mut calls = 1;
        while page["covered"].is_null() {
            let cursor = page["next"].as_str().expect("a cursor while scanning").to_owned();
            assert_eq!(page["reason"], "scan_budget");
            page = u.next_with_scan_limit("big.txt", &cursor, limit);
            calls += 1;
            assert!(calls <= 5, "no forward progress for limit {limit}");
        }
        assert!(calls >= 2);
        assert_eq!(page["text"].as_str().unwrap(), format!("line 0700 {}\nline 0701 {}\n", "w".repeat(88), "w".repeat(88)));
        assert_eq!((page["covered"]["startLine"].as_u64(), page["covered"]["endLine"].as_u64(), page["covered"]["startsMidLine"].as_bool()), (Some(700), Some(701), Some(false)));
        assert_eq!((&page["next"], &page["eof"], page["coverage"].as_str()), (&Value::Null, &json!(false), Some("complete")));
    }

    // Crossing max_scan_bytes with a tiny JSON budget must fail boundedly without leaking a cursor.
    let held_before = u.cursors.len();
    assert_eq!(
        u.raw_with_scan_limit(json!({"folder": u.root, "path": "big.txt", "startLine": 700, "endLine": 701}), 60, local::SCAN_BYTES),
        r#"{"state":"unavailable","reason":"page_budget"}"#,
    );
    assert_eq!(u.cursors.len(), held_before, "failed page_budget must not leak a cursor");

    // Crossing max_scan_bytes inside a PEM private key still redacts the key across cursor pages.
    let body = (0..40).map(|n| format!("{}{n:02}\n", "MIIEowIBAAKCAQEA".repeat(4))).collect::<String>();
    let filler = format!("{}\n", "lorem ipsum ".repeat(21)).repeat(119);
    u.put("notes.txt", format!("start\n{filler}-----BEGIN RSA PRIVATE KEY-----\n{body}SHORT_PEM_TAIL\n-----END RSA PRIVATE KEY-----\nafter_pem_marker\n"));
    let pages = u.pages_with_scan_limit("notes.txt", 150, 200, 8192, local::SCAN_BYTES);
    assert_eq!(pages[0]["reason"], "scan_budget", "the key must start inside the first 31 KiB window and end after it");
    let text = u2_text(&pages);
    assert!(!text.contains("SHORT_PEM_TAIL") && !text.contains("MIIEow") && !text.contains("END RSA PRIVATE KEY"), "{text}");
    assert!(text.contains("after_pem_marker"));
    let last = pages.last().unwrap();
    assert_eq!((last["coverage"].as_str(), last["reason"].as_str()), (Some("partial"), Some("redacted")));
}

#[test]
fn u2_forced_mid_run_cut_ending_in_sensitive_key_still_redacts_following_value() {
    for line in [format!("{}_password: SUPERSECRET_LEAK\n", "a".repeat(8150)), format!("\"{}_password\": \"SUPERSECRET_LEAK\"\n", "a".repeat(8150))] {
        let u = U2::new();
        u.put("k.txt", &line);
        let pages = u.pages("k.txt", 1, 1, 8192);
        assert!(pages.len() > 1, "the line must be cut");
        assert!(!u2_text(&pages).contains("SUPERSECRET_LEAK"), "{line:.20}");
        assert_eq!(pages.last().unwrap()["reason"], "redacted");
    }
}

// ---- Unix system directories (S10): the local read guard ---------------------------------------------------------------
#[cfg(unix)]
mod unix_system_dirs {
    use super::*;
    use crate::platform_paths::UNIX_SYSTEM_DIRS;

    #[test]
    fn a_local_read_never_permits_a_system_directory_or_anything_under_it() {
        for dir in UNIX_SYSTEM_DIRS {
            for text in [format!("/{dir}"), format!("/{dir}/child"), format!("/{dir}/a/b.txt"), format!("/tmp/../{dir}/x")] {
                assert!(!local::permitted(Path::new(&text), false), "{text}");
                assert!(!local::permitted(Path::new(&text), true), "{text} (real)");
            }
        }
    }

    #[test]
    fn a_local_read_compares_whole_case_sensitive_components_and_keeps_tmp_and_the_home_folder() {
        for fine in ["/etcetera", "/etc-old/x", "/Etc", "/ETC/hosts", "/usr2/x", "/tmp", "/tmp/x", "/tmp/var/x", "/home/aether/project/etc/x", "/mnt/data/usr"] {
            assert!(local::permitted(Path::new(fine), false), "{fine}");
        }
    }

    #[test]
    fn list_dir_and_read_file_refuse_the_system_directories_that_exist_here() {
        let p = Project::new();
        let memory = Memory::open_in_memory().unwrap();
        for dir in UNIX_SYSTEM_DIRS.map(|d| format!("/{d}")).iter().filter(|d| Path::new(d).is_dir()) {
            let listing = local::run(&lookup("list_dir", &p.name(), dir), &[p.name()], Some(&memory), RESULT_CHARS);
            assert!(!listing.ok && listing.text.contains("refused: lectura local no disponible o ruta no permitida"), "{dir}: {}", listing.text);
            assert_eq!(listing.outside_reads, 0, "{dir}");
        }
        let file = local::run(&lookup("read_file", &p.name(), "/etc/os-release"), &[p.name()], Some(&memory), RESULT_CHARS);
        assert!(!file.ok && file.outside_reads == 0, "{}", file.text);
        assert!(memory.audit_list(100).is_empty(), "a refused read leaves no audit trail of an access");
    }

    #[test]
    fn a_read_outside_the_project_in_tmp_is_still_allowed() {
        let p = Project::new();
        let memory = Memory::open_in_memory().unwrap();
        let outside = p.outside.to_string_lossy().into_owned();
        let out = local::run(&lookup("read_file", &p.name(), &outside), &[p.name()], Some(&memory), RESULT_CHARS);
        assert!(out.ok && out.text.contains("NEEDLE_TOKEN outside") && out.outside_reads == 1, "{}", out.text);
    }

    #[test]
    fn a_project_lookup_never_opens_a_folder_inside_a_system_directory() {
        for dir in UNIX_SYSTEM_DIRS.map(|d| format!("/{d}")).iter().filter(|d| Path::new(d).is_dir()) {
            let e = LookupEnv { folders: vec![dir.clone()], roots: vec![], terminals: None, memory: None };
            let (text, logs) = run_round(&[lookup("list_dir", dir, "")], &e);
            assert!(!logs[0].ok && text.contains("esa carpeta es del sistema"), "{dir}: {text}");
        }
    }

    #[test]
    fn a_link_inside_the_project_that_leads_into_etc_is_refused() {
        let p = Project::new();
        std::os::unix::fs::symlink("/etc", p.root.join("etc-link")).unwrap();
        let memory = Memory::open_in_memory().unwrap();
        for (kind, path) in [("list_dir", "etc-link"), ("read_file", "etc-link/os-release")] {
            let out = local::run(&lookup(kind, &p.name(), path), &[p.name()], Some(&memory), RESULT_CHARS);
            assert!(!out.ok, "{kind} {path}: {}", out.text);
        }
    }
}

// ---- Aether's own folders (T7, closes L20a): the local read and the project lookups --------------------------------------
#[cfg(unix)]
mod aether_data_dirs {
    use super::*;
    use crate::platform_paths::fixture::Fixture;
    use crate::platform_paths::with_env_for_test;

    #[test]
    fn the_name_guards_refuse_aether_s_folders_and_anything_under_them_and_keep_the_siblings() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    for path in [folder.clone(), folder.join("child"), folder.join("aether.db"), folder.join("a/b/c.txt")] {
                        assert!(agent_data_path(&path), "{mode:?} agent_data_path {path:?}");
                        assert!(denied_anywhere(&path), "{mode:?} denied_anywhere {path:?}");
                        assert!(!local::permitted(&path, false), "{mode:?} permitted {path:?}");
                        assert!(!local::permitted(&path, true), "{mode:?} permitted (real) {path:?}");
                    }
                }
                for folder in fx.allowed(mode) {
                    for path in [folder.clone(), folder.join("notes.txt")] {
                        assert!(!agent_data_path(&path), "{mode:?} agent_data_path {path:?}");
                        assert!(!denied_anywhere(&path), "{mode:?} denied_anywhere {path:?}");
                    }
                }
                assert!(local::permitted(&fx.home.join(".local/share/aether-notes/notes.txt"), false), "a sibling is an ordinary file");
                assert!(local::permitted(&fx.home.join(".local/share/other/notes.txt"), false));
            });
        }
    }

    #[test]
    fn a_local_read_of_the_database_or_a_listing_of_aether_s_folders_is_refused_and_a_sibling_is_read() {
        let fx = Fixture::new();
        let project = fx.home.join("projects/app").to_string_lossy().into_owned();
        let memory = Memory::open_in_memory().unwrap();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    for (kind, path) in [("read_file", folder.join("aether.db")), ("list_dir", folder.clone()), ("search", folder.clone())] {
                        let out = local::run(&lookup(kind, &project, &path.to_string_lossy()), &[project.clone()], Some(&memory), RESULT_CHARS);
                        assert!(!out.ok && out.outside_reads == 0 && !out.text.contains("contenido"), "{mode:?} {kind} {path:?}: {}", out.text);
                    }
                }
                let sibling = fx.home.join(".local/share/aether-notes/notes.txt");
                let out = local::run(&lookup("read_file", &project, &sibling.to_string_lossy()), &[project.clone()], Some(&memory), RESULT_CHARS);
                assert!(out.ok && out.text.contains("contenido") && out.outside_reads == 1, "{mode:?}: {}", out.text);
            });
        }
        assert!(memory.audit_list(100).iter().all(|row| row.execution_status != "refused" || row.payload.is_empty()));
    }

    #[test]
    fn a_project_lookup_never_opens_aether_s_folders_whether_the_project_is_the_folder_or_holds_it() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    let parent = folder.parent().unwrap().to_string_lossy().into_owned();
                    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
                    for (project, rel) in [(folder.to_string_lossy().into_owned(), String::new()), (folder.to_string_lossy().into_owned(), "aether.db".to_owned()),
                        (parent, name.clone()), (folder.parent().unwrap().to_string_lossy().into_owned(), format!("{name}/aether.db"))] {
                        let e = LookupEnv { folders: vec![project.clone()], roots: vec![], terminals: None, memory: None };
                        for kind in ["list_dir", "read_file"] {
                            let (text, logs) = run_round(&[lookup(kind, &project, &rel)], &e);
                            assert!(!logs[0].ok && !text.contains("contenido"), "{mode:?} {kind} {project} {rel}: {text}");
                        }
                    }
                }
                for folder in fx.allowed(mode) {
                    let project = folder.to_string_lossy().into_owned();
                    let e = LookupEnv { folders: vec![project.clone()], roots: vec![], terminals: None, memory: None };
                    let (text, logs) = run_round(&[lookup("list_dir", &project, "")], &e);
                    assert!(logs[0].ok, "{mode:?} {project}: {text}");
                }
            });
        }
    }

    #[test]
    fn a_project_found_under_a_saved_root_is_refused_when_it_is_aether_s_folder() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    let root = folder.parent().unwrap().to_string_lossy().into_owned();
                    let project = folder.to_string_lossy().into_owned();
                    let e = LookupEnv { folders: vec![], roots: vec![root], terminals: None, memory: None };
                    let (text, logs) = run_round(&[lookup("list_dir", &project, "")], &e);
                    assert!(!logs[0].ok, "{mode:?} {project}: {text}");
                }
            });
        }
    }
}

#[cfg(windows)]
#[test]
fn on_windows_the_aether_data_rule_adds_nothing_and_the_appdata_component_still_refuses() {
    for text in [r"C:\Users\u\.local\share\aether\x", r"C:\Users\u\.local\state\aether"] {
        assert!(!agent_data_path(Path::new(text)), "{text}");
        assert!(!denied_anywhere(Path::new(text)), "{text}");
    }
    assert!(denied_anywhere(Path::new(r"C:\Users\u\AppData\Roaming\dev.diegocortes.agentradar")));
}

// ---- Documents (odd/tasks/aether-documents-and-images.md S1-S3) -----------------------------------------------------
use super::documents::tests as fixtures;

fn put_documents(u: &U2) {
    u.put("oferta.pdf", fixtures::pdf(&["Carta de oferta\nRenta bruta: 1.850.000 DOC_NEEDLE"], false));
    u.put("carta.docx", fixtures::docx(&fixtures::para("Le ofrecemos el cargo DOC_NEEDLE"), None));
    u.put("plan.xlsx", fixtures::xlsx(&[("Resumen", &[&["Concepto", "Monto"], &["Sueldo", "1850000"]])]));
    u.put("escaneo.pdf", fixtures::pdf(&[""], false));
    u.put("notas.txt", "DOC_NEEDLE en texto\n");
}

#[test]
fn aether_read_file_hands_pdf_docx_and_xlsx_over_as_text_through_the_same_checks_and_audit() {
    let u = U2::new();
    put_documents(&u);
    let project = u.root.to_string_lossy().into_owned();
    let read = |path: &str| local::run(&lookup("read_file", &project, path), &u.known(), Some(&u.memory), RESULT_CHARS);
    let pdf = read("oferta.pdf");
    assert!(pdf.ok && pdf.text.contains("[PDF · 1 página(s)") && pdf.text.contains("Renta bruta: 1.850.000"), "{}", pdf.text);
    assert!(!pdf.text.contains("%PDF") && !pdf.text.contains("[líneas"), "a short document comes whole: {}", pdf.text);
    let docx = read("carta.docx");
    assert!(docx.ok && docx.text.contains("Le ofrecemos el cargo DOC_NEEDLE"), "{}", docx.text);
    let xlsx = read("plan.xlsx");
    assert!(xlsx.ok && xlsx.text.contains("fila 2: Sueldo | 1850000"), "{}", xlsx.text);
    let scan = read("escaneo.pdf");
    assert!(!scan.ok && scan.text.contains("refused: el PDF (1 página(s)) no tiene texto extraíble") && scan.text.contains("OCR"), "{}", scan.text);
    let rows = u.memory.audit_list(10);
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert!(rows.iter().all(|r| r.action_kind == "lookup"), "{rows:?}");
    assert!(rows.iter().any(|r| r.execution_status == "refused"), "{rows:?}");
}

#[test]
fn a_document_holding_a_credential_is_masked_like_a_text_file() {
    let u = U2::new();
    u.put("config.pdf", fixtures::pdf(&["api_key=sk-abcdefghijklmnopqrstuvwx"], false));
    let out = local::run(&lookup("read_file", &u.root.to_string_lossy(), "config.pdf"), &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(out.ok && !out.text.contains("sk-abcdefghijklmnopqrstuvwx"), "{}", out.text);
}

#[test]
fn a_document_named_like_a_secret_is_still_refused_before_it_is_opened() {
    let u = U2::new();
    u.put("my_secrets.pdf", fixtures::pdf(&["DOC_NEEDLE"], false));
    let out = local::run(&lookup("read_file", &u.root.to_string_lossy(), "my_secrets.pdf"), &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(!out.ok && !out.text.contains("DOC_NEEDLE"), "{}", out.text);
}

#[test]
fn a_search_reads_text_files_and_names_the_documents_it_does_not_open() {
    let u = U2::new();
    put_documents(&u);
    let mut search = lookup("search", &u.root.to_string_lossy(), "");
    search.pattern = "DOC_NEEDLE".into();
    let out = local::run(&search, &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(out.ok && out.text.contains("notas.txt:1:"), "{}", out.text);
    assert!(out.text.contains("4 archivo(s) PDF, Word u hoja de cálculo, que la búsqueda no abre (léelos con read_file)"), "{}", out.text);
    assert!(!out.text.contains("oferta.pdf:"), "{}", out.text);
}

#[test]
fn a_ranged_read_of_a_document_is_refused_as_a_document_and_a_plain_binary_stays_not_text() {
    let u = U2::new();
    put_documents(&u);
    u.put("bin.dat", [b'a', 0, b'b', b'\n']);
    for path in ["oferta.pdf", "carta.docx", "plan.xlsx"] {
        assert_eq!(u.raw(json!({"folder": u.root, "path": path, "startLine": 1, "endLine": 5}), 8192), r#"{"state":"refused","reason":"document"}"#, "{path}");
    }
    assert_eq!(u.raw(json!({"folder": u.root, "path": "bin.dat", "startLine": 1, "endLine": 2}), 8192), r#"{"state":"refused","reason":"not_text"}"#);
}

#[test]
fn the_legacy_read_file_lookup_also_reads_documents_and_its_search_skips_them() {
    let p = Project::new();
    std::fs::write(p.root.join("oferta.pdf"), fixtures::pdf(&["Carta de oferta NEEDLE_TOKEN"], false)).unwrap();
    std::fs::write(p.root.join("libro.xlsx"), fixtures::xlsx(&[("Hoja1", &[&["NEEDLE_TOKEN", "1"]])])).unwrap();
    let e = env(&p, None, None);
    let (text, log) = one(&e, lookup("read_file", &p.name(), "oferta.pdf"));
    assert!(log.ok && text.contains("Carta de oferta NEEDLE_TOKEN") && !text.contains("%PDF"), "{text}");
    let (text, log) = one(&e, lookup("read_file", &p.name(), "libro.xlsx"));
    assert!(log.ok && text.contains("fila 1: NEEDLE_TOKEN | 1"), "{text}");
    let mut search = lookup("search", &p.name(), "");
    search.pattern = "needle_token".into();
    let (text, _) = one(&e, search);
    assert!(!text.contains("oferta.pdf") && !text.contains("libro.xlsx") && text.contains("README.md"), "{text}");
}

#[test]
fn a_text_file_that_mentions_the_pdf_header_is_still_read_as_text() {
    let p = Project::new();
    let notes = "# Notas\n\nUn PDF empieza por `%PDF-1.7` en sus primeros bytes.\nNEEDLE_TOKEN notas\n";
    std::fs::write(p.root.join("notes.md"), notes).unwrap();
    let e = env(&p, None, None);
    let (text, log) = one(&e, lookup("read_file", &p.name(), "notes.md"));
    assert!(log.ok && text.contains("Un PDF empieza por"), "{log:?} {text}");
    let (text, _) = one(&e, RawLookup { kind: "search".into(), project: p.name(), pattern: "NEEDLE_TOKEN notas".into(), ..Default::default() });
    assert!(text.contains("notes.md"), "{text}");
}

/// QA 2026-12-21, finding 2: a failed local read only said «lectura local no disponible o ruta no permitida», to the
/// model and to the tool history alike. The history now gets the check that stopped it; the model text is unchanged.
#[test]
fn a_failed_local_read_names_its_cause_for_the_history_and_keeps_the_public_reason() {
    let p = Project::new();
    let memory = Memory::open_in_memory().unwrap();
    let run = |kind: &str, path: &str, pattern: &str| local::run(
        &RawLookup { kind: kind.into(), project: p.name(), path: path.into(), pattern: pattern.into(), ..Default::default() },
        &[p.name()], Some(&memory), RESULT_CHARS);
    let gone = p.root.join("gone.md").to_string_lossy().into_owned();
    let refused = "refused: lectura local no disponible o ruta no permitida";
    for (kind, path, pattern, cause, argument, public) in [
        ("list_dir", "docs/missing", "", "La ruta no existe o no está permitida", Some("docs/missing"), refused),
        ("read_file", gone.as_str(), "", "La ruta no existe o no está permitida", None, refused),
        ("search", "nope", "NEEDLE", "La ruta no existe o no está permitida", Some("nope"), refused),
        ("list_dir", "README.md", "", "No es una carpeta", Some("README.md"), refused),
        ("read_file", "src", "", "No es un archivo", Some("src"), refused),
        // Protected names are judged by name alone: their cause never says whether they exist, and they are not kept.
        ("read_file", ".env", "", "Ruta protegida o no válida", None, refused),
        ("read_file", "missing.pem", "", "Ruta protegida o no válida", None, refused),
        ("list_dir", "../proj", "", "Ruta protegida o no válida", None, refused),
        ("read_file", "image.bin", "", "No es un archivo de texto", Some("image.bin"), "refused: no es un archivo de texto"),
        ("search", "", "ab", "El texto a buscar debe tener entre 3 y 100 caracteres", None, "refused: el texto a buscar debe tener"),
        ("audit", "README.md", "", "Herramienta local desconocida", Some("README.md"), refused),
    ] {
        let out = run(kind, path, pattern);
        assert!(!out.ok, "{kind} {path}");
        assert_eq!((out.cause, out.argument.as_deref()), (Some(cause), argument), "{kind} {path}");
        assert!(out.text.contains(public), "{kind} {path}: {}", out.text);
        if public == refused { assert!(!out.text.contains(cause), "the model text names no cause: {}", out.text); }
    }
    for (kind, path, pattern) in [("read_file", "README.md", ""), ("list_dir", "src", ""), ("search", "", "NEEDLE")] {
        let out = run(kind, path, pattern);
        assert!(out.ok && out.cause.is_none() && out.argument.is_none(), "{kind} {path}: {}", out.text);
    }
}

fn utf16le_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[test]
fn utf16le_bom_log_reads_as_text_and_redacts_secrets() {
    let u = U2::new();
    let content = "Inicio sesión 🚀\r\napi_key=sk-1234567890abcdef1234567890\r\nfin del log\r\n";
    u.put("base-claude.log", utf16le_bom(content));
    u.put("my_secrets.log", utf16le_bom("secret=never-read\r\n"));
    let project = u.root.to_string_lossy().into_owned();

    let out = local::run(&lookup("read_file", &project, "base-claude.log"), &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(out.ok, "{}", out.text);
    assert!(out.text.contains("Inicio sesión 🚀") && out.text.contains("fin del log"), "{}", out.text);
    assert!(out.text.contains("[redacted]"), "{}", out.text);
    assert!(!out.text.contains("sk-1234567890abcdef1234567890"), "{}", out.text);
    assert!(!out.text.contains('\r'), "control characters must be stripped: {:?}", out.text);

    // Search over the same UTF-16LE BOM log finds lines and preserves redaction.
    let mut search = lookup("search", &project, "");
    search.pattern = "Inicio".into();
    let found = local::run(&search, &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(found.ok && found.text.contains("base-claude.log:1:"), "{}", found.text);

    // Secret-named UTF-16LE files are still refused before opening.
    let secret = local::run(&lookup("read_file", &project, "my_secrets.log"), &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(!secret.ok && !secret.text.contains("never-read"), "{}", secret.text);

    // Legacy lookup path decodes UTF-16LE BOM and masks secrets too.
    let p = Project::new();
    std::fs::write(p.root.join("base-claude.log"), utf16le_bom(content)).unwrap();
    let e = env(&p, None, None);
    let (text, log) = one(&e, lookup("read_file", &p.name(), "base-claude.log"));
    assert!(log.ok && text.contains("Inicio sesión 🚀") && text.contains("[redacted]"), "{text}");
    assert!(!text.contains("sk-1234567890abcdef1234567890"), "{text}");
}

#[test]
fn utf16le_bom_rejects_odd_length_unpaired_surrogates_and_embedded_nul() {
    assert_eq!(decode_utf16le_bom(&[0xFF, 0xFE]), Some(String::new()));
    let cases: [(&str, &[u8]); 4] = [
        ("odd.log", &[0xFF, 0xFE, b'a']),
        // Unpaired high surrogate with no 0x00 bytes must still fail as not text.
        ("high_surrogate.log", &[0xFF, 0xFE, 0x01, 0xD8]),
        ("low_surrogate.log", &[0xFF, 0xFE, 0x00, 0xDC]),
        ("embedded_nul.log", &[0xFF, 0xFE, b'o', 0x00, 0x00, 0x00, b'k', 0x00]),
    ];
    let u = U2::new();
    let project = u.root.to_string_lossy().into_owned();
    for (name, raw) in cases {
        assert_eq!(decode_utf16le_bom(raw), None, "{name}");
        u.put(name, raw);
        let out = local::run(&lookup("read_file", &project, name), &u.known(), Some(&u.memory), RESULT_CHARS);
        assert!(!out.ok, "{name}: {}", out.text);
        assert!(out.text.contains("refused: no es un archivo de texto"), "{name}: {}", out.text);
        assert_eq!(out.cause, Some("No es un archivo de texto"), "{name}");
    }
}

#[test]
fn non_bom_ff_fe_at_offset_two_is_still_rejected() {
    let latin = [b'o', b'k', 0xFF, 0xFE, b'\n'];
    let binary_offset2 = [b'o', b'k', 0xFF, 0xFE, b'a', 0x00];
    assert_eq!(decode_utf16le_bom(&latin), None);
    assert_eq!(decode_utf16le_bom(&binary_offset2), None);

    let u = U2::new();
    u.put("latin.txt", latin);
    u.put("offset2.bin", binary_offset2);
    let project = u.root.to_string_lossy().into_owned();
    assert_eq!(
        u.raw(json!({"folder": project, "path": "latin.txt", "startLine": 1, "endLine": 2}), 8192),
        r#"{"state":"refused","reason":"not_text"}"#
    );
    let out = local::run(&lookup("read_file", &project, "offset2.bin"), &u.known(), Some(&u.memory), RESULT_CHARS);
    assert!(!out.ok && out.text.contains("refused: no es un archivo de texto"), "{}", out.text);
}


/// A name that only speaks of passwords, tokens or history is no secret: a screen, a style sheet and a document are read and
/// listed like any other.
#[test]
fn an_ordinary_file_is_not_a_secret_because_of_a_word_in_its_name() {
    let p = Project::new();
    let e = env(&p, None, None);
    let names = ["HISTORY.md", "history-cli.md", "ResetPassword.tsx", "PasswordInput.vue", "TokenService.java", "design-tokens.css", "order-history.component.ts"];
    for name in names { std::fs::write(p.root.join(name), "module_marker ordinary\n").unwrap(); }
    let (listing, _) = one(&e, lookup("list_dir", &p.name(), ""));
    for name in names {
        let (text, log) = one(&e, lookup("read_file", &p.name(), name));
        assert!(log.ok && text.contains("module_marker ordinary"), "{name}: {}", log.note);
        assert!(listing.lines().any(|line| line == name), "{name} is not in the listing: {listing}");
    }
}
