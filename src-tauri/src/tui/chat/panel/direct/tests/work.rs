//! The work-control commands (aether-tui-terminal-manager S13) typed into the panel: keys and restarts behind the card
//! and the user's yes, `/watch` over the host observation, the run's `/profile`, and the read-only views. Same rig as the
//! S11 commands: the real engine, a fake host that logs every byte, a model that counts its calls.
use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::terminal::gentle_profiles::ProfileInfo;

/// Polls the panel until `cond` holds (the host observation lists every 250 ms).
fn eventually(r: &mut Rig, what: &str, cond: impl Fn(&Rig) -> bool) {
    let start = Instant::now();
    while !cond(r) {
        r.panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn event(r: &Rig, session: &str, kind: Kind) {
    r.store.push(AgentEvent::new(Agent::Codex, session, crate::collector::now_ms(), kind));
}

/// `a1` («build») belongs to the session `s-a1`, so its state comes from that session's events.
fn link_build(r: &Rig) {
    r.host.sessions.lock().unwrap()[0].linked_session_id = Some("s-a1".into());
}

fn notices(r: &Rig) -> Vec<String> {
    r.entries().into_iter().filter_map(|e| if let Entry::Notice(text) = e { Some(text) } else { None }).collect()
}

/// A git repository in the rig's `proj` folder (under the rig's working root).
fn git_repo(r: &Rig) {
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).current_dir(r.folder()).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Aether Test"]);
    run(&["config", "user.email", "aether@example.invalid"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(r.dir.join("proj").join("README.md"), "# proj\n").unwrap();
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "init"]);
}

#[test]
fn approve_presses_the_agents_enter_key_directly_without_an_extra_yes() {
    let mut r = rig();
    link_build(&r);
    event(&r, "s-a1", Kind::PermissionRequest);
    r.run("approve build");
    let entries = r.entries();
    assert!(!entries.iter().any(|e| matches!(e, Entry::Confirm { .. })), "{entries:?}");
    assert!(!r.panel.asking());
    assert_eq!(r.writes(), ["a1:\r"]);
    assert_eq!(r.audit("term_key"), ["ok"]);
    assert!(matches!(r.last(), Entry::Output { title, body } if title == "/approve" && body == "Hecho. Tecla enviada."), "{:?}", r.last());
    // An agent that is not waiting is refused in one sentence with the usage, and nothing is asked.
    r.run("deny review");
    assert!(matches!(r.last(), Entry::Error(why) if why.contains("esperando un permiso") && why.ends_with("Uso: /deny <agente>")), "{:?}", r.last());
    assert!(!r.panel.asking());
    assert_eq!(r.calls(), 0);
}

#[test]
fn merge_and_discard_reach_aethers_typed_only_tools_and_refuse_with_their_usage() {
    let mut r = rig();
    r.run("merge zz");
    assert!(matches!(r.last(), Entry::Error(why) if why == "No hay ninguna misión «zz» en esta sesión; /missions las lista. Uso: /merge <misión>"), "{:?}", r.last());
    r.run("discard zz");
    assert!(matches!(r.last(), Entry::Error(why) if why == "No hay ninguna misión «zz» en esta sesión; /missions las lista. Uso: /discard <misión>[,<misión>…]"), "{:?}", r.last());
    r.panel.run_command("merge");
    assert_eq!(r.panel.note(), Some(usage_note("merge").as_str()), "no mission named: the usage, and nothing runs");
    assert!(!r.panel.asking() && r.writes().is_empty());
    assert_eq!(r.calls(), 0);
}

#[test]
fn interrupt_is_direct_but_stopping_or_restarting_a_terminal_requires_confirmation() {
    let mut r = rig();
    link_build(&r);
    event(&r, "s-a1", Kind::PermissionRequest);
    r.run("interrupt build");
    assert!(!r.panel.asking(), "interrupt is a direct command, not a terminal removal");
    assert!(matches!(r.last(), Entry::Output { title, body } if title == "/interrupt" && body == "Hecho. Tecla enviada."), "{:?}", r.last());
    assert_eq!(r.writes(), ["a1:\u{1b}"]);
    assert_eq!(r.audit("term_key"), ["ok"]);

    r.run("stop build");
    assert!(r.entries().iter().any(|e| matches!(e, Entry::Confirm { what, .. } if what.contains("detener codex · proj"))), "{:?}", r.entries());
    assert_eq!(r.writes().len(), 1, "nothing is stopped before the yes");
    r.say("no");
    assert_eq!(r.writes(), ["a1:\u{1b}"]);
    assert_eq!(r.audit("term_kill"), ["rejected"]);

    r.run("restart review");
    assert!(r.entries().iter().any(|e| matches!(e, Entry::Confirm { what, .. } if what.contains("detener t-a2") && what.contains("con una sesión nueva"))), "{:?}", r.entries());
    assert_eq!(r.writes().len(), 1, "nothing stopped before the yes");
    r.say("sí");
    assert!(matches!(r.last(), Entry::Aether { text, .. } if text == "Hecho. Agente reiniciado."), "{:?}", r.last());
    assert_eq!(r.writes(), ["a1:\u{1b}".to_owned(), "kill a2".to_owned(), format!("spawn codex {}", r.folder())]);
    assert_eq!(r.audit("term_restart"), ["ok"]);
    assert_eq!(r.audit("term_kill"), ["rejected"]);
    assert_eq!(r.calls(), 0);
}

#[test]
fn watch_posts_one_entry_and_a_bell_per_change_of_a_watched_agent() {
    let mut r = rig();
    link_build(&r);
    event(&r, "s-a1", Kind::Prompt);
    r.run("watch build");
    assert_eq!(r.panel.note(), Some("Vigilo t-a1: te aviso cuando termine, pida permiso o quede en reposo tras trabajar. /watch off t-a1 deja de vigilarlo."));
    eventually(&mut r, "a baseline", |r| r.panel.watched("a1").as_deref() == Some("Working"));
    assert!(notices(&r).is_empty() && r.panel.take_requests().is_empty(), "the baseline says nothing");
    event(&r, "s-a1", Kind::PermissionRequest);
    eventually(&mut r, "the permission entry", |r| !notices(r).is_empty());
    assert_eq!(notices(&r), ["t-a1 (codex · «build») espera tu permiso: /approve t-a1 lo aprueba, /deny t-a1 lo rechaza."]);
    assert_eq!(r.panel.take_requests(), [Request::Bell]);
    event(&r, "s-a1", Kind::Prompt);
    eventually(&mut r, "working again", |r| r.panel.watched("a1").as_deref() == Some("Working"));
    event(&r, "s-a1", Kind::TurnEnd);
    eventually(&mut r, "the idle entry", |r| notices(r).len() == 2);
    assert_eq!(notices(&r)[1], "t-a1 (codex · «build») quedó en reposo tras trabajar.");
    {
        let mut sessions = r.host.sessions.lock().unwrap();
        sessions[0].alive = false;
        sessions[0].exit_code = Some(3);
    }
    eventually(&mut r, "the exit entry", |r| notices(r).len() == 3);
    assert_eq!(notices(&r)[2], "t-a1 (codex · «build») terminó con código 3.");
    assert_eq!(r.panel.take_requests(), [Request::Bell, Request::Bell]);
    assert!(r.panel.watched("a1").is_none(), "an agent that ended is no longer watched");
    // Nothing was ever written to a terminal, and the model was never asked.
    assert!(r.writes().is_empty() && r.calls() == 0);
}

#[test]
fn watch_lists_and_stops_at_once_and_a_second_watch_of_the_same_agent_says_so() {
    let mut bare = Panel::no_session();
    bare.run_command("watch");
    assert_eq!(bare.note(), Some(format!("No vigilas ningún agente. {}", usage_note("watch")).as_str()));
    bare.run_command("watch off x");
    assert_eq!(bare.note(), Some(refusal("no vigilas ningún agente «x»; /watch los lista", "watch").as_str()));
    bare.run_command("watch x");
    assert_eq!(bare.note(), Some("Sin chat no hay AETHER que ejecute /watch."));

    let mut r = rig();
    eventually(&mut r, "a first listing", |r| r.panel.host.as_ref().and_then(|h| h.latest_after(None)).is_some());
    r.run("watch build");
    r.run("watch t-a2");
    r.run("watch build");
    assert_eq!(r.panel.note(), Some("Ya vigilas t-a1."));
    r.panel.run_command("watch");
    assert!(!r.panel.busy(), "the list is the panel's own: no job");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Vigilados (2)");
    assert!(body.starts_with("t-a1 (codex · «build»)\nt-a2 (codex · «review»)\n"), "{body}");
    r.panel.run_command("watch off rev");
    assert_eq!(r.panel.note(), Some("Ya no vigilo t-a2 (codex · «review»)."));
    r.panel.run_command("watch off nadie");
    assert!(r.panel.note().is_some_and(|n| n.starts_with("No vigilas ningún agente «nadie»")));
    r.panel.run_command("watch");
    assert!(output(&r.last()).1.starts_with("t-a1 (codex · «build»)\nTe aviso"), "{:?}", r.last());
    assert!(r.writes().is_empty() && r.calls() == 0);
}

/// The `/watch` → `off` selector (QA finding 1): its row shows the watched terminal's label, and Enter runs the row's
/// line as typed, so that line has to be `/watch off <ref>`, never the label, which `/watch off` refused with its usage.
#[test]
fn the_watch_off_selector_row_stops_watching_the_terminal_it_shows() {
    let mut r = rig();
    eventually(&mut r, "a first listing", |r| r.panel.host.as_ref().and_then(|h| h.latest_after(None)).is_some());
    r.run("watch build");
    r.run("watch t-a2");
    let rows = crate::tui::commands::choices::choices("watch off", &r.panel.choice_data("watch")).expect("/watch off lists the watched");
    let shown: Vec<(&str, &str)> = rows.iter().map(|c| (c.label.as_str(), c.line.as_str())).collect();
    assert_eq!(shown, [("t-a1 (codex · «build»)", "watch off t-a1"), ("t-a2 (codex · «review»)", "watch off t-a2")]);
    r.panel.run_command(&rows[1].line);
    assert_eq!(r.panel.note(), Some("Ya no vigilo t-a2 (codex · «review»)."));
    let left = crate::tui::commands::choices::choices("watch off", &r.panel.choice_data("watch")).unwrap();
    assert_eq!(left.iter().map(|c| c.line.as_str()).collect::<Vec<_>>(), ["watch off t-a1"], "only the other one is still watched");
    assert!(r.writes().is_empty() && r.calls() == 0);
}

#[test]
fn profile_chooses_the_gentle_shell_profile_of_new_for_this_run_and_never_for_another_program() {
    let mut r = rig();
    r.panel._backend.as_ref().unwrap().aether.set_profile_source(Arc::new(|| vec![
        ProfileInfo { name: "work".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: true },
    ]));
    r.run("profile");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Perfiles de Gentle Shell");
    assert!(body.starts_with("work: orquestador claude-bridge/claude-opus-5-5 (medium) (activo en Gentle Shell)\n"), "{body}");
    assert!(body.contains("Predeterminado de /new gentle-shell en esta sesión: ninguno"), "{body}");
    r.run("profile nope");
    assert!(matches!(r.last(), Entry::Error(why) if why.contains("«nope» no existe") && why.contains("guardados: work") && why.ends_with("Uso: /profile [perfil]")), "{:?}", r.last());
    r.run("profile work");
    assert_eq!(r.panel.note(), Some("Perfil de /new gentle-shell en esta sesión: work (no se guarda)."));
    r.run("profile");
    assert!(output(&r.last()).1.contains("Predeterminado de /new gentle-shell en esta sesión: work"));
    r.run_scoped("new gentle-shell revisa el README", Some("t-a1"));
    assert!(!r.panel.asking());
    assert_eq!(r.writes(), [format!("spawn gentle-shell {} profile=Some(\"work\")", r.folder())]);
    assert!(output(&r.last()).1.contains("Perfil solicitado"), "launch is not profile ACK");
    // Any other program starts as before, with no profile.
    r.run_scoped("new codex revisa el README", Some("t-a1"));
    assert!(!r.panel.asking());
    assert_eq!(r.writes(), [format!("spawn gentle-shell {} profile=Some(\"work\")", r.folder()), format!("spawn codex {}", r.folder())]);
    assert_eq!(r.audit("term_spawn"), ["ok", "ok"]);
    assert_eq!(r.calls(), 0);
}

#[test]
fn alerts_worktrees_project_and_memory_print_what_aether_reads_without_writing() {
    let mut r = rig();
    link_build(&r);
    event(&r, "s-a1", Kind::PermissionRequest);
    r.run("alerts");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Alertas (1)");
    assert!(body.starts_with("t-a1 · codex · espera tu permiso · hace "), "{body}");
    assert!(body.ends_with("/approve <agente> o /deny <agente> responden a un permiso; /open <agente> abre su terminal."), "{body}");

    r.panel.run_command("project");
    assert!(!r.panel.busy(), "no folder and no selection: refused at once");
    assert_eq!(r.panel.note(), Some(refusal(super::super::NO_PROJECT, "project").as_str()));
    git_repo(&r);
    r.run_scoped("project", Some("t-a1"));
    let (title, body) = output(&r.last());
    assert_eq!(title, "Proyecto");
    assert!(!body.is_empty(), "the card of the selected session's project");
    let outside = std::env::temp_dir().to_string_lossy().into_owned();
    r.run(&format!("project \"{outside}\""));
    assert!(matches!(r.last(), Entry::Error(why) if why.contains("no la leí") && why.ends_with("Uso: /project [carpeta]")), "{:?}", r.last());

    r.run_scoped("worktrees", Some("t-a1"));
    let (title, body) = output(&r.last());
    assert_eq!(title, "Worktrees");
    assert!(body.contains("No hay misiones despachadas en esta sesión.") && body.contains("git worktree list en ") && body.contains("· rama main · "), "{body}");
    assert!(body.ends_with("Solo lectura: nada se creó, se integró ni se borró."), "{body}");

    r.run_scoped("memory", Some("t-a1"));
    let (title, body) = output(&r.last());
    assert_eq!(title, "Memoria");
    assert!(body.starts_with("Engram 127.0.0.1:7437 · "), "{body}");
    assert!(body.contains("Engram no está conectado en este proceso."), "unit tests have no Engram client: {body}");
    assert!(r.writes().is_empty() && !r.panel.asking() && r.calls() == 0);
}
