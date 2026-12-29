use super::*;

#[test]
fn dispatch_only_accepts_one_full_lowercase_run_and_no_root() {
    let run = "0123456789abcdef".repeat(2);
    let dispatch = |tail: &[&str]| {
        let mut args = vec![OsString::from("aether"), OsString::from("--aether-cloud-terminal")];
        args.extend(tail.iter().copied().map(OsString::from));
        crate::dispatch_helper(&args)
    };
    assert!(valid_run(&run));
    assert_eq!(dispatch(&[]), Some(2));
    assert_eq!(dispatch(&[&run, "--data-root", "."]), Some(2));
    for bad in [run.to_uppercase(), run[..31].into(), format!("{run}0"), "g".repeat(32)] {
        assert_eq!(dispatch(&[&bad]), Some(2));
    }
}

#[test]
fn progress_requires_the_confirmed_attempt_of_this_spec() {
    for state in ["accepted", "running", "waiting", "stopping", "ended"] {
        let receipt = serde_json::json!({"state":state, "attempt":1, "spec_sha":"same",
            "reason":null, "exit_code":null});
        assert_eq!(in_progress(&receipt, "same"), matches!(state, "accepted" | "running"));
        assert!(!in_progress(&receipt, "other"));
    }
}

#[test]
fn only_transport_loss_reconnects_and_keeps_the_first_time() {
    let mut since = None;
    for (time, error) in [("08:09", "Connection reset by peer"), ("08:10", "Connection timed out")] {
        assert_eq!(notice(&mut since, "lab", time, Some(255), error).as_deref(),
            Some("Sin contacto con «lab» desde las 08:09"));
    }
    assert!(notice(&mut since, "lab", "08:11", Some(255),
        "Connection to lab closed by remote host.\r\nConnection to lab closed.").is_some());
    for error in ["Permission denied (publickey).", "Host key verification failed.",
        "Connection closed: Permission denied", "Connection closed\nHost key verification failed.",
        "REMOTE HOST IDENTIFICATION HAS CHANGED", "Load key: invalid format"] {
        assert!(notice(&mut since, "lab", "08:11", Some(255), error).is_none());
    }
    for code in [Some(0), Some(1), Some(2), None] {
        assert!(notice(&mut since, "lab", "08:11", code, "Connection closed").is_none());
    }
}
