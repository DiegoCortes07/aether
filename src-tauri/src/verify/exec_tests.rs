use super::allowlist::Program;
use super::exec::*;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-exec-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn node() -> PathBuf {
    resolve_program(Program::Node, &std::env::var("PATH").unwrap_or_default(), &[]).expect("node is on the PATH of the test machine")
}

fn real_env() -> Vec<(String, String)> { std::env::vars().collect() }

fn no_stop() -> AtomicBool { AtomicBool::new(false) }

fn real_job() -> Box<NewContainment> { Box::new(job_containment) }

struct Fake { folder: PathBuf, run_dir: PathBuf }

/// A folder holding the fake agent (a node script) and a separate scratch folder.
fn fake(tag: &str, script: &str) -> (Spec, Fake) {
    let folder = scratch(tag);
    let run_dir = scratch(&format!("{tag}-run"));
    std::fs::write(folder.join("agent.js"), script).unwrap();
    let spec = Spec {
        program: node(),
        args: vec!["agent.js".to_string()],
        cwd: folder.clone(),
        scratch: run_dir.clone(),
        target_dir: None,
        host_env: real_env(),
        timeout: Duration::from_secs(30),
        forbidden: vec![],
    };
    (spec, Fake { folder, run_dir })
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
        let _ = std::fs::remove_dir_all(&self.run_dir);
    }
}

fn env_with(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env = real_env();
    env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    env
}

/// A node script that starts a grandchild which beats a heart into `beat.txt` ten times a second, forever.
fn grandchild_script(after: &str) -> String {
    format!(
        r#"const {{ spawn }} = require('node:child_process');
const fs = require('node:fs');
fs.writeFileSync('grandchild.js', "const fs=require('node:fs');setInterval(()=>fs.appendFileSync('beat.txt','x'),100);");
const child = spawn(process.execPath, ['grandchild.js'], {{ stdio: ['ignore', 'inherit', 'inherit'] }});
const iv = setInterval(() => {{ if (fs.existsSync('beat.txt')) {{ clearInterval(iv); {after} }} }}, 50);
"#
    )
}

fn beat_len(dir: &Path) -> u64 { std::fs::metadata(dir.join("beat.txt")).map(|m| m.len()).unwrap_or(0) }

/// True when nothing has been written to the heart for a while.
fn heart_stopped(dir: &Path) -> bool {
    let before = beat_len(dir);
    std::thread::sleep(Duration::from_millis(700));
    beat_len(dir) == before
}

// ---- the process tree ---------------------------------------------------------------------------------------

#[test]
fn a_long_check_is_stopped_at_the_time_limit_and_no_grandchild_stays_alive() {
    let (mut spec, f) = fake("timeout", &grandchild_script("setTimeout(() => {}, 60000);"));
    spec.timeout = Duration::from_millis(6000);
    let started = Instant::now();
    let run = run(&spec, &*real_job(), &no_stop());
    assert_eq!(run.outcome, Outcome::TimedOut, "{run:?}");
    assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    assert!(beat_len(&f.folder) > 0, "the grandchild really ran");
    assert!(heart_stopped(&f.folder), "the grandchild is dead");
}

#[test]
fn a_grandchild_left_behind_by_a_check_that_ends_is_killed_with_the_run() {
    let (spec, f) = fake("orphan", &grandchild_script("process.exit(0);"));
    let started = Instant::now();
    let run = run(&spec, &*real_job(), &no_stop());
    let took = started.elapsed();
    assert_eq!(run.outcome, Outcome::Exited(0), "{run:?}");
    assert!(took < Duration::from_secs(4), "{took:?}: the leftovers are killed at once, not after waiting for their pipes");
    assert!(beat_len(&f.folder) > 0, "the grandchild really ran");
    assert!(heart_stopped(&f.folder), "the grandchild did not outlive the run");
}

#[test]
fn a_stop_request_kills_the_whole_tree_and_says_so() {
    let (spec, f) = fake("stop", &grandchild_script("setTimeout(() => {}, 60000);"));
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let watched = f.folder.clone();
    let trigger = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(20);
        while beat_len(&watched) == 0 && Instant::now() < end { std::thread::sleep(Duration::from_millis(50)); }
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let run = run(&spec, &*real_job(), &stop);
    trigger.join().unwrap();
    assert_eq!(run.outcome, Outcome::Stopped, "{run:?}");
    assert!(started.elapsed() < Duration::from_secs(25));
    assert!(heart_stopped(&f.folder));
    let already = AtomicBool::new(true);
    let (spec2, _f2) = fake("stop2", "require('node:fs').writeFileSync('ran.txt','x');");
    assert!(matches!(run_with_marker(&spec2, &already), Outcome::NotRun(_)));
}

fn run_with_marker(spec: &Spec, stop: &AtomicBool) -> Outcome {
    let out = run(spec, &*real_job(), stop).outcome;
    assert!(!spec.cwd.join("ran.txt").exists(), "a refused run never starts the program");
    out
}

#[test]
fn the_exit_code_is_reported_and_stdin_is_closed() {
    for code in [0, 1, 3, 255] {
        let (spec, _f) = fake("exit", &format!("process.exit({code});"));
        assert_eq!(run(&spec, &*real_job(), &no_stop()).outcome, Outcome::Exited(code));
    }
    let (spec, _f) = fake("stdin", "process.stdin.on('data',()=>{}).on('end',()=>{console.log('EOF');process.exit(0)});setTimeout(()=>{console.log('STILL OPEN');process.exit(9)},5000);");
    let r = run(&spec, &*real_job(), &no_stop());
    assert_eq!(r.outcome, Outcome::Exited(0), "{r:?}");
    assert!(r.output.contains("EOF"), "{}", r.output);
}

#[test]
fn the_check_runs_at_below_normal_priority() {
    let (spec, _f) = fake("prio", "console.log('PRIO=' + require('node:os').getPriority());");
    let r = run(&spec, &*real_job(), &no_stop());
    #[cfg(windows)]
    assert!(r.output.contains("PRIO=10"), "BELOW_NORMAL maps to 10 in node: {}", r.output);
    #[cfg(unix)]
    {
        // Five nice levels below whoever runs the tests.
        let own = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        assert!(r.output.contains(&format!("PRIO={}", (own + 5).min(19))), "{} (own {own})", r.output);
    }
}

#[test]
fn the_limits_are_those_of_the_design() {
    assert_eq!(HEAD_BYTES, 8 * 1024);
    assert_eq!(TAIL_BYTES, 56 * 1024);
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(600));
    assert_eq!(MAX_TIMEOUT, Duration::from_secs(1800));
    assert_eq!(ENV_ALLOW.len(), 27);
    for secret in ["DEEPSEEK_API_KEY", "GH_TOKEN", "NODE_OPTIONS", "GIT_DIR", "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "CARGO_REGISTRY_TOKEN"] {
        assert!(!ENV_ALLOW.iter().any(|n| n.eq_ignore_ascii_case(secret)), "{secret} must never be on the list");
    }
    assert_eq!(effective_timeout(Duration::from_secs(5)), Duration::from_secs(5));
    assert_eq!(effective_timeout(MAX_TIMEOUT), MAX_TIMEOUT);
    assert_eq!(effective_timeout(MAX_TIMEOUT + Duration::from_secs(1)), MAX_TIMEOUT, "a longer wish is cut");
    assert_eq!(effective_timeout(Duration::from_secs(86_400)), MAX_TIMEOUT);
    assert_eq!(effective_timeout(Duration::ZERO), Duration::ZERO);
}

#[test]
fn the_duration_is_measured() {
    let (spec, _f) = fake("duration", "setTimeout(()=>{},600);");
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.duration_ms >= 500 && r.duration_ms < 8000, "{}", r.duration_ms);
}

// ---- the output ---------------------------------------------------------------------------------------------

#[test]
fn a_huge_output_keeps_its_start_and_its_end_with_a_marker_and_counts_everything() {
    let script = "console.log('FIRST LINE');\nconst line = 'x'.repeat(99) + '\\n';\nfor (let i = 0; i < 60000; i++) process.stdout.write(line);\nconsole.log('LAST LINE');";
    let (spec, _f) = fake("huge", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert_eq!(r.outcome, Outcome::Exited(0), "{:?}", r.outcome);
    assert!(r.total_bytes > 6_000_000, "{}", r.total_bytes);
    assert!(r.truncated);
    assert!(r.output.starts_with("FIRST LINE"), "{}", &r.output[..40.min(r.output.len())]);
    assert!(r.output.trim_end().ends_with("LAST LINE"));
    assert!(r.output.contains("bytes omitidos"));
    assert!(r.output.len() <= HEAD_BYTES + TAIL_BYTES + 100, "{}", r.output.len());
    assert!(r.output.lines().all(|l| l.len() <= 100 || l.starts_with('[')), "cut at line boundaries only");
    let marker = r.output.lines().find(|l| l.starts_with("[…")).expect("a marker");
    let omitted: u64 = marker.split_whitespace().nth(1).unwrap().parse().unwrap();
    let kept = r.output.len() as u64 - (marker.len() as u64 + 1);
    assert_eq!(omitted + kept, r.total_bytes, "what is shown plus what the marker says was left out is everything written");
}

#[test]
fn a_short_output_is_returned_whole_and_untruncated_with_stdout_and_stderr() {
    let (spec, _f) = fake("short", "console.log('to stdout');console.error('to stderr');");
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.truncated);
    assert!(r.output.contains("to stdout") && r.output.contains("to stderr"), "{}", r.output);
    assert_eq!(r.total_bytes, 20, "ten bytes on each stream");
    assert!(!r.output.contains("omitidos"));
}

#[test]
fn a_key_in_the_output_never_appears_wherever_it_sits() {
    let key = "sk-proj-abcdefghijklmnop1234";
    let script = format!(
        "console.log('head {key} head');\nconst filler = 'filler line of ordinary text\\n';\nfor (let i = 0; i < 6000; i++) process.stdout.write(filler);\nconsole.log('tail {key} tail');\nconsole.log('DEEPSEEK_API_KEY=plainvalue123');"
    );
    let (spec, _f) = fake("secret", &script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.output.contains("sk-proj-abcdefghijklmnop1234"), "{}", &r.output[..200.min(r.output.len())]);
    assert!(!r.output.contains("abcdefghijklmnop"));
    assert!(!r.output.contains("plainvalue123"));
    assert!(r.output.contains("[redacted]"));
    assert!(r.output.contains("head ") && r.output.contains(" tail"));
}

#[test]
fn a_key_inside_one_enormous_line_leaves_no_fragment_when_the_line_is_cut() {
    let script = "const key = 'sk-proj-abcdefghijklmnop1234';\nprocess.stdout.write('A'.repeat(100000) + key + 'B'.repeat(100000));";
    let (spec, _f) = fake("bigline", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.truncated);
    for fragment in ["sk-proj", "abcdefghijkl", "mnop1234", "proj-abc"] {
        assert!(!r.output.contains(fragment), "{fragment}");
    }
}

#[test]
fn control_characters_and_invalid_utf8_become_plain_text() {
    let script = "process.stdout.write(Buffer.from([0x1b,0x5b,0x33,0x31,0x6d,0x72,0x65,0x64,0x0d,0x0a,0xff,0xfe,0x6f,0x6b,0x00,0x07,0x0a]));";
    let (spec, _f) = fake("control", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.output.starts_with("red") && r.output.contains("ok"), "{:?}", r.output);
    assert!(!r.output.contains("[31m"), "the whole escape sequence goes, not only its first byte: {:?}", r.output);
    assert!(r.output.chars().all(|c| !c.is_control() || c == '\n' || c == '\t'), "{:?}", r.output);
    let (tabs, _g) = fake("tabs", r"process.stdout.write('a\tb\nc\n');");
    let kept = run(&tabs, &*real_job(), &no_stop());
    assert_eq!(kept.output, "a\tb\nc\n", "tabs and newlines are text, not control noise");
}

// ---- the environment ------------------------------------------------------------------------------------------

#[test]
fn the_check_sees_only_the_environment_it_needs_and_none_of_the_apps_secrets() {
    let (mut spec, f) = fake("env", "console.log('ENV=' + JSON.stringify(process.env));");
    let target = scratch("env-target");
    spec.target_dir = Some(target.clone());
    spec.host_env = env_with(&[
        ("DEEPSEEK_API_KEY", "ds-secret-value"), ("GH_TOKEN", "ghp_secret_value"), ("ANTHROPIC_API_KEY", "an-secret"),
        ("NODE_OPTIONS", "--require evil.js"), ("GIT_DIR", "C:/evil/.git"), ("npm_config_//registry.npmjs.org/:_authToken", "npm-secret"),
        ("AETHER_OFFLINE", "1"), ("TEMP", "C:/real/temp"), ("TMP", "C:/real/tmp"), ("CI", "false"), ("CARGO_TARGET_DIR", "C:/elsewhere"),
    ]);
    let r = run(&spec, &*real_job(), &no_stop());
    let line = r.output.lines().find(|l| l.starts_with("ENV=")).unwrap_or_else(|| panic!("{}", r.output));
    let env: serde_json::Value = serde_json::from_str(&line[4..]).unwrap();
    let names: Vec<String> = env.as_object().unwrap().keys().map(|k| k.to_ascii_uppercase()).collect();
    for hidden in ["DEEPSEEK_API_KEY", "GH_TOKEN", "ANTHROPIC_API_KEY", "NODE_OPTIONS", "GIT_DIR", "AETHER_OFFLINE", "NPM_CONFIG_//REGISTRY.NPMJS.ORG/:_AUTHTOKEN"] {
        assert!(!names.contains(&hidden.to_string()), "{hidden} leaked: {names:?}");
    }
    assert!(!line.contains("secret"), "no secret value anywhere in the environment");
    let get = |k: &str| env.as_object().unwrap().iter().find(|(name, _)| name.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str().unwrap().to_string());
    #[cfg(windows)]
    assert!(get("PATH").is_some() && get("SystemRoot").is_some(), "{names:?}");
    #[cfg(unix)]
    assert!(get("PATH").is_some() && get("HOME").is_some(), "{names:?}");
    let tmp = f.run_dir.join("tmp").to_string_lossy().to_lowercase();
    assert_eq!(get("TEMP").map(|t| t.to_lowercase()), Some(tmp.clone()));
    assert_eq!(get("TMP").map(|t| t.to_lowercase()), Some(tmp));
    assert!(f.run_dir.join("tmp").is_dir(), "the run's temp folder exists");
    assert_eq!(get("CARGO_TARGET_DIR").map(|t| t.to_lowercase()), Some(target.to_string_lossy().to_lowercase()), "the shared build folder wins over the app's own");
    assert_eq!(get("CI").as_deref(), Some("1"));
    assert_eq!(get("NO_COLOR").as_deref(), Some("1"));
    assert_eq!(get("CARGO_TERM_COLOR").as_deref(), Some("never"));
    #[cfg(unix)]
    assert_eq!(get("TMPDIR"), Some(f.run_dir.join("tmp").to_string_lossy().into_owned()), "the check's temporary files go to its own folder");
    let _ = std::fs::remove_dir_all(target);
}

#[cfg(unix)]
#[test]
fn build_env_on_unix_passes_the_listed_names_by_exact_name_and_the_fixed_ones_win() {
    let (mut spec, _f) = fake("buildenv-unix", "");
    spec.target_dir = None;
    spec.host_env = [
        ("PATH", "/does/not/exist"), ("HOME", "/home/me"), ("TMPDIR", "/real/tmp"), ("XDG_CONFIG_HOME", "/c"), ("XDG_DATA_HOME", "/d"), ("XDG_CACHE_HOME", "/k"),
        ("LD_LIBRARY_PATH", "/l"), ("TERM", "xterm"), ("LANG", "C.UTF-8"), ("LC_ALL", "C"), ("RUSTUP_HOME", "/r"), ("CARGO_HOME", "/cargo"),
        ("path", "/lower"), ("home", "/lower-home"), ("DEEPSEEK_API_KEY", "x"), ("GH_TOKEN", "y"), ("LD_PRELOAD", "evil.so"), ("SSH_AUTH_SOCK", "/s"), ("", "empty"),
    ].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let env = build_env(&spec);
    let value = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    for (name, expected) in [("HOME", "/home/me"), ("XDG_CONFIG_HOME", "/c"), ("XDG_DATA_HOME", "/d"), ("XDG_CACHE_HOME", "/k"), ("LD_LIBRARY_PATH", "/l"), ("LANG", "C.UTF-8"), ("LC_ALL", "C"), ("RUSTUP_HOME", "/r"), ("CARGO_HOME", "/cargo")] {
        assert_eq!(value(name).as_deref(), Some(expected), "{name}");
    }
    assert_eq!(value("PATH").as_deref(), Some(""), "a PATH with no usable folder ends up empty");
    assert_eq!(value("TERM").as_deref(), Some("dumb"), "the fixed value wins over the app's");
    assert_eq!(value("TMPDIR"), Some(spec.scratch.join("tmp").to_string_lossy().into_owned()));
    assert_eq!(value("TEMP"), value("TMPDIR"));
    for hidden in ["path", "home", "DEEPSEEK_API_KEY", "GH_TOKEN", "LD_PRELOAD", "SSH_AUTH_SOCK", ""] {
        assert!(value(hidden).is_none(), "{hidden} leaked");
    }
    assert_eq!(env.len(), env.iter().map(|(n, _)| n).collect::<std::collections::HashSet<_>>().len(), "no name twice");
}

#[cfg(windows)]
#[test]
fn build_env_passes_the_listed_names_only_and_adds_the_fixed_ones() {
    let (mut spec, _f) = fake("buildenv", "");
    spec.target_dir = None;
    spec.host_env = vec![
        ("Path".into(), "C:\\a;C:\\b".into()), ("SYSTEMROOT".into(), "C:\\Windows".into()), ("cargo_home".into(), "C:\\cargo".into()),
        ("DEEPSEEK_API_KEY".into(), "x".into()), ("GH_TOKEN".into(), "y".into()), ("PATHEXTRA".into(), "z".into()), ("".into(), "empty".into()),
    ];
    let env = build_env(&spec);
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(names.contains(&"SYSTEMROOT") && names.contains(&"cargo_home") && names.iter().any(|n| n.eq_ignore_ascii_case("path")), "{names:?}");
    assert!(!names.iter().any(|n| ["DEEPSEEK_API_KEY", "GH_TOKEN", "PATHEXTRA", ""].contains(n)), "{names:?}");
    assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("CARGO_TARGET_DIR")), "no shared folder given, none set");
    let value = |k: &str| env.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
    assert_eq!(value("CI").as_deref(), Some("1"));
    assert_eq!(value("TERM").as_deref(), Some("dumb"));
    assert_eq!(value("DOTNET_CLI_TELEMETRY_OPTOUT").as_deref(), Some("1"));
    assert_eq!(value("TEMP").map(|t| t.to_lowercase()), Some(spec.scratch.join("tmp").to_string_lossy().to_lowercase()));
    assert_eq!(names.len(), names.iter().collect::<std::collections::HashSet<_>>().len(), "no name twice");
}

#[test]
fn a_command_of_the_user_gets_their_environment_but_no_key_or_token_of_a_provider() {
    let (mut spec, f) = fake("userenv", "");
    let file = f.folder.join("agent.js").to_string_lossy().into_owned();
    spec.host_env = [
        ("JAVA_HOME", "C:\\java"), ("TEMP", "C:\\suyo"), ("HTTPS_PROXY", "http://proxy:80"), ("DATABASE_URL", "postgres://localhost/x"), ("GIT_EDITOR", "code --wait"), ("TERM", "xterm"),
        ("GOOGLE_APPLICATION_CREDENTIALS", &file), ("DEEPSEEK_API_KEY", "x"), ("GH_TOKEN", "y"), ("AWS_SECRET_ACCESS_KEY", "z"), ("ANTHROPIC_BASE_URL", "https://x"), ("DB_PASSWORD", "hunter2"),
        ("ALGO", "sk-proj-abcdefghijklmnop1234"), ("PSModulePath", "C:\\modulos"), ("=C:", "C:\\x"),
    ].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let env = user_env(&spec);
    let value = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    for (name, expected) in [("JAVA_HOME", "C:\\java"), ("TEMP", "C:\\suyo"), ("HTTPS_PROXY", "http://proxy:80"), ("DATABASE_URL", "postgres://localhost/x"), ("GIT_EDITOR", "code --wait"), ("GOOGLE_APPLICATION_CREDENTIALS", &file), ("TERM", "dumb"), ("CI", "1")] {
        assert_eq!(value(name), Some(expected), "{name}");
    }
    for hidden in ["DEEPSEEK_API_KEY", "GH_TOKEN", "AWS_SECRET_ACCESS_KEY", "ANTHROPIC_BASE_URL", "DB_PASSWORD", "ALGO", "PSModulePath", "=C:"] { assert_eq!(value(hidden), None, "{hidden}"); }
}

#[test]
fn who_follows_a_run_reads_it_while_it_goes_on_and_more_of_it_than_the_run_keeps() {
    let script = "console.log('primera'); const t = setInterval(() => { if (require('fs').existsSync('ya')) { clearInterval(t); for (let i = 0; i < 4000; i++) console.log('linea ' + i + ' ' + 'y'.repeat(40)); } }, 20);";
    let (spec, f) = fake("live", script);
    let live = Live::default();
    let run = std::thread::spawn({ let live = live.clone(); move || followed(&live, || run(&spec, &*real_job(), &no_stop())) });
    let waited = Instant::now();
    while !live.text().contains("primera") { assert!(waited.elapsed() < Duration::from_secs(20), "it was never heard"); std::thread::sleep(Duration::from_millis(20)); }
    assert!(!run.is_finished(), "it is read while it runs");
    std::fs::write(f.folder.join("ya"), "").unwrap();
    let run = run.join().unwrap();
    assert!(run.truncated && !run.output.contains("linea 2000 "), "the run keeps its two ends");
    assert!(live.text().contains("linea 2000 ") && live.text().contains("linea 3999 "));
    assert!(follower().is_none(), "nobody follows what this thread runs");
}

// ---- it never runs without a container ---------------------------------------------------------------------------

struct Refuses;
impl Containment for Refuses {
    fn assign(&self, _: crate::terminal::sys::ProcessRef) -> io::Result<()> { Err(io::Error::new(io::ErrorKind::PermissionDenied, "already in a job")) }
    fn terminate(&self) {}
}

#[test]
fn without_a_container_nothing_runs() {
    let (spec, f) = fake("nojob", "require('node:fs').writeFileSync('ran.txt','x');");
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let none: Box<NewContainment> = Box::new(move || { counter.fetch_add(1, Ordering::SeqCst); Err(io::Error::new(io::ErrorKind::Other, "no job objects")) });
    let r = run(&spec, &*none, &no_stop());
    assert!(matches!(&r.outcome, Outcome::NotRun(why) if why.contains("no se ejecuta")), "{r:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!f.folder.join("ran.txt").exists(), "the program never started");
}

#[cfg(unix)]
#[test]
fn if_the_process_cannot_be_put_in_the_container_it_is_killed_at_once() {
    // There is no suspended start on Unix: the program is already running, so it is killed with its group before it gets far.
    let (spec, f) = fake("assignfail-unix", "setTimeout(()=>require('node:fs').writeFileSync('ran.txt','x'),1500);setTimeout(()=>{},30000);");
    let broken: Box<NewContainment> = Box::new(|| Ok(Box::new(Refuses) as Box<dyn Containment>));
    let started = Instant::now();
    let r = run(&spec, &*broken, &no_stop());
    assert!(matches!(&r.outcome, Outcome::NotRun(why) if why.contains("no se ejecuta")), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(5), "and it does not wait for the program");
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!f.folder.join("ran.txt").exists(), "the program was killed before it did its work");
}

#[cfg(windows)]
#[test]
fn if_the_process_cannot_be_put_in_the_container_it_is_killed_before_it_runs() {
    let (spec, f) = fake("assignfail", "require('node:fs').writeFileSync('ran.txt','x');setTimeout(()=>{},30000);");
    let broken: Box<NewContainment> = Box::new(|| Ok(Box::new(Refuses) as Box<dyn Containment>));
    let started = Instant::now();
    let r = run(&spec, &*broken, &no_stop());
    assert!(matches!(&r.outcome, Outcome::NotRun(why) if why.contains("no se ejecuta")), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(5), "and it does not wait for the program");
    std::thread::sleep(Duration::from_millis(800));
    assert!(!f.folder.join("ran.txt").exists(), "the program never got to run a single line");
}

// ---- what is refused before anything starts -----------------------------------------------------------------------

fn context(tag: &str) -> (Context, Fake) {
    let (spec, f) = fake(tag, "require('node:fs').writeFileSync('ran.txt','x');");
    (Context { cwd: spec.cwd.clone(), scratch: spec.scratch.clone(), target_dir: None, host_env: real_env(), timeout: Duration::from_secs(20), forbidden: vec![] }, f)
}

fn panics_if_called() -> Box<NewContainment> { Box::new(|| panic!("nothing may be started for a refused command")) }

#[test]
fn shells_and_commands_outside_the_list_are_refused_without_starting_anything() {
    let (ctx, f) = context("refuse");
    for command in ["cmd /c cargo test", "powershell -Command cargo test", "sh -c 'cargo test'", "bash -c cargo", "cargo build", "node script.js", "git status", "", "cargo test && calc"] {
        let r = execute(command, &ctx, &*panics_if_called(), &no_stop());
        assert!(matches!(&r.outcome, Outcome::NotRun(why) if !why.is_empty()), "{command}: {r:?}");
        assert_eq!((r.total_bytes, r.output.as_str()), (0, ""));
    }
    assert!(!f.folder.join("ran.txt").exists());
}

#[test]
fn an_allowed_command_whose_program_is_not_installed_is_not_run_and_says_which() {
    let (mut ctx, _f) = context("missing");
    ctx.host_env = vec![("PATH".into(), String::new())];
    let r = execute("cargo test", &ctx, &*panics_if_called(), &no_stop());
    assert!(matches!(&r.outcome, Outcome::NotRun(why) if why.contains("cargo")), "{r:?}");
}

#[test]
fn network_and_unc_places_are_refused_for_the_folder_the_scratch_and_the_shared_build_dir() {
    let (spec, _f) = fake("unc", "require('node:fs').writeFileSync('ran.txt','x');");
    let never = panics_if_called();
    #[cfg(windows)]
    let bad_places = [r"\\server\share\x", r"\\?\UNC\server\share\x", "//server/share/x", r"\\.\pipe\x", r"\\?\GLOBALROOT\x", "relative/dir", "x", ""];
    // On Unix //server/share/x is an ordinary absolute path, so only what is not absolute is refused up front.
    #[cfg(unix)]
    let bad_places = [r"\\server\share\x", "relative/dir", "x", ""];
    for bad in bad_places {
        let mut s = spec.clone();
        s.cwd = PathBuf::from(bad);
        let r = run(&s, &*never, &no_stop());
        assert!(matches!(r.outcome, Outcome::NotRun(_)), "cwd {bad:?}: {r:?}");
        let mut s = spec.clone();
        s.scratch = PathBuf::from(bad);
        assert!(matches!(run(&s, &*never, &no_stop()).outcome, Outcome::NotRun(_)), "scratch {bad:?}");
        let mut s = spec.clone();
        s.target_dir = Some(PathBuf::from(bad));
        assert!(matches!(run(&s, &*never, &no_stop()).outcome, Outcome::NotRun(_)), "target {bad:?}");
    }
    let mut missing = spec.clone();
    missing.cwd = spec.cwd.join("not-there");
    assert!(matches!(run(&missing, &*never, &no_stop()).outcome, Outcome::NotRun(_)));
    let mut no_program = spec.clone();
    no_program.program = spec.cwd.join("nothing");
    assert!(matches!(run(&no_program, &*never, &no_stop()).outcome, Outcome::NotRun(_)));
    let mut relative = spec.clone();
    relative.program = PathBuf::from("node");
    assert!(matches!(run(&relative, &*never, &no_stop()).outcome, Outcome::NotRun(_)), "a program is always an absolute path");
}

#[cfg(unix)]
#[test]
fn location_problem_on_unix_wants_an_absolute_path_and_ignores_drive_letters() {
    let local = |_: char| false;
    let everything_remote = |_: char| true;
    assert_eq!(location_problem(Path::new("/work/proj"), &local), None);
    assert_eq!(location_problem(Path::new("/"), &local), None);
    assert_eq!(location_problem(Path::new("/work/proj"), &everything_remote), None, "there are no drive letters to ask about");
    assert_eq!(location_problem(&std::env::temp_dir(), &local), None);
    for relative in ["relative", "./x", "../x", "", r"C:\work\proj", "C:/work/proj"] {
        assert!(location_problem(Path::new(relative), &local).is_some_and(|w| w.contains("absoluta")), "{relative:?}");
    }
}

#[cfg(windows)]
#[test]
fn location_problem_names_the_reason_for_each_kind_of_place() {
    let local = |_: char| false;
    let remote = |c: char| c.eq_ignore_ascii_case(&'z');
    assert_eq!(location_problem(Path::new(r"C:\work\proj"), &local), None);
    assert_eq!(location_problem(Path::new("C:/work/proj"), &local), None);
    assert_eq!(location_problem(Path::new(r"\\?\C:\work\proj"), &local), None, "a canonical local path is fine");
    assert!(location_problem(Path::new(r"\\server\share"), &local).is_some_and(|w| w.contains("red")));
    assert!(location_problem(Path::new(r"\\?\UNC\server\share"), &local).is_some_and(|w| w.contains("red")));
    assert!(location_problem(Path::new(r"\\?\unc\server\share"), &local).is_some());
    assert!(location_problem(Path::new(r"\\.\pipe\x"), &local).is_some());
    assert!(location_problem(Path::new("//server/share"), &local).is_some());
    assert!(location_problem(Path::new(r"Z:\share"), &remote).is_some_and(|w| w.contains("red")));
    assert!(location_problem(Path::new(r"z:\share"), &remote).is_some());
    assert!(location_problem(Path::new(r"\\?\Z:\share"), &remote).is_some());
    assert_eq!(location_problem(Path::new(r"D:\share"), &remote), None);
    assert!(location_problem(Path::new("relative"), &local).is_some_and(|w| w.contains("absoluta")));
    assert!(location_problem(Path::new(""), &local).is_some());
}

// ---- the program ------------------------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn on_unix_the_program_is_a_bare_name_with_an_execute_bit_in_a_trusted_folder_of_the_path() {
    use std::os::unix::fs::PermissionsExt;
    let make = |dir: &Path, name: &str, mode: u32| {
        std::fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let (good, planted, other) = (scratch("upath-good"), scratch("upath-planted"), scratch("upath-other"));
    make(&good, "cargo", 0o755);
    make(&planted, "cargo", 0o755);
    make(&other, "cargo", 0o755);
    make(&other, "npm", 0o755);
    make(&other, "pnpm", 0o644);
    make(&other, "go.exe", 0o755);
    let d = |p: &PathBuf| p.to_string_lossy().to_string();
    let entries = [PathBuf::from("."), PathBuf::new(), PathBuf::from("relative"), planted.clone(), good.clone(), other.clone(), PathBuf::from("/does/not/exist")];
    let path = std::env::join_paths(&entries).unwrap().to_string_lossy().into_owned();
    assert_eq!(resolve_program(Program::Cargo, &path, &[planted.as_path()]).unwrap(), good.join("cargo"), "the planted copy and the relative entries are skipped");
    assert_eq!(resolve_program(Program::Cargo, &path, &[planted.as_path(), good.as_path()]).unwrap(), other.join("cargo"));
    assert_eq!(resolve_program(Program::Cargo, &path, &[planted.as_path(), good.as_path(), other.as_path()]), None);
    assert_eq!(resolve_program(Program::Npm, &path, &[]).unwrap(), other.join("npm"), "npm is a plain executable here, not a .cmd shim");
    assert_eq!(resolve_program(Program::Pnpm, &path, &[]), None, "a file without an execute bit is not a program");
    assert_eq!(resolve_program(Program::Go, &path, &[]), None, "go.exe is not go");
    assert_eq!(resolve_program(Program::Cargo, "", &[]), None);
    let under = planted.join("sub");
    std::fs::create_dir_all(&under).unwrap();
    make(&under, "cargo", 0o755);
    assert_eq!(resolve_program(Program::Cargo, &d(&under), &[planted.as_path()]), None, "a folder inside a forbidden one is forbidden too");
    for p in [good, planted, other] { let _ = std::fs::remove_dir_all(p); }
}

#[cfg(windows)]
#[test]
fn the_program_is_found_only_in_absolute_existing_folders_of_the_path_outside_the_forbidden_ones() {
    let good = scratch("path-good");
    let planted = scratch("path-planted");
    let other = scratch("path-other");
    std::fs::write(good.join("cargo.exe"), "").unwrap();
    std::fs::write(planted.join("cargo.exe"), "").unwrap();
    std::fs::write(other.join("cargo.exe"), "").unwrap();
    std::fs::write(other.join("npm.cmd"), "").unwrap();
    std::fs::write(other.join("pnpm.exe"), "").unwrap();
    let join = |dirs: &[String]| dirs.join(";");
    let d = |p: &PathBuf| p.to_string_lossy().to_string();
    let path = join(&[".".into(), "".into(), "relative".into(), d(&planted), d(&good), d(&other), r"C:\does\not\exist".into(), r"\\server\share".into()]);
    let found = resolve_program(Program::Cargo, &path, &[planted.as_path()]).unwrap();
    assert_eq!(found, good.join("cargo.exe"), "the planted copy and the relative entries are skipped");
    assert_eq!(resolve_program(Program::Cargo, &path, &[planted.as_path(), good.as_path()]).unwrap(), other.join("cargo.exe"));
    assert_eq!(resolve_program(Program::Cargo, &path, &[planted.as_path(), good.as_path(), other.as_path()]), None);
    assert_eq!(resolve_program(Program::Npm, &path, &[]).unwrap(), other.join("npm.cmd"), "npm is a .cmd shim");
    assert_eq!(resolve_program(Program::Pnpm, &path, &[]).unwrap(), other.join("pnpm.exe"));
    assert_eq!(resolve_program(Program::Pytest, &path, &[]), None);
    assert_eq!(resolve_program(Program::Cargo, "", &[]), None);
    assert_eq!(resolve_program(Program::Cargo, &d(&planted), &[planted.as_path()]), None);
    let under = planted.join("sub");
    std::fs::create_dir_all(&under).unwrap();
    std::fs::write(under.join("cargo.exe"), "").unwrap();
    assert_eq!(resolve_program(Program::Cargo, &d(&under), &[planted.as_path()]), None, "a folder inside a forbidden one is forbidden too");
    for p in [good, planted, other] { let _ = std::fs::remove_dir_all(p); }
}

#[cfg(unix)]
#[test]
fn clean_path_on_unix_keeps_the_good_folders_in_order_and_drops_the_rest() {
    let good = scratch("uclean-good");
    let bad = scratch("uclean-bad");
    let d = |p: &PathBuf| p.to_string_lossy().to_string();
    let cleaned = clean_path(&format!("{}:relative::.:{}:{}:/no/such/dir", d(&bad), d(&good), d(&good)), &[bad.as_path()]);
    assert_eq!(cleaned, d(&good), "one entry, once");
    assert_eq!(clean_path("", &[]), "");
    let upper = PathBuf::from(d(&good).to_uppercase());
    if !upper.exists() { assert_eq!(clean_path(&d(&upper), &[]), "", "case tells folders apart on Unix"); }
    for p in [good, bad] { let _ = std::fs::remove_dir_all(p); }
}

#[cfg(windows)]
#[test]
fn clean_path_keeps_the_good_folders_in_order_and_drops_the_rest() {
    let good = scratch("clean-good");
    let bad = scratch("clean-bad");
    let d = |p: &PathBuf| p.to_string_lossy().to_string();
    let cleaned = clean_path(&format!("{};relative;;.;{};{};\\\\server\\share;C:\\no\\such\\dir", d(&bad), d(&good), d(&good)), &[bad.as_path()]);
    assert_eq!(cleaned, d(&good), "one entry, once");
    assert_eq!(clean_path("", &[]), "");
    for p in [good, bad] { let _ = std::fs::remove_dir_all(p); }
}

#[test]
fn a_program_that_is_a_relative_path_is_refused_even_when_it_exists_from_where_the_tests_run() {
    let (mut spec, _f) = fake("relprog", "");
    spec.program = PathBuf::from("Cargo.toml");
    assert!(Path::new("Cargo.toml").is_file(), "the tests run from the crate folder");
    let never: Box<NewContainment> = Box::new(|| panic!("nothing starts"));
    let r = run(&spec, &*never, &no_stop());
    assert!(matches!(r.outcome, Outcome::NotRun(_)), "{r:?}");
}

#[cfg(unix)]
#[test]
fn the_path_of_the_check_has_no_forbidden_folder_on_unix_and_only_the_exact_name_counts() {
    let good = scratch("uenvpath-good");
    let bad = scratch("uenvpath-bad");
    let (mut spec, _f) = fake("uenvpath", "");
    spec.forbidden = vec![bad.clone()];
    spec.host_env = vec![
        ("PATH".into(), format!("{}:{}", bad.display(), good.display())), ("path".into(), "/other".into()), ("Path".into(), "/third".into()), ("CI".into(), "false".into()),
    ];
    let env = build_env(&spec);
    let paths: Vec<&(String, String)> = env.iter().filter(|(n, _)| n.eq_ignore_ascii_case("path")).collect();
    assert_eq!(paths.len(), 1, "{env:?}");
    assert_eq!(paths[0], &("PATH".to_string(), good.to_string_lossy().into_owned()), "the forbidden folder is gone from the child's PATH");
    assert_eq!(env.iter().filter(|(n, _)| n == "CI").count(), 1);
    assert_eq!(env.iter().find(|(n, _)| n == "CI").map(|(_, v)| v.as_str()), Some("1"));
    for p in [good, bad] { let _ = std::fs::remove_dir_all(p); }
}

#[cfg(windows)]
#[test]
fn the_path_of_the_check_has_no_forbidden_folder_and_duplicates_in_the_app_environment_count_once() {
    let good = scratch("envpath-good");
    let bad = scratch("envpath-bad");
    let (mut spec, _f) = fake("envpath", "");
    spec.forbidden = vec![bad.clone()];
    spec.host_env = vec![
        ("PATH".into(), format!("{};{}", bad.display(), good.display())), ("path".into(), r"C:\other".into()), ("Path".into(), r"C:\third".into()),
        ("CI".into(), "false".into()),
    ];
    let env = build_env(&spec);
    let paths: Vec<&(String, String)> = env.iter().filter(|(n, _)| n.eq_ignore_ascii_case("path")).collect();
    assert_eq!(paths.len(), 1, "{env:?}");
    assert_eq!(paths[0].1, good.to_string_lossy(), "the forbidden folder is gone from the child's PATH");
    assert_eq!(env.iter().filter(|(n, _)| n.eq_ignore_ascii_case("CI")).count(), 1);
    assert_eq!(env.iter().find(|(n, _)| n == "CI").map(|(_, v)| v.as_str()), Some("1"));
    assert!(env.iter().any(|(n, v)| n == "DOTNET_NOLOGO" && v == "1"));
    assert!(env.iter().any(|(n, v)| n == "TMP" && v == &spec.scratch.join("tmp").to_string_lossy()));
    for p in [good, bad] { let _ = std::fs::remove_dir_all(p); }
}

const KEY: &str = "sk-proj-abcdefghijklmnop1234";

#[test]
fn a_key_in_a_short_output_is_redacted_too() {
    let (spec, _f) = fake("shortkey", &format!("console.log('token {KEY} end');console.log('PASSWORD=hunter2hunter2');"));
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.truncated);
    assert!(!r.output.contains("abcdefghijklmnop") && !r.output.contains("hunter2"), "{}", r.output);
    assert!(r.output.contains("[redacted]") && r.output.contains("token ") && r.output.contains(" end"));
}

#[test]
fn a_key_that_straddles_the_cut_at_the_start_or_at_the_end_leaves_no_fragment() {
    let head = format!("process.stdout.write('A'.repeat({}) + '{KEY}' + 'B'.repeat(100000));", HEAD_BYTES - 10);
    let tail = format!("process.stdout.write('A'.repeat(100000) + '{KEY}' + 'B'.repeat({}));", TAIL_BYTES - 10);
    for (tag, script) in [("straddle-head", head), ("straddle-tail", tail)] {
        let (spec, _f) = fake(tag, &script);
        let r = run(&spec, &*real_job(), &no_stop());
        assert!(r.truncated, "{tag}");
        for fragment in ["sk-proj", "sk-pr", "klmnop1234", "mnop1234", "abcdefghijkl", "proj-ab"] {
            assert!(!r.output.contains(fragment), "{tag}: {fragment}");
        }
    }
}

#[test]
fn the_spec_of_a_command_carries_everything_the_app_decided() {
    let ctx = Context {
        cwd: PathBuf::from(r"C:\snap\proj"), scratch: PathBuf::from(r"C:\run\1"), target_dir: Some(PathBuf::from(r"C:\shared\target")),
        host_env: vec![("PATH".into(), "x".into())], timeout: Duration::from_secs(77), forbidden: vec![PathBuf::from(r"C:\snap"), PathBuf::from(r"C:\proj")],
    };
    let spec = spec_from(PathBuf::from(r"C:\tools\cargo.exe"), vec!["test".into(), "-p".into(), "x".into()], &ctx);
    assert_eq!(spec.program, PathBuf::from(r"C:\tools\cargo.exe"));
    assert_eq!(spec.args, vec!["test", "-p", "x"]);
    assert_eq!((spec.cwd, spec.scratch, spec.target_dir), (ctx.cwd.clone(), ctx.scratch.clone(), ctx.target_dir.clone()));
    assert_eq!((spec.host_env, spec.timeout, spec.forbidden), (ctx.host_env.clone(), ctx.timeout, ctx.forbidden.clone()));
}

#[test]
fn an_allowed_command_runs_end_to_end_with_the_real_path_whatever_the_case_of_its_name() {
    let (ctx, f) = context("e2e");
    let tests = f.folder.join("only.test.js");
    std::fs::write(&tests, "const test = require('node:test'); test('passes', () => {}); require('node:fs').writeFileSync('ran.txt', 'x');").unwrap();
    let r = execute("node --test only.test.js", &ctx, &*real_job(), &no_stop());
    assert_eq!(r.outcome, Outcome::Exited(0), "{r:?}");
    assert!(f.folder.join("ran.txt").exists(), "it ran in the snapshot folder");
    assert!(r.output.contains("pass"), "{}", r.output);
    let mut shouting = ctx.clone();
    shouting.host_env = ctx.host_env.iter().map(|(k, v)| if k.eq_ignore_ascii_case("path") { ("PATH".to_string(), v.clone()) } else { (k.clone(), v.clone()) }).collect();
    assert_eq!(execute("node --test only.test.js", &shouting, &*real_job(), &no_stop()).outcome, Outcome::Exited(0));
    #[cfg(windows)]
    {
    let mut lower = ctx.clone();
    lower.host_env = ctx.host_env.iter().map(|(k, v)| if k.eq_ignore_ascii_case("path") { ("path".to_string(), v.clone()) } else { (k.clone(), v.clone()) }).collect();
    assert_eq!(execute("node --test only.test.js", &lower, &*real_job(), &no_stop()).outcome, Outcome::Exited(0));
    }
}

#[test]
fn a_token_wrapped_in_escape_codes_is_still_redacted_because_control_characters_go_first() {
    // A hexadecimal run of 48: one of 40 is the id of a commit (`run_text`).
    let script = r"const hex='0123456789abcdef0123456789abcdef0123456789abcdef';const aws='wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY';process.stdout.write('\x1b[31m'+hex+'\x1b[0m\n'+aws+'\x1b[0m\n'+'0123456789abcdef\x1b0123456789abcdef0123456789abcdef\n');";
    let (spec, _f) = fake("ansi", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.output.contains("0123456789abcdef0123") && !r.output.contains("wJalrXUtnFEMI"), "{}", r.output);
    assert!(!r.output.contains("0123456789abcdef"), "not even the half of the third line: {}", r.output);
}

#[test]
fn a_private_key_block_cut_by_the_window_leaves_no_line_of_itself_on_either_side() {
    let body = "/".to_string() + &"MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7VJTUt9Us8cKj".repeat(1);
    let script = format!(
        "const body = '{body}';\nlet out = 'before the key\\n-----BEGIN PRIVATE KEY-----\\n';\nfor (let i = 0; i < 60; i++) out += body + String(i % 10).repeat(3) + '\\n';\nout += '-----END PRIVATE KEY-----\\n';\nprocess.stdout.write(out);\nfor (let i = 0; i < 5000; i++) process.stdout.write('filler line of ordinary text\\n');\nprocess.stdout.write('-----BEGIN PRIVATE KEY-----\\n');\nfor (let i = 0; i < 60; i++) process.stdout.write(body + String(i % 10).repeat(3) + '\\n');\nprocess.stdout.write('-----END PRIVATE KEY-----\\nafter the key\\n');\nfor (let i = 0; i < 60; i++) process.stdout.write('tail filler ' + 'x'.repeat(900) + '\\n');"
    );
    let (spec, _f) = fake("pem", &script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.truncated);
    assert!(!r.output.contains("-----END PRIVATE KEY-----") && !r.output.contains("-----BEGIN PRIVATE KEY-----"), "{}", &r.output[..300.min(r.output.len())]);
    assert!(!r.output.contains("MIIEvQIBADANBgkq"), "no body line survives");
    assert!(r.output.contains("before the key") || r.output.contains("tail filler"), "ordinary text is still there");
}

#[test]
fn the_two_streams_never_mix_into_one_line_even_when_a_write_is_split_across_reads() {
    let script = r"const big = 'S'.repeat(20000);
process.stdout.write('OUT-START-' + big + '-OUT-END\n');
process.stderr.write('ERR-START-' + 'E'.repeat(20000) + '-ERR-END\n');";
    let (spec, _f) = fake("lines", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.truncated);
    let lines: Vec<&str> = r.output.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), 2, "{}", r.output.len());
    for line in lines {
        assert!(
            (line.starts_with("OUT-START-") && line.ends_with("-OUT-END") && !line.contains("ERR"))
                || (line.starts_with("ERR-START-") && line.ends_with("-ERR-END") && !line.contains("OUT")),
            "a line of one stream only: {}…{}", &line[..12], &line[line.len() - 12..]
        );
    }
}

#[test]
fn a_program_starts_without_the_current_folder_in_its_search_path() {
    let (spec, _f) = fake("nodefault", "console.log('V=' + process.env.NoDefaultCurrentDirectoryInExePath);");
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.output.contains("V=1"), "{}", r.output);
}

#[cfg(unix)]
#[test]
fn on_unix_locations_are_judged_on_their_real_form_and_a_missing_tail_by_what_exists() {
    let dir = scratch("ucanon");
    let link = dir.join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    assert_eq!(canonical_location_problem(&dir, &|_| false), None);
    assert_eq!(canonical_location_problem(&link, &|_| false), None, "a link to a local folder is local");
    assert_eq!(canonical_location_problem(&dir.join("not").join("there"), &|_| false), None, "a folder that does not exist yet is judged by the part that does");
    assert!(canonical_location_problem(&PathBuf::from("relative"), &|_| false).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(windows)]
#[test]
fn locations_are_judged_on_their_real_form_too_so_a_link_to_a_network_place_does_not_pass() {
    let dir = scratch("canon");
    let target = scratch("canon-target");
    let letter = loop_free_letter();
    let Some(letter) = letter else { return };
    let made = std::process::Command::new("subst").args([&format!("{letter}:"), &target.to_string_lossy().to_string()]).output().unwrap();
    assert!(made.status.success(), "subst: {}", String::from_utf8_lossy(&made.stderr));
    let literal = PathBuf::from(format!("{letter}:\\sub"));
    std::fs::create_dir_all(&literal).unwrap();
    let real_drive = std::fs::canonicalize(&literal).unwrap().to_string_lossy().trim_start_matches(r"\\?\").chars().next().unwrap().to_ascii_uppercase();
    let remote_if_real = move |c: char| c.eq_ignore_ascii_case(&real_drive);
    let found = canonical_location_problem(&literal, &remote_if_real);
    let _ = std::process::Command::new("subst").args([&format!("{letter}:"), "/d"]).output();
    assert!(found.is_some_and(|w| w.contains("red")), "the literal drive looks local but the real place is judged remote");
    assert_eq!(canonical_location_problem(&dir, &|_| false), None);
    assert_eq!(canonical_location_problem(&dir.join("not").join("there"), &|_| false), None, "a folder that does not exist yet is judged by the part that does");
    assert!(canonical_location_problem(&PathBuf::from("relative"), &|_| false).is_some());
    for p in [dir, target] { let _ = std::fs::remove_dir_all(p); }
}

#[cfg(windows)]
fn loop_free_letter() -> Option<char> {
    ('R'..='Z').find(|c| !Path::new(&format!("{c}:\\")).exists())
}

#[test]
fn the_last_line_is_kept_even_without_a_final_new_line_and_even_when_the_program_is_killed() {
    let (spec, _f) = fake("lastline", "process.stdout.write('first\\nno newline at the end');");
    let r = run(&spec, &*real_job(), &no_stop());
    assert_eq!(r.output, "first\nno newline at the end", "{:?}", r.output);
    assert_eq!(r.total_bytes, 27);
    let (mut killed, _g) = fake("lastkilled", "process.stdout.write('started\\nhalf a li'); setTimeout(() => {}, 60000);");
    killed.timeout = Duration::from_millis(if cfg!(windows) { 2500 } else { 10_000 }); // a loaded Linux box may take seconds to start node
    let r = run(&killed, &*real_job(), &no_stop());
    assert_eq!(r.outcome, Outcome::TimedOut);
    assert!(r.output.contains("started") && r.output.contains("half a li"), "{:?}", r.output);
}

#[cfg(windows)]
#[test]
fn a_drive_that_does_not_exist_cannot_be_judged_and_is_refused() {
    let Some(letter) = loop_free_letter() else { return };
    let path = PathBuf::from(format!("{letter}:\\somewhere\\else"));
    assert!(canonical_location_problem(&path, &|_| false).is_some_and(|w| w.contains("no se pudo")), "{:?}", canonical_location_problem(&path, &|_| false));
}

#[test]
fn whole_escape_sequences_go_so_their_printable_remnants_cannot_hide_a_short_prefixed_token() {
    let script = r"const w = (s) => process.stdout.write(s + '\n');
w('\x1b[32mAKIAIOSFODNN7EXAMPLE\x1b[0m');
w('\x1b[1;31msk-abcdefghijklmnop1234\x1b[0m');
w('\x1b[33mghp_abcdefghijklmnopqrstuvwxyz0123456789\x1b[0m');
w('\x1b[31mAPI_TOKEN\x1b[0m=abc123verysecret');
w('0123456789abcdef0123\x1b[0m456789abcdef0123456789abcdef');
w('\x1b]0;a window title\x07visible one');
w('\x1b]8;;http://example.invalid/x\x1b\\a link\x1b]8;;\x1b\\ visible two');
w('\x1b[2K\x1b[1Gprogress done');";
    let (spec, _f) = fake("csi", script);
    let r = run(&spec, &*real_job(), &no_stop());
    for secret in ["AKIAIOSFODNN7", "sk-abcdefghijklmnop", "ghp_abcdefghijkl", "abc123verysecret", "0123456789abcdef0123", "456789abcdef0123456789abcdef"] {
        assert!(!r.output.contains(secret), "{secret} leaked: {}", r.output);
    }
    assert!(r.output.contains("[redacted]"), "{}", r.output);
    for remnant in ["[32m", "[0m", "[1;31m", "[2K", "[1G", "a window title", "example.invalid"] {
        assert!(!r.output.contains(remnant), "{remnant} left in: {}", r.output);
    }
    for text in ["visible one", "a link visible two", "progress done"] {
        assert!(r.output.contains(text), "{text} lost from: {:?}", r.output);
    }
    assert!(!r.output.contains('\\'), "the string terminator goes with the sequence: {:?}", r.output);
}

#[test]
fn an_escape_sequence_never_eats_the_line_after_it_or_text_that_merely_looks_like_one() {
    let script = r"process.stdout.write('before \x1b[\nnext line\n');
process.stdout.write('open \x1b]0;never closed\nthe line after\n');
process.stdout.write('literal [31m stays and so does ] this\n');";
    let (spec, _f) = fake("csi-edges", script);
    let r = run(&spec, &*real_job(), &no_stop());
    let lines: Vec<&str> = r.output.lines().collect();
    assert_eq!(lines, vec!["before ", "next line", "open ", "the line after", "literal [31m stays and so does ] this"], "each line stays a line: {:?}", r.output);
    assert!(r.output.contains("literal [31m stays and so does ] this"), "{:?}", r.output);
}

#[test]
fn two_character_escape_sequences_go_with_the_character_that_follows_them() {
    let (spec, _f) = fake("esc2", r"process.stdout.write('a\x1bMb\x1bDc\x1bEd\n');");
    let r = run(&spec, &*real_job(), &no_stop());
    assert_eq!(r.output, "abcd\n", "{:?}", r.output);
    let (bare, _g) = fake("esc-bare", r"process.stdout.write('p\x1bzq\x1b1r\n');");
    let kept = run(&bare, &*real_job(), &no_stop());
    assert_eq!(kept.output, "pzq1r\n", "a lone ESC takes nothing of the text after it: {:?}", kept.output);
}

fn libtest_block(tests: u32) -> String {
    format!("running {tests} tests\\ntest a ... ok\\ntest result: ok. {tests} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\\n")
}

#[test]
fn the_summary_lines_survive_a_cut_output_whole_and_in_order() {
    let block = libtest_block(2);
    let script = format!(
        "const block = '{block}'; const filler = 'filler line of ordinary text\\n';\nfor (let b = 0; b < 3; b++) {{ process.stdout.write(block); for (let i = 0; i < 6000; i++) process.stdout.write(filler); }}\nprocess.stdout.write(block);"
    );
    let (spec, _f) = fake("summary-cut", &script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.truncated, "the output was cut");
    let lines: Vec<&str> = r.summary.lines().collect();
    assert_eq!(lines.len(), 8, "{:?}", r.summary);
    for pair in lines.chunks(2) {
        assert_eq!(pair[0], "running 2 tests");
        assert!(pair[1].starts_with("test result: ok. 2 passed;"), "{:?}", pair);
    }
    assert!(!r.summary.contains("filler") && !r.summary.contains("test a ... ok"));
    assert!(!r.summary_truncated);
}

#[test]
fn every_runners_summary_line_is_kept_and_nothing_else() {
    let script = r"for (const line of [
  'chatter before', 'ℹ tests 5', '# tests 3', 'Passed!  - Failed:     0, Passed:     1, Skipped:     0, Total:     1, Duration: 1 s',
  'Tests:       1 failed, 11 passed, 12 total', 'Tests  12 passed (12)', '== 3 passed in 0.5s ==', '12 passed, 1 failed in 3.40s', 'just a line with passed in it', 'chatter after',
]) process.stdout.write(line + '\n');";
    let (spec, _f) = fake("summary-kinds", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(!r.truncated);
    assert_eq!(r.summary.lines().collect::<Vec<_>>(), vec![
        "ℹ tests 5", "# tests 3", "Passed!  - Failed:     0, Passed:     1, Skipped:     0, Total:     1, Duration: 1 s", "Tests:       1 failed, 11 passed, 12 total",
        "Tests  12 passed (12)", "== 3 passed in 0.5s ==", "12 passed, 1 failed in 3.40s",
    ]);
}

#[test]
fn the_summary_is_bounded_redacted_and_skips_lines_that_do_not_start_in_the_first_column() {
    let script = r"for (let i = 0; i < 1000; i++) process.stdout.write('test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n');
process.stdout.write('  test result: ok. 9999 passed; indented forged\n');
process.stdout.write('test result: sk-proj-abcdefghijklmnop1234\n');";
    let (spec, _f) = fake("summary-bound", script);
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(r.summary_truncated);
    assert_eq!(r.summary.lines().count(), MAX_SUMMARY_LINES);
    assert!(!r.summary.contains("indented"), "{}", &r.summary[..200.min(r.summary.len())]);
    let (small, _g) = fake("summary-redact", r"process.stdout.write('test result: sk-proj-abcdefghijklmnop1234 done\n');");
    let kept = run(&small, &*real_job(), &no_stop());
    assert!(!kept.summary.contains("abcdefghijklmnop") && kept.summary.contains("[redacted]"), "{}", kept.summary);
    assert!(kept.summary.lines().all(|l| l.chars().count() <= MAX_SUMMARY_LINE_CHARS));
    let (long, _h) = fake("summary-long", r"process.stdout.write('test result: ok. ' + 'x'.repeat(1000) + '\n');");
    let cut = run(&long, &*real_job(), &no_stop());
    assert_eq!(cut.summary.chars().count(), MAX_SUMMARY_LINE_CHARS, "a long line is cut, not dropped");
}

#[test]
fn a_run_that_never_started_has_no_summary() {
    let (mut spec, _f) = fake("summary-none", "");
    spec.cwd = PathBuf::from("relative");
    let r = run(&spec, &*real_job(), &no_stop());
    assert!(matches!(r.outcome, Outcome::NotRun(_)));
    assert_eq!((r.summary.as_str(), r.summary_truncated), ("", false));
}

#[test]
fn which_lines_are_summary_lines() {
    for yes in [
        "test result: ok. 2 passed; 0 failed", "running 2 tests", "running 1 test", "ℹ tests 5", "# tests 3",
        "Passed!  - Failed: 0, Passed: 1, Skipped: 0, Total: 1, Duration: 1 s", "Failed!  - Failed: 1, Passed: 0, Skipped: 0, Total: 1, Duration: 1 s",
        "Tests:       1 failed, 11 passed, 12 total", "Tests  12 passed (12)", "== 3 passed in 0.5s ==", "12 passed, 1 failed in 3.40s", "2 errors in 0.1s",
    ] {
        assert!(is_summary_line(yes), "{yes}");
    }
    for no in [
        "", "chatter", "see test result: ok. 9 passed", "xrunning 2 tests", "running 2 things", "running tests soon", "Passed! it worked", "Total: 5",
        "Tests 12 passed", "waited in 3s", "5 passed in tests", "ℹ tests", "Tests are good",
    ] {
        assert!(!is_summary_line(no), "{no}");
    }
}

#[test]
fn a_summary_line_with_colour_codes_is_kept_clean_and_one_past_the_limit_is_dropped() {
    let mut buf = Buf::default();
    buf.note_summary(b"\x1b[32mtest result: ok. 2 passed; 0 failed\x1b[0m\n\x1b[1;31mrunning 2 tests\n");
    assert_eq!(buf.summary, vec!["test result: ok. 2 passed; 0 failed".to_string(), "running 2 tests".to_string()]);
    let mut long = Buf::default();
    long.note_summary(format!("test result: ok. {}\n", "x".repeat(4090)).as_bytes());
    assert!(long.summary.is_empty(), "a line longer than 4096 bytes is not a summary");
    long.note_summary(format!("test result: ok. {}\n", "x".repeat(4000)).as_bytes());
    assert_eq!(long.summary.len(), 1);
    let mut full = Buf::default();
    for _ in 0..MAX_SUMMARY_LINES { full.note_summary(b"running 1 test\n"); }
    assert_eq!((full.summary.len(), full.summary_truncated), (MAX_SUMMARY_LINES, false), "exactly the limit is not too many");
    full.note_summary(b"running 1 test\n");
    assert_eq!((full.summary.len(), full.summary_truncated), (MAX_SUMMARY_LINES, true));
}
