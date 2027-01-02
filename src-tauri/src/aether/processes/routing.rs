//! A routing hint and a backstop against opening a coding agent for a simple operation.
//! This never authorizes, rewrites, or executes a command. The chosen tool still has all its own gates.
use crate::aether::{backlog, investigation_intent, orders, several};
use super::command::Recipe;

pub(in crate::aether) const NUDGE: &str = "[AETHER: Do not offer or start an agent for this routine request. Use this chat's guarded tools now: read_file/search or git for local inspection, run_operation for one general command, project_process for a server or local build, cloud_machine for a VM build, and publish_branches for pushing. Ask only for a genuinely missing fact.]\n";

/// Narrow on purpose: leave explicit delegation and mixed development tasks on the normal route.
pub(in crate::aether) fn direct_tool(request: &str) -> Option<&'static str> {
    routine(request, None)
}

/// A build question is not an invitation to delegate, even when it has no direct local route.
pub(in crate::aether) fn routine_hint(request: &str) -> Option<&'static str> {
    routine(request, Some("project_process solo para el PC o cloud_machine para la VM; pregunta primero si falta el destino"))
}

/// No prior task or target to infer. Only match the complete, unqualified request.
pub(in crate::aether) fn bare_agent_request(request: &str) -> bool {
    if request.len() > 80 { return false; }
    let text = investigation_intent::fold(request.trim().trim_end_matches(['.', '!']));
    let text = text
        .strip_prefix("por favor, ").or_else(|| text.strip_prefix("por favor "))
        .or_else(|| text.strip_prefix("oye, ")).or_else(|| text.strip_prefix("oye "))
        .or_else(|| text.strip_prefix("aether, ")).or_else(|| text.strip_prefix("aether "))
        .unwrap_or(&text);
    matches!(text,
        "creame un agente" | "crea un agente" | "lanza un agente" | "inicia un agente"
        | "pido un agente" | "te pido un agente" | "quiero un agente" | "necesito un agente"
        | "dame un agente" | "pon un agente" | "ponme un agente"
        | "envia un agente" | "enviame un agente" | "manda un agente" | "mandame un agente"
        | "create an agent" | "start an agent" | "launch an agent" | "spawn an agent"
        | "i need an agent" | "i want an agent")
}

/// Strip conversational/polite lead words so stop/delegation guards still catch real phrasing.
fn strip_polite<'a>(mut words: &'a [&'a str]) -> &'a [&'a str] {
    loop {
        words = match words {
            ["por", "favor", rest @ ..] | ["please", rest @ ..] => rest,
            ["oye" | "hey" | "aether", rest @ ..] => rest,
            ["quiero" | "necesito", "que", rest @ ..]
                | ["i", "want", "you", "to", rest @ ..]
                | ["i", "want", "to", rest @ ..]
                | ["i", "need", "to", rest @ ..] => rest,
            ["can" | "could" | "would", "you", rest @ ..] => rest,
            ["me" | "puedes" | "podrias", rest @ ..] => rest,
            _ => break,
        };
    }
    words
}

/// Outbound/in-flight send wording that refers to a cloud dispatch/delivery rather than a local terminal.
fn outbound_dispatch_phrase(folded: &str) -> bool {
    [
        "intentando enviar", "estas enviando", "estabas enviando", "enviando a",
        "intentando mandar", "estas mandando", "estabas mandando",
        "tratando de enviar", "tratando de mandar",
        "que enviaste", "que mandaste", "el envio", "ese envio", "este envio",
        "despliegue", "trying to send", "sending to",
    ].iter().any(|p| folded.contains(p))
}

fn names_local_target(folded: &str) -> bool {
    let words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).collect();
    // Explicit local terminal id (`t-...`) or local host qualifier in positive position.
    if words.iter().any(|w| w.starts_with("t-") && w.len() > 2) { return true; }
    let has_local_word = words.iter().any(|w| matches!(*w, "local" | "pc"))
        || folded.contains("este pc") || folded.contains("mi pc") || folded.contains("terminal local");
    if !has_local_word { return false; }
    // Allow negative disclaimers like "mata al agente de la nube, no el local".
    !(folded.contains("no el local") || folded.contains("no al local") || folded.contains("not local") || folded.contains("no la local"))
}

/// Use the target clause, not "local" in a later instruction about how to look up a job.
/// Explicit cloud/VM wording (`guide::named`) always matches; generic outbound dispatch wording
/// (`"que enviaste"`, `"intentando enviar"`) matches only when `cloud_active` indicates VM/cloud context.
pub(in crate::aether) fn vm_stop_for(request: &str, cloud_active: bool) -> bool {
    let full = investigation_intent::fold(request);
    let clauses: Vec<&str> = full.split([',', '.', ';', '\n']).map(str::trim).filter(|c| !c.is_empty()).collect();
    if clauses.is_empty() { return false; }
    let first_words: Vec<&str> = clauses[0].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Also allow polite intro clause before a comma: "por favor, cancela el agente en la nube".
    let (target_clause, lead_words): (&str, Vec<&str>) = if strip_polite(&first_words).is_empty() && clauses.len() > 1 {
        (clauses[1], clauses[1].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect())
    } else {
        (clauses[0], first_words)
    };
    let tail = strip_polite(&lead_words);
    let has_stop = matches!(tail.first().copied(),
        Some("mata" | "matar" | "deten" | "detener" | "cancela" | "cancelar" | "para" | "parar"
            | "aborta" | "abortar" | "cierra" | "cerrar" | "cancel" | "stop" | "kill" | "abort"));
    if !has_stop { return false; }
    let has_noun = tail.iter().skip(1).any(|w| matches!(*w,
        "agente" | "agent" | "trabajo" | "job" | "envio" | "entrega" | "delivery" | "despliegue" | "compilacion" | "build" | "pruebas"));
    if !has_noun { return false; }
    if names_local_target(target_clause) { return false; }
    // Keep mixed multi-action commands ("mata al agente y haz X") off the single-purpose VM stop focus.
    if tail.iter().skip(1).any(|w| matches!(*w, "y" | "and")) { return false; }
    crate::aether::compute::auto::guide::named(&full) || (cloud_active && outbound_dispatch_phrase(&full))
}

/// Focus-routing helper called only when `cloud_machine` is already active in the turn catalog.
pub(in crate::aether) fn vm_stop(request: &str) -> bool {
    vm_stop_for(request, true)
}

/// A report that the user stopped an agent is not a new order.
/// This can only request clarification, never select a target or authorize a stop.
/// `cloud_active` gates outbound dispatch wording (`"que enviaste"`, `"intentando enviar"`) so local
/// `stop_agent` is never falsely refused when no cloud/VM context or active cloud job exists.
pub(in crate::aether) fn stop_mismatch_for(request: &str, local: bool, cloud_active: bool) -> Option<&'static str> {
    let text = investigation_intent::fold(request);
    let clauses: Vec<&str> = text.split([',', '.', ';', '\n']).map(str::trim).filter(|c| !c.is_empty()).collect();
    if clauses.is_empty() { return None; }
    let first_words: Vec<_> = clauses[0].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let (idx, words) = if strip_polite(&first_words).is_empty() && clauses.len() > 1 {
        (1, clauses[1].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect())
    } else {
        (0, first_words)
    };
    let mut lead = strip_polite(&words);
    while let ["yo" | "ya" | "i" | "already", rest @ ..] = lead { lead = rest; }
    if matches!(lead, ["mate" | "detuve" | "cancele" | "cerre", "al" | "el" | "un", "agente", ..]
        | ["stopped" | "killed" | "cancelled", "the" | "an", "agent", ..]) {
        if !clauses[idx + 1..].iter().any(|part| matches!(part.split_whitespace().find(|w| !matches!(*w, "ahora" | "now" | "y" | "and")),
            Some("mata" | "deten" | "cancela" | "stop" | "kill" | "cancel"))) {
            return Some("Parece que el usuario informa que ya detuvo al agente. No detengas otro: aclara la intención si hay duda.");
        }
    }
    if local && vm_stop_for(request, cloud_active) {
        return Some("La petición se refiere a un trabajo o envío en la nube/VM, no a una terminal local. Comprueba los trabajos con cloud_machine (action=\"files\") y usa action=\"cancel\" con su id solo si es inequívoco; nunca uses stop_agent para la nube.");
    }
    None
}

pub(in crate::aether) fn stop_mismatch(request: &str, local: bool) -> Option<&'static str> {
    stop_mismatch_for(request, local, false)
}

/// A conditional agent request is not authorization to skip the check.
pub(in crate::aether) fn delegate_on_failure(request: &str) -> bool {
    let folded = investigation_intent::fold(request);
    ["si falla ", "si vuelve a fallar ", "if it fails ", "on failure "].iter()
        .any(|prefix| folded.split_once(prefix).is_some_and(|(_, next)| requires_agent(next)))
}

/// A request for agents and for nothing else: until one is launched, doing it by hand takes their place. With another step
/// of its own («…y luego compila») the local tools stay open, for that step is not the agents'.
pub(in crate::aether) fn only_for_agents(request: &str) -> bool {
    if !requires_agent(request) || orders::asked(request, &[]).is_some_and(|asked| asked.whole) { return false; }
    // The lines of a list under it are their tasks.
    let item = |line: &str| line.trim_start().starts_with(['-', '*', '•']) || line.trim_start().split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.len() < 3 && n.bytes().all(|c| c.is_ascii_digit()));
    let own = request.lines().filter(|line| !item(line)).collect::<Vec<_>>().join("\n");
    let steps = backlog::decompose_request(&own);
    if steps.len() <= 1 { return true; }
    let first_folded = investigation_intent::fold(&steps[0].text);
    // Whether step 0 opened a task payload ("para ...", "que ...", "encargado de ...", "con la mision ...")
    // whose subsequent bare "y <verbo>" clauses belong to the agent's own task rather than to Aether locally.
    let opens_payload = first_folded.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w,
        "para" | "que" | "encargado" | "encargada" | "encargados" | "mision" | "tarea" | "to" | "for" | "that"));
    let own_folded = investigation_intent::fold(&own);
    // «…y luego compile» is still what the agent does.
    const ORDERS: [&str; 26] = ["compila", "recompila", "sube", "publica", "integra", "instala", "levanta", "configura", "prueba", "valida", "testea", "commitea", "comitea", "guarda",
        "limpia", "formatea", "renombra", "mueve", "copia", "agrega", "anade", "implementa", "build", "compile", "install", "commit"];
    !steps.iter().skip(1).any(|step| {
        let text = investigation_intent::fold(&step.text);
        let step_words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
        let first = step_words.first().copied().unwrap_or_default();
        if step.kind == backlog::StepKind::Reply || requires_agent(&step.text) || !several::asks(&step.text).is_empty() {
            return false;
        }
        if backlog::asks_something(&step.text) { return true; }
        if !ORDERS.contains(&first) { return false; }
        if !opens_payload { return true; }
        // Distinguish a true second step for Aether ("y luego compila aquí", ", después sube la rama",
        // ", integra sus cambios en develop") from another part of the agent's own task ("para arreglar X y agrega pruebas").
        let host_handoff = step_words.iter().any(|w| matches!(*w, "aqui" | "despues" | "luego" | "integra" | "sube" | "publica" | "then" | "afterwards"))
            || text.contains("en este pc")
            || text.contains("en la nube")
            || text.contains("sus cambios")
            || text.contains("la rama")
            || text.contains("las ramas");
        if host_handoff { return true; }
        // Check if the connector immediately before this step in `own` is a sequential marker (luego/después/al terminar).
        let before = own_folded.find(text.as_str()).map(|at| &own_folded[..at]).unwrap_or("");
        let tail_before: Vec<&str> = before.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).rev().take(3).collect();
        tail_before.iter().any(|w| matches!(*w, "luego" | "despues" | "terminar" | "termine" | "terminen" | "then" | "after"))
    })
}

/// Positive, unambiguous user direction to create/use an agent or mission. Questions and mentions are not directions, and
/// neither is the size of what is asked.
pub(in crate::aether) fn requires_agent(request: &str) -> bool {
    // Only inspect a direction at the start. Its payload can be long, quoted or contain
    // negatives ("crea un agente para ver por qué no funciona") without negating the verb.
    let lead = request.trim_start();
    if lead.starts_with(['"', '\'', '`', '«', '“']) { return false; }
    let text = investigation_intent::fold(lead);
    let words = text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>();
    if words.is_empty() { return false; }
    let mut task = words.as_slice();
    let mut polite_request = false;
    let mut wants_direct = false;
    loop {
        task = match task {
            ["por", "favor", rest @ ..] | ["please", rest @ ..] => { polite_request = true; rest }
            ["oye" | "hey" | "aether", rest @ ..] => rest,
            ["te", rest @ ..] if matches!(rest.first().copied(), Some("pido" | "encargo" | "encargaria")) => rest,
            ["quiero" | "necesito", "que", rest @ ..]
                | ["i", "want", "you", "to", rest @ ..] | ["i", "want", "to", rest @ ..]
                | ["i", "need", "to", rest @ ..] => rest,
            ["quiero" | "necesito", rest @ ..] | ["i", "want" | "need", rest @ ..] => { wants_direct = true; rest }
            ["can" | "could" | "would", "you", rest @ ..] => { polite_request = true; rest }
            ["me" | "puedes" | "podrias", rest @ ..] => { polite_request = true; rest }
            _ => break,
        };
    }
    let is_question = lead.starts_with('¿') || lead.ends_with('?');
    if is_question && !polite_request { return false; }
    // Sending *an agent* to work, not sending a message *to* an agent.
    // Keep the indirect object ("al agente", "a un agente") off this route.
    match task {
        ["envia" | "enviar" | "enviame" | "manda" | "mandar" | "mandame", "un" | "otro", "agente", rest @ ..] =>
            return matches!(rest, [] | ["a" | "para" | "que" | "con" | "encargado" | "en", ..]),
        ["send", "an" | "another", "agent", rest @ ..] =>
            return matches!(rest, [] | ["to" | "for" | "with", ..]),
        _ => {}
    }
    let is_agent_noun_after = |slice: &[&str]| {
        slice.iter().find(|word| !matches!(**word,
            "a" | "an" | "un" | "una" | "el" | "la" | "otro" | "otra" | "nuevo" | "nueva" | "new" | "another" | "the" | "al"
            | "en" | "con" | "with" | "to" | "este" | "esto" | "this"
            | "dos" | "tres" | "cuatro" | "cinco" | "seis" | "siete" | "ocho" | "nueve" | "diez" | "once" | "doce"
            | "two" | "three" | "four" | "five" | "six" | "seven" | "eight" | "nine" | "ten" | "eleven" | "twelve"
            | "unos" | "unas" | "varios" | "varias" | "algunos" | "algunas" | "otros" | "otras" | "nuevos" | "nuevas" | "los" | "las"
            | "par" | "de" | "several" | "some" | "couple" | "of" | "more") && !word.bytes().all(|c| c.is_ascii_digit()))
            .is_some_and(|word| matches!(*word,
                "agente" | "agentes" | "agent" | "agents" | "mision" | "misiones" | "mission" | "missions"))
    };
    // "quiero un agente para...", "necesito dos agentes para...", "I need an agent to..."
    if wants_direct && is_agent_noun_after(task) { return true; }
    let asks_for_agent = task.first().is_some_and(|word| matches!(*word,
        "crea" | "crear" | "creame" | "crees" | "inicia" | "iniciar" | "inicies" | "lanza" | "lanzar" | "lances"
        | "despacha" | "despachar" | "despaches" | "delega" | "delegar" | "delegues" | "usa" | "usar" | "uses"
        | "pido" | "pedir" | "dame" | "darme" | "pon" | "poner" | "ponme" | "pongas"
        | "asigna" | "asignar" | "asigname" | "levanta" | "levantar" | "levantame"
        | "arranca" | "arrancar" | "arrancame" | "encarga" | "encargar" | "encargame" | "encargaria"
        | "abre" | "open" | "create" | "start" | "launch" | "dispatch" | "delegate" | "spawn"))
        && is_agent_noun_after(&task[1..]);
    if asks_for_agent { return true; }
    // A named addressee ("pídele a Codex que…") or an explicitly requested
    // agent acting on the work is not the same as mentioning one in a log.
    if matches!(task,
        ["pidele" | "pide" | "encarga" | "encargale" | "dile", "a", "codex" | "claude" | "opencode" | "agy", ..]
        | ["ask" | "tell", "codex" | "claude" | "opencode" | "agy", ..]) {
        return true;
    }
    if matches!(task.first().copied(), Some(
        "compila" | "compilar" | "instala" | "instalar" | "ejecuta" | "revisa" | "arregla"
        | "corrige" | "haz" | "prueba" | "configura" | "implementa" | "desarrolla"
        | "build" | "compile" | "install" | "run" | "check" | "fix" | "test" | "review" | "implement"))
        && task.windows(3).any(|clause| matches!(clause, ["con", "un", "agente"] | ["with", "an", "agent"])) {
        return true;
    }
    false
}

fn routine(request: &str, build: Option<&'static str>) -> Option<&'static str> {
    if request.len() > 640 || request.contains(['\r', '\n']) { return None; }
    // Compiling in a machine of the user is not a process of this PC.
    if crate::aether::compute::auto::guide::named(request) { return None; }
    if requires_agent(request) || delegate_on_failure(request) { return None; }
    let text = investigation_intent::fold(request);
    let words = text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let has = |set: &[&str]| words.iter().any(|word| set.contains(word));
    // A routine first step does not make the rest of a mixed request routine.
    // Leave development scope to the model unless an agent is explicitly required.
    for (i, word) in words.iter().enumerate() {
        if !matches!(*word, "y" | "luego" | "despues" | "and" | "then") { continue; }
        let rest = &words[i + 1..];
        if requires_agent(&rest.join(" ")) || matches!(rest.first().copied(),
            Some("corrige" | "arregla" | "modifica" | "implementa" | "desarrolla" | "agrega" | "anade" |
                "escribe" | "refactoriza" | "fix" | "implement" | "rewrite" | "write" | "refactor")) {
            return None;
        }
    }
    let mut task = words.as_slice();
    loop {
        task = match task {
            ["por", "favor", rest @ ..] | ["quiero" | "necesito", "que", rest @ ..] => rest,
            ["me" | "puedes" | "podrias" | "please" | "can" | "you" | "haz" | "ejecuta", rest @ ..] => rest,
            _ => break,
        };
    }

    let tool = match task {
        ["git", "push", ..] | ["push", ..] => "publish_branches",
        ["sube" | "subir" | "publica" | "publicar", ..] if has(&["git", "origin", "github", "rama", "ramas"]) => "publish_branches",
        ["git", "switch" | "pull" | "add" | "commit" | "merge", ..] | ["pull" | "commit" | "commitea" | "comitea", ..] => super::TOOL,
        ["fusiona" | "fusionar" | "mergea" | "merge" | "integra", ..]
            if has(&["rama", "ramas", "branch", "branches", "main"]) && !has(&["cloud", "develop", "worktrees", "misiones"]) => super::TOOL,
        ["un" | "el", "commit", ..] | ["crea" | "crear", "un" | "el", "commit", ..] => super::TOOL,
        ["prepara" | "stage", ..] if has(&["commit", "archivos", "files"]) => super::TOOL,
        ["trae" | "traer" | "actualiza", ..] if has(&["git", "cambios", "origin", "github"]) => super::TOOL,
        ["cambia" | "cambiar" | "cambiate" | "switch", ..] if has(&["rama", "branch"]) => super::TOOL,
        ["levanta" | "levantar" | "levantes" | "arranca" | "inicia" | "iniciar" | "start" | "run", ..]
            if has(&["servidor", "server", "dev", "serve", "preview"]) => super::TOOL,
        // Never route an unspecified build to this PC or mistake a branch named "build" for one.
        ["compila" | "compilar" | "compiles" | "recompila" | "build" | "compile", ..] => return build,
        ["lee" | "leer" | "leeme" | "read" | "muestrame" | "abre", ..]
            if has(&["archivo", "fichero", "file", "readme", "repo", "repositorio", "repository"])
                || matches!(investigation_intent::request(request), Some(investigation_intent::Request::File { .. })) => "read_file o search",
        ["git", "status" | "log" | "diff" | "show", ..] => "git_status o git",
        _ if operation_request(task) || operation_request(&words) => "run_operation",
        _ if super::is_build_command(request.trim()) => return build,
        _ if Recipe::parse(request.trim()).is_ok() => super::TOOL,
        _ => return None,
    };
    Some(tool)
}

fn operation_request(words: &[&str]) -> bool {
    let Some(first) = words.first().copied() else { return false; };
    if matches!(first, "instala" | "instalar" | "instalame" | "instalalo" | "install" | "installing"
        | "configura" | "configurar" | "configurame" | "configure" | "setup"
        | "ejecuta" | "ejecutar" | "run" | "execute" | "retry" | "reintenta" | "reintentar") {
        return true;
    }
    // A parser or application failure might require code changes. Only steer
    // repairs to a command when the request identifies an operational target.
    let repair = matches!(first, "corrige" | "corregir" | "arregla" | "arreglar" | "fix" | "repair" | "repara" | "reparar");
    repair && words.iter().any(|word| matches!(*word,
        "comando" | "command" | "cli" | "shell" | "terminal" | "instalacion" | "installation"
        | "entorno" | "environment" | "configuracion" | "configuration"))
}

#[cfg(test)]
mod tests;
