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

#[test]
fn each_refusal_ends_the_view_with_a_code_that_names_it() {
    for (at, why) in Refusal::ALL.into_iter().enumerate() {
        assert_eq!(why as usize, 10 + at, "{why:?}");
        assert_eq!(reason(why as i64), Some(why.text()));
        assert_eq!(String::from(why), why.text());
        // Whoever shows it closes the sentence.
        assert!(!why.text().is_empty() && !why.text().ends_with('.'), "{why:?}");
    }
    // Success, wrong arguments, a panic, SSH and a Windows crash say nothing about the visit.
    for other in [0, 1, 2, 9, 18, 101, 255, 3_221_225_477] {
        assert_eq!(reason(other), None, "{other}");
    }
}

#[test]
fn the_end_of_ssh_tells_a_refusal_of_the_machine_from_one_of_the_node() {
    for (code, error, why) in [
        (Some(2), "", Refusal::Node),
        (Some(255), "agent@lab: Permission denied (publickey).", Refusal::Access),
        (Some(255), "Host key verification failed.", Refusal::Access),
        (Some(255), "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!", Refusal::Access),
        (Some(255), "Load key \"id\": invalid format", Refusal::Access),
        (Some(255), "kex_exchange_identification: banner line contains invalid characters", Refusal::Link),
        (Some(1), "Permission denied", Refusal::Link),
        (None, "", Refusal::Link),
    ] {
        assert_eq!(refused(code, error), why, "{code:?} {error}");
    }
}

#[test]
fn a_screen_shows_the_agent_once_the_machine_accepts_the_visit() {
    let shows = |rows: &[&str]| shows_agent(&rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>());
    let offline = notice(&mut None, "lab", "08:09", Some(255), "Connection timed out").unwrap();
    let refused = format!("{REFUSED} la terminal: {}.", Refusal::Node.text());
    let agent = "Aether · claude @lab · trabajando · Intro: tomar el control · Ctrl+C: salir de la vista";
    assert!(!shows(&[]));
    assert!(!shows(&["", "   "]));
    assert!(!shows(&[&offline, ""]));
    assert!(!shows(&[&refused, "su segunda línea"]));
    assert!(!shows(&["No se pudo abrir esta terminal. Comprueba el permiso, el plazo y el estado del encargo.", ""]));
    assert!(!shows(&[agent, &refused]));
    assert!(shows(&["", agent, ""]));
    assert!(shows(&["  dice │ Reviso el proyecto", "", agent]));
    assert!(shows(&[&offline, agent]), "it came back, and the loss stays above");
    assert!(!shows(&[agent, &offline]));
}
