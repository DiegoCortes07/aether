use super::*;
use crate::agent::AgentSpec;

fn offer() -> (Run, Bundle) {
    let spec = AgentSpec::new(&"1".repeat(32), &"a".repeat(64), &"b".repeat(40),
        "lab-agent", "codex", "Review the parser", 90_000).unwrap();
    let bundle = Bundle {
        version: 1, run: spec.run.id.clone(), attempt: 1, epoch: 1, spec_sha: "e".repeat(64),
        project: spec.run.project.clone(), base: spec.run.source_sha.clone(),
        commit: "c".repeat(40), files: 2, bytes: 90, sha256: "d".repeat(64),
    };
    (spec.run, bundle)
}

#[test]
fn the_result_is_bound_to_the_approved_attempt_and_sent_base() {
    let (run, bundle) = offer();
    let wire = serde_json::to_value(&bundle).unwrap();
    let good = Bundle::parse(&wire, &run, &bundle.spec_sha).unwrap();
    assert_eq!(bundle, good);
    assert!(Bundle::parse(&wire, &run, &"d".repeat(64)).is_err());
    for (key, value) in [
        ("version", 2.into()), ("run", "2".repeat(32).into()),
        ("project", "f".repeat(64).into()), ("base", "d".repeat(40).into()),
        ("attempt", 2.into()), ("epoch", 2.into()), ("files", (MAX_FILES + 1).into()),
        ("commit", bundle.base.clone().into()), ("sha256", "A".repeat(64).into()),
        ("bytes", (MAX_BYTES + 1).into()), ("path", "result.git".into()),
    ] {
        let mut changed = wire.clone();
        changed[key] = value;
        assert!(Bundle::parse(&changed, &run, &bundle.spec_sha).is_err(), "{key}");
    }
}

#[test]
fn every_agent_can_return_a_result_and_a_build_cannot() {
    let (_, bundle) = offer();
    for profile in crate::agent::profiles() {
        let mut run = AgentSpec::new(&bundle.run, &bundle.project, &bundle.base, "lab-agent", profile, "Review the parser", 90_000).unwrap().run;
        assert!(bundle.check(&run, &bundle.spec_sha).is_ok(), "{profile}");
        run.recipe.name = "release".into();
        assert!(bundle.check(&run, &bundle.spec_sha).is_err(), "{profile}");
    }
}

#[test]
fn no_changes_is_explicit_not_a_truncated_pack() {
    let (run, mut bundle) = offer();
    bundle.bytes = 0;
    bundle.files = 0;
    assert!(bundle.check(&run, &bundle.spec_sha).is_err());
    bundle.sha256 = sha256(&[]);
    bundle.commit = bundle.base.clone();
    bundle.check(&run, &bundle.spec_sha).unwrap();
    bundle.files = 1;
    assert!(bundle.check(&run, &bundle.spec_sha).is_err());
}

#[test]
fn changed_paths_must_be_distinct_portable_and_outside_private_metadata() {
    assert!(validate_paths(&["src/my module/parser.rs".into(), "src/README.md".into()]).is_ok());
    for name in ["", "/x", "a//b", "a/../b", "a/./b", "C:/x", "x\\y", "foo:bar", ".GiT/config",
        "GIT~1/body", ".gitmodules", ".env.production", "test/.ssh/id_rsa", "a/credentials.json",
        "NUL .txt", "con", "com1.zip", "x/prn.rs", "double.", "x ", "aux/bar", "a\nb", "foo*.rs",
        "a/secret.PEM", "COM¹.txt", "a\u{202e}txt"] {
        assert!(!portable_path(name), "{name:?}");
    }
    for names in [["a", "a"], ["src/a", "SRC/a"], ["src/a", "SRC/b"], ["a", "a/b"], ["A/b", "a"]] {
        assert!(validate_paths(&names.map(String::from)).is_err());
    }
}

#[test]
fn lfs_and_private_key_payloads_do_not_become_file_updates() {
    assert!(eligible_blob(b"hello\n"));
    assert!(!eligible_blob(b"version https://git-lfs.github.com/spec/v1\noid sha256:1\n"));
    assert!(!eligible_blob(b"data\n-----BEGIN OPENSSH PRIVATE KEY-----\n"));
    assert!(!eligible_blob(&vec![0; MAX_FILE_BYTES as usize + 1]));
}
