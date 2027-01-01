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
fn cloud_guide_uses_the_cloud_adapter_without_repeated_permission_or_legacy_main_fallback() {
    let guide = cloud_guide::GUIDE;
    assert!(guide.contains("cloud_integration"));
    assert!(guide.contains("worktrees_integrate_apply"));
    assert!(guide.contains("DEVELOP"));
    assert!(guide.contains("never"));
    assert!(guide.contains("no per-command confirmation") && guide.contains("Respect project and provider restrictions"));
    assert!(!guide.contains("dispatch needs its own approval"));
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

#[test]
fn vm_cloud_delivery_prompts_do_not_inject_conflicting_github_cloud_integration_guide() {
    for vm_prompt in [
        "Mergea las 3 ramas de los agentes en main y mándalas a la nube para compilar en Windows y Linux",
        "Mergea las ramas en main, compila en la VM y si hay un error que Claude lo arregle y déjame los binarios en mi PC",
        "Send the 3 agent branches to the cloud VM, merge into main, build Windows and Linux, and have Claude fix any error",
        "Sube las ramas a la máquina virtual para que compilen en Windows y Linux y queden en main",
        "Compila en Google Cloud las ramas de los agentes y deja el commit verificado en main",
        "Mergea las ramas en develop y compila en la VM para Windows y Linux",
    ] {
        assert!(
            cloud_guide::prompt_for(vm_prompt).is_empty(),
            "VM delivery prompt must not trigger GitHub cloud_integration guide: {vm_prompt}"
        );
        assert!(
            super::compute::auto::guide::named(vm_prompt),
            "VM delivery prompt must still route to cloud_machine: {vm_prompt}"
        );
    }

    // Explicit GitHub Cloud Integration requests still receive the GitHub guide.
    for github_prompt in [
        "Activa cloud integration en este proyecto",
        "enable cloud for this project",
        "Crea .aether/cloud.json",
        "Usa GitHub Actions en la nube para validar el lote",
        "Abre un PR de DEVELOP a main en la nube",
    ] {
        assert!(
            !cloud_guide::prompt_for(github_prompt).is_empty(),
            "explicit GitHub cloud prompt must still trigger cloud_guide: {github_prompt}"
        );
    }
}
