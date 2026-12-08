//! Hermetic: a temp folder stands for `agy`'s folder and for Aether's data folder, a scripted prompter answers, and
//! the on-demand read gets a fake runner. Nothing here reads `~/.gemini`, `%APPDATA%` or starts `agy`.
use super::*;
use crate::opencode_process::Failure;
use crate::setup::tests::{no, yes, Script};
use crate::setup::Aborted;

const NOW: u64 = 1_795_000_000_000;
const COMMAND: &str = "\"C:\\aether\\aether-agy-statusline.exe\"";

struct Machine { root: PathBuf, paths: Paths }

impl Machine {
    /// An `agy` folder without `settings.json`, an empty data folder and a hook binary next to «this executable».
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aether-setup-agy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("agy")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let hook = root.join("bin").join(crate::platform_paths::exe(HOOK_NAME));
        std::fs::write(&hook, b"").unwrap();
        let paths = Paths { settings: root.join("agy").join("settings.json"), data: root.join("data"), hook: Some(hook), on_demand: false, now_ms: NOW };
        Self { root, paths }
    }
    fn with_settings(text: &str) -> Self {
        let machine = Self::new();
        std::fs::write(&machine.paths.settings, text).unwrap();
        machine
    }
    fn settings_text(&self) -> String { std::fs::read_to_string(&self.paths.settings).unwrap() }
    fn settings(&self) -> Value { serde_json::from_str(&self.settings_text()).unwrap() }
    fn command(&self) -> String { hook_command(self.paths.hook.as_deref().unwrap(), !cfg!(windows)) }
    fn backups(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(self.root.join("agy")).unwrap().map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains("aether-backup")).collect();
        found.sort();
        found
    }
    fn run(&self, action: Action, replies: Vec<crate::setup::tests::Reply>) -> (Ask<i32>, Script) {
        let mut script = Script::new(replies);
        let code = run(&mut script, &self.paths, action);
        (code, script)
    }
}

impl Drop for Machine {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

fn applied(plan: Result<Install, String>) -> (Value, Value, Option<String>) {
    match plan { Ok(Install::Apply { merged, record, chain }) => (merged, record, chain), other => panic!("{other:?}") }
}

#[test]
fn the_hook_command_is_quoted_for_the_shell_agy_runs_it_with() {
    assert_eq!(hook_command(Path::new("C:\\Program Files\\a b\\aether-agy-statusline.exe"), false), "\"C:\\Program Files\\a b\\aether-agy-statusline.exe\"");
    assert_eq!(hook_command(Path::new("C:\\npm\\@diegocortes07\\bin\\aether-agy-statusline.exe"), false), "C:\\npm\\@diegocortes07\\bin\\aether-agy-statusline.exe", "no space: no quotes for cmd to drop");
    assert_eq!(hook_command(Path::new("/opt/it's here/aether-agy-statusline"), true), r"'/opt/it'\''s here/aether-agy-statusline'");
    assert_eq!([Action::parse(None), Action::parse(Some("status")), Action::parse(Some("install")), Action::parse(Some("uninstall")), Action::parse(Some("refresh")), Action::parse(Some("poll"))],
        [Some(Action::Status), Some(Action::Status), Some(Action::Install), Some(Action::Uninstall), Some(Action::Refresh), None]);
    assert!(Action::Install.asks() && Action::Uninstall.asks() && !Action::Status.asks() && !Action::Refresh.asks());
}

#[test]
fn without_a_status_line_the_built_in_one_stays_and_nothing_is_chained() {
    let current = json!({ "theme": "dark", "mcpServers": { "x": {} } });
    let (merged, record, chain) = applied(plan_install(&current, COMMAND, None, NOW));
    assert_eq!(merged, json!({ "theme": "dark", "mcpServers": { "x": {} }, "statusLine": { "type": "command", "command": COMMAND, "stack_with_default": true } }));
    assert_eq!((chain, record), (None, json!({ "schema": 1, "installed_ms": NOW, "chain": null, "previous": null })));
    assert!(agy_statusline::installed(&merged));
}

#[test]
fn the_users_own_status_line_keeps_its_settings_and_is_chained() {
    let theirs = json!({ "type": "command", "command": "node ~/line.js", "padding": 1 });
    let (merged, record, chain) = applied(plan_install(&json!({ "statusLine": theirs }), COMMAND, None, NOW));
    assert_eq!(merged["statusLine"], json!({ "type": "command", "command": COMMAND, "padding": 1 }), "their line still replaces the built-in one, as they had it");
    assert_eq!(chain.as_deref(), Some("node ~/line.js"));
    assert_eq!(record, json!({ "schema": 1, "installed_ms": NOW, "chain": "node ~/line.js", "previous": theirs }));
}

#[test]
fn a_status_line_that_was_off_or_empty_is_remembered_and_not_run() {
    for theirs in [json!({ "command": "node ~/line.js", "enabled": false }), json!({ "padding": 2 }), json!({ "command": "  " })] {
        let (merged, record, chain) = applied(plan_install(&json!({ "statusLine": theirs }), COMMAND, None, NOW));
        assert_eq!(merged["statusLine"], json!({ "type": "command", "command": COMMAND, "stack_with_default": true }), "{theirs}");
        assert_eq!((chain, &record["chain"], &record["previous"]), (None, &Value::Null, &theirs));
    }
}

#[test]
fn an_unexpected_status_line_is_refused_and_an_installed_hook_changes_nothing() {
    for odd in [json!(true), json!("node line.js"), json!([1])] {
        assert!(plan_install(&json!({ "statusLine": odd }), COMMAND, None, NOW).is_err(), "{odd}");
        assert!(plan_uninstall(&json!({ "statusLine": odd }), None).is_err(), "{odd}");
    }
    assert!(plan_install(&json!([]), COMMAND, None, NOW).is_err());
    let installed = json!({ "statusLine": { "type": "command", "command": COMMAND, "padding": 1 } });
    assert_eq!(plan_install(&installed, COMMAND, None, NOW), Ok(Install::Already));
}

#[test]
fn a_moved_hook_is_repointed_and_what_the_user_had_before_is_kept() {
    let record = json!({ "schema": 1, "installed_ms": 7, "chain": "node ~/line.js", "previous": { "command": "node ~/line.js" } });
    let old = json!({ "statusLine": { "type": "command", "command": "\"C:\\old\\aether-agy-statusline.exe\"", "enabled": false } });
    let (merged, kept, chain) = applied(plan_install(&old, COMMAND, Some(&record), NOW));
    assert_eq!(merged["statusLine"], json!({ "type": "command", "command": COMMAND }), "the new path, and on again");
    assert_eq!((kept, chain.as_deref()), (record, Some("node ~/line.js")), "the hook's own line is never recorded as the user's");
}

#[test]
fn uninstalling_puts_back_exactly_what_was_there() {
    let theirs = json!({ "type": "command", "command": "node ~/line.js", "padding": 1 });
    let before = json!({ "theme": "dark", "statusLine": theirs });
    let (installed, record, _) = applied(plan_install(&before, COMMAND, None, NOW));
    assert_eq!(plan_uninstall(&installed, Some(&record)), Ok(Uninstall::Apply { merged: before }));
    let bare = json!({ "theme": "dark" });
    let (installed, record, _) = applied(plan_install(&bare, COMMAND, None, NOW));
    assert_eq!(plan_uninstall(&installed, Some(&record)), Ok(Uninstall::Apply { merged: bare.clone() }));
    assert_eq!(plan_uninstall(&installed, None), Ok(Uninstall::Apply { merged: bare.clone() }), "a lost record still removes the hook");
    // Not Aether's: left alone.
    for other in [bare, json!({ "statusLine": { "command": "node ~/line.js" } })] {
        assert_eq!(plan_uninstall(&other, Some(&record)), Ok(Uninstall::NotInstalled), "{other}");
    }
}

#[test]
fn install_asks_first_and_a_no_or_a_cancel_changes_nothing() {
    let original = "{\n  // my settings\n  \"theme\": \"dark\"\n}";
    for replies in [vec![no()], vec![]] {
        let machine = Machine::with_settings(r#"{"theme":"dark","statusLine":{"type":"command","command":"node ~/line.js"}}"#);
        let before = machine.settings_text();
        let (code, script) = machine.run(Action::Install, replies.clone());
        assert_eq!(code, if replies.is_empty() { Err(Aborted) } else { Ok(0) });
        assert_eq!((script.asked.len(), script.defaults.as_slice()), (1, &["false".to_owned()][..]), "one question, and the default is no");
        assert!(script.out().contains(&machine.command()) && script.out().contains("node ~/line.js"), "the change is shown before asking: {}", script.out());
        assert_eq!(machine.settings_text(), before);
        assert!(machine.backups().is_empty() && !machine.paths.data.exists(), "no backup, no record");
    }
    // A file that is not JSON is never rewritten.
    let machine = Machine::with_settings(original);
    let (code, script) = machine.run(Action::Install, vec![yes()]);
    assert_eq!((code, script.asked.len(), machine.settings_text().as_str()), (Ok(1), 0, original));
}

#[test]
fn a_confirmed_install_backs_up_then_installs_and_the_hook_runs_the_users_command() {
    let before = r#"{"theme":"dark","statusLine":{"type":"command","command":"node ~/line.js","padding":1}}"#;
    let machine = Machine::with_settings(before);
    let (code, script) = machine.run(Action::Install, vec![yes()]);
    assert_eq!(code, Ok(0), "{}", script.out());
    let backups = machine.backups();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), before, "the backup is the file as it was, byte for byte");
    assert!(script.out().contains(&backups[0].display().to_string()), "and the user is told where it is");
    assert_eq!(machine.settings(), json!({ "theme": "dark", "statusLine": { "type": "command", "command": machine.command(), "padding": 1 } }));
    assert!(agy_statusline::installed(&machine.settings()));
    // What `agy` would now run keeps the quota and hands the payload to the user's own command.
    let payload = include_bytes!("../../../tests/fixtures/agy/statusline-payload.json");
    let mut chained = Vec::new();
    agy_statusline::hook(&machine.paths.data, payload, NOW, &mut |command, _| chained.push(command.to_owned()));
    assert_eq!(chained, ["node ~/line.js"]);
    assert!(matches!(agy_statusline::load(&machine.paths.data.join(READING_FILE)), Loaded::Reading(_)));
    // A second install has nothing to do and asks nothing.
    let (code, script) = machine.run(Action::Install, vec![]);
    assert_eq!((code, script.asked.len(), machine.backups().len()), (Ok(0), 0, 1));
}

#[test]
fn a_confirmed_uninstall_restores_the_settings_and_removes_the_reading() {
    let before = r#"{"theme":"dark","statusLine":{"type":"command","command":"node ~/line.js","padding":1}}"#;
    let machine = Machine::with_settings(before);
    assert_eq!(machine.run(Action::Install, vec![yes()]).0, Ok(0));
    agy_statusline::hook(&machine.paths.data, include_bytes!("../../../tests/fixtures/agy/statusline-payload.json"), NOW, &mut |_, _| {});
    let installed = machine.settings_text();
    // Asked first, default no.
    let (code, script) = machine.run(Action::Uninstall, vec![no()]);
    assert_eq!((code, script.defaults.as_slice(), machine.settings_text() == installed), (Ok(0), &["false".to_owned()][..], true));
    assert!(script.out().contains("node ~/line.js"), "it says what comes back: {}", script.out());
    let (code, _) = machine.run(Action::Uninstall, vec![yes()]);
    assert_eq!(code, Ok(0));
    assert_eq!(machine.settings(), serde_json::from_str::<Value>(before).unwrap());
    assert_eq!(machine.backups().len(), 2, "the installed file was backed up too");
    assert!(!machine.paths.data.join(HOOK_FILE).exists() && !machine.paths.data.join(READING_FILE).exists());
    // Nothing left to remove: no question, no write.
    let (code, script) = machine.run(Action::Uninstall, vec![]);
    assert_eq!((code, script.asked.len(), machine.backups().len()), (Ok(0), 0, 2));
}

#[test]
fn install_creates_the_settings_file_when_agy_has_none_and_uninstall_leaves_it_without_a_status_line() {
    let machine = Machine::new();
    let (code, script) = machine.run(Action::Install, vec![yes()]);
    assert_eq!(code, Ok(0), "{}", script.out());
    assert!(script.out().contains("stack_with_default"), "the user is told the built-in line stays");
    assert_eq!(machine.settings(), json!({ "statusLine": { "type": "command", "command": machine.command(), "stack_with_default": true } }));
    assert!(machine.backups().is_empty(), "there was no file to back up");
    assert_eq!(machine.run(Action::Uninstall, vec![yes()]).0, Ok(0));
    assert_eq!(machine.settings(), json!({}));
}

#[test]
fn install_is_refused_without_the_hook_binary_or_without_agys_folder() {
    let mut machine = Machine::with_settings("{}");
    machine.paths.hook = None;
    let (code, script) = machine.run(Action::Install, vec![yes()]);
    assert_eq!((code, script.asked.len(), machine.settings_text().as_str()), (Ok(1), 0, "{}"));
    let mut machine = Machine::new();
    machine.paths.settings = machine.root.join("no-agy-here").join("settings.json");
    let (code, script) = machine.run(Action::Install, vec![yes()]);
    assert_eq!((code, script.asked.len(), machine.paths.settings.exists()), (Ok(1), 0, false));
}

#[test]
fn status_only_reads() {
    let machine = Machine::with_settings(r#"{"theme":"dark"}"#);
    let (code, script) = machine.run(Action::Status, vec![]);
    assert_eq!((code, script.asked.len()), (Ok(0), 0));
    assert!(script.out().contains("no está instalado") && script.out().contains("Sin lectura todavía") && script.out().contains("apagada"), "{}", script.out());
    assert_eq!(machine.settings_text(), r#"{"theme":"dark"}"#);
    assert!(!machine.paths.data.exists() && machine.backups().is_empty());

    assert_eq!(machine.run(Action::Install, vec![yes()]).0, Ok(0));
    agy_statusline::hook(&machine.paths.data, include_bytes!("../../../tests/fixtures/agy/statusline-payload.json"), NOW - 20 * 60_000, &mut |_, _| {});
    let (_, script) = machine.run(Action::Status, vec![]);
    let out = script.out();
    assert!(out.contains("ejecuta el hook de Aether"), "{out}");
    assert!(out.contains("Antigravity status line · hace 20 min (obsoleta) · plan Pro"), "{out}");
    assert!(out.contains("5 hours: 62% restante · reinicia en 8 d 17 h") && out.contains("Weekly: 94% restante"), "{out}");
    assert!(!out.contains("example.com"), "never the account: {out}");
}

struct Fake(Result<&'static str, ()>, std::sync::atomic::AtomicUsize);

impl agy_usage::Runner for Fake {
    fn run(&self) -> Result<Vec<u8>, Failure> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0.map(|text| text.as_bytes().to_vec()).map_err(|()| Failure::Exit)
    }
}

#[test]
fn refresh_is_refused_by_default_and_runs_once_when_allowed() {
    const OUTPUT: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.5,"reset_time":"2026-12-07T19:25:26Z"}]}]}}}"#;
    let machine = Machine::new();
    let runs = |on_demand: &OnDemand<Fake>| on_demand_runs(on_demand);
    let closed = OnDemand::new(Fake(Ok(OUTPUT), Default::default()), machine.paths.data.clone(), false);
    let mut script = Script::new(vec![]);
    assert_eq!(refresh_with(&mut script, &machine.paths, &closed), 1);
    assert!(script.out().contains("apagada") && script.out().contains(agy_usage::ON_DEMAND_ENV), "{}", script.out());
    assert_eq!(runs(&closed), 0, "refused: agy was not started");

    let open = OnDemand::new(Fake(Ok(OUTPUT), Default::default()), machine.paths.data.clone(), true);
    for (expected, said) in [(1, "una vez"), (1, "no se ejecutó agy")] {
        let mut script = Script::new(vec![]);
        assert_eq!(refresh_with(&mut script, &machine.paths, &open), 0);
        assert!(script.out().contains(said) && script.out().contains("5 hours: 50% restante"), "{}", script.out());
        assert_eq!(runs(&open), expected);
    }
    let failing = OnDemand::new(Fake(Err(()), Default::default()), machine.root.join("elsewhere"), true);
    let mut script = Script::new(vec![]);
    assert_eq!(refresh_with(&mut script, &machine.paths, &failing), 1);
    assert!(script.out().contains("1.5.22"), "{}", script.out());
}

fn on_demand_runs(on_demand: &OnDemand<Fake>) -> usize {
    on_demand.runner().1.load(std::sync::atomic::Ordering::SeqCst)
}
