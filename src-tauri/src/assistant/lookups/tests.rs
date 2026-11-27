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
    assert_eq!(log.what, format!("{} › src/lib.rs", p.name()));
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
    // Ordinary names that merely resemble them are still readable.
    std::fs::write(p.root.join("tokenizer.rs"), "// lexer\n").unwrap();
    assert!(!one(&e, lookup("read_file", &p.name(), "tokenizer.rs")).1.ok, "a name starting with token is refused: better safe");
    assert!(one(&e, lookup("read_file", &p.name(), "README.md")).1.ok);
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

#[test]
fn the_strict_deny_list_checks_every_component_of_a_path_case_insensitively() {
    for denied in ["C:/w/.claude/proj", "C:/w/AppData/Local/x", "C:/w/APPDATA", "/h/.Gemini/p", "C:/w/.codex", "C:/w/.gentle-shell/x", "/h/.ssh", "C:/w/.claude./p", "C:/w/.CLAUDE /p", "C:/w/.git/modules/x", "C:/w/a:stream"] {
        assert!(denied_anywhere(Path::new(denied)), "{denied}");
    }
    for fine in ["C:/w/GitHub/agent-radar", "/home/me/code/app", "C:/w/.tmp/x", "C:/w/src-tauri"] {
        assert!(!denied_anywhere(Path::new(fine)), "{fine}");
    }
}

#[test]
fn the_strict_deny_list_matches_whole_components_not_ordinary_project_names() {
    for fine in ["C:/code/token-service", "C:/code/history-app", "C:/code/my-secret-santa", "C:/code/password-manager", "C:/code/auth-token",
        "C:/code/api-key-rotator", "C:/code/tokenizer", "C:/code/credentials", "C:/code/terraform-tfstate-tools", "/h/kubeconfig-gen"] {
        assert!(!denied_anywhere(Path::new(fine)), "{fine}");
    }
    for denied in ["C:/code/.claude/p", "C:/code/x/.gemini", "C:/code/AppData", "C:/code/.claude./p"] {
        assert!(denied_anywhere(Path::new(denied)), "{denied}");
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
