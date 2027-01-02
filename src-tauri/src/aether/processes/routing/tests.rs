use super::{bare_agent_request, direct_tool, only_for_agents, requires_agent, routine_hint, stop_mismatch, stop_mismatch_for, vm_stop, vm_stop_for};

#[test]
fn sending_an_agent_is_not_sending_something_to_an_agent() {
    for request in [
        "envia un agente con la siguiente mision; arregla el chat",
        "puedes enviar otro agente, encargado solo de probar aether, usando todos los proveedores de cli",
        "Mándame un agente para probarlo",
        "Send another agent to check the parser",
    ] {
        assert!(only_for_agents(request), "{request}");
    }
    for request in [
        "envía al agente este mensaje", "manda a un agente el informe", "send an agent a message",
        "envía esto a la nube", "no envíes otro agente", "¿Puedo enviar un agente?",
    ] {
        assert!(!requires_agent(request), "{request}");
    }
}

#[test]
fn common_operational_repairs_stay_on_the_operation_route() {
    assert_eq!(direct_tool("Instálame jq"), Some("run_operation"));
    assert_eq!(routine_hint("Corrige el fallo del comando"), Some("run_operation"));
    assert_eq!(routine_hint("Fix the failed command"), Some("run_operation"));
    // An application failure alone says nothing about the size of the code repair.
    for request in ["Arregla el fallo del parser", "corrige el error en user_service.py y auth_service.py", "Repair the parser failure"] {
        assert_eq!(routine_hint(request), None, "{request}");
        assert!(!requires_agent(request), "allow the model to assess the scope: {request}");
    }
}

#[test]
fn explicit_agent_and_mission_requests_are_not_routine_operations() {
    assert!(requires_agent("Crea un agente para revisar esto"));
    assert!(requires_agent("Despacha una misión para desarrollar esta función"));
    assert_eq!(direct_tool("Crea un agente para revisar esto"), None);
    assert_eq!(routine_hint("Despacha una misión para desarrollar esta función"), None);
    assert!(requires_agent("¿Puedes crear un agente para ver por qué no funciona «test»?"));
    assert!(requires_agent("Can you start an agent to check the version?"));
    assert_eq!(routine_hint("Instala la herramienta y crea un agente para revisar el proyecto"), None);
    assert_eq!(routine_hint("Compila el proyecto con un agente nuevo"), None);
    assert!(requires_agent("Pídele a Codex que levante el servidor"));
    assert!(requires_agent("Compila el proyecto con un agente nuevo"));
    assert!(!requires_agent("No compiles el proyecto con un agente nuevo"));
    assert!(!requires_agent("¿Cómo compilo el proyecto con un agente nuevo?"));
    assert!(!requires_agent("Compila el proyecto y no crees un agente"));
}

#[test]
fn mission_routing_needs_a_positive_directive_and_never_guesses_by_size() {
    for mention in [
        "¿Qué hace un agente para revisar esto?",
        "No crees un agente para revisar esto",
        "La documentación explica cómo crear un agente",
    ] {
        assert!(!requires_agent(mention), "unexpected mission route for: {mention}");
    }
    for large in ["Implementa un sistema completo desde cero", "Refactoriza todo el proyecto", "Develop a complete application from scratch"] {
        assert!(!requires_agent(large), "how much it is does not say who does it: {large}");
    }
    assert!(requires_agent("Please start a mission to develop the complete application from scratch"));
    assert!(!requires_agent("Implementa una función pequeña"));
    assert!(!requires_agent("Build the entire project on this PC"));
    assert!(!requires_agent("Implementa una función pequeña desde cero"));
}

#[test]
fn several_agents_are_asked_for_like_one() {
    for order in ["Lanza tres agentes para revisar esto", "lanza 3 agentes", "Crea varios agentes nuevos", "Usa un par de agentes para esto",
        "Quiero que lances dos agentes", "Launch two agents to check this", "start a couple of agents"] {
        assert!(requires_agent(order), "{order}");
    }
    for other in ["Lanza tres veces las pruebas", "Crea 3 archivos", "¿Cuántos agentes hay?", "No lances tres agentes"] {
        assert!(!requires_agent(other), "{other}");
    }
}

#[test]
fn only_the_work_of_the_agent_waits_for_it() {
    for agents in ["Crea un agente para comprobar la versión", "Lanza tres agentes para revisar el menú", "Pídele a Codex que levante el servidor",
        "Crea un agente que arregle el parser, luego corra las pruebas y luego haga commit",
        "Lanza dos agentes:\n1. Corrige el parser\n2. Corrige el menú"] {
        assert!(only_for_agents(agents), "{agents}");
    }
    for mixed in ["Lanza tres agentes para revisar el menú y luego compila aquí", "Crea un agente para el parser, después sube la rama",
        "Lanza dos agentes para el menú, integra sus cambios en develop y compila", "Compila el proyecto"] {
        assert!(!only_for_agents(mixed), "{mixed}");
    }
}

#[test]
fn existing_direct_routes_remain_available() {
    assert_eq!(direct_tool("git status"), Some("git_status o git"));
    assert_eq!(direct_tool("git push"), Some("publish_branches"));
    assert_eq!(routine_hint("compila"), Some("project_process solo para el PC o cloud_machine para la VM; pregunta primero si falta el destino"));
}

#[test]
fn polite_and_natural_spanish_delegation_phrasings_route_to_agents_even_with_compound_payload() {
    for req in [
        "pido un agente para arreglar el chat",
        "Te pido un agente para revisar el rendimiento",
        "Quiero un agente para arreglar el login y agrega pruebas unitarias",
        "Necesito un agente para investigar el parser y prueba los casos borde",
        "Dame un agente para refactorizar el carrito",
        "Pon un agente para revisar los logs",
        "Por favor, créame un agente que revise el backend y implementa la corrección",
        "I need an agent to fix the parser and add tests",
    ] {
        assert!(requires_agent(req), "requires_agent: {req}");
        assert!(only_for_agents(req), "only_for_agents: {req}");
    }
    for bare in ["pido un agente", "quiero un agente", "necesito un agente", "dame un agente", "por favor, créame un agente"] {
        assert!(bare_agent_request(bare), "bare_agent_request: {bare}");
    }
    assert!(!requires_agent("¿Necesito un agente para esto?"));
    assert!(!requires_agent("No quiero un agente para esto"));
}

#[test]
fn vm_stop_and_stop_mismatch_catch_polite_and_outbound_dispatch_phrasings_without_blocking_local() {
    // Explicit cloud/VM wording is always blocked from local stop_agent, even without active cloud context.
    for explicit_cloud in [
        "Por favor, mata al agente que enviaste a la nube",
        "Oye, cancela el envío que está corriendo en la nube",
        "¿Puedes detener el trabajo en la VM?",
        "Mata al agente de la nube, no el local",
    ] {
        assert!(vm_stop(explicit_cloud), "vm_stop: {explicit_cloud}");
        assert!(vm_stop_for(explicit_cloud, false), "vm_stop_for(false): {explicit_cloud}");
        assert!(stop_mismatch(explicit_cloud, true).is_some(), "stop_mismatch(local=true): {explicit_cloud}");
        assert!(stop_mismatch_for(explicit_cloud, false, true).is_none(), "stop_mismatch_for(local=false): {explicit_cloud}");
    }
    // Generic outbound phrasing without cloud/VM words is gated on active cloud context so local stops still work.
    for outbound in [
        "mata al agente que estas intentando enviar",
        "Por favor, mata al agente que enviaste",
        "Cancela al agente que mandaste",
    ] {
        assert!(vm_stop_for(outbound, true), "vm_stop_for(cloud=true): {outbound}");
        assert!(!vm_stop_for(outbound, false), "vm_stop_for(cloud=false): {outbound}");
        assert!(stop_mismatch_for(outbound, true, true).is_some(), "must refuse local stop when cloud is active: {outbound}");
        assert!(stop_mismatch_for(outbound, true, false).is_none(), "must allow local stop when no cloud context exists: {outbound}");
    }
    for local_req in [
        "Cierra el agente t-gs1",
        "Mata al agente t-gs1",
        "Detén el agente local",
        "Para el agente en este PC",
    ] {
        assert!(!vm_stop(local_req), "must not hijack local stop: {local_req}");
        assert!(stop_mismatch_for(local_req, true, true).is_none(), "must allow local stop: {local_req}");
    }
    assert!(stop_mismatch("Por favor, ya maté al agente.", true).is_some());
    assert!(stop_mismatch("Oye, mate al agente ya.", true).is_some());
}
