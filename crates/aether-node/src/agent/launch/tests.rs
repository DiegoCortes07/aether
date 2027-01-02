use super::*;
use crate::agent::{AgentNode, AgentPolicy, ProjectPolicy, now_ms};
use aether_run::agent::AgentSpec;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const RUN: &str = "0123456789abcdef0123456789abcdef";

struct Fixture { node: AgentNode, digest: String }
impl Fixture {
    fn new(state: &str) -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("aether-launch-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        crate::ensure_private_dir(&root.join("runs")).unwrap();
        crate::ensure_private_dir(&root.join("cancelled")).unwrap();
        let project = "a".repeat(64);
        let node = AgentNode::fixture(
            AgentPolicy {
                version: 1, machine: "codex-lab".into(), session_alias: "operator-session".into(),
                codex_version: "codex 1.2.3".into(), codex_path: PathBuf::from("/usr/local/bin/codex"),
                codex_home: None, model: "approved-model".into(), agents: BTreeMap::new(), terminal: false, network: true, spending: false,
                projects: BTreeMap::from([(project.clone(), ProjectPolicy {
                    source_bare: PathBuf::from("/srv/repos/project.git"), allow_import: false,
                })]),
            },
            root,
        );
        let spec = AgentSpec::new(RUN, &project, &"b".repeat(40), "codex-lab", "codex", "Do a bounded task", now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = crate::sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        let mut record = node.publish(&spec, &wire, &approval).unwrap();
        if state != "accepted" {
            record.state = state.into();
            if state == "ended" { record.reason = Some("cancelled".into()); }
            crate::agent::state::write_status(&node.run_dir(RUN, 1), &record).unwrap();
        }
        Self { node, digest }
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.node.root); } }

/// The child sees a much smaller per-file limit than its output. Both streams exceed pipe capacity.
#[cfg(target_os = "linux")]
#[test]
fn a_noisy_child_finishes_with_its_own_file_limit_and_both_pipes_drained() {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    let fixture = Fixture::new("running");
    let dir = fixture.node.run_dir(RUN, 1);
    let log = dir.join("agent.log");
    let errors = dir.join("agent.err");
    let mut child = Command::new("/usr/bin/timeout").args(["15", "/bin/sh", "-c", r#"
        ulimit -f 2 || exit 2
        i=0
        while [ "$i" -lt 2048 ]; do
            printf '{"type":"progress","value":"%0128d"}\n' "$i"
            printf '%0128d' "$i" >&2
            i=$((i+1))
        done
        printf '{"type":"turn.completed"}\n'
        printf 'end of stderr' >&2
    "#]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let drains = Drains::start(&mut child, Logs::create(&dir).unwrap()).unwrap();
    let exit = child.wait().unwrap();
    assert_eq!(exit.code(), Some(0));
    assert!(drains.finish(Duration::from_secs(5), &exit));
    let out = fs::read_to_string(log).unwrap();
    assert_eq!(out.lines().count(), 2049);
    assert!(out.ends_with("{\"type\":\"turn.completed\"}\n"));
    let err = fs::read(errors).unwrap();
    assert_eq!(err.len(), crate::agent::STDERR_TAIL_BYTES);
    assert!(err.ends_with(b"end of stderr"));
}

#[test]
fn a_live_view_can_follow_and_reopen_the_rolling_tail_before_eof_without_replaying_it_afterwards() {
    use crate::agent::{overflow, view};
    use std::io::Read;

    // Chain stops at the boundary to inspect the real files while the producer is still open.
    struct Inspect<F>(F);
    impl<F: FnMut()> Read for Inspect<F> {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { (self.0)(); Ok(0) }
    }
    let f = Fixture::new("running");
    let dir = f.node.run_dir(RUN, 1);
    let logs = Logs::create(&dir).unwrap();
    let steps = |after| view::read(&f.node, RUN, 1, 1, &f.digest, after).unwrap();
    let message = |text| format!("{}\n", serde_json::json!({
        "type":"item.completed","item":{"type":"agent_message","text":text}
    }));
    // A small main-log limit forces early eviction; crossing the physical ring also exercises wraparound.
    // A width in the format string stops at 65,535.
    let block = format!("{{}}{}\n", " ".repeat(256 * 1024 - 3));
    let running = block.repeat(32) + &message("still running");
    let ending = message("last reply") + "{\"type\":\"turn.completed\"}\n";
    let mut cursor = 0;
    let inspect = Inspect(|| {
        let prefix = steps(0);
        assert!(prefix.more && prefix.next == 1024 * 1024);
        let live = steps(prefix.next);
        assert_eq!(live.steps.len(), 2);
        assert_eq!(live.steps[0].kind, "prints");
        assert!(live.steps[0].text.contains("Se perdió actividad anterior"));
        assert_eq!(live.steps[1].text, "still running");
        assert_eq!(live.next, running.len() as u64);
        assert!(!live.more);
        let reopened = steps(view::tail_cursor(&dir));
        assert_eq!(reopened.steps.len(), 1);
        assert_eq!(reopened.steps.last().unwrap().text, "still running");
        assert_eq!(reopened.next, live.next);
        assert!(fs::metadata(dir.join(overflow::NAME)).unwrap().len() <= overflow::CAPACITY + overflow::HEADER);
        cursor = live.next;
    });
    let input = running.as_bytes().chain(inspect).chain(ending.as_bytes());
    programs::record(input, logs.events, 2 * 1024 * 1024, &logs.live).unwrap();
    assert!(cursor > 0);
    let final_page = steps(cursor);
    assert_eq!(final_page.steps.len(), 1);
    assert_eq!(final_page.steps[0].text, "last reply");
    assert_eq!(final_page.next, (running.len() + ending.len()) as u64);
    assert!(steps(final_page.next).steps.is_empty());
    assert_eq!(fs::metadata(dir.join(overflow::NAME)).unwrap().len(), overflow::HEADER);
    assert!(fs::metadata(dir.join("agent.log")).unwrap().len() <= 2 * 1024 * 1024);
    assert!(view::read(&f.node, RUN, 1, 1, &f.digest, final_page.next + 1).is_err());
    fs::set_permissions(dir.join(overflow::NAME), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(view::read(&f.node, RUN, 1, 1, &f.digest, cursor).is_err());
}

#[test]
fn only_an_observed_file_size_signal_is_recorded_as_such_and_stderr_remains_bounded() {
    use std::os::unix::process::ExitStatusExt;
    let bytes = vec![b'x'; crate::agent::STDERR_TAIL_BYTES];
    let mut kept = Vec::new();
    let mut cause = Vec::new();
    let signal = ExitStatus::from_raw(libc::SIGXFSZ);
    write_errors(&mut kept, &mut cause, &bytes, &signal).unwrap();
    assert_eq!(cause, b"SIGXFSZ");
    assert_eq!(signal.code(), None, "do not manufacture a shell exit code");
    assert_eq!(kept.len(), bytes.len());
    assert!(String::from_utf8(kept).unwrap().contains("SIGXFSZ"));
    let mut kept = Vec::new();
    cause.clear();
    write_errors(&mut kept, &mut cause, &bytes, &ExitStatus::from_raw(153 << 8)).unwrap();
    assert!(cause.is_empty());
    assert_eq!(kept, bytes, "exit code 153 alone is not proof of a signal");
}

#[test]
fn only_the_supervisor_can_add_a_signal_to_an_explicit_provider_error() {
    use std::{io::Write, os::unix::process::ExitStatusExt};
    for (raw, observed) in [(libc::SIGXFSZ, true), (153 << 8, false), (libc::SIGTERM, false)] {
        let f = Fixture::new("running");
        let dir = f.node.run_dir(RUN, 1);
        let mut logs = Logs::create(&dir).unwrap();
        let provider = format!("provider rejected the request\n{}", "details\n".repeat(1000));
        writeln!(logs.events, "{}", serde_json::json!({"type":"turn.failed","error":{"message":provider}})).unwrap();
        let exit = ExitStatus::from_raw(raw);
        // Even an exact copy of our human-readable note is untrusted as process evidence.
        let spoof = format!("unrelated stderr{SIGXFSZ_NOTE}");
        write_errors(logs.errors, logs.signal, spoof.as_bytes(), &exit).unwrap();
        let (mut status, _) = f.node.checked(RUN, Some(&f.digest), false).unwrap();
        status.state = "ended".into();
        status.reason = Some("agent_failed".into());
        status.exit_code = exit.code();
        write_status(&dir, &status).unwrap();
        let answer = crate::agent::answer::read(&f.node, RUN, 1, 1, &f.digest).unwrap();
        let text = answer["text"].as_str().unwrap();
        assert!(answer["failed"] == true && answer["cut"] == true);
        assert_eq!(text.contains("SIGXFSZ"), observed);
        if observed { assert_eq!(text.lines().count(), 1, "the continuation keeps only the last lines"); }
        assert!(text.starts_with(if observed { "Aether:" } else { "provider rejected" }));
        assert!(text.contains("provider rejected") && !text.contains("unrelated stderr"));
    }
}

#[test]
fn proven_pre_spawn_failure_ends_running_attempt_once() {
    let fixture = Fixture::new("running");
    assert!(fail_before_spawn(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (saved, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(saved.state, "ended");
    assert_eq!(saved.reason.as_deref(), Some("agent_failed"));
    assert_eq!(saved.exit_code, None);
    assert!(fail_before_spawn(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (replayed, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(replayed.reason.as_deref(), Some("agent_failed"));
}

#[test]
fn pre_spawn_failure_never_overwrites_cancel_or_unvalidated_identity() {
    let cancelled = Fixture::new("ended");
    assert!(fail_before_spawn(&cancelled.node, RUN, 1, 1, &cancelled.digest).is_err());
    let (saved, _) = cancelled.node.checked(RUN, Some(&cancelled.digest), false).unwrap();
    assert_eq!(saved.reason.as_deref(), Some("cancelled"));

    let stopping = Fixture::new("stopping");
    assert!(fail_before_spawn(&stopping.node, RUN, 1, 1, &stopping.digest).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");

    assert!(fail_before_spawn(&stopping.node, RUN, 1, 1, &"0".repeat(64)).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");
}

#[test]
fn uncertain_post_spawn_outcome_keeps_running_receipt() {
    let fixture = Fixture::new("running");
    assert!(post_spawn_uncertain(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (saved, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(saved.state, "running");
    assert_eq!(saved.reason, None);
    assert_eq!(saved.exit_code, None);
}

#[test]
fn old_attempt_without_a_budget_seal_cannot_gain_a_fresh_clock() {
    let fixture = Fixture::new("accepted");
    let (_, spec) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    let boot = (fixture.node.read_boot)().unwrap();
    let path = fixture.node.run_dir(RUN, 1);
    assert!(crate::budget::Budget::load(&path, &spec.run, 1, &fixture.digest, &boot).is_err());
    assert!(fixture.node.checked(RUN, Some(&fixture.digest), true).is_err());
    let (saved, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(saved.state, "accepted");
}

#[test]
fn budget_seal_is_bound_to_the_original_machine_boot() {
    let fixture = Fixture::new("accepted");
    let (_, spec) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    let original = (fixture.node.read_boot)().unwrap();
    let budget = crate::budget::Budget::issue(None, &spec.run, 1, &fixture.digest, &original).unwrap();
    let path = fixture.node.run_dir(RUN, 1);
    budget.publish(&path).unwrap();
    assert!(fixture.node.checked(RUN, Some(&fixture.digest), true).is_ok());
    assert!(crate::budget::Budget::load(&path, &spec.run, 1, &fixture.digest, &original).is_ok());
    assert!(crate::budget::Budget::load(&path, &spec.run, 1, &fixture.digest, &"e".repeat(32)).is_err());
}

#[test]
fn rejected_controller_clock_does_not_fall_back_to_a_local_origin() {
    assert!(crate::budget::Origin::capture(Some(0)).is_err());
}

#[test]
fn one_shot_input_is_bounded_and_closed_without_waiting_for_the_reader() {
    use std::{io::Read, os::unix::net::UnixStream};
    let summary = vec![b'a'; aether_run::agent::MAX_SUMMARY_BYTES];
    let (writer, mut reader) = UnixStream::pair().unwrap();
    assert!(deliver(writer, &summary).is_ok());
    let mut received = vec![];
    reader.read_to_end(&mut received).unwrap();
    assert_eq!(received, summary);
    let (writer, mut reader) = UnixStream::pair().unwrap();
    assert!(deliver(writer, &vec![0; MAX_INPUT_BYTES + 1]).is_err());
    assert_eq!(reader.read(&mut [0]).unwrap(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn a_whole_handoff_is_in_the_pipe_before_the_agent_reads_any_of_it() {
    use std::{io::Read, os::fd::FromRawFd};
    // An ordinary pipe is filled exactly; one byte more needs a larger one.
    for bytes in [1, PIPE_BYTES, PIPE_BYTES + 1, aether_run::agent::MAX_HANDOFF_BYTES + 2_000, MAX_INPUT_BYTES] {
        let mut ends = [0; 2];
        // SAFETY: `ends` has room for both descriptors, and each one is given to a single File.
        let (mut reader, writer) = unsafe {
            assert_eq!(libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC), 0);
            (fs::File::from_raw_fd(ends[0]), fs::File::from_raw_fd(ends[1]))
        };
        let input: Vec<u8> = (0..bytes).map(|i| b'a' + (i % 26) as u8).collect();
        assert!(deliver(writer, &input).is_ok(), "{bytes}");
        let mut received = Vec::new();
        reader.read_to_end(&mut received).unwrap();
        assert!(received == input, "{bytes}: {}", received.len());
    }
}

#[test]
fn live_supervision_checks_deadline_before_poll_and_never_synthesizes_exit() {
    let mut polls = 0;
    let mut pauses = 0;
    let result = supervise(|| false, || { polls += 1; Ok(Some(0)) }, || pauses += 1);
    assert!(result.is_err());
    assert_eq!((polls, pauses), (0, 0));

    let result = supervise::<()>(|| true, || Err(()), || {});
    assert!(result.is_err(), "clock supervision never turns an unavailable poll into success");

    let mut attempts = 0;
    let result = supervise(|| true, || {
        attempts += 1;
        Ok((attempts == 4).then_some(0))
    }, || {});
    assert_eq!(result, Ok(0), "successful input is not required a second time while the task runs");

    let mut checks = 0;
    let result = supervise(|| { checks += 1; checks == 1 }, || Ok(Some(0)), || {});
    assert!(result.is_err(), "a terminal observation after expiry is not a passing receipt");
}

#[test]
fn pre_systemd_expiry_closes_an_accepted_attempt_without_overwriting_stop() {
    let accepted = Fixture::new("accepted");
    assert!(fail_before_spawn(&accepted.node, RUN, 1, 1, &accepted.digest).is_err());
    let (saved, _) = accepted.node.checked(RUN, Some(&accepted.digest), false).unwrap();
    assert_eq!((saved.state.as_str(), saved.reason.as_deref()), ("ended", Some("agent_failed")));

    let stopping = Fixture::new("stopping");
    assert!(fail_before_spawn(&stopping.node, RUN, 1, 1, &stopping.digest).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");
}

#[test]
fn policy_revalidation_binds_executable_home_model_and_role_profile() {
    let fixture = Fixture::new("running");
    let approved = &fixture.node.policy;
    assert!(policy_matches(approved, approved));

    let mut changed = approved.clone();
    changed.codex_path = PathBuf::from("/different/codex");
    assert!(!policy_matches(approved, &changed));
    let mut changed = approved.clone();
    changed.codex_home = Some(PathBuf::from("/different/home"));
    assert!(!policy_matches(approved, &changed));
    let mut changed = approved.clone();
    changed.model = "different-model".into();
    assert!(!policy_matches(approved, &changed));
}

#[test]
fn pre_spawn_failure_with_note_persists_redacted_error_for_agent_answer() {
    let fixture = Fixture::new("running");
    let secret = "ya29.a0AbCdEf0123456789AbCdEf0123456789";
    assert!(fail_before_spawn_with_note(
        &fixture.node,
        RUN,
        1,
        1,
        &fixture.digest,
        &format!("bubblewrap failed with {secret}"),
    )
    .is_err());
    let answer = crate::agent::answer::read(&fixture.node, RUN, 1, 1, &fixture.digest).unwrap();
    assert_eq!(answer["failed"], true);
    let text = answer["text"].as_str().unwrap();
    assert!(text.contains("bubblewrap failed"), "{text}");
    assert!(!text.contains(secret), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
}

#[test]
fn supervise_checked_distinguishes_permit_expiry_from_poll_failure_and_expire_after_spawn_records_receipt() {
    assert_eq!(supervise_checked::<i32>(|| false, || Ok(Some(0)), || {}), Supervision::Expired);
    assert_eq!(supervise_checked::<i32>(|| true, || Err(()), || {}), Supervision::Failed);
    assert_eq!(supervise_checked(|| true, || Ok(Some(0)), || {}), Supervision::Exited(0));
    let mut checks = 0;
    assert_eq!(
        supervise_checked(|| { checks += 1; checks == 1 }, || Ok(Some(0)), || {}),
        Supervision::Expired
    );

    let running = Fixture::new("running");
    assert!(expire_after_spawn(&running.node, RUN, 1, 1, &running.digest).is_err());
    let (saved, _) = running.node.checked(RUN, Some(&running.digest), false).unwrap();
    assert_eq!((saved.state.as_str(), saved.reason.as_deref(), saved.exit_code), ("ended", Some("permit_elapsed"), None));

    let stopping = Fixture::new("stopping");
    assert!(expire_after_spawn(&stopping.node, RUN, 1, 1, &stopping.digest).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");
}
