use super::{direct_tool, requires_agent, routine_hint};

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
fn mission_routing_needs_a_positive_directive_or_clear_large_scope() {
    for mention in [
        "¿Qué hace un agente para revisar esto?",
        "No crees un agente para revisar esto",
        "La documentación explica cómo crear un agente",
    ] {
        assert!(!requires_agent(mention), "unexpected mission route for: {mention}");
    }
    assert!(requires_agent("Implementa un sistema completo desde cero"));
    assert!(requires_agent("Please start a mission to develop the complete application from scratch"));
    assert!(!requires_agent("Implementa una función pequeña"));
    assert!(!requires_agent("Build the entire project on this PC"));
    assert!(!requires_agent("Implementa una función pequeña desde cero"));
}

#[test]
fn existing_direct_routes_remain_available() {
    assert_eq!(direct_tool("git status"), Some("git_status o git"));
    assert_eq!(direct_tool("git push"), Some("publish_branches"));
    assert_eq!(routine_hint("compila"), Some("project_process solo para el PC o cloud_machine para la VM; pregunta primero si falta el destino"));
}
