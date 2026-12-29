//! Destination intent for builds. A destination mention is not an execution decision.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination { Local, Cloud, Ask, NotBuild }
pub(super) const QUESTION: &str = "¿Llevo la compilación a la nube? También puedes compilar en este PC solo esta vez o cancelar.";
pub(super) const CHOICE_OPTIONS: [&str; 3] = ["Compila en mi PC", "Compila en la nube (VM)", "Cancelar (no compilar)"];
pub(super) const HANDOFF: &str = "If a build is needed and the user has not chosen where, ask: «¿Llevo la compilación a la nube?» Offer this PC once, the VM or cancel. If you cannot ask here, ask the user to return to Aether. Until they choose, do not build. Always respect project policy and confirmation requirements.";

pub(super) fn classify(text: &str) -> Destination {
    let folded = super::investigation_intent::fold(text);
    let words: Vec<_> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    if has(&["cancelar", "cancela", "cancel", "nope"]) { return Destination::NotBuild; }
    let explicit_local = super::cloud_policy::intent(text) == Some(super::cloud_policy::Intent::Build);
    if !words.iter().copied().any(build_word) && !explicit_local {
        return Destination::NotBuild;
    }
    // Asking, quoting, or hedging about a build cannot authorize either machine.
    if non_action(text, &words) {
        return Destination::Ask;
    }
    let cloud = super::compute::auto::guide::named(text);
    // The PC can be the recipient rather than the builder ("en la VM para mi PC").
    let local = explicit_local || has(&["local", "localmente", "locally", "aqui", "here"])
        || words.iter().enumerate().any(|(i, word)| {
            if !matches!(*word, "pc" | "computadora" | "ordenador" | "equipo") { return false; }
            let before = &words[..i];
            let before = if matches!(before.last().copied(), Some("mi" | "el" | "este" | "my" | "this")) { &before[..i-1] } else { before };
            !matches!(before.last().copied(), Some("a" | "para" | "to" | "for"))
        });
    match (local, cloud) {
        (false, true) => Destination::Cloud,
        (true, false) => Destination::Local,
        _ => Destination::Ask,
    }
}

pub(super) fn blocks_tool(destination: Destination, tool: &str) -> bool {
    match tool {
        "project_process" | "run_command" => destination != Destination::Local,
        "cloud_machine" => destination != Destination::Cloud,
        _ => false,
    }
}

pub(super) fn is_cancel_choice(text: &str, options: &[String]) -> bool {
    options.len() == CHOICE_OPTIONS.len()
        && options.iter().map(String::as_str).eq(CHOICE_OPTIONS)
        && super::protocol::resolve_option_choice(text, options) == Some(2)
}

/// An actionable build request without a destination needs an explicit choice.
pub(super) fn needs_choice(text: &str) -> bool {
    let folded = super::investigation_intent::fold(text);
    let words: Vec<_> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if non_action(text, &words) || classify(text) != Destination::Ask { return false; }
    // Only intercept direct requests. A branch, file or agent task can also contain "build".
    if super::processes::is_build_command(text) { return true; }
    let mut request = words.as_slice();
    loop {
        request = match request {
            ["por", "favor", rest @ ..] | ["quiero" | "necesito", "que", rest @ ..] => rest,
            ["quiero" | "necesito" | "please" | "to" | "haz" | "ejecuta" | "un" | "una" | "el" | "la", rest @ ..] => rest,
            _ => break,
        };
    }
    request.first().copied().is_some_and(build_word)
}

fn non_action(text: &str, words: &[&str]) -> bool {
    text.contains(['?', '¿', '«', '»', '“', '”', '‘', '’', '"', '\'', '`'])
        || words.iter().any(|word| matches!(*word,
            "no" | "nunca" | "not" | "never" | "podria" | "podrias" | "puedo" | "puede" | "preguntar" |
            "preguntarme" | "quizas" | "si" | "como" | "explica" | "explicame" | "ayuda" |
            "corrige" | "arregla" | "error" | "fallo" | "failed" | "log" | "logs"))
}

fn build_word(word: &str) -> bool {
    matches!(word,
        "compilacion" | "recompilacion" |
        "compila" | "compilar" | "compilo" | "compiles" | "compilarlo" | "compilalo" | "compilame" |
        "recompila" | "recompilar" | "recompilo" | "recompiles" | "recompilarlo" | "recompilalo" |
        "compile" | "recompile" | "build" | "rebuild")
}

#[cfg(test)]
#[path = "build_location/tests.rs"]
mod tests;
