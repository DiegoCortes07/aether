mod common;
use common::Sandbox;
use serde_json::{json, Value};
use std::{
    fs,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn tool(s: &Sandbox) -> Command {
    let mut cmd = s.tool();
    cmd.env("AETHER_BUILD_SEMAPHORE_DIR", s.path("machine"))
        .env_remove("AETHER_BUILD_SEMAPHORE_HELD")
        .env("AETHER_AGENT_ID", "agent-a")
        .arg("coordinate");
    cmd
}

fn status(s: &Sandbox) -> Value {
    let out = tool(s).arg("status").output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn profile_is_machine_wide_and_invalid_edits_do_not_replace_it() {
    let s = Sandbox::new();
    assert_eq!(status(&s)["profile"], "Equilibrado");
    let set = |cpu| {
        tool(&s)
            .args(["profile", "Personalizado", "2", cpu, "128", "128"])
            .output()
            .unwrap()
    };
    assert!(set("90").status.success());
    assert!(!set("101").status.success());
    let info = status(&s);
    assert_eq!(info["profile"], "Personalizado");
    assert_eq!(info["jobs"], 2);
    assert_eq!(info["cpuReserve"], 90);
    assert_eq!(info["queue"], json!([]));
}

#[test]
fn direct_commands_inherit_a_live_lease_and_preserve_status_and_arguments() {
    let s = Sandbox::new();
    let out = tool(&s).args(["run","--light","--","node","-e",
        "process.stdout.write(process.argv[1]); process.exit(process.env.AETHER_BUILD_SEMAPHORE_HELD ? 17 : 2)",
        "literal & argument"]).output().unwrap();
    assert_eq!(out.status.code(), Some(17), "{:?}", out);
    assert_eq!(out.stdout, b"literal & argument");
    assert_eq!(status(&s)["queue"], json!([]));
    assert!(!tool(&s)
        .args(["run", "--unknown", "--", "node", "--version"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn only_own_opted_in_waiter_stands_down_and_a_failed_start_frees_capacity() {
    let s = Sandbox::new();
    assert!(tool(&s)
        .args(["profile", "Silencioso"])
        .status()
        .unwrap()
        .success());
    let slot = s.path("machine/slot-0.lock");
    fs::write(
        &slot,
        json!({"pid": std::process::id(), "label":"legacy", "lease":"held"}).to_string(),
    )
    .unwrap();
    let start = |agent: &str, file: &str| {
        tool(&s)
            .env("AETHER_AGENT_ID", agent)
            .args([
                "run",
                "--light",
                "--replace",
                "lint",
                "--",
                "node",
                "-e",
                "require('fs').writeFileSync(process.argv[1],'ran')",
                file,
            ])
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let until = |predicate: &mut dyn FnMut() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !predicate() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for coordinator"
            );
            thread::sleep(Duration::from_millis(30));
        }
    };
    let mut old = start("alpha", "old");
    let mut other = start("beta", "other");
    until(&mut || status(&s)["queue"].as_array().unwrap().len() == 3);
    let mut latest = start("alpha", "latest");
    until(&mut || old.try_wait().unwrap().is_some());
    assert_eq!(old.wait().unwrap().code(), Some(75));
    assert!(!s.path("old").exists());
    assert!(!s.path("other").exists());
    assert!(!s.path("latest").exists());
    fs::remove_file(&slot).unwrap();
    until(&mut || latest.try_wait().unwrap().is_some() && other.try_wait().unwrap().is_some());
    assert!(latest.wait().unwrap().success() && other.wait().unwrap().success());
    assert!(s.path("other").exists() && s.path("latest").exists());
    assert!(!tool(&s)
        .args(["run", "--", "missing-69b1d0-executable"])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(status(&s)["queue"], json!([]));
}
