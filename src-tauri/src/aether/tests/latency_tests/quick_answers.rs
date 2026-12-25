use super::*;

#[test]
fn every_standalone_greeting_is_answered_by_the_configured_model() {
    let phrases = ["hola", "hola aether", "buenas", "buenos dias", "BUENOS DÍAS", "buenas tardes", "buenas noches", "gracias", "muchas gracias"];
    let replies: Vec<String> = phrases.iter().map(|phrase| format!(r#"{{"say":"respuesta del modelo: {phrase}"}}"#)).collect();
    let scripted: Vec<&str> = replies.iter().map(String::as_str).collect();
    let r = rig(&scripted, none());
    r.aether.set_prefetch(true);

    for (i, phrase) in phrases.iter().enumerate() {
        let reply = r.aether.say(phrase).unwrap().reply;
        assert_eq!(&reply, &format!("respuesta del modelo: {phrase}"));
        assert_eq!(r.aether.history().last().unwrap().text, reply);
        let prompts = r.prompts();
        assert_eq!(prompts.len(), i + 1);
        assert!(prompts[i].contains(phrase) && !prompts[i].contains("## Agents and sessions"));
    }
}

#[test]
fn a_repo_question_uses_the_guarded_readme_intro_and_records_its_source() {
    let r = rig(&[r#"{"say":"Según el README, el proyecto coordina sensores de campo."}"#], none());
    std::fs::write(r.folder.join("README.md"), "# Bruma\n\nBruma coordina sensores de campo y publica reportes para sus operadores.\n\n## Instalación\nNo repetir esta sección.\n").unwrap();
    r.memory.aether_add_root(&r.folder.to_string_lossy(), 1).unwrap();
    r.aether.set_prefetch(true);

    let reply = r.aether.say("¿Qué hace este repositorio?").unwrap().reply;

    assert!(reply.starts_with("Según el README"), "the model must attribute its answer to the README: {reply}");
    assert!(reply.contains("Lectura de archivos"), "the guarded read must be cited: {reply}");
    assert!(!reply.contains("No repetir esta sección"), "do not present setup instructions as the introduction: {reply}");
    assert_eq!(r.prompts().len(), 1, "a grounded answer must use the configured model");
    assert!(r.prompts()[0].contains("\"source\":\"README.md\"") && r.prompts()[0].contains("Bruma coordina sensores de campo"), "the model must receive the source and guarded README evidence");
    assert!(!r.prompts()[0].contains("No repetir esta sección"), "setup text must not enter the compact evidence");
}

#[test]
fn an_exact_person_name_with_local_evidence_answers_but_an_unknown_name_falls_through() {
    let r = rig(&[r#"{"say":"Inés participa en las pruebas de campo."}"#], none());
    std::fs::write(r.folder.join("README.md"), "# Bruma\n\n- Inés Lagos coordina las pruebas de campo y valida los sensores.\n").unwrap();
    r.memory.aether_add_root(&r.folder.to_string_lossy(), 1).unwrap();
    r.aether.set_prefetch(true);

    let known = r.aether.say("¿Quién es Inés Lagos?").unwrap().reply;
    assert!(known.contains("Inés participa en las pruebas de campo."), "{known}");
    assert!(known.contains("Lectura de archivos"), "{known}");
    assert_eq!(r.prompts().len(), 1, "known local evidence should use the configured model");
    assert!(r.prompts()[0].contains("Inés Lagos coordina las pruebas de campo"), "the model must receive guarded README evidence");

    let unknown = r.aether.say("¿Quién es Jane Goodall?").unwrap().reply;
    assert!(unknown.contains("consulta pública a Exa") && unknown.contains("Quién es Jane Goodall"), "{unknown}");
    assert_eq!(r.prompts().len(), 1, "the public unknown keeps its existing consent route");
}

#[test]
fn greeting_prefix_does_not_swallow_a_following_task() {
    let r = rig(&[r#"{"say":"provider answer"}"#], none());
    r.aether.set_prefetch(true);

    let reply = r.aether.say("hola, revisa los errores del proyecto").unwrap().reply;

    assert_eq!(reply, "provider answer");
    assert_eq!(r.prompts().len(), 1, "a task after a greeting still goes through the ordinary route");
}
