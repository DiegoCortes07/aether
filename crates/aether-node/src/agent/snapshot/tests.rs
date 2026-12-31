use super::*;
use crate::agent::{result::tests::Fixture, write_status};
use std::os::unix::fs::PermissionsExt;

/// The worker unit runs with UMask=0077, whatever the host login umask is.
fn put(path: &std::path::Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn nonce(n: u32) -> String { format!("{n:032x}") }

fn request(node: &AgentNode, op: &str, run: &str, digest: &str, extra: Value) -> Value {
    let mut wire = json!({"v":1,"op":op,"rid":77,"run":run,"attempt":1,"epoch":1,"spec_sha":digest});
    for (key, value) in extra.as_object().unwrap() { wire[key] = value.clone(); }
    node.handle(serde_json::from_value(wire).unwrap())
}

fn status(node: &AgentNode, run: &str, digest: &str) -> (String, u64, Option<String>, Option<i32>) {
    let (record, _) = node.checked(run, Some(digest), false).unwrap();
    (record.state, record.visit, record.reason, record.exit_code)
}

fn folders(node: &AgentNode, run: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(node.run_dir(run, 1).join("snapshots")).map(|entries| entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()).unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_running_agent_is_copied_without_changing_it_and_chunks_come_from_the_sealed_copy() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let dir = node.run_dir(&run, 1);
    let before = status(&node, &run, &digest);
    assert_eq!(before, ("running".into(), 0, None, None));

    let n = nonce(1);
    let bundle = offer(&node, &run, 1, 1, &digest, &n, None).unwrap();
    assert_eq!((bundle.files, bundle.run.as_str(), bundle.spec_sha.as_str()), (1, run.as_str(), digest.as_str()));
    assert_ne!(bundle.commit, bundle.base);
    assert_eq!(status(&node, &run, &digest), before);
    assert_eq!(fs::read(dir.join("checkout/README.md")).unwrap(), b"changed\n");
    assert!(!dir.join("result").exists() && !dir.join("checkpoint").exists() && !dir.join("result-0").exists());
    assert_eq!(folders(&node, &run), vec![n.clone()]);

    let block = chunk(&node, &run, 1, 1, &digest, &n, &bundle.sha256, 0).unwrap();
    assert_eq!(block["snapshot"], n);
    assert_eq!(block["sha256"], bundle.sha256);
    assert_eq!(block["next_offset"], bundle.bytes);
    assert_eq!(block["complete"], true);
    assert!(chunk(&node, &run, 1, 1, &digest, &n, &"0".repeat(64), 0).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &n, &bundle.sha256, bundle.bytes + 1).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(2), &bundle.sha256, 0).is_err());
}

#[test]
fn a_terminal_visit_of_a_passed_run_is_copied_by_visit_number_over_the_wire() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(true);
    assert_eq!(status(&node, &run, &digest), ("attended".into(), 1, None, None));
    let n = nonce(7);
    let wire = |extra: Value| request(&node, "agent_snapshot", &run, &digest, extra);

    for wrong in [json!({"snapshot": n, "visit": 0}), json!({"snapshot": n, "visit": 2})] {
        let denied = wire(wrong);
        assert_eq!(denied["ok"], false);
        assert_eq!(denied["error"], json!({"code":"denied","reason":"agent_snapshot_unavailable"}));
    }
    assert!(folders(&node, &run).is_empty());

    let offered = wire(json!({"snapshot": n, "visit": 1}));
    assert_eq!((offered["ok"].clone(), offered["rid"].clone()), (json!(true), json!(77)));
    let bundle = offered["result"].clone();
    assert_eq!(bundle["files"], 1);
    assert_eq!(wire(json!({"snapshot": n})), offered, "visit is optional and a repeated nonce is the same copy");

    let received = request(&node, "agent_snapshot_recv", &run, &digest,
        json!({"snapshot": n, "sha256": bundle["sha256"], "offset": 0}));
    assert_eq!(received["ok"], true);
    assert_eq!(received["result"]["snapshot"], n);
    assert_eq!(received["result"]["next_offset"], bundle["bytes"]);
    assert_eq!(status(&node, &run, &digest), ("attended".into(), 1, None, None));
}

#[test]
fn a_repeated_nonce_stays_immutable_while_a_new_nonce_sees_later_edits_and_receipts_are_untouched() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(true);
    let dir = node.run_dir(&run, 1);
    let first = offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap();
    put(&dir.join("checkout/later.txt"), b"typed while copying
");
    assert_eq!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap(), first);
    let second = offer(&node, &run, 1, 1, &digest, &nonce(2), Some(1)).unwrap();
    assert_eq!(second.files, 2);
    assert_ne!(first.sha256, second.sha256);

    // The visit ends: both copies stay readable, and the visit receipt is still the owner's to seal.
    let (mut ended, _) = node.checked(&run, Some(&digest), false).unwrap();
    ended.state = "ended".into();
    ended.reason = Some("completed".into());
    ended.exit_code = Some(0);
    write_status(&dir, &ended).unwrap();
    assert_eq!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap(), first);
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(2), &second.sha256, 0).is_ok());
    assert!(!dir.join("result-1").exists());
    let receipt = result::offer_visit(&node, &run, 1, 1, &digest, Some(1)).unwrap();
    assert_eq!(receipt.files, 2);
    assert!(dir.join("result-1").is_dir());
    assert_eq!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap(), first);
    // A finished run has nothing left to copy live: a new nonce is refused.
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(3), None).is_err());
}

#[test]
fn a_running_record_alone_cannot_export_a_partially_materialized_checkout() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.preparing(true);
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    assert!(folders(&node, &run).is_empty());
    put(&node.run_dir(&run, 1).join("agent.log"), b"");
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), None).is_ok());
}

#[test]
fn disabled_terminals_and_invalid_permit_clocks_cannot_create_snapshots() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.preparing(false);
    put(&node.run_dir(&run, 1).join("agent.log"), b"");
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    assert!(folders(&node, &run).is_empty());

    let other = Fixture::new();
    let (mut node, run, digest) = other.live(true);
    let sealed = offer(&node, &run, 1, 1, &digest, &nonce(1), Some(1)).unwrap();
    node.read_boot = || Ok("e".repeat(32));
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), Some(1)).is_err());
    assert_eq!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap(), sealed);
    assert_eq!(folders(&node, &run), vec![nonce(1)]);
}

#[test]
fn only_running_and_attended_agents_are_copied() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let denied = request(&node, "agent_result", &run, &digest, json!({}));
    assert_eq!(denied["error"]["reason"], "agent_result_unavailable", "a running agent is still not a final result");
    let (mut record, _) = node.checked(&run, Some(&digest), false).unwrap();
    for (state, reason, code) in [("accepted", None, None), ("stopping", None, None), ("ended", Some("completed"), Some(0)), ("waiting", Some("quota"), Some(1)),
        ("suspended", Some("quota_checkpoint"), Some(1)), ("ended", Some("agent_failed"), None), ("ended", Some("cancelled"), None)] {
        record.state = state.into();
        record.reason = reason.map(str::to_owned);
        record.exit_code = code;
        write_status(&node.run_dir(&run, 1), &record).unwrap();
        assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err(), "{state}");
    }
    assert!(folders(&node, &run).is_empty());
}

#[test]
fn a_bad_nonce_or_identity_is_refused_before_anything_is_stored() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    for bad in [String::new(), "A".repeat(32), "a".repeat(31), "a".repeat(33), "../".to_owned() + &"a".repeat(29), format!("{}.pending", "a".repeat(24))] {
        assert!(offer(&node, &run, 1, 1, &digest, &bad, None).is_err(), "{bad}");
        assert!(chunk(&node, &run, 1, 1, &digest, &bad, &"a".repeat(64), 0).is_err(), "{bad}");
    }
    assert!(offer(&node, &run, 2, 1, &digest, &nonce(1), None).is_err());
    assert!(offer(&node, &run, 1, 2, &digest, &nonce(1), None).is_err());
    assert!(offer(&node, &run, 1, 1, &"0".repeat(64), &nonce(1), None).is_err());
    assert!(!node.run_dir(&run, 1).join("snapshots").exists());
}

#[test]
fn credential_names_and_changed_policy_keep_their_protection_in_a_live_copy() {
    let fixture = Fixture::new();
    let (mut node, run, digest) = fixture.live(false);
    let checkout = node.run_dir(&run, 1).join("checkout");
    put(&checkout.join("auth.json"), b"{}");
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    assert!(folders(&node, &run).iter().all(|name| name.ends_with(".pending")), "nothing was published");
    fs::remove_file(checkout.join("auth.json")).unwrap();
    let hard = checkout.join("link.md");
    fs::hard_link(checkout.join("README.md"), &hard).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    fs::remove_file(&hard).unwrap();
    // The copy of an unchanged workspace works again with the same nonce: the failed attempt is cleaned.
    let good = offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap();
    assert_eq!(folders(&node, &run), vec![nonce(1)]);
    // This request never widens authority: a policy that changed after approval stops new copies.
    node.policy.network = !node.policy.network;
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), None).is_err());
    assert_eq!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap(), good);
}

#[test]
fn copies_are_bounded_and_the_oldest_is_dropped_without_touching_the_newest() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let bundles: Vec<Bundle> = (1..=5).map(|n| offer(&node, &run, 1, 1, &digest, &nonce(n), None).unwrap()).collect();
    assert_eq!(folders(&node, &run), vec![nonce(3), nonce(4), nonce(5)]);
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(1), &bundles[0].sha256, 0).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(5), &bundles[4].sha256, 0).is_ok());
    // Repeating a retained nonce never evicts anything.
    offer(&node, &run, 1, 1, &digest, &nonce(3), None).unwrap();
    assert_eq!(folders(&node, &run), vec![nonce(3), nonce(4), nonce(5)]);
}

#[test]
fn a_failed_or_unpublished_copy_leaves_nothing_and_unknown_entries_fail_closed() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let dir = node.run_dir(&run, 1);
    let snapshots = dir.join("snapshots");
    super::super::ensure_private_dir(&snapshots).unwrap();
    let (_, spec) = node.checked(&run, Some(&digest), false).unwrap();
    // The state changing while the copy is sealed discards it before it becomes visible.
    let refused = result::freeze_with(&node, &spec, &digest, result::Seal::Snapshot(nonce(1)), || Err("changed".into()));
    assert!(refused.is_err());
    assert_eq!(folders(&node, &run), vec![format!("{}.pending", nonce(1))]);
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(1), &"a".repeat(64), 0).is_err());
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_ok());
    assert_eq!(folders(&node, &run), vec![nonce(1)]);

    fs::write(snapshots.join("notes"), b"x").unwrap();
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), None).is_err());
    fs::remove_file(snapshots.join("notes")).unwrap();
    fs::create_dir(snapshots.join(nonce(9))).unwrap();
    fs::set_permissions(snapshots.join(nonce(9)), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), None).is_err());
}

#[test]
fn a_replaced_snapshots_folder_is_never_followed_for_replay_chunks_or_new_copies() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let dir = node.run_dir(&run, 1);
    let good = offer(&node, &run, 1, 1, &digest, &nonce(1), None).unwrap();
    let real = dir.join("elsewhere");
    fs::rename(dir.join("snapshots"), &real).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("snapshots")).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(2), None).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(1), &good.sha256, 0).is_err());
    let wire = request(&node, "agent_snapshot_recv", &run, &digest,
        json!({"snapshot": nonce(1), "sha256": good.sha256, "offset": 0}));
    assert_eq!(wire["error"], json!({"code":"denied","reason":"agent_snapshot_unavailable"}));
    assert_eq!(wire["rid"], 77);
    // The copy itself replaced by a link is refused too, while the real folder stays intact.
    fs::remove_file(dir.join("snapshots")).unwrap();
    fs::rename(&real, dir.join("snapshots")).unwrap();
    let published = dir.join("snapshots").join(nonce(1));
    fs::rename(&published, dir.join("moved")).unwrap();
    std::os::unix::fs::symlink(dir.join("moved"), &published).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest, &nonce(1), None).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &nonce(1), &good.sha256, 0).is_err());
}

#[test]
fn the_snapshot_folder_is_published_inside_snapshots_and_the_parent_is_private() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.live(false);
    let dir = node.run_dir(&run, 1);
    offer(&node, &run, 1, 1, &digest, &nonce(4), None).unwrap();
    for path in [dir.join("snapshots"), dir.join("snapshots").join(nonce(4))] {
        let meta = fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_dir() && meta.permissions().mode() & 0o077 == 0, "{path:?}");
    }
    let mut names: Vec<String> = fs::read_dir(dir.join("snapshots").join(nonce(4))).unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["bundle.json", "pack.bin"]);
}
