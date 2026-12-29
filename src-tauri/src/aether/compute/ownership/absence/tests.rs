use super::*;

#[test]
fn known_open_missions_are_not_claimed_to_be_live_processes() {
    let text = render("la carpeta seleccionada", Some(2), false, None);
    assert!(text.contains("2 misiones locales abiertas"));
    assert!(text.contains("no confirma que el proceso siga vivo"));
    assert!(text.contains("no se consultó el host"));
    assert!(!text.contains("puedes apagar"));
}

#[test]
fn unavailable_or_truncated_inventory_never_becomes_none() {
    let unavailable = render("todos los terminales locales", None, false, None);
    assert!(unavailable.contains("no puedo confirmar el recuento"));
    assert!(unavailable.contains("no se consultó el host"));
    assert!(!unavailable.contains("no hay agentes"));
    assert!(!unavailable.contains("puedes apagar"));

    let pending = render("todos los terminales locales", Some(0), true, None);
    assert!(pending.contains("acción local pendiente"));
    assert!(!pending.contains("no hay agentes"));
}

#[test]
fn report_explains_local_shutdown_and_fresh_task_boundary() {
    let text = render("todos los terminales locales", Some(0), false, None);
    assert!(text.contains("se detendrán los procesos y agentes locales"));
    assert!(text.contains("podría continuar, sujeto a su permiso y al último estado conocido"));
    assert!(text.contains("/llevar <equipo> <agente> -- <resumen>"));
    assert!(text.contains("propone una sesión nueva") && text.contains("no transfiere el proceso activo"));
}

#[test]
fn cached_terminal_numbers_are_partial_scoped_and_never_include_paths_or_titles() {
    let session = SessionInfo {
        id: "secret-id".into(), program: "shell".into(), title: "secret-title".into(),
        cwd: "C:/work/inside".into(), linked_session_id: Some("secret-link".into()),
        started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    };
    let mut ended = session.clone();
    ended.alive = false;
    let mut outside = session.clone();
    outside.cwd = "C:/work-other".into();
    let mut ambiguous = session.clone();
    ambiguous.cwd = "C:/work/../other".into();
    let sessions = [session, ended, outside, ambiguous];
    let scope = Some(Path::new("C:/work"));
    let snapshot = cached(&sessions, scope, Some(3));
    assert_eq!(snapshot, Some((1, 1, 3)));
    let response = render("la carpeta seleccionada", None, false, snapshot);
    assert!(response.contains("hace 3 s") && response.contains("con indicios de agente: 1"));
    assert!(response.contains("parcial") && !response.contains("secret") && !response.contains("C:/work"));
    assert_eq!(cached(&sessions, None, Some(2)), Some((3, 3, 2)));
    assert_eq!(cached(&sessions, scope, None), None);
    assert!(render("la carpeta seleccionada", None, false, None).contains("sin datos recientes"));
}
