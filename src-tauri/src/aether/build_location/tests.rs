use super::*;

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
