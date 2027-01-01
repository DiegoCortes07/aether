//! Destination intent for builds. A destination mention is not an execution decision.
use super::{protocol::Call, refusal::Because};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination { Local, Cloud, Ask, NotBuild }
pub(super) const QUESTION: &str = "¿Llevo la compilación a la nube? También puedes compilar en este PC solo esta vez o cancelar.";
pub(super) const CHOICE_OPTIONS: [&str; 3] = ["Compila en mi PC", "Compila en la nube (VM)", "Cancelar (no compilar)"];
/// What an integration that leaves its build for the cloud answers, after how it went.
pub(super) const CLOUD_AFTER: &str = "No recompila en este PC: la petición pide la compilación en la nube. Cuando la integración termine, sigue con cloud_machine.";
pub(super) const HANDOFF: &str = "Honor the user's explicit build location. Otherwise prefer Aether's configured cloud builder, or another compatible free build VM already authorized for this project. Use Aether's build workflow, not a new remote connection. If no suitable VM is available or the target is unclear, ask the user before using this PC. If you cannot ask here, ask the user to return to Aether and do not build locally until they choose this PC. Always respect project policy and confirmation requirements.";

/// Where the user wants the build of a request that their answers may have completed (`questionnaire`): the last answer that
/// names a place by itself or wants no build, then their own request, then a place alone («sí, en la nube») for one that asks
/// for a build and names none. The questions, which the model wrote, never decide.
pub(super) fn classify_request(original: &str) -> Destination {
    let named = |text: &str| Some(classify(text)).filter(|place| matches!(place, Destination::Local | Destination::Cloud));
    let own = super::questionnaire::asked_for(original);
    let all = super::questionnaire::chosen(original);
    // A job completion omits its host-only SILENCE marker from chosen().
    let answers = || all.strip_prefix(own).unwrap_or(&all).lines().rev().map(super::questionnaire::bare);
    answers().find_map(|answer| named(answer).or_else(|| without_build(answer).then_some(Destination::NotBuild)))
        .or_else(|| named(own))
        .or_else(|| (classify(own) == Destination::Ask && !without_build(own)).then(|| answers().find_map(|answer| named(&format!("compila {answer}")))).flatten())
        .unwrap_or_else(|| classify(if without_build(own) { own } else { &all }))
}

/// «Sin compilar», «no hace falta que compiles», «nada de compilar», «la compilación no». Each part of a sentence speaks for
/// itself, so «no importa, compila» and «no hagas push y compila» want one. So do «no olvides compilar» and «no lo subas sin
/// compilar».
fn without_build(text: &str) -> bool {
    let folded = super::investigation_intent::fold(text);
    folded.split([',', ';', '.', ':', '\n']).any(|clause| {
        let words: Vec<_> = clause.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        words.split(|word| matches!(*word, "y" | "e" | "pero" | "and" | "but")).any(|part| {
            let Some(at) = part.iter().position(|word| build_word(word)) else { return false };
            let (before, after) = (&part[..at], &part[at + 1..]);
            if let Some(no) = before.iter().rposition(|word| matches!(*word, "no" | "nunca" | "not" | "never" | "don" | "dont")) {
                return !before[no..].iter().any(|word| matches!(*word, "olvides" | "olvidar" | "dejes" | "forget" | "sin" | "without" | "hasta" | "until" | "antes" | "before"));
            }
            before.iter().rev().find(|word| !matches!(**word, "la" | "el" | "una" | "un" | "de" | "hacer" | "a" | "the"))
                .is_some_and(|word| matches!(*word, "sin" | "without" | "ni" | "nada" | "olvida" | "olvidate" | "omite" | "quita" | "salta" | "saltate" | "skip"))
                || matches!(after, ["no"] | ["no", "hace" | "es", ..])
        })
    })
}

/// A diagnostic build during a repair is not a separate delivery request.
/// Keep explicit build requests, restrictions and cloud work on the usual route.
fn checks_repair(original: &str) -> bool {
    let order = super::questionnaire::chosen(original);
    if order.contains(['?', '¿', '«', '»', '"', '`']) || super::compute::auto::guide::named(&order) || needs_choice(&order) { return false; }
    let folded = super::investigation_intent::fold(&order);
    let mut repair = false;
    for clause in folded.split([',', ';', '.', ':', '\n']) {
        let words: Vec<_> = clause.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        for part in words.split(|w| matches!(*w, "y" | "e" | "pero" | "and" | "but")) {
            if part.is_empty() { continue; }
            // «La tienda no compila» describes the fault; «no compiles» forbids a build.
            if part.ends_with(&["no", "compila"]) && part.len() > 2 && !part[..part.len() - 2].iter().any(|w| build_word(w)) { continue; }
            if part.iter().any(|w| build_word(w) || matches!(*w, "cancelar" | "cancela" | "cancel" | "sin" | "nunca" | "no" | "never" | "dont" | "without")) { return false; }
            let action = part.strip_prefix(&["por", "favor"]).unwrap_or(part);
            repair |= matches!(action.first().copied(), Some("arregla" | "arreglalo" | "arreglala" | "corrige" | "corrigelo" | "repara" | "reparalo" | "fix" | "repair"));
        }
    }
    repair
}

/// A preference is not an order: never turn an explanation, a question,
/// conflicting locations or an unrelated Git operation into a cloud build.
pub(super) fn route(original: &str, has_builder: impl FnOnce() -> bool) -> Destination {
    let explicit = classify_request(original);
    if explicit != Destination::Ask { return explicit; }
    let order = super::questionnaire::chosen(original);
    if needs_choice(&order) && !super::compute::auto::guide::named(&order) && has_builder() {
        Destination::Cloud
    } else {
        Destination::Ask
    }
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
        "project_process" | "run_command" | "run_operation" |
        "worktrees_integrate_apply" | "schedule_worktree_integration" => destination != Destination::Local,
        "cloud_machine" => destination != Destination::Cloud,
        _ => false,
    }
}

impl super::Aether {
    /// Only for a recognized build, never for an integration without a rebuild.
    pub(super) fn build_refusal(&self, original: &str, tool: &str) -> Option<String> {
        let destination = self.build_route(original);
        if !blocks_tool(destination, tool) { return None; }
        if self.direct_chat() && matches!(tool, "run_operation" | "run_command" | "project_process")
            && matches!(destination, Destination::NotBuild | Destination::Ask) && checks_repair(original)
        {
            return None;
        }
        let (kind, why) = match destination {
            Destination::Cloud => (Because::Arguments, "No hace falta volver a elegir el destino del build: es la nube. Usa cloud_machine para el proyecto solicitado, sin cambiar al PC."),
            Destination::Local => (Because::Arguments, "No hace falta volver a elegir el destino del build: es este PC. Usa la operación local del proyecto, no la nube."),
            Destination::Ask => (Because::Permission, "Falta elegir el destino del build. Pregunta solo ese dato, sin exigir que repita la petición."),
            Destination::NotBuild => (Because::Permission, "Antes de elegir el destino del build, comprueba la petición: no pide compilar. Para fusionar sin compilar, usa las herramientas de Git."),
        };
        Some(kind.says(why))
    }

    fn build_route(&self, original: &str) -> Destination { route(original, || self.direct_chat() && self.has_cloud_builder()) }

    /// «Integra … y compila en la nube» asked for with a rebuild here: the same integration without it, because the cloud
    /// builds what comes of it (`CLOUD_AFTER`).
    pub(super) fn merges_for_the_cloud(&self, original: &str, call: &Call) -> Option<Call> {
        if !matches!(call.tool.as_str(), "worktrees_integrate_apply" | "schedule_worktree_integration")
            || self.build_route(original) != Destination::Cloud { return None; }
        let mut call = call.clone();
        call.args.as_object_mut()?.remove("rebuild");
        Some(call)
    }
}

pub(super) fn is_cancel_choice(text: &str, options: &[String]) -> bool {
    options.len() == CHOICE_OPTIONS.len()
        && options.iter().map(String::as_str).eq(CHOICE_OPTIONS)
        && super::protocol::resolve_option_choice(text, options) == Some(2)
}

/// An out-of-range menu number is a retry, not a replacement request.
/// Ordinary text must remain free to move on to a different task.
pub(super) fn invalid_choice_number(text: &str, options: &[String]) -> bool {
    if text.chars().count() > 48 || super::protocol::resolve_option_choice(text, options).is_some() {
        return false;
    }
    let folded = super::investigation_intent::fold(text);
    let words = folded.trim_end_matches(['.', '!', '?']).split_whitespace().collect::<Vec<_>>();
    match words.as_slice() {
        [number] | ["la" | "el" | "opcion", number] | ["la", "opcion", number] => number.parse::<i64>().is_ok(),
        _ => false,
    }
}

/// A destination selection is trusted only when the host offered this exact
/// build picker and the current user reply selected one of its destination rows.
pub(super) fn selected_choice(text: &str, options: &[String]) -> Option<Destination> {
    if options.len() != CHOICE_OPTIONS.len() || !options.iter().map(String::as_str).eq(CHOICE_OPTIONS) { return None; }
    match super::protocol::resolve_option_choice(text, options)? {
        0 => Some(Destination::Local),
        1 => Some(Destination::Cloud),
        _ => None,
    }
}

pub(super) fn complete_choice(request: &str, text: &str, options: &[String]) -> Option<String> {
    use super::questionnaire::{BETWEEN, DECIDED};
    let label = match selected_choice(text, options)? {
        Destination::Local => CHOICE_OPTIONS[0],
        Destination::Cloud => CHOICE_OPTIONS[1],
        _ => return None,
    };
    Some(format!("{request}{DECIDED}Destino{BETWEEN}{label}"))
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
        || (request.first().copied().is_some_and(cloud_delivery_verb)
            && request.windows(2).any(|pair| matches!(pair[0], "y" | "and" | "despues" | "luego" | "then")
                && build_verb(pair[1])))
}

fn non_action(text: &str, words: &[&str], cloud: bool) -> bool {
    // The quotes around one name («aether/uno») are no quotation.
    let names = |word: &&str| word.contains(['/', '#', '-']) && !word.contains(['?', '¿']);
    if text.split_whitespace().filter(|word| !names(word))
        .any(|word| word.contains(['?', '¿', '«', '»', '“', '”', '‘', '’', '"', '\'', '`']))
    {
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
