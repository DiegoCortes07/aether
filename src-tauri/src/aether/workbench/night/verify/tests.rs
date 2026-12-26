use super::*;
use std::process::Command;

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn compares_only_above_noise_without_regressions() {
    let a = json!({"value":100,"metrics":{"rss":10}});
    for (value, rss, expected) in [(95, 10, true), (94, 11, true), (94, 10, false)] {
        assert_eq!(
            no_gain(&a, &json!({"value":value,"metrics":{"rss":rss}}), 5.).unwrap(),
            expected
        );
    }
    assert!(no_gain(&a, &json!({"value":80}), 5.).is_err());
}

#[test]
fn linked_checkouts_and_real_recipes() {
    let root = std::env::temp_dir().join(format!(
        "aether-measure-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir(&root).unwrap();
    let base = root.join("base");
    let head = root.join("head");
    fs::create_dir(&base).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&base)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q"]);
    for (name, script) in [
        ("bench.cjs", "console.log(JSON.stringify({value:100}))"),
        ("fail.cjs", "process.exit(3)"),
        ("wait.cjs", "setTimeout(()=>{},30000)"),
        (
            "render.cjs",
            r#"require('fs').writeFileSync(process.env.AETHER_VISUAL_OUTPUT, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'))"#,
        ),
    ] {
        fs::write(base.join(name), script).unwrap();
    }
    git(&["add", "."]);
    let tree = git(&["write-tree"]);
    let sha = git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit-tree",
        &tree,
        "-m",
        "base",
    ]);
    git(&["update-ref", "HEAD", &sha]);
    git(&["worktree", "add", "--detach", "../head", &sha]);
    let g = Grant {
        base_sha: sha.clone(),
        timeout_ms: 10000,
        noise_pct: 5.,
        checks: vec![argv(&["git", "rev-parse", "HEAD"])],
        benchmark: Some(argv(&["node", "bench.cjs"])),
        ..Default::default()
    };
    let run = |g: &Grant, category: &str, id: &str| {
        measure(
            g,
            &base,
            &head,
            id,
            category,
            &root.join("artifacts"),
            now_ms() + 60000,
            &|| false,
        )
    };
    assert!(run(&g, "feature", &"0".repeat(40)).is_err());
    assert!(run(&g, "performance", &sha).unwrap().no_gain);
    assert!(run(&g, "visual", &sha).unwrap().visual_pending);
    let mut render = g.clone();
    render.visual = Some(argv(&["node", "render.cjs"]));
    let result = run(&render, "visual", &sha).unwrap();
    assert!(!result.visual_pending);
    assert_ne!(result.before["path"], result.after["path"]);
    assert_eq!(result.before["sha256"], result.after["sha256"]);
    let mut fail = g.clone();
    fail.checks.push(argv(&["node", "fail.cjs"]));
    assert!(run(&fail, "feature", &sha)
        .unwrap_err()
        .contains("Exited(3)"));
    assert!(measure(
        &g,
        &base,
        &head,
        &sha,
        "feature",
        &root,
        now_ms() + 10000,
        &|| true
    )
    .is_err());
    let mut slow = g.clone();
    slow.timeout_ms = 2000;
    slow.checks = vec![argv(&["node", "wait.cjs"])];
    assert!(run(&slow, "feature", &sha)
        .unwrap_err()
        .contains("TimedOut"));
    fs::write(head.join("dirty"), "x").unwrap();
    assert!(run(&g, "feature", &sha).is_err());
    fs::remove_dir_all(root).unwrap();
}
