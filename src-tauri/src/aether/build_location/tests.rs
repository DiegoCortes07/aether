use super::*;

#[test]
fn default_cloud_is_only_for_an_order_with_an_unspecified_destination() {
    for order in ["Compila el proyecto", "Integra ambas ramas en main y compila", "pnpm build"] {
        assert_eq!(route(order, || true), Destination::Cloud, "{order}");
        assert_eq!(route(order, || false), Destination::Ask, "{order}");
    }
    for text in ["¿compilo?", "compila en el PC o en la VM", "no compiles", "git switch build", "Mira las ramas"] {
        assert_eq!(route(text, || panic!("not an order: {text}")), classify(text));
    }
    for (choice, destination) in [("1", Destination::Local), ("2", Destination::Cloud)] {
        let options = CHOICE_OPTIONS.map(str::to_owned);
        let order = "Integra ramas alfa y beta en main y compila";
        let request = complete_choice(order, choice, &options).unwrap();
        assert_eq!(super::super::questionnaire::asked_for(&request), order);
        assert_eq!(route(&request, || panic!("user already chose")), destination);
    }
}

/// «En la nube» says where, for an order that asked for a build and named no place.
#[test]
fn a_place_alone_answers_an_order_that_asked_for_a_build() {
    use crate::aether::questionnaire::{BETWEEN, DECIDED};
    let with = |order: &str, answer: &str| classify_request(&format!("{order}{DECIDED}- Respuesta{BETWEEN}{answer}"));
    let order = "Integra alfa y beta en main y compila";
    for (answer, place) in [
        ("sí, en la nube", Destination::Cloud), ("si en la nube", Destination::Cloud), ("En la nube", Destination::Cloud), ("sí, y compila en la nube", Destination::Cloud),
        ("mejor en mi PC", Destination::Local), ("en este pc", Destination::Local), ("sí", Destination::Ask), ("sí, en main", Destination::Ask),
    ] {
        assert_eq!(with(order, answer), place, "{answer}");
    }
    assert_eq!(with("Lanza un agente que revise el README", "sí, en la nube"), Destination::NotBuild, "nobody asked for a build");
    // The place the order named stays until they name another.
    assert_eq!(with("Integra alfa en main y compila en la nube", "sí, en main"), Destination::Cloud);
    for (answer, place) in [
        ("no, compila en mi PC", Destination::Local), ("sí, compila en la nube", Destination::Cloud), ("sin compilar", Destination::NotBuild),
        ("mejor sin compilar", Destination::NotBuild), ("no la compiles", Destination::NotBuild), ("no hace falta compilar", Destination::NotBuild), ("sí, sin la compilación", Destination::NotBuild),
    ] {
        for order in ["Integra alfa en main y compila en la nube", "Integra alfa en main y compila en mi PC"] { assert_eq!(with(order, answer), place, "{order}: {answer}"); }
    }
    assert_eq!(with("Integra alfa en main sin compilar", "en la nube"), Destination::Ask);
}

/// A «no» is about the build only in its own part of the sentence, however many words come between.
#[test]
fn an_answer_takes_the_build_back_only_when_it_says_so() {
    use crate::aether::questionnaire::{BETWEEN, DECIDED};
    let with = |answer: &str| classify_request(&format!("Integra alfa en main y compila en la nube{DECIDED}- Respuesta{BETWEEN}{answer}"));
    for answer in ["sí, pero no hace falta que compiles", "si pero no es necesario que la compiles", "sí, pero no quiero que lo compiles", "sí, pero no hagas push ni compiles", "sí, pero nada de compilar",
        "sí, sin hacer la compilación", "sí, pero olvida la compilación", "sí, pero la compilación no", "la compilacion no hace falta", "yes, but skip the build", "yes, but don't push or build"]
    {
        assert_eq!(with(answer), Destination::NotBuild, "{answer}");
    }
    for answer in ["sí, y no olvides compilar", "dale y no te olvides de compilar", "no importa, compila", "no sé, compila donde quieras", "no hagas push y compila", "sí, pero no hagas push", "sin prisa, compila",
        "compila, no preguntes más", "sí, pero no lo subas sin compilar", "sí, pero no borres nada hasta compilar"]
    {
        assert_eq!(with(answer), Destination::Cloud, "{answer}");
    }
}

#[test]
fn the_quotes_around_a_branch_do_not_make_a_quotation_of_the_order() {
    for order in ["Integra «aether/uno-a1b2c3» en main y compila en la nube", "Integra `feature/ui` y \"aether/dos-a1b2c3\" en main y compila en la nube"] {
        assert_eq!(classify(order), Destination::Cloud, "{order}");
    }
    for text in ["«compila en la nube»", "Dile al agente «compila en la nube»", "¿Integra «aether/uno-a1b2c3» y compila en la nube?", "¿integra #a1b2c3 y compila en la nube?"] {
        assert_eq!(classify(text), Destination::Ask, "{text}");
    }
}

#[test]
fn only_an_unquoted_unhedged_explicit_destination_selects_a_machine() {
    assert_eq!(classify("compila localmente en mi PC"), Destination::Local);
    assert_eq!(classify("lleva a compilar a la máquina virtual en la nube"), Destination::Cloud);
    assert_eq!(classify("compila en la nube y trae los resultados a mi PC"), Destination::Cloud);
    assert_eq!(classify("compila en la VM para mi PC"), Destination::Cloud);
    assert_eq!(classify("compila en el PC o en la VM"), Destination::Ask);
    assert_eq!(classify("no compiles aquí"), Destination::Ask);
    for prompt in ["¿compilo en la nube?", "'compilar en local'", "quizás compilar local", "compila"] {
        assert_eq!(classify(prompt), Destination::Ask, "{prompt}");
    }
    assert_eq!(classify("muestra el README"), Destination::NotBuild);
}

#[test]
fn tool_destination_gate_never_converts_a_question_into_a_build() {
    assert!(blocks_tool(Destination::Ask, "project_process"));
    assert!(blocks_tool(Destination::Ask, "cloud_machine"));
    assert!(!blocks_tool(Destination::Local, "project_process"));
    assert!(!blocks_tool(Destination::Cloud, "cloud_machine"));
    assert!(!blocks_tool(Destination::Ask, "read_file"));
}

#[test]
fn an_unspecified_build_gets_a_choice_but_explanations_and_quotes_do_not() {
    for prompt in ["compila el proyecto", "build this project", "compilarlo", "compilo", "quiero que compiles", "haz una compilación", "pnpm build"] {
        assert!(needs_choice(prompt), "{prompt}");
    }
    for prompt in ["no compiles", "compila localmente", "llévalo a compilar a la máquina virtual", "explícame cómo compilar", "'compila el proyecto'", "¿puedes compilarlo?", "¿compila en la nube?", "corrige la compilación de la nube", "build log: failed", "Cancelar (no compilar)"] {
        assert!(!needs_choice(prompt), "{prompt}");
    }
    assert_eq!(classify("Compila en mi PC"), Destination::Local);
    for other in ["git switch build", "lee el archivo build.rs", "lanza un agente para revisar el build", "muestra el build anterior"] {
        assert!(!needs_choice(other), "{other}");
    }
    assert_eq!(classify("Cancelar (no compilar)"), Destination::NotBuild);
    assert_eq!(CHOICE_OPTIONS, ["Compila en mi PC", "Compila en la nube (VM)", "Cancelar (no compilar)"]);
    let offered = CHOICE_OPTIONS.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(is_cancel_choice("Cancelar (no compilar)", &offered));
    assert!(!is_cancel_choice("Compila en mi PC", &offered));
    for prompt in ["compilarlo", "compilo", "compila localmente"] { assert!(needs_choice(prompt) || classify(prompt) == Destination::Local, "{prompt}"); }
    assert!(HANDOFF.contains("return to Aether") && HANDOFF.contains("do not build"));
}

#[test]
fn only_actual_local_build_recipes_are_gated_as_build_actions() {
    for command in ["cargo build", "npm run build", "go build ./...", "dotnet build", "bun build", "pnpm build", "yarn run build"] {
        assert!(super::super::processes::is_build_command(command), "{command}");
    }
    for command in ["cargo test", "npm run lint", "git status", "cargo build-info", "make test"] {
        assert!(!super::super::processes::is_build_command(command), "{command}");
    }
}

#[test]
fn cloud_delivery_with_conditional_repair_and_pc_recipient_classifies_as_cloud() {
    for prompt in [
        "mergea las 3 ramas en main, compila en la nube para Windows y Linux, si hay un error que Claude lo arregle y deja los binarios en mi PC",
        "integra las ramas en main y manda a la VM para compilar; si falla algun test o hay conflicto que Codex lo corrija",
        "compila en la VM y si ocurre un error que un agente lo arregle y quiero recibir el compilado en mi PC",
        "mergea las 3 ramas en main, mandalas a la nube, si hay conflictos o errores que Claude los arregle y compila para Windows y Linux",
        "compila en la VM y corrige si hay un fallo con Codex",
        "compila en la nube y corrige cualquier error con Claude",
        "compila en la nube y deja el commit verificado en mi main local",
        "mergea las ramas en main y mandalo a la VM para validar y entregar los binarios en mi PC",
        "build on the VM and if tests fail let Claude fix the error and deliver binaries on my PC",
    ] {
        assert_eq!(classify(prompt), Destination::Cloud, "{prompt}");
        assert!(!needs_choice(prompt), "should not reopen picker: {prompt}");
        assert!(!blocks_tool(classify(prompt), "cloud_machine"), "{prompt}");
        assert!(blocks_tool(classify(prompt), "project_process"), "{prompt}");
    }
}

#[test]
fn hedging_destination_fallbacks_and_standalone_repair_prompts_still_block_builds() {
    for prompt in [
        "corrige la compilación de la nube",
        "por favor corrige la compilación de la nube",
        "arregla el fallo del build en la nube",
        "fix the build error on the VM",
        "si falla la nube, recompila en local",
        "recompila en local si falla la nube",
        "si hay un error al compilar en la VM que Claude lo arregle",
        "compila en la nube si quieres",
        "compila en la nube si puedes",
        "compila en la nube; hubo un error antes",
        "compila en la VM o en mi PC",
        "compila en la VM y deja los binarios o compila en mi PC",
        "compila en local o en la nube",
        "¿mergea y compila en la VM si falla?",
        "no compiles en la VM, arregla el error",
    ] {
        assert_eq!(classify(prompt), Destination::Ask, "{prompt}");
        assert!(blocks_tool(classify(prompt), "cloud_machine"), "{prompt}");
    }
}

#[test]
fn repair_checks_never_override_a_build_restriction_or_destination() {
    for text in ["arreglalo sin compilar", "no compiles, arregla el error", "arregla el error y compila",
        "arregla el build de la nube", "fix it on the VM", "arregla el error y no hagas build", "no arregles el error"] {
        assert!(!checks_repair(text), "{text}");
    }
}
