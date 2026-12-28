use std::collections::BTreeSet;

use crate::aether::context::work_state::fold;

const MAX_INPUT_BYTES: usize = 2_048;
const MAX_FRAGMENTS: usize = 12;
const MAX_FRAGMENT_BYTES: usize = 320;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Intent {
    Start, Resume, Overview, Recall, Source, Pause, Cancel, Done, Mute, Unmute, ForgetGoal,
    ForgetDecision, Correct, ProjectOnly, OptOut, OptIn, Decision, Preference, Constraint,
    Pending, Blocked, Unblocked, Verified, Wait, Promise, Reported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Clause { pub kind: Intent, pub text: String }

/// Recognizes clear purpose language only. It is not an authorization parser or general NLP model.
pub(super) fn understand(text: &str) -> Vec<Clause> {
    let Some(parts) = safe_fragments(text) else { return Vec::new(); };
    // Preserve the amendment cue across a sentence boundary. It matters
    // when the new wording shares no nouns with the earlier decision.
    if let [cue, change] = parts.as_slice() {
        if matches!(normalized(cue).as_str(), "cambie de opinion" | "he cambiado de opinion") {
            if let [kind @ (Intent::Preference | Intent::Decision | Intent::Constraint)] = classify(change).as_slice() {
                return vec![Clause { kind: *kind, text: text.trim().to_owned() }];
            }
        }
    }
    parts.into_iter().flat_map(|part| classify(part).into_iter().map(move |kind| Clause {
        kind, text: part.trim().to_owned(),
    })).collect()
}

/// Extracts bounded assistant status claims; never turns a report into user intent or verification.
pub(super) fn reports(text: &str) -> Vec<Clause> {
    let Some(parts) = safe_fragments(text) else { return Vec::new(); };
    parts.into_iter().flat_map(|part| {
        let f = normalized(part);
        let command_like = contains_any(&f, &["quiero", "debes", "deberias", "elige", "cancela", "haz", "configura", "podrias", "you should", "please"]);
        if command_like || contains_any(&f, &["el usuario dijo", "me pediste", "the user said"]) { return Vec::new(); }
        let mut kinds = Vec::new();
        if contains_any(&f, &["terminado", "configurado", "configurada", "implementado", "creado", "preparado", "entregado", "revisado", "encontre", "resolvi", "se completo", "el agente esta trabajando", "deje un agente trabajando", "the agent finished", "the agent delivered"]) {
            kinds.push(Intent::Reported);
        }
        if contains_any(&f, &["falta", "pendiente", "todavia no", "aun no", "sin comprobar", "queda por", "no se ha", "not yet verified"]) { kinds.push(Intent::Pending); }
        if contains_any(&f, &["bloqueado", "bloqueo", "no puede continuar", "espera permisos", "falta permiso", "depende de", "a la espera de", "blocked by"]) {
            kinds.push(Intent::Blocked);
        }
        if contains_any(&f, &["espera", "esperando", "depende de", "cuando responda", "hasta que", "el agente esta trabajando", "agent is working"]) { kinds.push(Intent::Wait); }
        if contains_any(&f, &["voy a", "hare", "me encargare", "lo revisare", "te avisare", "avisare cuando", "i will check"]) { kinds.push(Intent::Promise); }
        kinds.into_iter().map(|kind| Clause { kind, text: part.trim().to_owned() }).collect::<Vec<_>>()
    }).collect()
}

/// Normalized topic words, with a small alias set and generic follow-up language removed.
pub(super) fn terms(text: &str) -> BTreeSet<String> {
    const STOP: &[&str] = &[
        "como", "vamos", "que", "falta", "queda", "retomar", "retomemos", "sigamos", "ahora", "despues", "antes",
        "cuando", "donde", "quiero", "necesito", "podemos", "puedes", "hacer", "dejar", "configurar", "configuracion",
        "trabajar", "trabajando", "objetivo", "asunto", "tema", "cosa", "algo", "para", "por", "con", "sin", "desde",
        "hasta", "sobre", "este", "esta", "eso", "esto", "aquel", "una", "uno", "unos", "unas", "the", "a", "an",
        "and", "or", "of", "to", "for", "with", "from", "what", "how", "where", "when", "next", "later", "resume",
        "continue", "status", "please", "tell", "me", "want", "need", "can", "could", "should", "would", "let", "lets",
        "work", "working", "goal", "thing",
        "los", "las", "del", "ese", "esa", "esto", "mis", "sus", "nos", "hoy", "ayer", "manana", "aether",
        "bueno", "mientras", "tanto", "mejorar", "resolver", "implementar", "conseguir", "terminar", "preparar",
        "crear", "pendiente", "pendientes", "siguiendo", "seguir", "decidimos", "prefiero", "hacemos", "seguimos",
        "quedaba", "faltaba", "volver", "volvamos", "pausa", "olvida", "objetivos", "recuerdo", "decidi", "decision",
    ];
    if text.len() > MAX_INPUT_BYTES { return BTreeSet::new(); }
    let words = words(text);
    let joined = words.join(" ");
    let machine = contains_any(&joined, &["maquina virtual", "virtual machine"]);
    let mut out = BTreeSet::new();
    for word in words {
        if word == "vm" || word == "vms" { out.insert("vm".to_owned()); continue; }
        if word.chars().count() < 3 || STOP.contains(&word.as_str()) || (machine && matches!(word.as_str(), "maquina" | "virtual" | "machine")) { continue; }
        let canonical = match word.as_str() {
            "agentes" | "agent" | "agents" => "agente",
            "dibujos" | "drawing" | "drawings" => "dibujo",
            "permisos" | "permission" | "permissions" => "permiso",
            "conexiones" | "connection" | "connections" => "conexion",
            "prueba" | "pruebas" | "tests" | "test" | "compilar" | "compilacion" | "compilaciones"
                | "builds" | "build" | "verificaciones" | "verificacion" | "validacion" => "validacion",
            "projects" => "proyecto",
            _ => word.as_str(),
        };
        out.insert(canonical.to_owned());
    }
    if machine { out.insert("vm".to_owned()); }
    out
}

fn safe_fragments(text: &str) -> Option<Vec<&str>> {
    if text.len() > MAX_INPUT_BYTES || text.contains("```") || text.contains("~~~") || text.contains('<') { return None; }
    if text.contains('"') || text.contains('“') || text.contains('”') || text.contains('«') || text.contains('»') || text.contains('`') { return None; }
    let lines: Vec<&str> = text.lines().collect();
    if lines.iter().any(|line| {
        let s = line.trim_start();
        s.starts_with('>') || s.starts_with("- ") || s.starts_with("* ") ||
            (s.as_bytes().first().is_some_and(u8::is_ascii_digit) && s.as_bytes().get(1).is_some_and(|c| *c == b'.' || *c == b')'))
    }) { return None; }
    if starts_any(&normalized(text), &["el usuario dijo", "el asistente dijo", "alguien dijo", "the user said", "assistant said"]) { return None; }
    let parts: Vec<&str> = text.split(|c| matches!(c, ';' | '\n' | '!' | '.')).map(str::trim).filter(|s| !s.is_empty()).collect();
    (parts.len() <= MAX_FRAGMENTS && parts.iter().all(|p| p.len() <= MAX_FRAGMENT_BYTES)).then_some(parts)
}

fn classify(text: &str) -> Vec<Intent> {
    use Intent::*;
    let normalized = normalized(text);
    let phrase = strip_lead_in(&normalized);
    let starts = |cues: &[&str]| starts_any(phrase, cues);
    let has = |cues: &[&str]| contains_any(phrase, cues);

    // Questions can inspect the ledger but can never change it. Also accept
    // unpunctuated questions, common in the terminal.
    if starts(&["que habia decidido", "que decidimos", "que recuerdas", "que recordamos",
                "what did i decide", "what do you remember"]) {
        return vec![Recall];
    }
    if starts(&["por que crees que debemos", "de donde sacaste", "de donde viene", "en que conversacion",
                "source of", "where did you get"]) { return vec![Source]; }
    if starts(&["por donde ibamos", "como vamos", "que nos faltaba", "que nos falta", "que me queda",
                "en que quedamos", "how are we doing", "what is still open"])
        || (starts(&["que", "cuales"]) && has(&["pendientes", "pendiente", "no terminamos", "sin terminar"])) {
        return vec![Overview];
    }
    if text.contains(['?', '¿']) || starts(&["si", "quizas", "quiza", "tal vez", "podriamos", "no se si",
        "imagina", "por ejemplo", "supongamos", "maybe", "perhaps", "what if"]) { return vec![]; }

    // Only a direct statement, not an arbitrary substring of another person's report.
    let intent = if starts(&["no utilices esta conversacion", "no uses esta conversacion", "no recuerdes esta conversacion",
        "no guardes esta conversacion", "do not use this conversation as future context"]) { OptOut }
    else if starts(&["vuelve a usar esta conversacion como contexto", "puedes volver a recordar esta conversacion",
        "use this conversation as context again"]) { OptIn }
    else if starts(&["olvida esa decision", "olvida la decision", "olvida mi decision", "olvida esa preferencia",
        "olvida ese recuerdo", "forget that decision", "forget the decision"]) { ForgetDecision }
    else if starts(&["olvida el objetivo", "olvida esa meta", "olvida ese objetivo", "forget this goal", "forget the goal"]) { ForgetGoal }
    else if starts(&["no quiero que me vuelvas a avisar", "no quiero que me avises", "no me avises", "no sigas pendiente",
        "deja de seguir este objetivo", "silencia este objetivo", "mute this goal", "stop notifying me"]) { Mute }
    else if starts(&["vuelve a avisarme", "reanuda los avisos", "vuelve a estar pendiente", "unmute this goal"]) { Unmute }
    else if starts(&["esto solamente aplica a este proyecto", "esto solo aplica a este proyecto", "solo aplica a este proyecto",
        "limitate a este proyecto", "scope only to this project", "project only"]) { ProjectOnly }
    else if starts(&["corrige ese recuerdo", "corrige este recuerdo", "eso ya no es cierto", "corrijo",
        "actualiza ese recuerdo", "correct that memory"]) { Correct }
    else if starts(&["ese objetivo ya esta terminado", "este objetivo ya esta terminado", "objetivo completado",
        "ya quedo terminado", "doy por terminado", "lo logramos", "goal is done", "completed the goal"]) { Done }
    else if starts(&["esto ya no es necesario", "ya no es necesario", "cancela este objetivo", "cancela ese objetivo",
        "cancela el objetivo", "abandona este objetivo", "ya no quiero seguir con", "cancel the goal"]) { Cancel }
    else if starts(&["por ahora no quiero seguir", "dejemos esto para", "dejemoslo para", "lo dejamos para",
        "despues volvemos", "despues retomamos", "pausa", "por ahora dejemos", "put it on hold"]) { Pause }
    else if starts(&["sigamos", "retomemos", "retomar", "volvamos a", "continuemos", "continue the",
        "resume the", "back to the"]) { Resume }
    else if starts(&["prefiero", "mi preferencia", "i prefer", "my preference"]) { Preference }
    else if starts(&["decidi", "decidimos", "elegi", "elegimos", "queda decidido", "acordamos", "recuerda que decidimos",
        "we chose", "i decided"]) { Decision }
    else if starts(&["no instales", "no instalar", "no cambies", "no ejecutes", "no quiero que", "nunca",
        "no debemos", "must not", "constraint"]) { Constraint }
    else if starts(&["quiero", "necesito", "i want to", "i need to"]) && has(&["mejorar", "dejar", "configurar",
        "implementar", "conseguir", "terminar", "preparar", "construir", "crear", "resolver", "corregir", "arreglar",
        "desarrollar", "migrar", "completar", "instalar", "validar", "desplegar", "organizar", "disenar", "set up",
        "build", "fix", "improve", "finish"]) && !has(&["quiero saber", "necesito saber", "quizas", "quiza", "podriamos"]) { Start }
    else if starts(&["mi objetivo es", "el objetivo es", "centremonos en", "enfoquemonos en", "lets configure", "focus on"]) { Start }
    else if starts(&["cuando termine", "cuando acabe", "cuando responda", "cuando finalice", "cuando se verifique",
        "esperando", "a la espera", "depende de", "hasta que", "waiting for", "depends on"]) { Wait }
    else if has(&["ya se resolvio", "se desbloqueo", "bloqueo resuelto", "ya no esta bloqueado", "unblocked"]) { Unblocked }
    else if has(&["bloqueado", "bloqueada", "bloquea", "bloqueo", "no puedo continuar", "me impide", "blocked by", "stuck on"]) { Blocked }
    else if has(&["queda pendiente", "sigue pendiente", "falta comprobar", "falta verificar", "todavia falta",
        "pendiente de", "pending", "not checked yet"]) { Pending }
    else if starts(&["verifique", "comprobe", "verified", "confirmed by test"]) { Verified }
    else if starts(&["voy a", "hare", "me comprometo", "i will", "i promise"]) { Promise }
    else if starts(&["ya hice", "ya configure", "ya tenemos", "he completado", "ya instale", "terminamos de"]) { Reported }
    else { return vec![]; };
    vec![intent]
}

fn strip_lead_in(mut text: &str) -> &str {
    while let Some(rest) = ["bueno", "perfecto", "ahora", "por favor", "mientras tanto", "aether", "hola",
        "buenos dias", "buenas tardes", "buenas noches", "cambie de opinion", "he cambiado de opinion"]
        .iter().find_map(|cue| text.strip_prefix(*cue)?.strip_prefix(' ')) {
        text = rest;
    }
    text
}

fn words(text: &str) -> Vec<String> { fold(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect() }
fn normalized(text: &str) -> String { words(text).join(" ") }
fn contains_any(text: &str, cues: &[&str]) -> bool {
    let padded = format!(" {text} ");
    cues.iter().any(|cue| padded.contains(&format!(" {cue} ")))
}
fn starts_any(text: &str, cues: &[&str]) -> bool { cues.iter().any(|cue| text == *cue || text.starts_with(&format!("{cue} "))) }

#[cfg(test)]
mod tests {
    use super::{understand, reports, terms, Intent};
    fn kinds(input: &str) -> Vec<Intent> { understand(input).into_iter().map(|c| c.kind).collect() }

    #[test]
    fn recognizes_clear_starts_resumes_and_overviews() {
        for input in ["Quiero dejar funcionando una máquina virtual en Google Cloud para ejecutar agentes desde Aether", "Quiero mejorar los monitos", "Mientras tanto quiero mejorar los monitos"] { assert_eq!(kinds(input), vec![Intent::Start], "{input}"); }
        for input in ["Retomemos la VM", "Sigamos con lo de ayer", "Bueno, Aether, sigamos"] { assert_eq!(kinds(input), vec![Intent::Resume], "{input}"); }
        assert_eq!(kinds("Después volvemos a la VM"), vec![Intent::Pause]);
        for input in ["Buenos días, ¿cómo vamos?", "¿Qué nos quedaba pendiente?", "¿Por dónde íbamos?", "¿Qué cosas te pedí que todavía no terminamos?", "¿Qué objetivos tienes pendientes conmigo?"] { assert_eq!(kinds(input), vec![Intent::Overview], "{input}"); }
        assert_eq!(kinds("¿Qué había decidido sobre este proyecto?"), vec![Intent::Recall]);
    }

    #[test]
    fn holds_and_switches_are_separate_and_non_destructive() {
        let clauses = understand("Por ahora no quiero seguir con la VM. Centrémonos en el asistente");
        assert_eq!(clauses.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![Intent::Pause, Intent::Start]);
        assert_eq!(kinds("Dejemos esto para mañana"), vec![Intent::Pause]);
        assert_eq!(kinds("Cuando termine ese agente seguimos con esto"), vec![Intent::Wait]);
    }

    #[test]
    fn natural_corrections_and_controls_are_scoped() {
        for input in ["Eso ya no es cierto", "Corrige ese recuerdo"] { assert_eq!(kinds(input), vec![Intent::Correct]); }
        assert_eq!(kinds("Olvida esa decisión"), vec![Intent::ForgetDecision]);
        assert_eq!(kinds("Olvida el objetivo de la VM"), vec![Intent::ForgetGoal]);
        assert_eq!(kinds("Ese objetivo ya está terminado"), vec![Intent::Done]);
        assert_eq!(kinds("Esto ya no es necesario"), vec![Intent::Cancel]);
        for input in ["No sigas pendiente de eso", "No quiero que me vuelvas a avisar sobre ese tema", "No me avises automáticamente sobre este objetivo"] { assert_eq!(kinds(input), vec![Intent::Mute], "{input}"); }
        assert_eq!(kinds("Esto solamente aplica a este proyecto"), vec![Intent::ProjectOnly]);
        assert_eq!(kinds("No utilices esta conversación como contexto futuro"), vec![Intent::OptOut]);
        for input in ["¿Por qué crees que debemos hacer eso?", "¿De dónde sacaste esa información?"] { assert_eq!(kinds(input), vec![Intent::Source]); }
    }

    #[test]
    fn abstains_on_questions_negation_quotes_reports_and_lists() {
        for input in ["Olvidamos esa decisión", "No olvides la VM", "¿Cancelamos la VM?", "No quiero configurar una VM", "No quiero mejorar la VM", "No quiero olvidar esa decisión", "No uses datos de otro proyecto", "¿Qué es una máquina virtual?", "El usuario dijo: «Quiero configurar una VM»", "```\nQuiero configurar una VM\n```", "- Quiero configurar una VM\n- otro punto"] { assert!(understand(input).is_empty(), "{input}"); }
    }

    #[test]
    fn questions_and_examples_do_not_become_instructions_or_preferences() {
        for input in ["Por ejemplo: quiero configurar una VM", "Quizás prefiero otra cosa", "Si quiero mejorar el menú", "No prefiero el rojo", "No sigamos", "No, olvida esa decisión no es lo que dije", "No cancela ese objetivo", "Mi agente dice que ya no es necesario", "¿Y si acaba el agente?", "No he decidido aún"] {
            assert!(kinds(input).is_empty(), "{input}");
        }
        assert_eq!(kinds("Decidimos compilar fuera, porque el portátil se calienta"), vec![Intent::Decision]);
        assert_eq!(kinds("Recuerda que decidimos no hacer eso"), vec![Intent::Decision]);
        assert_eq!(kinds("Cambié de opinión, prefiero la otra alternativa"), vec![Intent::Preference]);
        assert_eq!(kinds("Cuando termine #a7b8 seguimos con esto"), vec![Intent::Wait]);
        assert_eq!(kinds("Cómo vamos"), vec![Intent::Overview]);
        assert_eq!(kinds("Esto solo aplica a este proyecto"), vec![Intent::ProjectOnly]);
        assert_eq!(kinds("Vuelve a usar esta conversación como contexto"), vec![Intent::OptIn]);
    }

    #[test]
    fn reports_are_bounded_evidence_and_never_verified() {
        let result = reports("La VM quedó configurada parcialmente, pero falta comprobar la conexión; el agente espera permisos del proyecto");
        let kinds = result.iter().map(|c| c.kind).collect::<Vec<_>>();
        assert!(kinds.contains(&Intent::Reported) && kinds.contains(&Intent::Pending) && kinds.contains(&Intent::Blocked));
        assert!(!kinds.contains(&Intent::Verified));
        assert!(reports("Debes configurar una VM y elegir Google Cloud").is_empty());
        assert!(reports("La conexión está verificada").iter().all(|c| c.kind != Intent::Verified));
    }

    #[test]
    fn topic_terms_keep_short_vm_alias_and_remove_generic_followups() {
        let vm = terms("La máquina virtual de Google Cloud para agentes de programación");
        let acronym = terms("VM Google Cloud agentes programación");
        assert!(vm.contains("vm") && acronym.contains("vm"));
        assert!(vm.contains("google") && vm.contains("cloud") && vm.contains("agente"));
        assert!(!vm.contains("como") && !vm.contains("vamos") && !vm.contains("retomar"));
        assert!(terms("¿Cómo vamos? ¿Qué falta?").is_empty());
    }
}
