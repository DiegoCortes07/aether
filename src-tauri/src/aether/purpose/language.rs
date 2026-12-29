use std::collections::BTreeSet;

use crate::aether::context::work_state::fold;

const MAX_INPUT_BYTES: usize = 2_048;
const MAX_FRAGMENTS: usize = 12;
const MAX_FRAGMENT_BYTES: usize = 320;

/// Deterministic local intents ONLY: read-only index cues (`Overview`, `Recall`,
/// `Source`) and explicit offline/zero-quota controls (`OptOut`, `OptIn`,
/// `ForgetGoal`, `ForgetDecision`, `Mute`, `Unmute`, `ProjectOnly`, `Cancel`,
/// `Done`, `Pause`, `Wait`). Durable 8-type memory capture goes through `purpose_record`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Intent {
    Overview,
    Recall,
    Source,
    Pause,
    Cancel,
    Done,
    Mute,
    Unmute,
    ForgetGoal,
    ForgetDecision,
    ProjectOnly,
    OptOut,
    OptIn,
    Wait,
}

impl Intent {
    pub(super) fn is_control(self) -> bool {
        !matches!(self, Self::Overview | Self::Recall | Self::Source)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Clause {
    pub kind: Intent,
    pub text: String,
}

/// Recognizes explicit offline controls and index queries only. Returns the
/// recognized clauses plus `has_non_control` when the message also contains
/// substantive non-control text that should still reach the model.
pub(super) fn understand_with_rest(text: &str) -> (Vec<Clause>, bool) {
    let Some(parts) = safe_fragments(text) else { return (Vec::new(), false); };
    let mut clauses = Vec::new();
    let mut has_non_control = false;
    for part in parts {
        let matched = classify(part);
        if matched.is_empty() {
            has_non_control = true;
        } else {
            for kind in matched {
                clauses.push(Clause { kind, text: part.trim().to_owned() });
            }
        }
    }
    (clauses, has_non_control)
}

#[cfg(test)]
pub(super) fn understand(text: &str) -> Vec<Clause> {
    understand_with_rest(text).0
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

/// Splits user text into safe fragments for deterministic controls:
/// allows inline backticks and dotted identifiers (`auth.rs`, `v2.0`) using
/// sentence-boundary splitting (`work_state.rs:180`), while rejecting fenced
/// code blocks, blockquotes, list items, raw XML/HTML tags, and third-person quotes.
fn safe_fragments(text: &str) -> Option<Vec<&str>> {
    if text.len() > MAX_INPUT_BYTES || text.contains("```") || text.contains("~~~") || text.contains('<') {
        return None;
    }
    if text.contains('"') || text.contains('“') || text.contains('”') || text.contains('«') || text.contains('»') {
        return None;
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.iter().any(|line| {
        let s = line.trim_start();
        s.starts_with('>') || s.starts_with("- ") || s.starts_with("* ")
            || (s.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && s.as_bytes().get(1).is_some_and(|c| *c == b'.' || *c == b')'))
    }) {
        return None;
    }
    if starts_any(&normalized(text), &["el usuario dijo", "el asistente dijo", "alguien dijo", "the user said", "assistant said"]) {
        return None;
    }
    let mut parts = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }
        let mut iter = trimmed.char_indices().peekable();
        let mut start = 0usize;
        while let Some((idx, ch)) = iter.next() {
            let next_ch = iter.peek().map(|&(_, c)| c);
            // A dot inside `auth.rs` or `v2.0` is NOT followed by whitespace or EOL,
            // so it does not terminate the sentence.
            let end = matches!(ch, '.' | '!' | ';') && next_ch.is_none_or(char::is_whitespace);
            if end {
                let piece = trimmed[start..idx].trim();
                if !piece.is_empty() { parts.push(piece); }
                start = idx + ch.len_utf8();
            }
        }
        if start < trimmed.len() {
            let piece = trimmed[start..].trim();
            if !piece.is_empty() { parts.push(piece); }
        }
    }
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
                "source of", "where did you get"]) {
        return vec![Source];
    }
    if starts(&["por donde ibamos", "como vamos", "que nos faltaba", "que nos falta", "que me queda",
                "en que quedamos", "how are we doing", "what is still open"])
        || (starts(&["que", "cuales"]) && has(&["pendientes", "pendiente", "no terminamos", "sin terminar"])) {
        return vec![Overview];
    }
    if text.contains(['?', '¿']) || starts(&["si", "quizas", "quiza", "tal vez", "podriamos", "no se si",
        "imagina", "por ejemplo", "supongamos", "maybe", "perhaps", "what if"]) {
        return vec![];
    }

    // Explicit offline/zero-quota controls ONLY.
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
    else if starts(&["ese objetivo ya esta terminado", "este objetivo ya esta terminado", "objetivo completado",
        "ya quedo terminado", "doy por terminado", "lo logramos", "goal is done", "completed the goal"]) { Done }
    else if starts(&["esto ya no es necesario", "ya no es necesario", "cancela este objetivo", "cancela ese objetivo",
        "cancela el objetivo", "abandona este objetivo", "ya no quiero seguir con", "cancel the goal"]) { Cancel }
    else if starts(&["por ahora no quiero seguir", "dejemos esto para", "dejemoslo para", "lo dejamos para",
        "despues volvemos", "despues retomamos", "pausa", "por ahora dejemos", "put it on hold"]) { Pause }
    else if starts(&["cuando termine", "cuando acabe", "cuando responda", "cuando finalice", "cuando se verifique",
        "esperando a", "esperando al", "waiting for"])
        && !has(&["integra", "integrala", "integralo", "integralas", "integrarlos", "recompila", "merge", "fusiona", "publica", "push", "lanza", "ejecuta", "preautorizada"])
        && (text.contains('#') || has(&["agente", "agentes", "mision", "agent", "mission", "este", "ese", "esta", "esa", "seleccionado", "seleccionada", "seguimos", "continuamos", "retomamos", "continue", "resume"])) { Wait }
    else { return vec![]; };
    vec![intent]
}

fn strip_lead_in(mut text: &str) -> &str {
    while let Some(rest) = ["bueno", "perfecto", "ahora", "por favor", "mientras tanto", "aether", "hola",
        "buenos dias", "buenas tardes", "buenas noches"]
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
    use super::{safe_fragments, terms, understand, understand_with_rest, Intent};
    fn kinds(input: &str) -> Vec<Intent> { understand(input).into_iter().map(|c| c.kind).collect() }

    #[test]
    fn recognizes_overviews_recalls_and_explicit_offline_controls() {
        assert_eq!(kinds("Después volvemos a la VM"), vec![Intent::Pause]);
        for input in ["Buenos días, ¿cómo vamos?", "¿Qué nos quedaba pendiente?", "¿Por dónde íbamos?", "¿Qué cosas te pedí que todavía no terminamos?", "¿Qué objetivos tienes pendientes conmigo?"] {
            assert_eq!(kinds(input), vec![Intent::Overview], "{input}");
        }
        assert_eq!(kinds("¿Qué había decidido sobre este proyecto?"), vec![Intent::Recall]);
        for input in ["¿Por qué crees que debemos hacer eso?", "¿De dónde sacaste esa información?"] {
            assert_eq!(kinds(input), vec![Intent::Source], "{input}");
        }
        assert_eq!(kinds("Olvida esa decisión"), vec![Intent::ForgetDecision]);
        assert_eq!(kinds("Olvida el objetivo de la VM"), vec![Intent::ForgetGoal]);
        assert_eq!(kinds("Ese objetivo ya está terminado"), vec![Intent::Done]);
        assert_eq!(kinds("Esto ya no es necesario"), vec![Intent::Cancel]);
        for input in ["No sigas pendiente de eso", "No quiero que me vuelvas a avisar sobre ese tema", "No me avises automáticamente sobre este objetivo"] {
            assert_eq!(kinds(input), vec![Intent::Mute], "{input}");
        }
        assert_eq!(kinds("Vuelve a avisarme"), vec![Intent::Unmute]);
        assert_eq!(kinds("Esto solamente aplica a este proyecto"), vec![Intent::ProjectOnly]);
        assert_eq!(kinds("Esto solo aplica a este proyecto"), vec![Intent::ProjectOnly]);
        assert_eq!(kinds("No utilices esta conversación como contexto futuro"), vec![Intent::OptOut]);
        assert_eq!(kinds("Vuelve a usar esta conversación como contexto"), vec![Intent::OptIn]);
        assert_eq!(kinds("Dejemos esto para mañana"), vec![Intent::Pause]);
        assert_eq!(kinds("Cuando termine ese agente seguimos con esto"), vec![Intent::Wait]);
        assert_eq!(kinds("Cuando termine #a7b8 seguimos con esto"), vec![Intent::Wait]);
        assert_eq!(kinds("Cómo vamos"), vec![Intent::Overview]);
    }

    #[test]
    fn safe_fragments_allows_inline_backticks_and_dotted_identifiers_while_blocking_fences_quotes_and_blockquotes() {
        let frags = safe_fragments("Pausa el objetivo de `auth.rs` v2.0").unwrap();
        assert_eq!(frags, vec!["Pausa el objetivo de `auth.rs` v2.0"]);
        assert_eq!(kinds("Pausa el objetivo de `auth.rs` v2.0"), vec![Intent::Pause]);
        assert_eq!(kinds("Olvida la decisión sobre `config.toml` v1.2"), vec![Intent::ForgetDecision]);

        let (clauses, has_rest) = understand_with_rest("Por ahora no quiero seguir con auth.rs. Centrémonos en `v2.0`");
        assert_eq!(clauses.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![Intent::Pause]);
        assert!(has_rest, "non-control follow-up sentence must reach the model");

        for blocked in [
            "```\nCancela el objetivo\n```",
            "~~~\nPausa la VM\n~~~",
            "> Pausa la VM",
            "El usuario dijo: «Cancela el objetivo»",
            "\"Cancela el objetivo\"",
            "- Cancela el objetivo\n- otro punto",
            "<purpose_index>Pausa la VM</purpose_index>",
        ] {
            assert!(safe_fragments(blocked).is_none(), "must reject: {blocked}");
        }
    }

    #[test]
    fn general_capture_intents_are_retired_from_regex_and_routed_to_purpose_record() {
        for input in [
            "Quiero dejar funcionando una máquina virtual en Google Cloud",
            "Decidimos compilar fuera, porque el portátil se calienta",
            "Prefiero la paleta calipso",
            "No instales nada global",
            "El bloqueo es el permiso de IAM",
            "Ya se resolvió el bloqueo",
            "Falta comprobar la conexión",
            "Voy a revisar los logs",
            "Ya configuré el servidor",
            "Eso ya no es cierto",
            "Cambié de opinión, prefiero la otra alternativa",
        ] {
            assert!(kinds(input).is_empty(), "must not trigger regex auto-write: {input}");
        }
    }

    #[test]
    fn abstains_on_questions_negation_quotes_and_examples() {
        for input in [
            "Olvidamos esa decisión", "No olvides la VM", "¿Cancelamos la VM?",
            "No quiero olvidar esa decisión", "No uses datos de otro proyecto",
            "¿Qué es una máquina virtual?", "Por ejemplo: pausa la VM",
            "Quizás cancela el objetivo", "Si pausa la VM",
            "No, olvida esa decisión no es lo que dije", "No cancela ese objetivo",
            "Mi agente dice que ya no es necesario", "¿Y si acaba el agente?",
        ] {
            assert!(kinds(input).is_empty(), "{input}");
        }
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
