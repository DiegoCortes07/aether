use super::*;

#[test]
fn preflight_requires_a_different_network_namespace() {
    assert!(validate_probe("net:[10]", "net:[10]", &["lo".into()], || true).is_err());
    assert!(validate_probe("net:[10]", "net:[11]", &["lo".into()], || true).is_ok());
}

#[test]
fn preflight_rejects_unknown_or_missing_interfaces() {
    assert!(validate_probe("net:[10]", "net:[11]", &[], || true).is_err());
    assert!(validate_probe("net:[10]", "net:[11]", &["lo".into(), "eth0".into()], || true).is_err());
}

#[test]
fn preflight_rejects_unusable_loopback() {
    assert!(validate_probe("net:[10]", "net:[11]", &["lo".into()], || false).is_err());
}

#[test]
fn internal_role_accepts_only_the_fixed_full_recipe_shape() {
    let accepted = ["__internal-full-verify", "--supervisor-netns", "net:[10]"].map(str::to_owned);
    assert_eq!(expected_supervisor_namespace(&accepted), Some("net:[10]"));
    for rejected in [
        vec!["__internal-full-verify".into(), "--supervisor-netns".into(), "net:[10]".into(), "scripts/other.mjs".into()],
        vec!["__internal-full-verify".into(), "--supervisor-netns".into(), "not-a-namespace".into()],
        vec!["__internal-full-verify".into(), "--supervisor-netns".into()],
    ] {
        assert!(expected_supervisor_namespace(&rejected).is_none());
    }
}

#[test]
fn loopback_capability_probe_is_a_distinct_non_build_role() {
    let accepted = ["__internal-loopback-probe", "--supervisor-netns", "net:[10]"].map(str::to_owned);
    assert_eq!(probe_args(&accepted), Some("net:[10]"));
    assert!(expected_supervisor_namespace(&accepted).is_none());
    let with_command = ["__internal-loopback-probe", "--supervisor-netns", "net:[10]", "full"].map(str::to_owned);
    assert!(probe_args(&with_command).is_none());
}

#[test]
fn loopback_allowance_is_scoped_to_the_full_verification_step() {
    assert!(is_loopback_full_step("full", "full_loopback_probe"));
    assert!(is_loopback_full_step("full", "verify_full"));
    assert!(is_loopback_full_step(aether_run::deliver::RECIPE, "full_loopback_probe"));
    assert!(is_loopback_full_step(aether_run::deliver::RECIPE, "verify_full"));
    for (recipe, step) in [
        ("full", "npm_install"), ("full", "cargo_fetch_0"), ("release", "verify_release"), ("release", "full_loopback_probe"),
        (aether_run::deliver::RECIPE, "npm_install"), (aether_run::deliver::RECIPE, "cargo_fetch_0"),
        (aether_run::deliver::RECIPE, "verify_release"), (aether_run::deliver::RECIPE, "verify_release_windows"),
    ] {
        assert!(!is_loopback_full_step(recipe, step));
    }
}

#[test]
fn isolation_is_established_before_the_first_socket_operation() {
    for (outer, inner, interface) in [
        ("net:[10]", "net:[10]", "lo"),
        ("net:[010]", "net:[10]", "lo"),
        ("net:[11]", "net:[10]", "eth0"),
        ("net:[11]", "unknown", "lo"),
    ] {
        let result = validate_probe(outer, inner, &[interface.to_owned()], || panic!("no socket before isolation"));
        assert!(result.is_err());
    }
}

#[test]
fn internal_entry_point_requires_a_protected_admin_installation() {
    assert!(admin_protected(0, 0o100755));
    assert!(!admin_protected(1000, 0o100755));
    assert!(!admin_protected(0, 0o100775));
    assert!(!admin_protected(0, 0o100757));
}

#[test]
fn supervisor_requires_host_root_and_the_same_installed_files() {
    let files = [(0o100755, 1, 42), (0o40755, 1, 12), (0o40755, 1, 7), (0o40755, 1, 6), (0o40755, 1, 2)];
    let output = "0:81ed:1:42\n0:41ed:1:12\n0:41ed:1:7\n0:41ed:1:6\n0:41ed:1:2\n";
    assert!(matches_host_installation(&files, output.as_bytes()));
    for bad in [output.replace("0:81ed", "65534:81ed"), output.replace("0:41ed", "1000:41ed"),
        output.replace("1:42", "2:42"), output.replace("1:12", "1:13"), output.replace("81ed", "81fd"),
        output.trim_end().to_owned(), format!("{output}{output}"), String::new()] {
        assert!(!matches_host_installation(&files, bad.as_bytes()));
    }
    let mut writable = files;
    writable[0].0 |= 0o020;
    assert!(!matches_host_installation(&writable, output.replace("81ed", "81fd").as_bytes()));
}

#[test]
fn strict_checks_belong_only_to_the_fixed_verifiers() {
    assert_eq!(release_profile("release", "verify_release"), Some("AETHER_COMPUTE_CHECKS=1"));
    assert_eq!(release_profile(aether_run::windows_release::RECIPE, "verify_release_windows"), Some("AETHER_COMPUTE_CHECKS=1"));
    assert_eq!(release_profile(aether_run::deliver::RECIPE, "verify_release"), Some("AETHER_COMPUTE_CHECKS=1"));
    assert_eq!(release_profile(aether_run::deliver::RECIPE, "verify_release_windows"), Some("AETHER_COMPUTE_CHECKS=1"));
    for step in ["verify_full", "cargo_fetch_0", "npm_install", "full_loopback_probe"] {
        assert!(release_profile("release", step).is_none());
        assert!(release_profile("full", step).is_none());
        assert!(release_profile(aether_run::deliver::RECIPE, step).is_none());
    }
    assert!(release_profile("full", "verify_release").is_none());
    assert!(!FIXED_ENV.contains(&"AETHER_COMPUTE_CHECKS"));
    let command = full_driver(std::path::Path::new("/checkout"));
    assert_eq!(command.get_program(), std::ffi::OsStr::new("/usr/bin/bwrap"));
    assert_eq!(command.get_args().collect::<Vec<_>>(),
        ["--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--", NODE, SCRIPT, "full"]);
    let marker = command.get_envs().find(|(name, _)| *name == "AETHER_COMPUTE_CHECKS");
    assert_eq!(marker.and_then(|(_, value)| value), Some(std::ffi::OsStr::new("1")));
}

#[test]
fn hidden_paths_tolerate_only_the_runtime_directory_that_protect_home_empties() {
    let hidden = hidden_paths(1000);
    let entries: Vec<_> = hidden.split(' ').collect();
    assert_eq!(entries, ["-/run/user/1000", "/run/dbus/system_bus_socket", "/run/systemd/private"]);
}
