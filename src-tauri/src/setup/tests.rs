//! Hermetic tests of the guided setup: temp folders, an in-memory database, fake key stores, a fake environment, a fake
//! login runner and a scripted prompter. Nothing here reads `%APPDATA%`, `~/.claude`, the Credential Manager or the network.
use super::*;
use crate::assistant::availability::{executables, tests::Tmp};
use crate::deepseek_balance::KeyStore;
use crate::persistence::EngineSettings;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const KEY: &str = "sk-test-0123456789abcdef";

#[derive(Debug, Clone)]
pub(crate) enum Reply { Choice(usize), Yes(bool), Hidden(String) }

/// Answers in order; an empty script is the user cancelling. Records every question, default and printed line.
#[derive(Default)]
pub(crate) struct Script {
    pub replies: VecDeque<Reply>,
    pub said: Vec<String>,
    pub asked: Vec<String>,
    pub defaults: Vec<String>,
}

impl Script {
    pub fn new(replies: Vec<Reply>) -> Self { Self { replies: replies.into(), ..Self::default() } }
    pub fn out(&self) -> String { self.said.join("\n") }
    pub fn left(&self) -> usize { self.replies.len() }
}

impl Prompter for Script {
    fn say(&mut self, text: &str) { self.said.push(text.to_owned()); }
    fn choice(&mut self, q: &str, options: &[String], default: usize) -> Ask<usize> {
        self.asked.push(q.to_owned());
        self.defaults.push(options.get(default).cloned().unwrap_or_default());
        match self.replies.pop_front() { Some(Reply::Choice(i)) => { assert!(i < options.len(), "{q}: {i} of {options:?}"); Ok(i) } Some(other) => panic!("{q}: {other:?}"), None => Err(Aborted) }
    }
    fn yes_no(&mut self, q: &str, default: bool) -> Ask<bool> {
        self.asked.push(q.to_owned());
        self.defaults.push(default.to_string());
        match self.replies.pop_front() { Some(Reply::Yes(b)) => Ok(b), Some(other) => panic!("{q}: {other:?}"), None => Err(Aborted) }
    }
    fn hidden(&mut self, q: &str) -> Ask<String> {
        self.asked.push(q.to_owned());
        match self.replies.pop_front() { Some(Reply::Hidden(t)) => Ok(t), Some(other) => panic!("{q}: {other:?}"), None => Err(Aborted) }
    }
}

pub(crate) fn yes() -> Reply { Reply::Yes(true) }
pub(crate) fn no() -> Reply { Reply::Yes(false) }
pub(crate) fn hidden(s: &str) -> Reply { Reply::Hidden(s.into()) }

#[derive(Default)]
pub(crate) struct MemKey { pub value: Mutex<Option<String>>, pub fail_set: AtomicBool }
impl KeyStore for MemKey {
    fn get(&self) -> Result<Option<String>, String> { Ok(self.value.lock().unwrap().clone()) }
    fn set(&self, key: &str) -> Result<(), String> {
        if self.fail_set.load(Ordering::SeqCst) { return Err("store unavailable".into()); }
        *self.value.lock().unwrap() = Some(key.to_owned());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> { *self.value.lock().unwrap() = None; Ok(()) }
}

/// One fake machine: a temp folder, its environment variables, key stores and login runner.
pub(crate) struct Fx {
    pub tmp: Tmp,
    pub vars: Arc<Mutex<HashMap<String, String>>>,
    pub stores: HashMap<&'static str, Arc<MemKey>>,
    pub logins: Arc<Mutex<Vec<String>>>,
    pub login_result: Arc<Mutex<Result<bool, String>>>,
    pub engram: Arc<AtomicBool>,
    pub script_file: Option<PathBuf>,
}

impl Fx {
    pub fn new() -> Self {
        let tmp = Tmp::new();
        std::fs::create_dir_all(tmp.0.join("home")).unwrap();
        let stores = ["deepseek", "anthropic-api", "openai-api"].into_iter().map(|e| (e, Arc::new(MemKey::default()))).collect();
        Self { tmp, vars: Default::default(), stores, logins: Default::default(), login_result: Arc::new(Mutex::new(Ok(true))), engram: Default::default(), script_file: None }
    }
    pub fn root(&self) -> &Path { &self.tmp.0 }
    pub fn home(&self) -> PathBuf { self.root().join("home") }
    pub fn settings(&self) -> PathBuf { self.home().join(".claude").join("settings.json") }
    pub fn set_var(&self, k: &str, v: &str) { self.vars.lock().unwrap().insert(k.into(), v.into()); }
    pub fn install(&self, cli: &str) {
        let p = self.root().join("bin").join(executables(cli).remove(0));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }
    pub fn session(&self, cli: &str) {
        let p = match cli { "claude" => self.home().join(".claude").join(".credentials.json"), _ => self.home().join(".codex").join("auth.json") };
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "{}").unwrap();
    }
    pub fn statusline(&mut self) -> PathBuf {
        let p = self.root().join("pkg").join("claude-statusline.mjs");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "// x").unwrap();
        self.script_file = Some(p.clone());
        p
    }
    pub fn env(&self) -> Env {
        let vars = self.vars.clone();
        let stores: HashMap<String, Arc<MemKey>> = self.stores.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        let (logins, result, engram) = (self.logins.clone(), self.login_result.clone(), self.engram.clone());
        Env {
            host: Host { path: vec![self.root().join("bin")], home: Some(self.home()), app_data: Some(self.root().join("roaming")), local_app_data: Some(self.root().join("local")), ..Host::default() },
            var: Arc::new(move |k| vars.lock().unwrap().get(k).cloned()),
            engram_up: Box::new(move || engram.load(Ordering::SeqCst)),
            keys: Box::new(move |e| stores.get(e).cloned().unwrap_or_default() as Arc<dyn KeyStore>),
            run_login: Box::new(move |path, args| {
                logins.lock().unwrap().push(format!("{} {}", path.file_name().unwrap().to_string_lossy(), args.join(" ")));
                result.lock().unwrap().clone()
            }),
            projects_root: Some(crate::aether::default_root_in(None, &self.home())),
            claude_settings: Some(self.settings()),
            statusline_script: self.script_file.clone(),
            hooks_template: include_str!("../../../docs/claude-code-hooks.json").to_owned(),
            now_ms: 1_796_221_805_000,
        }
    }
    pub fn store(&self, engine: &str) -> Option<String> { self.stores[engine].value.lock().unwrap().clone() }
}

fn memory() -> Memory { Memory::open_in_memory().unwrap() }

/// The command the environment step prints for `name` on this platform: PowerShell on Windows, Bash/Zsh elsewhere.
fn env_command(name: &str) -> String {
    if cfg!(windows) { format!("[Environment]::SetEnvironmentVariable(\"{name}\", \"<tu-clave>\", \"User\")") } else { format!("export {name}=\"<tu-clave>\"") }
}

fn kinds(m: &Memory) -> Vec<String> { m.audit_list(100).into_iter().map(|e| e.action_kind).collect() }

// ---------------------------------------------------------------- diagnosis

#[test]
fn an_empty_machine_reports_everything_missing_in_a_table_with_every_row() {
    let fx = Fx::new();
    let findings = diagnosis::diagnose(&fx.env());
    let names: Vec<_> = findings.iter().map(|f| f.name).collect();
    assert_eq!(names, ["claude", "codex", "opencode", "agy", "gentle-shell", "gh", "Engram"]);
    assert!(findings.iter().all(|f| !f.found));
    let table = diagnosis::render(&findings);
    for name in names { assert!(table.contains(name), "{name}
{table}"); }
    assert!(table.contains("· no instalado"), "{table}");
    assert!(table.contains("127.0.0.1:7437"), "{table}");
    assert!(table.contains("· no responde"), "{table}");
}

#[test]
fn installed_tools_sessions_and_engram_are_told_apart() {
    let fx = Fx::new();
    for cli in ["claude", "codex", "opencode", "gh"] { fx.install(cli); }
    fx.session("claude");
    fx.engram.store(true, Ordering::SeqCst);
    let findings = diagnosis::diagnose(&fx.env());
    let by = |n: &str| findings.iter().find(|f| f.name == n).unwrap();
    assert!(by("claude").found && by("claude").status == "listo", "{}", by("claude").status);
    assert!(by("codex").found && by("codex").status == "falta iniciar sesión", "{}", by("codex").status);
    assert!(by("opencode").found && by("gh").found);
    assert!(!by("agy").found && !by("gentle-shell").found);
    assert!(by("Engram").found && by("Engram").status == "responde");
}

#[test]
fn the_diagnosis_is_an_aligned_table_with_an_icon_and_a_tone_per_row() {
    let fx = Fx::new();
    for cli in ["claude", "codex"] { fx.install(cli); }
    fx.session("claude");
    let lines = diagnosis::lines(&diagnosis::diagnose(&fx.env()));
    let row = |name: &str| lines.iter().find(|(_, t)| t.trim_start().starts_with(name)).unwrap_or_else(|| panic!("{name}: {lines:?}")).clone();
    assert_eq!(row("claude"), (Tone::Ok, "  claude         ✓ listo                 ".trim_end().to_owned()));
    assert_eq!(row("codex"), (Tone::Warn, "  codex          ○ falta iniciar sesión  codex login".to_owned()));
    assert_eq!(row("agy").0, Tone::Dim);
    assert_eq!(row("Engram"), (Tone::Dim, "  Engram         · no responde           127.0.0.1:7437".to_owned()));
    assert_eq!(lines[0].0, Tone::Dim, "the header is quiet");
    let column = |t: &str| t.chars().position(|c| matches!(c, '✓' | '○' | '·')).unwrap();
    let rows: Vec<usize> = lines[1..].iter().map(|(_, t)| column(t)).collect();
    assert!(rows.iter().all(|c| *c == rows[0]), "the icons line up: {rows:?}");
}

// ---------------------------------------------------------------- provider status

#[test]
fn cli_engines_need_the_cli_then_a_session() {
    let fx = Fx::new();
    assert_eq!(provider::status("claude", &fx.env()), provider::Status::Missing);
    fx.install("claude");
    assert_eq!(provider::status("claude", &fx.env()), provider::Status::NeedsLogin);
    fx.session("claude");
    assert_eq!(provider::status("claude", &fx.env()), provider::Status::Ready);
    fx.install("codex");
    assert_eq!(provider::status("openai", &fx.env()), provider::Status::NeedsLogin);
    fx.session("codex");
    assert_eq!(provider::status("openai", &fx.env()), provider::Status::Ready);
    assert_eq!(provider::status("agy", &fx.env()), provider::Status::Missing);
    fx.install("agy");
    assert_eq!(provider::status("agy", &fx.env()), provider::Status::Ready);
}

#[test]
fn api_engines_are_ready_with_a_stored_key_or_the_environment_variable() {
    let fx = Fx::new();
    for e in ["deepseek", "anthropic-api", "openai-api"] { assert_eq!(provider::status(e, &fx.env()), provider::Status::NeedsKey, "{e}"); }
    *fx.stores["deepseek"].value.lock().unwrap() = Some(KEY.into());
    assert_eq!(provider::status("deepseek", &fx.env()), provider::Status::Ready);
    fx.set_var("ANTHROPIC_API_KEY", "sk-ant-anything");
    assert_eq!(provider::status("anthropic-api", &fx.env()), provider::Status::Ready);
    fx.set_var("OPENAI_API_KEY", "   ");
    assert_eq!(provider::status("openai-api", &fx.env()), provider::Status::NeedsKey, "a blank variable is not a key");
}

#[test]
fn the_deepseek_variable_must_be_a_valid_key_like_everywhere_else() {
    let fx = Fx::new();
    fx.set_var("DEEPSEEK_API_KEY", "x y");
    assert_eq!(provider::status("deepseek", &fx.env()), provider::Status::NeedsKey);
    fx.set_var("DEEPSEEK_API_KEY", KEY);
    assert_eq!(provider::status("deepseek", &fx.env()), provider::Status::Ready);
}

#[test]
fn auto_is_ready_when_any_engine_is_and_none_ready_says_so() {
    let fx = Fx::new();
    assert_eq!(provider::status("auto", &fx.env()), provider::Status::NeedsSetup);
    assert!(provider::none_ready(&fx.env()));
    fx.install("agy");
    assert_eq!(provider::status("auto", &fx.env()), provider::Status::Ready);
    assert!(!provider::none_ready(&fx.env()));
}

#[test]
fn every_status_has_its_spanish_label() {
    use provider::Status::*;
    assert_eq!([Ready, NeedsLogin, NeedsKey, Missing, NeedsSetup].map(|s| s.label()), ["listo", "necesita login", "necesita clave", "falta la CLI", "nada listo todavía"]);
}

// ---------------------------------------------------------------- provider step

#[test]
fn choosing_an_engine_saves_it_audited_and_keeps_the_fallback() {
    let fx = Fx::new();
    let m = memory();
    m.set_engine_settings(&EngineSettings { engine: "auto".into(), fallback: false }, 1).unwrap();
    let before = kinds(&m).len();
    let mut p = Script::new(vec![Reply::Choice(3), no()]);
    assert_eq!(provider::run(&m, &mut p, &fx.env()), Ok("deepseek".to_owned()));
    assert_eq!(m.engine_settings(), EngineSettings { engine: "deepseek".into(), fallback: false });
    assert_eq!(kinds(&m).len(), before + 1);
    assert!(kinds(&m).contains(&"engine_settings".to_owned()));
}

#[test]
fn the_current_engine_is_the_default_and_keeping_it_writes_nothing() {
    let fx = Fx::new();
    let m = memory();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: true }, 1).unwrap();
    let before = m.audit_list(100).len();
    let mut p = Script::new(vec![Reply::Choice(4), no()]);
    assert_eq!(provider::run(&m, &mut p, &fx.env()), Ok("agy".to_owned()));
    assert!(p.defaults[0].starts_with("agy"), "{:?}", p.defaults);
    assert_eq!(m.audit_list(100).len(), before);
}

#[test]
fn the_menu_lists_the_eight_engines_with_their_state() {
    let fx = Fx::new();
    fx.install("claude");
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0)]);
    let seen = std::cell::RefCell::new(Vec::new());
    struct Spy<'a>(&'a mut Script, &'a std::cell::RefCell<Vec<String>>);
    impl Prompter for Spy<'_> {
        fn say(&mut self, t: &str) { self.0.say(t) }
        fn choice(&mut self, q: &str, o: &[String], d: usize) -> Ask<usize> { *self.1.borrow_mut() = o.to_vec(); self.0.choice(q, o, d) }
        fn yes_no(&mut self, q: &str, d: bool) -> Ask<bool> { self.0.yes_no(q, d) }
        fn hidden(&mut self, q: &str) -> Ask<String> { self.0.hidden(q) }
    }
    provider::run(&m, &mut Spy(&mut p, &seen), &fx.env()).unwrap();
    let options = seen.borrow().clone();
    assert_eq!(options.len(), 14);
    for (option, engine) in options.iter().zip(provider::ENGINES) { assert!(option.starts_with(engine), "{option}"); }
    assert!(options[1].contains("necesita login"), "{}", options[1]);
    assert!(options[3].contains("necesita clave"), "{}", options[3]);
    assert!(options[2].contains("falta la CLI"), "{}", options[2]);
    assert!(options[0].contains("recomendado"), "{}", options[0]);
    assert!(options[5].starts_with("opencode") && options[5].contains("falta la CLI"), "{}", options[5]);
    assert!(options[8].starts_with("local") && options[8].contains("sin configurar") && !options[8].contains("clave"), "{}", options[8]);
    assert!(options[1].contains("○") && options[2].contains("·"), "{options:?}");
    let column = |o: &str| o.chars().position(|c| matches!(c, '✓' | '○' | '·')).unwrap();
    assert!(options.iter().all(|o| column(o) == column(&options[0])), "the badges line up: {options:?}");
}

#[test]
fn model_and_effort_go_through_the_same_validation_as_model_and_effort() {
    let fx = Fx::new();
    let m = memory();
    let models = crate::assistant::models::names("claude");
    let mut p = Script::new(vec![Reply::Choice(1), yes(), Reply::Choice(1), yes(), Reply::Choice(0)]);
    assert_eq!(provider::run(&m, &mut p, &fx.env()), Ok("claude".to_owned()));
    assert_eq!(m.engine_models().get("claude").map(String::as_str), Some(models[1]));
    let efforts = crate::assistant::models::efforts_for("claude", models[1]);
    assert_eq!(m.engine_efforts().get("claude").map(String::as_str), Some(efforts[0]));
    assert_eq!(p.left(), 0);
}

#[test]
fn agy_and_auto_never_ask_for_a_separate_effort_or_a_model_of_auto() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0)]);
    assert_eq!(provider::run(&m, &mut p, &fx.env()), Ok("auto".to_owned()));
    assert_eq!(p.asked.len(), 1, "auto has no model: {:?}", p.asked);
    let mut p = Script::new(vec![Reply::Choice(4), yes(), Reply::Choice(0)]);
    assert_eq!(provider::run(&m, &mut p, &fx.env()), Ok("agy".to_owned()));
    assert!(p.asked.iter().all(|q| !q.to_lowercase().contains("esfuerzo")), "{:?}", p.asked);
}

#[test]
fn cancelling_the_provider_menu_changes_nothing() {
    let fx = Fx::new();
    let m = memory();
    assert_eq!(provider::run(&m, &mut Script::new(vec![]), &fx.env()), Err(Aborted));
    assert!(m.audit_list(100).is_empty());
}

// ---------------------------------------------------------------- keys and logins

#[test]
fn a_key_typed_hidden_goes_to_the_store_with_an_audit_row_that_holds_no_secret() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0), hidden(KEY)]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "deepseek"), Ok(()));
    assert_eq!(fx.store("deepseek").as_deref(), Some(KEY));
    let rows = m.audit_list(10);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].action_kind.as_str(), rows[0].payload.as_str(), rows[0].execution_status.as_str(), rows[0].approved_by_user), ("deepseek_key", "set", "ok", true));
    assert!(!p.out().contains(KEY) && !format!("{:?}", p.asked).contains(KEY));
}

#[test]
fn each_api_engine_has_its_own_store_and_audit_kind() {
    for (engine, kind) in [("anthropic-api", "anthropic_key"), ("openai-api", "openai_key")] {
        let fx = Fx::new();
        let m = memory();
        let mut p = Script::new(vec![Reply::Choice(0), hidden(KEY)]);
        assert_eq!(auth::run(&m, &mut p, &fx.env(), engine), Ok(()));
        assert_eq!(fx.store(engine).as_deref(), Some(KEY));
        assert_eq!(fx.store("deepseek"), None);
        assert_eq!(kinds(&m), [kind]);
    }
}

#[test]
fn a_badly_formed_key_is_refused_without_echo_and_asked_again() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0), hidden("bad key"), hidden(KEY)]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "deepseek"), Ok(()));
    assert!(p.out().contains("La clave no tiene un formato válido."), "{}", p.out());
    assert!(!p.out().contains("bad key"));
    assert_eq!(fx.store("deepseek").as_deref(), Some(KEY));
    assert_eq!(m.audit_list(10).len(), 1, "a rejected key writes no audit row");
}

#[test]
fn an_empty_key_saves_nothing_and_says_so() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0), hidden("")]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "deepseek"), Ok(()));
    assert_eq!(fx.store("deepseek"), None);
    assert!(m.audit_list(10).is_empty());
    assert!(p.out().contains("No se guardó ninguna clave."), "{}", p.out());
}

#[test]
fn a_store_that_fails_is_reported_and_audited_as_an_error() {
    let fx = Fx::new();
    fx.stores["deepseek"].fail_set.store(true, Ordering::SeqCst);
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0), hidden(KEY)]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "deepseek"), Ok(()));
    assert_eq!(m.audit_list(10)[0].execution_status, "error");
    assert!(p.out().contains("no se pudo guardar"), "{}", p.out());
    assert!(!p.out().contains(KEY));
}

#[test]
fn the_environment_option_prints_the_exact_shell_command_and_writes_nothing() {
    let fx = Fx::new();
    let m = memory();
    for (engine, name) in [("deepseek", "DEEPSEEK_API_KEY"), ("anthropic-api", "ANTHROPIC_API_KEY"), ("openai-api", "OPENAI_API_KEY")] {
        let mut p = Script::new(vec![Reply::Choice(1)]);
        assert_eq!(auth::run(&m, &mut p, &fx.env(), engine), Ok(()));
        assert!(p.out().contains(&env_command(name)), "{}", p.out());
        assert!(p.out().contains(&format!("{name} no está definida")), "{}", p.out());
        assert_eq!(fx.store(engine), None);
    }
    assert!(m.audit_list(10).is_empty());
    assert!(!fx.root().join("home").join(".claude").exists());
}

#[test]
fn a_variable_that_is_present_is_reported_by_presence_only() {
    let fx = Fx::new();
    fx.set_var("DEEPSEEK_API_KEY", KEY);
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(1)]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "deepseek"), Ok(()));
    assert!(p.out().contains("DEEPSEEK_API_KEY está presente"), "{}", p.out());
    assert!(!p.out().contains(KEY) && !p.out().contains("SetEnvironmentVariable"), "{}", p.out());
}

#[test]
fn skipping_the_key_leaves_everything_as_it_was() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(2)]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "openai-api"), Ok(()));
    assert_eq!((fx.store("openai-api"), m.audit_list(10).len()), (None, 0));
}

#[test]
fn the_env_names_belong_to_the_api_engines_only() {
    assert_eq!([auth::env_name("deepseek"), auth::env_name("anthropic-api"), auth::env_name("openai-api"), auth::env_name("claude"), auth::env_name("auto")],
        [Some("DEEPSEEK_API_KEY"), Some("ANTHROPIC_API_KEY"), Some("OPENAI_API_KEY"), None, None]);
}

#[test]
fn claude_gets_the_official_instructions_and_is_never_launched() {
    let fx = Fx::new();
    fx.install("claude");
    let m = memory();
    let mut p = Script::new(vec![]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "claude"), Ok(()));
    assert!(p.out().contains("Ejecuta `claude` y usa /login"), "{}", p.out());
    assert!(fx.logins.lock().unwrap().is_empty());
    fx.session("claude");
    let mut p = Script::new(vec![]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "claude"), Ok(()));
    assert!(p.out().contains("sesión de Claude"), "{}", p.out());
}

#[test]
fn codex_login_runs_only_after_an_explicit_yes() {
    let fx = Fx::new();
    fx.install("codex");
    let m = memory();
    let mut p = Script::new(vec![no()]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "openai"), Ok(()));
    assert!(fx.logins.lock().unwrap().is_empty());
    assert_eq!(p.defaults, ["false"], "the default is no");
    let mut p = Script::new(vec![yes()]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "openai"), Ok(()));
    let calls = fx.logins.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    // Windows runs the launcher by its file name (`codex.cmd`); elsewhere the program is `codex` itself.
    #[cfg(windows)]
    assert!(calls[0].starts_with("codex.") && calls[0].ends_with(" login"), "{calls:?}");
    #[cfg(unix)]
    assert_eq!(calls, ["codex login"]);
}

#[test]
fn a_failed_or_missing_codex_login_is_told_and_the_flow_goes_on() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "openai"), Ok(()));
    assert!(p.out().contains("CLI de Codex"), "{}", p.out());
    assert!(fx.logins.lock().unwrap().is_empty());
    fx.install("codex");
    *fx.login_result.lock().unwrap() = Err("boom".into());
    let mut p = Script::new(vec![yes()]);
    assert_eq!(auth::run(&m, &mut p, &fx.env(), "openai"), Ok(()));
    assert!(p.out().contains("no se pudo ejecutar"), "{}", p.out());
}

#[test]
fn an_existing_codex_session_asks_nothing() {
    let fx = Fx::new();
    fx.install("codex");
    fx.session("codex");
    let mut p = Script::new(vec![]);
    assert_eq!(auth::run(&memory(), &mut p, &fx.env(), "openai"), Ok(()));
    assert!(p.out().contains("sesión de Codex"), "{}", p.out());
    assert!(p.asked.is_empty());
}

#[test]
fn auto_and_agy_need_no_key_or_login() {
    let fx = Fx::new();
    for engine in ["auto", "agy"] {
        let mut p = Script::new(vec![]);
        assert_eq!(auth::run(&memory(), &mut p, &fx.env(), engine), Ok(()));
        assert!(p.asked.is_empty(), "{engine}");
    }
}

// ---------------------------------------------------------------- Claude Code step

fn write_settings(fx: &Fx, text: &str) {
    std::fs::create_dir_all(fx.settings().parent().unwrap()).unwrap();
    std::fs::write(fx.settings(), text).unwrap();
}

fn backups(fx: &Fx) -> Vec<PathBuf> {
    let dir = fx.settings().parent().unwrap().to_owned();
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    read.flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.json.aether-backup-")).collect()
}

fn saved(fx: &Fx) -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(fx.settings()).unwrap()).unwrap() }

#[test]
fn no_file_means_a_new_one_with_no_backup() {
    let mut fx = Fx::new();
    fx.statusline();
    let mut p = Script::new(vec![yes()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    let value = saved(&fx);
    assert_eq!(claude::inspect(&value, &serde_json::from_str(&fx.env().hooks_template).unwrap()), (11, 11, true, true));
    assert!(backups(&fx).is_empty());
    assert!(p.out().contains(claude::HOOK_URL) && p.out().contains("11 hooks HTTP") && p.out().contains("statusLine → node"), "what will be added is shown before it is written: {}", p.out());
    assert!(p.out().lines().count() < 12 && !p.out().contains("\"PermissionRequest\""), "a summary, not the whole JSON: {}", p.out());
}

#[test]
fn an_existing_file_is_backed_up_byte_for_byte_then_merged_keeping_the_users_keys() {
    let mut fx = Fx::new();
    fx.statusline();
    let original = "{\n  \"model\": \"opus\",\n  \"hooks\": { \"Stop\": [ { \"hooks\": [ { \"type\": \"command\", \"command\": \"mine\" } ] } ] }\n}";
    write_settings(&fx, original);
    let mut p = Script::new(vec![yes()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    let b = backups(&fx);
    assert_eq!(b.len(), 1);
    assert!(b[0].file_name().unwrap().to_string_lossy().ends_with("20261202-143005"));
    assert_eq!(std::fs::read_to_string(&b[0]).unwrap(), original);
    let value = saved(&fx);
    assert_eq!(value["model"], "opus");
    assert_eq!(value["hooks"]["Stop"][0]["hooks"][0]["command"], "mine");
    assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 2);
}

#[test]
fn declining_writes_nothing_and_the_default_is_no() {
    let mut fx = Fx::new();
    fx.statusline();
    write_settings(&fx, "{\"a\":1}");
    let mut p = Script::new(vec![no()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert_eq!(std::fs::read_to_string(fx.settings()).unwrap(), "{\"a\":1}");
    assert!(backups(&fx).is_empty());
    assert_eq!(p.defaults, ["false"]);
}

#[test]
fn a_second_run_says_it_is_configured_asks_nothing_and_makes_no_backup() {
    let mut fx = Fx::new();
    fx.statusline();
    write_settings(&fx, "{\"a\":1}");
    claude::run(&mut Script::new(vec![yes()]), &fx.env()).unwrap();
    let after_first = std::fs::read_to_string(fx.settings()).unwrap();
    let mut p = Script::new(vec![]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert!(p.asked.is_empty() && p.out().contains("ya está configurada"), "{}", p.out());
    assert_eq!(std::fs::read_to_string(fx.settings()).unwrap(), after_first);
    assert_eq!(backups(&fx).len(), 1);
}

#[test]
fn invalid_json_is_refused_and_the_file_is_left_exactly_as_it_was() {
    let mut fx = Fx::new();
    fx.statusline();
    write_settings(&fx, "{ \"hooks\": ");
    let mut p = Script::new(vec![]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert_eq!(std::fs::read_to_string(fx.settings()).unwrap(), "{ \"hooks\": ");
    assert!(backups(&fx).is_empty() && p.asked.is_empty());
    assert!(p.out().contains("JSON") && p.out().contains("No se tocó"), "{}", p.out());
}

#[test]
fn a_foreign_status_line_is_asked_about_and_kept_by_default() {
    let mut fx = Fx::new();
    fx.statusline();
    write_settings(&fx, "{\"statusLine\":{\"type\":\"command\",\"command\":\"mine.sh\"}}");
    let mut p = Script::new(vec![no(), yes()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert_eq!(p.defaults, ["false", "false"]);
    let value = saved(&fx);
    assert_eq!(value["statusLine"]["command"], "mine.sh");
    assert_eq!(value["hooks"].as_object().unwrap().len(), 11);
    let mut p = Script::new(vec![no()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()), "hooks are all there now; only the foreign status line differs");
    assert!(p.out().contains("ya está configurada"), "{}", p.out());
    write_settings(&fx, "{\"statusLine\":{\"type\":\"command\",\"command\":\"mine.sh\"}}");
    let mut p = Script::new(vec![yes(), yes()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert!(saved(&fx)["statusLine"]["command"].as_str().unwrap().starts_with(if cfg!(windows) { "node \"" } else { "node '" }));
}

#[test]
fn without_a_script_only_the_hooks_are_merged_and_it_says_why() {
    let fx = Fx::new();
    let mut p = Script::new(vec![yes()]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert!(saved(&fx).get("statusLine").is_none());
    assert!(p.out().contains("claude-statusline.mjs") && p.out().contains("no se configura"), "{}", p.out());
}

#[test]
fn without_a_profile_or_config_dir_the_step_is_skipped() {
    let fx = Fx::new();
    let mut env = fx.env();
    env.claude_settings = None;
    let mut p = Script::new(vec![]);
    assert_eq!(claude::run(&mut p, &env), Ok(()));
    assert!(p.asked.is_empty() && p.out().contains("settings.json"), "{}", p.out());
}

#[test]
fn cancelling_the_confirmation_writes_nothing() {
    let mut fx = Fx::new();
    fx.statusline();
    write_settings(&fx, "{\"a\":1}");
    assert_eq!(claude::run(&mut Script::new(vec![]), &fx.env()), Err(Aborted));
    assert_eq!(std::fs::read_to_string(fx.settings()).unwrap(), "{\"a\":1}");
    assert!(backups(&fx).is_empty());
}

// ---------------------------------------------------------------- resolving the packaged files

#[test]
fn the_statusline_script_is_the_wrappers_when_set_else_the_repo_copy_else_none() {
    let fx = Fx::new();
    let wrapped = fx.root().join("w.mjs");
    std::fs::write(&wrapped, "x").unwrap();
    let repo = fx.root().join("repo");
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    let wrapped_text = wrapped.to_string_lossy().into_owned();
    let var = |v: Option<String>| move |k: &str| (k == "AETHER_STATUSLINE_SCRIPT").then(|| v.clone()).flatten();
    assert_eq!(statusline_script(&var(Some(wrapped_text.clone())), &repo), Some(wrapped.clone()));
    assert_eq!(statusline_script(&var(None), &repo), None, "no repo copy yet");
    std::fs::write(repo.join("scripts").join("claude-statusline.mjs"), "x").unwrap();
    assert_eq!(statusline_script(&var(None), &repo), Some(repo.join("scripts").join("claude-statusline.mjs")));
    assert_eq!(statusline_script(&var(Some(fx.root().join("gone.mjs").to_string_lossy().into_owned())), &repo), Some(repo.join("scripts").join("claude-statusline.mjs")), "a variable that points nowhere falls back");
}

#[test]
fn the_hooks_template_is_the_wrappers_when_valid_else_the_embedded_one() {
    let fx = Fx::new();
    let embedded = include_str!("../../../docs/claude-code-hooks.json");
    let custom = fx.root().join("hooks.json");
    std::fs::write(&custom, "{\"hooks\":{\"Stop\":[]}}").unwrap();
    let var = |p: PathBuf| move |k: &str| (k == "AETHER_HOOKS_TEMPLATE").then(|| p.to_string_lossy().into_owned());
    assert_eq!(hooks_template(&var(custom.clone())), "{\"hooks\":{\"Stop\":[]}}");
    std::fs::write(&custom, "nope").unwrap();
    assert_eq!(hooks_template(&var(custom)), embedded);
    assert_eq!(hooks_template(&var(fx.root().join("missing.json"))), embedded);
    assert_eq!(hooks_template(&|_: &str| None), embedded);
}

// ---------------------------------------------------------------- the whole flow

#[test]
fn a_full_run_walks_the_five_steps_asks_nothing_about_folders_and_offers_the_tui() {
    let mut fx = Fx::new();
    fx.statusline();
    let m = memory();
    // provider deepseek, no model; key from the environment option; merge Claude Code; open the TUI.
    let mut p = Script::new(vec![Reply::Choice(3), no(), Reply::Choice(1), yes(), yes()]);
    assert_eq!(run(&m, &mut p, &fx.env()), Outcome::Done { open_tui: true });
    let out = p.out();
    for needle in ["Paso 1 de 5 · Entorno", "Paso 2 de 5 · Proveedor", "Paso 3 de 5 · Clave o inicio de sesión", "Paso 4 de 5 · Claude Code", "Paso 5 de 5 · Resumen", "●○○○○", "●●●●●", "deepseek", "Proyectos"] {
        assert!(out.contains(needle), "{needle}
{out}");
    }
    for gone in ["Paso 6", "raíz", "Raíz", "carpeta"] { assert!(!out.contains(gone), "{gone}
{out}"); }
    assert!(p.asked.iter().all(|q| !q.contains("carpeta") && !q.contains("raíz")), "{:?}", p.asked);
    assert_eq!(m.engine_settings().engine, "deepseek");
    assert!(m.aether_roots().is_empty(), "the flow never saves a root");
    assert!(!fx.home().join("Documents").exists(), "the flow never creates a folder");
    assert!(fx.settings().is_file());
    assert_eq!(p.left(), 0);
}

#[test]
fn each_step_has_a_header_with_progress_and_the_welcome_stays_within_72_columns() {
    let fx = Fx::new();
    let mut p = Script::new(vec![Reply::Choice(0), no(), no(), no()]);
    run(&memory(), &mut p, &fx.env());
    let out = p.out();
    assert!(out.contains("AETHER") && out.contains("Ctrl+C"), "{out}");
    assert!(out.contains("Paso 2 de 5 · Proveedor  ●●○○○"), "{out}");
    assert!(out.lines().filter(|l| l.starts_with("Paso")).all(|l| l.chars().count() <= 72), "{out}");
    assert!(out.lines().take(4).all(|l| l.chars().count() <= 72), "{out}");
}

#[test]
fn messages_carry_their_tone_and_the_shell_command_stands_alone() {
    #[derive(Default)]
    struct Tones(Vec<(Tone, String)>);
    impl Prompter for Tones {
        fn say(&mut self, t: &str) { self.0.push((Tone::Plain, t.to_owned())); }
        fn emit(&mut self, tone: Tone, t: &str) { self.0.push((tone, t.to_owned())); }
        fn choice(&mut self, _: &str, _: &[String], _: usize) -> Ask<usize> { Ok(1) }
        fn yes_no(&mut self, _: &str, d: bool) -> Ask<bool> { Ok(d) }
        fn hidden(&mut self, _: &str) -> Ask<String> { Err(Aborted) }
    }
    let fx = Fx::new();
    let mut p = Tones::default();
    auth::run(&memory(), &mut p, &fx.env(), "deepseek").unwrap();
    assert!(p.0.iter().any(|(t, s)| *t == Tone::Warn && s.contains("DEEPSEEK_API_KEY no está definida")), "{:?}", p.0);
    assert!(p.0.iter().any(|(t, s)| *t == Tone::Command && *s == format!("    {}", env_command("DEEPSEEK_API_KEY"))), "{:?}", p.0);
    assert!(p.0.iter().all(|(t, _)| *t != Tone::Ok), "nothing was saved: no success line");
}

#[test]
fn the_summary_is_a_card_with_the_provider_the_agents_claude_code_and_the_projects_folder() {
    let mut fx = Fx::new();
    fx.statusline();
    fx.install("agy");
    let m = memory();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: true }, 1).unwrap();
    let lines = summary_lines(&m, &fx.env());
    let text: Vec<&str> = lines.iter().map(|(_, t)| t.as_str()).collect();
    assert!(text[0].contains("Todo listo"), "{text:?}");
    for needle in ["Proveedor", "agy", "Agentes listos", "Claude Code", "pendiente", "Proyectos", "GitHub"] { assert!(text.iter().any(|t| t.contains(needle)), "{needle}
{text:?}"); }
    claude::run(&mut Script::new(vec![yes()]), &fx.env()).unwrap();
    let after: Vec<String> = summary_lines(&m, &fx.env()).into_iter().map(|(_, t)| t).collect();
    assert!(after.iter().any(|t| t.contains("Claude Code") && t.contains("✓ integrado")), "{after:?}");
}

#[test]
fn the_summary_names_the_provider_and_the_ready_agents() {
    let fx = Fx::new();
    fx.install("agy");
    let m = memory();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: true }, 1).unwrap();
    let text = summary(&m, &fx.env());
    assert!(text.contains("agy"), "{text}");
    assert!(text.contains("Agentes listos") && text.contains("agy"), "{text}");
}

#[test]
fn declining_the_tui_ends_with_done_false() {
    let fx = Fx::new();
    let m = memory();
    let mut p = Script::new(vec![Reply::Choice(0), no(), no(), no()]);
    assert_eq!(run(&m, &mut p, &fx.env()), Outcome::Done { open_tui: false });
    assert!(p.out().contains("`aether`"), "a last line says how to come back: {}", p.out());
}

#[test]
fn cancelling_mid_run_keeps_what_was_confirmed_and_says_so() {
    let fx = Fx::new();
    let m = memory();
    // Provider saved, then the user cancels at the key step.
    let mut p = Script::new(vec![Reply::Choice(3), no()]);
    assert_eq!(run(&m, &mut p, &fx.env()), Outcome::Aborted);
    assert_eq!(m.engine_settings().engine, "deepseek");
    assert!(p.out().contains("Configuración cancelada"), "{}", p.out());
    assert!(!fx.settings().exists());
}

#[test]
fn the_panel_guidance_lists_the_diagnosis_and_the_exact_commands() {
    let fx = Fx::new();
    let text = guidance(&fx.env());
    for needle in ["claude", "Engram", "/provider", "/key deepseek", "aether setup", "Paso 1 · Entorno", "Paso 2 · Proveedor", "Paso 3 · Clave o inicio de sesión", "Paso 4 · Claude Code"] { assert!(text.contains(needle), "{needle}\n{text}"); }
    for gone in ["/roots", "Raíces", "raíz"] { assert!(!text.contains(gone), "{gone}\n{text}"); }
}

// ---------------------------------------------------------------- platform wording (linux-port S18)

#[test]
fn the_environment_hint_is_powershell_on_windows_and_export_for_bash_and_zsh_elsewhere() {
    let (intro, command) = auth::env_hint("DEEPSEEK_API_KEY", true);
    assert_eq!(intro, "Defínela una vez en PowerShell y abre una terminal nueva (no se escribe ningún archivo):");
    assert_eq!(command, "[Environment]::SetEnvironmentVariable(\"DEEPSEEK_API_KEY\", \"<tu-clave>\", \"User\")");
    let (intro, command) = auth::env_hint("ANTHROPIC_API_KEY", false);
    assert_eq!(command, "export ANTHROPIC_API_KEY=\"<tu-clave>\"");
    assert!(intro.contains("~/.bashrc") && intro.contains("~/.zshrc") && intro.contains("no escribe ningún archivo"), "{intro}");
    assert!(!intro.contains("PowerShell") && !command.contains("SetEnvironmentVariable"));
}

#[test]
fn the_key_store_is_named_for_the_platform() {
    let windows = auth::key_store_names(true);
    assert_eq!(windows.save_option, "Guardar en el Administrador de credenciales de Windows (campo oculto)");
    assert_eq!(windows.saved, "Clave guardada en el Administrador de credenciales de Windows.");
    assert_eq!(windows.present, "almacén de Windows o variable de entorno");
    assert_eq!(windows.failed, "La clave era válida, pero no se pudo guardar en el almacén de claves de Windows.");
    let unix = auth::key_store_names(false);
    assert_eq!(unix.save_option, "Guardar en el almacén de claves del sistema (campo oculto)");
    assert_eq!(unix.saved, "Clave guardada en el almacén de claves del sistema.");
    assert_eq!(unix.present, "almacén de claves del sistema o variable de entorno");
    assert!(unix.failed.contains("Secret Service") && unix.failed.contains("variable de entorno"), "{}", unix.failed);
    for text in [&unix.save_option, &unix.saved, &unix.present, &unix.failed] { assert!(!text.contains("Windows"), "{text}"); }
}

#[cfg(unix)]
#[test]
fn on_unix_a_failed_store_points_at_the_environment_variable_and_never_names_windows() {
    let fx = Fx::new();
    fx.stores["deepseek"].fail_set.store(true, Ordering::SeqCst);
    let mut p = Script::new(vec![Reply::Choice(0), hidden(KEY)]);
    assert_eq!(auth::run(&memory(), &mut p, &fx.env(), "deepseek"), Ok(()));
    assert!(p.out().contains("DEEPSEEK_API_KEY") && !p.out().contains("Windows") && !p.out().contains(KEY), "{}", p.out());
    assert!(p.asked.iter().chain(&p.said).all(|t| !t.contains("PowerShell")));
}

#[cfg(unix)]
#[test]
fn on_unix_the_whole_key_flow_speaks_in_unix_terms() {
    let fx = Fx::new();
    let mut p = Script::new(vec![Reply::Choice(0), hidden(KEY)]);
    assert_eq!(auth::run(&memory(), &mut p, &fx.env(), "deepseek"), Ok(()));
    assert!(p.out().contains("Clave guardada en el almacén de claves del sistema."), "{}", p.out());
    assert!(!p.out().contains("Windows"), "{}", p.out());
}

#[test]
fn a_status_line_path_with_a_space_is_merged_quoted_backed_up_and_idempotent() {
    let mut fx = Fx::new();
    let script = fx.root().join("my pkg").join("claude-statusline.mjs");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "// x").unwrap();
    fx.script_file = Some(script.clone());
    write_settings(&fx, "{\"model\":\"opus\",\"permissions\":{\"allow\":[\"Bash(ls)\"]}}");
    assert_eq!(claude::run(&mut Script::new(vec![yes()]), &fx.env()), Ok(()));
    let first = std::fs::read_to_string(fx.settings()).unwrap();
    let value = saved(&fx);
    assert_eq!((&value["model"], &value["permissions"]["allow"][0]), (&serde_json::json!("opus"), &serde_json::json!("Bash(ls)")), "the user's keys survive");
    let command = value["statusLine"]["command"].as_str().unwrap();
    assert_eq!(command, claude::status_line_command(&script, !cfg!(windows)));
    if !cfg!(windows) { assert_eq!(command, format!("node '{}'", script.display())); }
    assert!(command.contains("my pkg"));
    assert_eq!(backups(&fx).len(), 1, "the original was copied before the write");
    let mut p = Script::new(vec![]);
    assert_eq!(claude::run(&mut p, &fx.env()), Ok(()));
    assert!(p.asked.is_empty() && p.out().contains("ya está configurada"), "{}", p.out());
    assert_eq!(std::fs::read_to_string(fx.settings()).unwrap(), first, "a second run changes nothing");
    assert_eq!(backups(&fx).len(), 1, "and makes no second backup");
}

#[cfg(unix)]
#[test]
fn on_unix_the_panel_guidance_names_the_system_key_store_not_the_windows_one() {
    let fx = Fx::new();
    let text = guidance(&fx.env());
    assert!(text.contains("almacén de claves del sistema") && !text.contains("Administrador de credenciales"), "{text}");
}

#[test]
fn local_is_ready_with_a_model_in_the_environment_and_never_needs_a_key() {
    let fx = Fx::new();
    assert_eq!(provider::status("local", &fx.env()), provider::Status::NotConfigured, "no model yet");
    fx.set_var("AETHER_LOCAL_MODEL", "qwen3:4b");
    assert_eq!(provider::status("local", &fx.env()), provider::Status::Ready);
    fx.set_var("AETHER_LOCAL_URL", "http://example.com/v1");
    assert_eq!(provider::status("local", &fx.env()), provider::Status::NotConfigured, "a non-loopback address is refused");
    fx.set_var("AETHER_LOCAL_URL", "http://localhost:11434/v1");
    assert_eq!(provider::status("local", &fx.env()), provider::Status::Ready);
    assert_eq!(provider::Status::NotConfigured.label(), "sin configurar");
    let text = guidance(&fx.env());
    assert!(text.contains("local: listo"), "{text}");
    assert!(!text.contains("local: necesita clave"), "{text}");
}
