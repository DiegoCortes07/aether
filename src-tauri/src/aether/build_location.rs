//! Destination intent for builds. A destination mention is not an execution decision.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination { Local, Cloud, Ask, NotBuild }
pub(super) const QUESTION: &str = "¿Llevo la compilación a la nube? También puedes compilar en este PC solo esta vez o cancelar.";
pub(super) const CHOICE_OPTIONS: [&str; 3] = ["Compila en mi PC", "Compila en la nube (VM)", "Cancelar (no compilar)"];
pub(super) const HANDOFF: &str = "If a build is needed and the user has not chosen where, ask: «¿Llevo la compilación a la nube?» Offer this PC once, the VM or cancel. If you cannot ask here, ask the user to return to Aether. Until they choose, do not build. Always respect project policy and confirmation requirements.";

/// Where the user wants the build of a request that a form may have completed (`questionnaire`): the last answer that
/// names a place by itself, then their own request. The questions, which the model wrote, never decide.
pub(super) fn classify_request(original: &str) -> Destination {
    let named = |text: &str| Some(classify(text)).filter(|place| matches!(place, Destination::Local | Destination::Cloud));
    let own = super::questionnaire::asked_for(original);
    let all = super::questionnaire::chosen(original);
    all[own.len()..].lines().rev().find_map(named).or_else(|| named(own)).unwrap_or_else(|| classify(&all))
}

pub(super) fn classify(text: &str) -> Destination {
    let folded = super::investigation_intent::fold(text);
    let words: Vec<_> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    if has(&["cancelar", "cancela", "cancel", "nope"]) { return Destination::NotBuild; }
    let explicit_local = super::cloud_policy::intent(text) == Some(super::cloud_policy::Intent::Build);
    let cloud = super::compute::auto::guide::named(text);
    let cloud_delivery = cloud && words.iter().copied().any(cloud_delivery_word);
    if !words.iter().copied().any(build_word) && !explicit_local && !cloud_delivery {
        return Destination::NotBuild;
    }
    // Asking, quoting, or hedging about a build cannot authorize either machine.
    if non_action(text, &words, cloud) {
        return Destination::Ask;
    }
    // The PC can be the recipient rather than the builder ("en la VM para mi PC" or
    // "deja los binarios en mi PC"), and "local" can qualify a Git target ("main local").
    let local = explicit_local
        || has(&["localmente", "locally", "aqui", "here"])
        || local_builder_word(&words, cloud)
        || words.iter().enumerate().any(|(i, word)| {
            matches!(*word, "pc" | "computadora" | "ordenador" | "equipo") && !pc_is_recipient(&words, i, cloud)
        });
    match (local, cloud) {
        (false, true) => Destination::Cloud,
        (true, false) => Destination::Local,
        _ => Destination::Ask,
    }
}

pub(super) fn blocks_tool(destination: Destination, tool: &str) -> bool {
    match tool {
        "project_process" | "run_command" | "run_operation" => destination != Destination::Local,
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
    let cloud = super::compute::auto::guide::named(text);
    if non_action(text, &words, cloud) || classify(text) != Destination::Ask { return false; }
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

fn non_action(text: &str, words: &[&str], cloud: bool) -> bool {
    if text.contains(['?', '¿', '«', '»', '“', '”', '‘', '’', '"', '\'', '`']) {
        return true;
    }
    if words.iter().any(|word| matches!(*word,
        "no" | "nunca" | "not" | "never" | "podria" | "podrias" | "puedo" | "puede" | "preguntar" |
        "preguntarme" | "quizas" | "como" | "explica" | "explicame" | "ayuda" | "log" | "logs"))
    {
        return true;
    }
    // Conditional repair clauses inside an unambiguous cloud build/delivery order
    // (e.g. "compila en la VM y si hay un error que Claude lo arregle") do not downgrade
    // the destination to Ask, while standalone error-fix requests and hedging still do.
    let repair_positions: Vec<usize> = words.iter().enumerate()
        .filter_map(|(i, word)| matches!(*word, "si" | "corrige" | "arregla" | "error" | "fallo" | "failed").then_some(i))
        .collect();
    if repair_positions.is_empty() {
        return false;
    }
    let first = repair_positions[0];
    if !cloud || first == 0 {
        return true;
    }
    let Some(first_action) = words[..first].iter().position(|w| build_verb(w) || cloud_delivery_verb(w)) else {
        return true;
    };
    // A repair verb before the first build/delivery verb ("fix the build error on the VM")
    // is a repair request, not a build order with a conditional repair clause.
    if words[..first_action].iter().copied().any(repair_verb) {
        return true;
    }
    if words.iter().enumerate().any(|(i, &w)| w == "si" && !is_conditional_repair(words, i)) {
        return true;
    }
    let after_action = &words[first_action + 1..];
    !(after_action.iter().copied().any(failure_cue) && after_action.iter().copied().any(repair_verb))
}

fn is_conditional_repair(words: &[&str], si_idx: usize) -> bool {
    let after = &words[si_idx + 1..];
    let fail_window = &after[..after.len().min(8)];
    let Some(rel_fail) = fail_window.iter().position(|w| failure_cue(w)) else {
        return false;
    };
    // "si falla la nube / la vm / el pc" conditions the destination itself, not a build repair.
    let after_fail = &after[rel_fail + 1..];
    if after_fail.iter().take(3).any(|w| matches!(*w, "nube" | "nuve" | "cloud" | "vm" | "pc" | "local" | "maquina")) {
        return false;
    }
    let repair_after = after.iter().take(16).any(|w| repair_verb(w));
    let repair_before = words[si_idx.saturating_sub(3)..si_idx].iter().any(|w| repair_verb(w));
    repair_after || repair_before
}

fn pc_is_recipient(words: &[&str], pc_idx: usize, cloud: bool) -> bool {
    let before = &words[..pc_idx];
    let before = if matches!(before.last().copied(), Some("mi" | "el" | "este" | "my" | "this")) {
        &before[..before.len() - 1]
    } else {
        before
    };
    match before.last().copied() {
        Some("a" | "para" | "to" | "for") => true,
        Some("en" | "on" | "in") if cloud => {
            let prefix = &before[..before.len() - 1];
            if matches!(prefix.last().copied(), Some("o" | "or")) { return false; }
            let window = &prefix[prefix.len().saturating_sub(6)..];
            window.iter().rev()
                .take_while(|w| !matches!(**w, "o" | "or") && !build_word(w))
                .any(|w| recipient_cue(w))
        }
        _ => false,
    }
}

fn local_builder_word(words: &[&str], cloud: bool) -> bool {
    words.iter().enumerate().any(|(i, &word)| {
        if word != "local" { return false; }
        if !cloud { return true; }
        let prev = i.checked_sub(1).and_then(|p| words.get(p).copied());
        let next = words.get(i + 1).copied();
        if prev == Some("en") { return true; }
        let target_noun = |w: &str| matches!(w,
            "rama" | "ramas" | "branch" | "branches" | "main" | "master" | "develop" |
            "repo" | "repositorio" | "repository" | "commit" | "commits" |
            "binario" | "binarios" | "ejecutable" | "ejecutables" | "copia");
        !(prev.is_some_and(target_noun) || next.is_some_and(target_noun))
    })
}

fn recipient_cue(word: &str) -> bool {
    matches!(word,
        "deja" | "dejame" | "dejar" | "dejalos" | "dejalo" | "entrega" | "entregar" | "entregame" | "entregalo" |
        "trae" | "traer" | "traeme" | "traelo" | "baja" | "bajar" | "descarga" | "descargar" |
        "recibe" | "recibir" | "recibo" | "instala" | "instalar" | "copia" | "copiar" | "guarda" | "guardar" |
        "pon" | "poner" | "binario" | "binarios" | "ejecutable" | "ejecutables" | "compilado" | "compilados" |
        "resultado" | "resultados" | "commit" | "cambios" | "exe" | "binaries" | "executables" | "artifacts" |
        "deliver" | "receive" | "leave" | "install" | "copy" | "download" | "put")
}

fn failure_cue(word: &str) -> bool {
    matches!(word,
        "error" | "errores" | "fallo" | "fallos" | "falla" | "fallan" | "falle" | "fallen" |
        "fail" | "fails" | "failed" | "failure" | "conflicto" | "conflictos" | "conflict" | "conflicts")
}

fn repair_verb(word: &str) -> bool {
    matches!(word,
        "arregla" | "arregle" | "arreglar" | "arreglalo" | "arreglarlo" | "arreglen" |
        "corrige" | "corrija" | "corregir" | "corrigelo" | "corregirlo" | "corrijan" |
        "repara" | "repare" | "reparar" | "reparalo" | "repararlo" | "reparen" |
        "resuelve" | "resuelva" | "resolver" | "resuelvelo" | "resolverlo" | "resuelvan" |
        "fix" | "fixes" | "repair" | "repairs" | "resolve" | "resolves")
}

fn build_verb(word: &str) -> bool {
    matches!(word,
        "compila" | "compilar" | "compilo" | "compiles" | "compilarlo" | "compilalo" | "compilame" |
        "recompila" | "recompilar" | "recompilo" | "recompiles" | "recompilarlo" | "recompilalo" |
        "compile" | "recompile" | "build" | "rebuild")
}

fn cloud_delivery_verb(word: &str) -> bool {
    matches!(word,
        "mergea" | "mergear" | "merge" | "integra" | "integrar" | "integrate" | "fusiona" | "fusionar" |
        "entrega" | "entregar" | "entregame" | "entregalo" | "deliver" | "valida" | "validar" | "validalo" |
        "manda" | "mandalo" | "mandalas" | "envia" | "envialo" | "envialas" | "lleva" | "llevalo")
}

fn cloud_delivery_word(word: &str) -> bool {
    matches!(word,
        "mergea" | "mergear" | "integra" | "integrar" | "fusiona" | "fusionar" |
        "entrega" | "entregar" | "entregame" | "entregalo" | "deliver" | "delivery" |
        "valida" | "validar" | "validalo" | "binario" | "binarios" | "ejecutable" | "ejecutables" | "exe")
}

fn build_word(word: &str) -> bool {
    matches!(word, "compilacion" | "recompilacion") || build_verb(word)
}

#[cfg(test)]
#[path = "build_location/tests.rs"]
mod tests;
