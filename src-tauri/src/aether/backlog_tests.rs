//! The backlog of a reply on its own: what it keeps, in which order, and what it tells the model. How it runs after an
//! answer is tested through `Aether::say` (`dispatch/tools_tests.rs`).
use super::backlog::{Backlog, MAX_QUEUED};
use super::protocol::Call;
use serde_json::json;

fn call(tool: &str, task: &str) -> Call { Call { tool: tool.into(), args: json!({ "task": task }) } }

/// The call that asked, when the test is not about it.
fn asking() -> Call { call("add_root", "") }

#[test]
fn splits_only_explicitly_sequenced_requests_in_order() {
    use super::backlog::split_chained_request;

    assert_eq!(split_chained_request("elimina esto, luego haz esto, luego mergea esto, luego crea un agente en x proyecto"),
        ["elimina esto", "haz esto", "mergea esto", "crea un agente en x proyecto"]);
    assert_eq!(split_chained_request("abre el repo y después revisa el README; a continuación corre los tests, por último resume"),
        ["abre el repo", "revisa el README", "corre los tests", "resume"]);
    assert_eq!(split_chained_request("open the repo, then check the README, after that run tests, finally summarize"),
        ["open the repo", "check the README", "run tests", "summarize"]);
    for request in ["1) revisa el README 2) corre los tests", "1. revisa el README\n2. corre los tests"] {
        assert_eq!(split_chained_request(request), ["revisa el README", "corre los tests"], "{request}");
    }
    for request in ["crea un agente que revise el README", "crea 2 agentes en el repo, cada uno con su trabajo",
        "lanza una misión en ese otro repo", "crea un agente con la tarea «lee esto, luego corrige aquello»", "recuérdame esto después de comer"] {
        assert!(split_chained_request(request).len() <= 1, "{request}");
    }
}

#[test]
fn an_adverb_before_the_requested_field_is_not_a_second_task() {
    use super::backlog::{split_chained_request, PlanTracker};
    for request in [
        "Consulta la misión una sola vez. Añade después el hash del recibo",
        "Dame el estado. Incluye luego la fecha del último cambio",
    ] {
        assert_eq!(split_chained_request(request), [request], "{request}");
        assert!(PlanTracker::from_request(request).is_empty());
    }
    assert_eq!(split_chained_request("muestra el estado y después el historial"), ["muestra el estado", "el historial"]);
    assert_eq!(split_chained_request("consulta el estado, después añade el hash"), ["consulta el estado", "añade el hash"]);
}

/// 2026-12-26: «… no quiero que luego en el chat me pregunte si "autorizo"» was read as two orders, and its second half stayed as
/// a step of AETHER for the whole request.
#[test]
fn an_adverb_inside_its_clause_is_not_a_second_task() {
    use super::backlog::split_chained_request;
    for request in [
        "cuando abre la pantalla de seleccion, no quiero que luego en el chat me pregunte si autorizo",
        "haz que despues aparezca el resumen del turno",
        "quiero que finalmente quede una sola confirmacion",
    ] {
        assert_eq!(split_chained_request(request), [request], "{request}");
    }
    assert_eq!(split_chained_request("abre el repo y luego corre los tests"), ["abre el repo", "corre los tests"]);
    assert_eq!(split_chained_request("haz que compile, luego corre los tests"), ["haz que compile", "corre los tests"]);
}

/// What the model lists as left is what somebody still has to do, not what it is doing with the calls of that same reply.
#[test]
fn a_list_of_what_is_left_holds_none_of_the_calls_made() {
    use super::backlog::{clean_steps, not_called, PlanTracker};
    let launch = |tool: &str, program: &str, folder: &str, task: &str| Call { tool: tool.into(), args: json!({"program": program, "folder": folder, "task": task}) };
    let list = |steps: &[&str]| clean_steps(steps.iter().map(|step| step.to_string()));
    let menu = launch("start_agent", "claude", "C:/repos/app-web", "mejora el menú");
    let login = launch("start_agent", "codex", "C:/repos/tienda", "arregla el inicio de sesión");

    assert!(not_called(list(&["Lanzar el agente", "Avisar cuando termine"]), [&menu]).is_empty());
    assert_eq!(not_called(list(&["Preparar el encargo", "Lanzar el agente", "Actualizar el CHANGELOG"]), [&menu]), ["Actualizar el CHANGELOG"]);
    // One call is one agent, and the step for several is done when each of them had its own.
    let two = ["Lanzar un agente para el menú", "Lanzar un agente para la pasarela de pagos"];
    assert_eq!(not_called(list(&two), [&menu]), [two[1]]);
    assert!(not_called(list(&["Lanzar los 2 agentes"]), [&menu, &login]).is_empty());
    assert_eq!(not_called(list(&["Lanzar los 3 agentes"]), [&menu, &login]), ["Lanzar los 3 agentes"]);
    // What comes after them is a step of its own, and other agents are not these.
    assert_eq!(not_called(list(&["Lanzar los 2 agentes y revisar lo que hicieron"]), [&menu, &login]), ["Revisar lo que hicieron"]);
    assert_eq!(not_called(list(&["Lanzar los otros 2 agentes"]), [&menu, &login]), ["Lanzar los otros 2 agentes"]);
    // The work of the call is the call, and any other work in the same place is still to be done.
    let places = ["El menú de app-web", "Actualizar el CHANGELOG de app-web", "Revisar la tienda"];
    assert_eq!(not_called(list(&places), [&menu]), places[1..]);

    // A list written before the launch loses what the launch does by itself as well.
    let mut plan = PlanTracker::default();
    plan.replace(&list(&["Preparar el encargo", "Crear el worktree y la rama", "Lanzar el agente", "Actualizar el CHANGELOG"]));
    plan.attend_call(&launch("dispatch_mission", "claude", "C:/repos/app-web", "mejora el menú"));
    assert_eq!(plan.labels(), ["Actualizar el CHANGELOG"]);
    // The step that says the very act is the one attended, wherever it is in the list.
    plan.replace(&list(&["Actualizar el CHANGELOG", "Publicar la rama"]));
    assert_eq!(plan.attend_call(&call("publish_branches", "")).as_deref(), Some("Publicar la rama"));
    assert_eq!(plan.labels(), ["Actualizar el CHANGELOG"]);
}

#[test]
fn only_a_verified_operation_attends_a_remaining_check() {
    use super::backlog::PlanTracker;
    let mut plan = PlanTracker::from_strings(["Comprueba que los tests pasen".to_owned()]);
    let before = plan.labels();
    assert_eq!(before.len(), 1);
    assert!(PlanTracker::has_check(plan.steps()));

    // A read or an ordinary command is not proof that this check ran.
    assert_eq!(plan.attend_call(&Call { tool: "read_file".into(), args: json!({"path": "README.md"}) }), None);
    assert_eq!(plan.attend_call(&Call { tool: "run_operation".into(), args: json!({"command": "echo cambio"}) }), None);
    assert_eq!(plan.labels(), before);

    // The dispatcher tells the tracker only after the check was actually performed.
    let checked = Call { tool: "run_operation".into(), args: json!({"command": "npm test"}) };
    assert_eq!(plan.attend_checked_call(&checked).as_deref(), before.first().map(String::as_str));
    assert!(plan.labels().is_empty());
}

#[test]
fn an_operation_that_does_the_change_does_not_also_complete_the_later_check() {
    use super::backlog::PlanTracker;
    let mut plan = PlanTracker::from_strings(["Cambia el login".to_owned(), "Comprueba que los tests pasen".to_owned()]);
    let call = Call { tool: "run_operation".into(), args: json!({"command": "echo cambio y tests pasan"}) };
    assert!(plan.attend_checked_call(&call).is_some());
    assert_eq!(plan.labels(), ["Comprueba que los tests pasen"]);

    let check = Call { tool: "run_operation".into(), args: json!({"command": "npm test"}) };
    assert_eq!(plan.attend_checked_call(&check).as_deref(), Some("Comprueba que los tests pasen"));
    assert!(plan.labels().is_empty());
}

#[test]
fn one_observed_check_does_not_mark_a_second_check_done() {
    use super::backlog::PlanTracker;
    let mut plan = PlanTracker::from_strings(["Comprueba que los tests pasen".to_owned(), "Ejecuta el lint".to_owned()]);
    assert!(PlanTracker::has_check(plan.steps()));
    plan.attend_checked_call(&Call { tool: "project_process".into(), args: json!({"action": "check"}) });
    assert_eq!(plan.labels(), ["Ejecuta el lint"]);
}

/// The model writes its list next to a call that the list leaves out, and that call used to take the first step of it.
#[test]
fn a_call_made_beside_the_list_takes_no_step_of_it() {
    use super::backlog::{clean_steps, PlanTracker};
    let list = ["Actualizar el README", "Correr las pruebas", "Publicar la rama"];
    let listed = |message: Option<usize>| {
        let mut plan = PlanTracker::default();
        plan.replace(&clean_steps(list.map(str::to_owned)));
        plan.written_in(message);
        plan.reached(message);
        plan
    };
    let edit = |path: &str| Call { tool: "edit_file".into(), args: json!({"folder": "C:/repos/app-web", "path": path}) };
    // The same message, in an engine that says which one it is and in one that does not.
    for message in [Some(2), None] {
        for beside in [edit("src/menu.rs"), call("start_agent", "mejora el menú")] {
            let mut plan = listed(message);
            assert_eq!(plan.attend_call(&beside), None, "{message:?} {}", beside.tool);
            assert_eq!(plan.labels(), list);
        }
        assert_eq!(listed(message).attend_call(&edit("README.md")).as_deref(), Some(list[0]), "the step names that very file");
    }
    // What a later message calls is what the list says, each call with a step that it can be.
    let mut plan = listed(Some(2));
    plan.reached(Some(3));
    assert_eq!(plan.attend_call(&Call { tool: "run_command".into(), args: json!({"command": "cargo test"}) }).as_deref(), Some(list[1]));
    assert_eq!(plan.attend_call(&edit("docs/guia.md")).as_deref(), Some(list[0]));
    assert_eq!(plan.labels(), [list[2]]);
}

/// In a later turn the model goes on with its list, so the only step that asks for an agent is the launch, in whatever words.
#[test]
fn a_launch_of_a_later_turn_is_the_only_step_that_asks_for_one() {
    use super::backlog::{clean_steps, PlanTracker};
    let listed = |list: &[&str]| {
        let mut plan = PlanTracker::default();
        plan.replace(&clean_steps(list.iter().map(|step| step.to_string())));
        plan
    };
    let search = call("start_agent", "Arregla la búsqueda de productos");
    let one = ["Lanzar un agente para el buscador", "Actualizar el CHANGELOG"];
    let mut plan = listed(&one);
    assert_eq!(plan.attend_call(&search), None, "in the turn of the list it may be one that the list leaves out");
    let mut plan = PlanTracker::from_steps(plan.steps().to_vec());
    assert_eq!(plan.attend_call(&search).as_deref(), Some(one[0]));
    assert_eq!(plan.labels(), [one[1]]);
    // Two of them ask for one: which of them it is, the model knows.
    let two = ["Lanzar un agente para el buscador", "Lanzar un agente para los pagos"];
    let mut plan = PlanTracker::from_steps(listed(&two).steps().to_vec());
    assert_eq!(plan.attend_call(&search), None);
    assert_eq!(plan.labels(), two);
}

/// A plan that was on screen advances instead of losing the step that asks. A launch has a screen of its own.
#[test]
fn the_step_that_asks_is_told_unless_it_is_a_launch() {
    use super::backlog::{clean_steps, PlanStep, PlanTracker};
    let labels = |steps: &[PlanStep]| steps.iter().map(PlanStep::label).collect::<Vec<_>>();
    let steps = ["Crear el proyecto tienda", "Escribir el README", "Lanzar un agente para el menú"];
    let mut plan = PlanTracker::default();
    plan.replace(&clean_steps(steps.map(str::to_owned)));
    let project = Call { tool: "create_project".into(), args: json!({"name": "tienda"}) };
    let left = plan.clone().after_ask_declared(&project, &[], &[]);
    assert_eq!(labels(&left), steps[1..]);
    assert_eq!(plan.clone().asked_step(&project, &left).as_deref(), Some(steps[0]));
    let menu = call("start_agent", "mejora el menú");
    let left = plan.clone().after_ask_declared(&menu, &[], &[]);
    assert_eq!(labels(&left), steps[..2]);
    assert_eq!(plan.asked_step(&menu, &left), None);
}

/// The brief of the first one speaks of tests too, and it used to take the place of the second one.
#[test]
fn the_first_of_two_launches_is_the_first_one_that_was_asked_for() {
    use super::backlog::PlanTracker;
    let mut plan = PlanTracker::from_request("lanza un agente que arregle el login, y luego lanza un agente para las pruebas");
    let attended = plan.attend_call(&call("start_agent", "Corrige el login de la tienda y agrega pruebas de regresión"));
    assert!(attended.as_deref().is_some_and(|step| step.contains("login")), "{attended:?}");
    assert!(matches!(&plan.labels()[..], [step] if step.contains("pruebas")), "{:?}", plan.labels());
}

/// The second paragraph of that same request stayed as work of AETHER although the agent had it whole in its brief.
#[test]
fn what_the_brief_of_a_launched_agent_repeats_is_no_step_of_aether() {
    use super::backlog::PlanTracker;
    let request = concat!(
        "deja un agente trabajando en aether para mejorar el aspecto visual. luego, quiero mejorar el aspecto visual de cuando aether esta trabajando: ",
        "la animacion y el contador del tiempo no dicen nada, y quiero que la pantalla muestre informacion profesional del proceso cuando busca informacion o usa el navegador",
    );
    let brief = concat!(
        "Mejorar el aspecto visual del chat de Aether. Mientras trabaja no debe mostrar solo una animación y un contador de tiempo: ",
        "la pantalla debe mostrar de forma profesional el proceso, también cuando busca información o usa el navegador.",
    );
    for (task, left) in [(brief, 0), ("Corrige el cupón de la tienda y agrega una prueba", 1)] {
        let mut plan = PlanTracker::from_request(request);
        assert_eq!(plan.labels().len(), 2, "{:?}", plan.labels());
        plan.attend_call(&Call { tool: "dispatch_mission".into(), args: json!({"program": "claude", "repo": "C:/repos/aether", "task": task}) });
        assert_eq!(plan.labels().len(), left, "{task}: {:?}", plan.labels());
    }
    // An order of its own is still to do, however much of it the brief says too.
    let mut plan = PlanTracker::from_request("lanza un agente que corrija el buscador de cupones, y luego actualiza la guía de la tienda con la forma nueva de buscar cupones por categoría, marca, fecha y descuento");
    plan.attend_call(&call("start_agent", "Corrige el buscador de cupones de la tienda: se busca por categoría, marca, fecha y descuento. La guía de la tienda explica la forma nueva de buscar cupones."));
    assert!(matches!(&plan.labels()[..], [step] if step.starts_with("actualiza la guía")), "{:?}", plan.labels());
}

/// They are often typed without their accent, and a message may start with one.
#[test]
fn a_sequence_word_splits_the_same_without_its_accent_and_its_conjunction_is_no_step() {
    use super::backlog::split_chained_request;
    for (request, steps) in [
        ("mata todos los agentes, y despues dime si tengo la ultima version", &["mata todos los agentes", "dime si tengo la ultima version"][..]),
        ("mata todos los agentes. despues dime si tengo la ultima version", &["mata todos los agentes", "dime si tengo la ultima version"]),
        ("revisa el README. por ultimo, corre los tests", &["revisa el README", "corre los tests"]),
        ("revisa el README y a continuacion corre los tests", &["revisa el README", "corre los tests"]),
        ("y por ultimo, deja un agente en nube4-bot", &["deja un agente en nube4-bot"]),
        ("y por último, deja un agente en nube4-bot", &["deja un agente en nube4-bot"]),
        ("y luego lanza un agente en nube4-bot, y después dime el cupo", &["lanza un agente en nube4-bot", "dime el cupo"]),
        ("and then launch an agent in nube4-bot", &["launch an agent in nube4-bot"]),
        ("Dame el estado. Incluye despues la fecha del último cambio", &["Dame el estado. Incluye despues la fecha del último cambio"]),
        ("recuérdame esto despues de comer", &["recuérdame esto despues de comer"]),
    ] {
        assert_eq!(split_chained_request(request), steps, "{request}");
    }
}

#[test]
fn t9_feature_description_is_one_step_but_independent_commands_still_split() {
    use super::backlog::split_chained_request;
    let request = super::tests::T9_REQUEST;
    assert_eq!(split_chained_request(request), [request]);
    assert_eq!(split_chained_request("elimina X, luego haz Y, luego mergea Z, luego crea un agente"),
        ["elimina X", "haz Y", "mergea Z", "crea un agente"]);
}

#[test]
fn model_tasks_are_optional_and_do_not_invalidate_the_reply() {
    use super::protocol::{leaked_native_tools, parse_reply};
    for invalid in [json!(null), json!(42), json!({"unexpected": true})] {
        let raw = json!({"say": "Listo.", "tasks": invalid}).to_string();
        let reply = parse_reply(&raw);
        assert_eq!(reply.say, "Listo.");
        assert!(reply.tasks.is_empty());
        assert!(!leaked_native_tools(&raw));
    }
    let raw = r#"{"tasks":["paso dos",false,"paso tres"]}"#;
    assert_eq!(parse_reply(raw).tasks, ["paso dos", "paso tres"]);
    assert!(!leaked_native_tools(raw));
    assert!(!leaked_native_tools(r#"{"tasks":"#));
}

#[test]
fn it_keeps_the_action_calls_in_order_and_numbers_them_after_the_one_that_asked() {
    let later = [call("read_file", ""), call("start_agent", "uno"), call("git_status", ""), call("message_agent", "dos")];
    let mut backlog = Backlog::after_ask("la petición", Some("codex-only"), &asking(), &later, &[], &[]).expect("two actions wait");
    assert_eq!((backlog.request.as_str(), backlog.profile.as_deref()), ("la petición", Some("codex-only")));
    let (first, place, total) = backlog.next().unwrap();
    assert_eq!((first.tool.as_str(), first.text("task").as_str(), place, total), ("start_agent", "uno", 2, 3), "the read-only calls are not queued");
    let (second, place, total) = backlog.next().unwrap();
    assert_eq!((second.tool.as_str(), second.text("task").as_str(), place, total), ("message_agent", "dos", 3, 3));
    assert!(backlog.next().is_none() && !backlog.has_calls() && !backlog.unfinished());
}

#[test]
fn a_reply_that_leaves_nothing_to_do_keeps_no_backlog() {
    assert!(Backlog::after_ask("x", None, &asking(), &[], &[], &[]).is_none());
    assert!(Backlog::after_ask("x", None, &asking(), &[call("read_file", ""), call("search", "")], &[], &[]).is_none(), "only reads came after");
    let blocked = [("start_agent".to_owned(), "Bloqueado por seguridad: toca credenciales".to_owned())];
    assert!(Backlog::after_ask("x", None, &asking(), &[], &blocked, &[]).is_none(), "a security block is never something to go back to");
    let refused = [("dispatch_mission".to_owned(), "esa carpeta no está dentro de tus raíces de trabajo".to_owned())];
    let backlog = Backlog::after_ask("x", None, &asking(), &[], &refused, &[]).expect("a refused action waits");
    assert_eq!(backlog.refused, refused);
    assert!(!backlog.has_calls() && backlog.unfinished());
    // The tool that asks got past what it was refused for earlier in the turn: nothing of it is left to go back to.
    assert!(Backlog::after_ask("x", None, &call("dispatch_mission", "agrega un test"), &[], &refused, &[]).is_none());
}

#[test]
fn calls_past_the_cap_are_not_queued_and_the_model_is_told_about_them() {
    let later: Vec<Call> = (0..MAX_QUEUED + 2).map(|n| call("start_agent", &format!("tarea {n}"))).collect();
    let mut backlog = Backlog::after_ask("x", None, &asking(), &later, &[], &[]).unwrap();
    assert!(backlog.unfinished() && backlog.refused.is_empty());
    let mut places = Vec::new();
    while let Some((queued, place, total)) = backlog.next() {
        assert_eq!(queued.text("task"), format!("tarea {}", places.len()), "in the reply's order");
        places.push((place, total));
        // A queued start that asks does not hide the ones that never got a place in the queue.
        backlog.asked(&queued.tool);
    }
    assert_eq!(places.len(), MAX_QUEUED);
    assert_eq!((places[0], places[MAX_QUEUED - 1]), ((2, MAX_QUEUED + 1), (MAX_QUEUED + 1, MAX_QUEUED + 1)));
    let seed = backlog.unfinished_seed().concat();
    assert_eq!(seed.lines().count(), 2, "{seed}");
    assert!(seed.contains(&format!("tarea {MAX_QUEUED}")) && seed.contains(&format!("tarea {}", MAX_QUEUED + 1)) && !seed.contains("tarea 0"), "{seed}");
    assert!(backlog.left_note().unwrap().contains(&format!("tarea {}", MAX_QUEUED + 1)));
}

#[test]
fn the_refused_list_follows_what_the_queued_calls_did() {
    let refused = [("dispatch_mission".to_owned(), "fuera de las raíces".to_owned())];
    let mut backlog = Backlog::after_ask("x", None, &asking(), &[call("start_agent", "uno")], &refused, &[]).unwrap();
    backlog.record("start_agent", "refused: no hay terminales");
    assert_eq!(backlog.refused.len(), 2);
    backlog.record("dispatch_mission", "Creé el worktree");
    assert_eq!(backlog.refused, [("start_agent".to_owned(), "no hay terminales".to_owned())], "a tool that ran is no longer refused");
    backlog.record("start_agent", "refused: Bloqueado por seguridad: no");
    assert!(backlog.refused.is_empty(), "a security block is not kept to go back to");
    backlog.record("stop_agent", "refused: no existe");
    backlog.asked("stop_agent");
    assert!(backlog.refused.is_empty(), "nor is a tool whose call is now a question to the user");
}

#[test]
fn the_notes_for_the_model_name_every_task_left_and_why_one_was_refused() {
    let refused = [("dispatch_mission".to_owned(), "esa carpeta no está dentro de tus raíces de trabajo.".to_owned())];
    let backlog = Backlog::after_ask("crea dos agentes", None, &asking(), &[call("start_agent", "ordena los imports"), call("message_agent", "avisa al otro")], &refused, &[]).unwrap();
    let left = backlog.left_note().unwrap();
    assert!(left.contains("«crea dos agentes»") && left.contains("start_agent") && left.contains("ordena los imports")
        && left.contains("message_agent") && left.contains("avisa al otro") && left.contains("dispatch_mission (se rechazó: esa carpeta"), "{left}");
    let handover = backlog.handover().concat();
    assert_eq!(handover.lines().count(), 3, "{handover}");
    assert!(handover.contains("not run yet: start_agent") && handover.contains("ordena los imports") && handover.contains("avisa al otro"), "{handover}");
    let seed = backlog.unfinished_seed().concat();
    assert!(seed.contains("still not done: dispatch_mission (esa carpeta no está dentro de tus raíces de trabajo)") && seed.contains("call dispatch_mission again now"), "{seed}");
}

#[test]
fn literal_mission_and_capacity_consultation_keeps_pending_question_in_backlog() {
    let request = "me gusta, genera un agente para que haga todo lo que dices, pero solo UNA CONSULTA, cuando aether crea una mision, que tanto texto le puede pasar? por que siento que es poquisimo";
    let asking = call("dispatch_mission", "implementa lo acordado");
    let backlog = Backlog::after_ask(request, None, &asking, &[], &[], &[])
        .expect("the capacity consultation after 'pero solo UNA CONSULTA' must not be dropped");
    assert!(backlog.has_steps(), "must retain the pending consultation step");
    let labels = backlog.pending_labels();
    assert!(!labels.is_empty(), "pending labels should expose the consultation");
    assert!(labels[0].to_lowercase().contains("cuando aether crea una mision"), "{labels:?}");
    let steps = super::backlog::decompose_request(request);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[0].kind, super::backlog::StepKind::Action);
    assert_eq!(steps[1].kind, super::backlog::StepKind::Reply);
    assert!(steps[1].text.contains("por que siento que es poquisimo"), "full question must not be truncated: {:?}", steps[1].text);
}

#[test]
fn decompose_and_plan_tracker_respect_explicit_order_and_keep_simple_requests_single() {
    use super::backlog::{decompose_request, PlanTracker, StepKind};

    for request in [
        "dime x cosa, y luego crea un agente para hacer algo",
        "dime x cosa y crea un agente para hacer algo",
        "hola, dime x cosa, y luego crea un agente para hacer algo",
        "por favor dime x cosa, y luego crea un agente para hacer algo",
        "¿cuánto texto cabe en una misión? y crea un agente para arreglarlo",
        "¿cuál es el límite y luego creas un agente para arreglarlo?",
        "¿para qué sirve X, y luego crea un agente para arreglarlo?",
    ] {
        let steps = decompose_request(request);
        assert_eq!(steps.len(), 2, "{request} -> {steps:?}");
        assert_eq!((steps[0].kind, steps[1].kind), (StepKind::Reply, StepKind::Action), "{request} -> {steps:?}");

        let mut tracker = PlanTracker::from_request(request);
        assert!(tracker.preceding_reply().is_some(), "{request}");
        // Answering first + attending the launch leaves nothing pending.
        assert_eq!(tracker.mark_leading_replies_answered().len(), 1);
        assert!(tracker.preceding_reply().is_none());
        let remaining = tracker.after_ask_steps(&call("dispatch_mission", "algo"), &[]);
        assert!(remaining.is_empty(), "{request} -> {remaining:?}");

        // Attending the launch out of order never deletes the unanswered leading Reply step.
        let out_of_order = PlanTracker::from_request(request).after_ask_steps(&call("dispatch_mission", "algo"), &[]);
        assert_eq!(out_of_order.len(), 1, "{request} -> {out_of_order:?}");
        assert_eq!(out_of_order[0].kind, StepKind::Reply, "{request} -> {out_of_order:?}");
    }

    // Reverse order and non-keyword consultations split cleanly.
    for request in [
        "deja a un agente desarrollando eso, y dame más ideas de diseño",
        "encárgale el menú; necesito alternativas",
        "lanza un agente para esto, pero antes quiero saber cuánto cuesta",
        "crea un agente para el bug. Aparte, qué opinas de usar SQLite?",
        "lanza un agente para X y revisa el estado de los tests",
        "crea un agente y aparte piensa ideas de diseño",
        "crea un agente y contesta cuánto cuesta",
        "crea un agente para X, y aparte ¿para qué sirve Y?",
    ] {
        let steps = decompose_request(request);
        assert_eq!(steps.len(), 2, "{request} -> {steps:?}");
        assert_eq!(steps[0].kind, StepKind::Action, "{request} -> {steps:?}");
        assert!(matches!(steps[1].kind, StepKind::Reply | StepKind::Read), "{request} -> {steps:?}");
    }
    assert_eq!(super::backlog::classify_step("Dar ideas de diseño"), StepKind::Reply);
    assert_eq!(super::backlog::classify_step("Contestar consulta"), StepKind::Reply);

    // Simple single-action and single-investigation requests must never split or create spurious backlog.
    for simple in [
        "crea un agente que revise el README",
        "crea un agente para revisar el menú y la barra",
        "crea un agente con la tarea «lee el menú y dame ideas»",
        "¿puedes crear un agente para revisar el README?",
        "crea un agente que arregle el bug y revise los tests",
        "Busca en la documentación local dónde aparece Nimbus y qué dice",
        super::tests::T9_REQUEST,
    ] {
        let steps = decompose_request(simple);
        assert_eq!(steps.len(), 1, "simple request must not split: {simple} -> {steps:?}");
        assert!(Backlog::after_ask(simple, None, &call("start_agent", "tarea"), &[], &[], &[]).is_none(), "{simple}");
    }

    // Verification via `run_command` attends a remaining Read («verifica») step without leaving a duplicate backlog.
    let mut tracker = PlanTracker::from_request("cambia x a 42 y verifica");
    assert_eq!(tracker.steps().len(), 2);
    let after_edit = tracker.after_ask_steps(&Call { tool: "edit_file".into(), args: json!({}) }, &[]);
    assert_eq!(after_edit.len(), 1);
    let after_run = PlanTracker::from_steps(after_edit)
        .after_ask_steps(&Call { tool: "run_command".into(), args: json!({"command": "node --test"}) }, &[]);
    assert!(after_run.is_empty(), "run_command must consume the pending verifica step: {after_run:?}");
}

#[test]
fn a_polite_question_keeps_everything_it_asks_for() {
    use super::backlog::{decompose_request, PlanTracker, StepKind::{Action, Read, Reply}};

    for (request, kinds) in [
        // The mark closes the question that was already open.
        ("¿puedes crear un agente en nube4-bot y otro en nube4-notas?", vec![Action]),
        ("puedes lanzar un agente para la web y otro para la app?", vec![Action]),
        ("¿me lanzas un agente en nube4-bot y otro en nube4-notas?", vec![Action]),
        ("¿podrías lanzar agentes en nube4-bot, nube4-notas y nube4-panel-web?", vec![Action]),
        ("can you launch an agent in nube4-bot and another in nube4-notas?", vec![Action]),
        ("¿creas un agente para el menú y el buscador?", vec![Action]),
        ("¿puedes arreglar el menú y el buscador?", vec![Action]),
        ("¿me lanzas un agente en nube4-bot y también otro en nube4-notas?", vec![Action]),
        ("¿puedes lanzar un agente en nube4-bot y otro que revise los tests?", vec![Action]),
        ("¿puedes cerrar el agente de nube4-bot y el de nube4-notas?", vec![Reply]),
        ("¿puedes cerrar el agente de nube4-bot y el de nube4-notas déjalo?", vec![Reply]),
        // Nothing to do and nothing to answer, or the brief of the agent just asked for.
        ("¿puedes cerrar el agente de nube4-bot y no tocar el de nube4-notas?", vec![Reply]),
        ("¿puedes cerrar el agente de nube4-bot y mantener abierto el de nube4-notas?", vec![Reply]),
        ("¿puedes lanzar un agente en nube4-bot y que el de nube4-notas siga?", vec![Action]),
        ("¿puedes lanzar un agente en nube4-bot y decirle que revise los tests?", vec![Action]),
        ("¿me pones un agente en nube4-bot y le pides que arregle el login?", vec![Reply]),
        ("can you launch an agent in nube4-bot and tell it to review the tests?", vec![Action]),
        // Another order for AETHER is a step of its own, and the mark of the first one does not make it a question.
        ("¿puedes lanzar un agente en nube4-bot y cerrar el de nube4-notas?", vec![Action, Action]),
        ("¿puedes lanzar un agente en nube4-bot y decirle al de nube4-notas que haga commit?", vec![Action, Action]),
        ("can you launch an agent in nube4-bot and tell the one in nube4-notas to commit?", vec![Action, Action]),
        ("¿puedes lanzar un agente en nube4-bot y crear el proyecto notas?", vec![Action, Action]),
        ("¿puedes lanzar uno en nube4-bot y cerrar el de nube4-notas y decirme el cupo?", vec![Action, Action, Reply]),
        ("¿puedes cerrar el agente de nube4-bot y lanzar uno nuevo?", vec![Action, Action]),
        ("¿puedes matar todos los agentes y decirme si tengo la última versión compilada?", vec![Action, Reply]),
        // What it asks AETHER, or another question, is still a step of its own.
        ("¿puedes lanzar un agente y decirme cómo va?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y me dices cómo va el otro?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y contarme cómo va el otro?", vec![Action, Reply]),
        ("¿lanzas un agente en nube4-bot y cómo va el otro?", vec![Action, Reply]),
        ("¿puedes lanzar un agente y me avisas?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot, pero el de nube4-notas ya terminó?", vec![Action, Reply]),
        ("crea un agente para X y qué opinas del menú?", vec![Action, Reply]),
        ("crea un agente para X y el menú está roto?", vec![Action, Reply]),
        ("¿puedes lanzar un agente? y el otro ya terminó?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y el de nube4-notas ya terminó?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y sabes si el de nube4-notas terminó?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y queda cupo de claude?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y es seguro si el otro toca lo mismo?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y a que hora se renueva el cupo?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y revisar el estado de nube4-notas?", vec![Action, Reply]),
        ("can you launch an agent in nube4-bot and is the other one done?", vec![Action, Reply]),
        ("¿puedes arreglar el login y está bien el registro?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y conviene que siga el de nube4-notas?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y es mejor que quede en otra rama?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y cerrar el de nube4-notas es seguro?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y otro en nube4-notas serviría de algo?", vec![Action, Reply]),
        ("¿puedes lanzar un agente en nube4-bot y le alcanza el cupo?", vec![Action, Reply]),
        ("¿me pones un agente en nube4-bot y me explicas qué hizo el otro?", vec![Action, Reply]),
        ("¿puedes cerrar el agente de nube4-bot y el de nube4-notas para qué es?", vec![Action, Reply]),
        ("lanza un agente para X y revisa el estado de los tests", vec![Action, Read]),
        // The same without a mark: what is ordered of agents ends where the next order starts.
        ("mata todos los agentes y dime si tengo la última versión compilada", vec![Action, Reply]),
        ("cierra el agente de nube4-bot y crea el proyecto notas", vec![Action, Action]),
        ("haz commit y lanza un agente en nube4-bot", vec![Action, Action]),
        ("arregla el login y deja los tests como están", vec![Action]),
        ("cierra el agente viejo de nube4-bot y deja el nuevo", vec![Action]),
        ("mata el agente de nube4-bot y deja solo el que está trabajando", vec![Action]),
        ("crea un script que borre las ramas y mata los procesos", vec![Action]),
        ("pregúntale al de nube4-bot cómo va y qué falta", vec![Action]),
    ] {
        let steps = decompose_request(request);
        assert_eq!(steps.iter().map(|step| step.kind).collect::<Vec<_>>(), kinds, "{request} -> {steps:?}");
    }

    // So the second agent is still to do after the first one.
    let first = Call { tool: "dispatch_mission".into(), args: json!({"repo": "C:/hack/nube4-bot", "task": "mejoras"}) };
    let left = PlanTracker::from_request("¿puedes crear un agente en nube4-bot y otro en nube4-notas?").after_ask_steps(&first, &[]);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].label().ends_with("(van 1 de 2; falta: nube4-notas)"), "{}", left[0].label());
}

/// The model may start with the second order: what is left is the other one, not the one it already did.
#[test]
fn a_launch_attends_the_step_that_asks_for_it_whatever_the_order() {
    use super::backlog::PlanTracker;
    let launch = |task: &str| Call { tool: "start_agent".into(), args: json!({"program": "claude", "folder": "C:/work/app-web", "task": task}) };
    for (request, call, left) in [
        ("haz commit y lanza un agente en app-web", launch("propón mejoras"), "haz commit"),
        ("haz commit y lanza un agente en app-web", call("commit_changes", ""), "lanza un agente en app-web"),
        // An agent is also a way to do the first one, and then its brief says so.
        ("arregla el login y lanza un agente para los tests", launch("arregla el login de la app"), "lanza un agente para los tests"),
        ("arregla el login y lanza un agente para los tests", launch("escribe los tests que faltan"), "arregla el login"),
    ] {
        let steps = PlanTracker::from_request(request).after_ask_steps(&call, &[]);
        assert_eq!(steps.iter().map(|step| step.label()).collect::<Vec<_>>(), [left], "{request}");
    }
}

#[test]
fn independent_after_expiry_drops_actions_but_preserves_consultations() {
    let refused = [("dispatch_mission".to_owned(), "fuera de las raíces".to_owned())];
    let backlog = Backlog::after_ask(
        "lanza un agente para eso, pero solo UNA CONSULTA, cuánto texto cabe?",
        None,
        &asking(),
        &[call("start_agent", "otra tarea")],
        &refused,
        &[],
    ).unwrap();
    let (independent, dropped_note) = backlog.independent_after_expiry();
    let note = dropped_note.expect("dropped queued/refused actions must be noted");
    assert!(note.contains("start_agent") && note.contains("dispatch_mission"), "{note}");
    let independent = independent.expect("independent consultation must survive expiry");
    assert!(!independent.has_calls() && independent.refused.is_empty() && independent.has_steps());
    assert!(independent.pending_labels()[0].contains("cuánto texto cabe"), "{:?}", independent.pending_labels());
}

#[test]
fn pasted_hackathon_requirements_with_summarize_lead_in_never_invents_tasks() {
    use super::backlog::{decompose_request, split_chained_request, PlanTracker};

    let pasted_single_line = concat!(
        "aqui tienes toda la data, resumemelo super cortito: ",
        "JetBrains Hackathon 2026. ",
        "You may use more than one JetBrains tool, and you may use other editors alongside them. ",
        "Note: For Category 3, Rider is highly recommended for Unity and Unreal workflows. ",
        "Example prompt: 'What pick/ban tendencies repeat most often for this opponent?' ",
        "First build a working prototype, then record a 3-minute demo video. ",
        "After that, publish your repository. Finally, judges announce winners on May 1. ",
        "What to Submit: a public GitHub repo and a short video explaining your solution."
    );
    let pasted_multiline = concat!(
        "aqui tienes toda la data, resumemelo super cortito:\n\n",
        "# Hackathon Rules\n",
        "You may use more than one JetBrains tool, and you may use other editors alongside them.\n",
        "Note: For Category 3, Rider is highly recommended.\n",
        "Example: 'What pick/ban tendencies repeat most often for this opponent?'\n",
        "Build your app, then submit a demo video. Finally, winners are announced.\n\n",
        "What to Submit\n",
        "- Public repository\n",
        "- Demo video\n",
        "Explain how your tool helps developers."
    );

    for request in [pasted_single_line, pasted_multiline] {
        assert_eq!(split_chained_request(request).len(), 1, "{request}");
        assert_eq!(decompose_request(request).len(), 1, "{request}");
        assert!(PlanTracker::from_request(request).is_empty(), "{request}");
    }
}

#[test]
fn pasted_material_variants_stay_single_step_while_chained_lead_in_still_splits_only_instruction() {
    use super::backlog::{decompose_request, split_chained_request, PlanTracker, StepKind};

    let no_colon_lead_in = concat!(
        "aqui tienes toda la data, resumemelo super cortito\n\n",
        "You may use more than one JetBrains tool, and you may use other editors alongside them.\n",
        "Note: For Category 3, Rider is highly recommended.\n",
        "First build a plugin, then submit a demo video.\n",
        "What to Submit?"
    );
    let trailing_instruction = concat!(
        "You may use more than one JetBrains tool, and you may use other editors alongside them.\n",
        "Note: For Category 3, Rider is highly recommended.\n",
        "First build a plugin, then submit a demo video.\n",
        "What to Submit?\n\n",
        "resumemelo super cortito"
    );
    let bare_pasted_doc = concat!(
        "# JetBrains Hackathon\n\n",
        "You may use more than one JetBrains tool, and you may use other editors alongside them.\n",
        "Note: For Category 3, Rider is highly recommended.\n",
        "First build your app, then submit a demo video. Finally, judges pick winners.\n\n",
        "What to Submit\n",
        "- Public GitHub repository\n",
        "- 3-minute demo video"
    );
    let translate_short_snippet = "traduce esto al español: Open the app, then click Save. What happens next?";
    let agent_with_pasted_spec = concat!(
        "crea un agente para implementar estos requisitos:\n",
        "1. Build a plugin.\n",
        "2. Run tests, then deploy.\n",
        "Note: Rider is recommended. What to Submit?"
    );
    let log_analysis = concat!(
        "analiza este log:\n",
        "INFO starting service\n",
        "WARN retrying connection, then falling back to secondary\n",
        "ERROR process exited with code 1. What caused this?"
    );

    for request in [
        no_colon_lead_in,
        trailing_instruction,
        bare_pasted_doc,
        translate_short_snippet,
        agent_with_pasted_spec,
        log_analysis,
    ] {
        assert_eq!(split_chained_request(request).len(), 1, "should stay 1 chunk: {request}");
        assert_eq!(decompose_request(request).len(), 1, "should stay 1 step: {request}");
        assert!(PlanTracker::from_request(request).is_empty(), "tracker must be empty: {request}");
    }

    // Chained instruction WITH attached pasted material splits ONLY the instruction, never the material.
    let chained_with_material = concat!(
        "lee estos requisitos y luego crea un agente para la categoría 1:\n\n",
        "You may use more than one JetBrains tool, and you may use other editors alongside them.\n",
        "Note: For Category 3, Rider is highly recommended.\n",
        "First build your app, then submit a demo video. Finally, winners get prizes.\n",
        "What to Submit?"
    );
    let steps = decompose_request(chained_with_material);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!((steps[0].kind, steps[1].kind), (StepKind::Read, StepKind::Action), "{steps:?}");
    assert!(steps[0].text.contains("lee estos requisitos"), "{steps:?}");
    assert!(steps[1].text.contains("crea un agente para la categoría 1"), "{steps:?}");
}

#[test]
fn compound_splitter_uses_next_clause_respects_single_quotes_and_ignores_declarative_prose() {
    use super::backlog::{decompose_request, split_chained_request, PlanTracker, StepKind};

    // Declarative context before a question or read is never an Action step.
    for single in [
        "Tengo un error en producción. ¿Qué significa este código?",
        "Ayer actualicé Node. ¿Cómo veo qué versión tengo?",
        "You may use more than one JetBrains tool, and you may use other editors alongside them. What to Submit?",
        "crea un agente con la tarea 'lee esto, luego corrige aquello'",
        "crea un agente que ignore 'Why don't we use Rider?' en el log",
        "crea un agente que ignore \"¿qué?\" en el reporte",
        "crea un agente con ```\nfirst do A, then do B. Why?\n``` como ejemplo",
    ] {
        assert_eq!(split_chained_request(single).len(), 1, "{single}");
        assert_eq!(decompose_request(single).len(), 1, "{single}");
        assert!(PlanTracker::from_request(single).is_empty(), "{single}");
    }

    // Multi-sentence agent brief before a real consultation splits ONLY at the consultation, not earlier sentences.
    let brief_then_question = "crea un agente para esto. No uses mocks. Por cierto, ¿cuánto tarda?";
    let steps = decompose_request(brief_then_question);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!((steps[0].kind, steps[1].kind), (StepKind::Action, StepKind::Reply), "{steps:?}");
    assert!(steps[0].text.contains("No uses mocks"), "{steps:?}");
    assert!(steps[1].text.contains("cuánto tarda"), "{steps:?}");
}

#[test]
fn genuine_chained_requests_with_colons_or_newlines_continue_splitting() {
    use super::backlog::{decompose_request, split_chained_request};

    assert_eq!(
        split_chained_request("haz lo siguiente: elimina esto, luego haz esto, luego mergea esto, luego crea un agente"),
        ["haz lo siguiente: elimina esto", "haz esto", "mergea esto", "crea un agente"]
    );
    assert_eq!(
        split_chained_request("Nota: revisa el README y luego corre los tests"),
        ["Nota: revisa el README", "corre los tests"]
    );
    assert_eq!(
        split_chained_request(r"crea un agente en C:\Users\diego\repo, luego revisa los tests"),
        [r"crea un agente en C:\Users\diego\repo", "revisa los tests"]
    );
    assert_eq!(
        split_chained_request("revisa el error: TypeError undefined, luego corrige src/app.ts"),
        ["revisa el error: TypeError undefined", "corrige src/app.ts"]
    );
    assert_eq!(
        split_chained_request("explica este error: timeout, y luego crea un agente para arreglarlo"),
        ["explica este error: timeout", "crea un agente para arreglarlo"]
    );
    assert_eq!(
        split_chained_request("elimina el worktree viejo\nluego revisa el README\nluego corre los tests"),
        ["elimina el worktree viejo", "revisa el README", "corre los tests"]
    );
    assert_eq!(
        decompose_request("crea un agente para el bug\ny aparte qué opinas de usar SQLite?").len(),
        2
    );
    let numbered_after_colon = concat!(
        "haz lo siguiente:\n",
        "1. elimina el worktree viejo de auth\n",
        "2. actualiza la rama main desde origin\n",
        "3. mergea la rama feature/login\n",
        "4. crea un agente para correr los tests"
    );
    assert_eq!(
        split_chained_request(numbered_after_colon),
        [
            "elimina el worktree viejo de auth",
            "actualiza la rama main desde origin",
            "mergea la rama feature/login",
            "crea un agente para correr los tests",
        ]
    );
    assert_eq!(
        split_chained_request("lee esto:\nluego actualiza la doc\nluego corre los tests"),
        ["lee esto", "actualiza la doc", "corre los tests"]
    );
}

#[test]
fn only_a_nod_or_an_announcement_says_nothing_of_what_was_left() {
    for (answer, nothing) in [
        ("", true), ("Listo.", true), ("Ya quedó.", true), ("¡Hecho! Ya está todo.", true), ("Done.", true), ("Listo. Voy a lanzar los que faltan.", true), ("Lanzo los otros dos agentes.", true),
        ("Listo. Lancé solo el de app-web, como pediste.", false), ("No lanzo los otros dos agentes.", false), ("No voy a lanzar los otros.", false), ("Ok, solo ese.", false),
    ] {
        assert_eq!(super::backlog::says_nothing(answer), nothing, "{answer}");
    }
}

#[test]
fn only_words_that_take_something_back_end_what_a_closed_question_left() {
    for (message, ends) in [
        ("solo el de app-web", true), ("olvida los otros", true), ("ya no los lances", true), ("nada más", true), ("no quiero los otros", true), ("only the first one", true),
        ("otra vez", false), ("mejor que revisen la seguridad", false), ("con opus", false), ("no sé, pregúntame de nuevo", false), ("vuelve a consultar lo que te pedí", false),
    ] {
        assert_eq!(super::backlog::narrows(message), ends, "{message}");
    }
}
