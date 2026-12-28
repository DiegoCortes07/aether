use super::environment_status;

#[test]
fn environment_observation_is_closed_and_does_not_forward_diagnostics() {
    assert_eq!(environment_status("release", Ok(())), "ok");
    assert_eq!(environment_status("full", Err("missing fixed tool: cargo at /secret/path".into())), "tool_missing");
    assert_eq!(environment_status("release", Err("observed toolchain changed".into())), "toolchain_changed");
    assert_eq!(environment_status("full", Err("offline dependency cache is missing".into())), "cache_unavailable");
    assert_eq!(environment_status("full", Err("full verification requires a protected /usr/local/bin/aether-node".into())),
        "isolation_unavailable");
    assert_eq!(environment_status("release", Err("provider path /private/data".into())), "unknown");
}
