use super::cloud_guide;

#[test]
fn every_cloud_example_gets_the_dynamic_chat_adapter_and_unrelated_chat_does_not() {
    let examples = [
        "Activa la validación externa para este proyecto",
        "Cuando terminen todos los agentes, envía sus ramas a integración",
        "Sube las ramas terminadas y encárgate de que compilen",
        "Que Dots corrija los errores y Duet revise los cambios",
        "¿Qué proyectos están esperando compilación?",
        "Avísame cuando DEVELOP esté listo",
        "Descarga la última compilación verificada",
        "Integra DEVELOP en main",
        "Entrega el candidato verificado en develop",
        "Deliver the verified candidate to develop",
        "enable external validation for this project",
        "wait for every agent and queue their branches",
        "publish completed branches and make sure they build",
        "have Dots fix the errors and Duet review the changes",
        "which projects are waiting for a build?",
        "notify me when DEVELOP is ready",
        "download the latest verified build",
        "integrate DEVELOP into main",
    ];
    for example in examples {
        assert!(!cloud_guide::prompt_for(example).is_empty(), "missing Cloud guide for {example}");
    }
    assert!(cloud_guide::prompt_for("Explain how Rust ownership works").is_empty());
    assert!(cloud_guide::prompt_for("Build a Rust project and run its tests").is_empty());
    assert!(cloud_guide::prompt_for("Develop a language server").is_empty());
    assert!(!cloud_guide::prompt_for("Reintenta la validación del lote").is_empty());
}

#[test]
fn cloud_guide_uses_only_the_confirmed_cloud_adapter_and_forbids_legacy_main_fallback() {
    let guide = cloud_guide::GUIDE;
    assert!(guide.contains("cloud_integration"));
    assert!(guide.contains("worktrees_integrate_apply"));
    assert!(guide.contains("DEVELOP"));
    assert!(guide.contains("never"));
    assert!(guide.contains("confirmation"));
}

#[test]
fn native_catalog_adds_the_typed_cloud_schema_only_for_relevant_turns() {
    use serde_json::Value;
    let ordinary = super::native_tools::tools_for(false, "");
    assert!(!ordinary.iter().any(|tool| tool["name"] == "cloud_integration"));

    let contextual = super::native_tools::tools_for(false, cloud_guide::GUIDE);
    let cloud = contextual.iter().find(|tool| tool["name"] == "cloud_integration").expect("dynamic Cloud tool");
    assert_eq!(cloud["inputSchema"]["required"], serde_json::json!(["action"]));
    let actions = cloud["inputSchema"]["properties"]["action"]["enum"].as_array().unwrap();
    assert_eq!(actions.len(), 20);
    assert!(actions.iter().any(|value| value == "draft"));
    assert!(cloud_guide::prompt_for("Crea .aether/cloud.json").contains("draft"));
    assert!(actions.iter().any(|value| value == "main_pr"));
    assert_eq!(cloud["inputSchema"]["properties"]["branches"]["items"]["type"], Value::String("string".into()));
}
